//! Sprite Atlas files in the editor: the files read from Assets, packing
//! them away from the window thread, the Inspector for a selected file, and
//! writing one as an Undo step. A build packs with [`Inputs`] too.
use super::{project_directory, ComponentWorkspace};
use crate::strings::Text;
use crate::ui_kit;
use eframe::egui;
use rot_assets::atlas::{self, LeftOut, Member, Page, Planned, Source};
use rot_assets::{
    AssetKind, AssetStatus, AssetStore, AtlasMap, SpriteAtlas, SpriteAtlasFile, Texture,
    TextureCompression, TextureRole, SPRITE_ATLAS_EXTENSION,
};
use rot_scene::component_scene::{ComponentScene, ProjectFileEdit};
use rot_scene::SceneError;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{mpsc, Arc};

#[path = "sprite_atlas_mcp.rs"]
pub(in crate::scene_editor) mod mcp;
#[cfg(test)]
#[path = "sprite_atlas_tests.rs"]
mod tests;

/// The file name of `source` without its folder and ending.
pub(in crate::scene_editor) fn atlas_name(source: &str) -> &str {
    let leaf = source.rsplit('/').next().unwrap_or(source);
    leaf.strip_suffix(SPRITE_ATLAS_EXTENSION).unwrap_or(leaf)
}

/// Everything that decides what the project's atlases hold.
#[derive(Default)]
pub(in crate::scene_editor) struct Inputs {
    files: BTreeMap<String, SpriteAtlas>,
    textures: BTreeMap<String, Arc<Texture>>,
    /// Each picture file's asset ID, path and Compression.
    sources: Vec<(String, String, TextureCompression)>,
    /// Textures that a material of the project or the scene names.
    materials: BTreeSet<String>,
    /// Pictures that a language replaces, or uses in another's place.
    localized: BTreeSet<String>,
}

/// One atlas file's pictures, to pack later.
pub(in crate::scene_editor) struct Packing {
    pub(in crate::scene_editor) atlas: SpriteAtlas,
    members: Vec<(String, Arc<Texture>, TextureCompression)>,
}

impl Packing {
    pub(in crate::scene_editor) fn ids(&self) -> impl Iterator<Item = &String> {
        self.members.iter().map(|(id, ..)| id)
    }

    pub(in crate::scene_editor) fn pack(&self) -> Result<Vec<Page>, rot_assets::AssetError> {
        let members: Vec<_> = (self.members.iter())
            .map(|(id, texture, compression)| Member {
                id,
                texture,
                compression: *compression,
            })
            .collect();
        atlas::pack(&self.atlas, &members)
    }
}

impl Inputs {
    fn new<'a>(
        store: &AssetStore,
        files: impl IntoIterator<Item = &'a SpriteAtlasFile>,
        materials: BTreeSet<String>,
    ) -> Self {
        // A file that is gone or broken keeps its last pixels in the store:
        // those still draw, but a build could not read them.
        let mut textures = store.texture_snapshots();
        for info in store.infos() {
            if info.status != AssetStatus::Ready {
                textures.remove(&info.id);
            }
        }
        Self {
            files: (files.into_iter())
                .filter_map(|file| {
                    let atlas = SpriteAtlas::read_json(&file.bytes).ok()?;
                    Some((file.source.clone(), atlas))
                })
                .collect(),
            textures,
            sources: (store.infos())
                .filter(|info| info.kind == AssetKind::Texture)
                .map(|info| {
                    let compression = info.texture_settings.compression;
                    (info.id.clone(), info.source.clone(), compression)
                })
                .collect(),
            materials,
            localized: read_localized(store),
        }
    }

    /// What a build of `scene` packs, read from the project's files.
    pub(in crate::scene_editor) fn for_build(store: &AssetStore, scene: &ComponentScene) -> Self {
        let (files, _) = store.read_project_sprite_atlases();
        if files.is_empty() {
            return Self::default();
        }
        let (project, _) = store.read_project_materials();
        let materials = named_by_materials(project.iter().map(|file| &*file.bytes), scene);
        Self::new(store, &files, materials)
    }

    fn keep(&self, id: &str) -> Option<LeftOut> {
        if self.materials.contains(id) {
            Some(LeftOut::UsedByMaterial)
        } else if self.localized.contains(id) {
            Some(LeftOut::Localized)
        } else {
            None
        }
    }

    fn plan(&self) -> BTreeMap<String, Planned<'_>> {
        let sources: Vec<_> = (self.sources.iter())
            .map(|(id, path, compression)| Source {
                id,
                path,
                texture: self.textures.get(id),
                compression: *compression,
            })
            .collect();
        atlas::plan(&self.files, &sources, |id| self.keep(id))
    }

    pub(in crate::scene_editor) fn packings(&self) -> Vec<Packing> {
        (self.plan().into_iter())
            .map(|(file, planned)| Packing {
                atlas: self.files[&file].clone(),
                members: (planned.members.iter())
                    .map(|member| {
                        let texture = Arc::clone(member.texture);
                        (member.id.to_owned(), texture, member.compression)
                    })
                    .collect(),
            })
            .collect()
    }

    /// Pack, unless `last` was packed from the same pictures and settings.
    fn pack(&self, last: &[Packed]) -> Option<Built> {
        let plan = self.plan();
        let packed: Vec<_> = (plan.iter())
            .map(|(file, planned)| Packed {
                file: file.clone(),
                atlas: self.files[file].clone(),
                members: (planned.members.iter())
                    .map(|member| {
                        let address = Arc::as_ptr(member.texture) as usize;
                        (member.id.to_owned(), address, member.compression)
                    })
                    .collect(),
                left_out: planned.left_out.clone(),
            })
            .collect();
        if packed == last {
            return None;
        }
        let mut built = Built {
            packed,
            ..Default::default()
        };
        let mut map = AtlasMap::default();
        for (file, planned) in plan {
            let mut report = Report {
                left_out: planned.left_out,
                ..Default::default()
            };
            match atlas::pack(&self.files[&file], &planned.members) {
                Ok(pages) => {
                    for page in pages {
                        let page = Arc::new(page);
                        map.insert(&page, &self.textures);
                        report.pages.push(page);
                    }
                }
                Err(error) => report.error = Some(error.to_string()),
            }
            built.reports.insert(file, report);
        }
        built.map = (!map.is_empty()).then(|| Arc::new(map));
        Some(built)
    }
}

/// Every texture that a material file or one of the scene's materials names.
fn named_by_materials<'a>(
    files: impl Iterator<Item = &'a [u8]>,
    scene: &ComponentScene,
) -> BTreeSet<String> {
    let mut named = BTreeSet::new();
    for bytes in files {
        // An instance names only what it changes, so read the file as it is.
        if let Ok(value) = serde_json::from_slice(bytes) {
            collect_textures(&value, false, &mut named);
        }
    }
    for material in scene.materials.values() {
        let textures = rot_app::creation::material_textures(material);
        named.extend(textures.map(|(id, _)| id.clone()));
    }
    named
}

/// The strings under every key that holds a texture or a terrain layer.
fn collect_textures(value: &serde_json::Value, inside: bool, named: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::String(id) if inside => {
            named.insert(id.clone());
        }
        serde_json::Value::Array(values) => {
            for value in values {
                collect_textures(value, inside, named);
            }
        }
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                let holds = key.contains("texture") || key.contains("terrain_layer");
                collect_textures(value, inside || holds, named);
            }
        }
        _ => {}
    }
}

fn read_localized(store: &AssetStore) -> BTreeSet<String> {
    let table = super::super::project_startup::ProjectDirectory::capture(store.root())
        .ok()
        .and_then(|project| project.read_language_assets().ok().flatten());
    let Some((_, table)) = table else {
        return BTreeSet::new();
    };
    (table.rows.iter())
        .filter(|(_, cells)| cells.iter().any(|id| !id.is_empty()))
        .flat_map(|(id, cells)| std::iter::once(id).chain(cells))
        .filter(|id| !id.is_empty())
        .cloned()
        .collect()
}

/// How one atlas file packed.
#[derive(Default)]
pub(in crate::scene_editor) struct Report {
    pub(in crate::scene_editor) pages: Vec<Arc<Page>>,
    pub(in crate::scene_editor) left_out: BTreeMap<String, LeftOut>,
    pub(in crate::scene_editor) error: Option<String>,
}

/// What one atlas file was packed from. The map keeps the textures, so an
/// address stands for one picture.
#[derive(Clone, PartialEq)]
struct Packed {
    file: String,
    atlas: SpriteAtlas,
    members: Vec<(String, usize, TextureCompression)>,
    left_out: BTreeMap<String, LeftOut>,
}

#[derive(Default)]
struct Built {
    packed: Vec<Packed>,
    map: Option<Arc<AtlasMap>>,
    /// By the atlas file's path.
    reports: BTreeMap<String, Report>,
}

/// The project's Sprite Atlas files and what they packed last.
#[derive(Default)]
pub(in crate::scene_editor) struct SpriteAtlases {
    pub(in crate::scene_editor) files: BTreeMap<String, SpriteAtlasFile>,
    built: Built,
    /// Counts what changed in Assets.
    assets: u64,
    /// The assets, scene revision and material textures last looked at.
    seen: Option<(u64, u64)>,
    packed: Option<(u64, BTreeSet<String>)>,
    job: Option<mpsc::Receiver<Option<Built>>>,
}

impl SpriteAtlases {
    /// The packed pictures, for a view that draws sprites.
    pub(in crate::scene_editor) fn map(&self) -> Option<Arc<AtlasMap>> {
        self.built.map.clone()
    }

    /// Assets changed: look at the atlases again.
    pub(in crate::scene_editor) fn assets_changed(&mut self) {
        self.assets += 1;
    }

    fn report(&self, source: &str) -> Option<&Report> {
        self.built.reports.get(source)
    }

    pub(in crate::scene_editor) fn file(&self, id: &str) -> Option<&SpriteAtlasFile> {
        self.files.get(id)
    }

    /// Whether a change is still being packed.
    pub(in crate::scene_editor) fn busy(&self) -> bool {
        self.job.is_some()
            || (!self.files.is_empty() && self.seen.is_none_or(|(assets, _)| assets != self.assets))
    }
}

fn content_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

impl ComponentWorkspace {
    /// Keep the Sprite Atlas files of an Assets snapshot.
    pub(in crate::scene_editor) fn adopt_sprite_atlases(&mut self, files: Vec<SpriteAtlasFile>) {
        self.sprite_atlases.files = (files.into_iter())
            .map(|file| (file.id.clone(), file))
            .collect();
        self.sprite_atlases.assets_changed();
    }

    /// Pack again after a change, away from the window thread. Until that is
    /// done a changed picture draws from its own texture.
    pub(in crate::scene_editor) fn sprite_atlas_frame(&mut self, ctx: &egui::Context) {
        if let Some(job) = &self.sprite_atlases.job {
            match job.try_recv() {
                Ok(built) => {
                    if let Some(built) = built {
                        self.sprite_atlases.built = built;
                    }
                    self.sprite_atlases.job = None;
                }
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => self.sprite_atlases.job = None,
            }
        }
        if self.sprite_atlases.files.is_empty() {
            if !self.sprite_atlases.built.reports.is_empty() {
                self.sprite_atlases.built = Built::default();
            }
            self.sprite_atlases.packed = None;
            return;
        }
        let seen = (self.sprite_atlases.assets, self.session.revision());
        if self.sprite_atlases.seen == Some(seen) {
            return;
        }
        let Some(store) = &self.assets else {
            return;
        };
        self.sprite_atlases.seen = Some(seen);
        let materials = named_by_materials(
            self.material_files.values().map(|file| &*file.bytes),
            self.session.scene(),
        );
        let packed = (self.sprite_atlases.assets, materials);
        if self.sprite_atlases.packed.as_ref() == Some(&packed) {
            return;
        }
        let files = self.sprite_atlases.files.values();
        let inputs = Inputs::new(store, files, packed.1.clone());
        self.sprite_atlases.packed = Some(packed);
        let (send, job) = mpsc::sync_channel(1);
        let ctx = ctx.clone();
        let last = self.sprite_atlases.built.packed.clone();
        let worker = std::thread::Builder::new().name("sprite atlases".into());
        if worker
            .spawn(move || {
                let _ = send.send(inputs.pack(&last));
                ctx.request_repaint();
            })
            .is_ok()
        {
            self.sprite_atlases.job = Some(job);
        }
    }

    /// Record a file this editor just wrote or restored.
    pub(in crate::scene_editor) fn accept_sprite_atlas_bytes(
        &mut self,
        asset: String,
        source: String,
        bytes: Arc<[u8]>,
    ) {
        #[cfg(any(target_os = "linux", windows))]
        self.own_files.wrote(&asset);
        let file = SpriteAtlasFile {
            id: asset.clone(),
            source,
            hash: content_hash(&bytes),
            bytes,
        };
        self.sprite_atlases.files.insert(asset, file);
        self.sprite_atlases.assets_changed();
    }

    /// Replace the file `asset` with `atlas` as one Undo step.
    pub(in crate::scene_editor) fn write_sprite_atlas(
        &mut self,
        asset: &str,
        atlas: &SpriteAtlas,
    ) -> Result<(), String> {
        atlas.validate().map_err(|error| error.to_string())?;
        let file = (self.sprite_atlases.files.get(asset).cloned())
            .ok_or_else(|| Text::SpriteAtlasNotFound.plain().to_owned())?;
        let after: Arc<[u8]> = atlas.to_json().into_bytes().into();
        if *after == *file.bytes {
            return Ok(());
        }
        let root = project_directory(&self.path).to_path_buf();
        let edit = ProjectFileEdit::SpriteAtlas {
            asset: asset.to_owned(),
            path: file.source.clone(),
            before: file.bytes.clone(),
            after: after.clone(),
        };
        let label = format!(
            "{} {}",
            Text::SpriteAtlasEdit.plain(),
            atlas_name(&file.source)
        );
        self.session
            .edit_project_file(self.session.revision(), &label, edit, || {
                rot_assets::publish_project_sprite_atlas(
                    &root,
                    &file.source,
                    asset,
                    Some(&file.bytes),
                    Some(&after),
                )
                .map_err(|error| SceneError::Invalid(error.to_string()))
            })
            .map_err(|error| match error {
                SceneError::Invalid(message) => message,
                other => other.to_string(),
            })?;
        self.accept_sprite_atlas_bytes(asset.to_owned(), file.source, after);
        Ok(())
    }

    /// The Inspector for a Sprite Atlas file selected in Assets.
    pub(in crate::scene_editor) fn sprite_atlas_inspector(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
    ) {
        let selected = self.asset_browser.selected.as_ref();
        let Some(file) = selected.and_then(|id| self.sprite_atlases.files.get(id)) else {
            return;
        };
        let file = file.clone();
        ui.separator();
        let saved = match SpriteAtlas::read_json(&file.bytes) {
            Ok(atlas) => atlas,
            Err(error) => {
                let text = Text::SpriteAtlasUnreadable.plain();
                ui_kit::status_error(ui, &text.replace("{error}", &error.to_string()));
                return;
            }
        };
        let names = self.picture_names();
        let mut atlas = saved.clone();
        let enabled = !blocked && !self.authored_edit_pending();
        ui.add_enabled_ui(enabled, |ui| {
            ui.push_id(("sprite_atlas", &file.id), |ui| {
                atlas_fields(ui, &mut atlas, &names);
            });
        });
        self.show_pages(ui, &file.source, &names);
        if atlas != saved {
            if let Err(error) = self.write_sprite_atlas(&file.id, &atlas) {
                self.inspector_error = Some(error);
            }
        }
    }

    /// The Base Color picture files by asset ID.
    fn picture_names(&self) -> BTreeMap<String, String> {
        (self.assets.iter().flat_map(AssetStore::infos))
            .filter(|info| info.texture_role == Some(TextureRole::BaseColor))
            .map(|info| {
                let name = info.source.rsplit('/').next().unwrap_or(&info.source);
                (info.id.clone(), name.to_owned())
            })
            .collect()
    }

    fn show_pages(&self, ui: &mut egui::Ui, source: &str, names: &BTreeMap<String, String>) {
        ui_kit::section_title(ui, Text::SpriteAtlasPages.plain());
        if self.sprite_atlases.busy() {
            ui.weak(Text::SpriteAtlasPacking.plain());
        }
        let Some(report) = self.sprite_atlases.report(source) else {
            return;
        };
        if let Some(error) = &report.error {
            ui_kit::status_error(ui, error);
        }
        if report.pages.is_empty() && !self.sprite_atlases.busy() {
            ui.weak(Text::SpriteAtlasEmpty.plain());
        }
        for (index, page) in report.pages.iter().enumerate() {
            ui.label(page_line(index, page));
            show_page(ui, page);
        }
        if report.left_out.is_empty() {
            return;
        }
        ui_kit::section_title(ui, Text::SpriteAtlasLeftOut.plain());
        for (id, reason) in &report.left_out {
            let name = names.get(id).map_or(id.as_str(), String::as_str);
            ui.label(format!("{name}: {}", reason_text(reason)))
                .on_hover_text(id);
        }
    }
}

/// "Page 1 · 256 × 128 · 12 pictures · 71% full".
fn page_line(index: usize, page: &Page) -> String {
    Text::SpriteAtlasPage
        .plain()
        .replace("{page}", &(index + 1).to_string())
        .replace("{width}", &page.texture.width.to_string())
        .replace("{height}", &page.texture.height.to_string())
        .replace("{pictures}", &page.sprites.len().to_string())
        .replace("{fill}", &format!("{:.0}", page.fill() * 100.0))
}

fn reason_text(reason: &LeftOut) -> String {
    match reason {
        LeftOut::Missing => Text::SpriteAtlasMissing,
        LeftOut::NotBaseColor => Text::SpriteAtlasNotBaseColor,
        LeftOut::Hdr => Text::SpriteAtlasHdr,
        LeftOut::TooLarge => Text::SpriteAtlasTooLarge,
        LeftOut::UsedByMaterial => Text::SpriteAtlasUsedByMaterial,
        LeftOut::Localized => Text::SpriteAtlasLocalized,
        LeftOut::OtherAtlas(file) => {
            return Text::SpriteAtlasOther
                .plain()
                .replace("{file}", atlas_name(file));
        }
    }
    .plain()
    .to_owned()
}

/// The rows of a Sprite Atlas file.
fn atlas_fields(ui: &mut egui::Ui, atlas: &mut SpriteAtlas, names: &BTreeMap<String, String>) {
    ui_kit::checkbox_row(ui, &mut atlas.folder, Text::SpriteAtlasFolder.plain())
        .on_hover_text(Text::SpriteAtlasFolderHint.plain());
    size_field(
        ui,
        Text::SpriteAtlasPadding,
        Text::SpriteAtlasPaddingHint,
        &SpriteAtlas::PADDINGS,
        &mut atlas.padding,
    );
    size_field(
        ui,
        Text::SpriteAtlasMaxSize,
        Text::SpriteAtlasMaxSizeHint,
        &SpriteAtlas::MAX_SIZES,
        &mut atlas.max_size,
    );
    ui_kit::section_title(ui, Text::SpriteAtlasTextures.plain());
    let mut removed = None;
    for id in &atlas.textures {
        let name = names.get(id).map_or(id.as_str(), String::as_str);
        ui.horizontal(|ui| {
            let tip = Text::SpriteAtlasRemove.plain().replace("{name}", name);
            if ui_kit::icon_button(ui, "×", &tip, None, false).clicked() {
                removed = Some(id.clone());
            }
            ui.add(egui::Label::new(name).truncate()).on_hover_text(id);
        });
    }
    if let Some(removed) = removed {
        atlas.textures.retain(|id| *id != removed);
    }
    ui_kit::property_row_with_label(ui, Text::SpriteAtlasAdd.plain(), |ui, label| {
        egui::ComboBox::from_id_salt("sprite_atlas_add")
            .width(ui.available_width())
            .truncate()
            .selected_text(Text::SpriteAtlasChoose.plain())
            .show_ui(ui, |ui| {
                for (id, name) in names {
                    if !atlas.textures.contains(id)
                        && ui.selectable_label(false, name).on_hover_text(id).clicked()
                    {
                        atlas.textures.push(id.clone());
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::SpriteAtlasAddHint.plain());
    });
}

fn size_field(ui: &mut egui::Ui, label: Text, hint: Text, choices: &[u32], value: &mut u32) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, field_label| {
        egui::ComboBox::from_id_salt(label.plain())
            .width(ui.available_width())
            .selected_text(format!("{value} px"))
            .show_ui(ui, |ui| {
                for choice in choices {
                    ui.selectable_value(value, *choice, format!("{choice} px"));
                }
            })
            .response
            .labelled_by(field_label)
            .on_hover_text(hint.plain());
    });
}

/// The page at the width of the Inspector, from a level small enough to
/// send to the graphics card at once.
fn show_page(ui: &mut egui::Ui, page: &Page) {
    const EDGE: u32 = 512;
    let key = egui::Id::unique("sprite_atlas_page").with(&page.id);
    let shown = ui.data(|data| data.get_temp::<egui::TextureHandle>(key));
    let shown = shown.unwrap_or_else(|| {
        let level = (page.texture.mips.iter())
            .find(|mip| mip.width.max(mip.height) <= EDGE)
            .expect("the last level is one pixel");
        let size = [level.width as usize, level.height as usize];
        let image = egui::ColorImage::from_rgba_unmultiplied(size, &level.bytes);
        let handle = ui
            .ctx()
            .load_texture(&page.id, image, egui::TextureOptions::LINEAR);
        ui.data_mut(|data| data.insert_temp(key, handle.clone()));
        handle
    });
    let [width, height] = [page.texture.width, page.texture.height].map(|edge| edge as f32);
    let wide = ui.available_width().min(EDGE as f32);
    let size = egui::vec2(wide, wide * height / width);
    ui.add(egui::Image::new((shown.id(), size)).bg_fill(ui.visuals().extreme_bg_color))
        .on_hover_text(Text::SpriteAtlasPageHint.plain());
}

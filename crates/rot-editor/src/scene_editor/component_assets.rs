//! File-backed Assets panel for the component workspace.
#[cfg(windows)]
use super::super::agent_panel::{AssetAttachment, SourceVerification};
#[cfg(any(target_os = "linux", windows))]
use super::super::agent_panel::{
    AssetAttachmentCategory, AssetAttachmentKey, AssetReference, MaterialAttachmentCatalog,
};
use super::super::asset_inspection::{import_issue_text, ImportIssue};
use super::super::asset_thumbnails::{Recipe, TextureRevisions, Thumbnails};
use super::super::assets_browser::asset_glyph;
use super::super::project_assets::AssetLabels;
use super::super::version_control::{FileStatus, Status as VersionControl};
use super::component_asset_labels::{LabelDraft, LabelNames, Query};
use super::{ComponentWorkspace, Geometry, Transform};
use crate::ui_kit::tokens::{SPACE_L, SPACE_XS};
use crate::workspace::Action;
use crate::{editor_theme, strings::Text};
use eframe::egui;
use rot_assets::{
    AnimationClipFile, AssetKind, AssetStateIdentity, AssetStatus, AssetStore, MaterialFile,
    MeshNormalPolicy, ModelInfo, ModelNode, PrefabFile, ProjectFileIssue, TextureRole,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[cfg(all(test, any(target_os = "linux", windows)))]
#[path = "component_assets/manual_script_tests.rs"]
mod manual_script_tests;

#[cfg(target_os = "linux")]
use super::super::project_assets::{split_asset_filename, FileAction, ScriptLocation};

#[cfg(windows)]
use super::super::project_assets::MoveRequest;
#[cfg(any(target_os = "linux", windows))]
use super::super::project_assets::{ScriptTemplate, TerrainEdit};
#[cfg(any(target_os = "linux", windows))]
use super::super::project_startup::ProjectDirectory;
#[cfg(windows)]
use super::material_create::ManualMaterialTarget;
#[cfg(any(target_os = "linux", windows))]
use super::script_create::ManualScriptTarget;

#[cfg(any(target_os = "linux", windows))]
#[path = "component_assets/file_dialog.rs"]
mod file_dialog;
#[cfg(any(target_os = "linux", windows))]
use file_dialog::{DialogAction, FileDialog};

#[cfg(any(target_os = "linux", windows))]
const SCRIPT_CREATION_ENTRIES: [(Text, ScriptTemplate); 3] = [
    (Text::AssetNewLuaScript, ScriptTemplate::Lua),
    (Text::AssetNewWalkController, ScriptTemplate::WalkController),
    (Text::AssetNewVisualScript, ScriptTemplate::Visual),
];

#[cfg(any(target_os = "linux", windows))]
pub(super) fn script_creation_items(ui: &mut egui::Ui, enabled: bool) -> Option<ScriptTemplate> {
    let mut choice = None;
    for (label, template) in SCRIPT_CREATION_ENTRIES {
        let item = ui.add_enabled(enabled, egui::Button::new(label.plain()));
        crate::scene_editor::mark_for_tutorial(ui, label.plain(), &item);
        if item.clicked() {
            choice = Some(template);
            ui.close();
        }
    }
    choice
}

#[cfg(any(target_os = "linux", windows))]
enum ContextAction {
    #[cfg(target_os = "linux")]
    File(FileAction),
    /// Create Terrain from this image.
    #[cfg(any(target_os = "linux", windows))]
    CreateTerrain(PathBuf),
    #[cfg(target_os = "linux")]
    Reveal(PathBuf),
    AttachToAgent(AssetAttachmentKey),
    #[cfg(target_os = "linux")]
    CreateFolder(PathBuf),
    #[cfg(target_os = "linux")]
    CreateAnimationClip(PathBuf),
    #[cfg(target_os = "linux")]
    CreateMaterialFunction(PathBuf),
    #[cfg(target_os = "linux")]
    CreatePhysicsMaterial(PathBuf),
    #[cfg(target_os = "linux")]
    CreateSpriteAtlas(PathBuf),
    #[cfg(target_os = "linux")]
    OpenScript {
        id: String,
        source: PathBuf,
    },
    /// Create Prefab Variant on a prefab: its asset ID and file.
    #[cfg(target_os = "linux")]
    CreatePrefabVariant {
        id: String,
        source: String,
    },
    #[cfg(target_os = "linux")]
    Rename(PathBuf),
    #[cfg(any(target_os = "linux", windows))]
    Move {
        id: String,
        source: PathBuf,
    },
    #[cfg(target_os = "linux")]
    Delete(PathBuf),
    #[cfg(any(target_os = "linux", windows))]
    FindUses {
        id: String,
        source: String,
    },
    /// Apply Import Scripts to one asset, or to the selected ones.
    #[cfg(any(target_os = "linux", windows))]
    ApplyImportScripts(Option<String>),
    /// Apply Import Scripts to a folder and the folders in it.
    #[cfg(any(target_os = "linux", windows))]
    ApplyImportScriptsTo(PathBuf),
}

const SEARCH: &str = "v23_asset_search";
const ASSET_TYPES: [Text; 9] = [
    Text::Mesh,
    Text::AssetTypeTexture,
    Text::ComponentMaterial,
    Text::AssetTypeSound,
    Text::ComponentScript,
    Text::Model,
    Text::Prefab,
    Text::AnimationClip,
    Text::AssetImportSettings,
];

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, PartialEq, Eq)]
enum SourceRestore {
    Candidate,
    CacheUnavailable,
    SidecarInvalid,
}

#[cfg(target_os = "linux")]
impl SourceRestore {
    fn guidance(self) -> Text {
        match self {
            Self::Candidate => Text::AssetRestoreMissingGuide,
            Self::CacheUnavailable => Text::AssetRestoreCacheUnavailable,
            Self::SidecarInvalid => Text::AssetRestoreSidecarInvalid,
        }
    }
}

struct AssetRow {
    id: String,
    source: String,
    label: String,
    searchable: String,
    folder: PathBuf,
    kind: &'static str,
    settings: Option<&'static str>,
    can_import_roughness: bool,
    #[cfg(target_os = "linux")]
    failed_base_color: Option<String>,
    #[cfg(target_os = "linux")]
    source_restore: Option<SourceRestore>,
    model: bool,
    /// A material instance whose parent is missing or broken: it still
    /// opens, to choose another parent.
    broken_instance: bool,
    registered: bool,
    #[cfg(any(target_os = "linux", windows))]
    store_entry: bool,
    status: AssetStatus,
    diagnostic: Option<Arc<str>>,
    last_good_available: bool,
    warnings: Vec<String>,
    details: String,
    thumbnail: Option<Recipe>,
    vcs: Option<FileStatus>,
}

impl AssetRow {
    fn new(id: &str, source: &str, kind: &'static str, status: AssetStatus) -> Self {
        let path = Path::new(source);
        Self {
            id: id.to_owned(),
            source: source.to_owned(),
            label: path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(id)
                .into(),
            searchable: format!("{source} {id} {kind}").to_lowercase(),
            folder: path.parent().unwrap_or(Path::new("")).to_owned(),
            kind,
            settings: None,
            can_import_roughness: false,
            #[cfg(target_os = "linux")]
            failed_base_color: None,
            #[cfg(target_os = "linux")]
            source_restore: None,
            model: false,
            broken_instance: false,
            registered: true,
            #[cfg(any(target_os = "linux", windows))]
            store_entry: false,
            status,
            diagnostic: None,
            last_good_available: false,
            warnings: Vec::new(),
            details: String::new(),
            thumbnail: None,
            vcs: None,
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    fn agent_attachment_category(&self) -> Option<AssetAttachmentCategory> {
        if self.registered
            && self.kind == "Material"
            && self.status == AssetStatus::Ready
            && !self.broken_instance
        {
            return Some(AssetAttachmentCategory::Material);
        }
        let prefab = self.registered && self.kind == "Prefab";
        let animation_clip = self.registered
            && self.kind == ANIMATION_CLIP_KIND
            && self.status == AssetStatus::Ready
            && self.source.ends_with(rot_assets::ANIMATION_CLIP_EXTENSION);
        #[cfg(windows)]
        return if self.status != AssetStatus::Ready {
            None
        } else if self.store_entry {
            Some(AssetAttachmentCategory::Imported)
        } else if prefab {
            Some(AssetAttachmentCategory::Prefab)
        } else {
            animation_clip.then_some(AssetAttachmentCategory::AnimationClip)
        };
        #[cfg(target_os = "linux")]
        if self.store_entry {
            Some(AssetAttachmentCategory::Imported)
        } else if self.model {
            Some(AssetAttachmentCategory::Model)
        } else if prefab {
            Some(AssetAttachmentCategory::Prefab)
        } else {
            animation_clip.then_some(AssetAttachmentCategory::AnimationClip)
        }
    }

    #[cfg(target_os = "linux")]
    fn model_with_clips<'a>(&self, assets: Option<&'a AssetStore>) -> Option<&'a ModelInfo> {
        if !self.model {
            return None;
        }
        assets?
            .model(&self.id)
            .filter(|model| model.source == self.source && !model.clips.is_empty())
    }

    /// The tooltip: kind, import status, source and any Git status.
    fn details_text(&self) -> String {
        let mut details = format!("{} · {}\n{}", self.kind, self.status_label(), self.source);
        if let Some(vcs) = self.vcs {
            details.push('\n');
            details.push_str(&vcs.tooltip());
        }
        details
    }

    fn can_place(&self, meshes: &rot_app::MeshMap) -> bool {
        self.model
            || self.kind == "Prefab" && self.status == AssetStatus::Ready
            || self.kind == "Mesh" && meshes.contains_key(&self.id)
    }

    fn status_label(&self) -> &'static str {
        match self.status {
            AssetStatus::Ready => Text::AssetReady.plain(),
            AssetStatus::Invalid => Text::AssetInvalid.plain(),
            AssetStatus::Missing => Text::AssetMissing.plain(),
        }
    }
}

pub(in crate::scene_editor) struct AssetDrag {
    id: String,
    catalog: AssetStateIdentity,
    prefab: bool,
    material: bool,
}

impl AssetDrag {
    #[cfg(test)]
    pub(in crate::scene_editor) fn for_test(
        id: &str,
        store: &rot_assets::AssetStore,
        prefab: bool,
    ) -> Self {
        Self {
            id: id.to_owned(),
            catalog: store.state_identity(),
            prefab,
            material: false,
        }
    }

    pub(in crate::scene_editor) fn released(
        ui: &egui::Ui,
        target: &egui::Response,
    ) -> Option<std::sync::Arc<Self>> {
        // egui consumes any payload on release, including the wrong type.
        target.dnd_hover_payload::<Self>()?;
        ui.painter().rect_stroke(
            target.rect,
            3.0,
            egui::Stroke::new(1.0, editor_theme::colors(ui).accent),
            egui::StrokeKind::Inside,
        );
        target.dnd_release_payload()
    }

    pub(in crate::scene_editor) fn reference_id(
        &self,
        assets: Option<&rot_assets::AssetStore>,
        kind: super::component_declared_properties::ReferenceKind,
    ) -> Option<&str> {
        use super::component_declared_properties::ReferenceKind;
        let store = assets.filter(|store| store.matches_identity(&self.catalog))?;
        let matches = match kind {
            ReferenceKind::Prefab => self.prefab,
            ReferenceKind::Asset => true,
            ReferenceKind::Sound => store
                .asset_info(&self.id)
                .is_some_and(|info| info.kind == AssetKind::Sound),
            ReferenceKind::Object | ReferenceKind::Scene => false,
        };
        matches.then_some(self.id.as_str())
    }

    pub(in crate::scene_editor) fn geometry(
        &self,
        assets: Option<&rot_assets::AssetStore>,
        meshes: &rot_app::MeshMap,
    ) -> Option<Geometry> {
        (assets.is_some_and(|store| store.matches_identity(&self.catalog))
            && meshes.contains_key(&self.id))
        .then(|| Geometry::Imported {
            asset: self.id.clone(),
        })
    }

    pub(in crate::scene_editor) fn material(
        &self,
        assets: Option<&rot_assets::AssetStore>,
        material_files: &BTreeMap<String, MaterialFile>,
    ) -> Option<String> {
        (self.material
            && assets.is_some_and(|store| store.matches_identity(&self.catalog))
            && material_files.contains_key(&self.id))
        .then(|| self.id.clone())
    }
}

/// The asset whose tile has the keyboard. The file is kept too, as two rows
/// can share an ID.
struct FocusedTile {
    widget: egui::Id,
    id: String,
    source: String,
}

/// Assets selected together.
#[derive(Default)]
struct Selection {
    primary: Option<String>,
    several: BTreeSet<String>,
    anchor: Option<String>,
}

pub(in crate::scene_editor) struct Browser {
    pub(super) open: bool,
    pub(super) focus_search: bool,
    /// The primary asset: the one everything about a single asset reads.
    pub(super) selected: Option<String>,
    /// Every selected asset when there are several, `selected` among them.
    several: BTreeSet<String>,
    /// Where a Shift click starts its range.
    anchor: Option<String>,
    /// The selection a click asks for, until the pane accepts it.
    clicked: Option<Selection>,
    /// The pane was drawn in the last frame.
    shown: bool,
    /// The tile with the keyboard, kept while a menu, the palette or a
    /// dialog opened from there has it.
    focused_tile: Option<FocusedTile>,
    /// The tile that gets the keyboard back when its file dialog closes.
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
    return_to_tile: Option<String>,
    /// The shortcuts of Rename, Duplicate and Delete, for the menus.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(super) file_shortcuts: [String; 3],
    reveal_focus: Option<String>,
    edit_material: Option<String>,
    pub(super) open_prefab: Option<String>,
    /// A Prefab Variant to create: the base's asset ID and the typed name.
    pub(super) create_variant: Option<(String, String)>,
    /// The asset ID and file of a Visual Script to open in its editor.
    edit_visual_script: Option<(String, String)>,
    pub(super) issues: BTreeMap<String, ImportIssue>,
    size: f32,
    folder: PathBuf,
    query: String,
    type_filter: Option<Text>,
    /// Each asset's labels, and the labels in use.
    pub(super) labels: AssetLabels,
    pub(super) label_names: LabelNames,
    /// The label the filter shows, as labels compare.
    pub(super) label_filter: Option<String>,
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
    pub(super) label_draft: LabelDraft,
    /// The project's addresses, and the one being typed.
    pub(super) addresses: crate::scene_editor::project_assets::AssetAddresses,
    #[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
    pub(super) address_draft: super::component_asset_address::AddressDraft,
    pub(super) catalog: Option<AssetStateIdentity>,
    folders: Vec<PathBuf>,
    #[cfg(windows)]
    pub(super) folder_ids: Arc<BTreeMap<PathBuf, [u64; 3]>>,
    #[cfg(target_os = "linux")]
    move_folders: Vec<PathBuf>,
    rows: Vec<AssetRow>,
    by_id: HashMap<String, usize>,
    /// ID-only selection cannot distinguish shared IDs across attachment categories.
    #[cfg(any(target_os = "linux", windows))]
    ambiguous_agent_assets: BTreeSet<String>,
    model_mesh_labels: HashMap<String, String>,
    visible: Vec<usize>,
    thumbnails: Thumbnails,
    #[cfg(any(target_os = "linux", windows))]
    context_action: Option<ContextAction>,
    /// Whether the menus offer Apply Import Scripts, set before each frame.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) import_scripts: super::component_asset_scripts::Offer,
    #[cfg(any(target_os = "linux", windows))]
    creation_choice: Option<(AssetStateIdentity, FileDialog)>,
    #[cfg(any(target_os = "linux", windows))]
    file_dialog: Option<(AssetStateIdentity, FileDialog)>,
    #[cfg(any(target_os = "linux", windows))]
    focus_file_name: bool,
    version_control: Option<Arc<VersionControl>>,
    /// The Find Uses search, also shown by the Delete dialog.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) project_uses: Option<super::component_project_uses::Search>,
    /// The selected texture's Build Format and Build Size.
    pub(super) texture_cost: Option<super::component_texture_settings::CostCache>,
    /// Animation Clip and Timeline files as (asset ID, file), listed as rows.
    clips: Vec<(String, String)>,
}

/// The row kind of an Animation Clip file.
pub(super) const ANIMATION_CLIP_KIND: &str = "Animation Clip";
/// The row kind of a Timeline file.
pub(super) const TIMELINE_FILE_KIND: &str = "Timeline";
/// The row kind of a Material Function file.
pub(super) const MATERIAL_FUNCTION_KIND: &str = "Material Function";
/// The row kind of a Physics Material file.
pub(super) const PHYSICS_MATERIAL_KIND: &str = "Physics Material";
/// The row kind of a Sprite Atlas file.
pub(super) const SPRITE_ATLAS_KIND: &str = "Sprite Atlas";

/// The row kind of a keyed-motion or function file by its ending.
fn motion_kind(source: &str) -> &'static str {
    if source.ends_with(rot_assets::TIMELINE_FILE_EXTENSION) {
        TIMELINE_FILE_KIND
    } else if source.ends_with(rot_assets::MATERIAL_FUNCTION_EXTENSION) {
        MATERIAL_FUNCTION_KIND
    } else if source.ends_with(rot_assets::PHYSICS_MATERIAL_EXTENSION) {
        PHYSICS_MATERIAL_KIND
    } else if source.ends_with(rot_assets::SPRITE_ATLAS_EXTENSION) {
        SPRITE_ATLAS_KIND
    } else {
        ANIMATION_CLIP_KIND
    }
}

/// Whether `source` is listed from the clips list: an Animation Clip,
/// Timeline, Material Function, Physics Material or Sprite Atlas file.
fn listed_with_clips(source: &str) -> bool {
    source.ends_with(rot_assets::ANIMATION_CLIP_EXTENSION)
        || source.ends_with(rot_assets::TIMELINE_FILE_EXTENSION)
        || source.ends_with(rot_assets::MATERIAL_FUNCTION_EXTENSION)
        || source.ends_with(rot_assets::PHYSICS_MATERIAL_EXTENSION)
        || source.ends_with(rot_assets::SPRITE_ATLAS_EXTENSION)
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            open: false,
            focus_search: false,
            selected: None,
            several: BTreeSet::new(),
            anchor: None,
            clicked: None,
            shown: false,
            focused_tile: None,
            return_to_tile: None,
            file_shortcuts: Default::default(),
            reveal_focus: None,
            edit_material: None,
            open_prefab: None,
            create_variant: None,
            edit_visual_script: None,
            issues: BTreeMap::new(),
            size: 64.0,
            folder: "Assets".into(),
            query: String::new(),
            type_filter: None,
            labels: AssetLabels::default(),
            label_names: LabelNames::new(),
            label_filter: None,
            label_draft: LabelDraft::default(),
            addresses: Default::default(),
            address_draft: Default::default(),
            catalog: None,
            folders: vec![PathBuf::new(), "Assets".into()],
            #[cfg(windows)]
            folder_ids: Arc::default(),
            #[cfg(target_os = "linux")]
            move_folders: Vec::new(),
            rows: Vec::new(),
            by_id: HashMap::new(),
            #[cfg(any(target_os = "linux", windows))]
            ambiguous_agent_assets: BTreeSet::new(),
            model_mesh_labels: HashMap::new(),
            visible: Vec::new(),
            thumbnails: Thumbnails::default(),
            #[cfg(any(target_os = "linux", windows))]
            context_action: None,
            #[cfg(any(target_os = "linux", windows))]
            import_scripts: None,
            #[cfg(any(target_os = "linux", windows))]
            creation_choice: None,
            #[cfg(any(target_os = "linux", windows))]
            file_dialog: None,
            #[cfg(any(target_os = "linux", windows))]
            focus_file_name: false,
            version_control: None,
            #[cfg(any(target_os = "linux", windows))]
            project_uses: None,
            texture_cost: None,
            clips: Vec::new(),
        }
    }
}

impl Browser {
    /// Take the clip files of the next refresh.
    pub(super) fn set_clips(&mut self, clips: &[AnimationClipFile]) {
        self.clips = clips
            .iter()
            .map(|clip| (clip.id.clone(), clip.source.clone()))
            .collect();
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn ambiguous_search_id(&self, id: &str) -> bool {
        self.ambiguous_agent_assets.contains(id)
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn matches_search_row(&self, id: &str, source: &str) -> bool {
        self.registered_status(id, source)
            .is_some_and(|status| *status != AssetStatus::Missing)
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn registered_status(&self, id: &str, source: &str) -> Option<&AssetStatus> {
        self.by_id
            .get(id)
            .and_then(|index| self.rows.get(*index))
            .filter(|row| row.registered && row.source == source && row.id == id)
            .map(|row| &row.status)
    }

    /// The asset ID of the row for `source`, if one is listed.
    pub(super) fn row_id_for(&self, source: &str) -> Option<String> {
        self.rows
            .iter()
            .find(|row| row.source == source)
            .map(|row| row.id.clone())
    }

    /// The project path of the listed row with asset ID `id`.
    pub(super) fn row_source_for(&self, id: &str) -> Option<String> {
        self.rows
            .iter()
            .find(|row| row.id == id)
            .map(|row| row.source.clone())
    }

    /// Marks rows changed in Git; `None` clears the marks.
    pub(super) fn set_version_control(&mut self, status: Option<Arc<VersionControl>>) {
        self.version_control = status;
        for row in &mut self.rows {
            row.vcs = self
                .version_control
                .as_ref()
                .and_then(|status| status.asset(&row.source));
            row.details = row.details_text();
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn import_folder(&self) -> PathBuf {
        if self.folder.starts_with("Assets") {
            self.folder.clone()
        } else {
            "Assets".into()
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn open_new_folder(&mut self) {
        self.open = true;
        self.start_file_dialog(FileDialog::Folder {
            parent: self.import_folder(),
            name: String::new(),
        });
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn queue_new_script(
        &mut self,
        project: &ProjectDirectory,
        parent: PathBuf,
        template: ScriptTemplate,
    ) {
        if let Some(catalog) = self.catalog.clone() {
            self.creation_choice = Some((
                catalog,
                FileDialog::Script {
                    name: String::new(),
                    target: ManualScriptTarget {
                        project: project.clone(),
                        parent,
                        template,
                    },
                },
            ));
        }
    }

    /// Create → Animation Clip: a name dialog for an empty clip file.
    #[cfg(target_os = "linux")]
    pub(super) fn open_new_animation_clip(&mut self, parent: PathBuf) {
        self.open = true;
        self.start_file_dialog(FileDialog::AnimationClip {
            parent,
            name: String::new(),
        });
    }

    /// Create → Material Function: a name dialog for an empty function file.
    #[cfg(target_os = "linux")]
    pub(super) fn open_new_material_function(&mut self, parent: PathBuf) {
        self.open = true;
        self.start_file_dialog(FileDialog::MaterialFunction {
            parent,
            name: String::new(),
        });
    }

    /// Create → Physics Material: a name dialog for a new file with the
    /// plain Collider values.
    #[cfg(target_os = "linux")]
    pub(super) fn open_new_physics_material(&mut self, parent: PathBuf) {
        self.open = true;
        self.start_file_dialog(FileDialog::PhysicsMaterial {
            parent,
            name: String::new(),
        });
    }

    /// Create → Sprite Atlas: a name dialog for a new, empty file.
    #[cfg(target_os = "linux")]
    pub(super) fn open_new_sprite_atlas(&mut self, parent: PathBuf) {
        self.open = true;
        self.start_file_dialog(FileDialog::SpriteAtlas {
            parent,
            name: String::new(),
        });
    }

    /// The selected image, when a terrain can be made from it.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn terrain_image(&self) -> Option<PathBuf> {
        self.single()?;
        let row = &self.rows[*self.by_id.get(self.selected.as_ref()?)?];
        row.can_import_roughness.then(|| PathBuf::from(&row.source))
    }

    /// Queue Create Terrain for an image, as its context menu does.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn create_terrain(&mut self, image: PathBuf) {
        self.open = true;
        self.context_action = Some(ContextAction::CreateTerrain(image));
    }

    pub(super) fn take_edit_material(&mut self) -> Option<String> {
        self.edit_material.take()
    }

    /// A Material row by asset ID: its status and the reason it shows.
    #[cfg(test)]
    pub(in crate::scene_editor) fn material_row(
        &self,
        id: &str,
    ) -> Option<(AssetStatus, Option<String>)> {
        self.rows
            .iter()
            .find(|row| row.kind == "Material" && row.id == id)
            .map(|row| {
                (
                    row.status.clone(),
                    row.diagnostic.as_deref().map(str::to_owned),
                )
            })
    }

    pub(super) fn take_edit_visual_script(&mut self) -> Option<(String, String)> {
        self.edit_visual_script.take()
    }

    pub(super) fn file_dialog_open(&self) -> bool {
        #[cfg(any(target_os = "linux", windows))]
        return self.file_dialog.is_some()
            || self.creation_choice.is_some()
            || self
                .project_uses
                .as_ref()
                .is_some_and(|search| search.window);
        #[cfg(not(any(target_os = "linux", windows)))]
        false
    }

    pub(super) fn cancel_file_operations(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        {
            self.context_action = None;
            self.creation_choice = None;
            self.file_dialog = None;
            self.project_uses = None;
            self.return_to_tile = None;
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn source_restore_status(&self, id: &str) -> Option<(&'static str, Text)> {
        let row = &self.rows[*self.by_id.get(id)?];
        let status = row.source_restore?;
        Some((
            if status == SourceRestore::Candidate {
                "candidate"
            } else {
                "unavailable"
            },
            status.guidance(),
        ))
    }

    pub(super) fn refresh(
        &mut self,
        assets: &rot_assets::AssetStore,
        folders: Vec<PathBuf>,
        issues: &[ProjectFileIssue],
        prefabs: &[PrefabFile],
        materials: &[MaterialFile],
    ) {
        self.thumbnails.refresh(assets);
        let selected_index = self
            .selected
            .as_ref()
            .and_then(|id| self.by_id.get(id))
            .copied();
        let preserve_selection =
            selected_index.is_some_and(|index| self.visible.binary_search(&index).is_err());
        let selected_source = selected_index
            .map(|index| &self.rows[index])
            .filter(|row| !row.registered)
            .map(|row| (row.source.clone(), row.kind));
        let project_prefix = format!("{}{}", assets.root().display(), std::path::MAIN_SEPARATOR);
        let diagnostic = |text: &str| -> Arc<str> {
            if text.contains(&project_prefix) {
                text.replace(&project_prefix, "").into()
            } else {
                text.into()
            }
        };
        self.catalog = Some(assets.state_identity());
        let previous_rows = std::mem::take(&mut self.rows);
        let previous_preview = |id: &str| {
            previous_rows
                .get(*self.by_id.get(id)?)
                .and_then(|row| row.thumbnail.as_ref())
        };
        self.rows.reserve(previous_rows.len());
        for info in assets.infos() {
            let kind = match info.kind {
                AssetKind::Mesh => "Mesh",
                AssetKind::Texture => "Texture",
                AssetKind::Sound => "Sound",
                AssetKind::Script if rot_assets::visual_script::is_visual_script(&info.source) => {
                    Text::AssetVisualScript.plain()
                }
                AssetKind::Script => Text::ComponentScript.plain(),
            };
            let mut row = AssetRow::new(&info.id, &info.source, kind, info.status.clone());
            #[cfg(any(target_os = "linux", windows))]
            {
                row.store_entry = true;
            }
            row.thumbnail = Recipe::asset(assets, info);
            row.diagnostic = info.diagnostic.as_deref().map(diagnostic);
            row.settings = match (info.mesh_normal_policy, info.texture_role) {
                (Some(MeshNormalPolicy::Flat), _) => Some(Text::AssetNormalsFlat.plain()),
                (Some(MeshNormalPolicy::AuthoredWhenComplete), _) => {
                    Some(Text::AssetNormalsFromFile.plain())
                }
                (_, Some(role)) => Some(texture_role_label(&info.source, role)),
                _ => None,
            };
            self.rows.push(row);
        }
        self.model_mesh_labels.clear();
        let revisions = TextureRevisions::new(assets);
        for model in assets.models() {
            let mut row = AssetRow::new(&model.id, &model.source, "Model", AssetStatus::Ready);
            row.thumbnail = Recipe::model(&revisions, model, previous_preview(&model.id));
            row.model = true;
            row.warnings.clone_from(&model.warnings);
            for (path, node) in &model.nodes {
                if let Some(id) = &node.mesh_id {
                    let label = model_mesh_label(&row.label, model, path, node);
                    for (index, lod) in node.lod_mesh_ids.iter().enumerate() {
                        self.model_mesh_labels.insert(
                            lod.clone(),
                            format!("{label} · {} {}", Text::MeshLodLevel.plain(), index + 1),
                        );
                    }
                    self.model_mesh_labels.insert(id.clone(), label);
                }
            }
            self.rows.push(row);
        }
        self.rows.extend(
            prefabs.iter().map(|prefab| {
                AssetRow::new(&prefab.id, &prefab.source, "Prefab", AssetStatus::Ready)
            }),
        );
        let mut library = rot_scene::MaterialLibrary::default();
        for material in materials {
            library.insert(
                &material.id,
                &material.source,
                &material.bytes,
                Some(&material.hash),
            );
        }
        let mut resolved = library.resolve_all();
        self.rows.extend(materials.iter().map(|material| {
            let mut row = AssetRow::new(
                &material.id,
                &material.source,
                "Material",
                AssetStatus::Ready,
            );
            match resolved.remove(&material.id) {
                Some(Ok(resolved)) => {
                    row.thumbnail = Recipe::resolved_material(
                        &revisions,
                        &material.id,
                        &resolved.hash,
                        previous_preview(&material.id),
                        || Some(resolved.material),
                    );
                }
                Some(Err(_)) => row.broken_instance = true,
                None => {}
            }
            row
        }));
        self.rows.extend(self.clips.iter().map(|(id, source)| {
            AssetRow::new(id, source, motion_kind(source), AssetStatus::Ready)
        }));
        drop(previous_rows);
        self.issues.clear();
        // Keep a summary per file, but apply each failure to the affected
        // import. One image or sound can have several independent rows.
        let mut failures = HashMap::new();
        for issue in issues {
            let entry = self
                .issues
                .entry(issue.path.clone())
                .or_insert(ImportIssue {
                    reserved_sound_settings: Vec::new(),
                    status: issue.status.clone(),
                    asset_id: issue.asset_id.clone(),
                    last_good_available: false,
                    diagnostic: None,
                });
            if let Some(settings) = issue.sound_settings {
                entry.reserved_sound_settings.push(settings);
            }
            let detail = diagnostic(&issue.message);
            let key = (issue.path.as_str(), issue.asset_id.as_deref());
            let failure = failures
                .entry(key)
                .or_insert((&issue.status, detail.clone()));
            if detail < failure.1 {
                *failure = (&issue.status, detail.clone());
            }
            if entry
                .diagnostic
                .as_ref()
                .is_none_or(|previous| detail < *previous)
            {
                entry.asset_id.clone_from(&issue.asset_id);
                entry.status = issue.status.clone();
                entry.diagnostic = Some(detail);
            }
        }
        if !failures.is_empty() {
            for row in self
                .rows
                .iter_mut()
                .filter(|row| row.status == AssetStatus::Ready)
            {
                let source = row.source.as_str();
                if let Some((status, detail)) = failures
                    .get(&(source, Some(row.id.as_str())))
                    .or_else(|| failures.get(&(source, None)))
                {
                    row.status = (*status).clone();
                    row.diagnostic = Some(detail.clone());
                }
            }
        }
        for row in &mut self.rows {
            #[cfg(target_os = "linux")]
            {
                row.source_restore =
                    assets
                        .missing_source_restore_available(&row.id)
                        .map(|cached| {
                            if !cached {
                                SourceRestore::CacheUnavailable
                            } else if self
                                .issues
                                .get(&format!("{}.rotmeta", row.source))
                                .is_some_and(|issue| issue.status == AssetStatus::Invalid)
                            {
                                SourceRestore::SidecarInvalid
                            } else {
                                SourceRestore::Candidate
                            }
                        });
            }
            if row.status != AssetStatus::Ready {
                // A model is registered in an open store only while its accepted
                // GLB payload is loaded. Other assets can have metadata alone.
                row.last_good_available = row.model
                    || assets.mesh(&row.id).is_some()
                    || assets.texture(&row.id).is_some()
                    || assets.sound(&row.id).is_some()
                    || assets.script(&row.id).is_some();
                let issue = self
                    .issues
                    .entry(row.source.clone())
                    .or_insert(ImportIssue {
                        reserved_sound_settings: Vec::new(),
                        status: row.status.clone(),
                        asset_id: None,
                        last_good_available: false,
                        diagnostic: row.diagnostic.clone(),
                    });
                // Separate interpretations share a source. If one is
                // unavailable, report that representation before the others.
                if issue.asset_id.as_deref().is_some_and(|id| id == row.id) {
                    issue.last_good_available = row.last_good_available;
                } else if issue.asset_id.is_none()
                    || issue.last_good_available && !row.last_good_available
                {
                    issue.asset_id = Some(row.id.clone());
                    issue.status = row.status.clone();
                    issue.last_good_available = row.last_good_available;
                    issue.diagnostic.clone_from(&row.diagnostic);
                }
            }
        }
        let known_sources: BTreeSet<_> = self.rows.iter().map(|row| row.source.clone()).collect();
        let known_ids: BTreeSet<_> = self.rows.iter().map(|row| row.id.clone()).collect();
        let failed_texture_roles: BTreeMap<_, _> = issues
            .iter()
            .filter_map(|issue| issue.asset_id.as_deref().zip(issue.texture_role))
            .collect();
        #[cfg(target_os = "linux")]
        let ready_roughness: BTreeSet<_> = self
            .rows
            .iter()
            .filter(|row| {
                row.status == AssetStatus::Ready
                    && row.settings == Some(Text::RoughnessMapLinear.plain())
            })
            .map(|row| row.source.clone())
            .collect();
        self.rows
            .extend(self.issues.iter().filter_map(|(source, issue)| {
                let represented = issue.asset_id.as_deref().map_or_else(
                    || known_sources.contains(source),
                    |id| known_ids.contains(id),
                );
                if represented {
                    return None;
                }
                let kind = if listed_with_clips(source) {
                    motion_kind(source)
                } else if source.ends_with(rot_assets::MATERIAL_EXTENSION) {
                    "Material"
                } else if rot_assets::TextureSourceFormat::from_path(Path::new(source)).is_some() {
                    "Texture"
                } else {
                    match Path::new(source).extension()?.to_str()? {
                        "obj" | "terrain" | "rig2d" => "Mesh",
                        "wav" | "ogg" | "mp3" | "flac" => "Sound",
                        "lua" => Text::ComponentScript.plain(),
                        "vscript" => Text::AssetVisualScript.plain(),
                        "glb" | "fbx" => "Model",
                        "prefab" => "Prefab",
                        "rotmeta" => Text::AssetImportSettings.plain(),
                        _ => return None,
                    }
                };
                let mut row = AssetRow::new(source, source, kind, issue.status.clone());
                row.registered = false;
                row.settings = issue
                    .asset_id
                    .as_deref()
                    .and_then(|id| failed_texture_roles.get(id))
                    .map(|&role| texture_role_label(source, role));
                row.diagnostic.clone_from(&issue.diagnostic);
                #[cfg(target_os = "linux")]
                if row.settings == Some(Text::BaseColorSrgb.plain())
                    && row.status == AssetStatus::Invalid
                    && ready_roughness.contains(source)
                {
                    row.failed_base_color.clone_from(&issue.asset_id);
                }
                Some(row)
            }));
        // A reserved sidecar ID can identify a native issue row, but MCP
        // reports an asset ID only after an interpretation is registered.
        for issue in self.issues.values_mut() {
            if issue
                .asset_id
                .as_deref()
                .is_some_and(|id| !known_ids.contains(id))
            {
                issue.asset_id = None;
            }
        }
        self.rows
            .sort_by(|left, right| left.searchable.cmp(&right.searchable));
        #[cfg(target_os = "linux")]
        {
            self.move_folders = folders
                .iter()
                .filter(|folder| folder.starts_with("Assets") && folder.to_str().is_some())
                .cloned()
                .collect();
        }
        let mut folders: BTreeSet<_> = folders.into_iter().collect();
        folders.extend([PathBuf::new(), "Assets".into()]);
        let mut names = HashMap::new();
        let roughness_sources: BTreeSet<_> = assets
            .infos()
            .filter(|info| info.texture_role == Some(TextureRole::Roughness))
            .map(|info| info.source.as_str())
            .collect();
        self.by_id.clear();
        #[cfg(any(target_os = "linux", windows))]
        self.ambiguous_agent_assets.clear();
        for (index, row) in self.rows.iter().enumerate() {
            let _previous = self.by_id.insert(row.id.clone(), index);
            #[cfg(any(target_os = "linux", windows))]
            if _previous.is_some_and(|previous| {
                [row, &self.rows[previous]].into_iter().any(|candidate| {
                    candidate.model
                        || candidate.registered
                            && matches!(candidate.kind, "Prefab" | "Material" | ANIMATION_CLIP_KIND)
                })
            }) {
                self.ambiguous_agent_assets.insert(row.id.clone());
            }
            folders.extend(row.folder.ancestors().map(Path::to_path_buf));
            *names.entry(row.source.clone()).or_insert(0) += 1;
        }
        for row in &mut self.rows {
            row.vcs = self
                .version_control
                .as_ref()
                .and_then(|status| status.asset(&row.source));
            row.details = row.details_text();
            row.can_import_roughness = matches!(
                rot_assets::TextureSourceFormat::from_path(Path::new(&row.source)),
                Some(
                    rot_assets::TextureSourceFormat::Png
                        | rot_assets::TextureSourceFormat::Jpeg
                        | rot_assets::TextureSourceFormat::Tga
                )
            ) && Path::new(&row.source).starts_with("Assets")
                && row.status != AssetStatus::Missing
                && !roughness_sources.contains(row.source.as_str());
            if row.settings == Some(Text::RoughnessMapLinear.plain()) {
                row.label = format!("Roughness · {}", row.label);
            } else if names[&row.source] > 1 {
                if row.settings == Some(Text::BaseColorSrgb.plain()) {
                    row.label = format!("Base Color · {}", row.label);
                } else {
                    row.label = format!("{} · {}", row.label, row.settings.unwrap_or(&row.id));
                }
            }
        }
        self.folders = folders.into_iter().collect();
        while !self.folders.contains(&self.folder) {
            self.folder.pop();
        }
        if self
            .selected
            .as_ref()
            .is_some_and(|id| !self.by_id.contains_key(id))
        {
            self.selected = selected_source.and_then(|(source, kind)| {
                let mut replacements = self
                    .rows
                    .iter()
                    .filter(|row| row.source == source && row.kind == kind);
                let candidate = replacements.next()?;
                (replacements.next().is_none()).then(|| candidate.id.clone())
            });
        }
        self.filter_with_selection(preserve_selection);
    }

    /// The files Assets shows, in order.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn visible_sources(&self) -> Vec<String> {
        self.visible
            .iter()
            .map(|&index| self.rows[index].source.clone())
            .collect()
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn search_for(&mut self, text: &str) {
        self.query = text.to_owned();
        self.filter();
    }

    /// The search field and the Label filter together.
    fn search(&self) -> Query {
        Query::parse(&self.query).with_filter(self.label_filter.as_deref())
    }

    pub(super) fn selected_ids(&self) -> Vec<String> {
        if !self.has_several() {
            return self.selected.iter().cloned().collect();
        }
        // In the order the pane lists them.
        let mut rows: Vec<_> = self
            .several
            .iter()
            .filter_map(|id| self.by_id.get(id).copied())
            .collect();
        rows.sort_unstable();
        rows.into_iter()
            .map(|index| self.rows[index].id.clone())
            .collect()
    }

    /// The kinds of the assets in `ids`, and how many there are of each.
    pub(super) fn kinds_of(&self, ids: &[String]) -> Vec<(&'static str, usize)> {
        let mut kinds = BTreeMap::new();
        for id in ids {
            if let Some(&index) = self.by_id.get(id) {
                *kinds.entry(self.rows[index].kind).or_insert(0) += 1;
            }
        }
        kinds.into_iter().collect()
    }

    /// Whether every asset in `ids` has a settings file to keep labels in.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn can_label(&self, ids: &[String]) -> bool {
        ids.iter().all(|id| {
            self.by_id.get(id).is_some_and(|&index| {
                let row = &self.rows[index];
                row.registered
                    && row.status != AssetStatus::Missing
                    && row.source.starts_with("Assets/")
                    && !self.ambiguous_agent_assets.contains(id)
            })
        })
    }

    fn filter(&mut self) {
        self.filter_with_selection(false);
    }

    fn filter_with_selection(&mut self, preserve_selection: bool) {
        let query = self.search();
        self.visible = self
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                self.type_filter.is_none_or(|kind| {
                    row.kind == kind.plain()
                        || kind == Text::ComponentScript && is_script_row(row.kind)
                }) && if query.is_empty() {
                    row.folder == self.folder
                } else {
                    query.matches(&row.searchable, self.labels_of(&row.id))
                }
            })
            .map(|(index, _)| index)
            .collect();
        if self.selected.as_ref().is_some_and(|id| {
            self.by_id.get(id).is_none_or(|index| {
                !preserve_selection && self.visible.binary_search(index).is_err()
            })
        }) {
            self.selected = None;
        }
        let mut several = std::mem::take(&mut self.several);
        several.retain(|id| {
            self.by_id.get(id).is_some_and(|index| {
                preserve_selection || self.visible.binary_search(index).is_ok()
            })
        });
        self.several = several;
        self.settle_selection();
    }

    /// `selected` can be set from outside, to another asset or to none: the
    /// others are then no longer selected.
    fn settle_selection(&mut self) {
        if self.several.len() < 2
            || self
                .selected
                .as_ref()
                .is_none_or(|id| !self.several.contains(id))
        {
            self.several.clear();
        }
    }

    /// Select one asset and nothing else.
    pub(super) fn select_only(&mut self, id: String) {
        self.several.clear();
        self.anchor = Some(id.clone());
        self.selected = Some(id);
    }

    /// Several assets are selected.
    pub(super) fn has_several(&self) -> bool {
        self.several.len() > 1
            && self
                .selected
                .as_ref()
                .is_some_and(|id| self.several.contains(id))
    }

    /// The selected asset when it is the only one. Commands for one asset
    /// use this, so that they act on none of several rather than on one.
    pub(super) fn single(&self) -> Option<&str> {
        self.selected.as_deref().filter(|_| !self.has_several())
    }

    /// What a click on `id` selects: as in the Hierarchy, Ctrl adds or
    /// removes it and Shift takes the shown assets from the last click.
    fn selection_after(&self, id: &str, modifiers: egui::Modifiers) -> Selection {
        let add = modifiers.command || modifiers.ctrl;
        let mut several: BTreeSet<_> = self.selected_ids().into_iter().collect();
        if modifiers.shift {
            let position = |id: &str| {
                let index = self.by_id.get(id)?;
                self.visible.binary_search(index).ok()
            };
            let anchor = self
                .anchor
                .clone()
                .or_else(|| self.selected.clone())
                .filter(|anchor| position(anchor).is_some())
                .unwrap_or_else(|| id.to_owned());
            if !add {
                several.clear();
            }
            if let (Some(from), Some(to)) = (position(&anchor), position(id)) {
                several.extend(
                    self.visible[from.min(to)..=from.max(to)]
                        .iter()
                        .map(|&index| self.rows[index].id.clone()),
                );
            }
            several.insert(id.to_owned());
            return Selection {
                primary: Some(id.to_owned()),
                several,
                anchor: Some(anchor),
            };
        }
        let anchor = Some(id.to_owned());
        if !add {
            return Selection {
                primary: anchor.clone(),
                several: BTreeSet::new(),
                anchor,
            };
        }
        let primary = if several.remove(id) {
            // Keep the primary asset unless it is the one leaving.
            self.selected
                .clone()
                .filter(|primary| primary != id)
                .or_else(|| several.first().cloned())
        } else {
            several.insert(id.to_owned());
            Some(id.to_owned())
        };
        Selection {
            primary,
            several,
            anchor,
        }
    }

    /// Accept the click `show` returned.
    pub(super) fn accept_click(&mut self, id: String) {
        match self.clicked.take() {
            Some(selection) => {
                self.selected = selection.primary;
                self.several = selection.several;
                self.anchor = selection.anchor;
                self.settle_selection();
            }
            None => self.select_only(id),
        }
    }

    /// The keyboard went elsewhere: the selected asset is meant again.
    pub(super) fn forget_focused_tile(&mut self) {
        self.focused_tile = None;
    }

    /// The tile still has the keyboard.
    pub(super) fn focused_tile_is(&self, ctx: &egui::Context) -> bool {
        self.focused_tile
            .as_ref()
            .is_some_and(|tile| ctx.memory(|memory| memory.has_focus(tile.widget)))
    }

    /// The one asset Rename, Duplicate and Delete mean: the focused tile's,
    /// as a right-click there would, else the selected one. Looked up by ID
    /// each time, as an import can change the rows.
    fn file_command_row(&self) -> Result<&AssetRow, Text> {
        if let Some(tile) = &self.focused_tile {
            if self.has_several() && self.several.contains(&tile.id) {
                return Err(Text::AssetsSelectedNoCommand);
            }
            return self
                .rows
                .iter()
                .find(|row| row.id == tile.id && row.source == tile.source)
                .ok_or(Text::AssetSelectOne);
        }
        if self.has_several() {
            return Err(Text::AssetsSelectedNoCommand);
        }
        let id = self.selected.as_ref().ok_or(Text::AssetSelectOne)?;
        let index = *self.by_id.get(id).ok_or(Text::AssetSelectOne)?;
        #[cfg(any(target_os = "linux", windows))]
        if self.ambiguous_agent_assets.contains(id) {
            return Err(Text::AssetFileCommandRefused);
        }
        Ok(&self.rows[index])
    }

    #[cfg(target_os = "linux")]
    fn file_command(&self, action: Action) -> Result<ContextAction, Text> {
        file_command_of(self.file_command_row()?, action).ok_or(Text::AssetFileCommandRefused)
    }

    /// Why `action` can't change the asset in use.
    pub(super) fn file_command_refusal(&self, action: Action) -> Result<(), Text> {
        #[cfg(target_os = "linux")]
        return self.file_command(action).map(drop);
        // The menus have no file commands there either.
        #[cfg(not(target_os = "linux"))]
        {
            let _ = action;
            self.file_command_row()
                .and(Err(Text::AssetFileCommandRefused))
        }
    }

    /// Do what the asset's own menu does for `action`.
    pub(super) fn queue_file_command(&mut self, action: Action) {
        #[cfg(target_os = "linux")]
        if let Ok(command) = self.file_command(action) {
            self.return_to_tile = self
                .focused_tile
                .as_ref()
                .filter(|_| action != Action::Duplicate)
                .map(|tile| tile.id.clone());
            self.context_action = Some(command);
        }
        #[cfg(not(target_os = "linux"))]
        let _ = action;
    }

    pub(super) fn file_command_queued(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.context_action.is_some();
        #[cfg(not(target_os = "linux"))]
        false
    }

    /// Whether Select All means the assets shown here: the pane is open and
    /// an asset was the last thing selected, or a tile has the keyboard.
    pub(super) fn takes_select_all(&self) -> bool {
        self.shown && (self.selected.is_some() || self.focused_tile.is_some())
    }

    /// Select every asset shown. The primary one stays when it is shown.
    pub(super) fn select_all_shown(&mut self) {
        let shown: Vec<_> = self
            .visible
            .iter()
            .map(|&index| self.rows[index].id.clone())
            .collect();
        if shown.is_empty() {
            return;
        }
        if self.selected.as_ref().is_none_or(|id| !shown.contains(id)) {
            self.selected = shown.first().cloned();
        }
        self.anchor = shown.first().cloned();
        self.several = shown.into_iter().collect();
        self.settle_selection();
    }

    /// The pane is not drawn.
    pub(super) fn hide(&mut self) {
        self.shown = false;
        self.focused_tile = None;
    }

    pub(super) fn reveal(&mut self, id: &str) -> bool {
        let Some(row) = self
            .by_id
            .get(id)
            .map(|&index| &self.rows[index])
            .filter(|row| row.registered)
        else {
            return false;
        };
        self.folder.clone_from(&row.folder);
        self.query.clear();
        self.type_filter = None;
        self.label_filter = None;
        self.focus_search = false;
        self.open = true;
        self.select_only(id.to_owned());
        self.reveal_focus = Some(id.to_owned());
        self.filter();
        true
    }

    /// How Assets names an asset: its project path, or a model's mesh name.
    pub(in crate::scene_editor) fn asset_label(&self, id: &str) -> Option<&str> {
        self.model_mesh_labels
            .get(id)
            .map(String::as_str)
            .or_else(|| {
                let row = &self.rows[*self.by_id.get(id)?];
                let name = if row.source.is_empty() {
                    &row.label
                } else {
                    &row.source
                };
                row.registered.then_some(name.as_str())
            })
    }

    pub(in crate::scene_editor) fn imported_mesh_label(&self, id: &str) -> Option<&str> {
        self.model_mesh_labels
            .get(id)
            .map(String::as_str)
            .or_else(|| {
                let row = &self.rows[*self.by_id.get(id)?];
                (row.registered
                    && row.kind == "Mesh"
                    && id.starts_with("asset-")
                    && row.source.starts_with("Assets/"))
                .then_some(row.source.as_str())
            })
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        meshes: &rot_app::MeshMap,
        textures: &rot_app::TextureMap,
        assets: Option<&AssetStore>,
        failed: bool,
        actions: BrowserActions<'_>,
    ) -> (Option<String>, Option<AssetDrag>) {
        self.settle_selection();
        self.clicked = None;
        self.shown = true;
        #[cfg(any(target_os = "linux", windows))]
        let mut folder_script = None;
        let mut opened_folder = None;
        let mut filter_changed = false;
        let mut preserve_selection = false;
        ui.horizontal_wrapped(|ui| {
            for folder in self
                .folder
                .ancestors()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                if folder != Path::new("") {
                    ui.label("/");
                }
                if ui
                    .button(folder_name(folder))
                    .on_hover_text(Text::AssetFolderTip.plain())
                    .clicked()
                {
                    opened_folder = Some(folder.to_owned());
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                let search = ui.add(
                    egui::TextEdit::singleline(&mut self.query)
                        .id_salt(SEARCH)
                        .hint_text(Text::AssetSearch.plain())
                        .desired_width(128.0),
                );
                crate::ui_kit::name_control(
                    &search,
                    egui::Role::TextInput,
                    Text::AssetSearch.plain(),
                    Some(&self.query),
                );
                let search = search.on_hover_text(Text::AssetSearchTip.plain());
                if std::mem::take(&mut self.focus_search) {
                    search.request_focus();
                }
                let escape = search.has_focus()
                    && ui.input_mut(|input| {
                        input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                    });
                let clear = !self.query.is_empty()
                    && crate::ui_kit::icon_button(ui, "×", Text::ClearSearch.plain(), None, false)
                        .clicked();
                if escape || clear {
                    self.query.clear();
                }
                if clear {
                    search.request_focus();
                    preserve_selection = true;
                }
                filter_changed = search.changed() || escape || clear;
            });
            let type_label = Text::AssetType.plain();
            let combo_width = 90.0;
            let label_width = ui
                .painter()
                .layout_no_wrap(
                    type_label.to_owned(),
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().text_color(),
                )
                .size()
                .x;
            if ui.available_size_before_wrap().x
                < label_width + ui.spacing().item_spacing.x + combo_width
            {
                ui.end_row();
            }
            ui.horizontal(|ui| {
                let label = ui.label(type_label);
                let focus =
                    crate::scene_editor::combo_focus::ComboFocus::capture(ui, "asset_type_filter");
                let mut selected = false;
                let prior = self.type_filter;
                let current = prior.unwrap_or(Text::AssetAllTypes).plain();
                let combo = egui::ComboBox::from_id_salt("asset_type_filter")
                    .selected_text(current)
                    .width(combo_width)
                    .truncate()
                    .show_ui(ui, |ui| {
                        for option in std::iter::once(None).chain(ASSET_TYPES.into_iter().map(Some))
                        {
                            if ui
                                .selectable_value(
                                    &mut self.type_filter,
                                    option,
                                    option.unwrap_or(Text::AssetAllTypes).plain(),
                                )
                                .clicked()
                            {
                                selected = true;
                                ui.close();
                            }
                        }
                    });
                focus.restore(ui, &combo.response, selected);
                combo
                    .response
                    .labelled_by(label.id)
                    .on_hover_text(Text::AssetTypeFilterTip.plain());
                if prior != self.type_filter {
                    filter_changed = true;
                    preserve_selection = false;
                }
            });
            if !self.label_names.is_empty() {
                let prior = self.label_filter.clone();
                self.label_filter_combo(ui);
                if prior != self.label_filter {
                    filter_changed = true;
                    preserve_selection = false;
                }
            }
            // In a narrow dock the slider starts a new row instead of clipping.
            if ui.available_size_before_wrap().x < 205.0 {
                ui.end_row();
            }
            ui.add(
                egui::Slider::new(&mut self.size, 40.0..=112.0)
                    .show_value(false)
                    .text(Text::ThumbnailSize.plain()),
            )
            .on_hover_text(Text::ThumbnailSizeTip.plain());
        });
        ui.separator();
        let mut selected = None;
        let mut place = None;
        let showing_folder = self.query.is_empty() && self.label_filter.is_none();
        egui::Panel::left("v23_asset_folders")
            .default_size(150.0)
            .size_range(85.0..=240.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                egui::ScrollArea::vertical().show_rows(
                    ui,
                    20.0,
                    self.folders.len(),
                    |ui, range| {
                        for folder in &self.folders[range] {
                            ui.horizontal(|ui| {
                                ui.add_space(8.0 * folder.components().count().min(8) as f32);
                                let row = ui
                                    .add(
                                        egui::Button::selectable(
                                            showing_folder && *folder == self.folder,
                                            folder_name(folder),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(folder_tip(folder));
                                if row.clicked() {
                                    opened_folder = Some(folder.clone());
                                }
                                #[cfg(any(target_os = "linux", windows))]
                                row.context_menu(|ui| {
                                    #[cfg(target_os = "linux")]
                                    if ui
                                        .add_enabled(
                                            folder.starts_with("Assets"),
                                            egui::Button::new(Text::AssetNewFolderCommand.plain()),
                                        )
                                        .clicked()
                                    {
                                        self.context_action =
                                            Some(ContextAction::CreateFolder(folder.clone()));
                                        ui.close();
                                    }
                                    let script_project = actions
                                        .script_project
                                        .filter(|_| folder.starts_with("Assets"));
                                    if let Some(template) =
                                        script_creation_items(ui, script_project.is_some())
                                    {
                                        if let Some(project) = script_project {
                                            folder_script =
                                                Some((project, folder.clone(), template));
                                            ui.request_repaint();
                                        }
                                    }
                                    if ui
                                        .add_enabled(
                                            folder.starts_with("Assets")
                                                && (!cfg!(windows) || script_project.is_some()),
                                            egui::Button::new(Text::AssetNewMaterial.plain()),
                                        )
                                        .clicked()
                                    {
                                        if let Some(catalog) = self.catalog.clone() {
                                            self.creation_choice = Some((
                                                catalog,
                                                FileDialog::Material {
                                                    parent: folder.clone(),
                                                    name: String::new(),
                                                    instance_of: None,
                                                    #[cfg(windows)]
                                                    target: ManualMaterialTarget::base(
                                                        script_project.expect("enabled project"),
                                                        self.folder_ids.get(folder).copied(),
                                                    ),
                                                },
                                            ));
                                        }
                                        ui.close();
                                    }
                                    #[cfg(target_os = "linux")]
                                    if ui
                                        .add_enabled(
                                            folder.starts_with("Assets"),
                                            egui::Button::new(Text::AssetNewAnimationClip.plain()),
                                        )
                                        .clicked()
                                    {
                                        self.context_action = Some(
                                            ContextAction::CreateAnimationClip(folder.clone()),
                                        );
                                        ui.close();
                                    }
                                    #[cfg(target_os = "linux")]
                                    if ui
                                        .add_enabled(
                                            folder.starts_with("Assets"),
                                            egui::Button::new(
                                                Text::AssetNewMaterialFunction.plain(),
                                            ),
                                        )
                                        .clicked()
                                    {
                                        self.context_action = Some(
                                            ContextAction::CreateMaterialFunction(folder.clone()),
                                        );
                                        ui.close();
                                    }
                                    #[cfg(target_os = "linux")]
                                    if ui
                                        .add_enabled(
                                            folder.starts_with("Assets"),
                                            egui::Button::new(
                                                Text::AssetNewPhysicsMaterial.plain(),
                                            ),
                                        )
                                        .clicked()
                                    {
                                        self.context_action = Some(
                                            ContextAction::CreatePhysicsMaterial(folder.clone()),
                                        );
                                        ui.close();
                                    }
                                    #[cfg(target_os = "linux")]
                                    if ui
                                        .add_enabled(
                                            folder.starts_with("Assets"),
                                            egui::Button::new(Text::AssetNewSpriteAtlas.plain()),
                                        )
                                        .clicked()
                                    {
                                        self.context_action =
                                            Some(ContextAction::CreateSpriteAtlas(folder.clone()));
                                        ui.close();
                                    }
                                    if folder.starts_with("Assets")
                                        && super::component_asset_scripts::item(
                                            ui,
                                            self.import_scripts,
                                        )
                                    {
                                        self.context_action = Some(
                                            ContextAction::ApplyImportScriptsTo(folder.clone()),
                                        );
                                        ui.close();
                                    }
                                    #[cfg(target_os = "linux")]
                                    if ui.button(Text::AssetShowInFileManager.plain()).clicked() {
                                        self.context_action =
                                            Some(ContextAction::Reveal(folder.clone()));
                                        ui.close();
                                    }
                                });
                            });
                        }
                    },
                );
            });
        #[cfg(any(target_os = "linux", windows))]
        if let Some((project, folder, template)) = folder_script {
            self.queue_new_script(project, folder, template);
        }
        if let Some(folder) = opened_folder {
            self.folder = folder;
            self.query.clear();
            self.label_filter = None;
            filter_changed = true;
            preserve_selection = false;
        }
        if filter_changed {
            self.filter_with_selection(preserve_selection);
        }
        let reveal_index = self
            .reveal_focus
            .take()
            .and_then(|id| self.by_id.get(&id).copied());
        if self.visible.is_empty() {
            self.hide_thumbnails();
            let status = if assets.is_none() && !failed {
                Text::ImportingAssets
            } else if failed && self.catalog.is_none() {
                Text::AssetsUnavailable
            } else if !self.search().is_empty() || self.type_filter.is_some() {
                Text::NoMatchingAssets
            } else if self.folder == Path::new("Assets") && self.rows.is_empty() {
                Text::EmptyAssets
            } else {
                Text::NoAssetsInThisFolder
            };
            ui.label(status.plain());
            return (None, None);
        }
        let tile_width = self.size.max(88.0);
        let tile_height = self.size + ui.text_style_height(&egui::TextStyle::Small) + 6.0;
        let gap = ui.spacing().item_spacing.x;
        let columns = ((ui.available_width() + gap) / (tile_width + gap))
            .floor()
            .max(1.0) as usize;
        let reveal_row = reveal_index
            .and_then(|index| self.visible.binary_search(&index).ok())
            .map(|index| index / columns);
        let mut scroll = egui::ScrollArea::vertical().id_salt("v23_asset_tiles");
        if let Some(line) = reveal_row {
            // Use the same stride as show_rows; the scroll area clamps the last row.
            scroll = scroll
                .vertical_scroll_offset(line as f32 * (tile_height + ui.spacing().item_spacing.y));
        } else if filter_changed {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        let mut clicked = None;
        let has_several = self.has_several();
        let mut thumbnails = self.thumbnails.begin(self.size, ui.ctx());
        scroll.show_rows(
            ui,
            tile_height,
            self.visible.len().div_ceil(columns),
            |ui, range| {
                for line in range {
                    let start = line * columns;
                    let end = (start + columns).min(self.visible.len());
                    ui.horizontal(|ui| {
                        for &index in &self.visible[start..end] {
                            let row = &self.rows[index];
                            #[cfg(any(target_os = "linux", windows))]
                            let tile_id = (
                                &row.id,
                                self.ambiguous_agent_assets
                                    .contains(&row.id)
                                    .then_some(&row.source),
                            );
                            #[cfg(not(any(target_os = "linux", windows)))]
                            let tile_id = &row.id;
                            ui.push_id(tile_id, |ui| {
                                let response = asset_tile(
                                    ui,
                                    row,
                                    egui::vec2(tile_width, tile_height),
                                    self.size,
                                    |ctx| thumbnails.image(ctx, row.thumbnail.as_ref()?),
                                    self.selected.as_ref() == Some(&row.id)
                                        || has_several && self.several.contains(&row.id),
                                );
                                let one_of_several = has_several && self.several.contains(&row.id);
                                if reveal_index == Some(index) {
                                    response.request_focus();
                                }
                                if response.has_focus() {
                                    self.focused_tile = Some(FocusedTile {
                                        widget: response.id,
                                        id: row.id.clone(),
                                        source: row.source.clone(),
                                    });
                                }
                                let prefab = row.kind == "Prefab";
                                let openable =
                                    prefab && row.status == AssetStatus::Ready && actions.prefabs;
                                let placeable = actions.place
                                    && (!prefab || actions.place_prefabs)
                                    && row.can_place(meshes);
                                let editable_material =
                                    row.kind == "Material" && row.status == AssetStatus::Ready;
                                let openable_material = editable_material || row.broken_instance;
                                let visual_script =
                                    rot_assets::visual_script::is_visual_script(&row.source)
                                        .then(|| (row.id.clone(), row.source.clone()));
                                let draggable = placeable || editable_material;
                                let drag = || {
                                    self.catalog.clone().map(|catalog| AssetDrag {
                                        catalog,
                                        id: row.id.clone(),
                                        prefab: row.kind == "Prefab",
                                        material: row.kind == "Material",
                                    })
                                };
                                if one_of_several && draggable && response.dragged() {
                                    response.show_tooltip_text(Text::AssetSelectOne.plain());
                                }
                                if response.drag_started() && draggable && !one_of_several {
                                    if let Some(payload) = drag() {
                                        response.dnd_set_drag_payload(payload);
                                    }
                                }
                                if response.clicked() {
                                    let modifiers = ui.input(|input| {
                                        super::component_dock::release_modifiers(input)
                                            .unwrap_or(input.modifiers)
                                    });
                                    clicked = Some(modifiers);
                                    selected = Some(row.id.clone());
                                }
                                if openable
                                    && (response.double_clicked()
                                        || response.has_focus()
                                            && ui
                                                .input(|input| input.key_pressed(egui::Key::Enter)))
                                {
                                    self.open_prefab = Some(row.id.clone());
                                } else if response.double_clicked() && !prefab {
                                    if placeable {
                                        place = drag();
                                    } else if openable_material {
                                        self.edit_material = Some(row.id.clone());
                                    } else if visual_script.is_some() {
                                        self.edit_visual_script.clone_from(&visual_script);
                                    }
                                }
                                response.context_menu(|ui| {
                                    #[cfg(any(target_os = "linux", windows))]
                                    if matches!(row.kind, "Texture" | "Sound")
                                        && super::component_asset_scripts::item(
                                            ui,
                                            self.import_scripts,
                                        )
                                    {
                                        let id = (!one_of_several).then(|| row.id.clone());
                                        self.context_action =
                                            Some(ContextAction::ApplyImportScripts(id));
                                        ui.close();
                                    }
                                    if one_of_several {
                                        ui.label(Text::AssetSelectOne.plain());
                                        ui.disable();
                                    }
                                    if prefab
                                        && ui
                                            .add_enabled(
                                                openable,
                                                egui::Button::new(Text::PrefabOpen.plain()),
                                            )
                                            .clicked()
                                    {
                                        self.open_prefab = Some(row.id.clone());
                                        ui.close();
                                    }
                                    if visual_script.is_some()
                                        && ui.button(Text::VisualScriptEdit.plain()).clicked()
                                    {
                                        self.edit_visual_script.clone_from(&visual_script);
                                        ui.close();
                                    }
                                    if placeable
                                        && ui.button(Text::AssetPlaceInScene.plain()).clicked()
                                    {
                                        place = drag();
                                        ui.close();
                                    }
                                    if openable_material
                                        && ui.button(Text::MaterialEditAsset.plain()).clicked()
                                    {
                                        self.edit_material = Some(row.id.clone());
                                        ui.close();
                                    }
                                    #[cfg(any(target_os = "linux", windows))]
                                    {
                                        let category = row.agent_attachment_category();
                                        #[cfg(windows)]
                                        let category = category.filter(|_| {
                                            !self.ambiguous_agent_assets.contains(&row.id)
                                        });
                                        let attach = category.filter(|_| {
                                            ui.add_enabled(
                                                actions.attach_agent_shortcut.is_some(),
                                                egui::Button::new(Text::AgentAttachAsset.plain())
                                                    .shortcut_text(
                                                        actions
                                                            .attach_agent_shortcut
                                                            .as_deref()
                                                            .unwrap_or_default(),
                                                    ),
                                            )
                                            .clicked()
                                        });
                                        if let Some(category) = attach {
                                            self.context_action =
                                                Some(ContextAction::AttachToAgent(
                                                    AssetAttachmentKey::asset(
                                                        row.id.clone(),
                                                        category,
                                                    ),
                                                ));
                                            ui.close();
                                            return;
                                        }
                                        if let Some(action) = find_uses_action(
                                            ui,
                                            row,
                                            actions.find_uses
                                                && !self.ambiguous_agent_assets.contains(&row.id),
                                        ) {
                                            self.context_action = Some(action);
                                            return;
                                        }
                                        #[cfg(windows)]
                                        if let Some(action) = move_action(ui, row) {
                                            ui.close();
                                            self.context_action = Some(action);
                                        }
                                        #[cfg(target_os = "linux")]
                                        if let Some(action) = model_clip_action(
                                            ui,
                                            row,
                                            assets,
                                            actions.attach_agent_shortcut.is_some(),
                                        )
                                        .or_else(|| file_actions(ui, row, &self.file_shortcuts))
                                        {
                                            self.context_action = Some(action);
                                        }
                                    }
                                });
                            });
                        }
                    });
                }
            },
        );
        thumbnails.finish(ui.ctx(), meshes, textures);
        self.clicked = selected
            .as_deref()
            .zip(clicked)
            .map(|(id, modifiers)| self.selection_after(id, modifiers));
        (selected, place)
    }

    /// The Label filter beside Type, shown once the project has labels.
    fn label_filter_combo(&mut self, ui: &mut egui::Ui) {
        const SALT: &str = "asset_label_filter";
        if ui.available_size_before_wrap().x < 150.0 {
            ui.end_row();
        }
        ui.horizontal(|ui| {
            let label = ui.label(Text::Label.plain());
            let focus = crate::scene_editor::combo_focus::ComboFocus::capture(ui, SALT);
            let shown = self
                .label_filter
                .as_ref()
                .and_then(|key| self.label_names.get(key))
                .map_or(Text::AssetAllLabels.plain(), |(name, _)| name.as_str());
            let mut chosen = false;
            let filter = &mut self.label_filter;
            let names = &self.label_names;
            let combo = egui::ComboBox::from_id_salt(SALT)
                .selected_text(shown)
                .width(90.0)
                .truncate()
                .show_ui(ui, |ui| {
                    chosen |= ui
                        .selectable_value(filter, None, Text::AssetAllLabels.plain())
                        .clicked();
                    for (key, (name, _)) in names {
                        chosen |= ui
                            .selectable_value(filter, Some(key.clone()), name)
                            .clicked();
                    }
                    if chosen {
                        ui.close();
                    }
                });
            focus.restore(ui, &combo.response, chosen);
            combo
                .response
                .labelled_by(label.id)
                .on_hover_text(Text::AssetLabelFilterTip.plain());
        });
    }

    pub(super) fn hide_thumbnails(&mut self) {
        self.thumbnails.hide();
    }

    pub(super) fn has_thumbnail_demand(&self) -> bool {
        self.thumbnails.has_demand
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn selected_agent_asset(&self) -> Option<(&str, AssetAttachmentCategory)> {
        let (row, category) = self.agent_asset_row(self.single()?)?;
        Some((&row.id, category))
    }

    #[cfg(any(target_os = "linux", windows))]
    fn agent_asset_row(&self, id: &str) -> Option<(&AssetRow, AssetAttachmentCategory)> {
        if self.ambiguous_agent_assets.contains(id) {
            return None;
        }
        let row = self.rows.get(*self.by_id.get(id)?)?;
        Some((row, row.agent_attachment_category()?))
    }

    #[cfg(windows)]
    pub(super) fn agent_asset_reference<'a>(
        &self,
        assets: Option<&'a AssetStore>,
        prefabs: &'a BTreeMap<String, PrefabFile>,
        materials: MaterialAttachmentCatalog<'a>,
        clips: &'a BTreeMap<String, AnimationClipFile>,
        id: &str,
        category: AssetAttachmentCategory,
    ) -> Option<AssetReference<'a>> {
        let (row, row_category) = self.agent_asset_row(id)?;
        if category != row_category {
            return None;
        }
        match category {
            AssetAttachmentCategory::Imported => {
                AssetReference::find_imported(assets, id, &row.source)
            }
            AssetAttachmentCategory::Prefab => {
                AssetReference::find_prefab(assets?, prefabs, id, &row.source)
            }
            AssetAttachmentCategory::Material => {
                AssetReference::find_material(assets?, materials, id, &row.source)
            }
            AssetAttachmentCategory::AnimationClip => {
                AssetReference::find_animation_clip(assets?, clips, id, &row.source)
            }
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn clear_pending_agent_attachment(&mut self) {
        if matches!(self.context_action, Some(ContextAction::AttachToAgent(_))) {
            self.context_action = None;
        }
    }

    pub(super) fn selected_usage_asset(&self) -> Option<(&str, AssetKind)> {
        let row = self.rows.get(*self.by_id.get(self.selected.as_ref()?)?)?;
        if !row.registered {
            return None;
        }
        let kind = match row.kind {
            "Texture" => AssetKind::Texture,
            kind if is_script_row(kind) => AssetKind::Script,
            _ => return None,
        };
        Some((&row.id, kind))
    }

    pub(super) fn inspect(
        &mut self,
        ui: &mut egui::Ui,
        meshes: &rot_app::MeshMap,
        #[cfg(target_os = "linux")] assets: Option<&AssetStore>,
        actions: BrowserActions<'_>,
    ) -> Option<AssetDrag> {
        let row = &self.rows[*self.by_id.get(self.selected.as_ref()?)?];
        ui.strong(&row.label);
        ui.label(&row.source);
        ui.label(format!("{} · {}", row.kind, row.status_label()));
        if let Some(settings) = row.settings {
            ui.separator();
            ui.strong(Text::AssetImportSettings.plain());
            let field = if row.kind == "Mesh" {
                Text::AssetNormalPolicy
            } else {
                Text::AssetTextureRole
            };
            ui.horizontal(|ui| {
                ui.label(field.plain());
                ui.label(settings);
            });
        }
        if row.status != AssetStatus::Ready {
            let (message, recovery) = import_issue_text(&row.status);
            #[cfg(target_os = "linux")]
            let (message, recovery) = if row.failed_base_color.is_some() {
                (
                    Text::AssetBaseColorImportFailed,
                    Text::AssetRoughnessStillReady,
                )
            } else {
                (message, recovery)
            };
            let message = if row.kind == "Prefab" && row.status == AssetStatus::Invalid {
                Text::PrefabInvalid
            } else if row.broken_instance {
                Text::MaterialInstanceBroken
            } else if row.kind == "Material" && row.status == AssetStatus::Invalid {
                Text::MaterialInvalid
            } else {
                message
            };
            let recovery = if row.broken_instance {
                Text::MaterialInstanceRepair
            } else {
                recovery
            };
            ui.colored_label(editor_theme::colors(ui).error, message.plain());
            #[cfg(target_os = "linux")]
            let recovery = row.source_restore.map_or(recovery, SourceRestore::guidance);
            ui.label(recovery.plain());
            if row.registered && !row.broken_instance {
                let fallback = if row.last_good_available {
                    Text::AssetLastGoodAvailable
                } else {
                    Text::AssetNoLastGood
                };
                ui.label(fallback.plain());
            }
            if let Some(diagnostic) = &row.diagnostic {
                egui::CollapsingHeader::new(Text::ErrorDetails.plain())
                    .id_salt(&row.id)
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(ui.available_height() / 2.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(diagnostic.as_ref())
                                        .wrap()
                                        .selectable(true),
                                );
                            });
                    });
            }
            #[cfg(target_os = "linux")]
            if let Some(id) = row
                .failed_base_color
                .as_ref()
                .filter(|_| ui.button(Text::AssetClearFailedBaseColor.plain()).clicked())
            {
                self.context_action = Some(ContextAction::File(FileAction::ClearFailedBaseColor {
                    source: PathBuf::from(&row.source),
                    id: id.clone(),
                }));
            }
        }
        #[cfg(any(target_os = "linux", windows))]
        ui.menu_button(Text::AssetActions.plain(), |ui| {
            if let Some(action) = find_uses_action(
                ui,
                row,
                actions.find_uses && !self.ambiguous_agent_assets.contains(&row.id),
            ) {
                self.context_action = Some(action);
                return;
            }
            #[cfg(windows)]
            if let Some(action) = move_action(ui, row) {
                ui.close();
                self.context_action = Some(action);
            }
            #[cfg(target_os = "linux")]
            let attach = actions.attach_agent_shortcut.is_some()
                && !self.ambiguous_agent_assets.contains(&row.id);
            #[cfg(target_os = "linux")]
            if let Some(action) = model_clip_action(ui, row, assets, attach)
                .or_else(|| file_actions(ui, row, &self.file_shortcuts))
            {
                self.context_action = Some(action);
            }
        });
        if row.kind == "Material"
            && (row.status == AssetStatus::Ready || row.broken_instance)
            && ui.button(Text::MaterialEditAsset.plain()).clicked()
        {
            self.edit_material = Some(row.id.clone());
        }
        if rot_assets::visual_script::is_visual_script(&row.source)
            && ui.button(Text::VisualScriptEdit.plain()).clicked()
        {
            self.edit_visual_script = Some((row.id.clone(), row.source.clone()));
        }
        let prefab = row.kind == "Prefab";
        if prefab
            && ui
                .add_enabled(
                    actions.prefabs && row.status == AssetStatus::Ready,
                    egui::Button::new(Text::PrefabOpen.plain()),
                )
                .clicked()
        {
            self.open_prefab = Some(row.id.clone());
        }
        if (row.kind == "Mesh" || row.model || prefab)
            && ui
                .add_enabled(
                    actions.place && (!prefab || actions.place_prefabs) && row.can_place(meshes),
                    egui::Button::new(Text::AssetPlaceInScene.plain()),
                )
                .clicked()
        {
            return Some(AssetDrag {
                id: row.id.clone(),
                catalog: self.catalog.clone()?,
                prefab: row.kind == "Prefab",
                material: false,
            });
        }
        let ready_detail = row
            .diagnostic
            .as_deref()
            .filter(|_| row.status == AssetStatus::Ready);
        if ready_detail.is_some() || !row.warnings.is_empty() {
            ui.separator();
            ui.heading(Text::AssetImportWarnings.plain());
            egui::ScrollArea::vertical()
                .id_salt("model_import_warnings")
                .show(ui, |ui| {
                    for warning in ready_detail
                        .into_iter()
                        .chain(row.warnings.iter().map(String::as_str))
                    {
                        ui.colored_label(ui.visuals().warn_fg_color, warning);
                    }
                });
        }
        None
    }
}

pub(super) struct BrowserActions<'a> {
    #[cfg(any(target_os = "linux", windows))]
    pub(super) script_project: Option<&'a ProjectDirectory>,
    #[cfg(not(any(target_os = "linux", windows)))]
    pub(super) script_project: std::marker::PhantomData<&'a ()>,
    pub(super) place: bool,
    pub(super) prefabs: bool,
    /// Placing a prefab, also inside an open prefab.
    pub(super) place_prefabs: bool,
    #[cfg(any(target_os = "linux", windows))]
    pub(super) find_uses: bool,
    #[cfg(any(target_os = "linux", windows))]
    pub(super) attach_agent_shortcut: Option<String>,
}

#[cfg(target_os = "linux")]
fn model_clip_action(
    ui: &mut egui::Ui,
    row: &AssetRow,
    assets: Option<&AssetStore>,
    enabled: bool,
) -> Option<ContextAction> {
    let model = row.model_with_clips(assets)?;
    let config = egui::menu::MenuConfig::find(ui)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    let (_, popup) = ui
        .add_enabled_ui(enabled, |ui| {
            egui::menu::SubMenuButton::new(Text::AgentAttachModelClip.plain())
                .config(config)
                .ui(ui, |ui| {
                    ui.set_max_width(280.0);
                    let height = (ui.ctx().content_rect().height() * 0.5).min(240.0);
                    egui::ScrollArea::vertical()
                        .max_height(height)
                        .show(ui, |ui| {
                            for (name, clip) in &model.clips {
                                if ui
                                    .add(egui::Button::new(name.as_str()).truncate())
                                    .on_hover_text(name)
                                    .clicked()
                                {
                                    return Some(AssetAttachmentKey::model_clip(
                                        &clip.id, &model.id, name,
                                    ));
                                }
                            }
                            None
                        })
                        .inner
                })
        })
        .inner;
    let key = popup?.inner?;
    ui.close();
    Some(ContextAction::AttachToAgent(key))
}

#[cfg(any(target_os = "linux", windows))]
fn move_action(ui: &mut egui::Ui, row: &AssetRow) -> Option<ContextAction> {
    let source = Path::new(&row.source);
    let can_move = source.starts_with("Assets")
        && rot_assets::AssetStore::project_source_limit(&row.source).is_ok();
    // Every kind in Assets moves: imported assets and models by their
    // sidecar ID, materials and prefabs by theirs. The move itself refuses
    // a file something still names by its path.
    let can_move_folder = can_move
        && row.status == AssetStatus::Ready
        && (row.registered
            || row.model
            || row.source.ends_with(rot_assets::MATERIAL_EXTENSION)
            || listed_with_clips(&row.source)
            || row.source.ends_with(".prefab"));
    if ui
        .add_enabled(
            can_move_folder,
            egui::Button::new(Text::AssetMoveFolderCommand.plain()),
        )
        .on_disabled_hover_text(Text::AssetMoveFolderUnsupported.plain())
        .clicked()
    {
        Some(ContextAction::Move {
            id: row.id.clone(),
            source: source.to_owned(),
        })
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
/// Rename, Duplicate or Delete for one asset's file, where it can have it.
/// Its menus and the shortcuts both ask here.
fn file_command_of(row: &AssetRow, action: Action) -> Option<ContextAction> {
    let source = Path::new(&row.source);
    let duplicate = rot_assets::AssetStore::project_source_limit(&row.source).is_ok()
        && row.status != AssetStatus::Missing;
    let can_move = duplicate && source.starts_with("Assets");
    let source = source.to_owned();
    match action {
        Action::Rename => can_move.then_some(ContextAction::Rename(source)),
        Action::Duplicate => {
            duplicate.then_some(ContextAction::File(FileAction::Duplicate(source)))
        }
        Action::Delete => can_move.then_some(ContextAction::Delete(source)),
        _ => None,
    }
}

#[cfg(target_os = "linux")]
fn file_actions(
    ui: &mut egui::Ui,
    row: &AssetRow,
    shortcuts: &[String; 3],
) -> Option<ContextAction> {
    let source = Path::new(&row.source);
    let supported = rot_assets::AssetStore::project_source_limit(&row.source).is_ok();
    let can_move = supported && row.status != AssetStatus::Missing && source.starts_with("Assets");
    let [rename_keys, duplicate_keys, delete_keys] = shortcuts;
    let item = |ui: &mut egui::Ui, action, label: &str, keys: &String| {
        let command = file_command_of(row, action);
        let button = egui::Button::new(label).shortcut_text(keys);
        let clicked = ui.add_enabled(command.is_some(), button).clicked();
        command.filter(|_| clicked)
    };
    let action = if row.source_restore == Some(SourceRestore::Candidate)
        && ui.button(Text::AssetRestoreMissingSource.plain()).clicked()
    {
        Some(ContextAction::File(FileAction::RestoreMissingSource {
            id: row.id.clone(),
        }))
    } else if row.kind == "Prefab"
        && ui
            .add_enabled(
                row.status == AssetStatus::Ready,
                egui::Button::new(Text::PrefabVariantCommand.plain()),
            )
            .clicked()
    {
        Some(ContextAction::CreatePrefabVariant {
            id: row.id.clone(),
            source: row.source.clone(),
        })
    } else if row.registered
        && is_script_row(row.kind)
        && ui
            .add_enabled(
                can_move,
                egui::Button::new(Text::AssetOpenCodeEditor.plain()),
            )
            .clicked()
    {
        Some(ContextAction::OpenScript {
            id: row.id.clone(),
            source: source.to_owned(),
        })
    } else if row.can_import_roughness && ui.button(Text::AssetImportAsRoughness.plain()).clicked()
    {
        Some(ContextAction::File(FileAction::InterpretRoughness(
            source.to_owned(),
        )))
    } else if row.can_import_roughness && ui.button(Text::AssetImportAsData.plain()).clicked() {
        Some(ContextAction::File(FileAction::InterpretData(
            source.to_owned(),
        )))
    } else if row.can_import_roughness && ui.button(Text::AssetCreateTerrain.plain()).clicked() {
        Some(ContextAction::CreateTerrain(source.to_owned()))
    } else if let Some(action) = item(
        ui,
        Action::Rename,
        Text::AssetRenameCommand.plain(),
        rename_keys,
    ) {
        Some(action)
    } else if let Some(action) = move_action(ui, row) {
        Some(action)
    } else if let Some(action) = item(
        ui,
        Action::Duplicate,
        Action::Duplicate.label(),
        duplicate_keys,
    ) {
        Some(action)
    } else if ui
        .add_enabled(supported, egui::Button::new(Text::AssetReimport.plain()))
        .clicked()
    {
        Some(ContextAction::File(FileAction::Reimport(source.to_owned())))
    } else if let Some(action) = item(
        ui,
        Action::Delete,
        Text::AssetDeleteCommand.plain(),
        delete_keys,
    ) {
        Some(action)
    } else if ui.button(Text::AssetShowInFileManager.plain()).clicked() {
        Some(ContextAction::Reveal(row.folder.clone()))
    } else {
        None
    };
    if action.is_some() {
        ui.close();
    }
    action
}

#[cfg(any(target_os = "linux", windows))]
fn find_uses_action(ui: &mut egui::Ui, row: &AssetRow, unique: bool) -> Option<ContextAction> {
    if ui
        .add_enabled(
            unique && row.registered && row.status != AssetStatus::Missing,
            egui::Button::new(Text::ProjectUsesCommand.plain()),
        )
        .clicked()
    {
        ui.close();
        return Some(ContextAction::FindUses {
            id: row.id.clone(),
            source: row.source.clone(),
        });
    }
    None
}

/// Lua and Visual Script rows are both Script assets.
fn is_script_row(kind: &str) -> bool {
    kind == Text::ComponentScript.plain() || kind == Text::AssetVisualScript.plain()
}

/// A folder row's tip: its path, which a narrow column cuts short, and
/// what selecting it does.
fn folder_tip(folder: &Path) -> String {
    let path = folder.display().to_string();
    if path.is_empty() {
        Text::AssetFolderTip.plain().to_owned()
    } else {
        format!("{path}\n{}", Text::AssetFolderTip.plain())
    }
}

fn folder_name(folder: &Path) -> &str {
    folder
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Project")
}

fn texture_role_label(source: &str, role: TextureRole) -> &'static str {
    let hdr = rot_assets::TextureSourceFormat::from_path(Path::new(source))
        == Some(rot_assets::TextureSourceFormat::Hdr);
    match role {
        TextureRole::BaseColor if hdr => Text::BaseColorHdr.plain(),
        TextureRole::Emissive if hdr => Text::EmissiveMapHdr.plain(),
        TextureRole::BaseColor => Text::BaseColorSrgb.plain(),
        TextureRole::Roughness => Text::RoughnessMapLinear.plain(),
        TextureRole::Metallic => Text::MetallicMapLinear.plain(),
        TextureRole::Normal => Text::NormalMapLinear.plain(),
        TextureRole::Emissive => Text::EmissiveMapSrgb.plain(),
        TextureRole::Occlusion => Text::OcclusionMapLinear.plain(),
        TextureRole::Data => Text::DataMapLinear.plain(),
    }
}

fn model_mesh_label(filename: &str, model: &ModelInfo, path: &str, mesh: &ModelNode) -> String {
    let (node_path, surface) = mesh
        .parent
        .as_deref()
        .filter(|_| ModelInfo::is_primitive_path(path))
        .map_or((path, None), |parent| (parent, path.rsplit('/').next()));
    let mut label = format!("{filename} · ");
    for (index, prefix) in node_path
        .match_indices('/')
        .map(|(offset, _)| &node_path[..offset])
        .chain(std::iter::once(node_path))
        .enumerate()
    {
        if index > 0 {
            label.push_str(" / ");
        }
        let segment = prefix.rsplit('/').next().unwrap_or(prefix);
        let slot = segment.strip_prefix(" node-");
        let node = model.nodes.get(prefix).or((prefix == path).then_some(mesh));
        let name = node.map_or_else(
            || {
                if slot.is_some() {
                    Text::AssetModelNode.plain()
                } else {
                    segment
                }
            },
            |node| node.name.as_str(),
        );
        label.push_str(name);
        // The importer uses an ordinal when siblings share a name or have
        // no usable path name. Show it without the internal path marker.
        if let Some(ordinal) = slot
            .and_then(|index| index.parse::<usize>().ok())
            .and_then(|index| index.checked_add(1))
        {
            let _ = write!(label, " ({ordinal})");
        }
    }
    if let Some(number) = surface {
        let _ = write!(label, " / {} ({number})", mesh.name);
    }
    label
}

fn asset_tile(
    ui: &mut egui::Ui,
    row: &AssetRow,
    size: egui::Vec2,
    thumbnail_size: f32,
    thumbnail: impl FnOnce(&egui::Context) -> Option<(egui::TextureId, egui::Vec2)>,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let thumbnail = if ui.is_visible() && rect.intersect(ui.clip_rect()).is_positive() {
        thumbnail(ui.ctx())
    } else {
        None
    };
    let image = egui::Rect::from_center_size(
        egui::pos2(rect.center().x, rect.min.y + thumbnail_size / 2.0),
        egui::Vec2::splat(thumbnail_size),
    );
    let colors = editor_theme::colors(ui);
    let fill = if selected {
        colors.accent.gamma_multiply(0.35)
    } else {
        colors.raised
    };
    ui.painter().rect_filled(image, 4.0, fill);
    if response.hovered() || response.has_focus() {
        ui.painter().rect_stroke(
            image,
            4.0,
            egui::Stroke::new(1.0, colors.accent),
            egui::StrokeKind::Inside,
        );
    }
    if let Some((thumbnail, aspect)) = thumbnail {
        let fit = egui::Rect::from_center_size(image.center(), aspect * image.shrink(4.0).width());
        ui.painter().image(
            thumbnail,
            fit,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    } else {
        ui.painter().text(
            image.center(),
            egui::Align2::CENTER_CENTER,
            asset_glyph(row.kind),
            egui::FontId::proportional(thumbnail_size * 0.4),
            colors.secondary,
        );
    }
    if let Some(vcs) = row.vcs {
        let center = image.left_top() + egui::vec2(SPACE_L, SPACE_L);
        ui.painter()
            .circle_filled(center, SPACE_L / 2.0, vcs.color(colors));
        ui.painter().text(
            center,
            egui::Align2::CENTER_CENTER,
            vcs.letter(),
            egui::FontId::proportional(SPACE_L - SPACE_XS),
            colors.surface,
        );
    }
    if row.status != AssetStatus::Ready {
        let center = image.right_top() + egui::vec2(-SPACE_L, SPACE_L);
        ui.painter()
            .circle_filled(center, SPACE_L / 2.0, colors.error);
        ui.painter().text(
            center,
            egui::Align2::CENTER_CENTER,
            "!",
            egui::FontId::proportional(SPACE_L - SPACE_XS),
            colors.surface,
        );
    }
    let color = ui.visuals().text_color();
    let label = ui.text_style_height(&egui::TextStyle::Small);
    let galley = ui.painter().layout_job(egui::text::LayoutJob {
        wrap: egui::text::TextWrapping {
            max_width: size.x,
            max_rows: 1,
            break_anywhere: true,
            overflow_character: Some('…'),
        },
        ..egui::text::LayoutJob::simple_singleline(
            row.label.clone(),
            egui::FontId::proportional(label),
            color,
        )
    });
    ui.painter().galley(
        egui::pos2(rect.center().x - galley.size().x / 2.0, image.max.y + 2.0),
        galley,
        color,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &row.label));
    if response.has_focus()
        && !response.hovered()
        && response.interact_rect.is_positive()
        && !egui::Popup::is_any_open(ui.ctx())
    {
        egui::Tooltip::for_widget(&response).show(|ui| {
            ui.set_max_width(ui.spacing().tooltip_width);
            ui.label(&row.details);
        });
    }
    response.on_hover_text(row.details.as_str())
}

impl ComponentWorkspace {
    pub(super) fn reveal_mesh_in_assets(&mut self, mesh_id: &str) {
        if self.authored_edit_pending() || self.ai_transition_pending() {
            self.error = Some(Text::AssetRevealMeshFinishEdit.plain().into());
            return;
        }
        let revealed = self
            .assets
            .as_ref()
            .filter(|assets| {
                self.asset_browser
                    .catalog
                    .as_ref()
                    .is_some_and(|catalog| assets.matches_identity(catalog))
            })
            .and_then(|assets| {
                if let Some(info) = assets
                    .asset_info(mesh_id)
                    .filter(|info| info.kind == AssetKind::Mesh)
                {
                    Some(info.id.as_str())
                } else {
                    assets
                        .model_mesh_owner(mesh_id)
                        .map(|model| model.id.as_str())
                }
            })
            .is_some_and(|id| self.asset_browser.reveal(id));
        self.error = (!revealed).then(|| Text::AssetRevealMeshUnavailable.plain().into());
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn agent_asset_reference(
        &self,
        id: &str,
        category: AssetAttachmentCategory,
    ) -> Option<AssetReference<'_>> {
        #[cfg(windows)]
        return self.asset_browser.agent_asset_reference(
            self.assets.as_ref(),
            &self.prefab_files,
            MaterialAttachmentCatalog {
                files: &self.material_files,
                resolved: &self.material_resolved,
            },
            &self.animation_clip_files,
            id,
            category,
        );
        #[cfg(target_os = "linux")]
        AssetReference::find(
            self.assets.as_ref(),
            &self.prefab_files,
            Some(MaterialAttachmentCatalog {
                files: &self.material_files,
                resolved: &self.material_resolved,
            }),
            Some(&self.animation_clip_files),
            id,
            category,
        )
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(in crate::scene_editor) fn agent_attachment_reference(
        &self,
        key: &AssetAttachmentKey,
    ) -> Option<AssetReference<'_>> {
        #[cfg(windows)]
        return self.agent_asset_reference(&key.id, key.category);
        #[cfg(target_os = "linux")]
        AssetReference::find_attachment(
            self.assets.as_ref(),
            &self.prefab_files,
            Some(MaterialAttachmentCatalog {
                files: &self.material_files,
                resolved: &self.material_resolved,
            }),
            Some(&self.animation_clip_files),
            key,
        )
    }

    #[cfg(windows)]
    pub(in crate::scene_editor) fn prepare_agent_asset_source(
        &self,
        asset: &AssetAttachment,
    ) -> Option<SourceVerification> {
        asset.prepare_source(self.assets.as_ref()?)
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn can_attach_selected_asset_to_agent(&self) -> bool {
        self.can_attach_asset_to_agent()
            && self
                .asset_browser
                .selected_agent_asset()
                .is_some_and(|(id, category)| self.agent_asset_reference(id, category).is_some())
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn can_attach_asset_to_agent(&self) -> bool {
        !self.authored_edit_pending()
            && !self.ai_transition_pending()
            && self.agent_panel.active_app().is_none()
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn attach_asset_to_agent(&mut self, key: Option<AssetAttachmentKey>) {
        if !self.can_attach_asset_to_agent() {
            return;
        }
        let Some(key) = key else {
            self.error = Some(Text::AgentChooseAsset.plain().into());
            return;
        };
        let Some(reference) = self.agent_attachment_reference(&key) else {
            self.error = Some(Text::AgentChooseAsset.plain().into());
            return;
        };
        #[cfg(target_os = "linux")]
        let _ = reference;
        #[cfg(windows)]
        let Some(key) = self
            .assets
            .as_ref()
            .and_then(|assets| AssetAttachment::from_reference(reference, assets))
        else {
            self.error = Some(Text::AgentAssetChanged.plain().into());
            return;
        };
        if !self.agent_panel.attach_asset(key) {
            self.error = Some(Text::AgentPanelAlreadyRunning.plain().into());
            return;
        }
        self.show_pane(super::Pane::Agent, true);
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn queue_material_dialog(
        &mut self,
        parent: PathBuf,
        instance: Option<(String, String)>,
    ) {
        let Some(catalog) = self.asset_browser.catalog.clone() else {
            return;
        };
        let (instance_of, name) = match instance {
            Some((id, name)) => (
                Some(id),
                Text::AssetMaterialInstanceName
                    .plain()
                    .replace("{name}", &name),
            ),
            None => (None, String::new()),
        };
        #[cfg(windows)]
        let target = match self.manual_material_target(&parent, instance_of.as_deref()) {
            Ok(target) => target,
            Err(error) => {
                self.asset_import_error = Some(error);
                return;
            }
        };
        self.asset_browser.open = true;
        self.asset_browser.creation_choice = Some((
            catalog,
            FileDialog::Material {
                parent,
                name,
                instance_of,
                #[cfg(windows)]
                target,
            },
        ));
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn start_queued_creation_dialog(&mut self, blocked: bool) {
        if blocked {
            return;
        }
        // Run before either menu. The release that closed the popup has
        // already been handled when the name field first claims focus.
        if let Some((catalog, dialog)) = self.asset_browser.creation_choice.take() {
            if let FileDialog::Script { target, .. } = &dialog {
                if let Err(error) = self.validate_manual_script_target(&catalog, target) {
                    self.asset_import_error = Some(error);
                    return;
                }
            }
            self.asset_browser.file_dialog = Some((catalog, dialog));
            self.asset_browser.focus_file_name = true;
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn asset_context_frame(&mut self, ctx: &egui::Context, blocked: bool) {
        if blocked {
            self.asset_browser.cancel_file_operations();
            return;
        }
        #[cfg(target_os = "linux")]
        if self
            .asset_browser
            .project_uses
            .as_ref()
            .is_some_and(|search| !search.window && !search.current(self))
        {
            self.asset_browser.cancel_file_operations();
            self.asset_import_error = Some(Text::ProjectUsesChanged.plain().into());
            return;
        }
        let dialog_action = self.asset_browser.show_file_dialog(ctx);
        let browser = &mut self.asset_browser;
        if browser.return_to_tile.is_some()
            && browser.context_action.is_none()
            && browser.file_dialog.is_none()
        {
            // egui gives no focus behind a dialog until the frame after it.
            if ctx.memory(egui::Memory::top_modal_layer).is_none() {
                browser.reveal_focus = browser.return_to_tile.take();
            }
            ctx.request_repaint();
        }
        #[cfg(target_os = "linux")]
        if self.asset_browser.file_dialog.is_none()
            && self
                .asset_browser
                .project_uses
                .as_ref()
                .is_some_and(|search| !search.window)
        {
            self.asset_browser.project_uses = None;
        }
        if let Some((catalog, action)) = dialog_action {
            match action {
                DialogAction::Script(target, name) => {
                    self.submit_manual_script_create(catalog, target, name);
                }
                #[cfg(windows)]
                DialogAction::Material(target, folder, name) => {
                    if let Err(error) = self.submit_new_material(&catalog, target, folder, name) {
                        self.asset_import_error = Some(error);
                    }
                }
                #[cfg(windows)]
                DialogAction::Move(request) => self.submit_move(*request),
                #[cfg(target_os = "linux")]
                DialogAction::File(action) => self.submit_asset_action(catalog, action),
            }
        }
        match self.asset_browser.context_action.take() {
            #[cfg(any(target_os = "linux", windows))]
            Some(ContextAction::ApplyImportScripts(id)) => {
                let ids = id.map_or_else(|| self.asset_browser.selected_ids(), |id| vec![id]);
                self.apply_import_scripts(ids);
            }
            #[cfg(any(target_os = "linux", windows))]
            Some(ContextAction::ApplyImportScriptsTo(folder)) => {
                self.apply_import_scripts_to_folder(&folder)
            }
            Some(ContextAction::AttachToAgent(key)) => {
                self.attach_asset_to_agent(Some(key));
                ctx.request_repaint();
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::CreateFolder(parent)) => {
                self.asset_browser.start_file_dialog(FileDialog::Folder {
                    parent,
                    name: String::new(),
                });
                ctx.request_repaint();
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::CreateAnimationClip(parent)) => {
                self.asset_browser.open_new_animation_clip(parent);
                ctx.request_repaint();
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::CreateMaterialFunction(parent)) => {
                self.asset_browser.open_new_material_function(parent);
                ctx.request_repaint();
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::CreatePhysicsMaterial(parent)) => {
                self.asset_browser.open_new_physics_material(parent);
                ctx.request_repaint();
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::CreateSpriteAtlas(parent)) => {
                self.asset_browser.open_new_sprite_atlas(parent);
                ctx.request_repaint();
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::CreatePrefabVariant { id, source }) => {
                let name = super::prefab_variants::default_variant_name(&source);
                self.asset_browser
                    .start_file_dialog(FileDialog::PrefabVariant {
                        base: id,
                        source,
                        name,
                    });
                ctx.request_repaint();
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::OpenScript { id, source }) => {
                if let Some(catalog) = self.asset_browser.catalog.clone() {
                    self.submit_asset_action(
                        catalog,
                        FileAction::OpenScript {
                            id,
                            source,
                            launch: self.workspace.prefs.external_editor.clone(),
                            diagnostic: None,
                        },
                    );
                }
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::Rename(source)) => {
                let stem = source
                    .file_name()
                    .and_then(|leaf| leaf.to_str())
                    .and_then(split_asset_filename)
                    .map(|(stem, _)| stem.to_owned())
                    .unwrap_or_else(|| {
                        source
                            .file_stem()
                            .map(|stem| stem.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    });
                self.asset_browser
                    .start_file_dialog(FileDialog::Rename { source, stem });
                ctx.request_repaint();
            }
            Some(ContextAction::Move { id, source }) => {
                #[cfg(windows)]
                let Some(hash) = self.move_hash(&id, &source) else {
                    self.asset_import_error = Some(Text::AssetMoveCatalogChanged.plain().into());
                    return;
                };
                self.asset_browser.start_file_dialog(FileDialog::Move {
                    id,
                    source,
                    folder: None,
                    #[cfg(windows)]
                    hash,
                    #[cfg(windows)]
                    folders: self.asset_browser.folder_ids.clone(),
                });
                ctx.request_repaint();
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::Delete(source)) => {
                // An unimportable file may still go to the project trash.
                // Only show references for a unique, accepted asset.
                self.asset_browser.project_uses = None;
                if let Some((id, path)) = self.uses_asset_at(&source) {
                    self.begin_project_uses(ctx, id, path, false);
                }
                self.asset_browser
                    .start_file_dialog(FileDialog::Delete(source));
                ctx.request_repaint();
            }
            #[cfg(any(target_os = "linux", windows))]
            Some(ContextAction::FindUses { id, source }) => {
                self.begin_project_uses(ctx, id, source, true);
                ctx.request_repaint();
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::Reveal(folder)) => {
                let result = (|| {
                    let root = self
                        .assets
                        .as_ref()
                        .ok_or(Text::AssetProjectUnavailable.plain())?
                        .root();
                    let folder = root
                        .join(folder)
                        .canonicalize()
                        .map_err(|_| "The folder is unavailable.")?;
                    if !folder.starts_with(root) || !folder.is_dir() {
                        return Err("The folder is outside the open project.");
                    }
                    crate::platform::shell::open_in_file_manager(&folder)
                        .map_err(|_| Text::AssetOpenFileManagerError.plain())?;
                    Ok(())
                })();
                if let Err(error) = result {
                    self.asset_import_error = Some(error.into());
                }
            }
            #[cfg(any(target_os = "linux", windows))]
            Some(ContextAction::CreateTerrain(image)) => {
                if let Some(catalog) = self.asset_browser.catalog.clone() {
                    let settings = Default::default();
                    let image = Some(image);
                    self.submit_terrain_edit(catalog, TerrainEdit::Create { image, settings });
                }
            }
            #[cfg(target_os = "linux")]
            Some(ContextAction::File(action)) => {
                if let Some(catalog) = self.asset_browser.catalog.clone() {
                    self.submit_asset_action(catalog, action);
                }
            }
            None => {}
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn open_project_error_source(
        &mut self,
        id: String,
        hash: String,
        line: Option<u32>,
    ) {
        let (Some(catalog), Some(info)) = (
            self.asset_browser.catalog.clone(),
            self.assets.as_ref().and_then(|store| store.asset_info(&id)),
        ) else {
            self.asset_import_error = Some(Text::LuaErrorSourceUnavailable.plain().into());
            return;
        };
        self.submit_asset_action(
            catalog,
            FileAction::OpenScript {
                id,
                source: PathBuf::from(&info.source),
                launch: self.workspace.prefs.external_editor.clone(),
                diagnostic: Some(ScriptLocation {
                    expected_hash: hash,
                    line,
                }),
            },
        );
    }

    #[cfg(windows)]
    fn move_hash(&self, id: &str, source: &Path) -> Option<String> {
        let browser = &self.asset_browser;
        let store = self.assets.as_ref()?;
        if !store.matches_identity(browser.catalog.as_ref()?)
            || browser.ambiguous_agent_assets.contains(id)
            || !browser.folder_ids.contains_key(source.parent()?)
        {
            return None;
        }
        let hash = |path: &str, hash: &String| (Path::new(path) == source).then(|| hash.clone());
        if let Some(info) = store.asset_info(id) {
            hash(&info.source, info.hash.as_ref()?)
        } else if let Some(model) = store.model(id) {
            hash(&model.source, &model.hash)
        } else if let Some(prefab) = self.prefab_files.get(id) {
            hash(&prefab.source, &prefab.hash)
        } else if let Some(material) = self.material_files.get(id) {
            hash(&material.source, &material.hash)
        } else {
            let clip = self
                .animation_clip_files
                .get(id)
                .or_else(|| self.timeline_files.get(id))?;
            hash(&clip.source, &clip.hash)
        }
    }

    #[cfg(windows)]
    fn submit_move(&mut self, request: MoveRequest) {
        if self.asset_import_busy() {
            self.asset_import_error = Some(Text::AssetOperationBusy.plain().into());
            return;
        }
        let expected = request
            .source
            .file_name()
            .map(|leaf| (request.id.clone(), request.folder.join(leaf)));
        let result = self
            .asset_watcher
            .as_ref()
            .ok_or_else(|| Text::AssetProjectUnavailable.plain().to_owned())
            .and_then(|worker| worker.move_to_folder(request));
        match result {
            Ok(reply) => {
                self.asset_import = Some(reply);
                self.asset_move = expected;
                self.asset_import_error = None;
            }
            Err(error) => self.asset_import_error = Some(error),
        }
    }

    #[cfg(target_os = "linux")]
    pub(super) fn submit_asset_action(&mut self, catalog: AssetStateIdentity, action: FileAction) {
        if self.asset_import_busy() {
            self.asset_import_error = Some(Text::AssetOperationBusy.plain().into());
            return;
        }
        let expected_move = match &action {
            FileAction::Move { id, source, folder } => source
                .file_name()
                .map(|leaf| (id.clone(), folder.join(leaf))),
            _ => None,
        };
        let result = self
            .asset_watcher
            .as_ref()
            .ok_or_else(|| Text::AssetProjectUnavailable.plain().to_owned())
            .and_then(|worker| worker.file_action(action, catalog));
        match result {
            Ok(reply) => {
                self.asset_import = Some(reply);
                self.asset_move = expected_move;
                self.asset_import_error = None;
            }
            Err(error) => self.asset_import_error = Some(error),
        }
    }

    /// Queue a new terrain file or a change to one.
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn submit_terrain_edit(&mut self, catalog: AssetStateIdentity, edit: TerrainEdit) {
        if self.asset_import_busy() {
            self.asset_import_error = Some(Text::AssetOperationBusy.plain().into());
            return;
        }
        let result = self
            .asset_watcher
            .as_ref()
            .ok_or_else(|| Text::AssetProjectUnavailable.plain().to_owned())
            .and_then(|worker| worker.edit_terrain(edit, catalog));
        match result {
            Ok(reply) => {
                self.asset_import = Some(reply);
                self.asset_import_error = None;
            }
            Err(error) => self.asset_import_error = Some(error),
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn select_moved_asset(&mut self, id: String, destination: &Path) {
        // The catalog for imported textures, scripts and meshes is only
        // part of Assets. Models and authored files have their own readers.
        let browser = &mut self.asset_browser;
        let current = browser.by_id.get(&id).is_some_and(|&index| {
            let row = &browser.rows[index];
            row.status == AssetStatus::Ready && Path::new(&row.source) == destination
        });
        if !current || browser.ambiguous_agent_assets.contains(&id) || !browser.reveal(&id) {
            self.asset_import_error = Some(Text::AssetMoveCatalogChanged.plain().into());
        }
    }

    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn select_created_material(&mut self, id: String, destination: &Path) {
        if self
            .material_files
            .get(&id)
            .is_some_and(|file| Path::new(&file.source) == destination)
        {
            self.asset_browser.reveal(&id);
        }
    }

    pub(super) fn place_asset(&mut self, drag: &AssetDrag, parent: Option<String>) {
        if self.runtime.in_play_mode() || !self.apply() {
            return;
        }
        let Some(store) = self
            .assets
            .as_ref()
            .filter(|store| store.matches_identity(&drag.catalog))
        else {
            let message = Text::AssetChanged.plain();
            if drag.prefab {
                self.report_prefab_result(Text::PrefabPlace, Err::<(), _>(message));
            } else {
                self.error = Some(message.into());
            }
            return;
        };
        if drag.prefab {
            let result = self.place_prefab(&drag.id, None, None, parent);
            self.report_prefab_result(Text::PrefabPlace, result);
            return;
        }
        let result = if store.model(&drag.id).is_some() {
            self.place_model(&drag.id, None, parent)
        } else if let Some(geometry) = drag.geometry(Some(store), &self.meshes) {
            let row = &self.asset_browser.rows[self.asset_browser.by_id[&drag.id]];
            let name = Path::new(&row.source)
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or(&row.id)
                .to_owned();
            self.create_object(None, &name, Some(geometry), parent, Transform::default())
        } else {
            self.error = Some(Text::AssetMeshUnavailable.plain().into());
            return;
        };
        self.error = result.err().map(|error| error.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{
        component_scene::{Component, ComponentScene, ComponentSession},
        Scene, Session,
    };
    use std::fs;

    #[test]
    fn thumbnail_demand_ignores_clipped_overscan_tiles() {
        let ctx = egui::Context::default();
        let row = AssetRow::new("model", "Assets/Mesh.glb", "Model", AssetStatus::Ready);
        let mut requested = Vec::new();
        ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let size = egui::vec2(88.0, 64.0);
            let clip = egui::Rect::from_min_size(ui.next_widget_position(), size);
            ui.set_clip_rect(clip);
            for index in 0..4 {
                asset_tile(
                    ui,
                    &row,
                    size,
                    48.0,
                    |_| {
                        requested.push(index);
                        None
                    },
                    false,
                );
            }
        })
        .textures_delta
        .clear();
        assert_eq!(requested, [0]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn project_uses_delete_keeps_unregistered_files_and_cancels_stale_confirmations() {
        use crate::scene_editor::component_workspace::prefab_marks::tests::{
            sample_editor, LANTERN,
        };
        use crate::scene_editor::project_scenes::tests::key;

        let (dir, mut editor) = sample_editor();
        let broken = "Assets/Broken.prefab";
        fs::write(dir.path().join(broken), b"{").unwrap();
        let store = rot_assets::AssetStore::open(dir.path()).unwrap();
        let (mut files, mut issues) = store.read_project_prefabs();
        editor.adopt_prefabs(&mut files, &mut issues);
        editor
            .asset_browser
            .refresh(&store, vec![], &issues, &files, &[]);
        editor.assets = Some(store);
        assert!(editor
            .asset_browser
            .rows
            .iter()
            .any(|row| row.source == broken && !row.registered));
        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        let draw = |editor: &mut ComponentWorkspace, events| {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| editor.asset_context_frame(ui.ctx(), false),
            )
            .textures_delta
            .clear();
        };
        let ask = |editor: &mut ComponentWorkspace, source: &str| {
            editor.asset_browser.context_action = Some(ContextAction::Delete(source.into()));
            draw(editor, vec![]);
            draw(editor, vec![]);
            assert!(
                editor.asset_browser.file_dialog.is_some(),
                "missing confirmation for {source}"
            );
        };

        ask(&mut editor, broken);
        assert!(editor.asset_browser.project_uses.is_none());
        draw(&mut editor, key(egui::Key::Escape));
        assert!(editor.asset_browser.file_dialog.is_none());
        assert_eq!(fs::read(dir.path().join(broken)).unwrap(), b"{");

        let accepted = editor.prefab_files[LANTERN].source.clone();
        let bytes = fs::read(dir.path().join(&accepted)).unwrap();
        ask(&mut editor, &accepted);
        assert!(editor.asset_browser.project_uses.is_some());
        draw(&mut editor, key(egui::Key::Escape));
        assert!(editor.asset_browser.file_dialog.is_none());
        assert!(editor.asset_browser.project_uses.is_none());
        ask(&mut editor, &accepted);
        editor.prefab_files.get_mut(LANTERN).unwrap().hash = "replacement".into();
        draw(&mut editor, key(egui::Key::Enter));
        assert!(editor.asset_browser.file_dialog.is_none());
        assert!(editor.asset_browser.project_uses.is_none());
        assert_eq!(
            editor.asset_import_error.as_deref(),
            Some(Text::ProjectUsesChanged.plain())
        );
        assert_eq!(fs::read(dir.path().join(accepted)).unwrap(), bytes);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn asset_file_dialog_uses_enter_and_escape() {
        let project = tempfile::tempdir().unwrap();
        let store = rot_assets::AssetStore::open(project.path()).unwrap();
        let mut browser = Browser {
            catalog: Some(store.state_identity()),
            ..Browser::default()
        };
        let ctx = egui::Context::default();
        let frame = |browser: &mut Browser, events| {
            let mut action = None;
            ctx.run_ui(
                egui::RawInput {
                    events,
                    focused: true,
                    ..Default::default()
                },
                |ui| action = browser.show_file_dialog(ui.ctx()),
            )
            .textures_delta
            .clear();
            action
        };
        let press = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };

        browser.open_new_folder();
        frame(&mut browser, Vec::new());
        frame(&mut browser, vec![egui::Event::Text("Props".into())]);
        let (_, action) = frame(&mut browser, vec![press(egui::Key::Enter)]).unwrap();
        assert!(matches!(
            action, DialogAction::File(FileAction::CreateFolder { parent, name }) if parent == Path::new("Assets") && name == "Props"
        ));

        let open_script = |browser: &mut Browser| {
            browser.start_script_dialog(
                store.state_identity(),
                ManualScriptTarget {
                    project: ProjectDirectory::capture(project.path()).unwrap(),
                    parent: "Assets/Props".into(),
                    template: ScriptTemplate::WalkController,
                },
            );
        };
        open_script(&mut browser);
        frame(&mut browser, Vec::new());
        frame(
            &mut browser,
            vec![egui::Event::Text("Rail Signal.lua".into())],
        );
        let (_, action) = frame(&mut browser, vec![press(egui::Key::Enter)]).unwrap();
        assert!(
            matches!(action, DialogAction::Script(ManualScriptTarget { parent, template: ScriptTemplate::WalkController, .. }, name)
            if parent == Path::new("Assets/Props") && name == "Rail Signal.lua")
        );

        open_script(&mut browser);
        frame(&mut browser, Vec::new());
        assert!(frame(&mut browser, vec![press(egui::Key::Escape)]).is_none());
        assert!(!browser.file_dialog_open());

        browser.start_file_dialog(FileDialog::Delete("Assets/Prop.obj".into()));
        frame(&mut browser, Vec::new());
        assert!(frame(&mut browser, vec![press(egui::Key::Escape)]).is_none());
        assert!(!browser.file_dialog_open());
    }

    #[test]
    fn generated_mesh_name_follows_the_model_rename_with_the_same_reference() {
        use crate::scene_editor::component_inspector::geometry_name;

        let project = tempfile::tempdir().unwrap();
        let folder = project.path().join("Assets");
        fs::create_dir(&folder).unwrap();
        let source = "Sliding Gate.glb";
        let destination = "Loading Gate.glb";
        fs::write(
            folder.join(source),
            include_bytes!("../../../../examples/rot-yard/Assets/Sliding Gate.glb"),
        )
        .unwrap();
        fs::write(
            folder.join(format!("{source}.rotmeta")),
            r#"{"id":"sliding-gate-model"}"#,
        )
        .unwrap();
        let (mut store, diagnostics) =
            rot_assets::AssetStore::open_project(project.path()).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let model = store.model("sliding-gate-model").unwrap();
        let mesh = model
            .nodes
            .values()
            .find(|node| node.mesh_id.is_some())
            .unwrap();
        let mesh_id = mesh.mesh_id.clone().unwrap();
        // An older catalog may retain the mesh and path without a parent entry.
        assert_eq!(
            model_mesh_label(source, model, "Gate frame/Sliding Gate Panel", mesh),
            "Sliding Gate.glb · Gate frame / Sliding Gate Panel"
        );
        let unrepresentable = format!(" node-{}/Sliding Gate Panel", usize::MAX);
        assert_eq!(
            model_mesh_label(source, model, &unrepresentable, mesh),
            "Sliding Gate.glb · Node / Sliding Gate Panel"
        );
        let geometry = Geometry::Imported {
            asset: mesh_id.clone(),
        };
        let mut browser = Browser::default();
        browser.refresh(&store, Vec::new(), &[], &[], &[]);
        assert_eq!(
            geometry_name(&geometry, &browser),
            "Sliding Gate.glb · Sliding Gate Panel"
        );

        fs::rename(folder.join(source), folder.join(destination)).unwrap();
        fs::rename(
            folder.join(format!("{source}.rotmeta")),
            folder.join(format!("{destination}.rotmeta")),
        )
        .unwrap();
        let issues = store.reconcile_project_files(&BTreeSet::new(), || true);
        assert!(issues.is_empty(), "{issues:?}");
        browser.refresh(&store, Vec::new(), &issues, &[], &[]);
        assert_eq!(
            geometry_name(&geometry, &browser),
            "Loading Gate.glb · Sliding Gate Panel"
        );
        assert!(store.mesh(&mesh_id).is_some());
        let owner = store.model_mesh_owner(&mesh_id).unwrap();
        assert!(browser.reveal(&owner.id));
        assert_eq!(browser.rows[browser.by_id[&owner.id]].label, destination);
        let missing = Geometry::Imported {
            asset: "missing-mesh".into(),
        };
        assert_eq!(geometry_name(&missing, &browser), "missing-mesh");
    }

    #[test]
    fn git_status_marks_tiles_and_tooltips() {
        let mut browser = Browser {
            rows: vec![
                AssetRow::new("gate", "Assets/Gate.lua", "Script", AssetStatus::Ready),
                AssetRow::new("crate", "Assets/Crate.glb", "Model", AssetStatus::Ready),
                AssetRow::new("rock", "Assets/Rock é.png", "Texture", AssetStatus::Ready),
                AssetRow::new("kept", "Assets/Kept.lua", "Script", AssetStatus::Ready),
            ],
            ..Browser::default()
        };
        let id = "0".repeat(40);
        let output = format!(
            "# branch.oid {id}\0# branch.head main\0\
             1 .M N... 100644 100644 100644 {id} {id} game/Assets/Gate.lua\0\
             1 .M N... 100644 100644 100644 {id} {id} game/Assets/Crate.glb.rotmeta\0\
             ? game/Assets/Rock é.png\0"
        );
        let status = super::super::super::version_control::parse(output.as_bytes(), "game/");
        browser.set_version_control(Some(Arc::new(status)));
        let marks: Vec<_> = browser.rows.iter().map(|row| row.vcs).collect();
        assert_eq!(
            marks,
            [
                Some(FileStatus::Modified),
                Some(FileStatus::Modified),
                Some(FileStatus::New),
                None
            ]
        );
        assert_eq!(
            browser.rows[2].details,
            "Texture · Ready\nAssets/Rock é.png\nVersion control: New"
        );
        assert_eq!(browser.rows[3].details, "Script · Ready\nAssets/Kept.lua");

        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        let letters = |row: &AssetRow| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                asset_tile(ui, row, egui::vec2(88.0, 88.0), 64.0, |_| None, false);
            });
            output.textures_delta.clear();
            output
                .shapes
                .iter()
                .filter_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text.len() == 1 => {
                        Some(text.galley.job.text.clone())
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(letters(&browser.rows[0]).contains(&"M".to_owned()));
        assert!(letters(&browser.rows[2]).contains(&"N".to_owned()));
        assert!(!letters(&browser.rows[3]).contains(&"M".to_owned()));

        browser.set_version_control(None);
        assert!(browser.rows.iter().all(|row| row.vcs.is_none()));
        assert_eq!(browser.rows[0].details, "Script · Ready\nAssets/Gate.lua");
    }

    #[test]
    fn keyboard_focus_identifies_truncated_model_and_script_tiles() {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.enable_accesskit();
        let mut rows = [
            AssetRow::new(
                "model",
                "Assets/Sliding Gate.glb",
                "Model",
                AssetStatus::Ready,
            ),
            AssetRow::new(
                "script",
                "Assets/Sliding Gate Motion.lua",
                "Script",
                AssetStatus::Ready,
            ),
        ];
        for row in &mut rows {
            row.details = format!("{} · {}\n{}", row.kind, row.status_label(), row.source);
        }
        let paint = |key: Option<egui::Key>| {
            let mut clicked = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events: key
                        .into_iter()
                        .map(|key| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        })
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    ui.horizontal(|ui| {
                        for row in &rows {
                            let response =
                                asset_tile(ui, row, egui::vec2(88.0, 88.0), 64.0, |_| None, false);
                            assert!(!response.hovered());
                            if response.clicked() {
                                clicked = Some(row.id.as_str());
                            }
                        }
                    });
                },
            );
            output.textures_delta.clear();
            let tree = output.platform_output.accesskit_update.unwrap();
            let focused = tree.nodes.into_iter().find_map(|(id, node)| {
                (id == tree.focus)
                    .then(|| node.label().map(str::to_owned))
                    .flatten()
            });
            let labels: Vec<_> = output
                .shapes
                .iter()
                .filter_map(|shape| {
                    if let egui::Shape::Text(text) = &shape.shape {
                        Some(text.galley.job.text.clone())
                    } else {
                        None
                    }
                })
                .collect();
            (focused, labels, clicked)
        };
        paint(None::<egui::Key>);
        for row in &rows {
            paint(Some(egui::Key::Tab));
            let (focused, text, clicked) = paint(None);
            assert_eq!(focused.as_deref(), Some(row.label.as_str()));
            assert!(
                text.contains(&row.details),
                "missing {} details in {text:?}",
                row.id
            );
            assert_eq!(clicked, None);
            assert_eq!(paint(Some(egui::Key::Enter)).2, Some(row.id.as_str()));
        }
    }

    #[test]
    fn visual_scripts_show_their_kind_and_match_the_script_filter() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir_all(root.join("Assets")).unwrap();
        let mut store = rot_assets::AssetStore::open(root).unwrap();
        for (id, source, bytes) in [
            ("lua", "Assets/Gate.lua", &b"return {}"[..]),
            ("visual", "Assets/Door.vscript", br#"{ "events": [] }"#),
        ] {
            fs::write(root.join(source), bytes).unwrap();
            store.import(id, source).unwrap();
        }
        let mut browser = Browser::default();
        browser.refresh(&store, Vec::new(), &[], &[], &[]);
        let kind = |id: &str| browser.rows[browser.by_id[id]].kind;
        assert_eq!(kind("visual"), "Visual Script");
        assert_eq!(kind("lua"), "Script");
        browser.type_filter = Some(Text::ComponentScript);
        browser.filter();
        assert_eq!(browser.visible.len(), 2);
    }

    #[test]
    fn asset_type_combines_with_folder_search_and_catalog_refresh() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let nested = root.join("Assets/Depot");
        fs::create_dir_all(&nested).unwrap();
        let mesh = b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n";
        let mut store = rot_assets::AssetStore::open(root).unwrap();
        for (id, source, bytes) in [
            ("top-mesh", "Assets/Rail.obj", &mesh[..]),
            ("nested-mesh", "Assets/Depot/Rail.obj", &mesh[..]),
            ("nested-script", "Assets/Depot/Rail.lua", b"return nil"),
        ] {
            fs::write(root.join(source), bytes).unwrap();
            store.import(id, source).unwrap();
        }

        let mut browser = Browser::default();
        let visible = |browser: &Browser| {
            browser
                .visible
                .iter()
                .map(|&index| browser.rows[index].id.clone())
                .collect::<Vec<_>>()
        };
        browser.refresh(&store, Vec::new(), &[], &[], &[]);
        assert_eq!(visible(&browser), ["top-mesh"]);
        browser.selected = Some("top-mesh".into());

        browser.type_filter = Some(Text::ComponentScript);
        browser.filter();
        assert!(visible(&browser).is_empty());
        assert!(browser.selected.is_none());
        browser.query = "  rAiL  ".into();
        browser.filter();
        assert_eq!(visible(&browser), ["nested-script"]);
        browser.selected = Some("nested-script".into());

        let ctx = egui::Context::default();
        let frame = |browser: &mut Browser, events| {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    browser.show(
                        ui,
                        &BTreeMap::new(),
                        &BTreeMap::new(),
                        Some(&store),
                        false,
                        BrowserActions {
                            script_project: Default::default(),
                            place: false,
                            prefabs: false,
                            place_prefabs: false,
                            #[cfg(any(target_os = "linux", windows))]
                            find_uses: true,
                            #[cfg(any(target_os = "linux", windows))]
                            attach_agent_shortcut: None,
                        },
                    );
                },
            )
            .textures_delta
            .clear();
        };
        let key = |key| {
            [true, false]
                .into_iter()
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .collect()
        };
        browser.focus_search = true;
        frame(&mut browser, vec![]);
        let search_focus = ctx.memory(|memory| memory.focused()).unwrap();
        frame(&mut browser, key(egui::Key::Tab));
        assert_ne!(ctx.memory(|memory| memory.focused()), Some(search_focus));
        frame(&mut browser, key(egui::Key::Enter));
        assert!(browser.query.is_empty());
        assert_eq!(ctx.memory(|memory| memory.focused()), Some(search_focus));
        assert_eq!(browser.folder, Path::new("Assets"));
        assert_eq!(browser.type_filter, Some(Text::ComponentScript));
        assert!(visible(&browser).is_empty());
        assert_eq!(browser.selected.as_deref(), Some("nested-script"));
        browser.refresh(&store, Vec::new(), &[], &[], &[]);
        assert_eq!(browser.selected.as_deref(), Some("nested-script"));

        browser.folder = "Assets/Depot".into();
        browser.query.clear();
        browser.filter();
        assert_eq!(visible(&browser), ["nested-script"]);
        assert_eq!(browser.selected.as_deref(), Some("nested-script"));
        fs::write(nested.join("Support.lua"), "return nil").unwrap();
        store.import("support", "Assets/Depot/Support.lua").unwrap();
        browser.refresh(&store, Vec::new(), &[], &[], &[]);
        assert_eq!(browser.type_filter, Some(Text::ComponentScript));
        assert_eq!(visible(&browser), ["nested-script", "support"]);
        assert_eq!(browser.selected.as_deref(), Some("nested-script"));

        browser.type_filter = None;
        browser.filter();
        assert_eq!(visible(&browser).len(), 3);
        assert_eq!(browser.selected.as_deref(), Some("nested-script"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn agent_asset_entry_points_keep_the_clicked_id_in_its_document() {
        use crate::workspace::Action;
        use rot_scene::component_scene::PrefabSource;

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let mut store = rot_assets::AssetStore::open(root).unwrap();
        for (folder, id) in [("A", "rail-a"), ("B", "rail-b")] {
            let source = format!("Assets/{folder}/Rail.obj");
            fs::create_dir_all(root.join("Assets").join(folder)).unwrap();
            fs::write(root.join(&source), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
            store.import(id, &source).unwrap();
        }
        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let prefab_id = "fixture-prefab";
        let prefab_source = "Assets/Fixture.prefab";
        let bytes = PrefabSource::from_selection(&scene, &scene.objects[0].id)
            .unwrap()
            .bytes()
            .unwrap();
        rot_assets::publish_project_prefab(root, prefab_source, prefab_id, None, Some(&bytes))
            .unwrap();
        let prefab = PrefabFile::from_bytes(prefab_id.into(), prefab_source.into(), bytes.into());
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &[], std::slice::from_ref(&prefab), &[]);
        editor.assets = Some(store);
        editor.prefab_files.insert(prefab_id.into(), prefab.clone());

        let attach = |id: &str, category| {
            ContextAction::AttachToAgent(AssetAttachmentKey::asset(id.into(), category))
        };
        let ctx = egui::Context::default();
        editor.asset_browser.selected = Some("rail-a".into());
        editor.asset_browser.context_action =
            Some(attach("rail-b", AssetAttachmentCategory::Imported));
        editor.asset_context_frame(&ctx, false);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some("rail-b"));
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("rail-a"));
        assert!(editor.agent_panel_visible());

        editor.command(Action::AttachAssetToAgent);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some("rail-a"));
        editor.asset_browser.context_action =
            Some(attach(prefab_id, AssetAttachmentCategory::Prefab));
        editor.asset_context_frame(&ctx, false);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some(prefab_id));
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("rail-a"));

        editor.command(Action::AttachAssetToAgent);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some("rail-a"));
        editor.asset_browser.selected = Some(prefab_id.into());
        assert!(editor.can_attach_selected_asset_to_agent());
        editor.command(Action::AttachAssetToAgent);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some(prefab_id));

        editor.asset_browser.context_action =
            Some(attach("rail-b", AssetAttachmentCategory::Imported));
        editor.open_prefab_stage(prefab_id).unwrap();
        editor.asset_context_frame(&ctx, false);
        assert_eq!(editor.agent_panel.attached_asset_id(), None);

        editor.asset_browser.context_action =
            Some(attach("rail-b", AssetAttachmentCategory::Imported));
        editor.leave_prefab_stage().unwrap();
        editor.asset_context_frame(&ctx, false);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some(prefab_id));
        assert!(editor.agent_panel.take_request().is_none());

        let material = MaterialFile::from_bytes(
            prefab_id.into(),
            "Assets/A Shared ID.material.json".into(),
            include_bytes!("../../../../examples/content/material-instances/Assets/Materials/Painted Metal.material.json")
                .as_slice()
                .into(),
        );
        let mut ambiguous = Browser::default();
        ambiguous.refresh(
            editor.assets.as_ref().unwrap(),
            Vec::new(),
            &[],
            &[prefab],
            &[material],
        );
        ambiguous.selected = Some(prefab_id.into());
        assert_eq!(
            ambiguous.rows[ambiguous.by_id[prefab_id]].agent_attachment_category(),
            Some(AssetAttachmentCategory::Prefab)
        );
        assert!(ambiguous.selected_agent_asset().is_none());
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn agent_material_attachment_keeps_clicked_id_and_rejects_ambiguous_selection() {
        use crate::workspace::Action;

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let mut store = rot_assets::AssetStore::open(root).unwrap();
        fs::create_dir_all(root.join("Assets")).unwrap();
        fs::write(
            root.join("Assets/Rail.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        store.import("shared", "Assets/Rail.obj").unwrap();
        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let material = |id: &str, directory: &str| {
            MaterialFile::from_bytes(
                id.into(),
                format!("Assets/{directory}/Painted Metal.material.json"),
                include_bytes!("../../../../examples/content/material-instances/Assets/Materials/Painted Metal.material.json")
                    .as_slice().into(),
            )
        };
        let mut materials = vec![
            material("metal-a", "A"),
            material("metal-b", "B"),
            material("shared", "Shared"),
        ];
        let mut issues = Vec::new();
        editor.adopt_material_files(&mut materials, &mut issues);
        assert!(issues.is_empty());
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &issues, &[], &materials);
        editor.assets = Some(store);

        editor.asset_browser.selected = Some("metal-a".into());
        editor.asset_browser.context_action = Some(ContextAction::AttachToAgent(
            AssetAttachmentKey::asset("metal-b".into(), AssetAttachmentCategory::Material),
        ));
        editor.asset_context_frame(&egui::Context::default(), false);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some("metal-b"));
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("metal-a"));

        editor.command(Action::AttachAssetToAgent);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some("metal-a"));
        editor.asset_browser.selected = Some("shared".into());
        assert!(editor.asset_browser.selected_agent_asset().is_none());
        assert!(!editor.can_attach_selected_asset_to_agent());
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn agent_model_attachment_uses_the_accepted_model_and_keeps_selection() {
        use crate::scene_editor::agent_panel::AssetAttachment;
        use crate::workspace::Action;

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let model_bytes = include_bytes!("../../../../examples/content/auto-lod/Assets/Rock.glb");
        for (folder, id) in [("A", "model-a"), ("B", "model-b")] {
            let folder = root.join("Assets").join(folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("Rock.glb"), model_bytes).unwrap();
            fs::write(
                folder.join("Rock.glb.rotmeta"),
                format!(r#"{{"id":"{id}"}}"#),
            )
            .unwrap();
        }
        let pending = "Assets/B/Pending.glb";
        fs::write(root.join(pending), b"incomplete GLB").unwrap();
        let mut store = rot_assets::AssetStore::open(root).unwrap();
        let issues = store.reconcile_project_files(&BTreeSet::new(), || true);
        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let same_id_prefab = PrefabFile::from_bytes(
            "model-b".into(),
            "Assets/B/Coin.prefab".into(),
            include_bytes!("../../../../examples/content/animation-clips/Assets/Coin.prefab")
                .as_slice()
                .into(),
        );
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &issues, &[same_id_prefab], &[]);
        editor.assets = Some(store);
        let row = editor
            .asset_browser
            .rows
            .iter()
            .find(|row| row.source == pending)
            .unwrap();
        assert_eq!(row.kind, "Model");
        assert!(row.agent_attachment_category().is_none());

        let category = AssetAttachmentCategory::Model;
        assert!(editor.agent_asset_reference(pending, category).is_none());
        editor.asset_browser.selected = Some("model-a".into());
        editor.asset_browser.context_action = Some(ContextAction::AttachToAgent(
            AssetAttachmentKey::asset("model-b".into(), category),
        ));
        editor.asset_context_frame(&egui::Context::default(), false);
        let key = editor.agent_panel.attached_asset_key().unwrap();
        assert_eq!(key.id, "model-b");
        assert_eq!(key.category, category);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("model-a"));
        let snapshot = AssetAttachment::from_reference(
            editor.agent_asset_reference("model-b", category).unwrap(),
        );

        editor.command(Action::AttachAssetToAgent);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some("model-a"));
        editor.asset_browser.selected = Some("model-b".into());
        assert!(!editor.can_attach_selected_asset_to_agent());

        let folder = root.join("Assets/B");
        fs::rename(folder.join("Rock.glb"), folder.join("Moved Rock.glb")).unwrap();
        fs::rename(
            folder.join("Rock.glb.rotmeta"),
            folder.join("Moved Rock.glb.rotmeta"),
        )
        .unwrap();
        editor
            .assets
            .as_mut()
            .unwrap()
            .reconcile_project_files(&BTreeSet::new(), || true);
        assert!(!snapshot.matches(editor.agent_asset_reference("model-b", category).unwrap()));
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn agent_model_clip_chooser_resolves_the_clicked_model_and_keeps_selection() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let bytes = include_bytes!("../../../../examples/content/root-motion/Assets/Walker.glb");
        let mut store = AssetStore::open(root).unwrap();
        for (source, id) in [
            ("Assets/A/Walker.glb", "walker-a"),
            ("Assets/B/Walker.glb", "walker-b"),
        ] {
            let path = root.join(source);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
            store.import_glb_at(store.revision(), id, source).unwrap();
        }
        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &[], &[], &[]);

        let mut stale_row = AssetRow::new(
            "walker-b",
            "Assets/A/Walker.glb",
            "Model",
            AssetStatus::Ready,
        );
        stale_row.model = true;
        assert!(stale_row.model_with_clips(Some(&store)).is_none());
        let row = &editor.asset_browser.rows[editor.asset_browser.by_id["walker-b"]];
        let model = row.model_with_clips(Some(&store)).unwrap();
        let name = "WalkBack";
        let id = &model.clips[name].id;
        assert_ne!(id, &store.model("walker-a").unwrap().clips[name].id);
        let key = AssetAttachmentKey::model_clip(id, &model.id, name);
        let wrong_owner = AssetAttachmentKey::model_clip(id, "walker-a", name);
        let clip_id = id.clone();
        editor.assets = Some(store);
        editor.asset_browser.selected = Some("walker-a".into());
        editor.asset_browser.context_action = Some(ContextAction::AttachToAgent(key));
        let ctx = egui::Context::default();
        editor.asset_context_frame(&ctx, false);

        assert_eq!(
            editor.agent_panel.attached_asset_id(),
            Some(clip_id.as_str())
        );
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("walker-a"));
        assert!(editor.agent_attachment_reference(&wrong_owner).is_none());
        assert_eq!(editor.session.scene(), &scene);
        assert!(editor.agent_panel.take_request().is_none());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn agent_animation_clip_attachment_uses_the_clicked_kind_and_ready_clip() {
        use crate::scene_editor::agent_panel::AssetAttachment;
        use crate::workspace::Action;
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        use rot_scene::{Scene, Session};

        let root = tempfile::tempdir().unwrap();
        let store = rot_assets::AssetStore::open(root.path()).unwrap();
        let path = root.path().join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let valid =
            include_bytes!("../../../../examples/content/animation-clips/Assets/Bob.anim.json");
        let clip = |id: &str, source: &str, bytes: &[u8]| rot_assets::AnimationClipFile {
            id: id.into(),
            source: source.into(),
            hash: "fixture-digest".into(),
            bytes: bytes.into(),
        };
        let invalid = "Assets/Broken.anim.json";
        let mut clips = vec![
            clip("clip-a", "Assets/A/Bob.anim.json", valid),
            clip("clip-b", "Assets/B/Bob.anim.json", valid),
            clip("invalid", invalid, b"bad clip"),
        ];
        let mut issues = Vec::new();
        editor.adopt_animation_clips(&mut clips, &mut issues);
        assert_eq!(clips.len(), 2);
        assert_eq!(issues.len(), 1);
        // The shared browser also lists Timeline files outside the clip map.
        let timeline = "Assets/Gate.timeline.json";
        clips.push(clip("timeline", timeline, b""));
        editor.asset_browser.set_clips(&clips);
        let same_id_prefab = PrefabFile::from_bytes(
            "clip-b".into(),
            "Assets/Coin.prefab".into(),
            include_bytes!("../../../../examples/content/animation-clips/Assets/Coin.prefab")
                .as_slice()
                .into(),
        );
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &issues, &[same_id_prefab], &[]);
        editor.assets = Some(store);
        let broken = editor
            .asset_browser
            .rows
            .iter()
            .find(|row| row.source == invalid)
            .unwrap();
        assert!(broken.agent_attachment_category().is_none());

        let timeline = editor
            .asset_browser
            .rows
            .iter()
            .find(|row| row.source == timeline)
            .unwrap();
        assert!(timeline.agent_attachment_category().is_none());

        let category = AssetAttachmentCategory::AnimationClip;
        assert!(editor.agent_asset_reference("timeline", category).is_none());
        editor.asset_browser.selected = Some("clip-a".into());
        editor.asset_browser.context_action = Some(ContextAction::AttachToAgent(
            AssetAttachmentKey::asset("clip-b".into(), category),
        ));
        editor.asset_context_frame(&egui::Context::default(), false);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some("clip-b"));
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("clip-a"));
        editor.command(Action::AttachAssetToAgent);
        assert_eq!(editor.agent_panel.attached_asset_id(), Some("clip-a"));

        editor.asset_browser.selected = Some("clip-b".into());
        assert!(!editor.can_attach_selected_asset_to_agent());
        assert!(editor.agent_asset_reference("invalid", category).is_none());
        let snapshot = AssetAttachment::from_reference(
            editor.agent_asset_reference("clip-a", category).unwrap(),
        );
        editor
            .animation_clip_files
            .get_mut("clip-a")
            .unwrap()
            .source = "Assets/Moved/Bob.anim.json".into();
        assert!(!snapshot.matches(editor.agent_asset_reference("clip-a", category).unwrap()));
        editor.animation_clip_files.remove("clip-a");
        assert!(editor.agent_asset_reference("clip-a", category).is_none());
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn reveal_mesh_uses_exact_asset_identity_and_focused_tile() {
        use rot_assets::fixtures::animated_glb;

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        for side in ["A", "B"] {
            let folder = root.join("Assets").join(side);
            fs::create_dir_all(&folder).unwrap();
            fs::write(
                folder.join("Rail.obj"),
                "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
            )
            .unwrap();
        }
        let obj = "Assets/B/Rail.obj";
        let glb = "Assets/B/Rail.glb";
        fs::write(root.join(glb), animated_glb(Default::default())).unwrap();
        let mut store = rot_assets::AssetStore::open(root).unwrap();
        store.import("rail-a", "Assets/A/Rail.obj").unwrap();
        store.import("rail-b", obj).unwrap();
        let model = store
            .import_glb_at(store.revision(), "rail-model", glb)
            .unwrap();
        let mesh = model.nodes["Rig/Arm"].mesh_id.clone().unwrap();
        fs::write(root.join(glb), b"bad refresh").unwrap();
        assert!(store.refresh_glb_at(store.revision(), &model.id).is_err());

        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.assets = Some(store);
        editor
            .asset_browser
            .refresh(editor.assets.as_ref().unwrap(), Vec::new(), &[], &[], &[]);
        let selection = editor.selection.clone();
        editor.asset_browser.selected = Some("rail-a".into());
        editor.asset_browser.query = "other".into();
        editor.asset_browser.type_filter = Some(Text::ComponentScript);
        editor.asset_browser.open = false;

        editor.reveal_mesh_in_assets("unknown");
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("rail-a"));
        assert_eq!(editor.asset_browser.query, "other");
        assert!(!editor.asset_browser.open);

        editor.inspector_scrub =
            editor.begin_inspector_scrub(vec![editor.selected_index.unwrap_or(0)]);
        assert!(editor.inspector_scrub.is_some());
        editor.reveal_mesh_in_assets("rail-b");
        assert!(editor.inspector_scrub.is_some());
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("rail-a"));
        editor.rebuild_draft();

        editor.reveal_mesh_in_assets("rail-b");
        assert!(editor.asset_browser.open);
        assert_eq!(editor.asset_browser.folder, Path::new("Assets/B"));
        assert!(
            editor.asset_browser.query.is_empty() && editor.asset_browser.type_filter.is_none()
        );
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("rail-b"));
        assert_eq!(editor.asset_browser.reveal_focus.as_deref(), Some("rail-b"));

        editor.reveal_mesh_in_assets(&mesh);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("rail-model"));
        assert_eq!(
            editor.asset_browser.reveal_focus.as_deref(),
            Some("rail-model")
        );
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.selection, selection);
        assert_eq!(editor.session.revision(), 0);
        assert!(!editor.session.is_dirty());

        let ctx = egui::Context::default();
        let mut focused_selection = None;
        let mut draw = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    focused_selection = editor
                        .asset_browser
                        .show(
                            ui,
                            &editor.meshes,
                            &editor.textures,
                            editor.assets.as_ref(),
                            false,
                            BrowserActions {
                                script_project: Default::default(),
                                place: false,
                                prefabs: false,
                                place_prefabs: false,
                                #[cfg(any(target_os = "linux", windows))]
                                find_uses: true,
                                #[cfg(any(target_os = "linux", windows))]
                                attach_agent_shortcut: None,
                            },
                        )
                        .0;
                },
            );
            output.textures_delta.clear();
        };
        draw(Vec::new());
        draw(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        assert_eq!(focused_selection.as_deref(), Some("rail-model"));
    }

    #[cfg(windows)]
    #[test]
    fn imported_attachment_refuses_a_duplicate_sidecar_for_a_last_good_asset() {
        let project = tempfile::tempdir().unwrap();
        let assets = project.path().join("Assets");
        fs::create_dir(&assets).unwrap();
        fs::write(assets.join("Marker.lua"), "return {}").unwrap();
        let (mut store, issues) = AssetStore::open_project(project.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let id = store.infos().next().unwrap().id.clone();
        let files = BTreeMap::new();
        let resolved = BTreeMap::new();
        let prefabs = BTreeMap::new();
        let clips = BTreeMap::new();
        let is_available = |browser: &Browser, store: &AssetStore| {
            browser
                .agent_asset_reference(
                    Some(store),
                    &prefabs,
                    MaterialAttachmentCatalog {
                        files: &files,
                        resolved: &resolved,
                    },
                    &clips,
                    &id,
                    AssetAttachmentCategory::Imported,
                )
                .is_some()
        };
        let mut browser = Browser::default();
        browser.refresh(&store, Vec::new(), &[], &[], &[]);
        assert!(is_available(&browser, &store));

        fs::write(assets.join("Duplicate.lua"), "return {}").unwrap();
        fs::copy(
            assets.join("Marker.lua.rotmeta"),
            assets.join("Duplicate.lua.rotmeta"),
        )
        .unwrap();
        let issues = store.reconcile_project_files(
            &BTreeSet::from(["Assets/Marker.lua".into(), "Assets/Duplicate.lua".into()]),
            || true,
        );
        assert_eq!(store.asset_info(&id).unwrap().status, AssetStatus::Ready);
        assert!(issues.iter().any(|issue| issue.path == "Assets/Marker.lua"));
        browser.refresh(&store, Vec::new(), &issues, &[], &[]);
        assert!(!is_available(&browser, &store));
    }

    #[cfg(windows)]
    #[test]
    fn material_attachment_uses_exact_ready_row_and_live_catalog() {
        use crate::workspace::Action;

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let store = AssetStore::open(root).unwrap();
        let solid = include_bytes!(
            "../../../../examples/content/material-instances/Assets/Materials/Painted Metal.material.json"
        );
        let broken = include_bytes!(
            "../../../../examples/content/material-instances/Assets/Materials/Worn Red.material.json"
        );
        let a = "Assets/A/Paint.material.json";
        let b = "Assets/B/Paint.material.json";
        let invalid = "Assets/Invalid.material.json";
        for (id, source, bytes) in [
            ("paint-a", a, solid.as_slice()),
            ("paint-b", b, solid.as_slice()),
            ("paint-invalid", invalid, b"invalid".as_slice()),
            (
                "paint-broken",
                "Assets/Broken.material.json",
                broken.as_slice(),
            ),
        ] {
            fs::create_dir_all(root.join(source).parent().unwrap()).unwrap();
            rot_assets::publish_project_material(root, source, id, None, Some(bytes)).unwrap();
        }
        let (mut materials, mut issues) = store.read_project_materials();
        assert!(issues.is_empty(), "{issues:?}");
        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_material_files(&mut materials, &mut issues);
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &issues, &[], &materials);
        editor.assets = Some(store);

        let category = AssetAttachmentCategory::Material;
        editor.asset_browser.selected = Some("paint-a".into());
        editor.asset_browser.context_action = Some(ContextAction::AttachToAgent(
            AssetAttachmentKey::asset("paint-b".into(), category),
        ));
        editor.asset_context_frame(&egui::Context::default(), false);
        let attached = editor.agent_panel.attached_asset().unwrap().clone();
        assert_eq!(attached.key.id, "paint-b");
        assert_eq!(attached.key.category, category);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some("paint-a"));
        assert!(editor.agent_panel_visible());
        assert!(attached.matches(editor.agent_attachment_reference(&attached.key).unwrap()));
        assert!(editor.prepare_agent_asset_source(&attached).is_some());
        assert!(editor
            .agent_asset_reference("paint-b", AssetAttachmentCategory::Imported)
            .is_none());

        assert!(editor.can_attach_selected_asset_to_agent());
        editor.command(Action::AttachAssetToAgent);
        assert_eq!(
            editor.agent_panel.attached_asset_key().unwrap().id,
            "paint-a"
        );
        for id in ["paint-broken", invalid] {
            editor.asset_browser.selected = Some(id.into());
            assert!(!editor.can_attach_selected_asset_to_agent());
            assert!(editor.agent_asset_reference(id, category).is_none());
        }

        let file = editor.material_files.remove("paint-b").unwrap();
        assert!(editor.agent_attachment_reference(&attached.key).is_none());
        editor.material_files.insert(
            "paint-b".into(),
            MaterialFile::from_bytes("paint-b".into(), a.into(), file.bytes.clone()),
        );
        assert!(editor.agent_attachment_reference(&attached.key).is_none());
        editor.material_files.insert("paint-b".into(), file.clone());
        editor.material_resolved.get_mut("paint-b").unwrap().hash = "changed".into();
        assert!(!attached.matches(editor.agent_attachment_reference(&attached.key).unwrap()));

        materials.push(MaterialFile::from_bytes(
            "paint-b".into(),
            "Assets/Duplicate/Paint.material.json".into(),
            file.bytes,
        ));
        editor.asset_browser.refresh(
            editor.assets.as_ref().unwrap(),
            Vec::new(),
            &issues,
            &[],
            &materials,
        );
        assert!(editor.agent_attachment_reference(&attached.key).is_none());
        assert_eq!(editor.session.scene(), &scene);
    }

    #[cfg(windows)]
    #[test]
    fn prefab_attachment_uses_exact_ready_row_and_live_catalog() {
        use crate::workspace::Action;

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let store = AssetStore::open(root).unwrap();
        let base_id = "prefab-nested-stall";
        let variant_id = "prefab-nested-blue-stall";
        let base_source = "Assets/Market Stall.prefab";
        let variant_source = "Assets/Blue Stall.prefab";
        let invalid_source = "Assets/Invalid.prefab";
        let base_bytes = include_bytes!(
            "../../../../examples/content/nested-prefabs/Assets/Market Stall.prefab"
        );
        let variant_bytes =
            include_bytes!("../../../../examples/content/nested-prefabs/Assets/Blue Stall.prefab");
        for (id, source, bytes) in [
            (base_id, base_source, base_bytes.as_slice()),
            (variant_id, variant_source, variant_bytes.as_slice()),
            ("prefab-invalid", invalid_source, b"invalid".as_slice()),
        ] {
            rot_assets::publish_project_prefab(root, source, id, None, Some(bytes)).unwrap();
        }
        let (mut prefabs, mut issues) = store.read_project_prefabs();
        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_prefabs(&mut prefabs, &mut issues);
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &issues, &prefabs, &[]);
        editor.assets = Some(store);

        let category = AssetAttachmentCategory::Prefab;
        editor.asset_browser.selected = Some(base_id.into());
        editor.asset_browser.context_action = Some(ContextAction::AttachToAgent(
            AssetAttachmentKey::asset(variant_id.into(), category),
        ));
        editor.asset_context_frame(&egui::Context::default(), false);
        let attached = editor.agent_panel.attached_asset().unwrap().clone();
        assert_eq!(attached.key.id, variant_id);
        assert_eq!(attached.key.category, category);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some(base_id));
        assert!(editor.agent_panel_visible());
        assert!(attached.matches(editor.agent_attachment_reference(&attached.key).unwrap()));
        assert!(editor.prepare_agent_asset_source(&attached).is_some());
        assert!(editor
            .agent_asset_reference(variant_id, AssetAttachmentCategory::Imported)
            .is_none());

        assert!(editor.can_attach_selected_asset_to_agent());
        editor.command(Action::AttachAssetToAgent);
        assert_eq!(editor.agent_panel.attached_asset_key().unwrap().id, base_id);
        editor.asset_browser.selected = Some(invalid_source.into());
        assert!(!editor.can_attach_selected_asset_to_agent());

        let file = editor.prefab_files.remove(variant_id).unwrap();
        assert!(editor.agent_attachment_reference(&attached.key).is_none());
        editor.prefab_files.insert(
            variant_id.into(),
            PrefabFile::from_bytes(variant_id.into(), base_source.into(), file.bytes.clone()),
        );
        assert!(editor.agent_attachment_reference(&attached.key).is_none());
        editor.prefab_files.insert(
            variant_id.into(),
            PrefabFile::from_bytes(
                variant_id.into(),
                variant_source.into(),
                base_bytes.as_slice().into(),
            ),
        );
        assert!(!attached.matches(editor.agent_attachment_reference(&attached.key).unwrap()));
        editor.prefab_files.insert(variant_id.into(), file);

        let duplicate = MaterialFile::from_bytes(
            variant_id.into(),
            "Assets/Paint.material.json".into(),
            include_bytes!("../../../../examples/content/material-instances/Assets/Materials/Painted Metal.material.json")
                .as_slice()
                .into(),
        );
        editor.asset_browser.refresh(
            editor.assets.as_ref().unwrap(),
            Vec::new(),
            &issues,
            &prefabs,
            &[duplicate],
        );
        assert!(editor.agent_attachment_reference(&attached.key).is_none());
        assert_eq!(editor.session.scene(), &scene);
    }

    #[cfg(windows)]
    #[test]
    fn animation_clip_attachment_uses_exact_ready_row_and_live_catalog() {
        use crate::workspace::Action;

        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let store = AssetStore::open(root).unwrap();
        let open = "clip-open";
        let spin = "clip-spin";
        let invalid = "Assets/Invalid.anim.json";
        for (id, source, bytes) in [
            (
                open,
                "Assets/Open.anim.json",
                include_bytes!(
                    "../../../../examples/content/animation-clips/Assets/Open.anim.json"
                )
                .as_slice(),
            ),
            (
                spin,
                "Assets/Spin.anim.json",
                include_bytes!(
                    "../../../../examples/content/animation-clips/Assets/Spin.anim.json"
                )
                .as_slice(),
            ),
            ("clip-invalid", invalid, b"invalid".as_slice()),
        ] {
            rot_assets::publish_project_animation_clip(root, source, id, None, Some(bytes))
                .unwrap();
        }
        let timeline = "timeline-gate";
        let timeline_source = "Assets/Gate.timeline.json";
        rot_assets::publish_project_timeline_file(
            root,
            timeline_source,
            timeline,
            None,
            Some(include_bytes!(
                "../../../../examples/content/timeline-files/Assets/Gate.timeline.json"
            )),
        )
        .unwrap();
        let (mut clips, mut issues) = store.read_project_animation_clips();
        let (timelines, timeline_issues) = store.read_project_timeline_files();
        clips.extend(timelines);
        issues.extend(timeline_issues);
        let path = root.join("scene.json");
        let scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_animation_clips(&mut clips, &mut issues);
        editor.asset_browser.set_clips(&clips);
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &issues, &[], &[]);
        editor.assets = Some(store);

        let category = AssetAttachmentCategory::AnimationClip;
        editor.asset_browser.selected = Some(spin.into());
        editor.asset_browser.context_action = Some(ContextAction::AttachToAgent(
            AssetAttachmentKey::asset(open.into(), category),
        ));
        editor.asset_context_frame(&egui::Context::default(), false);
        let attachment = editor.agent_panel.attached_asset().unwrap().clone();
        assert_eq!(attachment.key.id, open);
        assert_eq!(editor.asset_browser.selected.as_deref(), Some(spin));
        assert!(attachment.matches(editor.agent_attachment_reference(&attachment.key).unwrap()));
        assert!(editor.prepare_agent_asset_source(&attachment).is_some());
        assert!(editor
            .agent_asset_reference(open, AssetAttachmentCategory::Imported)
            .is_none());

        assert!(editor.can_attach_selected_asset_to_agent());
        editor.command(Action::AttachAssetToAgent);
        assert_eq!(editor.agent_panel.attached_asset_key().unwrap().id, spin);
        for id in [timeline, invalid] {
            editor.asset_browser.selected = Some(id.into());
            assert!(!editor.can_attach_selected_asset_to_agent());
            assert!(editor.agent_asset_reference(id, category).is_none());
        }

        let accepted = editor.animation_clip_files.remove(open).unwrap();
        assert!(editor.agent_attachment_reference(&attachment.key).is_none());
        let mut changed = accepted.clone();
        changed.source = "Assets/Moved/Open.anim.json".into();
        editor.animation_clip_files.insert(open.into(), changed);
        assert!(editor.agent_attachment_reference(&attachment.key).is_none());
        let mut changed = accepted.clone();
        changed.hash = "replacement".into();
        editor.animation_clip_files.insert(open.into(), changed);
        assert!(!attachment.matches(editor.agent_attachment_reference(&attachment.key).unwrap()));
        editor.animation_clip_files.insert(open.into(), accepted);

        clips
            .iter_mut()
            .find(|file| file.id == timeline)
            .unwrap()
            .id = open.into();
        editor.asset_browser.set_clips(&clips);
        editor.asset_browser.refresh(
            editor.assets.as_ref().unwrap(),
            Vec::new(),
            &issues,
            &[],
            &[],
        );
        assert!(editor.asset_browser.ambiguous_agent_assets.contains(open));
        assert!(editor.agent_attachment_reference(&attachment.key).is_none());
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn roughness_alias_keeps_its_ready_tile_and_scoped_issue() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let source = "Assets/Gray.png";
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        // gAMA 100000 fails sRGB preflight but passes linear.
        encoder.set_source_gamma(png::ScaledFloat::from_scaled(100_000));
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[128])
            .unwrap();
        fs::write(root.join(source), png).unwrap();
        let (mut store, diagnostics) = rot_assets::AssetStore::open_project(root).unwrap();
        assert_eq!(diagnostics.len(), 1);

        store
            .interpret_project_texture(source, TextureRole::Roughness, || true)
            .unwrap();
        let issues = store.reconcile_project_files(&BTreeSet::from([source.into()]), || true);
        let roughness = store
            .infos()
            .find(|info| info.texture_role == Some(TextureRole::Roughness))
            .unwrap()
            .id
            .clone();
        let mut browser = Browser::default();
        browser.refresh(&store, Vec::new(), &issues, &[], &[]);
        let ready = &browser.rows[browser.by_id[&roughness]];
        #[cfg(any(target_os = "linux", windows))]
        assert_eq!(
            browser.registered_status(&roughness, source),
            Some(&AssetStatus::Ready)
        );
        assert_eq!(ready.status, AssetStatus::Ready);
        assert_eq!(ready.settings, Some(Text::RoughnessMapLinear.plain()));
        assert_eq!(ready.label, "Roughness · Gray.png");
        let alias = &browser.rows[browser.by_id[source]];
        assert_eq!(alias.settings, Some(Text::BaseColorSrgb.plain()));
        assert_eq!(alias.status, AssetStatus::Invalid);
        assert_eq!(alias.label, "Base Color · Gray.png");
        #[cfg(target_os = "linux")]
        assert_eq!(alias.failed_base_color, issues[0].asset_id);
        assert_eq!(browser.issues[source].asset_id, None);
        assert!(!browser.issues[source].last_good_available);

        let same_id_failure = rot_assets::ProjectFileIssue {
            asset_id: Some(roughness.clone()),
            texture_role: Some(TextureRole::Roughness),
            sound_settings: None,
            path: source.into(),
            status: AssetStatus::Invalid,
            message: "Source refresh failed.".into(),
        };
        browser.refresh(&store, Vec::new(), &[same_id_failure], &[], &[]);
        assert!(browser.rows[browser.by_id[&roughness]].last_good_available);
        assert!(browser.issues[source].last_good_available);
    }

    #[test]
    fn gray_png_is_a_ready_base_color_and_can_still_import_as_roughness() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let source = "Assets/Gray.png";
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, 1, 1);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[128])
            .unwrap();
        fs::write(root.join(source), png).unwrap();
        let (mut store, diagnostics) = rot_assets::AssetStore::open_project(root).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let mut browser = Browser::default();
        browser.refresh(&store, Vec::new(), &[], &[], &[]);
        let color = browser
            .rows
            .iter()
            .find(|row| row.source == source)
            .unwrap();
        assert_eq!(color.status, AssetStatus::Ready);
        assert_eq!(color.settings, Some(Text::BaseColorSrgb.plain()));
        assert!(color.can_import_roughness);

        store
            .interpret_project_texture(source, TextureRole::Roughness, || true)
            .unwrap();
        browser.refresh(&store, Vec::new(), &[], &[], &[]);
        let ready: Vec<_> = browser
            .rows
            .iter()
            .filter(|row| row.source == source)
            .map(|row| (row.settings, row.status.clone()))
            .collect();
        assert_eq!(ready.len(), 2, "{ready:?}");
        assert!(ready
            .iter()
            .all(|(_, status)| *status == AssetStatus::Ready));
        assert!(ready
            .iter()
            .any(|(settings, _)| *settings == Some(Text::RoughnessMapLinear.plain())));
        assert!(ready
            .iter()
            .any(|(settings, _)| *settings == Some(Text::BaseColorSrgb.plain())));
    }

    #[test]
    fn catalog_navigation_and_mesh_placement_follow_asset_changes() {
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("assets")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let folder = PathBuf::from("Assets/Props");
        fs::create_dir_all(project.path().join(&folder)).unwrap();
        let source = folder.join("Arrow.obj");
        fs::write(
            project.path().join(&source),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        let (mut store, diagnostics) =
            rot_assets::AssetStore::open_project(project.path()).unwrap();
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let id = store.infos().next().unwrap().id.clone();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let browser = &mut editor.asset_browser;
        browser.refresh(&store, vec![PathBuf::from("Assets/Empty")], &[], &[], &[]);
        assert!(browser.folders.contains(&PathBuf::from("Assets/Empty")));
        assert!(browser.visible.is_empty());
        browser.folder = folder;
        browser.filter();
        assert_eq!(browser.rows[browser.visible[0]].id, id);
        browser.folder = PathBuf::new();
        browser.query = "ARROW.obj".into();
        browser.filter();
        assert_eq!(browser.rows[browser.visible[0]].id, id);

        let asset = AssetDrag {
            id,
            catalog: store.state_identity(),
            prefab: false,
            material: false,
        };
        editor.meshes = store.mesh_snapshots();
        editor.assets = Some(store.project_snapshot());
        let parent = editor
            .create_object(Some("parent"), "Parent", None, None, Transform::default())
            .unwrap();
        editor.place_asset(&asset, Some(parent.clone()));
        let scene = editor.session.scene().clone();
        let placed = &scene.objects[1];
        assert_eq!(placed.parent, Some(parent));
        assert_eq!(placed.name, "Arrow");
        assert!(matches!(
            &placed.components[0].kind,
            Component::MeshRenderer { geometry: Geometry::Imported { asset: id }, .. } if id == &asset.id
        ));
        editor.session.undo(editor.session.revision()).unwrap();
        assert_eq!(editor.session.scene().objects.len(), 1);
        editor.session.redo(editor.session.revision()).unwrap();
        assert!(editor.save());
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &scene);

        fs::write(project.path().join(&source), "bad obj").unwrap();
        let never_imported = PathBuf::from("Assets/New.obj");
        fs::write(project.path().join(&never_imported), "also bad").unwrap();
        let issues =
            store.reconcile_project_files(&BTreeSet::from([source, never_imported]), || true);
        editor
            .asset_browser
            .refresh(&store, Vec::new(), &issues, &[], &[]);
        let new = &editor.asset_browser.rows[editor.asset_browser.by_id["Assets/New.obj"]];
        assert_eq!(new.status, AssetStatus::Invalid);
        assert!(new.diagnostic.is_some());
        editor.assets = Some(store);
        let row = &editor.asset_browser.rows[editor.asset_browser.by_id[&asset.id]];
        assert_eq!(row.status, AssetStatus::Invalid);
        assert!(row.diagnostic.is_some());
        editor.place_asset(&asset, None);
        assert_eq!(editor.session.scene(), &scene);
    }
}

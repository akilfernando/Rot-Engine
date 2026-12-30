//! 2D rigs in the editor: the Sprite Renderer's rig rows, Create Bones, the
//! Rig 2D window, and writing a `.rig2d` file together with the bones of the
//! sprites that use it as one Undo step.
use super::{project_directory, ComponentWorkspace};
use crate::strings::Text;
use crate::ui_kit;
use eframe::egui;
use rot_assets::rig2d::{Rig2d, RIG2D_EXTENSION};
use rot_assets::{AssetKind, AssetStore};
use rot_scene::component_scene::{Component, ObjectNode, ProjectFileEdit};
use rot_scene::sprite::SpriteRenderer;
use rot_scene::sprite_rig::{self, bone_objects, boned_users, skin_of, sprite_of, RigBefore};
use rot_scene::SceneError;
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[path = "rig2d_draft.rs"]
mod draft;
#[path = "rig2d_mcp.rs"]
pub(in crate::scene_editor) mod mcp;
#[cfg(test)]
#[path = "rig2d_tests.rs"]
mod tests;
#[path = "rig2d_window.rs"]
mod window;
pub(in crate::scene_editor) use window::Window;

/// What a button of the rig rows asks the workspace for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Ask {
    #[default]
    Edit,
    CreateBones,
}

fn asked() -> egui::Id {
    egui::Id::unique("rig2d-ask")
}

/// The rig an edit gives a sprite that did not have it.
pub(in crate::scene_editor) fn new_rig<'a>(
    before: &ObjectNode,
    object: &'a ObjectNode,
) -> Option<&'a str> {
    let rig = sprite_of(object)?.rig.as_deref()?;
    let held = sprite_of(before).and_then(|sprite| sprite.rig.as_deref());
    (held != Some(rig)).then_some(rig)
}

/// The file name of `source` without its folder and ending.
fn rig_name(source: &str) -> &str {
    let leaf = source.rsplit('/').next().unwrap_or(source);
    leaf.strip_suffix(RIG2D_EXTENSION).unwrap_or(leaf)
}

fn new_id(source: &str) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let digest = format!("{:x}", Sha256::digest(format!("{stamp}/{source}")));
    format!("rig2d-{}", &digest[..32])
}

/// The project's 2D rigs: asset ID and path.
fn rigs(assets: &AssetStore) -> impl Iterator<Item = (&str, &str)> {
    (assets.infos())
        .filter(|info| info.kind == AssetKind::Mesh && info.source.ends_with(RIG2D_EXTENSION))
        .map(|info| (info.id.as_str(), info.source.as_str()))
}

/// A rig's file, read once for each version of it.
fn read_rig(ui: &egui::Ui, assets: &AssetStore, id: &str) -> Option<Arc<Rig2d>> {
    let info = assets.asset_info(id)?;
    let key = egui::Id::unique("rig2d-read").with((id, &info.hash));
    if let Some(read) = ui.data(|data| data.get_temp::<Option<Arc<Rig2d>>>(key)) {
        return read;
    }
    let read = rot_assets::read_project_rig2d(assets.root(), &info.source)
        .ok()
        .map(|(rig, _)| Arc::new(rig));
    ui.data_mut(|data| data.insert_temp(key, read.clone()));
    read
}

/// The Sprite Renderer's 2D Rig, Edit Rig and Create Bones rows.
pub(in crate::scene_editor) fn rig_fields(
    ui: &mut egui::Ui,
    sprite: &mut SpriteRenderer,
    assets: Option<&AssetStore>,
    objects: &[ObjectNode],
    owner: &str,
) {
    let source = |id: &str| assets?.asset_info(id).map(|info| info.source.clone());
    ui_kit::property_row_with_label(ui, Text::Rig2d.plain(), |ui, id| {
        let none = Text::Rig2dNone.plain();
        let shown = match sprite.rig.as_deref() {
            Some(rig) => source(rig).map_or_else(|| rig.to_owned(), |s| rig_name(&s).to_owned()),
            None => none.to_owned(),
        };
        let before = sprite.rig.clone();
        egui::ComboBox::from_id_salt("sprite-rig")
            .width(ui.available_width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut sprite.rig, None, none);
                for (id, source) in assets.into_iter().flat_map(rigs) {
                    ui.selectable_value(&mut sprite.rig, Some(id.to_owned()), rig_name(source))
                        .on_hover_text(source);
                }
            })
            .response
            .labelled_by(id)
            .on_hover_text(Text::Rig2dHint.plain());
        if sprite.rig != before {
            crate::scene_editor::component_field::note(ui, Text::Rig2d);
        }
    });
    let loaded = (sprite.texture.as_deref())
        .is_some_and(|id| assets.is_some_and(|assets| assets.texture(id).is_some()));
    let rig = (sprite.rig.as_deref()).and_then(|id| read_rig(ui, assets?, id));
    let mut ask = None;
    ui.horizontal(|ui| {
        let hint = if loaded {
            Text::Rig2dEditHint
        } else {
            Text::SpriteEditFramesNeedsTexture
        };
        if super::component_sprite::button(ui, Text::Rig2dEdit, loaded, hint) {
            ask = Some(Ask::Edit);
        }
        let bones = rig.as_ref().is_some_and(|rig| !rig.bones.is_empty());
        let hint = if bones {
            Text::Rig2dCreateBonesHint
        } else {
            Text::Rig2dCreateBonesNeedsRig
        };
        if super::component_sprite::button(ui, Text::Rig2dCreateBones, bones, hint) {
            ask = Some(Ask::CreateBones);
        }
    });
    if let Some(ask) = ask {
        ui.data_mut(|data| data.insert_temp(asked(), (owner.to_owned(), ask)));
    }
    let Some(id) = sprite.rig.as_deref() else {
        return;
    };
    let Some(rig) = rig else {
        if assets.is_some_and(|assets| assets.asset_info(id).is_none()) {
            ui_kit::status_warning(ui, Text::Rig2dMissing.plain());
        }
        return;
    };
    let skin = (objects.iter())
        .find(|object| object.id == owner)
        .and_then(skin_of);
    match skin {
        None if !rig.bones.is_empty() => {
            ui_kit::status_warning(ui, Text::Rig2dNoBones.plain());
        }
        Some((_, binds)) if !sprite_rig::matches_rig(sprite, &rig, binds) => {
            ui_kit::status_warning(ui, Text::Rig2dStale.plain());
        }
        _ => {}
    }
}

fn message(error: SceneError) -> String {
    match error {
        SceneError::Invalid(message) => message,
        other => other.to_string(),
    }
}

/// A rig to write and what becomes of the sprites that use it.
struct Write<'a> {
    /// The object whose sprite gets the rig.
    owner: &'a str,
    /// The file's asset ID and path, and its bytes now; no bytes for a new
    /// file.
    asset: &'a str,
    source: &'a str,
    before: Option<Arc<[u8]>>,
    /// The rig before, and which of its bones each bone was.
    was: Option<RigBefore<'a>>,
    rig: &'a Rig2d,
    /// Give the owner bones when it has none.
    create_bones: bool,
}

impl ComponentWorkspace {
    /// Answer the rig rows' buttons and show the Rig 2D window.
    pub(in crate::scene_editor) fn show_rig2d(&mut self, ctx: &egui::Context) {
        let asked = ctx.data_mut(|data| data.remove_temp::<(String, Ask)>(asked()));
        if let Some((owner, ask)) = asked {
            // Take what the Inspector holds first.
            if self.apply() {
                let done = match ask {
                    Ask::Edit => self.open_rig2d(&owner),
                    Ask::CreateBones => self.create_rig_bones(&owner),
                };
                self.inspector_error = done.err();
            }
        }
        let Some(mut window) = self.rig2d.take() else {
            return;
        };
        let sprite = self.rig_owner(&window.owner).ok().and_then(sprite_of);
        let texture = sprite.and_then(|sprite| {
            let texture = self.textures.get(sprite.texture.as_deref()?)?;
            Some((sprite, texture))
        });
        if let Some((sprite, texture)) = texture {
            window.follow(sprite, texture);
        }
        match window.show(ctx) {
            None => self.rig2d = Some(window),
            Some(window::Close::Cancel) => {}
            Some(window::Close::Apply) => {
                if let Err(error) = self.apply_rig2d(&window) {
                    window.error = Some(error);
                    self.rig2d = Some(window);
                }
            }
        }
    }

    fn rig_owner(&self, owner: &str) -> Result<&ObjectNode, String> {
        (self.session.scene().objects.iter())
            .find(|object| object.id == owner)
            .ok_or_else(|| Text::Rig2dOwnerGone.plain().to_owned())
    }

    fn rig_edit_allowed(&self) -> Result<(), String> {
        if self.runtime.in_play_mode() {
            return Err(Text::Rig2dStopPlay.plain().to_owned());
        }
        Ok(())
    }

    fn open_rig2d(&mut self, owner: &str) -> Result<(), String> {
        self.rig_edit_allowed()?;
        if self.prefab_stage.is_some() {
            return Err(Text::Rig2dPrefabOpen.plain().to_owned());
        }
        let object = self.rig_owner(owner)?;
        let boned = skin_of(object).is_some();
        let sprite = sprite_of(object).ok_or_else(|| Text::Rig2dOwnerGone.plain().to_owned())?;
        let assets = (self.assets.as_ref())
            .ok_or_else(|| Text::SpriteEditFramesNeedsTexture.plain().to_owned())?;
        let texture = (sprite.texture.as_deref())
            .and_then(|id| self.textures.get(id))
            .ok_or_else(|| Text::SpriteEditFramesNeedsTexture.plain().to_owned())?;
        let file = match sprite.rig.as_deref() {
            Some(id) => {
                let info =
                    (assets.asset_info(id)).ok_or_else(|| Text::Rig2dMissing.plain().to_owned())?;
                let (rig, bytes) = rot_assets::read_project_rig2d(assets.root(), &info.source)
                    .map_err(|error| error.to_string())?;
                Some((id.to_owned(), info.source.clone(), rig, bytes.into()))
            }
            None => None,
        };
        let window = Window::open(owner.to_owned(), sprite, texture.clone(), file, boned)?;
        self.rig2d = Some(Box::new(window));
        Ok(())
    }

    /// Put a bone object under the sprite for each bone of its rig, as one
    /// Undo step. Bones already there go to their rest places.
    pub(in crate::scene_editor) fn create_rig_bones(&mut self, owner: &str) -> Result<(), String> {
        self.rig_edit_allowed()?;
        let object = self.rig_owner(owner)?;
        let id = (sprite_of(object).and_then(|sprite| sprite.rig.as_deref()))
            .ok_or_else(|| Text::Rig2dCreateBonesNeedsRig.plain().to_owned())?;
        let info = (self.assets.as_ref())
            .and_then(|assets| assets.asset_info(id))
            .ok_or_else(|| Text::Rig2dMissing.plain().to_owned())?;
        let root = project_directory(&self.path);
        let (rig, _) = rot_assets::read_project_rig2d(root, &info.source)
            .map_err(|error| error.to_string())?;
        let objects = self.bones_for(owner, &rig, None).map_err(message)?;
        let revision = self.session.revision();
        (self.session.put_objects(revision, objects)).map_err(message)?;
        self.session
            .label_edit(revision, Text::Rig2dCreateBones.plain());
        self.refresh();
        Ok(())
    }

    fn bones_for(
        &self,
        owner: &str,
        rig: &Rig2d,
        before: Option<RigBefore<'_>>,
    ) -> Result<Vec<ObjectNode>, SceneError> {
        let (first, _) = self.fresh_object_ids(None, "bone")?;
        let mut count = 0;
        bone_objects(self.session.scene(), owner, rig, before, || {
            count += 1;
            format!("{first}-{owner}-{count}")
        })
    }

    fn apply_rig2d(&mut self, window: &Window) -> Result<(), String> {
        let draft = &window.draft;
        let create_bones = window.create_bones && !draft.rig().bones.is_empty();
        if window.file.is_some() && !draft.changed() && !create_bones {
            return Ok(());
        }
        let (asset, source) = match &window.file {
            Some(file) => file.clone(),
            None => self.new_rig_file(&window.owner)?,
        };
        self.write_rig2d(Write {
            owner: &window.owner,
            asset: &asset,
            source: &source,
            before: window.before.clone(),
            was: window.opened.as_ref().map(|rig| RigBefore {
                rig,
                was: draft.was(),
            }),
            rig: draft.rig(),
            create_bones,
        })
    }

    /// An ID and a free path beside the sprite's picture.
    fn new_rig_file(&self, owner: &str) -> Result<(String, String), String> {
        let picture = sprite_of(self.rig_owner(owner)?)
            .and_then(|sprite| {
                let info = self
                    .assets
                    .as_ref()?
                    .asset_info(sprite.texture.as_deref()?)?;
                Some(info.source.clone())
            })
            .ok_or_else(|| Text::SpriteEditFramesNeedsTexture.plain().to_owned())?;
        let (folder, leaf) = picture.rsplit_once('/').unwrap_or(("Assets", &picture));
        let stem = leaf.split_once('.').map_or(leaf, |(stem, _)| stem);
        let root = project_directory(&self.path);
        let source = (1..=1000)
            .map(|attempt| match attempt {
                1 => format!("{folder}/{stem}{RIG2D_EXTENSION}"),
                _ => format!("{folder}/{stem} {attempt}{RIG2D_EXTENSION}"),
            })
            .find(|source| {
                !root.join(source).exists() && !root.join(format!("{source}.rotmeta")).exists()
            })
            .ok_or_else(|| Text::Rig2dTooMany.plain().to_owned())?;
        Ok((new_id(&source), source))
    }

    /// Write a rig file and bring every sprite of the open scene that uses
    /// it along, as one Undo step.
    fn write_rig2d(&mut self, write: Write<'_>) -> Result<(), String> {
        self.rig_edit_allowed()?;
        write.rig.validate().map_err(|error| error.to_string())?;
        let after: Arc<[u8]> = write.rig.to_json().into_bytes().into();
        // A sprite that has bones keeps them in step.
        let scene = self.session.scene();
        let mut boned: Vec<String> = (boned_users(scene, write.asset).into_iter())
            .map(|object| object.id.clone())
            .collect();
        let held = boned.iter().any(|id| id == write.owner);
        if write.create_bones && !held {
            boned.push(write.owner.to_owned());
        }
        let mut objects: Vec<ObjectNode> = Vec::new();
        for user in &boned {
            let changed = if write.rig.bones.is_empty() {
                let mut object = self.rig_owner(user)?.clone();
                (object.components).retain(|part| !matches!(part.kind, Component::Skin { .. }));
                vec![object]
            } else {
                // Only a sprite that already had this rig's bones has old
                // ones to follow.
                let was = write.was.filter(|_| held || user != write.owner);
                self.bones_for(user, write.rig, was).map_err(message)?
            };
            for object in changed {
                if !objects.iter().any(|held| held.id == object.id) {
                    objects.push(object);
                }
            }
        }
        if !objects.iter().any(|object| object.id == write.owner) {
            objects.push(self.rig_owner(write.owner)?.clone());
        }
        for object in &mut objects {
            if object.id == write.owner {
                for part in &mut object.components {
                    if let Component::SpriteRenderer(sprite) = &mut part.kind {
                        sprite.rig = Some(write.asset.to_owned());
                    }
                }
            }
        }
        let root = project_directory(&self.path).to_path_buf();
        let edit = ProjectFileEdit::SpriteRig {
            asset: write.asset.to_owned(),
            path: write.source.to_owned(),
            before: write.before.clone(),
            after: Some(after.clone()),
        };
        let label = format!("{} {}", Text::Rig2dEdited.plain(), rig_name(write.source));
        let publish = || {
            if write.before.as_deref() == Some(&*after) {
                return Ok(());
            }
            rot_assets::publish_project_rig2d(
                &root,
                write.source,
                write.asset,
                write.before.as_deref(),
                Some(&after),
            )
            .map_err(|error| SceneError::Invalid(error.to_string()))
        };
        self.session
            .put_objects_with_project_file(self.session.revision(), objects, &label, edit, publish)
            .map_err(message)?;
        self.reimport_rig2d();
        self.refresh();
        Ok(())
    }

    /// A `.rig2d` file changed: import its mesh again.
    pub(in crate::scene_editor) fn reimport_rig2d(&mut self) {
        #[cfg(any(target_os = "linux", windows))]
        if let Some(Err(error)) = self.asset_watcher.as_ref().map(|worker| worker.refresh()) {
            self.asset_import_error = Some(error);
        }
    }
}

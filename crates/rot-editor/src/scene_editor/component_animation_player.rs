//! The Animation Player Inspector card: Clip, Play on Start, Loop and Speed.
use std::collections::BTreeMap;

use crate::scene_editor::combo_focus::ComboFocus;
use crate::{scene_editor::component_field, strings::Text, ui_kit};
use eframe::egui;
use std::sync::Arc;

use super::component_animation_preview::{PreviewControls, PreviewEdit};
use rot_scene::animation_clip::{AnimationClip, AnimationPlayer, CLIP_EXTENSION};
use rot_scene::component_scene::{ObjectNode, ProjectFileEdit};
use rot_scene::timeline::MAX_TIMELINE_SPEED;
use rot_scene::SceneError;

/// A clip file's name as the Assets pane shows it: the file name without
/// its folder or `.anim.json`.
pub(in crate::scene_editor) fn clip_name(source: &str) -> &str {
    let name = source.rsplit('/').next().unwrap_or(source);
    name.strip_suffix(CLIP_EXTENSION).unwrap_or(name)
}

/// Clip, Play on Start, Loop and Speed.
pub(in crate::scene_editor) fn settings(
    ui: &mut egui::Ui,
    component_id: &str,
    player: &mut AnimationPlayer,
    clips: &BTreeMap<String, rot_assets::AnimationClipFile>,
) {
    ui_kit::property_row_with_label(ui, Text::AnimationPlayerClip.plain(), |ui, label| {
        let salt = format!("animation_player_clip_{component_id}");
        let focus = ComboFocus::capture(ui, &salt);
        let mut selected = false;
        let shown = if player.clip.is_empty() {
            Text::AnimationPlayerNoClip.plain()
        } else {
            clips
                .get(&player.clip)
                .map_or(Text::AnimationPlayerMissingClip.plain(), |file| {
                    clip_name(&file.source)
                })
        };
        let mut sorted: Vec<_> = clips.values().collect();
        sorted.sort_by(|a, b| a.source.cmp(&b.source));
        let response = egui::ComboBox::from_id_salt(&salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(player.clip.is_empty(), Text::AnimationPlayerNoClip.plain())
                    .clicked()
                {
                    player.clip.clear();
                    selected = true;
                    ui.close();
                }
                for file in sorted {
                    if ui
                        .selectable_label(player.clip == file.id, clip_name(&file.source))
                        .on_hover_text(&file.source)
                        .clicked()
                    {
                        player.clip.clone_from(&file.id);
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response
            .response
            .labelled_by(label)
            .on_hover_text(Text::AnimationPlayerClipHint.plain());
        if selected {
            component_field::note(ui, Text::AnimationPlayerClip);
        }
    });
    crate::ui_kit::checkbox_row(
        ui,
        &mut player.play_on_start,
        Text::TimelinePlayOnStart.plain(),
    );
    crate::ui_kit::checkbox_row(ui, &mut player.looping, Text::TimelineLoop.plain());
    ui_kit::property_row_with_label(ui, Text::NavSpeed.plain(), |ui, id| {
        component_field::number(
            ui,
            &mut player.speed,
            Text::NavSpeed,
            0.01,
            0.0..=MAX_TIMELINE_SPEED,
        )
        .labelled_by(id)
        .on_hover_text(Text::AnimationPlayerSpeedHint.plain());
    });
}

/// A key edit made on a player's card: the clip's asset ID and the clip as
/// edited. It is written to the file as one Undo step.
pub(in crate::scene_editor) type ClipEdit = (String, AnimationClip);

/// The clip's dope sheet on its player's object, with Preview. Edits are
/// held while a drag lasts and returned once it ends.
pub(in crate::scene_editor) fn clip_sheet(
    ui: &mut egui::Ui,
    component_id: &str,
    player: &AnimationPlayer,
    owner: Option<&ObjectNode>,
    objects: &[ObjectNode],
    clips: &BTreeMap<String, rot_assets::AnimationClipFile>,
    preview: (bool, Option<PreviewControls<'_>>),
) -> (Option<PreviewEdit>, Option<ClipEdit>) {
    let Some(owner) = owner else {
        return (None, None);
    };
    let Some(file) = clips.get(&player.clip) else {
        return (None, None);
    };
    let Ok(saved) = AnimationClip::read_json(&file.bytes) else {
        return (None, None);
    };
    let pending_id = egui::Id::unique(("animation_player_pending_clip", component_id));
    let pending: Option<(String, String, AnimationClip)> =
        ui.data(|data| data.get_temp(pending_id));
    // A held edit of this same file, from a drag still in progress.
    let clip = pending
        .filter(|(id, hash, _)| id == &file.id && hash == &file.hash)
        .map_or(saved, |(_, _, clip)| clip);
    let shown = clip.bound_timeline(owner);
    let mut edited = shown.clone();
    let (enabled, active) = preview;
    let preview_edit = super::component_timeline::clip_sheet(
        ui,
        component_id,
        &mut edited,
        objects,
        (enabled && !clip.keys.is_empty(), active),
    );
    let mut clip = clip;
    if edited != shown {
        clip.take_from(&edited, owner);
    }
    let dragging = ui.input(|input| input.pointer.any_down())
        || super::component_timeline::sheet_drag_active(ui.ctx());
    let changed = AnimationClip::read_json(&file.bytes).is_ok_and(|saved| saved != clip);
    if changed && dragging {
        ui.data_mut(|data| {
            data.insert_temp(pending_id, (file.id.clone(), file.hash.clone(), clip));
        });
        return (preview_edit, None);
    }
    ui.data_mut(|data| data.remove::<(String, String, AnimationClip)>(pending_id));
    (preview_edit, changed.then(|| (file.id.clone(), clip)))
}

impl super::ComponentWorkspace {
    /// Write a clip edited on a player's card to its file, as one Undo step.
    pub(in crate::scene_editor) fn edit_animation_clip(
        &mut self,
        asset: &str,
        clip: &AnimationClip,
    ) -> Result<(), SceneError> {
        clip.validate()?;
        let file = self
            .animation_clip_files
            .get(asset)
            .cloned()
            .ok_or_else(|| SceneError::Invalid(format!("Animation Clip {asset} is not loaded.")))?;
        let after: Arc<[u8]> = clip.to_json().into_bytes().into();
        if *after == *file.bytes {
            return Ok(());
        }
        let root = super::project_directory(&self.path);
        let edit = ProjectFileEdit::AnimationClip {
            asset: asset.to_owned(),
            path: file.source.clone(),
            before: file.bytes.clone(),
            after: after.clone(),
        };
        let label = format!(
            "{} {}",
            Text::AnimationClip.plain(),
            clip_name(&file.source)
        );
        self.session
            .edit_project_file(self.session.revision(), &label, edit, || {
                rot_assets::publish_project_animation_clip(
                    root,
                    &file.source,
                    asset,
                    Some(&file.bytes),
                    Some(&after),
                )
                .map_err(|error| SceneError::Invalid(error.to_string()))
            })?;
        self.accept_animation_clip_bytes(asset.to_owned(), file.source, after);
        Ok(())
    }

    /// Show a clip file's new bytes at once; the next Assets scan agrees.
    pub(super) fn accept_animation_clip_bytes(
        &mut self,
        asset: String,
        source: String,
        bytes: Arc<[u8]>,
    ) {
        #[cfg(any(target_os = "linux", windows))]
        self.own_files.wrote(&asset);
        use sha2::{Digest, Sha256};
        let hash = format!("{:x}", Sha256::digest(&bytes));
        self.animation_clip_files.insert(
            asset.clone(),
            rot_assets::AnimationClipFile {
                id: asset,
                source,
                hash,
                bytes,
            },
        );
    }

    /// Keep the readable clip files of an Assets snapshot; a file that does
    /// not read as a clip is listed as an issue instead.
    pub(super) fn adopt_animation_clips(
        &mut self,
        files: &mut Vec<rot_assets::AnimationClipFile>,
        issues: &mut Vec<rot_assets::ProjectFileIssue>,
    ) {
        let mut sequences = BTreeMap::new();
        files.retain(|file| {
            let read = if file.source.ends_with(rot_assets::SPRITE_ATLAS_EXTENSION) {
                rot_assets::SpriteAtlas::read_json(&file.bytes)
                    .map(|_| ())
                    .map_err(|error| SceneError::Invalid(error.to_string()))
            } else if file
                .source
                .ends_with(rot_assets::PHYSICS_MATERIAL_EXTENSION)
            {
                rot_scene::physics_material::PhysicsMaterial::read_json(&file.bytes).map(|_| ())
            } else if file
                .source
                .ends_with(rot_assets::MATERIAL_FUNCTION_EXTENSION)
            {
                rot_scene::MaterialFunction::read_json(&file.bytes).map(|_| ())
            } else if file.source.ends_with(rot_assets::TIMELINE_FILE_EXTENSION) {
                rot_scene::timeline_sequence::TimelineSequence::read_json(&file.bytes).map(
                    |sequence| {
                        sequences.insert(file.id.clone(), sequence);
                    },
                )
            } else {
                AnimationClip::read_json(&file.bytes).and_then(|clip| clip.validate())
            };
            if let Err(error) = read {
                issues.push(rot_assets::ProjectFileIssue {
                    asset_id: None,
                    texture_role: None,
                    sound_settings: None,
                    path: file.source.clone(),
                    status: rot_assets::AssetStatus::Invalid,
                    message: error.to_string(),
                });
                return false;
            }
            true
        });
        let is_function = |file: &&rot_assets::AnimationClipFile| {
            file.source
                .ends_with(rot_assets::MATERIAL_FUNCTION_EXTENSION)
        };
        let is_physics = |file: &&rot_assets::AnimationClipFile| {
            file.source
                .ends_with(rot_assets::PHYSICS_MATERIAL_EXTENSION)
        };
        let is_atlas = |file: &&rot_assets::AnimationClipFile| {
            file.source.ends_with(rot_assets::SPRITE_ATLAS_EXTENSION)
        };
        self.adopt_sprite_atlases(files.iter().filter(is_atlas).cloned().collect());
        self.adopt_material_functions(files.iter().filter(is_function).cloned().collect());
        self.adopt_physics_materials(files.iter().filter(is_physics).cloned().collect());
        self.animation_clip_files = files
            .iter()
            .filter(|file| {
                !file.source.ends_with(rot_assets::TIMELINE_FILE_EXTENSION)
                    && !is_function(file)
                    && !is_physics(file)
                    && !is_atlas(file)
            })
            .map(|file| (file.id.clone(), file.clone()))
            .collect();
        self.timeline_files = files
            .iter()
            .filter(|file| file.source.ends_with(rot_assets::TIMELINE_FILE_EXTENSION))
            .map(|file| (file.id.clone(), file.clone()))
            .collect();
        if self.timeline_sequences != sequences {
            // Previews of a Timeline that plays a changed file prepare again.
            self.sequencer.prepared_revision = None;
            self.timeline_sequences = sequences;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::ComponentWorkspace;
    use crate::workspace::{Action, Workspace};
    use rot_scene::animation_clip::AnimationClip;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use rot_scene::{Scene, Session};
    use std::time::{Duration, Instant};

    const BOB: &str = r#"{"duration": 2.0, "keys": [{"time": 0.0}, {"time": 1.0, "translation": [0.0, 1.0, 0.0]}]}"#;

    #[test]
    fn a_key_edit_from_the_players_card_writes_the_file_as_one_undo_step() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("Assets")).unwrap();
        std::fs::write(root.join("Assets/Bob.anim.json"), BOB).unwrap();
        let path = root.join("scene.scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("clips")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.adopt_workspace(Workspace::at_for_test(root.join("editor.json")));
        let ctx = eframe::egui::Context::default();
        let deadline = Instant::now() + Duration::from_secs(20);
        while editor.animation_clip_files.is_empty() {
            assert!(Instant::now() < deadline, "the clip was never read");
            editor.poll_assets(&ctx);
            std::thread::sleep(Duration::from_millis(5));
        }
        let (id, file) = editor.animation_clip_files.iter().next().unwrap();
        let (id, before) = (id.clone(), file.bytes.clone());
        assert_eq!(&*before, BOB.as_bytes());

        let mut clip = AnimationClip::read_json(&before).unwrap();
        clip.keys[1].translation[1] = 3.0;
        editor.edit_animation_clip(&id, &clip).unwrap();
        let written = std::fs::read(root.join("Assets/Bob.anim.json")).unwrap();
        assert_eq!(AnimationClip::read_json(&written).unwrap(), clip);
        assert_eq!(editor.session.history_position(), (1, 1));
        // The card shows the new keys at once.
        assert_eq!(*editor.animation_clip_files[&id].bytes, *written);

        editor.command(Action::Undo);
        assert_eq!(
            std::fs::read(root.join("Assets/Bob.anim.json")).unwrap(),
            BOB.as_bytes(),
            "Undo restores the file's exact bytes"
        );
        assert_eq!(&*editor.animation_clip_files[&id].bytes, BOB.as_bytes());
        editor.command(Action::Redo);
        assert_eq!(
            std::fs::read(root.join("Assets/Bob.anim.json")).unwrap(),
            written
        );
        // An unchanged clip is not a step.
        editor.edit_animation_clip(&id, &clip).unwrap();
        assert_eq!(editor.session.history_position(), (1, 1));
        // A clip that does not validate is refused and leaves the file.
        let mut bad = clip.clone();
        bad.keys[0].scale = [0.0; 3];
        assert!(editor.edit_animation_clip(&id, &bad).is_err());
        assert_eq!(
            std::fs::read(root.join("Assets/Bob.anim.json")).unwrap(),
            written
        );
    }
}

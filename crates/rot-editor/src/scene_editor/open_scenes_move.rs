//! Moving objects from the active scene to another open one, and Undo of it.
//!
//! The move is one Undo step in each scene. Undo and Redo run in both at
//! once, from either scene, when the move is the next step of both.
//! Otherwise nothing changes and the message says what to do: taking back
//! one half would lose the objects or leave them in both scenes.
use super::component_inspector::component_label;
use super::open_scenes::OpenScene;
use super::*;
use rot_scene::component_scene::{plan_scene_move, step_scene_move, Crossing, MoveStep, SceneMove};

/// A move that empties references, waiting for the person's answer.
pub(super) struct Moving {
    number: u64,
    revision: u64,
    plan: SceneMove,
    effect: String,
    lost: Vec<String>,
    focused: bool,
}

/// Why a move cannot be made or taken back, without the scene check's lead.
pub(super) fn plain(error: SceneError) -> String {
    match error {
        SceneError::Invalid(message) => message,
        SceneError::CannotPreserveWorldTransform => Text::MoveShape.plain().into(),
        error => error.to_string(),
    }
}

impl ComponentWorkspace {
    /// Move the selection, or `hit` when it is not selected, to the other
    /// open scene `number`. Ask first when references would cross.
    pub(super) fn move_to_scene(&mut self, number: u64, hit: Option<&str>) {
        self.error = self.begin_move_to_scene(number, hit).err();
    }

    fn begin_move_to_scene(&mut self, number: u64, hit: Option<&str>) -> Result<(), String> {
        let ids = self.target_ids(hit);
        if !self.can_switch_scenes() || !self.apply() {
            return Err(Text::OpenScenesBusy.plain().into());
        }
        let Some(index) = self.open_scenes.position(number) else {
            return Err(Text::OpenScenesGone.plain().into());
        };
        let other = &self.open_scenes.others[index];
        // It could not be saved, and the objects would be in no file.
        match other.on_disk {
            open_scenes::OnDisk::Same => {}
            open_scenes::OnDisk::Changed(_) => {
                return Err(Text::OpenScenesChanged.plain().into());
            }
            open_scenes::OnDisk::Missing => {
                return Err(Text::OpenScenesMissing.plain().into());
            }
        }
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let plan = plan_scene_move(&self.session, &other.document.session, &ids, &|id| {
            self.material_resolved.contains_key(id)
        })
        .map_err(plain)?;
        let effect = Text::MoveToSceneEffect
            .plain()
            .replace("{count}", &plan.objects.to_string())
            .replace("{from}", self.active_file())
            .replace("{to}", other.file());
        let lost: Vec<String> = plan
            .crossing
            .iter()
            .map(|item| self.crossing_text(item))
            .collect();
        if lost.is_empty() {
            return self.make_scene_move(number, plan, &[]);
        }
        self.open_scenes.moving = Some(Moving {
            number,
            revision: self.session.revision(),
            plan,
            effect,
            lost,
            focused: false,
        });
        Ok(())
    }

    /// One reference the move empties, in the words the Inspector uses.
    fn crossing_text(&self, item: &Crossing) -> String {
        match item {
            Crossing::Field {
                object,
                component,
                field,
                moves,
            } => {
                let part = self
                    .session
                    .scene()
                    .objects
                    .iter()
                    .flat_map(|object| &object.components)
                    .find(|part| &part.id == component)
                    .map_or("", |part| component_label(&part.kind).plain());
                let text = match (field.is_empty(), moves) {
                    (true, true) => Text::MoveLostTracks,
                    (true, false) => Text::PrefabLostTracks,
                    (false, true) => Text::MoveLostReference,
                    (false, false) => Text::PrefabLostReference,
                };
                text.plain()
                    .replace("{component}", part)
                    .replace("{field}", &prefab_overrides::field_name(field))
                    .replace("{object}", object)
            }
            Crossing::GameCamera { object } => {
                Text::PrefabLostCamera.plain().replace("{object}", object)
            }
            Crossing::RenderTexture { material } => Text::PrefabLostPicture
                .plain()
                .replace("{object}", material),
        }
    }

    fn make_scene_move(
        &mut self,
        number: u64,
        plan: SceneMove,
        lost: &[String],
    ) -> Result<(), String> {
        let Some(index) = self.open_scenes.position(number) else {
            return Err(Text::OpenScenesGone.plain().into());
        };
        let from = self.active_file().to_owned();
        let other = &mut self.open_scenes.others[index];
        let labels = [
            Text::MoveToSceneStep
                .plain()
                .replace("{file}", other.file()),
            Text::MoveFromSceneStep.plain().replace("{file}", &from),
        ];
        plan.make(&mut self.session, &mut other.document.session, labels)
            .map_err(plain)?;
        other.expanded = true;
        other.changed();
        for line in lost {
            self.console.push(
                crate::console::Level::Warning,
                Text::MoveToScene.plain(),
                line.clone(),
            );
        }
        self.refresh();
        Ok(())
    }

    pub(super) fn scene_move_ui(&mut self, ctx: &egui::Context) {
        let Some(mut moving) = self.open_scenes.moving.take() else {
            return;
        };
        // An edit since the question was asked: ask again.
        if moving.revision != self.session.revision() {
            return;
        }
        let screen = ctx.content_rect();
        let modal = egui::Modal::new(egui::Id::unique("move_to_scene"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width((screen.width() - 48.0).clamp(260.0, 520.0));
                kit::dialog_heading(ui, Text::MoveToScene.plain());
                ui.label(&moving.effect);
                ui.label(Text::MoveToSceneLost.plain());
                let height = (screen.height() - 240.0).clamp(48.0, 320.0);
                kit::dialog_body(ui, "move_to_scene_lost", height, |ui| {
                    for line in &moving.lost {
                        ui.add(egui::Label::new(line).wrap());
                    }
                });
                let cancel = Text::ComponentCancel.plain();
                let accept = Text::MoveAndEmpty.plain();
                kit::dialog_footer(ui, &[cancel, accept], |ui| {
                    let cancel = kit::button(ui, cancel);
                    if !std::mem::replace(&mut moving.focused, true) {
                        cancel.request_focus();
                    }
                    let accept = kit::primary_button(ui, accept);
                    (cancel.clicked(), accept.clicked())
                })
            });
        let (cancel, accept) = modal.inner;
        if accept {
            let Moving {
                number, plan, lost, ..
            } = moving;
            self.error = self.make_scene_move(number, plan, &lost).err();
        } else if !cancel && !modal.should_close() {
            self.open_scenes.moving = Some(moving);
        }
    }

    /// Undo or Redo the move `id` in both scenes, or in neither.
    pub(super) fn step_scene_move(&mut self, id: u64, undo: bool) -> Result<u64, SceneError> {
        let refuse =
            |text: Text, file: &str| Err(SceneError::Invalid(text.plain().replace("{file}", file)));
        let next = if undo {
            MoveStep::NextUndo
        } else {
            MoveStep::NextRedo
        };
        let found = self
            .open_scenes
            .others
            .iter_mut()
            .find_map(|scene| Some((scene.document.session.move_step(id)?, scene)));
        match found {
            Some((step, other)) if step == next => {
                step_scene_move(&mut self.session, &mut other.document.session, undo)?;
                other.changed();
                Ok(self.session.revision())
            }
            Some((MoveStep::Ended, other)) => refuse(Text::MoveUndoEnded, other.file()),
            Some((_, other)) if undo => refuse(Text::MoveUndoLater, other.file()),
            Some((_, other)) => refuse(Text::MoveRedoChanged, other.file()),
            None => refuse(Text::MoveOtherGone, ""),
        }
    }

    /// The Undo steps of `gone` end: its scene closed, or its file was read
    /// again. Where its file is as before a move, the other scene may take
    /// its half back alone; no scene would hold the objects otherwise.
    pub(super) fn end_moves_with(
        gone: &ComponentSession,
        active: &mut ComponentSession,
        others: &mut [OpenScene],
    ) {
        for (id, saved) in gone.saved_moves() {
            active.end_move(id, !saved);
            for scene in others.iter_mut() {
                scene.document.session.end_move(id, !saved);
            }
        }
    }

    /// Saving the active scene leaves objects moved out of it in no file
    /// until the scene they went to is saved as well: say which.
    pub(super) fn warn_unsaved_moves(&mut self) {
        let moved: HashSet<u64> = self
            .session
            .saved_moves()
            .into_iter()
            .filter_map(|(id, saved)| saved.then_some(id))
            .collect();
        let files: Vec<String> = self
            .open_scenes
            .others
            .iter()
            .filter(|scene| {
                let moves = scene.document.session.saved_moves();
                moves.iter().any(|(id, saved)| !saved && moved.contains(id))
            })
            .map(|scene| scene.file().to_owned())
            .collect();
        for file in files {
            self.console.push(
                crate::console::Level::Warning,
                Text::MoveToScene.plain(),
                Text::MoveUnsaved.plain().replace("{file}", &file),
            );
        }
    }
}

#[cfg(test)]
#[path = "open_scenes_move_tests.rs"]
mod tests;

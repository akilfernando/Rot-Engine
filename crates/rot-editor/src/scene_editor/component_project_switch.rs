//! Keep the active workspace until a replacement project is accepted.
use super::{editor_theme, egui, project_picker, ComponentWorkspace, OpenedScene, Text};
use crate::workspace::Action;
use std::path::PathBuf;

pub(super) struct ProjectSwitch {
    picker: project_picker::ProjectPicker,
    candidate: Option<OpenedScene>,
    /// The scene of the candidate, if its New Project asked for the tutorial.
    /// Cancel drops it with the candidate.
    tutorial: Option<PathBuf>,
}

impl ProjectSwitch {
    pub(super) fn choosing(&self) -> bool {
        self.candidate.is_none()
    }

    pub(super) fn new() -> Self {
        Self {
            picker: project_picker::ProjectPicker::switching(),
            candidate: None,
            tutorial: None,
        }
    }

    /// The hub with New Project open and Start the Tutorial on.
    pub(super) fn to_tutorial() -> Self {
        Self {
            picker: project_picker::ProjectPicker::switching_to_tutorial(),
            candidate: None,
            tutorial: None,
        }
    }
}

impl ComponentWorkspace {
    /// As File → Open Project…, at New Project with Start the Tutorial on.
    pub(super) fn new_tutorial_project(&mut self) {
        self.command(Action::OpenProject);
        if self.project_switch.is_some() {
            self.project_switch = Some(ProjectSwitch::to_tutorial());
        }
    }

    pub(super) fn show_project_switch(&mut self, ui: &mut egui::Ui) -> Option<OpenedScene> {
        let mut switch = self.project_switch.take()?;
        let (candidate, back) = switch.picker.show(ui, &self.workspace);
        let tutorial = switch.picker.take_tutorial();
        switch.picker.apply_choices(&mut self.workspace);
        if back || candidate.is_some() {
            ui.ctx().request_repaint();
        }
        if back {
            return None;
        }
        if !self.any_unsaved_scene() && candidate.is_some() {
            self.workspace.tutorial_scene = tutorial;
            return candidate;
        }
        switch.candidate = candidate;
        switch.tutorial = tutorial;
        self.project_switch = Some(switch);
        None
    }

    pub(super) fn confirm_project_switch(&mut self, ctx: &egui::Context) -> Option<OpenedScene> {
        let switch = self.project_switch.as_ref()?;
        let candidate = switch.candidate.as_ref()?;
        let (cancel, open) = egui::Modal::new(egui::Id::unique("component_project_switch"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.heading(Text::ComponentUnsaved.plain());
                if !self.open_scenes.is_empty() {
                    for file in self.unsaved_scenes() {
                        ui.label(file);
                    }
                }
                let result = ui
                    .horizontal_wrapped(|ui| {
                        let cancel = ui.button(Text::ComponentCancel.plain()).clicked();
                        let discard = ui.button(Text::ComponentDiscardOpen.plain()).clicked();
                        let save =
                            editor_theme::primary_button(ui, Text::ComponentSaveOpen.plain())
                                .clicked();
                        (cancel, (discard || save).then_some(save))
                    })
                    .inner;
                if let Some(error) = &self.error {
                    ui.colored_label(editor_theme::colors(ui).error, error);
                }
                result
            })
            .inner;
        if cancel
            || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.project_switch = None;
            return None;
        }
        let save = open?;
        let OpenedScene::Components(path, _) = candidate else {
            unreachable!("the project hub opens component scenes directly");
        };
        // Reload after Save and Open so selecting the currently open project
        // also sees the edits just saved.
        let path = path.clone();
        let document = self.open_document(&path, save)?;
        let switch = self.project_switch.take();
        self.workspace.tutorial_scene = switch.and_then(|switch| switch.tutorial);
        Some(document)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::ComponentSession;
    use std::{fs, path::Path};

    fn frame(editor: &mut ComponentWorkspace, ctx: &egui::Context, escape: bool) {
        let events = if escape {
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        } else {
            Vec::new()
        };
        ctx.run_ui(
            egui::RawInput {
                focused: true,
                events,
                ..Default::default()
            },
            |ui| assert!(editor.show_workspace(ui, false).is_none()),
        )
        .textures_delta
        .clear();
    }

    #[test]
    fn canopy_project_switch_cancel_preserves_workspace_and_saved_transform() {
        let temporary = tempfile::tempdir().unwrap();
        let project = temporary.path().join("Canopy Crossing – 夜");
        fs::create_dir(&project).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
        let filename = "level-1.scene.json";
        let path = project.join(filename);
        fs::copy(source.join(filename), &path).unwrap();
        let original = fs::read(&path).unwrap();
        let OpenedScene::Components(_, session) = OpenedScene::open(&path).unwrap() else {
            panic!("expected a component scene");
        };
        let mut editor = ComponentWorkspace::new(path.clone(), *session);
        let ctx = egui::Context::default();

        editor.command(Action::OpenProject);
        assert!(editor.project_switch.as_ref().unwrap().choosing());
        assert!(!editor.take_hub_request());
        frame(&mut editor, &ctx, false);
        frame(&mut editor, &ctx, true);
        assert!(editor.project_switch.is_none());
        assert!(!editor.session.is_dirty());

        let ledge = editor
            .session
            .scene()
            .objects
            .iter()
            .position(|node| node.name == "Fern Ledge")
            .unwrap();
        let node = &editor.session.scene().objects[ledge];
        let mut moved = node.transform.translation;
        moved[0] += 0.5;
        editor.select(Some(node.id.clone()));
        editor.draft.as_mut().unwrap().transform.translation = moved;
        assert!(editor.apply());
        let revision = editor.session.revision();

        editor.command(Action::OpenProject);
        // Deliver a candidate as if the chooser had returned it.
        editor.project_switch.as_mut().unwrap().candidate = Some(OpenedScene::open(&path).unwrap());
        frame(&mut editor, &ctx, false);
        frame(&mut editor, &ctx, true);
        assert!(editor.project_switch.is_none());
        assert!(!editor.take_hub_request());
        assert_eq!(editor.path, path);
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.session.is_dirty());
        assert_eq!(
            editor.session.scene().objects[ledge].transform.translation,
            moved
        );
        assert_eq!(fs::read(&path).unwrap(), original);

        editor.command(Action::Undo);
        assert_eq!(
            editor.session.scene().objects[ledge].transform,
            ComponentSession::open(&path).unwrap().scene().objects[ledge].transform
        );
        editor.command(Action::Redo);
        assert_eq!(
            editor.session.scene().objects[ledge].transform.translation,
            moved
        );
        editor.command(Action::Save);
        assert!(!editor.session.is_dirty());
        drop(editor);
        let reopened = ComponentSession::open(path).unwrap();
        assert_eq!(reopened.scene().objects[ledge].transform.translation, moved);
    }
}

use super::Workspace;
use crate::behavior_files::{LaunchSpec, MAX_LAUNCH_ARGS};
use crate::strings::Text;
use crate::ui_kit::{self, tokens::*};
use eframe::egui;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Executable,
    Argument(u64),
}

#[derive(Clone, Copy)]
enum FocusTarget {
    Field(Field),
    Add,
}

impl Field {
    fn id(self) -> egui::Id {
        match self {
            Self::Executable => egui::Id::unique("external-editor-executable"),
            Self::Argument(id) => egui::Id::unique(("external-editor-argument", id)),
        }
    }
}

struct Argument {
    id: u64,
    value: String,
}

struct Edit {
    field: Field,
    original: String,
}

#[derive(Default)]
pub(super) struct Draft {
    executable: String,
    arguments: Vec<Argument>,
    next_id: u64,
    editing: Option<Edit>,
    focus_next: Option<FocusTarget>,
    pub(super) error: Option<String>,
}

impl Draft {
    pub(super) fn reset(&mut self, spec: &LaunchSpec) {
        self.executable = spec.executable.to_string_lossy().into_owned();
        self.arguments.clear();
        for value in &spec.args {
            self.push_argument(value.clone());
        }
        self.editing = None;
        self.focus_next = None;
        self.error = None;
    }

    fn push_argument(&mut self, value: String) -> Field {
        let id = self.next_id;
        self.next_id += 1;
        self.arguments.push(Argument { id, value });
        Field::Argument(id)
    }

    fn changed(&self, spec: &LaunchSpec) -> bool {
        Path::new(&self.executable).as_os_str() != spec.executable.as_os_str()
            || !self.arguments.iter().map(|arg| &arg.value).eq(&spec.args)
    }

    fn spec(&self) -> LaunchSpec {
        LaunchSpec {
            executable: PathBuf::from(&self.executable),
            args: self.arguments.iter().map(|arg| arg.value.clone()).collect(),
        }
    }

    fn field_value(&mut self, field: Field) -> Option<&mut String> {
        match field {
            Field::Executable => Some(&mut self.executable),
            Field::Argument(id) => self
                .arguments
                .iter_mut()
                .find(|arg| arg.id == id)
                .map(|arg| &mut arg.value),
        }
    }

    fn cancel(&mut self, ctx: &egui::Context) -> bool {
        let Some(edit) = self.editing.take() else {
            return false;
        };
        let id = edit.field.id();
        if !ctx.memory(|memory| memory.has_focus(id) || memory.had_focus_last_frame(id)) {
            return false;
        }
        if let Some(value) = self.field_value(edit.field) {
            *value = edit.original;
        }
        ctx.memory_mut(|memory| memory.surrender_focus(id));
        true
    }
}

enum RowAction {
    Move(usize, usize),
    Remove(usize),
    Add,
    Revert,
}

fn editor_field(
    ui: &mut egui::Ui,
    editing: &mut Option<Edit>,
    field: Field,
    value: &mut String,
    label: egui::Id,
    width: f32,
) -> bool {
    let was_editing = editing.as_ref().is_some_and(|edit| edit.field == field);
    // Focus and a text edit can arrive in the same input batch. Snapshot the old
    // value before drawing the control in that case.
    let original =
        (!was_editing && ui.input(|input| !input.events.is_empty())).then(|| value.clone());
    let response = ui
        .add_sized(
            [width, CONTROL_HEIGHT],
            egui::TextEdit::singleline(value)
                .id(field.id())
                .desired_width(f32::INFINITY),
        )
        .labelled_by(label);
    if response.has_focus() && !was_editing {
        *editing = Some(Edit {
            field,
            original: original.unwrap_or_else(|| value.clone()),
        });
    }
    let left = response.lost_focus();
    if was_editing && left {
        *editing = None;
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    crate::editor_theme::paint_focus_ring(ui, &response);
    if matches!(field, Field::Argument(_)) {
        response.on_hover_text(Text::WorkspaceRunsWithoutAShell.plain());
    }
    left
}

impl Workspace {
    pub(super) fn cancel_editor_field(&mut self, ctx: &egui::Context) -> bool {
        self.editor_draft.cancel(ctx)
    }

    pub(super) fn finish_editor_draft(&mut self) {
        self.apply_editor_draft(false);
        self.editor_draft.editing = None;
        self.editor_draft.focus_next = None;
    }

    fn apply_editor_draft(&mut self, save: bool) {
        let draft = &mut self.editor_draft;
        if draft.changed(&self.prefs.external_editor) {
            let spec = draft.spec();
            if let Err(error) = spec.validate() {
                draft.error = Some(error.to_string());
                return;
            }
            self.prefs.external_editor = spec;
            self.dirty = true;
            let active = draft.editing.as_ref().map(|edit| edit.field);
            draft.editing = active.and_then(|field| {
                draft
                    .field_value(field)
                    .cloned()
                    .map(|original| Edit { field, original })
            });
        }
        draft.error = None;
        if save {
            match self.persist() {
                Ok(()) => self.error.clear(),
                Err(error) => self.error = error,
            }
        }
    }

    pub(super) fn editor_settings_ui(&mut self, ui: &mut egui::Ui) {
        let draft = &mut self.editor_draft;
        let shortcuts_owned = draft
            .editing
            .as_ref()
            .is_some_and(|edit| ui.memory(|memory| memory.has_focus(edit.field.id())));
        let mut apply = shortcuts_owned
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Enter));
        let save = ui.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::S));
        let focus_next = draft.focus_next.take();
        if let Some(FocusTarget::Field(field)) = focus_next {
            ui.memory_mut(|memory| memory.request_focus(field.id()));
        }

        ui.strong(Text::ScriptEditor.plain());
        let label = ui.label(Text::EditorExecutable.plain());
        apply |= editor_field(
            ui,
            &mut draft.editing,
            Field::Executable,
            &mut draft.executable,
            label.id,
            ui.available_width(),
        );
        ui.add_space(SPACE_S);
        ui.horizontal_wrapped(|ui| {
            ui.strong(Text::ExternalEditorArguments.plain());
            ui.monospace(Text::ExternalEditorPlaceholders.plain());
        });
        let mut action = None;
        let len = draft.arguments.len();
        for (index, row) in draft.arguments.iter_mut().enumerate() {
            ui.push_id(row.id, |ui| {
                ui.horizontal(|ui| {
                    let label = ui.add_sized(
                        [88.0, CONTROL_HEIGHT],
                        egui::Label::new(
                            Text::ExternalArgumentNumber
                                .plain()
                                .replace("{number}", &(index + 1).to_string()),
                        ),
                    );
                    let controls_width = 3.0 * (MIN_HIT + ui.spacing().item_spacing.x);
                    let width = (ui.available_width() - controls_width).max(MIN_HIT);
                    apply |= editor_field(
                        ui,
                        &mut draft.editing,
                        Field::Argument(row.id),
                        &mut row.value,
                        label.id,
                        width,
                    );
                    for (icon, text, enabled, command) in [
                        (
                            "↑",
                            Text::ComponentMoveUp,
                            index > 0,
                            RowAction::Move(index, index.saturating_sub(1)),
                        ),
                        (
                            "↓",
                            Text::ComponentMoveDown,
                            index + 1 < len,
                            RowAction::Move(index, index + 1),
                        ),
                        ("×", Text::RemoveArgument, true, RowAction::Remove(index)),
                    ] {
                        let button = ui
                            .add_enabled_ui(enabled, |ui| {
                                ui.spacing_mut().button_padding = egui::Vec2::ZERO;
                                ui_kit::icon_button(ui, icon, text.plain(), None, false)
                            })
                            .inner;
                        crate::editor_theme::paint_focus_ring(ui, &button);
                        if button.gained_focus() {
                            button.scroll_to_me(None);
                        }
                        if button.clicked() {
                            action = Some(command);
                        }
                    }
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            let add = ui
                .add_enabled_ui(len < MAX_LAUNCH_ARGS, |ui| {
                    ui_kit::button(ui, Text::AddExternalArgument.plain())
                })
                .inner;
            if matches!(focus_next, Some(FocusTarget::Add)) {
                add.request_focus();
            }
            crate::editor_theme::paint_focus_ring(ui, &add);
            if add.gained_focus() {
                add.scroll_to_me(None);
            }
            if add.clicked() {
                action = Some(RowAction::Add);
            }
            let revert = ui
                .add_enabled_ui(draft.changed(&self.prefs.external_editor), |ui| {
                    ui_kit::button(ui, Text::Revert.plain())
                })
                .inner;
            crate::editor_theme::paint_focus_ring(ui, &revert);
            if revert.clicked() {
                action = Some(RowAction::Revert);
            }
        });

        if let Some(action) = action {
            let focus = match action {
                RowAction::Move(from, to) => {
                    draft.arguments.swap(from, to);
                    FocusTarget::Field(Field::Argument(draft.arguments[to].id))
                }
                RowAction::Remove(index) => {
                    draft.arguments.remove(index);
                    draft
                        .arguments
                        .get(index)
                        .or_else(|| draft.arguments.last())
                        .map_or(FocusTarget::Add, |row| {
                            FocusTarget::Field(Field::Argument(row.id))
                        })
                }
                RowAction::Add => FocusTarget::Field(draft.push_argument(String::new())),
                RowAction::Revert => {
                    draft.reset(&self.prefs.external_editor);
                    FocusTarget::Field(Field::Executable)
                }
            };
            draft.editing = None;
            draft.focus_next = Some(focus);
            ui.ctx().request_repaint();
            apply = true;
        }
        if apply || save {
            self.apply_editor_draft(save);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{Preferences, SettingsPage};
    use egui::accesskit::{Action, ActionRequest, NodeId, Role, TreeId, TreeUpdate};

    struct UiTest {
        ctx: egui::Context,
        tree: TreeUpdate,
    }

    impl UiTest {
        fn frame(&mut self, workspace: &mut Workspace, events: Vec<egui::Event>) {
            let mut output = self.ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(960.0, 1080.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| workspace.settings_ui(ui.ctx()),
            );
            output.textures_delta.clear();
            self.tree = output.platform_output.accesskit_update.unwrap();
        }

        fn node(&self, label: &str, role: Role, same_row: Option<NodeId>) -> NodeId {
            let y = same_row.map(|id| {
                self.tree
                    .nodes
                    .iter()
                    .find(|(node, _)| *node == id)
                    .unwrap()
                    .1
                    .bounds()
                    .unwrap()
                    .y0
            });
            self.tree
                .nodes
                .iter()
                .find(|(_, node)| {
                    let named = node.label() == Some(label)
                        || node.labelled_by().iter().any(|id| {
                            self.tree.nodes.iter().any(|(candidate, node)| {
                                candidate == id
                                    && node.label().or_else(|| node.value()) == Some(label)
                            })
                        });
                    node.role() == role
                        && named
                        && y.is_none_or(|y| (node.bounds().unwrap().y0 - y).abs() < 5.0)
                })
                .unwrap_or_else(|| panic!("missing {label} in {y:?}"))
                .0
        }

        fn focus(&mut self, w: &mut Workspace, id: NodeId) {
            self.frame(
                w,
                vec![egui::Event::AccessKitActionRequest(ActionRequest {
                    action: Action::Focus,
                    target_tree: TreeId::ROOT,
                    target_node: id,
                    data: None,
                })],
            );
            assert_eq!(self.tree.focus, id);
        }

        fn key(&mut self, w: &mut Workspace, key: egui::Key, modifiers: egui::Modifiers) {
            self.frame(
                w,
                vec![
                    egui::Event::ModifiersChanged(modifiers),
                    egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers,
                    },
                ],
            );
            self.frame(
                w,
                vec![egui::Event::ModifiersChanged(egui::Modifiers::NONE)],
            );
        }

        fn text(&mut self, w: &mut Workspace, text: &str) {
            self.frame(w, vec![egui::Event::Text(text.into())]);
        }
    }

    #[test]
    fn external_tools_edit_arguments_with_keyboard_and_preserve_the_last_valid_spec() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("editor.json");
        let literal = " \tlegacy\nline\\\" \r ";
        let initial = LaunchSpec {
            executable: PathBuf::from("/example/Editor with Spaces"),
            args: vec![
                "{workspace}".into(),
                "{file}:{line}".into(),
                literal.into(),
                String::new(),
            ],
        };
        let mut legacy = Preferences::default().json();
        legacy["external_editor"] = serde_json::to_value(&initial).unwrap();
        std::fs::write(&state, legacy.to_string()).unwrap();
        let mut workspace = Workspace::at_for_test(state.clone());
        assert_eq!(workspace.prefs.external_editor, initial);
        workspace.open_settings(SettingsPage::ExternalTools);
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::editor_theme::configure(&ctx);
        let mut ui = UiTest {
            ctx,
            tree: TreeUpdate {
                nodes: vec![],
                tree: None,
                tree_id: TreeId::ROOT,
                focus: NodeId(0),
            },
        };
        ui.frame(&mut workspace, vec![]);
        ui.frame(&mut workspace, vec![]);
        let add = ui.node("Add Argument", Role::Button, None);
        ui.focus(&mut workspace, add);
        ui.key(&mut workspace, egui::Key::Enter, egui::Modifiers::NONE);
        let fifth = ui.node("Argument 5", Role::TextInput, None);
        assert_eq!(ui.tree.focus, fifth);

        let typed = "  --flag=\"value has spaces\" \\tail  ";
        ui.text(&mut workspace, typed);
        assert_eq!(workspace.prefs.external_editor.args[4], "");
        ui.key(&mut workspace, egui::Key::Tab, egui::Modifiers::NONE);
        assert_eq!(workspace.prefs.external_editor.args[4], typed);
        let up = ui.node("Move Up", Role::Button, Some(fifth));
        ui.focus(&mut workspace, up);
        ui.key(&mut workspace, egui::Key::Enter, egui::Modifiers::NONE);
        assert_eq!(ui.tree.focus, ui.node("Argument 4", Role::TextInput, None));
        assert_eq!(workspace.prefs.external_editor.args[3..], [typed, ""]);

        let first = ui.node("Argument 1", Role::TextInput, None);
        let remove = ui.node("Remove Argument", Role::Button, Some(first));
        ui.focus(&mut workspace, remove);
        ui.key(&mut workspace, egui::Key::Enter, egui::Modifiers::NONE);
        assert_eq!(ui.tree.focus, ui.node("Argument 1", Role::TextInput, None));
        let valid = workspace.prefs.external_editor.clone();
        assert_eq!(valid.args, ["{file}:{line}", literal, typed, ""]);

        let cmd = egui::Modifiers {
            command: true,
            ctrl: true,
            ..egui::Modifiers::NONE
        };
        ui.key(&mut workspace, egui::Key::A, cmd);
        ui.text(&mut workspace, "{unknown}");
        ui.key(&mut workspace, egui::Key::Enter, egui::Modifiers::NONE);
        assert_eq!(workspace.prefs.external_editor, valid);
        assert!(workspace
            .editor_draft
            .error
            .as_ref()
            .unwrap()
            .contains("malformed"));
        assert_eq!(workspace.editor_draft.arguments[0].value, "{unknown}");
        assert_eq!(
            Workspace::at_for_test(state.clone()).prefs.external_editor,
            initial
        );

        let first = ui.node("Argument 1", Role::TextInput, None);
        ui.focus(&mut workspace, first);
        ui.key(&mut workspace, egui::Key::A, cmd);
        ui.text(&mut workspace, "discard this edit");
        ui.key(&mut workspace, egui::Key::Escape, egui::Modifiers::NONE);
        assert!(workspace.settings_open);
        assert_eq!(workspace.editor_draft.arguments[0].value, "{unknown}");
        assert_eq!(workspace.prefs.external_editor, valid);
        ui.focus(&mut workspace, first);
        ui.key(&mut workspace, egui::Key::A, cmd);
        ui.text(&mut workspace, "{file}:{line}");
        ui.key(&mut workspace, egui::Key::S, cmd);
        assert!(workspace.editor_draft.error.is_none());
        assert_eq!(Workspace::at_for_test(state).prefs.external_editor, valid);
    }
}

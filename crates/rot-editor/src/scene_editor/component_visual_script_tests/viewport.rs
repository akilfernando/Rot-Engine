use super::*;
use crate::editor_theme::{self, Style, ThemeChoice};

const SAMPLE: &str =
    include_str!("../../../../../examples/content/button-counter/Assets/Counter.vscript");
const SAMPLE_MANIFEST: &str =
    include_str!("../../../../../examples/content/button-counter/.rot-project.json");
const SAMPLE_SCENE: &str =
    include_str!("../../../../../examples/content/button-counter/counter.scene.json");
const ASSET_METADATA: &str =
    include_str!("../../../../../examples/content/button-counter/Assets/Counter.vscript.rotmeta");
const SOURCE: &str = "Assets/Counter.vscript";
const FIRST: &str = "variables[0].name";
const DOOR_OPEN: &str = "events[1].actions[3].then[0].message";

struct Dialog {
    ctx: egui::Context,
    editor: Editor,
    screen: egui::Rect,
    time: f64,
}

impl Dialog {
    fn sample(width: f32, height: f32, scale: f32, theme: ThemeChoice, style: Style) -> Self {
        let ctx = egui::Context::default();
        editor_theme::apply(&ctx, theme, style);
        ctx.set_zoom_factor(scale);
        #[derive(serde::Deserialize)]
        struct Project {
            variables: Vec<GameVariable>,
            actions: rot_scene::input::ActionMap,
        }
        #[derive(serde::Deserialize)]
        struct Asset {
            id: String,
        }
        let asset: Asset = serde_json::from_str(ASSET_METADATA).unwrap();
        let project: Project = serde_json::from_str(SAMPLE_MANIFEST).unwrap();
        let scene =
            rot_scene::component_scene::ComponentScene::read_json(SAMPLE_SCENE.as_bytes()).unwrap();
        let mut editor = Editor::open(asset.id, SOURCE.into(), Ok(SAMPLE.into()));
        editor.inputs = InputNames::of(&project.actions);
        editor.games = project.variables;
        editor.owners = Owner::of(&scene, &editor.id);
        let mut dialog = Self {
            ctx,
            editor,
            screen: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height) / scale),
            time: 0.0,
        };
        dialog.settle();
        dialog
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> Option<Outcome> {
        self.time += 0.1;
        let mut outcome = None;
        self.ctx
            .run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(self.screen),
                    time: Some(self.time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    self.editor
                        .apply_history_shortcut(&Workspace::detached(), ui.ctx());
                    outcome = self.editor.show(ui.ctx());
                },
            )
            .textures_delta
            .clear();
        outcome
    }

    fn settle(&mut self) {
        for _ in 0..6 {
            assert_eq!(self.frame(Vec::new()), None);
        }
    }

    fn response(&self, name: &str) -> egui::Response {
        self.ctx
            .read_response(control(&self.ctx, name))
            .unwrap_or_else(|| panic!("{name} was not drawn (confirm {})", self.editor.confirm))
    }

    fn focused(&self) -> egui::Response {
        let id = self
            .ctx
            .memory(|memory| memory.focused())
            .expect("focused widget");
        self.ctx.read_response(id).expect("drawn widget")
    }

    fn assert_visible(&self, name: &str, response: &egui::Response) {
        assert!(
            response.rect.is_positive()
                && self.screen.contains_rect(response.rect)
                && response.interact_rect.contains_rect(response.rect),
            "{name} rect {:?}, hit area {:?}, screen {:?}",
            response.rect,
            response.interact_rect,
            self.screen
        );
    }

    fn body(&self) -> (egui::Rect, egui::Vec2, egui::Vec2) {
        self.ctx.data(|data| {
            data.get_temp(egui::Id::unique("visual-script-test").with("body"))
                .unwrap()
        })
    }

    fn scroll(&mut self, delta: egui::Vec2) {
        let pointer = self.body().0.center();
        assert_eq!(
            self.frame(vec![
                egui::Event::PointerMoved(pointer),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta,
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Wheel,
                    modifiers: egui::Modifiers::NONE,
                },
            ]),
            None
        );
        self.settle();
    }

    fn click(&mut self, name: &str) -> Option<Outcome> {
        let response = self.response(name);
        self.assert_visible(name, &response);
        let pos = response.rect.center();
        self.frame(vec![egui::Event::PointerMoved(pos)]);
        let mut outcome = None;
        for pressed in [true, false] {
            outcome = self
                .frame(vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                }])
                .or(outcome);
        }
        outcome
    }

    fn type_focused_text(&mut self, text: &str) {
        assert_eq!(
            self.frame(vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text(text.into()),
            ]),
            None
        );
    }

    fn replace_focused_text(&mut self, text: &str) {
        self.type_focused_text(text);
        assert_eq!(
            self.frame(vec![press(egui::Key::Enter)]),
            None,
            "Enter commits the field"
        );
        self.settle();
    }

    fn focus(&mut self, name: &str) {
        let id = control(&self.ctx, name);
        self.ctx.memory_mut(|memory| memory.request_focus(id));
        self.settle();
        assert_eq!(self.focused().id, id);
    }

    fn tab(&mut self, backwards: bool) {
        let modifiers = if backwards {
            egui::Modifiers::SHIFT
        } else {
            egui::Modifiers::NONE
        };
        assert_eq!(self.frame(vec![key(egui::Key::Tab, modifiers)]), None);
        self.settle();
    }
}

#[test]
fn malformed_visual_script_only_offers_a_working_external_editor() {
    let mut dialog = Dialog::sample(960.0, 600.0, 1.5, ThemeChoice::Dark, Style::Rot);
    dialog.editor = Editor::open("asset".into(), SOURCE.into(), Ok("{".into()));
    dialog.settle();
    assert!(dialog.editor.draft.is_err());
    assert!(dialog.ctx.memory(|memory| memory.focused().is_none()));
    dialog.assert_visible("Cancel", &dialog.response("cancel"));
    let outcome = dialog.frame(vec![key(egui::Key::Enter, egui::Modifiers::NONE)]);
    if cfg!(target_os = "linux") {
        assert_eq!(outcome, Some(Outcome::OpenInCodeEditor));
        dialog.assert_visible(
            "Open in Code Editor",
            &dialog.response("open-in-code-editor"),
        );
    } else {
        assert_eq!(outcome, None, "keep the diagnostic open");
        let field = egui::Id::unique("visual-script-test").with("open-in-code-editor");
        assert!(dialog
            .ctx
            .data(|data| data.get_temp::<egui::Id>(field))
            .is_none());
        dialog.settle();
        assert_eq!(dialog.click("cancel"), Some(Outcome::Close));
    }
}

#[test]
fn button_counter_keeps_first_field_and_decisions_inside_the_window() {
    for (theme, style) in [
        (ThemeChoice::Dark, Style::Rot),
        (ThemeChoice::Light, Style::Plain),
    ] {
        for (width, height, scale) in [
            (1280.0, 800.0, 1.0),
            (1024.0, 720.0, 1.0),
            (1920.0, 1080.0, 1.0),
            (960.0, 1080.0, 1.0),
            (1024.0, 720.0, 1.5),
            (960.0, 600.0, 1.5),
        ] {
            let dialog = Dialog::sample(width, height, scale, theme, style);
            assert_eq!(dialog.ctx.pixels_per_point(), scale);
            for name in ["save", "cancel", FIRST] {
                dialog.assert_visible(name, &dialog.response(name));
            }
            assert_eq!(dialog.focused().id, control(&dialog.ctx, FIRST));
            if width == 1920.0 {
                let (clip, content, _) = dialog.body();
                assert!(
                    content.x <= clip.width().ceil(),
                    "the sample needs no horizontal scrollbar on a wide display: {content:?} in {clip:?}"
                );
                assert!(
                    clip.height() > height * 0.85,
                    "a long script uses the available height: {clip:?}"
                );
            }
        }
    }
}

#[test]
fn button_counter_tab_scrolls_to_door_open_and_back() {
    for (theme, style) in [
        (ThemeChoice::Dark, Style::Rot),
        (ThemeChoice::Light, Style::Plain),
    ] {
        let mut dialog = Dialog::sample(1024.0, 720.0, 1.0, theme, style);
        let first = dialog.focused().id;
        assert_eq!(first, control(&dialog.ctx, FIRST));
        let target = control(&dialog.ctx, DOOR_OPEN);
        let mut stops = Vec::new();
        for _ in 0..130 {
            dialog.tab(false);
            let focused = dialog.focused();
            stops.push(focused);
            if stops.last().unwrap().id == target {
                break;
            }
        }
        assert_eq!(dialog.focused().id, target, "traversal reaches Door open");
        dialog.assert_visible("Door open after Tab", &dialog.focused());

        let clip_before = dialog.body().0;
        dialog
            .editor
            .save_failed("Couldn't save. The source has changed.\n".repeat(10));
        dialog.settle();
        assert!(dialog.body().0.height() < clip_before.height());
        assert_eq!(dialog.focused().id, target);
        dialog.assert_visible(
            "Door open after feedback reduced the viewport",
            &dialog.focused(),
        );
        dialog.editor.save_error = None;
        dialog.settle();

        let start = dialog.body().2;
        dialog.scroll(egui::vec2(0.0, 1600.0));
        assert!(dialog.body().2.y < start.y, "wheel scrolls up");
        assert_eq!(dialog.focused().id, target, "wheel preserves focus");
        assert!(
            dialog.focused().interact_rect.is_negative(),
            "the wheel can move the focused field entirely out of view"
        );
        dialog.tab(true);
        dialog.tab(false);
        dialog.assert_visible("Door open after returning with Tab", &dialog.focused());

        for (index, stop) in stops.iter().enumerate() {
            dialog.assert_visible(&format!("forward stop {index}"), stop);
        }

        for expected in stops[..stops.len() - 1]
            .iter()
            .rev()
            .map(|stop| stop.id)
            .chain([first])
        {
            dialog.tab(true);
            let focused = dialog.focused();
            assert_eq!(
                focused.id, expected,
                "reverse Tab follows the same controls"
            );
            dialog.assert_visible("reverse Tab", &focused);
        }
        assert_eq!(draft(&dialog.editor).to_json(), dialog.editor.saved);
    }
}

#[test]
fn long_name_validation_and_save_recovery_fit_at_high_scale() {
    let mut dialog = Dialog::sample(960.0, 600.0, 1.5, ThemeChoice::Dark, Style::Rot);
    dialog.editor.file = format!("{}.vscript", "Button-Counter-".repeat(14));
    dialog.settle();
    let title = dialog.response("title");
    dialog.assert_visible("long file name", &title);
    assert!(title.rect.height() > 2.0 * ui_kit::tokens::TEXT_DIALOG_TITLE);

    assert_eq!(dialog.focused().id, control(&dialog.ctx, FIRST));
    dialog.replace_focused_text("not a valid identifier");
    assert!(dialog.editor.check().unwrap().1.is_some());
    for name in ["validation", "cancel", "save"] {
        dialog.assert_visible(name, &dialog.response(name));
    }
    assert!(!dialog.response("save").enabled());

    assert_eq!(dialog.click("cancel"), None);
    dialog.settle();
    for name in ["confirm", "discard", "cancel", "save"] {
        dialog.assert_visible(name, &dialog.response(name));
    }
    assert_eq!(dialog.click("cancel"), None);
    dialog.settle();
    assert!(dialog.editor.dirty());
    assert!(!dialog.editor.confirm);
    dialog
        .editor
        .save_failed(rot_assets::visual_script::SOURCE_CHANGED.into());
    dialog.settle();
    for name in ["validation", "reload", "cancel", "save"] {
        dialog.assert_visible(name, &dialog.response(name));
    }
    assert_eq!(dialog.click("reload"), Some(Outcome::Reload));
}

#[test]
fn button_counter_commits_a_field_then_saves_and_discards_without_rewriting() {
    use rot_assets::visual_script::{read_project_visual_script, replace_project_visual_script};

    let mut dialog = Dialog::sample(1024.0, 720.0, 1.0, ThemeChoice::Light, Style::Plain);
    let temp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&temp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("counter-")
        .tempdir_in(temp)
        .unwrap();
    let root = project.path();
    std::fs::create_dir(root.join("Assets")).unwrap();
    std::fs::write(root.join(SOURCE), SAMPLE).unwrap();

    // Edit lift's default value through the numeric input, leaving its name and uses intact.
    for _ in 0..3 {
        dialog.tab(false);
    }
    dialog.replace_focused_text("3.75");
    assert_eq!(
        draft(&dialog.editor).variables[0].value,
        VariableValue::Number(3.75)
    );
    assert_eq!(read_project_visual_script(root, SOURCE).unwrap(), SAMPLE);

    let save_id = dialog.response("save").id;
    dialog
        .ctx
        .memory_mut(|memory| memory.request_focus(save_id));
    let Some(Outcome::Save(text)) = dialog.frame(vec![press(egui::Key::Enter)]) else {
        panic!("Enter on Save writes a valid draft");
    };
    replace_project_visual_script(root, SOURCE, &dialog.editor.opened_digest, &text).unwrap();
    let saved = read_project_visual_script(root, SOURCE).unwrap();
    dialog.editor = Editor::open(dialog.editor.id.clone(), SOURCE.into(), Ok(saved.clone()));
    dialog.settle();
    assert_eq!(
        draft(&dialog.editor).variables[0].value,
        VariableValue::Number(3.75)
    );

    for _ in 0..3 {
        dialog.tab(false);
    }
    dialog.replace_focused_text("9");
    assert!(dialog.editor.dirty());
    assert_eq!(dialog.click("cancel"), None);
    dialog.settle();
    assert!(dialog.editor.confirm);
    assert_eq!(dialog.click("cancel"), None);
    dialog.settle();
    assert!(dialog.editor.dirty());
    assert!(!dialog.editor.confirm, "Cancel returns to the edited draft");
    assert_eq!(read_project_visual_script(root, SOURCE).unwrap(), saved);
    assert_eq!(dialog.frame(vec![press(egui::Key::Escape)]), None);
    dialog.settle();
    assert!(
        dialog.editor.confirm,
        "Escape also asks about the dirty draft"
    );
    assert_eq!(dialog.click("discard"), Some(Outcome::Close));
    assert_eq!(read_project_visual_script(root, SOURCE).unwrap(), saved);
}

#[test]
fn button_counter_wide_expression_scrolls_sideways_with_pointer_and_tab() {
    let mut dialog = Dialog::sample(960.0, 600.0, 1.5, ThemeChoice::Light, Style::Plain);
    let (clip, content, _) = dialog.body();
    let target = [
        "functions[0].actions[0].value[2]",
        "functions[0].actions[1].value[2]",
        "events[1].actions[3].then[1].actions[0].by[2]",
    ]
    .into_iter()
    .map(|name| (name, dialog.response(name)))
    .max_by(|(_, left), (_, right)| left.rect.right().total_cmp(&right.rect.right()))
    .unwrap();
    assert!(
        target.1.rect.right() > clip.right(),
        "{} starts beyond the horizontal viewport: {:?}, content {:?}, clip {:?}",
        target.0,
        target.1.rect,
        content,
        clip
    );

    dialog.scroll(egui::vec2(-400.0, 0.0));
    assert!(
        dialog.body().2.x > 0.0,
        "the wheel pans over the wide expression"
    );
    assert!(dialog.response(target.0).rect.right() < target.1.rect.right());
    dialog.scroll(egui::vec2(400.0, 0.0));
    assert_eq!(dialog.body().2.x, 0.0);

    for _ in 0..150 {
        dialog.tab(false);
        let focused = dialog.focused();
        if focused.id == target.1.id {
            dialog.assert_visible(target.0, &focused);
            assert!(
                dialog.body().2.x > 0.0,
                "keyboard focus panned horizontally"
            );
            dialog.tab(true);
            dialog.assert_visible("previous control", &dialog.focused());
            return;
        }
    }
    panic!("Tab did not reach {}", target.0);
}

#[test]
fn short_script_shrinks_after_a_long_script() {
    let mut dialog = Dialog::sample(1920.0, 1080.0, 1.0, ThemeChoice::Dark, Style::Rot);
    dialog.editor = Editor::open(
        "short".into(),
        "Assets/Short.vscript".into(),
        Ok(r#"{"events":[]}"#.into()),
    );
    dialog.settle();
    let (clip, content, offset) = dialog.body();
    assert_eq!(offset, egui::Vec2::ZERO);
    assert!(content.x <= clip.width().ceil() && content.y <= clip.height().ceil());
    // Measure the drawn dialog via its controls. ScrollArea submits a clip
    // for the available height before it knows how far the body will shrink.
    let dialog_height = dialog.response("save").rect.bottom() - dialog.response("title").rect.top();
    assert!(
        dialog_height <= content.y + 4.0 * ui_kit::tokens::CONTROL_HEIGHT,
        "the short script uses {dialog_height} points for {content:?} of content"
    );
}

fn validation_change_preserves_focus(backwards: bool) {
    let mut dialog = Dialog::sample(1024.0, 720.0, 1.0, ThemeChoice::Dark, Style::Rot);
    let door = control(&dialog.ctx, "variables[1].name");
    for _ in 0..8 {
        if dialog.focused().id == door {
            break;
        }
        dialog.tab(false);
    }
    assert_eq!(dialog.focused().id, door);

    // Record the destination on the valid draft before changing its layout.
    dialog.tab(backwards);
    let destination = dialog.focused().id;
    assert_ne!(destination, door);
    dialog.tab(!backwards);
    assert_eq!(dialog.focused().id, door);

    for (name, valid) in [("not a valid identifier", false), ("door", true)] {
        assert_eq!(
            dialog.frame(vec![
                key(egui::Key::A, egui::Modifiers::COMMAND),
                egui::Event::Text(name.into()),
            ]),
            None
        );
        assert_ne!(
            draft(&dialog.editor).variables[1].name,
            name,
            "name is still being edited"
        );
        dialog.tab(backwards);

        assert_eq!(
            draft(&dialog.editor).variables[1].name,
            name,
            "Tab commits the edit"
        );
        assert_eq!(dialog.response("save").enabled(), valid);
        assert_eq!(
            dialog.ctx.memory(|memory| memory.focused()),
            Some(destination),
            "focus stays on the neighboring control as validation changes",
        );
        dialog.assert_visible("focus after validation changes", &dialog.focused());
        dialog.tab(!backwards);
        assert_eq!(
            dialog.focused().id,
            door,
            "keyboard focus can return to the name"
        );
    }
}

#[test]
fn tab_keeps_focus_when_validation_changes() {
    validation_change_preserves_focus(false);
}

#[test]
fn shift_tab_keeps_focus_when_validation_changes() {
    validation_change_preserves_focus(true);
}

#[test]
fn window_close_preserves_an_uncommitted_edit_in_a_dirty_draft() {
    let mut dialog = Dialog::sample(1024.0, 720.0, 1.0, ThemeChoice::Dark, Style::Rot);
    for _ in 0..3 {
        dialog.tab(false);
    }
    dialog.replace_focused_text("3.75");
    dialog.focus(DOOR_OPEN);
    dialog.type_focused_text("Door moved");
    assert!(dialog.editor.dirty());
    assert!(!draft(&dialog.editor).to_json().contains("Door moved"));

    assert_eq!(dialog.editor.request_close(&dialog.ctx), None);
    dialog.settle();
    assert!(dialog.editor.confirm);
    assert_eq!(dialog.click("cancel"), None);
    dialog.settle();
    assert!(!dialog.editor.confirm);
    assert!(draft(&dialog.editor).to_json().contains("Door moved"));
    assert_eq!(
        draft(&dialog.editor).variables[0].value,
        VariableValue::Number(3.75)
    );

    assert_eq!(dialog.editor.request_close(&dialog.ctx), None);
    dialog.settle();
    let Some(Outcome::Save(text)) = dialog.click("save") else {
        panic!("the close prompt saves the flushed draft");
    };
    assert!(text.contains("Door moved"));
    assert_eq!(
        VisualScript::parse(&text).unwrap().variables[0].value,
        VariableValue::Number(3.75)
    );
}

#[test]
fn window_close_validates_the_only_uncommitted_edit_before_saving() {
    let mut dialog = Dialog::sample(1024.0, 720.0, 1.0, ThemeChoice::Light, Style::Plain);
    dialog.focus("variables[1].name");
    dialog.type_focused_text("not a valid identifier");
    assert!(!dialog.editor.dirty());
    assert_eq!(
        dialog.editor.request_close(&dialog.ctx),
        None,
        "an unfinished edit holds the window open"
    );
    dialog.settle();

    assert_eq!(
        draft(&dialog.editor).variables[1].name,
        "not a valid identifier"
    );
    assert!(dialog.editor.confirm);
    assert!(!dialog.response("save").enabled());
    assert_eq!(dialog.frame(vec![press(egui::Key::Enter)]), None);
    assert_eq!(dialog.click("cancel"), None);
    dialog.settle();
    dialog.assert_visible("validation", &dialog.response("validation"));
}

#[test]
fn extremely_long_title_and_feedback_fit_at_double_scale() {
    let mut dialog = Dialog::sample(960.0, 600.0, 2.0, ThemeChoice::Dark, Style::Rot);
    dialog.editor.file = format!("{}.vscript", "W".repeat(236));
    dialog.editor.save_failed(
        "Couldn't save the Visual Script. Reload the file before saving.\n".repeat(24),
    );
    dialog.settle();

    for name in ["title", "reload", "cancel", "save"] {
        dialog.assert_visible(name, &dialog.response(name));
    }
    let viewport = dialog.body().0;
    assert!(
        viewport.is_positive() && dialog.screen.contains_rect(viewport),
        "{viewport:?}"
    );
    assert!(dialog.response("validation").interact_rect.is_positive());

    dialog.editor.save_error = None;
    dialog.focus("variables[1].name");
    dialog.replace_focused_text(&"invalid Var ".repeat(5));
    assert!(dialog.editor.check().unwrap().1.is_some());
    assert_eq!(dialog.click("cancel"), None);
    dialog.settle();

    assert!(dialog.response("confirm").interact_rect.is_positive());
    for name in ["discard", "cancel", "save"] {
        dialog.assert_visible(name, &dialog.response(name));
    }
}

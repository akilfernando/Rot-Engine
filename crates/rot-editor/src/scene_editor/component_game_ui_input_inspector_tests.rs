use super::super::component_inspector_commit_tests::Rig;
use super::*;
use rot_scene::component_scene::ComponentScene;

fn rig(field: UiInputField) -> Rig {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::tempdir_in(tmp).unwrap();
    Rig::with_view(
        dir,
        egui::vec2(420.0, 640.0),
        |scene| {
            scene.objects[0].components.extend([
                ComponentInstance {
                    id: "rect".into(),
                    enabled: true,
                    kind: Component::UiRect(UiRect::default()),
                },
                ComponentInstance {
                    id: "input-field".into(),
                    enabled: true,
                    kind: Component::UiInputField(field),
                },
            ]);
        },
        |editor, ui| {
            let draft = editor.draft.as_mut().unwrap();
            let Component::UiInputField(field) = &mut draft.components[1].kind else {
                panic!("Expected an Input Field draft");
            };
            input_fields(ui, field);
            editor.commit_inspector(ui, None);
        },
    )
}

fn input_field(scene: &ComponentScene) -> &UiInputField {
    let Component::UiInputField(field) = &scene.objects[0].components[1].kind else {
        panic!("Expected an Input Field");
    };
    field
}

fn choose(rig: &mut Rig, dropdown: Text, option: Text) {
    let focus = |rig: &mut Rig, text: Text| {
        let id = component_field::test_field(&rig.ctx, text)
            .unwrap_or_else(|| panic!("Missing {}", text.plain()));
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
        rig.frame(vec![]);
        rig.key(egui::Key::Enter);
    };
    focus(rig, dropdown);
    focus(rig, option);
    rig.frame(vec![]);
}

#[test]
fn input_field_inspector_switches_to_single_line_in_one_undo_step() {
    let mut rig = rig(UiInputField {
        line_type: UiInputLineType::MultiLineSubmit,
        text: "first\nsecond".into(),
        ..UiInputField::default()
    });
    let before = rig.editor.session.scene().clone();
    choose(&mut rig, Text::UiInputLineType, Text::UiInputSingleLine);
    rig.assert_change(before, Text::UiInputLineType.plain(), |scene| {
        let value = input_field(scene);
        assert_eq!(value.line_type, UiInputLineType::SingleLine);
        assert_eq!(value.text, "firstsecond");
    });
}

#[test]
fn input_field_inspector_switches_to_password_in_one_undo_step() {
    let mut rig = rig(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        text: "alpha\nbeta".into(),
        ..UiInputField::default()
    });
    let before = rig.editor.session.scene().clone();
    choose(&mut rig, Text::UiInputContentType, Text::UiInputPassword);
    let line = component_field::test_field(&rig.ctx, Text::UiInputLineType).unwrap();
    assert!(!rig.ctx.read_response(line).unwrap().enabled());
    rig.assert_change(before, Text::UiInputContentType.plain(), |scene| {
        let value = input_field(scene);
        assert_eq!(value.content_type, UiInputContentType::Password);
        assert_eq!(value.line_type, UiInputLineType::SingleLine);
        assert_eq!(value.text, "alphabeta");
    });
}

#[test]
fn input_field_inspector_commits_multiline_text_as_one_edit() {
    let mut rig = rig(UiInputField {
        line_type: UiInputLineType::MultiLineNewline,
        ..UiInputField::default()
    });
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::UiFieldValue, "first");
    let modifiers = egui::Modifiers::SHIFT;
    rig.frame(vec![
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        },
        egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers,
        },
    ]);
    rig.frame(vec![
        egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        egui::Event::Text("second".into()),
    ]);
    assert_eq!(rig.editor.session.scene(), &before);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let label = rig.editor.session.history_label(true).unwrap().to_owned();
    rig.assert_change(before, &label, |scene| {
        assert_eq!(input_field(scene).text, "first\nsecond");
    });
}

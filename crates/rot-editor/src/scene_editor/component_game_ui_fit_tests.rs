//! Rich Text and fitted sizes in the Inspector and through MCP: each field
//! is one Undo step, a fitted axis's size is read only and says why, and an
//! agent sets and reads the same fields.
use super::super::component_inspector_commit_tests::Rig;
use super::*;
use rot_scene::component_scene::ComponentScene;
use serde_json::json;

/// The Rig's selected object as a Rect Transform with a Text.
fn rig(text: UiText) -> Rig {
    Rig::new(|scene| {
        let object = &mut scene.objects[0];
        for (id, kind) in [
            ("label-rect", Component::UiRect(UiRect::default())),
            ("label-text", Component::UiText(text)),
        ] {
            object.components.push(ComponentInstance {
                id: id.into(),
                enabled: true,
                kind,
            });
        }
    })
}

fn stored(scene: &ComponentScene) -> UiText {
    scene.objects[0]
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::UiText(text) => Some(text.clone()),
            _ => None,
        })
        .unwrap()
}

fn press(rig: &mut Rig, field: Text, key: egui::Key) {
    let id = component_field::test_field(&rig.ctx, field)
        .unwrap_or_else(|| panic!("Missing {}", field.plain()));
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(key);
    rig.frame(vec![]);
}

/// Toggle a checkbox with Space and check the one Undo step it makes.
fn toggled(text: UiText, field: Text, check: impl FnOnce(&UiText) -> bool) {
    let mut rig = rig(text);
    let before = rig.editor.session.scene().clone();
    press(&mut rig, field, egui::Key::Space);
    rig.assert_change(before, field.plain(), |scene| {
        assert!(check(&stored(scene)), "{:?}", stored(scene))
    });
}

#[test]
fn rich_text_fit_width_fit_height_and_size_parent_are_one_undo_step_each() {
    toggled(UiText::default(), Text::UiRich, |text| text.rich_text);
    toggled(UiText::default(), Text::UiFitWidth, |text| text.fit_width);
    toggled(UiText::default(), Text::UiFitHeight, |text| text.fit_height);
    let fitted = UiText {
        fit_width: true,
        ..UiText::default()
    };
    toggled(fitted, Text::UiFitParent, |text| text.fit_parent);
}

#[test]
fn padding_is_typed_as_one_undo_step_and_kept_in_range() {
    for (field, axis) in [(Text::UiFitPaddingX, 0), (Text::UiFitPaddingY, 1)] {
        let mut rig = rig(UiText {
            fit_height: true,
            ..UiText::default()
        });
        let before = rig.editor.session.scene().clone();
        rig.type_in(field, "12");
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        rig.assert_change(before, field.plain(), |scene| {
            assert_eq!(stored(scene).fit_padding[axis], 12.0)
        });
    }
    let mut rig = rig(UiText {
        fit_width: true,
        ..UiText::default()
    });
    rig.type_in(Text::UiFitPaddingX, "5000");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.revision(), 0, "out of range is refused");
}

#[test]
fn padding_bold_and_italic_fonts_show_only_when_they_apply() {
    let mut plain = rig(UiText::default());
    plain.frame(vec![]);
    for field in [Text::UiFitPaddingX, Text::UiFitParent, Text::UiBoldFont] {
        assert!(
            component_field::test_field(&plain.ctx, field).is_none(),
            "{}",
            field.plain()
        );
    }
    let mut rich = rig(UiText {
        rich_text: true,
        fit_width: true,
        ..UiText::default()
    });
    rich.frame(vec![]);
    for field in [
        Text::UiFitPaddingX,
        Text::UiFitPaddingY,
        Text::UiFitParent,
        Text::UiBoldFont,
        Text::UiItalicFont,
    ] {
        assert!(
            component_field::test_field(&rich.ctx, field).is_some(),
            "{}",
            field.plain()
        );
    }
}

/// Every drawn text and where it is.
fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
    fn collect(shape: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
        match shape {
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, texts)),
            egui::Shape::Text(text) => {
                let rect = text.galley.rect.translate(text.pos.to_vec2());
                texts.push((text.galley.job.text.clone(), rect));
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for clipped in shapes {
        collect(&clipped.shape, &mut found);
    }
    found
}

/// The project here lists no Game Fonts, so each face starts on a font
/// that is not listed and goes back to Default.
#[test]
fn a_bold_and_an_italic_font_are_chosen_as_one_undo_step_each() {
    for (field, check) in [
        (
            Text::UiBoldFont,
            (|text: &UiText| text.bold_font.as_str()) as fn(&UiText) -> &str,
        ),
        (Text::UiItalicFont, |text: &UiText| {
            text.italic_font.as_str()
        }),
    ] {
        let mut rig = rig(UiText {
            rich_text: true,
            bold_font: "Assets/Fonts/Bold.ttf".into(),
            italic_font: "Assets/Fonts/Italic.ttf".into(),
            ..UiText::default()
        });
        let before = rig.editor.session.scene().clone();
        press(&mut rig, field, egui::Key::Enter);
        let shapes = rig.frame(vec![]);
        let at = texts(&shapes)
            .into_iter()
            .rev()
            .find(|(text, _)| text == Text::UiFontDefault.plain())
            .expect("Default is listed")
            .1
            .center();
        rig.frame(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            rig.frame(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        rig.frame(vec![]);
        rig.assert_change(before, field.plain(), |scene| {
            assert_eq!(check(&stored(scene)), "")
        });
    }
}

#[test]
fn a_fitted_axis_s_size_is_read_only_and_says_why() {
    let enabled = |rig: &Rig, field: Text| {
        let id = component_field::test_field(&rig.ctx, field)
            .unwrap_or_else(|| panic!("Missing {}", field.plain()));
        rig.ctx.read_response(id).unwrap().enabled()
    };
    let shows_note = |shapes: &[egui::epaint::ClippedShape]| {
        texts(shapes)
            .iter()
            .any(|(text, _)| text == Text::UiFitDriven.plain())
    };
    let mut free = rig(UiText::default());
    let shapes = free.frame(vec![]);
    assert!(enabled(&free, Text::UiWidth) && enabled(&free, Text::UiHeight));
    assert!(!shows_note(&shapes));

    let mut wide = rig(UiText {
        fit_width: true,
        ..UiText::default()
    });
    let shapes = wide.frame(vec![]);
    assert!(!enabled(&wide, Text::UiWidth), "the width follows the text");
    assert!(enabled(&wide, Text::UiHeight) && enabled(&wide, Text::UiPosX));
    assert!(shows_note(&shapes));
    wide.type_in(Text::UiWidth, "999");
    wide.key(egui::Key::Enter);
    wide.frame(vec![]);
    assert_eq!(wide.editor.session.revision(), 0, "nothing typed lands");

    // A parent whose label has Size Parent shows its size read only too.
    let objects = vec![
        ObjectNode {
            id: "button".into(),
            name: "Button".into(),
            parent: None,
            enabled: true,
            transform: Default::default(),
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components: Vec::new(),
        },
        ObjectNode {
            id: "caption".into(),
            name: "Caption".into(),
            parent: Some("button".into()),
            enabled: true,
            transform: Default::default(),
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components: vec![ComponentInstance {
                id: "caption-text".into(),
                enabled: true,
                kind: Component::UiText(UiText {
                    fit_height: true,
                    fit_parent: true,
                    ..UiText::default()
                }),
            }],
        },
    ];
    assert_eq!(fitted_axes(&objects[0], &objects), [false, true]);
    assert_eq!(fitted_axes(&objects[1], &objects), [false, true]);
}

#[test]
fn mcp_sets_rich_text_and_fit_and_reads_them_back_in_one_undo_step() {
    let mut rig = rig(UiText::default());
    let object = rig.editor.session.scene().objects[0].id.clone();
    let request = json!({
        "expected_session_token": "session",
        "expected_revision": rig.editor.session.revision().to_string(),
        "expected_asset_revision": rig.editor.material_asset_revision().to_string(),
        "edits": [{
            "operation": "replace",
            "object_id": object,
            "component": {
                "id": "label-text", "enabled": true, "type": "ui_text",
                "text": "Press <color=yellow>E</color>", "rich_text": true,
                "bold_font": "Assets/Fonts/Bold.ttf",
                "fit_width": true, "fit_padding": [16, 8], "fit_parent": true
            }
        }]
    });
    let answer = rig
        .editor
        .ai_command("session", "scene_components_edit", &request);
    assert_eq!(answer["ok"], true, "{answer}");
    let text = stored(rig.editor.session.scene());
    assert!(text.rich_text && text.fit_width && text.fit_parent && !text.fit_height);
    assert_eq!(text.fit_padding, [16.0, 8.0]);
    let read = rig.editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({ "object_id": object, "component_id": "label-text" }),
    );
    let read = read.to_string();
    for field in [
        r#""rich_text":true"#,
        r#""fit_width":true"#,
        r#""fit_padding":[16.0,8.0]"#,
        r#""bold_font":"Assets/Fonts/Bold.ttf""#,
    ] {
        assert!(read.contains(field), "{field} in {read}");
    }
    // A creator then adjusts the agent's Text by hand, and both undo in turn.
    rig.frame(vec![]);
    press(&mut rig, Text::UiFitHeight, egui::Key::Space);
    assert!(stored(rig.editor.session.scene()).fit_height);
    rig.editor.command(Action::Undo);
    assert!(!stored(rig.editor.session.scene()).fit_height);
    rig.editor.command(Action::Undo);
    assert_eq!(stored(rig.editor.session.scene()), UiText::default());
    // A bad padding is refused with nothing changed.
    let revision = rig.editor.session.revision();
    let mut bad = request.clone();
    bad["expected_revision"] = json!(revision.to_string());
    bad["edits"][0]["component"]["fit_padding"] = json!([-1, 0]);
    let refused = rig
        .editor
        .ai_command("session", "scene_components_edit", &bad);
    assert!(refused["error"].is_object(), "{refused}");
    assert_eq!(rig.editor.session.revision(), revision);
    // The catalog describes each field for an agent.
    let catalog = rot_scene::component_catalog::catalog();
    for field in [
        "rich_text",
        "bold_font",
        "italic_font",
        "fit_width",
        "fit_height",
        "fit_padding",
        "fit_parent",
    ] {
        assert!(catalog["ui_text"][field].is_object(), "{field}");
    }
}

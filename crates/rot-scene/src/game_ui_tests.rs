//! Game UI fields added after the first release: they are optional, not
//! written at their defaults, and validated.
use super::*;
use crate::component_scene::{ComponentInstance, ComponentScene};

/// The UI samples as committed: each reads and saves to the same JSON and,
/// where the editor wrote the file, the same bytes.
const SAMPLES: &[(&str, &[u8])] = &[
    (
        "button-counter",
        include_bytes!("../../../examples/content/button-counter/counter.scene.json"),
    ),
    (
        "canvas-design",
        include_bytes!("../../../examples/content/canvas-design/arrange-hud.scene.json"),
    ),
    (
        "localization",
        include_bytes!("../../../examples/content/localization/menu.scene.json"),
    ),
    (
        "ui-input",
        include_bytes!("../../../examples/content/ui-input/name-entry.scene.json"),
    ),
    (
        "ui-layout",
        include_bytes!("../../../examples/content/ui-layout/menu.scene.json"),
    ),
    (
        "ui-scroll",
        include_bytes!("../../../examples/content/ui-scroll/save-list.scene.json"),
    ),
    (
        "ui-slider",
        include_bytes!("../../../examples/content/ui-slider/slider.scene.json"),
    ),
    (
        "ui-toggle",
        include_bytes!("../../../examples/content/ui-toggle/options.scene.json"),
    ),
];

/// Keys this package added, none of which an existing scene writes.
const P5B_152_FIELDS: &[&str] = &[
    "draw_as",
    "\"border\"",
    "fill_center",
    "\"opacity\"",
    "\"font\"",
];

/// The samples whose committed bytes are the editor's own output.
/// Button Counter matches since its actions moved to the project (P5B-194).
const EDITOR_WRITTEN: &[&str] = &["button-counter", "localization"];

/// Objects this package added to the Toggle sample to show its fields; the
/// rest of that scene is as before and must save without them.
const P5B_152_SAMPLE_OBJECTS: &[&str] = &["panel", "size-label", "subtitle-size", "size-note"];

#[test]
fn existing_ui_scenes_save_the_same_fields_and_bytes() {
    let mut same_bytes = Vec::new();
    for (name, source) in SAMPLES {
        let mut scene = ComponentScene::read_json(*source).unwrap();
        if *name == "ui-toggle" {
            let before = scene.objects.len();
            scene
                .objects
                .retain(|object| !P5B_152_SAMPLE_OBJECTS.contains(&object.id.as_str()));
            assert_eq!(before - scene.objects.len(), P5B_152_SAMPLE_OBJECTS.len());
        }
        let mut saved = Vec::new();
        scene.write_json(&mut saved).unwrap();
        // Saving what was saved gives the same bytes.
        let mut again = Vec::new();
        ComponentScene::read_json(saved.as_slice())
            .unwrap()
            .write_json(&mut again)
            .unwrap();
        assert_eq!(again, saved, "{name}");
        if saved.trim_ascii_end() == source.trim_ascii_end() {
            same_bytes.push(*name);
        }
        let text = String::from_utf8(saved).unwrap();
        for field in P5B_152_FIELDS {
            assert!(!text.contains(field), "{name} wrote {field}");
        }
    }
    // The samples the editor wrote save to their own bytes; the others were
    // written by hand and leave out fields at their defaults.
    assert_eq!(same_bytes, EDITOR_WRITTEN, "{same_bytes:?}");
}

fn image(value: UiImage) -> ComponentInstance {
    ComponentInstance {
        id: "image".into(),
        enabled: true,
        kind: Component::UiImage(value),
    }
}

#[test]
fn a_sliced_image_round_trips_and_its_border_is_validated() {
    let sliced = UiImage {
        draw_as: UiImageDrawAs::Sliced,
        border: [8.0, 8.0, 4.0, 12.0],
        fill_center: false,
        ..UiImage::default()
    };
    let json = serde_json::to_value(&sliced).unwrap();
    assert_eq!(json["draw_as"], "sliced");
    assert_eq!(json["border"], serde_json::json!([8.0, 8.0, 4.0, 12.0]));
    assert_eq!(json["fill_center"], false);
    assert_eq!(serde_json::from_value::<UiImage>(json).unwrap(), sliced);
    let plain = serde_json::to_value(UiImage::default()).unwrap();
    assert_eq!(
        plain.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["color", "fill", "fill_direction"]
    );
    assert!(validate_ui(&[image(sliced.clone())], false).is_ok());
    for border in [
        [-1.0, 0.0, 0.0, 0.0],
        [0.0, f32::NAN, 0.0, 0.0],
        [0.0, 0.0, 0.0, 20000.0],
    ] {
        assert!(
            validate_ui(
                &[image(UiImage {
                    border,
                    ..sliced.clone()
                })],
                false
            )
            .is_err(),
            "{border:?}"
        );
    }
    assert!(sliced.border_fits(16, 16));
    assert!(
        !sliced.border_fits(15, 16),
        "left and right exceed the width"
    );
    assert!(
        !sliced.border_fits(16, 15),
        "top and bottom exceed the height"
    );
}

#[test]
fn a_rect_transform_reads_and_places_its_position_and_size_in_inspector_units() {
    // Fixed anchors: Pos is the centre's offset and Width and Height the
    // size, as the Inspector shows them.
    let fixed = UiRect {
        offset_min: [-90.0, -30.0],
        offset_max: [110.0, 70.0],
        ..UiRect::default()
    };
    assert_eq!(fixed.position(), [10.0, 20.0]);
    assert_eq!(fixed.size(), [200.0, 100.0]);
    let placed = fixed.placed([-40.0, 5.5], [320.0, 48.0]);
    assert_eq!(placed.offset_min, [-200.0, -18.5]);
    assert_eq!(placed.offset_max, [120.0, 29.5]);
    assert_eq!(
        (placed.anchor_min, placed.anchor_max),
        (fixed.anchor_min, fixed.anchor_max)
    );
    assert_eq!(placed.position(), [-40.0, 5.5]);
    assert_eq!(placed.size(), [320.0, 48.0]);
    // Stretched across: the size is how far past the anchors it reaches,
    // here 10 in from each side.
    let stretched = UiRect::anchored([0.0, 0.0], [1.0, 1.0], [10.0, 10.0], [-10.0, -10.0]);
    assert_eq!(stretched.position(), [0.0, 0.0]);
    assert_eq!(stretched.size(), [-20.0, -20.0]);
}

#[test]
fn opacity_is_written_only_when_below_1_and_kept_between_0_and_1() {
    let rect = |opacity: f32| ComponentInstance {
        id: "rect".into(),
        enabled: true,
        kind: Component::UiRect(UiRect {
            opacity,
            ..UiRect::default()
        }),
    };
    let plain = serde_json::to_value(UiRect::default()).unwrap();
    assert!(plain.get("opacity").is_none());
    let half = UiRect {
        opacity: 0.5,
        ..UiRect::default()
    };
    let json = serde_json::to_value(&half).unwrap();
    assert_eq!(json["opacity"], 0.5);
    assert_eq!(serde_json::from_value::<UiRect>(json).unwrap(), half);
    // A scene from before opacity reads at 1.
    let earlier: UiRect = serde_json::from_str(
        r#"{"anchor_min":[0.5,0.5],"anchor_max":[0.5,0.5],"offset_min":[0,0],"offset_max":[1,1]}"#,
    )
    .unwrap();
    assert_eq!(earlier.opacity, 1.0);
    for opacity in [0.0, 0.5, 1.0] {
        assert!(validate_ui(&[rect(opacity)], false).is_ok(), "{opacity}");
    }
    for opacity in [-0.1, 1.1, f32::NAN] {
        assert!(validate_ui(&[rect(opacity)], false).is_err(), "{opacity}");
    }
}

#[test]
fn an_input_field_accepts_up_to_4096_characters() {
    let mut field = UiInputField {
        text: "é".repeat(4096),
        max_length: 4096,
        ..UiInputField::default()
    };
    assert!(field.is_valid());
    field.text.push('x');
    assert!(!field.is_valid());
    field.max_length = 4097;
    assert!(!field.is_valid());
    assert!(UiInputField {
        placeholder: "x".repeat(256),
        ..UiInputField::default()
    }
    .is_valid());
    assert!(!UiInputField {
        placeholder: "x".repeat(257),
        ..UiInputField::default()
    }
    .is_valid());
}

#[test]
fn input_field_modes_roundtrip_and_defaults_save_the_same_bytes() {
    let old = concat!(
        r#"{"interactable":true,"text":"Ada","placeholder":"Name","max_length":32,"#,
        r#""font_size":20.0,"text_color":[0.0,0.0,0.0,1.0],"placeholder_color":[0.0,0.0,0.0,0.5],"#,
        r#""normal":[1.0,1.0,1.0,1.0],"highlighted":[1.0,1.0,1.0,1.0],"#,
        r#""pressed":[1.0,1.0,1.0,1.0],"disabled":[1.0,1.0,1.0,1.0]}"#,
    );
    let plain: UiInputField = serde_json::from_str(old).unwrap();
    assert_eq!(serde_json::to_string(&plain).unwrap(), old);
    let mut json = serde_json::to_value(&plain).unwrap();
    json["line_type"] = "single_line".into();
    json["content_type"] = "standard".into();
    assert_eq!(serde_json::from_value::<UiInputField>(json).unwrap(), plain);

    for (key, setting) in [
        ("line_type", "multi_line_submit"),
        ("line_type", "multi_line_newline"),
        ("content_type", "password"),
    ] {
        let mut json = serde_json::to_value(&plain).unwrap();
        json[key] = setting.into();
        let field: UiInputField = serde_json::from_value(json.clone()).unwrap();
        assert!(field.is_valid());
        assert_eq!(serde_json::to_value(field).unwrap(), json);
    }
}

#[test]
fn input_field_modes_validate_text_and_normalize_windows_paste() {
    for line_type in ["single_line", "multi_line_submit", "multi_line_newline"] {
        let mut field: UiInputField = serde_json::from_value(serde_json::json!({
            "line_type": line_type,
            "max_length": 3,
        }))
        .unwrap();
        let multiline = line_type != "single_line";
        assert_eq!(field.accepts("é\né"), multiline);
        assert!(!field.accepts("\r\n"));
        assert!(!field.accepts("\t"));
        assert!(!field.accepts("\0"));
        assert_eq!(
            field.typed("", "é\r\n\t\u{7}éx"),
            if multiline { "é\né" } else { "ééx" }
        );
        field.text = "é\né".into();
        assert_eq!(field.is_valid(), multiline);
    }
}

#[test]
fn a_password_input_field_rejects_both_multiline_modes_with_a_reason() {
    let rect = ComponentInstance {
        id: "rect".into(),
        enabled: true,
        kind: Component::UiRect(UiRect::default()),
    };
    for line_type in ["single_line", "multi_line_submit", "multi_line_newline"] {
        let field: UiInputField = serde_json::from_value(serde_json::json!({
            "line_type": line_type,
            "content_type": "password",
        }))
        .unwrap();
        assert!(field.accepts("é👋"));
        assert!(!field.accepts("é\né"));
        assert_eq!(field.is_valid(), line_type == "single_line");
        let input = ComponentInstance {
            id: "password".into(),
            enabled: true,
            kind: Component::UiInputField(field),
        };
        let result = validate_ui(&[rect.clone(), input], false);
        if line_type == "single_line" {
            result.unwrap();
        } else {
            assert!(result
                .unwrap_err()
                .to_string()
                .contains("requires Single Line for Password"));
        }
    }
}

#[test]
fn a_font_is_a_project_path_written_only_when_set() {
    let plain = serde_json::to_value(UiText::default()).unwrap();
    assert!(plain.get("font").is_none());
    let titled = UiText {
        font: "Assets/Fonts/Title.ttf".into(),
        ..UiText::default()
    };
    let json = serde_json::to_value(&titled).unwrap();
    assert_eq!(json["font"], "Assets/Fonts/Title.ttf");
    assert_eq!(serde_json::from_value::<UiText>(json).unwrap(), titled);
    let text = |font: &str| ComponentInstance {
        id: "text".into(),
        enabled: true,
        kind: Component::UiText(UiText {
            font: font.into(),
            ..UiText::default()
        }),
    };
    let field = |font: &str| UiInputField {
        font: font.into(),
        ..UiInputField::default()
    };
    for font in ["", "Assets/Fonts/Title.ttf", "Fonts/Body.otf"] {
        assert!(validate_ui(&[text(font)], false).is_ok(), "{font}");
        assert!(field(font).is_valid(), "{font}");
    }
    for font in ["/etc/fonts/a.ttf", "../a.ttf", "Assets/a.png", "C:/a.ttf"] {
        assert!(validate_ui(&[text(font)], false).is_err(), "{font}");
        assert!(!field(font).is_valid(), "{font}");
    }
}

#[test]
fn rich_text_and_fit_are_written_only_when_set_and_validated() {
    let plain = serde_json::to_value(UiText::default()).unwrap();
    assert_eq!(
        plain.as_object().unwrap().keys().collect::<Vec<_>>(),
        [
            "align_x",
            "align_y",
            "color",
            "font_size",
            "key",
            "text",
            "wrap"
        ]
    );
    // A Text with none of them set prints as it always did.
    assert!(!format!("{:?}", UiText::default()).contains("fit"));
    let styled = UiText {
        rich_text: true,
        bold_font: "Assets/Fonts/Bold.ttf".into(),
        italic_font: "Assets/Fonts/Italic.ttf".into(),
        fit_width: true,
        fit_height: true,
        fit_padding: [12.0, 6.0],
        fit_parent: true,
        ..UiText::default()
    };
    let json = serde_json::to_value(&styled).unwrap();
    for field in [
        "rich_text",
        "bold_font",
        "italic_font",
        "fit_width",
        "fit_height",
        "fit_padding",
        "fit_parent",
    ] {
        assert!(json.get(field).is_some(), "{field}");
    }
    assert_eq!(serde_json::from_value::<UiText>(json).unwrap(), styled);
    let part = |value: UiText| ComponentInstance {
        id: "text".into(),
        enabled: true,
        kind: Component::UiText(value),
    };
    assert!(validate_ui(&[part(styled.clone())], false).is_ok());
    for bad in [
        UiText {
            fit_padding: [-1.0, 0.0],
            ..styled.clone()
        },
        UiText {
            fit_padding: [0.0, 1001.0],
            ..styled.clone()
        },
        UiText {
            bold_font: "/etc/font.ttf".into(),
            ..styled.clone()
        },
        UiText {
            italic_font: "Assets/Fonts/Italic.png".into(),
            ..styled.clone()
        },
    ] {
        assert!(validate_ui(&[part(bad.clone())], false).is_err(), "{bad:?}");
    }
}

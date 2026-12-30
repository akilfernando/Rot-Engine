use super::*;
use crate::game_ui::{UiDrawPlan, UiFrame, UiOverride, UiText};
use crate::input::{GamepadLabels, InputDevice, SessionBindings};
use crate::localization::format::{self, FormatValue, FormatValues};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;

fn prompts(device: InputDevice, strings: &[(&str, &str)]) -> Arc<ActionPrompts> {
    let bindings = SessionBindings::new(
        serde_json::from_value(json!({
            "jump": {"kind": {"type": "button", "keys": ["space"], "gamepad_buttons": ["south"]}},
            "ui.back-1": {"kind": {"type": "button", "keys": ["b"], "gamepad_buttons": ["east"]}},
            "unbound": {"kind": {"type": "button", "keys": []}}
        }))
        .unwrap(),
    );
    let strings: BTreeMap<String, String> = strings
        .iter()
        .map(|(key, text)| ((*key).into(), (*text).into()))
        .collect();
    Arc::new(ActionPrompts::new(
        &bindings,
        device,
        GamepadLabels::Neutral,
        &|key| strings.get(key).cloned(),
    ))
}

fn filled(text: &str) -> String {
    fill(text, &prompts(InputDevice::Keyboard, &[]), false).into_owned()
}

#[test]
fn only_the_exact_place_is_filled() {
    for (text, shown) in [
        ("Press {action:jump} to jump", "Press Space to jump"),
        ("{action:jump}{action:ui.back-1}", "SpaceB"),
        // The place itself, in both written forms.
        (r"\{action:jump\} is a place", "{action:jump} is a place"),
        (r"\{action:jump} is a place", "{action:jump} is a place"),
        // Unknown, or with nothing bound: as written.
        ("{action:jmup}", "{action:jmup}"),
        ("{action:unbound}", "{action:unbound}"),
        // Everything else is text.
        ("{action: jump} {action:}", "{action: jump} {action:}"),
        ("{Action:jump} {action:jump", "{Action:jump} {action:jump"),
        ("{action} {{action:jump}}", "{action} {Space}"),
        (r"{action:jump} C:\{x\} é{", r"Space C:\{x\} é{"),
    ] {
        assert_eq!(filled(text), shown, "{text}");
    }
    let plain = fill("No place { here }", &ActionPrompts::default(), true);
    assert!(matches!(plain, Cow::Borrowed(_)), "nothing is copied");
    // What a check reads.
    let text = r"{action:jump} \{action:literal\} {action:} {action:jmup}";
    assert_eq!(actions(text).collect::<Vec<_>>(), ["jump", "jmup"]);
}

#[test]
fn a_long_translation_is_cut_at_the_limit_of_a_text() {
    let long = "é".repeat(1000);
    let prompts = prompts(InputDevice::Keyboard, &[("input.key.space", &long)]);
    let text = "{action:jump}".repeat(MAX_UI_TEXT_BYTES / 13);
    let shown = fill(&text, &prompts, false);
    assert!((MAX_UI_TEXT_BYTES - 1..=MAX_UI_TEXT_BYTES).contains(&shown.len()));
}

fn frame() -> UiFrame {
    UiFrame {
        plan: Arc::new(UiDrawPlan {
            layers: Vec::new(),
            has_buttons: false,
        }),
        overrides: Arc::default(),
        strings: Arc::default(),
        language: Arc::from("en"),
        prompts: prompts(InputDevice::Keyboard, &[]),
        direction: Default::default(),
    }
}

#[test]
fn a_text_shows_the_prompt_from_each_place_its_words_come_from() {
    let mut frame = frame();
    let text = UiText {
        text: "Press {action:jump}".into(),
        key: "hint".into(),
        ..UiText::default()
    };
    assert_eq!(frame.text("hint-text", &text), "Press Space");
    frame.prompts = prompts(InputDevice::Gamepad, &[]);
    assert_eq!(frame.text("hint-text", &text), "Press South");
    // A translation puts the place where its grammar wants it.
    frame.strings = Arc::new(
        [(
            "hint".to_owned(),
            "{action:jump} drücken, {name}".to_owned(),
        )]
        .into(),
    );
    assert_eq!(frame.text("hint-text", &text), "South drücken, {name}");
    // With values: a value that looks like a place is a value.
    let mut change = UiOverride {
        values: Some(Arc::new(
            [(
                "name".to_owned(),
                FormatValue::Text("{action:jump}".to_owned()),
            )]
            .into(),
        )),
        ..UiOverride::default()
    };
    let overrides = |change: &UiOverride| Arc::new([("hint-text".into(), change.clone())].into());
    frame.overrides = overrides(&change);
    assert_eq!(
        frame.text("hint-text", &text),
        "South drücken, {action:jump}"
    );
    // A script's own text.
    change.text = Some(Arc::from("Tap {action:jump}, {action:jmup}"));
    frame.overrides = overrides(&change);
    assert_eq!(frame.text("hint-text", &text), "Tap South, {action:jmup}");
}

#[test]
fn a_name_with_brackets_is_drawn_and_not_read_as_a_tag() {
    let mut frame = frame();
    let strings = [("input.key.space", "<b>&Space")];
    frame.prompts = prompts(InputDevice::Keyboard, &strings);
    let mut text = UiText {
        text: "<i>{action:jump}</i>".into(),
        rich_text: true,
        ..UiText::default()
    };
    let shown = frame.text("hint-text", &text);
    assert_eq!(shown, "<i>&lt;b>&amp;Space</i>");
    let runs = rich::parse(&shown).unwrap();
    assert_eq!(runs.len(), 1);
    assert!(runs[0].italic && !runs[0].bold);
    assert_eq!(runs[0].text, "<b>&Space");
    // Without Rich Text the name is drawn as it is.
    text.rich_text = false;
    assert_eq!(frame.text("hint-text", &text), "<i><b>&Space</i>");
}

#[test]
fn the_string_formatter_keeps_the_place_and_the_test_language_keeps_it_exact() {
    let values: FormatValues = [("count".to_owned(), FormatValue::Integer(2))].into();
    let written = "{count, plural, one {# try} other {# tries}}: {action:ui.back-1}";
    format::check(written).unwrap();
    let done = format::format(written, &values, "en");
    assert_eq!(done.text, "2 tries: {action:ui.back-1}");
    assert!(done.problems.is_empty(), "{:?}", done.problems);
    // Escaped, it is text.
    let escaped = format::format(r"\{action:jump\} {count}", &values, "en");
    assert_eq!(escaped.text, "{action:jump} 2");
    // Near misses are still mistakes in a string with values.
    assert!(format::check("{action: jump}").is_err());

    let long = crate::localization::pseudo::lengthen("Press {action:jump} now");
    assert!(long.contains("{action:jump}"), "{long}");
    assert_ne!(long, "Press {action:jump} now");
    let long = crate::localization::pseudo::lengthen(r"\{action:jump\} is a place");
    assert_eq!(actions(&long).count(), 0, "still written out: {long}");
}

#[test]
fn a_prompt_among_right_to_left_words_keeps_its_order() {
    assert_eq!(filled("اضغط {action:jump}"), "اضغط \u{2068}Space\u{2069}");
    assert_eq!(filled("Press {action:jump}"), "Press Space");
}

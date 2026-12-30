//! Right-to-left text under its field on the Localization page and in the
//! Inspector, the message when no font has its letters, and a language's
//! direction.
use super::super::component_inspector_commit_tests::Rig;
use super::super::{Action, ProjectPage};
use super::*;
use rot_scene::component_scene::{Component, ComponentInstance};
use rot_scene::game_ui::{UiDropdown, UiInputField, UiRect, UiText};
use std::path::Path;

const HEBREW: &str = "שלום Ali 25";

fn collect(shape: &egui::Shape, texts: &mut Vec<(String, egui::Rect)>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, texts)),
        egui::Shape::Text(text) => texts.push((
            text.galley.text().to_owned(),
            text.galley.rect.translate(text.pos.to_vec2()),
        )),
        _ => {}
    }
}

/// Every text drawn once the fonts are in use.
fn drawn(rig: &mut Rig) -> Vec<(String, egui::Rect)> {
    let mut texts = Vec::new();
    for _ in 0..4 {
        texts.clear();
        for clipped in rig.frame(vec![]) {
            collect(&clipped.shape, &mut texts);
        }
    }
    texts
}

fn times(texts: &[(String, egui::Rect)], wanted: &str) -> usize {
    texts.iter().filter(|(text, _)| text == wanted).count()
}

/// A project with a string table and, when asked, a font with Hebrew letters.
fn rig(font: bool, objects: Vec<Component>) -> Rig {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let dir = tempfile::Builder::new()
        .prefix("text-preview-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    std::fs::write(
        dir.path().join("strings.csv"),
        format!("key,en,Hebrew\nmenu.hello,Hello Ali 25,{HEBREW}\n"),
    )
    .unwrap();
    if font {
        std::fs::create_dir(dir.path().join("Assets")).unwrap();
        std::fs::write(
            dir.path().join("Assets/Hebrew.ttf"),
            include_bytes!("../../../rot-app/test-data/NotoSansHebrew-Subset.ttf"),
        )
        .unwrap();
        std::fs::write(
            dir.path().join(".rot-project.json"),
            r#"{"player":{"title":"Menu","localization":{"fonts":["Assets/Hebrew.ttf"]}}}"#,
        )
        .unwrap();
    }
    Rig::in_dir(dir, |scene| {
        for (index, kind) in objects.into_iter().enumerate() {
            scene.objects[0].components.push(ComponentInstance {
                id: format!("part-{index}"),
                enabled: true,
                kind,
            });
        }
    })
}

fn press(rig: &mut Rig, text: &str) {
    let texts = drawn(rig);
    let at = texts
        .iter()
        .rev()
        .find(|(shown, _)| shown == text)
        .unwrap_or_else(|| panic!("{text} is not in {texts:?}"))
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
}

#[test]
fn the_string_table_shows_right_to_left_text_as_the_game_draws_it() {
    let mut rig = rig(true, Vec::new());
    rig.editor.project_settings = Some(ProjectPage::Localization);
    let texts = drawn(&mut rig);
    // Once in the field and once under it; the English text has no preview.
    assert_eq!(times(&texts, HEBREW), 2, "{texts:?}");
    assert_eq!(times(&texts, "Hello Ali 25"), 1);
    assert_eq!(times(&texts, Text::GameTextPreview.plain()), 1);
    assert_eq!(times(&texts, Text::GameTextNoFont.plain()), 0);
}

#[test]
fn text_no_game_font_can_draw_says_so() {
    let mut rig = rig(false, Vec::new());
    rig.editor.project_settings = Some(ProjectPage::Localization);
    let texts = drawn(&mut rig);
    assert_eq!(times(&texts, Text::GameTextNoFont.plain()), 1, "{texts:?}");
    assert_eq!(times(&texts, Text::GameTextPreview.plain()), 0);
}

#[test]
fn a_font_without_the_letters_says_so() {
    let ctx = egui::Context::default();
    let loaded = rot_app::game_fonts::load(&["Hebrew.ttf".into()], |_, _| {
        Ok(include_bytes!("../../../rot-app/test-data/NotoSansHebrew-Subset.ttf").to_vec())
    });
    assert!(loaded.problems.is_empty());
    let mut shown = Vec::new();
    for _ in 0..3 {
        let mut output = ctx.run_ui(Default::default(), |ui| {
            set_fonts(ui.ctx(), loaded.fonts.clone(), TextDirection::Automatic);
            show(ui, "سلام", "");
        });
        output.textures_delta.clear();
        shown.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut shown);
        }
    }
    assert_eq!(times(&shown, Text::GameTextNoFont.plain()), 1, "{shown:?}");
}

#[test]
fn the_inspector_shows_a_caption_a_hint_and_an_option_in_order() {
    let rect = || Component::UiRect(UiRect::default());
    let mut text = rig(
        true,
        vec![
            rect(),
            Component::UiText(UiText {
                text: "<b>שלום</b> Ali".into(),
                rich_text: true,
                ..Default::default()
            }),
        ],
    );
    // Without its tags.
    assert_eq!(times(&drawn(&mut text), "שלום Ali"), 1);
    let mut field = rig(
        true,
        vec![
            rect(),
            Component::UiInputField(UiInputField {
                placeholder: "שלום".into(),
                ..Default::default()
            }),
        ],
    );
    assert_eq!(times(&drawn(&mut field), Text::GameTextPreview.plain()), 1);
    let mut list = UiDropdown::default();
    list.options[0].text = "שלום".into();
    let mut list = rig(true, vec![rect(), Component::UiDropdown(list)]);
    assert_eq!(times(&drawn(&mut list), Text::GameTextPreview.plain()), 1);
}

#[test]
fn a_column_named_in_words_is_given_its_direction() {
    let mut rig = rig(true, Vec::new());
    rig.editor.project_settings = Some(ProjectPage::Localization);
    // Where the text on the In Game row starts.
    let preview = |rig: &mut Rig| {
        let texts = drawn(rig);
        let row = texts
            .iter()
            .find(|(text, _)| text == Text::GameTextPreview.plain())
            .unwrap()
            .1;
        texts
            .iter()
            .find(|(text, rect)| text == HEBREW && rect.y_range().contains(row.center().y))
            .unwrap_or_else(|| panic!("no preview in {texts:?}"))
            .1
            .left()
    };
    // The name is not a tag, so the line starts at the left.
    let before = preview(&mut rig);
    press(&mut rig, Text::LocalizationDirections.plain());
    // English is the first row and Hebrew the second; both are automatic.
    let automatic = Text::LocalizationDirectionAuto
        .plain()
        .replace("{direction}", Text::LocalizationLeftToRight.plain());
    assert_eq!(times(&drawn(&mut rig), &automatic), 2);
    press(&mut rig, &automatic);
    press(&mut rig, Text::LocalizationRightToLeft.plain());
    let settings = |rig: &Rig| rig.editor.localization_languages();
    let directions = settings(&rig).directions;
    assert_eq!(directions.len(), 1);
    assert!(settings(&rig).right_to_left("Hebrew"));
    let after = preview(&mut rig);
    assert!(after > before + 5.0, "{after} is right of {before}");
    // One Undo step takes it back.
    rig.editor.command(Action::Undo);
    assert!(settings(&rig).directions.is_empty());
}

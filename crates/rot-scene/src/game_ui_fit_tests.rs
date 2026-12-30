//! Texts that size their Rect Transform, measured by a stand-in that gives
//! each character half the font size and each line the font size.
use super::super::{
    UiButton, UiCanvas, UiChildAlign, UiImage, UiLayoutDirection, UiOverride, UiScroll,
};
use super::*;
use crate::component_scene::{ComponentInstance, ObjectNode};
use std::collections::BTreeMap;

fn part(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

fn node(id: &str, parent: Option<&str>, components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: parent.map(str::to_owned),
        transform: Default::default(),
        components,
    }
}

/// A Canvas 1000 units high, which a 2000 by 1000 point screen draws at one
/// point a unit.
fn scene(objects: Vec<ObjectNode>) -> ComponentScene {
    let session = crate::Session::new(crate::Scene::empty("fit")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    scene.objects.push(node(
        "canvas",
        None,
        vec![part(
            "canvas-canvas",
            Component::UiCanvas(UiCanvas {
                sort_order: 0,
                reference_height: 1000.0,
                ..Default::default()
            }),
        )],
    ));
    scene.objects.extend(objects);
    scene
}

pub(crate) const SCREEN: [f32; 2] = [2000.0, 1000.0];

/// The Text on object `owner`, and whether that component is enabled.
fn text_mut<'a>(scene: &'a mut ComponentScene, owner: &str) -> (&'a mut UiText, &'a mut bool) {
    scene
        .objects
        .iter_mut()
        .find(|object| object.id == owner)
        .unwrap()
        .components
        .iter_mut()
        .find_map(|component| match &mut component.kind {
            Component::UiText(text) => Some((text, &mut component.enabled)),
            _ => None,
        })
        .unwrap()
}

fn rect(position: [f32; 2], size: [f32; 2]) -> UiRect {
    UiRect::default().placed(position, size)
}

fn label(id: &str, parent: &str, rect: UiRect, text: UiText) -> ObjectNode {
    node(
        id,
        Some(parent),
        vec![
            part(&format!("{id}-rect"), Component::UiRect(rect)),
            part(&format!("{id}-text"), Component::UiText(text)),
        ],
    )
}

fn fitted(text: &str, width: bool, height: bool) -> UiText {
    UiText {
        text: text.into(),
        font_size: 20.0,
        fit_width: width,
        fit_height: height,
        ..UiText::default()
    }
}

struct Built {
    frame: UiFrame,
    fit: Option<Arc<UiFitPlan>>,
}

fn build(scene: &ComponentScene) -> Built {
    let hierarchy = scene.validate().unwrap();
    let plan = UiDrawPlan::new(scene, &hierarchy).unwrap();
    let fit = UiFitPlan::new(scene, &plan);
    Built {
        frame: UiFrame {
            plan,
            overrides: Arc::default(),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
            direction: Default::default(),
        },
        fit,
    }
}

/// Half the font size a character, the font size a line, wrapped by
/// characters at the width when there is one. Counts its calls.
fn measure(calls: &mut usize) -> impl FnMut(UiMeasure<'_>) -> [f32; 2] + '_ {
    move |request| {
        *calls += 1;
        let size = request.style.font_size;
        let width = request.text.chars().count() as f32 * size * 0.5;
        match request.wrap {
            Some(wrap) if width > wrap => {
                let per_line = (wrap / (size * 0.5)).floor().max(1.0);
                let lines = (request.text.chars().count() as f32 / per_line).ceil();
                [per_line * size * 0.5, lines * size]
            }
            _ => [width, size],
        }
    }
}

/// The frame placed by its fitted Texts, and how many were measured.
fn placed(built: &Built) -> (UiFrame, usize) {
    let mut calls = 0;
    let fitted = built.frame.fit(
        built.fit.as_ref().expect("a fitted Text"),
        SCREEN,
        &mut measure(&mut calls),
    );
    let plan = Arc::new(built.frame.plan.fitted(&fitted));
    (built.frame.with_fitted(&fitted, plan), calls)
}

fn row_of<'a>(frame: &'a UiFrame, owner: &str, scene: &ComponentScene) -> &'a UiRow {
    let index = scene
        .objects
        .iter()
        .position(|object| object.id == owner)
        .unwrap();
    frame.plan.layers[0]
        .rows
        .iter()
        .find(|row| row.owner_index == index)
        .unwrap()
}

fn size_of(frame: &UiFrame, owner: &str, scene: &ComponentScene) -> [f32; 2] {
    frame.row_rect(row_of(frame, owner, scene)).unwrap().size()
}

#[test]
fn scenes_without_a_fitted_text_have_no_fit_plan() {
    let plain = scene(vec![label(
        "label",
        "canvas",
        UiRect::default(),
        UiText::default(),
    )]);
    assert!(build(&plain).fit.is_none());
    let mut off = plain.clone();
    let (text, enabled) = text_mut(&mut off, "label");
    text.fit_width = true;
    *enabled = false;
    assert!(build(&off).fit.is_none(), "a disabled Text does not fit");
}

#[test]
fn a_fitted_width_follows_a_short_and_a_long_text() {
    let mut text = fitted("Go", true, false);
    text.fit_padding = [8.0, 4.0];
    text.key = "menu.play".into();
    let scene = scene(vec![label(
        "label",
        "canvas",
        rect([50.0, -20.0], [300.0, 60.0]),
        text,
    )]);
    let mut built = build(&scene);
    let (short, calls) = placed(&built);
    assert_eq!(calls, 1);
    // Two characters of 10, padded 8 each side; the height is authored.
    assert_eq!(size_of(&short, "label", &scene), [36.0, 60.0]);
    let row = row_of(&short, "label", &scene);
    assert_eq!(short.row_rect(row).unwrap().position(), [50.0, -20.0]);
    // The key's string in a longer language widens it in the same pass.
    built.frame.strings = Arc::new(BTreeMap::from([(
        "menu.play".to_owned(),
        "Continue the game".to_owned(),
    )]));
    let (long, _) = placed(&built);
    assert_eq!(size_of(&long, "label", &scene), [186.0, 60.0]);
    assert_eq!(
        long.row_rect(row_of(&long, "label", &scene))
            .unwrap()
            .position(),
        [50.0, -20.0],
        "the centre stays"
    );
}

#[test]
fn a_wrapped_text_grows_in_height_at_its_own_width() {
    let mut text = fitted(&"x".repeat(30), false, true);
    text.font_size = 10.0;
    text.fit_padding = [5.0, 2.0];
    let scene = scene(vec![label(
        "note",
        "canvas",
        rect([0.0, 0.0], [100.0, 10.0]),
        text.clone(),
    )]);
    let (frame, _) = placed(&build(&scene));
    // 90 units inside the padding hold 18 characters: two lines of 10.
    assert_eq!(size_of(&frame, "note", &scene), [100.0, 24.0]);
    // Without wrap it is one line however long.
    let mut one_line = scene.clone();
    text_mut(&mut one_line, "note").0.wrap = false;
    let (frame, _) = placed(&build(&one_line));
    assert_eq!(size_of(&frame, "note", &one_line), [100.0, 14.0]);
}

#[test]
fn a_stretched_axis_fits_by_its_size_past_the_anchors() {
    // Anchored across the whole 2000-unit width: a fitted width of 36 is a
    // size 1964 short of the anchors, centred where it was.
    let stretched = UiRect::anchored([0.0, 0.5], [1.0, 0.5], [0.0, -30.0], [0.0, 30.0]);
    let mut text = fitted("Go", true, false);
    text.fit_padding = [8.0, 0.0];
    let scene = scene(vec![label("bar", "canvas", stretched, text)]);
    let (frame, _) = placed(&build(&scene));
    let rect = frame
        .row_rect(row_of(&frame, "bar", &scene))
        .unwrap()
        .into_owned();
    assert_eq!(rect.size(), [36.0 - 2000.0, 60.0]);
    assert_eq!(rect.position(), [0.0, 0.0]);
}

fn group(direction: UiLayoutDirection, scroll: bool) -> ObjectNode {
    node(
        "list",
        Some("canvas"),
        vec![
            part(
                "list-rect",
                Component::UiRect(rect([0.0, 0.0], [400.0, 100.0])),
            ),
            part(
                "list-layout",
                Component::UiLayout(UiLayout {
                    direction,
                    spacing: 10.0,
                    padding: [4.0; 4],
                    child_align: UiChildAlign::Start,
                    scroll,
                    ..UiLayout::default()
                }),
            ),
        ],
    )
}

#[test]
fn a_layout_group_places_fitted_children_without_overlap() {
    let words = ["A", "Longer words", "Mid"];
    let children = |width: bool| {
        words
            .iter()
            .enumerate()
            .map(|(index, word)| {
                let mut text = fitted(word, width, !width);
                text.wrap = false;
                // Taller text for each next child, so heights differ.
                text.font_size = 20.0 + 10.0 * index as f32;
                label(
                    &format!("item-{index}"),
                    "list",
                    rect([0.0, 0.0], [50.0, 50.0]),
                    text,
                )
            })
            .collect::<Vec<_>>()
    };
    // A column: each top is the last bottom plus the spacing.
    let mut objects = vec![group(UiLayoutDirection::Vertical, true)];
    objects.extend(children(false));
    let column = scene(objects);
    let (frame, _) = placed(&build(&column));
    let mut top = 4.0;
    for (index, height) in [20.0, 30.0, 40.0].into_iter().enumerate() {
        let rect = frame
            .row_rect(row_of(&frame, &format!("item-{index}"), &column))
            .unwrap()
            .into_owned();
        assert_eq!(rect.offset_max[1], -top, "item {index}");
        assert_eq!(rect.size(), [50.0, height], "item {index}");
        top += height + 10.0;
    }
    // The scrolling column knows its new length: 20 + 30 + 40 and two gaps.
    let scroll: &UiScroll = frame.plan.layers[0].rows[0].scroll.as_ref().unwrap();
    assert_eq!(scroll.content, 110.0);

    // A row: each left is the last right plus the spacing.
    let mut objects = vec![group(UiLayoutDirection::Horizontal, false)];
    objects.extend(children(true));
    let row = scene(objects);
    let (frame, _) = placed(&build(&row));
    let mut left = 4.0;
    for (index, word) in words.iter().enumerate() {
        let rect = frame
            .row_rect(row_of(&frame, &format!("item-{index}"), &row))
            .unwrap()
            .into_owned();
        let width = word.chars().count() as f32 * (20.0 + 10.0 * index as f32) * 0.5;
        assert_eq!(rect.offset_min[0], left, "item {index}");
        assert_eq!(rect.size()[0], width, "item {index}");
        left += width + 10.0;
    }
}

#[test]
fn a_button_fits_its_label_on_its_own_object_or_as_its_parent() {
    let mut text = fitted("Play", true, true);
    text.fit_padding = [16.0, 8.0];
    // The Text on the button's own object.
    let own = scene(vec![node(
        "play",
        Some("canvas"),
        vec![
            part(
                "play-rect",
                Component::UiRect(rect([0.0, 0.0], [10.0, 10.0])),
            ),
            part("play-image", Component::UiImage(UiImage::default())),
            part("play-button", Component::UiButton(UiButton::default())),
            part("play-text", Component::UiText(text.clone())),
        ],
    )]);
    let (frame, _) = placed(&build(&own));
    assert_eq!(size_of(&frame, "play", &own), [72.0, 36.0]);

    // A background Image whose label child asks the parent to fit it.
    let parented = scene(vec![
        node(
            "button",
            Some("canvas"),
            vec![
                part(
                    "button-rect",
                    Component::UiRect(rect([300.0, 100.0], [10.0, 10.0])),
                ),
                part("button-image", Component::UiImage(UiImage::default())),
            ],
        ),
        label(
            "caption",
            "button",
            rect([0.0, 0.0], [10.0, 10.0]),
            UiText {
                fit_parent: true,
                ..text.clone()
            },
        ),
    ]);
    let (frame, calls) = placed(&build(&parented));
    assert_eq!(calls, 1, "the label is measured once for both");
    assert_eq!(size_of(&frame, "button", &parented), [72.0, 36.0]);
    assert_eq!(size_of(&frame, "caption", &parented), [72.0, 36.0]);
    let button = frame
        .row_rect(row_of(&frame, "button", &parented))
        .unwrap()
        .into_owned();
    assert_eq!(button.position(), [300.0, 100.0]);

    // Without Fit Parent the background keeps its own size.
    let mut alone = parented.clone();
    text_mut(&mut alone, "caption").0.fit_parent = false;
    let (frame, _) = placed(&build(&alone));
    assert_eq!(size_of(&frame, "button", &alone), [10.0, 10.0]);
}

#[test]
fn a_fitted_axis_wins_over_a_script_size_and_keeps_its_position() {
    let scene = scene(vec![label(
        "label",
        "canvas",
        rect([0.0, 0.0], [300.0, 60.0]),
        fitted("Go", true, false),
    )]);
    let mut built = build(&scene);
    built.frame.overrides = Arc::new(BTreeMap::from([(
        "label-rect".to_owned(),
        UiOverride {
            anchored: Some([30.0, 40.0]),
            size: Some([500.0, 80.0]),
            ..Default::default()
        },
    )]));
    let (frame, _) = placed(&built);
    let rect = frame
        .row_rect(row_of(&frame, "label", &scene))
        .unwrap()
        .into_owned();
    // The script's position and height hold; the width is the text's.
    assert_eq!(rect.position(), [30.0, 40.0]);
    assert_eq!(rect.size(), [20.0, 80.0]);
    // What the script reads back is its own size, untouched.
    assert_eq!(
        built.frame.overrides["label-rect"].size,
        Some([500.0, 80.0])
    );
}

#[test]
fn the_same_inputs_place_the_same_rows() {
    let scene = scene(vec![label(
        "label",
        "canvas",
        rect([0.0, 0.0], [300.0, 60.0]),
        fitted("Go", true, true),
    )]);
    let built = build(&scene);
    let fit = built.fit.as_ref().unwrap();
    let mut calls = 0;
    let first = built.frame.fit(fit, SCREEN, &mut measure(&mut calls));
    let again = built.frame.fit(fit, SCREEN, &mut measure(&mut calls));
    assert_eq!(first, again);
    assert!(!first.is_empty());
}

/// The prompt sample as committed: it saves to its own bytes, and builds a
/// fit plan for its prompt and its button's label.
#[test]
fn the_prompt_sample_saves_its_own_bytes_and_fits_its_prompt_and_button() {
    use crate::component_scene::ComponentScene;
    let source = include_bytes!("../../../examples/content/ui-layout/prompt.scene.json");
    let scene = ComponentScene::read_json(source.as_slice()).unwrap();
    let mut saved = Vec::new();
    scene.write_json(&mut saved).unwrap();
    if std::env::var_os("ROT_BLESS").is_some() {
        std::fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../examples/content/ui-layout/prompt.scene.json"
            ),
            &saved,
        )
        .unwrap();
        return;
    }
    assert_eq!(saved.trim_ascii_end(), source.trim_ascii_end());
    let hierarchy = scene.validate().unwrap();
    let plan = UiDrawPlan::new(&scene, &hierarchy).unwrap();
    assert!(UiFitPlan::new(&scene, &plan).is_some());
    let texts: Vec<_> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            crate::component_scene::Component::UiText(text) => Some(text),
            _ => None,
        })
        .collect();
    assert!(texts.iter().all(|text| text.fit_width));
    assert!(texts
        .iter()
        .any(|text| text.rich_text && text.text.contains("<color=")));
    assert!(texts
        .iter()
        .any(|text| text.fit_parent && !text.key.is_empty()));
}

#[test]
fn a_fitted_text_takes_the_size_of_its_prompt() {
    use crate::input::{ActionPrompts, GamepadLabels, InputDevice, SessionBindings};
    let scene = scene(vec![label(
        "label",
        "canvas",
        rect([0.0; 2], [100.0, 40.0]),
        fitted("Press {action:jump}", true, false),
    )]);
    let mut built = build(&scene);
    let actions = serde_json::json!({"jump": {"kind": {"type": "button", "keys": ["space"],
        "gamepad_buttons": ["left_shoulder"]}}});
    let bindings = SessionBindings::new(serde_json::from_value(actions).unwrap());
    let mut width = |device| {
        built.frame.prompts = Arc::new(ActionPrompts::new(
            &bindings,
            device,
            GamepadLabels::Neutral,
            &|_| None,
        ));
        size_of(&placed(&built).0, "label", &scene)[0]
    };
    // Ten units a character.
    let [keyboard, pad] = [InputDevice::Keyboard, InputDevice::Gamepad].map(&mut width);
    assert_eq!(keyboard, "Press Space".len() as f32 * 10.0);
    assert_eq!(pad, "Press Left Shoulder".len() as f32 * 10.0);
}

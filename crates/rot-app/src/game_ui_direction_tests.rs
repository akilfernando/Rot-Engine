//! What the game draws in a right-to-left language: where the letters of a
//! Text are, and a Canvas mirrored for one.
use crate::bidi_text::tests::context;
use crate::game_ui::GameUiPainter;
use crate::{GameUiNavigation, TextureMap};
use eframe::egui;
use egui::{pos2, vec2, Rect};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::game_ui::{
    UiAlignX, UiCanvas, UiDropdown, UiDropdownOption, UiLayout, UiLayoutDirection, UiRect,
    UiSession, UiText,
};
use rot_scene::{ComponentDrawPlan, SceneDrawFrame};
use std::sync::Arc;

const SCREEN: Rect = Rect {
    min: pos2(0.0, 0.0),
    max: pos2(800.0, 400.0),
};

fn object(id: &str, parent: Option<&str>, parts: Vec<Component>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform: Default::default(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: parts
            .into_iter()
            .enumerate()
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

/// A Canvas of 800 by 400 units with these objects on it.
fn frame(mirror: bool, objects: Vec<ObjectNode>) -> SceneDrawFrame {
    let session = rot_scene::Session::new(rot_scene::Scene::empty("text")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    let canvas = UiCanvas {
        reference_height: 400.0,
        mirror_right_to_left: mirror,
        ..Default::default()
    };
    scene.objects = vec![object("canvas", None, vec![Component::UiCanvas(canvas)])];
    scene.objects.extend(objects);
    ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap()
}

/// A 300 by 100 unit Text in the middle of the Canvas.
fn label(text: UiText) -> Vec<ObjectNode> {
    vec![object(
        "label",
        Some("canvas"),
        vec![
            Component::UiRect(UiRect::default().placed([0.0, 0.0], [300.0, 100.0])),
            Component::UiText(text),
        ],
    )]
}

fn show(frame: &mut SceneDrawFrame, language: &str, right_to_left: bool) {
    frame.set_ui_strings((&Arc::default(), &Arc::from(language), right_to_left));
}

/// One frame's shapes, twice drawn so an open list shows.
fn painted(
    ctx: &egui::Context,
    frame: &SceneDrawFrame,
    session: &UiSession,
) -> Vec<egui::epaint::ClippedShape> {
    let mut painter = GameUiPainter::default();
    let mut navigation = GameUiNavigation::default();
    let mut shapes = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(SCREEN),
                ..Default::default()
            },
            |ui| {
                let ui_frame = frame.ui().unwrap();
                navigation.interact(ui, SCREEN, Some(ui_frame), session, None, true, true, false);
                let layer = ui.ctx().layer_painter(egui::LayerId::background());
                painter.paint_with_navigation(
                    &layer,
                    SCREEN,
                    ui_frame,
                    &TextureMap::new(),
                    Some(&navigation),
                );
            },
        );
        output.textures_delta.clear();
        shapes = output.shapes;
    }
    shapes
}

/// Each text drawn, and the box its letters take on the screen.
fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
    shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) => Some((
                text.galley.text().to_owned(),
                text.galley.rect.translate(text.pos.to_vec2()),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_text_with_no_right_to_left_letters_is_the_galley_it_was() {
    let ctx = context();
    let mut frame = frame(
        false,
        label(UiText {
            text: "Play 25%".into(),
            ..UiText::default()
        }),
    );
    let galley = |frame: &SceneDrawFrame| {
        painted(&ctx, frame, &UiSession::default())
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((text.pos, Arc::clone(&text.galley))),
                _ => None,
            })
            .unwrap()
    };
    let (before, first) = galley(&frame);
    let plan = Arc::clone(&frame.ui().unwrap().plan);
    // An Arabic game with a Latin label: the same plan, letters and place.
    show(&mut frame, "ar", true);
    let (after, second) = galley(&frame);
    assert_eq!(before, after);
    assert!(Arc::ptr_eq(&first, &second));
    assert!(Arc::ptr_eq(&plan, &frame.ui().unwrap().plan));
}

#[test]
fn a_text_starts_on_the_side_its_language_starts_on_when_it_says_so() {
    let ctx = context();
    for (align_x, english, arabic) in [
        (UiAlignX::Start, 250.0, 550.0),
        (UiAlignX::Left, 250.0, 250.0),
        (UiAlignX::Right, 550.0, 550.0),
    ] {
        let text = UiText {
            text: "سلام Ali سلام مرحبا\nمرحبا".into(),
            align_x,
            ..UiText::default()
        };
        let mut frame = frame(false, label(text));
        for (language, right_to_left, side) in [("en", false, english), ("ar", true, arabic)] {
            show(&mut frame, language, right_to_left);
            let (_, area) = texts(&painted(&ctx, &frame, &UiSession::default())).remove(0);
            let edge = if side == 250.0 {
                area.left()
            } else {
                area.right()
            };
            assert!(
                (edge - side).abs() <= 1.0,
                "{align_x:?} {language}: {area:?}"
            );
        }
    }
}

#[test]
fn a_dropdown_reads_from_the_side_of_its_language() {
    let ctx = context();
    let option = |text: &str| UiDropdownOption {
        text: text.into(),
        key: String::new(),
    };
    let dropdown = UiDropdown {
        options: vec![option("سلام"), option("Ali")],
        ..UiDropdown::default()
    };
    let rect = UiRect::default().placed([0.0, 0.0], [300.0, 40.0]);
    let parts = vec![Component::UiRect(rect), Component::UiDropdown(dropdown)];
    let mut frame = frame(false, vec![object("size", Some("canvas"), parts)]);
    let open = UiSession {
        dropdown: Some((1, "size".into(), true)),
        ..UiSession::default()
    };
    show(&mut frame, "en", false);
    let english = texts(&painted(&ctx, &frame, &open));
    show(&mut frame, "ar", true);
    let arabic = texts(&painted(&ctx, &frame, &open));
    assert_eq!(english.len(), 3, "the choice and two rows");
    for ((text, was), (same, is)) in english.iter().zip(&arabic) {
        assert_eq!(text, same);
        // Reflected in the box, whose middle is x 400.
        assert!(
            (was.left() - (800.0 - is.right())).abs() <= 1.0,
            "{text}: {was:?} {is:?}"
        );
    }
    // The arrow and the check mark change sides with them.
    let marks = |shapes: &[egui::epaint::ClippedShape]| {
        let mut x: Vec<_> = shapes
            .iter()
            .filter(|clipped| {
                matches!(
                    clipped.shape,
                    egui::Shape::Path(_) | egui::Shape::LineSegment { .. }
                )
            })
            .map(|clipped| clipped.shape.visual_bounding_rect().center().x)
            .collect();
        x.sort_by(f32::total_cmp);
        x
    };
    let left_to_right = marks(&painted(&ctx, &frame, &open));
    show(&mut frame, "en", false);
    let mut was = marks(&painted(&ctx, &frame, &open));
    assert_eq!(was.len(), 3);
    assert!(was[0] < 400.0 && was[2] > 400.0);
    assert!(left_to_right[0] < 400.0 && left_to_right[2] > 400.0);
    was.reverse();
    assert!(
        (was[0] - (800.0 - left_to_right[0])).abs() < 1.0,
        "the arrow"
    );
}

/// A row that scrolls: six boxes of 100 units in a 320 unit group.
fn scrolling_row() -> Vec<ObjectNode> {
    let layout = UiLayout {
        direction: UiLayoutDirection::Horizontal,
        padding: [10.0; 4],
        scroll: true,
        ..UiLayout::default()
    };
    let rect = UiRect::anchored([0.0, 0.5], [0.0, 0.5], [20.0, -40.0], [340.0, 40.0]);
    let mut objects = vec![object(
        "row",
        Some("canvas"),
        vec![Component::UiRect(rect), Component::UiLayout(layout)],
    )];
    for index in 0..6 {
        let rect = UiRect::default().placed([0.0, 0.0], [100.0, 60.0]);
        let text = UiText {
            text: format!("{index}"),
            ..UiText::default()
        };
        objects.push(object(
            &format!("item-{index}"),
            Some("row"),
            vec![Component::UiRect(rect), Component::UiText(text)],
        ));
    }
    objects
}

#[test]
fn a_mirrored_row_scrolls_from_the_right_by_wheel_and_drag() {
    let ctx = context();
    let mut frame = frame(true, scrolling_row());
    let run =
        |navigation: &mut GameUiNavigation, frame: &SceneDrawFrame, events: Vec<egui::Event>| {
            let mut painter = GameUiPainter::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(SCREEN),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let shown = frame.ui().unwrap();
                    navigation.interact(
                        ui,
                        SCREEN,
                        Some(shown),
                        &UiSession::default(),
                        None,
                        true,
                        true,
                        false,
                    );
                    let layer = ui.ctx().layer_painter(egui::LayerId::background());
                    painter.paint_with_navigation(
                        &layer,
                        SCREEN,
                        shown,
                        &TextureMap::new(),
                        Some(navigation),
                    );
                },
            );
            output.textures_delta.clear();
            let bar = output
                .shapes
                .iter()
                .rev()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Rect(shape) if shape.rect.height() == 4.0 => Some(shape.rect),
                    _ => None,
                });
            let first = texts(&output.shapes)
                .into_iter()
                .map(|(text, area)| (text, area.center().x))
                .collect::<Vec<_>>();
            (first, bar.expect("a scroll bar"))
        };
    let place = |texts: &[(String, f32)], item: &str| {
        texts.iter().find(|(text, _)| text == item).map(|(_, x)| *x)
    };
    show(&mut frame, "ar", true);
    let mut navigation = GameUiNavigation::default();
    let (at_first, bar) = run(&mut navigation, &frame, Vec::new());
    // The group is 20 units from the right edge; item 0 is at its right.
    assert!(
        (place(&at_first, "0").unwrap() - 720.0).abs() <= 1.0,
        "{at_first:?}"
    );
    assert!(
        (bar.right() - 770.0).abs() < 1.0,
        "the bar starts at the right: {bar:?}"
    );
    // The wheel down goes on through the row: item 0 moves to the right.
    let over = egui::Event::PointerMoved(pos2(600.0, 200.0));
    let wheel = |delta| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta,
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    run(&mut navigation, &frame, vec![over, wheel(vec2(0.0, -40.0))]);
    let (scrolled, moved) = run(&mut navigation, &frame, Vec::new());
    assert!(
        (place(&scrolled, "1").unwrap() - 660.0).abs() <= 1.0,
        "{scrolled:?}"
    );
    assert!(moved.right() < bar.right(), "and the bar to the left");
    // A sideways wheel moves the content the way it turns.
    run(&mut navigation, &frame, vec![wheel(vec2(-40.0, 0.0))]);
    let (back, _) = run(&mut navigation, &frame, Vec::new());
    assert!(
        (place(&back, "1").unwrap() - 620.0).abs() <= 1.0,
        "{back:?}"
    );
    // The content follows a drag.
    let button = |x: f32, pressed| egui::Event::PointerButton {
        pos: pos2(x, 200.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    run(&mut navigation, &frame, vec![button(600.0, true)]);
    for x in [610.0, 680.0, 710.0] {
        run(
            &mut navigation,
            &frame,
            vec![egui::Event::PointerMoved(pos2(x, 200.0))],
        );
    }
    let (dragged, _) = run(&mut navigation, &frame, vec![button(710.0, false)]);
    assert!(place(&dragged, "1").unwrap() > 700.0, "{dragged:?}");
    // In English the same row is at the left, from its left end.
    show(&mut frame, "en", false);
    let (english, _) = run(&mut GameUiNavigation::default(), &frame, Vec::new());
    assert!(
        (place(&english, "0").unwrap() - 80.0).abs() <= 1.0,
        "{english:?}"
    );
}

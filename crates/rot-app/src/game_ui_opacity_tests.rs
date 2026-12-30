//! Opacity down the tree and a script's position and size, painted and
//! taking input.
use super::*;
use crate::{GameUiInput, GameUiNavigation};
use rot_scene::game_ui::{
    ButtonEntry, UiButton, UiDrawPlan, UiImage, UiInput, UiLayer, UiOverride, UiRow, UiSession,
};

/// A 200 by 200 view at scale 1: a panel row at y 20..180 holding a child
/// Image and, below it, a Button "play" at y 120..160. Opacity 1 authored.
fn frame(panel: f32, child: f32) -> UiFrame {
    let row = |rect_id: &str, parent, y: [f32; 2], opacity: f32, image: bool, button: bool| UiRow {
        owner_index: 0,
        rect_id: rect_id.into(),
        layout_controlled: false,
        parent,
        rect: Some(UiRect {
            offset_min: [-80.0, y[0]],
            offset_max: [80.0, y[1]],
            opacity,
            ..UiRect::default()
        }),
        elements: if image {
            vec![UiElement::Image {
                id: format!("{rect_id}-image"),
                value: UiImage::default(),
            }]
        } else {
            Vec::new()
        },
        button: button.then(|| ButtonEntry {
            id: "play-control".into(),
            owner: "play".into(),
            style: UiButton {
                normal: [1.0; 4],
                highlighted: [1.0; 4],
                ..UiButton::default()
            },
            slider: None,
            input: None,
            toggle: None,
            dropdown: None,
        }),
        scroll: None,
        clip: None,
        mirrored: false,
    };
    UiFrame {
        plan: Arc::new(UiDrawPlan {
            layers: vec![UiLayer {
                safe_area: false,
                canvas: "canvas".into(),
                order: 0,
                reference_height: 200.0,
                rows: vec![
                    row("panel-rect", None, [-80.0, 80.0], panel, true, false),
                    row("child-rect", Some(0), [-20.0, 20.0], child, true, false),
                    row("play-rect", Some(0), [-60.0, -20.0], 1.0, true, true),
                ],
                mirror: false,
            }],
            has_buttons: true,
        }),
        overrides: Arc::default(),
        strings: Arc::default(),
        language: Arc::default(),
        prompts: Arc::default(),
        direction: Default::default(),
    }
}

fn screen() -> Rect {
    Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0))
}

/// One painting and one input pass, with `events`.
fn run(
    ctx: &egui::Context,
    frame: &UiFrame,
    navigation: &mut GameUiNavigation,
    events: Vec<egui::Event>,
) -> (Vec<egui::epaint::ClippedShape>, GameUiInput) {
    let mut painter = GameUiPainter::default();
    let mut input = None;
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(screen()),
            events,
            ..Default::default()
        },
        |ui| {
            input = Some(navigation.interact(
                ui,
                screen(),
                Some(frame),
                &UiSession::default(),
                None,
                true,
                true,
                false,
            ));
            let layer = ui.ctx().layer_painter(egui::LayerId::background());
            painter.paint_with_navigation(
                &layer,
                screen(),
                frame,
                &TextureMap::new(),
                Some(navigation),
            );
        },
    );
    output.textures_delta.clear();
    (output.shapes, input.unwrap())
}

/// The filled rectangles painted, with their fill.
fn fills(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, Color32)> {
    shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            egui::Shape::Rect(shape) if shape.fill != Color32::TRANSPARENT => {
                Some((shape.rect, shape.fill))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn opacity_multiplies_down_the_tree_and_one_paints_as_before() {
    let ctx = egui::Context::default();
    let mut navigation = GameUiNavigation::default();
    let white = rgba(UiImage::default().color);
    let (whole, _) = run(&ctx, &frame(1.0, 1.0), &mut navigation, Vec::new());
    let whole = fills(&whole);
    assert_eq!(whole.len(), 3);
    assert!(whole.iter().all(|(_, fill)| *fill == white), "{whole:?}");
    // Half on the panel and half on the child: a quarter on the child.
    let (faded, _) = run(&ctx, &frame(0.5, 0.5), &mut navigation, Vec::new());
    let faded = fills(&faded);
    let alpha = |opacity: f32| rgba(fade(UiImage::default().color, opacity));
    assert_eq!(
        faded.iter().map(|(_, fill)| *fill).collect::<Vec<_>>(),
        [alpha(0.5), alpha(0.25), alpha(0.5)]
    );
    // At 0 the panel and everything in it draw nothing.
    let (hidden, _) = run(&ctx, &frame(0.0, 1.0), &mut navigation, Vec::new());
    assert!(fills(&hidden).is_empty());
}

#[test]
fn at_opacity_0_a_control_takes_no_pointer_input_and_no_focus() {
    let ctx = egui::Context::default();
    let click = |y: f32| {
        vec![
            egui::Event::PointerMoved(pos2(100.0, y)),
            egui::Event::PointerButton {
                pos: pos2(100.0, y),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: pos2(100.0, y),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    };
    let mut navigation = GameUiNavigation::default();
    let shown = frame(1.0, 1.0);
    let play = |frame: &UiFrame| frame.plan.layers[0].rows[2].button.clone().unwrap();
    run(&ctx, &shown, &mut navigation, Vec::new());
    assert!(
        navigation.focused(&play(&shown)),
        "the only control has focus"
    );
    let (_, input) = run(&ctx, &shown, &mut navigation, click(140.0));
    assert_eq!(input.events, [UiInput::Click("play".into())]);
    // Faded out by a script on its parent: no click, and focus leaves it.
    let mut hidden = frame(1.0, 1.0);
    Arc::make_mut(&mut hidden.overrides).insert(
        "panel-rect".into(),
        UiOverride {
            opacity: Some(0.0),
            ..Default::default()
        },
    );
    let mut navigation = GameUiNavigation::default();
    run(&ctx, &hidden, &mut navigation, Vec::new());
    assert!(!navigation.focused(&play(&hidden)), "focus skips it");
    let (_, input) = run(&ctx, &hidden, &mut navigation, click(140.0));
    assert!(input.events.is_empty(), "{:?}", input.events);
    // Barely visible still takes input.
    Arc::make_mut(&mut hidden.overrides)
        .get_mut("panel-rect")
        .unwrap()
        .opacity = Some(0.01);
    run(&ctx, &hidden, &mut navigation, Vec::new());
    let (_, input) = run(&ctx, &hidden, &mut navigation, click(140.0));
    assert_eq!(input.events, [UiInput::Click("play".into())]);
}

#[test]
fn a_scripts_position_and_size_move_the_panel_its_children_and_its_input() {
    let ctx = egui::Context::default();
    let mut moved = frame(1.0, 1.0);
    // Centre 30 right of the anchors and 40 up; 100 by 60.
    Arc::make_mut(&mut moved.overrides).insert(
        "panel-rect".into(),
        UiOverride {
            anchored: Some([30.0, 40.0]),
            size: Some([100.0, 60.0]),
            ..Default::default()
        },
    );
    let mut navigation = GameUiNavigation::default();
    let (shapes, _) = run(&ctx, &moved, &mut navigation, Vec::new());
    let rects: Vec<_> = fills(&shapes).into_iter().map(|(rect, _)| rect).collect();
    // The panel spans x 80..180 and y 30..90; its children keep their
    // offsets from its centre (130, 60).
    assert_eq!(
        rects,
        [
            Rect::from_min_max(pos2(80.0, 30.0), pos2(180.0, 90.0)),
            Rect::from_min_max(pos2(50.0, 40.0), pos2(210.0, 80.0)),
            Rect::from_min_max(pos2(50.0, 80.0), pos2(210.0, 120.0)),
        ]
    );
    // The Button follows for input too.
    let press = |y: f32, pressed| egui::Event::PointerButton {
        pos: pos2(100.0, y),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let (_, input) = run(
        &ctx,
        &moved,
        &mut navigation,
        vec![press(100.0, true), press(100.0, false)],
    );
    assert_eq!(input.events, [UiInput::Click("play".into())]);
    // A Layout Group's child ignores a script's position and size.
    let mut plan = (*moved.plan).clone();
    plan.layers[0].rows[0].layout_controlled = true;
    moved.plan = Arc::new(plan);
    let row = &moved.plan.layers[0].rows[0];
    assert_eq!(moved.row_rect(row).as_deref(), row.rect.as_ref());
}

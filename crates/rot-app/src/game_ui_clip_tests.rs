//! Clip Children: a panel cuts what its children draw and where they take
//! the pointer and focus to its rectangle, through the same path a
//! scrolling list's viewport takes.
use super::*;
use crate::game_ui::{CanvasGeometry, GameUiPainter};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode};
use rot_scene::game_ui::{UiButton, UiCanvas, UiImage, UiLayout, UiRect, UiText};
use rot_scene::{ComponentDrawPlan, Scene, Session};
use std::sync::Arc;

const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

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

/// A rect centred on its parent, from `min` to `max` reference units off
/// the centre, Y up.
fn centred(min: [f32; 2], max: [f32; 2], clip_children: bool) -> Component {
    Component::UiRect(UiRect {
        clip_children,
        ..UiRect::anchored([0.5; 2], [0.5; 2], min, max)
    })
}

fn image(color: [f32; 4]) -> Component {
    Component::UiImage(UiImage {
        color,
        ..Default::default()
    })
}

fn button() -> Component {
    Component::UiButton(UiButton::default())
}

fn canvas() -> ObjectNode {
    object(
        "canvas",
        None,
        vec![Component::UiCanvas(UiCanvas {
            sort_order: 0,
            reference_height: 200.0,
            ..Default::default()
        })],
    )
}

fn frame(objects: Vec<ObjectNode>) -> UiFrame {
    let scene = Session::new(Scene::empty("clip")).unwrap();
    let mut scene = ComponentScene::from_legacy(&scene).unwrap();
    scene.objects = objects;
    scene.validate().unwrap();
    let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    frame.ui().unwrap().clone()
}

/// A 100-unit panel in the middle of a 200 by 200 Canvas (x and y 50..150
/// on screen) that clips its children: a red Button half past its right
/// edge (x 120..200), a green Button wholly outside (x 160..190, y
/// 160..190), a Rich Text half past its left edge, and an inner panel
/// that clips too (x and y 60..100) holding a blue Image that overhangs it
/// on every side (x and y 50..110).
fn panel(clips: bool) -> Vec<ObjectNode> {
    vec![
        canvas(),
        object(
            "panel",
            Some("canvas"),
            vec![centred([-50.0, -50.0], [50.0, 50.0], clips), image(BLUE)],
        ),
        object(
            "half",
            Some("panel"),
            vec![
                centred([20.0, -20.0], [100.0, 20.0], false),
                image(RED),
                button(),
            ],
        ),
        object(
            "out",
            Some("panel"),
            vec![
                centred([60.0, -90.0], [90.0, -60.0], false),
                image(GREEN),
                button(),
            ],
        ),
        object(
            "styled",
            Some("panel"),
            vec![
                centred([-80.0, -45.0], [0.0, -25.0], false),
                Component::UiText(UiText {
                    text: "<b>Gold</b> 40".into(),
                    rich_text: true,
                    wrap: false,
                    font_size: 12.0,
                    ..Default::default()
                }),
            ],
        ),
        object(
            "inner",
            Some("panel"),
            vec![centred([-40.0, 0.0], [0.0, 40.0], true)],
        ),
        object(
            "deep",
            Some("inner"),
            vec![centred([-30.0, -30.0], [30.0, 30.0], false), image(BLUE)],
        ),
    ]
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// One pass of the Game UI over the 200 by 200 screen, and what gameplay
/// would read after it.
fn pass(
    ctx: &egui::Context,
    nav: &mut GameUiNavigation,
    frame: &UiFrame,
    events: Vec<egui::Event>,
    mut pad: Option<&mut GamepadFrame>,
) -> (GameUiInput, rot_scene::input::NativeInputFrame) {
    let mut input = None;
    let mut native = None;
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(SCREEN),
            events,
            ..Default::default()
        },
        |ui| {
            input = Some(nav.interact(
                ui,
                SCREEN,
                Some(frame),
                &UiSession::default(),
                pad.as_deref_mut(),
                true,
                true,
                false,
            ));
            native = Some(crate::NativeActionInput::default().frame(ui.ctx(), Some(SCREEN)));
        },
    );
    output.textures_delta.clear();
    (input.unwrap(), native.unwrap())
}

fn pos2(x: f32, y: f32) -> Pos2 {
    Pos2::new(x, y)
}

fn rect(min: [f32; 2], max: [f32; 2]) -> Rect {
    Rect::from_min_max(Pos2::from(min), Pos2::from(max))
}

const SCREEN: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(200.0, 200.0),
};

/// Paint the frame (after fitting it, as the hosts do) and return the
/// shapes, with the design geometry when asked for.
fn paint(
    frame: &UiFrame,
    fit: Option<&Arc<rot_scene::game_ui::fit::UiFitPlan>>,
    geometry: Option<&mut CanvasGeometry>,
) -> Vec<egui::epaint::ClippedShape> {
    let ctx = egui::Context::default();
    let mut painter = GameUiPainter::default();
    let textures = crate::TextureMap::new();
    let mut geometry = geometry;
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(SCREEN),
            ..Default::default()
        },
        |ui| {
            let layer = ui.ctx().layer_painter(egui::LayerId::background());
            let fitted = painter.fit(ui.ctx(), frame, fit, SCREEN);
            let shown = fitted.as_ref().unwrap_or(frame);
            match geometry.as_deref_mut() {
                Some(geometry) => {
                    painter.paint_design(&layer, SCREEN, shown, &textures, None, geometry)
                }
                None => painter.paint(&layer, SCREEN, shown, &textures),
            }
        },
    );
    output.textures_delta.clear();
    output.shapes
}

/// The clip of each solid rectangle of a colour, in paint order.
fn clips_of(shapes: &[egui::epaint::ClippedShape], color: [f32; 4]) -> Vec<(Rect, Rect)> {
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Rect(drawn) if drawn.fill == crate::game_ui::rgba(color) => {
                Some((drawn.rect, shape.clip_rect))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn a_clip_children_panel_cuts_what_its_children_and_nested_panels_draw() {
    let panel_rect = rect([50.0, 50.0], [150.0, 150.0]);
    let clipped = frame(panel(true));
    let shapes = paint(&clipped, None, None);
    // The panel's own image is not cut by itself; its half-outside child is
    // cut at the panel's right edge.
    let blue = clips_of(&shapes, BLUE);
    assert_eq!(blue[0], (panel_rect, SCREEN));
    assert_eq!(
        clips_of(&shapes, RED),
        [(rect([120.0, 80.0], [200.0, 120.0]), panel_rect)]
    );
    // A child wholly outside draws nothing.
    assert!(clips_of(&shapes, GREEN).is_empty());
    // Nested panels intersect: the inner one at 60..100, inside the outer.
    assert_eq!(
        blue[1],
        (
            rect([50.0, 50.0], [110.0, 110.0]),
            rect([60.0, 60.0], [100.0, 100.0])
        )
    );
    // Rich Text is cut too: its runs draw inside its own box and the panel.
    let text: Vec<_> = shapes
        .iter()
        .filter(|shape| matches!(shape.shape, egui::Shape::Text(_)))
        .map(|shape| shape.clip_rect)
        .collect();
    assert_eq!(text, [rect([50.0, 125.0], [100.0, 145.0])]);

    // Off, the outer panel's children draw whole; only the Game content
    // cuts them.
    let open = paint(&frame(panel(false)), None, None);
    assert_eq!(clips_of(&open, RED)[0].1, SCREEN);
    assert_eq!(clips_of(&open, GREEN)[0].1, SCREEN);
}

#[test]
fn a_fitted_text_that_grows_past_its_panel_is_cut_at_the_edge() {
    let mut objects = vec![
        canvas(),
        object(
            "panel",
            Some("canvas"),
            vec![centred([-50.0, -50.0], [50.0, 50.0], true)],
        ),
    ];
    objects.push(object(
        "label",
        Some("panel"),
        vec![
            Component::UiRect(UiRect::anchored(
                [0.0, 0.5],
                [0.0, 0.5],
                [10.0, -10.0],
                [20.0, 10.0],
            )),
            Component::UiText(UiText {
                text: "A label much longer than its panel".into(),
                fit_width: true,
                wrap: false,
                font_size: 14.0,
                ..Default::default()
            }),
        ],
    ));
    let scene = Session::new(Scene::empty("clip")).unwrap();
    let mut scene = ComponentScene::from_legacy(&scene).unwrap();
    scene.objects = objects;
    scene.validate().unwrap();
    let draw = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
    let mut geometry = CanvasGeometry::default();
    let shapes = paint(draw.ui().unwrap(), draw.ui_fit(), None);
    paint(draw.ui().unwrap(), draw.ui_fit(), Some(&mut geometry));
    let text = shapes
        .iter()
        .find(|shape| matches!(shape.shape, egui::Shape::Text(_)))
        .unwrap();
    // The fitted text grew wider than the panel about its centre and is
    // cut at both of the panel's edges.
    let egui::Shape::Text(galley) = &text.shape else {
        unreachable!()
    };
    assert!(galley.galley.size().x > 100.0, "{:?}", galley.galley.size());
    assert_eq!(
        (text.clip_rect.left(), text.clip_rect.right()),
        (50.0, 150.0)
    );
    let label = geometry.row(2).unwrap();
    assert!(label.rect.width() > 100.0, "{:?}", label.rect);
    assert_eq!(label.clip, rect([50.0, 50.0], [150.0, 150.0]));
}

/// A list scrolling down inside a 120-unit box padded by 10 (its viewport
/// x and y 50..150), whose first child is a 40-high panel that clips an
/// image twice the Canvas's width.
fn list() -> Vec<ObjectNode> {
    vec![
        canvas(),
        object(
            "list",
            Some("canvas"),
            vec![
                centred([-60.0, -60.0], [60.0, 60.0], false),
                Component::UiLayout(UiLayout {
                    scroll: true,
                    padding: [10.0; 4],
                    ..Default::default()
                }),
            ],
        ),
        object(
            "card",
            Some("list"),
            vec![centred([0.0, 0.0], [10.0, 40.0], true)],
        ),
        object(
            "wide",
            Some("card"),
            vec![centred([-200.0, -10.0], [200.0, 10.0], false), image(RED)],
        ),
        object(
            "filler",
            Some("list"),
            vec![centred([0.0, 0.0], [10.0, 300.0], false), image(GREEN)],
        ),
    ]
}

#[test]
fn a_panel_in_a_scrolling_list_is_cut_by_the_list_and_by_itself() {
    let shapes = paint(&frame(list()), None, None);
    // The card fills the padded width (x 50..150) and is 40 high at the
    // top of the viewport; the wide image is cut to the card.
    assert_eq!(
        clips_of(&shapes, RED),
        [(
            rect([-100.0, 60.0], [300.0, 80.0]),
            rect([50.0, 50.0], [150.0, 90.0])
        )]
    );
    // The list's other child is cut by the viewport only.
    assert_eq!(
        clips_of(&shapes, GREEN)[0].1,
        rect([50.0, 50.0], [150.0, 150.0])
    );
}

#[test]
fn a_cut_control_takes_clicks_only_where_it_shows_and_one_cut_away_takes_no_focus() {
    let ctx = egui::Context::default();
    let mut nav = GameUiNavigation::default();
    let clipped = frame(panel(true));
    let click = |at: Pos2| {
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        vec![egui::Event::PointerMoved(at), press(true), press(false)]
    };
    pass(&ctx, &mut nav, &clipped, Vec::new(), None);
    let (input, _) = pass(&ctx, &mut nav, &clipped, click(pos2(130.0, 100.0)), None);
    assert_eq!(
        input.events,
        [UiInput::Click("half".into())],
        "the shown half"
    );
    let (input, _) = pass(&ctx, &mut nav, &clipped, click(pos2(170.0, 100.0)), None);
    assert!(input.events.is_empty(), "the cut half: {:?}", input.events);
    let (input, _) = pass(&ctx, &mut nav, &clipped, click(pos2(175.0, 175.0)), None);
    assert!(input.events.is_empty(), "wholly cut: {:?}", input.events);
    // Keys and the pad never reach the control the panel cuts away.
    let mut focused = Vec::new();
    for _ in 0..4 {
        pass(&ctx, &mut nav, &clipped, vec![key(egui::Key::Tab)], None);
        focused.push(nav.focus.clone());
        let mut pad = GamepadFrame {
            events: vec![GamepadEvent::Button(GamepadButton::DpadDown, true)],
            ..Default::default()
        };
        pass(&ctx, &mut nav, &clipped, Vec::new(), Some(&mut pad));
        focused.push(nav.focus.clone());
    }
    assert!(
        focused.iter().all(|owner| owner.as_deref() == Some("half")),
        "{focused:?}"
    );
    // A Clip Children panel is no list: it takes no wheel and has no bar.
    assert!(nav.views.is_empty());
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: egui::vec2(0.0, -2.0),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: egui::Modifiers::NONE,
    };
    let (_, native) = pass(
        &ctx,
        &mut nav,
        &clipped,
        vec![egui::Event::PointerMoved(pos2(100.0, 100.0)), wheel],
        None,
    );
    assert_ne!(native.scroll, 0.0, "the wheel reached gameplay");

    // Without Clip Children the same press reaches the whole button.
    let open = frame(panel(false));
    let mut nav = GameUiNavigation::default();
    pass(&ctx, &mut nav, &open, Vec::new(), None);
    let (input, _) = pass(&ctx, &mut nav, &open, click(pos2(170.0, 100.0)), None);
    assert_eq!(input.events, [UiInput::Click("half".into())]);
}

#[test]
fn edit_canvas_picks_a_cut_child_only_where_it_shows() {
    let mut geometry = CanvasGeometry::default();
    paint(&frame(panel(true)), None, Some(&mut geometry));
    let pick = |at| geometry.pick(at).map(|row| row.owner_index);
    // Objects: canvas 0, panel 1, half 2, out 3.
    assert_eq!(pick(pos2(130.0, 100.0)), Some(2));
    assert_eq!(pick(pos2(170.0, 100.0)), None);
    assert_eq!(pick(pos2(175.0, 175.0)), None);
    assert_eq!(
        geometry.row(2).unwrap().clip,
        rect([50.0, 50.0], [150.0, 150.0])
    );
}

#[test]
fn a_scripts_clip_children_cuts_as_the_authored_one_does() {
    let mut open = frame(panel(false));
    let panel_rect = open.plan.layers[0].rows[0].rect_id.clone();
    Arc::make_mut(&mut open.overrides).insert(
        panel_rect,
        rot_scene::game_ui::UiOverride {
            clip_children: Some(true),
            ..Default::default()
        },
    );
    let scripted = paint(&open, None, None);
    let authored = paint(&frame(panel(true)), None, None);
    assert_eq!(scripted, authored);
    let ctx = egui::Context::default();
    let mut nav = GameUiNavigation::default();
    pass(&ctx, &mut nav, &open, Vec::new(), None);
    assert!(nav.hits.iter().all(|hit| hit.owner != "out"));
}

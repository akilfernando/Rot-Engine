//! Follow through the draw frame: the bar's anchor point lands where
//! `world_to_screen` puts its object in the same frame, it hides behind the
//! camera and with a missing or disabled object, and it measures in the
//! rectangle the host gives the Canvas: a split view's primary viewport or
//! a Pixel Size picture.
use super::*;
use crate::game_ui::resolve_rect;
use crate::GameUiNavigation;
use rot_scene::camera_output::CameraOutput;
use rot_scene::camera_screen::{world_to_screen, ScreenView};
use rot_scene::component_scene::{
    CameraView, Component, ComponentInstance, ComponentScene, ObjectNode,
};
use rot_scene::game_ui::follow::UiFollow;
use rot_scene::game_ui::{UiButton, UiCanvas, UiInput, UiOverride, UiRect, UiSession};
use rot_scene::{ComponentDrawPlan, Scene, Session, Transform};

const SCREEN: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1280.0, 720.0),
};
const LIFT: f32 = 1.5;

fn object(id: &str, parent: Option<&str>, at: [f32; 3], parts: Vec<Component>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform: Transform {
            translation: at,
            ..Transform::default()
        },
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

fn camera(output: Option<CameraOutput>, priority: i32) -> Component {
    Component::Camera {
        view: CameraView::transform_perspective(50.0),
        priority,
        output,
        post_processing: Default::default(),
        hidden_layers: 0,
    }
}

/// A camera at `eye` looking down -Z, a cart at `cart`, and a Canvas
/// (reference height 360, so 2 pixels a unit on 720) whose 80 by 20 bar
/// with a Button follows the cart 1.5 above it.
fn scene(eye: [f32; 3], cart: [f32; 3], follow: Option<UiFollow>) -> ComponentScene {
    let session = Session::new(Scene::empty("follow")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    scene.objects = vec![
        object("view", None, eye, vec![camera(None, 0)]),
        object("cart", None, cart, Vec::new()),
        object(
            "hud",
            None,
            [0.0; 3],
            vec![Component::UiCanvas(UiCanvas {
                sort_order: 0,
                reference_height: 360.0,
                ..Default::default()
            })],
        ),
        object(
            "bar",
            Some("hud"),
            [0.0; 3],
            vec![
                Component::UiRect(UiRect {
                    follow,
                    ..UiRect::anchored([0.5; 2], [0.5; 2], [-40.0, -10.0], [40.0, 10.0])
                }),
                Component::UiButton(UiButton::default()),
            ],
        ),
    ];
    scene
}

fn above_cart() -> UiFollow {
    UiFollow {
        offset: [0.0, LIFT, 0.0],
        ..UiFollow::new("cart")
    }
}

fn draw(scene: &ComponentScene) -> rot_scene::SceneDrawFrame {
    scene.validate().unwrap();
    ComponentDrawPlan::build_initial_frame(scene, 0, &Default::default()).unwrap()
}

/// The frame's Canvas as the host draws it on `screen`, and the bar's
/// rectangle and opacity there.
fn placed(frame: &rot_scene::SceneDrawFrame, screen: Rect) -> (UiFrame, Rect, f32) {
    let shown = follow_on(
        frame.ui().unwrap(),
        frame.ui_follow().unwrap(),
        frame.transform_camera().as_ref(),
        screen,
        frame.has_screen_camera_outputs(),
    );
    let layer = &shown.plan.layers[0];
    let row = &layer.rows[0];
    let rect = resolve_rect(
        screen,
        &shown.row_rect(row).unwrap(),
        screen.height() / layer.reference_height,
    );
    let opacity = shown.row_opacity(row);
    (shown, rect, opacity)
}

fn view_of(screen: Rect) -> ScreenView {
    ScreenView {
        min: [f64::from(screen.min.x), f64::from(screen.min.y)],
        size: [f64::from(screen.width()), f64::from(screen.height())],
        aspect: f64::from(screen.width() / screen.height()),
    }
}

fn expected(frame: &rot_scene::SceneDrawFrame, view: &ScreenView, cart: [f32; 3]) -> Pos2 {
    let point = [cart[0], cart[1] + LIFT, cart[2]].map(f64::from);
    let seen = world_to_screen(&frame.transform_camera().unwrap(), view, point).unwrap();
    let [x, y] = seen.pixel.unwrap();
    Pos2::new(x as f32, y as f32)
}

fn near(got: Pos2, want: Pos2) -> bool {
    (got - want).length() < 1e-2
}

#[test]
fn the_bar_sits_where_world_to_screen_puts_its_object_as_object_and_camera_move() {
    let mut seen = Vec::new();
    for (eye, cart) in [
        ([0.0, 2.0, 10.0], [0.0, 0.0, 0.0]),
        ([1.0, 2.5, 9.0], [2.0, 0.0, -1.0]),
        ([-3.0, 1.0, 12.0], [-1.5, 0.5, 2.0]),
    ] {
        let frame = draw(&scene(eye, cart, Some(above_cart())));
        let (_, rect, opacity) = placed(&frame, SCREEN);
        let want = expected(&frame, &view_of(SCREEN), cart);
        assert!(
            near(rect.center(), want),
            "{eye:?} {cart:?}: {rect:?} {want:?}"
        );
        // Its size is unchanged: 80 by 20 units at 2 pixels a unit.
        assert_eq!(rect.size(), egui::vec2(160.0, 40.0));
        assert_eq!(opacity, 1.0);
        seen.push(rect.center());
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2], "{seen:?}");
    // The authored frame still holds the authored rect: drawing moved it.
    let frame = draw(&scene(
        [0.0, 2.0, 10.0],
        [3.0, 0.0, 0.0],
        Some(above_cart()),
    ));
    let authored = frame.ui().unwrap();
    assert!(authored.overrides.is_empty());
    assert_eq!(
        authored
            .row_rect(&authored.plan.layers[0].rows[0])
            .unwrap()
            .position(),
        [0.0, 0.0]
    );
}

#[test]
fn a_followed_screen_keeps_the_frames_language_strings_and_prompts() {
    let mut frame = draw(&scene([0.0, 2.0, 10.0], [0.0; 3], Some(above_cart())));
    let strings = Arc::new([("hud.cart".to_owned(), "Wagen".to_owned())].into());
    let language: Arc<str> = "de".into();
    let prompts = Arc::new(rot_scene::input::ActionPrompts::default());
    frame.set_ui_strings((&strings, &language, false));
    frame.set_ui_prompts(&prompts);
    let (shown, _, _) = placed(&frame, SCREEN);
    assert!(!shown.overrides.is_empty(), "the bar was placed");
    assert!(Arc::ptr_eq(&shown.strings, &strings));
    assert!(Arc::ptr_eq(&shown.language, &language));
    assert!(Arc::ptr_eq(&shown.prompts, &prompts));
}

/// A Game UI pass over `frame` on the whole screen, clicking at `at`.
fn click(nav: &mut GameUiNavigation, frame: &UiFrame, at: Pos2) -> Vec<UiInput> {
    let ctx = egui::Context::default();
    let mut events = Vec::new();
    for at in [None, Some(at)] {
        let pointer = at.map_or_else(Vec::new, |pos| {
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), press(true), press(false)]
        });
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(SCREEN),
                events: pointer,
                ..Default::default()
            },
            |ui| {
                events = nav
                    .interact(
                        ui,
                        SCREEN,
                        Some(frame),
                        &UiSession::default(),
                        None,
                        true,
                        true,
                        false,
                    )
                    .events;
            },
        );
        output.textures_delta.clear();
    }
    events
}

#[test]
fn behind_the_camera_the_bar_hides_and_takes_no_click_unless_told_to_stay() {
    // The cart is behind a camera looking down -Z.
    let behind = [0.0, 0.0, 14.0];
    let frame = draw(&scene([0.0, 2.0, 10.0], behind, Some(above_cart())));
    let (shown, _, opacity) = placed(&frame, SCREEN);
    assert_eq!(opacity, 0.0);
    let mut nav = GameUiNavigation::default();
    assert!(click(&mut nav, &shown, SCREEN.center()).is_empty());

    // With Hide If Behind off it stays at its authored place, shown.
    let stays = UiFollow {
        hide_behind_camera: false,
        ..above_cart()
    };
    let frame = draw(&scene([0.0, 2.0, 10.0], behind, Some(stays)));
    let (shown, rect, opacity) = placed(&frame, SCREEN);
    assert_eq!((rect.center(), opacity), (SCREEN.center(), 1.0));
    let mut nav = GameUiNavigation::default();
    assert_eq!(
        click(&mut nav, &shown, SCREEN.center()),
        [UiInput::Click("bar".into())]
    );

    // In front, the click lands on the bar where it is drawn.
    let frame = draw(&scene(
        [0.0, 2.0, 10.0],
        [2.0, 0.0, 0.0],
        Some(above_cart()),
    ));
    let (shown, rect, _) = placed(&frame, SCREEN);
    let mut nav = GameUiNavigation::default();
    assert_eq!(
        click(&mut nav, &shown, rect.center()),
        [UiInput::Click("bar".into())]
    );
    assert!(click(&mut nav, &shown, SCREEN.center() + egui::vec2(0.0, 200.0)).is_empty());
}

#[test]
fn off_screen_the_bar_is_still_laid_out_there() {
    let cart = [-40.0, 0.0, 0.0];
    let frame = draw(&scene([0.0, 2.0, 10.0], cart, Some(above_cart())));
    let (_, rect, opacity) = placed(&frame, SCREEN);
    let want = expected(&frame, &view_of(SCREEN), cart);
    assert!(want.x < 0.0, "{want:?}");
    assert!(near(rect.center(), want), "{rect:?}");
    assert_eq!(opacity, 1.0);
    assert!(!rect.intersects(SCREEN));
}

#[test]
fn a_missing_or_disabled_object_hides_the_bar() {
    let gone = UiFollow::new("destroyed-cart");
    let frame = draw(&scene([0.0, 2.0, 10.0], [0.0; 3], Some(gone)));
    assert_eq!(placed(&frame, SCREEN).2, 0.0);
    let mut disabled = scene([0.0, 2.0, 10.0], [0.0; 3], Some(above_cart()));
    disabled.objects[1].enabled = false;
    assert_eq!(placed(&draw(&disabled), SCREEN).2, 0.0);
    // Nothing follows: no follow table, and the Canvas draws as before.
    let frame = draw(&scene([0.0, 2.0, 10.0], [0.0; 3], None));
    assert!(frame.ui_follow().is_none());
}

#[test]
fn a_scripts_follow_replaces_the_authored_one_and_clear_follow_stops_it() {
    let scene = scene([0.0, 2.0, 10.0], [2.0, 0.0, 0.0], Some(above_cart()));
    scene.validate().unwrap();
    let hierarchy = rot_scene::component_scene::ObjectHierarchy::build(&scene.objects).unwrap();
    let indices: std::collections::HashMap<String, usize> = scene
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.id.clone(), index))
        .collect();
    let plan =
        ComponentDrawPlan::new(&scene, &hierarchy, &indices, 0, &Default::default()).unwrap();
    let local: Vec<_> = scene.objects.iter().map(|o| o.transform.clone()).collect();
    let mut world = Vec::new();
    scene
        .resolve_world_matrices_into(&hierarchy, &local, &mut world)
        .unwrap();
    let mut rotations = Vec::new();
    scene.resolve_world_rotations_into(&hierarchy, &local, &mut rotations);
    let with = |follow: Option<UiFollow>| {
        let mut overrides = rot_scene::RuntimeVisualOverrides::default();
        std::sync::Arc::make_mut(&mut overrides.ui).insert(
            "bar-0".into(),
            UiOverride {
                follow: Some(follow),
                ..Default::default()
            },
        );
        plan.build_frame_with_overrides(&scene, &hierarchy, &world, &rotations, &overrides)
            .unwrap()
    };
    // Following the camera's own object puts the point at the eye: hidden.
    let frame = with(Some(UiFollow::new("view")));
    assert_eq!(placed(&frame, SCREEN).2, 0.0);
    // Cleared: the bar stays at its authored place.
    let frame = with(None);
    assert!(frame.ui_follow().is_none());
}

#[test]
fn split_screen_measures_in_the_primary_viewport_the_canvas_is_laid_on() {
    let mut split = scene([0.0, 2.0, 10.0], [1.0, 0.0, 0.0], Some(above_cart()));
    let left = [0.0, 0.0, 0.5, 1.0];
    split.objects[0].components[0].kind = camera(
        Some(CameraOutput::Viewport {
            rect: left,
            primary: true,
            order: 0,
        }),
        1,
    );
    split.objects.push(object(
        "second",
        None,
        [0.0, 2.0, -10.0],
        vec![camera(
            Some(CameraOutput::Viewport {
                rect: [0.5, 0.0, 0.5, 1.0],
                primary: false,
                order: 1,
            }),
            0,
        )],
    ));
    let frame = draw(&split);
    assert!(frame.has_screen_camera_outputs());
    // The player's view, as the Lua camera measures it, and the rectangle
    // the host lays the Canvas on.
    let view = ScreenView::gameplay([1280, 720], true, None, Some(left)).unwrap();
    let canvas = Rect::from_min_size(
        Pos2::new(view.min[0] as f32, view.min[1] as f32),
        egui::vec2(view.size[0] as f32, view.size[1] as f32),
    );
    let (_, rect, _) = placed(&frame, canvas);
    let want = expected(&frame, &view, [1.0, 0.0, 0.0]);
    assert!(near(rect.center(), want), "{rect:?} {want:?}");
    assert!(canvas.contains(rect.center()));
}

#[test]
fn with_a_pixel_size_the_bar_sits_over_the_object_in_the_drawn_picture() {
    const PIXELS: [u32; 2] = [320, 180];
    let cart = [2.0, 0.0, 0.0];
    let frame = draw(&scene([0.0, 2.0, 10.0], cart, Some(above_cart())));
    // 1000 by 700 points at 125%: the picture is three times 320 by 180
    // with bars round it.
    let window = Rect::from_min_size(Pos2::ZERO, egui::vec2(1000.0, 700.0));
    let picture = rot_render::pixel_size_layout(window, 1.25, PIXELS)
        .unwrap()
        .rect;
    assert!(picture.min.x > 0.0 && picture.min.y > 0.0);
    let (_, rect, _) = placed(&frame, picture);
    // Where the cart is drawn in the 320 by 180 picture, scaled up to the
    // rectangle the picture is shown in.
    let drawn = ScreenView::gameplay(PIXELS, false, None, None).unwrap();
    let seen = expected(&frame, &drawn, cart);
    let want = picture.min + seen.to_vec2() * (picture.width() / 320.0);
    assert!(near(rect.center(), want), "{rect:?} {want:?}");
}

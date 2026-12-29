//! The pointer through a camera onto a canvas, by whole passes of a host's
//! egui context: what the game hears, and what it does not.
use super::super::tests::{area, at, camera, canvas, draw, object};
use super::*;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::game_ui::{
    world::{UiFaceCamera, UiRayBlocker, UiWorldCanvas},
    UiButton, UiImage, UiInput, UiSlider,
};
use rot_scene::{SceneDrawFrame, Transform};
use std::sync::Mutex as StdMutex;

const SCREEN: Rect = Rect {
    min: Pos2::ZERO,
    max: Pos2::new(1000.0, 800.0),
};

fn button(id: &str, canvas: &str, min: [f32; 2], max: [f32; 2]) -> ObjectNode {
    object(
        id,
        Some(canvas),
        Default::default(),
        vec![
            area(min, max),
            Component::UiImage(UiImage::default()),
            Component::UiButton(UiButton::default()),
        ],
    )
}

/// A canvas with a button left of its middle and a slider right of it.
fn panel(id: &str, transform: Transform, world: UiWorldCanvas) -> Vec<ObjectNode> {
    vec![
        object(id, None, transform, vec![canvas(world)]),
        button(&format!("{id}-open"), id, [-180.0, -40.0], [-20.0, 40.0]),
        object(
            &format!("{id}-light"),
            Some(id),
            Default::default(),
            vec![
                area([20.0, -20.0], [180.0, 20.0]),
                Component::UiImage(UiImage::default()),
                Component::UiSlider(UiSlider::default()),
            ],
        ),
    ]
}

/// The game's window, with a canvas's pointer and none on screen.
#[derive(Default)]
struct Window {
    context: egui::Context,
    world: GameUiWorld,
    screen_ui: GameUiNavigation,
    /// What the canvases left for the game.
    left: Vec<Event>,
    owned: bool,
}

fn views(frame: &SceneDrawFrame) -> Vec<GameUiView> {
    rot_render::game_ui_views(frame, SCREEN, 1.0, frame.camera_pose())
}

impl Window {
    fn frame(&mut self, frame: &SceneDrawFrame, events: Vec<Event>) -> Vec<UiInput> {
        let mut sent = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(SCREEN),
            events,
            ..Default::default()
        };
        let context = self.context.clone();
        let mut output = context.run_ui(input, |ui| {
            let world = frame.ui_world().unwrap();
            let painter = self
                .world
                .painter(ui.ctx(), Some(world), &TextureMap::default());
            assert!(painter.is_some());
            let input = self.world.interact(
                ui.ctx(),
                world,
                &views(frame),
                Some(&self.screen_ui),
                &UiSession::default(),
                WorldPointer::Free,
            );
            sent.extend(input.events);
            self.owned = input.pointer;
            self.left = ui.input(|input| input.events.clone());
        });
        output.textures_delta.clear();
        sent
    }

    fn press(&mut self, frame: &SceneDrawFrame, pos: Pos2) -> Vec<UiInput> {
        self.frame(frame, vec![Event::PointerMoved(pos), mouse(pos, true)])
    }

    fn click(&mut self, frame: &SceneDrawFrame, pos: Pos2) -> Vec<UiInput> {
        let mut sent = self.press(frame, pos);
        sent.extend(self.frame(frame, vec![mouse(pos, false)]));
        sent
    }
}

fn mouse(pos: Pos2, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    }
}

/// Where a place on a canvas, in units right and up from its middle, is seen
/// in one view.
fn seen_in(frame: &SceneDrawFrame, view: &GameUiView, canvas: usize, at: [f64; 2]) -> Pos2 {
    let world = frame.ui_world().unwrap();
    let surface = world.plan.canvases[canvas]
        .settings
        .surface(
            &world.objects[canvas].unwrap(),
            &UiWorldView::from_pose(&view.pose).unwrap(),
        )
        .unwrap();
    // 200 units a metre on a canvas of 2 by 1.
    let point = surface.center + surface.right * (at[0] / 200.0) + surface.up * (at[1] / 100.0);
    let seen =
        rot_scene::camera_screen::world_to_screen(&view.pose, &view.screen(), point.to_array());
    let [x, y] = seen.unwrap().pixel.unwrap();
    pos2(x as f32, y as f32)
}

fn seen(frame: &SceneDrawFrame, canvas: usize, at: [f64; 2]) -> Pos2 {
    seen_in(frame, &views(frame)[0], canvas, at)
}

fn turned(transform: Transform, degrees: [f32; 3]) -> Transform {
    Transform {
        rotation: degrees.map(f32::to_radians),
        ..transform
    }
}

fn clicked(id: &str) -> Vec<UiInput> {
    vec![UiInput::Click(id.into())]
}

fn with_camera(mut objects: Vec<ObjectNode>) -> SceneDrawFrame {
    objects.insert(0, camera([0.0, 0.0, 3.0]));
    draw(objects)
}

#[test]
fn a_press_lands_on_the_control_seen_there_however_the_canvas_is_turned() {
    let double = UiWorldCanvas {
        double_sided: true,
        ..Default::default()
    };
    for degrees in [
        [0.0, 0.0, 0.0],
        [0.0, 65.0, 0.0],
        [-40.0, 30.0, 20.0],
        [0.0, 160.0, 0.0],
    ] {
        let frame = with_camera(panel(
            "door",
            turned(at(0.2, 0.1, 0.0), degrees),
            double.clone(),
        ));
        // Just inside and just outside the button's corner.
        let mut window = Window::default();
        assert_eq!(
            window.click(&frame, seen(&frame, 0, [-177.0, 37.0])),
            clicked("door-open"),
            "{degrees:?}"
        );
        assert!(window.left.is_empty(), "{:?}", window.left);
        assert_eq!(window.click(&frame, seen(&frame, 0, [-183.0, 43.0])), []);
        assert_eq!(window.left.len(), 1, "the release is the game's");
    }
    // One side only: from behind it takes nothing.
    let frame = with_camera(panel(
        "door",
        turned(at(0.0, 0.0, 0.0), [0.0, 160.0, 0.0]),
        Default::default(),
    ));
    let mut window = Window::default();
    assert_eq!(window.click(&frame, seen(&frame, 0, [-100.0, 0.0])), []);
}

#[test]
fn a_slider_drags_at_a_slant_under_a_stretched_parent() {
    let mut objects = panel(
        "dial",
        turned(at(0.0, 0.0, 0.0), [0.0, 35.0, 0.0]),
        Default::default(),
    );
    objects[0].parent = Some("cart".into());
    let cart = Transform {
        scale: [1.5, 0.6, 1.0],
        rotation: [0.0, 10f32.to_radians(), 15f32.to_radians()],
        ..Default::default()
    };
    objects.insert(0, object("cart", None, cart, Vec::new()));
    let frame = with_camera(objects);
    let mut window = Window::default();
    let value = |sent: Vec<UiInput>| match &sent[..] {
        [UiInput::ValueChanged(id, value)] => {
            assert_eq!(id, "dial-light");
            *value
        }
        other => panic!("{other:?}"),
    };
    let start = value(window.press(&frame, seen(&frame, 0, [60.0, 0.0])));
    assert!((start - 0.25).abs() < 1e-3, "{start}");
    assert!(window.world.owns_pointer());
    let moved = Event::PointerMoved(seen(&frame, 0, [140.0, 90.0]));
    let middle = value(window.frame(&frame, vec![moved]));
    assert!((middle - 0.75).abs() < 1e-3, "{middle}");
    // Off the canvas it still follows, and its release is not the game's.
    let off = seen(&frame, 0, [230.0, 140.0]);
    let end = value(window.frame(&frame, vec![Event::PointerMoved(off)]));
    assert_eq!(end, 1.0);
    window.frame(&frame, vec![mouse(off, false)]);
    assert!(window.left.is_empty(), "{:?}", window.left);
    assert!(!window.world.owns_pointer());
}

#[test]
fn the_wheel_scrolls_a_list_on_a_canvas_and_only_there() {
    let mut objects = vec![
        object(
            "board",
            None,
            turned(at(0.0, 0.0, 0.0), [0.0, 40.0, 0.0]),
            vec![canvas(Default::default())],
        ),
        object(
            "list",
            Some("board"),
            Default::default(),
            vec![
                area([-100.0, -80.0], [100.0, 80.0]),
                Component::UiLayout(rot_scene::game_ui::UiLayout {
                    scroll: true,
                    ..Default::default()
                }),
            ],
        ),
    ];
    let row = |index| {
        button(
            &format!("row-{index}"),
            "list",
            [-90.0, -30.0],
            [90.0, 30.0],
        )
    };
    objects.extend((0..6).map(row));
    let frame = with_camera(objects);
    let wheel = |lines| Event::MouseWheel {
        unit: egui::MouseWheelUnit::Line,
        delta: vec2(0.0, lines),
        phase: egui::TouchPhase::Move,
        source: egui::MouseWheelSource::Unknown,
        modifiers: Default::default(),
    };
    let mut window = Window::default();
    let top = seen(&frame, 0, [0.0, 50.0]);
    assert_eq!(window.click(&frame, top), clicked("row-0"));
    // Three lines are 120 units, two rows of 60.
    let sent = window.frame(&frame, vec![wheel(-3.0)]);
    assert!(
        matches!(&sent[..], [UiInput::Scrolled(id, at)] if id == "list" && *at > 0.0),
        "{sent:?}"
    );
    assert!(window.left.is_empty(), "{:?}", window.left);
    assert_eq!(window.click(&frame, top), clicked("row-2"));
    let beside = seen(&frame, 0, [150.0, 50.0]);
    window.frame(&frame, vec![Event::PointerMoved(beside)]);
    assert_eq!(window.frame(&frame, vec![wheel(-3.0)]), []);
    assert_eq!(window.left.len(), 1, "the wheel is the game's");
}

#[test]
fn hover_paints_a_canvas_again_and_leaving_it_puts_it_back() {
    let frame = with_camera(panel("door", at(0.0, 0.0, 0.0), Default::default()));
    let world = frame.ui_world().unwrap();
    let mut window = Window::default();
    let revision = |window: &Window| window.world.lock().unwrap().revision(world, 0, [400, 200]);
    window.frame(&frame, Vec::new());
    let still = revision(&window);
    window.frame(&frame, Vec::new());
    assert_eq!(revision(&window), still);
    let on = Event::PointerMoved(seen(&frame, 0, [-100.0, 0.0]));
    window.frame(&frame, vec![on]);
    let hovered = revision(&window);
    assert_ne!(hovered, still);
    window.frame(&frame, Vec::new());
    assert_eq!(revision(&window), hovered, "still under the pointer");
    let off = Event::PointerMoved(pos2(2.0, 2.0));
    window.frame(&frame, vec![off]);
    assert_ne!(revision(&window), hovered);
    assert!(window.world.lock().unwrap().canvases["door"]
        .navigation
        .is_none());
}

#[test]
fn reach_counts_from_the_camera() {
    for (reach, expected) in [(2.9, vec![]), (3.2, clicked("door-open"))] {
        let world = UiWorldCanvas {
            reach,
            ..Default::default()
        };
        let frame = with_camera(panel("door", at(0.0, 0.0, 0.0), world));
        let mut window = Window::default();
        let sent = window.click(&frame, seen(&frame, 0, [-100.0, 0.0]));
        assert_eq!(sent, expected, "{reach}");
    }
}

/// A wall across the view at one height of z, on layer 3.
#[derive(Debug)]
struct Wall(f64, Arc<StdMutex<Vec<f64>>>);

impl UiRayBlocker for Wall {
    fn blocks(
        &self,
        origin: glam::DVec3,
        direction: glam::DVec3,
        distance: f64,
        layers: u32,
    ) -> bool {
        self.1.lock().unwrap().push(distance);
        let met = (self.0 - origin.z) / direction.z;
        layers & (1 << 3) != 0 && (0.0..distance).contains(&met)
    }
}

#[test]
fn a_collider_on_a_chosen_layer_in_front_blocks_the_ray() {
    let asked = Arc::new(StdMutex::new(Vec::new()));
    for (wall, layers, expected) in [
        (1.0, u32::MAX, vec![]),
        (1.0, !(1 << 3), clicked("door-open")),
        // The wall it hangs on, or one behind it, does not.
        (0.01, u32::MAX, clicked("door-open")),
        (-1.0, u32::MAX, clicked("door-open")),
    ] {
        let world = UiWorldCanvas {
            blocked_by: layers,
            ..Default::default()
        };
        let mut frame = with_camera(panel("door", at(0.0, 0.0, 0.0), world));
        frame.set_ui_blocker(Some(Arc::new(Wall(wall, asked.clone()))));
        let mut window = Window::default();
        let sent = window.click(&frame, seen(&frame, 0, [-100.0, 0.0]));
        assert_eq!(sent, expected, "{wall} {layers:x}");
    }
    assert!(!asked.lock().unwrap().is_empty());
}

#[test]
fn the_nearer_of_two_canvases_in_line_takes_the_press() {
    let mut objects = panel("far", at(0.0, 0.0, -1.0), Default::default());
    objects.extend(panel("near", at(0.0, 0.0, 0.5), Default::default()));
    let frame = with_camera(objects.clone());
    let place = seen(&frame, 1, [-100.0, 0.0]);
    assert_eq!(Window::default().click(&frame, place), clicked("near-open"));
    // One that shows nothing there lets it through, one that shows a
    // picture there keeps it, and a health bar has no controls to ask.
    let empty = vec![objects[3].clone()];
    let behind: Vec<_> = objects[..3].to_vec();
    let picture = |min, max| {
        object(
            "near-picture",
            Some("near"),
            Default::default(),
            vec![area(min, max), Component::UiImage(UiImage::default())],
        )
    };
    let corner = button("near-corner", "near", [180.0, 80.0], [200.0, 100.0]);
    for (front, expected) in [
        (vec![corner.clone()], clicked("far-open")),
        (
            vec![picture([-200.0, -100.0], [150.0, 70.0]), corner],
            vec![],
        ),
        (
            vec![picture([-200.0, -100.0], [150.0, 70.0])],
            clicked("far-open"),
        ),
    ] {
        let mut objects = behind.clone();
        objects.extend(empty.clone());
        objects.extend(front);
        let frame = with_camera(objects);
        assert_eq!(Window::default().click(&frame, place), expected);
    }
}

#[test]
fn a_control_of_the_screens_canvas_wins() {
    let frame = with_camera(panel("door", at(0.0, 0.0, 0.0), Default::default()));
    let place = seen(&frame, 0, [-100.0, 0.0]);
    let hud = |x: f32| {
        let mut hud = object(
            "hud",
            None,
            Default::default(),
            vec![Component::UiCanvas(rot_scene::game_ui::UiCanvas {
                reference_height: SCREEN.height(),
                ..Default::default()
            })],
        );
        hud.layer = 0;
        let from = [x - 500.0 - 20.0, 400.0 - place.y - 20.0];
        draw(vec![
            hud,
            button("ok", "hud", from, [from[0] + 40.0, from[1] + 40.0]),
        ])
    };
    for (x, expected) in [(place.x, vec![]), (place.x + 300.0, clicked("door-open"))] {
        let screen = hud(x);
        let mut window = Window::default();
        window
            .screen_ui
            .lay_out(screen.ui().unwrap(), SCREEN, &UiSession::default());
        assert_eq!(window.screen_ui.covers(place), x == place.x);
        assert_eq!(window.click(&frame, place), expected, "{x}");
    }
}

#[test]
fn each_split_view_points_through_its_own_camera() {
    use rot_scene::camera_output::CameraOutput;
    let face = UiWorldCanvas {
        face_camera: UiFaceCamera::Full,
        ..Default::default()
    };
    let mut objects = panel("door", at(0.0, 0.0, 0.0), face);
    let mut left = camera([0.0, 0.0, 3.0]);
    let mut right = camera([3.0, 0.0, 0.0]);
    right.id = "side".into();
    right.components[0].id = "side-0".into();
    right.transform.rotation = [0.0, 90f32.to_radians(), 0.0];
    for (node, x) in [(&mut left, 0.0), (&mut right, 0.5)] {
        let Component::Camera {
            output, priority, ..
        } = &mut node.components[0].kind
        else {
            unreachable!()
        };
        *priority = i32::from(x == 0.0);
        *output = Some(CameraOutput::Viewport {
            rect: [x, 0.0, 0.5, 1.0],
            primary: x == 0.0,
            order: i32::from(x > 0.0),
        });
    }
    objects.push(left);
    objects.push(right);
    let frame = draw(objects);
    let shown = views(&frame);
    assert_eq!(shown.len(), 2);
    assert!(shown[0].primary && !shown[1].primary);
    for view in &shown {
        let place = seen_in(&frame, view, 0, [-100.0, 0.0]);
        assert!(view.rect.contains(place), "{place:?} {:?}", view.rect);
        assert_eq!(
            Window::default().click(&frame, place),
            clicked("door-open"),
            "{:?}",
            view.camera
        );
    }
}

#[test]
fn a_locked_mouse_points_from_the_middle_of_the_view() {
    // The button is at the canvas's left, so move the canvas right.
    let frame = with_camera(panel("door", at(0.5, 0.0, 0.0), Default::default()));
    let world = frame.ui_world().unwrap();
    let mut window = Window::default();
    let mut native = NativeActionInput::default();
    let mut sent = Vec::new();
    for pressed in [true, false] {
        let input = egui::RawInput {
            screen_rect: Some(SCREEN),
            // Wherever the system thinks the locked pointer is.
            events: vec![mouse(pos2(3.0, 3.0), pressed)],
            ..Default::default()
        };
        let context = window.context.clone();
        let mut output = context.run_ui(input, |ui| {
            window
                .world
                .painter(ui.ctx(), Some(world), &TextureMap::default());
            let input = window.world.interact(
                ui.ctx(),
                world,
                &views(&frame),
                None,
                &UiSession::default(),
                WorldPointer::Locked(&mut native),
            );
            sent.extend(input.events);
            assert!(ui.input(|input| input.events.is_empty()));
        });
        output.textures_delta.clear();
    }
    assert_eq!(sent, clicked("door-open"));
}

#[test]
fn a_canvas_that_goes_away_under_a_press_keeps_the_release_from_the_game() {
    let frame = with_camera(panel("door", at(0.0, 0.0, 0.0), Default::default()));
    let place = seen(&frame, 0, [-100.0, 0.0]);
    let mut window = Window::default();
    window.press(&frame, place);
    assert!(window.world.owns_pointer());
    let mut hidden = UiWorldFrame::clone(frame.ui_world().unwrap());
    hidden.objects = vec![None].into();
    let hidden = Arc::new(hidden);
    let input = egui::RawInput {
        screen_rect: Some(SCREEN),
        events: vec![mouse(place, false)],
        ..Default::default()
    };
    let context = window.context.clone();
    let mut output = context.run_ui(input, |ui| {
        let sent = window.world.interact(
            ui.ctx(),
            &hidden,
            &views(&frame),
            None,
            &UiSession::default(),
            WorldPointer::Free,
        );
        assert_eq!(sent.events, []);
        assert!(ui.input(|input| input.events.is_empty()));
    });
    output.textures_delta.clear();
    assert!(!window.world.owns_pointer());
}

#[test]
fn a_finger_on_a_world_canvas_is_marked_and_is_not_the_mouse() {
    use crate::native_touch::tests::Toolkit;
    use rot_scene::input::TouchPhase::{Began, Cancelled, Ended};
    let frame = with_camera(panel("door", at(0.0, 0.0, 0.0), Default::default()));
    let world = frame.ui_world().unwrap();
    let on = seen(&frame, 0, [-100.0, 0.0]);
    let beside = pos2(on.x, SCREEN.max.y - 10.0);
    for (place, ui, last, clicks) in [
        (on, true, egui::TouchPhase::End, clicked("door-open")),
        (on, true, egui::TouchPhase::Cancel, vec![]),
        (beside, false, egui::TouchPhase::End, vec![]),
    ] {
        let mut window = Window::default();
        let mut native = NativeActionInput::default();
        let mut toolkit = Toolkit::default();
        let mut sent = Vec::new();
        let mut touches = Vec::new();
        for phase in [egui::TouchPhase::Start, last] {
            let input = egui::RawInput {
                screen_rect: Some(SCREEN),
                events: toolkit.send(4, phase, place),
                ..Default::default()
            };
            let context = window.context.clone();
            let mut output = context.run_ui(input, |ui| {
                window
                    .world
                    .painter(ui.ctx(), Some(world), &TextureMap::default());
                let input = window.world.interact(
                    ui.ctx(),
                    world,
                    &views(&frame),
                    Some(&window.screen_ui),
                    &UiSession::default(),
                    WorldPointer::Free,
                );
                sent.extend(input.events);
                let native = native.frame(ui.ctx(), Some(SCREEN));
                // The game hears no click of a finger on a control.
                assert_eq!(
                    native.transitions.is_empty(),
                    native.touches.iter().all(|touch| touch.ui)
                );
                touches.extend(native.touches);
            });
            output.textures_delta.clear();
        }
        let ended = if last == egui::TouchPhase::End {
            Ended
        } else {
            Cancelled
        };
        assert_eq!(
            touches
                .iter()
                .map(|t| (t.phase, t.ui, t.mouse))
                .collect::<Vec<_>>(),
            [(Began, ui, !ui), (ended, ui, !ui)],
            "{place:?}"
        );
        assert_eq!(sent, clicks, "{place:?}");
    }
}

#[test]
fn split_screen_reads_fingers_in_the_main_view_as_the_mouse() {
    use crate::native_touch::tests::Toolkit;
    use rot_scene::camera_output::CameraOutput;
    let mut left = camera([0.0, 0.0, 3.0]);
    let mut right = camera([3.0, 0.0, 0.0]);
    right.id = "side".into();
    right.components[0].id = "side-0".into();
    for (node, x) in [(&mut left, 0.0), (&mut right, 0.5)] {
        let Component::Camera {
            output, priority, ..
        } = &mut node.components[0].kind
        else {
            unreachable!()
        };
        *priority = i32::from(x == 0.5);
        *output = Some(CameraOutput::Viewport {
            rect: [x, 0.0, 0.5, 1.0],
            primary: x == 0.5,
            order: i32::from(x > 0.0),
        });
    }
    let mut objects = panel("door", at(0.0, 0.0, 0.0), Default::default());
    objects.extend([left, right]);
    let frame = draw(objects);
    let main = views(&frame).into_iter().find(|view| view.primary).unwrap();
    assert_eq!(main.rect.min, pos2(500.0, 0.0));
    let context = egui::Context::default();
    let mut native = NativeActionInput::default();
    let mut toolkit = Toolkit::default();
    let mut read = Vec::new();
    let mut output = context.run_ui(
        egui::RawInput {
            screen_rect: Some(SCREEN),
            events: [
                toolkit.send(1, egui::TouchPhase::Start, pos2(100.0, 400.0)),
                toolkit.send(2, egui::TouchPhase::Start, pos2(600.0, 400.0)),
            ]
            .concat(),
            ..Default::default()
        },
        |ui| read = native.frame(ui.ctx(), Some(main.rect)).touches,
    );
    output.textures_delta.clear();
    // The first finger went down in the other view, and the second is read
    // from the corner of the main one.
    let [finger] = read[..] else {
        panic!("{read:?}");
    };
    assert_eq!(finger.position.pixels, [100.0, 400.0]);
    assert_eq!(finger.position.normalized, [0.2, 0.5]);
    assert!(!finger.mouse);
}

//! The Camera Tools sample in a player built from its project files, with a
//! Game view of a fixed size and supplied native input: a click at a pixel
//! moves the marker to where that pixel's ray meets the ground, the label
//! follows the cart, where the point above it appears on screen in the same
//! frame, the turret camera
//! aims at the cart, and Space shakes only the drawn view. The same input
//! gives the same result twice.
use super::PlayerApp;
use rot_app::Application;
use rot_scene::camera_screen::{screen_ray, world_to_screen, ScreenView};
use rot_scene::component_scene::{ComponentScene, ScriptFile, TransformCameraPose};
use rot_scene::input::{InputKey, MouseButton, MousePosition, NativeInputFrame, PhysicalInput};
use std::{fs, path::Path};

const SCREEN: [u32; 2] = [1280, 720];
const CLICK: [f32; 2] = [905.0, 498.0];

fn start() -> (rot_app::Runtime<PlayerApp>, tempfile::TempDir) {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/camera-tools");
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            temp.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene =
        ComponentScene::read_project_scene(&example.join("click-and-track.scene.json")).unwrap();
    let sources = scene
        .script_asset_ids()
        .into_iter()
        .map(|id| {
            let (info, text) = assets.verify_script(id).unwrap();
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text: text.to_string(),
            };
            (id.to_owned(), file)
        })
        .collect();
    scene.bake_script_assets(sources).unwrap();
    let dt = rot_behavior::DEFAULT_FIXED_TICK;
    let app = PlayerApp::from_component_scene(
        "Camera Tools".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime.app_mut().game_screen_changed(Some(SCREEN));
    (runtime, temp)
}

fn view() -> ScreenView {
    ScreenView::gameplay(SCREEN, true, None, None).unwrap()
}

fn steady(runtime: &rot_app::Runtime<PlayerApp>) -> TransformCameraPose {
    runtime
        .app()
        .content()
        .draw_frame()
        .transform_camera()
        .unwrap()
}

fn pointer(transitions: Vec<(PhysicalInput, bool)>) -> NativeInputFrame {
    NativeInputFrame {
        transitions,
        position: Some(MousePosition {
            pixels: CLICK,
            normalized: [CLICK[0] / SCREEN[0] as f32, CLICK[1] / SCREEN[1] as f32],
        }),
        ..Default::default()
    }
}

fn label(runtime: &rot_app::Runtime<PlayerApp>) -> [f32; 2] {
    let frame = runtime.app().content().draw_frame();
    let ui = frame.ui().unwrap();
    let position = |ui: &rot_scene::game_ui::UiFrame| {
        let rows = &ui.plan.layers[0].rows;
        let row = rows.iter().find(|row| row.rect_id == "label-rect").unwrap();
        ui.row_rect(row).unwrap().position()
    };
    assert_eq!(
        position(ui),
        [0.0, 0.0],
        "the frame keeps the authored rect"
    );
    let size = rot_app::egui::vec2(SCREEN[0] as f32, SCREEN[1] as f32);
    let screen = rot_app::egui::Rect::from_min_size(rot_app::egui::Pos2::ZERO, size);
    let shown = rot_app::follow_on(
        ui,
        frame.ui_follow().expect("the label follows the cart"),
        Some(&steady(runtime)),
        screen,
        frame.has_screen_camera_outputs(),
    );
    // Pixels from the top left; the label is anchored at the centre.
    let scale = size.y / ui.plan.layers[0].reference_height;
    let [x, y] = position(&shown);
    [size.x / 2.0 + x * scale, size.y / 2.0 - y * scale]
}

struct Run {
    marker: [f32; 3],
    labels: Vec<([f32; 2], [f64; 2])>,
    turret: Vec<f32>,
    shaken: Vec<[f32; 3]>,
    steady_eye: [f32; 3],
}

fn run() -> Run {
    let (mut runtime, _temp) = start();
    runtime.step().unwrap();
    let mut labels = Vec::new();
    // The label follows the cart: where the point 1.1 above its centre is
    // drawn, measured as the pointer is.
    for ticks in [30, 45] {
        for _ in 0..ticks {
            runtime.step().unwrap();
        }
        let cart = runtime.app().object_translation("cart").unwrap();
        let point = [
            f64::from(cart[0]),
            f64::from(cart[1]) + 1.1,
            f64::from(cart[2]),
        ];
        let expected = world_to_screen(&steady(&runtime), &view(), point).unwrap();
        assert!(expected.visible);
        labels.push((label(&runtime), expected.pixel.unwrap()));
    }

    // A click at a pixel: the marker lands where that pixel's ray meets the
    // top of the ground, 0.2 above it.
    let before = steady(&runtime);
    runtime
        .app_mut()
        .action_native_frame(&pointer(vec![(
            PhysicalInput::Mouse(MouseButton::Left),
            true,
        )]))
        .unwrap();
    runtime.step().unwrap();
    let marker = runtime.app().object_translation("marker").unwrap();
    let ray = screen_ray(&before, &view(), CLICK.map(f64::from)).unwrap();
    let along = -ray.origin[1] / ray.direction[1];
    let hit = [
        ray.origin[0] + ray.direction[0] * along,
        ray.origin[2] + ray.direction[2] * along,
    ];
    for (axis, (got, want)) in [(0, (marker[0], hit[0])), (2, (marker[2], hit[1]))] {
        assert!(
            (f64::from(got) - want).abs() < 1e-3,
            "marker axis {axis}: {got} against the ray's {want}"
        );
    }
    assert!((marker[1] - 0.2).abs() < 1e-4, "{marker:?}");
    runtime
        .app_mut()
        .action_native_frame(&pointer(vec![(
            PhysicalInput::Mouse(MouseButton::Left),
            false,
        )]))
        .unwrap();
    runtime.step().unwrap();

    // The turret camera faces the cart.
    let frame = runtime.app().content().draw_frame();
    let turret = frame
        .chase_camera_samples()
        .and_then(|cameras| cameras.iter().find(|sample| &*sample.id == "turret-camera"))
        .expect("the turret camera is aimed each tick")
        .pose;
    let cart = runtime.app().object_translation("cart").unwrap();
    let to_cart = [
        cart[0] - turret.eye[0],
        cart[1] - turret.eye[1],
        cart[2] - turret.eye[2],
    ];
    let length = to_cart.iter().map(|v| v * v).sum::<f32>().sqrt();
    let facing: f32 = (0..3)
        .map(|i| turret.forward[i] * to_cart[i] / length)
        .sum();
    // Damping 0.3 s trails a cart moving at 2.4 units a second a little.
    assert!(facing > 0.97, "turret faces the cart: {facing}");

    // Space shakes the drawn view; the steady pose does not move.
    let steady_eye = steady(&runtime).eye;
    runtime
        .app_mut()
        .action_native_frame(&pointer(vec![(PhysicalInput::Key(InputKey::Space), true)]))
        .unwrap();
    let mut shaken = Vec::new();
    for tick in 0..60 {
        if tick == 1 {
            runtime
                .app_mut()
                .action_native_frame(&pointer(vec![(PhysicalInput::Key(InputKey::Space), false)]))
                .unwrap();
        }
        runtime.step().unwrap();
        let frame = runtime.app().content().draw_frame();
        assert_eq!(steady(&runtime).eye, steady_eye, "tick {tick}");
        shaken.push(frame.shaken_transform_camera().unwrap().eye);
    }
    Run {
        marker,
        labels,
        turret: turret.forward.to_vec(),
        shaken,
        steady_eye,
    }
}

#[test]
fn camera_tools_sample_click_label_turret_and_shake_replay_the_same() {
    let first = run();
    for (got, want) in &first.labels {
        for axis in 0..2 {
            assert!(
                (f64::from(got[axis]) - want[axis]).abs() < 1e-2,
                "label {got:?} against {want:?}"
            );
        }
    }
    assert_ne!(first.labels[0].0, first.labels[1].0, "the label moved");
    // The 0.6 second shake moved the view, then ended where it started.
    let moved = first
        .shaken
        .iter()
        .map(|eye| {
            (0..3)
                .map(|i| (eye[i] - first.steady_eye[i]).abs())
                .fold(0.0, f32::max)
        })
        .fold(0.0, f32::max);
    assert!(moved > 0.01 && moved < 3.0 * 0.05 * 3.0, "moved {moved}");
    assert_eq!(*first.shaken.last().unwrap(), first.steady_eye);
    let second = run();
    assert_eq!(second.marker, first.marker);
    assert_eq!(second.labels, first.labels);
    assert_eq!(second.turret, first.turret);
    assert_eq!(second.shaken, first.shaken);
}

/// The dolly camera rides the curved rail, keeping level with the cart as
/// it drives round, and Look At turns it toward the cart.
#[test]
fn camera_tools_sample_dolly_rides_the_rail_beside_the_cart() {
    let (mut runtime, _temp) = start();
    let (mut least, mut most) = (f32::INFINITY, f32::NEG_INFINITY);
    for tick in 0..600 {
        runtime.step().unwrap();
        let frame = runtime.app().content().draw_frame();
        let dolly = frame
            .chase_camera_samples()
            .and_then(|cameras| cameras.iter().find(|sample| &*sample.id == "dolly-camera"))
            .expect("the dolly camera is placed each tick")
            .pose;
        let eye = dolly.eye;
        // Within the rail's points, which run from x -8 to 8, rise to 2.4
        // in the middle and bow out to z 8.5.
        assert!(
            eye[0].abs() <= 8.0 + 1e-4
                && (1.2 - 1e-4..=2.5).contains(&eye[1])
                && (5.0 - 1e-4..=8.6).contains(&eye[2]),
            "tick {tick}: {eye:?}"
        );
        let cart = runtime.app().object_translation("cart").unwrap();
        let to_cart = [cart[0] - eye[0], cart[1] - eye[1], cart[2] - eye[2]];
        let length = to_cart.iter().map(|v| v * v).sum::<f32>().sqrt();
        let facing: f32 = (0..3).map(|i| dolly.forward[i] * to_cart[i] / length).sum();
        assert!(facing > 0.95, "tick {tick}: facing {facing}");
        least = least.min(eye[0]);
        most = most.max(eye[0]);
    }
    // Ten seconds is more than one lap: it slid across most of the rail.
    assert!(least < -2.5 && most > 2.5, "{least} {most}");
}

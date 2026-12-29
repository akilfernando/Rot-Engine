//! The World Canvas sample in the player's Runtime: a press where the camera
//! sees the panel's button opens the door, and the guard's bar goes along
//! with it.
use super::PlayerApp;
use rot_app::{egui, Application, WorldPointer};
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use std::{fs, path::Path};

fn start() -> rot_app::Runtime<PlayerApp> {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/world-canvas");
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
        ComponentScene::read_project_scene(&example.join("world-canvas.scene.json")).unwrap();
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
        "World Canvas".into(),
        Box::new(scene),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

const SCREEN: egui::Rect = egui::Rect {
    min: egui::Pos2::ZERO,
    max: egui::Pos2::new(1280.0, 720.0),
};

/// Where the sample's camera sees a point of the canvas on `object`, in
/// metres right and up from its middle.
fn seen(app: &PlayerApp, object: &str, [right, up]: [f64; 2]) -> egui::Pos2 {
    let frame = app.content.draw_frame();
    let world = frame.ui_world().unwrap();
    let mut canvases = world.plan.canvases.iter();
    let index = canvases.position(|canvas| canvas.object == object).unwrap();
    let place = world.objects[index].unwrap().to_cols_array_2d();
    let point = [0, 1, 2].map(|axis| place[0][axis] * right + place[1][axis] * up + place[3][axis]);
    let view = &rot_app::game_ui_views(frame, SCREEN, 1.0, frame.camera_pose())[0];
    let seen = rot_scene::camera_screen::world_to_screen(&view.pose, &view.screen(), point);
    let [x, y] = seen.unwrap().pixel.unwrap();
    egui::pos2(x as f32, y as f32)
}

/// One frame of the window with `events`; whether the canvas had the pointer.
fn frame(app: &mut PlayerApp, ctx: &egui::Context, events: Vec<egui::Event>) -> bool {
    let mut had = false;
    let input = egui::RawInput {
        screen_rect: Some(SCREEN),
        events,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        had = app
            .viewport_world_ui(ui.ctx(), SCREEN, WorldPointer::Free)
            .unwrap()
            .pointer;
    });
    output.textures_delta.clear();
    had
}

#[test]
fn world_canvas_sample_door_opens_from_its_panel() {
    let mut runtime = start();
    let ctx = egui::Context::default();
    let height = |runtime: &rot_app::Runtime<PlayerApp>| {
        runtime.app().object_translation("door").unwrap()[1]
    };
    let shut = height(&runtime);
    assert!(runtime.app().world_ui_takes_pointer());
    // The button's middle: 55 of 320 units under the middle of 0.85 metres.
    let button = [0.0, -0.146];
    for expected in [shut + 2.3, shut] {
        let at = seen(runtime.app(), "door-panel", button);
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(runtime.app_mut(), &ctx, vec![egui::Event::PointerMoved(at)]);
        assert!(frame(runtime.app_mut(), &ctx, vec![press(true)]));
        frame(runtime.app_mut(), &ctx, vec![press(false)]);
        for _ in 0..180 {
            runtime.step().unwrap();
        }
        let now = height(&runtime);
        assert!((now - expected).abs() < 0.01, "{now} is not {expected}");
    }

    let bar = |runtime: &rot_app::Runtime<PlayerApp>| {
        let frame = runtime.app().content.draw_frame().ui_world().unwrap();
        frame.objects[0].unwrap().w_axis.x as f32
    };
    let mut places = Vec::new();
    for _ in 0..500 {
        runtime.step().unwrap();
        let guard = runtime.app().object_translation("guard").unwrap()[0];
        assert!((bar(&runtime) - guard).abs() < 1e-4, "over its guard");
        places.push(guard);
    }
    let (left, right) = (places.iter()).fold((0f32, 0f32), |(low, high), at| {
        (low.min(*at), high.max(*at))
    });
    assert!(left < -3.3 && right > 0.1, "it walked {left} to {right}");
}

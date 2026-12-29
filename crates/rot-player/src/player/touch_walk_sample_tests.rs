//! The Touch Walk sample runs in a player built from its project files, with
//! two fingers on its Canvas: one steers the stick while the other taps the
//! button. The fingers are events made here, not a touch screen's.
use super::PlayerApp;
use rot_app::{egui, Application};
use rot_scene::component_scene::{Component, ComponentScene, ScriptFile};
use rot_scene::game_ui::{UiElement, UiOnScreenKind};
use rot_scene::input::{accepts, ActionMap};
use std::{fs, path::Path};

fn example() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/touch-walk")
}

fn start() -> rot_app::Runtime<PlayerApp> {
    let example = example();
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        let to = temp.path().join("Assets").join(entry.file_name());
        fs::copy(entry.path(), to).unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_project_scene(&example.join("walk.scene.json")).unwrap();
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
        "Touch Walk".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        dt,
    )
    .unwrap();
    let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
    runtime.reset().unwrap();
    runtime
}

fn walker(runtime: &rot_app::Runtime<PlayerApp>) -> [f32; 3] {
    runtime.app().object_translation("walker").unwrap()
}

/// What the Fingers Text shows in the frame the player would draw.
fn fingers(runtime: &rot_app::Runtime<PlayerApp>) -> String {
    let game = runtime.app().runtime.as_ref().unwrap();
    let ui = game.draw_frame().ui().unwrap();
    let rows = ui.plan.layers.iter().flat_map(|layer| &layer.rows);
    let mut elements = rows.flat_map(|row| &row.elements);
    let shown = elements.find_map(|element| match element {
        UiElement::Text { id, value } if id.starts_with("fingers") => {
            Some(ui.text(id, value).into_owned())
        }
        _ => None,
    });
    shown.expect("the Fingers text")
}

#[test]
fn touch_walk_sample_walks_with_one_finger_and_jumps_with_another() {
    let mut runtime = start();
    let ctx = egui::Context::default();
    let mut input = rot_app::NativeActionInput::default();
    let mut navigation = rot_app::GameUiNavigation::default();
    // A window of the Canvas's own height, so units are points. The stick's
    // middle is 132 from the left and 140 from the bottom.
    let content = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
    let stick = egui::pos2(132.0, 940.0);
    let button = egui::pos2(1808.0, 940.0);
    let mut tick = |runtime: &mut rot_app::Runtime<PlayerApp>,
                    touches: &[(u64, egui::TouchPhase, egui::Pos2)]| {
        let events = touches
            .iter()
            .map(|&(id, phase, pos)| egui::Event::Touch {
                device_id: egui::TouchDeviceId(1),
                id: egui::TouchId(id),
                phase,
                pos,
                force: None,
            })
            .collect();
        let raw = egui::RawInput {
            focused: true,
            screen_rect: Some(content),
            events,
            ..Default::default()
        };
        let mut frame = None;
        ctx.run_ui(raw, |ui| {
            let game = runtime.app().runtime.as_ref().unwrap();
            let canvas = game.draw_frame().ui().unwrap().clone();
            let session = rot_scene::game_ui::UiSession::default();
            navigation.interact(
                ui,
                content,
                Some(&canvas),
                &session,
                None,
                true,
                true,
                false,
            );
            frame = Some(input.frame(ui.ctx(), Some(content)));
        })
        .textures_delta
        .clear();
        runtime
            .app_mut()
            .action_native_frame(&frame.unwrap())
            .unwrap();
        runtime.step().unwrap();
    };
    use egui::TouchPhase::{End, Move, Start};
    tick(&mut runtime, &[]);
    assert_eq!(fingers(&runtime), "Fingers: 0");
    // To the rim on the right: full speed, 3 units a second.
    tick(
        &mut runtime,
        &[(1, Start, stick), (1, Move, stick + egui::vec2(100.0, 0.0))],
    );
    for _ in 0..29 {
        tick(&mut runtime, &[]);
    }
    let walked = walker(&runtime);
    assert!((walked[0] - 1.5).abs() < 0.06, "{walked:?}");
    assert_eq!((walked[1], walked[2]), (0.0, 0.0));
    assert_eq!(fingers(&runtime), "Fingers: 1");
    // A second finger jumps, and the first walks on.
    tick(&mut runtime, &[(2, Start, button)]);
    tick(&mut runtime, &[]);
    assert_eq!(fingers(&runtime), "Fingers: 2");
    let up = walker(&runtime);
    assert!(up[1] > 0.0 && up[0] > walked[0], "{up:?}");
    tick(&mut runtime, &[(1, End, stick), (2, End, button)]);
    tick(&mut runtime, &[]);
    assert_eq!(fingers(&runtime), "Fingers: 0");
    let still = walker(&runtime)[0];
    for _ in 0..60 {
        tick(&mut runtime, &[]);
    }
    let landed = walker(&runtime);
    assert_eq!((landed[0], landed[1]), (still, 0.0));
}

#[test]
fn touch_walk_sample_controls_fit_their_actions_on_a_safe_canvas() {
    let scene = ComponentScene::read_project_scene(&example().join("walk.scene.json")).unwrap();
    let project: serde_json::Value =
        serde_json::from_slice(&fs::read(example().join(".rot-project.json")).unwrap()).unwrap();
    let actions: ActionMap = serde_json::from_value(project["actions"].clone()).unwrap();
    let mut controls = 0;
    let mut safe = false;
    for part in scene.objects.iter().flat_map(|object| &object.components) {
        match &part.kind {
            Component::UiCanvas(canvas) => safe = canvas.safe_area,
            Component::UiOnScreenControl(control) => {
                let action = actions.get(&control.action).expect("a project action");
                let stick = control.control == UiOnScreenKind::Stick;
                assert!(accepts(&action.kind, stick), "{control:?}");
                controls += 1;
            }
            _ => {}
        }
    }
    assert!(safe);
    assert_eq!(controls, 2);
}

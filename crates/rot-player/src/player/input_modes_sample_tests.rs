//! The Input Modes sample runs in a player built from its project files and
//! replays a fixed list of input frames: a 2D move, a jump that asks for a
//! rumble, a raw M key that opens the menu, and the Space press that closes
//! it without becoming a jump. The same frames give the same result twice.
//! Its hint names the controls of the device in use.
use super::{step_with_input, PlayerApp};
use rot_app::Application;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::game_ui::UiElement;
use rot_scene::input::{
    ActionFrame, GamepadAxis, GamepadButton, GamepadEvent, GamepadFrame, InputKey, MenuInput,
    NativeInputFrame, PhysicalInput, RumbleCommand,
};
use serde_json::json;
use std::{fs, path::Path};

fn start() -> rot_app::Runtime<PlayerApp> {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/input-modes");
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
        "Input Modes".into(),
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

fn button(held: bool, pressed: bool, released: bool) -> serde_json::Value {
    json!({"type":"button","held":held,"pressed":pressed,"released":released})
}

/// The recorded session: what each tick's input was.
fn frames() -> Vec<ActionFrame> {
    let right = json!({"type":"axis2d","x":1,"y":0});
    let diagonal = json!({"type":"axis2d","x":std::f64::consts::FRAC_1_SQRT_2,"y":std::f64::consts::FRAC_1_SQRT_2});
    let mut frames = Vec::new();
    // Tick 1 settles the sets; then 60 ticks walking right.
    frames.push(json!({}));
    frames.extend(std::iter::repeat_n(json!({"move": right}), 60));
    // Jump: Space goes down and up.
    frames.push(json!({"jump": button(true, true, false), "confirm": button(true, true, false)}));
    frames.push(json!({"jump": button(false, false, true), "confirm": button(false, false, true)}));
    // M is a raw key: no action binds it. It opens the menu.
    frames.push(json!({"$keys":{"type":"keys","held":["m"],"pressed":["m"]}}));
    frames.push(json!({"$keys":{"type":"keys","released":["m"]}}));
    // In the menu the walker does not move, and Space confirms.
    frames.extend(std::iter::repeat_n(json!({"move": diagonal}), 30));
    frames.push(json!({"move": diagonal, "jump": button(true, true, false), "confirm": button(true, true, false)}));
    // Space stays held while walking again: no jump. Moving works at once.
    frames.extend(std::iter::repeat_n(
        json!({"move": diagonal, "jump": button(true, false, false), "confirm": button(true, false, false)}),
        30,
    ));
    frames.push(json!({"jump": button(false, false, true), "confirm": button(false, false, true)}));
    frames
        .into_iter()
        .map(|frame| serde_json::from_value(frame).unwrap())
        .collect()
}

fn walker(runtime: &rot_app::Runtime<PlayerApp>) -> [f32; 3] {
    runtime.app().object_translation("walker").unwrap()
}

fn replay(frames: &[ActionFrame]) -> (Vec<[f32; 3]>, Vec<(u64, RumbleCommand)>) {
    let mut runtime = start();
    let mut path = Vec::new();
    let mut rumble = Vec::new();
    for frame in frames {
        let tick = runtime.tick();
        step_with_input(&mut runtime, tick, frame.clone()).unwrap();
        // Only a native window plays rumble; this run only records it.
        if let Some((command, None)) = runtime.take_rumble() {
            rumble.push((runtime.tick(), command));
        }
        path.push(walker(&runtime));
    }
    (path, rumble)
}

#[test]
fn input_modes_sample_walks_jumps_opens_the_menu_and_replays_the_same() {
    let frames = frames();
    let (path, rumble) = replay(&frames);
    let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
    // 60 ticks right at 3 units a second.
    let walked = path[60];
    assert!(close(walked[0], 3.0) && close(walked[2], 0.0), "{walked:?}");
    // One jump, which asked for one short rumble.
    assert_eq!(path[61][1], 1.0);
    assert_eq!(rumble.len(), 1, "{rumble:?}");
    assert!(
        matches!(rumble[0], (62, RumbleCommand::Start(r)) if r.seconds > 0.0 && r.seconds <= 1.0)
    );
    // The menu is open: 30 ticks of a diagonal push move nothing.
    let menu = path[93];
    assert!(
        close(menu[0], walked[0]) && close(menu[2], walked[2]),
        "{menu:?}"
    );
    // Space closes the menu. Held on, it never jumps, while moving works
    // again from the next tick: a diagonal as fast as a straight line.
    let after = *path.last().unwrap();
    assert_eq!(after[1], 1.0, "still one jump");
    let moved = ((after[0] - menu[0]).powi(2) + (after[2] - menu[2]).powi(2)).sqrt();
    assert!(close(moved, 30.0 * 3.0 / 60.0), "moved {moved}");
    // A second run of the same frames, and a run of the frames written out
    // and read back, end in the same place.
    assert_eq!(replay(&frames).0, path);
    let written = serde_json::to_string(&frames).unwrap();
    let read: Vec<ActionFrame> = serde_json::from_str(&written).unwrap();
    assert_eq!(replay(&read).0, path);
}

#[test]
fn input_modes_sample_dashes_once_after_a_half_second_hold() {
    // Tick 1 settles the sets. E goes down at tick 2 and is held to tick 61;
    // a short press at tick 70 is too brief to dash.
    let mut frames = vec![json!({})];
    frames.push(json!({"dash": button(true, true, false)}));
    frames.extend(std::iter::repeat_n(
        json!({"dash": button(true, false, false)}),
        59,
    ));
    frames.push(json!({"dash": button(false, false, true)}));
    frames.extend(std::iter::repeat_n(json!({}), 7));
    frames.push(json!({"dash": button(true, true, false)}));
    frames.push(json!({"dash": button(false, false, true)}));
    let frames: Vec<ActionFrame> = frames
        .into_iter()
        .map(|frame| serde_json::from_value(frame).unwrap())
        .collect();
    let (path, _) = replay(&frames);
    let x: Vec<f32> = path.iter().map(|position| position[0]).collect();
    // Half a second is 30 ticks after the press: the dash lands at tick 32.
    assert_eq!(x[30], 0.0, "{x:?}");
    assert_eq!(x[31], 1.0, "{x:?}");
    assert_eq!(*x.last().unwrap(), 1.0, "one dash: {x:?}");
    assert_eq!(replay(&frames).0, path);
}

/// What the Controls Hint shows in the frame the player would draw.
fn hint(runtime: &rot_app::Runtime<PlayerApp>) -> String {
    let game = runtime.app().runtime.as_ref().unwrap();
    let ui = game.draw_frame().ui().unwrap();
    let rows = ui.plan.layers.iter().flat_map(|layer| &layer.rows);
    let shown = rows
        .flat_map(|row| &row.elements)
        .find_map(|element| match element {
            UiElement::Text { id, value } => Some(ui.text(id, value).into_owned()),
            _ => None,
        });
    shown.expect("the hint")
}

/// The native path a built game's window uses, with a pad's events injected.
#[test]
fn input_modes_sample_shows_the_controls_of_the_device_in_use() {
    const KEYBOARD: &str = "W/A/S/D to walk, Space to jump, hold E to dash";
    const GAMEPAD: &str = "Left Stick to walk, South to jump, hold West to dash";
    let mut runtime = start();
    assert_eq!(hint(&runtime), KEYBOARD);
    let pad = |events| NativeInputFrame {
        gamepad: Some(GamepadFrame {
            connected: true,
            events,
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut tick = |frame: &NativeInputFrame| {
        runtime.app_mut().action_native_frame(frame).unwrap();
        runtime.step().unwrap();
        hint(&runtime)
    };
    assert_eq!(tick(&pad(vec![])), KEYBOARD, "a pad was connected");
    let push = |value| pad(vec![GamepadEvent::Axis(GamepadAxis::LeftX, value)]);
    assert_eq!(tick(&push(0.1)), KEYBOARD, "a drifting stick");
    let south = |held| pad(vec![GamepadEvent::Button(GamepadButton::South, held)]);
    assert_eq!(tick(&south(true)), GAMEPAD);
    assert_eq!(tick(&south(false)), GAMEPAD);
    let key = |held| NativeInputFrame {
        transitions: vec![(PhysicalInput::Key(InputKey::W), held)],
        ..Default::default()
    };
    assert_eq!(tick(&key(true)), KEYBOARD);
    assert_eq!(tick(&key(false)), KEYBOARD);
    assert_eq!(tick(&push(0.9)), GAMEPAD);
    let menu = NativeInputFrame {
        menu: MenuInput {
            keyboard: true,
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(tick(&menu), KEYBOARD);
}

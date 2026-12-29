//! `host.screen()` through the real tick.
use std::collections::BTreeMap;

use rot_scene::game_ui::safe_area::SafeArea;
use rot_scene::input::{ActionFrame, InputDevices};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};

/// Runs one tick of a script that checks `h.screen()` with `check`.
fn read(devices: InputDevices, check: &str) {
    let mut scene = empty_component_scene("screen");
    scene.objects.push(simple_object("one", None));
    attach_file_script(
        &mut scene,
        "one",
        "screen",
        "screen-source",
        "Assets/screen.lua",
        &format!(
            "return {{on_update=function(_, _, _, h) local s = h.screen() assert({check}) end}}"
        ),
        BTreeMap::new(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine
        .step_with_device_input(&mut runtime, &ActionFrame::default(), None, &devices)
        .unwrap();
}

#[test]
fn a_desktop_screen_is_safe_to_its_edges() {
    let devices = InputDevices {
        game_screen: Some([1280, 720]),
        ..Default::default()
    };
    read(
        devices,
        "s.width == 1280 and s.height == 720 and s.safe.left == 0 and s.safe.top == 0 \
         and s.safe.right == 1280 and s.safe.bottom == 720",
    );
    // No window shows the game: a replay, a Play Check, a server.
    read(InputDevices::default(), "s == nil");
}

#[test]
fn a_phones_edges_are_places_on_the_screen() {
    let devices = |safe_area| InputDevices {
        game_screen: Some([1080, 2400]),
        safe_area,
        ..Default::default()
    };
    let notch = SafeArea {
        left: 10,
        top: 120,
        right: 20,
        bottom: 48,
    };
    read(
        devices(notch),
        "s.safe.left == 10 and s.safe.top == 120 and s.safe.right == 1060 \
         and s.safe.bottom == 2352",
    );
    // Edges that leave nothing free are not used.
    let shut = SafeArea {
        top: 2400,
        ..Default::default()
    };
    read(devices(shut), "s.safe.top == 0 and s.safe.bottom == 2400");
}

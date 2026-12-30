//! Light 2Ds in Play: what a script changes of the lights a frame draws.
use std::collections::BTreeMap;

use rot_scene::component_scene::{ComponentScene, ObjectNode};
use rot_scene::light_2d::DrawLight2d;
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime};

/// A torch, a lamp that starts off, and a driver that runs `STEPS[n]` on its
/// nth tick.
fn stage(steps: &str) -> ComponentScene {
    let object = |id: &str, components: serde_json::Value| ObjectNode {
        components: serde_json::from_value(components).unwrap(),
        ..simple_object(id, None)
    };
    let mut scene = empty_component_scene("lights");
    scene.objects.extend([
        object(
            "torch",
            json!([{"id":"flame", "enabled":true, "type":"light_2d", "color":[1,0.5,0],
                "intensity":2, "inner_radius":1, "outer_radius":3}]),
        ),
        object(
            "lamp",
            json!([{"id":"bulb", "enabled":false, "type":"light_2d", "kind":"global"}]),
        ),
        simple_object("driver", None),
    ]);
    let script = format!(
        "local step = 0\n{steps}\nreturn {{\n  on_update = function(_, _, _, h)\n    step = step + \
         1\n    local flame = h.find('torch'):component('Light2D')\n    local bulb = \
         h.find('lamp'):component('Light2D')\n    if STEPS[step] then STEPS[step](h, flame, bulb) \
         end\n  end,\n}}"
    );
    attach_file_script(
        &mut scene,
        "driver",
        "driver-script",
        "driver",
        "Assets/Driver.lua",
        &script,
        BTreeMap::new(),
    );
    scene
}

/// The lights one tick draws, and what it logs.
fn tick(engine: &mut Engine, runtime: &mut Runtime) -> (Vec<DrawLight2d>, Vec<String>) {
    engine.step(runtime).unwrap();
    let logs = runtime.take_script_logs();
    let frame = runtime.draw_frame();
    (
        frame.hierarchy().unwrap().lights_2d().to_vec(),
        logs.into_iter().map(|log| log.message).collect(),
    )
}

#[test]
fn a_script_changes_and_removes_a_light() {
    let scene = stage(
        r#"
STEPS = {
  function(h) end,
  function(h, flame, bulb)
    bulb:set_enabled(true)
    bulb:set_color({ 0, 0, 0.5 })
    flame:set_intensity(1)
    flame:set_outer_radius(0.5)
    h.log(bulb.color[3] .. " " .. flame.intensity .. " " .. flame.outer_radius)
  end,
  function(h, flame)
    local pose = h.find("torch").transform
    pose.translation[1] = 4
    h.find("torch"):set_transform(pose)
  end,
  function(h, flame)
    flame:set_enabled(false)
    h.log(tostring(flame.enabled))
    h.log(select(2, pcall(flame.set_intensity, flame, 101)))
    h.log(select(2, pcall(flame.set_outer_radius, flame, 0)))
    h.log(select(2, pcall(flame.set_color, flame, { 2, 0, 0 })))
  end,
  function(h, flame)
    flame:remove()
    h.find("driver"):add_component("Light2D", { intensity = 4 })
  end,
  function() end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut next = || tick(&mut engine, &mut runtime);
    let (lights, _) = next();
    assert_eq!(lights.len(), 1, "one that starts off gives no light");
    assert_eq!(lights[0].color, [2.0, 1.0, 0.0]);
    let (lights, logs) = next();
    assert_eq!(logs, ["0.5 1.0 0.5"], "a getter reads what this tick set");
    assert_eq!(lights[0].color, [1.0, 0.5, 0.0]);
    assert_eq!((lights[0].inner_radius, lights[0].outer_radius), (0.5, 0.5));
    assert_eq!(lights[1].color, [0.0, 0.0, 0.5]);
    let (lights, _) = next();
    assert_eq!(lights[0].center.x, 4.0, "it goes where its object goes");
    let (lights, logs) = next();
    assert_eq!(lights.len(), 1);
    assert_eq!(logs[0], "false");
    assert!(logs[1].contains("a number from 0 to 100"), "{logs:?}");
    assert!(logs[2].contains("a number from 0.01 to 10000"), "{logs:?}");
    assert!(logs[3].contains("color"), "{logs:?}");
    next();
    let (lights, _) = next();
    let owners: Vec<&str> = lights.iter().map(|light| &*light.owner_id).collect();
    assert_eq!(owners, ["lamp", "driver"]);
    assert_eq!(lights[1].color, [4.0; 3]);
}

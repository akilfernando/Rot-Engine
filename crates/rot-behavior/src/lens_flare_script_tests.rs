//! Lens Flares in Play: what a script and the light beside them change of
//! the flares a frame draws.
use std::collections::BTreeMap;

use rot_scene::component_scene::{ComponentScene, ObjectNode};
use serde_json::json;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime};

/// A lamp with a light and a flare, a bare object with a flare that starts
/// off, and a driver that runs `STEPS[n]` on its nth tick.
fn stage(steps: &str) -> ComponentScene {
    let object = |id: &str, components: serde_json::Value| ObjectNode {
        components: serde_json::from_value(components).unwrap(),
        ..simple_object(id, None)
    };
    let mut scene = empty_component_scene("flares");
    scene.objects.extend([
        object(
            "lamp",
            json!([
                {"id":"bulb", "enabled":true, "type":"light", "color":[1,0.5,0],
                 "intensity":2, "kind":{"type":"point", "range":5}},
                {"id":"glare", "enabled":true, "type":"lens_flare", "intensity":2},
            ]),
        ),
        object(
            "gem",
            json!([{"id":"glint", "enabled":false, "type":"lens_flare"}]),
        ),
        simple_object("driver", None),
    ]);
    let script = format!(
        "local step = 0\nlocal glare, glint, light\n{steps}\nreturn {{\n  on_update = \
         function(_, _, _, h)\n    step = step + 1\n    glare = h.find('lamp'):component('LensFlare')\n    \
         glint = h.find('gem'):component('LensFlare')\n    light = h.find('lamp'):component('Light')\n    \
         if STEPS[step] then STEPS[step](h, glare, glint, light) end\n  end,\n}}"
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

/// A flare's ID, brightness and light colour.
type Shown = (String, f32, [f32; 3]);

/// The flares one tick draws, and what it logs.
fn tick(engine: &mut Engine, runtime: &mut Runtime) -> (Vec<Shown>, Vec<String>) {
    engine.step(runtime).unwrap();
    let logs = runtime.take_script_logs();
    let frame = runtime.draw_frame();
    let flares = frame.hierarchy().unwrap().flares();
    (
        flares
            .iter()
            .map(|flare| {
                let id = flare.component_id.to_string();
                (id, flare.flare.intensity, flare.light)
            })
            .collect(),
        logs.into_iter().map(|log| log.message).collect(),
    )
}

#[test]
fn a_script_switches_and_dims_a_flare_and_it_follows_its_light() {
    let scene = stage(
        r#"
STEPS = {
  function(h) end,
  function(h, glare, glint)
    glint:set_enabled(true)
    glint:set_intensity(3)
    glare:set_intensity(0.5)
    h.log(tostring(glint.enabled) .. " " .. glint.intensity .. " " .. glare.intensity)
  end,
  function(h, _, _, light) light:set_color({ 0, 0, 1 }) end,
  function(h, _, _, light) light:set_enabled(false) end,
  function(h, glare, _, light)
    light:set_enabled(true)
    glare:set_enabled(false)
  end,
  function(h, glare)
    h.log(tostring(glare.enabled))
    h.log(select(2, pcall(glare.set_intensity, glare, 101)))
    glare:remove()
    h.find("gem"):remove_component("LensFlare")
  end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut next = || tick(&mut engine, &mut runtime);
    let lamp = |intensity, light| ("glare".to_owned(), intensity, light);
    let gem = ("glint".to_owned(), 3.0, [1.0; 3]);
    let warm = [1.0, 0.5, 0.0];
    assert_eq!(
        next().0,
        [lamp(2.0, warm)],
        "one that starts off is not drawn"
    );
    let (flares, logs) = next();
    assert_eq!(logs, ["true 3.0 0.5"], "a getter reads what this tick set");
    assert_eq!(flares, [lamp(0.5, warm), gem.clone()]);
    assert_eq!(next().0, [lamp(0.5, [0.0, 0.0, 1.0]), gem.clone()]);
    assert_eq!(next().0, std::slice::from_ref(&gem), "out with its light");
    assert_eq!(next().0, std::slice::from_ref(&gem), "off by itself");
    let (flares, logs) = next();
    assert_eq!(flares, []);
    assert_eq!(logs[0], "false");
    assert!(logs[1].contains("a number from 0 to 100"), "{logs:?}");
}

#[test]
fn an_added_flare_is_the_sun_preset_and_its_picture_must_be_loaded() {
    let scene = stage(
        r#"
STEPS = {
  function(h)
    h.find("driver"):add_component("LensFlare", { intensity = 4 })
    h.log(select(2, pcall(function()
      h.find("driver"):add_component("LensFlare")
    end)))
    h.log(select(2, pcall(function()
      h.find("gem"):remove_component("LensFlare")
      h.find("gem"):add_component("LensFlare", {
        elements = { { shape = "texture", texture = "star" } },
      })
    end)))
  end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let (_, logs) = tick(&mut engine, &mut runtime);
    assert!(logs[0].contains("more than one Lens Flare"), "{logs:?}");
    assert!(logs[1].contains("\"star\" is not loaded"), "{logs:?}");
    let (flares, _) = tick(&mut engine, &mut runtime);
    let levels: Vec<f32> = flares.iter().map(|(_, level, _)| *level).collect();
    assert_eq!(levels, [2.0, 4.0]);
    let frame = runtime.draw_frame();
    let added = &frame.hierarchy().unwrap().flares()[1].flare;
    let sun = rot_scene::lens_flare::LensFlare::default();
    assert_eq!(added.elements, sun.elements);
}

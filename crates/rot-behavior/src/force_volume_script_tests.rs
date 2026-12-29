//! `ForceVolume` from Lua: switched and changed in Play, read back, and
//! kept by `host.save.objects` and `host.save.restore`, mid-push.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::force_volume::ForceVolume;
use rot_scene::RigidBodyType;
use rot_support::save_data::SaveStore;

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::physics::tests::{box_object, rb_component};
use crate::{Engine, Limits, Runtime, SceneSession};

/// The driver runs `STEPS[n]` on its nth tick.
const DRIVER: &str = r#"
local function show(h, when)
  local fan = h.find("fan"):component("ForceVolume")
  local f = fan.force
  h.log(string.format("%s %s %.9g,%.9g,%.9g %.9g", when, tostring(fan.enabled),
    f[1], f[2], f[3], fan.drag))
end
local step = 0
--STEPS--
return {
  on_update = function(_, _, _, h)
    step = step + 1
    local act = STEPS[step]
    if act then act(h) end
  end,
}"#;

/// A driver, a fan pushing +X at 2 and a weightless crate inside it.
fn level(steps: &str) -> ComponentScene {
    let mut scene = empty_component_scene("force-volumes");
    let mut crate_box = box_object(
        "crate",
        [0.0, 5.0, 0.0],
        [0.5; 3],
        Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
    );
    for component in &mut crate_box.components {
        if let Component::RigidBody {
            gravity_scale,
            angular_damping,
            ..
        } = &mut component.kind
        {
            *gravity_scale = 0.0;
            *angular_damping = 0.0;
        }
    }
    let mut fan = simple_object("fan", None);
    fan.transform.translation = [0.0, 5.0, 0.0];
    fan.components.push(ComponentInstance {
        id: "fan-volume".into(),
        enabled: true,
        kind: Component::ForceVolume(ForceVolume {
            size: [200.0; 3],
            force: [2.0, 0.0, 0.0],
            ..ForceVolume::default()
        }),
    });
    scene
        .objects
        .extend([simple_object("driver", None), fan, crate_box]);
    attach_file_script(
        &mut scene,
        "driver",
        "driver-script",
        "driver",
        "Assets/Driver.lua",
        &DRIVER.replace("--STEPS--", steps),
        BTreeMap::new(),
    );
    scene.validate().unwrap();
    scene
}

struct Game {
    engine: Engine,
    runtime: Runtime,
}

impl Game {
    /// A 1/64 s step keeps the crate's speed and place exact in both the
    /// saved f32 values and the physics world's f64 ones.
    fn start(scene: &ComponentScene, store: &SaveStore) -> Self {
        let mut engine = Engine::new(Limits {
            fixed_dt: 1.0 / 64.0,
            ..Limits::default()
        })
        .unwrap();
        let session =
            SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
        let runtime = engine
            .reset_component_with_session(scene, 0, false, session)
            .unwrap();
        Self { engine, runtime }
    }

    fn step(&mut self) -> Result<Vec<String>, String> {
        self.engine
            .step(&mut self.runtime)
            .map_err(|error| format!("{error:?}"))?;
        Ok(self
            .runtime
            .take_script_logs()
            .into_iter()
            .map(|log| log.message)
            .collect())
    }

    fn steps(&mut self, count: usize) -> Vec<String> {
        (0..count).flat_map(|_| self.step().unwrap()).collect()
    }

    /// The crate's place and speed along X.
    fn crate_x(&self) -> (f32, f32) {
        let world = self.runtime.component_world.as_ref().unwrap();
        let physics = world.physics.as_ref().unwrap().borrow();
        let (velocity, _) = physics.component_velocities("crate-rb").unwrap();
        (
            self.runtime.object_translation("crate").unwrap()[0],
            velocity[0],
        )
    }
}

fn store() -> (tempfile::TempDir, SaveStore) {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Volumes").unwrap();
    (temp, store)
}

const SWITCH: &str = r#"
local STEPS = {
  function(h) show(h, "authored") end,
  function(h)
    local fan = h.find("fan"):component("ForceVolume")
    fan:set_force(0, 5, 0)
    fan:set_drag(1.5)
    fan:set_enabled(false)
    show(h, "staged")
  end,
  function(h)
    show(h, "committed")
    h.log("saved " .. h.save.objects("level", { h.find("fan") }))
  end,
  function(h)
    local fan = h.find("fan"):component("ForceVolume")
    fan:set_enabled(true)
    fan:set_force(9, 9, 9)
    fan:set_drag(0)
  end,
  function(h) show(h, "changed") h.log("restored " .. tostring(h.save.restore("level"))) end,
  function(h) show(h, "after") end,
}"#;

#[test]
fn a_script_switches_a_volume_and_reads_it_back_after_a_save() {
    let (_temp, store) = store();
    let mut game = Game::start(&level(SWITCH), &store);
    let logs = game.steps(6);
    assert_eq!(
        logs,
        [
            "authored true 2,0,0 0",
            "staged false 0,5,0 1.5",
            "committed false 0,5,0 1.5",
            "saved 1",
            "changed true 9,9,9 0",
            "restored true",
            "after false 0,5,0 1.5",
        ]
    );
    assert!(game.runtime.flush_saves().is_empty());
    let saved = &store.load("default").unwrap().data["level"];
    assert_eq!(
        saved["objects"][0]["force_volumes"],
        serde_json::json!({"fan-volume": {"enabled": false, "force": [0.0, 5.0, 0.0], "drag": 1.5}})
    );
}

#[test]
fn out_of_range_values_raise_an_error_naming_the_range() {
    for (call, range) in [
        ("fan:set_force(2000000, 0, 0)", "-1000000 to 1000000"),
        ("fan:set_force(0, 0/0, 0)", "-1000000 to 1000000"),
        ("fan:set_drag(-1)", "0 to 1000"),
        ("fan:set_drag(1001)", "0 to 1000"),
    ] {
        let steps = format!(
            "local STEPS = {{ function(h) local fan = h.find(\"fan\"):component(\"ForceVolume\") {call} end }}"
        );
        let (_temp, store) = store();
        let mut game = Game::start(&level(&steps), &store);
        let error = game.step().unwrap_err();
        assert!(error.contains(range), "{call}: {error}");
    }
}

/// Saves at step 20, then switches the fan off and stops and moves the
/// crate, then restores at step 30.
const MID_PUSH: &str = r#"
local STEPS = {}
STEPS[20] = function(h) h.save.objects("level", { h.find("fan"), h.find("crate") }) end
STEPS[21] = function(h)
  h.find("fan"):component("ForceVolume"):set_enabled(false)
  h.find("crate"):component("RigidBody"):set_velocity({ 0, 0, 0 })
  h.find("crate"):set_transform({ translation = { -8, 5, 0 }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } })
end
STEPS[30] = function(h) h.save.restore("level") end
"#;

#[test]
fn a_save_and_restore_mid_push_carries_on_as_if_nothing_happened() {
    let (_first, saves) = store();
    let mut straight = Game::start(&level("local STEPS = {}"), &saves);
    let mut path = Vec::new();
    for _ in 0..60 {
        straight.steps(1);
        path.push(straight.crate_x());
    }
    // Pushed at 2 per second squared from rest.
    assert_eq!(path[59].1, 2.0 * 60.0 / 64.0);
    let (_second, saves) = store();
    let mut game = Game::start(&level(MID_PUSH), &saves);
    let mut restored = Vec::new();
    for _ in 0..60 {
        game.steps(1);
        restored.push(game.crate_x());
    }
    // The save reads step 20's start, the end of step 19; the restore puts
    // that back and steps on, so step 30 lands where step 20 did.
    assert_eq!(restored[29], path[19]);
    for k in 0..30 {
        assert_eq!(
            restored[29 + k],
            path[19 + k],
            "{k} steps after the restore"
        );
    }
    // In between, the crate was stopped and the fan was off.
    assert_eq!(restored[25].1, 0.0);
}

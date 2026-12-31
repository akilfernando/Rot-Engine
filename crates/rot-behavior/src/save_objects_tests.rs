//! `host.save.objects` and `host.save.restore`: objects saved, changed and
//! put back, spawns made again or removed, scripts' own tables, limits,
//! versions and a failed tick.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentScene, RuntimePrefab};
use rot_scene::{PropertyValue, RigidBodyType};
use rot_support::save_data::SaveStore;
use serde_json::json;

use crate::lua_component::save_objects::{MAX_SAVED_OBJECTS, OBJECTS_VERSION};
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::physics::tests::{box_object, rb_component};
use crate::{Engine, Limits, Runtime, SceneSession};

/// A script that keeps a count and saves it.
const COUNTER: &str = r#"
local count = 0
return {
  on_update = function() count = count + 1 end,
  on_save = function() return { count = count } end,
  on_load = function(_, _, data, h)
    count = data.count
    h.log(h.self.name .. " loaded " .. count)
  end,
  functions = { count = function() return count end },
}"#;

/// The driver runs `STEPS[n]` on its nth tick, with helpers to show state.
const DRIVER: &str = r#"
local function pose(x, y, z)
  return { translation = { x, y, z }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } }
end
local function show(h, name)
  local o = h.find(name)
  if not o then return name .. " gone" end
  local t = o.transform
  local line = string.format("%s %.9g %.9g %.9g r%.9g %s", name, t.translation[1],
    t.translation[2], t.translation[3], t.rotation[2], tostring(o.enabled))
  local body = o:component("RigidBody")
  if body then
    local v, w = body.velocity, body.angular_velocity
    line = line .. string.format(" v%.9g,%.9g,%.9g w%.9g", v[1], v[2], v[3], w[2])
  end
  return line
end
local function count(h, tag)
  return #h.find_all_with_tag(tag)
end
local step = 0
--STEPS--
return {
  properties = { marker = "prefab" },
  on_update = function(_, props, _, h)
    step = step + 1
    local act = STEPS[step]
    if act then act(h, props) end
  end,
}"#;

fn marker() -> RuntimePrefab {
    let mut prefab = empty_component_scene("marker");
    let mut root = simple_object("marker", None);
    root.tags = vec!["level".into()];
    prefab.objects.push(root);
    attach_file_script(
        &mut prefab,
        "marker",
        "marker-count",
        "counter",
        "Assets/Counter.lua",
        COUNTER,
        BTreeMap::new(),
    );
    RuntimePrefab::new("marker", prefab).unwrap()
}

/// A driver, a lamp and a rock with the `level` tag, a weightless crate
/// with the tag, and a sign without it.
fn level(steps: &str) -> ComponentScene {
    let mut scene = empty_component_scene("save-objects");
    let tagged = |mut object: rot_scene::component_scene::ObjectNode| {
        object.tags = vec!["level".into()];
        object
    };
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
    scene.objects.extend([
        simple_object("driver", None),
        tagged(simple_object("lamp", None)),
        tagged(simple_object("rock", None)),
        tagged(crate_box),
        simple_object("sign", None),
    ]);
    scene.objects[4].transform.translation = [9.0, 0.0, 0.0];
    attach_file_script(
        &mut scene,
        "driver",
        "driver-script",
        "driver",
        "Assets/Driver.lua",
        &DRIVER.replace("--STEPS--", steps),
        BTreeMap::from([(
            "marker".into(),
            PropertyValue::PrefabRef(Some("marker".into())),
        )]),
    );
    attach_file_script(
        &mut scene,
        "lamp",
        "lamp-count",
        "counter",
        "Assets/Counter.lua",
        COUNTER,
        BTreeMap::new(),
    );
    scene.runtime_prefabs.insert("marker".into(), marker());
    let mut bytes = Vec::new();
    scene.write_json(&mut bytes).unwrap();
    ComponentScene::read_json(bytes.as_slice()).unwrap()
}

struct Game {
    engine: Engine,
    runtime: Runtime,
}

fn start(scene: &ComponentScene, store: &SaveStore) -> Game {
    start_with(scene, store, Limits::default().fixed_dt)
}

fn start_with(scene: &ComponentScene, store: &SaveStore, fixed_dt: f64) -> Game {
    let mut engine = Engine::new(Limits {
        fixed_dt,
        ..Limits::default()
    })
    .unwrap();
    let session = SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    Game { engine, runtime }
}

impl Game {
    /// Step `count` ticks and return every tick's logs.
    fn step(&mut self, count: usize) -> Vec<String> {
        let mut logs = Vec::new();
        for _ in 0..count {
            if let Err(error) = self.engine.step(&mut self.runtime) {
                panic!("{error:?}");
            }
            logs.extend(self.logs());
        }
        logs
    }

    fn logs(&mut self) -> Vec<String> {
        self.runtime
            .take_script_logs()
            .into_iter()
            .map(|log| log.message)
            .collect()
    }

    fn saved(&self, store: &SaveStore, key: &str) -> serde_json::Value {
        assert!(self.runtime.flush_saves().is_empty());
        store.load("default").unwrap().data[key].clone()
    }
}

fn store() -> (tempfile::TempDir, SaveStore) {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Objects").unwrap();
    (temp, store)
}

/// Save, change everything and restore. A 1/64 s step keeps the crate's
/// positions exact in both the engine's f32 poses and the physics world's
/// f64 ones, so one step after the save and one step after the restore
/// land on the same bits.
const ROUND_TRIP: &str = r#"
local STEPS = {
  function(h) h.find("crate"):component("RigidBody"):set_velocity({ 1.5, 0.25, -2 })
              h.find("crate"):component("RigidBody"):set_angular_velocity({ 0, 0.75, 0 }) end,
  function(h) end,
  function(h)
    h.find("lamp"):set_transform({ translation = { 1, 2, 3 }, rotation = { 0, 0.5, 0 }, scale = { 2, 2, 2 } })
  end,
  function(h) h.log("saved " .. h.save.objects("level", { h.find("lamp"), h.find("crate") })) end,
  function(h)
    h.log("before " .. show(h, "lamp")) h.log("before " .. show(h, "crate"))
    h.find("lamp"):set_transform(pose(-4, 0, 0))
    h.find("lamp"):set_enabled(false)
    h.find("crate"):set_transform(pose(0, 0, 0))
    h.find("crate"):component("RigidBody"):set_velocity({ 0, 0, 0 })
    h.find("crate"):component("RigidBody"):set_angular_velocity({ 0, 0, 0 })
  end,
  function(h) h.log("changed " .. show(h, "lamp")) h.log("changed " .. show(h, "crate"))
              h.log("restored " .. tostring(h.save.restore("level"))) end,
  function(h) h.log("after " .. show(h, "lamp")) h.log("after " .. show(h, "crate")) end,
}"#;

#[test]
fn a_transform_a_switch_and_a_moving_body_come_back_exactly() {
    let (_temp, store) = store();
    let mut game = start_with(&level(ROUND_TRIP), &store, 1.0 / 64.0);
    let logs = game.step(7);
    let line = |prefix: &str, name: &str| {
        logs.iter()
            .find(|log| log.starts_with(&format!("{prefix} {name}")))
            .unwrap_or_else(|| panic!("{prefix} {name}: {logs:?}"))
            .split_once(' ')
            .unwrap()
            .1
            .to_owned()
    };
    assert!(logs.contains(&"saved 2".to_owned()), "{logs:?}");
    for name in ["lamp", "crate"] {
        assert_ne!(line("before", name), line("changed", name), "{name}");
        assert_eq!(line("before", name), line("after", name), "{name}");
    }
    assert_eq!(line("before", "lamp"), "lamp 1 2 3 r0.5 true");
    assert!(
        line("before", "crate").ends_with("v1.5,0.25,-2 w0.75"),
        "{logs:?}"
    );
    // on_load ran on the lamp's counter the tick after the restore.
    assert!(logs.contains(&"lamp loaded 3".to_owned()), "{logs:?}");
    let saved = game.saved(&store, "level");
    assert_eq!(saved["format"], json!("rot-objects"));
    assert_eq!(saved["version"], json!(1), "a list without part objects");
    assert_eq!(
        saved["objects"][0],
        json!({
            "id": "lamp", "enabled": true,
            "position": [1.0, 2.0, 3.0], "rotation": [0.0, 0.5, 0.0], "scale": [2.0, 2.0, 2.0],
            "scripts": { "Counter": { "count": 3 } },
        })
    );
    assert_eq!(saved["objects"][1]["velocity"], json!([1.5, 0.25, -2.0]));
    assert_eq!(saved["objects"][1]["spin"], json!([0.0, 0.75, 0.0]));
}

/// The same save, change and restore twice from the start, with physics
/// running, agrees to the last bit, and the save is the same bytes.
#[test]
fn two_runs_of_save_change_and_restore_agree_exactly() {
    const RUN: &str = r#"
local STEPS = {
  function(h) h.find("crate"):component("RigidBody"):set_velocity({ 0.5, 1, 0 })
              h.find("crate"):component("RigidBody"):set_angular_velocity({ 0.2, 0.4, 0 }) end,
  function(h, props) h.spawn(props.marker, pose(1, 0, 0)) end,
  function(h) h.log("saved " .. h.save.objects("level", "level")) end,
  function(h)
    h.find("crate"):component("RigidBody"):set_velocity({ -3, 0, 0 })
    for _, o in ipairs(h.find_all_with_tag("level")) do
      if o.name == "marker" then h.destroy(o) end
    end
  end,
  function(h) h.save.restore("level") end,
  function(h) end,
  function(h) h.log(show(h, "crate")) h.log(show(h, "lamp")) h.log("tagged " .. count(h, "level")) end,
}"#;
    let run = || {
        let (_temp, store) = store();
        let mut game = start(&level(RUN), &store);
        let logs = game.step(7);
        let state = game.runtime.component_transforms().unwrap().to_vec();
        let bytes = serde_json::to_vec(&game.saved(&store, "level")).unwrap();
        (logs, state, bytes)
    };
    let (first, second) = (run(), run());
    assert!(first.0.contains(&"saved 4".to_owned()), "{:?}", first.0);
    assert_eq!(first.0, second.0);
    assert_eq!(first.1, second.1);
    assert_eq!(first.2, second.2);
}

/// A spawned marker destroyed after the save comes back; one spawned
/// after the save goes; the rock destroyed before the save stays gone.
#[test]
fn spawns_come_back_or_go_and_destroyed_objects_stay_gone() {
    const SPAWNS: &str = r#"
local STEPS = {
  function(h, props) h.destroy(h.find("rock")) h.spawn(props.marker, pose(2, 0, 0)) end,
  function(h) end,
  function(h) h.log("saved " .. h.save.objects("level", "level")) end,
  function(h, props)
    for _, o in ipairs(h.find_all_with_tag("level")) do
      if o.name == "marker" then h.destroy(o) end
    end
    h.spawn(props.marker, pose(7, 0, 0))
  end,
  function(h) h.log("before restore " .. count(h, "level")) h.save.restore("level") end,
  function(h)
    local xs = {}
    for _, o in ipairs(h.find_all_with_tag("level")) do
      if o.name == "marker" then xs[#xs + 1] = o.transform.translation[1] end
    end
    h.log("markers " .. table.concat(xs, ","))
    h.log(show(h, "rock"))
  end,
}"#;
    let (_temp, store) = store();
    let mut game = start(&level(SPAWNS), &store);
    let logs = game.step(6);
    // lamp, rock (destroyed), crate and the marker.
    assert!(logs.contains(&"saved 4".to_owned()), "{logs:?}");
    // The marker at 7 replaced the one at 2.
    assert!(logs.contains(&"before restore 3".to_owned()), "{logs:?}");
    assert!(logs.contains(&"markers 2.0".to_owned()), "{logs:?}");
    assert!(logs.contains(&"rock gone".to_owned()), "{logs:?}");
    // The respawned marker's counter got its saved count.
    assert!(logs.contains(&"marker loaded 1".to_owned()), "{logs:?}");
    let saved = game.saved(&store, "level");
    assert_eq!(saved["tag"], json!("level"));
    assert_eq!(
        saved["objects"][1],
        json!({ "id": "rock", "destroyed": true })
    );
    assert_eq!(saved["objects"][3]["prefab"], json!("marker"));
    assert_eq!(saved["objects"][3]["position"], json!([2.0, 0.0, 0.0]));
}

/// A rock that is in the scene again (a restart) is destroyed by a save
/// that holds it destroyed.
#[test]
fn an_object_saved_destroyed_is_destroyed_on_restore() {
    const SAVE: &str = r#"
local rock
local STEPS = {
  function(h) rock = h.find("rock") h.destroy(rock) end,
  function(h) h.save.objects("level", { h.find("lamp"), rock }) end,
}"#;
    const LOAD: &str = r#"
local STEPS = {
  function(h) h.log(show(h, "rock")) h.save.restore("level") end,
  function(h) h.log(show(h, "rock")) end,
}"#;
    let (_temp, store) = store();
    let mut game = start(&level(SAVE), &store);
    game.step(2);
    assert!(game.runtime.flush_saves().is_empty());
    let mut again = start(&level(LOAD), &store);
    let rock: Vec<_> = again
        .step(2)
        .into_iter()
        .filter(|log| log.starts_with("rock"))
        .collect();
    assert_eq!(rock, ["rock 0 0 0 r0 true", "rock gone"]);
}

#[test]
fn a_tag_save_holds_every_tagged_object_and_leaves_the_others() {
    const TAG: &str = r#"
local STEPS = {
  function(h) h.save.objects("level", "level") end,
  function(h)
    h.find("sign"):set_transform(pose(-1, 0, 0))
    h.find("lamp"):set_transform(pose(-2, 0, 0))
  end,
  function(h) h.save.restore("level") end,
  function(h) h.log(show(h, "sign")) h.log(show(h, "lamp")) end,
}"#;
    let (_temp, store) = store();
    let mut game = start(&level(TAG), &store);
    let logs = game.step(4);
    assert_eq!(
        logs,
        ["lamp loaded 0", "sign -1 0 0 r0 true", "lamp 0 0 0 r0 true"]
    );
    let saved = game.saved(&store, "level");
    let ids: Vec<_> = saved["objects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|object| object["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["lamp", "rock", "crate"]);
}

/// Each refusal leaves the slot without the key.
fn refused(steps: &str) -> String {
    let (_temp, store) = store();
    let scene = level(steps);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session = SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(runtime.flush_saves().is_empty());
    assert!(
        !store.load("default").unwrap().data.contains_key("level"),
        "{steps}"
    );
    error.message.to_string()
}

#[test]
fn on_save_tables_follow_the_save_value_rules_and_name_the_type() {
    let mut scene =
        level("local STEPS = { function(h) h.save.objects('level', { h.find('lamp') }) end }");
    // The lamp's counter returns a function inside its table.
    if let Some(file) = scene.script_files.get_mut("counter") {
        file.text = file.text.replace(
            "return { count = count }",
            "return { count = count, next = function() end }",
        );
    }
    let (_temp, store) = store();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session = SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error
            .message
            .contains("on_save of Counter on \"lamp\": Save values must be booleans, finite numbers, UTF-8 strings or plain tables, not a function"),
        "{error:?}"
    );
    assert!(!store.load("default").unwrap().data.contains_key("level"));
}

#[test]
fn the_object_and_size_limits_are_refused_and_nothing_is_written() {
    let too_many = refused(&format!(
        "local STEPS = {{ function(h) local list = {{}} for i = 1, {} do list[i] = h.find('lamp') end h.save.objects('level', list) end }}",
        MAX_SAVED_OBJECTS + 1
    ));
    assert!(
        too_many.contains("host.save.objects: 10001 objects; a call saves at most 10000"),
        "{too_many}"
    );
    let mut scene =
        level("local STEPS = { function(h) h.save.objects('level', { h.find('lamp') }) end }");
    if let Some(file) = scene.script_files.get_mut("counter") {
        file.text = file.text.replace(
            "return { count = count }",
            "return { text = string.rep('x', 5 * 1024 * 1024) }",
        );
    }
    let (_temp, store) = store();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session = SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error.message.contains("bytes; a call saves at most 4 MiB"),
        "{error:?}"
    );
    assert!(runtime.flush_saves().is_empty());
    assert!(!store.load("default").unwrap().data.contains_key("level"));
}

#[test]
fn a_failed_tick_leaves_the_slot_and_the_scene_as_they_were() {
    const FAIL: &str = r#"
local STEPS = {
  function(h) h.save.objects("level", "level") end,
  function(h) h.find("lamp"):set_transform(pose(5, 0, 0)) end,
  function(h, props)
    h.save.objects("level", { h.find("lamp") })
    h.save.restore("level")
    h.spawn(props.marker, pose(3, 0, 0))
    error("this tick fails")
  end,
}"#;
    let (_temp, store) = store();
    let mut game = start(&level(FAIL), &store);
    game.step(2);
    let saved = game.saved(&store, "level");
    let scene = game.runtime.component_scene().unwrap().clone();
    let transforms = game.runtime.component_transforms().unwrap().to_vec();
    assert!(game.engine.step(&mut game.runtime).is_err());
    assert!(game.runtime.flush_saves().is_empty());
    assert_eq!(store.load("default").unwrap().data["level"], saved);
    assert_eq!(game.runtime.component_scene().unwrap(), &scene);
    assert_eq!(game.runtime.component_transforms().unwrap(), transforms);
}

#[test]
fn a_damaged_or_newer_saved_form_is_refused_and_changes_nothing() {
    for (value, expected) in [
        (
            json!({ "format": "rot-objects", "version": OBJECTS_VERSION + 1, "objects": [] }),
            "host.save.restore: \"level\": it was saved by a newer version (3); this game reads 2",
        ),
        (
            json!({ "format": "rot-objects", "version": 1, "objects": [{ "id": "lamp" }] }),
            "it is damaged: an entry needs position, rotation and scale",
        ),
        (
            json!({ "format": "rot-objects", "version": 1, "objects": [{ "id": "lamp", "colour": 1 }] }),
            "it is damaged: unknown field \"colour\"",
        ),
        (json!({ "count": 3 }), "it is not a saved object list"),
        (
            json!({ "format": "rot-objects", "version": 1, "objects": [{ "id": "lamp",
              "position": [0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1], "enabled": true }] }),
            "position is not three numbers",
        ),
    ] {
        let (_temp, store) = store();
        let data = [("level".to_owned(), value.clone())].into_iter().collect();
        store.write("default", &Default::default(), &data).unwrap();
        let scene = level(
            "local STEPS = { function(h) h.find('lamp'):set_enabled(false) h.save.restore('level') end }",
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let session =
            SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
        let mut runtime = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        let before = runtime.component_scene().unwrap().clone();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(expected), "{expected}: {error:?}");
        assert_eq!(runtime.component_scene().unwrap(), &before);
        assert!(runtime.flush_saves().is_empty());
        assert_eq!(store.load("default").unwrap().data["level"], value);
    }
}

#[test]
fn restore_without_a_save_returns_false_and_a_missing_object_is_named() {
    const STEPS: &str = r#"
local STEPS = {
  function(h) h.log("restored " .. tostring(h.save.restore("level"))) end,
}"#;
    let (_temp, store) = store();
    let mut game = start(&level(STEPS), &store);
    assert_eq!(game.step(1), ["restored false"]);
    // A save naming an object the level no longer has warns and goes on.
    let data = [(
        "level".to_owned(),
        json!({ "format": "rot-objects", "version": 1, "objects": [
            { "id": "gone", "position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1], "enabled": true }
        ] }),
    )]
    .into_iter()
    .collect();
    store.write("default", &Default::default(), &data).unwrap();
    let mut game = start(&level(STEPS), &store);
    assert_eq!(
        game.step(1),
        [
            "host.save.restore: saved object \"gone\" is not in this scene",
            "restored true"
        ]
    );
}

/// A static post, a Dynamic bob hung 2 m below it on a Ball joint, a
/// plain child of the bob 1 m to its side, a floor and a Dynamic crate
/// resting 3 m above it, with the driver running `steps`.
fn rig(steps: &str) -> ComponentScene {
    use rot_scene::component_scene::{ComponentInstance, JointKind};
    let mut scene = crate::physics::tests::base_scene();
    scene.id = "save-rig".into();
    let mut bob = box_object(
        "bob",
        [0.0, 3.0, 0.0],
        [0.25; 3],
        Some(rb_component("bob-rb", RigidBodyType::Dynamic)),
    );
    bob.components.push(ComponentInstance {
        id: "bob-joint".into(),
        enabled: true,
        kind: Component::Joint {
            kind: JointKind::Ball,
            connected_body: Some("post".into()),
            anchor: [0.0, 2.0, 0.0],
            connected_anchor: [0.0; 3],
            axis: [0.0, 0.0, 1.0],
            limits: None,
            rest_length: 0.0,
            stiffness: 0.0,
            damping: 0.0,
            collide_connected: false,
            motor: None,
            break_force: None,
            break_torque: None,
        },
    });
    let mut side = simple_object("side", Some("bob"));
    side.transform.translation = [1.0, 0.0, 0.0];
    scene.objects.extend([
        simple_object("driver", None),
        box_object(
            "post",
            [0.0, 5.0, 0.0],
            [0.1; 3],
            Some(rb_component("post-rb", RigidBodyType::Static)),
        ),
        bob,
        side,
        box_object("floor", [20.0, -0.5, 0.0], [5.0, 0.5, 5.0], None),
        box_object(
            "crate",
            [20.0, 3.0, 0.0],
            [0.5; 3],
            Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
        ),
    ]);
    attach_file_script(
        &mut scene,
        "driver",
        "driver-script",
        "driver",
        "Assets/Driver.lua",
        &DRIVER.replace("--STEPS--", steps),
        BTreeMap::new(),
    );
    scene
}

fn world_position(runtime: &Runtime, id: &str) -> glam::DVec3 {
    let scene = runtime.component_scene().unwrap();
    let index = scene.objects.iter().position(|o| o.id == id).unwrap();
    runtime.world_matrices().unwrap()[index].w_axis.truncate()
}

/// The bob is saved swinging, thrown far from the post, and restored:
/// the joint holds it 2 m from the post and its child keeps its side.
/// The crate saved in the air is restored after it has landed and gone
/// to sleep, and falls again.
#[test]
fn joints_children_and_sleeping_bodies_work_after_a_restore() {
    const STEPS: &str = r#"
local STEPS = {
  [1] = function(h) h.find("bob"):component("RigidBody"):set_velocity({ 3, 0, 0 }) end,
  [10] = function(h) h.save.objects("rig", { h.find("bob"), h.find("crate") }) end,
  [300] = function(h) h.find("bob"):set_transform(pose(0, -6, 4)) end,
  [301] = function(h) h.save.restore("rig") end,
}"#;
    let (_temp, store) = store();
    let mut game = start(&rig(STEPS), &store);
    game.step(299);
    let rested = world_position(&game.runtime, "crate");
    assert!((rested.y - 0.5).abs() < 0.05, "the crate landed: {rested}");
    game.step(1);
    let thrown =
        world_position(&game.runtime, "bob").distance(world_position(&game.runtime, "post"));
    assert!(thrown > 4.0, "{thrown}");
    game.step(1);
    let saved = game.saved(&store, "rig");
    let height = saved["objects"][1]["position"][1].as_f64().unwrap();
    assert!(height > 2.5, "saved in the air at {height}");
    // Just after the restore the crate is back up and falling.
    let back = world_position(&game.runtime, "crate");
    assert!((back.y - height).abs() < 0.05, "{back}");
    game.step(20);
    let fallen = world_position(&game.runtime, "crate");
    assert!(
        fallen.y < back.y - 0.1,
        "woken and falling: {back} then {fallen}"
    );
    for _ in 0..120 {
        game.step(1);
        let bob = world_position(&game.runtime, "bob");
        let post = world_position(&game.runtime, "post");
        let side = world_position(&game.runtime, "side");
        assert!(
            (bob.distance(post) - 2.0).abs() < 0.05,
            "the joint holds: {}",
            bob.distance(post)
        );
        assert!(
            (side.distance(bob) - 1.0).abs() < 1e-4,
            "the child keeps its side"
        );
    }
}

/// A child saved without its parent comes back to its local pose under
/// wherever the parent is now.
#[test]
fn a_child_saved_without_its_parent_keeps_its_local_pose() {
    const STEPS: &str = r#"
local STEPS = {
  function(h) h.save.objects("child", { h.find("side") }) end,
  function(h) h.find("side"):set_transform(pose(0, 0, 3)) end,
  function(h) h.save.restore("child") end,
}"#;
    let (_temp, store) = store();
    let mut game = start(&rig(STEPS), &store);
    game.step(3);
    let scene = game.runtime.component_scene().unwrap();
    let index = scene.objects.iter().position(|o| o.id == "side").unwrap();
    assert_eq!(
        game.runtime.component_transforms().unwrap()[index].translation,
        [1.0, 0.0, 0.0]
    );
    let bob = world_position(&game.runtime, "bob");
    assert!((world_position(&game.runtime, "side").distance(bob) - 1.0).abs() < 1e-4);
}

/// Save and restore 1,000 tagged Dynamic boxes, each with a counting
/// script: the save's size and the time of the save tick, the restore
/// tick and the tick that hands out `on_load`, beside a plain tick.
#[test]
#[ignore = "release timing; run once with --release -- --ignored --nocapture"]
fn bench_save_and_restore_1000_objects() {
    const STEPS: &str = r#"
local STEPS = {
  [3] = function(h) h.save.objects("level", "level") end,
  [5] = function(h) h.save.restore("level") end,
}"#;
    let mut scene = crate::physics::tests::base_scene();
    scene.id = "save-bench".into();
    scene.objects.push(simple_object("driver", None));
    for i in 0..1_000 {
        let mut object = box_object(
            &format!("box-{i:04}"),
            [(i % 40) as f32 * 2.0, 10.0 + (i / 40) as f32 * 2.0, 0.0],
            [0.4; 3],
            Some(rb_component(
                &format!("box-{i:04}-rb"),
                RigidBodyType::Dynamic,
            )),
        );
        object.tags = vec!["level".into()];
        scene.objects.push(object);
    }
    attach_file_script(
        &mut scene,
        "driver",
        "driver-script",
        "driver",
        "Assets/Driver.lua",
        &DRIVER.replace("--STEPS--", STEPS),
        BTreeMap::new(),
    );
    for i in 0..1_000 {
        attach_file_script(
            &mut scene,
            &format!("box-{i:04}"),
            &format!("box-{i:04}-count"),
            "counter",
            "Assets/Counter.lua",
            COUNTER,
            BTreeMap::new(),
        );
    }
    let (_temp, store) = store();
    let mut game = start(&scene, &store);
    let mut times = Vec::new();
    for _ in 0..6 {
        let started = std::time::Instant::now();
        game.engine.step(&mut game.runtime).unwrap();
        times.push(started.elapsed());
        game.logs();
    }
    let bytes = serde_json::to_vec(&game.saved(&store, "level"))
        .unwrap()
        .len();
    println!(
        "1,000 objects: {bytes} bytes; plain tick {:?}, save tick {:?}, restore tick {:?}, on_load tick {:?}",
        times[1], times[2], times[4], times[5]
    );
}

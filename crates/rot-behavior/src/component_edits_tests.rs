//! Components scripts add to and remove from objects in Play: what each
//! kind does once added, what is refused, and what the rest of the scene
//! keeps while it happens.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, ObjectNode, PrefabSource,
    RuntimePrefab,
};
use rot_scene::{PropertyValue, RigidBodyType, Transform};
use rot_support::save_data::SaveStore;
use serde_json::json;

use crate::component_changes::MAX_ADDS_PER_TICK;
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::physics::tests::{box_object, rb_component};
use crate::{Engine, Limits, Runtime, SceneSession};

/// Runs `STEPS[n]` on its nth tick; `each` runs on every tick when set.
const DRIVER: &str = r#"
local function pose(x, y, z)
  return { translation = { x, y, z }, rotation = { 0, 0, 0 }, scale = { 1, 1, 1 } }
end
local kept = {}
local each
local step = 0
--STEPS--
return {
  properties = { prefab = "prefab" },
  on_update = function(_, props, _, h)
    step = step + 1
    if each then each(h, step) end
    local act = STEPS and STEPS[step]
    if act then act(h, props) end
  end,
}"#;

struct Game {
    engine: Engine,
    runtime: Runtime,
}

fn part(value: serde_json::Value) -> ComponentInstance {
    serde_json::from_value(value).unwrap()
}

fn holding(id: &str, components: Vec<ComponentInstance>) -> ObjectNode {
    ObjectNode {
        components,
        ..simple_object(id, None)
    }
}

/// A driver running `steps`, an empty `lamp` and the given objects.
fn stage(steps: &str, objects: Vec<ObjectNode>) -> ComponentScene {
    let mut scene = empty_component_scene("component-edits");
    scene
        .objects
        .extend([simple_object("driver", None), simple_object("lamp", None)]);
    scene.objects.extend(objects);
    attach_file_script(
        &mut scene,
        "driver",
        "driver-script",
        "driver",
        "Assets/Driver.lua",
        &DRIVER.replace("--STEPS--", steps),
        BTreeMap::from([("prefab".into(), PropertyValue::PrefabRef(None))]),
    );
    scene
}

fn listen(scene: &mut ComponentScene, object: &str) {
    attach_file_script(
        scene,
        object,
        &format!("{object}-listener"),
        "listener",
        "Assets/Listener.lua",
        r#"return {
  on_collision_enter = function(_, _, other, h) h.log(h.self.name .. " enter " .. other.name) end,
  on_collision_exit = function(_, _, other, h) h.log(h.self.name .. " exit " .. other.name) end,
  on_trigger_enter = function(_, _, other, h) h.log(h.self.name .. " in " .. other.name) end,
  on_trigger_exit = function(_, _, other, h) h.log(h.self.name .. " out " .. other.name) end,
}"#,
        BTreeMap::new(),
    );
}

fn start(scene: &ComponentScene) -> Game {
    scene.validate().unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine.reset_component(scene, 0).unwrap();
    Game { engine, runtime }
}

impl Game {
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

    fn object(&self, id: &str) -> &ObjectNode {
        let scene = self.runtime.component_scene().unwrap();
        scene.objects.iter().find(|o| o.id == id).unwrap()
    }

    fn component_ids(&self, id: &str) -> Vec<&str> {
        let object = self.object(id);
        object.components.iter().map(|c| c.id.as_str()).collect()
    }

    fn at(&self, id: &str) -> [f64; 3] {
        self.runtime.object_world_position(id).unwrap()
    }

    fn velocity(&self, body: &str) -> [f32; 3] {
        let world = self.runtime.component_world.as_ref().unwrap();
        let physics = world.physics.as_ref().unwrap().borrow();
        physics.component_velocities(body).unwrap().0
    }
}

fn floor() -> ObjectNode {
    box_object("floor", [0.0, -0.5, 0.0], [5.0, 0.5, 5.0], None)
}

fn body_box(id: &str, at: [f32; 3]) -> ObjectNode {
    let body = rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic);
    box_object(id, at, [0.5; 3], Some(body))
}

// Adding

#[test]
fn an_added_light_shines_from_the_next_tick_and_its_handle_works() {
    let mut game = start(&stage(
        r#"
STEPS = {
  function(h)
    local lamp = h.find("lamp")
    kept.light = lamp:add_component("Light", {
      color = { 1, 0.5, 0 }, intensity = 3, kind = { type = "point", range = 4 },
    })
    h.log("found " .. tostring(lamp:component("Light")))
    h.log(select(2, pcall(function() return kept.light.color end)))
  end,
  function(h)
    h.log("intensity " .. kept.light.intensity)
    h.log("found " .. tostring(h.find("lamp"):component("Light") ~= nil))
    kept.light:set_intensity(5)
  end,
}"#,
        vec![],
    ));
    let logs = game.step(1);
    assert_eq!(logs[0], "found nil");
    assert!(
        logs[1].contains("this Light was added in this tick; it can be used from the next one"),
        "{logs:?}"
    );
    assert_eq!(game.component_ids("lamp"), ["rot-added-1"]);
    let lit = |game: &Game| {
        let lighting = game.runtime.draw_frame().hierarchy().unwrap().lighting();
        let light = lighting.light("rot-added-1").unwrap();
        (light.color, light.intensity)
    };
    assert_eq!(lit(&game), ([1.0, 0.5, 0.0], 3.0));
    assert_eq!(game.step(1), ["intensity 3.0", "found true"]);
    assert_eq!(lit(&game), ([1.0, 0.5, 0.0], 5.0));
}

#[test]
fn an_added_collider_blocks_and_an_added_body_falls() {
    let scene = stage(
        r#"
STEPS = {
  function(h)
    h.find("ledge"):add_component("Collider", {
      shape = { type = "box", half_extents = { 2, 0.5, 2 } }, friction = 0.9,
    })
    h.find("rock"):add_component("RigidBody", { mass = 3 })
  end,
}"#,
        vec![
            ObjectNode {
                transform: rot_scene::Transform {
                    translation: [0.0, 2.0, 0.0],
                    ..Default::default()
                },
                ..simple_object("ledge", None)
            },
            box_object("rock", [0.0, 5.0, 0.0], [0.5; 3], None),
            box_object("still", [9.0, 5.0, 0.0], [0.5; 3], None),
        ],
    );
    let mut game = start(&scene);
    game.step(180);
    assert!(
        (game.at("rock")[1] - 3.0).abs() < 0.05,
        "{:?}",
        game.at("rock")
    );
    assert_eq!(game.at("still"), [9.0, 5.0, 0.0]);

    // Without the ledge's Collider the rock falls past it.
    let mut bare = scene.clone();
    bare.objects.retain(|object| object.id != "driver");
    let steps = "STEPS = { function(h) h.find('rock'):add_component('RigidBody') end }";
    let driver = stage(steps, vec![]);
    bare.objects.insert(0, driver.objects[0].clone());
    bare.script_files = driver.script_files;
    let mut game = start(&bare);
    game.step(180);
    assert!(game.at("rock")[1] < 0.0);
}

#[test]
fn an_added_source_plays_and_a_removed_one_stops() {
    let scene = stage(
        r#"
STEPS = {
  function(h)
    kept.hum = h.find("lamp"):add_component("AudioSource", {
      clip = "hum", looping = true, volume = 0.5, spatial_blend = 1,
    })
  end,
  function(h) h.log("playing " .. tostring(kept.hum.is_playing)) end,
  function(h) kept.hum:remove() end,
}"#,
        vec![holding(
            "radio",
            vec![part(
                json!({"id": "radio-hum", "enabled": true, "type": "audio_source",
                "clip": "hum", "looping": true}),
            )],
        )],
    );
    let mut game = start(&scene);
    game.step(1);
    let sounds = game.runtime.audio_source_snapshots();
    assert!(sounds["rot-added-1"].playing && sounds["rot-added-1"].looping);
    assert_eq!(sounds["rot-added-1"].volume, 0.5);
    let emitters = |game: &Game| {
        let audio = game.runtime.draw_frame().audio().unwrap();
        audio.emitters.keys().cloned().collect::<Vec<_>>()
    };
    assert_eq!(emitters(&game), ["radio-hum", "rot-added-1"]);
    assert_eq!(game.step(1), ["playing true"]);
    // The player keeps a voice for each source in this table and stops the
    // others.
    let sources = |game: &Game| {
        let sounds = game.runtime.audio_source_snapshots();
        sounds.keys().cloned().collect::<Vec<_>>()
    };
    assert_eq!(sources(&game), ["radio-hum", "rot-added-1"]);
    game.step(1);
    assert_eq!(sources(&game), ["radio-hum"]);
    assert_eq!(emitters(&game), ["radio-hum"]);
    assert!(game.runtime.audio_source_snapshots()["radio-hum"].playing);
}

#[test]
fn added_meshes_sprites_decals_and_effects_are_drawn() {
    let mut game = start(&stage(
        r#"
STEPS = {
  function(h)
    h.find("mesh"):add_component("MeshRenderer", { geometry = { type = "primitive", shape = "sphere" }, tint = { 1, 0, 0, 1 } })
    h.find("sprite"):add_component("SpriteRenderer", { sorting_order = 2 })
    h.find("decal"):add_component("Decal", { size = { 2, 2, 2 } })
    h.find("sparks"):add_component("ParticleSystem", { emission_rate = 200 })
    h.find("rope"):add_component("LineRenderer", { points = { { 0, 0, 0 }, { 0, 1, 0 } } })
    kept.trail = h.find("tail"):add_component("TrailRenderer", { time = 1 })
  end,
}
each = function(h, step)
  h.find("tail"):set_transform(pose(step, 0, 0))
  if step ~= 12 then return end
  h.find("mesh"):remove_component("MeshRenderer")
  h.find("sprite"):remove_component("SpriteRenderer")
  h.find("decal"):remove_component("Decal")
  h.find("sparks"):remove_component("ParticleSystem")
  h.find("rope"):remove_component("LineRenderer")
  kept.trail:remove()
end
"#,
        ["mesh", "sprite", "decal", "sparks", "rope", "tail"]
            .map(|id| simple_object(id, None))
            .into(),
    ));
    let drawn = |game: &Game| {
        let mut ids: Vec<_> = game
            .runtime
            .draw_frame()
            .scene()
            .objects
            .iter()
            .map(|object| object.id.clone())
            .collect();
        ids.sort();
        ids
    };
    assert!(drawn(&game).is_empty());
    game.step(10);
    let owners: Vec<_> = {
        let particles = game.runtime.draw_frame().particles().unwrap();
        let owners = particles
            .systems
            .iter()
            .filter(|system| system.count > 0 || system.trail.is_some());
        owners
            .filter_map(|system| system.owner_id.as_deref().map(str::to_owned))
            .collect()
    };
    assert_eq!(drawn(&game), ["decal", "mesh", "sprite"]);
    for effect in ["rope", "sparks", "tail"] {
        assert!(owners.iter().any(|owner| owner == effect), "{owners:?}");
    }
    let mesh = &game.object("mesh").components[0].kind;
    assert!(matches!(mesh, Component::MeshRenderer { tint, .. } if *tint == [1.0, 0.0, 0.0, 1.0]));
    game.step(2);
    assert!(drawn(&game).is_empty());
    let left = game.runtime.draw_frame().particles();
    assert!(left.is_none_or(|frame| frame.systems.is_empty()));
}

#[test]
fn an_added_force_volume_look_at_and_obstacle_work() {
    let mut drifting = body_box("drifter", [0.0, 5.0, 0.0]);
    if let Component::RigidBody { gravity_scale, .. } = &mut drifting.components[2].kind {
        *gravity_scale = 0.0;
    }
    let mut game = start(&stage(
        r#"
local function length(h) return h.nav.path({ -3, 0, 3 }, { 3, 0, 3 }).length end
STEPS = {
  function(h)
    h.log(string.format("straight %.1f", length(h)))
    h.find("wind"):add_component("ForceVolume", { size = { 20, 20, 20 }, force = { 4, 0, 0 } })
    h.find("eye"):add_component("LookAt", { target = h.find("drifter") })
    h.find("block"):add_component("NavObstacle", { size = { 1, 2, 4 }, center = { 0, 1, 0 } })
  end,
  function(h) h.log("round " .. tostring(length(h) > 6.5)) end,
}"#,
        vec![
            floor(),
            drifting,
            simple_object("wind", None),
            simple_object("eye", None),
            ObjectNode {
                transform: rot_scene::Transform {
                    translation: [0.0, 0.0, 3.0],
                    ..Default::default()
                },
                ..simple_object("block", None)
            },
        ],
    ));
    assert_eq!(game.step(30), ["straight 6.0", "round true"]);
    assert!(game.at("drifter")[0] > 0.1, "{:?}", game.at("drifter"));
    // The eye pitches up at the drifter above it.
    let eye = game.runtime.component_scene().unwrap();
    let eye = eye.objects.iter().position(|o| o.id == "eye").unwrap();
    let rotation = game.runtime.component_transforms().unwrap()[eye].rotation;
    assert!(rotation[0].abs() > 0.5, "{rotation:?}");
}

#[test]
fn refused_adds_name_the_rule_and_change_nothing() {
    let cases = [
        (
            r#"lamp:add_component("Lamp")"#,
            "no component is named \"Lamp\"; a script can use AudioSource, Collider",
        ),
        (
            r#"lamp:add_component("Script")"#,
            "a Script cannot be added in Play; spawn a prefab that has one",
        ),
        (
            r#"lamp:add_component("NetSync")"#,
            "a NetSync cannot be added in Play",
        ),
        (
            r#"lamp:add_component("UiText")"#,
            "a UiText cannot be added in Play",
        ),
        (
            r#"lamp:add_component("Light", { colour = { 1, 1, 1 } })"#,
            "Light has no field \"colour\"; it takes affects_layers, color, cookie, intensity, kind, light_shafts, enabled",
        ),
        (
            r#"lamp:add_component("Light", { "red" })"#,
            "Light fields need names",
        ),
        (
            r#"lamp:add_component("Light", { intensity = "high" })"#,
            "Light field \"intensity\": invalid type: string \"high\"",
        ),
        (
            r#"lamp:add_component("Light", { intensity = 0 / 0 })"#,
            "Light field \"intensity\" needs finite numbers",
        ),
        (
            r#"lamp:add_component("Light", { color = { 1, 1, 1 / 0 } })"#,
            "Light field \"color\" needs finite numbers",
        ),
        (
            r#"lamp:add_component("Light", { intensity = 99, color = { 1, 1, 1 } })"#,
            "Light field \"intensity\": ",
        ),
        (
            r#"lamp:add_component("Light", { color = { 1, 1 } })"#,
            "Light field \"color\": ",
        ),
        (
            r#"lamp:add_component("Light", { color = { 1, x = 2 } })"#,
            "Light field \"color\" mixes a list with names",
        ),
        (
            r#"lamp:add_component("Light", { intensity = print or function() end })"#,
            "Light field \"intensity\" takes numbers",
        ),
        (
            r#"lamp:add_component("RigidBody", { mass = 0 })"#,
            "RigidBody field \"mass\": ",
        ),
        (
            r#"h.find("rock"):add_component("RigidBody")"#,
            "RigidBody: object rock cannot have more than one RigidBody component",
        ),
        (
            r#"lamp:add_component("MeshRenderer", { geometry = { type = "imported", asset = "statue" } })"#,
            "MeshRenderer field \"geometry\": mesh \"statue\" is not loaded",
        ),
        (
            r#"lamp:add_component("MeshRenderer", { material = "gold" })"#,
            "MeshRenderer field \"material\": \"gold\" is not a material in this game",
        ),
        (
            r#"lamp:add_component("SpriteRenderer", { texture = "logo" })"#,
            "SpriteRenderer field \"texture\": texture \"logo\"",
        ),
        (
            r#"lamp:add_component("AudioSource", { clip = "bang" })"#,
            "AudioSource field \"clip\": sound \"bang\"",
        ),
        (
            r#"lamp:add_component("Collider", { material = "ice" })"#,
            "Collider field \"material\": Physics Material \"ice\" is not loaded",
        ),
        (
            r#"lamp:add_component("LookAt", { target = "nobody" })"#,
            "LookAt field \"target\": ",
        ),
        (
            r#"lamp:add_component("LookAt", { target = kept.light or lamp:component("Light") or h.find("rock"):component("Collider") })"#,
            "LookAt field \"target\" takes values and Objects, not other handles",
        ),
        (
            r#"h.find("squashed"):add_component("Collider", { shape = { type = "sphere", radius = 1 } })"#,
            "Collider",
        ),
        (
            r#"lamp:remove_component("Light")"#,
            "remove_component: object lamp has no Light",
        ),
        (
            r#"h.find("rock"):remove_component("RigidBody", 2)"#,
            "object rock has no RigidBody number 2",
        ),
        (
            r#"h.find("rock"):remove_component("RigidBody", 0)"#,
            "remove_component counts components from 1",
        ),
        (
            r#"h.find("rock"):remove_component("RigidBody", "other")"#,
            "object rock has no RigidBody with the ID \"other\"",
        ),
        (
            r#"h.self:remove_component("Script")"#,
            "a Script cannot be removed in Play; disable or destroy its object",
        ),
        (
            r#"h.find("car"):remove_component("RigidBody")"#,
            "needs a Dynamic Rigid Body",
        ),
    ];
    let calls: String = cases
        .iter()
        .map(|(call, _)| format!("    h.log(select(2, pcall(function() local _ = {call} end)))\n"))
        .collect();
    let mut squashed = simple_object("squashed", None);
    squashed.transform.scale = [1.0, 3.0, 1.0];
    let car = holding(
        "car",
        vec![
            rb_component("car-rb", RigidBodyType::Dynamic),
            part(
                json!({"id": "car-vehicle", "enabled": true, "type": "vehicle",
                "wheels": [{"object": "wheel"}]}),
            ),
        ],
    );
    let mut rock = body_box("rock", [5.0, 5.0, 0.0]);
    rock.components[2] = part(
        json!({"id": "rock-rb", "enabled": true, "type": "rigid_body",
        "body_type": "dynamic", "gravity_scale": 0}),
    );
    let scene = stage(
        &format!("STEPS = {{ function(h)\n    local lamp = h.find(\"lamp\")\n{calls}  end }}"),
        vec![squashed, car, simple_object("wheel", Some("car")), rock],
    );
    let mut game = start(&scene);
    let before = game.runtime.component_scene().unwrap().clone();
    let logs = game.step(1);
    assert_eq!(logs.len(), cases.len(), "{logs:#?}");
    for ((call, says), log) in cases.iter().zip(&logs) {
        assert!(log.contains(says), "{call}\n  said {log}\n  not  {says}");
    }
    assert_eq!(game.runtime.component_scene().unwrap(), &before);
    // An add after them is still the first.
    let mut after = scene.clone();
    let source = after.script_files.get_mut("driver").unwrap();
    source.text = source
        .text
        .replace("  end }", "    lamp:add_component(\"Light\")\n  end }");
    let mut game = start(&after);
    game.step(1);
    assert_eq!(game.component_ids("lamp"), ["rot-added-1"]);
}

/// A refusal in the middle of a tick leaves the edits before it.
#[test]
fn a_refused_add_keeps_the_ticks_earlier_changes() {
    let mut game = start(&stage(
        r#"
STEPS = { function(h)
  local lamp = h.find("lamp")
  lamp:add_component("Light")
  h.log(tostring(pcall(function() lamp:add_component("Light", { intensity = -1 }) end)))
  lamp:add_component("RigidBody")
  h.log(tostring(pcall(function() lamp:add_component("RigidBody") end)))
end }"#,
        vec![],
    ));
    assert_eq!(game.step(1), ["false", "false"]);
    assert_eq!(game.component_ids("lamp"), ["rot-added-1", "rot-added-2"]);
}

/// An add no script catches stops the tick as any script error does.
#[test]
fn an_uncaught_refusal_fails_the_tick_with_the_world_as_it_was() {
    let scene = stage(
        r#"STEPS = { function(h)
  h.find("lamp"):add_component("Light")
  h.find("lamp"):add_component("Lamp")
end }"#,
        vec![],
    );
    let mut game = start(&scene);
    let error = game.engine.step(&mut game.runtime).unwrap_err();
    assert!(error.message.contains("no component is named"), "{error:?}");
    assert!(game.component_ids("lamp").is_empty());
}

#[test]
fn assets_come_from_script_properties_and_other_components() {
    let mut scene = stage(
        "",
        vec![holding(
            "statue",
            vec![part(
                json!({"id": "statue-mesh", "enabled": true, "type": "mesh_renderer",
                "geometry": {"type": "imported", "asset": "rock-mesh"}, "tint": [1, 1, 1, 1]}),
            )],
        )],
    );
    scene.materials.insert("gold".into(), Default::default());
    let sound = |id: &str| {
        PropertyValue::SoundRef(rot_scene::SoundRef {
            asset_id: Some(id.into()),
            gain: 0.5,
            playback: Default::default(),
        })
    };
    attach_file_script(
        &mut scene,
        "lamp",
        "lamp-script",
        "asset-user",
        "Assets/AssetUser.lua",
        r#"
return {
  properties = { finish = "asset", chime = "sound", bell = "sound" },
  on_start = function(_, props, h)
    h.self:add_component("MeshRenderer", {
      geometry = { type = "imported", asset = "rock-mesh" }, material = props.finish,
    })
    h.self:add_component("AudioSource", { clip = props.chime, clips = { props.bell } })
  end,
}"#,
        BTreeMap::from([
            (
                "finish".into(),
                PropertyValue::AssetRef(Some("gold".into())),
            ),
            ("chime".into(), sound("chime")),
            ("bell".into(), sound("bell")),
        ]),
    );
    let mut game = start(&scene);
    game.step(1);
    let added: Vec<_> = game
        .object("lamp")
        .components
        .iter()
        .filter(|c| c.id.starts_with("rot-added-"))
        .collect();
    assert!(
        matches!(&added[0].kind, Component::MeshRenderer { material: Some(id), .. } if id == "gold")
    );
    assert!(matches!(&added[1].kind, Component::AudioSource(source)
        if source.clip.as_deref() == Some("chime") && source.clips == ["bell"]));
}

/// A textured material needs its textures loaded and a mesh that can take
/// them, or the player would refuse to draw.
#[test]
fn a_textured_material_needs_a_mesh_with_uvs() {
    let mesh = |uvs: bool| {
        std::sync::Arc::new(rot_assets::Mesh {
            vertices: [[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
                .map(|position| rot_assets::Vertex {
                    position,
                    normal: [0.0, 0.0, 1.0],
                })
                .into(),
            indices: vec![0, 1, 2],
            texcoords: uvs.then(|| vec![[0.0; 2]; 3]),
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        })
    };
    let mut scene = stage(
        r#"STEPS = { function(h)
  h.log(select(2, pcall(function() h.find("lamp"):add_component("MeshRenderer", { material = "unused" }) end)))
  for _, asset in ipairs({ "plain", "mapped" }) do
    h.log(tostring(select(2, pcall(function()
      return h.find("lamp"):add_component("MeshRenderer", {
        geometry = { type = "imported", asset = asset }, material = "brick",
      })
    end))))
    pcall(function() h.find("lamp"):remove_component("MeshRenderer") end)
  end
end }"#,
        ["plain", "mapped"]
            .map(|asset| {
                holding(
                    asset,
                    vec![part(json!({"id": format!("{asset}-mesh"), "enabled": true,
                        "type": "mesh_renderer", "tint": [1, 1, 1, 1],
                        "geometry": {"type": "imported", "asset": asset}}))],
                )
            })
            .into(),
    );
    let brick = rot_scene::OpaqueMaterial {
        base_color_texture: Some("brick-image".into()),
        ..Default::default()
    };
    scene.materials.insert("unused".into(), brick.clone());
    scene.materials.insert("brick".into(), brick);
    let wall = part(
        json!({"id": "wall-mesh", "enabled": true, "type": "mesh_renderer",
        "geometry": {"type": "cube"}, "tint": [1, 1, 1, 1], "material": "brick"}),
    );
    scene.objects.push(holding("wall", vec![wall]));
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_collision_meshes(std::sync::Arc::new(BTreeMap::from([
        ("plain".into(), mesh(false)),
        ("mapped".into(), mesh(true)),
    ])));
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let mut game = Game { engine, runtime };
    let logs = game.step(1);
    assert!(
        logs[0].contains("\"unused\" is not a material in this game"),
        "{logs:?}"
    );
    assert!(
        logs[1].contains("material \"brick\" has textures and mesh \"plain\" has no UVs"),
        "{logs:?}"
    );
    assert!(!logs[2].contains("brick"), "{logs:?}");
}

/// A Kinematic Sphere script has rules about the whole scene: the calls
/// that would break them are refused, and the mover goes on.
#[test]
fn a_kinematic_mover_keeps_its_rules() {
    let mut scene = stage(
        r#"
local function try(h, act) h.log(tostring(select(2, pcall(act)))) end
STEPS = { function(h)
  try(h, function() h.find("mover"):remove_component("Collider") end)
  try(h, function() h.find("zone"):remove_component("Collider") end)
  try(h, function() h.self:add_component("Collider") end)
  try(h, function() h.find("child"):add_component("Collider") end)
  try(h, function() h.find("lamp"):add_component("Collider") return "added" end)
end }"#,
        vec![
            holding(
                "mover",
                vec![part(
                    json!({"id": "mover-col", "enabled": true, "type": "collider",
                    "role": "blocker", "offset": [0, 0, 0],
                    "shape": {"type": "sphere", "radius": 0.5}}),
                )],
            ),
            {
                let mut zone = box_object("zone", [5.0, 0.0, 0.0], [0.5; 3], None);
                if let Component::Collider { role, .. } = &mut zone.components[1].kind {
                    *role = rot_scene::ColliderRole::Sensor;
                }
                zone
            },
            simple_object("child", Some("driver")),
        ],
    );
    attach_file_script(
        &mut scene,
        "mover",
        "mover-script",
        "mover",
        "Assets/Mover.lua",
        "return { on_update = function() end }",
        BTreeMap::from([("zone".into(), PropertyValue::SensorRef("zone".into()))]),
    );
    for object in &mut scene.objects {
        for component in &mut object.components {
            if component.id == "mover-script" {
                if let Component::Script { movement, .. } = &mut component.kind {
                    *movement = rot_scene::component_scene::ScriptMovement::KinematicSphere;
                }
            }
        }
    }
    scene.objects[1].transform.translation = [0.0, 0.0, 9.0];
    let mut game = start(&scene);
    let logs = game.step(1);
    for (log, says) in logs.iter().zip([
        "mover requires an enabled blocker sphere",
        "choose an enabled, stationary Box Collider Sensor",
        "must be stationary",
        "a blocker under a moving object",
        "added",
    ]) {
        assert!(log.contains(says), "{says}: {logs:#?}");
    }
    game.step(3);
    assert_eq!(game.component_ids("lamp"), ["rot-added-1"]);
}

// Order, IDs and handles

fn lamp_prefab() -> RuntimePrefab {
    let mut prefab = empty_component_scene("beacon");
    prefab.objects.push(holding(
        "beacon",
        vec![part(
            json!({"id": "beacon-light", "enabled": true, "type": "light",
            "color": [1, 1, 1], "intensity": 1, "kind": {"type": "point", "range": 5}}),
        )],
    ));
    RuntimePrefab::new("beacon", prefab).unwrap()
}

/// Destroys, then spawns, then component changes in the order made,
/// whatever order the script made the calls in.
#[test]
fn one_tick_destroys_spawns_then_changes_components_in_order() {
    let mut scene = stage(
        r#"
STEPS = {
  function(h, props)
    local lamp, rock = h.find("lamp"), h.find("rock")
    lamp:add_component("Light")
    h.destroy(lamp)
    -- An object spawned in this tick takes changes at once.
    local beacon = h.spawn(props.prefab, pose(1, 2, 3))
    kept.beacon = beacon
    beacon:add_component("Collider")
    beacon:remove_component("Light")
    beacon:add_component("Light", { intensity = 7 })
    -- Added and removed again: nothing is left of it.
    local gone = rock:add_component("Decal")
    gone:remove()
    -- The first of two lights is the authored one until it goes.
    rock:add_component("Light", { intensity = 2 })
    rock:add_component("Light", { intensity = 3 })
    rock:remove_component("Light")
    rock:remove_component("Light", 2)
  end,
  function(h)
    h.log(kept.beacon:component("Light").intensity)
    h.log(tostring(h.find("lamp")))
  end,
}"#,
        vec![holding(
            "rock",
            vec![part(
                json!({"id": "rock-light", "enabled": true, "type": "light",
                "color": [1, 1, 1], "intensity": 1, "kind": {"type": "point", "range": 5}}),
            )],
        )],
    );
    scene.runtime_prefabs.insert("beacon".into(), lamp_prefab());
    for component in &mut scene.objects[0].components {
        if let Component::Script { binding, .. } = &mut component.kind {
            let prefab = PropertyValue::PrefabRef(Some("beacon".into()));
            binding.properties.insert("prefab".into(), prefab);
        }
    }
    let mut game = start(&scene);
    game.step(1);
    let intensity = |object: &ObjectNode| -> Vec<f32> {
        object
            .components
            .iter()
            .filter_map(|component| match component.kind {
                Component::Light { intensity, .. } => Some(intensity),
                _ => None,
            })
            .collect()
    };
    assert_eq!(intensity(game.object("rock")), [2.0]);
    assert_eq!(game.object("rock").components.len(), 1);
    assert_eq!(game.step(1), ["7", "nil"]);
}

/// Play from the editor keeps prefab links. A script can spawn under a
/// prefab's part and destroy a child an instance added: that link goes, the
/// objects and the other links stay.
#[test]
fn spawning_under_a_prefabs_part_and_destroying_an_added_child_unpack_that_instance() {
    let mut post = empty_component_scene("post");
    post.objects = vec![simple_object("post", None), simple_object("arm", None)];
    post.objects[1].parent = Some("post".into());
    let post = PrefabSource::from_selection(&post, "post").unwrap();
    let scene = stage(
        r#"
STEPS = {
  function(h) h.spawn(h.find("lamp"), pose(1, 0, 0), h.find("arm")) end,
  function(h) h.destroy(h.find("lantern")) end,
}"#,
        Vec::new(),
    );
    let mut session = ComponentSession::new(scene).unwrap();
    for root in ["spawned", "destroyed", "left"] {
        let pose = Transform::default();
        let revision = session.revision();
        let hash = "ab".repeat(32);
        session
            .place_prefab(revision, "post".into(), hash, &post, root, pose, None)
            .unwrap();
    }
    for (root, id) in [("destroyed", "lantern"), ("left", "sign")] {
        let mut child = simple_object(id, None);
        let arm = &session.scene().prefabs[root].parts["arm"].object;
        child.parent = Some(arm.clone());
        session.put_object(session.revision(), child).unwrap();
    }
    let scene = session.scene().clone();
    // `arm` finds the first one, on `spawned`.
    let arm = scene.prefabs["spawned"].parts["arm"].object.clone();
    let mut game = start(&scene);
    let links = |game: &Game| -> Vec<String> {
        let scene = game.runtime.component_scene().unwrap();
        scene.prefabs.keys().cloned().collect()
    };
    game.step(1);
    assert_eq!(links(&game), ["destroyed", "left"]);
    let scene = game.runtime.component_scene().unwrap();
    let spawned = |object: &&ObjectNode| object.parent.as_ref() == Some(&arm);
    assert_eq!(scene.objects.iter().filter(spawned).count(), 1);
    game.step(1);
    assert_eq!(links(&game), ["left"]);
    game.object("sign");
}

#[test]
fn a_handle_never_means_another_component_and_a_stale_one_says_so() {
    let mut game = start(&stage(
        r#"
STEPS = {
  function(h)
    local lamp = h.find("lamp")
    kept.a = lamp:add_component("Light", { intensity = 1 })
    kept.b = lamp:add_component("Light", { intensity = 2 })
    kept.first = h.find("rock"):component("MeshRenderer")
  end,
  function(h)
    kept.a:remove()
    kept.a:remove()
    h.log("still " .. kept.a.intensity)
  end,
  function(h)
    h.log("b " .. kept.b.intensity)
    h.log(select(2, pcall(function() return kept.a.intensity end)))
    h.log(select(2, pcall(function() kept.a:remove() end)))
    kept.c = h.find("lamp"):add_component("Light", { intensity = 3 })
    h.find("rock"):remove_component("MeshRenderer")
  end,
  function(h)
    h.log("c " .. kept.c.intensity)
    h.log(select(2, pcall(function() return kept.a.intensity end)))
    h.log(select(2, pcall(function() kept.first:set_tint({ 1, 0, 0, 1 }) end)))
    h.log(tostring(h.find("rock"):component("MeshRenderer")))
  end,
}"#,
        vec![box_object("rock", [5.0, 0.0, 0.0], [0.5; 3], None)],
    ));
    let gone = "Light was removed from its object and cannot be used";
    let logs = game.step(4);
    assert_eq!(logs[..2], ["still 1.0", "b 2.0"]);
    assert!(logs[2].contains(gone) && logs[3].contains(gone), "{logs:?}");
    assert_eq!(logs[4], "c 3.0");
    assert!(logs[5].contains(gone), "{logs:?}");
    assert!(logs[6].contains("MeshRenderer was removed"), "{logs:?}");
    assert_eq!(logs[7], "nil");
    assert_eq!(game.component_ids("lamp"), ["rot-added-2", "rot-added-3"]);
}

#[test]
fn an_added_id_is_never_one_the_scene_has() {
    let taken = |id: &str| part(json!({"id": id, "enabled": true, "type": "decal"}));
    let mut game = start(&stage(
        r#"STEPS = { function(h)
  h.find("lamp"):add_component("Light")
  h.find("lamp"):add_component("Light")
end }"#,
        vec![holding("one", vec![taken("rot-added-1")])],
    ));
    game.step(1);
    assert_eq!(game.component_ids("lamp"), ["rot-added-2", "rot-added-3"]);
}

/// Every covered kind is added, found, removed, and gone.
#[test]
fn every_kind_adds_removes_and_leaves_a_stale_handle() {
    let kinds: Vec<String> = rot_scene::component_edit::RUNTIME_COMPONENTS
        .iter()
        .map(|kind| crate::lua_component::component_edits::lua_name(kind))
        .collect();
    let list = format!("local KINDS = {{ \"{}\" }}\n", kinds.join("\", \""));
    let mut game = start(&stage(
        &(list
            + r#"
local fields = { LookAt = { target = "lamp" } }
STEPS = {
  function(h)
    for i, kind in ipairs(KINDS) do kept[i] = h.find("o" .. i):add_component(kind, fields[kind]) end
  end,
  function(h)
    for i, kind in ipairs(KINDS) do
      local found = h.find("o" .. i):component(kind)
      h.log(kind .. " " .. tostring(found ~= nil))
      if i % 2 == 0 then found:remove() else h.find("o" .. i):remove_component(kind) end
    end
  end,
  function(h)
    for i, kind in ipairs(KINDS) do
      h.log(kind .. " " .. tostring(h.find("o" .. i):component(kind) == nil))
      h.log(select(2, pcall(function() kept[i]:remove() end)))
    end
  end,
}"#),
        (1..=kinds.len())
            .map(|index| simple_object(&format!("o{index}"), None))
            .collect(),
    ));
    game.step(1);
    for index in 1..=kinds.len() {
        assert_eq!(game.object(&format!("o{index}")).components.len(), 1);
    }
    let logs = game.step(2);
    for (index, kind) in kinds.iter().enumerate() {
        assert_eq!(logs[index], format!("{kind} true"));
        assert_eq!(logs[kinds.len() + index * 2], format!("{kind} true"));
        let stale = &logs[kinds.len() + index * 2 + 1];
        assert!(
            stale.contains(&format!("this {kind} was removed")),
            "{stale}"
        );
        assert!(game
            .object(&format!("o{}", index + 1))
            .components
            .is_empty());
    }
    game.step(5);
}

/// Values and commands staged for a component removed in the same tick go
/// with it.
#[test]
fn changes_to_a_component_removed_in_the_same_tick_are_dropped() {
    let mut game = start(&stage(
        r#"
STEPS = {
  function(h)
    local rock = h.find("rock")
    local body, mesh = rock:component("RigidBody"), rock:component("MeshRenderer")
    body:set_velocity({ 9, 9, 9 })
    body:add_impulse({ 9, 9, 9 })
    mesh:set_tint({ 1, 0, 0, 1 })
    body:remove()
    mesh:remove()
    kept.light = h.find("lamp"):component("Light")
    kept.light:set_intensity(4)
    kept.light:remove()
    kept.look = h.find("eye"):component("LookAt")
    kept.look.weight = 0.5
    kept.look.target = h.find("lamp")
    kept.look:remove()
    kept.sound = h.find("lamp"):component("AudioSource")
    kept.sound:play()
    kept.sound:remove()
  end,
}"#,
        vec![
            body_box("rock", [5.0, 5.0, 0.0]),
            holding(
                "eye",
                vec![part(
                    json!({"id": "eye-look", "enabled": true, "type": "look_at",
                    "target": "rock"}),
                )],
            ),
        ],
    ))
    .with_lamp();
    game.step(10);
    assert_eq!(game.at("rock"), [5.0, 5.0, 0.0]);
    assert_eq!(game.component_ids("rock"), ["rock-col"]);
    assert!(game.component_ids("lamp").is_empty());
}

impl Game {
    /// Start again with a light and a sound on the lamp.
    fn with_lamp(self) -> Self {
        let mut scene = self.runtime.component_scene().unwrap().clone();
        let lamp = scene.objects.iter_mut().find(|o| o.id == "lamp").unwrap();
        lamp.components = vec![
            part(json!({"id": "lamp-light", "enabled": true, "type": "light",
                "color": [1, 1, 1], "intensity": 1, "kind": {"type": "point", "range": 5}})),
            part(
                json!({"id": "lamp-sound", "enabled": true, "type": "audio_source",
                "clip": "hum", "looping": true}),
            ),
        ];
        start(&scene)
    }
}

// What the rest of the scene keeps

/// A moving body, a resting crate, a zone it stands in, a playing sound
/// and a running effect go on as if nothing had happened.
#[test]
fn someone_elses_add_and_remove_disturb_nothing() {
    let build = |edits: bool| {
        let edit = r#"
each = function(h, step)
  if step >= 60 and step < 90 then
    if step % 2 == 0 then kept.light = h.find("lamp"):add_component("Light")
    else kept.light:remove() end
  end
end"#;
        let mut flying = body_box("flying", [0.0, 50.0, 20.0]);
        flying.components.remove(1);
        let mut zone = box_object("zone", [0.0, 0.5, 0.0], [1.0; 3], None);
        if let Component::Collider { role, .. } = &mut zone.components[1].kind {
            *role = rot_scene::ColliderRole::Sensor;
        }
        let mut scene = stage(
            if edits { edit } else { "" },
            vec![
                floor(),
                body_box("crate", [0.0, 0.5, 0.0]),
                zone,
                flying,
                holding(
                    "radio",
                    vec![part(
                        json!({"id": "hum", "enabled": true, "type": "audio_source",
                        "clip": "hum", "looping": true}),
                    )],
                ),
                holding(
                    "sparks",
                    vec![part(json!({"id": "sparks-fx", "enabled": true,
                        "type": "particle_system", "emission_rate": 50}))],
                ),
            ],
        );
        listen(&mut scene, "crate");
        start(&scene)
    };
    let (mut calm, mut busy) = (build(false), build(true));
    let mut heard = (Vec::new(), Vec::new());
    for tick in 0..120 {
        heard.0.extend(calm.step(1));
        heard.1.extend(busy.step(1));
        // A rebuild carries positions and velocities as 32-bit numbers.
        for id in ["flying", "crate"] {
            for (calm, busy) in calm.at(id).iter().zip(busy.at(id)) {
                assert!(
                    (calm - busy).abs() < 1e-3,
                    "{id} at tick {tick}: {calm} {busy}"
                );
            }
            let body = format!("{id}-rb");
            for (calm, busy) in calm.velocity(&body).iter().zip(busy.velocity(&body)) {
                assert!(
                    (calm - busy).abs() < 2e-2,
                    "{id} at tick {tick}: {calm} {busy}"
                );
            }
        }
        let particles = |game: &Game| {
            let frame = game.runtime.draw_frame().particles();
            format!("{:?}", frame.map(|frame| &frame.particles))
        };
        assert_eq!(particles(&calm), particles(&busy), "tick {tick}");
        let commands = |game: &Game| {
            let batch = game.runtime.audio_batch();
            let commands = batch.map(|batch| batch.commands.clone());
            format!("{commands:?}{:?}", game.runtime.audio_source_snapshots())
        };
        assert_eq!(commands(&calm), commands(&busy), "tick {tick}");
    }
    assert_eq!(heard.0, ["crate enter floor", "crate in zone"]);
    assert_eq!(heard.0, heard.1);
}

/// A pair that parts in the very step after a change still ends.
#[test]
fn a_contact_that_ends_beside_a_change_is_heard() {
    let mut scene = stage(
        r#"
STEPS = { [30] = function(h)
  h.find("lamp"):add_component("Light")
  h.find("crate"):set_transform(pose(0, 20, 0))
end, [40] = function(h)
  h.find("floor"):remove_component("Collider")
end }"#,
        vec![
            floor(),
            body_box("crate", [0.0, 0.5, 0.0]),
            body_box("other", [3.0, 0.5, 0.0]),
        ],
    );
    listen(&mut scene, "crate");
    listen(&mut scene, "other");
    let mut game = start(&scene);
    let logs = game.step(60);
    // The floor's own Collider went, so `other` hears no exit, as when the
    // floor is destroyed.
    let mut starts = logs[..2].to_vec();
    starts.sort();
    assert_eq!(starts, ["crate enter floor", "other enter floor"]);
    assert_eq!(logs[2..], ["crate exit floor"]);
    assert!(game.at("other")[1] < 0.0);
}

fn sensor_box(id: &str, at: [f32; 3], half_extents: [f32; 3]) -> ObjectNode {
    let mut object = box_object(id, at, half_extents, None);
    set_role(&mut object, rot_scene::ColliderRole::Sensor);
    object
}

fn set_role(object: &mut ObjectNode, to: rot_scene::ColliderRole) {
    let Component::Collider { role, .. } = &mut object.components[1].kind else {
        panic!("a box has its Collider second");
    };
    *role = to;
}

fn player(at: [f32; 3]) -> ObjectNode {
    let mut player = holding(
        "player",
        vec![part(json!({"id": "player-cc", "enabled": true,
            "type": "character_controller", "radius": 0.3, "height": 1.0,
            "offset": [0, 0, 0], "slope_limit_degrees": 45, "step_height": 0.2,
            "skin_width": 0.02, "snap_to_ground": 0}))],
    );
    player.transform.translation = at;
    player
}

/// A crate on a floor and a Character Controller, both in one zone. `coin`
/// and `door` are out of reach of everything.
fn meeting(steps: &str) -> ComponentScene {
    let mut scene = stage(
        steps,
        vec![
            box_object("door", [20.0, 0.0, 0.0], [0.5; 3], None),
            box_object("coin", [30.0, 0.0, 0.0], [0.5; 3], None),
            floor(),
            body_box("crate", [0.0, 0.5, 0.0]),
            player([2.0, 2.0, 0.0]),
            sensor_box("zone", [0.0, 2.0, 0.0], [4.0, 1.9, 4.0]),
        ],
    );
    for id in ["crate", "player", "zone"] {
        listen(&mut scene, id);
    }
    scene
}

/// What [`meeting`] hears when nothing else happens, sorted.
const MET: [&str; 5] = [
    "crate enter floor",
    "crate in zone",
    "player in zone",
    "zone in crate",
    "zone in player",
];

fn sorted(mut logs: Vec<String>) -> Vec<String> {
    logs.sort();
    logs
}

#[test]
fn a_change_elsewhere_repeats_no_contact() {
    let spawn = "kept.coin = h.spawn(h.find('coin'), pose(0, 40, 0))";
    let destroy = "h.destroy(h.find('coin'))";
    let (off, on) = (
        "h.find('door'):set_enabled(false)",
        "h.find('door'):set_enabled(true)",
    );
    let light = "h.find('lamp'):add_component('Light')";
    for acts in [
        vec![],
        vec![spawn],
        vec![destroy],
        vec![off, on],
        vec![light],
        vec![spawn, off, destroy, on, light],
    ] {
        let steps: Vec<_> = acts
            .iter()
            .enumerate()
            .map(|(n, act)| format!("[{}] = function(h) {act} end", 30 + n))
            .collect();
        let steps = format!("STEPS = {{ {} }}", steps.join(", "));
        assert_eq!(sorted(start(&meeting(&steps)).step(60)), MET, "{acts:?}");
    }
}

/// Everything that leaves in the tick of a spawn ends once, whatever it is.
#[test]
fn a_contact_that_ends_beside_a_spawn_is_heard_once() {
    let mut game = start(&meeting(
        r#"
STEPS = { [30] = function(h)
  h.spawn(h.find("coin"), pose(0, 40, 0))
  h.find("crate"):set_transform(pose(0, 20, 0))
  h.find("player"):set_transform(pose(2, 20, 0))
end }"#,
    ));
    assert_eq!(sorted(game.step(29)), MET);
    assert_eq!(
        sorted(game.step(10)),
        [
            "crate exit floor",
            "crate out zone",
            "player out zone",
            "zone out crate",
            "zone out player",
        ]
    );
}

/// Its Collider was away, so it meets everything again. Who it touched
/// hears no exit.
#[test]
fn an_object_switched_off_and_on_enters_again() {
    let mut game = start(&meeting(
        r#"
STEPS = { [30] = function(h)
  h.find("crate"):set_enabled(false)
  h.find("player"):set_enabled(false)
end, [31] = function(h)
  h.find("crate"):set_enabled(true)
  h.find("player"):set_enabled(true)
end, [70] = function(h)
  h.destroy(h.find("zone"))
end }"#,
    ));
    assert_eq!(sorted(game.step(30)), MET);
    assert_eq!(sorted(game.step(30)), MET);
    // One that is destroyed gives no exit either.
    assert!(game.step(30).is_empty());
}

fn edit(game: &mut Game, patch: crate::component_runtime::LiveComponentPatch) {
    let changed = game.engine.apply_live_patch(&mut game.runtime, &patch);
    assert!(changed.unwrap());
}

fn gravity(y: f32) -> crate::component_runtime::LiveComponentPatch {
    crate::component_runtime::LiveComponentPatch {
        gravity: Some(Some([0.0, y, 0.0])),
        ..Default::default()
    }
}

/// Edits in the Inspector during Play, several before one tick and one in
/// every tick, from before the first contact was told.
#[test]
fn an_edit_during_play_repeats_no_contact() {
    let mut game = start(&meeting(""));
    let mut logs = Vec::new();
    for tick in 0..30 {
        logs.extend(game.step(1));
        edit(&mut game, gravity(-9.0 - tick as f32 * 0.01));
        edit(&mut game, gravity(-9.5 - tick as f32 * 0.01));
    }
    logs.extend(game.step(10));
    assert_eq!(sorted(logs), MET);
}

/// A pair that turns from solid to trigger, or back, ends as what it was
/// and starts as what it is.
#[test]
fn a_collider_that_becomes_a_trigger_is_entered_as_one() {
    use rot_scene::ColliderRole::{Blocker, Sensor};
    let mut plate = floor();
    plate.id = "plate".into();
    plate.name = "plate".into();
    let mut scene = stage("", vec![plate.clone(), body_box("crate", [0.0, 0.5, 0.0])]);
    listen(&mut scene, "crate");
    let mut game = start(&scene);
    assert_eq!(game.step(30), ["crate enter plate"]);
    let mut turn = |game: &mut Game, role| {
        set_role(&mut plate, role);
        edit(
            game,
            crate::component_runtime::LiveComponentPatch {
                components: vec![("plate".into(), plate.components[1].clone())],
                ..Default::default()
            },
        );
        game.step(3)
    };
    assert_eq!(
        turn(&mut game, Sensor),
        ["crate exit plate", "crate in plate"]
    );
    assert_eq!(
        turn(&mut game, Blocker),
        ["crate out plate", "crate enter plate"]
    );
}

/// What the last step found is told after the pause, to the objects it was
/// found for, though others before them in the scene went meanwhile.
#[test]
fn a_contact_found_before_a_pause_outlives_a_change_in_it() {
    let mut game = start(&meeting(
        r#"
STEPS = { function(h)
  h.set_time_scale(0)
  h.start_coroutine(function()
    h.wait_unscaled(0.05)
    h.destroy(h.find("door"))
    h.wait_unscaled(0.05)
    h.spawn(h.find("coin"), pose(0, 40, 0))
    h.wait_unscaled(0.05)
    h.set_time_scale(1)
  end)
end }"#,
    ));
    assert!(game.step(3).is_empty());
    assert_eq!(sorted(game.step(40)), MET);
}

/// Two Kinematic bodies, as a swinging log and an animated bone, meet and
/// part: each hears it once.
#[test]
fn two_kinematic_bodies_that_meet_tell_each_other_once() {
    let moving = |id: &str, x: f32| {
        let body = rb_component(&format!("{id}-rb"), RigidBodyType::Kinematic);
        box_object(id, [x, 0.0, 0.0], [0.5; 3], Some(body))
    };
    let mut scene = stage(
        r#"
each = function(h, step)
  h.find("log"):set_transform(pose(-3 + step * 0.1, 0, 0))
end"#,
        vec![moving("log", -3.0), moving("bone", 0.0)],
    );
    listen(&mut scene, "log");
    listen(&mut scene, "bone");
    let mut game = start(&scene);
    assert_eq!(sorted(game.step(30)), ["bone enter log", "log enter bone"]);
    assert_eq!(sorted(game.step(30)), ["bone exit log", "log exit bone"]);
}

// What depended on a removed component

#[test]
fn joints_and_timelines_let_go_of_a_removed_component() {
    let mut scene = stage(
        r#"
STEPS = { [3] = function(h)
  h.find("anchor"):remove_component("RigidBody")
  h.find("radio"):remove_component("AudioSource")
end }"#,
        vec![
            box_object(
                "anchor",
                [0.0, 5.0, 0.0],
                [0.5; 3],
                Some(rb_component("anchor-rb", RigidBodyType::Static)),
            ),
            body_box("hung", [0.0, 3.0, 0.0]),
            holding(
                "radio",
                vec![part(
                    json!({"id": "hum", "enabled": true, "type": "audio_source",
                    "clip": "hum"}),
                )],
            ),
            holding(
                "clock",
                vec![part(
                    json!({"id": "clock-line", "enabled": true, "type": "timeline",
                    "duration": 2, "audio": [{"time": 0.5, "source": "hum"}]}),
                )],
            ),
        ],
    );
    scene
        .objects
        .iter_mut()
        .find(|o| o.id == "hung")
        .unwrap()
        .components
        .push(part(
            json!({"id": "hinge", "enabled": true, "type": "joint",
            "connected_body": "anchor", "anchor": [0, 2, 0]}),
        ));
    let mut game = start(&scene);
    game.step(2);
    assert_eq!(game.component_ids("hung").len(), 4);
    let height = game.at("hung")[1];
    game.step(60);
    assert_eq!(game.component_ids("hung").len(), 3);
    assert!(game.at("hung")[1] < height - 1.0);
    let clock = &game.object("clock").components[0].kind;
    assert!(matches!(clock, Component::Timeline(timeline) if timeline.audio.is_empty()));
}

#[test]
fn a_timeline_lets_go_of_a_destroyed_objects_components() {
    let mut game = start(&stage(
        r#"STEPS = { [2] = function(h) h.destroy(h.find("radio")) end }"#,
        vec![
            holding(
                "radio",
                vec![part(
                    json!({"id": "hum", "enabled": true, "type": "audio_source",
                    "clip": "hum"}),
                )],
            ),
            holding(
                "clock",
                vec![part(
                    json!({"id": "clock-line", "enabled": true, "type": "timeline",
                    "duration": 2, "audio": [{"time": 0.1, "source": "hum"}]}),
                )],
            ),
        ],
    ));
    game.step(30);
    let clock = &game.object("clock").components[0].kind;
    assert!(matches!(clock, Component::Timeline(timeline) if timeline.audio.is_empty()));
}

/// A copy of an object is what the scene file has, and a spawned object's
/// own IDs stay clear of added ones.
#[test]
fn a_spawned_copy_has_the_authored_components() {
    let mut game = start(&stage(
        r#"STEPS = {
  function(h)
    h.find("rock"):add_component("Light")
    h.find("rock"):remove_component("MeshRenderer")
  end,
  function(h) kept.copy = h.spawn(h.find("rock"), pose(9, 0, 0)) end,
  function(h)
    h.log(tostring(kept.copy:component("Light")))
    h.log(tostring(kept.copy:component("MeshRenderer") ~= nil))
  end,
}"#,
        vec![box_object("rock", [0.0; 3], [0.5; 3], None)],
    ));
    assert_eq!(game.step(3), ["nil", "true"]);
}

// Limits

#[test]
fn adds_past_the_tick_limit_are_left_out_with_one_warning() {
    let mut game = start(&stage(
        &format!(
            r#"STEPS = {{ function(h)
  local lamp, none = h.find("lamp"), 0
  for _ = 1, {MAX_ADDS_PER_TICK} + 5 do
    if not lamp:add_component("Light") then none = none + 1 end
  end
  h.log("left out " .. none)
end, function(h) h.log(tostring(h.find("lamp"):add_component("Light") ~= nil)) end }}"#
        ),
        vec![],
    ));
    let logs = game.step(1);
    assert_eq!(logs.len(), 2, "{logs:?}");
    assert!(
        logs[0].contains("adds at most 1000 components a tick"),
        "{logs:?}"
    );
    assert_eq!(logs[1], "left out 5");
    assert_eq!(game.object("lamp").components.len(), MAX_ADDS_PER_TICK);
    assert_eq!(game.step(1), ["true"]);
}

/// Added components share the limit on spawned objects and components.
#[test]
fn an_add_past_the_scenes_limit_is_refused() {
    let mut prefab = empty_component_scene("crowd");
    // 10 objects of 9,999 components are 100,000 rows; one is left out.
    for index in 0..10 {
        let mut object = simple_object(&format!("c{index}"), (index > 0).then_some("c0"));
        let count = if index == 9 { 9_998 } else { 9_999 };
        object.components = (0..count)
            .map(|light| {
                part(
                    json!({"id": format!("c{index}-{light}"), "enabled": false, "type": "light",
                    "color": [1, 1, 1], "intensity": 1, "kind": {"type": "directional"}}),
                )
            })
            .collect();
        prefab.objects.push(object);
    }
    let mut scene = stage(
        r#"
local function add(h) h.log(tostring(select(2, pcall(function()
  h.find("lamp"):add_component("Light") return "added" end)))) end
STEPS = {
  function(h, props) h.spawn(props.prefab, pose(0, 0, 0)) add(h) end,
  function(h) add(h) end,
  function(h) h.find("lamp"):remove_component("Light") end,
  function(h) add(h) end,
}"#,
        vec![],
    );
    let prefab = RuntimePrefab::new("c0", prefab).unwrap();
    scene.runtime_prefabs.insert("crowd".into(), prefab);
    let Component::Script { binding, .. } = &mut scene.objects[0].components[0].kind else {
        panic!("the driver has a script");
    };
    let prefab = PropertyValue::PrefabRef(Some("crowd".into()));
    binding.properties.insert("prefab".into(), prefab);
    let mut game = start(&scene);
    let logs = game.step(4);
    assert_eq!(logs[0], "added");
    assert!(
        logs[1].contains("scripts can hold at most 100000 spawned objects and added components"),
        "{logs:?}"
    );
    assert_eq!(logs[2], "added");
}

// Determinism, saves and live edits

const CHURN: &str = r#"
each = function(h, step)
  local rock = h.find("rock" .. step % 3)
  if kept[step % 3] then kept[step % 3]:remove() end
  if step % 5 == 0 then
    kept[step % 3] = rock:add_component("Collider", { shape = { type = "sphere", radius = 0.4 + math.random() * 0.2 } })
  elseif step % 5 == 1 then
    kept[step % 3] = h.find("lamp"):add_component("Light", { intensity = math.random() })
  elseif step % 5 == 2 then
    kept[step % 3] = h.find("lamp"):add_component("ParticleSystem")
  else
    kept[step % 3] = nil
  end
end"#;

fn churn() -> ComponentScene {
    stage(
        CHURN,
        vec![
            floor(),
            body_box("rock0", [0.0, 2.0, 0.0]),
            body_box("rock1", [0.3, 4.0, 0.0]),
            body_box("rock2", [-0.2, 6.0, 0.1]),
        ],
    )
}

#[test]
fn six_hundred_ticks_of_changes_play_the_same_twice() {
    use std::hash::{Hash, Hasher};
    let hashes = || {
        let mut game = start(&churn());
        (0..600)
            .map(|_| {
                game.step(1);
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                format!(
                    "{:?}{:?}{:?}",
                    game.runtime.component_scene(),
                    game.runtime.component_transforms(),
                    game.runtime.draw_frame().particles()
                )
                .hash(&mut hasher);
                hasher.finish()
            })
            .collect::<Vec<_>>()
    };
    let first = hashes();
    assert_eq!(first, hashes());
    let distinct: std::collections::HashSet<_> = first.iter().collect();
    assert!(distinct.len() > 500, "{}", distinct.len());
}

/// A Play Check has no recording of components: the scripts make the same
/// ones again.
#[test]
fn a_recorded_play_check_replays_changes() {
    use crate::play_check::{
        self, CheckIdentity, Comparison, Expectation, PlayCheck, Selection, Status,
    };
    let scene = churn();
    let mut engine = Engine::new(Limits {
        fixed_dt: 16_666_667.0 / 1e9,
        ..Limits::default()
    })
    .unwrap();
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let mut game = Game { engine, runtime };
    game.step(300);
    let at = game.runtime.object_translation("rock1").unwrap();
    let identity =
        CheckIdentity::for_saved_scene("a".repeat(64), &scene.actions, "b".repeat(64), 16_666_667)
            .unwrap();
    let check = |expected: [f64; 3]| {
        let case = PlayCheck {
            format: play_check::FORMAT.into(),
            version: play_check::VERSION,
            name: "Component changes".into(),
            identity: identity.clone(),
            frames: vec![Default::default(); 300],
            expectations: vec![Expectation {
                select: Selection::Translation {
                    object_id: "rock1".into(),
                },
                comparison: Comparison::Equals {
                    expected: rot_scene::StateValue::Vec3(expected),
                    tolerance: Some(1e-6),
                },
            }],
            scene_load: None,
        };
        // Through JSON, as a check beside a scene file is.
        let case = PlayCheck::decode(&case.encode().unwrap()).unwrap();
        play_check::run_component(
            &scene,
            &case,
            identity.clone(),
            &Default::default(),
            Default::default(),
        )
    };
    let at = at.map(f64::from);
    assert_eq!(check(at).status, Status::Passed);
    let elsewhere = check([at[0] + 0.1, at[1], at[2]]);
    assert_eq!(elsewhere.status, Status::AssertionFailed);
}

/// Saves leave components alone: the script saves what it needs and adds
/// the component again, and a restored object keeps what it has now.
#[test]
fn a_save_leaves_added_components_to_the_script() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Edits").unwrap();
    let level = |steps: &str, starts: bool| {
        let mut scene = stage(
            steps,
            vec![
                holding(
                    "wind",
                    vec![part(
                        json!({"id": "stain", "enabled": true, "type": "decal"}),
                    )],
                ),
                simple_object("torch", None),
            ],
        );
        attach_file_script(
            &mut scene,
            "torch",
            "torch-script",
            "torch",
            "Assets/Torch.lua",
            &r#"
local burning = false
local function light(h)
  burning = true
  h.self:add_component("Light", { intensity = 6 })
end
return {
  on_update = function(_, _, _, h) if starts and h.frame() == 2 then light(h) end end,
  on_save = function() return { burning = burning } end,
  on_load = function(_, _, data, h)
    if data.burning and not h.self:component("Light") then light(h) end
    h.log("loaded " .. tostring(data.burning))
  end,
}"#
            .replace("starts", &starts.to_string()),
            BTreeMap::new(),
        );
        scene
    };
    let first = level(
        r#"
STEPS = {
  function(h)
    h.find("wind"):add_component("ForceVolume", { force = { 1, 0, 0 } })
    h.find("wind"):add_component("LookAt", { target = "lamp" })
    h.find("wind"):remove_component("Decal")
  end,
  function(h) h.find("wind"):component("ForceVolume"):set_force(0, 7, 0) end,
  function(h) h.log("saved " .. h.save.objects("spot", { h.find("wind"), h.find("torch") })) end,
  function(h)
    h.find("wind"):remove_component("ForceVolume")
    h.find("wind"):remove_component("LookAt")
  end,
  function(h) h.log("restored " .. tostring(h.save.restore("spot"))) end,
}"#,
        true,
    );
    let start = |scene: &ComponentScene| {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let session =
            SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
        let runtime = engine
            .reset_component_with_session(scene, 0, false, session)
            .unwrap();
        Game { engine, runtime }
    };
    let mut game = start(&first);
    let logs = game.step(8);
    assert_eq!(logs[0], "saved 2");
    assert_eq!(logs[1..], ["restored true", "loaded true"]);
    // The added volume and Look At are not put back, nor is the Decal.
    assert!(game.component_ids("wind").is_empty());
    let lights = |game: &Game| {
        let torch = game.object("torch");
        let lights = torch.components.iter();
        lights
            .filter(|c| matches!(c.kind, Component::Light { intensity, .. } if intensity == 6.0))
            .count()
    };
    assert_eq!(lights(&game), 1);
    assert!(game.runtime.flush_saves().is_empty());
    let saved = store.load("default").unwrap().data["spot"].to_string();
    assert!(!saved.contains("rot-added"), "{saved}");

    // The next run of the game: the script puts its own light back.
    let next = level("STEPS = { function(h) h.save.restore('spot') end }", false);
    let mut game = start(&next);
    game.step(4);
    assert_eq!(lights(&game), 1);
}

/// An object kept across a scene change brings its added component, and
/// the next scene gives out IDs clear of it.
#[test]
fn a_kept_object_brings_its_added_component() {
    let session = SceneSession::new(
        vec![
            ("a.scene.json".into(), "a".into()),
            ("b.scene.json".into(), "b".into()),
        ],
        "a.scene.json".into(),
    );
    let first = stage(
        r#"STEPS = {
  function(h) h.find("lamp"):add_component("Light", { intensity = 5 }) h.keep(h.find("lamp")) end,
  function(h) h.load_scene("b") end,
}"#,
        vec![],
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(&first, 0, false, session)
        .unwrap();
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(runtime.take_scene_request().is_some());
    let mut second = stage(
        r#"STEPS = { function(h) h.find("lamp"):add_component("Light") end }"#,
        vec![],
    );
    second.objects.retain(|object| object.id != "lamp");
    let arrival = runtime.carry_kept_into(&mut second).unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session = runtime
        .scene_session_for("b.scene.json".into())
        .with_kept(arrival);
    let runtime = engine
        .reset_component_with_session(&second, 0, false, session)
        .unwrap();
    let mut game = Game { engine, runtime };
    game.step(1);
    assert_eq!(game.component_ids("lamp"), ["rot-added-1", "rot-added-2"]);
}

/// An edit made in the editor during Play to a component a script removed
/// is held until Play starts again; other edits still land.
#[test]
fn a_live_edit_to_a_removed_component_is_skipped() {
    let mut game = start(&stage(
        r#"STEPS = { function(h)
  h.find("rock"):remove_component("MeshRenderer")
  h.find("rock"):add_component("Light")
end }"#,
        vec![box_object("rock", [0.0; 3], [0.5; 3], None)],
    ));
    let authored = game.object("rock").components[0].clone();
    game.step(1);
    let patch = crate::component_runtime::LiveComponentPatch {
        components: vec![("rock".into(), authored)],
        ..Default::default()
    };
    game.engine
        .apply_live_patch(&mut game.runtime, &patch)
        .unwrap();
    assert_eq!(game.component_ids("rock"), ["rock-col", "rot-added-1"]);
    let unknown = crate::component_runtime::LiveComponentPatch {
        components: vec![(
            "rock".into(),
            part(json!({"id": "x", "enabled": true, "type": "decal"})),
        )],
        ..Default::default()
    };
    let error = game
        .engine
        .apply_live_patch(&mut game.runtime, &unknown)
        .unwrap_err();
    assert!(error.message.contains("unknown component x on rock"));
}

/// A tick with one add, one remove or one spawn among 10,000 drawn objects,
/// against a tick that changes nothing. Prints; asserts nothing about time.
#[test]
#[ignore = "explicit measurement; one component change among 10,000 objects"]
fn measure_one_change_among_ten_thousand_objects() {
    let steps = |act: &str| format!("each = function(h, step) {act} end");
    let run = |name: &str, act: &str| {
        let mut scene = stage(
            &steps(act),
            (0..10_000)
                .map(|index| {
                    let mut object = box_object(&format!("o{index}"), [0.0; 3], [0.5; 3], None);
                    object.components.truncate(1);
                    object.transform.translation =
                        [(index % 100) as f32, 0.0, (index / 100) as f32];
                    object
                })
                .collect(),
        );
        scene.objects.push(simple_object("seed", None));
        let mut game = start(&scene);
        game.step(4);
        let mut times: Vec<_> = (0..20)
            .map(|_| {
                let before = std::time::Instant::now();
                game.step(1);
                before.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "{name}: median {:.1} ms, worst {:.1} ms",
            times[10], times[19]
        );
    };
    run("nothing", "");
    run(
        "add",
        r#"h.find("o" .. step):add_component("Light", { enabled = false })"#,
    );
    run(
        "remove",
        r#"h.find("o" .. step):remove_component("MeshRenderer")"#,
    );
    run("spawn", r#"h.spawn(h.find("seed"), pose(0, 0, step))"#);
    run(
        "refused",
        r#"pcall(function() h.find("o1"):add_component("Light", { intensity = -1 }) end)"#,
    );
    if let Ok(load) = std::fs::read_to_string("/proc/loadavg") {
        println!("load {load}");
    }
}

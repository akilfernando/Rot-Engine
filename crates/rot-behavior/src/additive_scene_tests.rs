//! `host.load_additive`: a saved scene baked as a group, added beside the
//! running scene and removed again with `host.destroy`.
use std::collections::BTreeMap;

use rot_scene::component_scene::{scene_part, scene_part_key, Component, ComponentScene};
use rot_scene::{ColliderRole, PropertyValue, RigidBodyType};

use crate::lua_component_tests::{attach_file_script, simple_object};
use crate::physics::tests::{base_scene, box_object, rb_component};
use crate::{Engine, Limits};

/// A room: a floor, a sensor zone whose script reports what enters it, and a
/// crate that falls onto the floor through the zone.
fn room() -> ComponentScene {
    let mut room = base_scene();
    room.id = "room".into();
    // The running scene owns gravity; the part's own is ignored.
    room.gravity = Some([0.0, 50.0, 0.0]);
    room.objects
        .push(box_object("floor", [0.0, -0.5, 0.0], [5.0, 0.5, 5.0], None));
    let mut zone = box_object("zone", [0.0, 1.0, 0.0], [1.0, 1.0, 1.0], None);
    if let Component::Collider { role, .. } = &mut zone.components[1].kind {
        *role = ColliderRole::Sensor;
    }
    room.objects.push(zone);
    room.objects.push(box_object(
        "crate",
        [0.0, 4.0, 0.0],
        [0.25; 3],
        Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
    ));
    room.objects.push(simple_object("lamp", Some("zone")));
    attach_file_script(
        &mut room,
        "zone",
        "zone-script",
        "zone-src",
        "Assets/zone.lua",
        r#"
        return {
            properties = { lamp = "object" },
            on_start = function(_, props, host)
                assert(props.lamp.parent.id == host.self.id)
                host.log("room started " .. host.self.parent.name)
            end,
            on_trigger_enter = function(_, _, other, host)
                host.log("entered " .. other.name)
            end,
            on_destroy = function(_, _, host) host.log("room destroyed") end,
        }
        "#,
        BTreeMap::from([("lamp".into(), PropertyValue::ObjectRef(Some("lamp".into())))]),
    );
    room
}

/// A hub whose loader runs `code` with `props.room` naming the room.
fn hub(code: &str) -> ComponentScene {
    let mut hub = base_scene();
    hub.id = "hub".into();
    hub.gravity = Some([0.0, -9.81, 0.0]);
    hub.objects.push(simple_object("loader", None));
    attach_file_script(
        &mut hub,
        "loader",
        "loader-script",
        "loader-src",
        "Assets/loader.lua",
        code,
        BTreeMap::from([(
            "room".into(),
            PropertyValue::SceneRef(Some("room.scene.json".into())),
        )]),
    );
    hub.runtime_prefabs.insert(
        scene_part_key("room.scene.json"),
        scene_part("room.scene.json", room()).unwrap(),
    );
    // Round-trip as Play and builds carry it.
    let mut bytes = Vec::new();
    hub.write_json(&mut bytes).unwrap();
    ComponentScene::read_json(bytes.as_slice()).unwrap()
}

fn logs(run: &mut crate::Runtime) -> Vec<String> {
    run.take_script_logs()
        .into_iter()
        .map(|log| log.message)
        .collect()
}

fn find<'a>(run: &'a crate::Runtime, name: &str) -> Vec<&'a str> {
    run.component_scene()
        .unwrap()
        .objects
        .iter()
        .filter(|object| object.name == name)
        .map(|object| object.id.as_str())
        .collect()
}

const LOADER: &str = r#"
local first, second
return {
    properties = { room = "scene" },
    on_update = function(_, props, _, host)
        local frame = host.frame()
        if frame == 1 then
            first = host.load_additive(props.room)
            -- Queued like host.spawn: the root is filled in when the tick commits.
            assert(first.id == nil)
        elseif frame == 2 then
            local names = {}
            for _, child in ipairs(first:children()) do names[#names + 1] = child.name end
            table.sort(names)
            host.log(first.name .. " children " .. table.concat(names, ","))
        elseif frame == 40 then
            second = host.load_additive(props.room, {
                translation = {20, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1},
            })
        elseif frame == 42 then
            host.destroy(first)
        end
    end,
}
"#;

#[test]
fn a_loaded_scene_starts_once_runs_physics_and_unloads() {
    let scene = hub(LOADER);
    let authored = scene.objects.len();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(run.component_scene().unwrap().objects.len(), authored);

    engine.step(&mut run).unwrap();
    let roots = find(&run, "room");
    assert_eq!(roots.len(), 1, "the part's root is committed with the tick");
    assert_eq!(
        run.component_scene().unwrap().objects.len(),
        authored + 5,
        "root, floor, zone, crate and lamp"
    );
    assert!(
        logs(&mut run).is_empty(),
        "the part starts on the next step"
    );

    engine.step(&mut run).unwrap();
    let started = logs(&mut run);
    assert_eq!(
        started,
        ["room started room", "room children crate,floor,zone"],
        "{started:?}"
    );

    let start = run.object_translation(find(&run, "crate")[0]).unwrap();
    let mut seen = Vec::new();
    for _ in 3..40 {
        engine.step(&mut run).unwrap();
        seen.extend(logs(&mut run));
    }
    assert!(!seen.iter().any(|log| log.starts_with("room started")));
    assert_eq!(seen, ["entered crate"], "{seen:?}");
    let fallen = run.object_translation(find(&run, "crate")[0]).unwrap();
    assert!(
        fallen[1] < start[1] - 1.0,
        "the crate falls under the hub's gravity: {start:?} → {fallen:?}"
    );

    engine.step(&mut run).unwrap(); // frame 40: load again
    engine.step(&mut run).unwrap();
    assert_eq!(find(&run, "room").len(), 2, "the same scene loads twice");
    let zones = find(&run, "zone");
    assert_eq!(zones.len(), 2);
    assert_ne!(zones[0], zones[1]);
    assert_eq!(
        run.object_translation(find(&run, "room")[1]),
        Some([20.0, 0.0, 0.0])
    );
    let second = logs(&mut run);
    assert_eq!(second[0], "room started room", "{second:?}");
    assert_eq!(
        second
            .iter()
            .filter(|log| log.starts_with("room started"))
            .count(),
        1,
        "only the new copy starts: {second:?}"
    );
    assert_eq!(run.component_scene().unwrap().objects.len(), authored + 10);

    engine.step(&mut run).unwrap(); // frame 42: unload the first
    let unloaded = logs(&mut run);
    assert!(
        unloaded.contains(&"room destroyed".to_owned()),
        "{unloaded:?}"
    );
    assert_eq!(
        run.component_scene().unwrap().objects.len(),
        authored + 5,
        "unloading frees the part's rows"
    );

    // Reset returns to the authored world.
    let run = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(run.component_scene().unwrap().objects.len(), authored);
    assert!(find(&run, "room").is_empty());
}

#[test]
fn a_rejected_tick_loads_nothing() {
    let scene = hub(r#"
        return {
            properties = { room = "scene" },
            on_update = function(_, props, _, host)
                host.load_additive(props.room)
                error("tick rejected")
            end,
        }
        "#);
    let authored = scene.objects.len();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    let error = engine.step(&mut run).unwrap_err();
    assert!(error.message.contains("tick rejected"), "{}", error.message);
    assert_eq!(run.component_scene().unwrap().objects.len(), authored);
}

#[test]
fn load_additive_needs_a_scene_reference_baked_into_the_scene() {
    for (code, expected) in [
        (
            "host.load_additive(host.self)",
            "load_additive requires a scene reference property",
        ),
        (
            "host.load_additive(props.missing)",
            "Scene gone.scene.json is not part of this game",
        ),
    ] {
        let mut scene = hub(&format!(
            "return {{ properties = {{ room = \"scene\", missing = \"scene\" }},
                on_start = function(_, props, host) {code} end }}"
        ));
        let Component::Script { binding, .. } = &mut scene.objects[0].components[0].kind else {
            panic!("script");
        };
        binding.properties.insert(
            "missing".into(),
            PropertyValue::SceneRef(Some("gone.scene.json".into())),
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let error = engine.reset_component(&scene, 0).unwrap_err();
        assert!(error.message.contains(expected), "{}", error.message);
    }
}

/// `count` cubes with box colliders in a grid, half of them static blockers
/// and half sensors, as a scene of ordinary props.
fn props(scene: &mut ComponentScene, prefix: &str, count: usize) {
    for index in 0..count {
        let position = [(index % 100) as f32 * 2.0, 0.5, (index / 100) as f32 * 2.0];
        let mut object = box_object(&format!("{prefix}-{index}"), position, [0.5; 3], None);
        if index % 2 == 1 {
            if let Component::Collider { role, .. } = &mut object.components[1].kind {
                *role = ColliderRole::Sensor;
            }
        }
        scene.objects.push(object);
    }
}

/// P5B-129: a part holding an animated skinned character, a reflection
/// probe and a decal. Loaded, the character's Animator moves its bone and
/// its skin draws that bone, the probe and the decal reach the draw frame;
/// unloaded, all three are gone from it.
#[test]
fn a_part_with_a_skinned_character_a_probe_and_a_decal_loads_and_unloads_them() {
    use rot_scene::component_scene::{AnimatorStart, ComponentInstance, Geometry};
    use rot_scene::{AnimationBinding, Clip};
    use std::sync::Arc;

    let component = |id: &str, kind| ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    };
    let mut part = base_scene();
    part.id = "stage".into();
    let mut character = simple_object("character", None);
    character.components = vec![
        component(
            "character-animator",
            Component::Animator {
                binding: AnimationBinding {
                    clip: "clip-sway".into(),
                    looping: true,
                    targets: BTreeMap::from([("Rig/Arm".into(), "arm".into())]),
                },
                start_playback: AnimatorStart::OnPlay {},
                playback_speed: 1.0,
                state_machine: None,
                root_motion: None,
            },
        ),
        component(
            "character-mesh",
            Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cast_shadows: Default::default(),
            },
        ),
        component(
            "character-skin",
            Component::Skin {
                joints: vec!["arm".into()],
                inverse_bind_matrices: vec![glam::Mat4::IDENTITY.to_cols_array()],
            },
        ),
    ];
    part.objects.push(character);
    part.objects.push(simple_object("arm", Some("character")));
    let mut probe = simple_object("probe", None);
    probe.components.push(component(
        "probe-reflection",
        Component::ReflectionProbe(rot_scene::ReflectionProbe {
            panorama: Some("room-panorama".into()),
            ..Default::default()
        }),
    ));
    part.objects.push(probe);
    let mut decal = simple_object("decal", None);
    decal.components.push(component(
        "decal-mark",
        Component::Decal(rot_scene::decal::Decal::default()),
    ));
    part.objects.push(decal);

    let mut scene = hub(r#"
        local root
        return {
            properties = { room = "scene" },
            on_update = function(_, props, _, host)
                local frame = host.frame()
                if frame == 1 then
                    root = host.load_additive(props.room)
                elseif frame == 20 then
                    host.destroy(root)
                end
            end,
        }
        "#);
    scene.runtime_prefabs.insert(
        scene_part_key("room.scene.json"),
        scene_part("room.scene.json", part).unwrap(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    // The arm sways 0 to 4 along X over one looping second.
    let sway = Clip::decode(
        br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
            {"node":"Rig/Arm","property":"translation","interpolation":"linear",
             "times":[0.0,1.0],"values":[[0.0,0.0,0.0],[4.0,0.0,0.0]]}
        ]}"#,
    )
    .unwrap();
    engine.set_clips(BTreeMap::from([("clip-sway".into(), Arc::new(sway))]));
    let mut run = engine.reset_component(&scene, 0).unwrap();
    let decals = |run: &crate::Runtime| {
        run.draw_frame()
            .scene()
            .materials
            .keys()
            .filter(|id| id.starts_with("decal."))
            .count()
    };
    let shown = |run: &crate::Runtime| {
        let hierarchy = run.draw_frame().hierarchy().unwrap();
        (
            hierarchy.skin_matrices().len(),
            hierarchy.reflection_probes().len(),
            decals(run),
        )
    };
    assert_eq!(shown(&run), (0, 0, 0), "the hub has none of them");

    engine.step(&mut run).unwrap(); // frame 1 loads the part
    for _ in 2..12 {
        engine.step(&mut run).unwrap();
    }
    assert_eq!(find(&run, "room").len(), 1, "the part is loaded");
    assert_eq!(shown(&run), (1, 1, 1), "skin, probe and decal are drawn");
    let arm = find(&run, "arm")[0].to_owned();
    let before = run.object_translation(&arm).unwrap()[0];
    let joint = run.draw_frame().hierarchy().unwrap().skin_matrices()[0]
        .w_axis
        .x;
    assert!(
        (joint - before).abs() < 1e-4,
        "the skin draws the bone: {joint} vs {before}"
    );
    engine.step(&mut run).unwrap();
    let after = run.object_translation(&arm).unwrap()[0];
    assert!(
        (after - before - 4.0 / 60.0).abs() < 1e-4,
        "the Animator moves the bone: {before} → {after}"
    );
    let joint = run.draw_frame().hierarchy().unwrap().skin_matrices()[0]
        .w_axis
        .x;
    assert!((joint - after).abs() < 1e-4, "{joint} vs {after}");

    while run.tick() < 20 {
        engine.step(&mut run).unwrap();
    }
    assert!(find(&run, "room").is_empty(), "the part is unloaded");
    assert_eq!(shown(&run), (0, 0, 0), "nothing of it is drawn");
}

#[test]
#[ignore = "release timing; run on an idle machine with --release --ignored --nocapture"]
fn measure_loading_a_1000_object_part_into_a_5000_object_scene() {
    let mut part = base_scene();
    props(&mut part, "part", 1_000);
    let mut scene = base_scene();
    scene.gravity = Some([0.0, -9.81, 0.0]);
    props(&mut scene, "base", 5_000);
    scene.objects.push(simple_object("loader", None));
    attach_file_script(
        &mut scene,
        "loader",
        "loader-script",
        "loader-src",
        "Assets/loader.lua",
        r#"
        local root
        return {
            properties = { room = "scene" },
            on_update = function(_, props, _, host)
                local frame = host.frame()
                if frame % 4 == 1 then
                    root = host.load_additive(props.room, {
                        translation = {0, 0, 300}, rotation = {0, 0, 0}, scale = {1, 1, 1},
                    })
                elseif frame % 4 == 3 then
                    host.destroy(root)
                end
            end,
        }
        "#,
        BTreeMap::from([(
            "room".into(),
            PropertyValue::SceneRef(Some("part.scene.json".into())),
        )]),
    );
    scene.runtime_prefabs.insert(
        scene_part_key("part.scene.json"),
        scene_part("part.scene.json", part).unwrap(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    let authored = run.component_scene().unwrap().objects.len();
    let mut idle = Vec::new();
    let mut load = Vec::new();
    let mut unload = Vec::new();
    for _ in 0..40 {
        let before = run.component_scene().unwrap().objects.len();
        let start = std::time::Instant::now();
        engine.step(&mut run).unwrap();
        let elapsed = start.elapsed().as_secs_f64() * 1_000.0;
        let after = run.component_scene().unwrap().objects.len();
        match after.cmp(&before) {
            std::cmp::Ordering::Greater => {
                assert_eq!(after, authored + 1_001);
                load.push(elapsed);
            }
            std::cmp::Ordering::Less => unload.push(elapsed),
            std::cmp::Ordering::Equal => idle.push(elapsed),
        }
    }
    let median = |values: &mut Vec<f64>| {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    };
    println!(
        "{}",
        serde_json::json!({
            "base_objects": authored,
            "part_objects": 1_001,
            "load_tick_median_ms": median(&mut load),
            "unload_tick_median_ms": median(&mut unload),
            "idle_tick_median_ms": median(&mut idle),
        })
    );
}

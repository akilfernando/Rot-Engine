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
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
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

fn part(id: &str, kind: Component) -> rot_scene::component_scene::ComponentInstance {
    rot_scene::component_scene::ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

/// A director whose Timeline moves `mover` from x 0 to x 4 over two
/// seconds, as it starts.
fn director_and_mover(scene: &mut ComponentScene, parent: Option<&str>) {
    use rot_scene::timeline::{Timeline, TimelineKey, TimelineTrack};
    use rot_scene::Transform;
    let mut director = simple_object("director", parent);
    let at = |x: f32| Transform {
        translation: [x, 0.0, 0.0],
        ..Transform::default()
    };
    director.components.push(part(
        "director-timeline",
        Component::Timeline(Timeline {
            duration: 2.0,
            tracks: vec![TimelineTrack {
                target: "mover".into(),
                keys: vec![
                    TimelineKey::at(0.0, &at(0.0)),
                    TimelineKey::at(2.0, &at(4.0)),
                ],
            }],
            ..Timeline::default()
        }),
    ));
    scene.objects.push(director);
    scene.objects.push(simple_object("mover", parent));
}

/// P5B-157: a loaded scene's canvas is drawn, its Button takes a click, and
/// unloading the scene removes its UI.
#[test]
fn a_loaded_scene_s_canvas_shows_takes_a_click_and_unloads() {
    use rot_scene::game_ui::{UiButton, UiCanvas, UiInput, UiRect, UiText};
    let mut room = base_scene();
    room.id = "prompt-room".into();
    let mut canvas = simple_object("prompt", None);
    canvas.components.push(part(
        "prompt-canvas",
        Component::UiCanvas(UiCanvas::default()),
    ));
    let mut button = simple_object("open", Some("prompt"));
    button.components.extend([
        part("open-rect", Component::UiRect(UiRect::default())),
        part("open-button", Component::UiButton(UiButton::default())),
        part(
            "open-text",
            Component::UiText(UiText {
                text: "Open".into(),
                ..UiText::default()
            }),
        ),
    ]);
    room.objects.extend([canvas, button]);
    attach_file_script(
        &mut room,
        "open",
        "open-script",
        "open-src",
        "Assets/open.lua",
        r#"return { on_click = function(_, _, host) host.log("clicked " .. host.self.name) end }"#,
        BTreeMap::new(),
    );
    let mut scene = hub(r#"
        local root
        return {
            properties = { room = "scene" },
            on_update = function(_, props, _, host)
                local frame = host.frame()
                if frame == 1 then
                    root = host.load_additive(props.room)
                elseif frame == 10 then
                    host.destroy(root)
                end
            end,
        }
        "#);
    scene.runtime_prefabs.insert(
        scene_part_key("room.scene.json"),
        scene_part("room.scene.json", room).unwrap(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    assert!(run.draw_frame().ui().is_none(), "the hub has no UI");
    for _ in 0..3 {
        engine.step(&mut run).unwrap();
    }
    let open = find(&run, "open")[0].to_owned();
    let ui = run.draw_frame().ui().expect("the loaded canvas is drawn");
    assert_eq!(ui.plan.layers.len(), 1);
    assert_eq!(ui.plan.layers[0].canvas, find(&run, "prompt")[0]);
    assert!(ui.plan.layers[0].rows[0].elements.iter().any(|element| {
        matches!(element, rot_scene::game_ui::UiElement::Text { value, .. } if value.text == "Open")
    }));
    assert!(ui.button(&open).is_some());
    let devices = rot_scene::input::InputDevices::default();
    logs(&mut run);
    assert!(engine
        .dispatch_game_ui(&mut run, &UiInput::Click(open.clone()), &devices)
        .unwrap());
    assert_eq!(logs(&mut run), ["clicked open"]);

    while run.tick() < 10 {
        engine.step(&mut run).unwrap();
    }
    assert!(find(&run, "prompt").is_empty(), "the part is unloaded");
    assert!(run.draw_frame().ui().is_none(), "its canvas is gone");
    assert!(!engine
        .dispatch_game_ui(&mut run, &UiInput::Click(open), &devices)
        .unwrap());
}

/// P5B-157: each loaded copy's Timeline moves that copy's own object, and
/// a copy loaded later starts from its own beginning.
#[test]
fn a_loaded_scene_s_timeline_moves_its_own_object_and_two_loads_stay_apart() {
    let mut room = base_scene();
    room.id = "moving-room".into();
    director_and_mover(&mut room, None);
    let mut scene = hub(r#"
        return {
            properties = { room = "scene" },
            on_update = function(_, props, _, host)
                local frame = host.frame()
                if frame == 1 then
                    host.load_additive(props.room)
                elseif frame == 21 then
                    host.load_additive(props.room, {
                        translation = {20, 0, 0}, rotation = {0, 0, 0}, scale = {1, 1, 1},
                    })
                end
            end,
        }
        "#);
    scene.runtime_prefabs.insert(
        scene_part_key("room.scene.json"),
        scene_part("room.scene.json", room).unwrap(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    while run.tick() < 21 {
        engine.step(&mut run).unwrap();
    }
    let first = find(&run, "mover")[0].to_owned();
    let moved = run.object_translation(&first).unwrap()[0];
    assert!(moved > 0.3 && moved < 1.0, "the first copy moves: {moved}");
    while run.tick() < 41 {
        engine.step(&mut run).unwrap();
    }
    let movers = find(&run, "mover");
    assert_eq!(movers.len(), 2);
    let second = movers
        .into_iter()
        .find(|id| *id != first)
        .unwrap()
        .to_owned();
    let (a, b) = (
        run.object_translation(&first).unwrap()[0],
        run.object_translation(&second).unwrap()[0],
    );
    assert!(b > 0.2, "the second copy moves its own object: {b}");
    assert!(
        a - b > 0.5,
        "the copies keep their own time: first {a}, second {b}"
    );
    let directors = find(&run, "director");
    let timelines: std::collections::BTreeSet<_> = directors
        .iter()
        .filter_map(|id| {
            run.component_scene()
                .unwrap()
                .objects
                .iter()
                .find(|object| object.id == *id)
                .map(|object| object.components[0].id.clone())
        })
        .collect();
    assert_eq!(timelines.len(), 2, "two timelines with their own IDs");
}

/// P5B-157: a prefab spawned with `host.spawn` plays its Timeline on the
/// spawned copy.
#[test]
fn a_spawned_prefab_s_timeline_moves_the_instance() {
    use rot_scene::component_scene::RuntimePrefab;
    let mut prefab = base_scene();
    prefab.id = "set".into();
    prefab.objects.push(simple_object("set", None));
    director_and_mover(&mut prefab, Some("set"));
    let mut scene = base_scene();
    scene.id = "spawner".into();
    scene.objects.push(simple_object("spawner", None));
    attach_file_script(
        &mut scene,
        "spawner",
        "spawner-script",
        "spawner-src",
        "Assets/spawner.lua",
        r#"return {
            properties = { set = "prefab" },
            on_start = function(_, props, host)
                host.spawn(props.set, { translation = {0, 0, 5}, rotation = {0, 0, 0}, scale = {1, 1, 1} })
            end,
        }"#,
        BTreeMap::from([("set".into(), PropertyValue::PrefabRef(Some("set".into())))]),
    );
    scene
        .runtime_prefabs
        .insert("set".into(), RuntimePrefab::new("set", prefab).unwrap());
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..30 {
        engine.step(&mut run).unwrap();
    }
    let movers = find(&run, "mover");
    assert_eq!(movers.len(), 1);
    let x = run.object_translation(movers[0]).unwrap()[0];
    assert!(x > 0.5 && x < 4.0, "the spawned copy's mover moves: {x}");
}

/// P5B-157, stated in the guide: a loaded scene's Timeline that cuts to the
/// scene's own camera takes the view from the running scene's gameplay
/// camera, keeps it after the Timeline ends, and the view returns to the
/// gameplay camera when the scene is unloaded. Loading alone does not take
/// the view.
#[test]
fn a_loaded_scene_s_camera_cut_takes_the_view_until_it_is_unloaded() {
    use rot_scene::timeline::{Timeline, TimelineCameraCut};
    let camera = |id: &str| {
        serde_json::from_value::<rot_scene::component_scene::ComponentInstance>(
            serde_json::json!({"id": id, "enabled": true, "type": "camera",
                "view": {"type": "transform_perspective", "vertical_fov_degrees": 40.0}}),
        )
        .unwrap()
    };
    let mut room = base_scene();
    room.id = "shot-room".into();
    let mut shot = simple_object("shot", None);
    shot.components.push(camera("shot-camera"));
    let mut director = simple_object("director", None);
    director.components.push(part(
        "director-timeline",
        Component::Timeline(Timeline {
            duration: 0.5,
            camera_cuts: vec![TimelineCameraCut {
                time: 0.25,
                camera: "shot-camera".into(),
                blend: 0.0,
            }],
            ..Timeline::default()
        }),
    ));
    room.objects.extend([shot, director]);
    let mut scene = hub(r#"
        local root
        return {
            properties = { room = "scene" },
            on_update = function(_, props, _, host)
                local frame = host.frame()
                if frame == 1 then
                    root = host.load_additive(props.room)
                elseif frame == 60 then
                    host.destroy(root)
                end
            end,
        }
        "#);
    let mut main = simple_object("main", None);
    main.components.push(camera("main-camera"));
    scene.objects.push(main);
    scene.gameplay_camera = Some("main-camera".into());
    scene.runtime_prefabs.insert(
        scene_part_key("room.scene.json"),
        scene_part("room.scene.json", room).unwrap(),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut run = engine.reset_component(&scene, 0).unwrap();
    let active = |run: &crate::Runtime| {
        run.draw_frame()
            .active_camera()
            .unwrap()
            .component_id
            .to_string()
    };
    assert_eq!(active(&run), "main-camera");
    for _ in 0..3 {
        engine.step(&mut run).unwrap();
    }
    assert_eq!(find(&run, "shot").len(), 1);
    assert_eq!(active(&run), "main-camera", "loading alone keeps the view");
    while run.tick() < 30 {
        engine.step(&mut run).unwrap();
    }
    let shot = active(&run);
    assert_ne!(shot, "main-camera", "the cut takes the view");
    assert_ne!(shot, "shot-camera", "to the loaded copy's own camera");
    while run.tick() < 59 {
        engine.step(&mut run).unwrap();
    }
    assert_eq!(active(&run), shot, "the view stays after the Timeline ends");
    engine.step(&mut run).unwrap();
    assert!(find(&run, "shot").is_empty());
    assert_eq!(active(&run), "main-camera", "unloading gives it back");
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

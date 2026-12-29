//! Blend shape weights in a running scene: the clips of an Animator, its
//! cross-fades and layers, a Timeline's clip, a script, an edit made during
//! Play and a Play Check.
use std::collections::BTreeMap;
use std::sync::{atomic::AtomicBool, Arc};

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::{Clip, ShapeWeights};
use serde_json::{json, Value};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, LiveComponentPatch, Runtime};

const DT: f64 = 0.125;

/// A triangle whose shapes lift its corners.
fn mesh(names: &[&str]) -> Arc<rot_assets::Mesh> {
    let mut mesh = rot_assets::parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    mesh.shapes = names
        .iter()
        .enumerate()
        .map(|(index, name)| rot_assets::MeshShape {
            name: (*name).into(),
            vertices: vec![index as u32 % 3],
            positions: vec![[0.0, 0.0, 0.5]],
            normals: vec![[0.0; 3]],
        })
        .collect();
    Arc::new(mesh)
}

/// A second of the Head's weights going from the first number to the second,
/// with a nod so that the clip has a pose as well.
fn clip(shapes: &[(&str, f32, f32)]) -> Arc<Clip> {
    let names: Vec<_> = shapes.iter().map(|(name, ..)| *name).collect();
    let key = |at: usize| -> Vec<f32> {
        let ends = shapes.iter().map(|(_, from, to)| [*from, *to][at]);
        ends.collect()
    };
    let tracks = json!([{"node":"Hero/Head","property":"translation","interpolation":"linear",
        "times":[0.0,1.0],"values":[[0.0,0.0,0.0],[0.0,1.0,0.0]]}]);
    let mut file = json!({"format":"rot-clip","version":1,"duration":1.0,"tracks":tracks});
    if !shapes.is_empty() {
        file["shapes"] = json!([{"node":"Hero/Head","names":names,"interpolation":"linear",
            "times":[0.0,1.0],"values":[key(0), key(1)]}]);
    }
    Arc::new(Clip::decode(&serde_json::to_vec(&file).unwrap()).unwrap())
}

fn component(value: Value) -> ComponentInstance {
    serde_json::from_value(value).unwrap()
}

fn face(id: &str, asset: &str, shapes: Value) -> ComponentInstance {
    component(json!({"id":id,"enabled":true,"type":"mesh_renderer",
        "geometry":{"type":"imported","asset":asset},"tint":[1,1,1,1],"shapes":shapes}))
}

/// A hero whose Head shows a face and, as a child, the second surface of the
/// same mesh; its Hat is a model node of its own with a shape of the same
/// name, and a statue beside it has the same face.
fn scene(animator: Value) -> ComponentScene {
    let mut scene = empty_component_scene("faces");
    for (id, parent) in [
        ("rig", None),
        ("hero", Some("rig")),
        ("head", Some("hero")),
        ("head-lids", Some("head")),
        ("hat", Some("head")),
        ("statue", None),
    ] {
        scene.objects.push(simple_object(id, parent));
    }
    let faces = [
        ("head", "face", json!({"Frown":0.25})),
        ("head-lids", "lids", json!({})),
        ("hat", "lids", json!({"Blink":0.5})),
        ("statue", "face", json!({})),
    ];
    for (id, asset, shapes) in faces {
        let object = scene.objects.iter_mut().find(|o| o.id == id).unwrap();
        object
            .components
            .push(face(&format!("{id}-mesh"), asset, shapes));
    }
    let mut animator_component = json!({"id":"hero-anim","enabled":true,"type":"animator",
        "binding":{"clip":"smile","looping":true,"targets":{
            "Hero":"hero","Hero/Head":"head","Hero/Head/Hat":"hat"}}});
    let fields = animator_component.as_object_mut().unwrap();
    fields.extend(animator.as_object().unwrap().clone());
    scene.objects[0]
        .components
        .push(component(animator_component));
    scene.validate().unwrap();
    scene
}

fn engine() -> Engine {
    let mut engine = Engine::new(Limits {
        fixed_dt: DT,
        ..Limits::default()
    })
    .unwrap();
    engine.set_collision_meshes(Arc::new(
        [
            ("face".to_owned(), mesh(&["Smile", "Frown", "Blink"])),
            ("lids".to_owned(), mesh(&["Blink"])),
        ]
        .into(),
    ));
    let clips = [
        ("smile", clip(&[("Smile", 0.0, 1.0), ("Blink", 1.0, 0.0)])),
        ("grin", clip(&[("Smile", 1.0, 1.0)])),
        ("sad", clip(&[("Frown", 1.0, 1.0)])),
        ("nod", clip(&[])),
        ("wink", clip(&[("Blink", 0.5, 1.0)])),
    ];
    engine.set_clips(clips.map(|(id, clip)| (id.to_owned(), clip)).into());
    engine
}

/// The weights a renderer draws with.
fn drawn(runtime: &Runtime, component: &str) -> ShapeWeights {
    let world = runtime.component_world.as_ref().unwrap();
    let draw = runtime.draw_frame();
    let mut row = 0;
    for (index, object) in world.scene.objects.iter().enumerate() {
        for part in &object.components {
            if !matches!(part.kind, Component::MeshRenderer { .. }) || !part.enabled {
                continue;
            }
            if !world.hierarchy.effectively_enabled[index] {
                continue;
            }
            if part.id == component {
                let rows = draw.hierarchy().unwrap().shape_rows();
                return rows.row(row).cloned().unwrap_or_default();
            }
            row += 1;
        }
    }
    panic!("no renderer {component}");
}

fn close(weights: &ShapeWeights, expected: &[(&str, f32)]) {
    for name in ["Smile", "Frown", "Blink"] {
        let wanted = expected
            .iter()
            .find(|(known, _)| *known == name)
            .map_or(0.0, |(_, weight)| *weight);
        let got = weights.get(name);
        assert!((got - wanted).abs() < 1e-5, "{name} is {got}, not {wanted}");
    }
}

fn states(names: &[&str], layers: Value) -> Value {
    let states: Vec<_> = names
        .iter()
        .map(|name| json!({"name":name,"clip":name}))
        .collect();
    json!({"state_machine":{"entry_state":names[0],"states":states,"layers":layers,
        "parameters":{"wave":{"type":"float","default":1.0},"mood":{"type":"float","default":0.25}}}})
}

fn script(scene: &mut ComponentScene, object: &str, body: &str) {
    let code = format!(
        "return {{ on_update = function(transform, props, dt, host)\n\
         local face = host.find('head') and host.find('head'):component('MeshRenderer')\n\
         local tick = host.frame()\n{body}\nend }}"
    );
    attach_file_script(
        scene,
        object,
        "script",
        "script-src",
        "Scripts/face.lua",
        &code,
        BTreeMap::new(),
    );
}

#[test]
fn a_clip_moves_the_shapes_of_its_node_and_of_that_nodes_other_surfaces() {
    let scene = scene(json!({}));
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    close(&drawn(&runtime, "head-mesh"), &[("Frown", 0.25)]);
    for tick in 1..=12 {
        engine.step(&mut runtime).unwrap();
        let time = (tick as f32 * DT as f32) % 1.0;
        close(
            &drawn(&runtime, "head-mesh"),
            &[("Smile", time), ("Blink", 1.0 - time), ("Frown", 0.25)],
        );
        close(&drawn(&runtime, "head-lids-mesh"), &[("Blink", 1.0 - time)]);
        close(&drawn(&runtime, "hat-mesh"), &[("Blink", 0.5)]);
        close(&drawn(&runtime, "statue-mesh"), &[]);
    }
}

/// From one state to another over half a second; a clip without a track for
/// a shape leaves it at the scene's weight.
#[test]
fn a_cross_fade_blends_weights_and_a_clip_without_them_gives_the_scenes() {
    for (to, smile, frown) in [("sad", 0.0, 1.0), ("nod", 0.0, 0.25)] {
        let mut scene = scene(states(&["grin", to], json!([])));
        script(
            &mut scene,
            "rig",
            &format!("if tick == 2 then host.self:component('Animator'):play('{to}', 0.5) end"),
        );
        let mut engine = engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut seen = Vec::new();
        for _ in 0..12 {
            engine.step(&mut runtime).unwrap();
            let weights = drawn(&runtime, "head-mesh");
            let blend = weights.get("Smile");
            // The two shapes keep to one cross-fade.
            let expected = frown + (0.25 - frown) * blend;
            assert!(
                (weights.get("Frown") - expected).abs() < 1e-5,
                "{weights:?}"
            );
            seen.push(blend);
        }
        assert_eq!(seen[0], 1.0, "{to}: {seen:?}");
        assert!(
            seen.iter().any(|w| (0.2..0.8).contains(w)),
            "{to}: {seen:?}"
        );
        assert!(seen.windows(2).all(|pair| pair[1] <= pair[0]), "{seen:?}");
        assert_eq!(*seen.last().unwrap(), smile, "{to}: {seen:?}");
    }
}

#[test]
fn a_blend_tree_mixes_the_weights_of_its_clips() {
    let mut animator = states(&["mix"], json!([]));
    animator["state_machine"]["states"] = json!([{"name":"mix","blend":{"parameter":"mood",
        "children":[{"clip":"grin","threshold":0.0},{"clip":"sad","threshold":1.0}]}}]);
    let scene = scene(animator);
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    // A quarter of the way: Smile 1 to 0, Frown the scene's 0.25 to 1.
    close(
        &drawn(&runtime, "head-mesh"),
        &[("Smile", 0.75), ("Frown", 0.4375)],
    );
}

#[test]
fn a_layer_moves_the_shapes_inside_its_mask_by_its_weight() {
    let layer = |mask: &str, weight: f32, blending: &str| {
        json!([{"name":"Wink","clip":"wink","mask_root":mask,"weight":weight,
            "blending":blending}])
    };
    // At the first tick the wink is at 0.125 s: 0.5625, or 0.0625 over its
    // first frame.
    for (mask, weight, blending, blink) in [
        ("Hero", 1.0, "override", 0.5625),
        ("Hero/Head", 0.5, "override", 0.28125),
        ("Hero/Head", 1.0, "additive", 0.0625),
        ("Hero/Head/Hat", 1.0, "override", 0.0),
    ] {
        let scene = scene(states(&["grin"], layer(mask, weight, blending)));
        let mut engine = engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        close(
            &drawn(&runtime, "head-mesh"),
            &[("Smile", 1.0), ("Frown", 0.25), ("Blink", blink)],
        );
    }
}

#[test]
fn a_scripts_weight_wins_its_tick_and_stays_where_no_clip_plays() {
    let mut scene = scene(json!({}));
    script(
        &mut scene,
        "statue",
        r#"
        if tick == 1 then
            local names = face:shape_names()
            assert(#names == 3 and names[1] == "Smile" and names[3] == "Blink")
            assert(face:shape("Frown") == 0.25, "the scene's weight")
            face:set_shape("Smile", 0.75)
            face:set_shape("Frown", 7)
            assert(face:shape("Frown") == 0.25, "read back after the tick")
        elseif tick == 2 then
            assert(face:shape("Smile") == 0.75 and face:shape("Frown") == 1)
        elseif tick == 4 then
            face:set_shape("Frown", -1)
        end"#,
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 1..=5 {
        engine.step(&mut runtime).unwrap();
        let time = tick as f32 * DT as f32;
        let smile = if tick == 1 { 0.75 } else { time };
        let frown = if tick < 4 { 1.0 } else { 0.0 };
        close(
            &drawn(&runtime, "head-mesh"),
            &[("Smile", smile), ("Blink", 1.0 - time), ("Frown", frown)],
        );
    }
    // The scene is as it was; a new Play starts from it.
    let fresh = engine.reset_component(&scene, 0).unwrap();
    close(&drawn(&fresh, "head-mesh"), &[("Frown", 0.25)]);
}

#[test]
fn shape_calls_name_what_is_wrong() {
    for (call, message) in [
        (
            "face:set_shape('Grin', 1)",
            "no blend shape \"Grin\"; this mesh has Smile, Frown, Blink",
        ),
        ("face:shape('grin')", "no blend shape \"grin\""),
        ("face:set_shape('Smile', 0/0)", "expects a finite weight"),
        ("face:set_shape('Smile', 'much')", "set_shape"),
    ] {
        let mut scene = scene(json!({}));
        script(&mut scene, "statue", call);
        let mut engine = engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        close(&drawn(&runtime, "head-mesh"), &[("Frown", 0.25)]);
    }
}

#[test]
fn a_frozen_game_holds_the_face() {
    let mut scene = scene(json!({}));
    script(
        &mut scene,
        "statue",
        "if tick == 2 then face:set_shape('Frown', 1) host.set_time_scale(0) end",
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    for _ in 0..4 {
        engine.step(&mut runtime).unwrap();
        close(
            &drawn(&runtime, "head-mesh"),
            &[("Smile", 0.25), ("Blink", 0.75), ("Frown", 1.0)],
        );
    }
}

#[test]
fn a_destroyed_head_ends_its_shapes_and_the_clip_plays_on() {
    let mut scene = scene(json!({}));
    script(
        &mut scene,
        "statue",
        "if tick == 3 then host.destroy(host.find('head')) end",
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
    }
    let world = runtime.component_world.as_ref().unwrap();
    assert!(!world.object_indices.contains_key("head"));
    assert!(world.visual_overrides.shapes.is_empty());
}

#[test]
fn a_timeline_clip_shows_its_weights_over_the_animators() {
    let mut scene = scene(json!({}));
    let mut director = simple_object("director", None);
    director.components.push(component(json!({
        "id":"director-timeline","enabled":true,"type":"timeline","duration":1.0,
        "clips":[{"time":0.25,"length":0.25,"animator":"hero-anim","clip":"wink"}]
    })));
    scene.objects.push(director);
    scene.validate().unwrap();
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 1..=6 {
        engine.step(&mut runtime).unwrap();
        let time = tick as f32 * DT as f32;
        // Tick k shows Timeline time (k - 1) / 8.
        let wink = match tick {
            3 => 0.5,
            4 => 0.5625,
            _ => 1.0 - time,
        };
        close(
            &drawn(&runtime, "head-mesh"),
            &[("Smile", time), ("Blink", wink), ("Frown", 0.25)],
        );
    }
}

#[test]
fn an_edit_during_play_changes_the_weights_it_names_only() {
    let mut scene = scene(json!({}));
    script(
        &mut scene,
        "hero",
        "local statue = host.find('statue'):component('MeshRenderer')\n\
         if tick == 1 then statue:set_shape('Smile', 0.5) statue:set_shape('Blink', 1) end",
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    engine
        .apply_live_patch(
            &mut runtime,
            &LiveComponentPatch {
                components: vec![(
                    "statue".into(),
                    face("statue-mesh", "face", json!({"Frown":0.75,"Smile":0.125})),
                )],
                ..Default::default()
            },
        )
        .unwrap();
    let expected = [("Smile", 0.125), ("Blink", 1.0), ("Frown", 0.75)];
    close(&drawn(&runtime, "statue-mesh"), &expected);
    engine.step(&mut runtime).unwrap();
    close(&drawn(&runtime, "statue-mesh"), &expected);
}

#[test]
fn two_runs_are_equal_and_a_saved_play_check_replays_the_face() {
    use crate::play_check::{self, *};
    let mut scene = scene(states(&["smile", "sad"], json!([])));
    // The statue stands as high as the face smiles, which a check can read.
    script(
        &mut scene,
        "statue",
        "if tick == 4 then host.find('rig'):component('Animator'):play('sad', 0.5) end\n\
         face:set_shape('Blink', tick / 16)\n\
         transform.translation[2] = face:shape('Smile') + face:shape('Blink')",
    );
    let run = || {
        let mut engine = engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        (0..8)
            .map(|_| {
                engine.step(&mut runtime).unwrap();
                drawn(&runtime, "head-mesh")
            })
            .collect::<Vec<_>>()
    };
    let seen = run();
    assert_eq!(run(), seen, "bit for bit");
    // The script reads what the tick before drew.
    let height = f64::from(seen[6].get("Smile")) + f64::from(seen[6].get("Blink"));
    assert!(height > 0.4, "{seen:?}");
    let engine = engine();
    let identity = CheckIdentity::for_saved_scene(
        "a".repeat(64),
        &scene.actions,
        "b".repeat(64),
        (DT * 1e9) as u64,
    )
    .unwrap();
    let case = |expected: f64| PlayCheck {
        format: play_check::FORMAT.into(),
        version: play_check::VERSION,
        name: "The face".into(),
        identity: identity.clone(),
        frames: vec![Default::default(); 8],
        expectations: vec![Expectation {
            select: Selection::Translation {
                object_id: "statue".into(),
            },
            comparison: Comparison::Equals {
                expected: rot_scene::StateValue::Vec3([0.0, expected, 0.0]),
                tolerance: Some(1e-6),
            },
        }],
        scene_load: None,
    };
    let check = |case: &PlayCheck| {
        // As saved: written and read back.
        let case = PlayCheck::decode(&case.encode().unwrap()).unwrap();
        run_component_with_assets(
            &scene,
            &case,
            identity.clone(),
            &engine.clips,
            Arc::clone(&engine.collision_meshes),
            Default::default(),
            Arc::new(AtomicBool::new(false)),
        )
    };
    for _ in 0..2 {
        let report = check(&case(height));
        assert_eq!(report.status, Status::Passed, "{report:?}");
        let wrong = check(&case(height + 0.01));
        assert_ne!(wrong.status, Status::Passed, "{wrong:?}");
    }
}

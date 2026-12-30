//! Loose bones beside what else moves a character: IK, layers, root motion,
//! skins, saves, flat rigs, other games, and the pull towards the clip.
use super::*;
use crate::SceneSession;
use rot_scene::component_scene::ComponentInstance;
use rot_support::save_data::SaveStore;

pub(super) fn clip(seconds: f64, tracks: Value) -> Arc<Clip> {
    let file = json!({"format": "rot-clip", "version": 1, "duration": seconds, "tracks": tracks});
    Arc::new(Clip::decode(&serde_json::to_vec(&file).unwrap()).unwrap())
}

pub(super) fn still(node: &str, axis: DVec3, angle: f64) -> Value {
    json!({"node": node, "property": "rotation", "interpolation": "linear",
        "times": [0.0], "values": [DQuat::from_axis_angle(axis, angle).to_array()]})
}

pub(super) fn part<'a>(scene: &'a mut ComponentScene, id: &str) -> &'a mut Vec<ComponentInstance> {
    let object = scene.objects.iter_mut().find(|object| object.id == id);
    &mut object.unwrap().components
}

pub(super) fn component(value: Value) -> ComponentInstance {
    serde_json::from_value(value).unwrap()
}

pub(super) fn animator(scene: &mut ComponentScene) -> &mut ComponentInstance {
    &mut part(scene, "rig")[0]
}

fn play(engine: &mut Engine, scene: &ComponentScene, ticks: usize) -> Runtime {
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    steps(engine, &mut runtime, ticks);
    runtime
}

/// How far a bone is turned from where the same game without loose bones has
/// it, at the most over a second after the arm has settled.
fn apart(engine: &mut Engine, loose: &ComponentScene, plain: &ComponentScene, id: &str) -> f64 {
    let mut runtime = play(engine, loose, 120);
    let mut other = play(engine, plain, 120);
    let mut most = 0.0_f64;
    for _ in 0..60 {
        steps(engine, &mut runtime, 1);
        steps(engine, &mut other, 1);
        most = most.max(turn(&runtime, id).angle_between(turn(&other, id)));
    }
    most
}

#[test]
fn a_loose_bone_is_pulled_to_the_clip_harder_as_its_weight_falls() {
    let mut engine = run_engine();
    let plain = arms(&[("", 0.0)], &running(""));
    let mut off = |options: &str| {
        let script = running(&format!("if tick == 20 then arm({options}) end"));
        apart(&mut engine, &arms(&[("", 0.0)], &script), &plain, "upper")
    };
    let (limp, half, most) = (off("1"), off("0.5"), off("0.05"));
    let (weak, strong) = (off("0.5, {strength = 2}"), off("0.5, {strength = 20}"));
    eprintln!("off the clip: 1 {limp}, 0.5 {half}, 0.05 {most}, weak {weak}, strong {strong}");
    assert!(limp > 0.5, "nothing pulls at 1: {limp}");
    assert!(half < limp * 0.7 && most < half, "{half} {most}");
    assert!(most < 0.12, "close to the clip at 0.05: {most}");
    assert!(strong < half && half < weak, "{weak} {half} {strong}");
}

#[test]
fn a_hit_arm_swings_away_and_is_the_clips_again() {
    let hit = r#"if tick == 20 then
            arm(1)
            host.find("upper"):component("RigidBody"):add_impulse({3, 0, 0})
            arm(0, {seconds = 0.6})
        end"#;
    let (mut engine, mut runtime) = start(&running(hit));
    let (mut plain_engine, mut plain) = start(&running(""));
    let mut off = Vec::new();
    for tick in 1..=80 {
        engine.step(&mut runtime).unwrap();
        plain_engine.step(&mut plain).unwrap();
        off.push(turn(&runtime, "upper").angle_between(turn(&plain, "upper")));
        let loose = is_loose(&runtime, "upper");
        // Let go and given back over 0.6 s, 36 ticks.
        assert_eq!(loose, (20..56).contains(&tick), "tick {tick}");
    }
    let most = off.iter().copied().fold(0.0, f64::max);
    assert!(most > 0.5, "the hit shows: {most}");
    assert!(
        off[54] < 0.2,
        "nearly back when physics lets go: {}",
        off[54]
    );
    assert_eq!(off[79], 0.0, "and exactly the clip's after that");
}

/// The arms' scene with a Two Bone IK that holds the hand out in front.
pub(super) fn reaching(script: &str) -> ComponentScene {
    let mut scene = arms(&[("", 0.0)], script);
    let mut target = scene.objects[0].clone();
    target.id = "reach".into();
    target.parent = Some("spine".into());
    target.components.clear();
    target.transform.translation = [0.25, 0.35, 0.4];
    scene.objects.push(target);
    part(&mut scene, "hand").push(component(
        json!({"id": "hand-ik", "enabled": true, "type": "two_bone_ik", "target": "reach"}),
    ));
    scene
}

#[test]
fn ik_and_layers_shape_what_a_loose_bone_is_pulled_to() {
    let pulled = running("if tick == 20 then arm(0.02, {strength = 12}) end");
    // Two Bone IK holds the hand out in front.
    let mut engine = run_engine();
    let (loose, plain) = (reaching(&pulled), reaching(&running("")));
    let without = arms(&[("", 0.0)], &running(""));
    assert!(apart(&mut engine, &plain, &without, "upper") > 0.5);
    let off = apart(&mut engine, &loose, &plain, "upper");
    assert!(off < 0.15, "pulled to the pose IK makes: {off}");

    // A layer over the arm raises it.
    let raised = clip(0.8, json!([still("Upper", DVec3::Z, 1.2)]));
    engine.set_clips([(RUN.to_owned(), run_clip()), ("raised".into(), raised)].into());
    let layered = |script: &str| {
        let mut scene = arms(&[("", 0.0)], script);
        let Component::Animator { state_machine, .. } = &mut animator(&mut scene).kind else {
            unreachable!();
        };
        *state_machine = Some(
            serde_json::from_value(json!({
                "entry_state": "Run",
                "states": [{"name": "Run", "clip": RUN, "looping": true}],
                "transitions": [],
                "layers": [{"name": "Raise", "clip": "raised", "mask_root": "Upper", "weight": 1.0}]
            }))
            .unwrap(),
        );
        scene.validate().unwrap();
        scene
    };
    let (loose, plain) = (layered(&pulled), layered(&running("")));
    assert!(apart(&mut engine, &plain, &without, "upper") > 0.5);
    let off = apart(&mut engine, &loose, &plain, "upper");
    assert!(off < 0.15, "pulled to the pose the layer makes: {off}");
}

#[test]
fn root_motion_goes_on_over_a_loose_arm_and_stops_with_loose_hips() {
    let walk = clip(
        0.5,
        json!([{"node": "Hips", "property": "translation", "interpolation": "linear",
            "times": [0.0, 0.5], "values": [[0.0, 1.0, 0.0], [0.0, 1.0, 1.0]]}]),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_clips([(RUN.to_owned(), walk)].into());
    let mut walked = |bone: &str| {
        let script = format!(
            r#"return {{ on_update = function(_, _, _, host)
                local animator = host.find("rig"):component("Animator")
                if "{bone}" ~= "" then animator:set_loose(host.find("{bone}"), 1) end
            end }}"#
        );
        let mut scene = arms(&[("", 0.0)], &script);
        let mut file = serde_json::to_value(&*animator(&mut scene)).unwrap();
        file["binding"]["targets"] = json!({"Hips": "hips"});
        file["root_motion"] = json!({"node": "Hips", "target": "runner"});
        *animator(&mut scene) = component(file);
        let runtime = play(&mut engine, &scene, 60);
        local(&runtime, "runner").translation[2]
    };
    let plain = walked("");
    assert!(
        (plain - 2.0).abs() < 1e-3,
        "walks 2 units a second: {plain}"
    );
    assert_eq!(walked("upper"), plain);
    // Let go in the first tick, the hips take the runner nowhere.
    assert!(walked("hips").abs() < 0.05);
}

#[test]
fn a_skin_bends_with_a_loose_bone_and_the_clip_below_it() {
    let mut scene = arms(
        &[("", 0.0)],
        &running("if tick == 20 then arm(1) end if tick == 70 then arm(0) end"),
    );
    let joints = ["spine", "upper", "fore", "hand"];
    part(&mut scene, "rig").extend([
        component(
            json!({"id": "mesh", "enabled": true, "type": "mesh_renderer",
            "geometry": {"type": "cube"}, "tint": [1.0, 1.0, 1.0, 1.0]}),
        ),
        component(
            json!({"id": "skin", "enabled": true, "type": "skin", "joints": joints,
            "inverse_bind_matrices": vec![glam::Mat4::IDENTITY.to_cols_array(); 4]}),
        ),
    ]);
    let mut engine = run_engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for tick in 1..=100 {
        engine.step(&mut runtime).unwrap();
        let world = runtime.component_world.as_ref().unwrap();
        let skin = runtime.draw_frame.hierarchy().unwrap().skin_matrices();
        for (joint, id) in skin.iter().zip(joints) {
            let drawn = world.world_matrices[world.object_indices[id]].as_mat4();
            assert!(joint.abs_diff_eq(drawn, 1e-5), "tick {tick}: {id}");
        }
    }
}

#[test]
fn a_flat_character_lets_go_of_an_arm_in_its_plane() {
    let mut engine = run_engine();
    let flat = |script: &str| {
        let mut scene = arms(&[("", 0.0)], script);
        for object in &mut scene.objects {
            for part in &mut object.components {
                match &mut part.kind {
                    Component::RigidBody {
                        lock_translation,
                        lock_rotation,
                        ..
                    } => {
                        *lock_translation = [false, false, true];
                        *lock_rotation = [true, true, false];
                    }
                    Component::Joint { kind, axis, .. } => {
                        *kind = rot_scene::component_scene::JointKind::Hinge;
                        *axis = [0.0, 0.0, 1.0];
                    }
                    _ => {}
                }
            }
        }
        scene
    };
    let swing = |node: &str, to: f64| {
        let turns = [-to, to, -to].map(|angle| DQuat::from_axis_angle(DVec3::Z, angle).to_array());
        json!({"node": node, "property": "rotation", "interpolation": "linear",
            "times": [0.0, 0.4, 0.8], "values": turns})
    };
    let tracks = json!([swing("Upper", 0.9), swing("Fore", 0.4), swing("Off", -0.9)]);
    engine.set_clips([(RUN.to_owned(), clip(0.8, tracks))].into());
    let script = r#"local tick = 0
        return { on_update = function(_, _, _, host)
            tick = tick + 1
            local animator = host.find("rig"):component("Animator")
            if tick == 15 then animator:set_loose(host.find("upper"), 1) end
        end }"#;
    let mut runtime = engine.reset_component(&flat(script), 0).unwrap();
    for tick in 1..=200 {
        engine.step(&mut runtime).unwrap();
        for id in ["upper", "fore"] {
            let (at, turned) = drawn_pose(&runtime, id);
            assert!(
                at.z.abs() < 1e-4,
                "tick {tick}: {id} left the plane at {at}"
            );
            let ahead = turned * DVec3::Z;
            assert!(
                ahead.distance(DVec3::Z) < 1e-3,
                "tick {tick}: {id} faces {ahead}"
            );
        }
        let gap = drawn_pose(&runtime, "upper").0.distance(shoulder(&runtime));
        assert!(gap < 0.01, "tick {tick}: {gap}");
    }
    // It hangs, as nothing pulls it.
    let hangs = drawn_pose(&runtime, "upper").1 * -DVec3::Y;
    assert!(hangs.distance(-DVec3::Y) < 0.4, "hangs along {hangs}");
}

#[test]
fn a_bone_without_a_joint_falls_and_comes_back() {
    let mut scene = arms(
        &[("", 0.0)],
        &running("if tick == 20 then arm(1) end if tick == 50 then arm(0) end"),
    );
    part(&mut scene, "upper").retain(|part| !matches!(part.kind, Component::Joint { .. }));
    let mut engine = run_engine();
    let mut runtime = play(&mut engine, &scene, 49);
    let gap = drawn_pose(&runtime, "upper").0.distance(shoulder(&runtime));
    assert!(gap > 0.3, "nothing holds it: {gap}");
    steps(&mut engine, &mut runtime, 17);
    let gap = drawn_pose(&runtime, "upper").0.distance(shoulder(&runtime));
    assert!(gap < 1e-5, "back at the shoulder: {gap}");
}

pub(super) fn saving(scene: &ComponentScene, store: &SaveStore) -> (Engine, Runtime) {
    let mut engine = run_engine();
    let session = SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    (engine, runtime)
}

/// One cycle of the clip, so a restore finds it where the save did.
const CYCLE: usize = 48;

#[test]
fn a_save_in_the_middle_puts_a_loose_arm_back_as_it_was() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Arms").unwrap();
    let script = |acts: &str| {
        arms(
            &[("", 0.0)],
            &format!(
                r#"local tick = 0
                return {{ on_update = function(_, _, _, host)
                    tick = tick + 1
                    local animator = host.find("rig"):component("Animator")
                    local function arm(weight, options)
                        animator:set_loose(host.find("upper"), weight, options)
                    end
                    {acts}
                end }}"#
            ),
        )
    };
    // Saved while it swings and fades, given back, and restored a cycle on.
    let game = script(&format!(
        r#"if tick == 20 then
            arm(1)
            host.find("upper"):component("RigidBody"):add_impulse({{3, 0, 0}})
            arm(0.4, {{seconds = 0.6, strength = 2}})
        end
        if tick == 30 then host.save.objects("arm", {{ host.find("runner") }}) end
        if tick == 60 then arm(0) end
        if tick == 30 + {CYCLE} then assert(host.save.restore("arm")) end"#
    ));
    let (mut engine, mut runtime) = saving(&game, &store);
    let mut seen = Vec::new();
    for _ in 0..30 + CYCLE + 40 {
        engine.step(&mut runtime).unwrap();
        let world = runtime.component_world.as_ref().unwrap();
        let weight = world.loose.weight(world.object_indices["upper"]);
        seen.push((local(&runtime, "upper"), local(&runtime, "fore"), weight));
    }
    let same = |a: &(Transform, Transform, f64), b: &(Transform, Transform, f64)| {
        let turned = |pose: &Transform| crate::two_bone_ik::rotation_of(pose);
        let upper = turned(&a.0).angle_between(turned(&b.0));
        let fore = turned(&a.1).angle_between(turned(&b.1));
        upper.max(fore).max((a.2 - b.2).abs())
    };
    assert_eq!(seen[59 + 17].2, 0.0, "given back before the restore");
    for after in 0..25 {
        let off = same(&seen[29 + after], &seen[29 + CYCLE + after]);
        // A swing into a limit of its Joint opens a small difference up.
        assert!(off < 0.1, "{after} ticks after the restore: {off}");
    }
    assert!(runtime.flush_saves().is_empty());
    let saved = store.load("default").unwrap();
    let bones = &saved.data["arm"]["objects"][0]["loose"];
    assert_eq!(bones.as_object().unwrap().len(), 2);
    assert_eq!(bones["upper"]["animator"], "rig-animator");
    assert_eq!(bones["upper"]["strength"], 2.0);
    assert!(bones["fore"]["fade"][0] == 0.4);

    // Another game that never let it go takes it from the file, at its start.
    let other = script(r#"if tick == 48 + 30 then assert(host.save.restore("arm")) end"#);
    let (mut engine, mut runtime) = saving(&other, &store);
    steps(&mut engine, &mut runtime, 48 + 30);
    for after in 0..25 {
        let world = runtime.component_world.as_ref().unwrap();
        let weight = world.loose.weight(world.object_indices["upper"]);
        let now = (local(&runtime, "upper"), local(&runtime, "fore"), weight);
        let off = same(&seen[29 + after], &now);
        assert!(off < 0.1, "{after} ticks after the load: {off}");
        steps(&mut engine, &mut runtime, 1);
    }

    // A save without loose bones gives back what is loose now.
    let clean = script(
        r#"if tick == 5 then host.save.objects("clean", { host.find("runner") }) arm(1) end
        if tick == 20 then assert(host.save.restore("clean")) end"#,
    );
    let (mut engine, mut runtime) = saving(&clean, &store);
    steps(&mut engine, &mut runtime, 19);
    assert!(is_loose(&runtime, "upper"));
    steps(&mut engine, &mut runtime, 1);
    assert!(!is_loose(&runtime, "upper"));
    assert!(runtime.flush_saves().is_empty());
    let saved = store.load("default").unwrap();
    assert!(saved.data["clean"]["objects"][0].get("loose").is_none());
}

#[test]
fn a_restore_in_on_start_finds_the_arm_loose() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Arms").unwrap();
    let game = |start: &str, each: &str| {
        arms(
            &[("", 0.0)],
            &format!(
                r#"local tick = 0
                return {{
                    on_start = function(_, _, host) {start} end,
                    on_update = function(_, _, _, host)
                        tick = tick + 1
                        local animator = host.find("rig"):component("Animator")
                        {each}
                    end }}"#
            ),
        )
    };
    let first = game(
        "",
        r#"if tick == 5 then animator:set_loose(host.find("upper"), 1) end
        if tick == 40 then host.save.objects("arm", { host.find("runner") }) end"#,
    );
    let (mut engine, mut runtime) = saving(&first, &store);
    steps(&mut engine, &mut runtime, 39);
    let was = (local(&runtime, "upper"), velocity(&runtime, "upper").0);
    steps(&mut engine, &mut runtime, 1);
    assert!(runtime.flush_saves().is_empty());
    let (mut engine, mut runtime) =
        saving(&game(r#"assert(host.save.restore("arm"))"#, ""), &store);
    let now = local(&runtime, "upper");
    assert_eq!(bits(&now)[..6], bits(&was.0)[..6]);
    assert!(is_loose(&runtime, "upper"));
    assert!(velocity(&runtime, "upper").0.distance(was.1) < 1e-4);
    let (drawn, body) = (
        drawn_pose(&runtime, "upper"),
        body_pose(&runtime, "upper-rb"),
    );
    assert!(drawn.0.distance(body.0) < 1e-6);
    steps(&mut engine, &mut runtime, 1);
    let gap = drawn_pose(&runtime, "upper").0.distance(shoulder(&runtime));
    assert!(gap < 0.01, "{gap}");
}

#[test]
fn a_restore_in_on_start_goes_over_ik() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Arms").unwrap();
    let first = reaching(&running(
        r#"if tick == 5 then arm(1) end
        if tick == 40 then host.save.objects("arm", { runner }) end"#,
    ));
    let (mut engine, mut runtime) = saving(&first, &store);
    steps(&mut engine, &mut runtime, 39);
    let was = ["upper", "fore"].map(|id| bits(&local(&runtime, id)));
    steps(&mut engine, &mut runtime, 1);
    assert!(runtime.flush_saves().is_empty());
    let second = reaching(
        r#"return { on_start = function(_, _, host) assert(host.save.restore("arm")) end }"#,
    );
    let (_, runtime) = saving(&second, &store);
    let now = ["upper", "fore"].map(|id| bits(&local(&runtime, id)));
    assert_eq!(now, was);
}

#[test]
fn a_bone_another_game_has_is_not_let_go() {
    use crate::net::{NetEvent, NetStatus};
    let sync = |animator: bool| {
        component(json!({"id": "sync", "enabled": true, "type": "net_sync",
            "sync_animator": animator}))
    };
    let run = |id: u32, on: &str| {
        let mut scene = arms(&[("", 0.0)], &running("if tick == 20 then arm(1) end"));
        let Component::Animator { state_machine, .. } = &mut animator(&mut scene).kind else {
            unreachable!();
        };
        *state_machine = Some(
            serde_json::from_value(json!({"entry_state": "Run", "transitions": [],
                "states": [{"name": "Run", "clip": RUN, "looping": true}]}))
            .unwrap(),
        );
        part(&mut scene, on).push(sync(on == "rig"));
        let mut engine = run_engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let status = if id == 1 {
            NetStatus::Hosting
        } else {
            NetStatus::Connected
        };
        runtime.set_net_inbox(vec![
            NetEvent::Status {
                status,
                id: Some(id),
                error: None,
            },
            NetEvent::PeerJoined(3 - id),
        ]);
        let mut logs = Vec::new();
        for _ in 0..25 {
            engine.step(&mut runtime).unwrap();
            logs.extend(
                runtime
                    .take_script_logs()
                    .into_iter()
                    .map(|log| log.message),
            );
        }
        let warned = logs.iter().filter(|log| log.contains("set_loose")).count();
        (
            is_loose(&runtime, "upper"),
            is_loose(&runtime, "fore"),
            warned,
        )
    };
    // The host owns both and lets go; the other game follows it.
    assert_eq!(run(1, "rig"), (true, true, 0));
    assert_eq!(run(2, "rig"), (false, false, 1));
    assert_eq!(run(1, "upper"), (true, true, 0));
    // The rest of the arm is this game's.
    assert_eq!(run(2, "upper"), (false, true, 1));
}

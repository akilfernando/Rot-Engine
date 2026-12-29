//! Getting up in Play: a character that fell as a ragdoll starts its
//! Animator from the pose it lies in, and what ends or interrupts the blend.
use super::*;
use rot_scene::component_scene::ObjectNode;
use rot_scene::AnimatorStateMachine;

const RISE: &str = "clip-rise";
const DT: f64 = 1.0 / 60.0;
/// How long the scripts below blend for.
const BLEND: f64 = 0.5;
const BONES: [&str; 5] = BODIES;

/// Rises from lying to standing in a second: the hips turn upright and go
/// up while the thigh folds and straightens.
fn rise_clip() -> Arc<Clip> {
    let turn = |angle: f64| {
        let (sin, cos) = (angle / 2.0).sin_cos();
        [sin, 0.0, 0.0, cos]
    };
    let bytes = serde_json::to_vec(&json!({
        "format": "rot-clip", "version": 1, "duration": 1.0, "tracks": [
            {"node": "Rig/Hips", "property": "translation", "interpolation": "linear",
             "times": [0.0, 1.0], "values": [[0.0, 0.2, 0.0], [0.0, 1.06, 0.0]]},
            {"node": "Rig/Hips", "property": "rotation", "interpolation": "linear",
             "times": [0.0, 1.0], "values": [turn(1.5), turn(0.0)]},
            {"node": "Rig/Hips/Thigh", "property": "rotation", "interpolation": "linear",
             "times": [0.0, 0.5, 1.0], "values": [turn(0.0), turn(-1.0), turn(0.0)]}
        ]
    }))
    .unwrap();
    Arc::new(Clip::decode(&bytes).unwrap())
}

fn rise_engine() -> Engine {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_clips(
        [
            (STRIDE.to_owned(), stride_clip()),
            (RISE.to_owned(), rise_clip()),
        ]
        .into(),
    );
    engine
}

/// The falling character with a state machine: Stride, and Rise, which goes
/// on to Stride at its end.
fn rise_scene(script: &str) -> ComponentScene {
    let mut scene = scene(script, false);
    let rig = scene
        .objects
        .iter_mut()
        .find(|object| object.id == "rig")
        .unwrap();
    let Component::Animator { state_machine, .. } = &mut rig.components[0].kind else {
        unreachable!();
    };
    let machine: AnimatorStateMachine = serde_json::from_value(json!({
        "entry_state": "Stride",
        "states": [
            {"name": "Stride", "clip": STRIDE, "looping": true},
            {"name": "Rise", "clip": RISE, "looping": false}
        ],
        "transitions": [{"from": "Rise", "to": "Stride", "duration": 0.2,
            "has_exit_time": true, "exit_time": 1.0}]
    }))
    .unwrap();
    *state_machine = Some(machine);
    scene.validate().unwrap();
    scene
}

const KINEMATIC: &str = r#"
    for _, id in ipairs(BONES) do
        host.find(id):component("RigidBody").body_type = "kinematic"
    end"#;
const RISING: &str = r#"
    animator:play_from_pose("Rise", 0.5)"#;
const PLACE: &str = r#"
    local body = animator:body_pose(host.self)
    assert(body.lying and body.ground)
    host.self:set_transform({
        translation = {body.position[1], body.ground[2], body.position[3]},
        rotation = body.rotation, scale = {1, 1, 1}})"#;

/// Goes limp at tick 30 while moving forward, and runs `rise` at tick 270.
/// `later` runs on every tick after that with `since`, the ticks since.
fn fall_and(rise: &str, later: &str) -> String {
    format!(
        r#"local BONES = {{"hips", "spine", "head", "thigh", "shin"}}
        local tick = 0
        return {{ on_update = function(_, _, dt, host)
            tick = tick + 1
            local animator = host.find("rig"):component("Animator")
            local function limp()
                animator.enabled = false
                for _, id in ipairs(BONES) do
                    host.find(id):component("RigidBody").body_type = "dynamic"
                end
            end
            if tick < 30 then
                host.self:set_transform({{translation={{0, 0, {SPEED} * tick * dt}}, rotation={{0,0,0}}, scale={{1,1,1}}}})
            elseif tick == 30 then
                limp()
            elseif tick == 270 then
                {rise}
            elseif tick > 270 then
                local since = tick - 270
                {later}
            end
        end }}"#
    )
}

fn start(script: &str) -> (Engine, Runtime) {
    let mut engine = rise_engine();
    assert!((engine.limits.fixed_dt - DT).abs() < 1e-9);
    let runtime = engine.reset_component(&rise_scene(script), 0).unwrap();
    (engine, runtime)
}

fn steps(engine: &mut Engine, runtime: &mut Runtime, count: usize) {
    for _ in 0..count {
        engine.step(runtime).unwrap();
    }
}

fn local(runtime: &Runtime, id: &str) -> Transform {
    let world = runtime.component_world.as_ref().unwrap();
    world.local_transforms[world.object_indices[id]].clone()
}

fn local_turn(runtime: &Runtime, id: &str) -> DQuat {
    crate::two_bone_ik::rotation_of(&local(runtime, id))
}

fn worlds(runtime: &Runtime) -> Vec<(DVec3, DQuat)> {
    BONES.map(|id| drawn_pose(runtime, id)).to_vec()
}

fn blending(runtime: &Runtime) -> bool {
    let world = runtime.component_world.as_ref().unwrap();
    world
        .animator_states
        .iter()
        .any(|state| state.from_pose.is_some())
}

fn bits(runtime: &Runtime) -> Vec<u32> {
    let world = runtime.component_world.as_ref().unwrap();
    world
        .local_transforms
        .iter()
        .flat_map(|t| [t.translation, t.rotation, t.scale].concat())
        .map(f32::to_bits)
        .collect()
}

/// The farthest any bone moved and turned between two drawn poses.
fn apart(a: &[(DVec3, DQuat)], b: &[(DVec3, DQuat)]) -> (f64, f64) {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a.0.distance(b.0), a.1.angle_between(b.1)))
        .fold((0.0, 0.0), |most, next| {
            (f64::max(most.0, next.0), f64::max(most.1, next.1))
        })
}

#[test]
fn a_fallen_character_rises_from_the_pose_it_lies_in_and_lands_in_the_clip() {
    // The bodies, the call and the character's place, in either order.
    let orders = [
        [PLACE, KINEMATIC, RISING],
        [RISING, PLACE, KINEMATIC],
        [KINEMATIC, RISING, PLACE],
    ];
    let mut ends = Vec::new();
    for order in orders {
        let (mut engine, mut runtime) = start(&fall_and(&order.concat(), ""));
        steps(&mut engine, &mut runtime, 269);
        assert_eq!(animators(&runtime), 0);
        let fallen = worlds(&runtime);
        assert!(fallen[0].0.y < 0.5, "lies on the floor: {:?}", fallen[0].0);
        engine.step(&mut runtime).unwrap();
        // The first frame is the fallen pose, although the character's
        // object went to where the hips lie.
        let (moved, turned) = apart(&fallen, &worlds(&runtime));
        assert!(moved < 1e-5 && turned < 1e-4, "{moved} {turned}");
        let runner = drawn_pose(&runtime, "runner").0;
        let hips = fallen[0].0;
        assert!((runner - DVec3::new(hips.x, 0.0, hips.z)).length() < 1e-3);
        assert!(blending(&runtime));
        assert_eq!(runtime.animator_snapshots()[0].current_state, "Rise");
        assert!(body_types(&runtime)
            .iter()
            .all(|kind| *kind == RigidBodyType::Kinematic));

        // No bone turns faster than the stated limit: half a turn over the
        // blend, plus what the clip itself turns.
        let clip = [1.5, 0.0, 0.0, 2.0, 0.0];
        let ticks = (BLEND / DT).round() as usize;
        let mut lowest = f64::MAX;
        for tick in 1..=ticks {
            let before = BONES.map(|id| local_turn(&runtime, id));
            engine.step(&mut runtime).unwrap();
            for ((id, before), clip) in BONES.iter().zip(before).zip(clip) {
                let turned = local_turn(&runtime, id).angle_between(before) / DT;
                let limit = std::f64::consts::PI / BLEND + clip;
                assert!(turned < limit + 0.02, "{id} at {tick}: {turned} of {limit}");
            }
            assert_eq!(blending(&runtime), tick < ticks);
            lowest = lowest.min(drawn_pose(&runtime, "hips").0.y);
        }
        assert!(lowest > 0.05, "never sinks into the floor: {lowest}");
        ends.push(bits(&runtime));

        // The last frame is the clip's: the same as without a blend.
        let snap = order.concat().replace("0.5)", "0)");
        let (mut engine, mut twin) = start(&fall_and(&snap, ""));
        steps(&mut engine, &mut twin, 270 + ticks);
        assert!(!blending(&twin));
        assert_eq!(bits(&runtime), bits(&twin));
    }
    assert!(
        ends.iter().all(|end| *end == ends[0]),
        "any order is the same"
    );
}

#[test]
fn a_character_that_stays_put_draws_the_fallen_pose_bit_for_bit() {
    let (mut engine, mut runtime) = start(&fall_and(&[RISING, KINEMATIC].concat(), ""));
    steps(&mut engine, &mut runtime, 269);
    let fallen = bits(&runtime);
    engine.step(&mut runtime).unwrap();
    assert_eq!(bits(&runtime), fallen);
}

#[test]
fn two_equal_runs_rise_alike() {
    let run = || {
        let (mut engine, mut runtime) = start(&fall_and(&[PLACE, KINEMATIC, RISING].concat(), ""));
        (0..600)
            .map(|_| {
                engine.step(&mut runtime).unwrap();
                bits(&runtime)
            })
            .collect::<Vec<_>>()
    };
    assert!(run() == run());
}

#[test]
fn going_limp_again_ends_the_blend_where_it_is() {
    let script = fall_and(
        &[PLACE, KINEMATIC, RISING].concat(),
        "if since == 10 then limp() end",
    );
    let (mut engine, mut runtime) = start(&script);
    steps(&mut engine, &mut runtime, 279);
    assert!(blending(&runtime));
    let before = worlds(&runtime);
    engine.step(&mut runtime).unwrap();
    assert_eq!(animators(&runtime), 0);
    let (moved, turned) = apart(&before, &worlds(&runtime));
    assert!(moved < 0.15 && turned < 0.3, "{moved} {turned}");
    steps(&mut engine, &mut runtime, 300);
    assert!(drawn_pose(&runtime, "hips").0.y < 0.5, "fell again");
}

#[test]
fn a_second_call_starts_again_from_the_pose_the_first_had_reached() {
    let script = fall_and(
        &[PLACE, KINEMATIC, RISING].concat(),
        r#"if since == 10 then animator:play_from_pose("Stride", 0.25) end"#,
    );
    let (mut engine, mut runtime) = start(&script);
    steps(&mut engine, &mut runtime, 279);
    let before = bits(&runtime);
    engine.step(&mut runtime).unwrap();
    assert_eq!(bits(&runtime), before, "the drawn pose again");
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Stride");
    steps(&mut engine, &mut runtime, 14);
    assert!(blending(&runtime));
    steps(&mut engine, &mut runtime, 1);
    assert!(!blending(&runtime));
}

#[test]
fn a_state_change_goes_on_under_the_blend() {
    let script = fall_and(
        &[PLACE, KINEMATIC, RISING].concat(),
        r#"if since == 10 then animator:play("Stride", 0.3) end"#,
    );
    let (mut engine, mut runtime) = start(&script);
    steps(&mut engine, &mut runtime, 279);
    for _ in 0..40 {
        let before = BONES.map(|id| local_turn(&runtime, id));
        engine.step(&mut runtime).unwrap();
        for (id, before) in BONES.iter().zip(before) {
            let turned = local_turn(&runtime, id).angle_between(before) / DT;
            assert!(turned < 14.0, "{id} turns {turned} a second");
        }
    }
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Stride");
    assert!(!blending(&runtime));
}

#[test]
fn a_body_left_dynamic_is_named_in_the_console() {
    let (mut engine, mut runtime) = start(&fall_and(RISING, ""));
    steps(&mut engine, &mut runtime, 270);
    let log = runtime.script_logs();
    let warned = log
        .iter()
        .any(|line| line.message.contains("hips") && line.message.contains("kinematic"));
    assert!(warned, "{log:?}");
}

#[test]
fn a_disabled_object_carries_on_and_a_destroyed_one_ends_the_blend() {
    let off = fall_and(
        &[PLACE, KINEMATIC, RISING].concat(),
        r#"if since == 5 then host.find("rig"):set_enabled(false) end
           if since == 60 then host.find("rig"):set_enabled(true) end"#,
    );
    let (mut engine, mut runtime) = start(&off);
    steps(&mut engine, &mut runtime, 280);
    steps(&mut engine, &mut runtime, 60);
    assert!(!blending(&runtime), "over by the time it is back");
    let gone = fall_and(
        &[PLACE, KINEMATIC, RISING].concat(),
        r#"if since == 5 then host.destroy(host.find("rig")) end"#,
    );
    let (mut engine, mut runtime) = start(&gone.replace(
        "local animator = host.find(\"rig\"):component(\"Animator\")",
        "local rig = host.find(\"rig\") if not rig then return end\n\
         local animator = rig:component(\"Animator\")",
    ));
    steps(&mut engine, &mut runtime, 300);
    assert_eq!(animators(&runtime), 0);
}

#[test]
fn bones_added_and_removed_elsewhere_keep_the_blend_on_its_bones() {
    // Destroying an object listed before the character moves every index.
    let script = fall_and(
        &[PLACE, KINEMATIC, RISING].concat(),
        r#"if since == 5 then host.destroy(host.find("early")) end"#,
    );
    let mut scene = rise_scene(&script);
    let mut early = scene.objects[0].clone();
    early.id = "early".into();
    early.name = "early".into();
    early.components.clear();
    scene.objects.insert(0, early);
    let mut engine = rise_engine();
    let mut with = engine.reset_component(&scene, 0).unwrap();
    let (mut other, mut without) = start(&fall_and(&[PLACE, KINEMATIC, RISING].concat(), ""));
    for tick in 0..320 {
        engine.step(&mut with).unwrap();
        other.step(&mut without).unwrap();
        let (moved, turned) = apart(&worlds(&with), &worlds(&without));
        assert!(
            moved < 1e-4 && turned < 1e-3,
            "tick {tick}: {moved} {turned}"
        );
    }
}

#[test]
fn a_running_animator_starts_from_the_pose_it_is_in() {
    // Works for any pose, here the stride's, without a ragdoll.
    let script = r#"local tick = 0
        return { on_update = function(_, _, dt, host)
            tick = tick + 1
            local animator = host.find("rig"):component("Animator")
            if tick == 20 then
                assert(not animator:body_pose().lying)
                animator:play_from_pose("Rise", 0.5)
            end
            if tick == 21 then
                local ok, why = pcall(function() animator:play_from_pose("Combat") end)
                assert(not ok and string.find(tostring(why), "has no state", 1, true))
                ok, why = pcall(function() animator:play_from_pose("Rise", 11) end)
                assert(not ok and string.find(tostring(why), "0..=10", 1, true))
            end
        end }"#;
    let (mut engine, mut runtime) = start(script);
    steps(&mut engine, &mut runtime, 19);
    let before = bits(&runtime);
    engine.step(&mut runtime).unwrap();
    assert_eq!(bits(&runtime), before);
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Rise");
    steps(&mut engine, &mut runtime, 30);
    assert!(!blending(&runtime));
}

#[test]
fn a_single_clip_puts_back_what_the_fall_moved() {
    // The stride keys no translation and no shin: both return to the
    // placed pose.
    let script = fall_and(
        &[PLACE, KINEMATIC, "\n    animator:play_from_pose()"].concat(),
        "",
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene(&script, false), 0).unwrap();
    steps(&mut engine, &mut runtime, 269);
    let fallen = worlds(&runtime);
    engine.step(&mut runtime).unwrap();
    let (moved, turned) = apart(&fallen, &worlds(&runtime));
    assert!(moved < 1e-5 && turned < 1e-4, "{moved} {turned}");
    steps(&mut engine, &mut runtime, 30);
    assert!(!blending(&runtime));
    assert_eq!(local(&runtime, "hips").translation, [0.0, 1.06, 0.0]);
    assert_eq!(local(&runtime, "shin").rotation, [0.0; 3]);
    assert_eq!(local(&runtime, "head").translation, [0.0, 0.45, 0.0]);
}

#[test]
fn a_reset_and_a_script_that_calls_on_start_have_no_blend() {
    let (mut engine, mut runtime) = start(&fall_and(&[PLACE, KINEMATIC, RISING].concat(), ""));
    steps(&mut engine, &mut runtime, 275);
    assert!(blending(&runtime));
    let runtime = engine
        .reset_component(&rise_scene(&fall_and("", "")), 0)
        .unwrap();
    assert!(!blending(&runtime));
    assert_eq!(runtime.animator_snapshots()[0].current_state, "Stride");
    // Nothing is drawn yet in on_start: the state starts at once, on an
    // Animator that is on and on one it switches on.
    for enabled in [true, false] {
        let mut scene = rise_scene(
            r#"return { on_start = function(_, _, host)
                host.find("rig"):component("Animator"):play_from_pose("Rise", 0.5)
            end }"#,
        );
        let rig = scene.objects.iter_mut().find(|o| o.id == "rig").unwrap();
        rig.components[0].enabled = enabled;
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..2 {
            assert!(!blending(&runtime));
            assert_eq!(runtime.animator_snapshots()[0].current_state, "Rise");
            engine.step(&mut runtime).unwrap();
        }
    }
}

#[test]
fn a_save_and_a_restore_leave_the_blend_running() {
    let later = r#"if since == 5 then host.save.objects("hero", { host.self, host.find("rig") }) end
        if since == 10 then assert(host.save.restore("hero")) end"#;
    let rise = [PLACE, KINEMATIC, RISING].concat();
    let (mut engine, mut runtime) = start(&fall_and(&rise, later));
    let (mut plain, mut twin) = start(&fall_and(&rise, ""));
    steps(&mut engine, &mut runtime, 281);
    steps(&mut plain, &mut twin, 281);
    assert!(blending(&runtime));
    assert_eq!(bits(&runtime), bits(&twin));
    steps(&mut engine, &mut runtime, 60);
    assert!(!blending(&runtime));
}

#[test]
fn two_bone_ik_comes_back_over_the_blend() {
    let run = |seconds: &str| {
        let script = fall_and(
            &[PLACE, KINEMATIC, RISING].concat().replace("0.5)", seconds),
            "",
        );
        let mut scene = scene(&script, true);
        let machine = rise_scene("return {}").objects;
        let rig = |objects: &[ObjectNode]| objects.iter().position(|o| o.id == "rig").unwrap();
        let from = rig(&machine);
        let to = rig(&scene.objects);
        scene.objects[to].components[0] = machine[from].components[0].clone();
        let mut engine = rise_engine();
        let runtime = engine.reset_component(&scene, 0).unwrap();
        (engine, runtime)
    };
    let (mut engine, mut runtime) = run("0.5)");
    steps(&mut engine, &mut runtime, 269);
    let mut before = worlds(&runtime);
    for tick in 0..=30 {
        engine.step(&mut runtime).unwrap();
        let now = worlds(&runtime);
        let (moved, turned) = apart(&before, &now);
        if tick == 0 {
            assert!(moved < 1e-5 && turned < 1e-4, "{moved} {turned}");
        }
        assert!(turned < 0.45, "tick {tick}: a bone turned {turned}");
        before = now;
    }
    let (mut engine, mut twin) = run("0)");
    steps(&mut engine, &mut twin, 300);
    assert_eq!(bits(&runtime), bits(&twin), "the full solve again");
}

#[test]
fn a_paused_game_holds_the_blend() {
    let script = fall_and(
        &[PLACE, KINEMATIC, RISING].concat(),
        r#"if since == 5 then
            host.start_coroutine(function()
                host.set_time_scale(0)
                host.wait_unscaled(0.5)
                host.set_time_scale(1)
            end)
        end"#,
    );
    let (mut engine, mut runtime) = start(&script);
    steps(&mut engine, &mut runtime, 276);
    let alpha = |runtime: &Runtime| {
        let world = runtime.component_world.as_ref().unwrap();
        world.animator_states[0].from_pose.as_ref().unwrap().alpha()
    };
    let (held, pose) = (alpha(&runtime), bits(&runtime));
    steps(&mut engine, &mut runtime, 20);
    assert_eq!((alpha(&runtime), bits(&runtime)), (held, pose));
    steps(&mut engine, &mut runtime, 20);
    assert!(alpha(&runtime) > held);
}

use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, LiveComponentPatch, Runtime};
use glam::DVec3;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::target_group::{GroupMember, TargetGroup};
use rot_scene::{BehaviorBinding, BindingTarget};
use std::collections::BTreeMap;

/// An object with nothing on it at `at`.
fn bare(scene: &mut ComponentScene, id: &str, at: [f32; 3]) {
    let mut object = box_object(id, at, [0.5; 3], None);
    object.components.clear();
    scene.objects.push(object);
}

fn member(object: &str, weight: f32, radius: f32) -> GroupMember {
    GroupMember {
        object: object.into(),
        weight,
        radius,
    }
}

/// "a" at the origin, "b" at x 6 with twice the weight, "c" at z 3, and a
/// "pair" group of `members` authored at y 50.
fn grouped(members: Vec<GroupMember>) -> ComponentScene {
    let mut scene = base_scene();
    bare(&mut scene, "a", [0.0, 0.0, 0.0]);
    bare(&mut scene, "b", [6.0, 0.0, 0.0]);
    bare(&mut scene, "c", [0.0, 0.0, 3.0]);
    bare(&mut scene, "pair", [0.0, 50.0, 0.0]);
    scene.objects[3].components.push(ComponentInstance {
        id: "pair-group".into(),
        enabled: true,
        kind: Component::TargetGroup(TargetGroup { members }),
    });
    scene
}

/// A script on `owner` running `body` each tick with `frame` and `h`.
fn script(scene: &mut ComponentScene, owner: &str, body: &str) {
    let source = format!("{owner}-script-source");
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: format!("Assets/{owner}.lua"),
            text: format!(
                r#"return {{
    on_update = function(o, props, dt, h)
        local frame = h.frame()
        {body}
    end,
}}"#
            ),
        },
    );
    let object = scene.objects.iter_mut().find(|o| o.id == owner).unwrap();
    object.components.push(ComponentInstance {
        id: format!("{owner}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(owner.into()),
                source_id: source,
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
}

fn at(runtime: &Runtime, id: &str) -> DVec3 {
    DVec3::from_array(runtime.object_translation(id).unwrap().map(f64::from))
}

fn close(a: DVec3, b: DVec3) -> bool {
    (a - b).length() < 1e-5
}

#[test]
fn the_group_stands_at_the_weighted_centre_from_reset_and_follows_a_member() {
    let mut scene = grouped(vec![member("a", 1.0, 1.0), member("b", 2.0, 1.0)]);
    // "b" walks along X one unit a tick from the second tick.
    script(
        &mut scene,
        "b",
        r#"if frame >= 2 then
            local pose = h.self.transform
            pose.translation[1] = 6 + (frame - 1)
            h.self:set_transform(pose)
        end"#,
    );
    let run = || {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        // Before the first tick: two thirds of the way to "b".
        assert!(close(at(&runtime, "pair"), DVec3::new(4.0, 0.0, 0.0)));
        let mut centres = Vec::new();
        for _ in 0..5 {
            engine.step(&mut runtime).unwrap();
            let b = at(&runtime, "b");
            // The same tick that moved the member moved the group.
            assert!(close(at(&runtime, "pair"), b * 2.0 / 3.0), "{b}");
            centres.push(at(&runtime, "pair"));
        }
        centres
    };
    assert_eq!(run(), run());
}

#[test]
fn a_disabled_destroyed_or_weightless_member_is_left_out_and_an_empty_group_stays() {
    let mut scene = grouped(vec![
        member("a", 1.0, 1.0),
        member("b", 1.0, 1.0),
        member("c", 0.0, 1.0),
        member("gone", 1.0, 1.0),
    ]);
    script(
        &mut scene,
        "a",
        r#"if frame == 2 then h.find("b"):set_enabled(false) end
        if frame == 4 then h.destroy(h.self) end"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // "c" weighs nothing and "gone" is not in the scene.
    assert!(close(at(&runtime, "pair"), DVec3::new(3.0, 0.0, 0.0)));
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    // "b" switched off: "a" alone.
    assert!(close(at(&runtime, "pair"), DVec3::ZERO));
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(runtime.object_translation("a").is_none());
    // Nobody left: the group stays where it was.
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        assert!(close(at(&runtime, "pair"), DVec3::ZERO));
    }
}

#[test]
fn members_added_and_removed_from_lua_count_from_the_next_tick() {
    let mut scene = grouped(vec![member("a", 1.0, 1.0)]);
    script(
        &mut scene,
        "pair",
        r#"local group = h.self:component("TargetGroup")
        if frame == 2 then
            assert(#group:members() == 1 and group:members()[1].id == "a")
            group:add(h.find("b"), 1, 2)
            local list = group:members()
            assert(#list == 2 and list[2].id == "b" and list[2].radius == 2)
            assert(not pcall(group.add, group, h.self))
            assert(not pcall(group.add, group, "b", -1))
            assert(not pcall(group.add, group, "nobody"))
        end
        if frame == 4 then
            assert(group:remove("a") == true)
            assert(group:remove("a") == false)
            assert(#group:members() == 1)
        end"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(close(at(&runtime, "pair"), DVec3::ZERO));
    // The tick that added "b" still placed the group by "a" alone.
    engine.step(&mut runtime).unwrap();
    assert!(close(at(&runtime, "pair"), DVec3::ZERO));
    engine.step(&mut runtime).unwrap();
    assert!(close(at(&runtime, "pair"), DVec3::new(3.0, 0.0, 0.0)));
    engine.step(&mut runtime).unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(close(at(&runtime, "pair"), DVec3::new(6.0, 0.0, 0.0)));
    // Reset goes back to the authored list, and nothing reached the scene.
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert!(close(at(&runtime, "pair"), DVec3::ZERO));
    assert_eq!(scene.objects[3].transform.translation, [0.0, 50.0, 0.0]);
}

#[test]
fn a_live_edit_of_the_members_takes_effect_at_once() {
    let scene = grouped(vec![member("a", 1.0, 1.0)]);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(close(at(&runtime, "pair"), DVec3::ZERO));
    let mut edited = scene.objects[3].components[0].clone();
    edited.kind = Component::TargetGroup(TargetGroup {
        members: vec![member("b", 1.0, 1.0), member("c", 1.0, 1.0)],
    });
    engine
        .apply_live_patch(
            &mut runtime,
            &LiveComponentPatch {
                components: vec![("pair".into(), edited)],
                ..Default::default()
            },
        )
        .unwrap();
    assert!(close(at(&runtime, "pair"), DVec3::new(3.0, 0.0, 1.5)));
}

#[test]
fn a_member_physics_moved_carries_the_group_in_the_same_tick() {
    let mut scene = grouped(vec![member("a", 1.0, 1.0)]);
    // "a" falls under gravity; nothing else runs, so physics alone moves it.
    let body: Component =
        serde_json::from_value(serde_json::json!({"type": "rigid_body"})).unwrap();
    scene.objects[0] = box_object(
        "a",
        [0.0, 10.0, 0.0],
        [0.5; 3],
        Some(ComponentInstance {
            id: "a-body".into(),
            enabled: true,
            kind: body,
        }),
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
        assert!(close(at(&runtime, "pair"), at(&runtime, "a")));
    }
    assert!(at(&runtime, "a").y < 10.0);
}

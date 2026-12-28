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

// Fit Group: a camera whose target is the group.

use rot_scene::camera_fit::GroupFit;
use rot_scene::camera_follow_2d::{CameraFollow2d, FollowBounds};
use rot_scene::component_scene::{
    CameraLookAt, CameraView, OrthographicClip, TransformCameraPose, TransformLens,
    TransformOrthographic, TransformProjection,
};

/// A camera "eye" at `at`, facing -Z, showing `view`.
fn camera(scene: &mut ComponentScene, at: [f32; 3], view: CameraView) {
    bare(scene, "eye", at);
    let object = scene.objects.last_mut().unwrap();
    object.components.push(ComponentInstance {
        id: "eye-camera".into(),
        enabled: true,
        kind: Component::Camera {
            view,
            priority: 0,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    });
    scene.gameplay_camera = Some("eye-camera".into());
}

fn orthographic(follow: CameraFollow2d) -> CameraView {
    let mut lens = TransformOrthographic::new(
        6.0,
        Some(1.5),
        OrthographicClip {
            near: 0.1,
            far: 100.0,
        },
    );
    lens.follow = Some(follow);
    CameraView::Transform(TransformLens::Orthographic(lens))
}

fn perspective(look: CameraLookAt) -> CameraView {
    let mut view = CameraView::transform_perspective_with_lens(40.0, Some(16.0 / 9.0), None);
    if let CameraView::Transform(lens) = &mut view {
        *lens.look_at_mut() = Some(look);
    }
    view
}

/// "a" and "b" at -spread and +spread on X, radius 1, in a "pair" group;
/// `spread` is a Lua expression in `frame`.
fn spreading(spread: &str) -> ComponentScene {
    let mut scene = grouped(vec![member("a", 1.0, 1.0), member("b", 1.0, 1.0)]);
    script(
        &mut scene,
        "a",
        &format!(
            r#"local s = {spread}
            for name, side in pairs({{ a = -1, b = 1 }}) do
                local walker = h.find(name)
                local pose = walker.transform
                pose.translation = {{ side * s, 0, 0 }}
                walker:set_transform(pose)
            end"#
        ),
    );
    scene
}

const STEPS: &str =
    "frame < 10 and 0.2 or frame < 20 and 5 or frame < 30 and 10 or frame < 40 and 15 or 100";

fn size(pose: &TransformCameraPose) -> f64 {
    match pose.projection {
        TransformProjection::Orthographic { vertical_size } => f64::from(vertical_size),
        TransformProjection::Perspective { .. } => unreachable!(),
    }
}

fn fov(pose: &TransformCameraPose) -> f64 {
    match pose.projection {
        TransformProjection::Perspective {
            vertical_fov_degrees,
        } => f64::from(vertical_fov_degrees),
        TransformProjection::Orthographic { .. } => unreachable!(),
    }
}

/// Whether a sphere is inside an orthographic view facing -Z.
fn in_orthographic(pose: &TransformCameraPose, centre: DVec3, radius: f64) -> bool {
    let half_height = size(pose) * 0.5;
    let half_width = half_height * f64::from(pose.aspect_ratio.unwrap());
    let eye = DVec3::from_array(pose.eye.map(f64::from));
    (centre.x - eye.x).abs() + radius <= half_width + 1e-4
        && (centre.y - eye.y).abs() + radius <= half_height + 1e-4
}

/// Whether a sphere is inside a perspective view.
fn in_perspective(pose: &TransformCameraPose, centre: DVec3, radius: f64) -> bool {
    let forward = DVec3::from_array(pose.forward.map(f64::from)).normalize();
    let up = DVec3::from_array(pose.up.map(f64::from)).normalize();
    let right = forward.cross(up);
    let offset = centre - DVec3::from_array(pose.eye.map(f64::from));
    let depth = offset.dot(forward);
    let pad = (radius / offset.length()).asin();
    let tan_v = (fov(pose).to_radians() * 0.5).tan();
    let tan_h = tan_v * f64::from(pose.aspect_ratio.unwrap());
    let up_angle = (offset.dot(up).abs() / depth).atan() + pad;
    let across = (offset.dot(right).abs() / depth).atan() + pad;
    depth > 0.0 && up_angle.tan() <= tan_v + 1e-4 && across.tan() <= tan_h + 1e-4
}

#[test]
fn an_orthographic_follow_holds_every_member_at_three_spreads_within_its_limits() {
    let mut scene = spreading(STEPS);
    let mut follow = CameraFollow2d::new("pair".into());
    follow.fit = Some(GroupFit {
        min: 4.0,
        max: 40.0,
        margin: 0.5,
        damping: 0.0,
    });
    camera(&mut scene, [0.0, 0.0, 10.0], orthographic(follow));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut sizes = Vec::new();
    for tick in 1..=45 {
        engine.step(&mut runtime).unwrap();
        let pose = runtime.transform_camera().unwrap();
        if tick < 40 {
            for walker in ["a", "b"] {
                assert!(in_orthographic(&pose, at(&runtime, walker), 1.0), "{tick}");
            }
        }
        if tick % 10 == 5 {
            sizes.push(size(&pose));
        }
    }
    // Close together the minimum holds; then the width binds, so the size
    // is 2 * (spread + 1 + 0.5) / 1.5; far apart the maximum holds.
    let expected = [4.0, 26.0 / 3.0, 46.0 / 3.0, 22.0, 40.0];
    for (size, expected) in sizes.iter().zip(expected) {
        assert!((size - expected).abs() < 1e-3, "{sizes:?}");
    }
}

#[test]
fn an_orthographic_fit_is_damped_held_by_bounds_and_gives_way_to_a_script() {
    let fit = GroupFit {
        min: 4.0,
        max: 40.0,
        margin: 0.5,
        damping: 0.5,
    };
    let mut follow = CameraFollow2d::new("pair".into());
    follow.fit = Some(fit);
    let mut scene = spreading("frame < 20 and 1 or 10");
    camera(&mut scene, [0.0, 0.0, 10.0], orthographic(follow.clone()));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    // From the tick the spread widens, 30 ticks, half a second, cover 95%
    // of the way to 46 / 3, growing every tick.
    let mut sizes = Vec::new();
    for _ in 0..70 {
        engine.step(&mut runtime).unwrap();
        sizes.push(size(&runtime.transform_camera().unwrap()));
    }
    let widened = (10..sizes.len())
        .find(|&tick| sizes[tick] > sizes[tick - 1] + 1e-6)
        .expect("the view grows");
    let start = sizes[widened - 1];
    assert!(start < 4.5, "{sizes:?}");
    let grown = &sizes[widened - 1..widened + 30];
    assert!(grown.windows(2).all(|pair| pair[1] > pair[0]), "{sizes:?}");
    let share = (grown[30] - start) / (46.0 / 3.0 - start);
    assert!((share - 0.95).abs() < 0.01, "{share}");

    // Bounds 12 by 8 cap the view at 8 high, and it stays inside them.
    follow.fit = Some(GroupFit {
        damping: 0.0,
        ..fit
    });
    follow.bounds = Some(FollowBounds {
        min: [-6.0, -4.0],
        max: [6.0, 4.0],
    });
    let mut scene = spreading("10");
    camera(&mut scene, [0.0, 0.0, 10.0], orthographic(follow));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        let pose = runtime.transform_camera().unwrap();
        assert!((size(&pose) - 8.0).abs() < 1e-4, "{pose:?}");
        assert!(pose.eye[0].abs() < 1e-4 && pose.eye[1].abs() < 1e-4);
    }

    // A size a script sets wins over the fit for the Play session.
    let mut follow = CameraFollow2d::new("pair".into());
    follow.fit = Some(GroupFit {
        damping: 0.0,
        ..fit
    });
    let mut scene = spreading("10");
    script(
        &mut scene,
        "b",
        r#"if frame == 3 then h.find("eye"):component("Camera"):set_orthographic_size(7) end"#,
    );
    camera(&mut scene, [0.0, 0.0, 10.0], orthographic(follow));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut sizes = Vec::new();
    for _ in 0..5 {
        engine.step(&mut runtime).unwrap();
        sizes.push(size(&runtime.transform_camera().unwrap()));
    }
    assert!(
        (sizes[0] - 46.0 / 3.0).abs() < 1e-3 && (sizes[4] - 7.0).abs() < 1e-4,
        "{sizes:?}"
    );
}

#[test]
fn a_perspective_look_at_holds_every_member_at_three_spreads_within_its_limits() {
    let mut look = CameraLookAt::new("pair".into());
    look.fit = Some(GroupFit {
        min: 20.0,
        max: 100.0,
        margin: 0.5,
        damping: 0.0,
    });
    let mut scene = spreading(
        "frame < 10 and 0.2 or frame < 20 and 8 or frame < 30 and 12 or frame < 40 and 16 or 500",
    );
    camera(&mut scene, [0.0, 4.0, 20.0], perspective(look.clone()));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut fovs = Vec::new();
    for tick in 1..=45 {
        engine.step(&mut runtime).unwrap();
        let pose = runtime.transform_camera().unwrap();
        if tick < 40 {
            for walker in ["a", "b"] {
                assert!(
                    in_perspective(&pose, at(&runtime, walker), 1.0),
                    "{tick} {pose:?}"
                );
            }
        }
        if tick % 10 == 5 {
            fovs.push(fov(&pose));
        }
    }
    assert!((fovs[0] - 20.0).abs() < 1e-4, "{fovs:?}");
    assert!(
        fovs[1] > 20.0 + 1e-3 && fovs[2] > fovs[1] && fovs[3] > fovs[2],
        "{fovs:?}"
    );
    assert!(
        fovs[3] < 100.0 && (fovs[4] - 100.0).abs() < 1e-4,
        "{fovs:?}"
    );

    // Damped, and a field of view a script sets wins.
    look.fit = Some(GroupFit {
        min: 20.0,
        max: 100.0,
        margin: 0.5,
        damping: 0.5,
    });
    let mut scene = spreading("frame < 10 and 0.2 or 8");
    script(
        &mut scene,
        "b",
        r#"if frame == 60 then h.find("eye"):component("Camera"):set_fov(33) end"#,
    );
    camera(&mut scene, [0.0, 4.0, 20.0], perspective(look));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut fovs = Vec::new();
    for _ in 0..62 {
        engine.step(&mut runtime).unwrap();
        fovs.push(fov(&runtime.transform_camera().unwrap()));
    }
    assert!(
        fovs[9..40].windows(2).all(|pair| pair[1] > pair[0]),
        "{fovs:?}"
    );
    assert!((fovs[61] - 33.0).abs() < 1e-4, "{fovs:?}");
}

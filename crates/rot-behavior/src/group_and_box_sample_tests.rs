//! The Camera Tools sample's Group and Box scene: two characters walk apart
//! and together, Green joins the group from the script for a while, the
//! main camera keeps every member in view and never leaves the arena box,
//! and the top view fits them. Two runs give the same ticks, and a save and
//! restore mid-run carries on exactly as the run did after the save.
use crate::{Engine, Limits, Runtime, SceneSession};
use glam::{DMat4, DVec3};
use rot_scene::camera_confine::CameraConfine;
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement, TransformCameraPose,
    TransformProjection,
};
use rot_scene::{BehaviorBinding, BindingTarget};
use rot_support::save_data::SaveStore;
use std::collections::BTreeMap;
use std::path::Path;

fn sample() -> ComponentScene {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/camera-tools");
    let mut scene =
        ComponentScene::read_project_scene(&folder.join("group-and-box.scene.json")).unwrap();
    let meta: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(folder.join("Assets/group-and-box.lua.rotmeta")).unwrap(),
    )
    .unwrap();
    let id = meta["id"].as_str().unwrap().to_owned();
    let text = std::fs::read_to_string(folder.join("Assets/group-and-box.lua")).unwrap();
    let file = ScriptFile {
        asset_id: id.clone(),
        path: "Assets/group-and-box.lua".into(),
        text,
    };
    scene
        .bake_script_assets(BTreeMap::from([(id, file)]))
        .unwrap();
    scene
}

fn pose(runtime: &Runtime, id: &str) -> TransformCameraPose {
    runtime.camera_pose_by_id(id).unwrap().unwrap()
}

fn at(runtime: &Runtime, id: &str) -> DVec3 {
    DVec3::from_array(runtime.object_translation(id).unwrap().map(f64::from))
}

/// What the tick left: every object's pose and both cameras' views.
fn state(runtime: &Runtime) -> String {
    format!(
        "{:?} {:?} {:?}",
        runtime.component_transforms(),
        pose(runtime, "view-camera"),
        pose(runtime, "top-camera")
    )
}

/// Whether a sphere is inside a perspective view of a 16:9 window.
fn in_view(pose: &TransformCameraPose, centre: DVec3, radius: f64) -> bool {
    let TransformProjection::Perspective {
        vertical_fov_degrees,
    } = pose.projection
    else {
        return false;
    };
    let forward = DVec3::from_array(pose.forward.map(f64::from)).normalize();
    let up = DVec3::from_array(pose.up.map(f64::from)).normalize();
    let right = forward.cross(up);
    let offset = centre - DVec3::from_array(pose.eye.map(f64::from));
    let depth = offset.dot(forward);
    let pad = (radius / offset.length()).asin();
    let tan_v = (f64::from(vertical_fov_degrees).to_radians() * 0.5).tan();
    let tan_h = tan_v * 16.0 / 9.0;
    let vertical = ((offset.dot(up).abs() / depth).atan() + pad).tan();
    let across = ((offset.dot(right).abs() / depth).atan() + pad).tan();
    depth > 0.0 && vertical <= tan_v + 1e-3 && across <= tan_h + 1e-3
}

#[test]
fn group_and_box_keeps_the_group_in_view_inside_the_arena_and_replays_the_same() {
    let scene = sample();
    let arena = CameraConfine {
        object: "arena".into(),
        size: [20.0, 10.0, 10.0],
    };
    let arena_at = DMat4::from_translation(DVec3::new(0.0, 5.0, 5.0));
    let run = || {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut states = Vec::new();
        let (mut held, mut three, mut sizes) = (0, 0, Vec::new());
        // 30 seconds: one walk out and back, and the start of the next.
        for tick in 0..1800 {
            engine.step(&mut runtime).unwrap();
            let view = pose(&runtime, "view-camera");
            let eye = DVec3::from_array(view.eye.map(f64::from));
            assert!(arena.holds(eye, arena_at, 1e-4), "tick {tick}: {eye}");
            let pair = at(&runtime, "pair");
            // Riding 9 behind Pair, it is held at the back face.
            if pair.z + 9.0 < -0.5 {
                assert!(eye.z.abs() < 1e-4, "tick {tick}: {eye}");
                held += 1;
            }
            let (red, blue, green) = (
                at(&runtime, "red"),
                at(&runtime, "blue"),
                at(&runtime, "green"),
            );
            if (pair - (red + blue + green) / 3.0).length() < 1e-4 {
                three += 1;
            }
            // Fit Damping lets the view lag behind fast changes; after the
            // first second every member is in view, room around it aside.
            if tick > 60 {
                for member in [red, blue] {
                    assert!(
                        in_view(&view, member, 0.0),
                        "tick {tick}: {member} {view:?}"
                    );
                }
            }
            if let TransformProjection::Orthographic { vertical_size } =
                pose(&runtime, "top-camera").projection
            {
                sizes.push(vertical_size);
            }
            states.push(state(&runtime));
        }
        assert!(held > 60, "held {held} ticks");
        assert!(three > 60, "Green was a member for {three} ticks");
        let (least, most) = sizes
            .iter()
            .fold((f32::INFINITY, 0.0_f32), |(a, b), &s| (a.min(s), b.max(s)));
        assert!(least >= 8.0 && most > least + 1.0, "{least} {most}");
        states
    };
    assert_eq!(run(), run());
}

#[test]
fn a_save_and_restore_mid_run_carries_on_as_the_run_did() {
    // The run as it was, and the same run restored at tick 420. Tick 300 is
    // mid-walk, where both views are changing size.
    let (kept, kept_views) = saved_run("");
    let (poses, views) = saved_run("if ticks == 420 then assert(h.save.restore(\"mid\")) end");
    // The restore lands at the end of tick 420 and each script's on_load
    // runs at the start of tick 421, so ticks 421.. repeat ticks 301..: the
    // walkers, the group and the camera riding it.
    for offset in 0..500 {
        assert_eq!(
            poses[420 + offset],
            kept[300 + offset],
            "tick {}",
            421 + offset
        );
    }
    assert_ne!(poses[299], poses[330], "they were walking");
    // A save keeps no damping, so each view eases from where it was. Both
    // settle on what the run showed, Green joining the group included.
    let apart = |offset: usize| {
        views[420 + offset]
            .iter()
            .zip(&kept_views[300 + offset])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max)
    };
    assert!(apart(0) > 1e-3, "the views had moved on: {}", apart(0));
    for offset in 200..500 {
        assert!(apart(offset) < 1e-2, "{offset}: {}", apart(offset));
    }
}

/// Every object pose and both cameras' eye, direction and size for 920
/// ticks of the sample, saved at tick 300; `more` is Lua run each tick.
fn saved_run(more: &str) -> (Vec<String>, Vec<Vec<f32>>) {
    let mut scene = sample();
    let source = "saver-source".to_owned();
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: "Assets/saver.lua".into(),
            text: format!(
                r#"local ticks = 0
return {{ on_update = function(_, _, _, h)
    ticks = ticks + 1
    local level = {{}}
    for _, id in ipairs({{ "red", "blue", "green", "pair", "controller" }}) do
        level[#level + 1] = h.find(id)
    end
    if ticks == 300 then assert(h.save.objects("mid", level) == 5) end
    {more}
end }}"#
            ),
        },
    );
    let controller = scene
        .objects
        .iter_mut()
        .find(|object| object.id == "controller")
        .unwrap();
    controller.components.push(ComponentInstance {
        id: "saver".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("controller".into()),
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
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Group").unwrap();
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session = SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store);
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    let (mut poses, mut views) = (Vec::new(), Vec::new());
    for _ in 0..920 {
        engine.step(&mut runtime).unwrap();
        poses.push(format!("{:?}", runtime.component_transforms()));
        views.push(
            ["view-camera", "top-camera"]
                .into_iter()
                .flat_map(|id| {
                    let pose = pose(&runtime, id);
                    let size = match pose.projection {
                        TransformProjection::Perspective {
                            vertical_fov_degrees,
                        } => vertical_fov_degrees,
                        TransformProjection::Orthographic { vertical_size } => vertical_size,
                    };
                    pose.eye.into_iter().chain(pose.forward).chain([size])
                })
                .collect(),
        );
    }
    (poses, views)
}

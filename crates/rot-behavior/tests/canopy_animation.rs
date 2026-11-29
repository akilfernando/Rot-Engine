use glam::DVec3;
use rot_behavior::{decode_clips, Engine, Limits};
use rot_scene::component_scene::{Component, ComponentScene};
use std::{collections::BTreeMap, fs, path::Path};

#[test]
fn canopy_runner_clips_keep_relaxed_idle_and_alternating_stride() {
    let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
    let fixture = tempfile::tempdir().unwrap();
    let assets = fixture.path().join("Assets");
    fs::create_dir(&assets).unwrap();
    for file in ["runner.glb", "runner.glb.rotmeta"] {
        fs::copy(project.join("Assets").join(file), assets.join(file)).unwrap();
    }
    let (store, warnings) = rot_assets::AssetStore::open_project(fixture.path()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let model = store.models().next().expect("the runner imports");
    assert_eq!(model.clips.len(), 4);
    let ids = model.clips.values().map(|clip| clip.id.clone()).collect();
    let exported = store.export_snapshot(&ids).unwrap();
    let clips = decode_clips(exported.clips()).unwrap();

    // Sample the same hierarchy, skin and target mapping the game uses.
    let mut rig =
        ComponentScene::read_json(fs::File::open(project.join("level-1.scene.json")).unwrap())
            .unwrap();
    rig.objects
        .retain(|object| object.id.starts_with("runner-rig"));
    rig.prefabs.clear();
    rig.gameplay_camera = None;
    let animator_index = rig
        .objects
        .iter()
        .position(|object| object.id == "runner-rig")
        .unwrap();
    let animator = &mut rig.objects[animator_index];
    animator.parent = None;
    animator
        .components
        .retain(|part| matches!(part.kind, Component::Animator { .. }));

    let indices: BTreeMap<_, _> = rig
        .objects
        .iter()
        .enumerate()
        .map(|(index, object)| (object.name.clone(), index))
        .collect();
    for (name, duration) in [
        ("Idle", 1.375),
        ("Walk", 1.),
        ("Run", 17. / 24.),
        ("Jump", 13. / 24.),
    ] {
        let clip = &model.clips[name];
        assert!((f64::from(clip.duration) - duration).abs() < 1e-6, "{name}");
        let Component::Animator {
            binding,
            state_machine,
            ..
        } = &mut rig.objects[animator_index].components[0].kind
        else {
            panic!("runner has an Animator");
        };
        binding.clip.clone_from(&clip.id);
        binding.looping = name != "Jump";
        *state_machine = None;
        let mut engine = Engine::new(Limits {
            fixed_dt: duration / 120.0,
            ..Default::default()
        })
        .unwrap();
        engine.set_clips(clips.clone());
        let mut playback = engine.reset_component(&rig, 0).unwrap();
        assert!(!playback
            .draw_frame()
            .hierarchy()
            .unwrap()
            .skin_matrices()
            .is_empty());
        let mut poses = BTreeMap::new();
        for tick in 1..=121 {
            engine.step(&mut playback).unwrap();
            if ![1, 15, 30, 60, 90, 105, 119, 120, 121].contains(&tick) {
                continue;
            }
            let world = playback.world_matrices().unwrap();
            let position = |joint: &str| world[indices[joint]].w_axis.truncate();
            let left = position("LeftHand") - position("LeftArm");
            let right = position("RightHand") - position("RightArm");
            let span = position("LeftHand").distance(position("RightHand"));
            let feet = position("LeftFoot") - position("RightFoot");
            assert!(span < 0.67, "{name} at {tick}: wrist span {span}");
            if name == "Idle" {
                assert!(
                    left.y < -0.35 && right.y < -0.35,
                    "{name} at {tick}: {left} {right}"
                );
                for side in ["Left", "Right"] {
                    let arm = position(&format!("{side}Arm"));
                    let elbow = position(&format!("{side}ForeArm"));
                    let wrist = position(&format!("{side}Hand"));
                    let elbow_flex = (elbow - arm).angle_between(wrist - elbow).to_degrees();
                    assert!(
                        (12.0..35.0).contains(&elbow_flex),
                        "{side} elbow at {tick}: {elbow_flex}"
                    );
                }
            }
            poses.insert(tick, [left, right, feet]);
        }
        if name == "Walk" || name == "Run" {
            let [left, right, feet] = poses[&1];
            let [mid_left, mid_right, mid_feet] = poses[&60];
            assert!(
                feet.z.abs() > 0.20 && mid_feet.z.abs() > 0.45,
                "{name}: {feet} {mid_feet}"
            );
            assert!(
                feet.z * mid_feet.z < 0.0,
                "{name}: feet should exchange lead"
            );
            assert!(
                (left.z - right.z) * (mid_left.z - mid_right.z) < 0.0,
                "{name}: arms should exchange lead"
            );
            for pair in poses[&119].into_iter().zip(poses[&121]) {
                let delta: DVec3 = pair.0 - pair.1;
                assert!(delta.length() < 0.075, "{name} loop seam: {delta}");
            }
        }
        if name == "Jump" {
            let [left, right, _] = poses[&60];
            assert!(
                (left.z - poses[&1][0].z).abs() > 0.15 && (right.z - poses[&1][1].z).abs() > 0.15
            );
        }
    }
}

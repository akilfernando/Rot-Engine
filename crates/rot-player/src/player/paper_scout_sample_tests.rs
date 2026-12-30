//! The Paper Scout sample in the player: the Animator bends one picture on
//! its bones, walking and turning, and the lantern goes with the hand.
use super::{step_with_input, PlayerApp};
use rot_assets::AssetStore;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::input::{ActionFrame, ActionValue};
use rot_scene::sprite_rig;
use std::path::Path;

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;

#[test]
fn paper_scout_sample_walks_on_its_bones_and_carries_the_lantern() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/paper-scout")
        .canonicalize()
        .unwrap();
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("Assets")).unwrap();
    for entry in std::fs::read_dir(example.join("Assets")).unwrap() {
        let entry = entry.unwrap();
        let to = temp.path().join("Assets").join(entry.file_name());
        std::fs::copy(entry.path(), to).unwrap();
    }
    let (assets, issues) = AssetStore::open_project(temp.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let mut scene = ComponentScene::read_project_scene(&example.join("scout.scene.json")).unwrap();
    let sources = (scene.script_asset_ids().into_iter())
        .map(|id| {
            let (info, text) = assets.verify_script(id).unwrap();
            let file = ScriptFile {
                asset_id: id.to_owned(),
                path: info.source.clone(),
                text: text.to_string(),
            };
            (id.to_owned(), file)
        })
        .collect();
    scene.bake_script_assets(sources).unwrap();
    // The scene's bones are those of the rig file.
    let (rig, _) = rot_assets::read_project_rig2d(temp.path(), "Assets/scout.rig2d").unwrap();
    let index = |id: &str| (scene.objects.iter()).position(|object| object.id == id);
    let owner = index("scout").unwrap();
    let sprite = sprite_rig::sprite_of(&scene.objects[owner]).unwrap();
    let (joints, binds) = sprite_rig::skin_of(&scene.objects[owner]).unwrap();
    assert!(sprite_rig::matches_rig(sprite, &rig, binds));
    let rests = sprite_rig::rest_transforms(sprite, &rig);
    for ((joint, bone), rest) in joints.iter().zip(&rig.bones).zip(rests) {
        let object = &scene.objects[index(joint).unwrap()];
        assert_eq!(object.name, bone.name);
        for side in 0..3 {
            assert!((object.transform.translation[side] - rest.translation[side]).abs() < 1e-5);
            assert!((object.transform.rotation[side] - rest.rotation[side]).abs() < 1e-5);
        }
    }

    let mut app = PlayerApp::from_packed_scene(
        "Paper Scout".into(),
        Box::new(scene.clone()),
        assets.mesh_snapshots(),
        assets.texture_snapshots(),
        None,
        DT,
    )
    .unwrap();
    app.set_clips(rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap());
    let mut runtime = rot_app::Runtime::new(app, DT).unwrap();
    runtime.reset().unwrap();
    let [shin, hand, lantern] =
        ["scout-near-shin", "scout-near-forearm", "scout-lantern"].map(|id| index(id).unwrap());
    // How far the shin turns over a second of `move_x`, the hand and the
    // lantern in the world, and the scout's place.
    let mut walk = |move_x: f64| {
        let (mut least, mut most) = (f32::INFINITY, f32::NEG_INFINITY);
        for _ in 0..60 {
            let mut frame = ActionFrame::default();
            let value = ActionValue::Axis1d { value: move_x };
            frame.0.insert("move_x".into(), value);
            let tick = runtime.tick();
            step_with_input(&mut runtime, tick, frame).unwrap();
            let game = runtime.app().runtime.as_ref().unwrap();
            let turn = game.component_transforms().unwrap()[shin].rotation[2];
            (least, most) = (least.min(turn), most.max(turn));
        }
        let game = runtime.app().runtime.as_ref().unwrap();
        let world = game.world_matrices().unwrap();
        let at = |index: usize| world[index].w_axis.truncate();
        let frame = game.draw_frame();
        let posed = frame.hierarchy().unwrap().skin_matrices().len();
        assert_eq!(posed, rig.bones.len());
        let x = runtime.app().object_translation("scout").unwrap()[0];
        (most - least, at(lantern) - at(hand), x)
    };
    let (still, held, start) = walk(0.0);
    assert!(still < 0.05, "Idle keeps the leg still: {still}");
    assert!(held.x > 0.2, "the lantern is out in front: {held}");
    let (stride, _, right) = walk(1.0);
    assert!(stride > 0.3, "Walk bends the knee: {stride}");
    assert!(right > start + 1.0);
    let (_, held, left) = walk(-1.0);
    assert!(left < right - 1.0);
    assert!(held.x < 0.0, "turned about, the lantern too: {held}");
}

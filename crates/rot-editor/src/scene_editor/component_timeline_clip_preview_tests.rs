//! A Timeline's model clips posed while stopped: in the Scene view through
//! the Timeline preview, and in the Game view through the Timeline pane.
use super::*;
use rot_assets::fixtures::{animated_glb, AnimatedFixture};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::timeline::TimelineClip;
use rot_scene::{Scene, Session};

/// An editor on a placed `Rig` whose object also holds a 3 s Timeline that
/// plays the model's `Swing` clip from 0.5 s for 2 s on its Animator, which
/// has no states. Swing turns the arm 90 degrees at one second and slides
/// it to x = 2 at two. Returns the owner, the Timeline and the arm.
fn clip_editor() -> (
    tempfile::TempDir,
    ComponentWorkspace,
    String,
    String,
    String,
) {
    let folder = tempfile::tempdir().unwrap();
    let placed_path = folder.path().join("placed.json");
    ComponentScene::from_legacy(&Session::new(Scene::empty("clips")).unwrap())
        .unwrap()
        .save_new(&placed_path)
        .unwrap();
    std::fs::write(
        folder.path().join("rig.glb"),
        animated_glb(AnimatedFixture::default()),
    )
    .unwrap();
    let mut assets = rot_assets::AssetStore::open(folder.path()).unwrap();
    let rig = assets.import_glb_at(0, "rig", "rig.glb").unwrap();
    let mut editor = ComponentWorkspace::new(
        placed_path.clone(),
        ComponentSession::open(&placed_path).unwrap(),
    );
    editor.meshes = assets.mesh_snapshots();
    editor.assets = Some(assets.project_snapshot());
    let owner = editor.place_model("rig", None, None).unwrap();
    let mut scene = editor.session.scene().clone();
    let object = scene
        .objects
        .iter_mut()
        .find(|object| object.id == owner)
        .unwrap();
    let (animator, arm) = object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Animator { binding, .. } => {
                Some((component.id.clone(), binding.targets["Rig/Arm"].clone()))
            }
            _ => None,
        })
        .unwrap();
    object.components.push(ComponentInstance {
        id: "rig-timeline".into(),
        enabled: true,
        kind: Component::Timeline(Timeline {
            duration: 3.0,
            clips: vec![TimelineClip {
                time: 0.5,
                length: 2.0,
                animator,
                clip: rig.clips["Swing"].id.clone(),
                offset: 0.0,
                speed: 1.0,
            }],
            ..Timeline::default()
        }),
    });
    let path = folder.path().join("scene.json");
    scene.save_new(&path).unwrap();
    let assets = editor.assets.take();
    let meshes = std::mem::take(&mut editor.meshes);
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.meshes = meshes;
    editor.assets = assets;
    editor.refresh();
    (folder, editor, owner, "rig-timeline".into(), arm)
}

/// The arm's x offset from `rest` and its turn about Z, in a draw matrix.
fn offset_and_turn(matrix: glam::Mat4, rest: glam::Mat4) -> (f64, f64) {
    (
        f64::from(matrix.w_axis.x - rest.w_axis.x),
        f64::from(matrix.x_axis.y).atan2(f64::from(matrix.x_axis.x)),
    )
}

#[test]
fn scrubbing_a_timeline_with_a_clip_moves_the_bones_and_changes_nothing_saved() {
    let (folder, mut editor, owner, timeline, arm) = clip_editor();
    let file = std::fs::read(folder.path().join("scene.json")).unwrap();
    let scene = editor.session.scene().clone();
    let revision = editor.session.revision();
    let committed = editor.preview.as_ref().unwrap().clone();
    let row = committed
        .scene()
        .objects
        .iter()
        .position(|object| object.id == arm)
        .unwrap();
    let rest = committed.draw_matrices()[row];
    // Before the clip, one second into it (the full turn, half the slide),
    // and after it.
    for (seconds, (x, angle)) in [
        (0.25, (0.0, 0.0)),
        (1.5, (1.0, std::f64::consts::FRAC_PI_2)),
        (2.75, (0.0, 0.0)),
    ] {
        editor
            .seek_animation_preview(&owner, &timeline, seconds)
            .unwrap();
        let preview = editor.current_animation_preview().unwrap();
        let (shown_x, shown_angle) = offset_and_turn(preview.projection.draw_matrices()[row], rest);
        assert!(
            (shown_x - x).abs() < 1e-5 && (shown_angle - angle).abs() < 1e-5,
            "at {seconds}: x {shown_x}, angle {shown_angle}"
        );
    }
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(editor.session.scene(), &scene);
    assert!(!editor.session.is_dirty());
    assert_eq!(
        editor.preview.as_ref().unwrap().draw_matrices(),
        committed.draw_matrices(),
        "the scene's own projection never moved"
    );
    assert_eq!(
        std::fs::read(folder.path().join("scene.json")).unwrap(),
        file
    );
}

#[test]
fn the_timeline_pane_shows_the_clip_pose_in_game_while_stopped() {
    let (_folder, mut editor, owner, timeline, arm) = clip_editor();
    let ctx = egui::Context::default();
    let revision = editor.session.revision();
    editor.open_sequencer(&owner, &timeline);
    editor.update_sequencer(&ctx);
    // The arm's world matrix in the Game view's frame.
    let arm_at = |editor: &mut ComponentWorkspace, seconds: f64| {
        editor.sequencer.seek(seconds);
        let frame = editor.sequencer.frame().unwrap();
        let row = frame
            .scene()
            .objects
            .iter()
            .position(|object| object.id == arm)
            .unwrap();
        frame.hierarchy().unwrap().matrices()[row]
    };
    let before = arm_at(&mut editor, 0.25);
    let (x, angle) = offset_and_turn(arm_at(&mut editor, 1.5), before);
    assert!(
        (x - 1.0).abs() < 1e-5 && (angle - std::f64::consts::FRAC_PI_2).abs() < 1e-5,
        "one second into the clip: x {x}, angle {angle}"
    );
    assert_eq!(
        arm_at(&mut editor, 2.75),
        before,
        "after the clip the arm is as saved"
    );
    assert_eq!(editor.session.revision(), revision);
    assert!(!editor.session.is_dirty());
}

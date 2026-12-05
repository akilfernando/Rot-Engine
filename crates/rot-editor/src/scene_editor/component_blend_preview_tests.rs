//! The Scene preview of a two-parameter Blend Tree.
use super::*;
use rot_assets::fixtures::{animated_glb, AnimatedFixture};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{blend_space::BlendSpace, Scene, Session};

/// An editor on a placed `Rig` whose Animator has a two-parameter tree:
/// `Flat` (arm still, slides to x = -2) at (0, 0), and the default `Swing`
/// (arm turns 90 degrees at one second, slides to x = 2) at (1, 0) and (0, 1).
fn blend_editor() -> (
    tempfile::TempDir,
    ComponentWorkspace,
    String,
    String,
    String,
) {
    let folder = tempfile::tempdir().unwrap();
    let placed_path = folder.path().join("placed.json");
    ComponentScene::from_legacy(&Session::new(Scene::empty("blend")).unwrap())
        .unwrap()
        .save_new(&placed_path)
        .unwrap();
    std::fs::write(
        folder.path().join("rig.glb"),
        animated_glb(AnimatedFixture::default()),
    )
    .unwrap();
    std::fs::write(
        folder.path().join("flat.glb"),
        animated_glb(AnimatedFixture {
            mid_angle: 0.0,
            end_x: -2.0,
            ..Default::default()
        }),
    )
    .unwrap();
    let mut assets = rot_assets::AssetStore::open(folder.path()).unwrap();
    let rig = assets.import_glb_at(0, "rig", "rig.glb").unwrap();
    let flat = assets.import_glb_at(1, "flat", "flat.glb").unwrap();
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
    let component = object
        .components
        .iter_mut()
        .find(|component| matches!(component.kind, Component::Animator { .. }))
        .unwrap();
    let Component::Animator {
        binding,
        state_machine,
        ..
    } = &mut component.kind
    else {
        unreachable!()
    };
    let arm = binding.targets["Rig/Arm"].clone();
    let swing = &rig.clips["Swing"].id;
    *state_machine = Some(
        serde_json::from_value(serde_json::json!({
            "entry_state":"Move",
            "parameters":{"move_x":{"type":"float","default":0},"move_y":{"type":"float","default":0}},
            "states":[{"name":"Move","blend":{"parameter":"move_x","parameter_y":"move_y","children":[
                {"clip":flat.clips["Swing"].id,"threshold":0},
                {"clip":swing,"threshold":1},
                {"clip":swing,"threshold":0,"threshold_y":1}
            ]}}]
        }))
        .unwrap(),
    );
    let component_id = component.id.clone();
    let path = folder.path().join("scene.json");
    scene.save_new(&path).unwrap();
    let assets = editor.assets.take();
    let meshes = std::mem::take(&mut editor.meshes);
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.meshes = meshes;
    editor.assets = assets;
    editor.refresh();
    (folder, editor, owner, component_id, arm)
}

#[test]
fn a_blend_preview_poses_the_weighted_clips_at_the_point_and_saves_nothing() {
    let (folder, mut editor, owner, component, arm) = blend_editor();
    let file = std::fs::read(folder.path().join("scene.json")).unwrap();
    let scene = editor.session.scene().clone();
    let revision = editor.session.revision();
    let row = editor
        .preview
        .as_ref()
        .unwrap()
        .scene()
        .objects
        .iter()
        .position(|object| object.id == arm)
        .unwrap();
    let rest = editor.preview.as_ref().unwrap().draw_matrices()[row];
    let space = BlendSpace::new([[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]]).unwrap();
    let mut weights = Vec::new();
    for point in [
        [0.0, 0.0],
        [1.0, 0.0],
        [0.0, 1.0],
        [0.5, 0.5],
        [0.3, 0.2],
        [2.0, 2.0],
    ] {
        assert!(editor
            .preview_blend_point(&owner, &component, "Move", point)
            .is_ok());
        // Every clip is two seconds long, so one second is half way for each.
        editor
            .seek_animation_preview(&owner, &component, 1.0)
            .unwrap();
        let preview = editor.current_animation_preview().unwrap();
        assert_eq!(preview.blend_point(), Some(("Move", point)));
        let matrix = preview.projection.draw_matrices()[row];
        space.weights(point.map(f64::from), &mut weights);
        let flat = weights[0];
        // Half way, Flat is at x = -1 with the arm still; Swing is at x = 1
        // turned 90 degrees. The blend lerps x and slerps the turn.
        let expected_x = -flat + (1.0 - flat);
        let expected_angle = (1.0 - flat) * std::f64::consts::FRAC_PI_2;
        let x = f64::from(matrix.w_axis.x - rest.w_axis.x);
        let angle = f64::from(matrix.x_axis.y).atan2(f64::from(matrix.x_axis.x));
        assert!(
            (x - expected_x).abs() < 1e-5,
            "{point:?}: x {x} vs {expected_x}"
        );
        assert!(
            (angle - expected_angle).abs() < 1e-5,
            "{point:?}: angle {angle} vs {expected_angle}"
        );
    }
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(editor.session.scene(), &scene);
    assert!(editor.save() || editor.session.revision() == revision);
    assert_eq!(
        std::fs::read(folder.path().join("scene.json")).unwrap(),
        file
    );
}

#[test]
fn a_blend_preview_keeps_its_place_in_the_loop_when_the_point_moves() {
    let (_folder, mut editor, owner, component, _) = blend_editor();
    editor
        .preview_blend_point(&owner, &component, "Move", [1.0, 0.0])
        .unwrap();
    editor
        .seek_animation_preview(&owner, &component, 0.5)
        .unwrap();
    editor
        .preview_blend_point(&owner, &component, "Move", [0.0, 0.0])
        .unwrap();
    let preview = editor.current_animation_preview().unwrap();
    assert_eq!(preview.observation()["seconds"], 0.5);
    assert_eq!(preview.blend_point(), Some(("Move", [0.0, 0.0])));
    // The point is a preview setting, not a scene edit.
    assert_eq!(editor.session.revision(), 0);
    assert!(editor
        .preview_blend_point(&owner, &component, "Missing", [0.0, 0.0])
        .is_err());
}

/// Through the agent tools alone: a one-parameter tree becomes a
/// two-parameter tree, gains an additive layer, and a bad layout is refused.
#[test]
fn agent_edits_turn_a_one_parameter_tree_into_two_and_add_an_additive_layer() {
    use serde_json::{json, Value};

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("scene.json");
    ComponentScene::from_legacy(&Session::new(Scene::empty("agent")).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    std::fs::write(
        folder.path().join("rig.glb"),
        animated_glb(AnimatedFixture {
            second_clip_name: Some("Raise"),
            ..Default::default()
        }),
    )
    .unwrap();
    let mut assets = rot_assets::AssetStore::open(folder.path()).unwrap();
    let model = assets.import_glb_at(0, "rig", "rig.glb").unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.meshes = assets.mesh_snapshots();
    editor.assets = Some(assets.project_snapshot());
    let owner = editor.place_model("rig", None, None).unwrap();
    let asset_revision = editor.assets.as_ref().unwrap().revision().to_string();
    let swing = model.clips["Swing"].id.clone();
    let raise = model.clips["Raise"].id.clone();
    // The placed Animator as the edit tool takes it.
    let mut component = serde_json::to_value(
        editor.session.scene().objects[0]
            .components
            .iter()
            .find(|component| matches!(component.kind, Component::Animator { .. }))
            .unwrap(),
    )
    .unwrap();
    let edit = |editor: &mut ComponentWorkspace, component: &Value, revision: u64| {
        editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session","expected_revision":revision.to_string(),
                "expected_asset_revision":asset_revision,
                "edits":[{"operation":"replace","object_id":owner,"component":component}]
            }),
        )
    };
    component["state_machine"] = json!({
        "entry_state":"Move",
        "parameters":{"move_x":{"type":"float"},"move_y":{"type":"float"}},
        "states":[{"name":"Move","blend":{"parameter":"move_x","children":[
            {"clip":swing,"threshold":0},{"clip":raise,"threshold":1}
        ]}}]
    });
    let reply = edit(&mut editor, &component, 1);
    assert_eq!(reply["ok"], true, "{reply}");
    let one_parameter = editor.session.scene().clone();

    let mut two = component.clone();
    two["state_machine"]["states"][0]["blend"] = json!({
        "parameter":"move_x","parameter_y":"move_y","children":[
            {"clip":swing,"threshold":0},{"clip":raise,"threshold":0,"threshold_y":1},
            {"clip":swing,"threshold":1,"threshold_y":1}
        ]
    });
    two["state_machine"]["layers"] = json!([{"name":"Breathe","clip":raise,
        "mask_root":"Rig/Arm","weight":0.5,"blending":"additive","reference_time":0.25}]);
    // Two clips at one position are refused by name and change nothing.
    let mut same = two.clone();
    same["state_machine"]["states"][0]["blend"]["children"][2]["threshold"] = json!(0);
    let refused = edit(&mut editor, &same, 2);
    assert_eq!(refused["ok"], false, "{refused}");
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("two clips at the same position"),
        "{refused}"
    );
    assert_eq!(editor.session.scene(), &one_parameter);

    let reply = edit(&mut editor, &two, 2);
    assert_eq!(reply["ok"], true, "{reply}");
    let Component::Animator {
        state_machine: Some(machine),
        ..
    } = &editor.session.scene().objects[0].components[0].kind
    else {
        panic!("missing state machine")
    };
    let blend = machine.states[0].blend.as_ref().unwrap();
    assert_eq!(blend.parameter_y.as_deref(), Some("move_y"));
    assert_eq!(blend.children[2].threshold_y, 1.0);
    assert_eq!(
        machine.layers[0].blending,
        rot_scene::AnimatorLayerBlending::Additive
    );
    assert_eq!(machine.layers[0].reference_time, Some(0.25));
    // The edit reads back through the same tool and shares Undo.
    let inspect = editor.ai_command(
        "session",
        "scene_components_inspect",
        &json!({"object_id":owner,"component_id":component["id"]}),
    );
    let read = inspect.to_string();
    for field in [
        r#""parameter_y":"move_y""#,
        r#""threshold_y":1.0"#,
        r#""blending":"additive""#,
        r#""reference_time":0.25"#,
    ] {
        assert!(read.contains(field), "{field}: {inspect}");
    }
    editor.session.undo(3).unwrap();
    assert_eq!(editor.session.scene(), &one_parameter);
}

//! 2D follow in the Inspector and through `scene_components_edit`: the
//! Follow Target picker, two-axis rows and Level Bounds, one Undo step per
//! edit that survives save and reopen, the stopped Game camera centred on
//! the target, and refusals.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_follow_2d::test_axis;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::camera_follow_2d::{CameraFollow2d, FollowBounds};
use rot_scene::component_scene::{
    CameraView, Component, ComponentSession, OrthographicClip, TransformLens, TransformOrthographic,
};
use serde_json::json;

/// An orthographic camera on the first object at z 10, 6 high at 2:1; the
/// second object is "Runner".
fn follow_rig() -> Rig {
    Rig::new(|scene| {
        let mut camera = AddComponent::Camera.instance("side-camera".into());
        if let Component::Camera { view, .. } = &mut camera.kind {
            *view = CameraView::Transform(TransformLens::Orthographic(TransformOrthographic::new(
                6.0,
                Some(2.0),
                OrthographicClip {
                    near: 0.1,
                    far: 100.0,
                },
            )));
        }
        let holder = &mut scene.objects[0];
        holder.components.push(camera);
        holder.parent = None;
        holder.transform.translation = [0.0, 0.0, 10.0];
        holder.transform.rotation = [0.0; 3];
        scene.objects[1].name = "Runner".into();
        scene.objects[1].transform.translation = [4.0, 1.0, 0.0];
        scene.gameplay_camera = Some("side-camera".into());
    })
}

fn follow(rig: &Rig) -> Option<CameraFollow2d> {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Camera {
            view: CameraView::Transform(TransformLens::Orthographic(lens)),
            ..
        } => lens.follow.clone(),
        _ => unreachable!(),
    }
}

fn focus(rig: &mut Rig, id: Option<egui::Id>) {
    rig.ctx
        .memory_mut(|memory| memory.request_focus(id.expect("drawn")));
}

/// Type into one axis of a two-axis row and press Enter.
fn type_axis(rig: &mut Rig, label: Text, axis: usize, value: &str) {
    let id = test_axis(&rig.ctx, label, axis);
    focus(rig, id);
    rig.frame(vec![]);
    let modifiers = egui::Modifiers::COMMAND;
    rig.frame(vec![
        egui::Event::ModifiersChanged(modifiers),
        egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        },
        egui::Event::ModifiersChanged(egui::Modifiers::NONE),
        egui::Event::Text(value.into()),
    ]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
}

#[test]
fn follow_rows_are_one_undo_step_each_and_survive_reopening() {
    let mut rig = follow_rig();
    let before = rig.editor.session.scene().clone();
    let runner = before.objects[1].id.clone();
    let steps = |rig: &Rig, count, label: Text| {
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    };
    // Without a target only the picker shows.
    assert!(component_field::test_field(&rig.ctx, Text::CameraLookAhead).is_none());
    let id = component_field::test_field(&rig.ctx, Text::CameraFollowTarget);
    focus(&mut rig, id);
    rig.key(egui::Key::Enter);
    let id = component_field::test_field(&rig.ctx, Text::ScriptSearchReferences);
    focus(&mut rig, id);
    rig.frame(vec![egui::Event::Text("runner".into())]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(follow(&rig), Some(CameraFollow2d::new(runner.clone())));
    steps(&rig, 1, Text::CameraFollowTarget);
    let targeted = rig.editor.session.scene().clone();

    type_axis(&mut rig, Text::CameraDeadZone, 0, "2");
    assert_eq!(follow(&rig).unwrap().dead_zone, [2.0, 0.0]);
    steps(&rig, 2, Text::CameraDeadZone);
    let zoned = rig.editor.session.scene().clone();

    rig.type_in(Text::CameraLookAhead, "0.25");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(follow(&rig).unwrap().look_ahead, 0.25);
    steps(&rig, 3, Text::CameraLookAhead);
    let leading = rig.editor.session.scene().clone();

    let id = component_field::test_field(&rig.ctx, Text::CameraFollowBounds);
    focus(&mut rig, id);
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
    assert_eq!(
        follow(&rig).unwrap().bounds,
        Some(FollowBounds {
            min: [-20.0, -10.0],
            max: [20.0, 10.0],
        })
    );
    steps(&rig, 4, Text::CameraFollowBounds);
    let bounded = rig.editor.session.scene().clone();

    type_axis(&mut rig, Text::CameraBoundsMax, 0, "30");
    assert_eq!(follow(&rig).unwrap().bounds.unwrap().max, [30.0, 10.0]);
    steps(&rig, 5, Text::CameraBoundsMax);
    // A min past the max is not taken.
    let widened = rig.editor.session.scene().clone();
    type_axis(&mut rig, Text::CameraBoundsMin, 0, "40");
    assert_eq!(rig.editor.session.scene(), &widened);
    assert_eq!(rig.editor.session.history_position(), (5, 5));

    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"follow\""), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in [&bounded, &leading, &zoned, &targeted, &before] {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}

#[test]
fn edits_through_mcp_are_checked_and_the_stopped_view_is_centred_on_the_target() {
    let mut rig = follow_rig();
    let before = rig.editor.session.scene().clone();
    let id = before.objects[0].id.clone();
    let runner = before.objects[1].id.clone();
    let edit = |rig: &mut Rig, view: serde_json::Value| {
        let revision = rig.editor.session.revision().to_string();
        rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":revision,
                "edits":[{"operation":"replace","object_id":id,"component":{
                    "id":"side-camera","enabled":true,"type":"camera","view":view
                }}]
            }),
        )
    };
    let ortho = |follow: serde_json::Value| {
        json!({
            "type":"transform_orthographic","vertical_size":6.0,"aspect_ratio":2.0,
            "clip":{"near":0.5,"far":100.0},"follow":follow
        })
    };
    for refused in [
        ortho(json!({"target":"no-such-object"})),
        ortho(json!({"target":runner,"damping":[11.0,0.0]})),
        ortho(json!({"target":runner,"bounds":{"min":[5.0,0.0],"max":[1.0,4.0]}})),
        json!({"type":"transform_perspective","vertical_fov_degrees":50.0,"follow":{"target":runner}}),
        {
            let mut both = ortho(json!({"target":runner}));
            both["look_at"] = json!({"target":runner});
            both
        },
    ] {
        let reply = edit(&mut rig, refused.clone());
        assert_eq!(reply["ok"], false, "{refused}: {reply}");
        assert_eq!(rig.editor.session.scene(), &before);
    }
    let view = ortho(json!({
        "target":runner,"offset":[0.0,0.5],"dead_zone":[2.0,1.0],"damping":[0.25,0.5],
        "look_ahead":0.25,"bounds":{"min":[-10.0,-5.0],"max":[30.0,5.0]}
    }));
    let reply = edit(&mut rig, view.clone());
    assert_eq!(reply["ok"], true, "{reply}");
    let inspected = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":id,"component_id":"side-camera"}),
    );
    assert_eq!(inspected["result"]["component"]["view"], view);
    // Stopped, the Game camera is centred on the target plus the offset:
    // x 4 and y 1.5, inside the bounds less half the 12 by 6 view.
    let camera = rig
        .editor
        .ai_command("scene", "player_view_inspect", &json!({}));
    let eye = &camera["result"]["authored_camera"]["resolved"]["eye"];
    let eye: [f64; 3] = serde_json::from_value(eye.clone()).expect("a vec3");
    assert!(
        (eye[0] - 4.0).abs() < 1e-5 && (eye[1] - 1.5).abs() < 1e-5 && (eye[2] - 10.0).abs() < 1e-5,
        "{camera}"
    );
    // Deleting the target while the camera follows it is refused.
    let followed = rig.editor.session.scene().clone();
    let revision = rig.editor.session.revision();
    let error = rig
        .editor
        .session
        .remove_subtree(revision, &runner)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Follow target"), "{error}");
    assert_eq!(rig.editor.session.scene(), &followed);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

/// Fit Group on a follow whose target holds a Target Group: the switch and
/// a limit are one Undo step each, and a maximum below the minimum is not
/// taken.
#[test]
fn fit_group_rows_are_one_undo_step_each() {
    let mut rig = Rig::new(|scene| {
        let mut camera = AddComponent::Camera.instance("side-camera".into());
        let mut lens = TransformOrthographic::new(
            6.0,
            Some(2.0),
            OrthographicClip {
                near: 0.1,
                far: 100.0,
            },
        );
        let pair = scene.objects[1].id.clone();
        lens.follow = Some(CameraFollow2d::new(pair));
        if let Component::Camera { view, .. } = &mut camera.kind {
            *view = CameraView::Transform(TransformLens::Orthographic(lens));
        }
        let holder = &mut scene.objects[0];
        holder.components.push(camera);
        holder.parent = None;
        let group = &mut scene.objects[1];
        group.parent = None;
        group.components.clear();
        group
            .components
            .push(AddComponent::TargetGroup.instance("pair-group".into()));
    });
    let before = rig.editor.session.scene().clone();
    assert!(component_field::test_field(&rig.ctx, Text::CameraFitMax).is_none());
    let id = component_field::test_field(&rig.ctx, Text::CameraFitGroup);
    focus(&mut rig, id);
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
    let fit = follow(&rig).unwrap().fit.expect("Fit Group is on");
    assert_eq!((fit.min, fit.max), (6.0, 18.0));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::CameraFitGroup.plain())
    );
    let fitted = rig.editor.session.scene().clone();

    rig.type_in(Text::CameraFitMax, "30");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(follow(&rig).unwrap().fit.unwrap().max, 30.0);
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    let widened = rig.editor.session.scene().clone();
    rig.type_in(Text::CameraFitMax, "2");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.editor.session.scene(), &widened, "below the minimum");

    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in [&fitted, &before] {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}

/// Confine To on a camera: picking the box's object and changing its
/// size are one Undo step each and survive save and reopen.
#[test]
fn confine_rows_are_one_undo_step_each() {
    let mut rig = follow_rig();
    let before = rig.editor.session.scene().clone();
    let room = before.objects[1].id.clone();
    let confine = |rig: &Rig| match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Camera { view, .. } => view.confine().cloned(),
        _ => unreachable!(),
    };
    assert!(component_field::test_field(&rig.ctx, Text::CameraConfineSize).is_none());
    let id = component_field::test_field(&rig.ctx, Text::CameraConfineTo);
    focus(&mut rig, id);
    rig.key(egui::Key::Enter);
    let id = component_field::test_field(&rig.ctx, Text::ScriptSearchReferences);
    focus(&mut rig, id);
    rig.frame(vec![egui::Event::Text("runner".into())]);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    let picked = confine(&rig).expect("confined");
    assert_eq!(picked.object, room);
    assert_eq!(picked.size, [20.0, 10.0, 20.0]);
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::CameraConfineTo.plain())
    );
    let confined = rig.editor.session.scene().clone();

    rig.type_in(Text::CameraConfineSize, "30");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    // One axis of the three took the typed width.
    let size = confine(&rig).unwrap().size;
    let changed: Vec<_> = (0..3)
        .filter(|&axis| size[axis] != picked.size[axis])
        .collect();
    assert_eq!(changed.len(), 1, "{size:?}");
    assert_eq!(size[changed[0]], 30.0);
    assert_eq!(rig.editor.session.history_position(), (2, 2));

    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"confine\""), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in [&confined, &before] {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}

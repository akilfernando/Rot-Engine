//! A Camera's Post-processing in the Inspector and through
//! `scene_components_edit`: each change is one Undo step, it survives save
//! and reopen, and anti-aliasing is refused by name.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::scene_editor::component_workspace::component_post_volume::test_tick;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::camera_post::CameraPostProcessing;
use rot_scene::component_scene::{Component, ComponentSession};
use rot_scene::post_effects::PostValue;
use serde_json::{json, Value};

fn camera_rig() -> Rig {
    Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::Camera.instance("look-camera".into()));
    })
}

fn post(rig: &Rig) -> CameraPostProcessing {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Camera {
            post_processing, ..
        } => post_processing.clone(),
        _ => unreachable!(),
    }
}

fn values(post: &CameraPostProcessing) -> Vec<(String, PostValue)> {
    let CameraPostProcessing::Own(overrides) = post else {
        panic!("not Own: {post:?}");
    };
    overrides
        .iter()
        .map(|(field, value)| (field.path(), value.clone()))
        .collect()
}

#[test]
fn the_choice_and_a_ticked_value_are_each_one_undo_step_and_survive_reopening() {
    let mut rig = camera_rig();
    let press = |rig: &mut Rig, id: Option<egui::Id>| {
        let id = id.expect("the control was drawn");
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
    };
    let steps = |rig: &Rig, count, label: Text| {
        assert_eq!(rig.editor.session.history_position(), (count, count));
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    };
    let before = rig.editor.session.scene().clone();
    assert_eq!(post(&rig), CameraPostProcessing::Scene);
    assert!(
        test_tick(&rig.ctx, "grading.saturation").is_none(),
        "the rows show only with Own"
    );

    let choice = component_field::test_field(&rig.ctx, Text::ScenePost);
    press(&mut rig, choice);
    let own = component_field::test_field(&rig.ctx, Text::CameraPostOwn);
    press(&mut rig, own);
    assert_eq!(post(&rig), CameraPostProcessing::Own(Default::default()));
    steps(&rig, 1, Text::ScenePost);
    let chosen = rig.editor.session.scene().clone();

    let tick = test_tick(&rig.ctx, "grading.saturation");
    press(&mut rig, tick);
    assert_eq!(
        values(&post(&rig)),
        [("grading.saturation".to_owned(), PostValue::Number(1.0))]
    );
    steps(&rig, 2, Text::PostVolumeOverride);
    let ticked = rig.editor.session.scene().clone();

    rig.type_in(Text::ScenePostSaturation, "0");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(
        values(&post(&rig)),
        [("grading.saturation".to_owned(), PostValue::Number(0.0))]
    );
    steps(&rig, 3, Text::ScenePostSaturation);

    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"post_processing\""), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in [&ticked, &chosen, &before] {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}

fn edit(rig: &mut Rig, operation: &str, component: Value) -> Value {
    let object = rig.editor.session.scene().objects[0].id.clone();
    let revision = rig.editor.session.revision().to_string();
    rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &json!({
            "expected_session_token":"scene","expected_revision":revision,
            "edits":[{"operation":operation,"object_id":object,"component":component}]
        }),
    )
}

fn inspect(rig: &mut Rig, id: &str) -> Value {
    let object = rig.editor.session.scene().objects[0].id.clone();
    rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":object,"component_id":id}),
    )["result"]["component"]
        .clone()
}

#[test]
fn mcp_add_and_replace_round_trip_and_anti_aliasing_is_refused_by_name() {
    let mut rig = Rig::new(|_| {});
    let before = rig.editor.session.scene().clone();
    let view = json!({"type":"transform_perspective","vertical_fov_degrees":60.0});
    let camera = |post: Value| json!({"id":"side-camera","enabled":true,"type":"camera","view":view,"post_processing":post});
    for (bad, name) in [
        (json!({"own": {"anti_aliasing": "fxaa"}}), "anti_aliasing"),
        (
            json!({"own": {"color_lookup": {"texture": "lut"}}}),
            "color_lookup.texture",
        ),
        (
            json!({"own": {"grading": {"saturation": 5}}}),
            "grading.saturation",
        ),
        (
            json!({"own": {"grading": {"saturaton": 0}}}),
            "grading.saturaton",
        ),
        // An unknown choice fails to read, as any unknown enum value does,
        // with the general message.
        (json!("dim"), "component operation and fields"),
    ] {
        let refused = edit(&mut rig, "add", camera(bad.clone()));
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
        assert!(
            refused["error"].to_string().contains(name),
            "{bad}: {}",
            refused["error"]
        );
    }
    assert_eq!(
        rig.editor.session.scene(),
        &before,
        "refusals write nothing"
    );

    let grey = camera(json!({"own": {"grading": {"saturation": 0.0}}}));
    let added = edit(&mut rig, "add", grey.clone());
    assert_eq!(added["ok"], true, "{added}");
    assert_eq!(inspect(&mut rig, "side-camera"), grey);

    let off = camera(json!("off"));
    let replaced = edit(&mut rig, "replace", off.clone());
    assert_eq!(replaced["ok"], true, "{replaced}");
    assert_eq!(inspect(&mut rig, "side-camera"), off);

    // A replace that leaves it out keeps it, as an omitted cast_shadows is.
    let mut other = off.clone();
    other.as_object_mut().unwrap().remove("post_processing");
    other["priority"] = json!(3);
    let replaced = edit(&mut rig, "replace", other);
    assert_eq!(replaced["ok"], true, "{replaced}");
    let kept = inspect(&mut rig, "side-camera");
    assert_eq!(
        (kept["priority"].clone(), kept["post_processing"].clone()),
        (json!(3), json!("off"))
    );

    // "scene" goes back to the default, which is not written.
    let replaced = edit(&mut rig, "replace", camera(json!("scene")));
    assert_eq!(replaced["ok"], true, "{replaced}");
    assert!(inspect(&mut rig, "side-camera")
        .get("post_processing")
        .is_none());

    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for _ in 0..4 {
        rig.editor.command(Action::Undo);
    }
    assert_eq!(rig.editor.session.scene(), &before);
}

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

const SHADER: &str =
    "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {\n    return rgb.bgr;\n}";
/// Refused on its second line, where it calls a function that is not there.
const BROKEN: &str =
    "fn screen_color(rgb: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {\n    return outline(uv);\n}";

/// Every piece of text drawn in the last frame.
fn drawn_text(shapes: &[egui::epaint::ClippedShape]) -> String {
    fn collect(shape: &egui::Shape, text: &mut String) {
        match shape {
            egui::Shape::Text(shape) => {
                text.push_str(shape.galley.text());
                text.push('\n');
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| collect(shape, text)),
            _ => {}
        }
    }
    let mut text = String::new();
    for clipped in shapes {
        collect(&clipped.shape, &mut text);
    }
    text
}

/// The shader of the first component on the first object: a camera's own
/// or a volume's.
fn shader(rig: &Rig) -> Option<String> {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::Camera {
            post_processing: CameraPostProcessing::Own(own),
            ..
        } => own.screen_color().map(|source| source.to_string()),
        Component::PostProcessVolume(volume) => volume
            .overrides
            .screen_color()
            .map(|source| source.to_string()),
        other => panic!("{other:?}"),
    }
}

/// Open the Screen Color Shader, refuse a broken source with its line,
/// apply one and clear it: two Undo steps, undone in turn.
fn edit_shader_in_the_inspector(mut rig: Rig) {
    let press = |rig: &mut Rig, label: Text| {
        let id = component_field::test_field(&rig.ctx, label)
            .unwrap_or_else(|| panic!("{} was drawn", label.plain()));
        rig.ctx.memory_mut(|memory| memory.request_focus(id));
        rig.key(egui::Key::Enter);
        rig.frame(vec![])
    };
    let before = rig.editor.session.scene().clone();
    press(&mut rig, Text::ScreenColorShader);
    rig.type_in(Text::ScreenColorSource, BROKEN);
    press(&mut rig, Text::ScreenColorApply);
    let text = drawn_text(&rig.frame(vec![]));
    assert!(
        text.contains("Line 2, column"),
        "the place is shown: {text}"
    );
    assert_eq!(
        rig.editor.session.scene(),
        &before,
        "a refusal writes nothing"
    );
    assert_eq!(shader(&rig), None);

    rig.type_in(Text::ScreenColorSource, SHADER);
    press(&mut rig, Text::ScreenColorApply);
    assert_eq!(shader(&rig).as_deref(), Some(SHADER));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::ScreenColorShader.plain())
    );
    let applied = rig.editor.session.scene().clone();
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"screen_color\""), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );

    press(&mut rig, Text::ScreenColorClear);
    assert_eq!(shader(&rig), None);
    assert_eq!(rig.editor.session.history_position(), (2, 2));
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &applied);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn a_cameras_own_shader_is_one_undo_step_and_refused_with_its_place() {
    // Tall enough that the Inspector draws the field without scrolling.
    let size = egui::vec2(1920.0, 4000.0);
    edit_shader_in_the_inspector(Rig::with_size(
        tempfile::tempdir().unwrap(),
        size,
        |scene| {
            let mut camera = AddComponent::Camera.instance("look-camera".into());
            if let Component::Camera {
                post_processing, ..
            } = &mut camera.kind
            {
                *post_processing = CameraPostProcessing::Own(Default::default());
            }
            scene.objects[0].components.push(camera);
        },
    ));
}

#[test]
fn a_volumes_shader_is_one_undo_step_and_refused_with_its_place() {
    let size = egui::vec2(1920.0, 4000.0);
    edit_shader_in_the_inspector(Rig::with_size(
        tempfile::tempdir().unwrap(),
        size,
        |scene| {
            scene.objects[0]
                .components
                .push(AddComponent::PostProcessVolume.instance("look-volume".into()));
        },
    ));
}

#[test]
fn mcp_sets_a_cameras_and_a_volumes_shader_and_refuses_broken_wgsl_with_its_place() {
    let mut rig = Rig::new(|_| {});
    let before = rig.editor.session.scene().clone();
    let view = json!({"type":"transform_perspective","vertical_fov_degrees":60.0});
    let camera = |source: &str| {
        json!({"id":"side-camera","enabled":true,"type":"camera","view":view,
            "post_processing":{"own":{"screen_color":source}}})
    };
    let volume = |source: &str| {
        json!({"id":"side-volume","enabled":true,"type":"post_process_volume",
            "overrides":{"screen_color":source}})
    };
    for broken in [camera(BROKEN), volume(BROKEN)] {
        let refused = edit(&mut rig, "add", broken);
        assert_eq!(refused["ok"], false, "{refused}");
        let error = refused["error"].to_string();
        assert!(error.contains("invalid_shader"), "{error}");
        assert!(error.contains("wgsl:2:"), "the place is named: {error}");
    }
    let refused = edit(&mut rig, "add", camera(&"/".repeat(9000)));
    assert!(refused["error"].to_string().contains("8 KiB"), "{refused}");
    assert_eq!(
        rig.editor.session.scene(),
        &before,
        "refusals write nothing"
    );

    for (component, id) in [
        (camera(SHADER), "side-camera"),
        (volume(SHADER), "side-volume"),
    ] {
        let added = edit(&mut rig, "add", component.clone());
        assert_eq!(added["ok"], true, "{added}");
        let read = inspect(&mut rig, id);
        let source = read["post_processing"]["own"]["screen_color"]
            .as_str()
            .or(read["overrides"]["screen_color"].as_str());
        assert_eq!(source, Some(SHADER), "{read}");
    }
    assert!(rig.editor.save());
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    rig.editor.command(Action::Undo);
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

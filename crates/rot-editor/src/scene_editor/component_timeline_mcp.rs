//! Read an evaluated timeline shot using the same private preview as Game.
use super::decimal;
use crate::scene_editor::material_commands::exact_keys;
use rot_scene::{
    component_scene::{Component, ComponentScene},
    timeline::MAX_TIMELINE_DURATION,
    timeline_preview::TimelinePreview,
    timeline_sequence::{resolve_timeline, TimelineSequence},
};
use serde_json::{json, Value};

pub(super) fn inspect(
    scene: &ComponentScene,
    sequences: &std::collections::BTreeMap<String, TimelineSequence>,
    token: &str,
    revision: u64,
    args: &Value,
) -> Result<Value, (&'static str, String)> {
    let invalid = || {
        (
            "invalid_arguments",
            "Provide the current scene guards, the Timeline object and component IDs, and seconds in [0, 3600].".into(),
        )
    };
    let fields = args.as_object().ok_or_else(invalid)?;
    if !exact_keys(
        fields,
        &[
            "expected_session_token",
            "expected_revision",
            "object_id",
            "component_id",
            "seconds",
        ],
        &[],
    ) {
        return Err(invalid());
    }
    if args["expected_session_token"].as_str() != Some(token) {
        return Err(("stale_session", "Inspect the open scene again.".into()));
    }
    if decimal(&args["expected_revision"]).ok_or_else(invalid)? != revision {
        return Err(("stale_revision", "Inspect the current scene again.".into()));
    }
    let id = |field: &str| {
        args[field]
            .as_str()
            .filter(|id| rot_scene::validate_id(id).is_ok())
            .ok_or_else(invalid)
    };
    let (owner, component) = (id("object_id")?, id("component_id")?);
    let seconds = args["seconds"]
        .as_f64()
        .filter(|seconds| (0.0..=f64::from(MAX_TIMELINE_DURATION)).contains(seconds))
        .ok_or_else(invalid)?;
    let object = scene
        .objects
        .iter()
        .find(|object| object.id == owner)
        .ok_or_else(|| ("object_not_found", format!("Object {owner} was not found.")))?;
    let timeline = object
        .components
        .iter()
        .find_map(|part| match &part.kind {
            Component::Timeline(timeline) if part.id == component => Some(timeline),
            _ => None,
        })
        .ok_or_else(|| {
            (
                "component_not_found",
                format!("Timeline {component} was not found on {owner}."),
            )
        })?;
    // A Timeline file is inspected bound to this scene, as Play plays it.
    let timeline = resolve_timeline(timeline, sequences, &scene.objects, owner).timeline;
    let shot = TimelinePreview::new(
        scene,
        &timeline,
        rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
    )
    .and_then(|mut preview| preview.sample(seconds))
    .map_err(|error| ("shot_unavailable", error.to_string()))?
    .shot;
    Ok(json!({
        "object_id":owner,
        "component_id":component,
        "seconds":seconds,
        "evaluated_seconds":shot.seconds,
        "source_camera_id":shot.source_camera_id,
        "target_camera_id":shot.active_camera_id,
        "blend_weight":shot.blend_weight,
        "pose":shot.pose,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_editor::component_workspace::ComponentWorkspace;
    use crate::workspace::Action;
    use rot_scene::component_scene::ComponentSession;

    #[test]
    fn timeline_shot_inspection_follows_a_guarded_cut_edit_and_undo() {
        let source =
            include_bytes!("../../../../examples/content/signal-run/signal-run.scene.json");
        let scene = ComponentScene::read_json(source.as_slice()).unwrap();
        let mut editor = ComponentWorkspace::new(
            "target/tmp/signal-run.scene.json".into(),
            ComponentSession::new(scene.clone()).unwrap(),
        );
        let dirty = editor.session.is_dirty();
        let query = |editor: &mut ComponentWorkspace, revision: u64, seconds: f64| {
            editor.ai_command(
                "director-test",
                "scene_timeline_shot_inspect",
                &json!({
                    "expected_session_token":"director-test", "expected_revision":revision.to_string(),
                    "object_id":"director", "component_id":"arrival-timeline", "seconds":seconds,
                }),
            )
        };
        let tracking = query(&mut editor, 0, 2.0);
        assert_eq!(
            tracking["result"]["target_camera_id"], "tracking-camera",
            "{tracking}"
        );
        let midpoint = query(&mut editor, 0, 4.0);
        assert_eq!(
            midpoint["result"]["source_camera_id"], "tracking-camera",
            "{midpoint}"
        );
        assert_eq!(
            midpoint["result"]["target_camera_id"], "wide-camera",
            "{midpoint}"
        );
        let weight = midpoint["result"]["blend_weight"].as_f64().unwrap();
        assert!((weight - 0.5).abs() < 1e-6, "{midpoint}");
        assert!(midpoint["result"]["pose"]["eye"].is_array());
        assert_eq!(
            query(&mut editor, 0, 0.5)["result"]["source_camera_id"],
            Value::Null
        );
        assert_eq!(query(&mut editor, 0, 4.0), midpoint, "seek order");
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.session.is_dirty(), dirty);

        let reply = editor.ai_command(
            "director-test",
            "scene_components_inspect",
            &json!({"object_id":"director","component_id":"arrival-timeline"}),
        );
        let mut component = reply["result"]["component"].clone();
        component["camera_cuts"][2]["time"] = json!(3.0);
        let edited = editor.ai_command(
            "director-test",
            "scene_components_edit",
            &json!({
                "expected_session_token":"director-test", "expected_revision":"0",
                "edits":[{"operation":"replace", "object_id":"director", "component":component}],
            }),
        );
        assert_eq!(edited["ok"], true, "{edited}");
        assert_eq!(
            query(&mut editor, 0, 4.0)["error"]["code"],
            "stale_revision"
        );
        let early_cut = query(&mut editor, 1, 4.0);
        assert!(early_cut["result"]["blend_weight"].as_f64().unwrap() > 0.7);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        let restored = query(&mut editor, 2, 4.0);
        assert_eq!(restored["result"]["pose"], midpoint["result"]["pose"]);
    }

    /// The light's intensity in Play after `ticks` ticks of the edited scene.
    fn played_intensity(scene: &ComponentScene, ticks: usize) -> f32 {
        let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
        let mut runtime = engine.reset_component(scene, 0).unwrap();
        for _ in 0..ticks {
            engine.step(&mut runtime).unwrap();
        }
        let frame = runtime.draw_frame();
        let lighting = frame.hierarchy().unwrap().lighting();
        lighting.light("lamp-light").unwrap().intensity
    }

    #[test]
    fn mcp_alone_builds_changes_and_removes_a_dimming_light() {
        use rot_scene::{Scene, Session};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("scene.json");
        let scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("dimming")).unwrap()).unwrap();
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let call = |editor: &mut ComponentWorkspace, op: &str, mut args: Value| {
            args["expected_session_token"] = json!("session");
            args["expected_revision"] = json!(editor.session.revision().to_string());
            editor.ai_command("session", op, &args)
        };
        for (id, name) in [("lamp", "Lamp"), ("director", "Director")] {
            let created = call(
                &mut editor,
                "scene_create",
                json!({"object_id":id, "name":name}),
            );
            assert_eq!(created["ok"], true, "{created}");
        }
        let light = call(
            &mut editor,
            "scene_components_edit",
            json!({"edits":[{"operation":"add", "object_id":"lamp", "component":{
                "id":"lamp-light", "enabled":true, "type":"light", "color":[1, 0.8, 0.5],
                "intensity":3, "kind":{"type":"point", "range":8}}}]}),
        );
        assert_eq!(light["ok"], true, "{light}");
        let timeline = |tracks: Value| {
            json!({"edits":[{"operation":"add", "object_id":"director", "component":{
                "id":"director-timeline", "enabled":true, "type":"timeline", "duration":2,
                "play_on_start":true, "property_tracks":tracks}}]})
        };
        let dims = |field: &str, to: Value| {
            json!([{"target":"lamp", "component":"lamp-light", "field":field,
                "keys":[{"time":0, "value":3}, {"time":2, "value":to}]}])
        };
        // Refused: a field that is not a number, toggle or colour, a field
        // Play does not change, a missing component, a value of the wrong
        // kind. Nothing is written.
        let revision = editor.session.revision();
        for (tracks, says) in [
            (
                dims("kind", json!(0)),
                "only numbers, whole numbers, toggles and colours",
            ),
            (
                dims("brightness", json!(0)),
                "the component has no such field",
            ),
            (
                json!([{"target":"lamp", "component":"gone", "field":"intensity",
                    "keys":[{"time":0, "value":1}]}]),
                "its component is missing",
            ),
            (dims("color", json!(0)), "wrong kind"),
        ] {
            let refused = call(&mut editor, "scene_components_edit", timeline(tracks));
            assert_eq!(refused["ok"], false, "{refused}");
            let message = refused["error"]["message"].as_str().unwrap();
            assert!(message.contains(says), "{message}");
        }
        assert_eq!(editor.session.revision(), revision);
        // Accepted: the light dims from 3 to 0 over two seconds.
        let added = call(
            &mut editor,
            "scene_components_edit",
            timeline(dims("intensity", json!(0))),
        );
        assert_eq!(added["ok"], true, "{added}");
        assert_eq!(played_intensity(editor.session.scene(), 121), 0.0);
        assert!((played_intensity(editor.session.scene(), 61) - 1.5).abs() < 1e-4);
        // The value read back through inspect is the one sent.
        let read = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({"object_id":"director", "component_id":"director-timeline"}),
        );
        let mut component = read["result"]["component"].clone();
        assert_eq!(
            component["property_tracks"][0]["keys"][1]["value"], 0.0,
            "{read}"
        );
        // Change a key: dim only to 1.
        component["property_tracks"][0]["keys"][1]["value"] = json!(1);
        let replace = |component: &Value| json!({"edits":[{"operation":"replace", "object_id":"director", "component":component}]});
        let changed = call(&mut editor, "scene_components_edit", replace(&component));
        assert_eq!(changed["ok"], true, "{changed}");
        assert_eq!(played_intensity(editor.session.scene(), 121), 1.0);
        // Remove the track: the light keeps its saved intensity.
        component["property_tracks"] = json!([]);
        let removed = call(&mut editor, "scene_components_edit", replace(&component));
        assert_eq!(removed["ok"], true, "{removed}");
        assert_eq!(played_intensity(editor.session.scene(), 121), 3.0);
        editor.command(Action::Undo);
        assert_eq!(
            played_intensity(editor.session.scene(), 121),
            1.0,
            "Undo restores it"
        );
    }
}

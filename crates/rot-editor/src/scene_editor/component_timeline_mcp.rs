//! Read an evaluated timeline shot using the same private preview as Game.
use super::decimal;
use crate::scene_editor::material_commands::exact_keys;
use rot_scene::{
    component_scene::{Component, ComponentScene},
    timeline::MAX_TIMELINE_DURATION,
    timeline_preview::TimelinePreview,
};
use serde_json::{json, Value};

pub(super) fn inspect(
    scene: &ComponentScene,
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
    let shot = TimelinePreview::new(
        scene,
        timeline,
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
}

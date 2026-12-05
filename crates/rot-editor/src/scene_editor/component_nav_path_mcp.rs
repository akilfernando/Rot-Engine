//! Ask for a path through the scene as authored, as `host.nav.path` finds
//! it on the first tick of Play: the same ground, areas, links and search.
use super::decimal;
use crate::scene_editor::material_commands::exact_keys;
use rot_behavior::nav_preview::{authored_path, PathAgent};
use rot_behavior::CollisionMeshes;
use rot_scene::component_scene::ComponentScene;
use serde_json::{json, Value};

pub(super) const NAME: &str = "scene_nav_path";

/// Points within this many units of 0, as `host.nav` takes them.
const MAX_COORDINATE: f64 = 1.0e6;

pub(super) fn path(
    scene: &ComponentScene,
    meshes: &CollisionMeshes,
    token: &str,
    revision: u64,
    args: &Value,
) -> Result<Value, (&'static str, String)> {
    let invalid = || {
        (
            "invalid_arguments",
            "Provide the current scene guards, from and to as [x, y, z], and at most one of radius (0.05 to 100) or agent_component_id.".into(),
        )
    };
    let fields = args.as_object().ok_or_else(invalid)?;
    if !exact_keys(
        fields,
        &["expected_session_token", "expected_revision", "from", "to"],
        &["radius", "agent_component_id"],
    ) || (fields.contains_key("radius") && fields.contains_key("agent_component_id"))
    {
        return Err(invalid());
    }
    if args["expected_session_token"].as_str() != Some(token) {
        return Err(("stale_session", "Inspect the open scene again.".into()));
    }
    if decimal(&args["expected_revision"]).ok_or_else(invalid)? != revision {
        return Err(("stale_revision", "Inspect the current scene again.".into()));
    }
    let point = |field: &str| -> Option<[f64; 3]> {
        let values = args[field].as_array().filter(|values| values.len() == 3)?;
        let mut point = [0.0; 3];
        for (slot, value) in point.iter_mut().zip(values) {
            *slot = value
                .as_f64()
                .filter(|value| value.is_finite() && value.abs() <= MAX_COORDINATE)?;
        }
        Some(point)
    };
    let (from, to) = (
        point("from").ok_or_else(invalid)?,
        point("to").ok_or_else(invalid)?,
    );
    let agent = if let Some(radius) = fields.get("radius") {
        let radius = radius
            .as_f64()
            .filter(|radius| (0.05..=100.0).contains(radius))
            .ok_or_else(invalid)?;
        PathAgent::Radius(radius as f32)
    } else if let Some(id) = fields.get("agent_component_id") {
        PathAgent::Component(
            id.as_str()
                .filter(|id| rot_scene::validate_id(id).is_ok())
                .ok_or_else(invalid)?,
        )
    } else {
        PathAgent::Default
    };
    let found = authored_path(scene, meshes, from, to, agent)
        .map_err(|message| ("path_unavailable", message))?;
    Ok(json!({
        "status": found.status,
        "points": found.points,
        "length": found.length,
    }))
}

#[cfg(test)]
mod tests {
    use crate::scene_editor::component_workspace::ComponentWorkspace;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use serde_json::{json, Value};

    fn call(editor: &mut ComponentWorkspace, op: &str, mut args: Value) -> Value {
        args["expected_session_token"] = json!("session");
        args["expected_revision"] = json!(editor.session.revision().to_string());
        editor.ai_command("session", op, &args)
    }

    /// MCP alone builds a floor, asks for a straight path, adds a slow
    /// patch, and asks again: the path now goes round it. Undo restores
    /// the straight path.
    #[test]
    fn mcp_alone_adds_an_area_and_asks_for_a_path_round_it() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("scene.json");
        let scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::empty("route")).unwrap(),
        )
        .unwrap();
        scene.save_new(&file).unwrap();
        let mut editor =
            ComponentWorkspace::new(file.clone(), ComponentSession::open(&file).unwrap());
        for (id, name) in [("floor", "Floor"), ("mud", "Mud")] {
            let created = call(
                &mut editor,
                "scene_create",
                json!({"object_id":id, "name":name}),
            );
            assert_eq!(created["ok"], true, "{created}");
        }
        let collider = call(
            &mut editor,
            "scene_components_edit",
            json!({"edits":[{"operation":"add", "object_id":"floor", "component":{
                "id":"floor-collider", "enabled":true, "type":"collider",
                "role":"blocker", "offset":[0, -0.5, 0],
                "shape":{"type":"box", "half_extents":[10, 0.5, 10]}}}]}),
        );
        assert_eq!(collider["ok"], true, "{collider}");
        let ask = |editor: &mut ComponentWorkspace| {
            let asked = call(
                editor,
                super::NAME,
                json!({"from":[-6, 0, 0], "to":[6, 0, 0]}),
            );
            assert_eq!(asked["ok"], true, "{asked}");
            asked["result"].clone()
        };
        let widest = |path: &Value| {
            path["points"]
                .as_array()
                .unwrap()
                .iter()
                .map(|point| point[2].as_f64().unwrap().abs())
                .fold(0.0, f64::max)
        };
        let straight = ask(&mut editor);
        assert_eq!(straight["status"], "complete", "{straight}");
        assert!(widest(&straight) < 0.01, "{straight}");
        assert!((straight["length"].as_f64().unwrap() - 12.0).abs() < 1e-6);

        let area = call(
            &mut editor,
            "scene_components_edit",
            json!({"edits":[{"operation":"add", "object_id":"mud", "component":{
                "id":"mud-area", "enabled":true, "type":"nav_area",
                "size":[4, 1, 6], "cost":4}}]}),
        );
        assert_eq!(area["ok"], true, "{area}");
        let around = ask(&mut editor);
        assert_eq!(around["status"], "complete");
        assert!(widest(&around) > 2.9, "{around}");
        assert!(around["length"].as_f64().unwrap() > 13.0);

        // A wide agent, and one that does not exist.
        let wide = call(
            &mut editor,
            super::NAME,
            json!({"from":[-6, 0, 0], "to":[6, 0, 0], "radius":9.9}),
        );
        assert_eq!(wide["result"]["status"], "unreachable", "{wide}");
        let missing = call(
            &mut editor,
            super::NAME,
            json!({"from":[-6, 0, 0], "to":[6, 0, 0], "agent_component_id":"gone"}),
        );
        assert_eq!(missing["error"]["code"], "path_unavailable", "{missing}");

        // Bad arguments and a stale revision are refused.
        for bad in [
            json!({"from":[-6, 0], "to":[6, 0, 0]}),
            json!({"from":[-6, 0, 0], "to":[6, 0, "0"]}),
            json!({"from":[-6, 0, 0], "to":[6, 0, 0], "radius":0}),
            json!({"from":[-6, 0, 0], "to":[6, 0, 0], "radius":1, "agent_component_id":"a"}),
            json!({"from":[-6, 0, 0], "to":[6, 0, 0], "speed":1}),
        ] {
            let refused = call(&mut editor, super::NAME, bad.clone());
            assert_eq!(refused["error"]["code"], "invalid_arguments", "{bad}");
        }
        let stale = editor.ai_command(
            "session",
            super::NAME,
            &json!({"expected_session_token":"session", "expected_revision":"0",
                "from":[-6, 0, 0], "to":[6, 0, 0]}),
        );
        assert_eq!(stale["error"]["code"], "stale_revision");

        // The query changes nothing; Undo takes the area away again.
        let revision = editor.session.revision();
        ask(&mut editor);
        assert_eq!(editor.session.revision(), revision);
        assert!(editor.history_step(revision, true).is_ok());
        let restored = ask(&mut editor);
        for field in ["status", "points", "length"] {
            assert_eq!(restored[field], straight[field], "{field}");
        }
    }
}

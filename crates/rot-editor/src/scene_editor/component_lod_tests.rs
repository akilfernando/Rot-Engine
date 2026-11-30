use super::*;
use rot_scene::component_scene::{Component, ComponentScene};
use serde_json::{json, Value};

#[test]
fn mesh_lod_mcp_checks_new_asset_guards_and_shares_component_history() {
    let project = tempfile::tempdir().unwrap();
    let path = project.path().join("scene.json");
    let mut legacy = rot_scene::Scene::empty("lod-edit");
    legacy.objects.push(rot_scene::Object::cube("prop", None));
    let scene = ComponentScene::from_legacy(&rot_scene::Session::new(legacy).unwrap()).unwrap();
    scene.save_new(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    let mut store = rot_assets::AssetStore::open(project.path()).unwrap();
    std::fs::write(
        project.path().join("low.obj"),
        "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
    )
    .unwrap();
    store.import("low", "low.obj").unwrap();
    let asset_revision = store.revision().to_string();
    editor.meshes = store.mesh_snapshots();
    editor.assets = Some(store);

    let base = serde_json::to_value(&scene.objects[0].components[0]).unwrap();
    let component = |levels: Value| {
        let mut component = base.clone();
        component["lod_levels"] = levels;
        component
    };
    let levels = |height: f32| json!([{"screen_height":height,"geometry":{"type":"imported","asset":"low"}}]);
    let edit = |revision, component| {
        json!({
            "expected_session_token":"session","expected_revision":revision,
            "edits":[{"operation":"replace","object_id":"prop","component":component}]
        })
    };
    let mut request = edit("0", component(levels(0.5)));
    assert_eq!(
        editor.ai_command("session", "scene_components_edit", &request)["error"]["code"],
        "asset_revision_required",
    );
    request["expected_asset_revision"] = json!(asset_revision);
    assert_eq!(
        editor.ai_command("session", "scene_components_edit", &request)["ok"],
        true
    );
    assert_eq!(
        editor.ai_command(
            "session",
            "scene_components_edit",
            &edit("1", component(levels(0.4)))
        )["ok"],
        true,
        "a threshold edit retains the prior asset binding",
    );
    let equal = json!([
        {"screen_height":0.5,"geometry":{"type":"cube"}},
        {"screen_height":0.5,"geometry":{"type":"cube"}},
    ]);
    assert_eq!(
        editor.ai_command(
            "session",
            "scene_components_edit",
            &edit("2", component(equal))
        )["ok"],
        false,
    );
    assert_eq!(editor.session.revision(), 2);
    assert!(editor.history_step(2, true).is_ok());
    assert!(editor.history_step(3, false).is_ok());

    let mut legacy_replace = base.clone();
    legacy_replace["tint"] = json!([0.5, 1.0, 1.0, 1.0]);
    assert!(legacy_replace.get("lod_levels").is_none());
    let current_renderer = |editor: &ComponentWorkspace| {
        serde_json::to_value(&editor.session.scene().objects[0].components[0]).unwrap()
    };
    let original_levels = current_renderer(&editor)["lod_levels"].clone();
    assert_eq!(
        editor.ai_command(
            "session",
            "scene_components_edit",
            &edit("4", legacy_replace.clone())
        )["ok"],
        true,
    );
    assert_eq!(current_renderer(&editor)["tint"], legacy_replace["tint"]);
    assert_eq!(current_renderer(&editor)["lod_levels"], original_levels);
    legacy_replace["lod_levels"] = json!([]);
    assert_eq!(
        editor.ai_command(
            "session",
            "scene_components_edit",
            &edit("5", legacy_replace)
        )["ok"],
        true,
    );
    assert!(current_renderer(&editor).get("lod_levels").is_none());
    assert!(editor.history_step(6, true).is_ok());
    assert_eq!(current_renderer(&editor)["lod_levels"], original_levels);
    assert!(editor.save());
    let reopened = ComponentSession::open(&path).unwrap();
    let Component::MeshRenderer { lod_levels, .. } =
        &reopened.scene().objects[0].components[0].kind
    else {
        panic!("expected Mesh Renderer");
    };
    assert_eq!(lod_levels.len(), 1);
    assert_eq!(lod_levels[0].screen_height, 0.4_f32);
    assert_eq!(
        lod_levels[0].geometry,
        Geometry::Imported {
            asset: "low".into()
        }
    );
}

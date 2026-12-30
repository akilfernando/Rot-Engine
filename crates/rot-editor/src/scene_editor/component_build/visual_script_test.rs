use super::tests::{built_scene, executable_fixture};
use super::*;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use serde_json::json;
use std::sync::atomic::AtomicBool;

const SPINNER: &str = r#"{
    "variables": [{ "name": "speed", "value": 90 }],
    "events": [{ "on": "update", "actions": [{ "do": "rotate", "by": [0, { "var": "speed" }, 0] }] }]
}"#;

#[test]
fn visual_script_imports_attaches_through_mcp_builds_and_follows_edits() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    let source = root.join("Assets/Spinner.vscript");
    fs::create_dir(source.parent().unwrap()).unwrap();
    fs::write(&source, SPINNER).unwrap();
    let (assets, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let info = assets.infos().next().unwrap().clone();
    assert_eq!(info.source, "Assets/Spinner.vscript");
    assert_eq!(info.kind, rot_assets::AssetKind::Script);
    assert_eq!(info.status, rot_assets::AssetStatus::Ready);
    let compiled = rot_assets::visual_script::compile(SPINNER).unwrap();
    assert_eq!(assets.script(&info.id), Some(compiled.as_str()));

    let path = root.join("scene.json");
    let mut legacy = Scene::empty("spin");
    legacy.objects.push(rot_scene::Object::cube("cube", None));
    ComponentScene::from_legacy(&Session::new(legacy).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let mut editor = super::super::component_workspace::ComponentWorkspace::new(
        path.clone(),
        ComponentSession::open(&path).unwrap(),
    );
    let asset_revision = assets.revision().to_string();
    *editor.test_parts().1 = Some(assets);
    let added = editor.ai_command(
        "session",
        "scene_components_edit",
        &json!({
            "expected_session_token":"session", "expected_revision":"0",
            "expected_asset_revision":asset_revision,
            "edits":[{"operation":"add", "object_id":"cube", "component":{
                "id":"spin", "enabled":true, "type":"script", "source_kind":"asset",
                "binding":{"object_id":"cube", "source_id":info.id, "enabled":true,
                    "properties":{"speed":{"type":"number","value":180}}}
            }}]
        }),
    );
    assert_eq!(added["ok"], true, "{added}");
    let (session, assets) = editor.test_parts();
    session.save(&path).unwrap();
    let mut assets = assets.take().unwrap();

    let player = root.join(PLAYER);
    fs::write(&player, b"dummy player").unwrap();
    executable_fixture(&player, 0o755);
    let session = ComponentSession::open(&path).unwrap();
    let destination = root.join("built");
    BuildRequest::capture(&session, Some(&assets))
        .unwrap()
        .publish(&destination, &player, &AtomicBool::new(false))
        .unwrap();
    let baked = built_scene(&destination);
    let file = baked.script_files.values().next().unwrap();
    assert_eq!(
        (file.path.as_str(), file.text.as_str()),
        ("Assets/Spinner.vscript", compiled.as_str())
    );
    // A Visual Script is not a `require` module.
    assert!(baked.script_modules.is_empty());
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
        fixed_dt: 0.1,
        ..Default::default()
    })
    .unwrap();
    let mut runtime = engine.reset_component(&baked, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let turned = runtime.component_transforms().unwrap()[0].rotation[1];
    assert!(
        (turned - 180f32.to_radians() * 0.1).abs() < 1e-4,
        "{turned}"
    );

    // Editing the file changes the catalog text once the watcher reports it.
    let edited = SPINNER.replace("90", "45");
    fs::write(&source, &edited).unwrap();
    assert!(assets.verify_script(&info.id).is_err());
    assert!(assets
        .update_project_files(&["Assets/Spinner.vscript".into()].into(), || true)
        .is_empty());
    assert_eq!(
        assets.script(&info.id),
        Some(
            rot_assets::visual_script::compile(&edited)
                .unwrap()
                .as_str()
        )
    );
}

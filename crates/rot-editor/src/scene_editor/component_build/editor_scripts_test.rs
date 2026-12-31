use super::tests::{built_scene, executable_fixture};
use super::*;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use rot_scene::{Scene, Session};
use serde_json::json;
use std::sync::atomic::AtomicBool;

const GAME_MARKER: &str = "game_script_marker_6d1f";
const EDITOR_MARKER: &str = "editor_script_marker_93ab";
const TEST_MARKER: &str = "play_test_marker_27c4";

fn files(root: &Path, found: &mut Vec<(PathBuf, Vec<u8>)>) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, found);
        } else {
            found.push((path.clone(), fs::read(&path).unwrap()));
        }
    }
}

fn contains(bytes: &[u8], marker: &str) -> bool {
    bytes
        .windows(marker.len())
        .any(|window| window == marker.as_bytes())
}

/// Editor scripts and play tests are project tools. A build packages the
/// game's Lua from `Assets/` and nothing from `Editor/` or `Tests/`.
#[test]
fn a_build_leaves_out_the_projects_editor_scripts_and_play_tests() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::create_dir(root.join("Assets")).unwrap();
    fs::write(
        root.join("Assets/Mover.lua"),
        format!("-- {GAME_MARKER}\nreturn {{ on_update = function() end }}\n"),
    )
    .unwrap();
    fs::create_dir(root.join("Editor")).unwrap();
    fs::write(
        root.join("Editor/scatter_copies.lua"),
        format!("-- {EDITOR_MARKER}\nreturn {{ name = \"Scatter\", run = function() end }}\n"),
    )
    .unwrap();
    fs::create_dir(root.join("Tests")).unwrap();
    fs::write(
        root.join("Tests/crossing.lua"),
        format!("-- {TEST_MARKER}\nreturn {{ scene = \"scene.json\", tests = {{}} }}\n"),
    )
    .unwrap();
    let (assets, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let info = assets.infos().next().unwrap().clone();
    assert_eq!(info.source, "Assets/Mover.lua");
    assert_eq!(assets.infos().count(), 1, "Editor/ is not an asset folder");

    let path = root.join("scene.json");
    let mut legacy = Scene::empty("tools");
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
                "id":"mover", "enabled":true, "type":"script", "source_kind":"asset",
                "binding":{"object_id":"cube", "source_id":info.id, "enabled":true, "properties":{}}
            }}]
        }),
    );
    assert_eq!(added["ok"], true, "{added}");
    let (session, assets) = editor.test_parts();
    session.save(&path).unwrap();
    let assets = assets.take().unwrap();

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
    let paths: Vec<_> = baked
        .script_files
        .values()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(paths, ["Assets/Mover.lua"]);
    let mut found = Vec::new();
    files(&destination, &mut found);
    assert!(
        found.iter().any(|(_, bytes)| contains(bytes, GAME_MARKER)),
        "the game script must be in the build for this check to mean anything"
    );
    for (path, bytes) in &found {
        assert!(
            !contains(bytes, EDITOR_MARKER),
            "{} holds an editor script",
            path.display()
        );
        assert!(
            !contains(bytes, TEST_MARKER),
            "{} holds a play test",
            path.display()
        );
        let name = path.to_string_lossy();
        assert!(
            !name.contains("scatter_copies") && !name.contains("crossing"),
            "{name}"
        );
    }
}

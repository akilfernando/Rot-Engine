//! A build of Belt Crossing, whose belts place a Material Function file,
//! draws the same WGSL the editor compiles.
use super::tests::{built_scene, executable_fixture};
use super::*;
use rot_scene::component_scene::ComponentSession;
use rot_scene::MaterialNodeKind;
use std::sync::atomic::AtomicBool;

#[test]
fn belt_crossing_builds_with_its_shared_function_and_keeps_the_belt_wgsl() {
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/belt-crossing");
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::create_dir(root.join("Assets")).unwrap();
    for file in [
        "loading-bay.scene.json",
        ".rot-project.json",
        "Assets/Arrow.png",
        "Assets/Arrow.png.rotmeta",
        "Assets/courier.lua",
        "Assets/courier.lua.rotmeta",
        "Assets/Belt Scroll.matfn.json",
        "Assets/Belt Scroll.matfn.json.rotmeta",
    ] {
        fs::copy(sample.join(file), root.join(file)).unwrap();
    }
    let (store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let session = ComponentSession::open(root.join("loading-bay.scene.json")).unwrap();
    let player = root.join("player");
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let built = root.join("Belt Build");
    BuildRequest::capture(&session, Some(&store))
        .unwrap()
        .publish_output(
            &built,
            &player,
            &AtomicBool::new(false),
            OutputFormat::Folder,
            |_| {},
        )
        .unwrap();
    let scene = built_scene(&built);
    for id in ["belt-east", "belt-west"] {
        let built = &scene.materials[id];
        let edited = &session.scene().materials[id];
        assert!(built.surface_shader.is_some(), "{id} draws its graph");
        assert_eq!(built.surface_shader, edited.surface_shader, "{id}");
        let graph = built.material_graph.as_ref().unwrap().authored();
        assert!(
            graph.nodes.iter().any(|node| matches!(
                node.kind,
                MaterialNodeKind::Function { ref function, .. }
                    if function == "matfn-belt-crossing-belt-scroll"
            )),
            "{id} keeps its Function node"
        );
    }
}

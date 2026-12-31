//! The largest terrain goes through a build whole: the built game carries the
//! mesh the editor shows, and a ball comes to rest on it.
use super::tests::{built_scene, executable_fixture};
use super::*;
use rot_assets::{Terrain, MAX_TERRAIN_SAMPLES};
use rot_scene::component_scene::ComponentSession;
use std::sync::atomic::AtomicBool;

#[test]
fn a_513_terrain_builds_and_loads() {
    assert_eq!(MAX_TERRAIN_SAMPLES, 513);
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::create_dir(root.join("Assets")).unwrap();
    // A slope toward +X with a flat shelf in the last quarter.
    let mut terrain = Terrain::flat([512.0; 2], 60.0, 513, 513).unwrap();
    for (index, height) in terrain.heights.iter_mut().enumerate() {
        *height = (index % 513).min(384) as u16 * 100;
    }
    terrain.weights = Some(vec![[60, 0, 9]; 513 * 513]);
    fs::write(
        root.join("Assets/Valley.terrain"),
        terrain.to_bytes().unwrap(),
    )
    .unwrap();
    let (store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let meshes = store.mesh_snapshots();
    let (asset, shown) = meshes.first_key_value().expect("the terrain imports");
    assert_eq!(**shown, terrain.to_mesh().unwrap());
    let scene = serde_json::json!({
        "format": "rot-scene", "format_version": 23,
        "scene": {
            "id": "valley", "materials": {},
            "display": {"type": "surface_hdr", "exposure_stops": 0.0},
            "objects": [
                {"id": "ground", "name": "Ground", "enabled": true, "parent": null,
                 "transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
                 "components": [
                    {"id": "ground-mesh", "enabled": true, "type": "mesh_renderer",
                     "geometry": {"type": "imported", "asset": asset}, "tint": [1, 1, 1, 1]},
                    {"id": "ground-collider", "enabled": true, "type": "collider",
                     "role": "blocker", "offset": [0, 0, 0], "shape": {"type": "mesh"}}]},
                {"id": "ball", "name": "Ball", "enabled": true, "parent": null,
                 "transform": {"translation": [200, 37, 200], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
                 "components": [
                    {"id": "ball-collider", "enabled": true, "type": "collider",
                     "role": "blocker", "offset": [0, 0, 0],
                     "shape": {"type": "box", "half_extents": [0.5, 0.5, 0.5]}},
                    {"id": "ball-body", "enabled": true, "type": "rigid_body",
                     "body_type": "dynamic"}]}
            ]
        }
    });
    let path = root.join("valley.scene.json");
    fs::write(&path, scene.to_string()).unwrap();
    let session = ComponentSession::open(path).unwrap();
    let player = root.join("player");
    fs::write(&player, b"test player").unwrap();
    executable_fixture(&player, 0o755);
    let built = root.join("Valley Build");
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

    let resources = rot_app::ResourceRoot::new(&built).unwrap();
    let manifest = CreationManifest::load(&resources).unwrap();
    let packed = manifest.load_meshes(&resources).unwrap();
    assert!(packed[asset] == *shown, "the mesh the editor shows");
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    engine.set_collision_meshes(std::sync::Arc::new(packed));
    let mut runtime = engine.reset_component(&built_scene(&built), 0).unwrap();
    (0..240).for_each(|_| engine.step(&mut runtime).unwrap());
    let rests = runtime.object_translation("ball").unwrap()[1];
    let ground = terrain.height_at(456, 456);
    assert!((rests - ground - 0.5).abs() < 0.05, "{rests} on {ground}");
}

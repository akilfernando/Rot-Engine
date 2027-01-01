//! The largest terrain goes through a build whole: the built game carries the
//! mesh the editor shows, and a ball comes to rest on it.
use super::tests::{built_scene, executable_fixture};
use super::*;
use rot_assets::{Terrain, MAX_TERRAIN_SAMPLES};
use rot_scene::component_scene::ComponentSession;
use std::sync::atomic::AtomicBool;

/// A model with the layout of a terrain of 3 by 3 samples. The alpha of its
/// colors is 0 at every other vertex.
fn grid_model() -> Vec<u8> {
    let mesh = Terrain::flat([2.0; 2], 1.0, 3, 3)
        .unwrap()
        .to_mesh()
        .unwrap();
    let mut bin = Vec::new();
    for vertex in &mesh.vertices {
        bin.extend(vertex.position.iter().flat_map(|one| one.to_le_bytes()));
    }
    for vertex in &mesh.vertices {
        bin.extend(vertex.normal.iter().flat_map(|one| one.to_le_bytes()));
    }
    for index in 0..9 {
        bin.extend([255, 0, 0, if index % 2 == 0 { 255 } else { 0 }]);
    }
    bin.extend(mesh.indices.iter().flat_map(|one| one.to_le_bytes()));
    let [low, high] = [0, 8].map(|index| mesh.vertices[index].position);
    let mut doc = serde_json::json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Panel", "mesh": 0}],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1, "COLOR_0": 2}, "indices": 3}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteLength": 108},
            {"buffer": 0, "byteOffset": 108, "byteLength": 108},
            {"buffer": 0, "byteOffset": 216, "byteLength": 36},
            {"buffer": 0, "byteOffset": 252, "byteLength": 96}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "type": "VEC3", "count": 9,
             "min": low, "max": high},
            {"bufferView": 1, "componentType": 5126, "type": "VEC3", "count": 9},
            {"bufferView": 2, "componentType": 5121, "type": "VEC4", "count": 9,
             "normalized": true},
            {"bufferView": 3, "componentType": 5125, "type": "SCALAR", "count": 24}]
    })
    .to_string()
    .into_bytes();
    doc.resize(doc.len().next_multiple_of(4), b' ');
    let mut glb = b"glTF".to_vec();
    for one in [2, 28 + doc.len() + bin.len(), doc.len()] {
        glb.extend((one as u32).to_le_bytes());
    }
    glb.extend(b"JSON");
    glb.extend(doc);
    glb.extend((bin.len() as u32).to_le_bytes());
    glb.extend(b"BIN\0");
    glb.extend(bin);
    glb
}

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
    fs::write(root.join("Assets/Panel.glb"), grid_model()).unwrap();
    let (store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let meshes = store.mesh_snapshots();
    let of = |terrain: bool| {
        let mut found = meshes.iter().filter(|one| one.1.terrain == terrain);
        let one = found.next().expect("it imports");
        assert!(found.next().is_none());
        one
    };
    let (asset, shown) = of(true);
    assert_eq!(**shown, terrain.to_mesh().unwrap());
    // A model laid out as a terrain is none.
    let (panel, panel_shown) = of(false);
    assert!(rot_scene::height_grid(panel_shown).is_some());
    assert_eq!(panel_shown.colors.as_ref().unwrap()[1][3], 0);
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
                {"id": "panel", "name": "Panel", "enabled": true, "parent": null,
                 "transform": {"translation": [0, 90, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
                 "components": [
                    {"id": "panel-mesh", "enabled": true, "type": "mesh_renderer",
                     "geometry": {"type": "imported", "asset": panel}, "tint": [1, 1, 1, 1]}]},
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
    assert!(packed[asset].terrain && !packed[panel].terrain);
    assert!(packed[panel] == *panel_shown, "the model as it came");
    let mut engine = rot_behavior::Engine::new(rot_behavior::Limits::default()).unwrap();
    engine.set_collision_meshes(std::sync::Arc::new(packed));
    let mut runtime = engine.reset_component(&built_scene(&built), 0).unwrap();
    (0..240).for_each(|_| engine.step(&mut runtime).unwrap());
    let rests = runtime.object_translation("ball").unwrap()[1];
    let ground = terrain.height_at(456, 456);
    assert!((rests - ground - 0.5).abs() < 0.05, "{rests} on {ground}");
}

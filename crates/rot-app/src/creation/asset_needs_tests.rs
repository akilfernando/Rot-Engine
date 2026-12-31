//! What a build packs and what a game keeps in memory are the same files.
use super::DrawDependencies;
use rot_scene::asset_needs::files_of_scene;
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use std::path::{Path, PathBuf};

fn scenes_in(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            scenes_in(&path, found);
        } else if path.to_string_lossy().ends_with(".scene.json") {
            found.push(path);
        }
    }
}

fn assert_agree(scene: &ComponentScene, of: &str) {
    let drawn = DrawDependencies::from_components(scene).unwrap();
    let files = files_of_scene(scene);
    let meshes = drawn.meshes.union(&drawn.lod_meshes);
    assert!(meshes.eq(&files.meshes), "the meshes of {of}");
    assert!(
        drawn.texture_roles.keys().eq(&files.textures),
        "the textures of {of}"
    );
}

#[test]
fn the_files_of_an_object_are_those_a_build_packs() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut paths = Vec::new();
    scenes_in(&examples, &mut paths);
    let mut seen = 0;
    for path in &paths {
        // One of an older kind is not read this way.
        let Ok(session) = ComponentSession::open(path) else {
            continue;
        };
        assert_agree(session.scene(), &path.display().to_string());
        seen += 1;
    }
    assert!(seen > 20, "{seen} of {}", paths.len());

    // One of each component that names a picture.
    let mut all = ComponentSession::open(&paths[0]).unwrap().scene().clone();
    all.objects.truncate(1);
    all.objects[0].parent = None;
    all.objects[0].components = [
        serde_json::json!({"type": "decal", "texture": "a", "normal_texture": "b"}),
        serde_json::json!({"type": "tilemap", "texture": "c"}),
        serde_json::json!({"type": "sprite_renderer", "texture": "d", "rig": "e"}),
        serde_json::json!({"type": "particle_system", "texture": "f"}),
        serde_json::json!({"type": "ui_image", "texture": "g"}),
        serde_json::json!({"type": "reflection_probe", "panorama": "h"}),
        serde_json::json!({"type": "lens_flare", "elements": [{"texture": "i"}]}),
        serde_json::json!({"type": "line_renderer", "texture": "j"}),
        serde_json::json!({"type": "trail_renderer", "texture": "k"}),
    ]
    .into_iter()
    .enumerate()
    .map(|(at, mut component)| {
        component["id"] = format!("part-{at}").into();
        component["enabled"] = true.into();
        serde_json::from_value(component).unwrap()
    })
    .collect();
    assert_agree(&all, "every component");
    assert_eq!(files_of_scene(&all).ids().count(), 11);
}

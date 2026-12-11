//! The `content/modular-kit` render sample: many different meshes that share
//! one material, all marked Static. Read at run time.
use super::*;
use crate::build_draw_groups;

#[test]
fn modular_kit_sample_draws_one_group_per_mesh_and_every_piece_is_static() {
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/modular-kit");
    let scene = ComponentScene::read_json(&std::fs::read(root.join("kit.scene.json")).unwrap()[..])
        .unwrap();
    let mut meshes = BTreeMap::new();
    for entry in std::fs::read_dir(root.join("Assets/Kit")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "obj") {
            // `Wall Door.obj` is registered as `kit-wall-door`.
            let stem = path.file_stem().unwrap().to_str().unwrap();
            let id = format!("kit-{}", stem.to_lowercase().replace(' ', "-"));
            let sidecar = std::fs::read_to_string(path.with_extension("obj.rotmeta")).unwrap();
            assert!(sidecar.contains(&format!("\"id\": \"{id}\"")), "{sidecar}");
            let mesh = rot_assets::parse_obj(&std::fs::read(&path).unwrap()).unwrap();
            meshes.insert(id, Arc::new(mesh));
        }
    }
    assert_eq!(meshes.len(), 16, "a dozen or more different meshes");

    let renderers: Vec<_> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter_map(|component| match &component.kind {
            Component::MeshRenderer {
                geometry: Geometry::Imported { asset },
                material,
                is_static,
                ..
            } => Some((asset, material, *is_static)),
            _ => None,
        })
        .collect();
    assert_eq!(renderers.len(), 432);
    assert!(renderers.iter().all(|(asset, material, is_static)| meshes
        .contains_key(asset.as_str())
        && material.as_deref() == Some("kit")
        && *is_static));

    let preview = project(&scene).unwrap();
    let draw = preview.draw_scene();
    let view_projection = Mat4::orthographic_rh(-60., 60., -60., 60., 0.5, 400.)
        * Mat4::look_at_rh(Vec3::new(0., 200., 0.), Vec3::ZERO, Vec3::NEG_Z);
    let draws = build_draw_groups::<false>(
        &draw,
        draw.scene,
        &meshes,
        &BTreeMap::new(),
        &[],
        false,
        view_projection,
        [0., 200., 0., 0.],
        true,
    );
    assert_eq!(
        draws.groups.len(),
        16,
        "instancing gives one group per mesh"
    );
    assert_eq!(
        draws
            .groups
            .iter()
            .map(|group| group.visible_range.len())
            .sum::<usize>(),
        432
    );
}

//! Render As Mesh in files, validation, prefabs and asset walks.
use super::*;
use crate::component_edit::CarriedAssets;
use crate::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, Geometry, ObjectNode,
    PrefabSource,
};
use crate::{OpaqueMaterial, Primitive, Scene, Session, Transform};
use serde_json::json;

fn read(wire: serde_json::Value) -> ParticleSystem {
    serde_json::from_value(wire).unwrap()
}

fn rocks() -> ParticleMesh {
    ParticleMesh {
        geometry: Geometry::Imported {
            asset: "rock".into(),
        },
        material: Some("stone".into()),
        ..Default::default()
    }
}

fn quarry() -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("quarry")).unwrap()).unwrap();
    scene
        .materials
        .insert("stone".into(), OpaqueMaterial::default());
    scene.objects = vec![ObjectNode {
        id: "blast".into(),
        name: "Blast".into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components: vec![ComponentInstance {
            id: "blast-system".into(),
            enabled: true,
            kind: Component::ParticleSystem(ParticleSystem {
                mesh: Some(rocks()),
                ..Default::default()
            }),
        }],
    }];
    scene
}

fn mesh_of(scene: &ComponentScene, object: &str) -> ParticleMesh {
    let object = scene.objects.iter().find(|item| item.id == object).unwrap();
    let Component::ParticleSystem(system) = &object.components[0].kind else {
        panic!("a particle system");
    };
    system.mesh.clone().unwrap()
}

#[test]
fn a_mesh_is_absent_from_files_until_set_and_fills_its_defaults() {
    assert_eq!(read(json!({})).mesh, None);
    assert_eq!(read(json!({})).draw_mesh(), None);
    let on = read(json!({"mesh": {}}));
    assert_eq!(on.mesh, Some(ParticleMesh::default()));
    assert_eq!(serde_json::to_value(&on).unwrap(), json!({"mesh": {}}));
    let wire = json!({"mesh": {
        "geometry": {"type": "primitive", "shape": "sphere"},
        "material": "stone", "cast_shadows": false, "tumble": false}});
    let set = read(wire.clone());
    assert_eq!(serde_json::to_value(&set).unwrap(), wire);
    assert_eq!(
        set.draw_mesh(),
        Some(DrawMesh {
            mesh: None,
            primitive: Some(Primitive::Sphere),
            material: Some("stone".into()),
            cast_shadows: false,
        })
    );
    assert!(serde_json::from_value::<ParticleSystem>(json!({"mesh": {"scale": 1.0}})).is_err());
}

#[test]
fn a_mesh_material_must_be_in_the_scene() {
    let mut scene = quarry();
    scene.clone().validate().unwrap();
    scene.materials.clear();
    let error = scene.validate().unwrap_err().to_string();
    assert!(error.contains("missing material stone"), "{error}");
}

#[test]
fn a_mesh_and_its_material_travel_with_a_prefab_and_a_build() {
    let scene = quarry();
    let carried = CarriedAssets::of(&scene);
    assert!(carried.meshes.contains("rock") && carried.materials.contains("stone"));
    assert_eq!(carried.missing(&scene.objects[0].components[0].kind), None);
    let refused = CarriedAssets::default()
        .missing(&scene.objects[0].components[0].kind)
        .unwrap();
    assert!(refused.contains("mesh \"rock\" is not loaded"), "{refused}");

    let prefab = PrefabSource::from_selection(&scene, "blast").unwrap();
    assert!(prefab.scene().materials.contains_key("stone"));
    let mut session = ComponentSession::new(scene).unwrap();
    session
        .place_prefab(
            0,
            "blast-prefab".into(),
            prefab.content_hash().unwrap(),
            &prefab,
            "second",
            Default::default(),
            None,
        )
        .unwrap();
    let placed = mesh_of(session.scene(), "second");
    assert_eq!(placed.geometry, rocks().geometry);
    let material = placed.material.unwrap();
    assert_ne!(material, "stone", "an instance has its own copy");
    assert!(session.scene().materials.contains_key(&material));
}

use super::*;
use crate::component_scene::{scene_part, ComponentInstance};
use crate::{OpaqueMaterial, Scene, Session, Transform};
use serde_json::json;

fn scene_with(id: &str, components: Vec<serde_json::Value>) -> ComponentScene {
    let empty = Session::new(Scene::empty(id)).unwrap();
    let mut scene = ComponentScene::from_legacy(&empty).unwrap();
    let read = |component| serde_json::from_value::<ComponentInstance>(component).unwrap();
    scene.objects.push(ObjectNode {
        id: id.into(),
        name: id.into(),
        enabled: true,
        parent: None,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        transform: Transform::default(),
        components: components.into_iter().map(read).collect(),
    });
    scene
}

fn script(object: &str, properties: serde_json::Value) -> serde_json::Value {
    json!({"id": format!("{object}-script"), "enabled": true, "type": "script",
        "binding": {"object_id": object, "enabled": true, "source_id": "code",
            "properties": properties}})
}

fn picture(id: &str, texture: &str) -> serde_json::Value {
    json!({"id": id, "enabled": true, "type": "decal", "texture": texture})
}

fn names(ids: &BTreeSet<String>) -> Vec<&str> {
    ids.iter().map(String::as_str).collect()
}

#[test]
fn a_prefab_needs_the_files_of_all_it_can_place() {
    let part = json!({"id": "way", "enabled": true, "type": "world_part",
        "scene": "yard.scene.json", "size": [1.0, 1.0, 1.0]});
    let throws = json!({"rock": PropertyValue::PrefabRef(Some("rock".into()))});
    let returns = json!({"way": PropertyValue::PrefabList(vec![None, Some("hall".into())])});
    let mut prefabs = BTreeMap::new();
    for (key, components) in [
        ("hall", vec![part, picture("a", "hall-picture")]),
        (
            "ogre",
            vec![script("ogre", throws), picture("b", "ogre-picture")],
        ),
        (
            "rock",
            vec![picture("c", "rock-picture"), script("rock", returns)],
        ),
    ] {
        let prefab = RuntimePrefab::new(key, scene_with(key, components)).unwrap();
        prefabs.insert(key.to_owned(), prefab);
    }
    let yard = scene_part(
        "yard.scene.json",
        scene_with("yard", vec![picture("d", "yard-picture")]),
    );
    let yard_key = scene_part_key("yard.scene.json");
    prefabs.insert(yard_key.clone(), yard.unwrap());
    let french = BTreeSet::from(["hall-french".to_owned()]);
    let languages = Languages::from([("hall-picture".to_owned(), french)]);
    let needs = PlacedNeeds::of(&prefabs, languages);
    let of = |key: &str| names(&needs.get(key).unwrap().textures);
    assert_eq!(of(&yard_key), ["yard-picture"]);
    assert_eq!(of("hall"), ["hall-french", "hall-picture", "yard-picture"]);
    let all = [
        "hall-french",
        "hall-picture",
        "ogre-picture",
        "rock-picture",
        "yard-picture",
    ];
    assert_eq!(of("ogre"), all);
    assert_eq!(of("rock"), [all[0], all[1], all[3], all[4]]);
    assert!(needs.get("wasp").is_none());

    // An ogre that stands in a scene needs the same.
    let living = prefabs["ogre"].scene();
    assert_eq!(names(&needs.of_objects(living, []).textures), all);
}

/// Every material an object draws, is given or can choose, with its pictures.
#[test]
fn an_object_needs_the_pictures_of_its_materials() {
    let mesh = json!({"id": "mesh", "enabled": true, "type": "mesh_renderer",
        "geometry": {"type": "imported", "asset": "near"}, "material": "drawn",
        "tint": [1.0, 1.0, 1.0, 1.0],
        "lod_levels": [{"screen_height": 0.1, "geometry": {"type": "imported", "asset": "far"}}]});
    let choice = json!({"other": PropertyValue::AssetRef(Some("chosen".into()))});
    let mut scene = scene_with("thing", vec![mesh, script("thing", choice)]);
    for id in ["drawn", "chosen", "given", "unused"] {
        let material = OpaqueMaterial {
            base_color_texture: Some(format!("{id}-picture")),
            ..OpaqueMaterial::default()
        };
        scene.materials.insert(id.into(), material);
    }
    let files = files_of_objects(&scene, [&"given".to_owned()]);
    assert_eq!(names(&files.meshes), ["far", "near"]);
    let pictures = ["chosen-picture", "drawn-picture", "given-picture"];
    assert_eq!(names(&files.textures), pictures);
}

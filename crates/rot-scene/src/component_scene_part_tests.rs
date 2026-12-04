use super::*;
use crate::component_scene::{ComponentInstance, ScriptMovement};
use crate::{BehaviorBinding, PropertyValue, Scene, Session};

fn object(id: &str, parent: Option<&str>) -> ObjectNode {
    ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform: Transform {
            translation: [1.0, 2.0, 3.0],
            ..Transform::default()
        },
        components: Vec::new(),
    }
}

fn script(
    id: &str,
    target: BindingTarget,
    properties: &[(&str, PropertyValue)],
) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target,
                source_id: "door-src".into(),
                enabled: true,
                properties: properties
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), value.clone()))
                    .collect(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: Some(crate::component_scene::ScriptSourceKind::Asset),
            movement: ScriptMovement::Ordinary,
        },
    }
}

/// A room with scene-wide settings, two top-level objects and a child whose
/// script refers to its sibling, a prefab and another scene.
fn room() -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("room")).unwrap()).unwrap();
    scene.gravity = Some([0.0, -3.0, 0.0]);
    scene.ambient = Some(Default::default());
    scene.objects.push(object("floor", None));
    scene.objects.push(object("door", None));
    let mut handle = object("handle", Some("door"));
    handle.components.push(script(
        "handle-script",
        BindingTarget::Object("handle".into()),
        &[
            ("floor", PropertyValue::ObjectRef(Some("floor".into()))),
            ("coin", PropertyValue::PrefabRef(Some("coin".into()))),
            (
                "next",
                PropertyValue::SceneRef(Some("next.scene.json".into())),
            ),
        ],
    ));
    scene.objects.push(handle);
    scene
}

#[test]
fn a_part_puts_top_level_objects_under_one_root_named_after_the_file() {
    let document = scene_part_document("Room A.scene.json", room()).unwrap();
    let root = &document.objects[0];
    assert_eq!(root.name, "Room A");
    assert_eq!(root.parent, None);
    assert_eq!(root.transform, Transform::default());
    let parents: BTreeMap<_, _> = document
        .objects
        .iter()
        .map(|object| (object.id.as_str(), object.parent.as_deref()))
        .collect();
    assert_eq!(parents["floor"], Some(root.id.as_str()));
    assert_eq!(parents["door"], Some(root.id.as_str()));
    assert_eq!(parents["handle"], Some("door"));
    assert_eq!(document.gravity, None, "the running scene owns gravity");
    assert_eq!(
        document.ambient, None,
        "the running scene owns ambient light"
    );
    assert_eq!(
        document.objects[1].transform.translation,
        [1.0, 2.0, 3.0],
        "objects keep their pose relative to the part's root"
    );
}

#[test]
fn a_part_root_id_avoids_the_scene_s_own_ids() {
    let mut scene = room();
    scene.objects.push(object("scene-part-root", None));
    let document = scene_part_document("room.scene.json", scene).unwrap();
    assert_eq!(document.objects[0].id, "scene-part-root-1");
    assert_eq!(document.objects[0].name, "room");
}

#[test]
fn two_loads_of_one_part_get_separate_ids_and_keep_references_inside() {
    let prefab = scene_part("room.scene.json", room()).unwrap();
    let key = scene_part_key("room.scene.json");
    let first = prefab
        .instantiate(&key, "rot-prefab-1", Transform::default(), None)
        .unwrap();
    let second = prefab
        .instantiate(&key, "rot-prefab-2", Transform::default(), None)
        .unwrap();
    assert_eq!(first.objects.len(), 4);
    assert_eq!(first.objects[0].id, "rot-prefab-1");
    assert_eq!(first.objects[0].name, "room");
    let ids = |instance: &crate::component_scene::RuntimePrefabInstance| {
        instance
            .objects
            .iter()
            .map(|object| object.id.clone())
            .collect::<BTreeSet<_>>()
    };
    assert!(ids(&first).is_disjoint(&ids(&second)));
    let handle = first
        .objects
        .iter()
        .find(|object| object.name == "handle")
        .unwrap();
    let floor = first
        .objects
        .iter()
        .find(|object| object.name == "floor")
        .unwrap();
    let Component::Script { binding, .. } = &handle.components[0].kind else {
        panic!("script");
    };
    assert_eq!(
        binding.properties["floor"],
        PropertyValue::ObjectRef(Some(floor.id.clone()))
    );
    assert_eq!(
        binding.properties["next"],
        PropertyValue::SceneRef(Some("next.scene.json".into())),
        "scene and prefab references are followed by key, not remapped"
    );
}

#[test]
fn a_part_refuses_what_it_cannot_hold_by_object_name() {
    let mut scene = room();
    scene.objects[2]
        .components
        .push(script("app", BindingTarget::Application, &[]));
    let error = scene_part_document("room.scene.json", scene)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("handle has an Application script"),
        "{error}"
    );

    let mut scene = room();
    scene.objects[0].components.push(ComponentInstance {
        id: "sync".into(),
        enabled: true,
        kind: Component::NetSync(Default::default()),
    });
    let error = scene_part_document("room.scene.json", scene)
        .unwrap_err()
        .to_string();
    assert!(error.contains("floor has a Net Sync component"), "{error}");

    let mut scene = room();
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas".into(),
        enabled: true,
        kind: Component::UiCanvas(Default::default()),
    });
    let error = scene_part_document("room.scene.json", scene)
        .unwrap_err()
        .to_string();
    assert!(error.contains("floor has a UI Canvas"), "{error}");
}

#[test]
fn a_reference_chain_that_returns_is_refused() {
    let links = |files: &[&str]| files.iter().map(|file| (*file).to_owned()).collect();
    let parts = BTreeMap::from([
        (
            "a.scene.json".to_owned(),
            ("a".to_owned(), links(&["b.scene.json"])),
        ),
        (
            "b.scene.json".to_owned(),
            ("b".to_owned(), links(&["c.scene.json"])),
        ),
        ("c.scene.json".to_owned(), ("c".to_owned(), links(&[]))),
    ]);
    check_scene_part_chains(("hub", &links(&["a.scene.json", "c.scene.json"])), &parts).unwrap();

    let mut cycle = parts.clone();
    cycle.get_mut("c.scene.json").unwrap().1 = links(&["a.scene.json"]);
    let error = check_scene_part_chains(("hub", &links(&["a.scene.json"])), &cycle)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("a.scene.json → b.scene.json → c.scene.json → a.scene.json"),
        "{error}"
    );

    let mut home = parts;
    home.insert("hub.scene.json".into(), ("hub".into(), links(&[])));
    home.get_mut("b.scene.json").unwrap().1 = links(&["hub.scene.json"]);
    let error = check_scene_part_chains(("hub", &links(&["a.scene.json"])), &home)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("hub → a.scene.json → b.scene.json → hub.scene.json"),
        "{error}"
    );
}

#[test]
fn scene_reference_values_name_one_file_in_the_project_folder() {
    for file in ["room.scene.json", "Room A.scene.json"] {
        PropertyValue::SceneRef(Some(file.into()))
            .validate()
            .unwrap();
    }
    for file in [
        "",
        ".hidden.scene.json",
        "rooms/a.scene.json",
        "..",
        "a\\b",
        "c:d",
    ] {
        assert!(
            PropertyValue::SceneRef(Some(file.into()))
                .validate()
                .is_err(),
            "{file:?}"
        );
    }
    let value = PropertyValue::SceneRef(Some("room.scene.json".into()));
    let json = serde_json::to_string(&value).unwrap();
    assert_eq!(json, r#"{"type":"scene_ref","value":"room.scene.json"}"#);
    assert_eq!(serde_json::from_str::<PropertyValue>(&json).unwrap(), value);
    assert_ne!(
        scene_part_key("room.scene.json"),
        scene_part_key("room2.scene.json")
    );
    crate::validate_id(&scene_part_key("Room A.scene.json")).unwrap();
}

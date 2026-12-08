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
}

/// The Timeline [`stage`](crate::timeline::tests::stage) with every kind of
/// reference, beside a top-level canvas with a label.
fn stage_with_canvas() -> ComponentScene {
    use crate::game_ui::{UiCanvas, UiRect, UiText};
    let mut scene =
        crate::timeline::tests::stage(super::super::prefab::timeline_tests::every_reference());
    let mut canvas = object("prompt", None);
    canvas.transform = Transform::default();
    canvas.components.push(ComponentInstance {
        id: "prompt-canvas".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    scene.objects.push(canvas);
    let mut label = object("prompt-label", Some("prompt"));
    label.transform = Transform::default();
    label.components = vec![
        ComponentInstance {
            id: "prompt-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect::default()),
        },
        ComponentInstance {
            id: "prompt-text".into(),
            enabled: true,
            kind: Component::UiText(UiText::default()),
        },
    ];
    scene.objects.push(label);
    scene.validate().unwrap();
    scene
}

#[test]
fn a_part_holds_a_canvas_and_a_timeline() {
    let document = scene_part_document("stage.scene.json", stage_with_canvas()).unwrap();
    let canvas = document
        .objects
        .iter()
        .find(|object| object.id == "prompt")
        .unwrap();
    assert_eq!(
        canvas.parent.as_deref(),
        Some(document.objects[0].id.as_str())
    );
    let hierarchy = document.validate().unwrap();
    let plan = crate::game_ui::UiDrawPlan::new(&document, &hierarchy).unwrap();
    assert_eq!(plan.layers.len(), 1, "the canvas under the root draws");
    assert_eq!(plan.layers[0].canvas, "prompt");
}

#[test]
fn two_loads_of_a_part_remap_every_timeline_id_to_their_own() {
    let scene = stage_with_canvas();
    let authored_objects: BTreeSet<_> = scene.objects.iter().map(|o| o.id.clone()).collect();
    let authored_components: BTreeSet<_> = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .map(|component| component.id.clone())
        .collect();
    let prefab = scene_part("stage.scene.json", scene).unwrap();
    let key = scene_part_key("stage.scene.json");
    let load = |root: &str| {
        prefab
            .instantiate(&key, root, Transform::default(), None)
            .unwrap()
    };
    let (first, second) = (load("rot-prefab-1"), load("rot-prefab-2"));
    let mut seen = Vec::new();
    for instance in [&first, &second] {
        let objects: BTreeSet<_> = instance.objects.iter().map(|o| o.id.clone()).collect();
        let components: BTreeSet<_> = instance
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .map(|component| component.id.clone())
            .collect();
        let timeline = instance
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find_map(|component| match &component.kind {
                Component::Timeline(timeline) => Some(timeline.clone()),
                _ => None,
            })
            .unwrap();
        let object_ids: Vec<_> = timeline.object_ids().cloned().collect();
        let component_ids: Vec<_> = timeline.component_ids().cloned().collect();
        assert_eq!((object_ids.len(), component_ids.len()), (3, 4));
        for id in &object_ids {
            assert!(objects.contains(id), "{id} is one of this copy's objects");
            assert!(!authored_objects.contains(id), "{id} is not authored");
        }
        for id in &component_ids {
            assert!(components.contains(id), "{id} is on this copy");
            assert!(!authored_components.contains(id), "{id} is not authored");
        }
        let canvases = instance
            .objects
            .iter()
            .filter(|object| {
                object
                    .components
                    .iter()
                    .any(|component| matches!(component.kind, Component::UiCanvas(_)))
            })
            .count();
        assert_eq!(canvases, 1);
        seen.push((objects, components));
    }
    assert!(seen[0].0.is_disjoint(&seen[1].0), "objects stay apart");
    assert!(seen[0].1.is_disjoint(&seen[1].1), "components stay apart");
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

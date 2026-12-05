//! Lists of references in Script properties are remapped exactly as single
//! object references are: duplicate, paste, prefab instantiate and apply,
//! and a deleted target.
use super::*;
use crate::component_scene::{
    ComponentInstance, ComponentSession, PrefabFileEdit, ScriptMovement, ScriptSourceKind,
};
use crate::{BehaviorBinding, Scene, Session};
use std::cell::RefCell;

fn scripted(properties: BTreeMap<String, PropertyValue>) -> ComponentScene {
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    // "center" is a child of "left", so a copy of "left" takes it along.
    scene.objects[1].parent = Some("left".into());
    scene.objects[0].components.push(ComponentInstance {
        id: "route".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("left".into()),
                source_id: "patrol".into(),
                enabled: true,
                properties,
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: Some(ScriptSourceKind::Asset),
            movement: ScriptMovement::Ordinary,
        },
    });
    scene
}

fn properties(scene: &ComponentScene, object: &str) -> BTreeMap<String, PropertyValue> {
    scene
        .objects
        .iter()
        .find(|item| item.id == object)
        .unwrap()
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Script { binding, .. } => Some(binding.properties.clone()),
            _ => None,
        })
        .unwrap()
}

fn objects(ids: &[Option<&str>]) -> PropertyValue {
    PropertyValue::ObjectList(ids.iter().map(|id| id.map(str::to_owned)).collect())
}

/// A list naming the object itself, its child, an outside object and an
/// empty entry; a single reference beside it for comparison.
fn route() -> BTreeMap<String, PropertyValue> {
    BTreeMap::from([
        (
            "stops".to_owned(),
            objects(&[Some("left"), Some("center"), Some("right"), None]),
        ),
        (
            "single".to_owned(),
            PropertyValue::ObjectRef(Some("center".into())),
        ),
        (
            "models".to_owned(),
            PropertyValue::AssetList(vec![Some("rock".into()), None]),
        ),
    ])
}

#[test]
fn duplicate_and_paste_remap_list_entries_inside_the_copy() {
    let scene = scripted(route());
    let mut session = ComponentSession::new(scene.clone()).unwrap();
    let copied = session.duplicate_selection(0, &["left"]).unwrap();
    let ids = &copied.object_ids;
    let values = properties(session.scene(), &ids["left"]);
    assert_eq!(
        values["stops"],
        objects(&[
            Some(&ids["left"]),
            Some(&ids["center"]),
            Some("right"),
            None
        ])
    );
    // Exactly as the single reference beside it.
    assert_eq!(
        values["single"],
        PropertyValue::ObjectRef(Some(ids["center"].clone()))
    );
    // Asset IDs are stable: copies keep them.
    assert_eq!(values["models"], route()["models"]);
    // The original is untouched; Undo removes the copy.
    assert_eq!(properties(session.scene(), "left"), route());
    session.undo(1).unwrap();
    assert_eq!(session.scene(), &scene);

    let clip = session.copy_objects(&["left"]).unwrap();
    let pasted = session
        .paste_objects(session.revision(), &clip, None, None)
        .unwrap();
    let ids = &pasted.object_ids;
    let values = properties(session.scene(), &ids["left"]);
    assert_eq!(
        values["stops"],
        objects(&[
            Some(&ids["left"]),
            Some(&ids["center"]),
            Some("right"),
            None
        ])
    );
    assert_eq!(
        values["single"],
        PropertyValue::ObjectRef(Some(ids["center"].clone()))
    );
}

#[test]
fn a_new_copy_never_takes_an_id_a_dangling_list_entry_names() {
    let mut values = route();
    values.insert(
        "stops".into(),
        objects(&[Some("duplicate-1"), Some("duplicate-2")]),
    );
    let mut session = ComponentSession::new(scripted(values)).unwrap();
    let copied = session.duplicate_selection(0, &["right"]).unwrap();
    assert!(!copied
        .object_ids
        .values()
        .any(|id| id == "duplicate-1" || id == "duplicate-2"));
}

#[test]
fn a_deleted_target_stays_in_the_list_as_a_single_reference_does() {
    let mut session = ComponentSession::new(scripted(route())).unwrap();
    session.remove_object(0, "right").unwrap();
    let values = properties(session.scene(), "left");
    assert_eq!(
        values["stops"],
        objects(&[Some("left"), Some("center"), Some("right"), None])
    );
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("deleted.scene.json");
    session.save(&path).unwrap();
    assert_eq!(
        properties(ComponentSession::open(&path).unwrap().scene(), "left")["stops"],
        values["stops"]
    );
}

#[test]
fn prefab_instances_remap_list_entries_and_apply_follows_single_references() {
    let session = ComponentSession::new(scripted(route())).unwrap();
    // A prefab may not name an object outside itself, in a list as alone.
    assert!(PrefabSource::from_selection(session.scene(), "left")
        .unwrap_err()
        .to_string()
        .contains("references an object outside the prefab"));
    let mut inside = route();
    inside.insert(
        "stops".into(),
        objects(&[Some("left"), None, Some("center")]),
    );
    inside.remove("single");
    let mut session = ComponentSession::new(scripted(inside)).unwrap();
    let source = PrefabSource::from_selection(session.scene(), "left").unwrap();
    let file = RefCell::new(None::<Arc<[u8]>>);
    let publish = |edit: &PrefabFileEdit| {
        let mut live = file.borrow_mut();
        if *live != edit.before {
            return Err(SceneError::Conflict);
        }
        *live = edit.after.clone();
        Ok(())
    };
    let path = "Assets/Patrol.prefab";
    session
        .link_prefab(0, "patrol".into(), path.into(), &source, publish)
        .unwrap();
    let hash = session.scene().prefabs["left"].source_hash.clone();
    session
        .place_prefab(
            session.revision(),
            "patrol".into(),
            hash,
            &source,
            "second",
            Transform::default(),
            None,
        )
        .unwrap();
    let part = &session.scene().prefabs["second"].parts;
    let child = part["center"].object.clone();
    let script_id = part["left"].components["route"].clone();
    // The instance's list names the instance's own objects.
    assert_eq!(
        properties(session.scene(), "second")["stops"],
        objects(&[Some("second"), None, Some(&child)])
    );

    // An asset list override applies to the file and every instance.
    let mut edited = session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == "second")
        .unwrap()
        .clone();
    let Some(Component::Script { binding, .. }) = edited
        .components
        .iter_mut()
        .find(|component| component.id == script_id)
        .map(|component| &mut component.kind)
    else {
        panic!("a Script")
    };
    binding.properties.insert(
        "models".into(),
        PropertyValue::AssetList(vec![None, Some("tree".into())]),
    );
    binding
        .properties
        .insert("stops".into(), objects(&[Some(&child), Some("second")]));
    session.put_object(session.revision(), edited).unwrap();
    assert_eq!(
        session.scene().prefabs["second"].parts["left"].script_overrides["route"].len(),
        2
    );
    let bytes = file.borrow().clone().unwrap();
    session
        .apply_prefab_override(
            session.revision(),
            "second",
            "second",
            &PrefabProperty::Script(script_id.clone(), "models".into()),
            bytes,
            path.into(),
            publish,
        )
        .unwrap();
    assert_eq!(
        properties(session.scene(), "left")["models"],
        PropertyValue::AssetList(vec![None, Some("tree".into())])
    );
    // A list naming objects is refused, as a single object reference is.
    let unchanged = session.scene().clone();
    let bytes = file.borrow().clone().unwrap();
    let refused = session.apply_prefab_override(
        session.revision(),
        "second",
        "second",
        &PrefabProperty::Script(script_id, "stops".into()),
        bytes.clone(),
        path.into(),
        publish,
    );
    assert!(refused
        .unwrap_err()
        .to_string()
        .contains("object reference"));
    assert_eq!(session.scene(), &unchanged);
    assert_eq!(file.borrow().as_ref().unwrap(), &bytes);
}

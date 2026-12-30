//! Children added to and removed from placed prefabs and Prefab Variants.
use super::super::prefab_swap::tests::{
    body, bytes, child, edit, empty, file, mesh, node, object, place, prefab, tint, written,
};
use super::super::{PrefabDropChange, PrefabFileEdit, PrefabProperty};
use super::*;
use crate::component_scene::{ComponentScene, PrefabLibrary, PrefabSource};
use crate::PropertyValue;
use serde_json::{json, Value};
use std::sync::Arc;

fn track(target: &str) -> Value {
    json!({"target": target, "keys": [{"time": 0.0, "translation": [0.0, 1.0, 0.0],
        "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0], "ease": "linear"}]})
}

fn script(owner: &str, property: &str, target: &str) -> Value {
    json!({"id": format!("{owner}-script"), "enabled": true, "type": "script",
        "source_kind": "asset", "binding": {
            "object_id": owner, "source_id": "greeter", "enabled": true,
            "properties": {property: {"type": "object_ref", "value": target}}}})
}

fn at(mut object: ObjectNode, translation: [f32; 3]) -> ObjectNode {
    object.transform.translation = translation;
    object
}

/// A House whose Script names the Door and whose Timeline moves the Door
/// and the Lamp. The Door hangs on the Frame and has a Handle.
fn house() -> PrefabSource {
    prefab(vec![
        node(
            "house",
            "House",
            None,
            json!([mesh("house-mesh"), script("house", "door", "door"),
                {"id": "house-timeline", "enabled": true, "type": "timeline", "duration": 2.0,
                 "tracks": [track("door"), track("lamp")]}]),
        ),
        at(
            node("frame", "Frame", Some("house"), json!([])),
            [2., 0., 0.],
        ),
        at(
            node("door", "Door", Some("frame"), json!([mesh("door-mesh")])),
            [0., 1., 0.],
        ),
        at(
            node(
                "handle",
                "Handle",
                Some("door"),
                json!([mesh("handle-mesh")]),
            ),
            [0., 0., 1.],
        ),
        node("lamp", "Lamp", Some("house"), json!([mesh("lamp-mesh")])),
    ])
}

fn hold(library: &PrefabLibrary, outer: &str, inner: &str, id: &str) -> PrefabSource {
    let mut draft =
        ComponentSession::prefab_draft(prefab(vec![node(outer, outer, None, json!([]))]));
    place(&mut draft, library, inner, id);
    saved(draft)
}

fn saved(draft: ComponentSession) -> PrefabSource {
    PrefabSource::from_shared_document(Arc::new(draft.into_scene())).unwrap()
}

fn insert(library: &mut PrefabLibrary, asset: &str, source: &PrefabSource) {
    library.insert(asset, format!("Assets/{asset}.prefab"), bytes(source));
}

/// A Sign; the House; a Row holding a House; a Street holding a Row; Blue,
/// a variant of the House; and Navy, a variant of Blue.
fn project() -> PrefabLibrary {
    let mut library = PrefabLibrary::default();
    let sign = prefab(vec![
        node("sign", "Sign", None, json!([])),
        node("board", "Board", Some("sign"), json!([mesh("board-mesh")])),
    ]);
    insert(&mut library, "sign", &sign);
    insert(&mut library, "house", &house());
    let row = hold(&library, "row", "house", "row-house");
    insert(&mut library, "row", &row);
    let street = hold(&library, "street", "row", "street-row");
    insert(&mut library, "street", &street);
    for (base, name) in [("house", "blue"), ("blue", "navy")] {
        let resolved = library.resolve(base).unwrap();
        let variant = PrefabSource::variant(base, &resolved, name, name).unwrap();
        insert(&mut library, name, &variant);
    }
    library
}

fn town(library: &PrefabLibrary) -> ComponentSession {
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, library, "house", "one");
    place(&mut session, library, "house", "two");
    session
}

/// The object at a path of names below `root`.
fn find(session: &ComponentSession, root: &str, path: &str) -> String {
    path.split('/').fold(root.to_owned(), |parent, name| {
        child(session, &parent, name).id.clone()
    })
}

fn has(scene: &ComponentScene, name: &str) -> usize {
    let named = |object: &&ObjectNode| object.name == name;
    scene.objects.iter().filter(named).count()
}

fn add(session: &mut ComponentSession, parent: &str, id: &str, components: Value) {
    let child = at(node(id, id, Some(parent), components), [1., 2., 3.]);
    session.put_object(session.revision(), child).unwrap();
}

fn remove(session: &mut ComponentSession, id: &str) {
    session.remove_subtree(session.revision(), id).unwrap();
}

fn refusal<T>(result: Result<T, SceneError>) -> String {
    match result {
        Err(SceneError::Invalid(text)) => text,
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("accepted"),
    }
}

/// The prefab `asset` with its file edited as Prefab Mode does.
fn change(
    library: &mut PrefabLibrary,
    asset: &str,
    edit: impl FnOnce(&mut ComponentSession),
) -> PrefabSource {
    let mut draft = ComponentSession::prefab_draft(file(library, asset));
    edit(&mut draft);
    let source = saved(draft);
    insert(library, asset, &source);
    source
}

/// Delete an object the House's Script may name.
fn drop_object(draft: &mut ComponentSession, id: &str) {
    draft
        .remove_and_release(draft.revision(), &[id], true)
        .unwrap();
}

fn refresh(
    session: &mut ComponentSession,
    library: &PrefabLibrary,
    asset: &str,
) -> Result<Vec<String>, SceneError> {
    let resolved = library.resolve(asset)?;
    session.refresh_prefab(session.revision(), asset, &resolved.hash, &resolved.source)?;
    Ok(session.take_prefab_drops())
}

/// `run` is one Undo step, saves, reopens, and Undo and Redo are exact.
fn step<T>(session: &mut ComponentSession, run: impl FnOnce(&mut ComponentSession) -> T) -> T {
    let before = session.scene().clone();
    let steps = session.history_position().0;
    let out = run(session);
    let after = session.scene().clone();
    assert_ne!(before, after);
    assert_eq!(session.history_position().0, steps + 1, "one Undo step");
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("scene.json");
    ComponentSession::new(after.clone())
        .unwrap()
        .save(&path)
        .unwrap();
    assert_eq!(ComponentSession::open(&path).unwrap().scene(), &after);
    session.undo(session.revision()).unwrap();
    assert_eq!(session.scene(), &before);
    session.redo(session.revision()).unwrap();
    assert_eq!(session.scene(), &after);
    out
}

fn added(session: &ComponentSession, root: &str) -> Vec<String> {
    let link = &session.scene().prefabs[root];
    link.added_objects.iter().cloned().collect()
}

fn removed(session: &ComponentSession, root: &str) -> Vec<String> {
    let link = &session.scene().prefabs[root];
    link.removed_objects.keys().cloned().collect()
}

#[test]
fn an_instance_with_neither_writes_neither_list() {
    let library = project();
    let mut session = town(&library);
    let before = written(session.scene());
    let text = String::from_utf8(before.clone()).unwrap();
    assert!(!text.contains("added_objects") && !text.contains("removed_objects"));
    let frame = find(&session, "one", "Frame");
    add(&mut session, &frame, "lantern", json!([]));
    remove(&mut session, "lantern");
    assert_eq!(written(session.scene()), before);
}

#[test]
fn every_hierarchy_edit_under_an_instance_is_one_step_and_is_recorded() {
    let library = project();
    let mut session = town(&library);
    let frame = find(&session, "one", "Frame");
    let lamp = find(&session, "one", "Lamp");
    let two_lamp = find(&session, "two", "Lamp");
    step(&mut session, |s| {
        add(s, &frame, "lantern", json!([mesh("lantern-mesh")]))
    });
    assert_eq!(added(&session, "one"), ["lantern"]);
    // Below an added child, objects are ordinary and not listed.
    step(&mut session, |s| add(s, "lantern", "flame", json!([])));
    assert_eq!(added(&session, "one"), ["lantern"]);

    let copy = step(&mut session, |s| {
        let made = s.duplicate_selection(s.revision(), &["lantern"]).unwrap();
        made.root_ids[0].clone()
    });
    assert_eq!(object(&session, &copy).parent.as_ref(), Some(&frame));
    assert_eq!(added(&session, "one").len(), 2);
    let clip = session.copy_objects(&["lantern"]).unwrap();
    let pasted = step(&mut session, |s| {
        let made = s.paste_objects(s.revision(), &clip, Some(&two_lamp), None);
        made.unwrap().root_ids[0].clone()
    });
    assert_eq!(added(&session, "two"), [pasted.as_str()]);

    // Between parts, to another instance, out of it, and beside a part.
    step(&mut session, |s| {
        s.reparent(s.revision(), "lantern", Some(&lamp)).unwrap()
    });
    assert_eq!(object(&session, "lantern").parent.as_ref(), Some(&lamp));
    step(&mut session, |s| {
        s.reparent(s.revision(), "lantern", Some(&two_lamp))
            .unwrap()
    });
    assert_eq!(added(&session, "one"), [copy.as_str()]);
    assert_eq!(added(&session, "two").len(), 2);
    step(&mut session, |s| {
        s.reparent(s.revision(), "lantern", None).unwrap()
    });
    assert_eq!(added(&session, "two"), [pasted]);
    step(&mut session, |s| {
        s.place_next_to(s.revision(), "lantern", &lamp, true)
            .unwrap()
    });
    assert_eq!(object(&session, "lantern").parent.as_deref(), Some("one"));
    assert_eq!(added(&session, "one").len(), 2);

    step(&mut session, |s| {
        s.group_selection(s.revision(), "pair", "Pair", &["lantern"])
            .unwrap()
    });
    assert_eq!(added(&session, "one"), [copy.clone(), "pair".into()]);
    step(&mut session, |s| {
        s.remove_subtrees(s.revision(), &["pair", &copy]).unwrap()
    });
    assert!(added(&session, "one").is_empty());

    // A prefab dropped on a part stays an instance of its own.
    let sign = library.resolve("sign").unwrap();
    step(&mut session, |s| {
        s.place_prefab(
            s.revision(),
            "sign".into(),
            sign.hash.clone(),
            &sign.source,
            "notice",
            Transform::default(),
            Some(frame.clone()),
        )
        .unwrap()
    });
    assert_eq!(added(&session, "one"), ["notice"]);
    assert_eq!(session.scene().prefabs["notice"].asset, "sign");
    // An unlinked copy of the prefab's own part is an added child too.
    let part = step(&mut session, |s| {
        let made = s.duplicate_selection(s.revision(), &[&lamp]).unwrap();
        made.root_ids[0].clone()
    });
    assert!(added(&session, "one").contains(&part));
    let text = refusal(session.duplicate_selection(session.revision(), &["notice"]));
    assert!(text.contains("Place another from Assets"), "{text}");
    // Deleting the instance takes the children and their own links along.
    step(&mut session, |s| remove(s, "one"));
    assert!(!session.scene().prefabs.contains_key("notice"));
}

#[test]
fn a_part_stays_on_its_parent_and_the_refusal_says_what_to_do() {
    let library = project();
    let mut session = town(&library);
    let door = find(&session, "one", "Frame/Door");
    let lamp = find(&session, "one", "Lamp");
    let before = session.scene().clone();
    for parent in [Some(lamp.as_str()), None, Some("two")] {
        let text = refusal(session.reparent(session.revision(), &door, parent));
        assert_eq!(
            text,
            "Door belongs to a prefab. Open the prefab or unpack this one to move it."
        );
    }
    let revision = session.revision();
    assert!(session
        .group_selection(revision, "group", "Group", &[&door])
        .is_err());
    assert_eq!(session.scene(), &before);
}

#[test]
fn removing_a_part_takes_its_branch_and_revert_brings_the_same_ids_back() {
    let library = project();
    let mut session = town(&library);
    let door = find(&session, "one", "Frame/Door");
    let handle = find(&session, "one", "Frame/Door/Handle");
    add(&mut session, &handle, "charm", json!([]));
    let unchanged = {
        let mut copy = session.detached_copy();
        remove(&mut copy, "charm");
        copy.scene().clone()
    };
    step(&mut session, |s| remove(s, &door));
    assert_eq!(removed(&session, "one"), ["door"]);
    assert!(added(&session, "one").is_empty(), "the charm went along");
    let link = &session.scene().prefabs["one"];
    assert_eq!(link.parts.len(), 3);
    assert_eq!(link.removed_objects["door"]["handle"].object, handle);
    // What named the door lets go of it, and that is not an override.
    assert!(link.parts["house"].overrides().is_empty());
    let house = object(&session, "one");
    let Component::Script { binding, .. } = &house.components[1].kind else {
        panic!("a Script")
    };
    assert_eq!(binding.properties["door"], PropertyValue::ObjectRef(None));
    let Component::Timeline(timeline) = &house.components[2].kind else {
        panic!("a Timeline")
    };
    assert_eq!(timeline.tracks.len(), 1);
    assert_eq!(has(session.scene(), "Door"), 1, "the other house keeps its");

    // A refresh leaves it gone, with the same scene.
    let without = session.scene().clone();
    let source = library.resolve("house").unwrap();
    let mut again = session.detached_copy();
    let mut stale = again.scene().clone();
    stale.prefabs.get_mut("one").unwrap().source_hash = "0".repeat(64);
    again = ComponentSession::new({
        stale.id = again.scene().id.clone();
        stale
    })
    .unwrap();
    assert!(refresh(&mut again, &library, "house").unwrap().is_empty());
    assert_eq!(again.scene(), &without);

    step(&mut session, |s| {
        s.revert_prefab_override(
            s.revision(),
            "one",
            "one",
            &PrefabProperty::RemovedObject("door".into()),
            &source.source,
            &source.hash,
        )
        .unwrap()
    });
    assert_eq!(session.scene().prefabs, unchanged.prefabs);
    let by_id = |scene: &ComponentScene| {
        let objects = scene.objects.iter().cloned();
        objects
            .map(|object| (object.id.clone(), object))
            .collect::<BTreeMap<_, _>>()
    };
    // The same objects, IDs and references; the branch is last in its list.
    assert_eq!(by_id(session.scene()), by_id(&unchanged));
}

#[test]
fn reverting_an_added_child_deletes_it() {
    let library = project();
    let mut session = town(&library);
    let frame = find(&session, "one", "Frame");
    let before = session.scene().clone();
    add(&mut session, &frame, "lantern", json!([]));
    let source = library.resolve("house").unwrap();
    step(&mut session, |s| {
        s.revert_prefab_override(
            s.revision(),
            "one",
            &frame,
            &PrefabProperty::AddedObject("lantern".into()),
            &source.source,
            &source.hash,
        )
        .unwrap()
    });
    assert_eq!(session.scene(), &before);
}

#[test]
fn a_part_something_cannot_do_without_stays_with_a_reason() {
    let identity = json!([1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.]);
    let mut library = PrefabLibrary::default();
    let rig = prefab(vec![
        node("rig", "Rig", None, json!([])),
        node("arm", "Arm", Some("rig"), json!([body("arm-body")])),
        node("hat", "Hat", Some("rig"), json!([])),
        node(
            "skin",
            "Body",
            Some("rig"),
            json!([mesh("skin-mesh"), {"id": "skin-skin", "enabled": true, "type": "skin",
                "joints": ["arm"], "inverse_bind_matrices": [identity]}]),
        ),
        node(
            "chain",
            "Chain",
            Some("rig"),
            json!([body("chain-body"), {"id": "chain-joint", "enabled": true, "type": "joint",
                "connected_body": "hat"}]),
        ),
    ]);
    insert(&mut library, "rig", &rig);
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, &library, "rig", "hero");
    let before = session.scene().clone();
    let arm = find(&session, "hero", "Arm");
    let hat = find(&session, "hero", "Hat");
    let text = refusal(session.remove_subtree(session.revision(), &arm));
    assert_eq!(text, "Body's skin uses Arm. Change that first.");
    let text = refusal(session.remove_subtree(session.revision(), &hat));
    assert_eq!(text, "Chain's joint uses Hat. Change that first.");
    assert_eq!(session.scene(), &before);

    // The instance's own value for the field frees the part, and it holds
    // when the prefab changes.
    let chain = find(&session, "hero", "Chain");
    edit(&mut session, &chain, |chain| {
        let Component::Joint { connected_body, .. } = &mut chain.components[1].kind else {
            panic!("a joint")
        };
        *connected_body = None;
    });
    remove(&mut session, &hat);
    change(&mut library, "rig", |draft| {
        edit(draft, "arm", |arm| arm.transform.translation[1] = 4.);
    });
    let said = refresh(&mut session, &library, "rig").unwrap();
    assert!(said.is_empty(), "{said:?}");
    assert_eq!(has(session.scene(), "Hat"), 0);
    assert_eq!(object(&session, &arm).transform.translation[1], 4.);

    // The prefab later names the removed object: an optional field is empty
    // here, and is said once.
    change(&mut library, "rig", |draft| {
        edit(draft, "arm", |arm| {
            let joint = json!({"id": "arm-joint", "enabled": true, "type": "joint",
                "connected_body": "hat"});
            arm.components.push(serde_json::from_value(joint).unwrap());
        });
    });
    let said = refresh(&mut session, &library, "rig").unwrap();
    assert_eq!(
        said,
        ["Arm's joint names an object this instance removed. Its connected_body is empty here."]
    );
    change(&mut library, "rig", |draft| {
        edit(draft, "arm", |arm| arm.transform.translation[1] = 5.);
    });
    assert!(refresh(&mut session, &library, "rig").unwrap().is_empty());
    // One that cannot be empty stops the refresh, and nothing changes.
    change(&mut library, "rig", |draft| {
        edit(draft, "skin", |skin| {
            let Component::Skin { joints, .. } = &mut skin.components[1].kind else {
                panic!("a skin")
            };
            joints[0] = "hat".into();
        });
    });
    let before = session.scene().clone();
    let text = refusal(refresh(&mut session, &library, "rig"));
    assert!(text.contains("Body's skin needs an object"), "{text}");
    assert_eq!(session.scene(), &before);
}

#[test]
fn added_children_follow_a_prefab_that_gains_loses_and_moves_parts() {
    let mut library = project();
    let mut session = town(&library);
    let door = find(&session, "one", "Frame/Door");
    let frame = find(&session, "one", "Frame");
    add(&mut session, &door, "lantern", json!([]));
    add(&mut session, "lantern", "flame", json!([]));
    let sign = library.resolve("sign").unwrap();
    session
        .place_prefab(
            session.revision(),
            "sign".into(),
            sign.hash,
            &sign.source,
            "notice",
            Transform::default(),
            Some(door.clone()),
        )
        .unwrap();
    let lamp = find(&session, "two", "Lamp");
    remove(&mut session, &lamp);
    let world = |session: &ComponentSession, id: &str| {
        let at = session.scene().objects.iter().position(|o| o.id == id);
        let matrix = session.scene().world_matrices().unwrap()[at.unwrap()];
        matrix.w_axis.truncate().as_vec3().to_array()
    };

    // Gained and moved.
    change(&mut library, "house", |draft| {
        add(draft, "house", "porch", json!([]));
        draft
            .reparent(draft.revision(), "door", Some("porch"))
            .unwrap();
        draft
            .reparent(draft.revision(), "lamp", Some("frame"))
            .unwrap();
    });
    assert!(refresh(&mut session, &library, "house").unwrap().is_empty());
    assert_eq!(object(&session, "lantern").parent.as_ref(), Some(&door));
    assert_eq!(added(&session, "one"), ["lantern", "notice"]);
    assert_eq!(removed(&session, "two"), ["lamp"]);
    assert_eq!(has(session.scene(), "Lamp"), 1);
    assert_eq!(has(session.scene(), "porch"), 2);

    // Lost: the porch and the door on it. The child goes to the root, the
    // nearest that remains, and stays where it was.
    let (lantern, notice) = (world(&session, "lantern"), world(&session, "notice"));
    change(&mut library, "house", |draft| {
        drop_object(draft, "porch");
        drop_object(draft, "lamp");
    });
    let before = session.scene().clone();
    let mut said = refresh(&mut session, &library, "house").unwrap();
    said.sort();
    assert_eq!(
        said,
        [
            "Door is gone from the prefab. Sign, added to it, is now on House.",
            "Door is gone from the prefab. lantern, added to it, is now on House.",
        ]
    );
    for (id, was) in [("lantern", lantern), ("notice", notice)] {
        assert_eq!(object(&session, id).parent.as_deref(), Some("one"));
        assert_eq!(world(&session, id), was);
    }
    assert_eq!(object(&session, "flame").parent.as_deref(), Some("lantern"));
    assert!(session.scene().prefabs.contains_key("notice"));
    assert!(removed(&session, "two").is_empty(), "forgotten");
    // As at a refresh when the file changed outside, history starts anew;
    // the scene before it still reads.
    assert_eq!(
        ComponentScene::read_json(written(&before).as_slice()).unwrap(),
        before
    );
    let _ = frame;
}

#[test]
fn a_child_and_its_own_prefab_can_change_in_one_step() {
    // Both the house and the sign on it come from a prefab that changes.
    let mut library = project();
    let mut session = town(&library);
    let door = find(&session, "one", "Frame/Door");
    let sign = library.resolve("sign").unwrap();
    session
        .place_prefab(
            session.revision(),
            "sign".into(),
            sign.hash,
            &sign.source,
            "notice",
            Transform::default(),
            Some(door),
        )
        .unwrap();
    change(&mut library, "sign", |draft| {
        add(draft, "sign", "nail", json!([]))
    });
    change(&mut library, "house", |draft| drop_object(draft, "door"));
    let resolved = library.resolve_many(["house", "sign"]);
    session
        .refresh_resolved_prefabs(|asset| {
            let resolved = resolved[asset].as_ref().unwrap();
            Some((resolved.hash.as_str(), &resolved.source))
        })
        .unwrap();
    let frame = find(&session, "one", "Frame");
    assert_eq!(object(&session, "notice").parent.as_ref(), Some(&frame));
    assert_eq!(
        object(&session, "notice").transform.translation,
        [0., 1., 0.]
    );
    child(&session, "notice", "nail");
    assert_eq!(session.history_position().0, 4);
}

#[test]
fn what_names_an_added_child_still_does_after_a_refresh() {
    let mut library = project();
    let mut session = town(&library);
    let door = find(&session, "one", "Frame/Door");
    let camera = json!([{"id": "eye-camera", "enabled": true, "type": "camera",
        "view": {"type": "transform_perspective", "vertical_fov_degrees": 50.0}}]);
    add(
        &mut session,
        &door,
        "lantern",
        json!([body("lantern-body")]),
    );
    add(&mut session, &door, "eye", camera);
    for (id, components) in [
        (
            "rope",
            json!([body("rope-body"), {"id": "rope-joint", "enabled": true, "type": "joint",
            "connected_body": "lantern"}]),
        ),
        ("asker", json!([script("asker", "light", "lantern")])),
        (
            "room",
            json!([{"id": "room-area", "enabled": true, "type": "camera_area",
            "camera": "eye-camera", "target": "lantern"}]),
        ),
        (
            "show",
            json!([{"id": "show-timeline", "enabled": true, "type": "timeline",
            "duration": 2.0, "tracks": [track("lantern")]}]),
        ),
    ] {
        let object = node(id, id, None, components);
        session.put_object(session.revision(), object).unwrap();
    }
    let names = |session: &ComponentSession| {
        ["rope", "asker", "room", "show"].map(|id| object(session, id).clone())
    };
    let before = names(&session);
    change(&mut library, "house", |draft| {
        drop_object(draft, "door");
        add(draft, "house", "porch", json!([]));
    });
    assert_eq!(refresh(&mut session, &library, "house").unwrap().len(), 2);
    assert_eq!(names(&session), before);
    session.scene().validate().unwrap();
    for id in ["lantern", "eye"] {
        assert_eq!(has(session.scene(), id), 1);
    }
}

#[test]
fn variants_and_prefabs_inside_prefabs_keep_both_lists() {
    let mut library = project();
    // Blue adds a lantern to the Door and drops the Lamp; Navy, a variant
    // of Blue, drops the Handle and hangs a Sign on the lantern.
    change(&mut library, "blue", |draft| {
        let door = find(draft, "blue", "Frame/Door");
        let lamp = find(draft, "blue", "Lamp");
        step(draft, |s| add(s, &door, "lantern", json!([])));
        draft.remove_subtree(draft.revision(), &lamp).unwrap();
    });
    let base = file(&library, "blue");
    assert_eq!(base.variant_base(), Some("house"));
    let link = &base.scene().prefabs["blue"];
    assert_eq!(
        (link.added_objects.len(), link.removed_objects.len()),
        (1, 1)
    );
    // Navy was saved before, so it takes Blue's changes up first.
    let resolved = library.resolve("navy").unwrap();
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    let (navy, _) = library
        .refresh_links("navy", file(&library, "navy"))
        .unwrap();
    insert(&mut library, "navy", &navy);
    let sign = library.resolve("sign").unwrap();
    change(&mut library, "navy", |draft| {
        let handle = find(draft, "navy", "Frame/Door/Handle");
        let lantern = find(draft, "navy", "Frame/Door/lantern");
        remove(draft, &handle);
        draft
            .place_prefab(
                draft.revision(),
                "sign".into(),
                sign.hash,
                &sign.source,
                "notice",
                Transform::default(),
                Some(lantern),
            )
            .unwrap();
    });
    let flat = library.resolve("navy").unwrap();
    assert!(flat.warnings.is_empty(), "{:?}", flat.warnings);
    let scene = flat.source.scene();
    for (name, count) in [("Door", 1), ("Handle", 0), ("Lamp", 0), ("Board", 1)] {
        assert_eq!(has(scene, name), count, "{name}");
    }

    // Three deep: a House in a Row in a Street, each with changes of its
    // own, and a change of the House still arrives.
    change(&mut library, "row", |draft| {
        let frame = find(draft, "row", "House/Frame");
        add(draft, &frame, "bell", json!([]));
        let handle = find(draft, "row", "House/Frame/Door/Handle");
        remove(draft, &handle);
    });
    let (street, _) = library
        .refresh_links("street", file(&library, "street"))
        .unwrap();
    insert(&mut library, "street", &street);
    change(&mut library, "street", |draft| {
        let bell = find(draft, "street", "row/House/Frame/bell");
        add(draft, &bell, "rope", json!([]));
        let lamp = find(draft, "street", "row/House/Lamp");
        remove(draft, &lamp);
    });
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, &library, "street", "main");
    let rope = find(&session, "main", "row/House/Frame/bell/rope");
    add(&mut session, &rope, "knot", json!([]));
    let door = find(&session, "main", "row/House/Frame/Door");
    remove(&mut session, &door);
    change(&mut library, "house", |draft| {
        add(draft, "frame", "hinge", json!([]));
        edit(draft, "frame", |frame| frame.transform.translation[0] = 7.);
    });
    let said = refresh(&mut session, &library, "street").unwrap();
    assert!(said.is_empty(), "{said:?}");
    let scene = session.scene();
    for (name, count) in [
        ("hinge", 1),
        ("rope", 1),
        ("knot", 1),
        ("Lamp", 0),
        ("Door", 0),
        ("Handle", 0),
    ] {
        assert_eq!(has(scene, name), count, "{name}");
    }
    assert_eq!(object(&session, "knot").parent.as_ref(), Some(&rope));
}

#[test]
fn a_missing_or_broken_inner_prefab_keeps_the_children() {
    let mut library = project();
    change(&mut library, "row", |draft| {
        let frame = find(draft, "row", "House/Frame");
        add(draft, &frame, "bell", json!([]));
        let lamp = find(draft, "row", "House/Lamp");
        remove(draft, &lamp);
    });
    let mut gone = library.clone();
    gone.remove("house");
    let resolved = gone.resolve("row").unwrap();
    assert_eq!(resolved.warnings.len(), 1);
    assert_eq!(has(resolved.source.scene(), "bell"), 1);
    assert_eq!(has(resolved.source.scene(), "Lamp"), 0);
    library.insert("house", "Assets/house.prefab", Arc::from(&b"{}"[..]));
    assert!(library.resolve("row").is_err());
}

#[test]
fn nesting_under_an_instance_keeps_the_depth_and_cycle_rules() {
    let mut library = project();
    // The Row holds a House; a House holding a Row would hold itself.
    assert!(library.check_nesting("house", "row").is_err());
    let row = library.resolve("row").unwrap();
    let mut draft = ComponentSession::prefab_draft(file(&library, "house"));
    draft
        .place_prefab(
            draft.revision(),
            "row".into(),
            row.hash,
            &row.source,
            "loop",
            Transform::default(),
            Some("frame".into()),
        )
        .unwrap();
    let looped = bytes(&saved(draft));
    assert!(library.check_save("house", looped).is_err());
    let mut inner = "house".to_owned();
    for depth in 0..8 {
        let name = format!("deep-{depth}");
        let source = hold(&library, &name, &inner, &format!("{name}-in"));
        insert(&mut library, &name, &source);
        inner = name;
    }
    assert!(library.resolve("deep-7").is_ok());
    assert!(library.check_nesting("row", "deep-7").is_err());
}

/// Apply `property` at `level` and return the library after it.
fn apply(
    session: &mut ComponentSession,
    library: &PrefabLibrary,
    object: &str,
    property: &PrefabProperty,
    level: &str,
) -> Result<PrefabLibrary, SceneError> {
    let mut after = library.clone();
    session.apply_prefab_override_at(
        session.revision(),
        (object, property),
        level,
        library,
        |edit: &PrefabFileEdit| {
            after.insert(&*edit.asset, &*edit.path_hint, edit.after.clone().unwrap());
            Ok(())
        },
    )?;
    Ok(after)
}

fn levels(
    session: &ComponentSession,
    library: &PrefabLibrary,
    object: &str,
    property: &PrefabProperty,
) -> Vec<String> {
    session
        .prefab_apply_levels(library, object, property)
        .into_iter()
        .map(|level| level.asset)
        .collect()
}

/// Undo and Redo of an Apply write the file back and forth.
fn history(session: &mut ComponentSession, before: &ComponentScene, files: usize) {
    let after = session.scene().clone();
    for (undo, scene) in [(true, before), (false, &after)] {
        let mut edits = 0;
        session
            .move_history(session.revision(), undo, |edit| {
                edits += 1;
                Ok(edit.path_hint.clone())
            })
            .unwrap();
        assert_eq!(edits, files);
        assert_eq!(session.scene(), scene);
    }
}

#[test]
fn apply_moves_an_added_child_into_the_prefab_and_every_copy_gets_it() {
    let library = project();
    let mut session = town(&library);
    let door = find(&session, "one", "Frame/Door");
    let materials = session.scene().materials.len();
    let oak = crate::OpaqueMaterial {
        name: Some("Oak".into()),
        ..Default::default()
    };
    add(
        &mut session,
        &door,
        "lantern",
        json!([mesh("lantern-mesh"), script("lantern", "door", &door)]),
    );
    session
        .set_material(
            session.revision(),
            "oak",
            oak,
            Some(("lantern", "lantern-mesh")),
        )
        .unwrap();
    // The child holds a Sign, whose Board has a change of its own.
    let sign = library.resolve("sign").unwrap();
    session
        .place_prefab(
            session.revision(),
            "sign".into(),
            sign.hash,
            &sign.source,
            "notice",
            Transform::default(),
            Some("lantern".into()),
        )
        .unwrap();
    let board = find(&session, "notice", "Board");
    edit(&mut session, &board, |board| {
        super::super::prefab_swap::tests::set_tint(board, [1., 0., 0., 1.])
    });
    let before = session.scene().clone();
    let property = PrefabProperty::AddedObject("lantern".into());
    assert_eq!(levels(&session, &library, &door, &property), ["house"]);
    let after = apply(&mut session, &library, &door, &property, "house").unwrap();

    // This instance keeps every ID and value; the link is all that changed.
    for id in ["lantern", "notice", &board] {
        let was = before.objects.iter().find(|o| o.id == *id).unwrap();
        let now = object(&session, id);
        assert_eq!((&was.parent, &was.name), (&now.parent, &now.name));
        assert_eq!(was.transform, now.transform);
    }
    assert!(added(&session, "one").is_empty());
    assert!(!session.scene().prefabs.contains_key("notice"));
    assert_eq!(session.scene().prefabs["one"].parts.len(), 8);
    assert!(session.scene().materials.len() > materials);
    let copy = find(&session, "two", "Frame/Door/lantern");
    let two_door = find(&session, "two", "Frame/Door");
    let Component::Script { binding, .. } = &object(&session, &copy).components[1].kind else {
        panic!("a Script")
    };
    assert_eq!(
        binding.properties["door"],
        PropertyValue::ObjectRef(Some(two_door))
    );
    let copied = find(&session, "two", "Frame/Door/lantern/Sign/Board");
    assert_eq!(tint(object(&session, &copied)), [1., 0., 0., 1.]);
    let house = file(&after, "house");
    assert_eq!(house.scene().prefabs["notice"].asset, "sign");
    history(&mut session, &before, 1);

    // It is the prefab's own now: a refresh from the file changes nothing.
    let resolved = after.resolve("house").unwrap();
    assert_eq!(session.scene().prefabs["one"].source_hash, resolved.hash);
}

#[test]
fn apply_removes_the_object_in_the_prefab_and_every_copy_follows() {
    let library = project();
    let mut session = town(&library);
    let door = find(&session, "one", "Frame/Door");
    let two_door = find(&session, "two", "Frame/Door");
    add(&mut session, &two_door, "wreath", json!([]));
    remove(&mut session, &door);
    let before = session.scene().clone();
    let property = PrefabProperty::RemovedObject("door".into());
    let after = apply(&mut session, &library, "one", &property, "house").unwrap();
    assert_eq!(has(file(&after, "house").scene(), "Door"), 0);
    assert_eq!(has(session.scene(), "Door"), 0);
    assert!(removed(&session, "one").is_empty());
    let frame = find(&session, "two", "Frame");
    assert_eq!(object(&session, "wreath").parent.as_ref(), Some(&frame));
    assert_eq!(session.take_prefab_drops().len(), 1);
    history(&mut session, &before, 1);

    // Another copy changed the object: Apply is refused and names it.
    let mut session = town(&library);
    let (one, two) = (find(&session, "one", "Lamp"), find(&session, "two", "Lamp"));
    edit(&mut session, &two, |lamp| {
        lamp.transform.translation[1] = 9.
    });
    remove(&mut session, &one);
    let before = session.scene().clone();
    let property = PrefabProperty::RemovedObject("lamp".into());
    let text = refusal(apply(&mut session, &library, "one", &property, "house"));
    assert!(text.ends_with("overrides: Lamp."), "{text}");
    assert_eq!(session.scene(), &before);
}

#[test]
fn a_child_applies_to_any_prefab_its_parent_comes_through() {
    let library = project();
    for level in ["house", "row", "street"] {
        let mut session = ComponentSession::new(empty()).unwrap();
        for (asset, id) in [("street", "main"), ("row", "side"), ("house", "home")] {
            place(&mut session, &library, asset, id);
        }
        let frame = find(&session, "main", "row/House/Frame");
        let lamp = find(&session, "main", "row/House/Lamp");
        add(&mut session, &frame, "bell", json!([mesh("bell-mesh")]));
        remove(&mut session, &lamp);
        let before = session.scene().clone();
        let bell = PrefabProperty::AddedObject("bell".into());
        assert_eq!(
            levels(&session, &library, &frame, &bell),
            ["house", "row", "street"]
        );
        let after = apply(&mut session, &library, &frame, &bell, level).unwrap();
        let reach = |level: &str| match level {
            "house" => 3,
            "row" => 2,
            _ => 1,
        };
        assert_eq!(has(session.scene(), "bell"), reach(level), "{level}");
        assert_eq!(object(&session, "bell").parent.as_ref(), Some(&frame));
        history(&mut session, &before, 1);
        // An outer prefab's own file holds it as an added child of the
        // instance inside.
        if level == "row" {
            let row = file(&after, "row");
            assert_eq!(row.scene().prefabs["row-house"].added_objects.len(), 1);
        }

        let source = session.scene().prefabs["main"]
            .removed_objects
            .keys()
            .next()
            .unwrap()
            .clone();
        let gone = PrefabProperty::RemovedObject(source);
        assert_eq!(levels(&session, &after, "main", &gone).len(), 3);
        apply(&mut session, &after, "main", &gone, level).unwrap();
        assert_eq!(has(session.scene(), "Lamp"), 3 - reach(level), "{level}");
        assert!(removed(&session, "main").is_empty());
    }
}

#[test]
fn a_child_applies_to_a_variant_or_through_it_to_the_base() {
    let library = project();
    for (level, copies) in [("blue", 1), ("house", 2)] {
        let mut session = ComponentSession::new(empty()).unwrap();
        place(&mut session, &library, "blue", "main");
        place(&mut session, &library, "house", "home");
        add(&mut session, "main", "bell", json!([]));
        let bell = PrefabProperty::AddedObject("bell".into());
        assert_eq!(levels(&session, &library, "main", &bell), ["house", "blue"]);
        apply(&mut session, &library, "main", &bell, level).unwrap();
        assert_eq!(has(session.scene(), "bell"), copies, "{level}");
    }
}

#[test]
fn a_child_that_names_something_outside_cannot_be_applied() {
    let library = project();
    let mut session = town(&library);
    add(
        &mut session,
        "one",
        "bell",
        json!([script("bell", "other", "two")]),
    );
    let before = session.scene().clone();
    let property = PrefabProperty::AddedObject("bell".into());
    assert!(levels(&session, &library, "one", &property).is_empty());
    let text = refusal(apply(&mut session, &library, "one", &property, "house"));
    assert_eq!(
        text,
        "bell names an object outside the prefab, so it can't be applied."
    );
    assert_eq!(session.scene(), &before);
}

#[test]
fn unpack_keeps_the_scene_and_a_new_prefab_takes_the_children() {
    let library = project();
    let mut session = town(&library);
    let door = find(&session, "one", "Frame/Door");
    let lamp = find(&session, "one", "Lamp");
    add(&mut session, &door, "lantern", json!([]));
    remove(&mut session, &lamp);
    // An added child saved as a prefab is a linked child of the instance.
    let source = PrefabSource::from_selection(session.scene(), "lantern").unwrap();
    let mut copy = session.detached_copy();
    copy.link_prefab_with(
        copy.revision(),
        "lantern-file".into(),
        "Assets/Lantern.prefab".into(),
        &source,
        &library,
        |_| Ok(()),
    )
    .unwrap();
    assert_eq!(added(&copy, "one"), ["lantern"]);
    assert_eq!(copy.scene().prefabs["lantern"].asset, "lantern-file");
    let objects = session.scene().objects.clone();
    let hash = library.resolve("house").unwrap().hash;
    step(&mut session, |s| {
        s.unpack_prefab(s.revision(), "one", "house", &hash)
            .unwrap()
    });
    assert_eq!(session.scene().objects, objects);
    // The unpacked branch, or a parent of an instance, saves as a prefab.
    session
        .group_selection(session.revision(), "block", "Block", &["one", "two"])
        .unwrap();
    let two_frame = find(&session, "two", "Frame");
    add(&mut session, &two_frame, "bell", json!([]));
    let source = PrefabSource::from_selection(session.scene(), "block").unwrap();
    assert_eq!(source.scene().prefabs["two"].added_objects.len(), 1);
    session
        .link_prefab_with(
            session.revision(),
            "block".into(),
            "Assets/block.prefab".into(),
            &source,
            &library,
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(session.scene().prefabs.len(), 1);
    assert_eq!(object(&session, "bell").parent.as_ref(), Some(&two_frame));
}

#[test]
fn change_prefab_keeps_children_and_pairs_removals_or_lists_them() {
    let mut library = project();
    let shed = prefab(vec![
        node("shed", "Shed", None, json!([])),
        at(
            node("shed-frame", "Frame", Some("shed"), json!([])),
            [1., 0., 0.],
        ),
        node("shed-lamp", "Lamp", Some("shed"), json!([])),
        node("shed-handle", "Handle", Some("shed"), json!([])),
    ]);
    insert(&mut library, "shed", &shed);
    let mut session = town(&library);
    let frame = find(&session, "one", "Frame");
    let door = find(&session, "one", "Frame/Door");
    add(&mut session, &frame, "bell", json!([]));
    add(&mut session, &door, "wreath", json!([]));
    let lamp = find(&session, "one", "Lamp");
    let handle = find(&session, "one", "Frame/Door/Handle");
    remove(&mut session, &lamp);
    remove(&mut session, &handle);
    let before = session.scene().clone();
    let plan = session
        .plan_prefab_change(&["one"], "shed", None, &library)
        .unwrap();
    assert_eq!(session.scene(), &before);
    // The Handle is somewhere else in the Shed, so its removal is dropped.
    let said: Vec<_> = plan
        .dropped
        .iter()
        .map(|item| (item.name.as_str(), &item.change))
        .collect();
    assert_eq!(
        said,
        [
            (
                "House",
                &PrefabDropChange::Override(PrefabProperty::RemovedObject("handle".into()))
            ),
            ("wreath", &PrefabDropChange::MovedChild("Frame".into())),
        ]
    );
    step(&mut session, |s| s.change_prefab(plan).unwrap());
    assert_eq!(removed(&session, "one"), ["shed-lamp"]);
    assert_eq!(added(&session, "one"), ["bell", "wreath"]);
    for id in ["bell", "wreath"] {
        assert_eq!(object(&session, id).parent.as_ref(), Some(&frame));
    }
    assert_eq!(
        object(&session, "wreath").transform.translation,
        [1., 3., 3.]
    );
    assert_eq!(has(session.scene(), "Lamp"), 1, "only the other house's");

    // Back again, the lamp is still removed and has its old ID in reserve.
    let plan = session
        .plan_prefab_change(&["one"], "house", None, &library)
        .unwrap();
    session.change_prefab(plan).unwrap();
    let link = &session.scene().prefabs["one"];
    assert_eq!(link.removed_objects["lamp"]["lamp"].object, lamp);
}

#[test]
fn a_build_has_the_added_children_and_not_the_removed_parts() {
    let mut library = project();
    let mut session = town(&library);
    let frame = find(&session, "one", "Frame");
    let door = find(&session, "one", "Frame/Door");
    add(&mut session, &frame, "lantern", json!([]));
    remove(&mut session, &door);
    // The file on disk is newer than the scene.
    change(&mut library, "house", |draft| {
        add(draft, "house", "porch", json!([]))
    });
    let folder = tempfile::tempdir().unwrap();
    session.save(folder.path().join("scene.json")).unwrap();
    let resolved = library.resolve("house").unwrap();
    let cooked = session
        .saved_pin()
        .unwrap()
        .materialize_prefabs(|_| Some((resolved.hash.as_str(), &resolved.source)))
        .unwrap();
    assert!(cooked.prefabs.is_empty());
    for (name, count) in [("lantern", 1), ("Door", 1), ("porch", 2)] {
        assert_eq!(has(&cooked, name), count, "{name}");
    }
}

#[test]
fn a_list_edited_by_hand_that_makes_no_sense_is_refused_with_a_reason() {
    let library = project();
    let mut session = town(&library);
    let frame = find(&session, "one", "Frame");
    let door = find(&session, "one", "Frame/Door");
    add(&mut session, &frame, "lantern", json!([]));
    add(&mut session, "lantern", "flame", json!([]));
    remove(&mut session, &door);
    let good: Value = serde_json::from_slice(&written(session.scene())).unwrap();
    let read = |change: &dyn Fn(&mut Value)| {
        let mut document = good.clone();
        change(&mut document["scene"]["prefabs"]["one"]);
        ComponentScene::read_json(document.to_string().as_bytes())
            .map_err(|error| error.to_string())
    };
    let ids = json!({"object": "x"});
    for (what, change) in [
        (
            "which is not in the scene",
            &(|link: &mut Value| link["added_objects"] = json!(["lantern", "nobody"]))
                as &dyn Fn(&mut Value),
        ),
        ("one of the prefab's parts", &|link| {
            link["added_objects"] = json!(["lantern", frame])
        }),
        ("whose parent is not a part", &|link| {
            link["added_objects"] = json!(["lantern", "flame"])
        }),
        ("whose parent is not a part", &|link| {
            link["added_objects"] = json!(["lantern", "two"])
        }),
        ("lantern is under the prefab instance House", &|link| {
            link["added_objects"] = json!([])
        }),
        ("the prefab's root, which stays", &|link| {
            link["removed_objects"]["house"] = json!({})
        }),
        ("which is still in parts", &|link| {
            link["removed_objects"]["lamp"] = json!({})
        }),
        ("which is still in parts", &|link| {
            link["removed_objects"]["door"]["lamp"] = ids.clone()
        }),
        ("which is listed twice", &|link| {
            link["removed_objects"]["other"] = json!({"door": ids.clone()})
        }),
        ("unknown field", &|link| link["removed_parts"] = json!({})),
    ] {
        let text = read(change).unwrap_err();
        assert!(text.contains(what), "{what}: {text}");
    }
    // Said twice is said once, and the IDs can be left out: Revert then
    // gives the object the ID a placed copy gets.
    let twice = read(&|link| {
        link["added_objects"] = json!(["lantern", "lantern"]);
        link["removed_objects"] = json!({"door": {}});
    })
    .unwrap();
    let source = library.resolve("house").unwrap();
    let mut session = ComponentSession::new(twice).unwrap();
    session
        .revert_prefab_override(
            0,
            "one",
            "one",
            &PrefabProperty::RemovedObject("door".into()),
            &source.source,
            &source.hash,
        )
        .unwrap();
    assert_eq!(find(&session, "one", "Frame/Door"), door);
}

#[test]
fn an_id_taken_since_the_removal_is_not_given_out_again() {
    let library = project();
    let mut session = town(&library);
    let lamp = find(&session, "one", "Lamp");
    remove(&mut session, &lamp);
    let thief = node(&lamp, "Thief", None, json!([]));
    session.put_object(session.revision(), thief).unwrap();
    let source = library.resolve("house").unwrap();
    session
        .revert_prefab_override(
            session.revision(),
            "one",
            "one",
            &PrefabProperty::RemovedObject("lamp".into()),
            &source.source,
            &source.hash,
        )
        .unwrap();
    assert_ne!(find(&session, "one", "Lamp"), lamp);
    assert_eq!(object(&session, &lamp).name, "Thief");
}

/// `cargo test -p rot-scene refresh_200 -- --ignored --nocapture`
#[test]
#[ignore = "prints the cost of refreshing 200 instances"]
fn refresh_200_instances() {
    let library = project();
    let mut newer = library.clone();
    change(&mut newer, "house", |draft| {
        add(draft, "house", "porch", json!([]))
    });
    let resolved = newer.resolve("house").unwrap();
    for changed in [false, true] {
        let mut session = ComponentSession::new(empty()).unwrap();
        for index in 0..200 {
            place(&mut session, &library, "house", &format!("house-{index}"));
        }
        if changed {
            for index in 0..200 {
                let root = format!("house-{index}");
                let frame = find(&session, &root, "Frame");
                add(&mut session, &frame, &format!("lantern-{index}"), json!([]));
                let door = find(&session, &root, "Frame/Door");
                remove(&mut session, &door);
            }
        }
        let scene = session.scene().clone();
        let mut best = [f64::MAX; 3];
        for _ in 0..15 {
            let start = std::time::Instant::now();
            scene.validate().unwrap();
            best[0] = best[0].min(start.elapsed().as_secs_f64());
            let mut session = ComponentSession::new(scene.clone()).unwrap();
            let start = std::time::Instant::now();
            session
                .refresh_prefab(0, "house", &resolved.hash, &resolved.source)
                .unwrap();
            best[1] = best[1].min(start.elapsed().as_secs_f64());
            let mut moved = object(&session, "house-7").clone();
            moved.transform.translation[0] += 1.;
            let start = std::time::Instant::now();
            session.put_object(session.revision(), moved).unwrap();
            best[2] = best[2].min(start.elapsed().as_secs_f64());
        }
        println!(
            "children {changed}: {} objects; validate {:.2} ms, refresh {:.2} ms, one edit {:.2} ms",
            scene.objects.len(),
            best[0] * 1e3,
            best[1] * 1e3,
            best[2] * 1e3
        );
    }
}

/// A 2D character placed twice: each has bones of its own, a bone removed
/// from one hands its points on there alone, and a change of the prefab
/// still arrives.
#[test]
fn a_bone_removed_from_a_placed_character_hands_its_points_on() {
    let identity = json!([1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1.]);
    let mut library = PrefabLibrary::default();
    let scout = prefab(vec![
        node(
            "scout",
            "Scout",
            None,
            json!([{"id": "scout-sprite", "enabled": true, "type": "sprite_renderer",
                "rig": "scout-rig"},
                {"id": "scout-skin", "enabled": true, "type": "skin", "joints": ["arm", "hand"],
                "inverse_bind_matrices": [identity, identity]}]),
        ),
        node("arm", "Arm", Some("scout"), json!([])),
        node("hand", "Hand", Some("arm"), json!([])),
    ]);
    insert(&mut library, "scout", &scout);
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, &library, "scout", "one");
    place(&mut session, &library, "scout", "two");
    let joints = |session: &ComponentSession, root: &str| {
        let Component::Skin { joints, .. } = &object(session, root).components[1].kind else {
            panic!("a skin")
        };
        joints.clone()
    };
    let [arm, hand] = ["Arm", "Arm/Hand"].map(|path| find(&session, "one", path));
    let other = ["Arm", "Arm/Hand"].map(|path| find(&session, "two", path));
    assert_eq!(joints(&session, "one"), [arm.clone(), hand.clone()]);
    assert_eq!(joints(&session, "two"), other);
    let before = session.scene().clone();
    remove(&mut session, &hand);
    assert_eq!(joints(&session, "one"), [arm.clone(), arm.clone()]);
    assert_eq!(joints(&session, "two"), other);
    session.undo(session.revision()).unwrap();
    assert_eq!(session.scene(), &before);
    session.redo(session.revision()).unwrap();

    change(&mut library, "scout", |draft| {
        edit(draft, "arm", |arm| arm.transform.rotation[2] = 0.5);
    });
    refresh(&mut session, &library, "scout").unwrap();
    for root in ["one", "two"] {
        let arm = find(&session, root, "Arm");
        assert_eq!(object(&session, &arm).transform.rotation[2], 0.5);
    }
    assert_eq!(joints(&session, "one"), [arm.clone(), arm]);
    assert_eq!(joints(&session, "two"), other);
}

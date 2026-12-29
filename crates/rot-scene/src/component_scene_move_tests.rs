use super::super::prefab_swap::tests::{
    bytes, child, empty, mesh, node, object, place, prefab, written,
};
use super::super::PrefabLibrary;
use super::*;
use serde_json::{json, Value};

fn script(id: &str, owner: &str, targets: &[(&str, &str)]) -> Value {
    let properties: serde_json::Map<String, Value> = targets
        .iter()
        .map(|(name, id)| ((*name).into(), json!({"type": "object_ref", "value": id})))
        .collect();
    json!({"id": id, "enabled": true, "type": "script", "source_kind": "asset",
        "binding": {"object_id": owner, "source_id": "greeter", "enabled": true,
            "properties": properties}})
}

fn at(mut object: ObjectNode, x: f32, turn: f32, scale: f32) -> ObjectNode {
    object.transform.translation = [x, 1.0, -2.0];
    object.transform.rotation = [0.0, turn, 0.0];
    object.transform.scale = [scale; 3];
    object
}

fn session(objects: Vec<ObjectNode>) -> ComponentSession {
    let mut scene = empty();
    scene.objects = objects;
    ComponentSession::new(scene).unwrap()
}

fn labels() -> [String; 2] {
    ["Move there".into(), "Move here".into()]
}

fn move_all(from: &mut ComponentSession, to: &mut ComponentSession, ids: &[&str]) -> Vec<String> {
    let plan = plan_scene_move(from, to, ids, &|_| false).unwrap();
    let roots = plan.roots.clone();
    plan.make(from, to, labels()).unwrap();
    roots
}

fn refusal(from: &ComponentSession, to: &ComponentSession, ids: &[&str]) -> String {
    match plan_scene_move(from, to, ids, &|_| false) {
        Err(SceneError::Invalid(message)) => message,
        Err(error) => panic!("{error}"),
        Ok(_) => panic!("accepted"),
    }
}

fn world(session: &ComponentSession, id: &str) -> glam::DMat4 {
    let index = session.object_index(id).unwrap();
    session.scene().world_matrices().unwrap()[index]
}

/// A Yard turned and scaled, holding a Gate with a Latch and a Bell.
fn town() -> ComponentSession {
    let mut gate = at(
        node(
            "gate",
            "Gate",
            Some("yard"),
            json!([
                mesh("gate-mesh"),
                script("gate-script", "gate", &[("latch", "latch"), ("owner", "keeper")]),
                {"id": "gate-timeline", "enabled": true, "type": "timeline", "duration": 2.0,
                 "tracks": [track("latch"), track("keeper")]}
            ]),
        ),
        3.0,
        30.0,
        0.5,
    );
    gate.tags = vec!["Door".into()];
    gate.layer = 5;
    session(vec![
        at(node("yard", "Yard", None, json!([])), 4.0, 75.0, 2.0),
        gate,
        at(
            node("latch", "Latch", Some("gate"), json!([mesh("latch-mesh")])),
            1.0,
            10.0,
            3.0,
        ),
        node(
            "keeper",
            "Keeper",
            None,
            json!([script(
                "keeper-script",
                "keeper",
                &[("gate", "gate"), ("home", "yard")]
            )]),
        ),
        node("bell", "Bell", None, json!([])),
    ])
}

fn track(target: &str) -> Value {
    json!({"target": target, "keys": [{"time": 0.0, "translation": [0.0, 1.0, 0.0],
        "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0], "ease": "linear"}]})
}

#[test]
fn a_move_keeps_the_place_and_what_is_inside_and_empties_what_would_cross() {
    let mut from = town();
    // The other scene has a Gate and a Latch of its own under the same IDs.
    let mut to = session(vec![
        node("gate", "Other gate", None, json!([mesh("gate-mesh")])),
        node("latch", "Other latch", Some("gate"), json!([])),
    ]);
    let before = [written(from.scene()), written(to.scene())];
    let place = [world(&from, "gate"), world(&from, "latch")];

    let plan = plan_scene_move(&from, &to, &["gate", "latch"], &|_| false).unwrap();
    let field = |object: &str, component: &str, field: &str, moves| Crossing::Field {
        object: object.into(),
        component: component.into(),
        field: field.into(),
        moves,
    };
    assert_eq!(
        plan.crossing,
        [
            field("Gate", "gate-script", "owner", true),
            field("Gate", "gate-timeline", "", true),
            field("Keeper", "keeper-script", "gate", false),
        ]
    );
    assert_eq!(plan.objects, 2);
    // Planning changes nothing.
    assert_eq!([written(from.scene()), written(to.scene())], before);
    let roots = plan.roots.clone();
    plan.make(&mut from, &mut to, labels()).unwrap();

    let [root] = roots.as_slice() else {
        panic!("{roots:?}");
    };
    assert_ne!(root, "gate");
    let gate = object(&to, root).clone();
    let latch = child(&to, root, "Latch").clone();
    assert_eq!(gate.name, "Gate");
    assert_eq!((gate.tags.clone(), gate.layer), (vec!["Door".into()], 5));
    assert_eq!(gate.parent, None);
    assert!(close(world(&to, root), place[0]));
    assert!(close(world(&to, &latch.id), place[1]));
    let text = serde_json::to_value(&gate).unwrap();
    let parts = text["components"].as_array().unwrap();
    let properties = &parts[1]["binding"]["properties"];
    assert_eq!(properties["latch"]["value"], json!(latch.id));
    assert_eq!(properties["owner"]["value"], json!(null));
    assert_eq!(parts[1]["binding"]["object_id"], json!(root));
    let tracks = parts[2]["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["target"], json!(latch.id));
    assert_eq!(object(&to, "gate").name, "Other gate");

    assert!(from.scene().objects.iter().all(|item| item.id != "gate"));
    let keeper = serde_json::to_value(object(&from, "keeper")).unwrap();
    let properties = &keeper["components"][0]["binding"]["properties"];
    assert_eq!(properties["gate"]["value"], json!(null));
    assert_eq!(properties["home"]["value"], json!("yard"));

    // One step in each, back and forth, to the byte.
    let after = [written(from.scene()), written(to.scene())];
    assert_eq!(from.history_label(true), Some("Move there"));
    assert_eq!(to.history_label(true), Some("Move here"));
    step_scene_move(&mut from, &mut to, true).unwrap();
    assert_eq!([written(from.scene()), written(to.scene())], before);
    step_scene_move(&mut to, &mut from, false).unwrap();
    assert_eq!([written(from.scene()), written(to.scene())], after);
}

#[test]
fn ids_change_only_where_they_are_taken() {
    let mut from = town();
    let mut to = session(vec![node("latch", "Other latch", None, json!([]))]);
    let roots = move_all(&mut from, &mut to, &["gate"]);
    assert_eq!(roots, ["gate"]);
    assert_eq!(object(&to, "gate").components[0].id, "gate-mesh");
    assert_ne!(child(&to, "gate", "Latch").id, "latch");
    // And back: the scene it left has room for every ID.
    let roots = move_all(&mut to, &mut from, &["gate"]);
    assert_eq!(roots, ["gate"]);
    assert_eq!(object(&from, "gate").name, "Gate");
    assert_eq!(to.scene().objects.len(), 1);
}

#[test]
fn undo_runs_in_both_scenes_or_in_neither() {
    let mut from = town();
    let mut to = session(vec![node("tree", "Tree", None, json!([]))]);
    move_all(&mut from, &mut to, &["gate"]);
    let id = from.pending_move(true).unwrap();
    assert_eq!(to.pending_move(true), Some(id));
    // Neither scene takes its half back by itself.
    for session in [&mut from, &mut to] {
        let revision = session.revision();
        assert!(session.undo(revision).is_err());
        assert_eq!(session.revision(), revision);
        assert!(!session.squash_history_since(0, "Joined", super::super::HistoryOrigin::Editor));
    }
    // An edit after the move in one scene stands in the way in both.
    let mut tree = object(&to, "tree").clone();
    tree.name = "Oak".into();
    to.put_object(to.revision(), tree).unwrap();
    assert_eq!(to.move_step(id), Some(MoveStep::Buried));
    assert_eq!(from.move_step(id), Some(MoveStep::NextUndo));
    let now = [written(from.scene()), written(to.scene())];
    assert!(step_scene_move(&mut from, &mut to, true).is_err());
    assert_eq!([written(from.scene()), written(to.scene())], now);
    to.undo(to.revision()).unwrap();
    step_scene_move(&mut from, &mut to, true).unwrap();
    // Undone, an edit in one scene drops its Redo: the other cannot redo.
    let mut tree = object(&to, "tree").clone();
    tree.name = "Elm".into();
    to.put_object(to.revision(), tree).unwrap();
    assert_eq!(to.move_step(id), None);
    assert!(from.redo(from.revision()).is_err());
    assert!(step_scene_move(&mut from, &mut to, false).is_err());
}

#[test]
fn a_scene_takes_its_half_back_alone_only_when_the_other_file_is_as_before() {
    let folder = tempfile::tempdir().unwrap();
    let mut from = town();
    let mut to = session(vec![node("tree", "Tree", None, json!([]))]);
    from.save(folder.path().join("from.json")).unwrap();
    to.save(folder.path().join("to.json")).unwrap();
    move_all(&mut from, &mut to, &["gate"]);
    let id = from.pending_move(true).unwrap();
    assert_eq!(to.saved_moves(), [(id, false)]);
    assert_eq!(to.unsaved_moves(), [id]);
    to.save(folder.path().join("to.json")).unwrap();
    assert_eq!(to.saved_moves(), [(id, true)]);
    assert!(to.unsaved_moves().is_empty());
    from.end_move(id, false);
    assert!(from.undo(from.revision()).is_err());
    from.end_move(id, true);
    assert_eq!(from.pending_move(true), None);
    from.undo(from.revision()).unwrap();
    assert_eq!(object(&from, "gate").name, "Gate");
    // Its Redo would take the objects out of every scene.
    assert!(from.redo(from.revision()).is_err());
    assert_eq!(object(&from, "gate").name, "Gate");
}

/// A changed prefab ends the Undo steps of a scene that uses it. Whether the
/// scene's file has the moved objects must not be forgotten with them.
#[test]
fn a_prefab_refresh_after_a_move_keeps_what_the_file_has() {
    let folder = tempfile::tempdir().unwrap();
    let library = library();
    let mut from = town();
    let mut to = session(Vec::new());
    place(&mut to, &library, "house", "one");
    from.save(folder.path().join("from.json")).unwrap();
    to.save(folder.path().join("to.json")).unwrap();
    move_all(&mut from, &mut to, &["gate"]);
    let id = from.pending_move(true).unwrap();
    let later = library.resolve("house-later").unwrap();
    to.refresh_prefab(to.revision(), "house", &later.hash, &later.source)
        .unwrap();
    assert_eq!(to.history_position(), (0, 0));
    assert_eq!(to.move_step(id), Some(MoveStep::Ended));
    assert_eq!(to.saved_moves(), [(id, false)]);
    assert_eq!(to.unsaved_moves(), [id]);
    assert!(step_scene_move(&mut from, &mut to, true).is_err());
    to.save(folder.path().join("to.json")).unwrap();
    assert_eq!(to.saved_moves(), [(id, true)]);
    assert!(to.unsaved_moves().is_empty());
}

fn library() -> PrefabLibrary {
    let mut library = PrefabLibrary::default();
    let house = |door: &str| {
        prefab(vec![
            node(
                "house",
                "House",
                None,
                json!([
                    mesh("house-mesh"),
                    script("house-script", "house", &[("door", "door")])
                ]),
            ),
            node("door", door, Some("house"), json!([mesh("door-mesh")])),
            node("lamp", "Lamp", Some("house"), json!([mesh("lamp-mesh")])),
        ])
    };
    for (id, door) in [("house", "Door"), ("house-later", "New door")] {
        library.insert(id, format!("Assets/{id}.prefab"), bytes(&house(door)));
    }
    library
}

#[test]
fn a_prefab_instance_moves_with_its_changes_and_still_follows_its_prefab() {
    let library = library();
    let mut from = session(vec![node("keeper", "Keeper", None, json!([]))]);
    let mut to = session(Vec::new());
    place(&mut from, &library, "house", "one");
    place(&mut to, &library, "house", "one");
    let door = child(&from, "one", "Door").id.clone();
    let lamp = child(&from, "one", "Lamp").id.clone();
    let mut wide = object(&from, &door).clone();
    wide.transform.scale = [2.0, 1.0, 1.0];
    from.put_object(from.revision(), wide).unwrap();
    from.remove_subtree(from.revision(), &lamp).unwrap();
    from.put_object(
        from.revision(),
        node("plate", "Plate", Some(&door), json!([])),
    )
    .unwrap();
    // The instance's Script names an object that stays.
    let mut root = object(&from, "one").clone();
    for component in &mut root.components {
        if let Component::Script { binding, .. } = &mut component.kind {
            let keeper = crate::PropertyValue::ObjectRef(Some("keeper".into()));
            binding.properties.insert("door".into(), keeper);
        }
    }
    from.put_object(from.revision(), root).unwrap();
    let there = to.scene().prefabs["one"].clone();

    // A part cannot leave its instance.
    assert_eq!(
        refusal(&from, &to, &[&door]),
        "Door is part of a prefab instance. Move the whole instance."
    );
    let plan = plan_scene_move(&from, &to, &["one"], &|_| false).unwrap();
    assert_eq!(plan.crossing.len(), 1);
    let root = plan.roots[0].clone();
    let before = [written(from.scene()), written(to.scene())];
    plan.make(&mut from, &mut to, labels()).unwrap();
    assert!(from.scene().prefabs.is_empty());
    assert_eq!(to.scene().prefabs["one"], there);
    let link = &to.scene().prefabs[&root];
    assert_eq!(link.removed_objects.len(), 1);
    assert_eq!(link.added_objects.len(), 1);
    let moved = child(&to, &root, "Door").id.clone();
    assert_eq!(link.parts["door"].object, moved);
    assert_ne!(moved, door);
    assert_eq!(object(&to, &moved).transform.scale, [2.0, 1.0, 1.0]);
    assert_eq!(child(&to, &moved, "Plate").id, "plate");
    to.scene().validate().unwrap();

    // A later version of the prefab reaches it and keeps its changes.
    let mut reload = to.clone();
    let later = library.resolve("house-later").unwrap();
    reload
        .refresh_prefab(reload.revision(), "house", &later.hash, &later.source)
        .unwrap();
    let object = object(&reload, &moved);
    assert_eq!(object.name, "New door");
    assert_eq!(object.transform.scale, [2.0, 1.0, 1.0]);
    assert_eq!(reload.scene().prefabs[&root].removed_objects.len(), 1);

    step_scene_move(&mut from, &mut to, true).unwrap();
    assert_eq!([written(from.scene()), written(to.scene())], before);
}

#[test]
fn a_child_added_to_an_instance_moves_out_of_it() {
    let library = library();
    let mut from = session(Vec::new());
    let mut to = session(Vec::new());
    place(&mut from, &library, "house", "one");
    let door = child(&from, "one", "Door").id.clone();
    from.put_object(
        from.revision(),
        node("plate", "Plate", Some(&door), json!([])),
    )
    .unwrap();
    let place = world(&from, "plate");
    move_all(&mut from, &mut to, &["plate"]);
    assert!(from.scene().prefabs["one"].added_objects.is_empty());
    assert!(close(world(&to, "plate"), place));
}

#[test]
fn a_move_that_cannot_be_right_is_refused_and_keeps_redo() {
    let follow = crate::component_scene::ThirdPersonFollowView::new("base".into());
    let mut from = session(vec![
        node("base", "Base", None, json!([])),
        node(
            "rig",
            "Rig",
            None,
            json!([{"id": "rig-view", "enabled": true, "type": "camera", "view": follow}]),
        ),
        at(node("tall", "Tall", None, json!([])), 0.0, 0.0, 1.0),
        at(
            node("leaning", "Leaning", Some("tall"), json!([])),
            0.0,
            45.0,
            1.0,
        ),
    ]);
    let mut tall = object(&from, "tall").clone();
    tall.transform.scale = [1.0, 1.0, 5.0];
    from.put_object(from.revision(), tall).unwrap();
    let mut to = session(vec![node("tree", "Tree", None, json!([]))]);
    let mut tree = object(&to, "tree").clone();
    tree.name = "Oak".into();
    to.put_object(to.revision(), tree).unwrap();
    to.undo(to.revision()).unwrap();

    for ids in [["rig"], ["base"]] {
        assert_eq!(
            refusal(&from, &to, &ids),
            "Rig's camera needs Base. Move both, or change it first."
        );
    }
    assert!(matches!(
        plan_scene_move(&from, &to, &["leaning"], &|_| false),
        Err(SceneError::CannotPreserveWorldTransform)
    ));
    // A plan is for the scenes as they were.
    let plan = plan_scene_move(&from, &to, &["base", "rig"], &|_| false).unwrap();
    let mut rig = object(&from, "rig").clone();
    rig.name = "Crane".into();
    from.put_object(from.revision(), rig).unwrap();
    assert!(matches!(
        plan.make(&mut from, &mut to, labels()),
        Err(SceneError::StaleRevision { .. })
    ));
    // The scene's own half fails: the other scene is as it was.
    let mut plan = plan_scene_move(&from, &to, &["base", "rig"], &|_| false).unwrap();
    plan.leave
        .push(SceneChange::GameplayCamera(Some("missing".into())));
    let before = [written(from.scene()), written(to.scene())];
    assert!(plan.make(&mut from, &mut to, labels()).is_err());
    assert_eq!([written(from.scene()), written(to.scene())], before);
    to.redo(to.revision()).unwrap();
    assert_eq!(object(&to, "tree").name, "Oak");
}

#[test]
fn materials_go_along_and_never_replace_another_scenes() {
    let painted = |color: f32| {
        let mut scene = empty();
        let mut wall = node("wall", "Wall", None, json!([mesh("wall-mesh")]));
        for (id, value) in [("paint", color), ("shared", 0.25)] {
            let mut material = crate::OpaqueMaterial::default();
            material.tint[0] = value;
            scene.materials.insert(id.into(), material);
        }
        if let Component::MeshRenderer { material, .. } = &mut wall.components[0].kind {
            *material = Some("paint".into());
        }
        let mut post = node("post", "Post", None, json!([mesh("post-mesh")]));
        if let Component::MeshRenderer { material, .. } = &mut post.components[0].kind {
            *material = Some("shared".into());
        }
        scene.objects = vec![wall, post];
        ComponentSession::new(scene).unwrap()
    };
    let material = |session: &ComponentSession, id: &str| {
        let Component::MeshRenderer { material, .. } = &object(session, id).components[0].kind
        else {
            panic!("a renderer");
        };
        material.clone().unwrap()
    };
    let mut from = painted(1.0);
    let mut to = painted(0.5);
    let roots = move_all(&mut from, &mut to, &["wall", "post"]);
    let wall = material(&to, &roots[0]);
    assert_eq!(to.scene().materials[&wall].tint[0], 1.0);
    assert_eq!(to.scene().materials["paint"].tint[0], 0.5);
    assert_eq!(material(&to, &roots[1]), "shared");
    assert_eq!(to.scene().materials.len(), 3);

    // A project file's material is one material in both scenes.
    let mut from = painted(1.0);
    let mut to = painted(0.5);
    let plan = plan_scene_move(&from, &to, &["wall"], &|id| id == "paint").unwrap();
    let root = plan.roots[0].clone();
    plan.make(&mut from, &mut to, labels()).unwrap();
    assert_eq!(material(&to, &root), "paint");
    assert_eq!(to.scene().materials.len(), 2);
}

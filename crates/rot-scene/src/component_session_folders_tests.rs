use super::super::prefab_swap::tests::{empty, node, written};
use super::super::{plan_scene_move, step_scene_move};
use super::*;
use crate::component_scene::ObjectNode;
use serde_json::{json, Value};

fn object(id: &str, name: &str) -> ObjectNode {
    node(id, name, None, json!([]))
}

fn child(mut object: ObjectNode, parent: &str) -> ObjectNode {
    object.parent = Some(parent.into());
    object
}

fn bytes(session: &ComponentSession) -> Vec<u8> {
    written(session.scene())
}

fn session(objects: Vec<ObjectNode>) -> ComponentSession {
    let mut scene = empty();
    scene.objects = objects;
    ComponentSession::new(scene).unwrap()
}

/// lamp, tree, rock with a moss child, sun: in this order, no folders.
fn garden() -> ComponentSession {
    session(vec![
        object("lamp", "Lamp"),
        object("tree", "Tree"),
        object("rock", "Rock"),
        child(object("moss", "Moss"), "rock"),
        object("sun", "Sun"),
    ])
}

fn order(session: &ComponentSession) -> Vec<&str> {
    let objects = &session.scene().objects;
    objects.iter().map(|object| object.id.as_str()).collect()
}

/// Every folder as `id:name<parent`, then every object as `object>folder`.
fn shape(session: &ComponentSession) -> String {
    let folders = &session.scene().folders;
    let list = folders.list.iter().map(|folder| {
        let parent = folder.parent.as_deref().unwrap_or_default();
        format!("{}:{}<{parent}", folder.id, folder.name)
    });
    let held = folders.objects.iter().map(|(id, at)| format!("{id}>{at}"));
    list.chain(held).collect::<Vec<_>>().join(" ")
}

/// Do `edit`: one step, and Undo and Redo give back each state to the byte.
fn step<T>(
    session: &mut ComponentSession,
    edit: impl FnOnce(&mut ComponentSession, u64) -> Result<T, SceneError>,
) -> T {
    let before = bytes(session);
    let steps = session.history_position().0;
    let revision = session.revision();
    let done = edit(session, revision).unwrap();
    session.scene().validate().unwrap();
    let after = bytes(session);
    assert_ne!(before, after);
    assert_eq!(session.history_position(), (steps + 1, steps + 1));
    for _ in 0..2 {
        session.undo(session.revision()).unwrap();
        assert_eq!(bytes(session), before);
        session.scene().validate().unwrap();
        session.redo(session.revision()).unwrap();
        assert_eq!(bytes(session), after);
    }
    done
}

/// lights (lamp, sun) with an inner folder far (tree).
fn sorted() -> ComponentSession {
    let mut session = garden();
    let edits: [(&str, &str, Option<&str>, &[&str]); 2] = [
        ("lights", "Lights", None, &["lamp", "sun"]),
        ("far", "Far", Some("lights"), &["tree"]),
    ];
    for (id, name, parent, objects) in edits {
        step(&mut session, |session, revision| {
            session.create_folder(revision, id, name, parent, objects)
        });
    }
    assert_eq!(
        shape(&session),
        "lights:Lights< far:Far<lights lamp>lights sun>lights tree>far"
    );
    session
}

fn refusal(result: Result<u64, SceneError>) -> String {
    match result {
        Err(SceneError::Invalid(message)) => message,
        other => panic!("{other:?}"),
    }
}

#[test]
fn folder_edits_undo_and_never_reorder_the_objects() {
    let mut session = sorted();
    let objects = session.scene().objects.clone();
    step(&mut session, |s, r| s.rename_folder(r, "far", "Far Away"));
    step(&mut session, |s, r| {
        s.put_in_folder(r, &["rock"], Some("far"))
    });
    step(&mut session, |s, r| {
        s.put_in_folder(r, &["lamp", "tree"], None)
    });
    assert_eq!(
        shape(&session),
        "lights:Lights< far:Far Away<lights rock>far sun>lights"
    );
    step(&mut session, |s, r| {
        s.create_folder(r, "sky", "Sky", None, &[])
    });
    let beside = |folder: &str, before| FolderPlace::Beside {
        folder: folder.into(),
        before,
    };
    step(&mut session, |s, r| {
        s.move_folder(r, "sky", &beside("lights", true))
    });
    step(&mut session, |s, r| {
        s.move_folder(r, "far", &beside("lights", false))
    });
    assert_eq!(
        shape(&session),
        "sky:Sky< lights:Lights< far:Far Away< rock>far sun>lights"
    );
    step(&mut session, |s, r| {
        s.move_folder(r, "sky", &FolderPlace::In(Some("far".into())))
    });
    // The folder and the object in Far go to where Far was.
    step(&mut session, |s, r| s.delete_folder(r, "far"));
    assert_eq!(shape(&session), "lights:Lights< sky:Sky< sun>lights");
    assert_eq!(session.scene().objects, objects);
}

#[test]
fn what_changes_nothing_is_no_step_and_what_cannot_be_is_refused() {
    let mut session = sorted();
    let before = bytes(&session);
    let steps = session.history_position();
    let r = session.revision();
    let beside = |folder: &str, before| FolderPlace::Beside {
        folder: folder.into(),
        before,
    };
    for result in [
        session.rename_folder(r, "far", "Far"),
        session.put_in_folder(r, &["lamp"], Some("lights")),
        session.put_in_folder(r, &["rock"], None),
        session.put_in_folder(r, &[], Some("far")),
        session.move_folder(r, "far", &FolderPlace::In(Some("lights".into()))),
        session.move_folder(r, "far", &beside("far", true)),
    ] {
        assert_eq!(result.unwrap(), r);
    }
    // A circular drag, by each way to make one.
    for place in [
        FolderPlace::In(Some("lights".into())),
        FolderPlace::In(Some("far".into())),
        beside("far", true),
    ] {
        assert_eq!(
            refusal(session.move_folder(r, "lights", &place)),
            "Lights cannot go inside itself."
        );
    }
    let gone = "Folder none was not found.";
    let none = Some("none");
    assert_eq!(
        refusal(session.move_folder(r, "far", &beside("none", true))),
        gone
    );
    assert_eq!(
        refusal(session.move_folder(r, "far", &FolderPlace::In(none.map(Into::into)))),
        gone
    );
    assert_eq!(
        refusal(session.move_folder(r, "none", &beside("far", true))),
        gone
    );
    assert_eq!(refusal(session.delete_folder(r, "none")), gone);
    assert_eq!(refusal(session.rename_folder(r, "none", "A")), gone);
    assert_eq!(refusal(session.put_in_folder(r, &["sun"], none)), gone);
    assert_eq!(refusal(session.create_folder(r, "a", "A", none, &[])), gone);
    assert_eq!(
        refusal(session.create_folder(r, "far", "Far", None, &[])),
        "Folder far already exists."
    );
    assert_eq!(
        refusal(session.create_folder(r, "a", "A", None, &["sun", "moss"])),
        "Moss has a parent. Only objects at the top go in a folder."
    );
    for name in ["", " A", "A\n"] {
        assert!(session.create_folder(r, "a", name, None, &["sun"]).is_err());
        assert!(session.rename_folder(r, "far", name).is_err());
    }
    assert!(session
        .create_folder(r, "not an id", "A", None, &[])
        .is_err());
    assert!(matches!(
        session.delete_folder(r + 1, "far"),
        Err(SceneError::StaleRevision { .. })
    ));
    assert_eq!(bytes(&session), before);
    assert_eq!(session.history_position(), steps);
}

#[test]
fn an_object_leaves_its_folder_with_a_parent_and_joins_its_siblings_folder() {
    let mut session = sorted();
    // Under a parent, the parent's folder is the one that counts.
    step(&mut session, |s, r| s.reparent(r, "rock", Some("lamp")));
    assert_eq!(session.scene().folder_of("moss"), Some("lights"));
    step(&mut session, |s, r| s.reparent(r, "sun", Some("rock")));
    assert_eq!(
        shape(&session),
        "lights:Lights< far:Far<lights lamp>lights tree>far"
    );
    // At the top it is in no folder.
    step(&mut session, |s, r| s.reparent(r, "sun", None));
    assert_eq!(session.scene().folder_of("sun"), None);
    // Out of its parent and into a folder is one step.
    step(&mut session, |s, r| {
        s.put_in_folder(r, &["rock", "moss"], Some("far"))
    });
    assert_eq!(session.scene().objects[2].parent, None);
    assert_eq!(
        shape(&session),
        "lights:Lights< far:Far<lights lamp>lights rock>far tree>far"
    );
    assert_eq!(order(&session), ["lamp", "tree", "rock", "moss", "sun"]);
    // Beside an object in a folder: that folder, and the place asked for.
    step(&mut session, |s, r| s.place_next_to(r, "sun", "lamp", true));
    assert_eq!(order(&session), ["sun", "lamp", "tree", "rock", "moss"]);
    assert_eq!(session.scene().folder_of("sun"), Some("lights"));
    // Beside an object in no folder: none.
    step(&mut session, |s, r| s.put_in_folder(r, &["tree"], None));
    step(&mut session, |s, r| {
        s.place_many_next_to(r, &["sun", "lamp"], "tree", false)
    });
    assert_eq!(order(&session), ["tree", "sun", "lamp", "rock", "moss"]);
    assert_eq!(shape(&session), "lights:Lights< far:Far<lights rock>far");
}

/// Objects of two folders between each other in the file: a drop where the
/// object already is changes nothing.
#[test]
fn siblings_of_one_folder_are_next_to_each_other_whatever_is_between() {
    let mut session = garden();
    step(&mut session, |s, r| {
        s.create_folder(r, "a", "A", None, &["lamp", "sun"])
    });
    let r = session.revision();
    assert_eq!(session.place_next_to(r, "sun", "lamp", false).unwrap(), r);
    assert_eq!(session.place_next_to(r, "lamp", "sun", true).unwrap(), r);
    let top = session.place_next_to(r, "rock", "tree", false).unwrap();
    assert_eq!(top, r);
    // The neighbor in the file, in another folder, does change folders.
    step(&mut session, |s, r| {
        s.place_next_to(r, "tree", "lamp", false)
    });
    assert_eq!(order(&session), ["lamp", "tree", "rock", "moss", "sun"]);
    assert_eq!(session.scene().folder_of("tree"), Some("a"));
}

#[test]
fn a_deleted_object_is_in_its_folder_again_after_undo_and_the_folder_stays() {
    let mut session = garden();
    step(&mut session, |s, r| {
        s.create_folder(r, "a", "A", None, &["lamp"])
    });
    step(&mut session, |s, r| s.remove_subtree(r, "lamp"));
    assert_eq!(shape(&session), "a:A<");
    let reopened = ComponentScene::read_json(bytes(&session).as_slice()).unwrap();
    assert_eq!(&reopened, session.scene());
    session.undo(session.revision()).unwrap();
    assert_eq!(shape(&session), "a:A< lamp>a");
    // As one of several, and by the plain removal.
    step(&mut session, |s, r| s.remove_subtrees(r, &["lamp", "rock"]));
    session.undo(session.revision()).unwrap();
    step(&mut session, |s, r| s.remove_object(r, "lamp"));
    assert_eq!(shape(&session), "a:A<");
}

#[test]
fn copies_and_a_group_are_in_the_folder_of_what_they_are_beside() {
    let mut session = sorted();
    let copies = step(&mut session, |s, r| {
        s.duplicate_selection(r, &["sun", "rock", "tree"])
    });
    let folders: Vec<_> = copies
        .root_ids
        .iter()
        .map(|id| session.scene().folders.folder_of(id))
        .collect();
    assert_eq!(folders, [Some("far"), None, Some("lights")]);
    // The clip names no folder: where it goes decides.
    let clip = session.copy_objects(&["sun", "rock"]).unwrap();
    for (parent, after, folder) in [
        (None, Some("tree"), Some("far")),
        (None, None, None),
        (None, Some("rock"), None),
        (Some("lamp"), Some("lamp"), None),
    ] {
        let pasted = step(&mut session, |s, r| {
            s.paste_objects(r, &clip, parent, after)
        });
        for id in &pasted.root_ids {
            assert_eq!(session.scene().folders.folder_of(id), folder, "{after:?}");
        }
    }
    step(&mut session, |s, r| {
        s.group_selection(r, "pair", "Pair", &["lamp", "sun"])
    });
    assert_eq!(session.scene().folders.folder_of("pair"), Some("lights"));
    assert_eq!(session.scene().folders.folder_of("lamp"), None);
    // Of two folders, the group is in neither.
    step(&mut session, |s, r| {
        s.group_selection(r, "mixed", "Mixed", &["pair", "tree"])
    });
    assert_eq!(session.scene().folder_of("lamp"), None);
}

#[test]
fn objects_moved_to_another_scene_find_or_make_their_folder_by_name() {
    let mut from = sorted();
    // The same names under other IDs, and the same ID for another folder.
    let mut to = session(vec![object("post", "Post")]);
    step(&mut to, |s, r| {
        s.create_folder(r, "far", "Fences", None, &["post"])
    });
    step(&mut to, |s, r| {
        s.create_folder(r, "lamps", "Lights", None, &[])
    });
    let states = [bytes(&from), bytes(&to)];
    let plan = plan_scene_move(&from, &to, &["rock", "tree", "sun"], &|_| false).unwrap();
    let roots = plan.roots.clone();
    plan.make(&mut from, &mut to, ["".into(), "".into()])
        .unwrap();
    assert_eq!(shape(&from), "lights:Lights< far:Far<lights lamp>lights");
    assert_eq!(
        shape(&to),
        "far:Fences< lamps:Lights< moved-folder-1:Far<lamps post>far sun>lamps tree>moved-folder-1"
    );
    assert_eq!(roots, ["rock", "tree", "sun"]);
    let moved = [bytes(&from), bytes(&to)];
    for _ in 0..2 {
        step_scene_move(&mut from, &mut to, true).unwrap();
        assert_eq!([bytes(&from), bytes(&to)], states);
        step_scene_move(&mut to, &mut from, false).unwrap();
        assert_eq!([bytes(&from), bytes(&to)], moved);
    }
    // An object under a parent goes to the top, in no folder.
    let mut from = sorted();
    let r = from.revision();
    from.reparent(r, "rock", Some("lamp")).unwrap();
    let plan = plan_scene_move(&from, &to, &["moss"], &|_| false).unwrap();
    plan.make(&mut from, &mut to, ["".into(), "".into()])
        .unwrap();
    assert_eq!(to.scene().folder_of("moss"), None);
}

#[test]
fn a_scene_file_with_damaged_folders_is_refused_by_name() {
    let session = sorted();
    let read = |folders: Value| {
        let mut file: Value = serde_json::from_slice(&bytes(&session)).unwrap();
        file["scene"]["folders"] = folders;
        ComponentScene::read_json(file.to_string().as_bytes())
    };
    let folder = |id: &str, parent: Option<&str>| {
        let mut folder = json!({"id": id, "name": id.to_uppercase()});
        if let Some(parent) = parent {
            folder["parent"] = json!(parent);
        }
        folder
    };
    let good = read(serde_json::to_value(&session.scene().folders).unwrap()).unwrap();
    assert_eq!(&good, session.scene());
    for (folders, message) in [
        (
            json!({"list": [folder("a", Some("b"))]}),
            "Folder A (a) is in the folder b, which is not in the scene.",
        ),
        (
            json!({"list": [folder("a", Some("a"))]}),
            "Folder A (a) is inside itself.",
        ),
        (
            json!({"list": [folder("c", Some("a")), folder("a", Some("b")), folder("b", Some("a"))]}),
            "is inside itself.",
        ),
        (
            json!({"list": [folder("a", None), folder("b", None), folder("a", None)]}),
            "Two folders have the ID a.",
        ),
        (
            json!({"list": [folder("a", None)], "objects": {"lamp": "b"}}),
            "Object lamp is in the folder b, which is not in the scene.",
        ),
        (
            json!({"list": [], "objects": {"lamp": "b"}}),
            "Object lamp is in the folder b, which is not in the scene.",
        ),
        (
            json!({"list": [folder("a", None)], "objects": {"gone": "a"}}),
            "Folder A (a) holds the object gone, which is not in the scene.",
        ),
        (
            json!({"list": [folder("a", None)], "objects": {"moss": "a"}}),
            "Folder A (a) holds the object moss, which has a parent. Only objects at the top are in a folder.",
        ),
    ] {
        match read(folders) {
            Err(SceneError::Invalid(found)) => assert!(found.ends_with(message), "{found}"),
            other => panic!("{message}: {other:?}"),
        }
    }
    for broken in [
        json!({}),
        json!([]),
        json!({"list": [{"id": "a"}]}),
        json!({"list": [{"id": "a", "name": "A", "color": 1}]}),
        json!({"list": [], "order": []}),
        json!({"list": [{"id": "a b", "name": "A"}]}),
        json!({"list": [{"id": "a", "name": ""}]}),
    ] {
        assert!(read(broken.clone()).is_err(), "{broken}");
    }
    // One object in two folders is one name twice, which no JSON here has.
    let text = String::from_utf8(bytes(&session)).unwrap();
    let twice = text.replace(
        "\"lamp\": \"lights\"",
        "\"lamp\": \"lights\",\n        \"lamp\": \"far\"",
    );
    assert_ne!(text, twice);
    assert!(ComponentScene::read_json(twice.as_bytes()).is_err());
}

#[test]
fn a_long_chain_of_folders_is_read_and_a_long_ring_refused() {
    const DEPTH: usize = 20_000;
    let mut scene = empty();
    scene.folders.list = (0..DEPTH)
        .map(|n| SceneFolder {
            id: format!("f{n}"),
            name: "F".into(),
            parent: (n + 1 < DEPTH).then(|| format!("f{}", n + 1)),
        })
        .collect();
    scene.validate().unwrap();
    assert_eq!(scene.folders.path("f0").len(), DEPTH);
    assert!(scene.folders.is_within("f0", "f19999"));
    assert!(!scene.folders.is_within("f19999", "f0"));
    scene.folders.list[DEPTH - 1].parent = Some("f0".into());
    assert!(scene.validate().is_err());
}

#[test]
fn no_folder_is_written_when_there_is_none_and_none_is_cooked() {
    let mut session = garden();
    let plain = bytes(&session);
    assert!(!String::from_utf8(plain.clone()).unwrap().contains("folder"));
    let r = session.revision();
    session
        .create_folder(r, "a", "A", None, &["lamp", "rock"])
        .unwrap();
    let identity = crate::cooked_scene::Identity {
        source: [1; 32],
        settings: [2; 32],
        dependencies: [3; 32],
    };
    let cooked = crate::cooked_scene::encode(session.scene(), identity).unwrap();
    let played = session.scene().clone().without_folders();
    assert_eq!(*crate::cooked_scene::decode(&cooked).unwrap(), played);
    let same = crate::cooked_scene::encode(&played, identity).unwrap();
    assert_eq!(cooked, same);
    // The last folder gone, the file is as it was before the first.
    session.delete_folder(session.revision(), "a").unwrap();
    assert_eq!(bytes(&session), plain);
}

#[test]
fn a_prefab_and_a_scene_part_have_no_folders() {
    use crate::component_scene::{scene_part_document, PrefabSource};
    let mut session = sorted();
    let part = scene_part_document("a.scene.json", session.scene().clone()).unwrap();
    assert!(part.folders.is_empty());
    let source = PrefabSource::from_selection(session.scene(), "lamp").unwrap();
    assert!(source.scene().folders.is_empty());
    // The first instance of a new prefab stays where its object was.
    let r = session.revision();
    session
        .link_prefab(
            r,
            "lamp-prefab".into(),
            "Lamp.prefab".into(),
            &source,
            |_| Ok(()),
        )
        .unwrap();
    assert_eq!(session.scene().folder_of("lamp"), Some("lights"));
    for undo in [true, false] {
        let path = |_: &_| Ok("Lamp.prefab".into());
        session
            .move_history(session.revision(), undo, path)
            .unwrap();
        assert_eq!(session.scene().folder_of("lamp"), Some("lights"));
    }
    let mut draft = ComponentSession::prefab_draft(source.clone());
    assert_eq!(
        refusal(draft.create_folder(0, "a", "A", None, &[])),
        "A prefab has no folders."
    );
    let mut file: Value = serde_json::from_slice(&source.bytes().unwrap()).unwrap();
    let held = json!({"list": [{"id": "a", "name": "A"}]});
    let holder = ["scene", "document", "prefab"]
        .into_iter()
        .find(|key| file[*key]["objects"].is_array())
        .expect("the prefab's objects");
    file[holder]["folders"] = held;
    let error = PrefabSource::read_json(file.to_string().as_bytes()).unwrap_err();
    assert!(
        error.to_string().contains("A prefab has no folders."),
        "{error}"
    );
}

/// Every sample scene has no folder, and saving one writes none.
#[test]
fn sample_scenes_are_saved_without_a_word_of_folders() {
    fn scenes(folder: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                scenes(&path, found);
            } else if path.to_string_lossy().ends_with(".scene.json") {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    let samples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    scenes(&samples, &mut found);
    let (mut read, mut same) = (0, 0);
    for path in found {
        let before = std::fs::read(&path).unwrap();
        // Some samples are still in an older format.
        let Ok(scene) = ComponentScene::read_json(before.as_slice()) else {
            continue;
        };
        let after = written(&scene);
        assert!(
            !String::from_utf8_lossy(&after).contains("\"folders\""),
            "{}",
            path.display()
        );
        read += 1;
        same += usize::from(before == after);
    }
    // Most samples are laid out by hand; those the editor saved last keep
    // every byte.
    assert!(read > 50 && same > 10, "{read} read, {same} the same");
}

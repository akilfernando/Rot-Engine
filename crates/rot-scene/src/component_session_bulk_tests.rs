//! Large subtree deletion: semantics against single removals, and timing.
use super::*;

fn node(id: String, parent: Option<String>) -> ObjectNode {
    ObjectNode {
        name: id.replace('-', " "),
        id,
        parent,
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        enabled: true,
        transform: Transform::default(),
        components: Vec::new(),
    }
}

/// Half of `count` objects in one subtree under `node-0`, placed first or last,
/// in the shipped Slider scene with its gameplay camera cleared.
fn half_scene_subtree(count: usize, subtree_first: bool) -> ComponentSession {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/content/ui-slider/slider.scene.json");
    let mut scene = ComponentScene::read_json(File::open(path).unwrap()).unwrap();
    scene.gameplay_camera = None;
    scene.objects = (0..count)
        .map(|n| {
            node(
                format!("node-{n}"),
                (n > 0 && n < count / 2).then(|| "node-0".to_owned()),
            )
        })
        .collect();
    if !subtree_first {
        scene.objects.rotate_left(count / 2);
    }
    ComponentSession::new(scene).unwrap()
}

/// Delete, Undo and Redo of half the scene, in milliseconds.
fn time_half_scene_delete(count: usize, first: bool) -> [f64; 3] {
    let mut session = half_scene_subtree(count, first);
    let before = session.scene().clone();
    let ms = |start: std::time::Instant| start.elapsed().as_secs_f64() * 1000.;
    let start = std::time::Instant::now();
    let revision = session.remove_subtrees(0, &["node-0"]).unwrap();
    let delete = ms(start);
    assert_eq!(session.scene().objects.len(), count / 2);
    let after = session.scene().clone();
    let start = std::time::Instant::now();
    let revision = session.undo(revision).unwrap();
    let undo = ms(start);
    assert_eq!(session.scene(), &before);
    let start = std::time::Instant::now();
    session.redo(revision).unwrap();
    let redo = ms(start);
    assert_eq!(session.scene(), &after);
    [delete, undo, redo]
}

#[test]
#[ignore = "release timing: cargo test --release -p rot-scene bench_half_scene_subtree -- --ignored --nocapture"]
fn bench_half_scene_subtree_delete_undo_redo() {
    println!("objects,subtree_position,trial,delete_ms,undo_ms,redo_ms");
    for count in [5000, 10000, 20000] {
        for trial in 1..=5 {
            for first in [trial % 2 == 1, trial % 2 == 0] {
                let [delete, undo, redo] = time_half_scene_delete(count, first);
                println!(
                    "{count},{},{trial},{delete:.3},{undo:.3},{redo:.3}",
                    if first { "front" } else { "back" }
                );
            }
        }
    }
}

/// The pre-R-BULK deletion: the same marking, one `Remove` per object from
/// the end. Kept here as the oracle the batched change must match.
fn remove_one_by_one(
    session: &mut ComponentSession,
    expected: u64,
    ids: &[&str],
) -> Result<u64, SceneError> {
    session.check_revision(expected)?;
    let roots = session.selection_roots(ids)?;
    if roots.is_empty() {
        return Ok(session.revision);
    }
    let hierarchy = ObjectHierarchy::build(&session.scene.objects)?;
    let mut remove = vec![false; session.scene.objects.len()];
    for index in roots {
        remove[index] = true;
    }
    for index in hierarchy.order {
        remove[index] |= hierarchy.parents[index].is_some_and(|parent| remove[parent]);
    }
    let mut changes: Vec<_> = crate::timeline::without_removed_objects(&session.scene, &remove)
        .into_iter()
        .map(|(index, object)| SceneChange::Replace { index, object })
        .collect();
    changes.extend(
        remove
            .into_iter()
            .enumerate()
            .rev()
            .filter_map(|(index, remove)| remove.then_some(SceneChange::Remove { index })),
    );
    session.commit(changes)
}

/// Delete `ids` both ways from the same session and require the same scene,
/// revision and AI activity summary after the delete, Undo, Redo and Undo.
fn assert_matches_single_removals(session: &ComponentSession, ids: &[&str]) {
    let original = session.scene().clone();
    let mut batched = session.clone();
    let mut single = session.clone();
    let revision = session.revision();
    let result = batched.remove_subtrees(revision, ids);
    let expected = remove_one_by_one(&mut single, revision, ids);
    match (&result, &expected) {
        (Ok(a), Ok(b)) => assert_eq!(a, b),
        (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string()),
        _ => panic!("{ids:?}: batched {result:?}, single {expected:?}"),
    }
    assert_eq!(batched.scene(), single.scene(), "{ids:?} after delete");
    let Ok(mut revision) = result else {
        assert_eq!(batched.scene(), &original, "{ids:?} rolled back");
        assert_eq!(batched.revision(), session.revision());
        assert_eq!(batched.history_position(), session.history_position());
        return;
    };
    if revision == session.revision() {
        return;
    }
    // The AI activity summary names the same objects. The batch lists removed
    // objects in scene order where single removals listed them last first.
    let summary = |session: &mut ComponentSession| {
        let edit = session.mark_ai_edit(revision - 1, "Delete").unwrap();
        let mut ids = edit.object_ids;
        let total = ids.len() + edit.additional_objects;
        ids.sort();
        (total, (total <= ids.len()).then_some(ids))
    };
    assert_eq!(summary(&mut batched), summary(&mut single), "{ids:?}");
    let deleted = batched.scene().clone();
    for (step, expected) in [(true, &original), (false, &deleted), (true, &original)] {
        let move_both = |session: &mut ComponentSession| {
            if step {
                session.undo(revision)
            } else {
                session.redo(revision)
            }
            .unwrap()
        };
        let next = move_both(&mut batched);
        assert_eq!(move_both(&mut single), next);
        revision = next;
        assert_eq!(batched.scene(), single.scene());
        assert_eq!(batched.scene(), expected, "{ids:?} exact order");
    }
}

fn scene_of(objects: &[(&str, Option<&str>)]) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&crate::Session::new(crate::Scene::demo()).unwrap()).unwrap();
    scene.gameplay_camera = None;
    scene.objects = objects
        .iter()
        .map(|&(id, parent)| node(id.into(), parent.map(str::to_owned)))
        .collect();
    scene
}

fn camera(id: &str, follow: Option<&str>) -> crate::component_scene::ComponentInstance {
    use crate::component_scene::{CameraView, ComponentInstance};
    use crate::{PlayerAnchor, PlayerView};
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Camera {
            output: None,
            priority: 0,
            view: CameraView::Orbit(PlayerView {
                anchor: match follow {
                    Some(target) => PlayerAnchor::Follow {
                        target_id: target.into(),
                        offset: [0.; 3],
                    },
                    None => PlayerAnchor::Fixed {
                        position: [0., 2., 5.],
                    },
                },
                yaw: 0.,
                pitch: 0.,
                distance: 5.,
                vertical_fov_degrees: 45.,
                confine: None,
            }),
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    }
}

/// Children before and after their parents, siblings interleaved with other
/// subtrees, and selections that overlap or repeat.
#[test]
fn batched_delete_matches_single_removals_on_interleaved_and_overlapping_selections() {
    let objects = [
        ("a-child-1", Some("a")),
        ("a", None),
        ("b", None),
        ("a-child-2", Some("a")),
        ("b-child", Some("b")),
        ("grand", Some("a-child-1")),
        ("c", None),
        ("a-child-3", Some("a")),
        ("b-grand", Some("b-child")),
    ];
    let session = ComponentSession::new(scene_of(&objects)).unwrap();
    let all: Vec<_> = objects.iter().map(|(id, _)| *id).collect();
    for ids in [
        &["a"][..],
        &["grand", "a"],
        &["a", "grand", "a"],
        &["a-child-1", "a-child-2"],
        &["b-child", "a", "c"],
        &["c", "grand"],
        &["b-grand"],
        &all,
        &["c", "missing"],
        &[],
    ] {
        assert_matches_single_removals(&session, ids);
    }
    let mut session = session;
    session.remove_subtrees(0, &["b", "a"]).unwrap();
    let ids: Vec<_> = session
        .scene()
        .objects
        .iter()
        .map(|o| o.id.as_str())
        .collect();
    assert_eq!(ids, ["c"]);
    let edit = session.mark_ai_edit(0, "Delete").unwrap();
    assert_eq!(
        edit.object_ids,
        [
            "a-child-1",
            "a",
            "b",
            "a-child-2",
            "b-child",
            "grand",
            "a-child-3",
            "b-grand"
        ],
        "the summary names removed objects in scene order"
    );
}

#[test]
fn batched_delete_matches_single_removals_with_timeline_tracks() {
    use crate::component_scene::ComponentInstance;
    use crate::timeline::{Timeline, TimelineEvent, TimelineKey, TimelineTrack};
    let timeline = |id: &str, targets: &[&str]| ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::Timeline(Timeline {
            tracks: targets
                .iter()
                .map(|target| TimelineTrack {
                    target: (*target).into(),
                    keys: vec![TimelineKey::at(0.0, &Transform::default())],
                })
                .collect(),
            events: vec![TimelineEvent {
                time: 1.0,
                name: "kept".into(),
                value: None,
            }],
            ..Timeline::default()
        }),
    };
    let mut scene = scene_of(&[
        ("handle", Some("door")),
        ("director", None),
        ("door", None),
        ("lift", None),
        ("cue", None),
    ]);
    scene.objects[1].components = vec![timeline("director-timeline", &["door", "handle", "lift"])];
    scene.objects[2].components = vec![timeline("door-timeline", &["lift"])];
    scene.objects[4].components = vec![timeline("cue-timeline", &["handle"])];
    let session = ComponentSession::new(scene).unwrap();
    for ids in [
        &["door"][..],
        &["handle"],
        &["lift", "handle"],
        &["door", "lift", "cue"],
    ] {
        assert_matches_single_removals(&session, ids);
    }
    let mut session = session;
    session.remove_subtrees(0, &["door"]).unwrap();
    let Component::Timeline(left) = &session.scene().objects[0].components[0].kind else {
        panic!("the Director keeps its Timeline");
    };
    assert_eq!(left.tracks.len(), 1, "only the lift track stays");
    let Component::Timeline(cue) = &session.scene().objects[2].components[0].kind else {
        panic!("the cue keeps its Timeline");
    };
    assert!(cue.tracks.is_empty());
}

#[test]
fn batched_delete_releases_and_restores_a_designated_camera() {
    let mut scene = scene_of(&[
        ("eye", Some("rig")),
        ("stage", None),
        ("rig", None),
        ("spare", None),
    ]);
    scene.objects[0].components = vec![camera("eye-camera", None)];
    scene.objects[3].components = vec![camera("spare-camera", None)];
    scene.gameplay_camera = Some("eye-camera".into());
    let session = ComponentSession::new(scene.clone()).unwrap();
    for ids in [&["rig"][..], &["eye"], &["spare"], &["stage", "eye"]] {
        assert_matches_single_removals(&session, ids);
    }
    let mut session = session;
    session.remove_subtrees(0, &["rig"]).unwrap();
    assert_eq!(
        session.scene().gameplay_camera,
        None,
        "the designation goes"
    );
    session.undo(1).unwrap();
    assert_eq!(session.scene(), &scene, "and comes back with one Undo");
}

#[test]
fn batched_delete_matches_single_removals_on_linked_prefabs() {
    let mut scene =
        ComponentScene::from_legacy(&crate::Session::new(crate::Scene::demo()).unwrap()).unwrap();
    scene.objects[1].parent = Some("left".into());
    let mut session = ComponentSession::new(scene).unwrap();
    let source = PrefabSource::from_selection(session.scene(), "left").unwrap();
    session
        .link_prefab(
            0,
            "cottage".into(),
            "Assets/Cottage.prefab".into(),
            &source,
            |_| Ok(()),
        )
        .unwrap();
    let hash = source.content_hash().unwrap();
    for (id, x) in [("second", 8.), ("third", 15.)] {
        session
            .place_prefab(
                session.revision(),
                "cottage".into(),
                hash.clone(),
                &source,
                id,
                Transform {
                    translation: [x, 0., 0.],
                    ..Transform::default()
                },
                None,
            )
            .unwrap();
    }
    let part = session.scene().prefabs["second"]
        .parts
        .values()
        .map(|part| part.object.clone())
        .find(|object| object != "second")
        .unwrap();
    for ids in [
        &["second"][..],
        &[part.as_str()],
        &["left", "third"],
        &[part.as_str(), "second", "right"],
    ] {
        assert_matches_single_removals(&session, ids);
    }
    let mut batched = session.clone();
    let revision = batched
        .remove_subtrees(session.revision(), &["second"])
        .unwrap();
    assert!(
        !batched.scene().prefabs.contains_key("second"),
        "the link goes"
    );
    batched.undo(revision).unwrap();
    assert_eq!(batched.scene(), session.scene());
}

/// A delete that would leave a dangling reference changes nothing, and the
/// history behind it still works.
#[test]
fn invalid_batched_delete_rolls_back_and_keeps_history() {
    let mut scene = scene_of(&[
        ("a", None),
        ("a-child", Some("a")),
        ("watcher", None),
        ("b", None),
    ]);
    scene.objects[2].components = vec![camera("watcher-camera", Some("a-child"))];
    let mut session = ComponentSession::new(scene.clone()).unwrap();
    let mut renamed = session.scene().objects[3].clone();
    renamed.name = "Renamed".into();
    session.put_object(0, renamed).unwrap();
    let before = session.scene().clone();
    for ids in [&["a"][..], &["b", "a-child"]] {
        assert_matches_single_removals(&session, ids);
        assert!(session.remove_subtrees(1, ids).is_err());
        assert_eq!(session.scene(), &before, "exact order kept");
        assert_eq!(session.revision(), 1);
    }
    assert_matches_single_removals(&session, &["b", "watcher", "a"]);
    session.undo(1).unwrap();
    assert_eq!(session.scene(), &scene, "the earlier edit still undoes");
}

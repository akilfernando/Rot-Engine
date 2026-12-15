//! A Timeline inside a prefab: its object and component IDs follow each copy.
use super::*;
use crate::component_scene::{ComponentSession, PrefabFileEdit};
use crate::timeline::tests::{cues, stage};
use crate::timeline::{Timeline, TimelineKey, TimelineTrack};
use crate::timeline_property::{TimelinePropertyKey, TimelinePropertyTrack, TimelineValue};
use std::cell::RefCell;

/// Every list of [`cues`], a transform track on the lamp and a field of
/// view track on the shot camera.
pub(crate) fn every_reference() -> Timeline {
    let mut timeline = cues();
    timeline.tracks.push(TimelineTrack {
        target: "lamp".into(),
        keys: vec![
            TimelineKey::at(0.0, &Transform::default()),
            TimelineKey::at(
                4.0,
                &Transform {
                    translation: [2.0, 0.0, 0.0],
                    ..Transform::default()
                },
            ),
        ],
    });
    timeline.property_tracks.push(TimelinePropertyTrack {
        target: "shot".into(),
        component: "shot-camera".into(),
        field: "view.vertical_fov_degrees".into(),
        keys: vec![TimelinePropertyKey {
            time: 0.0,
            value: TimelineValue::Number(30.0),
            ease: Default::default(),
            curve: None,
        }],
    });
    timeline
}

/// The [`stage`] scene with every top-level object under one `set`.
fn set_scene() -> ComponentScene {
    let mut scene = stage(every_reference());
    for object in &mut scene.objects {
        if object.parent.is_none() {
            object.parent = Some("set".into());
        }
    }
    let mut set = scene.objects[0].clone();
    set.id = "set".into();
    set.name = "set".into();
    set.parent = None;
    set.transform = Transform::default();
    set.components.clear();
    scene.objects.insert(0, set);
    scene.validate().unwrap();
    scene
}

fn timeline_of(objects: &[ObjectNode]) -> &Timeline {
    objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|component| match &component.kind {
            Component::Timeline(timeline) => Some(timeline),
            _ => None,
        })
        .expect("a Timeline")
}

#[test]
fn a_prefab_timeline_naming_an_object_outside_it_is_refused_by_name() {
    let scene = set_scene();
    PrefabSource::from_selection(&scene, "set").unwrap();
    // The stage holds the Timeline and the lamp, not the camera's object.
    let error = PrefabSource::from_selection(&scene, "stage")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("The Timeline on director names shot, which is outside the prefab"),
        "{error}"
    );
    let mut components_only = scene.clone();
    for component in components_only
        .objects
        .iter_mut()
        .flat_map(|object| &mut object.components)
    {
        if let Component::Timeline(timeline) = &mut component.kind {
            timeline.property_tracks.clear();
        }
    }
    let error = PrefabSource::from_selection(&components_only, "stage")
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("The Timeline on director names bell-audio"),
        "{error}"
    );

    // A source that skipped validation is still refused when it is copied.
    let mut document = scene.clone();
    let director = document
        .objects
        .iter_mut()
        .find(|object| object.id == "director")
        .unwrap();
    let Component::Timeline(timeline) = &mut director.components[0].kind else {
        panic!("a Timeline");
    };
    timeline.tracks[0].target = "elsewhere".into();
    let source = PrefabSource {
        scene: Arc::new(document),
        root: "set".into(),
    };
    let instance = source.new_instance("copy", "set".into(), String::new(), false);
    let error = source
        .materialize("copy", instance, &HashMap::new(), None)
        .err()
        .expect("refused")
        .to_string();
    assert!(
        error.contains("The Timeline on director names elsewhere"),
        "{error}"
    );
}

#[test]
fn a_placed_prefab_instance_with_a_timeline_names_its_own_parts_and_round_trips() {
    let mut session = ComponentSession::new(set_scene()).unwrap();
    let source = PrefabSource::from_selection(session.scene(), "set").unwrap();
    let file = RefCell::new(None::<Arc<[u8]>>);
    let publish = |edit: &PrefabFileEdit| {
        *file.borrow_mut() = edit.after.clone();
        Ok(())
    };
    session
        .link_prefab(
            0,
            "set".into(),
            "Assets/Set.prefab".into(),
            &source,
            publish,
        )
        .unwrap();
    // The original keeps its own IDs.
    assert_eq!(
        timeline_of(&session.scene().objects),
        &every_reference(),
        "linking the original changes nothing"
    );
    let hash = session.scene().prefabs["set"].source_hash.clone();
    session
        .place_prefab(
            session.revision(),
            "set".into(),
            hash,
            &source,
            "copy",
            Transform::default(),
            None,
        )
        .unwrap();
    let link = &session.scene().prefabs["copy"];
    let copy: Vec<_> = session
        .scene()
        .objects
        .iter()
        .filter(|object| link.parts.values().any(|part| part.object == object.id))
        .cloned()
        .collect();
    let timeline = timeline_of(&copy);
    let objects: HashSet<_> = copy.iter().map(|object| object.id.as_str()).collect();
    let components: HashSet<_> = copy
        .iter()
        .flat_map(|object| &object.components)
        .map(|component| component.id.as_str())
        .collect();
    assert_eq!(timeline.object_ids().count(), 3);
    assert_eq!(timeline.component_ids().count(), 4);
    for id in timeline.object_ids() {
        assert!(objects.contains(id.as_str()), "object {id}");
    }
    for id in timeline.component_ids() {
        assert!(components.contains(id.as_str()), "component {id}");
    }
    assert_eq!(
        timeline.camera_cuts[0].camera,
        link.parts["shot"].components["shot-camera"]
    );

    // Save and reopen: the instance still validates.
    let mut bytes = Vec::new();
    session.scene().write_json(&mut bytes).unwrap();
    let reopened = ComponentScene::read_json(bytes.as_slice()).unwrap();
    reopened.validate().unwrap();
    assert_eq!(&reopened, session.scene());
    let reopened = ComponentSession::new(reopened).unwrap();
    assert_eq!(timeline_of(&reopened.scene().objects), &every_reference());
}

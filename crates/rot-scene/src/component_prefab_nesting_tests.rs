use super::*;
use crate::component_scene::{Component, ComponentScene, ObjectNode, PrefabFields, PrefabProperty};
use crate::{Scene, Session, Transform};

fn bytes(source: &PrefabSource) -> Arc<[u8]> {
    source.bytes().unwrap().into()
}

fn at(x: f32) -> Transform {
    Transform {
        translation: [x, 0., 0.],
        ..Transform::default()
    }
}

fn plain(id: &str) -> PrefabSource {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("plain")).unwrap()).unwrap();
    scene.objects.push(ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: id.into(),
        name: id.into(),
        parent: None,
        enabled: true,
        transform: Transform::default(),
        components: Vec::new(),
    });
    PrefabSource::from_selection(&scene, id).unwrap()
}

fn file(library: &PrefabLibrary, asset: &str) -> PrefabSource {
    PrefabSource::read_json(&library.files[asset].1).unwrap()
}

/// A door with a panel child, a house with a front door, and a street with
/// two houses.
fn project() -> PrefabLibrary {
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.objects[1].parent = Some("left".into());
    let door = PrefabSource::from_selection(&scene, "left").unwrap();
    let mut library = PrefabLibrary::default();
    library.insert("door", "Assets/Door.prefab", bytes(&door));
    let house = nest(&library, plain("house"), &[("door", "front-door", 1.)]);
    library.insert("house", "Assets/House.prefab", bytes(&house));
    let street = nest(
        &library,
        plain("street"),
        &[("house", "house-a", 0.), ("house", "house-b", 8.)],
    );
    library.insert("street", "Assets/Street.prefab", bytes(&street));
    library
}

/// Place prefabs inside `outer` the way Prefab Mode does.
fn nest(library: &PrefabLibrary, outer: PrefabSource, inner: &[(&str, &str, f32)]) -> PrefabSource {
    let root = outer.root().to_owned();
    let mut draft = ComponentSession::prefab_draft(outer);
    for &(asset, id, x) in inner {
        let resolved = library.resolve(asset).unwrap();
        draft
            .place_prefab(
                draft.revision(),
                asset.into(),
                resolved.hash,
                &resolved.source,
                id,
                at(x),
                Some(root.clone()),
            )
            .unwrap();
    }
    PrefabSource::from_shared_document(Arc::new(draft.into_scene())).unwrap()
}

fn scene_with(library: &PrefabLibrary, asset: &str) -> ComponentSession {
    let scene = ComponentScene::from_legacy(&Session::new(Scene::empty("town")).unwrap()).unwrap();
    let mut session = ComponentSession::new(scene).unwrap();
    let resolved = library.resolve(asset).unwrap();
    session
        .place_prefab(
            0,
            asset.into(),
            resolved.hash,
            &resolved.source,
            "main",
            at(0.),
            None,
        )
        .unwrap();
    session
}

fn object<'a>(session: &'a ComponentSession, id: &str) -> &'a ObjectNode {
    session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == id)
        .unwrap()
}

fn tint(object: &ObjectNode) -> [f32; 4] {
    match object.components[0].kind {
        Component::MeshRenderer { tint, .. } => tint,
        _ => unreachable!(),
    }
}

#[test]
fn a_prefab_without_inner_prefabs_keeps_its_file_hash() {
    let library = project();
    let door = file(&library, "door");
    let resolved = library.resolve("door").unwrap();
    assert_eq!(resolved.hash, door.content_hash().unwrap());
    assert_eq!(resolved.source, door);
    assert_eq!(resolved.files, BTreeSet::from(["door".to_owned()]));
    let house = library.resolve("house").unwrap();
    assert_ne!(house.hash, file(&library, "house").content_hash().unwrap());
    assert_eq!(house.hash.len(), 64);
}

#[test]
fn a_door_in_a_house_in_a_street_resolves_to_one_flat_instance() {
    let library = project();
    assert_eq!(file(&library, "street").scene().prefabs.len(), 2);
    let street = library.resolve("street").unwrap();
    assert!(street.source.scene().prefabs.is_empty());
    assert_eq!(
        street.files,
        BTreeSet::from(["door".into(), "house".into(), "street".into()])
    );
    assert!(street.warnings.is_empty());
    // The street root, two houses, each with a door and its panel.
    assert_eq!(street.source.scene().objects.len(), 7);
    let session = scene_with(&library, "street");
    let scene = session.scene();
    assert_eq!(scene.prefabs.len(), 1, "a scene sees one flat instance");
    assert_eq!(scene.prefabs["main"].parts.len(), 7);
    assert_eq!(scene.prefabs["main"].source_hash, street.hash);
}

#[test]
fn a_changed_door_reaches_a_placed_street_and_keeps_overrides() {
    let mut library = project();
    // An override on the door inside the house file: its panel moves up.
    let mut draft = ComponentSession::prefab_draft(file(&library, "house"));
    let panel = draft.scene().prefabs["front-door"].parts["center"]
        .object
        .clone();
    let mut moved = object(&draft, &panel).clone();
    moved.transform.translation[1] = 2.5;
    draft.put_object(0, moved).unwrap();
    assert!(draft.scene().prefabs["front-door"].parts["center"]
        .transform_overrides
        .contains(&PrefabFields::Position));
    let house = PrefabSource::from_shared_document(Arc::new(draft.into_scene())).unwrap();
    library.insert("house", "Assets/House.prefab", bytes(&house));

    let mut session = scene_with(&library, "street");
    let panels: Vec<String> = session.scene().prefabs["main"]
        .parts
        .values()
        .map(|part| part.object.clone())
        .filter(|id| (object(&session, id).transform.translation[1] - 2.5).abs() < 1e-6)
        .collect();
    assert_eq!(panels.len(), 2, "both houses carry the house's override");
    // A tint override in the scene on the second house's panel.
    let mut tinted = object(&session, &panels[1]).clone();
    let Component::MeshRenderer { tint: color, .. } = &mut tinted.components[0].kind else {
        unreachable!()
    };
    *color = [1., 0., 1., 1.];
    session.put_object(1, tinted).unwrap();

    // The door changes: its panel scales and every renderer turns grey.
    let mut changed = file(&library, "door").scene().clone();
    changed.objects[1].transform.scale = [1., 3., 1.];
    for component in changed
        .objects
        .iter_mut()
        .flat_map(|object| &mut object.components)
    {
        if let Component::MeshRenderer { tint, .. } = &mut component.kind {
            *tint = [0.2, 0.2, 0.2, 1.];
        }
    }
    let changed = PrefabSource::from_shared_document(Arc::new(changed)).unwrap();
    library.insert("door", "Assets/Door.prefab", bytes(&changed));
    let street = library.resolve("street").unwrap();
    assert_ne!(session.scene().prefabs["main"].source_hash, street.hash);
    session
        .refresh_prefab(2, "street", &street.hash, &street.source)
        .unwrap();
    for id in &panels {
        let panel = object(&session, id);
        assert_eq!(panel.transform.scale, [1., 3., 1.], "the new door arrives");
        assert!(
            (panel.transform.translation[1] - 2.5).abs() < 1e-6,
            "the house's override stays"
        );
    }
    assert_eq!(tint(object(&session, &panels[0])), [0.2, 0.2, 0.2, 1.]);
    assert_eq!(
        tint(object(&session, &panels[1])),
        [1., 0., 1., 1.],
        "the scene's override stays"
    );
    // Revert the scene's tint: the panel takes the door's colour.
    let renderer = object(&session, &panels[1]).components[0].id.clone();
    session
        .revert_prefab_override(
            3,
            "main",
            &panels[1],
            &PrefabProperty::Tint(renderer),
            &street.source,
            &street.hash,
        )
        .unwrap();
    assert_eq!(tint(object(&session, &panels[1])), [0.2, 0.2, 0.2, 1.]);
}

#[test]
fn a_cycle_is_refused_by_name() {
    let mut library = project();
    assert_eq!(
        library
            .check_nesting("door", "street")
            .unwrap_err()
            .to_string(),
        SceneError::Invalid(
            "A prefab cannot contain itself: Assets/Door.prefab → Assets/Street.prefab → \
             Assets/House.prefab → Assets/Door.prefab."
                .into()
        )
        .to_string()
    );
    assert!(library.check_nesting("door", "door").is_err());
    assert!(library.check_nesting("street", "door").is_ok());

    // A door file that contains the house, written outside the editor.
    let cyclic = nest(&library, file(&library, "door"), &[("house", "inner", 0.)]);
    library.insert("door", "Assets/Door.prefab", bytes(&cyclic));
    for asset in ["door", "house", "street"] {
        let error = library.resolve(asset).unwrap_err().to_string();
        assert!(error.contains("cannot contain itself"), "{asset}: {error}");
    }
}

#[test]
fn nesting_stops_at_the_depth_limit() {
    let mut library = PrefabLibrary::default();
    library.insert("level-0", "L0", bytes(&plain("level-0")));
    for level in 1..=MAX_PREFAB_NESTING {
        let id = format!("level-{level}");
        let below = format!("level-{}", level - 1);
        let outer = nest(&library, plain(&id), &[(&below, "inner", 0.)]);
        library.insert(id, format!("L{level}"), bytes(&outer));
    }
    assert!(library
        .resolve(&format!("level-{MAX_PREFAB_NESTING}"))
        .is_ok());
    let deepest = format!("level-{MAX_PREFAB_NESTING}");
    let error = library
        .check_nesting("one-more", &deepest)
        .unwrap_err()
        .to_string();
    assert!(error.contains("nest 8 deep"), "{error}");
}

#[test]
fn saving_an_inner_prefab_that_pushes_an_outer_one_too_deep_is_refused() {
    // level-8 holds level-7 … level-0: exactly at the limit. None of them is
    // placed in the open scene.
    let mut library = PrefabLibrary::default();
    library.insert("level-0", "L0", bytes(&plain("level-0")));
    for level in 1..=MAX_PREFAB_NESTING {
        let id = format!("level-{level}");
        let below = format!("level-{}", level - 1);
        let outer = nest(&library, plain(&id), &[(&below, "inner", 0.)]);
        library.insert(id, format!("L{level}"), bytes(&outer));
    }
    library.insert("extra", "Extra", bytes(&plain("extra")));
    let outermost = format!("L{MAX_PREFAB_NESTING}");
    assert!(library
        .resolve(&format!("level-{MAX_PREFAB_NESTING}"))
        .is_ok());

    // In Prefab Mode, place Extra inside the innermost prefab and save.
    let before = library.files["level-0"].1.clone();
    let edited = nest(&library, file(&library, "level-0"), &[("extra", "x", 0.)]);
    let mut draft = ComponentSession::prefab_draft(edited);
    let mut host = ComponentSession::new(
        ComponentScene::from_legacy(&Session::new(Scene::empty("yard")).unwrap()).unwrap(),
    )
    .unwrap();
    let revision = host.revision();
    let mut written = false;
    let error = host
        .publish_prefab_draft_with(
            &mut draft,
            "level-0".into(),
            "L0".into(),
            before,
            &library,
            |_| {
                written = true;
                Ok(())
            },
        )
        .unwrap_err()
        .to_string();
    assert!(!written, "nothing is written");
    assert_eq!(host.revision(), revision);
    assert!(error.contains(&outermost), "{error}");
    assert!(error.contains("nest 8 deep"), "{error}");

    // The same edit to a prefab no other prefab contains still saves.
    let before = library.files["extra"].1.clone();
    let edited = nest(&library, file(&library, "extra"), &[("level-0", "y", 0.)]);
    let mut draft = ComponentSession::prefab_draft(edited);
    host.publish_prefab_draft_with(
        &mut draft,
        "extra".into(),
        "Extra".into(),
        before,
        &library,
        |_| Ok(()),
    )
    .unwrap();
}

#[test]
fn a_missing_inner_prefab_keeps_its_saved_objects_with_a_warning() {
    let mut library = project();
    let before = library.resolve("house").unwrap();
    library.files.remove("door");
    let house = library.resolve("house").unwrap();
    assert_eq!(house.source.scene().objects, before.source.scene().objects);
    assert_ne!(house.hash, before.hash);
    assert_eq!(house.warnings.len(), 1, "{:?}", house.warnings);
    assert!(
        house.warnings[0].contains("missing prefab door"),
        "{:?}",
        house.warnings
    );
}

#[test]
fn a_selection_with_a_whole_instance_keeps_its_link() {
    let library = project();
    let mut session = scene_with(&library, "house");
    // Unpacking the house leaves the scene with the door's own link.
    let hash = session.scene().prefabs["main"].source_hash.clone();
    session.unpack_prefab(1, "main", "house", &hash).unwrap();
    // The flat house holds no door link, so the door is plain now.
    assert!(session.scene().prefabs.is_empty());

    let mut session = ComponentSession::new(
        ComponentScene::from_legacy(&Session::new(Scene::empty("yard")).unwrap()).unwrap(),
    )
    .unwrap();
    let door = library.resolve("door").unwrap();
    let mut yard = session.scene().clone();
    yard.objects.push(plain("yard").scene().objects[0].clone());
    session = ComponentSession::new(yard).unwrap();
    session
        .place_prefab(
            0,
            "door".into(),
            door.hash,
            &door.source,
            "gate",
            at(1.),
            Some("yard".into()),
        )
        .unwrap();
    let selection = PrefabSource::from_selection(session.scene(), "yard").unwrap();
    assert_eq!(
        selection.scene().prefabs.keys().collect::<Vec<_>>(),
        ["gate"]
    );
    session
        .link_prefab_with(
            1,
            "yard-prefab".into(),
            "Assets/Yard.prefab".into(),
            &selection,
            &library,
            |_| Ok(()),
        )
        .unwrap();
    let scene = session.scene();
    assert_eq!(
        scene.prefabs.keys().collect::<Vec<_>>(),
        ["yard"],
        "the door's link moved into the new prefab"
    );
    assert_eq!(scene.prefabs["yard"].parts.len(), 3);
    assert!(PrefabSource::from_selection(scene, "gate")
        .unwrap_err()
        .to_string()
        .contains("Unpack it to save it as a new prefab"));
}

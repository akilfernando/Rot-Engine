use super::*;
use crate::component_scene::{Component, ObjectNode, PrefabFields, PrefabLibrary, PrefabProperty};
use crate::{Scene, Session};
use std::collections::BTreeSet;

const RED: [f32; 4] = [0.9, 0.1, 0.1, 1.];

fn bytes(source: &PrefabSource) -> Arc<[u8]> {
    source.bytes().unwrap().into()
}

fn file(library: &PrefabLibrary, asset: &str) -> PrefabSource {
    PrefabSource::read_json(&library.files_for_tests(asset)).unwrap()
}

fn tint(object: &ObjectNode) -> [f32; 4] {
    match object.components[0].kind {
        Component::MeshRenderer { tint, .. } => tint,
        _ => unreachable!(),
    }
}

fn set_tint(object: &mut ObjectNode, color: [f32; 4]) {
    let Component::MeshRenderer { tint, .. } = &mut object.components[0].kind else {
        unreachable!()
    };
    *tint = color;
}

/// The object whose name is `name`.
fn named<'a>(scene: &'a ComponentScene, name: &str) -> &'a ObjectNode {
    scene
        .objects
        .iter()
        .find(|object| object.name == name)
        .unwrap_or_else(|| panic!("no {name} in {:?}", scene.objects))
}

/// Guard: a root `left` with the children `center` and `right`.
fn guard() -> PrefabSource {
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.objects[1].parent = Some("left".into());
    scene.objects[2].parent = Some("left".into());
    PrefabSource::from_selection(&scene, "left").unwrap()
}

/// A variant of `base` made the way Create Prefab Variant makes it, then
/// edited in Prefab Mode with `edit`.
fn variant_of(
    library: &PrefabLibrary,
    base: &str,
    root: &str,
    name: &str,
    edit: impl FnOnce(&mut ComponentSession),
) -> PrefabSource {
    let resolved = library.resolve(base).unwrap();
    let variant = PrefabSource::variant(base, &resolved, root, name).unwrap();
    assert_eq!(variant.variant_base(), Some(base));
    let mut draft = ComponentSession::prefab_draft(variant);
    edit(&mut draft);
    PrefabSource::from_shared_document(Arc::new(draft.into_scene())).unwrap()
}

/// Red Guard: the root red, `center` raised to 2.
fn red_guard_edit(draft: &mut ComponentSession) {
    let mut root = named(draft.scene(), "Red Guard").clone();
    set_tint(&mut root, RED);
    draft.put_object(draft.revision(), root).unwrap();
    let mut center = named(draft.scene(), "center").clone();
    center.transform.translation[1] = 2.;
    draft.put_object(draft.revision(), center).unwrap();
}

fn project() -> PrefabLibrary {
    let mut library = PrefabLibrary::default();
    library.insert("guard", "Assets/Guard.prefab", bytes(&guard()));
    let red = variant_of(&library, "guard", "red-guard", "Red Guard", red_guard_edit);
    library.insert("red-guard", "Assets/Red Guard.prefab", bytes(&red));
    library
}

fn placed(library: &PrefabLibrary, asset: &str) -> ComponentSession {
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
            Transform::default(),
            None,
        )
        .unwrap();
    session
}

/// Save `base` as edited by `edit` through Prefab Mode, refreshing `host`.
fn save_base(
    library: &PrefabLibrary,
    host: &mut ComponentSession,
    base: &str,
    edit: impl FnOnce(&mut ComponentScene),
) -> Result<PrefabLibrary, SceneError> {
    let before = library.files_for_tests(base);
    let mut scene = file(library, base).scene().clone();
    edit(&mut scene);
    let mut draft = ComponentSession::prefab_draft(
        PrefabSource::from_shared_document(Arc::new(scene)).unwrap(),
    );
    let mut written = None;
    host.publish_prefab_draft_with(
        &mut draft,
        base.into(),
        "Assets/Guard.prefab".into(),
        before,
        library,
        |edit| {
            written = edit.after.clone();
            Ok(())
        },
    )?;
    let mut library = library.clone();
    library.insert(base, "Assets/Guard.prefab", written.unwrap());
    Ok(library)
}

#[test]
fn a_variant_round_trips_and_resolves_to_its_base_and_overrides() {
    let library = project();
    let red = file(&library, "red-guard");
    assert_eq!(PrefabSource::read_json(&red.bytes().unwrap()).unwrap(), red);
    assert_eq!(red.variant_base(), Some("guard"));
    let link = &red.scene().prefabs["red-guard"];
    assert_eq!(link.parts.len(), 3);
    assert!(link.parts["center"]
        .transform_overrides
        .contains(&PrefabFields::Position));
    assert_eq!(link.parts["left"].tint_overrides.len(), 1);

    let resolved = library.resolve("red-guard").unwrap();
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    assert!(resolved.source.scene().prefabs.is_empty());
    assert_eq!(
        resolved.files,
        BTreeSet::from(["guard".to_owned(), "red-guard".to_owned()])
    );
    let scene = resolved.source.scene();
    assert_eq!(resolved.source.root(), "red-guard");
    assert_eq!(tint(named(scene, "Red Guard")), RED);
    assert_eq!(named(scene, "center").transform.translation[1], 2.);
    // Not overridden: the base's own values.
    let base = guard();
    assert_eq!(
        named(scene, "right").transform,
        named(base.scene(), "right").transform
    );
    assert_eq!(
        tint(named(scene, "right")),
        tint(named(base.scene(), "right"))
    );

    let session = placed(&library, "red-guard");
    assert_eq!(session.scene().prefabs["main"].asset, "red-guard");
    assert_eq!(session.scene().prefabs["main"].parts.len(), 3);
    assert_eq!(tint(named(session.scene(), "Red Guard")), RED);
}

#[test]
fn a_base_edit_reaches_the_variant_and_its_instances_with_overrides_kept() {
    let library = project();
    let mut host = placed(&library, "red-guard");
    let blue = [0.1, 0.2, 0.9, 1.];
    // One save: every renderer turns blue, `right` goes, `extra` arrives.
    let library = save_base(&library, &mut host, "guard", |scene| {
        for object in &mut scene.objects {
            set_tint(object, blue);
            if object.parent.is_some() {
                object.transform.scale = [1., 1.5, 1.];
            }
        }
        let right = scene.objects.iter().position(|o| o.id == "right").unwrap();
        let mut extra = scene.objects.remove(right);
        extra.id = "extra".into();
        extra.name = "extra".into();
        for component in &mut extra.components {
            component.id = format!("extra-{}", component.id);
        }
        scene.objects.push(extra);
    })
    .unwrap();
    let resolved = library.resolve("red-guard").unwrap();
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    for scene in [resolved.source.scene(), host.scene()] {
        assert_eq!(
            tint(named(scene, "Red Guard")),
            RED,
            "the variant's tint stays"
        );
        let center = named(scene, "center");
        assert_eq!(
            center.transform.translation[1], 2.,
            "the variant's move stays"
        );
        assert_eq!(
            center.transform.scale,
            [1., 1.5, 1.],
            "the base's scale arrives"
        );
        assert_eq!(tint(center), blue, "the base's tint arrives");
        assert!(scene.objects.iter().all(|object| object.name != "right"));
        assert_eq!(
            tint(named(scene, "extra")),
            blue,
            "the added object arrives"
        );
        assert_eq!(scene.objects.len(), 3);
    }
    assert_eq!(host.scene().prefabs["main"].source_hash, resolved.hash);
    // One Undo step puts the base file and the placed variant back.
    host.move_history(host.revision(), true, |edit| Ok(edit.path_hint.clone()))
        .unwrap();
    assert!(host
        .scene()
        .objects
        .iter()
        .any(|object| object.name == "right"));
}

#[test]
fn removing_a_base_object_a_variant_overrides_is_refused_by_name() {
    let library = project();
    let mut host = placed(&library, "guard");
    let revision = host.revision();
    let error = save_base(&library, &mut host, "guard", |scene| {
        scene.objects.retain(|object| object.id != "center");
    })
    .unwrap_err()
    .to_string();
    assert!(error.contains("Not saved"), "{error}");
    assert!(error.contains("Assets/Red Guard.prefab"), "{error}");
    assert_eq!(host.revision(), revision, "nothing changed");
    // The base object nothing overrides may go.
    save_base(&library, &mut host, "guard", |scene| {
        scene.objects.retain(|object| object.id != "right");
    })
    .unwrap();
}

#[test]
fn a_base_changed_outside_the_editor_keeps_the_variants_saved_objects() {
    let mut library = project();
    let before = library.resolve("red-guard").unwrap();
    let mut scene = file(&library, "guard").scene().clone();
    scene.objects.retain(|object| object.id != "center");
    let base = PrefabSource::from_shared_document(Arc::new(scene)).unwrap();
    library.insert("guard", "Assets/Guard.prefab", bytes(&base));
    let red = library.resolve("red-guard").unwrap();
    assert_eq!(red.source.scene().objects, before.source.scene().objects);
    assert_eq!(red.warnings.len(), 1, "{:?}", red.warnings);
    let warning = &red.warnings[0];
    assert!(warning.contains("Assets/Red Guard.prefab"), "{warning}");
    assert!(warning.contains("Assets/Guard.prefab"), "{warning}");
    // Prefab Mode opens it the same way.
    let (source, warnings) = library
        .refresh_links("red-guard", file(&library, "red-guard"))
        .unwrap();
    assert_eq!(warnings, red.warnings);
    assert_eq!(source, file(&library, "red-guard"));
}

#[test]
fn a_base_made_a_variant_of_its_own_variant_is_refused_by_name() {
    let mut library = project();
    // Guard rewritten outside the editor as a variant of Red Guard.
    let cyclic = variant_of(&library, "red-guard", "left", "left", |_| {});
    library.insert("guard", "Assets/Guard.prefab", bytes(&cyclic));
    for asset in ["guard", "red-guard"] {
        let error = library.resolve(asset).unwrap_err().to_string();
        assert!(error.contains("cannot contain itself"), "{asset}: {error}");
        assert!(
            error.contains("Assets/Red Guard.prefab"),
            "{asset}: {error}"
        );
    }
    assert!(library.check_nesting("guard", "red-guard").is_err());
}

#[test]
fn a_missing_base_warns_and_keeps_the_saved_objects() {
    let mut library = project();
    let before = library.resolve("red-guard").unwrap();
    library.remove("guard");
    let red = library.resolve("red-guard").unwrap();
    assert_eq!(red.source.scene().objects, before.source.scene().objects);
    assert_eq!(red.warnings.len(), 1, "{:?}", red.warnings);
    assert!(red.warnings[0].contains("missing prefab guard"));
}

#[test]
fn a_variant_of_a_variant_resolves() {
    let mut library = project();
    let fast = variant_of(&library, "red-guard", "fast", "Fast Red Guard", |draft| {
        let mut right = named(draft.scene(), "right").clone();
        right.transform.scale = [2., 2., 2.];
        draft.put_object(draft.revision(), right).unwrap();
    });
    library.insert("fast", "Assets/Fast Red Guard.prefab", bytes(&fast));
    let resolved = library.resolve("fast").unwrap();
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    assert_eq!(resolved.files.len(), 3);
    let scene = resolved.source.scene();
    assert_eq!(
        tint(named(scene, "Fast Red Guard")),
        RED,
        "Red Guard's tint"
    );
    assert_eq!(named(scene, "center").transform.translation[1], 2.);
    assert_eq!(named(scene, "right").transform.scale, [2., 2., 2.]);
}

#[test]
fn a_variant_draft_changes_values_only_and_names_its_base() {
    let library = project();
    let mut draft = ComponentSession::prefab_draft(file(&library, "red-guard"));
    draft.set_variant_base_name("Guard");
    let expected = "A Prefab Variant can change values only. Open Guard to add or remove objects or components.";
    // A new component on a part.
    let mut root = named(draft.scene(), "Red Guard").clone();
    let mut extra = root.components[0].clone();
    extra.id = "another".into();
    root.components.push(extra);
    let error = draft.put_object(0, root).unwrap_err().to_string();
    assert!(error.contains(expected), "{error}");
    // A new child object.
    let mut child = named(draft.scene(), "right").clone();
    child.id = "added".into();
    child.components.clear();
    let error = draft.put_object(0, child).unwrap_err().to_string();
    assert!(error.contains(expected), "{error}");
    // The root's link stays.
    let hash = draft.scene().prefabs["red-guard"].source_hash.clone();
    assert!(draft.unpack_prefab(0, "red-guard", "guard", &hash).is_err());
    // A value edits and lists; Revert restores the base's value.
    let base = library.resolve("guard").unwrap();
    let mut right = named(draft.scene(), "right").clone();
    right.transform.rotation = [0., 0.5, 0.];
    let right_id = right.id.clone();
    draft.put_object(0, right).unwrap();
    assert!(draft.scene().prefabs["red-guard"].parts["right"]
        .transform_overrides
        .contains(&PrefabFields::Rotation));
    draft
        .revert_prefab_override(
            1,
            "red-guard",
            &right_id,
            &PrefabProperty::Transform(PrefabFields::Rotation),
            &base.source,
            &base.hash,
        )
        .unwrap();
    assert_eq!(
        named(draft.scene(), "right").transform,
        named(base.source.scene(), "right").transform
    );
}

#[test]
fn apply_from_an_instance_of_a_variant_names_the_variant() {
    let library = project();
    let mut session = placed(&library, "red-guard");
    let mut center = named(session.scene(), "center").clone();
    center.transform.scale = [3., 3., 3.];
    let id = center.id.clone();
    session.put_object(1, center).unwrap();
    let error = session
        .apply_prefab_override_with(
            2,
            ("main", &id, &PrefabProperty::Transform(PrefabFields::Scale)),
            library.files_for_tests("red-guard"),
            "Assets/Red Guard.prefab".into(),
            &library,
            |_| Ok(()),
        )
        .unwrap_err()
        .to_string();
    assert!(error.contains("Red Guard is a Prefab Variant"), "{error}");
}

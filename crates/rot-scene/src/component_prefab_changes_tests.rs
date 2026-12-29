//! Changed fields and added or removed components in Prefab Variants and
//! placed prefabs.
use crate::component_scene::{
    Component, ComponentInstance, ComponentScene, ComponentSession, ObjectNode, PrefabLibrary,
    PrefabProperty, PrefabSource,
};
use crate::{LightKind, Scene, SceneError, Session, Transform};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;

fn component(value: Value) -> ComponentInstance {
    serde_json::from_value(value).unwrap()
}

/// Stall: `lamp` with a point Light and a renderer, `counter` with a box
/// Collider, `sign` with a renderer and an Audio Source.
fn stall() -> PrefabSource {
    let object = |id: &str, name: &str, parent: Option<&str>, components: Value| {
        json!({"id": id, "name": name, "enabled": true, "parent": parent,
            "transform": {"translation": [0.0, if parent.is_some() { 1.0 } else { 0.0 }, 0.0],
                "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
            "components": components})
    };
    let renderer = |id: &str| {
        json!({"id": id, "enabled": true, "type": "mesh_renderer",
            "geometry": {"type": "cube"}, "tint": [0.5, 0.5, 0.5, 1.0]})
    };
    let document = json!({"format": "rot-scene", "format_version": 23, "scene": {
        "id": "stall",
        "objects": [
            object("stall", "Stall", None, json!([])),
            object("lamp", "Lamp", Some("stall"), json!([
                {"id": "lamp-light", "enabled": true, "type": "light", "color": [1.0, 0.8, 0.5],
                    "intensity": 2.0, "kind": {"type": "point", "range": 4.0}},
                renderer("lamp-renderer"),
            ])),
            object("counter", "Counter", Some("stall"), json!([
                {"id": "counter-collider", "enabled": true, "type": "collider", "role": "blocker",
                    "offset": [0.0, 0.0, 0.0],
                    "shape": {"type": "box", "half_extents": [1.0, 0.5, 0.5]}},
            ])),
            object("sign", "Sign", Some("stall"), json!([
                renderer("sign-renderer"),
                {"id": "sign-sound", "enabled": true, "type": "audio_source"},
            ])),
        ]
    }});
    PrefabSource::read_json(&serde_json::to_vec(&document).unwrap()).unwrap()
}

fn bytes(source: &PrefabSource) -> Arc<[u8]> {
    source.bytes().unwrap().into()
}

fn file(library: &PrefabLibrary, asset: &str) -> PrefabSource {
    PrefabSource::read_json(&library.files_for_tests(asset)).unwrap()
}

fn named<'a>(scene: &'a ComponentScene, name: &str) -> &'a ObjectNode {
    scene
        .objects
        .iter()
        .find(|object| object.name == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

fn kinds(object: &ObjectNode) -> Vec<&'static str> {
    object
        .components
        .iter()
        .map(|component| crate::timeline_property::component_type(&component.kind))
        .collect()
}

fn of_kind<'a>(object: &'a ObjectNode, kind: &str) -> &'a ComponentInstance {
    object
        .components
        .iter()
        .find(|component| crate::timeline_property::component_type(&component.kind) == kind)
        .unwrap_or_else(|| panic!("no {kind} on {}", object.name))
}

fn of_kind_mut<'a>(object: &'a mut ObjectNode, kind: &str) -> &'a mut ComponentInstance {
    object
        .components
        .iter_mut()
        .find(|component| crate::timeline_property::component_type(&component.kind) == kind)
        .unwrap()
}

fn light(object: &ObjectNode) -> (f32, LightKind) {
    match &of_kind(object, "light").kind {
        Component::Light {
            intensity, kind, ..
        } => (*intensity, kind.clone()),
        _ => unreachable!(),
    }
}

fn range(object: &ObjectNode) -> f32 {
    match light(object).1 {
        LightKind::Point { range, .. } => range,
        other => panic!("{other:?}"),
    }
}

fn field(object: &ObjectNode, kind: &str, path: &str) -> Value {
    crate::component_scene::component_field(of_kind(object, kind), path).unwrap()
}

/// Write `value` at `path` of the first `kind` component on `object`.
fn set(object: &mut ObjectNode, kind: &str, path: &str, value: Value) {
    let target = of_kind_mut(object, kind);
    let mut wire = serde_json::to_value(&*target).unwrap();
    let (last, parents) = path.rsplit_once('.').map_or((path, ""), |(a, b)| (b, a));
    let mut at = &mut wire;
    for part in parents.split('.').filter(|part| !part.is_empty()) {
        at = at.get_mut(part).unwrap();
    }
    at[last] = value;
    *target = serde_json::from_value(wire).unwrap();
}

fn edit(draft: &mut ComponentSession, name: &str, change: impl FnOnce(&mut ObjectNode)) {
    let mut object = named(draft.scene(), name).clone();
    change(&mut object);
    draft.put_object(draft.revision(), object).unwrap();
}

fn sparks() -> ComponentInstance {
    component(json!({"id": "sparks", "enabled": true, "type": "particle_system"}))
}

/// Fire Stall: the lamp's range 9, a bigger counter collider, sparks on
/// the lamp and no sound on the sign.
fn fire_edit(draft: &mut ComponentSession) {
    edit(draft, "Lamp", |lamp| {
        set(lamp, "light", "kind.range", json!(9.0));
        lamp.components.push(sparks());
    });
    edit(draft, "Counter", |counter| {
        set(
            counter,
            "collider",
            "shape.half_extents",
            json!([2.0, 1.0, 1.0]),
        );
    });
    edit(draft, "Sign", |sign| {
        sign.components
            .retain(|component| !matches!(component.kind, Component::AudioSource(_)));
    });
}

fn variant_of(
    library: &PrefabLibrary,
    base: &str,
    root: &str,
    name: &str,
    edit: impl FnOnce(&mut ComponentSession),
) -> PrefabSource {
    let resolved = library.resolve(base).unwrap();
    let variant = PrefabSource::variant(base, &resolved, root, name).unwrap();
    let mut draft = ComponentSession::prefab_draft(variant);
    edit(&mut draft);
    PrefabSource::from_shared_document(Arc::new(draft.into_scene())).unwrap()
}

fn project() -> PrefabLibrary {
    let mut library = PrefabLibrary::default();
    library.insert("stall", "Assets/Stall.prefab", bytes(&stall()));
    let fire = variant_of(&library, "stall", "fire", "Fire Stall", fire_edit);
    library.insert("fire", "Assets/Fire Stall.prefab", bytes(&fire));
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

/// Save the base `stall` as `edit` changes it through Prefab Mode,
/// refreshing `host`, as the editor's Save Prefab does.
fn save_base(
    library: &PrefabLibrary,
    host: &mut ComponentSession,
    edit: impl FnOnce(&mut ComponentScene),
) -> Result<PrefabLibrary, SceneError> {
    let before = library.files_for_tests("stall");
    let mut scene = file(library, "stall").scene().clone();
    edit(&mut scene);
    let mut draft = ComponentSession::prefab_draft(
        PrefabSource::from_shared_document(Arc::new(scene)).unwrap(),
    );
    let mut written = None;
    host.publish_prefab_draft_with(
        &mut draft,
        "stall".into(),
        "Assets/Stall.prefab".into(),
        before,
        library,
        |edit| {
            written = edit.after.clone();
            Ok(())
        },
    )?;
    let mut library = library.clone();
    library.insert("stall", "Assets/Stall.prefab", written.unwrap());
    Ok(library)
}

fn base_object<'a>(scene: &'a mut ComponentScene, id: &str) -> &'a mut ObjectNode {
    scene.objects.iter_mut().find(|o| o.id == id).unwrap()
}

/// Every example file with prefab links reads and writes without the new
/// keys, and twice the same. The nested-prefabs files, which the editor
/// saved, write back byte for byte.
#[test]
fn sample_prefabs_and_scenes_save_the_same_bytes() {
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut same = Vec::new();
    let mut pending = vec![examples];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            if !name.ends_with(".prefab") && !name.ends_with(".scene.json") {
                continue;
            }
            let text = std::fs::read_to_string(&path)
                .unwrap()
                .replace("\r\n", "\n");
            let Ok(scene) = ComponentScene::read_json(text.as_bytes()) else {
                continue; // An older scene format the editor upgrades.
            };
            if scene.prefabs.is_empty() {
                continue;
            }
            let mut written = Vec::new();
            scene.write_json(&mut written).unwrap();
            let again = ComponentScene::read_json(written.as_slice()).unwrap();
            let mut twice = Vec::new();
            again.write_json(&mut twice).unwrap();
            assert!(written == twice, "{}", path.display());
            let written = String::from_utf8(written).unwrap();
            // The sample's Fire Brazier is the one file made with the new kinds.
            for key in ["field_overrides", "added_components", "removed_components"] {
                let new = name == "Fire Brazier.prefab";
                assert_eq!(written.contains(key), new, "{}", path.display());
            }
            if written == text {
                same.push(name);
            }
        }
    }
    same.sort();
    assert_eq!(
        same,
        [
            "Blue Stall.prefab",
            "Fire Brazier.prefab",
            "Market Stall.prefab",
            "market.scene.json"
        ],
        "the files the editor saved"
    );
}

#[test]
fn a_variant_changes_a_light_range_and_a_collider_size_and_keeps_them_after_a_base_edit() {
    let library = project();
    let fire = file(&library, "fire");
    let link = &fire.scene().prefabs["fire"];
    assert_eq!(
        link.parts["lamp"].field_overrides["lamp-light"],
        BTreeSet::from(["kind.range".to_owned()])
    );
    assert_eq!(
        link.parts["counter"].field_overrides["counter-collider"],
        BTreeSet::from(["shape.half_extents".to_owned()])
    );
    // Saved and read back the same.
    let saved = fire.bytes().unwrap();
    let text = String::from_utf8(saved.clone()).unwrap();
    assert!(text.contains("\"field_overrides\""), "{text}");
    assert_eq!(PrefabSource::read_json(&saved).unwrap(), fire);

    let mut host = placed(&library, "fire");
    let library = save_base(&library, &mut host, |scene| {
        let lamp = base_object(scene, "lamp");
        set(lamp, "light", "intensity", json!(5.0));
        set(lamp, "light", "kind.range", json!(6.0));
        let counter = base_object(scene, "counter");
        set(counter, "collider", "offset", json!([0.0, 0.25, 0.0]));
        set(
            counter,
            "collider",
            "shape.half_extents",
            json!([3.0, 3.0, 3.0]),
        );
    })
    .unwrap();
    let resolved = library.resolve("fire").unwrap();
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    for scene in [resolved.source.scene(), host.scene()] {
        let lamp = named(scene, "Lamp");
        assert_eq!(range(lamp), 9.0, "the variant's range stays");
        assert_eq!(light(lamp).0, 5.0, "the base's intensity arrives");
        let counter = named(scene, "Counter");
        assert_eq!(
            field(counter, "collider", "shape.half_extents"),
            json!([2.0, 1.0, 1.0])
        );
        assert_eq!(
            field(counter, "collider", "offset"),
            json!([0.0, 0.25, 0.0])
        );
    }
}

#[test]
fn a_changed_field_the_base_no_longer_has_is_dropped_with_a_warning() {
    let library = project();
    // A placed Stall changes the lamp's range on its own.
    let mut host = placed(&library, "stall");
    edit(&mut host, "Lamp", |lamp| {
        set(lamp, "light", "kind.range", json!(7.0));
    });
    // Neither change stops the base from saving.
    let library = save_base(&library, &mut host, |scene| {
        let lamp = base_object(scene, "lamp");
        set(lamp, "light", "kind", json!({"type": "directional"}));
        base_object(scene, "counter").components.clear();
    })
    .unwrap();
    let resolved = library.resolve("fire").unwrap();
    assert_eq!(resolved.warnings.len(), 2, "{:?}", resolved.warnings);
    assert!(resolved.warnings.iter().any(|warning| warning
        == "Assets/Fire Stall.prefab: The base no longer has kind.range of Lamp's light. The change is dropped."));
    assert!(resolved
        .warnings
        .iter()
        .any(|warning| warning.contains("shape.half_extents of Counter's collider")));
    let lamp = named(resolved.source.scene(), "Lamp");
    assert!(matches!(light(lamp).1, LightKind::Directional { .. }));
    // The placed Stall, refreshed by the save, drops its change the same way.
    assert_eq!(
        host.take_prefab_drops(),
        ["The base no longer has kind.range of Lamp's light. The change is dropped."]
    );
    assert!(host.scene().prefabs["main"]
        .parts
        .values()
        .all(|part| part.field_overrides.is_empty()));
    // Prefab Mode lists it too; saving the variant then forgets it.
    let (source, warnings) = library
        .refresh_links("fire", file(&library, "fire"))
        .unwrap();
    assert_eq!(warnings, resolved.warnings);
    assert!(source.scene().prefabs["fire"]
        .parts
        .values()
        .all(|part| part.field_overrides.is_empty()));
}

#[test]
fn added_and_removed_components_last_through_base_edits() {
    let library = project();
    let fire = file(&library, "fire");
    let link = &fire.scene().prefabs["fire"];
    assert_eq!(
        link.parts["lamp"].added_components,
        BTreeSet::from(["sparks".to_owned()])
    );
    assert_eq!(
        link.parts["sign"].removed_components,
        BTreeSet::from(["sign-sound".to_owned()])
    );
    let text = String::from_utf8(fire.bytes().unwrap()).unwrap();
    assert!(text.contains("\"added_components\""), "{text}");
    assert!(text.contains("\"removed_components\""), "{text}");

    let mut host = placed(&library, "fire");
    // The base gains a component on the lamp and changes the sign's sound.
    let library = save_base(&library, &mut host, |scene| {
        let lamp = base_object(scene, "lamp");
        lamp.components.push(component(
            json!({"id": "lamp-sound", "enabled": true, "type": "audio_source"}),
        ));
        let sign = base_object(scene, "sign");
        set(sign, "audio_source", "volume", json!(0.5));
    })
    .unwrap();
    let resolved = library.resolve("fire").unwrap();
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    for scene in [resolved.source.scene(), host.scene()] {
        assert_eq!(
            kinds(named(scene, "Lamp")),
            ["light", "mesh_renderer", "audio_source", "particle_system"],
            "the added sparks follow the base's components"
        );
        assert_eq!(kinds(named(scene, "Sign")), ["mesh_renderer"]);
    }
    let sparks_id = &of_kind(named(host.scene(), "Lamp"), "particle_system").id;
    assert_ne!(
        sparks_id, "sparks",
        "mapped like the variant's other components"
    );

    // Base deletion 1: the removed sound goes from the base. The variant
    // forgets it without a warning.
    let library = save_base(&library, &mut host, |scene| {
        base_object(scene, "sign")
            .components
            .retain(|component| component.id != "sign-sound");
    })
    .unwrap();
    let resolved = library.resolve("fire").unwrap();
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    assert!(host.take_prefab_drops().is_empty());
    let (source, _) = library
        .refresh_links("fire", file(&library, "fire"))
        .unwrap();
    assert!(source.scene().prefabs["fire"].parts["sign"]
        .removed_components
        .is_empty());
    assert!(host.scene().prefabs["main"]
        .parts
        .values()
        .all(|part| part.removed_components.is_empty()));

    // Base deletion 2: a changed field's component goes; that change is
    // dropped with a warning, and the added sparks stay.
    let library = save_base(&library, &mut host, |scene| {
        base_object(scene, "lamp")
            .components
            .retain(|component| component.id != "lamp-light");
    })
    .unwrap();
    let resolved = library.resolve("fire").unwrap();
    assert_eq!(resolved.warnings.len(), 1, "{:?}", resolved.warnings);
    assert!(resolved.warnings[0].contains("kind.range of Lamp's light"));
    assert_eq!(
        kinds(named(resolved.source.scene(), "Lamp")),
        ["mesh_renderer", "audio_source", "particle_system"]
    );

    // A base edit that takes the lamp object is refused by name.
    let error = save_base(&library, &mut host, |scene| {
        scene.objects.retain(|object| object.id != "lamp");
    })
    .unwrap_err()
    .to_string();
    assert!(error.contains("Not saved"), "{error}");
    assert!(error.contains("Assets/Fire Stall.prefab"), "{error}");
}

#[test]
fn a_variant_of_a_variant_applies_both_levels_in_order() {
    let mut library = project();
    let big = variant_of(&library, "fire", "big", "Big Fire Stall", |draft| {
        edit(draft, "Lamp", |lamp| {
            set(lamp, "light", "kind.range", json!(12.0));
            set(lamp, "particle_system", "emission_rate", json!(40.0));
            lamp.components
                .retain(|component| !matches!(component.kind, Component::MeshRenderer { .. }));
        });
    });
    let link = &big.scene().prefabs["big"];
    let lamp = &link
        .parts
        .values()
        .find(|part| !part.removed_components.is_empty());
    assert!(lamp.is_some(), "the renderer removal is recorded");
    library.insert("big", "Assets/Big Fire Stall.prefab", bytes(&big));
    let mut host = placed(&library, "big");
    let library = save_base(&library, &mut host, |scene| {
        set(base_object(scene, "lamp"), "light", "intensity", json!(7.0));
    })
    .unwrap();
    let resolved = library.resolve("big").unwrap();
    assert!(resolved.warnings.is_empty(), "{:?}", resolved.warnings);
    assert_eq!(resolved.files.len(), 3);
    for scene in [resolved.source.scene(), host.scene()] {
        let lamp = named(scene, "Lamp");
        assert_eq!(range(lamp), 12.0, "the outer variant's range wins");
        assert_eq!(light(lamp).0, 7.0, "the base's intensity reaches both");
        assert_eq!(kinds(lamp), ["light", "particle_system"]);
        assert_eq!(field(lamp, "particle_system", "emission_rate"), json!(40.0));
        assert_eq!(
            field(named(scene, "Counter"), "collider", "shape.half_extents"),
            json!([2.0, 1.0, 1.0]),
            "the inner variant's collider"
        );
        assert_eq!(kinds(named(scene, "Sign")), ["mesh_renderer"]);
    }
}

#[test]
fn a_placed_prefab_records_the_same_three_kinds_and_reverts_and_applies_them() {
    let mut library = PrefabLibrary::default();
    library.insert("stall", "Assets/Stall.prefab", bytes(&stall()));
    let mut session = placed(&library, "stall");
    fire_edit(&mut session);
    let instance = &session.scene().prefabs["main"];
    assert_eq!(
        instance.parts["lamp"].field_overrides["lamp-light"],
        BTreeSet::from(["kind.range".to_owned()])
    );
    assert_eq!(
        instance.parts["lamp"].added_components,
        BTreeSet::from(["sparks".to_owned()])
    );
    assert_eq!(
        instance.parts["sign"].removed_components,
        BTreeSet::from(["sign-sound".to_owned()])
    );
    // Save and reopen.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("town.scene.json");
    session.save(&path).unwrap();
    assert_eq!(
        ComponentSession::open(&path).unwrap().scene(),
        session.scene()
    );

    // A base edit keeps all three.
    let library = save_base(&library, &mut session, |scene| {
        set(base_object(scene, "lamp"), "light", "intensity", json!(3.0));
    })
    .unwrap();
    let lamp = named(session.scene(), "Lamp");
    assert_eq!((range(lamp), light(lamp).0), (9.0, 3.0));
    assert_eq!(kinds(lamp), ["light", "mesh_renderer", "particle_system"]);

    // Revert each row, one Undo step each.
    let resolved = library.resolve("stall").unwrap();
    let lamp_id = lamp.id.clone();
    let light_id = of_kind(lamp, "light").id.clone();
    let sign_id = named(session.scene(), "Sign").id.clone();
    let sound_id = session.scene().prefabs["main"].parts["sign"].components["sign-sound"].clone();
    let rows = [
        (
            lamp_id.clone(),
            PrefabProperty::Field(light_id.clone(), "kind.range".into()),
        ),
        (lamp_id.clone(), PrefabProperty::Added("sparks".into())),
        (sign_id.clone(), PrefabProperty::Removed(sound_id.clone())),
    ];
    let before = session.scene().clone();
    for (object, property) in &rows {
        let steps = session.history_position().0;
        session
            .revert_prefab_override(
                session.revision(),
                "main",
                object,
                property,
                &resolved.source,
                &resolved.hash,
            )
            .unwrap();
        assert_eq!(session.history_position().0, steps + 1);
    }
    let lamp = named(session.scene(), "Lamp");
    assert_eq!(range(lamp), 4.0, "the base's range");
    assert_eq!(kinds(lamp), ["light", "mesh_renderer"]);
    let sign = named(session.scene(), "Sign");
    assert_eq!(kinds(sign), ["mesh_renderer", "audio_source"]);
    assert_eq!(
        of_kind(sign, "audio_source").id,
        sound_id,
        "its ID comes back"
    );
    for _ in &rows {
        session.undo(session.revision()).unwrap();
    }
    assert_eq!(session.scene(), &before);

    // Apply each to the base file, one Undo step each.
    let mut source_bytes = library.files_for_tests("stall");
    for (object, property) in &rows {
        let steps = session.history_position().0;
        let mut written = None;
        session
            .apply_prefab_override(
                session.revision(),
                "main",
                object,
                property,
                Arc::clone(&source_bytes),
                "Assets/Stall.prefab".into(),
                |edit| {
                    written = edit.after.clone();
                    Ok(())
                },
            )
            .unwrap();
        assert_eq!(session.history_position().0, steps + 1);
        source_bytes = written.unwrap();
    }
    let base = PrefabSource::read_json(&source_bytes).unwrap();
    let lamp = named(base.scene(), "Lamp");
    assert_eq!(range(lamp), 9.0);
    assert_eq!(kinds(lamp), ["light", "mesh_renderer", "particle_system"]);
    assert_eq!(of_kind(lamp, "particle_system").id, "sparks");
    assert_eq!(kinds(named(base.scene(), "Sign")), ["mesh_renderer"]);
    let instance = &session.scene().prefabs["main"];
    for part in ["lamp", "sign"] {
        let part = &instance.parts[part];
        assert!(part.field_overrides.is_empty(), "{part:?}");
        assert!(part.added_components.is_empty() && part.removed_components.is_empty());
    }
    assert_eq!(
        of_kind(named(session.scene(), "Lamp"), "particle_system").id,
        "sparks",
        "the instance keeps its component's ID"
    );
}

#[test]
fn a_variant_still_refuses_to_move_its_bases_part_and_names_the_base() {
    let library = project();
    let mut draft = ComponentSession::prefab_draft(file(&library, "fire"));
    draft.set_variant_base_name("Stall");
    let sign = named(draft.scene(), "Sign").id.clone();
    let lamp = named(draft.scene(), "Lamp").id.clone();
    let error = draft.reparent(0, &sign, Some(&lamp)).unwrap_err();
    let error = error.to_string();
    assert!(error.contains("Stall"), "{error}");
    assert_eq!(draft.revision(), 0);
}

/// Each blend shape is a field of its own: an instance keeps the ones it set,
/// also at 0, and takes the base's others.
#[test]
fn an_instance_keeps_the_blend_shapes_it_set_and_takes_the_bases_others() {
    fn shapes(object: &mut ObjectNode) -> &mut crate::ShapeWeights {
        match &mut of_kind_mut(object, "mesh_renderer").kind {
            Component::MeshRenderer { shapes, .. } => shapes,
            other => panic!("{other:?}"),
        }
    }
    let mut library = project();
    let mut host = placed(&library, "stall");
    let bases = |library: &PrefabLibrary, host: &mut ComponentSession, weights: &[(&str, f32)]| {
        save_base(library, host, |scene| {
            *shapes(base_object(scene, "lamp")) = weights.iter().copied().collect();
        })
        .unwrap()
    };
    let seen = |host: &ComponentSession| {
        let mut lamp = named(host.scene(), "Lamp").clone();
        shapes(&mut lamp).clone()
    };
    library = bases(&library, &mut host, &[("Smile", 0.5), ("Eye. Left", 0.25)]);
    assert_eq!(seen(&host).get("Smile"), 0.5);
    library = bases(&library, &mut host, &[("Smile", 0.5), ("Blink", 0.5)]);
    edit(&mut host, "Lamp", |lamp| {
        shapes(lamp).set("Smile", 0.75);
        shapes(lamp).set("Blink", 0.0);
    });
    library = bases(&library, &mut host, &[("Blink", 1.0), ("Frown", 0.125)]);
    let expected = [("Smile", 0.75), ("Frown", 0.125)].into_iter().collect();
    assert_eq!(seen(&host), expected);
    bases(&library, &mut host, &[]);
    assert_eq!(seen(&host), [("Smile", 0.75)].into_iter().collect());
}

use super::super::prefab_swap::tests::{
    body, bytes, child, edit, empty, file, mesh, node, place, prefab, set_tint, tint, written, RED,
};
use super::*;
use crate::component_scene::Component;
use crate::component_scene::PrefabFields;
use serde_json::json;
use std::collections::BTreeMap;

const BLUE: [f32; 4] = [0., 0., 1., 1.];
const WHITE: [f32; 4] = [1., 1., 1., 1.];

/// Prefab files as a folder holds them.
type Disk = BTreeMap<String, Arc<[u8]>>;

const ASSETS: [&str; 5] = ["lamp", "stall", "street", "blue", "shelf"];

fn disk(library: &PrefabLibrary) -> Disk {
    ASSETS
        .iter()
        .map(|asset| ((*asset).to_owned(), library.files_for_tests(asset)))
        .collect()
}

/// Replace one file as the editor does: only when it still has the old bytes.
fn write(disk: &mut Disk, edit: &PrefabFileEdit) -> Result<(), SceneError> {
    if disk.get(&edit.asset) != edit.before.as_ref() {
        return Err(SceneError::Conflict);
    }
    disk.insert(edit.asset.clone(), edit.after.clone().unwrap());
    Ok(())
}

fn on(disk: &Disk) -> PrefabLibrary {
    let mut library = PrefabLibrary::default();
    for (asset, bytes) in disk {
        library.insert(asset, format!("Assets/{asset}.prefab"), Arc::clone(bytes));
    }
    library
}

fn hold(library: &PrefabLibrary, outer: &str, inner: &[(&str, &str)]) -> PrefabSource {
    let mut draft =
        ComponentSession::prefab_draft(prefab(vec![node(outer, outer, None, json!([]))]));
    for (asset, id) in inner {
        place(&mut draft, library, asset, id);
    }
    close(draft).unwrap()
}

/// A Lamp with a Bulb is in a Stall, which is in a Street twice. Blue is a
/// variant of the Stall, and a Shelf holds a Lamp of its own.
fn project() -> PrefabLibrary {
    let mut library = PrefabLibrary::default();
    let lamp = prefab(vec![
        node("lamp", "Lamp", None, json!([])),
        node(
            "bulb",
            "Bulb",
            Some("lamp"),
            json!([mesh("bulb-mesh"),
                {"id": "bulb-light", "enabled": true, "type": "light",
                 "color": [1.0, 1.0, 1.0], "intensity": 1.0,
                 "kind": {"type": "point", "range": 3.0}}]),
        ),
    ]);
    library.insert("lamp", "Assets/lamp.prefab", bytes(&lamp));
    let stall = hold(&library, "stall", &[("lamp", "stall-lamp")]);
    library.insert("stall", "Assets/stall.prefab", bytes(&stall));
    let street = hold(&library, "street", &[("stall", "a"), ("stall", "b")]);
    library.insert("street", "Assets/street.prefab", bytes(&street));
    let base = library.resolve("stall").unwrap();
    let blue = PrefabSource::variant("stall", &base, "blue", "blue").unwrap();
    library.insert("blue", "Assets/blue.prefab", bytes(&blue));
    let shelf = hold(&library, "shelf", &[("lamp", "shelf-lamp")]);
    library.insert("shelf", "Assets/shelf.prefab", bytes(&shelf));
    library
}

/// Two Streets and one of everything else.
fn town(library: &PrefabLibrary) -> ComponentSession {
    let mut session = ComponentSession::new(empty()).unwrap();
    for (asset, root) in [
        ("street", "main"),
        ("street", "side"),
        ("stall", "corner"),
        ("blue", "north"),
        ("shelf", "home"),
        ("lamp", "post"),
    ] {
        place(&mut session, library, asset, root);
    }
    session
}

/// The object at a path of names below `root`; `stall#1` is the second.
fn at(session: &ComponentSession, root: &str, path: &str) -> ObjectNode {
    path.split('/').fold(
        session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == root)
            .unwrap()
            .clone(),
        |parent, name| {
            let (name, nth) = name.split_once('#').unwrap_or((name, "0"));
            session
                .scene()
                .objects
                .iter()
                .filter(|object| {
                    object.name == name && object.parent.as_deref() == Some(parent.id.as_str())
                })
                .nth(nth.parse().unwrap())
                .unwrap()
                .clone()
        },
    )
}

/// The tint of every Bulb in the town, by where it is.
fn bulbs(session: &ComponentSession) -> BTreeMap<&'static str, [f32; 4]> {
    [
        ("main a", "main", "stall/Lamp/Bulb"),
        ("main b", "main", "stall#1/Lamp/Bulb"),
        ("side a", "side", "stall/Lamp/Bulb"),
        ("side b", "side", "stall#1/Lamp/Bulb"),
        ("corner", "corner", "Lamp/Bulb"),
        ("north", "north", "Lamp/Bulb"),
        ("home", "home", "Lamp/Bulb"),
        ("post", "post", "Bulb"),
    ]
    .into_iter()
    .map(|(name, root, path)| (name, tint(&at(session, root, path))))
    .collect()
}

fn red(session: &ComponentSession) -> Vec<&'static str> {
    let bulbs = bulbs(session);
    bulbs
        .into_iter()
        .filter(|(_, tint)| *tint == RED)
        .map(|(name, _)| name)
        .collect()
}

fn assets(levels: &[PrefabApplyLevel]) -> Vec<&str> {
    levels.iter().map(|level| level.asset.as_str()).collect()
}

/// The one override of `object`.
fn only(session: &ComponentSession, object: &str) -> PrefabProperty {
    let part = session
        .scene()
        .prefabs
        .values()
        .flat_map(|link| link.parts.values())
        .find(|part| part.object == object)
        .unwrap();
    let mut own = part.overrides();
    assert_eq!(own.len(), 1, "{own:?}");
    own.remove(0)
}

fn count(session: &ComponentSession) -> usize {
    let links = session.scene().prefabs.values();
    links
        .flat_map(|link| link.parts.values())
        .map(|part| part.overrides().len())
        .sum()
}

fn apply(
    session: &mut ComponentSession,
    disk: &mut Disk,
    object: &str,
    level: &str,
) -> Result<Vec<String>, SceneError> {
    let property = only(session, object);
    let library = on(disk);
    let mut names = Vec::new();
    session.apply_prefab_override_at(
        session.revision(),
        (object, &property),
        level,
        &library,
        |edit| {
            write(disk, edit)?;
            names.push(edit.asset.clone());
            Ok(())
        },
    )?;
    Ok(names)
}

fn travel(session: &mut ComponentSession, disk: &mut Disk, undo: bool) {
    session
        .move_history(session.revision(), undo, |edit| {
            write(disk, edit)?;
            Ok(edit.path_hint.clone())
        })
        .unwrap();
}

#[test]
fn a_value_goes_to_each_prefab_of_a_chain_of_three() {
    for (level, changed) in [
        ("street", vec!["main a", "side a"]),
        (
            "stall",
            vec!["corner", "main a", "main b", "north", "side a", "side b"],
        ),
        (
            "lamp",
            vec![
                "corner", "home", "main a", "main b", "north", "post", "side a", "side b",
            ],
        ),
    ] {
        let library = project();
        let mut files = disk(&library);
        let mut session = town(&library);
        let bulb = at(&session, "main", "stall/Lamp/Bulb").id;
        edit(&mut session, &bulb, |bulb| set_tint(bulb, RED));
        let property = only(&session, &bulb);
        let levels = session.prefab_apply_levels(&library, &bulb, &property);
        assert_eq!(assets(&levels), ["lamp", "stall", "street"]);
        assert!(levels.iter().all(|level| level.clears.is_empty()));
        let before = session.scene().clone();
        let saved = files.clone();

        assert_eq!(
            apply(&mut session, &mut files, &bulb, level).unwrap(),
            [level]
        );
        assert_eq!(red(&session), changed, "{level}");
        assert_eq!(count(&session), 0);
        // Only the chosen file changed, and what is on disk gives the scene.
        for asset in ASSETS {
            assert_eq!(files[asset] != saved[asset], asset == level, "{asset}");
        }
        let fresh = town(&on(&files));
        assert_eq!(bulbs(&fresh), bulbs(&session));
        for link in session.scene().prefabs.values() {
            assert_eq!(
                link.source_hash,
                on(&files).resolve(&link.asset).unwrap().hash
            );
        }

        let after = session.scene().clone();
        let applied = files.clone();
        travel(&mut session, &mut files, true);
        assert_eq!(session.scene(), &before);
        assert_eq!(files, saved);
        travel(&mut session, &mut files, false);
        assert_eq!(session.scene(), &after);
        assert_eq!(files, applied);
        let reopened = ComponentScene::read_json(written(&after).as_slice()).unwrap();
        assert_eq!(reopened, after);
    }
}

/// The Stall and the Street each give the Bulb a colour of their own.
fn overridden() -> PrefabLibrary {
    let mut library = project();
    for (asset, path, color) in [
        ("stall", "Lamp/Bulb", [0., 1., 0., 1.]),
        ("street", "stall/Lamp/Bulb", BLUE),
    ] {
        let mut draft = open(&library, asset).unwrap();
        let bulb = at(&draft, asset, path).id;
        edit(&mut draft, &bulb, |bulb| set_tint(bulb, color));
        let source = close(draft).unwrap();
        library.insert(asset, format!("Assets/{asset}.prefab"), bytes(&source));
    }
    library
}

#[test]
fn a_value_an_outer_prefab_sets_is_cleared_so_the_instance_keeps_its_own() {
    let library = overridden();
    let mut files = disk(&library);
    let mut session = town(&library);
    assert_eq!(tint(&at(&session, "main", "stall/Lamp/Bulb")), BLUE);
    let bulb = at(&session, "main", "stall/Lamp/Bulb").id;
    edit(&mut session, &bulb, |bulb| set_tint(bulb, RED));
    let levels = session.prefab_apply_levels(&library, &bulb, &only(&session, &bulb));
    let clears: Vec<_> = levels.iter().map(|level| level.clears.clone()).collect();
    assert_eq!(clears, [vec!["stall", "street"], vec!["street"], vec![]]);
    assert_eq!(session.prefab_apply_reach(&library, &bulb, "lamp"), (4, 5));
    assert_eq!(
        session.prefab_apply_reach(&library, &bulb, "street"),
        (0, 1)
    );
    let before = session.scene().clone();
    let saved = files.clone();

    assert_eq!(
        apply(&mut session, &mut files, &bulb, "lamp").unwrap(),
        ["lamp", "stall", "street"]
    );
    assert_eq!(red(&session).len(), 8);
    assert_eq!(count(&session), 0);
    for asset in ["stall", "street"] {
        let source = file(&on(&files), asset);
        let mut parts = source
            .scene()
            .prefabs
            .values()
            .flat_map(|link| link.parts.values());
        assert!(parts.all(|part| part.tint_overrides.is_empty()), "{asset}");
    }
    assert_eq!(bulbs(&town(&on(&files))), bulbs(&session));
    travel(&mut session, &mut files, true);
    assert_eq!(session.scene(), &before);
    assert_eq!(files, saved);
    travel(&mut session, &mut files, false);
    assert_eq!(red(&session).len(), 8);
}

#[test]
fn a_failed_write_leaves_every_file_and_the_scene_as_they_were() {
    let library = overridden();
    for failing in ["lamp", "stall", "street"] {
        let mut files = disk(&library);
        let mut session = town(&library);
        let bulb = at(&session, "main", "stall/Lamp/Bulb").id;
        edit(&mut session, &bulb, |bulb| set_tint(bulb, RED));
        let property = only(&session, &bulb);
        let before = session.scene().clone();
        let saved = files.clone();
        let revision = session.revision();
        let steps = session.history_position();
        session
            .apply_prefab_override_at(revision, (&bulb, &property), "lamp", &library, |edit| {
                if edit.asset == failing {
                    return Err(SceneError::Invalid("The disk is full.".into()));
                }
                write(&mut files, edit)
            })
            .unwrap_err();
        assert_eq!(files, saved, "{failing}");
        assert_eq!(session.scene(), &before);
        assert_eq!(session.revision(), revision);
        assert_eq!(session.history_position(), steps);

        // The same when somebody else changed that file.
        let other = bytes(&prefab(vec![node("lamp", "Theirs", None, json!([]))]));
        files.insert(failing.to_owned(), other);
        let saved = files.clone();
        session
            .apply_prefab_override_at(revision, (&bulb, &property), "lamp", &library, |edit| {
                write(&mut files, edit)
            })
            .unwrap_err();
        assert_eq!(files, saved, "{failing}");
        assert_eq!(session.scene(), &before);
    }
    // A file that cannot be put back is named.
    let mut session = town(&library);
    let bulb = at(&session, "main", "stall/Lamp/Bulb").id;
    edit(&mut session, &bulb, |bulb| set_tint(bulb, RED));
    let property = only(&session, &bulb);
    let mut writes = 0;
    let error = session
        .apply_prefab_override_at(
            session.revision(),
            (&bulb, &property),
            "lamp",
            &library,
            |_| {
                writes += 1;
                match writes {
                    1 => Ok(()),
                    _ => Err(SceneError::Invalid("The disk is gone.".into())),
                }
            },
        )
        .unwrap_err();
    assert!(error.to_string().contains("Assets/lamp.prefab"), "{error}");
}

#[test]
fn a_variant_and_its_base_and_the_prefab_inside_can_each_take_a_value() {
    for (level, changed) in [
        ("blue", vec!["north"]),
        (
            "stall",
            vec!["corner", "main a", "main b", "north", "side a", "side b"],
        ),
        (
            "lamp",
            vec![
                "corner", "home", "main a", "main b", "north", "post", "side a", "side b",
            ],
        ),
    ] {
        let library = project();
        let mut files = disk(&library);
        let mut session = town(&library);
        let bulb = at(&session, "north", "Lamp/Bulb").id;
        edit(&mut session, &bulb, |bulb| set_tint(bulb, RED));
        let levels = session.prefab_apply_levels(&library, &bulb, &only(&session, &bulb));
        assert_eq!(assets(&levels), ["lamp", "stall", "blue"]);
        apply(&mut session, &mut files, &bulb, level).unwrap();
        assert_eq!(red(&session), changed, "{level}");
        assert_eq!(count(&session), 0);
        assert_eq!(file(&on(&files), "blue").variant_base(), Some("stall"));
        assert_eq!(bulbs(&town(&on(&files))), bulbs(&session));
    }
}

#[test]
fn every_kind_of_change_reaches_an_inner_prefab_and_one_that_holds_it() {
    type Change = fn(&mut ObjectNode);
    let changes: [(&str, Change); 7] = [
        ("position", |bulb| bulb.transform.translation = [0., 2., 0.]),
        ("tags", |bulb| bulb.tags = vec!["lit".into()]),
        ("static", |bulb| {
            for component in &mut bulb.components {
                if let Component::MeshRenderer { is_static, .. } = &mut component.kind {
                    *is_static = true;
                }
            }
        }),
        ("range", |bulb| {
            for component in &mut bulb.components {
                if matches!(component.kind, Component::Light { .. }) {
                    let mut value = serde_json::to_value(&*component).unwrap();
                    value["kind"]["range"] = json!(7.0);
                    *component = serde_json::from_value(value).unwrap();
                }
            }
        }),
        ("added", |bulb| {
            let added = serde_json::from_value(body("bulb-body")).unwrap();
            bulb.components.push(added);
        }),
        ("removed", |bulb| {
            bulb.components
                .retain(|component| !matches!(component.kind, Component::Light { .. }));
        }),
        ("mesh removed", |bulb| {
            bulb.components
                .retain(|component| matches!(component.kind, Component::Light { .. }));
        }),
    ];
    for library in [project(), overridden()] {
        for (name, change) in changes {
            for level in ["lamp", "stall", "street"] {
                let mut files = disk(&library);
                let mut session = town(&library);
                let bulb = at(&session, "main", "stall/Lamp/Bulb").id;
                edit(&mut session, &bulb, change);
                let was = shown(session.scene(), &bulb);
                let before = session.scene().clone();
                apply(&mut session, &mut files, &bulb, level)
                    .unwrap_or_else(|error| panic!("{name} to {level}: {error}"));
                assert_eq!(shown(session.scene(), &bulb), was, "{name} to {level}");
                assert_eq!(count(&session), 0, "{name} to {level}");
                // Another copy of the same prefab has the change too.
                let other = at(&session, "side", "stall/Lamp/Bulb");
                let live = at(&session, "main", "stall/Lamp/Bulb");
                assert_eq!(other.transform, live.transform);
                assert_eq!(other.tags, live.tags);
                let kinds = |object: &ObjectNode| -> Vec<&'static str> {
                    let parts = object.components.iter();
                    parts.map(|item| component_type(&item.kind)).collect()
                };
                assert_eq!(kinds(&other), kinds(&live), "{name} to {level}");
                travel(&mut session, &mut files, true);
                assert_eq!(session.scene(), &before);
                assert_eq!(files, disk(&library));
            }
        }
    }
}

#[test]
fn a_material_moves_into_the_chosen_prefab() {
    for level in ["lamp", "stall", "street"] {
        let library = project();
        let mut files = disk(&library);
        let mut session = town(&library);
        let bulb = at(&session, "main", "stall/Lamp/Bulb");
        let glow = crate::OpaqueMaterial {
            name: Some("Glow".into()),
            emission_intensity: 4.,
            ..Default::default()
        };
        session
            .set_unique_material(
                session.revision(),
                "glow",
                glow.clone(),
                &bulb.id,
                &bulb.components[0].id,
            )
            .unwrap();
        apply(&mut session, &mut files, &bulb.id, level).unwrap();
        assert_eq!(count(&session), 0);
        assert!(!session.scene().materials.contains_key("glow"));
        for root in ["main", "side"] {
            let bulb = at(&session, root, "stall/Lamp/Bulb");
            let id = bulb.components[0].kind.render_geometry().unwrap().1.clone();
            assert_eq!(session.scene().materials[&id.unwrap()], glow, "{root}");
        }
    }
}

#[test]
fn only_a_prefab_that_can_hold_the_value_is_offered() {
    let mut library = project();
    // The Stall adds a body to the Bulb, and gives its Light another shape.
    let mut draft = open(&library, "stall").unwrap();
    let bulb = at(&draft, "stall", "Lamp/Bulb").id;
    edit(&mut draft, &bulb, |bulb| {
        bulb.components
            .push(serde_json::from_value(body("stall-body")).unwrap());
        let light = serde_json::from_value(json!({"id": bulb.components[1].id,
            "enabled": true, "type": "light", "color": [1.0, 1.0, 1.0], "intensity": 1.0,
            "kind": {"type": "spot", "range": 3.0, "inner_degrees": 20.0,
                "outer_degrees": 30.0}}));
        bulb.components[1] = light.unwrap();
    });
    let stall = close(draft).unwrap();
    library.insert("stall", "Assets/stall.prefab", bytes(&stall));

    let mut session = town(&library);
    let offered = |session: &ComponentSession, object: &str| {
        let property = only(session, object);
        let levels = session.prefab_apply_levels(&library, object, &property);
        levels
            .into_iter()
            .map(|level| level.asset)
            .collect::<Vec<_>>()
    };
    // A nested instance's place belongs to the prefab that placed it.
    let lamp = at(&session, "main", "stall/Lamp").id;
    edit(&mut session, &lamp, |lamp| {
        lamp.transform.translation = [9., 0., 0.];
    });
    assert_eq!(offered(&session, &lamp), ["stall", "street"]);
    let stall = at(&session, "main", "stall").id;
    edit(&mut session, &stall, |stall| {
        stall.transform.translation = [9., 0., 0.];
    });
    assert_eq!(offered(&session, &stall), ["street"]);
    assert!(matches!(
        only(&session, &stall),
        PrefabProperty::Transform(PrefabFields::Position)
    ));
    // The Lamp has neither the added body nor a spot Light's range.
    let bulb = at(&session, "corner", "Lamp/Bulb").id;
    edit(&mut session, &bulb, |bulb| {
        let mut value = serde_json::to_value(&bulb.components[2]).unwrap();
        value["mass"] = json!(5.0);
        bulb.components[2] = serde_json::from_value(value).unwrap();
    });
    assert_eq!(offered(&session, &bulb), ["stall"]);
    let bulb = at(&session, "side", "stall/Lamp/Bulb").id;
    edit(&mut session, &bulb, |bulb| {
        let mut value = serde_json::to_value(&bulb.components[1]).unwrap();
        value["kind"]["range"] = json!(5.0);
        bulb.components[1] = serde_json::from_value(value).unwrap();
    });
    assert_eq!(offered(&session, &bulb), ["stall", "street"]);
    // An object reference stays in the scene.
    let bulb = at(&session, "home", "Lamp/Bulb").id;
    let target = child(&session, "home", "Lamp").id.clone();
    edit(&mut session, &bulb, |bulb| {
        bulb.components.push(
            serde_json::from_value(json!({"id": "look", "enabled": true, "type": "look_at",
                "target": target}))
            .unwrap(),
        );
    });
    assert!(offered(&session, &bulb).is_empty());
    let property = only(&session, &bulb);
    let error = session
        .apply_prefab_override_at(
            session.revision(),
            (&bulb, &property),
            "lamp",
            &library,
            |_| Ok(()),
        )
        .unwrap_err();
    assert!(
        error.to_string().contains("can't take this value"),
        "{error}"
    );
    assert_eq!(tint(&at(&session, "post", "Bulb")), WHITE);
}

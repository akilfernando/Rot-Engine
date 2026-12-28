use super::*;
use crate::component_scene::PrefabFields;
use crate::{Scene, Session, Transform};
use serde_json::{json, Value};
use std::sync::Arc;

pub(in crate::component_scene::session) fn bytes(source: &PrefabSource) -> Arc<[u8]> {
    source.bytes().unwrap().into()
}

pub(in crate::component_scene::session) fn file(
    library: &PrefabLibrary,
    asset: &str,
) -> PrefabSource {
    PrefabSource::read_json(&library.files_for_tests(asset)).unwrap()
}

pub(in crate::component_scene::session) fn node(
    id: &str,
    name: &str,
    parent: Option<&str>,
    components: Value,
) -> ObjectNode {
    let mut node: ObjectNode = serde_json::from_value(json!({
        "id": id, "name": name, "enabled": true, "components": components,
        "transform": serde_json::to_value(Transform::default()).unwrap(),
    }))
    .unwrap();
    node.parent = parent.map(str::to_owned);
    node
}

pub(in crate::component_scene::session) fn mesh(id: &str) -> Value {
    mesh_of(id, "plane")
}

fn mesh_of(id: &str, primitive: &str) -> Value {
    json!({"id": id, "enabled": true, "type": "mesh_renderer",
        "geometry": {"type": "primitive", "shape": primitive},
        "tint": [1.0, 1.0, 1.0, 1.0]})
}

pub(in crate::component_scene::session) fn body(id: &str) -> Value {
    json!({"id": id, "enabled": true, "type": "rigid_body", "body_type": "dynamic", "mass": 1.0})
}

pub(in crate::component_scene::session) fn empty() -> ComponentScene {
    ComponentScene::from_legacy(&Session::new(Scene::empty("yard")).unwrap()).unwrap()
}

pub(in crate::component_scene::session) fn prefab(objects: Vec<ObjectNode>) -> PrefabSource {
    let mut scene = empty();
    let root = objects[0].id.clone();
    scene.objects.extend(objects);
    PrefabSource::from_selection(&scene, &root).unwrap()
}

/// Crate and Barrel share a `lid` by name and nothing by ID. Each has two
/// children called `nail`, which nobody can tell apart.
fn project() -> PrefabLibrary {
    let mut library = PrefabLibrary::default();
    let crate_ = prefab(vec![
        node("crate", "Crate", None, json!([mesh("crate-mesh")])),
        node(
            "crate-lid",
            "lid",
            Some("crate"),
            json!([mesh("crate-lid-mesh"), body("crate-lid-body")]),
        ),
        node(
            "crate-label",
            "label",
            Some("crate"),
            json!([mesh("crate-label-mesh")]),
        ),
        node("crate-nail-1", "nail", Some("crate"), json!([])),
        node("crate-nail-2", "nail", Some("crate"), json!([])),
    ]);
    let barrel = prefab(vec![
        node(
            "barrel",
            "Barrel",
            None,
            json!([mesh_of("barrel-mesh", "sphere")]),
        ),
        node(
            "barrel-lid",
            "lid",
            Some("barrel"),
            json!([body("barrel-lid-body"), mesh("barrel-lid-mesh")]),
        ),
        node("barrel-nail-1", "nail", Some("barrel"), json!([])),
        node("barrel-nail-2", "nail", Some("barrel"), json!([])),
        node("barrel-tap", "tap", Some("barrel"), json!([])),
    ]);
    library.insert("crate", "Assets/Crate.prefab", bytes(&crate_));
    library.insert("barrel", "Assets/Barrel.prefab", bytes(&barrel));
    library
}

pub(in crate::component_scene::session) fn place(
    session: &mut ComponentSession,
    library: &PrefabLibrary,
    asset: &str,
    root: &str,
) {
    let resolved = library.resolve(asset).unwrap();
    let parent = session.prefab_root().map(str::to_owned);
    session
        .place_prefab(
            session.revision(),
            asset.into(),
            resolved.hash,
            &resolved.source,
            root,
            Transform {
                translation: [3., 0., 1.],
                ..Transform::default()
            },
            parent,
        )
        .unwrap();
}

fn yard(library: &PrefabLibrary) -> ComponentSession {
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, library, "crate", "box");
    session
}

/// The object called `name` below `root`.
pub(in crate::component_scene::session) fn child<'a>(
    session: &'a ComponentSession,
    root: &str,
    name: &str,
) -> &'a ObjectNode {
    session
        .scene()
        .objects
        .iter()
        .find(|object| object.name == name && object.parent.as_deref() == Some(root))
        .unwrap_or_else(|| panic!("no {name} under {root}"))
}

pub(in crate::component_scene::session) fn object<'a>(
    session: &'a ComponentSession,
    id: &str,
) -> &'a ObjectNode {
    session
        .scene()
        .objects
        .iter()
        .find(|object| object.id == id)
        .unwrap()
}

pub(in crate::component_scene::session) fn edit(
    session: &mut ComponentSession,
    id: &str,
    change: impl FnOnce(&mut ObjectNode),
) {
    let mut object = object(session, id).clone();
    change(&mut object);
    session.put_object(session.revision(), object).unwrap();
}

pub(in crate::component_scene::session) fn set_tint(object: &mut ObjectNode, color: [f32; 4]) {
    for component in &mut object.components {
        if let Component::MeshRenderer { tint, .. } = &mut component.kind {
            *tint = color;
        }
    }
}

pub(in crate::component_scene::session) fn tint(object: &ObjectNode) -> [f32; 4] {
    object
        .components
        .iter()
        .find_map(|component| match component.kind {
            Component::MeshRenderer { tint, .. } => Some(tint),
            _ => None,
        })
        .unwrap()
}

fn swap(
    session: &mut ComponentSession,
    library: &PrefabLibrary,
    roots: &[&str],
    asset: &str,
) -> PrefabChange {
    let plan = session
        .plan_prefab_change(roots, asset, None, library)
        .unwrap();
    session.change_prefab(plan.clone()).unwrap();
    plan
}

pub(in crate::component_scene::session) fn written(scene: &ComponentScene) -> Vec<u8> {
    let mut out = Vec::new();
    scene.write_json(&mut out).unwrap();
    out
}

/// What was dropped, as `object: what`.
fn drops(plan: &PrefabChange) -> Vec<String> {
    plan.dropped
        .iter()
        .map(|item| {
            let what = match &item.change {
                PrefabDropChange::Override(property) => {
                    let text = format!("{property:?}");
                    text.split('(').next().unwrap().to_owned()
                }
                PrefabDropChange::Reference { field, now, .. } => match now {
                    Some(now) => format!("{field} -> {now}"),
                    None => field.clone(),
                },
                other => format!("{other:?}"),
            };
            format!("{}: {what}", item.name)
        })
        .collect()
}

pub(in crate::component_scene::session) const RED: [f32; 4] = [1., 0., 0., 1.];

fn joint_to(id: &str, target: &str) -> ObjectNode {
    node(
        id,
        id,
        None,
        json!([body(&format!("{id}-body")),
            {"id": format!("{id}-joint"), "enabled": true, "type": "joint",
             "connected_body": target}]),
    )
}

fn connected(session: &ComponentSession, id: &str) -> Option<String> {
    object(session, id)
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Joint { connected_body, .. } => Some(connected_body.clone()),
            _ => None,
        })
        .unwrap()
}

fn add(session: &mut ComponentSession, node: ObjectNode) {
    session.put_object(session.revision(), node).unwrap();
}

#[test]
fn a_crate_becomes_a_barrel_in_the_same_place_with_its_matching_changes() {
    let library = project();
    let mut session = yard(&library);
    add(&mut session, node("shelf", "Shelf", None, json!([])));
    edit(&mut session, "box", |root| {
        root.name = "My crate".into();
        root.parent = Some("shelf".into());
        root.tags = vec!["loot".into()];
        set_tint(root, RED);
    });
    let lid = child(&session, "box", "lid").id.clone();
    let label = child(&session, "box", "label").id.clone();
    let nail = child(&session, "box", "nail").id.clone();
    edit(&mut session, &lid, |lid| {
        lid.transform.translation[1] = 2.;
        set_tint(lid, RED);
    });
    edit(&mut session, &label, |label| set_tint(label, RED));
    edit(&mut session, &nail, |nail| {
        nail.transform.translation[0] = 5.
    });
    add(&mut session, joint_to("rope", &lid));
    let before = session.scene().clone();
    let place = before.objects.iter().position(|o| o.id == "box");

    let plan = session
        .plan_prefab_change(&["box"], "barrel", None, &library)
        .unwrap();
    assert_eq!(session.scene(), &before, "planning changes nothing");
    assert_eq!(plan.kept, 4);
    // Two nails on each side: neither is guessed.
    assert_eq!(drops(&plan), ["label: Tint", "nail: Transform"]);
    session.change_prefab(plan).unwrap();

    let root = object(&session, "box");
    let was = before.objects.iter().find(|o| o.id == "box").unwrap();
    assert_eq!(
        (&root.name, &root.parent, &root.transform, &root.tags),
        (&was.name, &was.parent, &was.transform, &was.tags)
    );
    let objects = &session.scene().objects;
    assert_eq!(objects.iter().position(|o| o.id == "box"), place);
    assert_eq!(tint(root), RED);
    let new_lid = child(&session, "box", "lid");
    assert_eq!(new_lid.id, lid);
    assert_eq!(new_lid.transform.translation[1], 2.);
    assert_eq!(tint(new_lid), RED);
    assert_eq!(connected(&session, "rope"), Some(lid));
    child(&session, "box", "tap");
    assert!(objects.iter().all(|object| object.name != "label"));
    assert_eq!(session.scene().prefabs["box"].asset, "barrel");

    // The new link refreshes, saves and reopens like a placed one.
    let after = session.scene().clone();
    assert_eq!(
        ComponentScene::read_json(written(&after).as_slice()).unwrap(),
        after
    );
    session.undo(session.revision()).unwrap();
    assert_eq!(session.scene(), &before);
    session.redo(session.revision()).unwrap();
    assert_eq!(session.scene(), &after);
    let resolved = library.resolve("barrel").unwrap();
    session
        .refresh_prefab(
            session.revision(),
            "barrel",
            &resolved.hash,
            &resolved.source,
        )
        .unwrap();
    assert_eq!(session.scene(), &after);
}

#[test]
fn references_to_a_removed_child_are_emptied_and_listed() {
    let library = project();
    let mut session = yard(&library);
    let label = child(&session, "box", "label").id.clone();
    let lid = child(&session, "box", "lid").id.clone();
    add(
        &mut session,
        node(
            "watcher",
            "Watcher",
            None,
            json!([
                {"id": "group", "enabled": true, "type": "target_group",
                 "members": [{"object": label}, {"object": lid}]},
                {"id": "door", "enabled": true, "type": "script", "source_kind": "asset",
                 "binding": {"object_id": "watcher",
                     "source_id": "door", "enabled": true, "properties": {
                        "opens": {"type": "object_ref", "value": label},
                        "stops": {"type": "object_ref", "value": lid}}}},
                {"id": "show", "enabled": true, "type": "timeline", "duration": 2.0,
                 "activations": [{"target": label, "start": 0.0, "end": 1.0}]},
            ]),
        ),
    );
    let view = crate::component_scene::ThirdPersonFollowView::new(label.clone());
    add(
        &mut session,
        node(
            "eye",
            "Eye",
            None,
            json!([{"id": "eye-camera", "enabled": true, "type": "camera", "view": view}]),
        ),
    );
    // The instance's own changes can name one of its objects too.
    edit(&mut session, &lid, |object| {
        object.components.push(
            serde_json::from_value(json!({"id": "lid-look", "enabled": true,
                "type": "look_at", "target": label}))
            .unwrap(),
        );
    });
    let before = session.scene().clone();
    let plan = swap(&mut session, &library, &["box"], "barrel");
    assert_eq!(
        drops(&plan),
        [
            "lid: target",
            "Watcher: members",
            "Watcher: opens",
            "Watcher: ",
            "Eye: target -> Crate",
        ]
    );
    let watcher = serde_json::to_value(object(&session, "watcher")).unwrap();
    assert_eq!(watcher["components"][0]["members"][0]["object"], json!(lid));
    assert_eq!(
        watcher["components"][1]["binding"]["properties"]["stops"]["value"],
        json!(lid)
    );
    assert_eq!(
        ComponentScene::read_json(written(session.scene()).as_slice()).unwrap(),
        *session.scene()
    );
    session.undo(session.revision()).unwrap();
    assert_eq!(session.scene(), &before);
}

#[test]
fn scene_settings_and_materials_that_used_the_old_prefab_are_cleared() {
    let mut library = project();
    let camera = |id: &str| {
        json!({"id": id, "enabled": true, "type": "camera",
            "view": {"type": "transform_perspective", "vertical_fov_degrees": 40.0}})
    };
    let mut filming = camera("cctv-film-camera");
    filming["output"] = json!({"type": "texture", "name": "screen", "size": [64, 64],
        "format": "rgba8_srgb"});
    let mut post = mesh("cctv-mesh");
    post["static"] = json!(true);
    let cctv = prefab(vec![
        node("cctv", "CCTV", None, json!([post])),
        node(
            "cctv-eye",
            "eye",
            Some("cctv"),
            json!([camera("cctv-camera")]),
        ),
        node("cctv-film", "film", Some("cctv"), json!([filming])),
    ]);
    library.insert("cctv", "Assets/CCTV.prefab", bytes(&cctv));
    let mut scene = empty();
    let digest = "0".repeat(64);
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, &library, "cctv", "pole");
    scene.clone_from(session.scene());
    let find = |scene: &ComponentScene, name: &str| -> ComponentInstance {
        let object = scene.objects.iter().find(|object| object.name == name);
        object.unwrap().components[0].clone()
    };
    scene.gameplay_camera = Some(find(&scene, "eye").id);
    let Component::Camera {
        output: Some(CameraOutput::Texture { name, .. }),
        ..
    } = find(&scene, "film").kind
    else {
        unreachable!()
    };
    let paint = crate::OpaqueMaterial {
        name: Some("Monitor".into()),
        base_color_render_texture: Some(name),
        ..Default::default()
    };
    scene.materials.insert("monitor".into(), paint);
    let mut screen = mesh("tv-mesh");
    screen["material"] = json!("monitor");
    scene.objects.push(node("tv", "TV", None, json!([screen])));
    // The screen must not film itself.
    for component in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
        if let Component::Camera {
            output: Some(CameraOutput::Texture {
                excluded_objects, ..
            }),
            ..
        } = &mut component.kind
        {
            excluded_objects.push("tv".into());
        }
    }
    let post = find(&scene, "CCTV").id;
    scene.baked_lighting = Some(
        serde_json::from_value(json!({"texture": "bake", "inputs": digest, "renderers": [
            {"component": post, "mesh": digest, "vertices": 4, "offset": 0}]}))
        .unwrap(),
    );
    let mut session = ComponentSession::new(scene).unwrap();
    let before = session.scene().clone();
    let plan = swap(&mut session, &library, &["pole"], "barrel");
    assert_eq!(
        drops(&plan),
        [
            "CCTV: BakedLight",
            "eye: GameCamera",
            "Monitor: RenderTexture"
        ]
    );
    assert_eq!(session.scene().gameplay_camera, None);
    assert_eq!(session.scene().baked_lighting, None);
    session.undo(session.revision()).unwrap();
    assert_eq!(session.scene(), &before);
}

#[test]
fn a_variant_of_the_same_base_keeps_every_change_both_ways() {
    let mut library = project();
    let resolved = library.resolve("crate").unwrap();
    let variant = PrefabSource::variant("crate", &resolved, "red-crate", "Red Crate").unwrap();
    let mut draft = ComponentSession::prefab_draft(variant);
    edit(&mut draft, "red-crate", |root| set_tint(root, RED));
    let variant = PrefabSource::from_shared_document(Arc::new(draft.into_scene())).unwrap();
    library.insert("red-crate", "Assets/Red Crate.prefab", bytes(&variant));

    let mut session = yard(&library);
    let nails: Vec<String> = session
        .scene()
        .objects
        .iter()
        .filter(|object| object.name == "nail")
        .map(|object| object.id.clone())
        .collect();
    edit(&mut session, &nails[1], |nail| {
        nail.name = "nail".into();
        nail.transform.translation[0] = 5.;
    });
    let label = child(&session, "box", "label").id.clone();
    edit(&mut session, &label, |label| {
        label.components.clear();
    });
    add(&mut session, joint_to("rope", "box"));
    let before = session.scene().clone();
    let ids = |session: &ComponentSession| -> Vec<String> {
        let objects = &session.scene().objects;
        objects.iter().map(|object| object.id.clone()).collect()
    };
    let old_ids = ids(&session);
    let plan = swap(&mut session, &library, &["box"], "red-crate");
    assert_eq!(drops(&plan), Vec::<String>::new());
    assert_eq!(plan.kept, 2);
    // Same names twice, and still told apart by the object they come from.
    assert_eq!(ids(&session), old_ids);
    assert_eq!(object(&session, &nails[1]).transform.translation[0], 5.);
    assert!(object(&session, &label).components.is_empty());
    assert_eq!(tint(object(&session, "box")), RED);
    let plan = swap(&mut session, &library, &["box"], "crate");
    assert!(plan.dropped.is_empty());
    assert_eq!(session.scene().objects, before.objects);
}

#[test]
fn a_nested_instance_changes_in_prefab_mode_and_a_loop_is_refused() {
    let mut library = project();
    let mut draft =
        ComponentSession::prefab_draft(prefab(vec![node("shop", "Shop", None, json!([]))]));
    place(&mut draft, &library, "crate", "stock");
    let shop = PrefabSource::from_shared_document(Arc::new(draft.into_scene())).unwrap();
    library.insert("shop", "Assets/Shop.prefab", bytes(&shop));

    // In a scene the inner crate is part of the shop.
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, &library, "shop", "corner");
    let inner = child(&session, "corner", "Crate").id.clone();
    let message = |result: Result<PrefabChange, SceneError>| result.err().unwrap().to_string();
    let text = message(session.plan_prefab_change(&[&inner], "barrel", None, &library));
    assert!(text.contains("Crate belongs to Shop"), "{text}");

    // In Prefab Mode it is an instance of its own.
    let mut draft = ComponentSession::prefab_draft(file(&library, "shop"));
    let lid = child(&draft, "stock", "lid").id.clone();
    edit(&mut draft, &lid, |lid| set_tint(lid, RED));
    let text = message(draft.plan_prefab_change(&["stock"], "shop", Some("shop"), &library));
    assert!(text.contains("Shop"), "{text}");
    let plan = draft
        .plan_prefab_change(&["stock"], "barrel", Some("shop"), &library)
        .unwrap();
    draft.change_prefab(plan).unwrap();
    assert_eq!(tint(object(&draft, &lid)), RED);
    let shop = PrefabSource::from_shared_document(Arc::new(draft.into_scene())).unwrap();
    library.insert("shop", "Assets/Shop.prefab", bytes(&shop));
    let resolved = library.resolve("shop").unwrap();
    let names: Vec<&str> = resolved
        .source
        .scene()
        .objects
        .iter()
        .map(|object| object.name.as_str())
        .collect();
    assert!(names.contains(&"tap") && !names.contains(&"label"));

    // A placed Shop can itself become another prefab, nested objects and all.
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, &library, "shop", "corner");
    swap(&mut session, &library, &["corner"], "crate");
    child(&session, "corner", "label");

    // A Prefab Variant stays linked to its base.
    let base = library.resolve("crate").unwrap();
    let variant = PrefabSource::variant("crate", &base, "red-crate", "Red Crate").unwrap();
    let draft = ComponentSession::prefab_draft(variant);
    let text = message(draft.plan_prefab_change(&["red-crate"], "barrel", None, &library));
    assert!(text.contains("keeps its base"), "{text}");
}

#[test]
fn several_instances_change_in_one_undo_step() {
    let library = project();
    let mut session = yard(&library);
    place(&mut session, &library, "crate", "box-2");
    place(&mut session, &library, "barrel", "keg");
    let label = child(&session, "box-2", "label").id.clone();
    add(&mut session, joint_to("rope", "box"));
    edit(&mut session, &label, |label| set_tint(label, RED));
    let before = session.scene().clone();
    let undo = session.undo.len();
    let plan = swap(
        &mut session,
        &library,
        &["box", "keg", "box-2", "box"],
        "barrel",
    );
    assert_eq!(plan.roots, ["box", "box-2"]);
    assert_eq!(session.undo.len(), undo + 1);
    for root in ["box", "box-2"] {
        child(&session, root, "tap");
        assert_eq!(session.scene().prefabs[root].asset, "barrel");
    }
    session.undo(session.revision()).unwrap();
    assert_eq!(session.scene(), &before);

    // One that already has the prefab is no change at all.
    let revision = session.revision();
    let plan = swap(&mut session, &library, &["keg"], "barrel");
    assert!(plan.roots.is_empty());
    assert_eq!(session.revision(), revision);
    let plan = session
        .plan_prefab_change(&["box"], "barrel", None, &library)
        .unwrap();
    edit(&mut session, "keg", |keg| keg.name = "Keg".into());
    assert!(
        session.change_prefab(plan).is_err(),
        "planned before an edit"
    );
}

#[test]
fn an_added_component_that_does_not_fit_is_listed_and_the_rest_stays() {
    let mut library = project();
    let heavy = prefab(vec![node(
        "heavy",
        "Heavy",
        None,
        json!([mesh("heavy-mesh"), body("heavy-body")]),
    )]);
    library.insert("heavy", "Assets/Heavy.prefab", bytes(&heavy));
    let mut session = yard(&library);
    edit(&mut session, "box", |root| {
        set_tint(root, RED);
        root.components
            .push(serde_json::from_value(body("my-body")).unwrap());
        root.components.push(
            serde_json::from_value(json!({"id": "my-ears", "enabled": true,
                "type": "audio_listener"}))
            .unwrap(),
        );
    });
    let plan = swap(&mut session, &library, &["box"], "heavy");
    assert_eq!(drops(&plan), ["Crate: Added"]);
    let root = object(&session, "box");
    assert_eq!(tint(root), RED);
    assert_eq!(root.components.len(), 3);
    assert!(root.components.iter().any(|item| item.id == "my-ears"));
}

#[test]
fn a_missing_old_prefab_can_be_replaced_and_changing_back_works() {
    let mut library = project();
    let material = |scene: &mut ComponentScene, root: &str| {
        scene.materials.insert("paint".into(), Default::default());
        for object in &mut scene.objects {
            for component in &mut object.components {
                if let Component::MeshRenderer { material, .. } = &mut component.kind {
                    *material = Some("paint".into());
                }
            }
        }
        PrefabSource::from_selection(scene, root).unwrap()
    };
    let mut scene = file(&library, "crate").scene().clone();
    let painted = material(&mut scene, "crate");
    library.insert("crate", "Assets/Crate.prefab", bytes(&painted));
    let mut session = yard(&library);
    let before = session.scene().clone();
    let mut without = PrefabLibrary::default();
    without.insert(
        "barrel",
        "Assets/Barrel.prefab",
        library.files_for_tests("barrel"),
    );
    swap(&mut session, &without, &["box"], "barrel");
    assert!(session.scene().materials.is_empty(), "no unused material");
    let plan = swap(&mut session, &library, &["box"], "crate");
    assert!(plan.dropped.is_empty());
    assert_eq!(session.scene().materials, before.materials);
    let resolved = library.resolve("crate").unwrap();
    session
        .refresh_prefab(
            session.revision(),
            "crate",
            &resolved.hash,
            &resolved.source,
        )
        .unwrap();
}

#[test]
fn a_position_override_is_kept_on_a_nested_child_by_its_path_of_names() {
    let mut library = project();
    let shelf = |root: &str, asset: &str, library: &PrefabLibrary| {
        let mut draft =
            ComponentSession::prefab_draft(prefab(vec![node(root, root, None, json!([]))]));
        place(&mut draft, library, asset, "held");
        PrefabSource::from_shared_document(Arc::new(draft.into_scene())).unwrap()
    };
    let old = shelf("old-shelf", "crate", &library);
    let new = shelf("new-shelf", "crate", &library);
    library.insert("old-shelf", "Assets/Old Shelf.prefab", bytes(&old));
    library.insert("new-shelf", "Assets/New Shelf.prefab", bytes(&new));
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, &library, "old-shelf", "shelf");
    let held = child(&session, "shelf", "Crate").id.clone();
    let label = child(&session, &held, "label").id.clone();
    edit(&mut session, &label, |label| {
        label.transform.translation[2] = 4.
    });
    let plan = swap(&mut session, &library, &["shelf"], "new-shelf");
    assert!(plan.dropped.is_empty());
    let label = object(&session, &label);
    assert_eq!(label.transform.translation[2], 4.);
    let part = session.scene().prefabs["shelf"]
        .parts
        .values()
        .find(|part| part.object == label.id)
        .unwrap();
    assert!(part.transform_overrides.contains(&PrefabFields::Position));
}

/// The eye is matched, but its camera now draws into a picture, which a
/// Camera Area cannot show.
#[test]
fn a_reference_a_matched_object_no_longer_suits_is_emptied_and_listed() {
    let mut library = project();
    let pole = |root: &str, output: Option<Value>| {
        let mut camera = json!({"id": format!("{root}-camera"), "enabled": true,
            "type": "camera",
            "view": {"type": "transform_perspective", "vertical_fov_degrees": 40.0}});
        if let Some(output) = output {
            camera["output"] = output;
        }
        prefab(vec![
            node(root, root, None, json!([])),
            node(&format!("{root}-eye"), "eye", Some(root), json!([camera])),
        ])
    };
    library.insert("pole", "Assets/Pole.prefab", bytes(&pole("pole", None)));
    let film = json!({"type": "texture", "name": "screen", "size": [64, 64],
        "format": "rgba8_srgb"});
    library.insert(
        "film",
        "Assets/Film.prefab",
        bytes(&pole("film", Some(film))),
    );
    let mut session = ComponentSession::new(empty()).unwrap();
    place(&mut session, &library, "pole", "post");
    let eye = child(&session, "post", "eye").clone();
    let area = json!([{"id": "area", "enabled": true, "type": "camera_area",
        "camera": eye.components[0].id, "target": eye.id}]);
    add(&mut session, node("hall", "Hall", None, area));
    let before = session.scene().clone();
    let plan = swap(&mut session, &library, &["post"], "film");
    assert_eq!(drops(&plan), ["Hall: camera"]);
    let kept = child(&session, "post", "eye");
    assert_eq!(
        (&kept.id, &kept.components[0].id),
        (&eye.id, &eye.components[0].id)
    );
    session.undo(session.revision()).unwrap();
    assert_eq!(session.scene(), &before);
}

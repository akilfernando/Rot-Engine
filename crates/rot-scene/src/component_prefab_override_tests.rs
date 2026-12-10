//! Apply and Revert for the tracked kinds beyond transform, tint and
//! material: tags, the physics layer and Script property values.
use super::*;
use crate::component_scene::{
    ComponentInstance, ComponentSession, PrefabFileEdit, ScriptMovement, ScriptSourceKind,
};
use crate::physics_settings::PhysicsSettings;
use crate::{BehaviorBinding, Scene, Session};
use std::cell::RefCell;

fn script(session: &ComponentSession, object: &str) -> BTreeMap<String, PropertyValue> {
    let object = session
        .scene()
        .objects
        .iter()
        .find(|item| item.id == object)
        .unwrap();
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Script { binding, .. } => Some(binding.properties.clone()),
            _ => None,
        })
        .unwrap()
}

fn object(session: &ComponentSession, id: &str) -> ObjectNode {
    session
        .scene()
        .objects
        .iter()
        .find(|item| item.id == id)
        .unwrap()
        .clone()
}

#[test]
fn tags_layer_and_script_values_apply_and_revert_one_step_each() {
    let mut settings = PhysicsSettings::default();
    settings.set_layer_name(1, Some("Enemy".into())).unwrap();
    let enemy = settings.assignment(1).unwrap();

    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.objects[0].tags.push("source-tag".into());
    scene.objects[0].components.push(ComponentInstance {
        id: "script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("left".into()),
                source_id: "mover".into(),
                enabled: true,
                properties: [("speed".to_owned(), PropertyValue::Number(1.0))].into(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: Some(ScriptSourceKind::Asset),
            movement: ScriptMovement::Ordinary,
        },
    });
    let mut session = ComponentSession::new(scene).unwrap();
    let source = PrefabSource::from_selection(session.scene(), "left").unwrap();
    let file = RefCell::new(None::<Arc<[u8]>>);
    let publish = |edit: &PrefabFileEdit| {
        let mut live = file.borrow_mut();
        if *live != edit.before {
            return Err(SceneError::Conflict);
        }
        *live = edit.after.clone();
        Ok(())
    };
    let path = "Assets/Mover.prefab";
    session
        .link_prefab(0, "mover".into(), path.into(), &source, publish)
        .unwrap();
    let hash = session.scene().prefabs["left"].source_hash.clone();
    session
        .place_prefab(
            session.revision(),
            "mover".into(),
            hash,
            &source,
            "second",
            Transform::default(),
            None,
        )
        .unwrap();
    let script_id = session.scene().prefabs["second"].parts["left"].components["script"].clone();

    // Change all three kinds on the second instance.
    let mut edited = object(&session, "second");
    edited.tags = vec!["changed".into()];
    edited.set_layer_assignment(enemy);
    let Some(Component::Script { binding, .. }) = edited
        .components
        .iter_mut()
        .find(|component| component.id == script_id)
        .map(|component| &mut component.kind)
    else {
        panic!("a Script")
    };
    binding
        .properties
        .insert("speed".into(), PropertyValue::Number(4.0));
    binding
        .properties
        .insert("label".into(), PropertyValue::Text("local".into()));
    binding.properties.insert(
        "target".into(),
        PropertyValue::ObjectRef(Some("right".into())),
    );
    session.put_object(session.revision(), edited).unwrap();
    let part = &session.scene().prefabs["second"].parts["left"];
    assert_eq!(
        part.tag_override.as_deref(),
        Some(&["changed".to_owned()][..])
    );
    assert_eq!(part.layer_override, Some(enemy));
    assert_eq!(part.script_overrides["script"].len(), 3);

    // Revert one Script value: the prefab's value comes back, the rest stay.
    let current = PrefabSource::read_json(file.borrow().as_ref().unwrap()).unwrap();
    let current_hash = session.scene().prefabs["second"].source_hash.clone();
    let steps = session.history_position().0;
    session
        .revert_prefab_override(
            session.revision(),
            "second",
            "second",
            &PrefabProperty::Script(script_id.clone(), "speed".into()),
            &current,
            &current_hash,
        )
        .unwrap();
    assert_eq!(session.history_position().0, steps + 1);
    assert_eq!(
        script(&session, "second")["speed"],
        PropertyValue::Number(1.0)
    );
    assert_eq!(
        script(&session, "second")["label"],
        PropertyValue::Text("local".into())
    );
    assert!(session
        .revert_prefab_override(
            session.revision(),
            "second",
            "second",
            &PrefabProperty::Script(script_id.clone(), "speed".into()),
            &current,
            &current_hash,
        )
        .is_err());

    // Revert the tags.
    session
        .revert_prefab_override(
            session.revision(),
            "second",
            "second",
            &PrefabProperty::Tags,
            &current,
            &current_hash,
        )
        .unwrap();
    assert_eq!(object(&session, "second").tags, ["source-tag"]);
    assert!(session.scene().prefabs["second"].parts["left"]
        .tag_override
        .is_none());

    // Apply the layer: the file and the other instance follow.
    let before_apply = session.scene().clone();
    let original = file.borrow().clone().unwrap();
    session
        .apply_prefab_override(
            session.revision(),
            "second",
            "second",
            &PrefabProperty::Layer,
            original.clone(),
            path.into(),
            publish,
        )
        .unwrap();
    assert_eq!(object(&session, "left").layer_assignment(), enemy);
    assert!(session.scene().prefabs["second"].parts["left"]
        .layer_override
        .is_none());
    let applied = PrefabSource::read_json(file.borrow().as_ref().unwrap()).unwrap();
    assert_eq!(applied.scene().objects[0].layer_assignment(), enemy);

    // Apply a Script value; an object reference is refused and changes nothing.
    let bytes = file.borrow().clone().unwrap();
    session
        .apply_prefab_override(
            session.revision(),
            "second",
            "second",
            &PrefabProperty::Script(script_id.clone(), "label".into()),
            bytes.clone(),
            path.into(),
            publish,
        )
        .unwrap();
    assert_eq!(
        script(&session, "left")["label"],
        PropertyValue::Text("local".into())
    );
    let unchanged = session.scene().clone();
    let bytes = file.borrow().clone().unwrap();
    let refused = session.apply_prefab_override(
        session.revision(),
        "second",
        "second",
        &PrefabProperty::Script(script_id, "target".into()),
        bytes.clone(),
        path.into(),
        publish,
    );
    assert!(refused
        .unwrap_err()
        .to_string()
        .contains("object reference"));
    assert_eq!(session.scene(), &unchanged);
    assert_eq!(file.borrow().as_ref().unwrap(), &bytes);

    // Undo puts the file and both instances back, one step per apply.
    for _ in 0..2 {
        session
            .move_history(session.revision(), true, |edit| {
                publish(edit)?;
                Ok(edit.path_hint.clone())
            })
            .unwrap();
    }
    assert_eq!(session.scene(), &before_apply);
    assert_eq!(file.borrow().as_ref().unwrap(), &original);
}

#[test]
fn a_script_curve_override_reverts_and_applies_as_one_value() {
    let curve = |end: f64| {
        PropertyValue::Curve(crate::Curve {
            keys: vec![
                crate::CurveKey::new(0.0, 0.0, crate::CurveEase::EaseOut),
                crate::CurveKey::new(1.0, end, crate::CurveEase::Linear),
            ],
        })
    };
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    scene.objects[0].components.push(ComponentInstance {
        id: "script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("left".into()),
                source_id: "jumper".into(),
                enabled: true,
                properties: [("jump".to_owned(), curve(1.0))].into(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: Some(ScriptSourceKind::Asset),
            movement: ScriptMovement::Ordinary,
        },
    });
    let mut session = ComponentSession::new(scene).unwrap();
    let source = PrefabSource::from_selection(session.scene(), "left").unwrap();
    let file = RefCell::new(None::<Arc<[u8]>>);
    let publish = |edit: &PrefabFileEdit| {
        let mut live = file.borrow_mut();
        if *live != edit.before {
            return Err(SceneError::Conflict);
        }
        *live = edit.after.clone();
        Ok(())
    };
    let path = "Assets/Jumper.prefab";
    session
        .link_prefab(0, "jumper".into(), path.into(), &source, publish)
        .unwrap();
    let hash = session.scene().prefabs["left"].source_hash.clone();
    session
        .place_prefab(
            session.revision(),
            "jumper".into(),
            hash,
            &source,
            "second",
            Transform::default(),
            None,
        )
        .unwrap();
    let script_id = session.scene().prefabs["second"].parts["left"].components["script"].clone();
    let set_curve = |session: &mut ComponentSession, value: PropertyValue| {
        let mut edited = object(session, "second");
        let Some(Component::Script { binding, .. }) = edited
            .components
            .iter_mut()
            .find(|component| component.id == script_id)
            .map(|component| &mut component.kind)
        else {
            panic!("a Script")
        };
        binding.properties.insert("jump".into(), value);
        session.put_object(session.revision(), edited).unwrap();
    };
    set_curve(&mut session, curve(3.0));
    assert_eq!(
        session.scene().prefabs["second"].parts["left"].script_overrides["script"]["jump"],
        Some(curve(3.0))
    );

    // Revert: the prefab's whole curve comes back, in one step.
    let current = PrefabSource::read_json(file.borrow().as_ref().unwrap()).unwrap();
    let current_hash = session.scene().prefabs["second"].source_hash.clone();
    let steps = session.history_position().0;
    session
        .revert_prefab_override(
            session.revision(),
            "second",
            "second",
            &PrefabProperty::Script(script_id.clone(), "jump".into()),
            &current,
            &current_hash,
        )
        .unwrap();
    assert_eq!(session.history_position().0, steps + 1);
    assert_eq!(script(&session, "second")["jump"], curve(1.0));

    // Apply: the file and the other instance take the curve.
    set_curve(&mut session, curve(5.0));
    let bytes = file.borrow().clone().unwrap();
    session
        .apply_prefab_override(
            session.revision(),
            "second",
            "second",
            &PrefabProperty::Script(script_id.clone(), "jump".into()),
            bytes,
            path.into(),
            publish,
        )
        .unwrap();
    assert_eq!(script(&session, "left")["jump"], curve(5.0));
    let applied = PrefabSource::read_json(file.borrow().as_ref().unwrap()).unwrap();
    let saved = applied.scene().objects[0]
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Script { binding, .. } => binding.properties.get("jump").cloned(),
            _ => None,
        });
    assert_eq!(saved, Some(curve(5.0)));
}

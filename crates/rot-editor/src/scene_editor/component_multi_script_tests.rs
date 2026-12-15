use super::super::{MultiInspector, Properties};
use super::*;
use crate::scene_editor::component_inspector::AddComponent;
use rot_scene::component_scene::{
    Component, ComponentScene, ComponentSession, ObjectNode, ScriptFile,
};
use std::sync::Arc;

/// `speed` 5, a list of waypoints and a prop asset.
fn declared() -> ScriptProperties {
    ScriptProperties {
        fields: vec![
            ("speed".into(), PropertyValue::Number(5.0)),
            ("waypoints".into(), PropertyValue::ObjectList(Vec::new())),
            ("prop".into(), PropertyValue::AssetRef(None)),
        ],
        ..Default::default()
    }
}

fn scripts(source: &str) -> BTreeMap<String, Metadata> {
    [(source.to_owned(), Arc::new(Ok(Some(declared()))))].into()
}

/// Three objects running `sources[n]`, each with `speeds[n]` saved when it
/// is `Some`.
fn scene(sources: [&str; 3], speeds: [Option<f64>; 3]) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&rot_scene::Session::new(rot_scene::Scene::demo()).unwrap())
            .unwrap();
    for (index, object) in scene.objects.iter_mut().take(3).enumerate() {
        let mut script = AddComponent::Script {
            source: sources[index].into(),
            owner: object.id.clone(),
        }
        .instance(format!("script-{index}"));
        if let (Component::Script { binding, .. }, Some(speed)) = (&mut script.kind, speeds[index])
        {
            binding
                .properties
                .insert("speed".into(), PropertyValue::Number(speed));
        }
        object.components = vec![script];
    }
    for source in sources {
        scene.script_files.insert(
            source.into(),
            ScriptFile {
                asset_id: source.into(),
                path: format!("Assets/{source}.lua"),
                text: "return {}".into(),
            },
        );
    }
    scene
}

fn batch(scene: &ComponentScene) -> MultiInspector {
    let objects: Vec<&ObjectNode> = scene.objects.iter().take(3).collect();
    MultiInspector::new(objects.into_iter()).unwrap()
}

fn fields(batch: &mut MultiInspector) -> &mut Fields {
    let Properties::Script(fields) = &mut batch.components[0].properties else {
        panic!("shared script")
    };
    fields
}

fn declared_of(name: &str) -> Declared {
    Declared {
        default: declared()
            .fields
            .into_iter()
            .find(|(field, _)| field == name)
            .unwrap()
            .1,
        hint: None,
    }
}

fn number_parts(value: &PropertyValue) -> Vec<f64> {
    match value {
        PropertyValue::Number(number) => vec![*number],
        _ => Vec::new(),
    }
}

fn commit(scene: &ComponentScene, batch: &MultiInspector) -> ComponentSession {
    let mut session = ComponentSession::new(scene.clone()).unwrap();
    let edited = scene.objects[..3]
        .iter()
        .map(|object| batch.edit(object))
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(session.put_objects(0, edited).unwrap(), 1);
    session
}

fn saved(session: &ComponentSession, index: usize, name: &str) -> Option<PropertyValue> {
    let Component::Script { binding, .. } = &session.scene().objects[index].components[0].kind
    else {
        panic!("script")
    };
    binding.properties.get(name).cloned()
}

/// Draw the shared fields once and return the text they paint.
fn painted(fields: &mut Fields, scripts: &BTreeMap<String, Metadata>) -> Vec<String> {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        fields.show(ui, scripts, None);
    });
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_number_property_typed_once_is_saved_on_three_objects_as_one_undo_step() {
    let scene = scene(["mover"; 3], [Some(1.0), Some(2.0), None]);
    let mut batch = batch(&scene);
    let numbers = fields(&mut batch).numbers("speed", &declared_of("speed"), number_parts);
    assert!(numbers[0].common.is_none(), "mixed speed");
    numbers[0].text = "8".into();
    let mut session = commit(&scene, &batch);
    for index in 0..3 {
        assert_eq!(
            saved(&session, index, "speed"),
            Some(PropertyValue::Number(8.0))
        );
    }
    assert_eq!(session.history_position(), (1, 1));
    session.undo(1).unwrap();
    assert_eq!(session.scene(), &scene);
}

#[test]
fn an_object_without_an_override_shows_the_default() {
    // One object saved the default explicitly; two saved nothing.
    let scene = scene(["mover"; 3], [Some(5.0), None, None]);
    let mut batch = batch(&scene);
    let fields = fields(&mut batch);
    assert_eq!(
        fields.common(&declared_of("speed"), "speed"),
        Some(PropertyValue::Number(5.0))
    );
    let numbers = fields.numbers("speed", &declared_of("speed"), number_parts);
    assert_eq!(numbers[0].common, Some(5.0));
    assert_eq!(numbers[0].text, "5", "the field shows the default");
    // A relative edit counts from the default where nothing is saved.
    numbers[0].text = "+=1".into();
    let session = commit(&scene, &batch);
    for index in 0..3 {
        assert_eq!(
            saved(&session, index, "speed"),
            Some(PropertyValue::Number(6.0))
        );
    }
}

#[test]
fn a_list_property_is_shown_as_edited_one_object_at_a_time() {
    let scene = scene(["mover"; 3], [None; 3]);
    let mut batch = batch(&scene);
    let texts = painted(fields(&mut batch), &scripts("mover"));
    assert!(texts.iter().any(|text| text == "waypoints"), "{texts:?}");
    assert!(
        texts
            .iter()
            .any(|text| text == Text::ScriptEditOneAtATime.plain()),
        "{texts:?}"
    );
    assert!(
        !texts
            .iter()
            .any(|text| text.starts_with(Text::ListAddEntry.plain())),
        "no list buttons: {texts:?}"
    );
    assert!(!fields(&mut batch).dirty());
}

#[test]
fn objects_with_different_scripts_show_enabled_only() {
    let scene = scene(["mover", "mover", "spinner"], [Some(1.0); 3]);
    let mut batch = batch(&scene);
    let fields = fields(&mut batch);
    assert_eq!(fields.source, None);
    let texts = painted(fields, &scripts("mover"));
    assert!(!texts.iter().any(|text| text == "speed"), "{texts:?}");
    assert!(!fields.dirty());
    let edited = batch.edit(&scene.objects[0]).unwrap();
    assert_eq!(edited, scene.objects[0], "nothing to write");
}

#[test]
fn a_reference_property_is_set_to_one_asset_on_all_three() {
    let scene = scene(["mover"; 3], [Some(1.0), None, Some(3.0)]);
    let mut batch = batch(&scene);
    fields(&mut batch).choose(
        "prop",
        declared_of("prop"),
        PropertyValue::AssetRef(Some("crate-mesh".into())),
    );
    let mut session = commit(&scene, &batch);
    for index in 0..3 {
        assert_eq!(
            saved(&session, index, "prop"),
            Some(PropertyValue::AssetRef(Some("crate-mesh".into())))
        );
    }
    // Each object keeps its own speed.
    assert_eq!(
        saved(&session, 0, "speed"),
        Some(PropertyValue::Number(1.0))
    );
    assert_eq!(saved(&session, 1, "speed"), None);
    session.undo(1).unwrap();
    assert_eq!(session.scene(), &scene);
}

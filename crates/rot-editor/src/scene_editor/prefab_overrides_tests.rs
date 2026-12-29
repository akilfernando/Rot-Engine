//! The Overrides list on a copy of `examples/content/nested-prefabs`.
use super::*;
use crate::scene_editor::component_workspace::prefab_marks::tests::{
    child_named, index_of, sample_editor, LANTERN, STALL,
};
use crate::workspace::Action;
use rot_scene::component_scene::{ComponentInstance, ObjectNode, PrefabPart};

fn put(editor: &mut ComponentWorkspace, object: ObjectNode) {
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.refresh();
}

fn labels(editor: &ComponentWorkspace, root: &str) -> Vec<String> {
    editor
        .override_rows(root)
        .into_iter()
        .map(|row| row.label)
        .collect()
}

fn tint(object: &ObjectNode) -> [f32; 4] {
    object
        .components
        .iter()
        .find_map(|component| match component.kind {
            Component::MeshRenderer { tint, .. } => Some(tint),
            _ => None,
        })
        .unwrap()
}

/// Change the square Lantern's Flame position and scale, its Post's tint,
/// and its root's tags and layer.
fn change_square_lantern(editor: &mut ComponentWorkspace) {
    let flame = child_named(editor, "square-lantern", "Flame");
    let mut object = editor.session.scene().objects[flame].clone();
    object.transform.translation[1] = 1.9;
    object.transform.scale = [0.5, 0.4, 0.5];
    put(editor, object);
    let post = child_named(editor, "square-lantern", "Post");
    let mut object = editor.session.scene().objects[post].clone();
    for component in &mut object.components {
        if let Component::MeshRenderer { tint, .. } = &mut component.kind {
            *tint = [0.1, 0.5, 0.9, 1.0];
        }
    }
    put(editor, object);
    let root = index_of(editor, "square-lantern");
    let mut object = editor.session.scene().objects[root].clone();
    object.tags = vec!["Lit".into()];
    let mut settings = rot_scene::physics_settings::PhysicsSettings::default();
    settings.set_layer_name(1, Some("Props".into())).unwrap();
    object.set_layer_assignment(settings.assignment(1).unwrap());
    put(editor, object);
}

#[test]
fn the_list_matches_each_tracked_kind_with_apply_and_revert_as_single_steps() {
    let (_folder, mut editor) = sample_editor();
    let prefab_path = editor.path.parent().unwrap().join("Assets/Lantern.prefab");
    let original_prefab = std::fs::read(&prefab_path).unwrap();
    assert!(labels(&editor, "square-lantern").is_empty());
    change_square_lantern(&mut editor);
    assert_eq!(
        labels(&editor, "square-lantern"),
        [
            "Lantern · Tags",
            "Lantern · Layer",
            "Post · Tint",
            "Flame · Position",
            "Flame · Scale",
        ]
    );
    let rows = editor.override_rows("square-lantern");
    assert!(rows.iter().all(|row| row.apply_blocked.is_none()));
    let changed = editor.session.scene().clone();

    // Revert one row: one Undo step, and only that value returns.
    let steps = editor.session.history_position().0;
    editor.change_override_row(&rows[4], false).unwrap();
    assert_eq!(editor.session.history_position().0, steps + 1);
    let flame = child_named(&editor, "square-lantern", "Flame");
    assert_eq!(
        editor.session.scene().objects[flame].transform.scale,
        [0.3, 0.25, 0.3]
    );
    assert_eq!(
        editor.session.scene().objects[flame].transform.translation[1],
        1.9
    );
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &changed);

    // Apply one row: the file and every Lantern follow, in one Undo step.
    editor.change_override_row(&rows[2], true).unwrap();
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert_ne!(std::fs::read(&prefab_path).unwrap(), original_prefab);
    let east_post = {
        let lantern = child_named(&editor, "east-stall", "Lantern");
        let id = editor.session.scene().objects[lantern].id.clone();
        child_named(&editor, &id, "Post")
    };
    assert_eq!(
        tint(&editor.session.scene().objects[east_post]),
        [0.1, 0.5, 0.9, 1.0]
    );
    assert_eq!(labels(&editor, "square-lantern").len(), 4);
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &changed);
    assert_eq!(std::fs::read(&prefab_path).unwrap(), original_prefab);

    // Revert All is one Undo step.
    assert_eq!(
        editor
            .change_all_overrides("square-lantern", false)
            .unwrap(),
        0
    );
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert_eq!(
        editor.session.history_label(true),
        Some("Revert All Overrides")
    );
    assert!(labels(&editor, "square-lantern").is_empty());
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &changed);

    // Apply All is one Undo step that writes the prefab once per value and
    // puts it back on Undo.
    assert_eq!(
        editor.change_all_overrides("square-lantern", true).unwrap(),
        0
    );
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert_eq!(
        editor.session.history_label(true),
        Some("Apply All Overrides")
    );
    assert!(labels(&editor, "square-lantern").is_empty());
    let applied =
        rot_scene::component_scene::PrefabSource::read_json(&std::fs::read(&prefab_path).unwrap())
            .unwrap();
    assert_eq!(applied.scene().objects[0].tags, ["Lit"]);
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &changed);
    assert_eq!(std::fs::read(&prefab_path).unwrap(), original_prefab);
    editor.command(Action::Redo);
    assert!(labels(&editor, "square-lantern").is_empty());
}

#[test]
fn nested_prefab_mode_and_missing_source_rules_hold_in_the_list() {
    let (_folder, mut editor) = sample_editor();

    // A value on the inner Lantern of a Market Stall: Revert works, Apply
    // is refused with the reason, and Apply All leaves it.
    let lantern = child_named(&editor, "east-stall", "Lantern");
    let lantern = editor.session.scene().objects[lantern].id.clone();
    let flame = child_named(&editor, &lantern, "Flame");
    let mut object = editor.session.scene().objects[flame].clone();
    object.transform.scale = [0.6, 0.6, 0.6];
    put(&mut editor, object);
    let rows = editor.override_rows("east-stall");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].label, "Flame · Scale");
    assert_eq!(
        rows[0].apply_blocked.as_deref(),
        Some("This comes from the inner prefab Lantern. Open that prefab to change it.")
    );
    let steps = editor.session.history_position().0;
    assert!(editor.change_override_row(&rows[0], true).is_err());
    assert_eq!(editor.change_all_overrides("east-stall", true).unwrap(), 1);
    assert_eq!(editor.session.history_position().0, steps);
    editor.change_override_row(&rows[0], false).unwrap();
    assert!(editor.override_rows("east-stall").is_empty());

    // In Prefab Mode, Apply is refused with the existing reason; Revert works.
    editor.open_prefab_stage(STALL).unwrap();
    let flame = child_named(&editor, "stall-lantern", "Flame");
    let mut object = editor.session.scene().objects[flame].clone();
    object.transform.scale = [0.7, 0.7, 0.7];
    put(&mut editor, object);
    let rows = editor.override_rows("stall-lantern");
    assert_eq!(rows.len(), 1);
    let refused = editor.change_override_row(&rows[0], true).unwrap_err();
    assert!(refused
        .to_string()
        .ends_with("Apply isn't available in Prefab Mode. Open Lantern.prefab to change it."));
    assert_eq!(
        editor.change_all_overrides("stall-lantern", false).unwrap(),
        0
    );
    assert!(editor.override_rows("stall-lantern").is_empty());
    editor.command(Action::Undo);
    assert_eq!(editor.override_rows("stall-lantern").len(), 1);
    editor.command(Action::Undo);
    editor.leave_prefab_stage().unwrap();

    // A missing prefab file: the values are still listed, and neither
    // Apply nor Revert can run.
    change_square_lantern(&mut editor);
    editor.prefab_files.remove(LANTERN);
    let rows = editor.override_rows("square-lantern");
    assert_eq!(rows.len(), 5);
    let before = editor.session.scene().clone();
    assert!(editor.change_override_row(&rows[0], false).is_err());
    assert!(editor
        .change_all_overrides("square-lantern", false)
        .is_err());
    assert_eq!(editor.session.scene(), &before);
}

/// Material, Script values and object references, read from a link.
#[test]
fn material_and_script_rows_and_a_reference_that_cannot_be_applied() {
    let object: ObjectNode = serde_json::from_value(serde_json::json!({
        "id": "door", "name": "Door", "enabled": true, "parent": null,
        "transform": {"translation":[0.0,0.0,0.0],"rotation":[0.0,0.0,0.0],"scale":[1.0,1.0,1.0]},
        "components": []
    }))
    .unwrap();
    let mut object = object;
    use rot_scene::component_scene::{ScriptMovement, ScriptSourceKind};
    let script = ComponentInstance {
        id: "door-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: rot_scene::BehaviorBinding {
                target: rot_scene::BindingTarget::Object("door".into()),
                source_id: "door".into(),
                enabled: true,
                properties: [
                    ("speed".to_owned(), rot_scene::PropertyValue::Number(2.0)),
                    (
                        "target".to_owned(),
                        rot_scene::PropertyValue::ObjectRef(Some("frame".into())),
                    ),
                    (
                        "stops".to_owned(),
                        rot_scene::PropertyValue::ObjectList(vec![None, Some("frame".into())]),
                    ),
                    (
                        "models".to_owned(),
                        rot_scene::PropertyValue::AssetList(vec![Some("rock".into())]),
                    ),
                ]
                .into(),
                state_defaults: Default::default(),
                commands: Default::default(),
            },
            source_kind: Some(ScriptSourceKind::Asset),
            movement: ScriptMovement::Ordinary,
        },
    };
    object.components.push(script);
    let mut scene = rot_scene::component_scene::ComponentScene::from_legacy(
        &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
    )
    .unwrap();
    scene.objects = vec![object];
    let part = PrefabPart {
        object: "door".into(),
        components: [
            ("script".to_owned(), "door-script".to_owned()),
            ("renderer".to_owned(), "door-renderer".to_owned()),
        ]
        .into(),
        transform_overrides: Default::default(),
        tint_overrides: Default::default(),
        static_overrides: Default::default(),
        material_overrides: [("renderer".to_owned(), "finish".to_owned())].into(),
        script_overrides: [(
            "script".to_owned(),
            [
                (
                    "speed".to_owned(),
                    Some(rot_scene::PropertyValue::Number(2.0)),
                ),
                (
                    "target".to_owned(),
                    Some(rot_scene::PropertyValue::ObjectRef(Some("frame".into()))),
                ),
                // A list naming an object is blocked as a single reference
                // is; a list of assets is not.
                (
                    "stops".to_owned(),
                    Some(rot_scene::PropertyValue::ObjectList(vec![
                        None,
                        Some("frame".into()),
                    ])),
                ),
                (
                    "models".to_owned(),
                    Some(rot_scene::PropertyValue::AssetList(vec![Some(
                        "rock".into(),
                    )])),
                ),
            ]
            .into(),
        )]
        .into(),
        tag_override: None,
        layer_override: None,
        field_overrides: Default::default(),
        added_components: Default::default(),
        removed_components: Default::default(),
    };
    let link = rot_scene::component_scene::PrefabInstance {
        added_objects: Default::default(),
        removed_objects: Default::default(),
        asset: "door".into(),
        source_hash: "0".repeat(64),
        source_root: "root".into(),
        parts: [("root".to_owned(), part)].into(),
        materials: Default::default(),
        sources: Default::default(),
    };
    let rows = rows(&scene, &link, &HashMap::new(), None);
    let summary: Vec<_> = rows
        .iter()
        .map(|row| (row.label.as_str(), row.apply_blocked.is_some()))
        .collect();
    assert_eq!(
        summary,
        [
            ("Door · Material", false),
            ("Door · Script models", false),
            ("Door · Script speed", false),
            ("Door · Script stops", true),
            ("Door · Script target", true),
        ]
    );
    assert_eq!(
        rows[4].property,
        PrefabProperty::Script("door-script".into(), "target".into())
    );
}

#[test]
fn project_uses_stale_apply_all_keeps_the_overrides_and_the_prefab() {
    let (dir, mut editor) = sample_editor();
    change_square_lantern(&mut editor);
    let path = dir.path().join(&editor.prefab_files[LANTERN].source);
    let bytes = std::fs::read(&path).unwrap();
    let history = editor.session.history_position();
    let before = labels(&editor, "square-lantern");
    assert!(!before.is_empty());
    let ctx = egui::Context::default();
    editor.begin_apply_all_overrides(&ctx, "square-lantern");
    assert!(editor.prefab_overrides.apply_all.is_some());
    editor.prefab_files.get_mut(LANTERN).unwrap().hash = "changed".into();
    ctx.run_ui(
        egui::RawInput {
            focused: true,
            events: crate::scene_editor::project_scenes::tests::key(egui::Key::Enter),
            ..Default::default()
        },
        |ui| editor.show_apply_all_overrides(ui.ctx()),
    )
    .textures_delta
    .clear();
    assert!(editor.prefab_overrides.apply_all.is_none());
    assert_eq!(
        editor.error.as_deref(),
        Some(Text::ProjectUsesChanged.plain())
    );
    assert_eq!(editor.session.history_position(), history);
    assert_eq!(labels(&editor, "square-lantern"), before);
    assert_eq!(std::fs::read(path).unwrap(), bytes);
}

/// The Inspector shows the list for a selected part, and Apply All asks
/// first with the files that use the prefab, then applies on Enter.
#[test]
fn the_inspector_lists_overrides_and_apply_all_asks_with_the_uses() {
    let (_folder, mut editor) = sample_editor();
    change_square_lantern(&mut editor);
    let flame = child_named(&editor, "square-lantern", "Flame");
    let id = editor.session.scene().objects[flame].id.clone();
    editor.select(Some(id));
    let ctx = egui::Context::default();
    crate::editor_theme::configure(&ctx);
    let draw = |editor: &mut ComponentWorkspace, events: Vec<egui::Event>| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1600., 1000.),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Text(text) => Some(text.galley.job.text.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    draw(&mut editor, vec![]);
    let texts = draw(&mut editor, vec![]);
    for text in [
        "Overrides",
        "Flame · Position",
        "Lantern · Layer",
        "Apply All",
        "Revert All",
    ] {
        assert!(texts.iter().any(|item| item == text), "{text}: {texts:?}");
    }
    editor.begin_apply_all_overrides(&ctx, "square-lantern");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let texts = loop {
        let texts = draw(&mut editor, vec![]);
        if texts.iter().any(|text| text.starts_with("Scene · ")) {
            break texts;
        }
        assert!(std::time::Instant::now() < deadline, "{texts:?}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(texts.iter().any(|text| text == "Apply All Overrides"));
    assert!(texts
        .iter()
        .any(|text| text == "Apply 5 values to Lantern. These files use it:"));
    assert!(
        texts
            .iter()
            .any(|text| text == "Scene · market.scene.json · 4 instances · 1 direct reference"),
        "{texts:?}"
    );
    // Once results replace the spinner, a later prefab can be below the
    // clip rectangle. Scroll the centered modal, then check a painted row.
    draw(&mut editor, vec![]);
    let center = egui::pos2(800., 500.);
    draw(&mut editor, vec![egui::Event::PointerMoved(center)]);
    draw(
        &mut editor,
        vec![egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0., -360.),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        }],
    );
    let mut rows = Vec::new();
    for _ in 0..8 {
        rows = draw(&mut editor, vec![]);
        if rows
            .iter()
            .any(|text| text == "Prefab · Assets/Market Stall.prefab · 1 instance")
        {
            break;
        }
    }
    assert!(
        rows.iter()
            .any(|text| text == "Prefab · Assets/Market Stall.prefab · 1 instance"),
        "{rows:?}"
    );
    let steps = editor.session.history_position().0;
    draw(
        &mut editor,
        vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert!(editor.prefab_overrides.apply_all.is_none());
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert!(editor.override_rows("square-lantern").is_empty());
}

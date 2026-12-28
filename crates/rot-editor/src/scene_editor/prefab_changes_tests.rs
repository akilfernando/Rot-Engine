//! Changed fields and added or removed components in the Overrides list
//! and the Inspector, on a copy of `examples/content/nested-prefabs`.
use super::*;
use crate::scene_editor::component_inspector::AddComponent;
use crate::scene_editor::component_workspace::prefab_marks::tests::{child_named, sample_editor};
use crate::workspace::Action;
use rot_scene::component_scene::ObjectNode;
use rot_scene::LightKind;

const FIRE_BRAZIER: &str = "prefab-nested-fire-brazier";

fn labels(editor: &ComponentWorkspace, root: &str) -> Vec<String> {
    editor
        .override_rows(root)
        .into_iter()
        .map(|row| row.label)
        .collect()
}

fn range(object: &ObjectNode) -> Option<f32> {
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Light {
                kind: LightKind::Point { range, .. },
                ..
            } => Some(*range),
            _ => None,
        })
}

fn has(object: &ObjectNode, matches: fn(&Component) -> bool) -> bool {
    object.components.iter().any(|c| matches(&c.kind))
}

fn renderer(component: &Component) -> bool {
    matches!(component, Component::MeshRenderer { .. })
}

fn audio(component: &Component) -> bool {
    matches!(component, Component::AudioSource(_))
}

fn object(editor: &ComponentWorkspace, parent: &str, name: &str) -> ObjectNode {
    editor.session.scene().objects[child_named(editor, parent, name)].clone()
}

/// Through the Inspector's draft, as a person would: the Fire's Light
/// range, an added Audio Source, and the Fire's Mesh Renderer removed
/// with its component menu.
fn inspector_changes(editor: &mut ComponentWorkspace, fire: &str, light_range: f32) {
    editor.select(Some(fire.to_owned()));
    let draft = editor.draft.as_mut().expect("the Fire in the Inspector");
    for component in &mut draft.components {
        if let Component::Light {
            kind: LightKind::Point { range, .. },
            ..
        } = &mut component.kind
        {
            *range = light_range;
        }
    }
    assert!(editor.apply(), "{:?}", editor.error);
    editor.add_component(AddComponent::AudioSource);
    assert!(editor.error.is_none(), "{:?}", editor.error);
    let draft = editor.draft.as_mut().unwrap();
    let index = draft
        .components
        .iter()
        .position(|c| renderer(&c.kind))
        .unwrap();
    let mut clipboard = None;
    super::super::component_menu::apply(
        super::super::component_menu::Action::Remove,
        draft,
        index,
        &mut clipboard,
    );
    assert!(editor.apply(), "{:?}", editor.error);
    editor.refresh();
}

/// The sample's Fire Brazier variant opens with its three changes listed,
/// and Revert of each is one Undo step there.
#[test]
fn the_sample_variant_lists_a_changed_range_an_added_and_a_removed_component() {
    let (_folder, mut editor) = sample_editor();
    let placed = object(&editor, "fire-brazier", "Fire");
    assert_eq!(range(&placed), Some(8.0));
    assert!(!has(&placed, renderer));
    let brazier_fire = object(&editor, "square-brazier", "Fire");
    assert_eq!(range(&brazier_fire), Some(3.0));
    assert!(has(&brazier_fire, renderer));

    editor.open_prefab_stage(FIRE_BRAZIER).unwrap();
    let root = editor.session.prefab_root().unwrap().to_owned();
    assert_eq!(
        labels(&editor, &root),
        [
            "Fire · Point Light Range 3 → 8",
            "Fire · Particle System · Added",
            "Fire · Mesh Renderer · Removed",
        ]
    );
    let changed = editor.session.scene().clone();
    for row in editor.override_rows(&root) {
        let steps = editor.session.history_position().0;
        editor.change_override_row(&row, false).unwrap();
        assert_eq!(
            editor.session.history_position().0,
            steps + 1,
            "{}",
            row.label
        );
        assert_eq!(labels(&editor, &root).len(), 2, "{}", row.label);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &changed, "{}", row.label);
    }
    // In the variant the Inspector adds a component; a child object is
    // still refused, and the message says only that.
    let bowl = child_named(&editor, &root, "Bowl");
    let bowl = editor.session.scene().objects[bowl].id.clone();
    editor.select(Some(bowl));
    editor.add_component(AddComponent::AudioSource);
    assert!(editor.error.is_none(), "{:?}", editor.error);
    assert!(labels(&editor, &root).contains(&"Bowl · Audio Source · Added".to_owned()));
    let before = editor.session.scene().clone();
    editor.create(Action::CreateCube, Some(root.clone()));
    let error = editor.error.clone().unwrap_or_default();
    assert!(
        error.ends_with(
            ": A Prefab Variant cannot add or remove child objects. Open Brazier for that."
        ),
        "{error}"
    );
    assert_eq!(editor.session.scene(), &before);
}

/// The Inspector makes the three kinds on a placed Brazier; Revert and
/// Apply of each row, and Apply All, are single Undo steps.
#[test]
fn a_placed_prefab_lists_reverts_and_applies_the_three_row_kinds_as_single_steps() {
    let (_folder, mut editor) = sample_editor();
    let prefab_path = editor.path.parent().unwrap().join("Assets/Brazier.prefab");
    let original = std::fs::read(&prefab_path).unwrap();
    let fire = object(&editor, "square-brazier", "Fire").id;
    inspector_changes(&mut editor, &fire, 6.0);
    assert_eq!(
        labels(&editor, "square-brazier"),
        [
            "Fire · Point Light Range 3 → 6",
            "Fire · Audio Source · Added",
            "Fire · Mesh Renderer · Removed",
        ]
    );
    let rows = editor.override_rows("square-brazier");
    assert!(rows.iter().all(|row| row.apply_blocked.is_none()));
    let changed = editor.session.scene().clone();
    for row in &rows {
        let steps = editor.session.history_position().0;
        editor.change_override_row(row, false).unwrap();
        assert_eq!(
            editor.session.history_position().0,
            steps + 1,
            "{}",
            row.label
        );
        assert_eq!(labels(&editor, "square-brazier").len(), 2, "{}", row.label);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &changed, "{}", row.label);
    }
    for row in &rows {
        let steps = editor.session.history_position().0;
        editor.change_override_row(row, true).unwrap();
        assert_eq!(
            editor.session.history_position().0,
            steps + 1,
            "{}",
            row.label
        );
        assert_ne!(
            std::fs::read(&prefab_path).unwrap(),
            original,
            "{}",
            row.label
        );
        assert_eq!(labels(&editor, "square-brazier").len(), 2, "{}", row.label);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &changed, "{}", row.label);
        assert_eq!(
            std::fs::read(&prefab_path).unwrap(),
            original,
            "{}",
            row.label
        );
    }
    // Apply All writes all three; the variant keeps its own range and
    // follows the base's new Audio Source and its removed renderer.
    let steps = editor.session.history_position().0;
    assert_eq!(
        editor.change_all_overrides("square-brazier", true).unwrap(),
        0
    );
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert!(labels(&editor, "square-brazier").is_empty());
    let variant = object(&editor, "fire-brazier", "Fire");
    assert_eq!(range(&variant), Some(8.0));
    assert!(has(&variant, audio));
    assert!(!has(&variant, renderer));
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &changed);
    assert_eq!(std::fs::read(&prefab_path).unwrap(), original);
}

/// On a placed variant the same rows appear; Apply is still refused by
/// name.
#[test]
fn a_placed_variant_lists_the_new_rows_and_refuses_apply_by_name() {
    let (_folder, mut editor) = sample_editor();
    let bowl = object(&editor, "fire-brazier", "Bowl").id;
    editor.select(Some(bowl));
    editor.add_component(AddComponent::AudioSource);
    assert!(editor.error.is_none(), "{:?}", editor.error);
    editor.refresh();
    let rows = editor.override_rows("fire-brazier");
    let labels: Vec<_> = rows.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["Bowl · Audio Source · Added"]);
    let error = editor.change_override_row(&rows[0], true).unwrap_err();
    assert!(
        error.to_string().ends_with(
            ": Fire Brazier is a Prefab Variant. Open Fire Brazier to change its values."
        ),
        "{error}"
    );
    editor.change_override_row(&rows[0], false).unwrap();
    assert!(editor.override_rows("fire-brazier").is_empty());
}

fn edit_components(editor: &mut ComponentWorkspace, edits: serde_json::Value) -> serde_json::Value {
    let args = serde_json::json!({
        "expected_session_token": "session",
        "expected_revision": editor.session.revision().to_string(),
        "edits": edits,
    });
    editor.ai_command("session", "scene_components_edit", &args)
}

/// `scene_components_edit` replace, add and remove make the three kinds
/// on a placed prefab and in an open variant; `scene_components_inspect`
/// lists them.
#[test]
fn mcp_component_edits_make_each_kind_on_a_placed_prefab_and_in_a_variant() {
    let (_folder, mut editor) = sample_editor();
    for in_variant in [false, true] {
        let root = if in_variant {
            editor.open_prefab_stage(FIRE_BRAZIER).unwrap();
            editor.session.prefab_root().unwrap().to_owned()
        } else {
            "square-brazier".to_owned()
        };
        let bowl = object(&editor, &root, "Bowl");
        let mut renderer = serde_json::to_value(&bowl.components[0]).unwrap();
        renderer["tint"] = serde_json::json!([0.4, 0.1, 0.1, 1.0]);
        renderer["cast_shadows"] = serde_json::json!("off");
        let fire = object(&editor, &root, "Fire");
        let light = fire
            .components
            .iter()
            .find(|c| matches!(c.kind, Component::Light { .. }))
            .unwrap()
            .id
            .clone();
        let result = edit_components(
            &mut editor,
            serde_json::json!([
                {"operation": "replace", "object_id": bowl.id, "component": renderer},
                {"operation": "add", "object_id": bowl.id,
                    "component": {"id": "bowl-sound", "enabled": true, "type": "audio_source"}},
                {"operation": "remove", "object_id": fire.id, "component_id": light},
            ]),
        );
        assert_eq!(result["ok"], true, "{result}");
        editor.refresh();
        let rows = labels(&editor, &root);
        for expected in [
            "Bowl · Tint",
            "Bowl · Audio Source · Added",
            "Fire · Point Light · Removed",
        ] {
            assert!(rows.contains(&expected.to_owned()), "{rows:?}");
        }
        assert!(
            rows.iter()
                .any(|row| row.starts_with("Bowl · Mesh Renderer Cast Shadows ")),
            "{rows:?}"
        );
        let args = serde_json::json!({"object_id": bowl.id});
        let inspected = editor.ai_command("session", "scene_components_inspect", &args);
        let overrides = inspected["result"]["prefab_overrides"].to_string();
        for property in ["\"field\"", "\"added\"", "\"removed\""] {
            assert!(overrides.contains(property), "{inspected}");
        }
        // A child object is still refused through MCP, with only that said.
        let child = serde_json::json!({
            "expected_session_token": "session",
            "expected_revision": editor.session.revision().to_string(),
            "object_id": "extra", "parent_id": root, "name": "Extra",
        });
        let refused = editor.ai_command("session", "scene_create", &child);
        assert_eq!(refused["ok"], false, "{refused}");
    }
}

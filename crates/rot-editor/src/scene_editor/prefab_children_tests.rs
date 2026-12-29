//! Children added to and removed from a placed prefab, with the editor's
//! own commands and through MCP, on a copy of
//! `examples/content/nested-prefabs`.
use super::*;
use crate::scene_editor::component_workspace::prefab_marks::tests::{
    child_named, index_of, sample_editor, LANTERN,
};
use crate::workspace::Action;
use serde_json::{json, Value};

const BRAZIER: &str = "square-brazier";

fn labels(editor: &ComponentWorkspace, root: &str) -> Vec<String> {
    let rows = editor.override_rows(root);
    rows.into_iter().map(|row| row.label).collect()
}

fn id_of(editor: &ComponentWorkspace, parent: &str, name: &str) -> String {
    let index = child_named(editor, parent, name);
    editor.session.scene().objects[index].id.clone()
}

fn count(editor: &ComponentWorkspace, name: &str) -> usize {
    let objects = &editor.session.scene().objects;
    objects.iter().filter(|object| object.name == name).count()
}

/// Create a Cube on the Fire and delete the Bowl, as the Hierarchy menu
/// does. Returns the Cube's ID.
fn change(editor: &mut ComponentWorkspace) -> String {
    let fire = id_of(editor, BRAZIER, "Fire");
    editor.create(Action::CreateCube, Some(fire.clone()));
    assert!(editor.error.is_none(), "{:?}", editor.error);
    let cube = id_of(editor, &fire, "Cube");
    let bowl = id_of(editor, BRAZIER, "Bowl");
    editor.select(Some(bowl.clone()));
    editor.delete(Some(&bowl));
    assert!(editor.error.is_none(), "{:?}", editor.error);
    cube
}

#[test]
fn the_list_shows_reverts_and_applies_added_and_removed_children_as_single_steps() {
    let (_folder, mut editor) = sample_editor();
    let path = editor.path.parent().unwrap().join("Assets/Brazier.prefab");
    let original = std::fs::read(&path).unwrap();
    let cube = change(&mut editor);
    assert_eq!(labels(&editor, BRAZIER), ["Cube · Added", "Bowl · Removed"]);
    let rows = editor.override_rows(BRAZIER);
    assert!(rows.iter().all(|row| row.apply_blocked.is_none()));
    let changed = editor.session.scene().clone();
    let (cubes, bowls) = (count(&editor, "Cube"), count(&editor, "Bowl"));

    for (row, apply) in [(0, false), (1, false), (0, true), (1, true)] {
        let row = &rows[row];
        let steps = editor.session.history_position().0;
        editor.change_override_row(row, apply).unwrap();
        assert_eq!(editor.session.history_position().0, steps + 1);
        assert_eq!(labels(&editor, BRAZIER).len(), 1, "{}", row.label);
        assert_eq!(std::fs::read(&path).unwrap() != original, apply);
        // Apply reaches the placed Fire Brazier, a variant of this prefab.
        let now = (count(&editor, "Cube"), count(&editor, "Bowl"));
        let expected = match (row.label.as_str(), apply) {
            ("Cube · Added", false) => (cubes - 1, bowls),
            ("Cube · Added", true) => (cubes + 1, bowls),
            (_, false) => (cubes, bowls + 1),
            (_, true) => (cubes, 0),
        };
        assert_eq!(now, expected, "{} {apply}", row.label);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &changed, "{}", row.label);
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }

    let steps = editor.session.history_position().0;
    editor.change_all_overrides(BRAZIER, false).unwrap();
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert!(labels(&editor, BRAZIER).is_empty());
    editor.command(Action::Undo);
    assert_eq!(editor.change_all_overrides(BRAZIER, true).unwrap(), 0);
    assert_eq!(editor.session.history_position().0, steps + 1);
    assert!(labels(&editor, BRAZIER).is_empty());
    index_of(&editor, &cube);
}

#[test]
fn the_hierarchys_commands_work_under_an_instance_and_a_part_stays_put() {
    let (_folder, mut editor) = sample_editor();
    let bowl = id_of(&editor, BRAZIER, "Bowl");
    let fire = id_of(&editor, BRAZIER, "Fire");
    // A prefab dropped on a part, a duplicate of a part, and a paste.
    editor
        .place_prefab(LANTERN, Some("hung"), Default::default(), Some(bowl))
        .unwrap();
    editor.duplicate_from_ui(Some(&fire));
    assert!(editor.error.is_none(), "{:?}", editor.error);
    assert_eq!(
        labels(&editor, BRAZIER),
        ["Fire · Added", "Lantern · Added"]
    );
    let before = editor.session.scene().clone();
    let revision = editor.session.revision();
    let error = editor
        .session
        .reparent(revision, &fire, Some("hung"))
        .unwrap_err()
        .to_string();
    assert!(
        error.ends_with("Fire belongs to a prefab. Open the prefab or unpack this one to move it."),
        "{error}"
    );
    assert_eq!(editor.session.scene(), &before);
    // Unpack counts every object that stays.
    let link = &editor.session.scene().prefabs[BRAZIER];
    let (hash, parts) = (link.source_hash.clone(), link.parts.len());
    let asset = link.asset.clone();
    let lantern = editor.session.scene().prefabs["hung"].parts.len();
    let kept = editor
        .unpack_prefab(revision, BRAZIER, &asset, &hash)
        .unwrap();
    assert_eq!(kept, parts + lantern + 1);
    assert_eq!(editor.session.scene().objects, before.objects);
    assert!(editor.session.scene().prefabs.contains_key("hung"));
}

/// The Fire Brazier, a variant, changes the Fire: taking the Fire out of
/// the prefab would lose that, so Apply says which prefab stops it.
#[test]
fn a_variants_own_changes_stop_applying_a_removal_and_are_named() {
    let (_folder, mut editor) = sample_editor();
    let fire = id_of(&editor, BRAZIER, "Fire");
    editor.delete(Some(&fire));
    let before = editor.session.scene().clone();
    let row = editor.override_rows(BRAZIER).remove(0);
    let error = editor.change_override_row(&row, true).unwrap_err();
    let error = error.to_string();
    for part in [
        "Fire Brazier.prefab would break",
        "instance overrides: Fire.",
    ] {
        assert!(error.contains(part), "{error}");
    }
    assert_eq!(editor.session.scene(), &before);
    let kept = editor.change_all_overrides(BRAZIER, true);
    assert!(kept.is_err());
    assert_eq!(editor.session.scene(), &before);
}

/// Why Apply is off for a child that
/// points out of the prefab.
#[test]
fn a_child_that_points_outside_says_why_it_cannot_be_applied() {
    let (_folder, mut editor) = sample_editor();
    let bowl = id_of(&editor, BRAZIER, "Bowl");
    let child: rot_scene::component_scene::ObjectNode = serde_json::from_value(json!({
        "id": "show", "name": "Show", "enabled": true, "parent": bowl,
        "transform": {"translation":[0.0,0.0,0.0],"rotation":[0.0,0.0,0.0],"scale":[1.0,1.0,1.0]},
        "components": [{"id": "show-timeline", "enabled": true, "type": "timeline",
            "duration": 2.0, "tracks": [{"target": "ground", "keys": [{"time": 0.0,
                "translation": [0.0,0.0,0.0], "rotation": [0.0,0.0,0.0],
                "scale": [1.0,1.0,1.0], "ease": "linear"}]}]}]
    }))
    .unwrap();
    let revision = editor.session.revision();
    editor.session.put_object(revision, child).unwrap();
    let rows = editor.override_rows(BRAZIER);
    let blocked = rows[0].apply_blocked.as_deref().unwrap();
    assert!(
        blocked.ends_with("Show names an object outside the prefab, so it can't be applied."),
        "{blocked}"
    );
    // Apply All leaves it and says how many it left.
    assert_eq!(editor.change_all_overrides(BRAZIER, true).unwrap(), 1);
}

fn call(editor: &mut ComponentWorkspace, op: &str, args: Value) -> Value {
    let mut request = json!({});
    if !op.ends_with("_inspect") {
        request = json!({"expected_session_token": "session",
            "expected_revision": editor.session.revision().to_string()});
    }
    let fields = args.as_object().unwrap().clone();
    request.as_object_mut().unwrap().extend(fields);
    let reply = editor.ai_command("session", op, &request);
    assert_eq!(reply["ok"], true, "{op} {request}: {reply}");
    reply["result"].clone()
}

/// The tools an AI app has already: create and delete under an instance,
/// read the overrides, revert and apply them.
#[test]
fn mcp_adds_removes_lists_reverts_and_applies_children() {
    let (_folder, mut editor) = sample_editor();
    let bowl = id_of(&editor, BRAZIER, "Bowl");
    let fire = id_of(&editor, BRAZIER, "Fire");
    call(
        &mut editor,
        "scene_create",
        json!({"object_id": "ember", "name": "Ember", "parent_id": fire}),
    );
    call(&mut editor, "scene_delete", json!({"object_id": bowl}));
    let fields = editor.session.scene().prefabs[BRAZIER].clone();
    let removed = fields.removed_objects.keys().next().unwrap().clone();
    let inspect = |editor: &mut ComponentWorkspace, id: &str| {
        call(editor, "scene_components_inspect", json!({"object_id": id}))
    };
    let facts = inspect(&mut editor, BRAZIER)["prefab_overrides"].clone();
    assert_eq!(
        facts,
        json!({"count": 2, "values": [
            {"object_id": "ember", "property": "added_object", "name": "Ember"},
            {"object_id": BRAZIER, "property": "removed_object", "removed_id": removed,
             "name": "Bowl"},
        ]})
    );
    let mut offset = json!({});
    let ember = loop {
        let page = call(&mut editor, "scene_inspect", offset);
        let objects = page["objects"].as_array().unwrap();
        if let Some(found) = objects.iter().find(|object| object["id"] == "ember") {
            break found.clone();
        }
        offset = json!({"offset": page["next_offset"]});
    };
    assert_eq!(ember["prefab_added_to"], BRAZIER);

    let changed = editor.session.scene().clone();
    for (object, property, removed) in [
        ("ember", "added_object", None),
        (BRAZIER, "removed_object", Some(&removed)),
    ] {
        let mut args = json!({"object_id": object, "property": property, "action": "revert"});
        if let Some(removed) = removed {
            args["removed_id"] = json!(removed);
        }
        call(&mut editor, "scene_prefab", args.clone());
        assert_eq!(labels(&editor, BRAZIER).len(), 1);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &changed);
        args["action"] = json!("apply");
        args["prefab_id"] = json!(fields.asset);
        call(&mut editor, "scene_prefab", args);
        assert_eq!(labels(&editor, BRAZIER).len(), 1);
        editor.command(Action::Undo);
        assert_eq!(editor.session.scene(), &changed);
    }
}

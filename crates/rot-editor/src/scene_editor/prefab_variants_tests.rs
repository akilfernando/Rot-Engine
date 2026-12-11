//! Prefab Variants in the editor, on a copy of `examples/content/nested-prefabs`.
use super::*;
use crate::scene_editor::component_workspace::prefab_marks::tests::{
    child_named, index_of, sample_editor, LANTERN, STALL,
};
use crate::workspace::Action;
use rot_scene::component_scene::{Component, ObjectNode, PrefabFields, PrefabProperty};
use serde_json::{json, Value};

const RED: [f32; 4] = [0.9, 0.1, 0.1, 1.];
const LANTERN_FLAME: [f32; 4] = [1.0, 0.78, 0.3, 1.0];

fn mcp(editor: &mut ComponentWorkspace, mut args: Value) -> Value {
    args["expected_session_token"] = json!("scene");
    args["expected_revision"] = json!(editor.session.revision().to_string());
    editor.ai_command("scene", "scene_prefab", &args)
}

fn put(editor: &mut ComponentWorkspace, object: ObjectNode) {
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.refresh();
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

fn set_tint(object: &mut ObjectNode, color: [f32; 4]) {
    for component in &mut object.components {
        if let Component::MeshRenderer { tint, .. } = &mut component.kind {
            *tint = color;
        }
    }
}

fn object_at(editor: &ComponentWorkspace, index: usize) -> ObjectNode {
    editor.session.scene().objects[index].clone()
}

/// Red Lantern: a variant of Lantern whose Flame is red, saved through
/// Prefab Mode. Returns its asset ID.
fn red_lantern(editor: &mut ComponentWorkspace) -> String {
    let (asset, _) = editor
        .create_prefab_variant(LANTERN, Some("Red Lantern"))
        .unwrap();
    editor.open_prefab_stage(&asset).unwrap();
    let root = editor.session.prefab_root().unwrap().to_owned();
    let mut flame = object_at(editor, child_named(editor, &root, "Flame"));
    set_tint(&mut flame, RED);
    put(editor, flame);
    assert!(
        editor.save(),
        "{:?}",
        editor
            .prefab_feedback
            .as_ref()
            .map(|f| f.detail().to_owned())
    );
    editor.leave_prefab_stage().unwrap();
    asset
}

#[test]
fn the_menu_command_and_the_mcp_action_write_a_variant_beside_its_base() {
    let (_folder, mut editor) = sample_editor();
    let root = project_directory(&editor.path).to_path_buf();
    let history = editor.session.history_position();
    let count = editor.prefab_files.len();
    // What the name dialog's Create asks for.
    editor.asset_browser.create_variant = Some((LANTERN.into(), "Red Lantern".into()));
    editor.create_requested_prefab_variant();
    assert!(editor.prefab_feedback.is_none());
    let (asset, file) = editor
        .prefab_files
        .iter()
        .find(|(_, file)| file.source == "Assets/Red Lantern.prefab")
        .map(|(id, file)| (id.clone(), file.clone()))
        .expect("the variant is listed");
    assert_eq!(
        editor.asset_browser.selected.as_deref(),
        Some(asset.as_str())
    );
    let variant =
        PrefabSource::read_json(&std::fs::read(root.join(&file.source)).unwrap()).unwrap();
    assert_eq!(variant.variant_base(), Some(LANTERN));
    let root_object = &variant.scene().objects[0];
    assert_eq!(root_object.id, variant.root());
    assert_eq!(root_object.name, "Red Lantern");
    assert_eq!(variant.scene().objects.len(), 3);
    assert_eq!(
        editor.session.history_position(),
        history,
        "not an Undo step"
    );
    assert!(!editor.session.is_dirty());

    // Through MCP, with the suggested name.
    let made = mcp(&mut editor, json!({"action":"variant","asset_id":STALL}));
    assert_eq!(made["ok"], true, "{made}");
    assert_eq!(
        made["result"]["source"],
        "Assets/Market Stall Variant.prefab"
    );
    assert_eq!(made["result"]["base_asset_id"], STALL);
    let made_id = made["result"]["asset_id"].as_str().unwrap();
    assert!(editor.prefab_files.contains_key(made_id));
    // The project reads both files with their sidecars.
    let (files, issues) = rot_assets::AssetStore::open(&root)
        .unwrap()
        .read_project_prefabs();
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(files.len(), count + 2);
    // A taken name is refused and changes nothing.
    let taken = mcp(
        &mut editor,
        json!({"action":"variant","asset_id":LANTERN,"name":"Red Lantern"}),
    );
    assert_eq!(taken["ok"], false, "{taken}");
    assert_eq!(editor.prefab_files.len(), count + 2);
}

#[test]
fn exact_prefab_inspection_reads_the_accepted_file_and_base() {
    let (folder, mut editor) = sample_editor();
    let root = folder.path();
    editor.assets = Some(rot_assets::AssetStore::open(root).unwrap());
    let history = editor.session.history_position();
    let scene = std::fs::read(&editor.path).unwrap();
    let inspect = |editor: &mut ComponentWorkspace, id| {
        editor.ai_command("scene", "asset_entry_inspect", &json!({"asset_id":id}))
    };

    let base = inspect(&mut editor, LANTERN);
    assert_eq!(base["ok"], true, "{base}");
    assert_eq!(base["result"]["asset"]["kind"], "prefab");
    assert_eq!(base["result"]["asset"]["id"], LANTERN);
    assert_eq!(base["result"]["asset"]["source"], "Assets/Lantern.prefab");
    assert_eq!(base["result"]["asset"]["base_asset_id"], Value::Null);

    let made = mcp(
        &mut editor,
        json!({"action":"variant","asset_id":LANTERN,"name":"Evening Lantern"}),
    );
    assert_eq!(made["ok"], true, "{made}");
    let id = made["result"]["asset_id"].as_str().unwrap();
    let accepted = editor.prefab_files[id].clone();
    let catalog_revision = editor.assets.as_ref().unwrap().revision().to_string();
    let looked_up = inspect(&mut editor, id);
    assert_eq!(
        looked_up["result"],
        json!({"asset":{
            "id":id, "kind":"prefab", "source":"Assets/Evening Lantern.prefab",
            "source_hash":accepted.hash, "base_asset_id":LANTERN
        }, "asset_revision":catalog_revision, "session_token":"scene",
            "revision":editor.session.revision().to_string()})
    );

    // The next watcher adoption can change this entry. An exact read cannot.
    let source = root.join(&accepted.source);
    let unaccepted = b"A later unaccepted disk edit";
    std::fs::write(&source, unaccepted).unwrap();
    let sidecar = root.join(format!("{}.rotmeta", accepted.source));
    let metadata = std::fs::read(&sidecar).unwrap();
    assert_eq!(inspect(&mut editor, id), looked_up);
    assert_eq!(std::fs::read(source).unwrap(), unaccepted);
    assert_eq!(std::fs::read(sidecar).unwrap(), metadata);
    assert_eq!(std::fs::read(&editor.path).unwrap(), scene);
    assert_eq!(editor.session.history_position(), history);
    assert_eq!(
        inspect(&mut editor, "unknown-prefab")["error"]["code"],
        "asset_not_found"
    );
}

#[test]
fn prefab_mode_on_a_variant_edits_lists_and_reverts_a_value() {
    let (_folder, mut editor) = sample_editor();
    let (asset, _) = editor
        .create_prefab_variant(LANTERN, Some("Red Lantern"))
        .unwrap();
    editor.open_prefab_stage(&asset).unwrap();
    assert_eq!(
        super::variant_base_name(&editor).as_deref(),
        Some("Lantern")
    );
    let root = editor.session.prefab_root().unwrap().to_owned();
    let root_index = index_of(&editor, &root);
    editor.update_prefab_marks();
    let mark = editor.prefab_row_mark(root_index).unwrap();
    assert_eq!(mark.tag, "Variant");
    assert!(mark.hover.contains("Variant of Lantern"), "{}", mark.hover);

    // A value edits and shows in the Overrides list.
    let flame_index = child_named(&editor, &root, "Flame");
    let mut flame = object_at(&editor, flame_index);
    let flame_id = flame.id.clone();
    let renderer = flame.components[0].id.clone();
    set_tint(&mut flame, RED);
    put(&mut editor, flame);
    let rows = editor.override_rows(&root);
    assert_eq!(
        rows.iter()
            .map(|row| row.label.as_str())
            .collect::<Vec<_>>(),
        ["Flame · Tint"]
    );
    // Revert sets the base's value back.
    editor
        .change_prefab_override(&flame_id, &PrefabProperty::Tint(renderer), false, None)
        .unwrap();
    assert_eq!(tint(&object_at(&editor, flame_index)), LANTERN_FLAME);
    assert!(editor.override_rows(&root).is_empty());

    // An added object or component is refused, naming the base.
    let before = editor.session.scene().clone();
    editor.create(Action::CreateCube, Some(root.clone()));
    let error = editor.error.clone().unwrap_or_default();
    assert!(
        error.contains("A Prefab Variant can change values only. Open Lantern"),
        "{error}"
    );
    let mut extra = object_at(&editor, flame_index);
    let mut component = extra.components[0].clone();
    component.id = "another-renderer".into();
    extra.components.push(component);
    let error = editor
        .session
        .put_object(editor.session.revision(), extra)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Open Lantern"), "{error}");
    // The variant's root stays linked.
    let hash = editor.session.scene().prefabs[&root].source_hash.clone();
    let revision = editor.session.revision();
    assert!(editor
        .unpack_prefab(revision, &root, LANTERN, &hash)
        .is_err());
    assert_eq!(editor.session.scene(), &before);
    editor.leave_prefab_stage().unwrap();
}

#[test]
fn a_placed_variant_follows_a_base_edit_as_one_undo_step() {
    let (_folder, mut editor) = sample_editor();
    let variant = red_lantern(&mut editor);
    editor
        .place_prefab(&variant, Some("red-lantern"), Default::default(), None)
        .unwrap();
    let flame = child_named(&editor, "red-lantern", "Flame");
    assert_eq!(tint(&object_at(&editor, flame)), RED);
    let scene = editor.session.scene().clone();
    let lantern_file = editor.path.parent().unwrap().join("Assets/Lantern.prefab");
    let lantern_bytes = std::fs::read(&lantern_file).unwrap();

    // The base's Flame grows in Prefab Mode.
    editor.open_prefab_stage(LANTERN).unwrap();
    let mut base_flame = object_at(&editor, index_of(&editor, "flame"));
    base_flame.transform.scale = [3., 0.3, 3.];
    put(&mut editor, base_flame);
    assert!(editor.save());
    editor.leave_prefab_stage().unwrap();
    let placed = object_at(&editor, child_named(&editor, "red-lantern", "Flame"));
    assert_eq!(
        placed.transform.scale,
        [3., 0.3, 3.],
        "the base's edit arrives"
    );
    assert_eq!(tint(&placed), RED, "the variant's tint stays");
    let square = object_at(&editor, child_named(&editor, "square-lantern", "Flame"));
    assert_eq!(square.transform.scale, [3., 0.3, 3.]);

    // One Undo puts the base file and every instance back.
    editor.command(Action::Undo);
    assert_eq!(editor.session.scene(), &scene);
    assert_eq!(std::fs::read(&lantern_file).unwrap(), lantern_bytes);
}

#[test]
fn a_placed_variant_keeps_overrides_reverts_unpacks_and_refuses_apply_by_name() {
    let (_folder, mut editor) = sample_editor();
    let variant = red_lantern(&mut editor);
    editor
        .place_prefab(&variant, Some("red-lantern"), Default::default(), None)
        .unwrap();
    let flame_index = child_named(&editor, "red-lantern", "Flame");
    let mut flame = object_at(&editor, flame_index);
    let flame_id = flame.id.clone();
    let base_position = flame.transform.translation;
    flame.transform.translation[1] = 2.4;
    put(&mut editor, flame);
    let rows = editor.override_rows("red-lantern");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].apply_blocked.as_deref(),
        Some("Red Lantern is a Prefab Variant. Open Red Lantern to change its values.")
    );
    let position = PrefabProperty::Transform(PrefabFields::Position);
    let error = editor
        .change_prefab_override(&flame_id, &position, true, None)
        .unwrap_err()
        .to_string();
    assert!(error.contains("Red Lantern is a Prefab Variant"), "{error}");
    editor
        .change_prefab_override(&flame_id, &position, false, None)
        .unwrap();
    assert_eq!(
        object_at(&editor, flame_index).transform.translation,
        base_position
    );

    let hash = editor.session.scene().prefabs["red-lantern"]
        .source_hash
        .clone();
    let revision = editor.session.revision();
    assert_eq!(
        editor
            .unpack_prefab(revision, "red-lantern", &variant, &hash)
            .unwrap(),
        3
    );
    assert!(!editor.session.scene().prefabs.contains_key("red-lantern"));
}

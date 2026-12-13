//! Find Uses names a prefab's instances: in saved scenes, in prefabs that
//! nest it, and in the open scene; a row opens or selects the instance.
use super::*;
use crate::scene_editor::component_workspace::prefab_marks::tests::{
    child_named, sample_editor, LANTERN, STALL,
};
use crate::scene_editor::component_workspace::ComponentWorkspace;
use rot_scene::component_scene::ComponentSession;

fn search(editor: &ComponentWorkspace, id: &str) -> ProjectUses {
    let source = editor.prefab_files[id].source.clone();
    let open = serde_json::to_value(editor.session.scene()).ok();
    let instances = editor.prefab_instances_query(id, open);
    assert!(instances.is_some());
    scan::find_with(
        super::super::project_directory(&editor.path),
        &Query {
            id,
            source: &source,
        },
        instances.as_ref(),
        &|| false,
    )
}

fn summary(instances: &[InstanceUse]) -> Vec<String> {
    instances.iter().map(instance_label).collect()
}

fn lantern_id(editor: &ComponentWorkspace, stall: &str) -> String {
    let index = child_named(editor, stall, "Lantern");
    editor.session.scene().objects[index].id.clone()
}

#[test]
fn a_prefab_search_names_instances_in_scenes_nesting_prefabs_and_the_open_scene() {
    let (_folder, editor) = sample_editor();
    let found = search(&editor, LANTERN);
    let rows: Vec<_> = found
        .uses
        .iter()
        .map(|row| {
            (
                row.kind,
                row.file.as_str(),
                row.count,
                summary(&row.instances),
            )
        })
        .collect();
    let inside = vec![
        "Lantern · Market Stall · inside Market Stall".to_owned(),
        "Lantern · Market Stall · inside Market Stall".to_owned(),
        "Lantern · Blue Stall · inside Blue Stall".to_owned(),
        "Lantern · Scene Root".to_owned(),
    ];
    assert!(
        rows.contains(&(FileKind::Scene, "market.scene.json", 1, inside.clone())),
        "{rows:?}"
    );
    assert!(
        rows.contains(&(
            FileKind::Prefab,
            "Assets/Market Stall.prefab",
            1,
            vec!["Lantern · Market Stall".to_owned()],
        )),
        "{rows:?}"
    );
    // The Prefab Variant of the stall holds the stall's lantern.
    assert!(
        rows.contains(&(
            FileKind::Prefab,
            "Assets/Blue Stall.prefab",
            0,
            vec!["Lantern · Blue Stall · inside Market Stall".to_owned()],
        )),
        "{rows:?}"
    );
    assert_eq!(summary(&found.open_instances), inside);
    let mut objects: Vec<_> = found
        .open_instances
        .iter()
        .map(|instance| instance.object.clone())
        .collect();
    objects.sort();
    let mut expected = vec![
        lantern_id(&editor, "east-stall"),
        lantern_id(&editor, "west-stall"),
        lantern_id(&editor, "north-stall"),
        "square-lantern".to_owned(),
    ];
    expected.sort();
    assert_eq!(objects, expected);
    assert!(!found.truncated);

    // The stall: two instances in the scene and the Blue Stall variant.
    let found = search(&editor, STALL);
    let scene = found
        .uses
        .iter()
        .find(|row| row.kind == FileKind::Scene)
        .unwrap();
    assert_eq!(
        summary(&scene.instances),
        [
            "Market Stall · Scene Root",
            // The placed Prefab Variant's root is a stall too.
            "Blue Stall · Scene Root · inside Blue Stall",
            "Market Stall · Scene Root"
        ]
    );

    // Any other asset lists no instances, as before.
    assert!(editor
        .prefab_instances_query("not-a-prefab", None)
        .is_none());
}

#[test]
fn project_uses_does_not_trust_unobserved_prefabs_or_a_stale_link() {
    let (folder, editor) = sample_editor();
    let stall = &editor.prefab_files[STALL];
    let sidecar = folder.path().join(format!("{}.rotmeta", stall.source));
    let old = std::fs::read_to_string(&sidecar).unwrap();
    assert!(old.contains(STALL));
    let new_file = "Assets/Unsynced.prefab";
    std::fs::write(folder.path().join(new_file), &stall.bytes).unwrap();
    std::fs::write(&sidecar, old.replace(STALL, "new-stall-id")).unwrap();
    let changed = search(&editor, LANTERN);
    for expected in [new_file, &stall.source] {
        assert!(
            changed.unreadable.iter().any(|(file, _)| file == expected),
            "{changed:?}"
        );
    }
    assert!(!changed
        .open_instances
        .iter()
        .any(|instance| instance.inside.as_ref() == Some(&stall.source)));
    assert!(changed
        .uses
        .iter()
        .any(|row| row.file == new_file && row.count > 0));
    std::fs::write(&sidecar, old).unwrap();
    std::fs::write(
        folder.path().join(&stall.source),
        &editor.prefab_files[LANTERN].bytes,
    )
    .unwrap();
    let stale = search(&editor, LANTERN);
    assert!(stale
        .unreadable
        .iter()
        .any(|(file, _)| file == &stall.source));
    assert!(!stale
        .open_instances
        .iter()
        .any(|instance| instance.inside.as_ref() == Some(&stall.source)));
}

#[test]
fn rows_open_the_scene_or_prefab_and_select_the_instance() {
    let (folder, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    // A second saved scene with the same instances.
    let other = folder.path().join("copy.scene.json");
    std::fs::copy(&editor.path, &other).unwrap();
    let east = lantern_id(&editor, "east-stall");

    // In the open scene: select it from memory.
    editor.select(None);
    editor.asset_browser.project_uses = Some(editor.uses_search(
        &ctx,
        super::super::project_directory(&editor.path).to_owned(),
        LANTERN.into(),
        editor.prefab_files[LANTERN].source.clone(),
        true,
    ));
    editor.pick_project_use(Some(Pick::SelectObject(east.clone())), &ctx);
    assert_eq!(editor.draft.as_ref().map(|object| &object.id), Some(&east));
    assert_eq!(
        editor.hierarchy_search_reveal.as_deref(),
        Some(east.as_str())
    );

    // Select All Instances selects all three in the open scene.
    let ids = vec![
        east.clone(),
        lantern_id(&editor, "west-stall"),
        "square-lantern".into(),
    ];
    editor.pick_project_use(Some(Pick::SelectAll(ids.clone())), &ctx);
    let mut selected: Vec<_> = editor.selection.iter().cloned().collect();
    selected.sort();
    let mut expected = ids.clone();
    expected.sort();
    assert_eq!(selected, expected);

    // Another saved scene: the existing Open Scene path, then select.
    editor.pick_project_use(
        Some(Pick::OpenSceneObject(
            "copy.scene.json".into(),
            east.clone(),
        )),
        &ctx,
    );
    assert_eq!(
        editor.open_path.as_deref(),
        Some(other.display().to_string().as_str())
    );
    let session = ComponentSession::open(&other).unwrap();
    let opened = ComponentWorkspace::open_in_project(other.clone(), session, Some(&mut editor));
    assert_eq!(opened.draft.as_ref().map(|object| &object.id), Some(&east));
    assert_eq!(
        opened.hierarchy_search_reveal.as_deref(),
        Some(east.as_str())
    );
    assert!(opened.asset_browser.uses_reveal.is_none());
    assert!(!opened.session.is_dirty());

    // A prefab that nests it: open that prefab in Prefab Mode and select.
    let (_folder, mut editor) = sample_editor();
    editor.pick_project_use(
        Some(Pick::OpenPrefabObject(
            "Assets/Market Stall.prefab".into(),
            "stall-lantern".into(),
        )),
        &ctx,
    );
    assert!(editor.prefab_stage.is_some());
    assert_eq!(
        editor.draft.as_ref().map(|object| object.id.as_str()),
        Some("stall-lantern")
    );
    // Select All does nothing in Prefab Mode: it is for the open scene.
    editor.pick_project_use(Some(Pick::SelectAll(vec!["stall-lantern".into()])), &ctx);
    assert_eq!(editor.selection.len(), 1);
}

#[test]
fn cancelling_the_open_drops_the_pending_selection() {
    let (folder, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    let other = folder.path().join("copy.scene.json");
    std::fs::copy(&editor.path, &other).unwrap();
    editor.pick_project_use(
        Some(Pick::OpenSceneObject(
            "copy.scene.json".into(),
            "square-lantern".into(),
        )),
        &ctx,
    );
    assert!(editor.asset_browser.uses_reveal.is_some());
    // A different scene opens instead: nothing is selected for the old pick.
    editor.asset_browser.uses_reveal = Some((folder.path().join("gone.scene.json"), "x".into()));
    let session = ComponentSession::open(&other).unwrap();
    let opened = ComponentWorkspace::open_in_project(other, session, Some(&mut editor));
    assert_eq!(
        opened.draft.as_ref().map(|object| object.id.as_str()),
        Some("camera")
    );
}

/// MCP alone tells an overridden instance part and lists a prefab's
/// instances; objects outside an instance answer as before.
#[test]
fn mcp_names_overridden_parts_and_a_prefabs_instances() {
    use serde_json::json;
    let (folder, mut editor) = sample_editor();
    editor.assets = Some(rot_assets::AssetStore::open(folder.path()).unwrap());
    let flame = child_named(&editor, "square-lantern", "Flame");
    let mut object = editor.session.scene().objects[flame].clone();
    let flame = object.id.clone();
    object.transform.scale = [0.5, 0.5, 0.5];
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.refresh();

    let mut objects = Vec::new();
    let mut args = json!({});
    let page = loop {
        let page = editor.ai_command("scene", "scene_inspect", &args);
        objects.extend(page["result"]["objects"].as_array().unwrap().clone());
        match page["result"]["next_offset"].as_str() {
            Some(next) => args = json!({ "offset": next }),
            None => break page,
        }
    };
    let row = |id: &str| objects.iter().find(|row| row["id"] == id).unwrap().clone();
    assert_eq!(row(&flame)["prefab_root_id"], "square-lantern", "{page}");
    assert_eq!(row(&flame)["prefab_overrides"], 1);
    assert!(row("square-lantern").get("prefab_overrides").is_none());
    assert!(row("ground").get("prefab_root_id").is_none());

    let detail = editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id": "square-lantern"}),
    );
    assert_eq!(
        detail["result"]["prefab_overrides"],
        json!({"count": 1, "values": [{"object_id": flame, "property": "scale"}]}),
        "{detail}"
    );
    let detail = editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id": "east-stall"}),
    );
    assert!(detail["result"]["prefab_instance"].is_object());
    assert!(detail["result"].get("prefab_overrides").is_none());

    let uses =
        editor.dispatch_asset_project_op("scene", "asset_find_uses", &json!({"asset_id": LANTERN}));
    let result = &uses["result"];
    let scene = result["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["kind"] == "scene")
        .unwrap_or_else(|| panic!("{uses}"));
    let names: Vec<_> = scene["instances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (item["name"].clone(), item.get("inside_prefab").cloned()))
        .collect();
    assert_eq!(names.len(), 4, "{uses}");
    assert_eq!(
        names
            .iter()
            .filter(|(_, inside)| inside == &Some(json!("Assets/Market Stall.prefab")))
            .count(),
        2
    );
    assert_eq!(
        result["open_scene"]["instances"].as_array().unwrap().len(),
        4
    );
    assert_eq!(
        result["open_scene"]["instances"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["object_id"] == "square-lantern")
            .count(),
        1
    );
}

#[test]
fn find_uses_on_a_base_lists_its_prefab_variant() {
    let (_folder, mut editor) = sample_editor();
    editor
        .create_prefab_variant(LANTERN, Some("Red Lantern"))
        .unwrap();
    let found = search(&editor, LANTERN);
    let rows: Vec<_> = found
        .uses
        .iter()
        .map(|row| (row.kind, row.file.as_str(), row.count))
        .collect();
    assert!(
        rows.contains(&(FileKind::Prefab, "Assets/Red Lantern.prefab", 1)),
        "{rows:?}"
    );
}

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
        "square-lantern".to_owned(),
    ];
    expected.sort();
    assert_eq!(objects, expected);
    assert!(!found.truncated);

    // The stall: two instances in the scene, none inside another prefab.
    let found = search(&editor, STALL);
    let scene = found
        .uses
        .iter()
        .find(|row| row.kind == FileKind::Scene)
        .unwrap();
    assert_eq!(
        summary(&scene.instances),
        ["Market Stall · Scene Root", "Market Stall · Scene Root"]
    );

    // Any other asset lists no instances, as before.
    assert!(editor
        .prefab_instances_query("not-a-prefab", None)
        .is_none());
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

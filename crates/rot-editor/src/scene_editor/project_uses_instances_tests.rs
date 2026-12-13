//! Find Uses names a prefab's instances: in saved scenes, in prefabs that
//! nest it, and in the open scene; a row opens or selects the instance.
use super::*;
use crate::scene_editor::component_workspace::prefab_marks::tests::{
    child_named, sample_editor, LANTERN, STALL,
};
use crate::scene_editor::component_workspace::ComponentWorkspace;
use crate::scene_editor::project_scenes::{
    tests::{frame, key, settle_requested},
    Outcome,
};
use rot_scene::component_scene::ComponentSession;
use std::time::{Duration, Instant};

fn find_lantern(editor: &mut ComponentWorkspace, ctx: &egui::Context) {
    editor_theme::configure(ctx);
    editor.begin_project_uses(
        ctx,
        LANTERN.into(),
        editor.prefab_files[LANTERN].source.clone(),
        true,
    );
    let request = editor.asset_browser.project_uses.as_ref().unwrap();
    let deadline = Instant::now() + Duration::from_secs(8);
    while request.result().is_none() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let report = request.result().unwrap();
    assert!(
        report.unreadable.is_empty() && !report.truncated,
        "{report:?}"
    );
    assert!(!report
        .uses
        .iter()
        .any(|row| row.file == "market.scene.json"));
    assert_eq!(report.open_instances.len(), 4);
}

fn client_find(editor: &mut ComponentWorkspace, ctx: &egui::Context, id: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(8);
    let (lease, mut reply, _authority) =
        crate::bridge::owned_test_lease_from_app(deadline, Some("Find Uses"));
    editor.dispatch_ai_uses(ctx, "scene", &json!({"asset_id":id}), lease);
    loop {
        editor.poll_ai_uses();
        if let Some(result) = reply() {
            return result;
        }
        assert!(Instant::now() < deadline, "Find Uses did not answer");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn rename(editor: &mut ComponentWorkspace, name: &str) {
    let mut object = editor.session.scene().objects[0].clone();
    object.name = name.to_owned();
    editor
        .session
        .put_object(editor.session.revision(), object)
        .unwrap();
    editor.refresh();
}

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
    find_lantern(&mut editor, &ctx);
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
    assert!(editor.open_path.is_none());
    let mut picker = editor.scene_picker.take().expect("a pinned request");
    let Some(Outcome::Open(pin, document, false)) = settle_requested(&ctx, &mut picker, false)
    else {
        panic!("clean request did not open")
    };
    assert_eq!(pin.verify().unwrap(), other);
    let mut shell = crate::scene_editor::SceneEditor::shell(
        crate::workspace::Workspace::detached(),
        crate::recovery_ui::RecoveryUi::disabled(),
    );
    shell.component = Some(Box::new(editor));
    let next = shell.prepare_document(*document, Some(&pin));
    let opened = next.component.unwrap();
    assert_eq!(opened.draft.as_ref().map(|object| &object.id), Some(&east));
    assert_eq!(
        opened.hierarchy_search_reveal.as_deref(),
        Some(east.as_str())
    );
    assert!(opened.asset_browser.project_uses.is_none());
    assert!(!opened.session.is_dirty());

    // A prefab that nests it: open that prefab in Prefab Mode and select.
    let (_folder, mut editor) = sample_editor();
    find_lantern(&mut editor, &ctx);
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
    rename(&mut editor, "Local rename");
    let before = editor.selection.clone();
    let original = std::fs::read(&editor.path).unwrap();
    find_lantern(&mut editor, &ctx);
    editor.pick_project_use(
        Some(Pick::OpenSceneObject(
            "copy.scene.json".into(),
            "square-lantern".into(),
        )),
        &ctx,
    );
    let mut picker = editor.scene_picker.take().unwrap();
    assert!(settle_requested(&ctx, &mut picker, true).is_none());
    assert!(!picker.request_failed());
    assert!(matches!(
        frame(&ctx, &mut picker, true, key(egui::Key::Escape)),
        Some(Outcome::Cancel)
    ));
    drop(picker);
    assert!(editor.session.is_dirty());
    assert_eq!(editor.selection, before);
    assert_eq!(editor.session.scene().objects[0].name, "Local rename");
    assert_eq!(std::fs::read(&editor.path).unwrap(), original);
    editor.session.undo(editor.session.revision()).unwrap();
    assert_ne!(editor.session.scene().objects[0].name, "Local rename");
    // An unrelated Open after cancellation must not inherit the old reveal.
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

    std::fs::copy(&editor.path, folder.path().join("sibling.scene.json")).unwrap();
    let uses = client_find(&mut editor, &egui::Context::default(), LANTERN);
    let result = &uses["result"];
    assert_eq!(result["open_scene"]["unsaved_changes"], true, "{uses}");
    assert_eq!(result["partial"], false, "{uses}");
    assert!(result["files"]
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row["file"] != "market.scene.json"));
    let scene = result["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["kind"] == "scene")
        .unwrap_or_else(|| panic!("{uses}"));
    assert_eq!(scene["file"], "sibling.scene.json");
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

#[test]
fn project_uses_refuses_replacement_before_loading_and_at_dirty_confirmation() {
    for dirty in [false, true] {
        let (folder, mut editor) = sample_editor();
        let ctx = egui::Context::default();
        let other = folder.path().join("copy.scene.json");
        std::fs::copy(&editor.path, &other).unwrap();
        if dirty {
            rename(&mut editor, "Keep me");
        }
        let selection = editor.selection.clone();
        let original = std::fs::read(&editor.path).unwrap();
        find_lantern(&mut editor, &ctx);
        let active = editor.path.clone();
        let replace = || {
            std::fs::rename(&other, folder.path().join("previous.room")).unwrap();
            std::fs::copy(&active, &other).unwrap();
        };
        if !dirty {
            replace();
        }
        editor.pick_project_use(
            Some(Pick::OpenSceneObject(
                "copy.scene.json".into(),
                "square-lantern".into(),
            )),
            &ctx,
        );
        let mut picker = editor.scene_picker.take().unwrap();
        assert!(settle_requested(&ctx, &mut picker, dirty).is_none());
        if dirty {
            assert!(!picker.request_failed());
            replace();
            let Some(Outcome::Open(pin, _, true)) =
                frame(&ctx, &mut picker, true, key(egui::Key::Enter))
            else {
                panic!("expected a new Save and Open request")
            };
            // This exact check precedes Save in the workspace.
            assert!(pin.verify().is_err());
            assert!(editor.session.is_dirty());
        } else {
            assert!(picker.request_failed());
        }
        assert!(editor.open_path.is_none());
        assert_eq!(editor.selection, selection);
        assert_eq!(std::fs::read(&editor.path).unwrap(), original);
        assert_eq!(std::fs::read(&other).unwrap(), original);
    }
}

// The browser, the registered keyboard command and an approved app see
// one reference list, even if the saved scene disagrees with memory.
fn texture_editor(saved: bool) -> (tempfile::TempDir, ComponentWorkspace, String, String) {
    use rot_scene::{
        component_scene::ComponentScene, MaterialSource, OpaqueMaterial, Scene, Session,
    };
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    std::fs::create_dir(root.join("Assets")).unwrap();
    for name in ["Copper.png", "Other.png"] {
        let file = std::fs::File::create(root.join("Assets").join(name)).unwrap();
        let mut encoder = png::Encoder::new(file, 1, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[40, 120, 200])
            .unwrap();
    }
    let (store, issues) = rot_assets::AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty());
    let asset = |path: &str| {
        store
            .infos()
            .find(|info| info.source == path)
            .unwrap()
            .id
            .clone()
    };
    let copper = asset("Assets/Copper.png");
    let unused = asset("Assets/Other.png");
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let paint = OpaqueMaterial {
        base_color_texture: Some(copper.clone()),
        ..Default::default()
    };
    let path = root.join("scene.json");
    let material = MaterialSource::new(paint.clone())
        .unwrap()
        .write_json()
        .unwrap();
    std::fs::write(root.join("Assets/Paint.material.json"), material).unwrap();
    scene.materials.insert("plate".into(), paint);
    scene.save_new(root.join("sibling.scene.json")).unwrap();
    if !saved {
        scene
            .materials
            .insert("plate".into(), OpaqueMaterial::default());
    }
    scene.save_new(&path).unwrap();
    let session = ComponentSession::open(&path).unwrap();
    let mut editor = ComponentWorkspace::new(path, session);
    editor.asset_browser.refresh(&store, vec![], &[], &[], &[]);
    editor.assets = Some(store);
    (folder, editor, copper, unused)
}

#[test]
fn project_uses_shares_unsaved_texture_changes_and_excludes_the_saved_copy() {
    use crate::workspace::Action;
    for saved in [false, true] {
        let (_folder, mut editor, copper, unused) = texture_editor(saved);
        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        let before = std::fs::read(&editor.path).unwrap();
        let mut paint = editor.session.scene().materials["plate"].clone();
        paint.base_color_texture = (!saved).then(|| copper.clone());
        editor
            .session
            .set_material(editor.session.revision(), "plate", paint, None)
            .unwrap();
        editor.refresh();
        let rev = editor.session.revision();
        let selection = editor.selection.clone();
        editor.asset_browser.selected = Some(copper.clone());
        editor.command_from_ui(&ctx, Action::FindUses);
        let report = client_find(&mut editor, &ctx, &copper);
        let search = editor
            .asset_browser
            .project_uses
            .as_ref()
            .expect("registered action");
        assert_eq!(search.id, copper);
        let deadline = Instant::now() + Duration::from_secs(8);
        while search.result().is_none() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        }
        let result = &report["result"];
        assert_eq!(
            report,
            editor.ai_response("scene", Ok(uses_reply(search, search.result().unwrap()))),
            "{report}"
        );
        assert_eq!(
            result["open_scene"],
            json!({"uses":usize::from(!saved),"unsaved_changes":true})
        );
        assert_eq!(result["partial"], false, "{report}");
        assert_eq!(
            result["files"],
            json!([
                {"kind":"scene","file":"sibling.scene.json","uses":1},
                {"kind":"material","file":"Assets/Paint.material.json","uses":1}
            ])
        );
        assert_eq!(editor.selection, selection);
        assert_eq!(editor.asset_browser.selected.as_ref(), Some(&copper));
        assert_eq!(editor.session.revision(), rev);
        let report = client_find(&mut editor, &ctx, &unused);
        assert_eq!(report["result"]["files"], json!([]), "{report}");
        assert_eq!(report["result"]["open_scene"]["uses"], 0);
        assert_eq!(report["result"]["partial"], false);
        assert_eq!(std::fs::read(&editor.path).unwrap(), before);
        editor.session.undo(rev).unwrap();
        assert_eq!(
            editor.session.scene().materials["plate"]
                .base_color_texture
                .is_some(),
            saved
        );
    }
}

#[test]
fn project_uses_lease_revalidates_scope_and_drops_disconnected_work() {
    let (folder, mut editor, copper, _) = texture_editor(false);
    let ctx = egui::Context::default();
    let lease = || {
        crate::bridge::owned_test_lease_from_app(
            Instant::now() + Duration::from_secs(8),
            Some("Find Uses"),
        )
    };
    let args = json!({"asset_id":copper});
    let (request, mut reply, _authority) = lease();
    editor.dispatch_ai_uses(&ctx, "scene", &args, request);
    assert!(editor.ai_asset_uses.is_some() && reply().is_none());
    rename(&mut editor, "Local rename");
    editor.poll_ai_uses();
    assert_eq!(reply().unwrap()["error"]["code"], "stale_session");
    let (request, mut reply, authority) = lease();
    editor.dispatch_ai_uses(&ctx, "scene", &args, request);
    authority.revoke();
    editor.poll_ai_uses();
    assert!(editor.ai_asset_uses.is_none());
    assert!(reply().is_none_or(|r| r.get("result").is_none()));
    let (request, mut reply, _authority) = lease();
    editor.dispatch_ai_uses(&ctx, "scene", &args, request);
    editor.clear_ai_uses();
    editor.poll_ai_uses();
    assert!(reply().is_none_or(|r| r.get("result").is_none()));
    let (request, mut reply, _authority) = lease();
    editor.dispatch_ai_uses(&ctx, "scene", &args, request);
    editor.assets = Some(rot_assets::AssetStore::open(folder.path()).unwrap());
    editor.poll_ai_uses();
    assert_eq!(reply().unwrap()["error"]["code"], "stale_session");
    let (request, mut reply, _authority) = lease();
    editor.dispatch_ai_uses(
        &ctx,
        "scene",
        &json!({"asset_id":copper,"path":"scene.json"}),
        request,
    );
    assert_eq!(reply().unwrap()["error"]["code"], "invalid_arguments");
    let report = client_find(&mut editor, &ctx, &copper);
    assert_eq!(report["result"]["partial"], false, "{report}");
}

#[test]
fn project_uses_cannot_cross_a_zero_epoch_sibling_or_changed_prefab() {
    let (folder, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    let other = folder.path().join("copy.scene.json");
    std::fs::copy(&editor.path, &other).unwrap();
    find_lantern(&mut editor, &ctx);
    let old = editor.asset_browser.project_uses.take().unwrap();
    let session = ComponentSession::open(&other).unwrap();
    let mut next = ComponentWorkspace::open_in_project(other, session, Some(&mut editor));
    assert_eq!((editor.document_epoch, next.document_epoch), (0, 0));
    assert_ne!(editor.workspace_incarnation, next.workspace_incarnation);
    let before = next.selection.clone();
    next.asset_browser.project_uses = Some(old);
    assert!(next.pick_project_use(Some(Pick::SelectObject("square-lantern".into())), &ctx));
    assert_eq!(next.selection, before);
    assert!(next.error.is_some());
    next.error = None;
    next.begin_project_uses(
        &ctx,
        LANTERN.to_owned(),
        next.prefab_files[LANTERN].source.clone(),
        true,
    );
    next.prefab_files.get_mut(LANTERN).unwrap().hash = "different".into();
    next.show_project_uses(&ctx);
    assert!(next.asset_browser.project_uses.is_none());
    assert_eq!(next.selection, before);
    assert!(next.error.is_some());
}

#[test]
fn project_uses_no_hits_with_a_gap_is_not_proof_of_an_unused_asset() {
    let (folder, mut editor, _, unused) = texture_editor(false);
    std::fs::write(folder.path().join("bad.scene.json"), b"{").unwrap();
    let report = client_find(&mut editor, &egui::Context::default(), &unused);
    assert_eq!(report["result"]["files"], json!([]));
    assert_eq!(report["result"]["partial"], true);
    assert_eq!(report["result"]["unreadable"][0]["file"], "bad.scene.json");
}

#[path = "project_uses_scope_tests.rs"]
mod scope_tests;

use super::*;
use crate::scene_editor::project_scenes::Picker;

#[test]
fn project_uses_palette_finds_the_selected_asset_and_escape_cancels() {
    let (_folder, mut editor, copper, _) = texture_editor(false);
    let ctx = egui::Context::default();
    editor_theme::configure(&ctx);
    let before = std::fs::read(&editor.path).unwrap();
    let revision = editor.session.revision();
    let history = editor.session.history_position();
    let selection = editor.selection.clone();
    editor.asset_browser.selected = Some(copper.clone());
    let draw = |editor: &mut ComponentWorkspace, mut events: Vec<egui::Event>, modifiers| {
        for event in &mut events {
            if let egui::Event::Key {
                modifiers: binding, ..
            } = event
            {
                *binding = modifiers;
            }
        }
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1366.0, 768.0),
                )),
                events,
                ..Default::default()
            },
            |ui| {
                assert!(editor.show_workspace(ui, false).is_none());
            },
        )
        .textures_delta
        .clear();
    };
    let plain = egui::Modifiers::NONE;
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..plain
    };
    draw(&mut editor, vec![], plain);
    draw(&mut editor, key(egui::Key::K), ctrl);
    draw(&mut editor, vec![], plain);
    assert!(editor.palette.is_some());
    draw(
        &mut editor,
        vec![egui::Event::Text("Find Uses".into())],
        plain,
    );
    draw(&mut editor, vec![], plain);
    draw(&mut editor, key(egui::Key::Enter), plain);
    assert!(editor.palette.is_none());
    assert_eq!(
        editor
            .asset_browser
            .project_uses
            .as_ref()
            .expect("keyboard search")
            .id,
        copper
    );
    draw(&mut editor, vec![], plain);
    draw(&mut editor, key(egui::Key::Escape), plain);
    draw(&mut editor, vec![], plain);
    assert!(editor.asset_browser.project_uses.is_none());
    assert!(editor.scene_picker.is_none());
    assert_eq!(editor.asset_browser.selected.as_ref(), Some(&copper));
    assert_eq!(editor.selection, selection);
    assert_eq!(editor.session.history_position(), history);
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(std::fs::read(&editor.path).unwrap(), before);
}

#[test]
fn project_uses_exit_cancels_search_and_keeps_the_dirty_scene() {
    let (_dir, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    let written = std::fs::read(&editor.path).unwrap();
    rename(&mut editor, "Unsaved");
    let revision = editor.session.revision();
    editor.begin_project_uses(
        &ctx,
        LANTERN.into(),
        editor.prefab_files[LANTERN].source.clone(),
        true,
    );
    assert!(editor.asset_browser.project_uses.is_some());
    editor.request_exit(false);
    assert!(editor.close_pending && !editor.close_approved);
    assert!(editor.asset_browser.project_uses.is_none());
    assert!(editor.session.is_dirty());
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(std::fs::read(&editor.path).unwrap(), written);
}

#[test]
fn project_uses_selects_only_an_unambiguous_result_file() {
    for ambiguous in [false, true] {
        let (dir, mut editor) = sample_editor();
        let store = rot_assets::AssetStore::open(dir.path()).unwrap();
        let mut files: Vec<_> = editor.prefab_files.values().cloned().collect();
        let source = editor.prefab_files[STALL].source.clone();
        if ambiguous {
            let mut other = editor.prefab_files[STALL].clone();
            other.source = "Assets/Other.prefab".into();
            files.push(other);
        }
        editor
            .asset_browser
            .refresh(&store, vec![], &[], &files, &[]);
        editor.assets = Some(store);
        editor.asset_browser.selected = Some(LANTERN.to_owned());
        let ctx = egui::Context::default();
        find_lantern(&mut editor, &ctx);
        assert!(editor.pick_project_use(Some(Pick::Select(source)), &ctx));
        if ambiguous {
            assert_eq!(editor.asset_browser.selected.as_deref(), Some(LANTERN));
            assert_eq!(
                editor.error.as_deref(),
                Some(Text::ProjectUsesTargetUnavailable.plain())
            );
        } else {
            assert_eq!(editor.asset_browser.selected.as_deref(), Some(STALL));
        }
    }
}

fn request(editor: &mut ComponentWorkspace, ctx: &egui::Context) -> Picker {
    find_lantern(editor, ctx);
    assert!(editor.pick_project_use(
        Some(Pick::OpenSceneObject(
            "copy.scene.json".into(),
            "square-lantern".into()
        )),
        ctx
    ));
    editor.asset_browser.project_uses = None;
    editor.scene_picker.take().unwrap()
}

fn dirty_request() -> (tempfile::TempDir, ComponentWorkspace, egui::Context, Picker) {
    let (folder, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    std::fs::copy(&editor.path, folder.path().join("copy.scene.json")).unwrap();
    rename(&mut editor, "Unsaved");
    let mut picker = request(&mut editor, &ctx);
    assert!(settle_requested(&ctx, &mut picker, true).is_none());
    assert!(picker.source_current(&editor) && !picker.request_failed());
    (folder, editor, ctx, picker)
}

#[test]
fn project_uses_rechecks_the_source_while_waiting_for_confirmation() {
    for change_asset in [true, false] {
        let (_dir, mut editor, ctx, mut picker) = dirty_request();
        let written = std::fs::read(&editor.path).unwrap();
        if change_asset {
            editor.prefab_files.get_mut(LANTERN).unwrap().hash = "replacement".into();
        } else {
            rename(&mut editor, "A newer edit");
        }
        assert!(!picker.source_current(&editor));
        let Some(Outcome::Open(pin, _, true)) =
            frame(&ctx, &mut picker, true, key(egui::Key::Enter))
        else {
            panic!("expected a fresh confirmation")
        };
        assert!(
            pin.verify().is_ok(),
            "the destination itself is still valid"
        );
        assert!(pin.check_source(Some(&editor)).is_err());
        assert!(editor.session.is_dirty());
        assert_eq!(std::fs::read(&editor.path).unwrap(), written);
    }
}

#[test]
fn project_uses_save_confirmation_permits_only_its_own_save() {
    let (_dir, mut editor, ctx, mut picker) = dirty_request();
    let Some(Outcome::Open(mut pin, _, true)) =
        frame(&ctx, &mut picker, true, key(egui::Key::Enter))
    else {
        panic!("expected Save and Open")
    };
    pin.check_source(Some(&editor)).unwrap();
    pin.verify().unwrap();
    assert!(editor.save(), "{:?}", editor.error);
    assert!(pin.check_source(Some(&editor)).is_err());
    pin.saved_source();
    pin.check_source(Some(&editor)).unwrap();
    rename(&mut editor, "Later");
    assert!(pin.check_source(Some(&editor)).is_err());
}

#[test]
fn project_uses_rejects_restored_mtime_during_dirty_confirmation() {
    let (dir, editor, ctx, mut picker) = dirty_request();
    let path = dir.path().join("copy.scene.json");
    let before = std::fs::read_to_string(&path).unwrap();
    let after = before.replacen("Overlook", "Modified", 1);
    assert_eq!(before.len(), after.len());
    assert_ne!(before, after);
    let mtime = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::thread::sleep(Duration::from_millis(24));
    std::fs::write(&path, &after).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
    assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), mtime);
    let Some(Outcome::Open(pin, _, true)) = frame(&ctx, &mut picker, true, key(egui::Key::Enter))
    else {
        panic!("expected Save and Open")
    };
    pin.check_source(Some(&editor)).unwrap();
    assert!(pin.verify().is_err());
    #[cfg(windows)]
    assert!(pin.pin_for_adoption().is_err());
    assert!(editor.session.is_dirty());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), after);
}

#[test]
fn project_uses_drops_results_after_project_replacement() {
    let (folder, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    editor.assets = Some(rot_assets::AssetStore::open(folder.path()).unwrap());
    let deadline = Instant::now() + Duration::from_secs(8);
    let (lease, mut reply, _authority) =
        crate::bridge::owned_test_lease_from_app(deadline, Some("scope"));
    editor.dispatch_ai_uses(&ctx, "s", &json!({"asset_id":LANTERN}), lease);
    find_lantern(&mut editor, &ctx);
    let pending = editor.ai_asset_uses.as_ref().unwrap();
    while !pending.finished() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let moved = tempfile::tempdir_in(folder.path().parent().unwrap()).unwrap();
    let old = moved.path().join("original");
    std::fs::rename(folder.path(), &old).unwrap();
    std::fs::create_dir(folder.path()).unwrap();
    let previous = editor.selection.clone();
    editor.poll_ai_uses();
    assert_eq!(reply().unwrap()["error"]["code"], "stale_session");
    editor.show_project_uses(&ctx);
    assert!(editor.asset_browser.project_uses.is_none());
    assert!(editor.error.is_some());
    assert_eq!(editor.selection, previous);
}

#[test]
fn project_uses_rejects_a_new_containing_prefab_with_an_old_object_id() {
    let (_dir, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    find_lantern(&mut editor, &ctx);
    let before = editor.selection.clone();
    let files = editor.prefab_files.values().cloned().collect::<Vec<_>>();
    let mut changed = files.clone();
    let outer = changed.iter_mut().find(|file| file.id == STALL).unwrap();
    let mut source: Value = serde_json::from_slice(&outer.bytes).unwrap();
    source["scene"]["objects"][0]["name"] = json!("An updated stall");
    *outer = rot_assets::PrefabFile::from_bytes(
        outer.id.clone(),
        outer.source.clone(),
        serde_json::to_vec(&source).unwrap().into(),
    );
    let mut issues = vec![];
    editor.adopt_prefabs(&mut changed, &mut issues);
    assert!(issues.is_empty(), "{issues:?}");
    assert_ne!(files, changed);
    assert!(editor.pick_project_use(
        Some(Pick::OpenPrefabObject(
            "Assets/Market Stall.prefab".into(),
            "stall-lantern".into()
        )),
        &ctx
    ));
    assert!(editor.prefab_stage.is_none() && editor.error.is_some());
    assert_eq!(editor.selection, before);
}

#[test]
fn project_uses_in_prefab_mode_reports_the_host_without_changing_the_draft() {
    let (dir, mut editor) = sample_editor();
    let ctx = egui::Context::default();
    editor.assets = Some(rot_assets::AssetStore::open(dir.path()).unwrap());
    let host = client_find(&mut editor, &ctx, LANTERN);
    editor.open_prefab_stage(STALL).unwrap();
    let before = editor.session.shared_scene();
    let stage = client_find(&mut editor, &ctx, LANTERN);
    for key in ["files", "open_scene", "unreadable", "partial"] {
        assert_eq!(stage["result"][key], host["result"][key], "{stage}");
    }
    find_lantern(&mut editor, &ctx);
    assert!(!editor.pick_project_use(Some(Pick::OpenScene("other.scene.json".into())), &ctx));
    assert!(editor.prefab_stage.is_some() && editor.scene_picker.is_none());
    assert_eq!(editor.session.scene(), before.as_ref());
}

use super::*;
use crate::scene_editor::project_scenes::Picker;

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

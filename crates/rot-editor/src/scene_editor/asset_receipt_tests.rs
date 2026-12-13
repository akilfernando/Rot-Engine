//! Hold a real worker completion while a newer catalog reaches the editor.
use super::*;
use rot_assets::{AssetInfo, AssetStore, TextureFilterMode, TextureImportSettings};
use rot_scene::component_scene::{ComponentScene, ComponentSession};
use std::{
    fs,
    sync::mpsc::{sync_channel, Receiver},
    time::{Duration, Instant},
};

const TILE: &str = "Assets/tile.png";
const DISC: &[u8] = include_bytes!("../../../../examples/content/sprites/Assets/disc.png");
#[cfg(target_os = "linux")]
const FRAME: &[u8] = include_bytes!("../../../../examples/content/sprites/Assets/frame.png");
const LIMIT: Duration = Duration::from_secs(15);

struct Trial {
    editor: ComponentWorkspace,
    ctx: egui::Context,
    root: tempfile::TempDir,
}

impl Trial {
    fn new(source: &str) -> Self {
        Self::with_bytes(source, DISC)
    }

    fn with_bytes(source: &str, bytes: &[u8]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("scene.json");
        ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::empty("tile")).unwrap(),
        )
        .unwrap()
        .save_new(&path)
        .unwrap();
        fs::create_dir(root.path().join("Assets")).unwrap();
        fs::write(root.path().join(source), bytes).unwrap();
        AssetStore::open(root.path())
            .unwrap()
            .import("tile", source)
            .unwrap();
        let mut trial = Self {
            editor: ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap()),
            ctx: egui::Context::default(),
            root,
        };
        trial.wait_for(|store| store.asset_info("tile").is_some());
        trial
    }

    fn wait_for(&mut self, ready: impl Fn(&AssetStore) -> bool) {
        self.wait_snapshot(|editor| editor.assets.as_ref().is_some_and(&ready));
    }

    fn wait_snapshot(&mut self, ready: impl Fn(&ComponentWorkspace) -> bool) {
        let deadline = Instant::now() + LIMIT;
        loop {
            self.editor.poll_assets(&self.ctx);
            if ready(&self.editor) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "waiting for the catalog: {:?}",
                self.editor.asset_error
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn store(&self) -> &AssetStore {
        self.editor.assets.as_ref().unwrap()
    }

    fn tile(&self) -> &AssetInfo {
        self.store().asset_info("tile").unwrap()
    }

    fn hold_result(&mut self) {
        // Do not let poll_asset_write consume the result until the test chooses.
        let worker = &mut self.editor.ai_asset_write.as_mut().unwrap().worker;
        wait_and_replay(&mut worker.prepared);
        self.editor.poll_asset_write(&self.ctx, false);
        let worker = &mut self.editor.ai_asset_write.as_mut().unwrap().worker;
        wait_and_replay(&mut worker.result);
        self.editor.poll_assets(&self.ctx);
    }

    fn refresh(&mut self) {
        let before = self.store().revision();
        self.editor
            .asset_watcher
            .as_ref()
            .unwrap()
            .refresh()
            .unwrap();
        self.wait_for(|store| store.revision() > before);
    }

    fn finish(&mut self) {
        self.editor.poll_asset_write(&self.ctx, false);
        assert!(self.editor.ai_asset_write.is_none());
    }
}

fn wait_and_replay<T>(receiver: &mut Receiver<T>) {
    let value = receiver.recv_timeout(LIMIT).unwrap();
    let (send, replay) = sync_channel(1);
    send.send(value).unwrap();
    *receiver = replay;
}

fn pixel() -> TextureImportSettings {
    TextureImportSettings {
        filter: TextureFilterMode::Pixel,
        ..Default::default()
    }
}

#[test]
fn superseded_filter_does_not_create_an_inspector_undo() {
    let mut trial = Trial::new(TILE);
    trial.editor.queue_texture_settings("tile".into(), pixel());
    trial.hold_result();
    assert_eq!(trial.tile().texture_settings, pixel());
    trial
        .store()
        .edit_texture_settings("tile", TILE, pixel(), Default::default())
        .unwrap();
    trial.refresh();
    let external = fs::read(trial.root.path().join("Assets/tile.png.rotmeta")).unwrap();
    trial.finish();
    assert_eq!(
        trial.tile().texture_settings,
        TextureImportSettings::default()
    );
    assert_eq!(trial.editor.session.history_position(), (0, 0));
    let error = trial.editor.asset_import_error.as_deref().unwrap();
    assert!(error.contains("Refresh"), "{error}");
    assert_eq!(
        fs::read(trial.root.path().join("Assets/tile.png.rotmeta")).unwrap(),
        external
    );
}

#[test]
fn a_sidecar_error_can_arrive_without_a_new_revision() {
    let mut trial = Trial::new(TILE);
    trial.editor.queue_texture_settings("tile".into(), pixel());
    trial.hold_result();
    let revision = trial.store().revision();
    let path = trial.root.path().join("Assets/tile.png.rotmeta");
    fs::write(&path, b"{").unwrap();
    trial
        .editor
        .asset_watcher
        .as_ref()
        .unwrap()
        .refresh()
        .unwrap();
    trial.wait_snapshot(|editor| editor.asset_browser.issues.contains_key(TILE));
    assert_eq!(trial.store().revision(), revision);
    assert_eq!(trial.tile().status, rot_assets::AssetStatus::Ready);
    trial.finish();
    assert_eq!(trial.editor.session.history_position(), (0, 0));
    assert!(trial.editor.asset_import_error.is_some());
    assert_eq!(fs::read(path).unwrap(), b"{");
}

#[test]
fn sound_undo_checks_which_settings_another_import_occupies() {
    use rot_assets::{SoundEncoding, SoundLoadType};
    let streaming = SoundImportSettings {
        load_type: Some(SoundLoadType::Streaming),
        ..Default::default()
    };
    for encoding in [SoundEncoding::PreserveSource, SoundEncoding::FlacBalanced] {
        let mut trial = Trial::with_bytes(
            "Assets/tile.wav",
            include_bytes!("../../../../examples/content/timeline/Assets/Chime.wav"),
        );
        let original = trial.tile().sound_settings();
        assert_eq!(original, SoundImportSettings::default());
        trial.editor.queue_sound_settings("tile".into(), streaming);
        trial.hold_result();
        assert_eq!(trial.tile().sound_settings(), streaming);
        let path = trial.root.path().join("Assets/tile.wav.rotmeta");
        let entry: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let sibling = json!({"id":"other", "sound_encoding":encoding});
        let external = serde_json::to_vec(&json!({"imports":[entry, sibling]})).unwrap();
        fs::write(&path, &external).unwrap();
        trial.refresh();
        assert!(trial.editor.asset_browser.issues.is_empty());
        assert_eq!(
            trial.store().asset_info("other").unwrap().sound_encoding,
            encoding
        );
        assert_eq!(trial.tile().sound_settings(), streaming);
        trial.finish();
        assert_eq!(fs::read(&path).unwrap(), external);
        if encoding == original.encoding {
            assert_eq!(trial.editor.session.history_position(), (0, 0));
            assert!(trial
                .editor
                .asset_import_error
                .as_deref()
                .unwrap()
                .contains("Undo"));
        } else {
            assert_eq!(trial.editor.session.history_position(), (1, 1));
            assert!(trial.editor.asset_import_error.is_none());
            let revision = trial.editor.session.revision();
            trial.editor.prefab_history(revision, true).unwrap();
            trial.wait_for(|store| store.asset_info("tile").unwrap().sound_settings() == original);
            assert_eq!(
                trial.store().asset_info("other").unwrap().sound_encoding,
                encoding
            );
        }
    }
}

#[cfg(target_os = "linux")]
fn app_edit(trial: &mut Trial, filter: &str, between: impl FnOnce(&mut Trial)) -> Value {
    let args = json!({
        "expected_session_token": "test-token",
        "expected_revision": trial.editor.session.revision().to_string(),
        "expected_asset_revision": trial.store().revision().to_string(),
        "asset_id":"tile", "filter":filter,
    });
    let (lease, mut reply, _authority) =
        crate::bridge::owned_test_lease_from_app(Instant::now() + LIMIT, Some("Paint"));
    trial
        .editor
        .dispatch_asset_write("test-token", "asset_texture_settings", &args, lease);
    trial.hold_result();
    between(trial);
    trial.finish();
    reply().unwrap()
}

#[cfg(target_os = "linux")]
#[test]
fn delayed_reply_uses_the_adopted_row_and_keeps_one_usable_undo() {
    for changed in [TILE, "Assets/other.png"] {
        let mut trial = Trial::new(TILE);
        let original = trial.tile().hash.clone();
        let result = app_edit(&mut trial, "pixel", |trial| {
            fs::write(trial.root.path().join(changed), FRAME).unwrap();
            trial.refresh();
        });
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(trial.tile().hash != original, changed == TILE);
        assert_eq!(result["result"]["asset"], json!(trial.tile()));
        assert_eq!(
            result["result"]["asset_revision"],
            trial.store().revision().to_string()
        );
        assert_eq!(trial.tile().texture_settings, pixel());
        assert_eq!(trial.editor.session.history_position(), (1, 1));
        let revision = trial.editor.session.revision();
        trial.editor.prefab_history(revision, true).unwrap();
        trial.wait_for(|store| {
            store.asset_info("tile").unwrap().texture_settings == Default::default()
        });
        assert_eq!(fs::read(trial.root.path().join(changed)).unwrap(), FRAME);
        let revision = trial.editor.session.revision();
        trial.editor.prefab_history(revision, false).unwrap();
        trial.wait_for(|store| store.asset_info("tile").unwrap().texture_settings == pixel());
        let Trial { editor, root, .. } = trial;
        drop(editor);
        let (store, issues) = AssetStore::open_project(root.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(store.asset_info("tile").unwrap().texture_settings, pixel());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn no_op_and_legacy_imports_cannot_report_superseded_settings() {
    let mut trial = Trial::new(TILE);
    let revision = trial.store().revision();
    let no_op = app_edit(&mut trial, "smooth", |_| {});
    assert_eq!(no_op["ok"], true, "{no_op}");
    assert_eq!(trial.store().revision(), revision);
    let superseded = app_edit(&mut trial, "smooth", |trial| {
        trial
            .store()
            .edit_texture_settings("tile", TILE, Default::default(), pixel())
            .unwrap();
        trial.refresh();
    });
    assert_eq!(
        superseded["error"]["code"], "stale_asset_revision",
        "{superseded}"
    );
    assert_eq!(trial.tile().texture_settings, pixel());
    assert_eq!(trial.editor.session.history_position(), (0, 0));
    assert!(trial.editor.recent_ai_asset_edit().is_none());

    // The catalog can have an older source outside Assets. Reconciliation
    // reapplies its existing sidecar. Do not claim a change that did not stick.
    let mut legacy = Trial::new("tile.png");
    let path = legacy.root.path().join("tile.png.rotmeta");
    let saved = fs::read(&path).unwrap();
    let result = app_edit(&mut legacy, "pixel", |_| {});
    assert_eq!(result["error"]["code"], "stale_asset_revision", "{result}");
    assert_eq!(
        legacy.tile().texture_settings,
        TextureImportSettings::default()
    );
    assert_eq!(fs::read(path).unwrap(), saved);
    assert_eq!(legacy.editor.session.history_position(), (0, 0));
}

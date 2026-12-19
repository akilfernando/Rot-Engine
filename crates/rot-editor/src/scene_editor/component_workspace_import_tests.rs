use super::*;
use crate::scene_editor::project_assets::{ImportResult, ProjectAssets};
use rot_assets::{AssetKind, AssetStatus, AssetStore};
use rot_scene::{component_scene::ComponentScene, Scene, Session};
use std::fs;
use std::path::Path;
use std::sync::{atomic::AtomicBool, mpsc, Arc};
use std::time::{Duration, Instant};

const MODEL: &[u8] = include_bytes!("../../../rot-assets/tests/fixtures/fbx/textured_cube.glb");
const TEXTURE: &[u8] =
    include_bytes!("../../../../examples/rot-platformer/Assets/Kenney/Textures/colormap.png");
const WAIT: Duration = Duration::from_secs(15);

#[derive(Debug)]
struct DroppedPath(PathBuf);

impl egui::DroppedFile for DroppedPath {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        panic!("The file drop should send its path to the worker without reading bytes");
    }
}

fn workspace(path: &Path) -> ComponentWorkspace {
    let mut editor = ComponentWorkspace::new(path.into(), ComponentSession::open(path).unwrap());
    editor.adopt_workspace(Workspace::at_for_test(path.with_extension("editor.json")));
    editor
}

fn draw(editor: &mut ComponentWorkspace, ctx: &egui::Context, input: egui::RawInput) {
    ctx.run_ui(input, |ui| {
        editor.show_workspace(ui, false);
    })
    .textures_delta
    .clear();
}

fn until(
    editor: &mut ComponentWorkspace,
    ctx: &egui::Context,
    done: impl Fn(&ComponentWorkspace) -> bool,
) {
    let deadline = Instant::now() + WAIT;
    loop {
        draw(editor, ctx, egui::RawInput::default());
        if done(editor) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "Assets did not update: {:?}, {:?}",
            editor.asset_error,
            editor.asset_import_error
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn imported_ids(store: &AssetStore) -> (String, String) {
    let model = store
        .models()
        .find(|model| model.source == "Assets/textured_cube.glb")
        .unwrap();
    let texture = store
        .infos()
        .find(|info| info.source == "Assets/Materials/colormap.png")
        .unwrap();
    assert_eq!(texture.kind, AssetKind::Texture);
    assert_eq!(texture.status, AssetStatus::Ready);
    (model.id.clone(), texture.id.clone())
}

#[test]
fn asset_package_commands_respect_an_active_job_and_recover_on_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scene.json");
    fs::create_dir(dir.path().join("Assets")).unwrap();
    ComponentScene::from_legacy(&Session::new(Scene::empty("packages")).unwrap())
        .unwrap()
        .save_new(&path)
        .unwrap();
    let ctx = egui::Context::default();
    let mut editor = workspace(&path);
    let (sender, job) = mpsc::channel();
    editor.package_job = Some(job);
    for action in [Action::ExportPackage, Action::ImportPackage] {
        assert!(matches!(editor.command(action), Handled::NeedsContext));
        editor.command_from_ui(&ctx, action);
        assert_eq!(
            editor.asset_import_error.take().as_deref(),
            Some(Text::PackageBusy.plain())
        );
        assert!(!editor.can_pick_asset_files());
    }
    drop(sender);
    until(&mut editor, &ctx, |editor| editor.package_job.is_none());
    assert!(editor.can_pick_asset_files());
}

#[test]
fn dropped_file_event_imports_into_the_open_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("Basic 3D Étude");
    fs::create_dir_all(project.join("Assets/Materials")).unwrap();
    let path = project.join("scene.json");
    let initial =
        ComponentScene::from_legacy(&Session::new(Scene::empty("import")).unwrap()).unwrap();
    initial.save_new(&path).unwrap();

    let outside = tempfile::tempdir().unwrap();
    let model = outside.path().join("textured_cube.glb");
    fs::write(&model, MODEL).unwrap();
    let texture = outside.path().join("colormap.png");
    fs::write(&texture, TEXTURE).unwrap();

    let ctx = egui::Context::default();
    let mut editor = workspace(&path);
    until(&mut editor, &ctx, |editor| editor.assets.is_some());
    assert!(matches!(
        editor.command(Action::ImportAsset),
        Handled::NeedsContext
    ));
    assert!(editor.can_pick_asset_files());
    let revision = editor.session.revision();
    draw(
        &mut editor,
        &ctx,
        egui::RawInput {
            dropped_files: vec![Arc::new(DroppedPath(model))],
            ..Default::default()
        },
    );
    assert!(editor.asset_import.is_some());
    until(&mut editor, &ctx, |editor| editor.asset_import.is_none());
    assert!(
        editor.asset_import_error.is_none(),
        "{:?}",
        editor.asset_import_error
    );
    assert_eq!(editor.session.revision(), revision);
    assert!(!editor.session.is_dirty());
    assert_eq!(editor.session.history_label(true), None);

    editor.command(Action::CreateEmpty);
    assert!(editor.session.is_dirty());
    let revision = editor.session.revision();
    let undo = editor.session.history_label(true).unwrap().to_owned();

    // Deliver the native dialog's paths through its normal frame receiver.
    // The captured folder can differ from the pane's current folder.
    let (send, receive) = mpsc::sync_channel(1);
    editor.asset_picker = Some(("Assets/Materials".into(), receive));
    send.send(vec![texture]).unwrap();
    editor.asset_import_frame(&ctx, true);
    assert!(editor.asset_picker.is_some());
    assert!(editor.asset_import.is_none());
    draw(&mut editor, &ctx, egui::RawInput::default());
    assert!(editor.asset_picker.is_none());
    assert!(editor.asset_import.is_some());
    until(&mut editor, &ctx, |editor| editor.asset_import.is_none());
    assert!(
        editor.asset_import_error.is_none(),
        "{:?}",
        editor.asset_import_error
    );
    assert!(editor.pane_visible(Pane::Assets));
    assert!(editor.session.is_dirty());
    assert_eq!(editor.session.revision(), revision);
    assert_eq!(editor.session.history_label(true), Some(undo.as_str()));
    let ids = imported_ids(editor.assets.as_ref().unwrap());
    for (source, expected, id) in [
        ("Assets/textured_cube.glb", MODEL, &ids.0),
        ("Assets/Materials/colormap.png", TEXTURE, &ids.1),
    ] {
        assert_eq!(fs::read(project.join(source)).unwrap(), expected);
        let sidecar = fs::read(project.join(format!("{source}.rotmeta"))).unwrap();
        let sidecar: serde_json::Value = serde_json::from_slice(&sidecar).unwrap();
        assert_eq!(sidecar["id"].as_str(), Some(id.as_str()));
    }
    drop(editor);

    let mut reopened = workspace(&path);
    until(&mut reopened, &ctx, |editor| editor.assets.is_some());
    let store = reopened.assets.as_ref().unwrap();
    assert_eq!(imported_ids(store), ids);
    let drag = asset_panel::AssetDrag::for_test(&ids.0, store, false);
    reopened.place_asset(&drag, None);
    assert!(reopened.error.is_none(), "{:?}", reopened.error);
    assert!(reopened.session.scene().objects.len() > initial.objects.len());
    let placed = reopened.session.scene().clone();
    reopened.command(Action::Undo);
    assert_eq!(reopened.session.scene(), &initial);
    reopened.command(Action::Redo);
    assert_eq!(reopened.session.scene(), &placed);
    assert!(reopened.save());
    assert_eq!(ComponentSession::open(&path).unwrap().scene(), &placed);
}

#[test]
fn manual_asset_import_handles_collisions_errors_and_cancellation() {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("Assets");
    let models = assets.join("Models");
    fs::create_dir_all(&models).unwrap();
    let original = b"existing texture bytes";
    let original_meta = br#"{"id":"existing-texture"}"#;
    let orphan_meta = br#"{"id":"protected-orphan"}"#;
    fs::write(models.join("colormap.png"), original).unwrap();
    fs::write(models.join("colormap.png.rotmeta"), original_meta).unwrap();
    fs::write(models.join("colormap 2.png.rotmeta"), orphan_meta).unwrap();

    let outside = tempfile::tempdir().unwrap();
    let texture = outside.path().join("colormap.png");
    fs::write(&texture, TEXTURE).unwrap();
    let corrupt = outside.path().join("corrupt.png");
    fs::write(&corrupt, b"not a PNG").unwrap();
    let unsupported = outside.path().join("unsupported.txt");
    fs::write(&unsupported, b"text").unwrap();
    let directory = outside.path().join("directory.png");
    fs::create_dir(&directory).unwrap();
    let oversized = outside.path().join("oversized.lua");
    let limit = AssetStore::project_source_limit("Assets/oversized.lua").unwrap();
    fs::File::create(&oversized)
        .unwrap()
        .set_len((limit + 1) as u64)
        .unwrap();

    let worker = ProjectAssets::start(dir.path().into(), &egui::Context::default()).unwrap();
    let import = |folder: &str, files, cancelled| -> ImportResult {
        worker
            .import_files(folder.into(), files, Arc::new(AtomicBool::new(cancelled)))
            .unwrap()
            .recv_timeout(WAIT)
            .unwrap()
    };
    let result = import(
        "Assets/Models",
        vec![unsupported, directory, oversized, texture.clone(), corrupt],
        false,
    );
    assert!(!result.cancelled);
    assert_eq!(result.errors.len(), 3, "{result:?}");
    for (error, name) in
        result
            .errors
            .iter()
            .zip(["unsupported.txt", "directory.png", "oversized.lua"])
    {
        assert!(error.contains(name), "{error}");
    }
    assert!(result.errors[2].contains("import limit"));
    let duplicate = models.join("colormap 3.png");
    let snapshot = worker.take_update().unwrap().unwrap();
    assert!(snapshot.store.infos().any(|info| {
        info.source == "Assets/Models/colormap 3.png" && info.status == AssetStatus::Ready
    }));
    assert!(
        snapshot.issues.iter().any(|issue| {
            issue.path == "Assets/Models/corrupt.png" && issue.status == AssetStatus::Invalid
        }),
        "{:?}",
        snapshot.issues
    );
    assert_eq!(fs::read(&duplicate).unwrap(), TEXTURE);
    assert_eq!(fs::read(models.join("colormap.png")).unwrap(), original);
    assert_eq!(
        fs::read(models.join("colormap.png.rotmeta")).unwrap(),
        original_meta
    );
    assert_eq!(
        fs::read(models.join("colormap 2.png.rotmeta")).unwrap(),
        orphan_meta
    );
    assert!(!models.join("colormap 2.png").exists());
    assert!(import("Assets", vec![duplicate], false).errors.is_empty());
    assert!(!assets.join("colormap 3.png").exists());

    let result = import("Assets/Models", vec![texture.clone()], true);
    assert!(result.cancelled);
    assert!(result.errors.is_empty());
    assert!(!models.join("colormap 4.png").exists());
    assert!(!models.join("colormap 4.png.rotmeta").exists());

    let result = import("Assets/../", vec![texture.clone()], false);
    assert!(!result.cancelled);
    assert_eq!(result.errors.len(), 1);
    assert!(!dir.path().join("colormap.png").exists());

    let redirect = assets.join("Redirect");
    let outside_destination = tempfile::tempdir().unwrap();
    #[cfg(target_os = "linux")]
    std::os::unix::fs::symlink(outside_destination.path(), &redirect).unwrap();
    #[cfg(windows)]
    {
        let result = std::process::Command::new("cmd")
            .current_dir(&assets)
            .args(["/D", "/C", "mklink", "/J", "Redirect"])
            .arg(outside_destination.path())
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
    }
    let result = import("Assets/Redirect", vec![texture], false);
    #[cfg(target_os = "linux")]
    fs::remove_file(redirect).unwrap();
    #[cfg(windows)]
    fs::remove_dir(redirect).unwrap();
    assert!(!result.cancelled);
    assert_eq!(result.errors.len(), 1);
    assert_eq!(fs::read_dir(outside_destination.path()).unwrap().count(), 0);
    assert!(fs::read_dir(models).unwrap().all(|entry| !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with('.')));
}

//! Windows path and admission regressions. The ordinary worker cases in
//! project_move_tests.rs exercise the same move on both desktop platforms.
use super::*;
use crate::scene_editor::project_startup::ProjectDirectory;
use std::os::windows::fs::OpenOptionsExt;

const SOURCE: &str = "Assets/Prop.obj";
const DESTINATION: &str = "Assets/Archive/Prop.obj";

fn prepared() -> (tempfile::TempDir, ProjectDirectory, Snapshot, MoveRequest) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    source_pair(root, SOURCE, "prop", OBJ);
    let (worker, before) = start(root);
    drop(worker);
    let project = ProjectDirectory::capture(root).unwrap();
    let job = request(&before, "prop", SOURCE);
    (dir, project, before, job)
}

#[test]
fn move_to_folder_rechecks_folders_catalog_sidecar_and_project_on_windows() {
    let (dir, project, before, mut job) = prepared();
    let root = dir.path();
    let valid = before.store.state_identity();
    let refused = |job: &MoveRequest| {
        assert!(job.publish(&project, &before.store, || true).is_err());
        assert_eq!(fs::read(root.join(SOURCE)).unwrap(), OBJ);
        assert!(!root.join(DESTINATION).exists());
    };
    assert!(job.publish(&project, &before.store, || false).is_err());
    job.catalog = AssetStore::open(root).unwrap().state_identity();
    refused(&job);
    job.catalog = valid;
    for name in [
        "Assets",
        "Assets/.hidden",
        "Assets/../Archive",
        "Other",
        "Assets/Missing",
    ] {
        job.folder = name.into();
        refused(&job);
    }
    job.folder = ARCHIVE.into();
    job.source = "Assets/prop.obj".into();
    refused(&job);
    job.source = SOURCE.into();
    let meta = root.join(SOURCE).with_added_extension("rotmeta");
    let previously = fs::read(&meta).unwrap();
    fs::write(&meta, br#"{"id":"other"}"#).unwrap();
    refused(&job);
    assert_eq!(fs::read(&meta).unwrap(), br#"{"id":"other"}"#);
    fs::write(&meta, previously).unwrap();
    let collision = root.join(ARCHIVE).join("prop.OBJ.rotmeta");
    fs::write(&collision, b"other").unwrap();
    refused(&job);
    assert_eq!(fs::read(&collision).unwrap(), b"other");
    fs::remove_file(collision).unwrap();
    fs::rename(root.join(ARCHIVE), root.join("Assets/Before")).unwrap();
    fs::create_dir(root.join(ARCHIVE)).unwrap();
    refused(&job);
    fs::remove_dir(root.join(ARCHIVE)).unwrap();
    fs::rename(root.join("Assets/Before"), root.join(ARCHIVE)).unwrap();
    fs::rename(root.join("Assets"), root.join("Before")).unwrap();
    fs::create_dir_all(root.join(ARCHIVE)).unwrap();
    source_pair(root, SOURCE, "prop", OBJ);
    refused(&job);
}

#[test]
fn move_to_folder_refuses_a_redirected_destination_on_windows() {
    let (dir, project, before, job) = prepared();
    let root = dir.path();
    let target = root.join(ARCHIVE);
    let outside = tempfile::tempdir().unwrap();
    fs::remove_dir(&target).unwrap();
    // cmd parses the slash in the project path as the start of a switch.
    let linked = std::process::Command::new("cmd")
        .current_dir(target.parent().unwrap())
        .args(["/D", "/C", "mklink", "/J"])
        .arg(target.file_name().unwrap())
        .arg(outside.path())
        .output()
        .unwrap();
    assert!(linked.status.success(), "{linked:?}");
    let result = job.publish(&project, &before.store, || true);
    fs::remove_dir(&target).unwrap();
    assert!(result.is_err());
    assert_eq!(fs::read(root.join(SOURCE)).unwrap(), OBJ);
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn move_to_folder_windows_pins_both_files_until_confirmation() {
    let (dir, project, before, job) = prepared();
    let root = dir.path();
    let old = root.join(SOURCE);
    let new = root.join(DESTINATION);
    let original_meta = fs::read(old.with_added_extension("rotmeta")).unwrap();
    // A reader that denies delete is a normal in-use error.
    for path in [&old, &old.with_added_extension("rotmeta")] {
        let reader = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(path)
            .unwrap();
        let error = job.publish(&project, &before.store, || true).err().unwrap();
        assert!(error.contains("Close"), "{error}");
        assert!(!new.exists());
        drop(reader);
    }
    assert!(job
        .publish(&project, &before.store, || old
            .with_added_extension("rotmeta")
            .exists())
        .is_err());
    assert_eq!(fs::read(&old).unwrap(), OBJ);
    assert_eq!(
        fs::read(old.with_added_extension("rotmeta")).unwrap(),
        original_meta
    );
    assert!(staged_move_settings(root).is_none());
    let _reader = fs::File::open(&old).unwrap();
    let receipt = job.publish(&project, &before.store, || true).unwrap();
    assert_eq!(fs::read(&new).unwrap(), OBJ);
    assert_eq!(
        fs::read(new.with_added_extension("rotmeta")).unwrap(),
        original_meta
    );
    for path in [&new, &new.with_added_extension("rotmeta")] {
        assert!(fs::OpenOptions::new().write(true).open(path).is_err());
        assert!(fs::rename(path, root.join("elsewhere")).is_err());
    }
    drop(receipt);
    fs::OpenOptions::new().write(true).open(&new).unwrap();
}

#[test]
fn move_to_folder_refuses_a_same_id_authored_edit_on_windows() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = "Assets/Lantern.prefab";
    let samples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/nested-prefabs/Assets");
    source_pair(
        root,
        source,
        "lantern",
        &fs::read(samples.join("Lantern.prefab")).unwrap(),
    );
    let (worker, before) = start(root);
    let job = request(&before, "lantern", source);
    assert_eq!(job.hash, before.prefabs[0].hash);
    let replacement = fs::read(samples.join("Market Stall.prefab")).unwrap();
    fs::write(root.join(source), &replacement).unwrap();
    let error = worker
        .move_to_folder(job)
        .unwrap()
        .recv_timeout(Duration::from_secs(12))
        .unwrap();
    assert!(!error.errors.is_empty(), "{error:?}");
    assert_eq!(fs::read(root.join(source)).unwrap(), replacement);
    assert!(!root.join(ARCHIVE).join("Lantern.prefab").exists());
}

#[test]
fn move_to_folder_respects_windows_case_in_model_references() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    source_pair(root, "Assets/Title.png", "title", &png());
    source_pair(
        root,
        "Assets/model.gltf",
        "model",
        &triangle(Some("title.PNG")),
    );
    let (worker, before) = start(root);
    refused(
        root,
        &worker,
        &before,
        "title",
        "Assets/Title.png",
        "model.gltf",
    );
}

#[test]
fn move_to_folder_reserves_windows_names_with_contextual_case_mappings() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let source = "Assets/xσ1.png";
    let reserved = "Assets/Archive/xΣ1.png";
    source_pair(root, source, "incoming", &png());
    source_pair(root, reserved, "reserved", &png());
    let (worker, before) = start(root);
    assert_eq!(
        before.store.asset_info("reserved").unwrap().status,
        AssetStatus::Ready
    );
    drop(worker);
    fs::remove_file(root.join(reserved)).unwrap();
    fs::remove_file(root.join(reserved).with_added_extension("rotmeta")).unwrap();
    let (worker, held) = start(root);
    assert_eq!(
        held.store.asset_info("reserved").unwrap().status,
        AssetStatus::Missing
    );
    refused(root, &worker, &held, "incoming", source, "still belongs");
}

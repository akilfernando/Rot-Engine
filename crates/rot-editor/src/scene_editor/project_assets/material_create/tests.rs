use super::super::{material_starter_bytes, ProjectAssets, Snapshot};
use super::*;
use rot_scene::{MaterialInstance, MaterialOverrides};
use std::cell::Cell;
use std::fs;
use std::time::{Duration, Instant};

const FOLDER: &str = "Assets/Matériaux Céramique";

fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join(FOLDER)).unwrap();
    root
}

fn request(id: &str, name: &str, ancestors: Vec<MaterialFile>) -> MaterialRequest {
    MaterialRequest {
        parent: FOLDER.into(),
        name: name.into(),
        id: id.into(),
        bytes: material_starter_bytes(name, ancestors.first().map(|file| file.id.clone())).unwrap(),
        numbered: false,
        create_assets: false,
        ancestors,
    }
}

fn publish_and_confirm(store: &AssetStore, request: MaterialRequest) -> MaterialFile {
    let job = prepare(store, request).unwrap();
    let published = publish(store, job, || true, |_| true).unwrap();
    let (files, issues) = store.read_project_materials();
    assert!(issues.is_empty(), "{issues:?}");
    let mut confirmed = published.confirm(store, &files, || true).unwrap();
    confirmed.accept();
    confirmed.file
}

fn submission(snapshot: &Snapshot, request: MaterialRequest) -> MaterialSubmission {
    MaterialSubmission {
        folder_id: snapshot.folder_ids.get(&request.parent).copied(),
        catalog: snapshot.store.state_identity(),
        project: crate::scene_editor::project_startup::ProjectDirectory::capture(
            snapshot.store.root(),
        )
        .unwrap(),
        request,
    }
}

fn next_snapshot(worker: &ProjectAssets) -> Snapshot {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(snapshot) = worker.take_update() {
            return snapshot.unwrap();
        }
        assert!(Instant::now() < deadline, "No new Assets snapshot");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn material_create_worker_confirms_nested_instances_with_logical_sources() {
    let project = project();
    let worker =
        ProjectAssets::start(project.path().into(), &eframe::egui::Context::default()).unwrap();
    let mut snapshot = next_snapshot(&worker);
    let revision = snapshot.store.revision();
    let create = |snapshot: &Snapshot, request: MaterialRequest| {
        let expected = request.bytes.clone();
        let job = submission(snapshot, request);
        let mut confirmed = worker
            .create_material(job)
            .unwrap()
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        confirmed.accept();
        let file = confirmed.file;
        assert_eq!(file.bytes.as_ref(), expected);
        assert_eq!(
            fs::read(project.path().join(&file.source)).unwrap(),
            expected
        );
        let accepted = next_snapshot(&worker);
        assert_eq!(accepted.store.revision(), revision);
        assert!(accepted.materials.iter().any(|row| same_file(row, &file)));
        (file, accepted)
    };

    let (base, accepted) = create(&snapshot, request("clay", "Clay", vec![]));
    snapshot = accepted;
    let mut colored = request("moss", "Clay Moss", vec![base.clone()]);
    let tint = [0.15, 0.48, 0.21];
    colored.bytes = MaterialInstance::new(
        Some("Clay Moss".into()),
        &base.id,
        MaterialOverrides {
            tint: Some(tint),
            ..Default::default()
        },
    )
    .unwrap()
    .write_json()
    .unwrap();
    let (parent, accepted) = create(&snapshot, colored);
    let (child, _) = create(
        &accepted,
        request("leaf", "Moss Étude", vec![parent.clone(), base.clone()]),
    );
    for (file, name) in [
        (&base, "Clay"),
        (&parent, "Clay Moss"),
        (&child, "Moss Étude"),
    ] {
        assert_eq!(file.source, format!("{FOLDER}/{name}.material.json"));
        let sidecar = project.path().join(format!("{}.rotmeta", file.source));
        verify_project_material_sidecar(&file.id, &fs::read(sidecar).unwrap()).unwrap();
    }
    let resolved = resolve(&child, &[parent, base.clone()]).unwrap();
    assert_eq!(resolved.ancestors, ["moss", "clay"]);
    assert_eq!(resolved.material.tint, tint);
    assert_ne!(resolve(&base, &[]).unwrap().material.tint, tint);
}

#[test]
fn material_create_receipt_holds_files_until_adoption_without_blocking_refresh() {
    let project = project();
    let store = AssetStore::open(project.path()).unwrap();
    let parent = publish_and_confirm(&store, request("base", "Clay", vec![]));
    let worker =
        ProjectAssets::start(project.path().into(), &eframe::egui::Context::default()).unwrap();
    let snapshot = next_snapshot(&worker);
    let prepared = submission(&snapshot, request("moss", "Moss", vec![parent.clone()]));
    let mut confirmed = worker
        .create_material(prepared)
        .unwrap()
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
    let accepted = next_snapshot(&worker);
    assert!(accepted
        .materials
        .iter()
        .any(|row| same_file(row, &confirmed.file)));

    let mut protected = Vec::new();
    for source in [&confirmed.file.source, &parent.source] {
        for leaf in [source.clone(), format!("{source}.rotmeta")] {
            let path = project.path().join(leaf);
            let bytes = fs::read(&path).unwrap();
            assert!(fs::write(&path, b"competing write").is_err(), "{path:?}");
            protected.push((path, bytes));
        }
    }
    let external = format!("{FOLDER}/External.material.json");
    fs::write(
        project.path().join(&external),
        material_starter_bytes("External", None).unwrap(),
    )
    .unwrap();
    worker.refresh().unwrap();
    let refreshed = next_snapshot(&worker);
    assert!(refreshed.materials.iter().any(|row| row.source == external));
    assert!(refreshed
        .materials
        .iter()
        .any(|row| same_file(row, &confirmed.file)));

    confirmed.accept();
    drop(confirmed);
    for (path, bytes) in protected {
        assert_eq!(fs::read(&path).unwrap(), bytes, "{path:?}");
        fs::OpenOptions::new().write(true).open(&path).unwrap();
    }
}

#[test]
fn material_create_preserves_existing_source_and_sidecar_case_collisions() {
    let project = project();
    let store = AssetStore::open(project.path()).unwrap();
    let folder = project.path().join(FOLDER);
    for name in [
        "NUL",
        "Com¹.material.json",
        " Leading",
        "Trailing ",
        "Dot.",
        "stream:ads",
        ".hidden",
        "Outer/Inner",
        "Line\nbreak",
    ] {
        // Keep the document valid so each failure exercises filename admission.
        let invalid = MaterialRequest {
            name: name.into(),
            ..request("candidate", "Valid", vec![])
        };
        assert_eq!(
            prepare(&store, invalid).err().unwrap().0,
            "invalid_arguments",
            "{name:?}"
        );
    }

    let foreign = b"foreign bytes";
    for name in ["cLaY.material.json", "ORPHAN.material.json.rotmeta"] {
        let source = folder.join(name);
        fs::write(&source, foreign).unwrap();
        let stem = name.split('.').next().unwrap().to_lowercase();
        let job = prepare(&store, request("candidate", &stem, vec![])).unwrap();
        let refused = publish(&store, job, || true, |_| true).err().unwrap();
        assert_eq!(refused.0, "asset_exists");
        assert_eq!(fs::read(&source).unwrap(), foreign);
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 2);

    let mut numbered = request("candidate", "Clay", vec![]);
    numbered.numbered = true;
    let file = publish_and_confirm(&store, numbered);
    assert_eq!(file.source, format!("{FOLDER}/Clay 2.material.json"));
}

#[test]
fn material_create_refuses_stale_ancestry_before_the_watcher() {
    let project = project();
    let store = AssetStore::open(project.path()).unwrap();
    let base = publish_and_confirm(&store, request("base", "Clay", vec![]));
    let instance = publish_and_confirm(&store, request("instance", "Moss", vec![base.clone()]));
    let path = project.path().join(&base.source);
    let request_child = || request("child", "Étude", vec![instance.clone(), base.clone()]);
    let job = prepare(&store, request_child()).unwrap();
    assert!(fs::write(&path, b"foreign").is_err());
    let sidecar = project.path().join(format!("{}.rotmeta", base.source));
    assert!(fs::write(&sidecar, b"foreign").is_err());
    drop(job);

    fs::write(&path, material_starter_bytes("Metal", None).unwrap()).unwrap();
    let job = prepare(&store, request_child()).unwrap();
    assert_eq!(
        publish(&store, job, || true, |_| true).err().unwrap().0,
        "material_unavailable"
    );
    fs::write(&path, &base.bytes).unwrap();

    let original = fs::read(&sidecar).unwrap();
    let foreign = br#"{"id":"new-base"}"#;
    fs::write(&sidecar, foreign).unwrap();
    let job = prepare(&store, request_child()).unwrap();
    assert_eq!(
        publish(&store, job, || true, |_| true).err().unwrap().0,
        "material_unavailable"
    );
    assert_eq!(fs::read(&sidecar).unwrap(), foreign);
    fs::write(&sidecar, original).unwrap();

    let wrong_chain = request("child", "Étude", vec![instance.clone()]);
    let job = prepare(&store, wrong_chain).unwrap();
    assert_eq!(
        publish(&store, job, || true, |_| true).err().unwrap().0,
        "material_unavailable"
    );
    assert_eq!(fs::read(&path).unwrap(), base.bytes.as_ref());
    assert!(!project
        .path()
        .join(FOLDER)
        .join("Étude.material.json")
        .exists());
    publish_and_confirm(&store, request_child());
}

#[test]
fn material_create_rolls_back_only_its_files_after_a_late_source_or_cancellation() {
    let project = project();
    let store = AssetStore::open(project.path()).unwrap();
    let folder = project.path().join(FOLDER);
    let source = folder.join("Clay.material.json");
    let sidecar = folder.join("Clay.material.json.rotmeta");
    let foreign = b"late foreign source";
    let appeared = Cell::new(false);
    let job = prepare(&store, request("new-clay", "Clay", vec![])).unwrap();
    let refused = publish(
        &store,
        job,
        || {
            if sidecar.exists() && !appeared.replace(true) {
                assert!(fs::rename(&sidecar, folder.join("Foreign.rotmeta")).is_err());
                fs::write(&source, foreign).unwrap();
            }
            true
        },
        |_| true,
    );
    assert!(appeared.get());
    assert_eq!(refused.err().unwrap().0, "asset_exists");
    assert_eq!(fs::read(&source).unwrap(), foreign);
    assert!(!sidecar.exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);

    let cancelled = folder.join("Cancelled.material.json.rotmeta");
    let job = prepare(&store, request("cancelled", "Cancelled", vec![])).unwrap();
    assert_eq!(
        publish(&store, job, || !cancelled.exists(), |_| true)
            .err()
            .unwrap()
            .0,
        "stale_asset_revision"
    );
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    publish_and_confirm(&store, request("cancelled", "Cancelled", vec![]));
}

#[test]
fn material_create_checks_project_and_refuses_reparse_directories() {
    let project = project();
    let store = AssetStore::open(project.path()).unwrap();
    let folder = project.path().join(FOLDER);
    let renamed = project.path().join("Assets/Before");
    let job = prepare(&store, request("base", "Clay", vec![])).unwrap();
    assert!(fs::rename(&folder, &renamed).is_err());
    assert_eq!(
        publish(&store, job, || true, |_| false).err().unwrap().0,
        "stale_asset_revision"
    );
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    fs::rename(&folder, &renamed).unwrap();

    let outside = tempfile::tempdir().unwrap();
    let linked = std::process::Command::new("cmd")
        .args(["/D", "/C", "mklink", "/J"])
        .arg(&folder)
        .arg(outside.path())
        .output()
        .unwrap();
    assert!(linked.status.success(), "{linked:?}");
    let result = prepare(&store, request("base", "Clay", vec![]));
    fs::remove_dir(&folder).unwrap();
    assert_eq!(result.err().unwrap().0, "invalid_arguments");
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    assert_eq!(fs::read_dir(&renamed).unwrap().count(), 0);
}

#[test]
fn material_create_refuses_fresh_id_collisions_across_asset_types() {
    let project = project();
    let store = AssetStore::open(project.path()).unwrap();
    let folder = project.path().join(FOLDER);
    let register = |name: &str| {
        fs::write(folder.join(name), b"{}").unwrap();
        fs::write(
            folder.join(format!("{name}.rotmeta")),
            br#"{"id":"claimed"}"#,
        )
        .unwrap();
    };
    let unregistered = folder.join("Unregistered.material.json");
    fs::write(
        &unregistered,
        material_starter_bytes("Unregistered", None).unwrap(),
    )
    .unwrap();

    register("Other.lua");
    fs::rename(
        folder.join("Other.lua.rotmeta"),
        folder.join("Other.LUA.ROTMETA"),
    )
    .unwrap();
    let job = prepare(&store, request("claimed", "New", vec![])).unwrap();
    assert_eq!(
        publish(&store, job, || true, |_| true).err().unwrap().0,
        "material_exists"
    );
    assert!(!unregistered.with_extension("json.rotmeta").exists());
    fs::remove_file(folder.join("Other.lua")).unwrap();

    let job = prepare(&store, request("claimed", "New", vec![])).unwrap();
    let publication = publish(&store, job, || true, |_| true).unwrap();
    register("Other.prefab");
    let (files, _) = store.read_project_materials();
    assert_eq!(
        publication
            .confirm(&store, &files, || true)
            .err()
            .unwrap()
            .0,
        "material_exists"
    );
    for leaf in ["New.material.json", "New.material.json.rotmeta"] {
        assert!(!folder.join(leaf).exists());
    }
    assert_eq!(fs::read(folder.join("Other.prefab")).unwrap(), b"{}");
    assert_eq!(
        fs::read(folder.join("Other.prefab.rotmeta")).unwrap(),
        br#"{"id":"claimed"}"#
    );
}

#[test]
fn material_create_makes_a_missing_assets_root_only_for_checked_promotion() {
    let project = tempfile::tempdir().unwrap();
    let store = AssetStore::open(project.path()).unwrap();
    let promote = || MaterialRequest {
        parent: "Assets".into(),
        numbered: true,
        create_assets: true,
        ..request("promoted", "Clay", vec![])
    };
    let assets = project.path().join("Assets");
    assert!(!assets.exists());
    let explicit = MaterialRequest {
        numbered: false,
        ..promote()
    };
    assert_eq!(
        prepare(&store, explicit).err().unwrap().0,
        "invalid_arguments"
    );
    let job = prepare(&store, promote()).unwrap();
    let sidecar = assets.join("Clay.material.json.rotmeta");
    assert_eq!(
        publish(&store, job, || !sidecar.exists(), |_| true)
            .err()
            .unwrap()
            .0,
        "stale_asset_revision"
    );
    assert!(!assets.exists());

    let job = prepare(&store, promote()).unwrap();
    fs::create_dir(&assets).unwrap();
    assert_eq!(
        publish(&store, job, || true, |_| true).err().unwrap().0,
        "stale_asset_revision"
    );
    assert_eq!(fs::read_dir(&assets).unwrap().count(), 0);
    fs::remove_dir(&assets).unwrap();
    let accepted = publish_and_confirm(&store, promote());
    assert_eq!(accepted.source, "Assets/Clay.material.json");
    assert!(sidecar.is_file());
}

#[test]
fn material_create_waits_for_readable_sidecars_before_claiming_an_id() {
    use std::os::windows::fs::OpenOptionsExt;
    let project = project();
    let store = AssetStore::open(project.path()).unwrap();
    let folder = project.path().join(FOLDER);
    let other = folder.join("Existing.prefab.rotmeta");
    fs::write(folder.join("Existing.prefab"), b"{}").unwrap();
    fs::write(&other, br#"{"id":"claimed"}"#).unwrap();
    let deny_read = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&other)
        .unwrap();
    let job = prepare(&store, request("claimed", "New", vec![])).unwrap();
    let error = publish(&store, job, || true, |_| true)
        .err()
        .expect("incomplete ID scan must not publish");
    assert_eq!(error.0, "source_write_failed");
    assert!(error.1.contains("Existing.prefab"));
    assert!(!folder.join("New.material.json").exists());
    assert!(!folder.join("New.material.json.rotmeta").exists());
    drop(deny_read);
    let job = prepare(&store, request("claimed", "New", vec![])).unwrap();
    assert_eq!(
        publish(&store, job, || true, |_| true).err().unwrap().0,
        "material_exists"
    );
    let file = publish_and_confirm(&store, request("available", "New", vec![]));
    assert_eq!(file.id, "available");
    assert_eq!(fs::read(other).unwrap(), br#"{"id":"claimed"}"#);
}

#[test]
fn material_create_preserves_unrelated_oversized_sidecars() {
    let project = project();
    let store = AssetStore::open(project.path()).unwrap();
    let folder = project.path().join(FOLDER);
    fs::write(folder.join("Oversized.prefab"), b"{}").unwrap();
    let other = folder.join("Oversized.prefab.rotmeta");
    let mut bytes = br#"{"id":"different"}"#.to_vec();
    bytes.resize(rot_assets::MAX_PROJECT_SIDECAR_BYTES + 1, b' ');
    fs::write(&other, &bytes).unwrap();
    let file = publish_and_confirm(&store, request("available", "New", vec![]));
    assert_eq!(file.id, "available");
    assert_eq!(fs::read(other).unwrap(), bytes);
}

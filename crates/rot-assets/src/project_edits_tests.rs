use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

fn png(shade: u8) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 4, 4);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[shade; 48])
        .unwrap();
    bytes
}

fn textures(count: usize) -> (tempfile::TempDir, AssetStore) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("Assets")).unwrap();
    for index in 0..count {
        fs::write(
            dir.path().join(format!("Assets/wall{index:03}.png")),
            png(index as u8),
        )
        .unwrap();
    }
    let (store, issues) = AssetStore::open_project(dir.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    (dir, store)
}

fn max_size(store: &AssetStore, size: u32) -> Vec<ImportEdit> {
    store
        .infos()
        .map(|info| {
            let before = info.texture_settings;
            ImportEdit {
                id: info.id.clone(),
                source: info.source.clone(),
                before: ImportValue::Texture(before),
                after: ImportValue::Texture(TextureImportSettings {
                    max_size: Some(size),
                    ..before
                }),
            }
        })
        .collect()
}

fn reversed(edits: &[ImportEdit]) -> Vec<ImportEdit> {
    edits
        .iter()
        .cloned()
        .map(|edit| ImportEdit {
            before: edit.after,
            after: edit.before,
            ..edit
        })
        .collect()
}

fn label_edit(id: &str, source: &str, before: &[&str], after: &[&str]) -> ImportEdit {
    let owned = |labels: &[&str]| labels.iter().map(|label| (*label).to_owned()).collect();
    ImportEdit {
        id: id.to_owned(),
        source: source.to_owned(),
        before: ImportValue::Labels(owned(before)),
        after: ImportValue::Labels(owned(after)),
    }
}

fn paths<const N: usize>(sources: [&str; N]) -> BTreeSet<PathBuf> {
    sources.into_iter().map(PathBuf::from).collect()
}

/// Every file in `Assets/`, so a test also sees a staged file left behind.
fn files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(root.join("Assets"))
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            (
                entry.file_name().into_string().unwrap(),
                fs::read(entry.path()).unwrap(),
            )
        })
        .collect()
}

fn publish(store: &AssetStore, edits: &[ImportEdit]) -> Result<PublishedImports, AssetError> {
    store.publish_import_edits(edits, &|| true)
}

fn failure(result: Result<PublishedImports, AssetError>) -> String {
    result.err().expect("the batch is refused").to_string()
}

#[test]
fn labels_are_trimmed_sorted_and_compared_without_case() {
    assert_eq!(
        normalize_labels([
            " tree ",
            "Enemy",
            "ENEMY",
            "Große Tür",
            "große tür",
            "Ärger"
        ])
        .unwrap(),
        ["Enemy", "Große Tür", "tree", "Ärger"]
    );
    assert!(normalize_labels([]).unwrap().is_empty());
    assert!(normalize_labels(["  "]).is_err());
    assert!(normalize_labels(["a\"b"]).is_err());
    assert!(normalize_labels(["a\nb"]).is_err());
    // The limit is bytes: 16 two-byte letters fit and 17 do not.
    assert!(normalize_labels([&*"é".repeat(16)]).is_ok());
    assert!(normalize_labels([&*"é".repeat(17)]).is_err());
    let nine: Vec<_> = (0..9).map(|index| format!("label {index}")).collect();
    assert!(normalize_labels(nine[..8].iter().map(String::as_str)).is_ok());
    assert!(normalize_labels(nine.iter().map(String::as_str)).is_err());
    // A repeat does not count towards the eight.
    assert!(normalize_labels(nine[..8].iter().map(String::as_str).chain(["LABEL 1"])).is_ok());
}

#[test]
fn labels_live_only_in_the_sidecar_and_leave_it_as_it_was_when_removed() {
    let (dir, mut store) = textures(1);
    let info = store.infos().next().unwrap().clone();
    let sidecar = dir.path().join("Assets/wall000.png.rotmeta");
    let plain = fs::read(&sidecar).unwrap();
    assert!(!String::from_utf8_lossy(&plain).contains("labels"));
    let revision = store.revision();

    let add = label_edit(&info.id, &info.source, &[], &["wall", "Enemy"]);
    let published = publish(&store, std::slice::from_ref(&add)).unwrap();
    assert_eq!(published.sources().collect::<Vec<_>>(), [&*info.source]);
    assert_eq!(
        store.read_project_labels(),
        BTreeMap::from([(info.id.clone(), vec!["Enemy".into(), "wall".into()])])
    );
    // The scan accepts the file and has nothing to import again.
    let issues = store.reconcile_project_files(&paths([&info.source]), || true);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(store.revision(), revision);
    assert_eq!(store.infos().next().unwrap(), &info);

    let remove = label_edit(&info.id, &info.source, &["Enemy", "wall"], &[]);
    publish(&store, &[remove]).unwrap();
    assert_eq!(fs::read(&sidecar).unwrap(), plain);
    assert!(store.read_project_labels().is_empty());
}

#[test]
fn a_hand_edited_sidecar_reads_in_any_order_and_reports_a_bad_label() {
    let (dir, mut store) = textures(1);
    let info = store.infos().next().unwrap().clone();
    let sidecar = dir.path().join("Assets/wall000.png.rotmeta");
    let write = |labels: &str| {
        fs::write(
            &sidecar,
            format!(r#"{{"id":"{}","labels":{labels}}}"#, info.id),
        )
        .unwrap();
    };
    let changed = paths([&info.source]);

    write(r#"["tree"," Enemy "]"#);
    assert!(store.reconcile_project_files(&changed, || true).is_empty());
    assert_eq!(store.read_project_labels()[&info.id], ["Enemy", "tree"]);

    for (labels, message) in [
        (r#"["tree","Tree"]"#, "listed twice"),
        (r#"[""]"#, "at least one character"),
        (r#"["0123456789012345678901234567890123"]"#, "over 32 bytes"),
        (
            r#"["1","2","3","4","5","6","7","8","9"]"#,
            "at most 8 labels",
        ),
        (r#""tree""#, "did not match"),
    ] {
        write(labels);
        let bytes = fs::read(&sidecar).unwrap();
        let issues = store.reconcile_project_files(&changed, || true);
        assert!(
            issues
                .iter()
                .any(|issue| issue.to_string().contains(message)),
            "{labels}: {issues:?}"
        );
        // The last good import stays and the creator's text is not replaced.
        assert_eq!(store.infos().count(), 1);
        assert_eq!(fs::read(&sidecar).unwrap(), bytes);
        assert!(store.read_project_labels().is_empty());
    }
}

#[test]
fn a_sidecar_that_would_pass_its_cap_is_refused_and_unchanged() {
    let (dir, store) = textures(1);
    // Many imports of one sound share its sidecar.
    let source = "Assets/beep.wav";
    fs::write(dir.path().join(source), "RIFF").unwrap();
    let sidecar = dir.path().join("Assets/beep.wav.rotmeta");
    let load_types = [
        None,
        Some(SoundLoadType::DecompressOnLoad),
        Some(SoundLoadType::Streaming),
    ];
    let encodings = [
        SoundEncoding::PreserveSource,
        SoundEncoding::FlacEconomy,
        SoundEncoding::FlacBalanced,
        SoundEncoding::FlacHigh,
    ];
    let entries: Vec<_> = (0..12)
        .map(|index| Metadata {
            sound_load_type: load_types[index % 3],
            sound_encoding: encodings[index / 3],
            ..Importer::Asset(AssetKind::Sound).metadata(format!("{index:0>120}"))
        })
        .collect();
    write_metadata(&sidecar, None, &entries).unwrap();
    let before = files(dir.path());
    let long: Vec<_> = (0..8).map(|index| format!("{index:0>32}")).collect();
    let long: Vec<_> = long.iter().map(String::as_str).collect();
    let edits: Vec<_> = entries
        .iter()
        .map(|entry| label_edit(&entry.id, source, &[], &long))
        .collect();
    // One import's labels still fit; everyone's do not.
    let message = failure(publish(&store, &edits));
    assert!(message.contains("4096 byte limit"), "{message}");
    assert_eq!(files(dir.path()), before);
    publish(&store, &edits[..1]).unwrap();
    assert_ne!(files(dir.path()), before);
}

#[test]
fn a_duplicate_keeps_labels_and_a_labelled_material_still_saves() {
    let (dir, mut store) = textures(1);
    let info = store.infos().next().unwrap().clone();
    publish(
        &store,
        &[label_edit(&info.id, &info.source, &[], &["enemy"])],
    )
    .unwrap();
    fs::copy(
        dir.path().join(&info.source),
        dir.path().join("Assets/copy.png"),
    )
    .unwrap();
    store
        .duplicate_import_settings(&info.source, "Assets/copy.png", || true)
        .unwrap();
    let changed = paths(["Assets/copy.png"]);
    assert!(store.reconcile_project_files(&changed, || true).is_empty());
    let labels = store.read_project_labels();
    assert_eq!(labels.len(), 2);
    assert!(labels.values().all(|labels| labels == &["enemy"]));

    let source = "Assets/Rust.material.json";
    let material = rot_scene_material();
    publish_project_material(dir.path(), source, "rust", None, Some(&material)).unwrap();
    publish(&store, &[label_edit("rust", source, &[], &["metal"])]).unwrap();
    let mut changed_material = material.clone();
    changed_material.push(b'\n');
    publish_project_material(
        dir.path(),
        source,
        "rust",
        Some(&material),
        Some(&changed_material),
    )
    .unwrap();
    assert_eq!(store.read_project_labels()["rust"], ["metal"]);
    fs::copy(
        dir.path().join(source),
        dir.path().join("Assets/Rust 2.material.json"),
    )
    .unwrap();
    store
        .duplicate_import_settings(source, "Assets/Rust 2.material.json", || true)
        .unwrap();
    let copies: Vec<_> = store
        .read_project_labels()
        .into_iter()
        .filter(|(_, labels)| labels == &["metal"])
        .collect();
    assert_eq!(copies.len(), 2);
}

/// Any object the material writer accepts.
fn rot_scene_material() -> Vec<u8> {
    br#"{"format":"rot-material","format_version":1,"material":{"name":"Rust","tint":[0.7,0.2,0.1]}}"#.to_vec()
}

#[test]
fn a_moved_pair_keeps_its_labels() {
    let (dir, mut store) = textures(1);
    let info = store.infos().next().unwrap().clone();
    publish(
        &store,
        &[label_edit(&info.id, &info.source, &[], &["enemy"])],
    )
    .unwrap();
    fs::create_dir(dir.path().join("Assets/Walls")).unwrap();
    for suffix in ["", ".rotmeta"] {
        fs::rename(
            dir.path().join(format!("Assets/wall000.png{suffix}")),
            dir.path().join(format!("Assets/Walls/brick.png{suffix}")),
        )
        .unwrap();
    }
    let changed = paths([&info.source, "Assets/Walls/brick.png"]);
    let issues = store.reconcile_project_files(&changed, || true);
    assert!(issues.is_empty(), "{issues:?}");
    assert_eq!(
        store.infos().next().unwrap().source,
        "Assets/Walls/brick.png"
    );
    assert_eq!(store.read_project_labels()[&info.id], ["enemy"]);
}

#[test]
fn two_hundred_textures_change_as_one_and_change_back() {
    let (dir, mut store) = textures(200);
    let before = files(dir.path());
    let edits = max_size(&store, 32);
    assert_eq!(edits.len(), 200);
    let started = std::time::Instant::now();
    let published = publish(&store, &edits).unwrap();
    let written = started.elapsed();
    let sources: Vec<_> = published.sources().map(str::to_owned).collect();
    assert_eq!(sources.len(), 200);
    for source in &sources {
        store.reimport_project_source(source, || true).unwrap();
    }
    eprintln!(
        "200 textures: files written in {written:?}, imported after {:?}",
        started.elapsed()
    );
    assert!(store
        .infos()
        .all(|info| info.texture_settings.max_size == Some(32)));
    publish(&store, &reversed(&edits)).unwrap();
    // The files are byte for byte as they were, and nothing staged is left.
    assert_eq!(files(dir.path()), before);
}

#[test]
fn one_stale_file_refuses_every_file() {
    let (dir, store) = textures(40);
    let edits = max_size(&store, 32);
    // A sidecar edited elsewhere.
    let sidecar = dir.path().join("Assets/wall030.png.rotmeta");
    let original = fs::read(&sidecar).unwrap();
    let id = &edits
        .iter()
        .find(|edit| edit.source == "Assets/wall030.png")
        .unwrap()
        .id;
    fs::write(
        &sidecar,
        format!(r#"{{"id":"{id}","texture_max_size":64}}"#),
    )
    .unwrap();
    let before = files(dir.path());
    let message = failure(publish(&store, &edits));
    assert!(
        message.contains("Assets/wall030.png") && message.contains("changed on disk"),
        "{message}"
    );
    assert_eq!(files(dir.path()), before);
    // An image replaced since the scan.
    fs::write(&sidecar, original).unwrap();
    fs::write(dir.path().join("Assets/wall007.png"), png(250)).unwrap();
    let before = files(dir.path());
    let message = failure(publish(&store, &edits));
    assert!(message.contains("Assets/wall007.png"), "{message}");
    assert_eq!(files(dir.path()), before);
}

#[test]
fn a_failed_write_puts_every_file_back() {
    let (dir, store) = textures(40);
    let edits = max_size(&store, 32);
    let before = files(dir.path());
    let mut writes = 0;
    let message =
        failure(
            store.publish_import_edits_with(&edits, &|| true, &mut |staged, path| {
                writes += 1;
                if writes == 25 {
                    return Err(std::io::Error::other("disk is full"));
                }
                staged.persist(path).map_err(|failure| failure.error)
            }),
        );
    assert_eq!(writes, 25);
    assert!(
        message.contains("Assets/wall024.png") && message.contains("disk is full"),
        "{message}"
    );
    assert_eq!(files(dir.path()), before);
}

#[test]
fn a_file_changed_during_the_batch_is_kept_and_named() {
    let (dir, store) = textures(10);
    let edits = max_size(&store, 32);
    let before = files(dir.path());
    let first = dir.path().join("Assets/wall000.png.rotmeta");
    let mut writes = 0;
    let message =
        failure(
            store.publish_import_edits_with(&edits, &|| true, &mut |staged, path| {
                writes += 1;
                if writes == 5 {
                    // Someone edits a file the batch already replaced.
                    fs::write(&first, "theirs").unwrap();
                    return Err(std::io::Error::other("disk is full"));
                }
                staged.persist(path).map_err(|failure| failure.error)
            }),
        );
    assert!(
        message.contains("1 could not be put back") && message.contains("Assets/wall000.png"),
        "{message}"
    );
    let mut after = files(dir.path());
    assert_eq!(after["wall000.png.rotmeta"], b"theirs");
    after.insert(
        "wall000.png.rotmeta".into(),
        before["wall000.png.rotmeta"].clone(),
    );
    assert_eq!(after, before);
}

#[test]
fn a_cancel_between_files_and_a_later_restore_leave_the_old_files() {
    let (dir, store) = textures(40);
    let edits = max_size(&store, 32);
    let before = files(dir.path());
    // 40 checks while staging, then the cancel arrives after ten files.
    let asked = AtomicUsize::new(0);
    let message =
        failure(store.publish_import_edits(&edits, &|| asked.fetch_add(1, Ordering::Relaxed) < 50));
    assert!(message.contains("Cancelled"), "{message}");
    assert_eq!(files(dir.path()), before);

    let published = publish(&store, &edits).unwrap();
    assert_ne!(files(dir.path()), before);
    store.restore_import_edits(&published).unwrap();
    assert_eq!(files(dir.path()), before);
}

/// Whenever the cancel comes during one file's import, the batch hears that
/// it was cancelled, not why that step gave up. A step may also stop with
/// nothing to report; the batch then sees the cancel before the next file.
#[test]
fn a_cancel_at_any_point_of_an_import_says_cancelled() {
    let mut refused = 0;
    for point in 0.. {
        assert!(point < 1000, "the import never finishes");
        let (_dir, mut store) = textures(1);
        publish(&store, &max_size(&store, 32)).unwrap();
        let checks = AtomicUsize::new(0);
        let result = store.reimport_project_source("Assets/wall000.png", || {
            checks.fetch_add(1, Ordering::Relaxed) < point
        });
        if let Err(error) = &result {
            assert_eq!(error.to_string(), "Cancelled.", "at check {point}");
            refused += 1;
        }
        if checks.into_inner() <= point {
            assert!(result.is_ok());
            break;
        }
    }
    assert!(refused > 0, "some step gives up when cancelled");
}

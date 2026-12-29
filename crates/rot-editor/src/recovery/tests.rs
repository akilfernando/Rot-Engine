use super::*;
use rot_scene::{BehaviorBinding, BehaviorSource, PropertyValue, Scene, Session};
use std::collections::BTreeMap;

fn drafts() -> Value {
    serde_json::json!({
        "precision": {"x": "-", "y": "not a number"},
        "source": "return function unfinished(",
        "pending_json": "{\"unfinished\":",
        "rename": "a pending name"
    })
}
fn snapshot(session: &Session) -> Snapshot {
    Snapshot::capture(session, None, &drafts()).unwrap()
}
fn id(journal: &Journal) -> String {
    journal.path.file_name().unwrap().to_str().unwrap().into()
}
fn authored_session() -> Session {
    let mut session = Session::new(Scene::demo()).unwrap();
    session
        .set_source(
            0,
            "unfinished-source",
            Some(BehaviorSource {
                label: Some("Unfinished code".into()),
                language_id: "unknown-backend".into(),
                host_api_version: 1,
                text: "function unfinished(".into(),
            }),
        )
        .unwrap();
    session
        .set_binding(
            1,
            "binding-left",
            Some(BehaviorBinding {
                target: rot_scene::BindingTarget::Object("left".into()),
                commands: Default::default(),
                state_defaults: Default::default(),
                source_id: "unfinished-source".into(),
                enabled: true,
                properties: BTreeMap::from([(
                    "orphan".into(),
                    PropertyValue::Text("repair me".into()),
                )]),
            }),
        )
        .unwrap();
    let mut source = session.source("unfinished-source").unwrap().clone();
    source.text = "another unfinished source {".into();
    session
        .set_source(2, "unfinished-source", Some(source))
        .unwrap();
    session.undo(3).unwrap();
    session
}

// Unique risk: recovery must preserve unfinished field text and unknown/invalid
// authored behavior/history, while origin metadata must not restore save authority.
#[test]
fn snapshot_preserves_unfinished_work_and_restores_only_an_unsaved_copy() {
    let temp = tempfile::tempdir().unwrap();
    let origin = temp.path().join("creator.scene.json");
    let mut session = authored_session();
    session.save(&origin).unwrap();
    let original_bytes = fs::read(&origin).unwrap();
    let mut source = session.source("unfinished-source").unwrap().clone();
    source.text = "new invalid draft {".into();
    session
        .set_source(4, "unfinished-source", Some(source))
        .unwrap();
    session.undo(5).unwrap();
    assert_eq!((session.undo_len(), session.redo_len()), (2, 1));
    let asset_origin = temp.path().join("asset-catalog");
    let captured = Snapshot::capture(&session, Some(asset_origin.clone()), &drafts()).unwrap();
    assert_eq!(captured.origin.as_deref(), session.path());
    assert_eq!(captured.asset_origin, Some(asset_origin));
    assert_eq!(captured.drafts().unwrap(), drafts());
    let mut restored = captured.restore().unwrap();
    assert_eq!(restored.scene(), session.scene());
    assert_eq!(restored.authoring(), session.authoring());
    assert_eq!((restored.undo_len(), restored.redo_len()), (2, 1));
    assert!(restored.path().is_none());
    assert!(restored.is_dirty());
    assert!(restored.save(&origin).is_err());
    assert_eq!(fs::read(&origin).unwrap(), original_bytes);
    assert!(restored.path().is_none());
    assert!(restored.is_dirty());
    restored.redo(6).unwrap();
    assert_eq!(
        restored.source("unfinished-source").unwrap().text,
        "new invalid draft {"
    );
    restored.undo(7).unwrap();
    assert_eq!(restored.authoring(), session.authoring());
    let copy = temp.path().join("restored-copy.scene.json");
    restored.save(&copy).unwrap();
    assert_eq!(
        Session::open(&copy).unwrap().authoring(),
        session.authoring()
    );
    assert_eq!(fs::read(&origin).unwrap(), original_bytes);
}

// Unique risk: dropped/crashed windows become recoverable without stealing live
// work; quota pressure cannot evict any record, and duplicated FDs cannot prolong
// a lease after its owner drops. Explicit cleanup is the only slot reclamation.
#[test]
fn leases_quota_and_explicit_discard_preserve_other_windows() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path().join("recovery")).unwrap();
    let session = Session::new(Scene::demo()).unwrap();
    let mut journals = Vec::new();
    for _ in 0..MAX_RECORDS {
        let mut journal = store.allocate().unwrap();
        journal.checkpoint(snapshot(&session)).unwrap();
        journals.push(journal);
    }
    let originals: Vec<_> = journals
        .iter()
        .map(|j| (j.path.clone(), fs::read(j.path.join(RECORD_FILE)).unwrap()))
        .collect();
    let first_id = id(&journals[0]);
    assert!(store.scan().unwrap().is_empty(), "live windows are omitted");
    assert!(store.claim(&first_id).err().unwrap().contains("busy"));
    assert!(store.discard(&first_id).err().unwrap().contains("busy"));
    assert!(store.allocate().err().unwrap().contains("16"));
    for (path, bytes) in &originals {
        assert_eq!(fs::read(path.join(RECORD_FILE)).unwrap(), *bytes);
    }
    #[cfg(unix)]
    let retained_fd = journals[0].owner.0.try_clone().unwrap();
    drop(journals.remove(0)); // Simulates a process/window ending without retiring its record.
    let candidates = store.scan().unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].id, first_id);
    assert!(candidates[0].error.is_none());
    assert_eq!(candidates[0].scene_id.as_deref(), Some("procedural-demo"));
    let (claimed, captured) = store.claim(&first_id).unwrap();
    assert!(captured.restore().unwrap().path().is_none());
    assert!(store.claim(&first_id).err().unwrap().contains("busy"));
    assert!(store.discard(&first_id).err().unwrap().contains("busy"));
    #[cfg(unix)]
    drop(retained_fd); // Successful claim above proves Drop explicitly ended the old lease.
    drop(claimed);
    store.discard(&first_id).unwrap();
    assert!(!originals[0].0.exists());
    let replacement = store.allocate().unwrap();
    replacement.retire().unwrap();
    for (path, bytes) in &originals[1..] {
        assert_eq!(fs::read(path.join(RECORD_FILE)).unwrap(), *bytes);
    }
}

// Unique risk: corrupt/untrusted local records, special paths or stale external
// replacements must remain visible and must not overwrite or silently delete work.
#[test]
fn corrupt_nonregular_and_external_changes_fail_visibly_without_replacing_records() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path().join("recovery")).unwrap();
    let session = authored_session();
    let mut journal = store.allocate().unwrap();
    journal.checkpoint(snapshot(&session)).unwrap();
    let record_path = journal.path.join(RECORD_FILE);
    let entry_path = journal.path.clone();
    let entry_id = id(&journal);
    let good = fs::read(&record_path).unwrap();
    let too_large_drafts = serde_json::json!({"source": "x".repeat(MAX_DRAFT_BYTES + 1)});
    assert!(Snapshot::capture(&session, None, &too_large_drafts).is_err());
    let mut invalid = snapshot(&session);
    invalid.drafts =
        RawValue::from_string(serde_json::to_string(&"x".repeat(MAX_DRAFT_BYTES + 1)).unwrap())
            .unwrap();
    assert!(journal.checkpoint(invalid).is_err());
    assert_eq!(fs::read(&record_path).unwrap(), good);
    let mut external = good.clone();
    external.push(b'\n');
    fs::write(&record_path, &external).unwrap();
    assert!(journal
        .checkpoint(snapshot(&session))
        .err()
        .unwrap()
        .contains("outside"));
    assert_eq!(fs::read(&record_path).unwrap(), external);
    assert!(journal.retire().is_err());
    assert_eq!(fs::read(&record_path).unwrap(), external);
    assert!(
        store.scan().unwrap()[0].error.is_none(),
        "external whitespace is valid data, not save authority"
    );

    let mut bad_checksum: Value = serde_json::from_slice(&good).unwrap();
    bad_checksum["snapshot"]["document_sha256"] = "0".repeat(64).into();
    let mut duplicated = snapshot(&session);
    let version_field = format!("\"format_version\":{}", rot_scene::FORMAT_VERSION);
    let duplicate_field = format!("{version_field},{version_field}");
    let duplicate_document =
        duplicated
            .document
            .get()
            .replacen(&version_field, &duplicate_field, 1);
    assert_ne!(
        duplicate_document,
        duplicated.document.get(),
        "fixture must insert a duplicate key"
    );
    duplicated.document = RawValue::from_string(duplicate_document).unwrap();
    duplicated.document_sha256 = digest(duplicated.document.get().as_bytes());
    let duplicated = serde_json::to_vec(&Record {
        format: "rot-editor-recovery".into(),
        version: 1,
        sequence: 1,
        timestamp: 1,
        snapshot: duplicated,
    })
    .unwrap();
    for (label, bytes, expected_error) in [
        ("truncated", b"{".to_vec(), "invalid recovery"),
        (
            "oversized",
            vec![b'x'; MAX_RECORD_BYTES as usize + 1],
            "exceeds",
        ),
        (
            "checksum",
            serde_json::to_vec(&bad_checksum).unwrap(),
            "checksum",
        ),
        ("nested duplicate document", duplicated, "duplicate"),
    ] {
        fs::write(&record_path, &bytes).unwrap();
        let candidates = store.scan().unwrap();
        assert_eq!(candidates.len(), 1, "{label}");
        let error = candidates[0]
            .error
            .as_deref()
            .expect("corrupt record must be visible");
        assert!(
            error.to_lowercase().contains(expected_error),
            "{label}: {error}"
        );
        assert!(candidates[0].scene_id.is_none(), "{label}");
        let claim_error = store
            .claim(&entry_id)
            .err()
            .expect("corrupt record cannot be claimed");
        assert!(
            claim_error.to_lowercase().contains(expected_error),
            "{label}: {claim_error}"
        );
        assert_eq!(fs::read(&record_path).unwrap(), bytes, "{label}");
    }
    fs::write(&record_path, &good).unwrap();
    // Representative nonregular checkpoint and owner paths; neither may disappear
    // from scan as if it were an ordinary Busy lease, or be cleaned automatically.
    for path in [&record_path, &entry_path.join(".owner")] {
        fs::remove_file(path).unwrap();
        fs::create_dir(path).unwrap();
        let candidates = store.scan().unwrap();
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0].error.is_some());
        assert!(store.claim(&entry_id).is_err());
        assert!(store.discard(&entry_id).is_err());
        assert!(path.is_dir());
        fs::remove_dir(path).unwrap();
        fs::write(
            path,
            if path == &record_path {
                good.as_slice()
            } else {
                &[]
            },
        )
        .unwrap();
    }
    #[cfg(unix)]
    {
        let outside = temp.path().join("outside");
        fs::write(&outside, b"creator-owned").unwrap();
        fs::remove_file(&record_path).unwrap();
        std::os::unix::fs::symlink(&outside, &record_path).unwrap();
        assert!(store.scan().unwrap()[0].error.is_some());
        assert!(store.claim(&entry_id).is_err());
        assert!(store.discard(&entry_id).is_err());
        assert_eq!(fs::read(&outside).unwrap(), b"creator-owned");
        fs::remove_file(&record_path).unwrap();
        fs::write(&record_path, &good).unwrap();
    }
    let unexpected = entry_path.join("creator-note.txt");
    fs::write(&unexpected, b"preserve").unwrap();
    assert!(store.discard(&entry_id).is_err());
    assert_eq!(fs::read(&record_path).unwrap(), good);
    assert_eq!(fs::read(&unexpected).unwrap(), b"preserve");
    fs::remove_file(unexpected).unwrap();
    store.discard(&entry_id).unwrap();
    assert!(!entry_path.exists());
}

// Unique risk: ordinary edits should debounce, continuous editing must still
// checkpoint within15s, and a completed/reset deadline must start a fresh window.
#[test]
fn deadlines_debounce_cap_continuous_edits_and_reset_without_sleeping() {
    let base = Instant::now();
    let mut deadline = Deadline::default();
    assert_eq!(deadline.remaining(base), None);
    assert!(!deadline.ready(base));
    deadline.changed(base);
    assert_eq!(deadline.remaining(base), Some(Duration::from_secs(2)));
    deadline.changed(base + Duration::from_secs(1));
    assert!(!deadline.ready(base + Duration::from_secs(2)));
    assert!(deadline.ready(base + Duration::from_secs(3)));
    for seconds in 2..=14 {
        deadline.changed(base + Duration::from_secs(seconds));
    }
    assert!(!deadline.ready(base + Duration::from_millis(14_999)));
    assert!(deadline.ready(base + Duration::from_secs(15)));
    assert_eq!(
        deadline.remaining(base + Duration::from_secs(20)),
        Some(Duration::ZERO)
    );
    deadline.clear();
    assert_eq!(deadline.remaining(base + Duration::from_secs(20)), None);
    deadline.changed(base + Duration::from_secs(20));
    assert!(!deadline.ready(base + Duration::from_secs(21)));
    assert!(deadline.ready(base + Duration::from_secs(22)));
}

#[test]
fn completed_component_checkpoint_roundtrips_more_than_the_legacy_limit() {
    use rot_scene::component_scene::{ComponentScene, ObjectNode};
    let project = tempfile::tempdir().unwrap();
    let origin = project.path().join("Workshop.scene.json");
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let prefab_free_template = scene.objects[0].clone();
    scene.objects = (0..5_000)
        .map(|index| {
            let mut node: ObjectNode = prefab_free_template.clone();
            node.id = format!("part-{index}");
            node.name = format!("Workshop part {index}");
            node.components[0].id = format!("renderer-{index}");
            node
        })
        .collect();
    let checkpoint = Snapshot::capture_component(&scene, origin.clone(), [7; 32], 23).unwrap();
    assert!(checkpoint.document.get().len() as u64 > rot_scene::MAX_FILE_BYTES);
    assert_eq!(checkpoint.drafts.get(), "{}");
    let store = Store::open(project.path().join("recovery")).unwrap();
    let mut journal = store.allocate().unwrap();
    journal.checkpoint(checkpoint).unwrap();
    let key = id(&journal);
    drop(journal);
    let candidates = store.scan().unwrap();
    let [candidate] = candidates.as_slice() else {
        panic!("expected one candidate");
    };
    assert!(candidate.component);
    assert_eq!(candidate.origin.as_ref(), Some(&origin));
    assert_eq!(candidate.revision, Some(23));
    let (journal, snapshot) = store.claim(&key).unwrap();
    assert_eq!(snapshot.restore_component().unwrap(), scene);
    journal.retire().unwrap();
    assert!(store.scan().unwrap().is_empty());
}

fn component_scene(id: &str) -> rot_scene::component_scene::ComponentScene {
    let mut scene = rot_scene::component_scene::ComponentScene::from_legacy(
        &Session::new(Scene::demo()).unwrap(),
    )
    .unwrap();
    scene.id = id.into();
    scene
}

fn field_draft(text: &str, check: DraftCheck) -> FieldDraft {
    FieldDraft {
        document_id: "workshop".into(),
        prefab: false,
        target_id: "left".into(),
        target_name: "Left".into(),
        component: "Rigidbody".into(),
        field: "Mass".into(),
        text: text.into(),
        original: "1".into(),
        check,
    }
}

fn component_checkpoint(origin: &Path, scene_id: &str, field: Option<FieldDraft>) -> Snapshot {
    Snapshot::capture_component(&component_scene(scene_id), origin.to_path_buf(), [3; 32], 4)
        .unwrap()
        .with_drafts(field, None)
        .unwrap()
}

fn record_version(journal: &Journal) -> u64 {
    let record: Value =
        serde_json::from_slice(&fs::read(journal.path.join(RECORD_FILE)).unwrap()).unwrap();
    record["version"].as_u64().unwrap()
}

fn only(mut candidates: Vec<Candidate>) -> Candidate {
    assert_eq!(candidates.len(), 1);
    candidates.remove(0)
}

// Unique risk: typed text and prefab drafts must travel beside the committed
// scene with their identity, never inside it, and stay within their bounds.
#[test]
fn drafts_are_stored_apart_from_the_committed_scene_with_their_identity() {
    use rot_scene::component_scene::PrefabSource;
    let temp = tempfile::tempdir().unwrap();
    let origin = temp.path().join("Workshop.scene.json");
    let store = Store::open(temp.path().join("recovery")).unwrap();
    let mut journal = store.allocate().unwrap();
    journal
        .checkpoint(component_checkpoint(&origin, "workshop", None))
        .unwrap();
    assert_eq!(record_version(&journal), 2, "older editors still read it");

    let host = component_scene("workshop");
    let prefab_source = PrefabSource::from_selection(&host, "left").unwrap();
    let prefab = PrefabDraft::capture(
        "prefab-left".into(),
        "Assets/Left.prefab".into(),
        "a".repeat(64),
        prefab_source.scene(),
    )
    .unwrap();
    let invalid = field_draft("2..5", DraftCheck::Invalid);
    journal
        .checkpoint(
            Snapshot::capture_component(&host, origin.clone(), [3; 32], 5)
                .unwrap()
                .with_drafts(Some(invalid.clone()), Some(prefab))
                .unwrap(),
        )
        .unwrap();
    assert_eq!(record_version(&journal), 3);
    let key = id(&journal);
    drop(journal);
    let candidate = only(store.scan().unwrap());
    assert_eq!(candidate.field.as_ref(), Some(&invalid));
    assert_eq!(candidate.prefab.as_deref(), Some("Assets/Left.prefab"));
    assert!(candidate.published.is_none());
    let (journal, claimed) = store.claim(&key).unwrap();
    assert_eq!(
        claimed.restore_component().unwrap(),
        host,
        "the typed text never enters the committed scene"
    );
    assert_eq!(
        PrefabSource::read_json(&claimed.prefab_draft().unwrap().bytes().unwrap()).unwrap(),
        prefab_source
    );
    drop(journal);

    let oversized = field_draft(&"9".repeat(MAX_FIELD_TEXT_BYTES + 1), DraftCheck::Invalid);
    assert!(!oversized.fits());
    assert!(Snapshot::capture_component(&host, origin, [3; 32], 5)
        .unwrap()
        .with_drafts(Some(oversized), None)
        .is_err());
    assert!(
        snapshot(&authored_session())
            .with_drafts(Some(field_draft("1", DraftCheck::Valid)), None)
            .is_err(),
        "legacy records carry no separate drafts"
    );
}

// Unique risk: a slot must keep recording one scene; a stale window or a
// reused journal must not overwrite another document's recovery copy.
#[test]
fn a_slot_refuses_a_different_scene_and_keeps_its_record() {
    let temp = tempfile::tempdir().unwrap();
    let origin = temp.path().join("Workshop.scene.json");
    let other = temp.path().join("Other.scene.json");
    let store = Store::open(temp.path().join("recovery")).unwrap();
    let mut journal = store.allocate().unwrap();
    journal
        .checkpoint(component_checkpoint(&origin, "workshop", None))
        .unwrap();
    let before = fs::read(journal.path.join(RECORD_FILE)).unwrap();
    for (path, scene) in [(&other, "workshop"), (&origin, "other")] {
        let error = journal
            .checkpoint(component_checkpoint(path, scene, None))
            .unwrap_err();
        assert!(error.contains("another scene"), "{error}");
    }
    assert_eq!(fs::read(journal.path.join(RECORD_FILE)).unwrap(), before);
    let key = id(&journal);
    drop(journal);
    let (mut claimed, _) = store.claim(&key).unwrap();
    assert!(claimed
        .checkpoint(component_checkpoint(&other, "workshop", None))
        .is_err());
    claimed
        .checkpoint(component_checkpoint(&origin, "workshop", None))
        .unwrap();
}

// Unique risk: publishing a recovered sibling must not retire the original
// slot. It stays through a second crash until Accept/Discard, and a note
// written for other checkpoint bytes never marks a record as published.
#[test]
fn published_slot_stays_through_a_second_crash_until_accepted() {
    let temp = tempfile::tempdir().unwrap();
    let origin = temp.path().join("Workshop.scene.json");
    let sibling = temp.path().join("Workshop Recovered.scene.json");
    let store = Store::open(temp.path().join("recovery")).unwrap();
    let mut first = store.allocate().unwrap();
    first
        .checkpoint(component_checkpoint(&origin, "workshop", None))
        .unwrap();
    let original = id(&first);
    let record = fs::read(first.path.join(RECORD_FILE)).unwrap();
    drop(first); // First crash.

    let (claimed, _) = store.claim(&original).unwrap();
    claimed
        .mark_published(|published| published.scene = Some(sibling.clone()))
        .unwrap();
    drop(claimed);
    let candidate = only(store.scan().unwrap());
    assert_eq!(
        candidate.published.as_ref().and_then(|p| p.scene.as_ref()),
        Some(&sibling)
    );
    assert_eq!(
        fs::read(store.path(&original).unwrap().join(RECORD_FILE)).unwrap(),
        record
    );

    // Editing the recovered sibling records a new slot, then a second crash.
    let mut second = store.allocate().unwrap();
    second
        .checkpoint(component_checkpoint(&sibling, "workshop-recovered", None))
        .unwrap();
    let recovered = id(&second);
    drop(second);
    let candidates = store.scan().unwrap();
    assert_eq!(candidates.len(), 2);
    assert!(candidates
        .iter()
        .any(|c| c.id == original && c.published.is_some()));
    assert!(candidates
        .iter()
        .any(|c| c.id == recovered && c.published.is_none()));

    // A note for different bytes describes nothing.
    let note = store.path(&recovered).unwrap().join(PUBLISHED_FILE);
    fs::copy(store.path(&original).unwrap().join(PUBLISHED_FILE), &note).unwrap();
    assert!(store
        .scan()
        .unwrap()
        .iter()
        .any(|c| c.id == recovered && c.published.is_none() && c.error.is_none()));
    fs::remove_file(note).unwrap();

    store.discard(&original).unwrap(); // Accept.
    assert_eq!(only(store.scan().unwrap()).id, recovered);
}

fn set_timestamp(store: &Store, key: &str, timestamp: u64) {
    let path = store.path(key).unwrap().join(RECORD_FILE);
    // Edit only the timestamp: the raw scene document keeps its checksum.
    let record = String::from_utf8(fs::read(&path).unwrap()).unwrap();
    let start = record.find("\"timestamp\":").unwrap() + "\"timestamp\":".len();
    let end = start + record[start..].find(',').unwrap();
    let edited = format!("{}{timestamp}{}", &record[..start], &record[end..]);
    fs::write(&path, edited).unwrap();
}

// Unique risk: the storage bound may only retire copies already published in
// the project, oldest first; the only copy of work is never pruned.
#[test]
fn a_full_store_prunes_only_the_oldest_published_slot() {
    let temp = tempfile::tempdir().unwrap();
    let origin = temp.path().join("Workshop.scene.json");
    let store = Store::open(temp.path().join("recovery")).unwrap();
    let mut keys = Vec::new();
    for index in 0..MAX_RECORDS {
        let mut journal = store.allocate().unwrap();
        journal
            .checkpoint(component_checkpoint(
                &origin,
                &format!("scene-{index}"),
                None,
            ))
            .unwrap();
        keys.push(id(&journal));
    }
    for (index, key) in keys.iter().enumerate() {
        set_timestamp(&store, key, 1_000 + index as u64);
    }
    let full = store.allocate().err().unwrap();
    assert!(full.contains("16"), "{full}");
    assert_eq!(store.scan().unwrap().len(), MAX_RECORDS);

    // Publish three; the oldest of them stays open in another window.
    for key in [&keys[2], &keys[5], &keys[9]] {
        let (claimed, _) = store.claim(key).unwrap();
        claimed
            .mark_published(|published| published.prefab = Some("Assets/A.prefab".into()))
            .unwrap();
    }
    let (held, _) = store.claim(&keys[2]).unwrap();
    let replacement = store.allocate().unwrap();
    assert!(
        store.path(&keys[5]).is_err(),
        "oldest free published slot goes"
    );
    assert!(store.path(&keys[9]).is_ok());
    assert!(store.path(&keys[2]).is_ok(), "a held slot is never pruned");
    for (index, key) in keys.iter().enumerate() {
        if index != 5 {
            assert!(store.path(key).is_ok(), "slot {index} kept");
        }
    }
    drop(held);
    drop(replacement);
}

/// Each open scene has a record and a worker of its own. Saving all of them
/// removes all the records at once.
#[test]
fn records_made_and_retired_at_the_same_time_all_succeed() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::open(root.path().join("recovery")).unwrap();
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for number in 0..8 {
            let (store, start) = (&store, &start);
            scope.spawn(move || {
                let origin = std::env::temp_dir().join(format!("scene-{number}.scene.json"));
                let snapshot = component_checkpoint(&origin, &format!("scene-{number}"), None);
                start.wait();
                let mut journal = store.allocate().unwrap();
                journal.checkpoint(snapshot).unwrap();
                start.wait();
                journal.retire().unwrap();
            });
        }
    });
    assert!(store.scan().unwrap().is_empty());
}

//! A sound's beat through the sidecar, the catalog and a rendered score.
use rot_assets::{
    music::{publish_export, save_score, ExportKind, Score},
    AssetInfo, AssetKind, AssetStore, SoundBeat, SoundImportSettings,
};
use std::{collections::BTreeSet, fs, path::Path, sync::Arc};

fn wav(frames: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    let data = frames as u32 * 2;
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&8_000u32.to_le_bytes());
    bytes.extend_from_slice(&16_000u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    bytes.extend((0..frames).flat_map(|_| 9i16.to_le_bytes()));
    bytes
}

fn sound(store: &AssetStore, source: &str) -> AssetInfo {
    store
        .infos()
        .find(|info| info.kind == AssetKind::Sound && info.source == source)
        .unwrap_or_else(|| panic!("no sound at {source}"))
        .clone()
}

fn update(store: &mut AssetStore, root: &Path, source: &str) {
    let errors = store.update_project_files(&BTreeSet::from([root.join(source)]), || true);
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn a_beat_is_an_import_setting_that_leaves_the_audio_alone() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    fs::create_dir(root.join("Assets")).unwrap();
    let source = "Assets/loop.wav";
    fs::write(root.join(source), wav(800)).unwrap();
    let (mut store, errors) = AssetStore::open_project(root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let info = sound(&store, source);
    let sidecar = root.join("Assets/loop.wav.rotmeta");
    let catalog = root.join(".rot-assets.json");
    // Unset, nothing names a beat.
    let plain = (fs::read(&sidecar).unwrap(), fs::read(&catalog).unwrap());
    for file in [&plain.0, &plain.1] {
        assert!(!String::from_utf8_lossy(file).contains("beat"));
    }
    let ids = BTreeSet::from([info.id.clone()]);
    let identity = |store: &AssetStore| {
        let snapshot = store.export_snapshot(&ids).unwrap();
        snapshot.resource_identity().unwrap()
    };
    let before = identity(&store);
    let audio = store.sound_snapshots()[&info.id].clone();
    assert_eq!(audio.beat(), None);
    assert!(Arc::ptr_eq(&audio, &store.sound_snapshots()[&info.id]));

    let beat = SoundBeat {
        beats_in_bar: 3,
        first_beat: 0.02,
        ..SoundBeat::new(123.5)
    };
    let with = |beat| SoundImportSettings {
        beat,
        ..info.sound_settings()
    };
    store
        .edit_sound_settings(&info.id, source, with(None), with(Some(beat)))
        .unwrap();
    update(&mut store, root, source);
    assert_eq!(sound(&store, source).sound_beat, Some(beat));
    let set = store.sound_snapshots()[&info.id].clone();
    assert_eq!(set.beat(), Some(beat));
    assert!(Arc::ptr_eq(
        &set.decoded().unwrap().frames,
        &audio.decoded().unwrap().frames
    ));
    // Scripts see the beat, so a Play Check knows when it changes.
    assert_ne!(identity(&store), before);
    drop(store);

    let (mut store, errors) = AssetStore::open_project(root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(sound(&store, source).sound_beat, Some(beat));
    // Values out of range are refused and leave the file.
    let kept = fs::read(&sidecar).unwrap();
    let bad = with(Some(SoundBeat::new(900.0)));
    let error = store
        .edit_sound_settings(&info.id, source, with(Some(beat)), bad)
        .unwrap_err();
    assert!(error.to_string().contains("Tempo"), "{error}");
    assert_eq!(fs::read(&sidecar).unwrap(), kept);
    // Taking the beat off writes the same files as before it.
    store
        .edit_sound_settings(&info.id, source, with(Some(beat)), with(None))
        .unwrap();
    update(&mut store, root, source);
    assert_eq!(fs::read(&sidecar).unwrap(), plain.0);
    // Only the catalog's revision has moved on.
    let entries = |bytes: &[u8]| {
        let value: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        value["assets"].clone()
    };
    assert_eq!(entries(&fs::read(&catalog).unwrap()), entries(&plain.1));
    assert_eq!(identity(&store), before);
}

#[test]
fn a_rendered_score_fills_in_its_beat() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    let mut score = Score {
        tempo_bpm: 133.0,
        ..Score::default()
    };
    let render = |score: &Score, digest: Option<&str>| {
        let saved = save_score(root, "theme", score, digest).unwrap();
        let kind = ExportKind::Sound;
        publish_export(root, "theme", &saved.digest, kind, "theme", || true).unwrap();
        saved
    };
    let first = render(&score, None);
    let (mut store, errors) = AssetStore::open_project(root).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    let source = "Assets/theme.wav";
    let info = sound(&store, source);
    let beat = info.sound_beat.unwrap();
    assert!((beat.tempo - 133.0).abs() < 1e-3, "{beat:?}");
    assert_eq!((beat.beats_in_bar, beat.first_beat), (4, 0.0));
    // The rendered loop holds a whole number of its beats.
    let duration = store.sound(&info.id).unwrap().duration_seconds();
    let beats = duration * beat.clock_tempo(Some(duration), true) / 60.0;
    assert!((beats - 4.0).abs() < 1e-9, "{beats}");

    score.tempo_bpm = 90.0;
    render(&score, Some(&first.digest));
    update(&mut store, root, source);
    let again = sound(&store, source);
    assert_eq!(again.id, info.id);
    assert!((again.sound_beat.unwrap().tempo - 90.0).abs() < 1e-3);
}

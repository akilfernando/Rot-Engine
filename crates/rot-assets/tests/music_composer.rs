use rot_assets::{
    decode_wav,
    music::{
        self, CompiledScore, ExportKind, Instrument, Note, Score, CANCELLED, MISSING_SCORE,
        SAMPLE_RATE, SCORE_EXISTS, STALE_OUTPUT, STALE_SCORE,
    },
    AssetStore, MAX_SOUND_SECONDS,
};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/harbor-bell")
}

fn score() -> Score {
    music::load_score(&fixture(), "Harbor").unwrap().score
}

struct MidiRead {
    division: u16,
    tempo: u32,
    program: u8,
    notes: Vec<(u32, u8, u8, u8)>,
    end: u32,
}

// A reader independent of the exporter. Decode the whole track, including
// variable-length deltas and the final event's delta, in musical time.
fn read_midi(file: &[u8]) -> MidiRead {
    assert_eq!(&file[..12], b"MThd\0\0\0\x06\0\0\0\x01");
    let division = u16::from_be_bytes(file[12..14].try_into().unwrap());
    assert_eq!(&file[14..18], b"MTrk");
    let track_length = u32::from_be_bytes(file[18..22].try_into().unwrap()) as usize;
    let mut track = file[22..].iter().copied();
    assert_eq!(track.len(), track_length);
    let variable_length = |source: &mut std::iter::Copied<std::slice::Iter<'_, u8>>| {
        let mut value = 0;
        for _ in 0..4 {
            let byte = source.next().expect("variable-length value");
            value = (value << 7) | u32::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                return value;
            }
        }
        panic!("unterminated variable-length value")
    };
    let mut notes = Vec::new();
    let mut tick = 0;
    let mut tempo = None;
    let mut program = None;
    let end = loop {
        tick += variable_length(&mut track);
        let status = track.next().expect("event status");
        match status {
            0xff => {
                let kind = track.next().unwrap();
                let size = variable_length(&mut track);
                let data: Vec<_> = track.by_ref().take(size as usize).collect();
                assert_eq!(data.len(), size as usize);
                match kind {
                    0x01 => {
                        assert_eq!(tick, 0);
                        assert!(std::str::from_utf8(&data)
                            .unwrap()
                            .contains("rot-music-output"));
                    }
                    0x51 => {
                        assert_eq!(tick, 0);
                        assert_eq!(size, 3);
                        let [a, b, c] = data.try_into().unwrap();
                        assert!(tempo.replace(u32::from_be_bytes([0, a, b, c])).is_none());
                    }
                    0x58 => {
                        assert_eq!(tick, 0);
                        assert_eq!(data, [4, 2, 24, 8]);
                    }
                    0x2f => {
                        assert_eq!(size, 0);
                        assert_eq!(track.next(), None);
                        break tick;
                    }
                    _ => panic!("unexpected meta event {kind:#x}"),
                }
            }
            0xc0 => {
                assert_eq!(tick, 0);
                assert!(program.replace(track.next().unwrap()).is_none());
            }
            0x80 | 0x90 => notes.push((tick, status, track.next().unwrap(), track.next().unwrap())),
            _ => panic!("unexpected MIDI status {status:#x}"),
        }
    };
    MidiRead {
        division,
        tempo: tempo.unwrap(),
        program: program.unwrap(),
        notes,
        end,
    }
}

fn harbor_midi(midi: &MidiRead, program: u8) {
    assert_eq!(midi.division, 480);
    assert_eq!(midi.tempo, 500_000);
    assert_eq!(midi.program, program);
    assert_eq!(
        midi.notes,
        [
            (0, 0x90, 69, 96),
            (480, 0x80, 69, 0),
            (1920, 0x90, 72, 84),
            (2400, 0x80, 72, 0),
            (2400, 0x90, 76, 92),
            (2880, 0x80, 76, 0),
            (3840, 0x90, 69, 96),
            (4320, 0x80, 69, 0),
        ]
    );
    assert_eq!(midi.end, 5760);
}

fn sample_window(pcm: &[i16], start_ms: usize, end_ms: usize) -> &[i16] {
    &pcm[start_ms * 48..end_ms * 48]
}

fn pitched_energy(pcm: &[i16], frequency: f64) -> f64 {
    let phase = std::f64::consts::TAU * frequency / f64::from(SAMPLE_RATE);
    let mut real = 0.0;
    let mut imaginary = 0.0;
    for (index, sample) in pcm.iter().enumerate() {
        let (sin, cos) = (index as f64 * phase).sin_cos();
        real += f64::from(*sample) * cos;
        imaginary += f64::from(*sample) * sin;
    }
    (real * real + imaginary * imaginary) / (pcm.len() * pcm.len()) as f64
}

fn harbor_pcm(pcm: &[i16]) {
    assert_eq!(pcm.len(), 6 * SAMPLE_RATE as usize);
    let frequencies = [440.0, 523.2511, 659.2551];
    let windows = [
        (150, 350, 0),
        (2150, 2350, 1),
        (2650, 2850, 2),
        (4150, 4350, 0),
    ];
    for (start, end, index) in windows {
        let notes = sample_window(pcm, start, end);
        let energy = frequencies.map(|frequency| pitched_energy(notes, frequency));
        assert!(energy[index] > 1_000_000.0, "{start}ms {energy:?}");
        for (other, value) in energy.into_iter().enumerate() {
            assert!(
                index == other || value * 20.0 < energy[index],
                "{start}ms {energy:?}"
            );
        }
    }
    for (start, end) in [(550, 1950), (3050, 3950), (4550, 6000)] {
        assert!(sample_window(pcm, start, end)
            .iter()
            .all(|sample| *sample == 0));
    }
    assert_eq!(sample_window(pcm, 0, 500), sample_window(pcm, 4000, 4500));
}

fn decode_pcm(wav: &[u8]) -> Vec<i16> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
    assert_eq!(reader.spec().sample_rate, 48_000);
    assert_eq!(reader.spec().channels, 1);
    assert_eq!(reader.spec().bits_per_sample, 16);
    reader.samples::<i16>().map(Result::unwrap).collect()
}

#[test]
fn harbor_sample_has_the_same_pitch_timing_velocity_and_trailing_rest_in_all_formats() {
    let compiled = score().compile().unwrap();
    harbor_midi(&read_midi(&compiled.midi().unwrap()), 80);
    let pcm = compiled.render_pcm(|| true).unwrap();
    assert!(
        compiled.render_pcm(|| true).unwrap() == pcm,
        "repeat render changed PCM"
    );
    assert!(
        decode_pcm(&compiled.wav(|| true).unwrap()) == pcm,
        "WAV differed from PCM render"
    );
    let audition = compiled.audition(|| true).unwrap();
    assert_eq!(audition.metadata().sample_rate, 48_000);
    assert_eq!(audition.metadata().channels, 1);
    assert!(audition
        .decoded()
        .unwrap()
        .frames
        .iter()
        .zip(&pcm)
        .all(|(frame, sample)| *frame == [f32::from(*sample) / 32768.0; 2]));
    harbor_pcm(&pcm);

    let path = fixture().join("Assets/Harbor.wav");
    let checked_in = fs::read(path).unwrap();
    harbor_pcm(&decode_pcm(&checked_in));
    let clip = decode_wav(&checked_in).unwrap();
    assert_eq!(clip.duration_seconds(), 6.0);
    assert!(clip.frames.iter().zip(&pcm).all(|(frame, sample)| {
        // Preserve bit identity within each implementation. Cross-platform
        // sine library rounding is allowed one PCM code for the reference asset.
        (frame[0] * 32768.0 - f32::from(*sample)).abs() <= 1.0 && frame[0] == frame[1]
    }));
    let authored = music::load_score(&fixture(), "Harbor").unwrap();
    let output = music::inspect_export(&fixture(), "Harbor", ExportKind::Sound, "Harbor")
        .unwrap()
        .expect("sample has composer provenance");
    assert_eq!(output.score_digest, authored.digest);
}

#[test]
fn repeat_edits_chords_and_touching_notes_use_the_same_ordered_grid() {
    let mut score = score();
    score.instrument = Instrument::Saw;
    score.patterns[0].notes[0].pitch = 70;
    score.patterns[0].notes[0].velocity = 61;
    score.patterns[0].notes.push(Note {
        pitch: 70,
        start: 4,
        duration: 2,
        velocity: 50,
    });
    score.patterns[1].notes[1].start = 0;
    let compiled = score.compile().unwrap();
    let midi = read_midi(&compiled.midi().unwrap());
    assert_eq!(midi.program, 81);
    assert_eq!(midi.notes[0], (0, 0x90, 70, 61));
    assert_eq!(
        &midi.notes[1..3],
        &[(480, 0x80, 70, 0), (480, 0x90, 70, 50)]
    );
    assert!(midi.notes.contains(&(3840, 0x90, 70, 61)));
    assert!(midi.notes.contains(&(1920, 0x90, 72, 84)));
    assert!(midi.notes.contains(&(1920, 0x90, 76, 92)));
    let saw = compiled.render_pcm(|| true).unwrap();
    assert!(sample_window(&saw, 2150, 2350)
        .iter()
        .all(|sample| sample.unsigned_abs() < 32_000));
    let chord = sample_window(&saw, 2150, 2350);
    assert!(pitched_energy(chord, 523.2511) > 1_000_000.0);
    assert!(pitched_energy(chord, 659.2551) > 1_000_000.0);
    score.instrument = Instrument::Pulse;
    let pulse = score.compile().unwrap().render_pcm(|| true).unwrap();
    assert!(saw != pulse, "Pulse and Saw must produce different PCM");
    score.patterns[0].notes[0].velocity = 100;
    let louder = score.compile().unwrap().render_pcm(|| true).unwrap();
    assert!(
        pitched_energy(sample_window(&louder, 150, 350), 466.1638)
            > pitched_energy(sample_window(&pulse, 150, 350), 466.1638) * 2.0
    );
}

fn reject(score: &Score, edit: impl FnOnce(&mut Score), expected: &str) {
    let mut edited = score.clone();
    edit(&mut edited);
    assert!(edited.compile().unwrap_err().contains(expected));
}

#[test]
fn malformed_scores_and_lengths_are_checked_before_allocation_and_rendering_can_cancel() {
    let base = score();
    reject(&base, |s| s.tempo_bpm = f64::NAN, "Tempo");
    reject(&base, |s| s.tempo_bpm = 0.0, "Tempo");
    reject(&base, |s| s.tempo_bpm = 0.1, "Tempo");
    reject(
        &base,
        |s| s.arrangement = vec!["a".into(); MAX_SOUND_SECONDS as usize],
        "exceeds",
    );
    reject(
        &base,
        |s| {
            s.patterns.remove(0);
        },
        "missing pattern",
    );
    reject(
        &base,
        |s| s.patterns.push(s.patterns[0].clone()),
        "Duplicate",
    );
    reject(
        &base,
        |s| s.patterns[0].notes[0].duration = 0,
        "Invalid note",
    );
    reject(&base, |s| s.patterns[0].notes[0].start = 16, "Invalid note");
    reject(
        &base,
        |s| s.patterns[0].notes[0].pitch = 128,
        "Invalid note",
    );
    reject(
        &base,
        |s| s.patterns[0].notes[0].velocity = 0,
        "Invalid note",
    );
    reject(
        &base,
        |s| {
            let notes = &mut s.patterns[0].notes;
            notes.push(Note {
                start: 3,
                ..notes[0]
            });
        },
        "Overlapping",
    );

    let mut one_occurrence_removed = base.clone();
    one_occurrence_removed.arrangement.pop();
    assert_eq!(one_occurrence_removed.patterns, base.patterns);
    assert_eq!(
        one_occurrence_removed.compile().unwrap().frame_count(),
        192_000
    );

    let mut odd_tempo = base.clone();
    odd_tempo.tempo_bpm = 133.33;
    let render = odd_tempo.compile().unwrap();
    let midi = read_midi(&render.midi().unwrap());
    let total = f64::from(midi.end) / f64::from(midi.division) * f64::from(midi.tempo) / 1e6;
    assert_eq!(render.frame_count(), (total * 48_000.0).round() as usize);
    let calls = Cell::new(0);
    assert_eq!(
        render
            .render_pcm(|| {
                calls.set(calls.get() + 1);
                calls.get() < 3
            })
            .unwrap_err(),
        CANCELLED
    );
    assert_eq!(calls.get(), 3);

    let silent = Score {
        arrangement: vec![],
        patterns: vec![],
        ..Score::default()
    }
    .compile()
    .unwrap();
    assert_eq!(read_midi(&silent.midi().unwrap()).end, 0);
    assert!(silent.render_pcm(|| true).is_err());
}

#[test]
fn project_publication_keeps_sound_identity_and_rejects_conflicting_bytes_and_expired_admission() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    assert!(music::list_scores(root).unwrap().is_empty());
    assert_eq!(
        music::load_score(root, "Harbor").unwrap_err(),
        MISSING_SCORE
    );
    let base = score();
    assert_eq!(
        music::save_score_if(root, "Harbor", &base, None, || false).unwrap_err(),
        CANCELLED
    );
    assert!(!root.join("Music").exists());
    let saved = music::save_score(root, "Harbor", &base, None).unwrap();
    assert_eq!(music::list_scores(root).unwrap(), ["Harbor"]);
    assert_eq!(music::load_score(root, "Harbor").unwrap().score, base);
    assert_eq!(
        music::save_score(root, "Harbor", &base, None).unwrap_err(),
        SCORE_EXISTS
    );

    let other = music::save_score(root, "Other", &base, None).unwrap();
    let music_output = |document: &music::ScoreDocument, id, kind| {
        music::publish_export(root, &document.id, &document.digest, kind, id, || true)
    };
    let midi = music_output(&saved, "Harbor", ExportKind::Midi).unwrap();
    harbor_midi(&read_midi(&fs::read(root.join(midi.source)).unwrap()), 80);
    assert_eq!(
        music_output(&other, "Harbor", ExportKind::Midi).unwrap_err(),
        STALE_OUTPUT
    );

    let cancelled = music::publish_export_if(
        root,
        "Harbor",
        &saved.digest,
        ExportKind::Sound,
        "Cancelled",
        || true,
        || false,
    );
    assert_eq!(cancelled.unwrap_err(), CANCELLED);
    assert!(!root.join("Assets").exists());

    let first = music_output(&saved, "Harbor", ExportKind::Sound).unwrap();
    let wav = root.join(&first.source);
    let (mut store, issues) = AssetStore::open_project(root).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let asset_id = store
        .inspect()
        .into_iter()
        .find(|entry| entry.source == first.source)
        .unwrap()
        .id;
    let before = store.sound_snapshot(&asset_id).unwrap();
    let sidecar = fs::read(root.join("Assets/Harbor.wav.rotmeta")).unwrap();

    let mut reworked = base;
    reworked.instrument = Instrument::Saw;
    let new_score = music::save_score(root, "Harbor", &reworked, Some(&saved.digest)).unwrap();
    assert_eq!(
        music_output(&saved, "Harbor", ExportKind::Sound).unwrap_err(),
        STALE_SCORE
    );
    let replaced = music_output(&new_score, "Harbor", ExportKind::Sound).unwrap();
    assert_ne!(replaced.output_digest, first.output_digest);
    assert_eq!(
        music::inspect_export(root, "Harbor", ExportKind::Sound, "Harbor").unwrap(),
        Some(replaced)
    );
    assert_eq!(
        fs::read(root.join("Assets/Harbor.wav.rotmeta")).unwrap(),
        sidecar
    );
    assert!(store
        .update_project_files(&[PathBuf::from(&first.source)].into(), || true)
        .is_empty());
    let after = store.sound_snapshot(&asset_id).unwrap();
    assert!(
        before.decoded().unwrap().frames[..4_096] != after.decoded().unwrap().frames[..4_096],
        "reimported PCM must use the newly rendered instrument"
    );
    assert_eq!(after.duration_seconds(), 6.0);

    let mut external = fs::read(&wav).unwrap();
    external[160] ^= 1;
    fs::write(&wav, &external).unwrap();
    assert_eq!(
        music_output(&new_score, "Harbor", ExportKind::Sound).unwrap_err(),
        STALE_OUTPUT
    );
    assert_eq!(fs::read(&wav).unwrap(), external);
    fs::write(
        root.join("Assets/Unrelated.wav.rotmeta"),
        b"foreign sidecar",
    )
    .unwrap();
    assert_eq!(
        music_output(&new_score, "Unrelated", ExportKind::Sound).unwrap_err(),
        STALE_OUTPUT
    );
    assert!(!root.join("Assets/Unrelated.wav").exists());

    let document = root.join("Music/Harbor.rotsong");
    let polls = Cell::new(0);
    let raced = music::publish_export_if(
        root,
        "Harbor",
        &new_score.digest,
        ExportKind::Sound,
        "Late",
        || {
            let count = polls.get();
            polls.set(count + 1);
            // The first poll is allowed to complete. Change the score once
            // synthesis has received its input, before the publication lock.
            if count == 1 {
                fs::write(&document, b"changed and invalid").unwrap();
            }
            true
        },
        || panic!("stale publication must never consume admission"),
    );
    assert_eq!(raced.unwrap_err(), STALE_SCORE);
    assert!(!root.join("Assets/Late.wav").exists());
    assert_eq!(
        music::save_score(root, "Harbor", &reworked, Some(&new_score.digest)).unwrap_err(),
        STALE_SCORE
    );
    assert_eq!(fs::read(&document).unwrap(), b"changed and invalid");
    fs::remove_file(document).unwrap();
    assert_eq!(
        music::save_score(root, "Harbor", &reworked, Some(&new_score.digest)).unwrap_err(),
        STALE_SCORE
    );
}

#[cfg(unix)]
#[test]
fn music_paths_never_follow_project_leaf_or_directory_symlinks() {
    use std::os::unix::fs::symlink;
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = project.path();
    let base = score();
    symlink(outside.path(), root.join("Music")).unwrap();
    assert!(music::save_score(root, "Harbor", &base, None).is_err());
    assert!(music::list_scores(root).is_err());
    assert!(music::save_score(root, "../escape", &base, None).is_err());
    assert!(outside.path().read_dir().unwrap().next().is_none());
    fs::remove_file(root.join("Music")).unwrap();
    let saved = music::save_score(root, "Harbor", &base, None).unwrap();
    let original = outside.path().join("external");
    fs::write(&original, b"external bytes").unwrap();
    fs::create_dir(root.join("Assets")).unwrap();
    symlink(&original, root.join("Assets/Harbor.wav")).unwrap();
    assert_eq!(
        music::publish_export(
            root,
            "Harbor",
            &saved.digest,
            ExportKind::Sound,
            "Harbor",
            || true
        )
        .unwrap_err(),
        STALE_OUTPUT,
    );
    assert_eq!(fs::read(&original).unwrap(), b"external bytes");
}

#[test]
#[ignore = "release render timing for the sample cue"]
fn bench_music_composer_render() {
    use std::time::Instant;
    let source = score();
    let encode = |source: &Score| -> (CompiledScore, Vec<u8>) {
        let compiled = source.compile().unwrap();
        let wav = compiled.wav(|| true).unwrap();
        (compiled, wav)
    };
    let start = Instant::now();
    let (compiled, first) = encode(&source);
    let cold = start.elapsed().as_secs_f64() * 1000.0;
    let mut warm = Vec::with_capacity(10);
    for _ in 0..10 {
        let start = Instant::now();
        let (_, replay) = encode(&source);
        warm.push(start.elapsed().as_secs_f64() * 1000.0);
        assert!(replay == first, "warm WAV differed from the cold result");
    }
    harbor_pcm(&decode_pcm(&first));
    warm.sort_by(f64::total_cmp);
    eprintln!(
        "Harbor: {} frames, {} events, {} WAV bytes; cold {cold:.3} ms; warm median {:.3} ms range {:.3}–{:.3} ms (10 renders)",
        compiled.frame_count(), compiled.events().len(), first.len(),
        (warm[4] + warm[5]) / 2.0, warm[0], warm[9],
    );
}

use super::*;
use rot_render::profiler::{CpuFrame, ScriptRow, Span, Tick};
use std::borrow::Cow;
use std::time::Duration;

/// Generous: tests wait on conditions, and this machine is often loaded.
const WAIT: Duration = Duration::from_secs(20);

fn cpu(id: u64) -> CpuFrame {
    CpuFrame {
        ticks: vec![Tick {
            number: Some(id),
            total_us: 120.0,
            spans: vec![Span {
                system: Cow::Borrowed("Physics"),
                start_us: 10.0,
                duration_us: 50.0,
            }],
        }],
        scripts: vec![ScriptRow {
            script: "Assets/Door.lua".into(),
            callback: "on_update".into(),
            self_us: 40.0 + id as f64,
            calls: 1,
        }],
        other_scripts: (0.0, 0),
        markers: Vec::new(),
    }
}

/// One frame of the game's loop as the host runs it while profiling.
fn record(recorder: &mut Recorder, link: &mut Link, id: u64) {
    recorder.begin_frame(id, Some(0.002), Instant::now());
    recorder.set_cpu(Arc::new(cpu(id)));
    recorder.add_lua(Duration::from_micros(500));
    recorder.arm(id, || None);
    link.offer(recorder);
}

fn recording() -> Recorder {
    let mut recorder = Recorder::default();
    recorder.set_recording(true);
    recorder
}

/// `<root>/Sample/logs`, as a built game's logs folder sits in its data folder.
fn logs(root: &tempfile::TempDir) -> PathBuf {
    root.path().join("Sample").join("logs")
}

fn only(root: &tempfile::TempDir) -> Running {
    let mut running = list(root.path());
    assert_eq!(running.len(), 1, "{running:?}");
    running.pop().unwrap()
}

/// Read until frame `last` arrives; returns every frame and the drops.
fn read_until(reader: &mut Reader, last: u64) -> (Vec<Frame>, u64) {
    let (mut frames, mut dropped) = (Vec::new(), 0);
    let done = wait_for(WAIT, || {
        let batch = reader.ask().expect("the game answers");
        dropped += batch.dropped;
        frames.extend(batch.frames);
        frames.last().is_some_and(|frame| frame.id >= last)
    });
    assert!(done, "frame {last} never arrived: {:?}", ids(&frames));
    (frames, dropped)
}

fn ids(frames: &[Frame]) -> Vec<u64> {
    frames.iter().map(|frame| frame.id).collect()
}

#[test]
fn profile_link_offers_a_private_endpoint_and_removes_its_locator() {
    let root = tempfile::tempdir().unwrap();
    let link = Link::open(&logs(&root), "Sample", Some("Test Adapter")).unwrap();
    let locator = link.locator().to_owned();
    assert_eq!(locator.parent(), Some(logs(&root).join(FOLDER).as_path()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::{FileTypeExt, PermissionsExt};
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&logs(&root).join(FOLDER)), 0o700);
        assert_eq!(mode(&locator), 0o600);
        let socket = locator.with_extension("sock");
        assert!(fs::symlink_metadata(&socket)
            .unwrap()
            .file_type()
            .is_socket());
        assert_eq!(mode(&socket), 0o600);
    }
    let running = only(&root);
    assert_eq!(running.game, "Sample");
    assert_eq!(running.pid, std::process::id());
    assert_eq!(running.logs_folder(), Some(logs(&root).as_path()));

    let mut reader = Reader::connect(&running).unwrap();
    assert_eq!(
        reader.hello(),
        &Hello {
            game: "Sample".into(),
            adapter: Some("Test Adapter".into()),
        }
    );
    assert!(wait_for(WAIT, || link.readers() == 1));
    let batch = reader.ask().unwrap();
    assert!(batch.frames.is_empty() && batch.dropped == 0 && !batch.more);

    // The game exits: the locator goes and the reader learns it ended.
    drop(link);
    assert!(!locator.exists());
    #[cfg(unix)]
    assert!(!locator.with_extension("sock").exists());
    assert!(list(root.path()).is_empty());
    assert!(reader.ask().is_err());
    assert!(Reader::connect(&running).is_err());
}

#[test]
fn profile_link_streams_frames_in_order_with_their_systems_and_lua_rows() {
    let root = tempfile::tempdir().unwrap();
    let mut link = Link::open(&logs(&root), "Sample", None).unwrap();
    let mut recorder = recording();
    for id in 0..5 {
        record(&mut recorder, &mut link, id);
    }
    let mut reader = Reader::connect(&only(&root)).unwrap();
    for id in 5..40 {
        record(&mut recorder, &mut link, id);
    }
    // Frame 39 is still being drawn; 38 is the last finished.
    let (frames, dropped) = read_until(&mut reader, 38);
    assert_eq!(dropped, 0);
    // Frames from before the reader attached arrive first.
    assert_eq!(ids(&frames), (0..=38).collect::<Vec<_>>());
    for frame in &frames {
        let recorded = recorder.frames.iter().find(|f| f.id == frame.id).unwrap();
        assert_eq!(frame.cpu, recorded.cpu, "frame {}", frame.id);
        assert_eq!(frame.lua_ms, Some(0.5));
        assert_eq!(frame.render, recorded.render);
        let cpu = frame.cpu.as_ref().unwrap();
        assert_eq!(cpu.ticks[0].spans[0].system, "Physics");
        assert_eq!(cpu.scripts[0].script, "Assets/Door.lua");
    }
}

#[test]
fn profile_link_drops_old_frames_for_a_reader_that_stops_reading() {
    let root = tempfile::tempdir().unwrap();
    let mut link = Link::open(&logs(&root), "Sample", None).unwrap();
    let mut reader = Reader::connect(&only(&root)).unwrap();
    assert!(wait_for(WAIT, || link.readers() == 1));
    // The reader asks for nothing while the game runs on.
    let mut recorder = recording();
    let total = 4 * QUEUE as u64;
    for id in 0..=total {
        record(&mut recorder, &mut link, id);
    }
    // The game's loop finished every frame and kept its own history.
    assert_eq!(recorder.frames.len(), rot_render::profiler::CAPACITY);
    assert_eq!(recorder.frames.back().unwrap().id, total - 1);
    let (frames, dropped) = read_until(&mut reader, total - 1);
    let received = ids(&frames);
    assert!(received.windows(2).all(|pair| pair[0] < pair[1]));
    assert!(received[0] > 0, "the oldest frames were dropped");
    assert!(frames.len() <= 2 * QUEUE, "{}", frames.len());
    assert_eq!(
        dropped + frames.len() as u64,
        total,
        "each frame sent or counted"
    );
    // A reader that reads again gets new frames as they come.
    record(&mut recorder, &mut link, total + 1);
    let (frames, _) = read_until(&mut reader, total);
    assert_eq!(ids(&frames), vec![total]);
}

#[test]
fn profile_link_serves_a_second_reader_and_one_that_attaches_again() {
    let root = tempfile::tempdir().unwrap();
    let mut link = Link::open(&logs(&root), "Sample", None).unwrap();
    let running = only(&root);
    let mut first = Reader::connect(&running).unwrap();
    let mut second = Reader::connect(&running).unwrap();
    assert!(wait_for(WAIT, || link.readers() == 2));
    let mut recorder = recording();
    for id in 0..10 {
        record(&mut recorder, &mut link, id);
    }
    assert_eq!(
        ids(&read_until(&mut first, 8).0),
        (0..=8).collect::<Vec<_>>()
    );
    assert_eq!(
        ids(&read_until(&mut second, 8).0),
        (0..=8).collect::<Vec<_>>()
    );
    // Detach: the game lets the reader go and serves the other.
    drop(first);
    assert!(wait_for(WAIT, || link.readers() == 1));
    for id in 10..15 {
        record(&mut recorder, &mut link, id);
    }
    assert_eq!(
        ids(&read_until(&mut second, 13).0),
        (9..=13).collect::<Vec<_>>()
    );
    // Attaching again starts from the recent frames.
    let mut again = Reader::connect(&running).unwrap();
    assert!(wait_for(WAIT, || link.readers() == 2));
    let (frames, _) = read_until(&mut again, 13);
    assert_eq!(frames.first().map(|frame| frame.id), Some(0));
}

#[test]
fn profile_link_skips_and_removes_a_stale_locator() {
    let root = tempfile::tempdir().unwrap();
    let folder = logs(&root).join(FOLDER);
    fs::create_dir_all(&folder).unwrap();
    #[cfg(unix)]
    rot_support::platform::ipc::create_private_dir(&folder).unwrap();
    // A process that has exited, and this process ID with another start
    // time, as when an exited game's ID is reused.
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let dead = child.id();
    child.wait().unwrap();
    let mine = std::process::id();
    for (pid, started) in [(dead, "1".to_owned()), (mine, "0".to_owned())] {
        let record = Locator {
            format: FORMAT.into(),
            version: VERSION,
            game: "Gone".into(),
            pid,
            started,
            opened_ms: now_ms(),
            endpoint: format!("{pid}.sock"),
        };
        write_locator(&folder.join(format!("{pid}.json")), &record).unwrap();
    }
    // An unknown version is left alone and not listed.
    let newer = Locator {
        format: FORMAT.into(),
        version: VERSION + 1,
        game: "Newer".into(),
        pid: mine.wrapping_add(1),
        started: "0".into(),
        opened_ms: now_ms(),
        endpoint: String::new(),
    };
    let newer_path = folder.join(format!("{}.json", newer.pid));
    write_locator(&newer_path, &newer).unwrap();
    assert!(list(root.path()).is_empty());
    assert!(!folder.join(format!("{dead}.json")).exists());
    assert!(!folder.join(format!("{mine}.json")).exists());
    assert!(newer_path.exists());

    // Live games are listed beside them, newest first.
    let _sample = Link::open(&logs(&root), "Sample", None).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    let _other = Link::open(&root.path().join("Other").join("logs"), "Other", None).unwrap();
    let running = list(root.path());
    let games: Vec<_> = running
        .iter()
        .map(|running| running.game.as_str())
        .collect();
    assert_eq!(games, ["Other", "Sample"]);
}

#[test]
fn profile_link_refuses_a_version_it_does_not_know() {
    let hello = json!({
        "format": FORMAT, "version": VERSION, "game": "Sample", "adapter": null,
        "frames": profile_capture::FORMAT, "frames_version": profile_capture::VERSION,
    });
    assert_eq!(
        read_hello(&hello),
        Ok(Hello {
            game: "Sample".into(),
            adapter: None,
        })
    );
    let mut newer = hello.clone();
    newer["version"] = json!(VERSION + 1);
    assert_eq!(
        read_hello(&newer),
        Err(format!("link version {} is not supported", VERSION + 1))
    );
    let mut frames = hello.clone();
    frames["frames_version"] = json!(profile_capture::VERSION + 1);
    assert!(read_hello(&frames).is_err());
    assert!(read_hello(&json!({"format": "other"})).is_err());
}

#[test]
fn a_reader_types_a_command_the_game_takes_and_reads_its_reply() {
    let root = tempfile::tempdir().unwrap();
    let link = Link::open(&logs(&root), "Sample", None).unwrap();
    let mut reader = Reader::connect(&only(&root)).unwrap();
    assert!(reader.takes_commands());
    assert_eq!(reader.command("give_key 2").unwrap(), Ok(()));
    assert!(reader.command("two\nlines").unwrap().is_err());
    assert!(reader.command("").unwrap().is_err());
    let mut taken = Vec::new();
    assert!(wait_for(WAIT, || {
        taken.extend(link.take_commands());
        !taken.is_empty()
    }));
    assert_eq!(taken, ["give_key 2"]);
    // The queue is bounded: past it, lines are refused until the game takes them.
    for _ in 0..crate::profile_link::MAX_COMMANDS {
        assert_eq!(reader.command("wait").unwrap(), Ok(()));
    }
    assert!(reader.command("wait").unwrap().is_err());
    assert_eq!(
        link.take_commands().len(),
        crate::profile_link::MAX_COMMANDS
    );
    link.post_messages(vec!["Gave 2 keys".into()]);
    let mut messages = Vec::new();
    assert!(wait_for(WAIT, || {
        messages.extend(reader.ask().expect("the game answers").messages);
        !messages.is_empty()
    }));
    assert_eq!(messages, ["Gave 2 keys"]);
}

use super::super::Profiler;
use super::*;
use rot_app::profile_link::{end_frame, list, Link};
use rot_app::{Application, Content, MeshMap, Runtime, Step};
use rot_behavior::{script_profile, system_profile};
use std::time::Instant;

/// Generous: tests wait on conditions, and this machine is often loaded.
const WAIT: Duration = Duration::from_secs(20);

fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < WAIT {
        if done() {
            return true;
        }
        thread::sleep(Duration::from_millis(5));
    }
    done()
}

/// A game whose ticks report a Lua callback and a physics span, as a
/// Development Build's runtime does while its Profiler is on.
struct Scripted {
    content: Content,
    timing: bool,
    ticks: Vec<u64>,
    /// Replies to typed commands, as the game's script logs would be.
    replies: Vec<String>,
}

impl Application for Scripted {
    fn content(&self) -> &Content {
        &self.content
    }
    fn tick(&mut self, step: Step) -> Result<(), String> {
        if self.timing {
            self.ticks.push(step.tick);
        }
        Ok(())
    }
    fn reset(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn set_script_timing(&mut self, on: bool) {
        self.timing = on;
    }
    fn take_script_reports(&mut self) -> Option<Vec<(u64, script_profile::Report)>> {
        let totals = |us| script_profile::Totals {
            time: Duration::from_micros(us),
            calls: 1,
            failed: 0,
        };
        self.timing.then(|| {
            self.ticks
                .drain(..)
                .map(|tick| {
                    let report = script_profile::Report {
                        totals: totals(300 + tick),
                        rows: vec![script_profile::Row {
                            source_id: "file-lua-1".into(),
                            origin: Some("@rot/file-lua-1".into()),
                            source_hash: None,
                            line: None,
                            callback: script_profile::Callback::Update,
                            event: None,
                            totals: totals(300 + tick),
                            owners: Vec::new(),
                            other_owners: Default::default(),
                        }],
                        ticks: vec![system_profile::Tick {
                            total: Duration::from_micros(900),
                            spans: vec![system_profile::Span {
                                system: system_profile::System::Physics,
                                start: Duration::from_micros(100),
                                duration: Duration::from_micros(200 + tick),
                            }],
                        }],
                        ..Default::default()
                    };
                    (tick, report)
                })
                .collect()
        })
    }
    fn script_path(&self, source_id: &str) -> Option<String> {
        (source_id == "file-lua-1").then(|| "Assets/Door.lua".to_owned())
    }
    fn type_command(&mut self, line: String) -> Result<(), String> {
        if line == "open" {
            self.replies.push("The door opens".into());
            Ok(())
        } else {
            Err("Unknown here".into())
        }
    }
    fn take_command_output(&mut self) -> Vec<String> {
        std::mem::take(&mut self.replies)
    }
}

/// A headless Development Build with its Profiler on: the runtime, its
/// recorder and the link, driven frame by frame the way the host does.
struct Game {
    runtime: Runtime<Scripted>,
    recorder: Recorder,
    link: Option<Link>,
    next: u64,
}

impl Game {
    fn start(root: &tempfile::TempDir) -> Self {
        let app = Scripted {
            content: Content::new(rot_scene::Scene::demo(), MeshMap::new()).unwrap(),
            timing: false,
            ticks: Vec::new(),
            replies: Vec::new(),
        };
        let mut runtime = Runtime::new(app, Duration::from_millis(16)).unwrap();
        runtime.app_mut().set_script_timing(true);
        let mut recorder = Recorder::default();
        recorder.set_recording(true);
        let logs = root.path().join("Sample").join("logs");
        let link = Link::open(&logs, "Sample", Some("Test Adapter")).unwrap();
        Self {
            runtime,
            recorder,
            link: Some(link),
            next: 1,
        }
    }

    fn frame(&mut self) {
        let id = self.next;
        self.next += 1;
        if let Some(link) = &self.link {
            rot_app::profile_link::take_commands(self.runtime.app_mut(), link);
        }
        self.recorder.begin_frame(id, Some(0.004), Instant::now());
        self.runtime.step().unwrap();
        end_frame(
            &mut self.recorder,
            self.runtime.app_mut(),
            id,
            self.link.as_mut(),
        );
    }

    fn readers(&self) -> usize {
        self.link.as_ref().map_or(0, Link::readers)
    }

    /// The last frame the game has finished.
    fn finished(&self) -> u64 {
        self.recorder.frames.back().unwrap().id
    }
}

/// One pass of the pane with `events`: each drawn text and its centre.
fn pass(
    ctx: &egui::Context,
    profiler: &mut Profiler,
    events: Vec<egui::Event>,
) -> Vec<(String, egui::Pos2)> {
    let mut output = ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 400.0),
            )),
            events,
            ..Default::default()
        },
        |ui| profiler.ui(ui),
    );
    output.textures_delta.clear();
    output
        .shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::Shape::Text(text) => Some((
                text.galley.text().to_owned(),
                text.visual_bounding_rect().center(),
            )),
            _ => None,
        })
        .collect()
}

fn texts(ctx: &egui::Context, profiler: &mut Profiler) -> Vec<String> {
    pass(ctx, profiler, Vec::new());
    pass(ctx, profiler, Vec::new())
        .into_iter()
        .map(|(text, _)| text)
        .collect()
}

/// Click the first drawn text equal to `label`.
fn click(ctx: &egui::Context, profiler: &mut Profiler, label: &str) {
    pass(ctx, profiler, Vec::new());
    let drawn = pass(ctx, profiler, Vec::new());
    let pos = drawn
        .iter()
        .find(|(text, _)| text == label)
        .unwrap_or_else(|| panic!("no {label}: {drawn:?}"))
        .1;
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    pass(
        ctx,
        profiler,
        vec![egui::Event::PointerMoved(pos), button(true)],
    );
    pass(ctx, profiler, vec![button(false)]);
}

fn live(profiler: &Profiler) -> &Live {
    profiler.opened.as_ref().unwrap().live.as_ref().unwrap()
}

fn received(profiler: &Profiler) -> &Recorder {
    &profiler.opened.as_ref().unwrap().recorder
}

/// Draw the pane until it has frame `last`.
fn receive_until(ctx: &egui::Context, profiler: &mut Profiler, last: u64) {
    let arrived = wait_for(|| {
        pass(ctx, profiler, Vec::new());
        received(profiler)
            .frames
            .back()
            .is_some_and(|frame| frame.id >= last)
    });
    assert!(arrived, "frame {last} never arrived");
}

fn attach_by_menu(ctx: &egui::Context, profiler: &mut Profiler) {
    click(ctx, profiler, Text::ProfileAttach.plain());
    click(
        ctx,
        profiler,
        &format!("Sample · process {}", std::process::id()),
    );
}

#[test]
fn profiler_attach_receives_a_development_builds_frames_end_to_end() {
    let root = tempfile::tempdir().unwrap();
    let mut game = Game::start(&root);
    for _ in 0..3 {
        game.frame();
    }
    let ctx = egui::Context::default();
    let mut profiler = Profiler::default();
    profiler.attach.root = Some(root.path().to_owned());
    attach_by_menu(&ctx, &mut profiler);
    assert!(live(&profiler).attached());
    assert_eq!(
        profiler.opened.as_ref().unwrap().title,
        "Sample · Test Adapter"
    );
    assert!(wait_for(|| game.readers() == 1));
    for _ in 0..40 {
        game.frame();
    }
    receive_until(&ctx, &mut profiler, game.finished());

    // Ids rise one by one, and each frame's systems and Lua rows are what
    // the game recorded.
    let frames = &received(&profiler).frames;
    let ids: Vec<u64> = frames.iter().map(|frame| frame.id).collect();
    assert_eq!(ids, (1..=game.finished()).collect::<Vec<_>>());
    for frame in frames {
        let recorded = game
            .recorder
            .frames
            .iter()
            .find(|recorded| recorded.id == frame.id)
            .unwrap();
        assert_eq!(frame.cpu, recorded.cpu, "frame {}", frame.id);
        assert_eq!(frame.lua_ms, recorded.lua_ms);
        assert_eq!(frame.cpu_ms, recorded.cpu_ms);
        assert_eq!(frame.render, recorded.render);
    }
    let last = frames.back().unwrap();
    let cpu = last.cpu.as_ref().unwrap();
    assert_eq!(cpu.ticks[0].spans[0].system, "Physics");
    assert_eq!(cpu.scripts[0].script, "Assets/Door.lua");
    assert_eq!(cpu.scripts[0].callback, "on_update");

    let drawn = texts(&ctx, &mut profiler);
    for text in [
        "Attached",
        "Sample · Test Adapter",
        Text::ProfileDetach.plain(),
        Text::ProfileSaveCapture.plain(),
        Text::ProfileCloseCapture.plain(),
    ] {
        assert!(drawn.iter().any(|t| t == text), "{text}: {drawn:?}");
    }
    // The built game's tracks, including Lua.
    assert!(drawn.iter().any(|t| t.starts_with("Lua (ms)")), "{drawn:?}");
    let inspected = profiler.inspect_frame();
    assert_eq!(inspected["open_capture"]["live"], "attached");
}

#[test]
fn profiler_attach_keeps_the_frames_when_the_game_ends_and_saves_them() {
    let root = tempfile::tempdir().unwrap();
    let mut game = Game::start(&root);
    let ctx = egui::Context::default();
    let mut profiler = Profiler::default();
    profiler.attach.root = Some(root.path().to_owned());
    attach_by_menu(&ctx, &mut profiler);
    for _ in 0..10 {
        game.frame();
    }
    receive_until(&ctx, &mut profiler, game.finished());
    let kept = received(&profiler).frames.len();

    // The game exits: its locator goes and the pane says so.
    let locator = game.link.as_ref().unwrap().locator().to_owned();
    game.link = None;
    assert!(!locator.exists());
    assert!(wait_for(|| {
        pass(&ctx, &mut profiler, Vec::new());
        live(&profiler).state == State::Ended
    }));
    let drawn = texts(&ctx, &mut profiler);
    assert!(drawn.iter().any(|t| t == "The game ended"), "{drawn:?}");
    assert!(!drawn.iter().any(|t| t == Text::ProfileDetach.plain()));
    assert_eq!(received(&profiler).frames.len(), kept);
    assert_eq!(profiler.inspect_frame()["open_capture"]["live"], "ended");

    // Save Capture writes an ordinary capture beside the game's log.
    click(&ctx, &mut profiler, Text::ProfileSaveCapture.plain());
    let logs = root.path().join("Sample").join("logs");
    let saved: Vec<_> = std::fs::read_dir(&logs)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .collect();
    assert_eq!(saved.len(), 1, "{saved:?}");
    let capture = rot_app::profile_capture::open(&saved[0]).unwrap();
    assert_eq!(capture.game, "Sample");
    assert_eq!(capture.adapter.as_deref(), Some("Test Adapter"));
    assert_eq!(capture.frames.len(), kept);
    let drawn = texts(&ctx, &mut profiler);
    let note = format!("Saved {}", saved[0].display());
    assert!(drawn.contains(&note), "{drawn:?}");

    click(&ctx, &mut profiler, Text::ProfileCloseCapture.plain());
    assert!(profiler.opened.is_none());
}

#[test]
fn profiler_attach_detaches_and_attaches_again() {
    let root = tempfile::tempdir().unwrap();
    let mut game = Game::start(&root);
    let ctx = egui::Context::default();
    let mut profiler = Profiler::default();
    profiler.attach.root = Some(root.path().to_owned());
    attach_by_menu(&ctx, &mut profiler);
    assert!(wait_for(|| game.readers() == 1));
    for _ in 0..5 {
        game.frame();
    }
    receive_until(&ctx, &mut profiler, game.finished());

    // Detach: the game lets the reader go; the frames stay.
    click(&ctx, &mut profiler, Text::ProfileDetach.plain());
    assert_eq!(live(&profiler).state, State::Detached);
    assert!(wait_for(|| {
        game.frame();
        game.readers() == 0
    }));
    let kept = received(&profiler).frames.len();
    for _ in 0..5 {
        pass(&ctx, &mut profiler, Vec::new());
    }
    assert_eq!(received(&profiler).frames.len(), kept);
    let drawn = texts(&ctx, &mut profiler);
    assert!(drawn.iter().any(|t| t == "Detached"), "{drawn:?}");

    // Attach again, from the menu, after closing.
    click(&ctx, &mut profiler, Text::ProfileCloseCapture.plain());
    attach_by_menu(&ctx, &mut profiler);
    assert!(wait_for(|| game.readers() == 1));
    for _ in 0..5 {
        game.frame();
    }
    receive_until(&ctx, &mut profiler, game.finished());
    assert!(live(&profiler).attached());
    // A second editor attaching beside it is served too.
    let running = list(root.path()).pop().unwrap();
    let mut second = Profiler::default();
    second.attach(&running);
    assert!(second.opened.as_ref().unwrap().live.is_some());
    assert!(wait_for(|| game.readers() == 2));
}

#[test]
fn profiler_attach_lists_no_game_for_a_stale_locator_and_removes_it() {
    let root = tempfile::tempdir().unwrap();
    let game = Game::start(&root);
    let locator = game.link.as_ref().unwrap().locator().to_owned();
    let text = std::fs::read_to_string(&locator).unwrap();
    drop(game);
    // The same record under a process that has exited.
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--list")
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let dead = child.id();
    child.wait().unwrap();
    let mut record: serde_json::Value = serde_json::from_str(&text).unwrap();
    record["pid"] = dead.into();
    let stale = locator.with_file_name(format!("{dead}.json"));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(
        &mut options.open(&stale).unwrap(),
        record.to_string().as_bytes(),
    )
    .unwrap();

    let ctx = egui::Context::default();
    let mut profiler = Profiler::default();
    profiler.attach.root = Some(root.path().to_owned());
    click(&ctx, &mut profiler, Text::ProfileAttach.plain());
    let drawn = texts(&ctx, &mut profiler);
    assert!(
        drawn
            .iter()
            .any(|t| t == Text::ProfileNoRunningGames.plain()),
        "{drawn:?}"
    );
    assert!(!stale.exists(), "the stale locator is removed");
    assert!(profiler.opened.is_none());
    // Refresh lists a game that started since.
    let _game = Game::start(&root);
    click(&ctx, &mut profiler, Text::ProfileRefresh.plain());
    let drawn = texts(&ctx, &mut profiler);
    let row = format!("Sample · process {}", std::process::id());
    assert!(drawn.contains(&row), "{drawn:?}");
}

#[test]
fn profiler_attach_types_a_command_into_the_game_and_shows_its_reply() {
    let root = tempfile::tempdir().unwrap();
    let mut game = Game::start(&root);
    let ctx = egui::Context::default();
    let mut profiler = Profiler::default();
    profiler.attach.root = Some(root.path().to_owned());
    attach_by_menu(&ctx, &mut profiler);
    assert!(wait_for(|| game.readers() == 1));
    let drawn = texts(&ctx, &mut profiler);
    assert!(
        drawn.iter().any(|t| t == Text::ConsoleCommandHint.plain()),
        "{drawn:?}"
    );
    let live = profiler.opened.as_mut().unwrap().live.as_mut().unwrap();
    assert!(live.type_command("open"));
    assert!(live.type_command("close"));
    assert!(!live.type_command("  "));
    let shown = |drawn: &[String]| {
        drawn.iter().any(|t| t == "The door opens")
            && drawn.iter().any(|t| t == "close: Unknown here")
    };
    assert!(wait_for(|| {
        game.frame();
        shown(&texts(&ctx, &mut profiler))
    }));
}

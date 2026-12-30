//! A run from start to end, with a stage that needs no graphics adapter: a
//! picture is one pixel that tells where the mover is and whether the flash
//! shows. The real stage is checked by `render_sequence_probe`.
use super::*;
use rot_app::audio::Sounds;
use rot_app::creation::{BuildScene, SceneCatalog};
use rot_app::ResourceRoot;
use rot_assets::picture_sequence::{picture_file, SOUND_FILE};
use rot_assets::{AudioClip, ResolvedSound};
use rot_scene::component_scene::ComponentScene;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

const TICK: Duration = rot_behavior::DEFAULT_FIXED_TICK;
/// How far the mover goes in the Timeline's two seconds.
const TRAVEL: f64 = 12.0;

fn object(id: &str, translation: [f32; 3], components: Value) -> Value {
    json!({
        "id": id, "name": id, "enabled": true, "parent": null,
        "transform": {"translation": translation, "rotation": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]},
        "components": components,
    })
}

/// A two-second Timeline: a cube moves across, and at `flash` a large bright
/// cube fills the view for a tenth of a second while a click plays.
pub(super) fn scene(id: &str, flash: f32, timeline: Value, script: Option<&str>) -> ComponentScene {
    let key = |time: f32, x: f64| json!({"time": time, "translation": [x, 0.0, 0.0]});
    let cube = |id: &str| json!([{"id": format!("{id}-mesh"), "enabled": true, "type": "mesh_renderer", "geometry": {"type": "cube"}, "tint": [1.0, 1.0, 1.0, 1.0]}]);
    let mut settings = json!({
        "id": "intro-timeline", "enabled": true, "type": "timeline",
        "duration": 2.0,
        "tracks": [{"target": "mover", "keys": [key(0.0, 0.0), key(2.0, TRAVEL)]}],
        "activations": [{"target": "flash", "start": flash, "end": flash + 0.1}],
        "audio": [{"time": flash, "source": "clicker-audio"}],
    });
    for (field, value) in timeline.as_object().unwrap() {
        settings[field] = value.clone();
    }
    let mut director = vec![settings];
    let mut files = json!({});
    if let Some(text) = script {
        files = json!({"director-lua": {"asset_id": "director-lua", "path": "Assets/Director.lua", "text": text}});
        director.push(json!({
            "id": "director-script", "enabled": true, "type": "script",
            "binding": {"object_id": "intro", "source_id": "director-lua", "enabled": true, "properties": {}},
        }));
    }
    serde_json::from_value(json!({
        "id": id,
        "gameplay_camera": "camera-camera",
        "script_files": files,
        "objects": [
            object("camera", [0.0, 0.0, 10.0], json!([{"id": "camera-camera", "enabled": true, "type": "camera", "view": {"type": "transform_perspective", "vertical_fov_degrees": 50.0}}])),
            object("mover", [0.0, 0.0, 0.0], cube("mover")),
            object("flash", [0.0, 0.0, 8.0], cube("flash")),
            object("clicker", [0.0, 0.0, 0.0], json!([{"id": "clicker-audio", "enabled": true, "type": "audio_source", "clip": "click", "play_on_start": false}])),
            object("intro", [0.0, 0.0, 0.0], Value::Array(director)),
        ],
    }))
    .unwrap()
}

/// A hundredth of a second at half level.
fn sounds() -> Sounds {
    let clip = AudioClip {
        sample_rate: SOUND_RATE,
        channels: 1,
        frames: vec![[0.5; 2]; SOUND_RATE as usize / 100].into(),
        beat: None,
    };
    [(
        "click".to_owned(),
        Arc::new(ResolvedSound::Decoded(Arc::new(clip))),
    )]
    .into()
}

pub(super) fn app(scene: ComponentScene) -> PlayerApp {
    let mut app = PlayerApp::from_component_scene(
        "Test".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        TICK,
    )
    .unwrap();
    app.record(true);
    app.set_sounds(sounds());
    app
}

struct Pixel {
    game: Runtime<PlayerApp>,
    draws: u64,
}

impl Pixel {
    fn new(app: PlayerApp) -> Self {
        Self {
            game: Runtime::new(app, TICK).unwrap(),
            draws: 0,
        }
    }
}

impl Stage for Pixel {
    fn game(&self) -> &Runtime<PlayerApp> {
        &self.game
    }
    fn game_mut(&mut self) -> &mut Runtime<PlayerApp> {
        &mut self.game
    }
    fn draw(&mut self, drawing: Drawing) -> Result<Option<Vec<u8>>, String> {
        self.draws += 1;
        assert!(presentation_clock::is_held());
        if !drawing.keep {
            return Ok(None);
        }
        let frame = self.game.app().content().draw_frame();
        let row = |id: &str| {
            frame
                .scene()
                .objects
                .iter()
                .position(|object| object.id == id)
        };
        let x = row("mover").map_or(0.0, |row| {
            f64::from(frame.hierarchy().unwrap().matrices()[row].w_axis.x)
        });
        let shade = (x / TRAVEL * 255.0).round() as u8;
        let flash = row("flash").map_or(0, |_| 255);
        Ok(Some(vec![shade, flash, 0]))
    }
    fn warm_up(&mut self, _: f64) -> Result<(), String> {
        Ok(())
    }
    fn adapter(&self) -> String {
        "none".into()
    }
}

/// What a run saved.
struct Saved {
    folder: tempfile::TempDir,
    outcome: Outcome,
    pictures: Vec<[u8; 3]>,
    /// The left channel.
    sound: Vec<f32>,
    events: Vec<SequenceEvent>,
}

fn read_wav(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap();
    let length = u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize;
    assert_eq!(bytes.len(), 44 + length);
    bytes[44..]
        .as_chunks::<6>()
        .0
        .iter()
        .map(|frame| i32::from_le_bytes([0, frame[0], frame[1], frame[2]]) as f32 / i32::MAX as f32)
        .collect()
}

fn read_png(path: PathBuf) -> [u8; 3] {
    let picture = rot_assets::decode_png(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!([picture.width, picture.height], [1, 1]);
    picture.mips[0].bytes[..3].try_into().unwrap()
}

fn save(app: PlayerApp, options: &SequenceOptions, cancel: &dyn Fn() -> bool) -> Saved {
    let folder = tempfile::tempdir().unwrap();
    let writer = SequenceWriter::new(folder.path(), [1, 1], false).unwrap();
    let mut events = Vec::new();
    let mut stage = Pixel::new(app);
    let outcome = run(&mut stage, options, writer, TICK, cancel, &mut |event| {
        events.push(event)
    });
    assert!(!presentation_clock::is_held(), "the clock runs again");
    let pictures: Vec<_> = (0..outcome.pictures)
        .map(|index| read_png(folder.path().join(picture_file(index))))
        .collect();
    let sound = if pictures.is_empty() {
        Vec::new()
    } else {
        read_wav(&folder.path().join(SOUND_FILE))
    };
    assert_eq!(sound.len() as u64, outcome.sound_frames);
    let files = std::fs::read_dir(folder.path()).unwrap().count();
    assert_eq!(files, pictures.len() + usize::from(!pictures.is_empty()));
    // However it ended, sound and pictures have the same length.
    let clock = SequenceClock::new(options.rate, options.samples, TICK);
    assert_eq!(
        outcome.sound_frames,
        clock.sound_at_picture(outcome.pictures)
    );
    assert_eq!(
        events.last(),
        Some(&SequenceEvent::Ended {
            pictures: outcome.pictures,
            note: outcome.note.clone(),
            error: outcome.error.clone(),
        })
    );
    Saved {
        folder,
        outcome,
        pictures,
        sound,
        events,
    }
}

fn at(rate: &str) -> SequenceOptions {
    SequenceOptions {
        rate: rate.parse().unwrap(),
        ..Default::default()
    }
}

fn never() -> bool {
    false
}

#[test]
fn a_flash_and_a_click_are_together_at_every_rate() {
    // 1.25 s is a whole number of pictures at 24 and 60, not at 25.
    for (rate, flash) in [
        ("24", 1.25),
        ("60", 1.25),
        ("25", 1.25),
        ("30", 0.4),
        ("29.97", 0.7),
    ] {
        let options = at(rate);
        let saved = save(app(scene("a", flash, json!({}), None)), &options, &never);
        assert_eq!((&saved.outcome.note, &saved.outcome.error), (&None, &None));
        let second = options.rate.per_second();
        assert_eq!(
            saved.outcome.pictures,
            (2.0 * second).ceil() as u64,
            "{rate}"
        );
        let lit = saved
            .pictures
            .iter()
            .position(|pixel| pixel[1] > 0)
            .unwrap();
        let click = saved.sound.iter().position(|level| *level > 0.01).unwrap();
        let picture = lit as f64 / second;
        let sound = click as f64 / f64::from(SOUND_RATE);
        // The first picture at or after the tick, and the click at the tick.
        assert!((sound - f64::from(flash)).abs() < 0.001, "{rate}: {sound}");
        let late = picture - sound;
        assert!((-0.001..1.0 / second).contains(&late), "{rate}: {late}");
        if matches!(rate, "24" | "60") {
            assert!(late.abs() < 0.001, "{rate}: {picture} {sound}");
        }
        let shown = saved.pictures.iter().filter(|pixel| pixel[1] > 0).count() as f64;
        assert!(
            (shown / second - 0.1).abs() <= 1.0 / second,
            "{rate}: {shown}"
        );
    }
}

#[test]
fn every_picture_shows_its_own_moment_between_ticks_too() {
    for (rate, samples) in [("24", 1), ("25", 1), ("60", 1), ("23.976", 1), ("24", 4)] {
        let mut options = at(rate);
        options.samples = samples;
        let saved = save(app(scene("a", 0.5, json!({}), None)), &options, &never);
        let second = options.rate.per_second();
        for (index, pixel) in saved.pictures.iter().enumerate() {
            // The pixel is a picture's last sample.
            let part = f64::from(samples - 1) / f64::from(samples) / 2.0;
            let time = ((index as f64 + part) / second).min(2.0);
            let expected = time / 2.0 * 255.0;
            assert!(
                (f64::from(pixel[0]) - expected).abs() < 0.6,
                "{rate} x{samples}: picture {index} shows {}, not {expected}",
                pixel[0]
            );
        }
    }
}

#[test]
fn a_range_starts_and_ends_at_its_own_times() {
    let options = SequenceOptions {
        from: 0.5,
        to: Some(1.0),
        timeline: Some("intro".into()),
        ..at("24")
    };
    let saved = save(
        app(scene("a", 0.75, json!({"play_on_start": false}), None)),
        &options,
        &never,
    );
    assert_eq!(
        (saved.outcome.pictures, saved.outcome.sound_frames),
        (12, 24_000)
    );
    assert_eq!(saved.pictures[0][0], 64, "a quarter of the way");
    let click = saved.sound.iter().position(|level| *level > 0.01).unwrap();
    assert!(click.abs_diff(12_000) < 48, "{click}");
    assert_eq!(
        saved.pictures.iter().position(|pixel| pixel[1] > 0),
        Some(6)
    );
    assert!(matches!(
        saved.events[0],
        SequenceEvent::Started { pictures: 12, .. }
    ));
    let newest = saved.events.iter().rev().find_map(|event| match event {
        SequenceEvent::Picture { index } => Some(*index),
        _ => None,
    });
    assert!(newest.is_some());
    for (from, to) in [(1.0, Some(0.5)), (0.0, Some(2.5)), (2.0, None)] {
        let options = SequenceOptions {
            from,
            to,
            ..at("24")
        };
        let saved = save(app(scene("a", 0.5, json!({}), None)), &options, &never);
        let error = saved.outcome.error.unwrap();
        assert!(error.starts_with("The range must be inside"), "{error}");
        assert_eq!(saved.outcome.pictures, 0);
    }
}

#[test]
fn a_looping_timeline_is_saved_once() {
    let saved = save(
        app(scene("a", 0.5, json!({"looping": true}), None)),
        &at("24"),
        &never,
    );
    assert_eq!(saved.outcome.error, None);
    assert_eq!(saved.outcome.pictures, 48);
    let shades: Vec<u8> = saved.pictures.iter().map(|pixel| pixel[0]).collect();
    assert!(shades.is_sorted(), "{shades:?}");
}

#[test]
fn two_runs_save_the_same_bytes() {
    let script = "return { on_start = function(o, props, host) host.randomize() end, \
                  on_update = function(o, props, dt, host) \
                  o.translation = {0, math.random(), 0} end }";
    let bytes = |samples| {
        let options = SequenceOptions {
            samples,
            ..at("24")
        };
        let saved = save(
            app(scene("a", 0.5, json!({}), Some(script))),
            &options,
            &never,
        );
        assert_eq!(saved.outcome.error, None);
        let mut files: Vec<_> = std::fs::read_dir(saved.folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        files.sort();
        files
            .iter()
            .map(|file| std::fs::read(file).unwrap())
            .collect::<Vec<_>>()
    };
    for samples in [1, 8] {
        assert!(bytes(samples) == bytes(samples));
    }
}

#[test]
fn cancel_keeps_whole_pictures_and_their_sound() {
    let asked = AtomicU64::new(0);
    let cancel = || asked.fetch_add(1, Ordering::Relaxed) > 60;
    let saved = save(app(scene("a", 0.5, json!({}), None)), &at("24"), &cancel);
    assert_eq!(saved.outcome.note.as_deref(), Some("Cancelled."));
    assert_eq!(saved.outcome.error, None);
    assert!(
        (1..48).contains(&saved.outcome.pictures),
        "{:?}",
        saved.outcome
    );
}

#[test]
fn a_script_error_names_its_line_and_keeps_what_came_before() {
    let script = "local ticks = 0\nreturn { on_update = function(o, props, dt, host)\n\
                  ticks = ticks + 1\nif ticks == 61 then error(\"no key\") end\nend }";
    let saved = save(
        app(scene("a", 0.5, json!({}), Some(script))),
        &at("24"),
        &never,
    );
    let error = saved.outcome.error.unwrap();
    assert!(error.contains("Assets/Director.lua line 4"), "{error}");
    assert!(error.contains("no key"), "{error}");
    // Tick 61 is one second in; the picture there needs it.
    assert_eq!(saved.outcome.pictures, 24);
    let click = saved.sound.iter().position(|level| *level > 0.01).unwrap();
    assert!(click.abs_diff(24_000) < 48, "the sound is still in step");

    let script = "return { on_update = function() while true do end end }";
    let saved = save(
        app(scene("a", 0.5, json!({}), Some(script))),
        &at("24"),
        &never,
    );
    let error = saved.outcome.error.unwrap();
    assert!(error.contains("Assets/Director.lua"), "{error}");
    assert_eq!(saved.outcome.pictures, 0);
}

/// Pauses the Timeline after half a second, for some ticks or for good.
fn waiting(ticks: u32) -> String {
    format!(
        "local ticks = 0\nreturn {{ on_update = function(o, props, dt, host)\n\
         ticks = ticks + 1\nlocal timeline = host.self:component(\"Timeline\")\n\
         if ticks == 31 then timeline:pause() end\n\
         if ticks == 31 + {ticks} then timeline:play() end\nend }}"
    )
}

#[test]
fn a_timeline_that_waits_for_the_game_is_waited_for() {
    let saved = save(
        app(scene("a", 1.0, json!({}), Some(&waiting(60)))),
        &at("24"),
        &never,
    );
    assert_eq!((&saved.outcome.note, &saved.outcome.error), (&None, &None));
    // A second of the game while the Timeline stood.
    assert_eq!(saved.outcome.pictures, 72);
    let lit = saved
        .pictures
        .iter()
        .position(|pixel| pixel[1] > 0)
        .unwrap();
    let click = saved.sound.iter().position(|level| *level > 0.01).unwrap();
    let late = lit as f64 / 24.0 - click as f64 / f64::from(SOUND_RATE);
    assert!((-0.001..1.0 / 24.0).contains(&late), "{late}");

    let saved = save(
        app(scene("a", 1.0, json!({}), Some(&waiting(100_000)))),
        &at("4"),
        &never,
    );
    let error = saved.outcome.error.unwrap();
    assert!(error.contains("has waited at 0.50 s"), "{error}");
    assert!(saved.outcome.pictures > 40, "what it showed is kept");
}

#[test]
fn what_the_game_does_can_end_the_range() {
    let script = |call: &str| {
        format!(
            "local ticks = 0\nreturn {{ on_update = function(o, props, dt, host)\n\
             ticks = ticks + 1\nif ticks == 31 then {call} end\nend }}"
        )
    };
    let cases = [
        ("host.quit()", "The game quit."),
        (
            "host.self:component(\"Timeline\"):stop()",
            "The game stopped the Timeline.",
        ),
        ("host.set_time_scale(0)", "waited at"),
    ];
    for (call, expected) in cases {
        let saved = save(
            app(scene("a", 1.0, json!({}), Some(&script(call)))),
            &at("24"),
            &never,
        );
        let said = saved
            .outcome
            .note
            .or(saved.outcome.error)
            .unwrap_or_default();
        assert!(said.contains(expected), "{call}: {said}");
        assert!(
            saved.outcome.pictures >= 12,
            "{call}: {}",
            saved.outcome.pictures
        );
    }
}

/// `app` with a build of two scenes, "a" which it starts in and "b".
fn build(first: ComponentScene, second: ComponentScene) -> (PlayerApp, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    for (folder, scene) in [(root.clone(), &first), (root.join("scenes/1"), &second)] {
        std::fs::create_dir_all(&folder).unwrap();
        scene.clone().save_new(folder.join("scene.json")).unwrap();
        let manifest = json!({
            "format": "rot-application", "version": 5, "title": "Test",
            "scene": "scene.json", "meshes": {}, "texture_roles": {},
            "tick_nanos": TICK.as_nanos() as u64,
        });
        std::fs::write(folder.join("app.json"), manifest.to_string()).unwrap();
    }
    let entry = |id: &str, manifest: &str| BuildScene {
        scene_id: id.into(),
        file: format!("{id}.scene.json"),
        manifest: manifest.into(),
    };
    let scenes = vec![entry("a", "app.json"), entry("b", "scenes/1/app.json")];
    let mut app = app(first);
    app.set_catalog(
        ResourceRoot::new(&root).unwrap(),
        SceneCatalog::new(scenes).unwrap(),
    );
    (app, temp)
}

/// The scene without its Audio Source's sound, which the build leaves out.
fn silent(id: &str, script: Option<&str>) -> ComponentScene {
    let mut scene = scene(id, 0.5, json!({"audio": []}), script);
    scene.objects.retain(|object| object.id != "clicker");
    scene
}

#[test]
fn a_scene_change_ends_the_range_with_the_last_picture_of_its_scene() {
    let script = "local ticks = 0\nreturn { on_update = function(o, props, dt, host)\n\
                  ticks = ticks + 1\nif ticks == 31 then host.load_scene(\"b.scene.json\") end\nend }";
    let (app, _temp) = build(silent("a", Some(script)), silent("b", None));
    let saved = save(app, &at("24"), &never);
    assert_eq!(
        saved.outcome.note.as_deref(),
        Some("The game loaded another scene.")
    );
    assert_eq!(saved.outcome.error, None);
    let shades: Vec<u8> = saved.pictures.iter().map(|pixel| pixel[0]).collect();
    assert!((12..=14).contains(&shades.len()), "{shades:?}");
    assert!(
        shades.is_sorted() && shades.last() < Some(&70),
        "{shades:?}"
    );
}

#[test]
fn another_scene_of_the_build_can_be_named() {
    let (app, _temp) = build(silent("a", None), silent("b", None));
    let options = SequenceOptions {
        scene: Some("b.scene.json".into()),
        ..at("24")
    };
    let saved = save(app, &options, &never);
    assert_eq!((saved.outcome.pictures, saved.outcome.error), (48, None));
    let (app, _temp) = build(silent("a", None), silent("b", None));
    let options = SequenceOptions {
        scene: Some("c.scene.json".into()),
        ..at("24")
    };
    let error = save(app, &options, &never).outcome.error.unwrap();
    assert!(error.contains("a.scene.json, b.scene.json"), "{error}");
}

#[test]
fn a_timeline_is_found_by_id_or_name() {
    let entry = |id: &str, name: &str| TimelineEntry {
        component_id: format!("{id}-timeline"),
        object_id: id.into(),
        object_name: name.into(),
    };
    let all = [
        entry("one", "Intro"),
        entry("two", "Door"),
        entry("three", "Door"),
    ];
    let find = |wanted| find_timeline(&all, wanted).map(|entry| entry.object_id);
    assert_eq!(find(Some("Intro")).unwrap(), "one");
    assert_eq!(find(Some("two")).unwrap(), "two");
    assert_eq!(find(Some("three-timeline")).unwrap(), "three");
    assert!(find(Some("Door")).unwrap_err().starts_with("More than one"));
    assert!(find(Some("Outro"))
        .unwrap_err()
        .contains("has no Timeline Outro"));
    assert!(find(None).unwrap_err().contains("more than one Timeline"));
    assert_eq!(find_timeline(&all[..1], None).unwrap().object_id, "one");
    assert!(find_timeline(&[], None).is_err());
}

/// What the graphics adapter saved, read back whole.
fn drawn(size: [u32; 2], options: &SequenceOptions) -> (Outcome, Vec<Vec<u8>>, Vec<f32>) {
    let folder = tempfile::tempdir().unwrap();
    let host = rot_app::HostOptions {
        tick_duration: TICK,
        ..Default::default()
    };
    let mut stage = OffscreenGame::new(app(scene("a", 0.5, json!({}), None)), host, size).unwrap();
    println!("adapter: {}", stage.adapter());
    let writer = SequenceWriter::new(folder.path(), size, false).unwrap();
    let outcome = run(&mut stage, options, writer, TICK, &never, &mut |_| {});
    assert_eq!((&outcome.note, &outcome.error), (&None, &None));
    let pictures = (0..outcome.pictures)
        .map(|index| {
            let bytes = std::fs::read(folder.path().join(picture_file(index))).unwrap();
            rot_assets::decode_png(&bytes).unwrap().mips[0]
                .bytes
                .clone()
        })
        .collect();
    let sound = read_wav(&folder.path().join(SOUND_FILE));
    (outcome, pictures, sound)
}

/// Run with `scripts/check.py --gpu`: a real adapter draws a flash in step
/// with its click, the same bytes twice, with one sample and with four.
#[test]
#[ignore = "needs a Vulkan adapter"]
fn render_sequence_probe() {
    let size = [96, 54];
    let bright = |picture: &[u8]| {
        let sum: u64 = picture
            .as_chunks::<4>()
            .0
            .iter()
            .map(|pixel| u64::from(pixel[0]))
            .sum();
        sum as f64 / (picture.len() / 4) as f64
    };
    for (rate, samples) in [("24", 1), ("60", 1), ("24", 4)] {
        let options = SequenceOptions {
            samples,
            to: Some(1.0),
            ..at(rate)
        };
        let (outcome, pictures, sound) = drawn(size, &options);
        let second = options.rate.per_second();
        assert_eq!(outcome.pictures as f64, second);
        let levels: Vec<f64> = pictures.iter().map(|picture| bright(picture)).collect();
        let lit = (0.5 * second) as usize;
        let (before, flash) = (levels[lit - 1], levels[lit]);
        assert!(flash > before + 30.0, "{rate} x{samples}: {levels:.0?}");
        let click = sound.iter().position(|level| *level > 0.01).unwrap();
        assert!(click.abs_diff(24_000) < 48, "{rate}: {click}");
        // The mover is drawn, and moves from one picture to the next.
        assert!(pictures[1] != pictures[2], "{rate} x{samples}");
        let again = drawn(size, &options);
        assert!(again.1 == pictures && again.2 == sound, "{rate} x{samples}");
    }
}

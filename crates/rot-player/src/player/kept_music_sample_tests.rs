//! The Kept Music sample (P5B-236): Music has Keep Across Scenes and plays a
//! looping tone; Next Scene loads the Second Room. The player's own output,
//! rendered into memory, keeps Music's voice through the change where it
//! was, and retires the Fan's, which stays behind.
use super::PlayerApp;
use rot_app::audio::{Output, OFFLINE_SAMPLE_RATE};
use rot_app::creation::{BuildScene, SceneCatalog};
use rot_app::ResourceRoot;
use rot_scene::component_scene::{ComponentScene, ScriptFile};
use rot_scene::game_ui::UiInput;
use serde_json::json;
use std::{fs, path::Path};

const DT: std::time::Duration = rot_behavior::DEFAULT_FIXED_TICK;
const MUSIC: &str = "music-audio_source";
const FAN: &str = "fan-audio_source";

fn example() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/kept-music")
}

fn scratch(prefix: &str) -> tempfile::TempDir {
    let tmp = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    fs::create_dir_all(&tmp).unwrap();
    tempfile::Builder::new()
        .prefix(prefix)
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap()
}

/// The sample's assets, and its two scenes with their scripts baked in.
fn sample() -> (rot_app::audio::Sounds, ComponentScene, ComponentScene) {
    let project = scratch("kept-music-");
    fs::create_dir(project.path().join("Assets")).unwrap();
    for entry in fs::read_dir(example().join("Assets")).unwrap() {
        let entry = entry.unwrap();
        fs::copy(
            entry.path(),
            project.path().join("Assets").join(entry.file_name()),
        )
        .unwrap();
    }
    let (assets, issues) = rot_assets::AssetStore::open_project(project.path()).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let bake = |file: &str| {
        let mut scene = ComponentScene::read_project_scene(&example().join(file)).unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        scene
    };
    (
        assets.sound_snapshots(),
        bake("first.scene.json"),
        bake("second.scene.json"),
    )
}

/// The two scenes laid out as a build lays them out, running, with the
/// player's own output rendering into memory. `windowed` prepares a load
/// on a thread, as the windowed player does.
fn start(
    first: ComponentScene,
    second: ComponentScene,
    sounds: &rot_app::audio::Sounds,
    windowed: bool,
) -> (rot_app::Runtime<PlayerApp>, tempfile::TempDir) {
    let temp = scratch("kept-music-build-");
    let root = temp.path().canonicalize().unwrap();
    let manifest = |title: &str| {
        serde_json::to_vec(&json!({
            "format": "rot-application", "version": 5, "title": title,
            "scene": "scene.json", "meshes": {}, "texture_roles": {},
            "tick_nanos": DT.as_nanos() as u64,
        }))
        .unwrap()
    };
    first.clone().save_new(root.join("scene.json")).unwrap();
    fs::write(root.join("app.json"), manifest("Kept Music")).unwrap();
    let second_dir = root.join("scenes/1");
    fs::create_dir_all(&second_dir).unwrap();
    second.save_new(second_dir.join("scene.json")).unwrap();
    fs::write(second_dir.join("app.json"), manifest("Second Room")).unwrap();
    // The package carries the sound beside each scene, as a build does.
    let catalog = SceneCatalog::new(vec![
        BuildScene {
            scene_id: "kept-music".into(),
            file: "first.scene.json".into(),
            manifest: "app.json".into(),
        },
        BuildScene {
            scene_id: "kept-music-second".into(),
            file: "second.scene.json".into(),
            manifest: "scenes/1/app.json".into(),
        },
    ])
    .unwrap();
    let mut app = PlayerApp::from_component_scene(
        "Kept Music".into(),
        Box::new(first),
        Default::default(),
        Default::default(),
        DT,
    )
    .unwrap();
    app.audio = Output::offline(Default::default());
    app.set_sounds(sounds.clone());
    app.set_catalog(ResourceRoot::new(&root).unwrap(), catalog);
    if windowed {
        app.prepare_start_on_worker();
    }
    let mut runtime = rot_app::Runtime::new(app, DT).unwrap();
    runtime.reset().unwrap();
    runtime.set_running(true);
    (runtime, temp)
}

/// Each source voice's place in its clip, and whether it is paused.
type Voices = std::collections::BTreeMap<String, (f64, bool)>;

/// What one run played: the samples, and after each tick the scene and
/// its voices.
#[derive(Default)]
struct Played {
    samples: Vec<f32>,
    ticks: Vec<(String, Voices)>,
}

/// Run `ticks` ticks, clicking Next Scene before tick `click_at`.
fn play(
    first: &ComponentScene,
    second: &ComponentScene,
    sounds: &rot_app::audio::Sounds,
    windowed: bool,
    click_at: Option<usize>,
    ticks: usize,
) -> Played {
    let (mut run, _temp) = start(first.clone(), second.clone(), sounds, windowed);
    let per_tick = (f64::from(OFFLINE_SAMPLE_RATE) * DT.as_secs_f64()) as usize;
    let mut played = Played::default();
    for tick in 1..=ticks {
        if click_at == Some(tick) {
            run.app_mut()
                .dispatch_game_ui(UiInput::Click("next".into()), Default::default())
                .unwrap();
        }
        run.step().unwrap();
        let app = run.app_mut();
        played.samples.extend(app.audio.render(per_tick));
        played
            .ticks
            .push((app.scene_id().to_owned(), app.audio.source_positions()));
        if windowed {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    played
}

fn music_at(played: &Played, tick: usize) -> f64 {
    played.ticks[tick - 1].1[MUSIC].0
}

#[test]
fn kept_music_sample_keeps_the_tone_playing_at_its_place_and_stops_the_fan() {
    let (sounds, first, second) = sample();
    let played = play(&first, &second, &sounds, false, Some(40), 60);
    let changed = played
        .ticks
        .iter()
        .position(|(scene, _)| scene == "kept-music-second")
        .expect("Next Scene loads the Second Room")
        + 1;
    assert_eq!(changed, 40, "the click's tick changes the scene");
    // Before the change both play; after it only Music, and it never left.
    let before = &played.ticks[changed - 2].1;
    assert!(
        before.contains_key(MUSIC) && before.contains_key(FAN),
        "{before:?}"
    );
    for (scene, voices) in &played.ticks[changed - 1..] {
        assert_eq!(scene, "kept-music-second");
        assert!(
            !voices.contains_key(FAN),
            "the Fan stayed behind: {voices:?}"
        );
        assert!(voices.contains_key(MUSIC), "{voices:?}");
    }
    // Music goes on where it was: one tick further at each tick, looping
    // its one-second tone, never back to the start.
    let tick = DT.as_secs_f64();
    for at in changed - 3..60 {
        let step = (music_at(&played, at + 1) - music_at(&played, at)).rem_euclid(1.0);
        assert!((step - tick).abs() < 1e-3, "tick {at}: moved {step}");
    }
    assert!(
        music_at(&played, changed) > 0.5,
        "{}",
        music_at(&played, changed)
    );
    // The same twice, sample for sample.
    let again = play(&first, &second, &sounds, false, Some(40), 60);
    assert!(played
        .samples
        .iter()
        .zip(&again.samples)
        .all(|(a, b)| a.to_bits() == b.to_bits()));
}

#[test]
fn kept_tone_renders_without_a_gap_or_a_restart_across_the_change() {
    // Without the Fan, the change must not be heard at all: the samples
    // match a run that never leaves the First Room.
    let (sounds, mut first, second) = sample();
    first.objects.retain(|object| object.id != "fan");
    let changed = play(&first, &second, &sounds, false, Some(40), 60);
    let stayed = play(&first, &second, &sounds, false, None, 60);
    assert_eq!(changed.ticks[59].0, "kept-music-second");
    assert_eq!(stayed.ticks[59].0, "kept-music");
    let per_tick = changed.samples.len() / 60;
    let worst = changed
        .samples
        .iter()
        .zip(&stayed.samples)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(worst < 1e-6, "the change is heard: {worst}");
    // No silent tick around the change.
    for tick in 30..60 {
        let block = &changed.samples[tick * per_tick..(tick + 1) * per_tick];
        let peak = block.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        assert!(peak > 0.05, "tick {}: peak {peak}", tick + 1);
    }
}

#[test]
fn kept_tone_plays_on_while_an_async_load_prepares_the_next_scene() {
    let (sounds, mut first, second) = sample();
    for file in first.script_files.values_mut() {
        file.text = file
            .text
            .replace("host.load_scene(", "host.load_scene_async(");
    }
    assert!(first
        .script_files
        .values()
        .any(|file| file.text.contains("load_scene_async")));
    let played = play(&first, &second, &sounds, true, Some(20), 200);
    let changed = played
        .ticks
        .iter()
        .position(|(scene, _)| scene == "kept-music-second")
        .expect("the async load finishes")
        + 1;
    assert!(changed > 20, "{changed}");
    // Music's voice is there at every tick, during the load and after it,
    // and goes on from where it was.
    for at in 19..200 {
        let step = (music_at(&played, at + 1) - music_at(&played, at)).rem_euclid(1.0);
        assert!(
            (step - DT.as_secs_f64()).abs() < 1e-3,
            "tick {at}: moved {step}"
        );
    }
    assert!(!played.ticks[199].1.contains_key(FAN));
}

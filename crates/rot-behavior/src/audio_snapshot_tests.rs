//! Mixer snapshots as scripts use them: `host.audio.set_snapshot` fades
//! each bus to the snapshot's volume, a later bus change wins for its bus,
//! a save keeps the targets, and an unknown name lists the names.
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime, SceneSession};
use rot_scene::audio_mixer::{AudioBus, AudioMixerSettings, AudioSnapshot};
use rot_scene::component_scene::ComponentScene;
use rot_support::save_data::SaveStore;

/// A script that runs `body` every tick with `f` as the frame number and
/// logs `name level` lines through `say`.
fn scene(body: &str) -> ComponentScene {
    let mut scene = empty_component_scene("snapshots");
    scene.objects.push(simple_object("room", None));
    let source = format!(
        r#"
        local function say(h, label, bus)
            h.log(string.format("%s %.4f", label, h.audio.bus_volume(bus)))
        end
        return {{
            on_update = function(_, _, _, h)
                local f = h.frame()
                {body}
            end,
        }}
        "#
    );
    attach_file_script(
        &mut scene,
        "room",
        "mix",
        "mix",
        "Assets/mix.lua",
        &source,
        Default::default(),
    );
    scene
}

/// The default buses and Voice, with Calm (Music 0.2, SFX 0.5, and a bus
/// since removed) and Busy (Music 1, SFX 1). Voice was added after both.
fn settings() -> AudioMixerSettings {
    let mut settings = AudioMixerSettings::default();
    settings.buses.push(AudioBus::new("voice", "Voice"));
    settings.buses.last_mut().unwrap().volume = 0.8;
    settings.snapshots = vec![
        AudioSnapshot {
            name: "Calm".into(),
            volumes: [
                ("master".into(), 1.0),
                ("music".into(), 0.2),
                ("sfx".into(), 0.5),
                ("removed".into(), 0.1),
            ]
            .into(),
            effects: Default::default(),
        },
        AudioSnapshot {
            name: "Busy".into(),
            volumes: [("music".into(), 1.0), ("sfx".into(), 1.0)].into(),
            effects: Default::default(),
        },
    ];
    settings.validate().unwrap();
    settings
}

fn start(body: &str, store: Option<SaveStore>) -> (Engine, Runtime) {
    let mut session =
        SceneSession::new(Vec::new(), "snapshots".into()).with_audio_settings(settings());
    if let Some(store) = store {
        session = session.with_save_store(store);
    }
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine
        .reset_component_with_session(&scene(body), 0, false, session)
        .unwrap();
    (engine, runtime)
}

fn run(body: &str, ticks: u64) -> (Runtime, Vec<String>) {
    let (mut engine, mut runtime) = start(body, None);
    let mut logs = Vec::new();
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        logs.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
    }
    (runtime, logs)
}

fn value(logs: &[String], label: &str) -> f32 {
    logs.iter()
        .find_map(|line| line.strip_prefix(&format!("{label} ")))
        .unwrap_or_else(|| panic!("{label} in {logs:?}"))
        .parse()
        .unwrap()
}

fn volume(runtime: &Runtime, id: &str) -> f32 {
    let mixer = runtime.audio_mixer();
    mixer
        .settings
        .buses
        .iter()
        .find(|bus| bus.id == id)
        .unwrap()
        .volume
}

#[test]
fn a_fade_to_a_snapshot_moves_every_bus_it_names_and_leaves_newer_buses_alone() {
    let (runtime, logs) = run(
        r#"
        if f == 1 then h.audio.set_snapshot("Calm", 1) end
        if f == 31 then say(h, "music", "Music"); say(h, "sfx", "SFX") end
        if f == 80 then say(h, "end", "Music"); say(h, "voice", "Voice") end
        "#,
        80,
    );
    eprintln!(
        "snapshot fade half way: music {}, sfx {}",
        value(&logs, "music"),
        value(&logs, "sfx")
    );
    // Half way through the second, each bus is half way to its volume.
    assert!((value(&logs, "music") - 0.6).abs() < 0.02, "{logs:?}");
    assert!((value(&logs, "sfx") - 0.75).abs() < 0.02, "{logs:?}");
    assert!((value(&logs, "end") - 0.2).abs() < 1e-6);
    // Voice came after the snapshot: it keeps its own volume.
    assert!((value(&logs, "voice") - 0.8).abs() < 1e-6);
    assert!(runtime.audio_mixer().fades.is_empty());
    // The removed bus it names is passed over, not added.
    assert!(!runtime
        .audio_mixer()
        .settings
        .buses
        .iter()
        .any(|bus| bus.id == "removed"));
}

#[test]
fn a_later_bus_change_wins_for_that_bus_mid_fade() {
    let (runtime, logs) = run(
        r#"
        if f == 1 then h.audio.set_snapshot("Calm", 1) end
        if f == 10 then h.audio.set_bus_volume("SFX", 0.9) end
        if f == 20 then h.audio.fade_bus("Music", 0.7, 0.25) end
        if f == 80 then say(h, "music", "Music"); say(h, "sfx", "SFX") end
        "#,
        80,
    );
    assert!((value(&logs, "sfx") - 0.9).abs() < 1e-6, "{logs:?}");
    assert!((value(&logs, "music") - 0.7).abs() < 1e-6, "{logs:?}");
    assert!(runtime.audio_mixer().fades.is_empty());
    // In the same callback, the later call wins too.
    let (_, logs) = run(
        r#"
        if f == 1 then h.audio.set_snapshot("Calm", 0); h.audio.set_bus_volume("Music", 0.4) end
        if f == 2 then say(h, "music", "Music"); say(h, "sfx", "SFX") end
        if f == 3 then h.audio.set_bus_volume("Music", 0.3); h.audio.set_snapshot("Busy", 0) end
        if f == 4 then say(h, "again", "Music") end
        "#,
        4,
    );
    assert_eq!(value(&logs, "music"), 0.4);
    assert_eq!(value(&logs, "sfx"), 0.5);
    assert_eq!(value(&logs, "again"), 1.0);
}

#[test]
fn a_save_made_mid_fade_keeps_the_snapshot_and_a_new_session_starts_there() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Snapshots").unwrap();
    let (mut engine, mut runtime) = start(
        r#"if f == 1 then h.audio.set_snapshot("Calm", 2) end"#,
        Some(store.clone()),
    );
    for _ in 0..30 {
        engine.step(&mut runtime).unwrap();
    }
    let mixer = runtime.audio_mixer();
    assert!(mixer.fades.contains_key("music") && mixer.fades.contains_key("sfx"));
    assert!(mixer.level("music") > 0.2 && mixer.level("music") < 1.0);
    runtime.flush_saves();
    let saved = store.load("default").unwrap().data["rot.settings"].clone();
    assert_eq!(saved["volumes"]["music"].as_f64().unwrap() as f32, 0.2);
    assert_eq!(saved["volumes"]["sfx"].as_f64().unwrap() as f32, 0.5);
    assert!(saved["volumes"].get("voice").is_none(), "{saved}");

    // The next session starts at the snapshot's volumes.
    let (mut engine, mut runtime) = start("", Some(store));
    engine.step(&mut runtime).unwrap();
    assert_eq!(volume(&runtime, "music"), 0.2);
    assert_eq!(volume(&runtime, "sfx"), 0.5);
    assert_eq!(volume(&runtime, "voice"), 0.8);
}

#[test]
fn an_unknown_snapshot_or_fade_time_is_an_error_that_stages_nothing() {
    for (call, message) in [
        (
            r#"h.audio.set_snapshot("Combat", 1)"#,
            r#"Unknown audio snapshot "Combat"; the snapshots are "Calm", "Busy""#,
        ),
        (
            r#"h.audio.set_snapshot("Calm", -1)"#,
            "fade seconds must be between 0 and 600",
        ),
        (
            r#"h.audio.set_snapshot("Calm", 601)"#,
            "fade seconds must be between 0 and 600",
        ),
    ] {
        let (mut engine, mut runtime) = start(&format!("if f == 1 then {call} end"), None);
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        assert_eq!(volume(&runtime, "music"), 1.0);
    }
}

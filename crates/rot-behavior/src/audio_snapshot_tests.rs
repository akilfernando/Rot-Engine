//! Mixer snapshots as scripts use them: `host.audio.set_snapshot` fades
//! each bus to the snapshot's volume, a later bus change wins for its bus,
//! a save keeps the targets, and an unknown name lists the names. The effects
//! a snapshot holds move with the volumes.
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime, SceneSession};
use rot_scene::audio_mixer::{
    AudioBus, AudioMixerSettings, AudioSnapshot, BusCompressor, BusEffects, BusEq,
};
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
    start_with(settings(), body, store)
}

fn start_with(
    settings: AudioMixerSettings,
    body: &str,
    store: Option<SaveStore>,
) -> (Engine, Runtime) {
    let mut session =
        SceneSession::new(Vec::new(), "snapshots".into()).with_audio_settings(settings);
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

/// What Muffled gives Music.
fn muffled() -> BusEffects {
    BusEffects {
        low_pass_hz: Some(200.0),
        reverb: 0.4,
        echo: 0.5,
        echo_ms: 100.0,
        eq: Some(BusEq {
            high_db: -12.0,
            ..BusEq::default()
        }),
        ..BusEffects::default()
    }
}

/// [`settings`] with Muffled (Music and UI filtered, Master compressed, and
/// a bus since removed) and Clear, which takes Music's effects off again.
fn effect_settings() -> AudioMixerSettings {
    let mut settings = settings();
    let low_pass = BusEffects {
        low_pass_hz: Some(200.0),
        ..BusEffects::default()
    };
    let compressed = BusEffects {
        compressor: Some(BusCompressor::default()),
        ..BusEffects::default()
    };
    settings.snapshots.push(AudioSnapshot {
        name: "Muffled".into(),
        volumes: [("music".into(), 0.5), ("removed".into(), 0.5)].into(),
        effects: [
            ("master".into(), compressed),
            ("music".into(), muffled()),
            ("ui".into(), low_pass),
            ("removed".into(), low_pass),
        ]
        .into(),
    });
    settings.snapshots.push(AudioSnapshot {
        name: "Clear".into(),
        volumes: [("music".into(), 1.0)].into(),
        effects: [("music".into(), BusEffects::default())].into(),
    });
    settings.validate().unwrap();
    settings
}

/// [`effect_settings`] in play for `ticks` ticks of `body`, and the script's
/// logs.
fn play(body: &str, ticks: u64) -> (Engine, Runtime, Vec<String>) {
    let (mut engine, mut runtime) = start_with(effect_settings(), body, None);
    let logs = steps(&mut engine, &mut runtime, ticks);
    (engine, runtime, logs)
}

fn steps(engine: &mut Engine, runtime: &mut Runtime, ticks: u64) -> Vec<String> {
    let mut logs = Vec::new();
    for _ in 0..ticks {
        engine.step(runtime).unwrap();
        logs.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
    }
    logs
}

fn low_pass(runtime: &Runtime, id: &str) -> Option<f32> {
    runtime.audio_mixer().effects(id).low_pass_hz
}

/// Whether two values are within 3 percent, a tick or two of a move.
fn close(a: f32, b: f32) -> bool {
    (a / b - 1.0).abs() < 0.03
}

#[test]
fn a_snapshot_moves_effects_with_the_volumes_and_ends_at_exactly_what_it_holds() {
    let body = r#"
        if f == 1 then h.audio.set_snapshot("Muffled", 2) end
        if f == 62 then
            h.log(string.format("pass %.4f", h.audio.bus_low_pass("Music")))
            h.log(string.format("reverb %.4f", h.audio.bus_reverb("Music")))
            h.log(string.format("echo %.4f", h.audio.bus_echo("Music")))
            h.log(string.format("time %.4f", h.audio.bus_echo_time("Music")))
            h.log(string.format("high %.4f", h.audio.bus_eq("Music").high_db))
            h.log(string.format("ratio %.4f", h.audio.bus_compressor("Master").ratio))
            say(h, "music", "Music")
        end
        if f == 200 then h.audio.set_snapshot("Clear", 2) end
    "#;
    let (mut engine, mut runtime, _) = play(body, 1);
    // The move begins where the bus was: open filters, nothing heard yet.
    let first = runtime.audio_mixer().effects("music");
    assert!(first.low_pass_hz.unwrap() > 19_000.0, "{first:?}");
    assert!(first.reverb < 0.01 && first.echo < 0.01, "{first:?}");
    assert_eq!(first.echo_ms, 100.0, "the echo time changes at the start");
    // Every tick is lower than the last.
    let mut last = first.low_pass_hz.unwrap();
    let mut logs = Vec::new();
    for _ in 1..110 {
        logs.extend(steps(&mut engine, &mut runtime, 1));
        let now = low_pass(&runtime, "music").unwrap();
        assert!(now < last, "{last} to {now}");
        last = now;
    }
    // Half way in ratio from 20,000 to 200 Hz is 2,000 Hz.
    assert!(close(value(&logs, "pass"), 2_000.0), "{logs:?}");
    assert!(close(value(&logs, "reverb"), 0.2), "{logs:?}");
    assert!(close(value(&logs, "echo"), 0.25), "{logs:?}");
    assert_eq!(value(&logs, "time"), 100.0);
    assert!(close(value(&logs, "high"), -6.0), "{logs:?}");
    assert!(close(value(&logs, "ratio"), 2.5), "{logs:?}");
    assert!(close(value(&logs, "music"), 0.75), "{logs:?}");

    steps(&mut engine, &mut runtime, 30);
    let mixer = runtime.audio_mixer();
    assert!(mixer.effect_fades.is_empty() && mixer.fades.is_empty());
    assert_eq!(mixer.effects("music"), muffled());
    assert_eq!(
        mixer.effects("master").compressor,
        Some(BusCompressor::default())
    );
    // A bus the snapshot does not name, and one since removed.
    assert_eq!(mixer.effects("voice"), BusEffects::default());
    assert!(!mixer.settings.buses.iter().any(|bus| bus.id == "removed"));

    // Back again: half way at 2,000 Hz, and no filter left at the end.
    steps(&mut engine, &mut runtime, 120);
    let back = low_pass(&runtime, "music").unwrap();
    assert!(close(back, 2_000.0), "{back}");
    steps(&mut engine, &mut runtime, 70);
    let mixer = runtime.audio_mixer();
    assert_eq!(mixer.effects("music"), BusEffects::default());
    assert!(mixer.effect_fades.is_empty());
}

#[test]
fn a_second_snapshot_midway_starts_from_what_is_reached() {
    let (mut engine, mut runtime, _) = play(
        r#"
        if f == 1 then h.audio.set_snapshot("Muffled", 2) end
        if f == 61 then h.audio.set_snapshot("Clear", 2) end
        "#,
        60,
    );
    let before = runtime.audio_mixer().effects("music");
    steps(&mut engine, &mut runtime, 1);
    let turned = runtime.audio_mixer().effects("music");
    let (a, b) = (before.low_pass_hz.unwrap(), turned.low_pass_hz.unwrap());
    // No jump: one tick of the move is under 4 percent.
    assert!((b / a - 1.0).abs() < 0.05, "{a} to {b}");
    assert!((before.reverb - turned.reverb).abs() < 0.01);
    steps(&mut engine, &mut runtime, 60);
    // Half way in ratio from there to 20,000 Hz.
    let half = low_pass(&runtime, "music").unwrap();
    assert!(
        half > b && close(half, (b * 20_000.0).sqrt()),
        "{b}, {half}"
    );
    // A snapshot of volumes only leaves the effects as they are, moving.
    let (_, runtime, _) = play(
        r#"
        if f == 1 then h.audio.set_snapshot("Muffled", 2) end
        if f == 30 then h.audio.set_snapshot("Busy", 0) end
        "#,
        130,
    );
    assert_eq!(volume(&runtime, "music"), 1.0);
    assert_eq!(runtime.audio_mixer().effects("music"), muffled());
}

#[test]
fn a_bus_call_midway_takes_over_that_effect_alone() {
    // 200 Hz is also where the snapshot ends: it still jumps there and stays.
    for hz in ["200", "900", "nil"] {
        let (mut engine, mut runtime, _) = play(
            &format!(
                r#"
                if f == 1 then h.audio.set_snapshot("Muffled", 2) end
                if f == 31 then
                    h.audio.set_bus_low_pass("Music", {hz})
                    h.audio.set_bus_eq("Music", {{ low_db = 3 }})
                end
                "#
            ),
            31,
        );
        let set = hz.parse().ok();
        let taken = runtime.audio_mixer().effects("music");
        // The fields left out of a change keep the values reached, not the
        // snapshot's -12 dB.
        let eq = taken.eq.unwrap();
        assert_eq!(eq.low_db, 3.0);
        assert!(eq.high_db < -2.0 && eq.high_db > -4.0, "{eq:?}");
        steps(&mut engine, &mut runtime, 31);
        let later = runtime.audio_mixer().effects("music");
        assert_eq!((taken.low_pass_hz, later.low_pass_hz), (set, set));
        assert_eq!(later.eq, taken.eq);
        // The others go on, and so does the volume.
        assert!(later.reverb > taken.reverb && later.reverb < 0.4);
        assert!(later.echo > taken.echo);
        assert!(runtime.audio_mixer().fades.contains_key("music"));
        steps(&mut engine, &mut runtime, 70);
        let mixer = runtime.audio_mixer();
        assert!(mixer.effect_fades.is_empty());
        assert_eq!(
            mixer.effects("music"),
            BusEffects {
                low_pass_hz: set,
                eq: taken.eq,
                ..muffled()
            }
        );
    }
}

#[test]
fn a_filter_blends_in_with_a_snapshot_and_a_bus_call_sets_it_whole() {
    let low = |runtime: &Runtime| runtime.audio_mixer().filters("music")[0];
    let (mut engine, mut runtime, _) = play(
        r#"
        if f == 1 then h.audio.set_snapshot("Muffled", 2) end
        if f == 11 then h.audio.set_snapshot("Clear", 2) end
        if f == 21 then h.audio.set_snapshot("Muffled", 2) end
        if f == 25 then h.audio.set_bus_low_pass("Music", 900) end
        if f == 28 then h.audio.set_bus_low_pass("Music", nil) end
        "#,
        1,
    );
    // Each tick moves it a little, also as it turns round: 6.6 octaves in
    // 2 seconds are 0.055 of the blend a tick.
    let mut last = low(&runtime).wet;
    assert!(last < 0.06, "{last}");
    let mut most = last;
    for tick in 2..=24 {
        steps(&mut engine, &mut runtime, 1);
        let now = low(&runtime);
        assert!(now.moving, "tick {tick}");
        assert!(
            (now.wet - last).abs() < 0.06,
            "tick {tick}: {last} to {now:?}"
        );
        last = now.wet;
        most = most.max(last);
    }
    assert!(most > 0.4 && most < 0.7, "{most}");
    // A plain call is all on or all off, and no longer the snapshot's, while
    // the other effects go on.
    for wet in [1.0, 0.0] {
        steps(&mut engine, &mut runtime, 3);
        let set = low(&runtime);
        assert_eq!((set.wet, set.moving), (wet, false));
        assert!(runtime.audio_mixer().effect_fades.contains_key("music"));
    }
}

#[test]
fn zero_seconds_sets_the_effects_at_once_and_the_later_call_in_a_tick_wins() {
    let (mut engine, mut runtime, _) = play(
        r#"
        if f == 1 then h.audio.set_snapshot("Muffled", 0) end
        if f == 2 then
            h.audio.set_bus_low_pass("Music", 900)
            h.audio.set_snapshot("Muffled", 0)
        end
        if f == 3 then
            h.audio.set_snapshot("Muffled", 0)
            h.audio.set_bus_low_pass("Music", 900)
            h.audio.set_bus_eq("Music", { low_db = 3 })
        end
        if f == 4 then h.audio.set_snapshot("Clear", 2) end
        if f == 30 then h.audio.set_snapshot("Muffled", 0) end
        "#,
        1,
    );
    assert!(runtime.audio_mixer().effect_fades.is_empty());
    assert_eq!(runtime.audio_mixer().effects("music"), muffled());
    steps(&mut engine, &mut runtime, 1);
    assert_eq!(runtime.audio_mixer().effects("music"), muffled());
    steps(&mut engine, &mut runtime, 1);
    let mixed = runtime.audio_mixer().effects("music");
    assert_eq!(mixed.low_pass_hz, Some(900.0));
    // The partial change starts from the snapshot set just before it.
    assert_eq!(
        mixed.eq.map(|eq| (eq.low_db, eq.high_db)),
        Some((3.0, -12.0))
    );
    steps(&mut engine, &mut runtime, 26);
    assert!(runtime.audio_mixer().effect_fades.contains_key("music"));
    // Zero seconds also ends a move.
    steps(&mut engine, &mut runtime, 1);
    assert!(runtime.audio_mixer().effect_fades.is_empty());
    assert_eq!(runtime.audio_mixer().effects("music"), muffled());
}

#[test]
fn a_pause_holds_a_move_of_effects_on_every_bus_but_ui_and_master() {
    let (mut engine, mut runtime, _) = play(
        r#"
        if f == 1 then h.audio.set_snapshot("Muffled", 2) end
        if f == 30 then h.audio.set_paused(true) end
        if f == 90 then h.audio.set_paused(false) end
        "#,
        31,
    );
    let held = runtime.audio_mixer().effects("music");
    let ui = low_pass(&runtime, "ui").unwrap();
    let master = runtime.audio_mixer().effects("master");
    steps(&mut engine, &mut runtime, 50);
    let mixer = runtime.audio_mixer();
    assert_eq!(mixer.effects("music"), held);
    assert!(low_pass(&runtime, "ui").unwrap() < ui / 2.0);
    assert!(mixer.effects("master").compressor.unwrap().ratio > master.compressor.unwrap().ratio);
    // Then it goes on from there to the end.
    steps(&mut engine, &mut runtime, 20);
    assert!(low_pass(&runtime, "music") < held.low_pass_hz);
    steps(&mut engine, &mut runtime, 100);
    assert_eq!(runtime.audio_mixer().effects("music"), muffled());
}

#[test]
fn a_scene_change_midway_carries_the_move_on_and_a_new_session_starts_from_the_project() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Effects").unwrap();
    let body = r#"if f == 1 then h.audio.set_snapshot("Muffled", 2) end"#;
    let (mut engine, mut runtime) = start_with(effect_settings(), body, Some(store.clone()));
    steps(&mut engine, &mut runtime, 60);
    let reached = runtime.audio_mixer().effects("music");
    let carried = runtime.scene_session_for("next.scene.json".into());
    let mut next_engine = Engine::new(Limits::default()).unwrap();
    let mut next = next_engine
        .reset_component_with_session(&scene(""), 0, false, carried)
        .unwrap();
    assert_eq!(next.audio_mixer().effects("music"), reached);
    steps(&mut next_engine, &mut next, 30);
    assert!(low_pass(&next, "music") < reached.low_pass_hz);
    steps(&mut next_engine, &mut next, 60);
    assert_eq!(next.audio_mixer().effects("music"), muffled());

    // The volume is the player's setting, as before; the effects are not.
    runtime.flush_saves();
    let (mut engine, mut runtime) = start_with(effect_settings(), "", Some(store));
    steps(&mut engine, &mut runtime, 1);
    assert_eq!(volume(&runtime, "music"), 0.5);
    assert_eq!(
        runtime.audio_mixer().effects("music"),
        BusEffects::default()
    );
    assert!(runtime.audio_mixer().effect_fades.is_empty());
}

#[test]
fn a_tick_that_fails_after_a_snapshot_moves_nothing() {
    let (mut engine, mut runtime) = start_with(
        effect_settings(),
        r#"if f == 1 then h.audio.set_snapshot("Muffled", 2); error("stop") end"#,
        None,
    );
    engine.step(&mut runtime).unwrap_err();
    let mixer = runtime.audio_mixer();
    assert!(mixer.effect_fades.is_empty());
    assert_eq!(mixer.settings, effect_settings());
}

#[test]
fn a_script_reads_the_snapshot_names_and_the_last_one_it_switched_to() {
    let read = r#"
        h.log(f .. " " .. table.concat(h.audio.snapshots(), ",")
            .. " " .. tostring(h.audio.snapshot()))
    "#;
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Names").unwrap();
    let body = format!(
        r#"
        if f == 2 then h.audio.set_snapshot("Muffled", 1) end
        if f == 3 then h.audio.set_bus_volume("Music", 0.9) end
        if f == 4 then h.audio.set_snapshot("Busy", 0); h.audio.set_snapshot("Clear", 0) end
        {read}
        "#
    );
    let (mut engine, mut runtime) = start_with(effect_settings(), &body, Some(store.clone()));
    let logs = steps(&mut engine, &mut runtime, 5);
    let names = "Calm,Busy,Muffled,Clear";
    // Committed after the tick, as every mixer change; one bus set on its
    // own does not clear it, and the later of two calls counts.
    assert_eq!(
        logs,
        ["nil", "nil", "Muffled", "Muffled", "Clear"]
            .iter()
            .enumerate()
            .map(|(tick, last)| format!("{} {names} {last}", tick + 1))
            .collect::<Vec<_>>()
    );
    // It goes with the player to the next scene.
    let carried = runtime.scene_session_for("next.scene.json".into());
    let mut next_engine = Engine::new(Limits::default()).unwrap();
    let mut next = next_engine
        .reset_component_with_session(&scene(read), 0, false, carried)
        .unwrap();
    let logs = steps(&mut next_engine, &mut next, 1);
    assert!(logs[0].ends_with(&format!("{names} Clear")), "{logs:?}");
    // A new session has switched to none, whatever was saved.
    runtime.flush_saves();
    let (mut engine, mut runtime) = start_with(effect_settings(), read, Some(store));
    assert_eq!(
        steps(&mut engine, &mut runtime, 1),
        [format!("1 {names} nil")]
    );
    // A project without snapshots gives an empty list.
    let (mut engine, mut runtime) = start_with(
        AudioMixerSettings::default(),
        "h.log(#h.audio.snapshots() .. tostring(h.audio.snapshot()))",
        None,
    );
    assert_eq!(steps(&mut engine, &mut runtime, 1), ["0nil"]);
}

#[test]
fn a_snapshot_that_changes_nothing_is_still_the_last_one() {
    // Every volume and effect is there already.
    let (mut engine, mut runtime, _) = play(
        r#"
        if f == 1 then h.audio.set_snapshot("Clear", 0) end
        if f == 2 then h.audio.set_snapshot("Busy", 0); error("stop") end
        "#,
        1,
    );
    assert_eq!(runtime.audio_mixer().snapshot.as_deref(), Some("Clear"));
    // A tick that fails switches to nothing.
    engine.step(&mut runtime).unwrap_err();
    assert_eq!(runtime.audio_mixer().snapshot.as_deref(), Some("Clear"));
}

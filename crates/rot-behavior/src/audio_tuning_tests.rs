//! Scripts setting and reading a bus's equaliser, compressor and reverb and
//! echo tuning.
use crate::audio_filter_tests::scene_with;
use crate::{Engine, Limits, Runtime};
use rot_scene::audio_mixer::{AudioBus, BusCompressor, BusEq};

fn bus(runtime: &Runtime, id: &str) -> AudioBus {
    runtime
        .audio_mixer()
        .settings
        .buses
        .iter()
        .find(|entry| entry.id == id)
        .unwrap()
        .clone()
}

#[test]
fn a_script_sets_and_reads_reverb_and_echo_tuning() {
    let scene = scene_with(
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local a = host.audio
        if ticks == 1 then
            assert(a.bus_reverb_size("SFX") == 0.5)
            assert(math.abs(a.bus_reverb_damping("SFX") - 0.1) < 1e-6)
            assert(a.bus_echo_time("SFX") == 330)
            assert(a.bus_echo_feedback("SFX") == -7)
            a.set_bus_reverb_size("SFX", 0.75)
            a.set_bus_reverb_damping("SFX", 0.5)
            a.set_bus_echo_time("SFX", 120)
            a.set_bus_echo_feedback("SFX", -3)
            assert(a.bus_reverb_size("SFX") == 0.5, "committed after the tick")
        elseif ticks == 2 then
            assert(a.bus_reverb_size("SFX") == 0.75)
            assert(a.bus_reverb_damping("SFX") == 0.5)
            assert(a.bus_echo_time("SFX") == 120)
            assert(a.bus_echo_feedback("SFX") == -3)
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let sfx = bus(&runtime, "sfx");
    assert_eq!(
        [
            sfx.reverb_size,
            sfx.reverb_damping,
            sfx.echo_ms,
            sfx.echo_feedback_db
        ],
        [0.75, 0.5, 120.0, -3.0]
    );
    assert_eq!(bus(&runtime, "music"), AudioBus::new("music", "Music"));
    engine.step(&mut runtime).unwrap();
}

#[test]
fn a_script_sets_reads_and_clears_an_equaliser_and_a_compressor() {
    let scene = scene_with(
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local a = host.audio
        if ticks == 1 then
            assert(a.bus_eq("Music") == nil and a.bus_compressor("Master") == nil)
            -- Two partial changes in one tick add up.
            a.set_bus_eq("Music", { low_db = -6 })
            a.set_bus_eq("Music", { mid_hz = 800, mid_octaves = 2 })
            a.set_bus_compressor("Master", { threshold_db = -24, ratio = 3 })
            assert(a.bus_eq("Music") == nil, "committed after the tick")
        elseif ticks == 2 then
            local eq = a.bus_eq("Music")
            assert(eq.low_db == -6 and eq.mid_hz == 800 and eq.mid_octaves == 2)
            assert(eq.low_hz == 200 and eq.high_hz == 5000 and eq.high_db == 0)
            local c = a.bus_compressor("Master")
            assert(c.threshold_db == -24 and c.ratio == 3 and c.attack_ms == 10)
            assert(c.release_ms == 150 and c.makeup_db == 0)
            a.set_bus_compressor("Master", { makeup_db = 4 })
        elseif ticks == 3 then
            assert(a.bus_compressor("Master").threshold_db == -24, "kept")
            assert(a.bus_compressor("Master").makeup_db == 4)
            a.set_bus_eq("Music", nil)
            a.set_bus_compressor("Master", nil)
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        bus(&runtime, "music").eq,
        Some(BusEq {
            low_db: -6.0,
            mid_hz: 800.0,
            mid_octaves: 2.0,
            ..BusEq::default()
        })
    );
    assert_eq!(
        bus(&runtime, "master").compressor,
        Some(BusCompressor {
            threshold_db: -24.0,
            ratio: 3.0,
            ..BusCompressor::default()
        })
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        bus(&runtime, "master").compressor.map(|c| c.makeup_db),
        Some(4.0)
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        (
            bus(&runtime, "music").eq,
            bus(&runtime, "master").compressor
        ),
        (None, None)
    );
}

#[test]
fn bad_tuning_requests_fail_and_a_failed_tick_changes_nothing() {
    for (call, reason) in [
        (
            "host.audio.set_bus_reverb_size('SFX', 1.5)",
            "between 0 and 1",
        ),
        (
            "host.audio.set_bus_reverb_damping('SFX', -0.1)",
            "between 0 and 1",
        ),
        (
            "host.audio.set_bus_echo_time('SFX', 10)",
            "between 20 and 1000 ms",
        ),
        (
            "host.audio.set_bus_echo_time('SFX', 0 / 0)",
            "between 20 and 1000",
        ),
        (
            "host.audio.set_bus_echo_feedback('SFX', 0)",
            "between -40 and -1 dB",
        ),
        (
            "host.audio.set_bus_echo_time('SFX', 'slow')",
            "must be a number",
        ),
        (
            "host.audio.set_bus_reverb_size('Master', 0.8)",
            "Master cannot have reverb",
        ),
        (
            "host.audio.set_bus_echo_feedback('Master', -3)",
            "Master cannot have an echo",
        ),
        (
            "host.audio.set_bus_eq('Music', { low_db = 30 })",
            "EQ low gain must be",
        ),
        (
            "host.audio.set_bus_eq('Music', { mid_octaves = 0 })",
            "EQ mid width",
        ),
        (
            "host.audio.set_bus_eq('Music', { bass = 3 })",
            "Unknown EQ field",
        ),
        (
            "host.audio.set_bus_eq('Music', { low_db = 'loud' })",
            "must be a number",
        ),
        ("host.audio.set_bus_eq('Music', 3)", "a table or nil"),
        (
            "host.audio.set_bus_compressor('Music', { ratio = 0.5 })",
            "compressor ratio",
        ),
        (
            "host.audio.set_bus_compressor('Music', { knee = 1 })",
            "Unknown compressor field",
        ),
        ("host.audio.bus_eq('Drums')", "Unknown audio bus"),
        (
            "host.audio.set_bus_eq('Music', { low_db = -6 }) \
             host.audio.set_bus_compressor('Music', {}) \
             host.audio.set_bus_echo_time('SFX', 100) error('later')",
            "later",
        ),
    ] {
        let scene = scene_with(&format!(
            "return {{ on_update = function(o, props, dt, host) {call} end }}"
        ));
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(reason), "{call}: {}", error.message);
        for (id, name) in [("master", "Master"), ("music", "Music"), ("sfx", "SFX")] {
            assert_eq!(bus(&runtime, id), AudioBus::new(id, name), "{call}");
        }
    }
}

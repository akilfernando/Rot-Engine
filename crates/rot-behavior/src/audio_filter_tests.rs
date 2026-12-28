//! Scripts setting a low-pass filter or reverb on a mixer bus.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ScriptFile, ScriptMovement,
};
use rot_scene::{BehaviorBinding, BindingTarget};

use crate::physics::tests::{base_scene, box_object};
use crate::{Engine, Limits, Runtime};

pub(crate) fn scene_with(text: &str) -> ComponentScene {
    let mut scene = base_scene();
    let mut object = box_object("dj", [0.0; 3], [0.5; 3], None);
    object
        .components
        .retain(|component| !matches!(component.kind, Component::Collider { .. }));
    scene.script_files.insert(
        "dj-src".into(),
        ScriptFile {
            asset_id: "dj-src".into(),
            path: "Scripts/dj.lua".into(),
            text: text.into(),
        },
    );
    object.components.push(ComponentInstance {
        id: "dj-script".into(),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object("dj".into()),
                source_id: "dj-src".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
    scene.objects.push(object);
    scene
}

fn cutoff(runtime: &Runtime, bus: &str) -> Option<f32> {
    runtime
        .audio_mixer()
        .settings
        .buses
        .iter()
        .find(|entry| entry.id == bus)
        .unwrap()
        .low_pass_hz
}

#[test]
fn a_script_sets_reads_and_clears_a_bus_low_pass() {
    let scene = scene_with(
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks == 1 then
            assert(host.audio.bus_low_pass("Music") == nil)
            host.audio.set_bus_low_pass("Music", 400)
            assert(host.audio.bus_low_pass("Music") == nil, "committed after the tick")
        elseif ticks == 2 then
            assert(host.audio.bus_low_pass("Music") == 400)
            host.audio.set_bus_low_pass("SFX", 20000)
        elseif ticks == 3 then
            host.audio.set_bus_low_pass("Music", nil)
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(cutoff(&runtime, "music"), None);
    engine.step(&mut runtime).unwrap();
    assert_eq!(cutoff(&runtime, "music"), Some(400.0));
    assert_eq!(cutoff(&runtime, "sfx"), None, "other buses are untouched");
    engine.step(&mut runtime).unwrap();
    assert_eq!(cutoff(&runtime, "sfx"), Some(20_000.0));
    engine.step(&mut runtime).unwrap();
    assert_eq!(cutoff(&runtime, "music"), None);
    assert_eq!(cutoff(&runtime, "sfx"), Some(20_000.0));
    // Volume is untouched by any of it.
    assert!(runtime
        .audio_mixer()
        .settings
        .buses
        .iter()
        .all(|bus| bus.volume == 1.0));
}

#[test]
fn bad_low_pass_requests_fail_and_a_failed_tick_changes_nothing() {
    for (call, reason) in [
        (
            "host.audio.set_bus_low_pass('Music', 19)",
            "between 20 and 20000",
        ),
        (
            "host.audio.set_bus_low_pass('Music', 20001)",
            "between 20 and 20000",
        ),
        (
            "host.audio.set_bus_low_pass('Music', 0 / 0)",
            "between 20 and 20000",
        ),
        (
            "host.audio.set_bus_low_pass('Music', 'low')",
            "a number or nil",
        ),
        (
            "host.audio.set_bus_low_pass('music', 400)",
            "Unknown audio bus",
        ),
        (
            "host.audio.set_bus_low_pass('Master', 400)",
            "Master cannot have",
        ),
        ("host.audio.bus_low_pass('Drums')", "Unknown audio bus"),
        (
            "host.audio.set_bus_low_pass('Music', 400) error('later')",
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
        assert_eq!(cutoff(&runtime, "music"), None, "{call}");
    }
}

fn reverb(runtime: &Runtime, bus: &str) -> f32 {
    runtime
        .audio_mixer()
        .settings
        .buses
        .iter()
        .find(|entry| entry.id == bus)
        .unwrap()
        .reverb
}

#[test]
fn a_script_sets_and_reads_a_bus_reverb() {
    let scene = scene_with(
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks == 1 then
            assert(host.audio.bus_reverb("SFX") == 0)
            host.audio.set_bus_reverb("SFX", 0.5)
            assert(host.audio.bus_reverb("SFX") == 0, "committed after the tick")
        elseif ticks == 2 then
            assert(host.audio.bus_reverb("SFX") == 0.5)
            host.audio.set_bus_reverb("SFX", 0)
            host.audio.set_bus_low_pass("SFX", 900)
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        (reverb(&runtime, "sfx"), reverb(&runtime, "music")),
        (0.5, 0.0)
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(reverb(&runtime, "sfx"), 0.0);
    assert_eq!(
        cutoff(&runtime, "sfx"),
        Some(900.0),
        "both effects in one tick"
    );
}

fn echo(runtime: &Runtime, bus: &str) -> f32 {
    runtime
        .audio_mixer()
        .settings
        .buses
        .iter()
        .find(|entry| entry.id == bus)
        .unwrap()
        .echo
}

fn high_pass(runtime: &Runtime, bus: &str) -> Option<f32> {
    runtime
        .audio_mixer()
        .settings
        .buses
        .iter()
        .find(|entry| entry.id == bus)
        .unwrap()
        .high_pass_hz
}

#[test]
fn a_script_sets_reads_and_clears_a_bus_high_pass() {
    let scene = scene_with(
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks == 1 then
            assert(host.audio.bus_high_pass("SFX") == nil)
            host.audio.set_bus_high_pass("SFX", 500)
            assert(host.audio.bus_high_pass("SFX") == nil, "committed after the tick")
        elseif ticks == 2 then
            assert(host.audio.bus_high_pass("SFX") == 500)
            assert(host.audio.bus_low_pass("SFX") == nil, "its own setting")
            host.audio.set_bus_high_pass("SFX", nil)
            host.audio.set_bus_low_pass("SFX", 3000)
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        (high_pass(&runtime, "sfx"), high_pass(&runtime, "music")),
        (Some(500.0), None)
    );
    engine.step(&mut runtime).unwrap();
    assert_eq!(high_pass(&runtime, "sfx"), None);
    assert_eq!(cutoff(&runtime, "sfx"), Some(3_000.0));
}

#[test]
fn bad_high_pass_requests_fail_and_a_failed_tick_changes_nothing() {
    for (call, reason) in [
        (
            "host.audio.set_bus_high_pass('SFX', 19)",
            "between 20 and 20000",
        ),
        (
            "host.audio.set_bus_high_pass('SFX', 20001)",
            "between 20 and 20000",
        ),
        (
            "host.audio.set_bus_high_pass('SFX', 0 / 0)",
            "between 20 and 20000",
        ),
        (
            "host.audio.set_bus_high_pass('SFX', 'low')",
            "a number or nil",
        ),
        (
            "host.audio.set_bus_high_pass('sfx', 500)",
            "Unknown audio bus",
        ),
        (
            "host.audio.set_bus_high_pass('Master', 500)",
            "Master cannot have a high-pass",
        ),
        ("host.audio.bus_high_pass('Drums')", "Unknown audio bus"),
        (
            "host.audio.set_bus_high_pass('SFX', 500) error('later')",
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
        assert_eq!(high_pass(&runtime, "sfx"), None, "{call}");
    }
}

#[test]
fn a_script_sets_and_reads_a_bus_echo() {
    let scene = scene_with(
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks == 1 then
            assert(host.audio.bus_echo("SFX") == 0)
            host.audio.set_bus_echo("SFX", 0.5)
            assert(host.audio.bus_echo("SFX") == 0, "committed after the tick")
        elseif ticks == 2 then
            assert(host.audio.bus_echo("SFX") == 0.5)
            host.audio.set_bus_echo("SFX", 0)
            host.audio.set_bus_reverb("SFX", 0.25)
        end
    end,
}"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!((echo(&runtime, "sfx"), echo(&runtime, "music")), (0.5, 0.0));
    assert_eq!(reverb(&runtime, "sfx"), 0.0, "the echo is its own setting");
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        (echo(&runtime, "sfx"), reverb(&runtime, "sfx")),
        (0.0, 0.25),
        "both effects in one tick"
    );
}

#[test]
fn bad_echo_requests_fail_and_a_failed_tick_changes_nothing() {
    for (call, reason) in [
        ("host.audio.set_bus_echo('SFX', -0.1)", "between 0 and 1"),
        ("host.audio.set_bus_echo('SFX', 1.5)", "between 0 and 1"),
        ("host.audio.set_bus_echo('SFX', 0 / 0)", "between 0 and 1"),
        ("host.audio.set_bus_echo('SFX', nil)", "must be a number"),
        ("host.audio.set_bus_echo('sfx', 0.5)", "Unknown audio bus"),
        (
            "host.audio.set_bus_echo('Master', 0.5)",
            "Master cannot have an echo",
        ),
        ("host.audio.bus_echo('Drums')", "Unknown audio bus"),
        (
            "host.audio.set_bus_echo('SFX', 0.5) error('later')",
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
        assert_eq!(echo(&runtime, "sfx"), 0.0, "{call}");
    }
}

#[test]
fn bad_reverb_requests_fail_and_a_failed_tick_changes_nothing() {
    for (call, reason) in [
        ("host.audio.set_bus_reverb('SFX', -0.1)", "between 0 and 1"),
        ("host.audio.set_bus_reverb('SFX', 1.5)", "between 0 and 1"),
        ("host.audio.set_bus_reverb('SFX', 0 / 0)", "between 0 and 1"),
        ("host.audio.set_bus_reverb('SFX', nil)", "must be a number"),
        ("host.audio.set_bus_reverb('sfx', 0.5)", "Unknown audio bus"),
        (
            "host.audio.set_bus_reverb('Master', 0.5)",
            "Master cannot have",
        ),
        ("host.audio.bus_reverb('Drums')", "Unknown audio bus"),
        (
            "host.audio.set_bus_reverb('SFX', 0.5) error('later')",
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
        assert_eq!(reverb(&runtime, "sfx"), 0.0, "{call}");
    }
}

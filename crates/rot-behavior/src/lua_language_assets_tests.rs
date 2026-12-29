//! Pictures and sounds by language: what a frame says the shown language
//! uses, while everything a script, a save or a source names stays the
//! original.
use super::*;
use crate::SceneSession;
use rot_scene::component_audio::AudioSource;
use rot_scene::localization::{assets::LanguageAssets, LocalizationSettings, StringTable};
use rot_support::save_data::SaveStore;
use std::sync::Arc;

/// A script that does nothing.
const IDLE: &str = "return { on_start = function() end }";
const STRINGS: &str = "key,en,fr,de\nmenu.play,Play,Jouer,\n";
const ASSETS: &str = "asset,en,fr,de\nvoice,,voice-fr,\nsign,sign-en,sign-fr,\n";

fn session() -> SceneSession {
    let table = Arc::new(StringTable::parse(STRINGS).unwrap());
    let languages = table.languages.clone();
    SceneSession::new(Vec::new(), "language-assets".into())
        .with_language_assets(Arc::new(
            LanguageAssets::parse_bytes(ASSETS.as_bytes()).unwrap(),
        ))
        .with_string_table(table)
        .with_localization(
            &LocalizationSettings {
                fallback_language: Some("en".into()),
                ..Default::default()
            },
            &languages,
            Arc::default(),
        )
}

/// One Audio Source of the clip `voice`, and a script beside it.
fn speaker(code: &str) -> ComponentScene {
    let mut scene = empty_component_scene("language-assets");
    let mut object = simple_object("speaker", None);
    object.components.push(ComponentInstance {
        id: "voice-source".into(),
        enabled: true,
        kind: Component::AudioSource(AudioSource {
            clip: Some("voice".into()),
            play_on_start: true,
            ..AudioSource::default()
        }),
    });
    scene.objects.push(object);
    attach_file_script(
        &mut scene,
        "speaker",
        "script",
        "script-file",
        "Assets/Speaker.lua",
        code,
        BTreeMap::new(),
    );
    scene
}

fn engine() -> Engine {
    let mut engine = Engine::new(Limits::default()).unwrap();
    engine.set_sound_durations(BTreeMap::from([
        ("voice".to_owned(), 0.25),
        ("voice-fr".to_owned(), 0.75),
    ]));
    engine
}

fn picked<'a>(runtime: &'a crate::Runtime, asset: &'a str) -> &'a str {
    runtime
        .draw_frame()
        .language_assets()
        .map_or(asset, |choices| choices.pick(asset, |_| true))
}

#[test]
fn a_language_set_in_a_tick_shows_its_assets_in_that_ticks_frame() {
    let scene = speaker(
        r#"local step = 0
        return { on_update = function(_, _, _, host)
            step = step + 1
            if step == 2 then host.locale.set("fr") end
            if step == 3 then host.locale.set("de") end
        end }"#,
    );
    let mut engine = engine();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session())
        .unwrap();
    assert_eq!(picked(&runtime, "sign"), "sign-en");
    assert_eq!(picked(&runtime, "voice"), "voice");
    let mut frames = Vec::new();
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
        frames.push((
            picked(&runtime, "sign").to_owned(),
            picked(&runtime, "voice").to_owned(),
        ));
        // What the scene names never changes.
        let audio = runtime.draw_frame().audio().unwrap();
        assert_eq!(
            audio.emitters["voice-source"].source.clip.as_deref(),
            Some("voice")
        );
    }
    let frame = |sign: &str, voice: &str| (sign.to_owned(), voice.to_owned());
    assert_eq!(
        frames,
        [
            frame("sign-en", "voice"),
            frame("sign-fr", "voice-fr"),
            // German has none of its own: the fallback's, else the original.
            frame("sign-en", "voice"),
        ]
    );
}

#[test]
fn a_game_without_the_table_names_nothing() {
    let scene = speaker(r#"return { on_start = function(_, _, h) h.locale.set("fr") end }"#);
    let plain = SceneSession::new(Vec::new(), "language-assets".into())
        .with_string_table(Arc::new(StringTable::parse(STRINGS).unwrap()));
    let mut engine = engine();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, plain)
        .unwrap();
    engine.step(&mut runtime).unwrap();
    assert!(runtime.draw_frame().language_assets().is_none());
}

/// How many ticks the source plays from the start.
fn ticks_playing(code: &str) -> usize {
    let scene = speaker(code);
    let mut engine = engine();
    let mut runtime = engine
        .reset_component_with_session(&scene, 0, false, session())
        .unwrap();
    let mut ticks = 0;
    while runtime.audio_source_snapshots()["voice-source"].playing {
        engine.step(&mut runtime).unwrap();
        ticks += 1;
        assert!(ticks < 1000, "the source never ended");
    }
    ticks
}

#[test]
fn a_source_ends_with_the_sound_it_started() {
    let seconds = |ticks: usize| ticks as f64 * crate::DEFAULT_FIXED_TICK.as_secs_f64();
    let near = |ticks, wanted: f64| {
        let played: f64 = seconds(ticks);
        assert!((played - wanted).abs() < 0.05, "{played} is not {wanted}");
    };
    near(ticks_playing(IDLE), 0.25);
    // Set as it starts: the whole French sound is played.
    near(
        ticks_playing(r#"return { on_start = function(_, _, h) h.locale.set("fr") end }"#),
        0.75,
    );
    // Set while it plays: the sound already playing finishes.
    let scripts = [("en", "fr", 0.25), ("fr", "en", 0.75)];
    for (first, then, wanted) in scripts {
        near(
            ticks_playing(&format!(
                r#"local step = 0
                return {{
                    on_start = function(_, _, h) h.locale.set("{first}") end,
                    on_update = function(_, _, _, h)
                        step = step + 1
                        if step == 5 then h.locale.set("{then}") end
                    end,
                }}"#
            )),
            wanted,
        );
    }
}

#[test]
fn a_save_keeps_the_language_and_names_only_originals() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Assets").unwrap();
    let chooser = speaker(
        r#"return { on_start = function(_, _, host)
            host.locale.set("fr")
            host.save.set("clip", "voice")
        end }"#,
    );
    let mut engine = engine();
    let first = engine
        .reset_component_with_session(&chooser, 0, false, session().with_save_store(store.clone()))
        .unwrap();
    assert_eq!(picked(&first, "sign"), "sign-fr");
    assert!(first.flush_saves().is_empty());
    let saved = format!("{:?}", store.load("default").unwrap().data);
    assert!(
        saved.contains("voice") && !saved.contains("voice-fr"),
        "{saved}"
    );
    // The next launch starts in the saved language, with its pictures.
    let next = engine
        .reset_component_with_session(&speaker(IDLE), 0, false, session().with_save_store(store))
        .unwrap();
    assert_eq!(picked(&next, "sign"), "sign-fr");
}

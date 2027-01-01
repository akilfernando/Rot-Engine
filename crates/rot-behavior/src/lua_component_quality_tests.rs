//! `host.quality`: reading and changing the level, refusals, the saved choice.
use super::*;
use crate::SceneSession;
use rot_scene::quality::{PlayerQuality, QualitySettings, RenderScale};
use rot_support::save_data::SaveStore;

fn scene(code: &str) -> ComponentScene {
    let mut scene = empty_component_scene("quality");
    scene.objects.push(simple_object("menu", None));
    attach_file_script(
        &mut scene,
        "menu",
        "settings",
        "settings-file",
        "Assets/Settings.lua",
        code,
        BTreeMap::new(),
    );
    scene
}

fn project() -> QualitySettings {
    QualitySettings {
        start: PlayerQuality::High,
        ..Default::default()
    }
}

fn session(store: Option<&SaveStore>) -> SceneSession {
    let session = SceneSession::new(Vec::new(), "quality".into()).with_quality(project());
    match store {
        Some(store) => session.with_save_store(store.clone()),
        None => session,
    }
}

fn start(scene: &ComponentScene, session: SceneSession) -> (Engine, crate::Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    (engine, runtime)
}

#[test]
fn host_quality_reads_and_switches_the_level_from_the_next_tick() {
    let scene = scene(
        r#"return { on_update = function(_, _, _, host)
            local now = host.quality.get()
            if now.level == "High" then
                assert(now.render_scale == 1 and now.anti_aliasing == 4)
                assert(now.shadow_resolution == 2048 and now.lod_bias == 1)
                assert(now.light_shafts == "High")
                assert(now.screen_reflections == "High")
                host.quality.set("low")
                local staged = host.quality.get()
                assert(staged.level == "Low" and staged.anti_aliasing == 1)
                assert(staged.shadow_resolution == 512 and staged.lod_bias == 0.5)
                assert(staged.light_shafts == "Low")
                assert(staged.screen_reflections == "Low")
            elseif now.level == "Low" and now.render_scale ~= 0.5 then
                host.quality.set_render_scale(0.5)
                assert(host.quality.get().render_scale == 0.5)
                assert(host.quality.get().level == "Low")
            end
        end }"#,
    );
    let (mut engine, mut runtime) = start(&scene, session(None));
    assert_eq!(runtime.quality_choice().level, PlayerQuality::High);
    assert!(runtime.quality().render_scale.is_full());
    engine.step(&mut runtime).unwrap();
    let low = runtime.quality();
    assert_eq!(runtime.quality_choice().level, PlayerQuality::Low);
    assert_eq!(low.anti_aliasing, Some(1));
    assert_eq!(low.render_scale.get(), 0.7);
    assert_eq!(low.shadow_resolution, Some(512));
    assert_eq!(low.lod_bias.get(), 0.5);
    engine.step(&mut runtime).unwrap();
    assert_eq!(runtime.quality().render_scale.get(), 0.5);
    assert_eq!(runtime.quality().anti_aliasing, Some(1));
}

#[test]
fn host_quality_refusals_are_named_errors() {
    for (call, message) in [
        (
            r#"host.quality.set("Ultra")"#,
            r#"Unknown quality level "Ultra"; use Low, Medium, High or Default"#,
        ),
        (
            "host.quality.set(3)",
            "host.quality.set takes a level name: Low, Medium, High or Default",
        ),
        (
            "host.quality.set()",
            "host.quality.set takes a level name: Low, Medium, High or Default",
        ),
        (
            "host.quality.set_render_scale(0.25)",
            "Render scale must be a number from 0.5 to 1",
        ),
        (
            "host.quality.set_render_scale(2)",
            "Render scale must be a number from 0.5 to 1",
        ),
        (
            "host.quality.set_render_scale(0/0)",
            "Render scale must be a number from 0.5 to 1",
        ),
        (
            r#"host.quality.set_render_scale("half")"#,
            "host.quality.set_render_scale takes a number from 0.5 to 1",
        ),
        ("host.quality.level = 1", "read-only"),
    ] {
        let code = format!("return {{ on_update = function(_, _, _, host) {call} end }}");
        let (mut engine, mut runtime) = start(&scene(&code), session(None));
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        // A refused call changes nothing.
        assert_eq!(runtime.quality_choice().level, PlayerQuality::High);
        assert!(runtime.quality().render_scale.is_full());
    }
}

#[test]
fn the_chosen_quality_is_saved_and_loads_in_the_next_session() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Quality").unwrap();
    let chooser = scene(
        r#"return { on_start = function(_, _, host)
            host.quality.set("Medium")
            host.quality.set_render_scale(0.6)
        end }"#,
    );
    let (_, first) = start(&chooser, session(Some(&store)));
    assert_eq!(first.quality().render_scale.get(), 0.6);
    assert!(first.flush_saves().is_empty());
    let saved = &store.load("default").unwrap().data["rot.settings"]["quality"];
    assert_eq!(saved["level"], "Medium");
    assert!((saved["render_scale"].as_f64().unwrap() - 0.6).abs() < 1e-6);
    // A later launch has no script at all.
    let (_, second) = start(
        &scene("return { on_start = function() end }"),
        session(Some(&store)),
    );
    assert_eq!(second.quality_choice().level, PlayerQuality::Medium);
    assert_eq!(second.quality().render_scale.get(), 0.6);
    assert_eq!(second.quality().anti_aliasing, Some(2));
    // Without the store the project's level shows again.
    let (_, fresh) = start(
        &scene("return { on_start = function() end }"),
        session(None),
    );
    assert_eq!(fresh.quality_choice().level, PlayerQuality::High);
    // A host without a store keeps the choice across Reset.
    let kept = session(None).with_quality_choice(second.quality_choice());
    let (_, reset) = start(&scene("return { on_start = function() end }"), kept);
    assert_eq!(reset.quality().render_scale, RenderScale::new(0.6).unwrap());
}

#[test]
fn a_quality_chosen_in_a_tick_that_errors_is_not_kept() {
    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Quality").unwrap();
    let scene = scene(
        r#"return { on_update = function(_, _, _, host)
            host.quality.set("Low")
            error("later")
        end }"#,
    );
    let (mut engine, mut runtime) = start(&scene, session(Some(&store)));
    assert!(engine.step(&mut runtime).is_err());
    assert_eq!(runtime.quality_choice().level, PlayerQuality::High);
    assert!(runtime.flush_saves().is_empty());
    let (_, next) = start(&empty(), session(Some(&store)));
    assert_eq!(next.quality_choice().level, PlayerQuality::High);
}

fn empty() -> ComponentScene {
    scene("return { on_start = function() end }")
}

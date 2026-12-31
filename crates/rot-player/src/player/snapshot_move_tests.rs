//! Mixer snapshots with effects in the player: each tick's mixer is the one
//! the engine alone gives. The editor's Play is held to the same script in
//! `audio_mixer_pane_tests.rs`, so the two cannot differ.
use super::PlayerApp;
use rot_behavior::{Engine, Limits, SceneSession, DEFAULT_FIXED_TICK};
use rot_scene::audio_mixer::AudioMixerSettings;
use rot_scene::component_scene::{ComponentScene, ScriptFile, FORMAT_VERSION};

#[test]
fn a_move_of_effects_is_the_same_on_every_tick_as_in_the_engine_alone() {
    let settings: AudioMixerSettings = serde_json::from_str(include_str!(
        "../../../rot-behavior/fixtures/snapshot_moves.json"
    ))
    .unwrap();
    settings.validate().unwrap();
    let scene = serde_json::json!({
        "format": "rot-scene",
        "format_version": FORMAT_VERSION,
        "scene": {"id": "moves", "objects": [{
            "id": "mix", "name": "Mix", "enabled": true, "parent": null,
            "transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
            "components": [{
                "id": "mix-script", "enabled": true, "type": "script", "source_kind": "asset",
                "binding": {"object_id": "mix", "source_id": "moves", "enabled": true, "properties": {}}
            }]
        }]}
    });
    let mut scene = ComponentScene::read_json(scene.to_string().as_bytes()).unwrap();
    let file = ScriptFile {
        asset_id: "moves".into(),
        path: "Assets/Moves.lua".into(),
        text: include_str!("../../../rot-behavior/fixtures/snapshot_moves.lua").into(),
    };
    scene
        .bake_script_assets([("moves".to_owned(), file)].into())
        .unwrap();

    let mut engine = Engine::new(Limits::default()).unwrap();
    let session =
        SceneSession::new(Vec::new(), "moves".into()).with_audio_settings(settings.clone());
    let mut alone = engine
        .reset_component_with_session(&scene, 0, false, session)
        .unwrap();
    let mut app = PlayerApp::from_component_scene(
        "moves".into(),
        Box::new(scene),
        Default::default(),
        Default::default(),
        DEFAULT_FIXED_TICK,
    )
    .unwrap();
    app.set_audio_settings(settings);
    let mut run = rot_app::Runtime::new(app, DEFAULT_FIXED_TICK).unwrap();
    run.reset().unwrap();
    let mut moving = 0;
    for tick in 1..=45 {
        run.step().unwrap();
        engine.step(&mut alone).unwrap();
        let game = run.app().runtime.as_ref().unwrap();
        assert_eq!(game.audio_mixer(), alone.audio_mixer(), "tick {tick}");
        moving += usize::from(!game.audio_mixer().effect_fades.is_empty());
    }
    assert!(moving > 30, "{moving} ticks with a move");
    assert!(alone.audio_mixer().effect_fades.is_empty());
}

//! P5B-236: the Kept Music sample through editor Play, with Play's sound
//! rendered into memory. Music's voice goes into the Second Room where it
//! was; the Fan's stays behind; Stop closes the output.
use super::loading_screen_play_tests::{completed, copy_dir, runtime, shown, Rig};
use super::*;
use rot_scene::component_scene::ComponentSession;
use serde_json::json;

const MUSIC: &str = "music-audio_source";
const FAN: &str = "fan-audio_source";

#[test]
fn editor_play_keeps_the_music_voice_through_next_scene() {
    let tmp = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
    std::fs::create_dir_all(&tmp).unwrap();
    let project = tempfile::Builder::new()
        .prefix("kept-music-play-")
        .tempdir_in(tmp.canonicalize().unwrap())
        .unwrap();
    copy_dir(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/kept-music")
            .canonicalize()
            .unwrap(),
        project.path(),
    );
    let path = project.path().join("first.scene.json");
    let mut editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
    editor.adopt_workspace(crate::workspace::Workspace::at_for_test(
        project.path().join("editor.json"),
    ));
    let mut rig = Rig {
        ctx: egui::Context::default(),
        time: 0.0,
    };
    crate::editor_theme::configure(&rig.ctx);
    rig.until(&mut editor, |editor| !editor.assets_loading());
    editor.runtime.render_audio_offline();

    let reset = runtime(&mut editor, "behavior_runtime_reset", json!({}));
    rig.until(&mut editor, |editor| {
        completed(editor, &reset)
            && shown(editor) == Some(("kept-music".into(), 0))
            && editor.runtime.in_play_mode()
    });
    // Play for half a second or so, then pause.
    let play = runtime(&mut editor, "behavior_runtime_play", json!({}));
    rig.until(&mut editor, |editor| {
        completed(editor, &play) && shown(editor).is_some_and(|(_, tick)| tick >= 30)
    });
    let pause = runtime(&mut editor, "behavior_runtime_pause", json!({}));
    rig.until(&mut editor, |editor| completed(editor, &pause));
    let voices = |editor: &ComponentWorkspace| editor.runtime.audio_sources_in_play();
    rig.until(&mut editor, |editor| {
        voices(editor).is_some_and(|voices| voices.contains_key(MUSIC) && voices.contains_key(FAN))
    });
    let before = voices(&editor).unwrap()[MUSIC].0;
    assert!(before > 0.1, "Music played: {before}");

    // Next, supplied as input to one Step, loads the Second Room.
    let state = runtime(&mut editor, "behavior_runtime_inspect", json!({}));
    let tick = shown(&editor).unwrap().1;
    let step = runtime(
        &mut editor,
        "behavior_runtime_step",
        json!({
            "expected_run_id": state["run_id"],
            "expected_tick": tick.to_string(),
            "expected_map_identity": state["input"]["map_identity"],
            "expected_input_epoch": state["input"]["epoch"],
            "input_frame": {"next": {"type": "button", "held": true, "pressed": true, "released": false}},
        }),
    );
    rig.until(&mut editor, |editor| {
        completed(editor, &step)
            && shown(editor).is_some_and(|(scene, _)| scene == "kept-music-second")
    });
    rig.until(&mut editor, |editor| {
        voices(editor).is_some_and(|voices| !voices.contains_key(FAN))
    });
    // Paused, the voice holds its place: the same one, not a new start.
    let after = voices(&editor).unwrap();
    assert!(after.contains_key(MUSIC), "{after:?}");
    assert!(
        (after[MUSIC].0 - before).abs() < 0.02,
        "Music went on from {before}: {after:?}"
    );

    // Playing again, it moves on from there.
    let play = runtime(&mut editor, "behavior_runtime_play", json!({}));
    rig.until(&mut editor, |editor| {
        completed(editor, &play)
            && voices(editor).is_some_and(|voices| {
                voices
                    .get(MUSIC)
                    .is_some_and(|(at, _)| (at - before).rem_euclid(1.0) > 0.1)
            })
    });
    assert!(!voices(&editor).unwrap().contains_key(FAN));

    // Stop closes the output with every voice in it.
    let state = runtime(&mut editor, "behavior_runtime_inspect", json!({}));
    runtime(
        &mut editor,
        "behavior_runtime_stop",
        json!({"expected_run_id": state["run_id"]}),
    );
    rig.until(&mut editor, |editor| !editor.runtime.in_play_mode());
    assert!(voices(&editor).is_none_or(|voices| voices.is_empty()));
}

//! Named sprite clips in Play: the default clip, exact stepping in each
//! mode, `play(name)`, `clip` and cut frames of other sizes.
use super::*;
use crate::{Engine, Limits, Runtime};
use rot_scene::component_scene::{ComponentInstance, ObjectNode};
use rot_scene::sprite::SheetFrame;
use rot_scene::sprite_clip::{ClipMode, SpriteClip};
use rot_scene::{BehaviorBinding, BindingTarget, Scene, Session, Transform};

fn clip(name: &str, frames: &[u32], fps: f32, mode: ClipMode) -> SpriteClip {
    SpriteClip {
        name: name.into(),
        frames: frames.to_vec(),
        fps,
        mode,
    }
}

/// A 4 by 2 sheet with an idle, a ping-pong run and a one-shot wave.
fn clips(default_clip: Option<&str>) -> SpriteRenderer {
    SpriteRenderer {
        columns: 4,
        rows: 2,
        clips: vec![
            clip("idle", &[0, 1], 4.0, ClipMode::Loop),
            clip("run", &[4, 5, 6, 7], 12.0, ClipMode::PingPong),
            clip("wave", &[2, 3, 1], 12.0, ClipMode::Once),
        ],
        default_clip: default_clip.map(str::to_owned),
        ..SpriteRenderer::default()
    }
}

fn scene(sprite: SpriteRenderer, script: Option<&str>) -> ComponentScene {
    let mut scene =
        ComponentScene::from_legacy(&Session::new(Scene::empty("clips")).unwrap()).unwrap();
    let mut components = vec![ComponentInstance {
        id: "hero-sprite".into(),
        enabled: true,
        kind: Component::SpriteRenderer(sprite),
    }];
    if let Some(text) = script {
        scene.script_files.insert(
            "clipper".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "asset-clipper".into(),
                path: "clipper.lua".into(),
                text: text.into(),
            },
        );
        components.push(ComponentInstance {
            id: "script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("hero".into()),
                    source_id: "clipper".into(),
                    enabled: true,
                    properties: Default::default(),
                    state_defaults: Default::default(),
                    commands: Default::default(),
                },
                source_kind: None,
                movement: rot_scene::component_scene::ScriptMovement::Ordinary,
            },
        });
    }
    scene.objects = vec![ObjectNode {
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        id: "hero".into(),
        name: "Hero".into(),
        parent: None,
        transform: Transform::default(),
        enabled: true,
        components,
    }];
    scene.validate().unwrap();
    scene
}

fn state(runtime: &Runtime) -> SpriteState {
    runtime
        .component_world
        .as_ref()
        .unwrap()
        .sprites
        .states()
        .unwrap()["hero-sprite"]
}

/// The frame each of `ticks` 60 Hz ticks shows.
fn frames(engine: &mut Engine, runtime: &mut Runtime, ticks: usize) -> Vec<u32> {
    (0..ticks)
        .map(|_| {
            engine.step(runtime).unwrap();
            state(runtime).frame
        })
        .collect()
}

#[test]
fn a_default_ping_pong_clip_steps_an_exact_sequence_at_sixty_hertz_the_same_twice() {
    let scene = scene(clips(Some("run")), None);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let run = |engine: &mut Engine| {
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let first = state(&runtime);
        assert_eq!((first.frame, first.playing, first.clip), (4, true, Some(1)));
        frames(engine, &mut runtime, 70)
    };
    let shown = run(&mut engine);
    // 12 frames a second is one every five ticks: up 4..7, back down to 4
    // and up again, never repeating an end.
    let mut expected = vec![4; 4];
    for frame in [5, 6, 7, 6, 5, 4, 5, 6, 7, 6, 5, 4, 5, 6] {
        expected.extend([frame; 5]);
    }
    expected.truncate(70);
    assert_eq!(shown, expected);
    assert_eq!(run(&mut engine), shown, "the same sequence every run");
}

#[test]
fn scripts_switch_clips_by_name_read_the_clip_and_a_one_shot_holds_its_end() {
    let script = r#"local sprite, tick = nil, 0
return {
    on_start = function(_, _, host)
        sprite = assert(host.self:component("SpriteRenderer"))
        assert(sprite.clip == "idle" and sprite.is_playing)
    end,
    on_update = function(_, _, _, host)
        tick = tick + 1
        if tick == 1 then
            sprite:play("run")
            assert(sprite.clip == "idle", "getters read the tick's start")
        elseif tick <= 12 then
            assert(sprite.clip == "run")
            -- Playing the clip already playing goes on.
            sprite:play("run")
        elseif tick == 13 then
            sprite:play("wave")
        end
    end,
}"#;
    let scene = scene(clips(Some("idle")), Some(script));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(state(&runtime).frame, 0, "idle starts on its first frame");
    let shown = frames(&mut engine, &mut runtime, 40);
    // Tick 1 switches to run's first frame; repeated play("run") does not
    // restart it, so it reaches 5 five ticks later.
    assert_eq!(shown[..6], [4, 4, 4, 4, 4, 5]);
    assert_eq!(shown[10], 6);
    // Tick 13 switches to the one-shot wave: 2, 3, 1, then holds 1.
    assert_eq!(shown[12..18], [2, 2, 2, 2, 2, 3]);
    assert_eq!(shown[27..], [1; 13]);
    let held = state(&runtime);
    assert_eq!((held.frame, held.playing, held.clip), (1, false, Some(2)));
}

#[test]
fn an_unknown_clip_name_is_an_error_naming_the_clip_and_the_object() {
    let script = r#"return {
    on_update = function(_, _, _, host)
        host.self:component("SpriteRenderer"):play("jump")
    end,
}"#;
    let scene = scene(clips(None), Some(script));
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error
            .message
            .contains("SpriteRenderer on Hero has no clip named \"jump\""),
        "{error:?}"
    );
    // Without a default clip or an Animation nothing plays, and play()
    // with no name does nothing rather than failing.
    let quiet = r#"return {
    on_update = function(_, _, _, host)
        local sprite = host.self:component("SpriteRenderer")
        sprite:play()
        assert(sprite.clip == nil and not sprite.is_playing)
    end,
}"#;
    let scene = self::scene(clips(None), Some(quiet));
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..3 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(state(&runtime).frame, 0);
}

#[test]
fn a_clip_of_cut_frames_publishes_each_frames_rectangle() {
    let sprite = SpriteRenderer {
        sheet_size: [64, 32],
        frames: vec![
            SheetFrame {
                rect: [0, 0, 16, 32],
                pivot: [0.5, 0.0],
            },
            SheetFrame {
                rect: [16, 0, 32, 16],
                pivot: [0.5, 0.0],
            },
        ],
        pixels_per_unit: 16.0,
        clips: vec![clip("step", &[0, 1], 6.0, ClipMode::Loop)],
        default_clip: Some("step".into()),
        ..SpriteRenderer::default()
    };
    let scene = scene(sprite.clone(), None);
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let draw = |runtime: &Runtime| {
        runtime
            .draw_frame()
            .sprites()
            .and_then(|table| table.get("sprite.hero-sprite").copied())
    };
    assert_eq!(draw(&runtime), None, "frame 0 is the authored one");
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
    }
    // Frame 1 is twice as wide and half as tall, still standing on the
    // origin: x scale 2, y scale 0.5, moved down a quarter of the
    // authored height to keep its bottom edge.
    let shown = draw(&runtime).expect("frame 1 differs");
    assert_eq!(shown.uv_transform, Some(sprite.uv_transform(1)));
    assert_eq!(shown.quad, Some([2.0, 0.5, 0.0, -0.25]));
    for _ in 0..10 {
        engine.step(&mut runtime).unwrap();
    }
    assert_eq!(draw(&runtime), None, "back on the authored frame");
}

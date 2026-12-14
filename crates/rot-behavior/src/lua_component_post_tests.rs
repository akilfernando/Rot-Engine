//! `host.post`: reading and setting post-processing, blends on game time,
//! refusals, and that nothing reaches the saved scene.
use super::*;
use crate::SceneSession;
use rot_scene::post_effects::{PostValue, POST_FIELDS};
use rot_scene::PostProcess;

fn scene(code: &str, post: Option<PostProcess>) -> ComponentScene {
    let mut scene = empty_component_scene("graded");
    scene.post_process = post;
    scene.objects.push(simple_object("look", None));
    attach_file_script(
        &mut scene,
        "look",
        "look",
        "look-file",
        "Assets/Look.lua",
        code,
        BTreeMap::new(),
    );
    scene
}

fn start(scene: &ComponentScene) -> (Engine, crate::Runtime) {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let session = SceneSession::new(Vec::new(), "graded".into());
    let runtime = engine
        .reset_component_with_session(scene, 0, false, session)
        .unwrap();
    (engine, runtime)
}

fn drawn(runtime: &crate::Runtime) -> PostProcess {
    runtime
        .draw_frame()
        .post_process()
        .cloned()
        .unwrap_or_default()
}

/// A Lua literal for a value of a field's kind, inside its range.
fn lua_value(value: &PostValue) -> String {
    match value {
        PostValue::Number(number) => format!("{number:?}"),
        PostValue::Toggle(on) => on.to_string(),
        PostValue::Choice(name) => format!("{name:?}"),
        PostValue::Texture(_) => unreachable!(),
    }
}

#[test]
fn every_script_value_round_trips_and_is_drawn() {
    let defaults = PostProcess::default();
    for (index, field) in POST_FIELDS.iter().enumerate() {
        let value = match field.kind {
            rot_scene::post_effects::PostKind::Number { min, max } => {
                PostValue::Number(min + (max - min) * 0.3)
            }
            rot_scene::post_effects::PostKind::Toggle => {
                let PostValue::Toggle(on) = (field.get)(&defaults) else {
                    unreachable!()
                };
                PostValue::Toggle(!on)
            }
            rot_scene::post_effects::PostKind::Choice(names) => {
                let current = (field.get)(&defaults);
                PostValue::Choice(
                    names
                        .iter()
                        .find(|name| PostValue::Choice(name) != current)
                        .unwrap(),
                )
            }
            rot_scene::post_effects::PostKind::Texture => continue,
        };
        // Exposure limits must stay in order: move the other one with it.
        let extra = match field.path().as_str() {
            "auto_exposure.min_stops" => ", max_stops = 8",
            "auto_exposure.max_stops" => ", min_stops = -8",
            _ => "",
        };
        let literal = lua_value(&value);
        let assignment = if field.group.is_empty() {
            format!("{{ {} = {literal} }}", field.name)
        } else {
            format!(
                "{{ {} = {{ {} = {literal}{extra} }} }}",
                field.group, field.name
            )
        };
        let read = if field.group.is_empty() {
            format!("host.post.get().{}", field.name)
        } else {
            format!("host.post.get().{}.{}", field.group, field.name)
        };
        let code = format!(
            r#"local done = false
            return {{ on_update = function(_, _, _, host)
                if done then
                    assert({read} == {literal}, "{index} read " .. tostring({read}))
                    return
                end
                host.post.set({assignment})
                assert({read} == {literal}, "{index} staged " .. tostring({read}))
                done = true
            end }}"#
        );
        let (mut engine, mut runtime) = start(&scene(&code, None));
        engine.step(&mut runtime).unwrap();
        assert_eq!((field.get)(&drawn(&runtime)), value, "{}", field.path());
        engine.step(&mut runtime).unwrap();
        // The scene itself still has no post-processing.
        assert_eq!(runtime.draw_frame().scene().post_process, None);
    }
}

/// A settings menu switches to TAA by its name; a name that is not a
/// choice is refused with the list.
#[test]
fn a_script_chooses_taa_by_name() {
    let code = r#"return { on_update = function(_, _, _, host)
        host.post.set({ anti_aliasing = "taa" })
        assert(host.post.get().anti_aliasing == "taa")
    end }"#;
    let (mut engine, mut runtime) = start(&scene(code, None));
    engine.step(&mut runtime).unwrap();
    assert_eq!(drawn(&runtime).anti_aliasing, rot_scene::AntiAliasing::Taa);
    let code = r#"return { on_update = function(_, _, _, host)
        host.post.set({ anti_aliasing = "tsr" })
    end }"#;
    let (mut engine, mut runtime) = start(&scene(code, None));
    let error = engine.step(&mut runtime).unwrap_err();
    assert!(
        error
            .message
            .contains("anti_aliasing must be one of msaa4x, msaa2x, fxaa, taa, off"),
        "{}",
        error.message
    );
}

#[test]
fn host_post_refusals_are_named_errors() {
    for (call, message) in [
        (
            "host.post.set({ grading = { saturation = 3 } })",
            "host.post.set: grading.saturation must be a number from 0 to 2",
        ),
        (
            "host.post.set({ grading = { saturation = 0/0 } })",
            "host.post.set: grading.saturation must be a number from 0 to 2",
        ),
        (
            "host.post.set({ film_grain = { size = 0.25 } })",
            "host.post.set: film_grain.size must be a number from 0.5 to 4",
        ),
        (
            "host.post.set({ grading = { saturation = \"grey\" } })",
            "host.post.set: grading.saturation must be a number from 0 to 2",
        ),
        (
            "host.post.set({ bloom = { enabled = 1 } })",
            "host.post.set: bloom.enabled must be true or false",
        ),
        (
            "host.post.set({ grading = { tonemapper = \"filmic\" } })",
            "host.post.set: grading.tonemapper must be one of pbr_neutral, aces_fitted, \
             reinhard, none",
        ),
        (
            "host.post.set({ motion_blur = { quality = \"ultra\" } })",
            "host.post.set: motion_blur.quality must be one of low, medium, high",
        ),
        (
            "host.post.set({ motion_blur = { strength = 2 } })",
            "host.post.set: motion_blur.strength must be a number from 0 to 1",
        ),
        (
            "host.post.set({ grading = { sharpness = 1 } })",
            "host.post.set: unknown value \"grading.sharpness\"; host.post.get() lists the names",
        ),
        (
            "host.post.set({ lens = 1 })",
            "host.post.set: unknown value \"lens\"",
        ),
        (
            "host.post.set({ grading = 1 })",
            "host.post.set: grading takes a table of values",
        ),
        (
            "host.post.set({ color_lookup = { texture = \"other\" } })",
            "host.post.set: color_lookup.texture is chosen in the Inspector",
        ),
        (
            "host.post.set({ auto_exposure = { min_stops = 4, max_stops = 2 } })",
            "host.post.set: auto_exposure.min_stops must not exceed max_stops",
        ),
        (
            "host.post.set(0.5)",
            "host.post.set takes a table such as {grading = {saturation = 0.5}}",
        ),
        (
            "host.post.set({ grading = { saturation = 0.5 } }, -1)",
            "host.post.set takes a blend time in seconds of 0 or more",
        ),
        (
            "host.post.set({ grading = { saturation = 0.5 } }, \"slow\")",
            "host.post.set takes a blend time in seconds of 0 or more",
        ),
        (
            "host.post.set({ bloom = { enabled = true }, grading = { tint = 5 } })",
            "host.post.set: grading.tint must be a number from -1 to 1",
        ),
        ("host.post.get = nil", "read-only"),
    ] {
        let code = format!("return {{ on_update = function(_, _, _, host) {call} end }}");
        let (mut engine, mut runtime) = start(&scene(&code, None));
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        // A refused call changes nothing.
        assert!(runtime.draw_frame().post_override().is_none(), "{call}");
    }
}

#[test]
fn a_blend_reaches_its_target_on_game_time_and_leaves_the_scene_alone() {
    let code = r#"local started = false
        return { on_update = function(_, _, _, host)
            if not started then
                local before = host.post.get().grading.saturation
                assert(before == 1.05, tostring(before))
                host.post.set({ grading = { saturation = 0 }, film_grain = { strength = 0.5 } }, 1)
                -- The value now, not the target, until game time passes.
                assert(host.post.get().grading.saturation == before)
                started = true
            end
        end }"#;
    let authored = PostProcess::cinematic();
    let (mut engine, mut runtime) = start(&scene(code, Some(authored.clone())));
    assert_eq!(drawn(&runtime), authored);
    let mut saturation = Vec::new();
    for _ in 0..70 {
        engine.step(&mut runtime).unwrap();
        saturation.push(drawn(&runtime).grading.saturation);
    }
    // Ticks of 1/60 s: halfway 30 ticks after the call, there after 60.
    assert!((saturation[30] - 0.525).abs() < 1e-4, "{saturation:?}");
    assert!(saturation[59] > 0.0, "{saturation:?}");
    assert!(saturation.windows(2).all(|pair| pair[1] <= pair[0]));
    assert_eq!(saturation[60], 0.0, "{saturation:?}");
    assert_eq!(saturation[69], 0.0);
    // Grain strength blends from 0 the same way and reaches its target.
    assert_eq!(drawn(&runtime).film_grain.strength, 0.5);
    // Everything else is the authored look, and the scene is untouched.
    let mut expected = authored.clone();
    expected.grading.saturation = 0.0;
    expected.film_grain.strength = 0.5;
    assert_eq!(drawn(&runtime), expected);
    assert_eq!(runtime.draw_frame().scene().post_process, Some(authored));

    // The same steps give the same values: the blend runs on game time.
    let (mut engine, mut again) = start(&scene(code, Some(PostProcess::cinematic())));
    let mut replay = Vec::new();
    for _ in 0..70 {
        engine.step(&mut again).unwrap();
        replay.push(drawn(&again).grading.saturation);
    }
    assert_eq!(saturation, replay);
}

#[test]
fn script_values_end_with_the_scene_and_inspector_edits_keep_them() {
    let code = r#"local set = false
        return { on_update = function(_, _, _, host)
            if not set then
                host.post.set({ grading = { saturation = 0.25 } })
                set = true
            end
        end }"#;
    let authored = PostProcess::default();
    let first = scene(code, Some(authored.clone()));
    let (mut engine, mut runtime) = start(&first);
    engine.step(&mut runtime).unwrap();
    assert_eq!(drawn(&runtime).grading.saturation, 0.25);

    // An Inspector edit during Play changes the scene's own values; the
    // name the script set keeps the script's value.
    let mut edited = first.clone();
    let mut post = authored.clone();
    post.grading.saturation = 1.5;
    post.grading.contrast = 1.5;
    edited.post_process = Some(post.clone());
    let patch = LiveComponentPatch::from_scene_diff(&first, &edited).unwrap();
    engine.apply_live_patch(&mut runtime, &patch).unwrap();
    assert_eq!(drawn(&runtime).grading.contrast, 1.5);
    assert_eq!(drawn(&runtime).grading.saturation, 0.25);
    engine.step(&mut runtime).unwrap();
    assert_eq!(drawn(&runtime).grading.contrast, 1.5);
    assert_eq!(drawn(&runtime).grading.saturation, 0.25);
    assert_eq!(runtime.draw_frame().scene().post_process, Some(post));

    // Loading a scene starts from its own values.
    let next = scene(
        "return { on_update = function() end }",
        Some(authored.clone()),
    );
    let session = runtime.scene_session_for("next".into());
    let loaded = engine
        .reset_component_with_session(&next, 0, false, session)
        .unwrap();
    assert!(loaded.draw_frame().post_override().is_none());
    assert_eq!(drawn(&loaded), authored);
}

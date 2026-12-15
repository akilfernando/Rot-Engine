//! Timeline property tracks in a running scene.
use std::collections::BTreeMap;

use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::timeline::{Timeline, TimelineEase};
use rot_scene::timeline_property::{TimelinePropertyKey, TimelinePropertyTrack, TimelineValue};
use rot_scene::{BehaviorBinding, BindingTarget};

use crate::physics::tests::base_scene;
use crate::{Engine, Limits, Runtime};

fn object(id: &str, components: serde_json::Value) -> ObjectNode {
    serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "enabled": true, "parent": null,
        "transform": {"translation":[0,2,0], "rotation":[0,0,0], "scale":[1,1,1]},
        "components": components,
    }))
    .unwrap()
}

fn key(time: f32, value: TimelineValue) -> TimelinePropertyKey {
    TimelinePropertyKey {
        time,
        value,
        ease: TimelineEase::Linear,
        curve: None,
    }
}

fn property(
    target: &str,
    component: &str,
    field: &str,
    keys: Vec<TimelinePropertyKey>,
) -> TimelinePropertyTrack {
    TimelinePropertyTrack {
        target: target.into(),
        component: component.into(),
        field: field.into(),
        keys,
    }
}

/// A lamp whose intensity a one-second Timeline takes from 4 to 0, a
/// sound whose volume it takes from 1 to 0, and a title it fades in.
fn stage(edit: impl FnOnce(&mut Timeline)) -> ComponentScene {
    let mut scene = base_scene();
    scene.objects.push(object(
        "lamp",
        serde_json::json!([{"id":"lamp-light","enabled":true,"type":"light",
            "color":[1,1,1],"intensity":4.0,"kind":{"type":"point","range":10}}]),
    ));
    scene.objects.push(object(
        "bell",
        serde_json::json!([{"id":"bell-audio","enabled":true,"type":"audio_source",
            "play_on_start":false}]),
    ));
    let mut canvas = object(
        "canvas",
        serde_json::json!([{"id":"canvas-ui","enabled":true,"type":"ui_canvas"}]),
    );
    canvas.transform.translation = [0.0; 3];
    scene.objects.push(canvas);
    let mut title = object(
        "title",
        serde_json::json!([
            {"id":"title-rect","enabled":true,"type":"ui_rect"},
            {"id":"title-text","enabled":true,"type":"ui_text","text":"Title",
             "color":[1,1,1,0]}]),
    );
    title.parent = Some("canvas".into());
    title.transform.translation = [0.0; 3];
    scene.objects.push(title);
    let mut timeline = Timeline {
        duration: 1.0,
        property_tracks: vec![
            property(
                "lamp",
                "lamp-light",
                "intensity",
                vec![
                    key(0.0, TimelineValue::Number(4.0)),
                    key(1.0, TimelineValue::Number(0.0)),
                ],
            ),
            property(
                "bell",
                "bell-audio",
                "volume",
                vec![
                    key(0.0, TimelineValue::Number(1.0)),
                    key(1.0, TimelineValue::Number(0.0)),
                ],
            ),
            property(
                "title",
                "title-text",
                "color",
                vec![
                    key(0.0, TimelineValue::Rgba([1.0, 1.0, 1.0, 0.0])),
                    key(1.0, TimelineValue::Rgba([1.0, 1.0, 1.0, 1.0])),
                ],
            ),
        ],
        ..Timeline::default()
    };
    edit(&mut timeline);
    scene.objects.push(object(
        "director",
        serde_json::json!([{"id":"director-timeline","enabled":true,"type":"timeline"}]),
    ));
    scene.objects.last_mut().unwrap().components[0].kind = Component::Timeline(timeline);
    scene.validate().unwrap();
    scene
}

fn script(scene: &mut ComponentScene, object: &str, text: &str) {
    let source = format!("{object}-src");
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: format!("Scripts/{object}.lua"),
            text: text.into(),
        },
    );
    let owner = scene
        .objects
        .iter_mut()
        .find(|item| item.id == object)
        .unwrap();
    owner.components.push(ComponentInstance {
        id: format!("{object}-script"),
        enabled: true,
        kind: Component::Script {
            binding: BehaviorBinding {
                target: BindingTarget::Object(object.into()),
                source_id: source,
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::new(),
                commands: BTreeMap::new(),
            },
            source_kind: None,
            movement: ScriptMovement::Ordinary,
        },
    });
}

fn intensity(runtime: &Runtime) -> f32 {
    runtime
        .draw_frame()
        .hierarchy()
        .unwrap()
        .lighting()
        .light("lamp-light")
        .unwrap()
        .intensity
}

fn title_alpha(runtime: &Runtime) -> Option<f32> {
    let overrides = runtime.visual_overrides_snapshot()?;
    Some(overrides.ui.get("title-text")?.color?[3])
}

fn volume(runtime: &Runtime) -> f32 {
    runtime.audio_source_snapshots()["bell-audio"].volume
}

#[derive(Debug, PartialEq)]
struct Seen {
    intensity: f32,
    alpha: Option<f32>,
    volume: f32,
}

fn play(scene: &ComponentScene, ticks: usize) -> Vec<Seen> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    (0..ticks)
        .map(|_| {
            engine.step(&mut runtime).unwrap();
            Seen {
                intensity: intensity(&runtime),
                alpha: title_alpha(&runtime),
                volume: volume(&runtime),
            }
        })
        .collect()
}

#[test]
fn a_timeline_dims_a_light_fades_a_title_and_lowers_a_sound_without_a_script() {
    let seen = play(&stage(|_| {}), 90);
    assert_eq!(seen[0].intensity, 4.0, "the first tick shows the first key");
    assert!((seen[30].intensity - 2.0).abs() < 1e-3, "{:?}", seen[30]);
    assert_eq!(seen[60].intensity, 0.0);
    assert_eq!(seen[89].intensity, 0.0, "it holds the last value");
    assert!(
        (seen[30].alpha.unwrap() - 0.5).abs() < 1e-3,
        "{:?}",
        seen[30]
    );
    assert_eq!(seen[60].alpha, Some(1.0));
    assert!((seen[30].volume - 0.5).abs() < 1e-3, "{:?}", seen[30]);
    assert_eq!(seen[60].volume, 0.0);
    assert!(seen
        .windows(2)
        .all(|pair| pair[1].intensity <= pair[0].intensity));
    // The same scene plays the same values.
    assert_eq!(play(&stage(|_| {}), 90), seen);
}

#[test]
fn a_seek_shows_the_value_at_that_time_either_way() {
    let mut scene = stage(|timeline| timeline.duration = 2.0);
    if let Component::Timeline(timeline) = &mut scene.objects.last_mut().unwrap().components[0].kind
    {
        timeline.property_tracks[0].keys[1].time = 2.0;
    }
    script(
        &mut scene,
        "director",
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local timeline = host.self:component("Timeline")
        if ticks == 1 then
            timeline:pause()
            timeline:set_time(1.5)
        elseif ticks == 3 then
            timeline:set_time(0.5)
        elseif ticks == 5 then
            timeline:set_time(1.5)
        end
    end,
}"#,
    );
    let seen = play(&scene, 7);
    // Intensity goes from 4 at 0 s to 0 at 2 s.
    assert_eq!(seen[2].intensity, 1.0, "{seen:?}");
    assert_eq!(seen[4].intensity, 3.0, "{seen:?}");
    assert_eq!(seen[6].intensity, seen[2].intensity, "{seen:?}");
}

#[test]
fn a_script_writing_the_same_field_in_the_tick_wins() {
    let mut scene = stage(|_| {});
    script(
        &mut scene,
        "lamp",
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks <= 20 then
            host.self:component("Light"):set_intensity(9)
        end
    end,
}"#,
    );
    let seen = play(&scene, 40);
    assert!(
        seen[..20].iter().all(|seen| seen.intensity == 9.0),
        "{seen:?}"
    );
    // From the next tick the track writes its own value again.
    assert!(
        (seen[20].intensity - 4.0 * (1.0 - 20.0 / 60.0)).abs() < 1e-3,
        "{:?}",
        seen[20]
    );
    // The script wrote only the intensity: the fade carries on.
    assert!(
        (seen[10].alpha.unwrap() - 10.0 / 60.0).abs() < 1e-3,
        "{:?}",
        seen[10]
    );
}

#[test]
fn a_broken_track_does_nothing_and_play_carries_on() {
    // The first track names a component the lamp does not have; the second
    // keys toggles into a number field.
    let scene = stage(|timeline| {
        timeline.property_tracks[0].component = "ghost-light".into();
        timeline.property_tracks[1].field = "pitch".into();
        timeline.property_tracks[1].keys[0].value = TimelineValue::Toggle(true);
        timeline.property_tracks[1].keys[1].value = TimelineValue::Toggle(false);
    });
    let seen = play(&scene, 61);
    assert!(seen.iter().all(|seen| seen.intensity == 4.0), "untouched");
    assert!(
        seen.iter().all(|seen| seen.volume == 1.0),
        "wrong kind of key"
    );
    assert_eq!(seen[60].alpha, Some(1.0), "the good track still plays");
}

#[test]
fn a_timeline_without_property_tracks_writes_no_overrides() {
    let seen = play(&stage(|timeline| timeline.property_tracks.clear()), 30);
    assert!(seen
        .iter()
        .all(|seen| seen.intensity == 4.0 && seen.alpha.is_none() && seen.volume == 1.0));
}

/// Curves between keys: the stopped preview shows what Play shows on every
/// tick, for a transform track and a property track, run twice.
#[test]
fn the_preview_equals_play_on_every_tick_for_curved_transform_and_property_keys() {
    use rot_scene::timeline::{CurvePreset, TimelineKey, TimelineTrack};
    use rot_scene::timeline_preview::TimelinePreview;
    use rot_scene::Transform;
    let curved = |mut key: TimelineKey, preset: CurvePreset| {
        key.ease = TimelineEase::Curve;
        key.curve = Some(preset.handles());
        key
    };
    let at = |time: f32, x: f32| {
        TimelineKey::at(
            time,
            &Transform {
                translation: [x, 2.0, 0.0],
                ..Transform::default()
            },
        )
    };
    let scene = stage(|timeline| {
        timeline.tracks.push(TimelineTrack {
            target: "lamp".into(),
            keys: vec![
                curved(at(0.0, 0.0), CurvePreset::Overshoot),
                curved(at(0.5, 3.0), CurvePreset::Anticipate),
                at(1.0, 0.0),
            ],
        });
        let lamp = &mut timeline.property_tracks[0].keys;
        lamp[0].ease = TimelineEase::Curve;
        lamp[0].curve = Some([0.2, -0.4, 0.6, 1.4]);
        lamp[1].value = TimelineValue::Number(8.0);
    });
    let tick = 1.0 / 60.0;
    let run = || {
        let Component::Timeline(timeline) = &scene.objects.last().unwrap().components[0].kind
        else {
            unreachable!()
        };
        let mut preview = TimelinePreview::new(&scene, timeline, tick).unwrap();
        let mut engine = Engine::new(Limits {
            fixed_dt: tick,
            ..Limits::default()
        })
        .unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let row = scene.objects.iter().position(|o| o.id == "lamp").unwrap();
        let light = |frame: &rot_scene::SceneDrawFrame| {
            frame
                .hierarchy()
                .unwrap()
                .lighting()
                .light("lamp-light")
                .unwrap()
                .intensity
        };
        let mut seen = Vec::new();
        for index in 0..=75 {
            let time = f64::from(index) * f64::from(tick);
            let evaluated = preview.sample(time).unwrap();
            engine.step(&mut runtime).unwrap();
            let frame = runtime.draw_frame();
            let lamp_x = runtime.object_translation("lamp").unwrap()[0];
            assert_eq!(
                preview.locals()[row].translation[0],
                lamp_x,
                "lamp at {time}"
            );
            assert_eq!(light(&evaluated.frame), light(frame), "light at {time}");
            seen.push((lamp_x, light(frame)));
        }
        seen
    };
    let seen = run();
    let peak = seen[..=30].iter().map(|(x, _)| *x).fold(f32::MIN, f32::max);
    assert!(peak > 3.1, "the lamp overshoots 3: {peak}");
    assert!((seen[30].0 - 3.0).abs() < 1e-4, "{}", seen[30].0);
    assert!(seen[33].0 > 3.0, "and pulls back before falling");
    assert!(seen[3].1 < 4.0, "the light dips first: {}", seen[3].1);
    assert_eq!(run(), seen, "two runs give the same poses");
}

//! Every keyable field, keyed on a Timeline in Play: the value a script
//! reads through the field's getter follows the keys, a script's own write
//! in the same tick wins, and the stopped preview shows what Play shows.
use std::collections::BTreeMap;

use rot_assets::runtime_fields::{RuntimeField, ValueKind, WriteLands};
use rot_scene::component_scene::{
    Component, ComponentInstance, ComponentScene, ObjectNode, ScriptFile, ScriptMovement,
};
use rot_scene::timeline::{Timeline, TimelineEase};
use rot_scene::timeline_property::{
    self as property, keyable_fields, TimelinePropertyKey, TimelinePropertyTrack, TimelineValue,
};
use rot_scene::{BehaviorBinding, BindingTarget};

use crate::visual_script_runtime_fields_tests::{clip, scene as field_scene, CLIP};
use crate::{Engine, Limits, Runtime};

const TICK: f64 = 1.0 / 60.0;
const SECONDS: f32 = 2.0;

/// The component the field scene puts the field on.
fn subject(entry: &RuntimeField) -> String {
    format!("{}-component", entry.component)
}

/// Two keys for the field: the first differs from the scene's value.
fn keys(entry: &RuntimeField, authored: &TimelineValue) -> (TimelineValue, TimelineValue) {
    use TimelineValue::{Number, Rgb, Rgba, Toggle};
    match (entry.kind, authored) {
        (ValueKind::Toggle, Toggle(on)) => (Toggle(!on), Toggle(*on)),
        (ValueKind::Color, Rgb(_)) => (Rgb([0.2, 0.4, 0.6]), Rgb([0.6, 0.8, 1.0])),
        (ValueKind::Color, Rgba(_)) => (Rgba([0.2, 0.4, 0.6, 0.5]), Rgba([0.6, 0.8, 1.0, 1.0])),
        (ValueKind::Whole, _) if entry.field == "frame" => (Number(1.0), Number(0.0)),
        (ValueKind::Whole, _) => (Number(3.0), Number(7.0)),
        (_, _) => match entry.range {
            Some((low, high)) => {
                let at = |share: f64| Number((low + (high - low) * share) as f32);
                (at(0.25), at(0.5))
            }
            None => (Number(0.25), Number(0.75)),
        },
    }
}

fn key(time: f32, value: TimelineValue) -> TimelinePropertyKey {
    TimelinePropertyKey {
        time,
        value,
        ease: TimelineEase::Linear,
        curve: None,
    }
}

fn object(id: &str, components: Vec<ComponentInstance>) -> ObjectNode {
    let mut node: ObjectNode = serde_json::from_value(serde_json::json!({
        "id": id, "name": id, "enabled": true, "parent": null,
        "transform": {"translation":[0,0,0], "rotation":[0,0,0], "scale":[1,1,1]},
        "components": [],
    }))
    .unwrap();
    node.components = components;
    node
}

pub(crate) fn attach_lua(scene: &mut ComponentScene, object: &str, text: &str) {
    let source = format!("{object}-lua");
    scene.script_files.insert(
        source.clone(),
        ScriptFile {
            asset_id: source.clone(),
            path: format!("Scripts/{object}.lua"),
            text: text.into(),
        },
    );
    let node = scene.objects.iter_mut().find(|o| o.id == object).unwrap();
    node.components.push(ComponentInstance {
        id: format!("{object}-lua"),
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

/// The field's scene with a director whose Timeline keys the field from
/// `first` at 0 s to `last` at 2 s.
fn keyed_scene(entry: &RuntimeField, first: TimelineValue, last: TimelineValue) -> ComponentScene {
    let mut scene = field_scene(entry);
    let timeline = Timeline {
        duration: SECONDS,
        property_tracks: vec![TimelinePropertyTrack {
            target: "subject".into(),
            component: subject(entry),
            field: entry.field.into(),
            keys: vec![key(0.0, first), key(SECONDS, last)],
        }],
        ..Timeline::default()
    };
    scene.objects.push(object(
        "director",
        vec![ComponentInstance {
            id: "director-timeline".into(),
            enabled: true,
            kind: Component::Timeline(timeline),
        }],
    ));
    scene
}

fn director(scene: &ComponentScene) -> &Timeline {
    let Component::Timeline(timeline) = &scene.objects.last().unwrap().components[0].kind else {
        unreachable!()
    };
    timeline
}

/// A script that logs the tick count and the field as its getter reads it.
fn reader(entry: &RuntimeField) -> String {
    format!(
        r#"local ticks = 0
return {{
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local v = host.self:component("{}").{}
        if type(v) == "table" then
            local parts = {{}}
            for i = 1, #v do parts[i] = tostring(v[i]) end
            v = table.concat(parts, ",")
        end
        host.log(ticks .. " " .. tostring(v))
    end,
}}"#,
        entry.lua_kind, entry.read
    )
}

fn engine() -> Engine {
    let mut engine = Engine::new(Limits {
        fixed_dt: TICK,
        ..Limits::default()
    })
    .unwrap();
    engine.set_clips(BTreeMap::from([(CLIP.to_owned(), clip())]));
    engine
}

/// Parse a logged value as the field holds it.
fn parse(text: &str, like: &TimelineValue) -> Option<TimelineValue> {
    let numbers = || -> Option<Vec<f32>> {
        text.split(',')
            .map(|part| part.trim().parse::<f32>().ok())
            .collect()
    };
    Some(match like {
        TimelineValue::Toggle(_) => TimelineValue::Toggle(text.parse().ok()?),
        TimelineValue::Number(_) => TimelineValue::Number(text.parse().ok()?),
        TimelineValue::Rgb(_) => TimelineValue::Rgb(numbers()?.try_into().ok()?),
        TimelineValue::Rgba(_) => TimelineValue::Rgba(numbers()?.try_into().ok()?),
    })
}

fn close(a: &TimelineValue, b: &TimelineValue) -> bool {
    let near = |x: f32, y: f32| (x - y).abs() <= 1e-3 * x.abs().max(y.abs()).max(1.0);
    match (a, b) {
        (TimelineValue::Toggle(x), TimelineValue::Toggle(y)) => x == y,
        (TimelineValue::Number(x), TimelineValue::Number(y)) => near(*x, *y),
        (TimelineValue::Rgb(x), TimelineValue::Rgb(y)) => {
            x.iter().zip(y).all(|(x, y)| near(*x, *y))
        }
        (TimelineValue::Rgba(x), TimelineValue::Rgba(y)) => {
            x.iter().zip(y).all(|(x, y)| near(*x, *y))
        }
        _ => false,
    }
}

/// Play the keyed scene for 2.5 s with the reader on the subject: each
/// tick's count and the value read.
fn play_and_read(
    entry: &RuntimeField,
    scene: &mut ComponentScene,
) -> Result<Vec<(usize, String)>, String> {
    attach_lua(scene, "subject", &reader(entry));
    let mut engine = engine();
    let mut runtime: Runtime = engine
        .reset_component(scene, 0)
        .map_err(|error| format!("Play did not start: {error}"))?;
    let mut lines = Vec::new();
    for _ in 0..150 {
        engine
            .step(&mut runtime)
            .map_err(|error| format!("a tick failed: {error}"))?;
        for log in runtime.take_script_logs() {
            let (count, value) = log.message.split_once(' ').unwrap_or((&log.message, ""));
            if let Ok(count) = count.parse() {
                lines.push((count, value.to_owned()));
            }
        }
    }
    Ok(lines)
}

/// Each keyable field is keyed between two values and played; a script
/// reading the field through its getter sees the keyed value of the tick
/// before, and at the middle tick the value halfway, for every field the
/// table lists.
#[test]
fn every_keyable_field_follows_its_keys_through_the_getter_a_script_reads() {
    let mut problems = Vec::new();
    let mut count = 0;
    for entry in keyable_fields() {
        count += 1;
        let at = format!("{}.{}", entry.component, entry.field);
        let base = field_scene(entry);
        let instance = base
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find(|part| part.id == subject(entry))
            .unwrap();
        let Some(authored) = property::read_field(instance, entry.field) else {
            problems.push(format!("{at}: the scene does not hold the field"));
            continue;
        };
        let (first, last) = keys(entry, &authored);
        let mut scene = keyed_scene(entry, first.clone(), last);
        let track = director(&scene).property_tracks[0].clone();
        let field = property::keyable(entry.component, entry.field).unwrap();
        let lines = match play_and_read(entry, &mut scene) {
            Ok(lines) => lines,
            Err(error) => {
                problems.push(format!("{at}: {error}"));
                continue;
            }
        };
        let read: Vec<(usize, Option<TimelineValue>)> = lines
            .iter()
            .map(|(count, text)| (*count, parse(text, &first)))
            .collect();
        // The tick a script reads lags the tick the track wrote by a fixed
        // number of ticks: find it, then hold every read to it.
        let follows = |lag: usize| {
            read.iter()
                .filter(|(count, _)| *count > lag + 2)
                .all(|(count, value)| {
                    let time = ((count - lag) as f64 * TICK) as f32;
                    let wanted = track.sample(time.min(SECONDS), field).unwrap();
                    value.as_ref().is_some_and(|value| close(value, &wanted))
                })
        };
        let Some(lag) = (1..=4).find(|&lag| follows(lag)) else {
            problems.push(format!(
                "{at}: reads {:?} do not follow the keys",
                &lines[..lines.len().min(8)]
            ));
            continue;
        };
        // The middle tick reads the value halfway, a number's or colour's
        // between the keys, a toggle's or whole number's the first key's.
        let middle = 60 + lag;
        let mid = track.sample(1.0, field).unwrap();
        let got = read.iter().find(|(count, _)| *count == middle);
        if !got.is_some_and(|(_, value)| value.as_ref().is_some_and(|v| close(v, &mid))) {
            problems.push(format!(
                "{at}: read {got:?} at the middle, expected {mid:?}"
            ));
        }
        if matches!(entry.kind, ValueKind::Number | ValueKind::Color)
            && entry.field != "frame"
            && close(&mid, &first)
        {
            problems.push(format!("{at}: the middle value equals the first key"));
        }
    }
    assert!(count >= 40, "only {count} keyable fields");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Light range and a Rect Transform's x, newly keyable: a script writing
/// them in the same tick wins for that tick, and the track writes again on
/// the next.
#[test]
fn a_script_writing_a_newly_keyable_field_in_the_same_tick_wins() {
    let range = rot_assets::runtime_fields::runtime_field("light", "kind.range").unwrap();
    let mut scene = keyed_scene(
        range,
        TimelineValue::Number(2.0),
        TimelineValue::Number(8.0),
    );
    attach_lua(
        &mut scene,
        "subject",
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks <= 20 then host.self:component("Light"):set_range(3) end
    end,
}"#,
    );
    let mut engine = engine();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seen = Vec::new();
    for _ in 0..40 {
        engine.step(&mut runtime).unwrap();
        let light = runtime
            .draw_frame()
            .hierarchy()
            .unwrap()
            .lighting()
            .light("light-component")
            .unwrap()
            .clone();
        let rot_scene::LightKind::Point { range, .. } = light.kind else {
            unreachable!()
        };
        seen.push(range);
    }
    assert!(seen[..20].iter().all(|range| *range == 3.0), "{seen:?}");
    let wanted = 2.0 + 6.0 * (20.0 / 60.0) / SECONDS;
    assert!((seen[20] - wanted).abs() < 1e-3, "{seen:?}");

    let x = rot_assets::runtime_fields::runtime_field("ui_rect", "position.x").unwrap();
    let mut scene = keyed_scene(x, TimelineValue::Number(0.0), TimelineValue::Number(200.0));
    attach_lua(
        &mut scene,
        "subject",
        r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks <= 20 then host.self:component("UiRect"):set_x(-50) end
    end,
}"#,
    );
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let mut seen = Vec::new();
    for _ in 0..40 {
        engine.step(&mut runtime).unwrap();
        let overrides = runtime.visual_overrides_snapshot().unwrap();
        seen.push(overrides.ui["ui_rect-component"].anchored.unwrap()[0]);
    }
    assert!(seen[..20].iter().all(|x| *x == -50.0), "{seen:?}");
    let wanted = 200.0 * (20.0 / 60.0) / SECONDS;
    assert!((seen[20] - wanted).abs() < 1e-3, "{seen:?}");
}

/// What the stopped preview shows equals what Play shows, on every tick:
/// for one field of every place a write lands, and for each new light and
/// camera field. Drawn fields compare the drawn frame or the overrides it
/// is drawn with; a sprite frame compares the sprite table; a camera's
/// Enabled the active camera; the rest compare the value the pane shows
/// beside the track with the value a script reads.
#[test]
fn the_preview_equals_play_for_every_place_a_write_lands_and_the_new_fields() {
    use rot_scene::timeline_preview::TimelinePreview;
    let mut chosen: Vec<&'static RuntimeField> = Vec::new();
    for entry in keyable_fields() {
        let new = matches!(
            (entry.component, entry.field),
            (
                "light",
                "kind.range"
                    | "kind.outer_degrees"
                    | "kind.shape.width"
                    | "kind.shape.height"
                    | "kind.shape.radius"
            ) | (
                "camera",
                "view.clip.near" | "view.clip.far" | "view.vertical_size"
            )
        );
        if new || !chosen.iter().any(|seen| seen.lands == entry.lands) {
            chosen.push(entry);
        }
    }
    let lands: std::collections::BTreeSet<WriteLands> =
        chosen.iter().map(|entry| entry.lands).collect();
    assert_eq!(lands.len(), 16, "{lands:?}");
    let mut problems = Vec::new();
    for entry in chosen {
        let at = format!("{}.{}", entry.component, entry.field);
        let base = field_scene(entry);
        let instance = base
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find(|part| part.id == subject(entry))
            .unwrap();
        let authored = property::read_field(instance, entry.field).unwrap();
        let (first, last) = keys(entry, &authored);
        let mut scene = keyed_scene(entry, first.clone(), last);
        let drawn = property::drawn(entry.lands);
        if !drawn {
            attach_lua(&mut scene, "subject", &reader(entry));
        }
        let timeline = director(&scene).clone();
        let mut preview = match TimelinePreview::new(&scene, &timeline, TICK) {
            Ok(preview) => preview,
            Err(error) => {
                problems.push(format!("{at}: no preview: {error}"));
                continue;
            }
        };
        let resolved = property::resolve_all(&scene, &timeline);
        let mut engine = engine();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut logged: BTreeMap<usize, String> = BTreeMap::new();
        for index in 0..=150usize {
            let time = (index as f64 * TICK).min(f64::from(SECONDS));
            let shown = match preview.sample(time) {
                Ok(shown) => shown,
                Err(error) => {
                    problems.push(format!("{at}: preview at {time}: {error}"));
                    break;
                }
            };
            engine.step(&mut runtime).unwrap();
            for log in runtime.take_script_logs() {
                if let Some((count, value)) = log.message.split_once(' ') {
                    logged.insert(count.parse().unwrap(), value.to_owned());
                }
            }
            let frame = runtime.draw_frame();
            let mismatch = match entry.lands {
                WriteLands::Light2dOverride => {
                    let lights = |frame: &rot_scene::SceneDrawFrame| {
                        frame.hierarchy().unwrap().lights_2d().to_vec()
                    };
                    (lights(&shown.frame) != lights(frame))
                        .then(|| format!("{:?} vs {:?}", lights(&shown.frame), lights(frame)))
                }
                WriteLands::FlareOverride => {
                    let flares = |frame: &rot_scene::SceneDrawFrame| {
                        frame.hierarchy().unwrap().flares().to_vec()
                    };
                    (flares(&shown.frame) != flares(frame))
                        .then(|| format!("{:?} vs {:?}", flares(&shown.frame), flares(frame)))
                }
                WriteLands::LightOverride => {
                    let light = |frame: &rot_scene::SceneDrawFrame| {
                        frame
                            .hierarchy()
                            .unwrap()
                            .lighting()
                            .light("light-component")
                            .cloned()
                    };
                    (light(&shown.frame) != light(frame))
                        .then(|| format!("{:?} vs {:?}", light(&shown.frame), light(frame)))
                }
                WriteLands::CameraFov | WriteLands::CameraLens => {
                    (shown.frame.camera_pose() != frame.camera_pose()).then(|| {
                        format!(
                            "{:?} vs {:?}",
                            shown.frame.camera_pose(),
                            frame.camera_pose()
                        )
                    })
                }
                WriteLands::CameraState => {
                    let active = |frame: &rot_scene::SceneDrawFrame| {
                        frame
                            .active_camera()
                            .map(|camera| camera.component_id.clone())
                    };
                    (active(&shown.frame) != active(frame))
                        .then(|| format!("{:?} vs {:?}", active(&shown.frame), active(frame)))
                }
                WriteLands::SpriteCommand => {
                    let cell = |frame: &rot_scene::SceneDrawFrame| {
                        frame.sprites().and_then(|table| {
                            table
                                .0
                                .get(&rot_scene::sprite::SpriteRenderer::material_id(
                                    "sprite_renderer-component",
                                ))
                                .and_then(|draw| draw.uv_transform)
                        })
                    };
                    (cell(&shown.frame) != cell(frame))
                        .then(|| format!("{:?} vs {:?}", cell(&shown.frame), cell(frame)))
                }
                WriteLands::MeshOverride | WriteLands::UiOverride => {
                    let enabled = vec![true; scene.objects.len()];
                    let previewed =
                        property::preview_overrides(&scene, &resolved, time as f32, &enabled);
                    let played = runtime.visual_overrides_snapshot().unwrap_or_default();
                    let id = subject(entry);
                    let same = match entry.lands {
                        WriteLands::MeshOverride => {
                            previewed.meshes.get(&id).and_then(|mesh| mesh.tint)
                                == played.meshes.get(&id).and_then(|mesh| mesh.tint)
                        }
                        _ => {
                            previewed.ui.get(&id).and_then(|ui| ui.color)
                                == played.ui.get(&id).and_then(|ui| ui.color)
                        }
                    };
                    (!same).then(|| format!("{previewed:?} vs {played:?}"))
                }
                // Not drawn: what the pane shows beside the track at this
                // time against what a script reads once Play shows it.
                _ => None,
            };
            if let Some(mismatch) = mismatch {
                problems.push(format!("{at} at {time}: {mismatch}"));
                break;
            }
        }
        if !drawn {
            let track = &timeline.property_tracks[0];
            let field = resolved[0].1.field;
            // The value beside the track at a time is the track's sample.
            let besides = |time: f32| track.sample(time, field).unwrap();
            let matches = (1..=4).find(|lag| {
                logged
                    .iter()
                    .filter(|(count, _)| **count > lag + 2 && **count - lag <= 120)
                    .all(|(count, text)| {
                        let time = ((count - lag) as f64 * TICK) as f32;
                        parse(text, &first).is_some_and(|read| close(&read, &besides(time)))
                    })
            });
            if matches.is_none() || logged.is_empty() {
                problems.push(format!(
                    "{at}: the pane's value and Play's differ: {:?}",
                    logged.iter().take(6).collect::<Vec<_>>()
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

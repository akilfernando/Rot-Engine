//! Visual Script Component Property values and Set Component Property run
//! against live components: a read gives the tick-start value, a set shows
//! on the next tick, numbers are held to their range, and a missing
//! component warns once while the script goes on.
use rot_assets::visual_script::{VariableType, COMPONENT_PROPERTIES};
use rot_scene::component_audio::AudioSource;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene, Geometry};
use rot_scene::game_ui::{UiCanvas, UiImage, UiRect, UiText};
use rot_scene::LightKind;

use crate::lua_component_tests::{empty_component_scene, simple_object};
use crate::visual_script_flow_tests::attach_visual;
use crate::{Engine, Limits};

fn add(scene: &mut ComponentScene, owner: &str, id: &str, kind: Component) {
    scene
        .objects
        .iter_mut()
        .find(|object| object.id == owner)
        .unwrap()
        .components
        .push(ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        });
}

/// The Console lines of `ticks` updates, as `Info 2` or `Warning ...`.
fn logs(scene: &ComponentScene, ticks: usize) -> Vec<String> {
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(scene, 0).unwrap();
    let mut lines = Vec::new();
    let mut take = |runtime: &mut crate::Runtime| {
        lines.extend(
            runtime
                .take_script_logs()
                .into_iter()
                .map(|log| format!("{:?} {}", log.level, log.message)),
        );
    };
    take(&mut runtime);
    for _ in 0..ticks {
        engine.step(&mut runtime).unwrap();
        take(&mut runtime);
    }
    lines
}

/// One update that logs each `(component, field)` and then sets it.
fn read_then_set(rows: &[(&str, &str, &str)]) -> String {
    let mut actions = Vec::new();
    for (component, field, _) in rows {
        actions.push(format!(
            r#"{{ "do": "log", "message": {{ "component": "{component}", "field": "{field}" }} }}"#
        ));
    }
    for (component, field, value) in rows {
        actions.push(format!(
            r#"{{ "do": "set_component_property", "component": "{component}", "field": "{field}", "value": {value} }}"#
        ));
    }
    format!(
        r#"{{ "events": [{{ "on": "update", "actions": [{}] }}] }}"#,
        actions.join(", ")
    )
}

fn infos(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| format!("Info {line}")).collect()
}

#[test]
fn every_property_reads_the_saved_value_and_a_set_shows_on_the_next_tick_held_to_its_range() {
    // The Light, Mesh Renderer and Audio Source on one object.
    let mut scene = empty_component_scene("properties");
    scene.objects.push(simple_object("subject", None));
    add(
        &mut scene,
        "subject",
        "light",
        Component::Light {
            color: [1.0, 1.0, 1.0],
            intensity: 2.0,
            kind: LightKind::Point {
                range: 5.0,
                shadow: Default::default(),
            },
        },
    );
    add(
        &mut scene,
        "subject",
        "mesh",
        Component::MeshRenderer {
            geometry: Geometry::Cube,
            tint: [0.5, 0.25, 1.0, 0.5],
            material: None,
            lod_levels: Vec::new(),
            cast_shadows: Default::default(),
            is_static: false,
        },
    );
    add(
        &mut scene,
        "subject",
        "source",
        Component::AudioSource(AudioSource {
            volume: 0.5,
            pitch: 1.5,
            looping: false,
            play_on_start: false,
            ..AudioSource::default()
        }),
    );
    // Out-of-range numbers: intensity 20 is held to 16, a colour channel to
    // 0..1, pitch 5 to 3 and volume -1 to 0.
    let rows = [
        ("light", "intensity", "20"),
        ("light", "color", "[2, 0.5, -1]"),
        ("mesh_renderer", "tint", "[0, 1, 0.25]"),
        ("audio_source", "volume", "-1"),
        ("audio_source", "pitch", "5"),
        ("audio_source", "looping", "true"),
    ];
    attach_visual(&mut scene, "subject", &read_then_set(&rows));
    let saved = ["2", "1, 1, 1", "0.5, 0.25, 1", "0.5", "1.5", "false"];
    let set = ["16", "1, 0.5, 0", "0, 1, 0.25", "0", "3", "true"];
    let expected: Vec<String> = infos(&saved)
        .into_iter()
        .chain(infos(&set))
        .chain(infos(&set))
        .collect();
    assert_eq!(logs(&scene, 3), expected);

    // An Image and a Text under a Canvas. Text takes any value as text.
    let mut scene = empty_component_scene("canvas");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("label", Some("canvas")),
    ]);
    add(
        &mut scene,
        "canvas",
        "canvas",
        Component::UiCanvas(UiCanvas::default()),
    );
    add(
        &mut scene,
        "label",
        "rect",
        Component::UiRect(UiRect::default()),
    );
    add(
        &mut scene,
        "label",
        "text",
        Component::UiText(UiText {
            text: "Saved".into(),
            ..UiText::default()
        }),
    );
    add(
        &mut scene,
        "label",
        "image",
        Component::UiImage(UiImage::default()),
    );
    let rows = [
        ("ui_image", "fill", "1.5"),
        ("ui_text", "text", r#"{ "calc": "add", "args": [1, 2] }"#),
    ];
    attach_visual(&mut scene, "label", &read_then_set(&rows));
    let expected: Vec<String> = infos(&["1", "Saved"])
        .into_iter()
        .chain(infos(&["1", "3"]))
        .collect();
    assert_eq!(logs(&scene, 2), expected);

    // Each row of the list is covered above, with a value of its type.
    let covered = [
        "intensity",
        "color",
        "tint",
        "volume",
        "pitch",
        "looping",
        "fill",
        "text",
    ];
    for row in COMPONENT_PROPERTIES {
        assert!(covered.contains(&row.field), "{} is not run", row.field);
        assert!(row.ty != VariableType::Object);
    }
}

#[test]
fn a_missing_component_warns_once_reads_the_default_and_the_script_goes_on() {
    let mut scene = empty_component_scene("missing");
    scene.objects.push(simple_object("crate", None));
    attach_visual(
        &mut scene,
        "crate",
        r#"{ "events": [{ "on": "update", "actions": [
            { "do": "set_component_property", "component": "light", "field": "intensity", "value": 3 },
            { "do": "log", "message": { "component": "light", "field": "intensity" } },
            { "do": "log", "message": { "component": "mesh_renderer", "field": "tint" } },
            { "do": "log", "message": "after" }
        ] }] }"#,
    );
    let tick = ["Info 0", "Info 0, 0, 0", "Info after"];
    let mut expected = vec![
        "Warning On Update › Set Component Property (events[0].actions[0]): crate has no Light component".to_owned(),
        tick[0].to_owned(),
        "Warning On Update › Log (events[0].actions[2].message): crate has no MeshRenderer component".to_owned(),
    ];
    expected.extend(tick[1..].iter().map(|line| (*line).to_owned()));
    expected.extend(tick.iter().map(|line| (*line).to_owned()));
    assert_eq!(logs(&scene, 2), expected);
}

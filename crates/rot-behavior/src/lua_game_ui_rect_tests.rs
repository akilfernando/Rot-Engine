//! A Rect Transform's position, size and opacity from a script.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance};
use rot_scene::game_ui::{UiCanvas, UiImage, UiRect};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, LiveComponentPatch};

/// A Canvas with a panel at Pos (10, 20) and size 200 by 100, and an
/// Image on it, driven by `script` on a separate object.
pub(super) fn scene(script: &str) -> rot_scene::component_scene::ComponentScene {
    let mut scene = empty_component_scene("rect-test");
    scene.objects.extend([
        simple_object("canvas", None),
        simple_object("panel", Some("canvas")),
        simple_object("driver", None),
    ]);
    scene.objects[0].components.push(ComponentInstance {
        id: "canvas-component".into(),
        enabled: true,
        kind: Component::UiCanvas(UiCanvas::default()),
    });
    scene.objects[1].components.extend([
        ComponentInstance {
            id: "panel-rect".into(),
            enabled: true,
            kind: Component::UiRect(UiRect {
                offset_min: [-90.0, -30.0],
                offset_max: [110.0, 70.0],
                ..UiRect::default()
            }),
        },
        ComponentInstance {
            id: "panel-image".into(),
            enabled: true,
            kind: Component::UiImage(UiImage::default()),
        },
    ]);
    attach_file_script(
        &mut scene,
        "driver",
        "driver",
        "driver-file",
        "Assets/Driver.lua",
        script,
        BTreeMap::new(),
    );
    scene
}

pub(super) fn logs(runtime: &crate::Runtime) -> Vec<String> {
    runtime
        .script_logs()
        .iter()
        .map(|log| log.message.clone())
        .collect()
}

/// The panel's Play values: position, size and opacity.
pub(super) fn play(runtime: &crate::Runtime) -> (Option<[f32; 2]>, Option<[f32; 2]>, Option<f32>) {
    let ui = runtime.draw_frame().ui().unwrap();
    ui.overrides
        .get("panel-rect")
        .map_or((None, None, None), |entry| {
            (entry.anchored, entry.size, entry.opacity)
        })
}

#[test]
fn position_size_and_opacity_read_the_inspector_units_and_set_them() {
    let scene = scene(
        r#"return { on_update = function(_, _, _, host)
            local rect = host.find("panel"):component("UiRect")
            if host.frame() == 1 then
                host.log(rect.position.x .. " " .. rect.position.y .. " "
                    .. rect.size.x .. " " .. rect.size.y .. " " .. rect.opacity)
                rect:set_position(-40, 5.5)
                rect:set_size(320, 48)
                rect:set_opacity(0.25)
                -- Read back in the same callback.
                host.log(rect.position.x .. " " .. rect.size.y .. " " .. rect.opacity)
            elseif host.frame() == 2 then
                host.log(rect.position.x .. " " .. rect.size.x .. " " .. rect.opacity)
            end
        end }"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    assert_eq!(
        logs(&runtime),
        ["10.0 20.0 200.0 100.0 1.0", "-40.0 48.0 0.25"]
    );
    assert_eq!(
        play(&runtime),
        (Some([-40.0, 5.5]), Some([320.0, 48.0]), Some(0.25))
    );
    // The draw plan's rectangle for the panel is the placed one.
    let ui = runtime.draw_frame().ui().unwrap();
    let row = ui
        .plan
        .layers
        .iter()
        .flat_map(|layer| &layer.rows)
        .find(|row| row.rect_id == "panel-rect")
        .unwrap();
    let placed = ui.row_rect(row).unwrap();
    assert_eq!(
        (placed.offset_min, placed.offset_max),
        ([-200.0, -18.5], [120.0, 29.5])
    );
    assert_eq!(ui.row_opacity(row), 0.25);
    engine.step(&mut runtime).unwrap();
    assert_eq!(logs(&runtime), ["-40.0 320.0 0.25"]);
    // A new Play starts from the authored values.
    let runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(play(&runtime), (None, None, None));
}

#[test]
fn out_of_range_values_are_errors() {
    for (call, problem) in [
        (
            "rect:set_opacity(1.5)",
            "UI opacity must be between 0 and 1",
        ),
        (
            "rect:set_opacity(-0.1)",
            "UI opacity must be between 0 and 1",
        ),
        (
            "rect:set_position(0/0, 1)",
            "set_position takes two finite numbers from -1000000 to 1000000",
        ),
        (
            "rect:set_size(2000000, 1)",
            "set_size takes two finite numbers from -1000000 to 1000000",
        ),
    ] {
        let scene = scene(&format!(
            r#"return {{ on_update = function(_, _, _, host)
                local rect = host.find("panel"):component("UiRect")
                {call}
            end }}"#
        ));
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(problem), "{call}: {}", error.message);
    }
}

#[test]
fn an_authored_edit_during_play_keeps_the_script_values_it_does_not_touch() {
    let scene = scene(
        r#"return { on_update = function(_, _, _, host)
            if host.frame() == 1 then
                local rect = host.find("panel"):component("UiRect")
                rect:set_position(5, 6)
                rect:set_size(70, 80)
                rect:set_opacity(0.5)
            end
        end }"#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let patch = |rect: UiRect| LiveComponentPatch {
        components: vec![(
            "panel".into(),
            ComponentInstance {
                id: "panel-rect".into(),
                enabled: true,
                kind: Component::UiRect(rect),
            },
        )],
        ..Default::default()
    };
    let authored = |_: &crate::Runtime| {
        let Component::UiRect(rect) = &scene.objects[1].components[0].kind else {
            panic!("a Rect Transform");
        };
        rect.clone()
    };
    // An authored opacity replaces the script's opacity; its position and
    // size stay.
    let rect = UiRect {
        opacity: 0.75,
        ..authored(&runtime)
    };
    engine
        .apply_live_patch(&mut runtime, &patch(rect.clone()))
        .unwrap();
    assert_eq!(play(&runtime), (Some([5.0, 6.0]), Some([70.0, 80.0]), None));
    // An authored move replaces the position and size.
    let moved = UiRect {
        offset_min: [0.0, 0.0],
        ..rect
    };
    engine
        .apply_live_patch(&mut runtime, &patch(moved.clone()))
        .unwrap();
    assert_eq!(play(&runtime), (None, None, None));
    // An edit of another component leaves the Rect Transform's values.
    engine.step(&mut runtime).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    engine.step(&mut runtime).unwrap();
    let image = LiveComponentPatch {
        components: vec![(
            "panel".into(),
            ComponentInstance {
                id: "panel-image".into(),
                enabled: true,
                kind: Component::UiImage(UiImage {
                    color: [0.5; 4],
                    ..UiImage::default()
                }),
            },
        )],
        ..Default::default()
    };
    engine.apply_live_patch(&mut runtime, &image).unwrap();
    assert_eq!(
        play(&runtime),
        (Some([5.0, 6.0]), Some([70.0, 80.0]), Some(0.5))
    );
}

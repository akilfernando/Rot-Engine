//! A Canvas in the world during Play: its controls run their scripts, its
//! values reach the frame that draws it, and it goes with its object.
use std::collections::BTreeMap;

use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};
use rot_scene::game_ui::world::UiWorldFrame;
use rot_scene::game_ui::{UiButton, UiCanvas, UiInput, UiRect, UiText};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime};

fn part(id: &str, kind: Component) -> ComponentInstance {
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind,
    }
}

/// A cart that drives along X with a canvas on it that has a button.
fn scene(cart: &str) -> ComponentScene {
    let mut scene = empty_component_scene("world-canvas-test");
    scene.objects.extend([
        simple_object("cart", None),
        simple_object("panel", Some("cart")),
        simple_object("open", Some("panel")),
    ]);
    scene.objects[1].components.push(part(
        "panel-canvas",
        Component::UiCanvas(UiCanvas {
            world: Some(Default::default()),
            ..Default::default()
        }),
    ));
    scene.objects[2].components.extend([
        part("open-rect", Component::UiRect(UiRect::default())),
        part(
            "open-text",
            Component::UiText(UiText {
                text: "Open".into(),
                ..Default::default()
            }),
        ),
        part("open-button", Component::UiButton(UiButton::default())),
    ]);
    for (object, name, source) in [
        (
            "open",
            "Assets/Open.lua",
            r#"return { on_click = function(_, _, host)
                host.self:component("UiText"):set_text("Opened")
            end }"#,
        ),
        ("cart", "Assets/Cart.lua", cart),
    ] {
        let binding = format!("{object}-script");
        let file = format!("{object}-file");
        attach_file_script(
            &mut scene,
            object,
            &binding,
            &file,
            name,
            source,
            BTreeMap::new(),
        );
    }
    scene
}

fn canvases(runtime: &Runtime) -> &UiWorldFrame {
    runtime.draw_frame().ui_world().unwrap()
}

#[test]
fn a_canvas_in_the_world_runs_its_buttons_and_moves_and_goes_with_its_object() {
    let cart = r#"return { on_update = function(transform, _, _, host)
        transform.translation[1] = host.frame()
        if host.frame() == 3 then host.find("panel"):set_enabled(false) end
        if host.frame() == 4 then host.find("panel"):set_enabled(true) end
        if host.frame() == 5 then host.destroy(host.find("panel")) end
    end }"#;
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene(cart), 0).unwrap();
    assert!(runtime.draw_frame().ui().is_none(), "nothing is on screen");
    let click = |engine: &mut Engine, runtime: &mut Runtime, id: &str| {
        engine
            .dispatch_game_ui(runtime, &UiInput::Click(id.into()), &Default::default())
            .unwrap()
    };
    assert!(click(&mut engine, &mut runtime, "open"));
    let shown = canvases(&runtime).overrides["open-text"].text.clone();
    assert_eq!(shown.as_deref(), Some("Opened"));
    assert!(!click(&mut engine, &mut runtime, "cart"), "not a button");

    let place = |runtime: &Runtime| {
        let frame = runtime.draw_frame().ui_world()?;
        frame.objects[0].map(|object| object.w_axis.x)
    };
    let mut places = Vec::new();
    for _ in 0..4 {
        engine.step(&mut runtime).unwrap();
        places.push(place(&runtime));
    }
    let start = places[0].unwrap();
    assert_eq!(places[1], Some(start + 1.0));
    assert_eq!(places[2], None, "disabled");
    assert_eq!(places[3], Some(start + 3.0));
    engine.step(&mut runtime).unwrap();
    assert!(runtime.draw_frame().ui_world().is_none(), "destroyed");
    assert!(!click(&mut engine, &mut runtime, "open"));
}

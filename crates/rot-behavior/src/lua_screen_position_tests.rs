//! `UiText:set_screen_position` and `UiImage:set_screen_position`.
use super::*;
use rot_scene::game_ui::{UiCanvas, UiImage, UiRect, UiText};

fn scene(script: &str) -> ComponentScene {
    let mut scene = empty_component_scene("placed");
    scene.objects.extend([
        simple_object("hud", None),
        simple_object("label", Some("hud")),
        simple_object("bar", Some("hud")),
        simple_object("controller", None),
    ]);
    let mut add = |owner: usize, id: &str, kind| {
        scene.objects[owner].components.push(ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        });
    };
    add(0, "canvas", Component::UiCanvas(UiCanvas::default()));
    add(1, "label-rect", Component::UiRect(UiRect::default()));
    add(1, "label-text", Component::UiText(UiText::default()));
    add(2, "bar-rect", Component::UiRect(UiRect::default()));
    add(2, "bar-image", Component::UiImage(UiImage::default()));
    attach_file_script(
        &mut scene,
        "controller",
        "controller-script",
        "controller-src",
        "Assets/Controller.lua",
        script,
        BTreeMap::new(),
    );
    scene
}

#[test]
fn a_placed_text_or_image_keeps_its_pixel_until_placed_again() {
    let scene = scene(
        r#"
        return { on_update = function(_, _, _, host)
            local text = host.find("label"):component("UiText")
            local image = host.find("bar"):component("UiImage")
            if host.frame() == 1 then
                text:set_screen_position(640.5, 360)
                image:set_screen_position(-20, 9000)
            elseif host.frame() == 2 then
                text:set_color({1, 0, 0})
            else
                text:set_screen_position(12, 34)
            end
        end }
        "#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    let position = |runtime: &crate::Runtime, id: &str| {
        runtime.draw_frame().ui().unwrap().overrides[id].position
    };
    engine.step(&mut runtime).unwrap();
    assert_eq!(position(&runtime, "label-text"), Some([640.5, 360.0]));
    // Off-screen pixels are kept; the painter clips them.
    assert_eq!(position(&runtime, "bar-image"), Some([-20.0, 9000.0]));
    engine.step(&mut runtime).unwrap();
    assert_eq!(position(&runtime, "label-text"), Some([640.5, 360.0]));
    engine.step(&mut runtime).unwrap();
    assert_eq!(position(&runtime, "label-text"), Some([12.0, 34.0]));
}

#[test]
fn bad_screen_positions_are_refused() {
    for call in [
        "set_screen_position()",
        "set_screen_position(1)",
        "set_screen_position('1', 2)",
        "set_screen_position(0/0, 2)",
        "set_screen_position(1, math.huge)",
        "set_screen_position(2000000, 1)",
    ] {
        let scene = scene(&format!(
            "return {{ on_update = function(_, _, _, host)
                host.find('label'):component('UiText'):{call}
            end }}"
        ));
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err().to_string();
        assert!(error.contains("set_screen_position"), "{call}: {error}");
    }
}

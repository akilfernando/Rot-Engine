//! On-Screen Control: its file form, where it may sit and when it shows.
use super::*;
use crate::component_scene::{ComponentInstance, ObjectNode};
use crate::input::{ActionPrompts, GamepadLabels, InputDevice, SessionBindings};

fn node(id: &str, parent: Option<&str>, components: Vec<Component>) -> ObjectNode {
    ObjectNode {
        id: id.into(),
        name: id.into(),
        parent: parent.map(str::to_owned),
        enabled: true,
        transform: Default::default(),
        tags: Vec::new(),
        layer: 0,
        layer_generation: 0,
        components: components
            .into_iter()
            .enumerate()
            .map(|(index, kind)| ComponentInstance {
                id: format!("{id}-{index}"),
                enabled: true,
                kind,
            })
            .collect(),
    }
}

fn scene(components: Vec<Component>) -> ComponentScene {
    let session = crate::Session::new(crate::Scene::empty("ui")).unwrap();
    let mut scene = ComponentScene::from_legacy(&session).unwrap();
    scene.objects = vec![
        node(
            "canvas",
            None,
            vec![Component::UiCanvas(UiCanvas::default())],
        ),
        node("stick", Some("canvas"), components),
    ];
    scene
}

fn rect() -> Component {
    Component::UiRect(UiRect::default())
}

fn control(value: UiOnScreenControl) -> Component {
    Component::UiOnScreenControl(value)
}

#[test]
fn an_on_screen_control_round_trips_and_checks_its_fields_and_its_object() {
    let button = UiOnScreenControl {
        control: UiOnScreenKind::Button,
        action: "jump".into(),
        touch_only: true,
        ..Default::default()
    };
    let saved = scene(vec![rect(), control(button.clone())]);
    let mut bytes = Vec::new();
    saved.write_json(&mut bytes).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains(r#""type": "ui_on_screen_control""#), "{text}");
    assert_eq!(ComponentScene::read_json(text.as_bytes()).unwrap(), saved);
    let plain = serde_json::to_value(UiOnScreenControl::default()).unwrap();
    assert_eq!(plain["control"], "stick");
    assert!(plain.get("touch_only").is_none(), "{plain}");
    assert_eq!(
        serde_json::from_str::<UiOnScreenControl>("{}").unwrap(),
        Default::default()
    );

    let refused = |components| {
        let error = scene(components).write_json(Vec::new()).unwrap_err();
        error.to_string()
    };
    let bad = |change: fn(&mut UiOnScreenControl)| {
        let mut value = button.clone();
        change(&mut value);
        refused(vec![rect(), control(value)])
    };
    assert!(bad(|value| value.color[0] = 1.5).contains("Invalid UI fields"));
    assert!(bad(|value| value.action = "no spaces".into()).contains("Invalid UI fields"));
    assert!(refused(vec![control(button.clone())]).contains("requires a Rect Transform"));
    for other in [
        Component::UiButton(UiButton::default()),
        Component::UiSlider(UiSlider::default()),
        Component::UiDropdown(UiDropdown::default()),
    ] {
        let error = refused(vec![rect(), control(button.clone()), other]);
        assert!(error.contains("cannot share an object"), "{error}");
    }
}

#[test]
fn a_canvas_with_only_a_control_takes_the_pointer_and_has_no_buttons() {
    let scene = scene(vec![
        rect(),
        control(UiOnScreenControl {
            touch_only: true,
            ..Default::default()
        }),
    ]);
    let hierarchy = scene.validate().unwrap();
    let mut frame = UiFrame {
        plan: UiDrawPlan::new(&scene, &hierarchy).unwrap(),
        overrides: Arc::default(),
        strings: Arc::default(),
        language: Arc::default(),
        prompts: Arc::default(),
        direction: Default::default(),
    };
    assert!(frame.takes_pointer() && !frame.has_buttons());
    let UiElement::OnScreen { id, value } = &frame.plan.layers[0].rows[0].elements[0].clone()
    else {
        panic!("a control");
    };
    assert_eq!(id, "stick-1");
    // Shown to the author, and in Play only to a player who touches.
    assert!(frame.shows_control(value));
    let bindings = SessionBindings::new(Default::default());
    for (device, shown) in [
        (InputDevice::Keyboard, false),
        (InputDevice::Gamepad, false),
        (InputDevice::Touch, true),
    ] {
        let prompts = ActionPrompts::new(&bindings, device, GamepadLabels::default(), &|_| None);
        frame.prompts = Arc::new(prompts.clone());
        assert_eq!(frame.shows_control(value), shown, "{device:?}");
        assert!(frame.shows_control(&UiOnScreenControl::default()));
        frame.prompts = Arc::new(prompts.without_player());
        assert!(frame.shows_control(value), "{device:?}");
    }
}

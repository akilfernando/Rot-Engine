use super::super::*;
use serde_json::json;
use std::sync::Arc;

fn bindings() -> SessionBindings {
    SessionBindings::new(
        serde_json::from_value(json!({
            "jump": {"kind": {"type": "button", "keys": ["space", "j"],
                "gamepad_buttons": ["south", "east"]}},
            "fire": {"kind": {"type": "button", "mouse_buttons": ["left"], "keys": []}},
            "map": {"kind": {"type": "button", "keys": [], "gamepad_buttons": ["select"]}},
            "none": {"kind": {"type": "button", "keys": []}},
            "steer": {"kind": {"type": "axis1d", "negative": ["a", "arrow_left"],
                "positive": ["d", "arrow_right"], "gamepad": "left_x"}},
            "gas": {"kind": {"type": "axis1d", "negative": [], "positive": ["w"],
                "gamepad": "right_trigger"}},
            "zoom": {"kind": {"type": "axis1d", "negative": [], "positive": [],
                "mouse": "scroll"}},
            "move": {"kind": {"type": "axis2d", "up": ["w", "arrow_up"], "down": ["s"],
                "left": ["a"], "right": ["d"], "stick": "left"}},
            "look": {"kind": {"type": "axis2d", "up": [], "down": [], "left": [], "right": [], "mouse": true, "stick": "right"}}
        }))
        .unwrap(),
    )
}

fn named(bindings: &SessionBindings, action: &str, device: InputDevice) -> Option<String> {
    bindings.prompt(action, device, GamepadLabels::Neutral, &|_| None)
}

#[test]
fn a_prompt_is_the_first_source_on_the_device_in_use() {
    let bindings = bindings();
    for (action, keyboard, gamepad) in [
        ("jump", "Space", "South"),
        ("steer", "A/D", "Left Stick X"),
        ("gas", "W", "Right Trigger"),
        ("move", "W/A/S/D", "Left Stick"),
        ("look", "Mouse", "Right Stick"),
        // Only one device has a source: both prompts name it.
        ("fire", "Left Mouse", "Left Mouse"),
        ("zoom", "Scroll Wheel", "Scroll Wheel"),
        ("map", "Select", "Select"),
    ] {
        assert_eq!(
            named(&bindings, action, InputDevice::Keyboard).as_deref(),
            Some(keyboard),
            "{action}"
        );
        assert_eq!(
            named(&bindings, action, InputDevice::Gamepad).as_deref(),
            Some(gamepad),
            "{action}"
        );
    }
    assert_eq!(named(&bindings, "none", InputDevice::Keyboard), None);
    assert_eq!(named(&bindings, "jmup", InputDevice::Keyboard), None);

    let prompts = ActionPrompts::new(
        &bindings,
        InputDevice::Gamepad,
        GamepadLabels::Xbox,
        &|_| None,
    );
    assert_eq!(prompts.get("jump"), Some("A"));
    assert_eq!(prompts.get("none"), None);
}

#[test]
fn a_rebound_action_shows_its_new_source() {
    let mut keys = KeyEventAccumulator::with_bindings(Arc::new(bindings())).unwrap();
    let mut rebind = |action: &str, slot, input| {
        keys.binding_command(BindingCommand::Capture(CaptureTarget {
            action: action.into(),
            slot,
        }));
        keys.physical_event(input, true);
        let change = keys.take_devices().binding_change.expect("captured");
        keys.commit_binding_change(change);
        keys.effective_bindings()
    };
    let bound = rebind("jump", 1, PhysicalInput::Key(InputKey::K));
    let name = |bound: &SessionBindings, action, device| named(bound, action, device).unwrap();
    assert_eq!(name(&bound, "jump", InputDevice::Keyboard), "K");
    assert_eq!(name(&bound, "jump", InputDevice::Gamepad), "South");
    let bound = rebind("jump", 3, PhysicalInput::Gamepad(GamepadButton::North));
    assert_eq!(name(&bound, "jump", InputDevice::Gamepad), "North");
    // One direction of an axis.
    let bound = rebind("steer", 1, PhysicalInput::Key(InputKey::Q));
    assert_eq!(name(&bound, "steer", InputDevice::Keyboard), "Q/D");
}

#[test]
fn each_label_set_names_every_pad_control() {
    use GamepadLabels::{Neutral, Nintendo, PlayStation, Xbox};
    let table = [
        (Neutral, "South,East,West,North,Left Shoulder,Right Shoulder,Left Stick Click,Right Stick Click,Start,Select", "Left Trigger,Right Trigger"),
        (Xbox, "A,B,X,Y,LB,RB,LS,RS,Menu,View", "LT,RT"),
        (PlayStation, "Cross,Circle,Square,Triangle,L1,R1,L3,R3,Options,Create", "L2,R2"),
        (Nintendo, "B,A,Y,X,L,R,Left Stick Click,Right Stick Click,Plus,Minus", "ZL,ZR"),
    ];
    assert_eq!(table.map(|(labels, ..)| labels), GamepadLabels::ALL);
    for (labels, buttons, triggers) in table {
        let named = |buttons: &[GamepadButton]| {
            let names: Vec<_> = buttons.iter().map(|&b| labels.button(b)).collect();
            names.join(",")
        };
        let (face, dpad) = GamepadButton::ALL.split_at(10);
        assert_eq!(named(face), buttons);
        assert_eq!(named(dpad), "D-Pad Up,D-Pad Down,D-Pad Left,D-Pad Right");
        let axes: Vec<_> = GamepadAxis::ALL.iter().map(|&a| labels.axis(a)).collect();
        assert_eq!(axes[4..].join(","), triggers);
        assert_eq!(axes[0], "Left Stick X");
        // The neutral names are the ones a list of bindings already shows.
        if labels == Neutral {
            for &button in GamepadButton::ALL {
                assert_eq!(
                    BindingSource::GamepadButton(button).name(),
                    format!("Gamepad {}", labels.button(button))
                );
            }
        }
    }
}

#[test]
fn a_project_string_translates_a_name() {
    let bindings = bindings();
    let strings: BTreeMap<String, String> = [
        ("input.key.space", "Leertaste"),
        ("input.gamepad.south", "Unten"),
        ("input.stick.left", "Linker Stick"),
        ("input.mouse.left", "Linke Maustaste"),
        ("input.key.d", "Rechts"),
        ("input.key.w", ""),
    ]
    .map(|(key, text)| (key.into(), text.into()))
    .into();
    let named = |action, device| {
        bindings
            .prompt(action, device, GamepadLabels::Xbox, &|key| {
                strings.get(key).cloned()
            })
            .unwrap()
    };
    assert_eq!(named("jump", InputDevice::Keyboard), "Leertaste");
    assert_eq!(named("jump", InputDevice::Gamepad), "Unten");
    assert_eq!(named("move", InputDevice::Gamepad), "Linker Stick");
    assert_eq!(named("fire", InputDevice::Keyboard), "Linke Maustaste");
    // An empty string is a missing translation.
    assert_eq!(named("move", InputDevice::Keyboard), "W/A/S/Rechts");
}

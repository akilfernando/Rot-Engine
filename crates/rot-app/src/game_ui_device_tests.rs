use super::*;
use crate::{GameUiNavigation, NativeActionInput};
use rot_scene::{
    game_ui::{
        ButtonEntry, UiButton, UiDrawPlan, UiFrame, UiInput, UiLayer, UiRect, UiRow, UiSession,
    },
    input::{GamepadButton, InputDevice, KeyEventAccumulator, NativeInputFrame},
};
use std::sync::Arc;

/// A 200 by 200 screen that is all one Button.
fn screen() -> UiFrame {
    let row = UiRow {
        owner_index: 0,
        rect_id: "play-rect".into(),
        layout_controlled: false,
        parent: None,
        rect: Some(UiRect {
            anchor_min: [0.0; 2],
            anchor_max: [1.0; 2],
            ..UiRect::default()
        }),
        elements: Vec::new(),
        button: Some(ButtonEntry {
            id: "play-button".into(),
            owner: "play".into(),
            style: UiButton::default(),
            slider: None,
            input: None,
            toggle: None,
            dropdown: None,
        }),
        scroll: None,
        clip: None,
        mirrored: false,
    };
    UiFrame {
        plan: Arc::new(UiDrawPlan {
            layers: vec![UiLayer {
                safe_area: false,
                canvas: "menu".into(),
                order: 0,
                reference_height: 200.0,
                rows: vec![row],
                mirror: false,
            }],
            has_buttons: true,
        }),
        overrides: Arc::default(),
        strings: Arc::default(),
        language: Arc::default(),
        prompts: Arc::default(),
        direction: Default::default(),
    }
}

/// One frame of a host: the Canvas first, then what Input Actions get.
fn frame(
    ctx: &egui::Context,
    nav: &mut GameUiNavigation,
    native: &mut NativeActionInput,
    draw: &UiFrame,
    events: Vec<egui::Event>,
    pad: Vec<GamepadEvent>,
) -> (Vec<UiInput>, NativeInputFrame) {
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(200.0));
    let mut pad = GamepadFrame {
        connected: true,
        events: pad,
        ..Default::default()
    };
    let mut output = None;
    let mut drawn = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(rect),
            events,
            ..Default::default()
        },
        |ui| {
            let taken = nav.interact(
                ui,
                rect,
                Some(draw),
                &UiSession::default(),
                Some(&mut pad),
                true,
                true,
                false,
            );
            let mut input = native.frame(ui.ctx(), Some(rect));
            input.gamepad = Some(pad.clone());
            output = Some((taken.events, input));
        },
    );
    drawn.textures_delta.clear();
    output.unwrap()
}

#[test]
fn a_menu_that_takes_the_input_still_switches_the_device() {
    let ctx = egui::Context::default();
    let (mut nav, mut native) = (GameUiNavigation::default(), NativeActionInput::default());
    let draw = screen();
    let mut keys = KeyEventAccumulator::new(Default::default()).unwrap();
    let press = |button, pressed| GamepadEvent::Button(button, pressed);
    let key = |key, pressed| egui::Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let mut step = |events, pad| {
        let (clicks, input) = frame(&ctx, &mut nav, &mut native, &draw, events, pad);
        let kept = input.gamepad.as_ref().unwrap().events.len() + input.transitions.len();
        keys.native_frame(&input);
        (clicks.len(), kept, keys.input_device())
    };
    // The Button takes focus on the first press and is clicked by the next.
    step(vec![], vec![press(GamepadButton::DpadDown, true)]);
    step(vec![], vec![press(GamepadButton::DpadDown, false)]);
    let (clicks, kept, device) = step(vec![], vec![press(GamepadButton::South, true)]);
    assert_eq!((clicks, kept), (1, 0), "the Button took South");
    assert_eq!(device, InputDevice::Gamepad);
    step(vec![], vec![press(GamepadButton::South, false)]);
    // A frame with no input changes nothing.
    assert_eq!(step(vec![], vec![]).2, InputDevice::Gamepad);
    let (clicks, kept, device) = step(vec![key(egui::Key::Enter, true)], vec![]);
    assert_eq!((clicks, kept), (1, 0), "the Button took Enter");
    assert_eq!(device, InputDevice::Keyboard);
    // A stick pushed for focus, then one that only drifts.
    let stick = |value| vec![GamepadEvent::Axis(GamepadAxis::LeftY, value)];
    assert_eq!(step(vec![], stick(0.1)).2, InputDevice::Keyboard);
    let (_, kept, device) = step(vec![], stick(0.6));
    assert_eq!((kept, device), (0, InputDevice::Gamepad));
}

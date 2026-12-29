//! On-Screen Controls through whole window frames: fingers, the mouse and
//! what the game's actions read. The events are made here, not by a screen.
use super::*;
use crate::native_touch::tests::{seen, top_control, Window, CONTENT};
use crate::native_touch::FingerId;
use egui::pos2;
use egui::TouchPhase::{Cancel, End, Move, Start};
use rot_scene::game_ui::{UiElement, UiRect, UiRow};
use rot_scene::input::{
    ActionPrompts, ActionValue, GamepadLabels, InputDevice, InputSettings, KeyEventAccumulator,
    SessionBindings, TouchPhase, ValidatedActionFrame,
};
use std::sync::Arc;

/// A stick over the left half of the lower 100 points and a button over the
/// right half, on `top_control`'s Canvas of 200 by 200 points.
fn controls(change: impl Fn(&mut UiOnScreenControl)) -> UiFrame {
    let mut frame = top_control(None);
    let plan = Arc::make_mut(&mut frame.plan);
    let place = |id: &str, left: f32, value: UiOnScreenControl| UiRow {
        rect_id: format!("{id}-rect"),
        rect: Some(UiRect {
            anchor_min: [left, 0.0],
            anchor_max: [left + 0.5, 0.5],
            offset_min: [0.0; 2],
            offset_max: [0.0; 2],
            ..UiRect::default()
        }),
        elements: vec![UiElement::OnScreen {
            id: id.into(),
            value,
        }],
        button: None,
        ..plan.layers[0].rows[0].clone()
    };
    let value = |control, action: &str| {
        let mut value = UiOnScreenControl {
            control,
            action: action.into(),
            ..Default::default()
        };
        change(&mut value);
        value
    };
    let rows = [
        place("stick", 0.0, value(UiOnScreenKind::Stick, "move")),
        place("button", 0.5, value(UiOnScreenKind::Button, "jump")),
    ];
    plan.layers[0].rows.extend(rows);
    frame
}

/// The middles of the two discs, 50 points in radius.
const STICK: Pos2 = Pos2::new(CONTENT.min.x + 50.0, CONTENT.max.y - 50.0);
const BUTTON: Pos2 = Pos2::new(CONTENT.min.x + 150.0, CONTENT.max.y - 50.0);
const FREE: Pos2 = Pos2::new(CONTENT.min.x + 100.0, CONTENT.min.y + 60.0);

fn window(frame: UiFrame) -> Window {
    let mut window = Window::new(Some(frame));
    let actions = serde_json::from_value(serde_json::json!({
        "fire": {"kind": {"type":"button","keys":[],"mouse_buttons":["left"]}},
        "look": {"kind": {"type":"axis1d","negative":[],"positive":[],"mouse":"x"}},
        "jump": {"kind": {"type":"button","keys":["space"]}},
        "move": {"kind": {"type":"axis2d","up":["w"],"down":["s"],"left":["a"],"right":["d"]}}
    }))
    .unwrap();
    window.keys = KeyEventAccumulator::new(actions).unwrap();
    window.keys.set_settings(InputSettings {
        gamepad_dead_zone: 0.0,
        ..Default::default()
    });
    window
}

fn stick(frame: &ValidatedActionFrame) -> [f64; 2] {
    match frame.get("move") {
        Some(ActionValue::Axis2d { x, y }) => {
            [(x * 100.0).round() / 100.0, (y * 100.0).round() / 100.0]
        }
        other => panic!("{other:?}"),
    }
}

/// Held, pressed and released.
fn button(frame: &ValidatedActionFrame, id: &str) -> (bool, bool, bool) {
    match frame.get(id) {
        Some(ActionValue::Button(state)) => (state.held, state.pressed, state.released),
        other => panic!("{other:?}"),
    }
}

fn mouse(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

const REST: (bool, bool, bool) = (false, false, false);

#[test]
fn a_stick_and_a_button_each_keep_their_own_finger() {
    let mut window = window(controls(|_| {}));
    let frame = window.touch(&[(1, Start, STICK), (2, Start, BUTTON)]);
    assert_eq!(stick(&frame), [0.0, 0.0]);
    assert_eq!(button(&frame, "jump"), (true, true, false));
    // Both are marked, and neither is the mouse or a click for the game.
    let marks: Vec<_> = seen(&frame).iter().map(|t| (t.0, t.4, t.5)).collect();
    assert_eq!(marks, [(1, true, false), (2, true, false)]);
    assert_eq!(button(&frame, "fire"), REST);
    // The stick follows its finger, up is up, and the button does not mind.
    let frame = window.touch(&[(1, Move, STICK + Vec2::new(25.0, -25.0))]);
    assert_eq!(stick(&frame), [0.5, 0.5]);
    assert_eq!(button(&frame, "jump"), (true, false, false));
    // Off the disc, over the button and out of the window it stays the
    // stick's, at the rim.
    for (place, value) in [
        (BUTTON, [1.0, 0.0]),
        (STICK + Vec2::new(0.0, 500.0), [0.0, -1.0]),
    ] {
        let frame = window.touch(&[(1, Move, place)]);
        assert_eq!(stick(&frame), value);
        assert_eq!(button(&frame, "jump"), (true, false, false));
    }
    let frame = window.touch(&[(2, End, FREE)]);
    assert_eq!(button(&frame, "jump"), (false, false, true));
    assert_eq!(stick(&frame), [0.0, -1.0]);
    // Taken away by the system, it lets go like a lifted one.
    let frame = window.touch(&[(1, Cancel, STICK)]);
    assert_eq!(stick(&frame), [0.0, 0.0]);
    assert!(window.clicks.is_empty());
}

#[test]
fn a_control_takes_one_finger_and_leaves_the_others_to_the_game() {
    let mut window = window(controls(|_| {}));
    // The first finger is on the game: the mouse, as without controls.
    let frame = window.touch(&[(1, Start, FREE)]);
    assert_eq!(button(&frame, "fire"), (true, true, false));
    let frame = window.touch(&[
        (2, Start, STICK + Vec2::new(25.0, 0.0)),
        (3, Start, STICK - Vec2::new(25.0, 0.0)),
        (4, Start, FREE),
    ]);
    // The third finger is on the stick too, but the second has it.
    assert_eq!(stick(&frame), [0.5, 0.0]);
    let marks: Vec<_> = seen(&frame).iter().map(|t| (t.0, t.4, t.5)).collect();
    assert_eq!(
        marks,
        [
            (1, false, true),
            (2, true, false),
            (3, true, false),
            (4, false, false)
        ]
    );
    let frame = window.touch(&[(2, End, STICK), (3, Move, STICK)]);
    assert_eq!(stick(&frame), [0.0, 0.0], "the third never has it");
    assert_eq!(button(&frame, "fire"), (true, false, false));
    // The corner of a disc's square is the game's.
    let corner = STICK + Vec2::new(-45.0, -45.0);
    let frame = window.touch(&[(5, Start, corner)]);
    assert!(!seen(&frame).last().unwrap().4);
    assert_eq!(window.keys.input_device(), InputDevice::Touch);
}

#[test]
fn a_tap_within_a_frame_presses_once() {
    let mut window = window(controls(|_| {}));
    let frame = window.touch(&[(1, Start, BUTTON), (1, End, BUTTON)]);
    assert_eq!(button(&frame, "jump"), (false, true, true));
    let phases = |frame: &ValidatedActionFrame| -> Vec<TouchPhase> {
        seen(frame).iter().map(|t| t.1).collect()
    };
    assert_eq!(phases(&frame), [TouchPhase::Began]);
    let frame = window.touch(&[]);
    assert_eq!(button(&frame, "jump"), REST);
    assert_eq!(phases(&frame), [TouchPhase::Ended]);
}

#[test]
fn the_mouse_works_the_controls_and_does_not_click_the_game() {
    let mut window = window(controls(|_| {}));
    window.frame(vec![egui::Event::PointerMoved(STICK), mouse(STICK, true)]);
    window.frame(vec![egui::Event::PointerMoved(
        STICK + Vec2::new(-50.0, 0.0),
    )]);
    let frame = window.keys.take_snapshot();
    assert_eq!(stick(&frame), [-1.0, 0.0]);
    assert_eq!(button(&frame, "fire"), REST);
    assert!(frame.touches().is_empty());
    // Let go outside the window.
    window.frame(vec![
        egui::Event::PointerGone,
        mouse(pos2(-9.0, -9.0), false),
    ]);
    let frame = window.keys.take_snapshot();
    assert_eq!(stick(&frame), [0.0, 0.0]);
    assert_eq!(button(&frame, "fire"), REST);
    window.frame(vec![mouse(BUTTON, true)]);
    window.frame(vec![mouse(BUTTON, false)]);
    let frame = window.keys.take_snapshot();
    assert_eq!(button(&frame, "jump"), (false, true, true));
    // And a press beside them is the game's.
    window.frame(vec![mouse(FREE, true)]);
    assert_eq!(
        button(&window.keys.take_snapshot(), "fire"),
        (true, true, false)
    );
}

#[test]
fn a_held_control_that_goes_away_lets_go() {
    let gone = |change: fn(&mut Window)| {
        let mut window = window(controls(|_| {}));
        let frame = window.touch(&[
            (1, Start, STICK),
            (2, Start, BUTTON),
            (1, Move, STICK + Vec2::new(50.0, 0.0)),
        ]);
        assert_eq!(stick(&frame), [1.0, 0.0]);
        change(&mut window);
        let frame = window.touch(&[]);
        assert_eq!(stick(&frame), [0.0, 0.0]);
        assert_eq!(button(&frame, "jump"), (false, false, true));
        // Back on screen, the fingers still there do not take it again.
        window.canvas = Some(controls(|_| {}));
        let frame = window.touch(&[(1, Move, STICK + Vec2::new(40.0, 0.0))]);
        assert_eq!(stick(&frame), [0.0, 0.0]);
        window.touch(&[(1, End, STICK), (2, End, BUTTON)]);
        let frame = window.touch(&[(3, Start, STICK + Vec2::new(25.0, 0.0))]);
        assert_eq!(stick(&frame), [0.5, 0.0]);
    };
    // Its object is disabled or destroyed.
    gone(|window| {
        let frame = window.canvas.as_mut().unwrap();
        Arc::make_mut(&mut frame.plan).layers[0].rows.truncate(1);
    });
    // The whole Canvas is gone, and nothing looks at the Canvas any more.
    gone(|window| window.canvas = None);
    // It is faded out.
    gone(|window| {
        let frame = window.canvas.as_mut().unwrap();
        for row in &mut Arc::make_mut(&mut frame.plan).layers[0].rows[1..] {
            row.rect.as_mut().unwrap().opacity = 0.0;
        }
    });
    // Its action is another one now.
    gone(|window| {
        window.canvas = Some(controls(|value| value.action = "other".into()));
    });
}

#[test]
fn a_canvas_control_over_a_stick_takes_the_press() {
    // The menu button now covers the lower half as well.
    let covered = |last: bool| {
        let mut frame = controls(|_| {});
        let rows = &mut Arc::make_mut(&mut frame.plan).layers[0].rows;
        rows[0].rect.as_mut().unwrap().anchor_min = [0.0, 0.0];
        if last {
            rows.rotate_left(1);
        }
        frame
    };
    for last in [false, true] {
        let mut window = window(covered(last));
        let frame = window.touch(&[(1, Start, BUTTON)]);
        assert_eq!(button(&frame, "jump").0, !last);
        window.touch(&[(1, End, BUTTON)]);
        assert_eq!(window.clicks.len(), usize::from(last));
    }
}

#[test]
fn a_touch_only_control_shows_and_works_for_touch_alone() {
    let mut window = window(controls(|value| value.touch_only = true));
    let bindings = SessionBindings::new(Default::default());
    let prompts = |device| {
        let names = ActionPrompts::new(&bindings, device, GamepadLabels::default(), &|_| None);
        Arc::new(names)
    };
    window.canvas.as_mut().unwrap().prompts = prompts(InputDevice::Keyboard);
    let frame = window.touch(&[(1, Start, BUTTON)]);
    assert_eq!(button(&frame, "jump"), REST);
    assert!(!seen(&frame)[0].4, "the finger is the game's");
    window.touch(&[(1, End, BUTTON)]);
    window.canvas.as_mut().unwrap().prompts = prompts(InputDevice::Touch);
    let frame = window.touch(&[(2, Start, BUTTON)]);
    assert_eq!(button(&frame, "jump"), (true, true, false));
}

#[test]
fn the_latch_lets_go_of_what_a_frame_does_not_name() {
    let context = egui::Context::default();
    let mut heard = Heard::default();
    let id: FingerId = (egui::TouchDeviceId(1), egui::TouchId(1));
    let run = |body: &mut dyn FnMut(&egui::Context)| {
        let mut output = context.run_ui(Default::default(), |ui| body(ui.ctx()));
        output.textures_delta.clear();
    };
    let mut nav = GameUiNavigation::default();
    let value = UiOnScreenControl {
        action: "move".into(),
        ..Default::default()
    };
    nav.on_screen.add("stick", &value, CONTENT, CONTENT, 0);
    run(&mut |ctx| {
        assert!(nav.finger_on_control(id, Start, CONTENT.center(), true));
        assert!(nav.on_screen.note(ctx));
        assert!(matches!(
            &heard.frame(ctx)[..],
            [OnScreenEvent::Down { .. }]
        ));
    });
    run(&mut |ctx| {
        assert!(nav.on_screen.note(ctx));
        assert!(heard.frame(ctx).is_empty(), "held on");
    });
    run(&mut |ctx| {
        assert!(matches!(&heard.frame(ctx)[..], [OnScreenEvent::Up { .. }]));
    });
    run(&mut |ctx| assert!(heard.frame(ctx).is_empty()));
}

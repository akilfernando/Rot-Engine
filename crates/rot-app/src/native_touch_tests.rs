//! Fingers through the Canvas and into one tick, with the events the window
//! toolkit sends for them. No screen was touched.
use super::*;
use crate::{GameUiNavigation, NativeActionInput};
use egui::{pos2, Event, Pos2, Rect, Vec2};
use rot_scene::{
    game_ui::{
        ButtonEntry, UiButton, UiDrawPlan, UiFrame, UiInput, UiLayer, UiRect, UiRow, UiSession,
        UiSlider,
    },
    input::{
        ActionValue, InputDevice, KeyEventAccumulator, NativeInputFrame, TouchPhase,
        ValidatedActionFrame,
    },
};
use std::sync::Arc;

/// Sends what `egui-winit` sends for fingers: the touch, and the mouse for
/// the first one down.
#[derive(Default)]
pub(crate) struct Toolkit {
    pointer: Option<u64>,
}

impl Toolkit {
    pub(crate) fn send(&mut self, id: u64, phase: egui::TouchPhase, pos: Pos2) -> Vec<Event> {
        use egui::TouchPhase::*;
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut events = vec![Event::Touch {
            device_id: egui::TouchDeviceId(7),
            id: egui::TouchId(id),
            phase,
            pos,
            force: None,
        }];
        if self.pointer.is_none() || self.pointer == Some(id) {
            match phase {
                Start => {
                    self.pointer = Some(id);
                    events.extend([Event::PointerMoved(pos), button(true)]);
                }
                Move => events.push(Event::PointerMoved(pos)),
                End => {
                    self.pointer = None;
                    events.extend([button(false), Event::PointerGone]);
                }
                Cancel => {
                    self.pointer = None;
                    events.push(Event::PointerGone);
                }
            }
        }
        events
    }
}

/// A Canvas with one control along the top 40 points of the content.
pub(crate) fn top_control(slider: Option<UiSlider>) -> UiFrame {
    let row = UiRow {
        owner_index: 0,
        rect_id: "menu-rect".into(),
        layout_controlled: false,
        parent: None,
        rect: Some(UiRect {
            anchor_min: [0.0, 0.8],
            anchor_max: [1.0, 1.0],
            offset_min: [0.0; 2],
            offset_max: [0.0; 2],
            ..UiRect::default()
        }),
        elements: Vec::new(),
        button: Some(ButtonEntry {
            id: "menu-button".into(),
            owner: "menu".into(),
            style: UiButton::default(),
            slider,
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
                canvas: "hud".into(),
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

/// A window of 300 by 220 points whose Game content is 200 by 200 points
/// at (50, 10).
pub(crate) struct Window {
    ctx: egui::Context,
    pub(crate) toolkit: Toolkit,
    pub(crate) native: NativeActionInput,
    pub(crate) nav: GameUiNavigation,
    pub(crate) keys: KeyEventAccumulator,
    pub(crate) canvas: Option<UiFrame>,
    pub(crate) clicks: Vec<UiInput>,
}

pub(crate) const CONTENT: Rect = Rect::from_min_max(pos2(50.0, 10.0), pos2(250.0, 210.0));

impl Window {
    pub(crate) fn new(canvas: Option<UiFrame>) -> Self {
        let actions = serde_json::from_value(serde_json::json!({
            "fire": {"kind": {"type":"button","keys":[],"mouse_buttons":["left"]}},
            "look": {"kind": {"type":"axis1d","negative":[],"positive":[],"mouse":"x"}}
        }))
        .unwrap();
        Self {
            ctx: egui::Context::default(),
            toolkit: Toolkit::default(),
            native: NativeActionInput::default(),
            nav: GameUiNavigation::default(),
            keys: KeyEventAccumulator::new(actions).unwrap(),
            canvas,
            clicks: Vec::new(),
        }
    }

    /// One window frame: the Canvas, then Input Actions.
    pub(crate) fn frame(&mut self, events: Vec<Event>) -> NativeInputFrame {
        let mut input = None;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(300.0, 220.0))),
                events,
                ..Default::default()
            },
            |ui| {
                if self.canvas.is_some() {
                    let taken = self.nav.interact(
                        ui,
                        CONTENT,
                        self.canvas.as_ref(),
                        &UiSession::default(),
                        None,
                        true,
                        true,
                        false,
                    );
                    self.clicks.extend(taken.events);
                }
                input = Some(self.native.frame(ui.ctx(), Some(CONTENT)));
            },
        );
        output.textures_delta.clear();
        let input = input.unwrap();
        self.keys.native_frame(&input);
        input
    }

    pub(crate) fn touch(
        &mut self,
        fingers: &[(u64, egui::TouchPhase, Pos2)],
    ) -> ValidatedActionFrame {
        let mut events = Vec::new();
        for &(id, phase, pos) in fingers {
            events.extend(self.toolkit.send(id, phase, pos));
        }
        self.frame(events);
        self.keys.take_snapshot()
    }
}

/// `(id, phase, x, y, ui, mouse)` of each finger.
pub(crate) fn seen(frame: &ValidatedActionFrame) -> Vec<(u8, TouchPhase, f32, f32, bool, bool)> {
    let touches = frame.touches().iter();
    touches
        .map(|t| (t.id, t.phase, t.x, t.y, t.ui, t.mouse))
        .collect()
}

fn fire(frame: &ValidatedActionFrame) -> (bool, bool, bool) {
    match frame.get("fire") {
        Some(ActionValue::Button(state)) => (state.held, state.pressed, state.released),
        other => panic!("{other:?}"),
    }
}

fn look(frame: &ValidatedActionFrame) -> f64 {
    match frame.get("look") {
        Some(ActionValue::Axis1d { value }) => *value,
        other => panic!("{other:?}"),
    }
}

use egui::TouchPhase::{Cancel, End, Move, Start};
use TouchPhase::{Began, Cancelled, Ended, Moved};

#[test]
fn the_first_of_two_fingers_is_the_mouse_and_the_second_never_is() {
    let mut window = Window::new(None);
    let frame = window.touch(&[
        (30, Start, pos2(100.0, 110.0)),
        (31, Start, pos2(200.0, 110.0)),
    ]);
    assert_eq!(
        seen(&frame),
        [
            (1, Began, 50.0, 100.0, false, true),
            (2, Began, 150.0, 100.0, false, false)
        ]
    );
    assert_eq!(fire(&frame), (true, true, false));
    assert_eq!(frame.mouse_position().unwrap().pixels, [50.0, 100.0]);
    assert_eq!(frame.input_device(), InputDevice::Touch);
    // The second finger moves alone: the mouse stays.
    let frame = window.touch(&[(31, Move, pos2(220.0, 110.0))]);
    assert_eq!(look(&frame), 0.0);
    assert_eq!(frame.mouse_position().unwrap().pixels, [50.0, 100.0]);
    let frame = window.touch(&[(30, Move, pos2(108.0, 110.0))]);
    assert_eq!(look(&frame), 8.0);
    // The first is lifted. The toolkit now makes the second the mouse; the
    // game does not.
    let frame = window.touch(&[(30, End, pos2(108.0, 110.0))]);
    assert_eq!(seen(&frame)[0].1, Ended);
    assert_eq!(fire(&frame), (false, false, true));
    assert_eq!(
        frame.mouse_position().unwrap().pixels,
        [58.0, 100.0],
        "the tick that lets go still has its place"
    );
    for x in [180.0, 120.0] {
        let frame = window.touch(&[(31, Move, pos2(x, 110.0))]);
        assert_eq!(seen(&frame), [(2, Moved, x - 50.0, 100.0, false, false)]);
        assert_eq!((look(&frame), fire(&frame).0), (0.0, false));
        assert!(frame.mouse_position().is_none());
    }
    let frame = window.touch(&[(31, End, pos2(120.0, 110.0))]);
    assert_eq!(seen(&frame)[0].1, Ended);
    assert_eq!(fire(&frame), (false, false, false));
}

#[test]
fn a_project_can_keep_the_first_finger_off_the_mouse() {
    let mut window = Window::new(None);
    window.native.set_touch_as_mouse(false);
    let first = window.touch(&[(1, Start, pos2(100.0, 110.0))]);
    assert_eq!(seen(&first), [(1, Began, 50.0, 100.0, false, false)]);
    let moved = window.touch(&[(1, Move, pos2(140.0, 110.0))]);
    let last = window.touch(&[(1, End, pos2(140.0, 110.0))]);
    for frame in [&first, &moved, &last] {
        assert_eq!(fire(frame), (false, false, false));
        assert_eq!(look(frame), 0.0);
        assert!(frame.mouse_position().is_none());
        assert_eq!(frame.input_device(), InputDevice::Touch);
    }
    // A real mouse is a mouse all the same.
    window.frame(vec![Event::PointerMoved(pos2(60.0, 20.0))]);
    let frame = window.keys.take_snapshot();
    assert_eq!(frame.mouse_position().unwrap().pixels, [10.0, 10.0]);
}

#[test]
fn a_finger_follows_past_the_edge_and_one_beside_the_game_is_not_its() {
    let mut window = Window::new(None);
    // The bar left of the picture: neither a touch nor a click.
    let frame = window.touch(&[(1, Start, pos2(20.0, 110.0))]);
    assert_eq!(seen(&frame), []);
    assert_eq!(fire(&frame), (false, false, false));
    let frame = window.touch(&[(1, Move, pos2(100.0, 110.0))]);
    assert_eq!((seen(&frame).len(), look(&frame)), (0, 0.0));
    window.touch(&[(1, End, pos2(100.0, 110.0))]);
    // One that began on the picture ends wherever it is lifted.
    window.touch(&[(2, Start, pos2(240.0, 110.0))]);
    let frame = window.touch(&[(2, End, pos2(290.0, 215.0))]);
    assert_eq!(seen(&frame), [(1, Ended, 240.0, 205.0, false, true)]);
    assert_eq!(fire(&frame), (false, false, true));
    assert_eq!(seen(&window.touch(&[])), []);
}

#[test]
fn a_cancelled_finger_lets_go_of_the_mouse_button() {
    let mut window = Window::new(None);
    window.touch(&[(1, Start, pos2(100.0, 110.0))]);
    let frame = window.touch(&[(1, Cancel, pos2(100.0, 110.0))]);
    assert_eq!(seen(&frame)[0].1, Cancelled);
    assert_eq!(fire(&frame), (false, false, true));
    // And the next finger, with the same number, presses it again.
    let frame = window.touch(&[(1, Start, pos2(120.0, 110.0))]);
    assert_eq!(seen(&frame), [(1, Began, 70.0, 100.0, false, true)]);
    assert_eq!(fire(&frame), (true, true, false));
}

#[test]
fn losing_control_cancels_a_finger_that_stays_on_the_screen() {
    let mut window = Window::new(None);
    window.touch(&[(1, Start, pos2(100.0, 110.0))]);
    // What both hosts do when the window loses the focus.
    window.native.clear();
    window.keys.cancel();
    let frame = window.touch(&[(1, Move, pos2(150.0, 110.0))]);
    assert_eq!(seen(&frame), [(1, Cancelled, 50.0, 100.0, false, true)]);
    assert_eq!(look(&frame), 0.0, "nor does it move the mouse");
    assert_eq!(seen(&window.touch(&[(1, End, pos2(150.0, 110.0))])), []);
}

#[test]
fn places_follow_a_fixed_resolution_as_the_mouse_does() {
    let mut window = Window::new(None);
    window
        .native
        .set_game_scale(Some(egui::vec2(1600.0 / 200.0, 900.0 / 200.0)));
    let frame = window.touch(&[(1, Start, pos2(150.0, 60.0))]);
    let touch = frame.touches()[0];
    assert_eq!([touch.x, touch.y], [800.0, 225.0]);
    assert_eq!([touch.nx, touch.ny], [0.5, 0.25]);
    let mouse = frame.mouse_position().unwrap();
    assert_eq!(mouse.pixels, [touch.x, touch.y]);
    assert_eq!(mouse.normalized, [touch.nx, touch.ny]);
}

#[test]
fn a_tap_on_a_button_clicks_once_and_is_marked() {
    let mut window = Window::new(Some(top_control(None)));
    let frame = window.touch(&[(1, Start, pos2(150.0, 20.0))]);
    assert_eq!(seen(&frame), [(1, Began, 100.0, 10.0, true, false)]);
    assert_eq!(fire(&frame), (false, false, false), "the Button took it");
    let frame = window.touch(&[(1, End, pos2(150.0, 20.0))]);
    assert_eq!(seen(&frame)[0].1, Ended);
    assert_eq!(window.clicks, [UiInput::Click("menu".into())]);
    assert_eq!(fire(&frame), (false, false, false));
}

#[test]
fn a_second_finger_clicks_a_button_while_the_first_plays() {
    let mut window = Window::new(Some(top_control(None)));
    let frame = window.touch(&[(1, Start, pos2(100.0, 150.0))]);
    assert_eq!(fire(&frame), (true, true, false));
    let frame = window.touch(&[(2, Start, pos2(150.0, 20.0))]);
    assert_eq!(
        seen(&frame),
        [
            (1, Moved, 50.0, 140.0, false, true),
            (2, Began, 100.0, 10.0, true, false)
        ]
    );
    // The first goes on being the mouse, and never the Canvas's.
    let frame = window.touch(&[(1, Move, pos2(110.0, 150.0))]);
    assert_eq!((look(&frame), fire(&frame).0), (10.0, true));
    window.touch(&[(2, End, pos2(152.0, 20.0))]);
    assert_eq!(window.clicks, [UiInput::Click("menu".into())]);
    let frame = window.touch(&[(1, End, pos2(110.0, 150.0))]);
    assert_eq!(fire(&frame), (false, false, true));
    assert_eq!(window.clicks.len(), 1);
}

#[test]
fn a_finger_on_a_slider_keeps_it_from_a_finger_on_the_game() {
    let mut window = Window::new(Some(top_control(Some(UiSlider {
        max_value: 10.0,
        ..UiSlider::default()
    }))));
    window.touch(&[(1, Start, pos2(100.0, 20.0))]);
    window.touch(&[(2, Start, pos2(230.0, 150.0))]);
    window.touch(&[(2, Move, pos2(60.0, 150.0))]);
    let before = window.clicks.clone();
    assert_eq!(before, [UiInput::ValueChanged("menu".into(), 2.5)]);
    let frame = window.touch(&[(1, Move, pos2(150.0, 90.0))]);
    assert_eq!(
        window.clicks.last(),
        Some(&UiInput::ValueChanged("menu".into(), 5.0))
    );
    assert_eq!(look(&frame), 0.0, "a finger on the Canvas is not the mouse");
}

#[test]
fn a_cancelled_finger_does_not_click_what_it_held() {
    for later in [false, true] {
        let mut window = Window::new(Some(top_control(None)));
        if later {
            window.touch(&[(1, Start, pos2(100.0, 150.0))]);
        }
        window.touch(&[(2, Start, pos2(150.0, 20.0))]);
        window.touch(&[(2, Cancel, pos2(150.0, 20.0))]);
        assert_eq!(window.clicks, []);
        // The Canvas takes the next tap.
        window.touch(&[(3, Start, pos2(150.0, 20.0)), (3, End, pos2(150.0, 20.0))]);
        assert_eq!(window.clicks, [UiInput::Click("menu".into())], "{later}");
    }
}

#[test]
fn a_mouse_sends_no_touches_and_does_what_it_did() {
    let mut window = Window::new(None);
    let button = |pressed| Event::PointerButton {
        pos: pos2(100.0, 110.0),
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let input = window.frame(vec![
        Event::PointerMoved(pos2(90.0, 110.0)),
        Event::PointerMoved(pos2(100.0, 110.0)),
        button(true),
    ]);
    assert!(input.touches.is_empty());
    let frame = window.keys.take_snapshot();
    assert_eq!((fire(&frame), look(&frame)), ((true, true, false), 10.0));
    assert_eq!(frame.input_device(), InputDevice::Keyboard);
    let text = serde_json::to_string(&frame).unwrap();
    assert!(!text.contains('$'), "{text}");
}

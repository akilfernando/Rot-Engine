use super::*;
use crate::workspace::{GameAspect, Workspace};
use egui::{Event, Modifiers, TouchPhase};

fn picture(view: PhoneView) -> Rect {
    let [width, height] = view.size();
    // A quarter of the size, away from the corner of the window.
    Rect::from_min_size(
        pos2(40.0, 30.0),
        vec2(width as f32 / 4.0, height as f32 / 4.0),
    )
}

#[test]
fn every_phone_is_offered_both_ways_round_with_its_cutout_on_the_screen() {
    let all: Vec<_> = PhoneView::all().collect();
    assert_eq!(all.len(), PHONES.len() * 2);
    for pair in all.chunks(2) {
        let [width, height] = pair[0].size();
        assert!(height > width, "upright first");
        assert_eq!(pair[1].size(), [height, width]);
    }
    for view in all {
        // The menu's choice finds this phone again, and no other.
        assert_eq!(PhoneView::of(GameViewSize::fixed(view.size())), Some(view));
        let rect = picture(view);
        let cutout = view.cutout(rect);
        assert!(rect.contains_rect(cutout), "{view:?}: {cutout:?}");
        assert!(cutout.is_positive());
        // On the top edge's middle upright, on the left edge's on its side.
        let off = cutout.center() - rect.center();
        if view.sideways {
            assert!(off.y.abs() < 0.5 && off.x < -rect.width() / 3.0, "{off:?}");
        } else {
            assert!(off.x.abs() < 0.5 && off.y < -rect.height() / 3.0, "{off:?}");
        }
        assert!(view.covers(rect, cutout.center()));
        assert!(!view.covers(rect, rect.center()));
    }
    assert_eq!(PhoneView::of(GameViewSize::fixed([1920, 1080])), None);
    assert_eq!(PhoneView::of(GameViewSize::aspect(GameAspect::Free)), None);
    // A Pixel Size with a phone's pixels is the project's own size.
    let pixel = GameViewSize {
        aspect: GameAspect::PixelSize,
        resolution: Some(PHONES[0].size),
    };
    assert_eq!(PhoneView::of(pixel), None);
}

/// A phone is saved as the resolution an editor without phones reads.
#[test]
fn a_phone_choice_is_an_ordinary_resolution_in_the_preferences() {
    let directory = tempfile::tempdir().unwrap();
    let state = directory.path().join("editor.json");
    for view in PhoneView::all() {
        let mut workspace = Workspace::at_for_test(state.clone());
        workspace.prefs.game_size = GameViewSize::fixed(view.size());
        workspace.changed();
        workspace.flush();
        drop(workspace);
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
        let text = saved.to_string();
        assert!(!text.to_lowercase().contains("phone"));
        let [width, height] = view.size();
        // What GameViewSize was saved as before there were phones.
        assert_eq!(
            saved["game_resolution"],
            serde_json::json!({"width": width, "height": height})
        );
        let reopened = Workspace::at_for_test(state.clone());
        assert_eq!(PhoneView::of(reopened.prefs.game_size), Some(view));
    }
}

fn press(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }
}

/// What each touch event says, in order.
fn touches(events: &[Event]) -> Vec<(u64, TouchPhase, Pos2)> {
    let touch = |event: &Event| match *event {
        Event::Touch { id, phase, pos, .. } => Some((id.0, phase, pos)),
        _ => None,
    };
    events.iter().filter_map(touch).collect()
}

const CTRL: Modifiers = Modifiers {
    ctrl: true,
    command: true,
    ..Modifiers::NONE
};

#[test]
fn ctrl_and_the_mouse_are_a_finger_and_its_mirror() {
    let view = PhoneView::all().next().unwrap();
    let rect = picture(view);
    let mut mouse = MouseFingers::default();
    let mut read = |mut events: Vec<Event>| {
        mouse.read(Some(view), rect, &mut events);
        events
    };
    let at = rect.center() + vec2(20.0, 30.0);
    let across = rect.center() - vec2(20.0, 30.0);
    let events = read(vec![press(at, true, CTRL)]);
    assert_eq!(
        touches(&events),
        [(0, TouchPhase::Start, at), (1, TouchPhase::Start, across)]
    );
    // The mouse press comes right after its own finger, as a touch screen
    // sends it, so the first finger is the mouse.
    assert!(
        matches!(events[1], Event::PointerButton { .. }),
        "{events:?}"
    );

    // Letting go of Ctrl does not lift the fingers.
    let apart = at + vec2(10.0, 0.0);
    let events = read(vec![Event::PointerMoved(apart)]);
    assert_eq!(
        touches(&events),
        [
            (0, TouchPhase::Move, apart),
            (1, TouchPhase::Move, across - vec2(10.0, 0.0))
        ]
    );
    let events = read(vec![press(apart, false, Modifiers::NONE)]);
    let ended: Vec<_> = touches(&events).iter().map(|touch| touch.1).collect();
    assert_eq!(ended, [TouchPhase::End; 2]);
    let events = read(vec![Event::PointerMoved(at)]);
    assert!(touches(&events).is_empty(), "the mouse is a mouse again");

    // With Shift there is one finger.
    let one = CTRL | Modifiers::SHIFT;
    assert_eq!(
        touches(&read(vec![press(at, true, one), press(at, false, one)])),
        [(0, TouchPhase::Start, at), (0, TouchPhase::End, at)]
    );
}

#[test]
fn the_mouse_alone_and_other_sizes_stay_as_they_were() {
    let view = PhoneView::all().next().unwrap();
    let rect = picture(view);
    let at = rect.center();
    let plain = vec![
        Event::PointerMoved(at),
        press(at, true, Modifiers::NONE),
        press(at, false, Modifiers::NONE),
        press(rect.max + vec2(5.0, 5.0), true, CTRL),
    ];
    let mut mouse = MouseFingers::default();
    let mut events = plain.clone();
    mouse.read(Some(view), rect, &mut events);
    assert_eq!(events, plain);
    // Without a phone size, or while the game does not run, Ctrl is Ctrl.
    let ctrl = vec![press(at, true, CTRL)];
    let mut events = ctrl.clone();
    mouse.read(None, rect, &mut events);
    assert_eq!(events, ctrl);
}

#[test]
fn a_press_on_the_cutout_does_not_reach_the_game() {
    for view in PhoneView::all() {
        let rect = picture(view);
        let at = view.cutout(rect).center();
        let mut mouse = MouseFingers::default();
        let mut events = vec![
            press(at, true, Modifiers::NONE),
            press(at, true, CTRL),
            press(rect.center(), true, Modifiers::NONE),
        ];
        mouse.read(Some(view), rect, &mut events);
        assert_eq!(events, [press(rect.center(), true, Modifiers::NONE)]);
    }
}

#[test]
fn fingers_are_cancelled_when_the_window_or_the_game_stops_reading() {
    let view = PhoneView::all().next().unwrap();
    let rect = picture(view);
    let at = rect.center() + vec2(5.0, 5.0);
    let gone = |mouse: &mut MouseFingers, phone, mut events| {
        mouse.read(phone, rect, &mut events);
        let phases: Vec<_> = touches(&events).iter().map(|touch| touch.1).collect();
        phases
    };
    let mut mouse = MouseFingers::default();
    gone(&mut mouse, Some(view), vec![press(at, true, CTRL)]);
    let lost = vec![Event::WindowFocused(false)];
    assert_eq!(gone(&mut mouse, Some(view), lost), [TouchPhase::Cancel; 2]);
    gone(&mut mouse, Some(view), vec![press(at, true, CTRL)]);
    // Play paused, or another size was chosen.
    assert_eq!(gone(&mut mouse, None, vec![]), [TouchPhase::Cancel; 2]);
    assert!(gone(&mut mouse, None, vec![]).is_empty());
}

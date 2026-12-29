use super::RunKey;
use rot_behavior::play_check::{MAX_CASE_BYTES, MAX_FRAMES};
use rot_scene::input::ActionFrame;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RecordingProgress {
    Recording { frames: usize },
    Limited { frames: usize },
    Interrupted(&'static str),
}

#[derive(Debug)]
pub(crate) struct RecordedPlay {
    pub(crate) key: RunKey,
    pub(crate) outcome: RecordingOutcome,
}

#[derive(Debug)]
pub(crate) enum RecordingOutcome {
    Captured {
        frames: Vec<ActionFrame>,
        limit_reached: bool,
    },
    Interrupted(&'static str),
}

pub(super) struct InputRecording {
    pub(super) key: RunKey,
    frames: Vec<ActionFrame>,
    encode: Vec<u8>,
    case_bytes: usize,
    limit_reached: bool,
    interruption: Option<&'static str>,
}

impl InputRecording {
    pub(super) fn new(key: RunKey, case_bytes: usize) -> Self {
        Self {
            key,
            frames: Vec::new(),
            encode: Vec::new(),
            case_bytes,
            limit_reached: false,
            interruption: None,
        }
    }

    pub(super) fn push(&mut self, dense: &ActionFrame) {
        if self.limit_reached || self.interruption.is_some() {
            return;
        }
        // Replay validation fills neutral action values from the saved map.
        // Keep their tick even when the whole sparse frame is empty.
        let compact = ActionFrame(
            dense
                .0
                .iter()
                .filter(|(_, value)| !value.is_neutral())
                .map(|(id, value)| (id.clone(), value.clone()))
                .collect(),
        );
        self.encode.clear();
        serde_json::to_writer(&mut self.encode, &compact)
            .expect("validated input frame serializes");
        let extra = self.encode.len() + usize::from(!self.frames.is_empty());
        if extra > MAX_CASE_BYTES.saturating_sub(self.case_bytes) {
            self.limit_reached = true;
            return;
        }
        self.case_bytes += extra;
        self.frames.push(compact);
        self.limit_reached =
            self.frames.len() == MAX_FRAMES || MAX_CASE_BYTES - self.case_bytes < b",{}".len();
    }

    pub(super) fn interrupt(&mut self, reason: &'static str) {
        if self.interruption.is_none() {
            self.interruption = Some(reason);
            self.frames = Vec::new();
            self.encode = Vec::new();
        }
    }

    pub(super) fn progress(&self) -> RecordingProgress {
        let frames = self.frames.len();
        match self.interruption {
            Some(reason) => RecordingProgress::Interrupted(reason),
            None if self.limit_reached => RecordingProgress::Limited { frames },
            None => RecordingProgress::Recording { frames },
        }
    }

    pub(super) fn finish(self) -> RecordedPlay {
        let outcome = if let Some(reason) = self.interruption {
            RecordingOutcome::Interrupted(reason)
        } else if self.frames.is_empty() {
            RecordingOutcome::Interrupted(if self.limit_reached {
                "The first input tick would exceed the Play Check size limit."
            } else {
                "No input ticks were recorded."
            })
        } else {
            RecordingOutcome::Captured {
                frames: self.frames,
                limit_reached: self.limit_reached,
            }
        };
        RecordedPlay {
            key: self.key,
            outcome,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::input::{ActionMap, RAW_KEYS_ID};
    use serde_json::json;

    #[test]
    fn recording_keeps_edges_keys_and_a_sparse_neutral_tick() {
        let map: ActionMap = serde_json::from_value(json!({
            "fire": {"kind": {"type":"button", "keys":["space"]}},
            "walk": {"kind": {"type":"axis1d", "negative":["a"], "positive":["d"]}},
            "aim": {"kind": {"type":"axis2d", "up":[], "down":[], "left":[], "right":[], "mouse":true}}
        })).unwrap();
        let input: ActionFrame = serde_json::from_value(json!({
            "fire": {"type":"button", "held":false, "pressed":true, "released":true},
            "aim": {"type":"axis2d", "x":0.5, "y":-0.25},
            "$keys": {"type":"keys", "held":["d"], "pressed":["space"], "released":["space"]}
        }))
        .unwrap();
        let dense = input.validate_against(&map).unwrap().into_frame();
        let neutral = ActionFrame::default()
            .validate_against(&map)
            .unwrap()
            .into_frame();
        let mut buffer = InputRecording::new(RunKey::default(), 100);
        buffer.push(&dense);
        buffer.push(&neutral);
        assert!(dense.0.contains_key("walk"));
        assert_eq!(buffer.frames[0], input);
        assert!(buffer.frames[0].0.contains_key(RAW_KEYS_ID));
        assert_eq!(buffer.frames[1], ActionFrame::default());
        for (frame, expected) in buffer.frames.into_iter().zip([dense, neutral]) {
            let round_trip: ActionFrame =
                serde_json::from_slice(&serde_json::to_vec(&frame).unwrap()).unwrap();
            assert_eq!(
                round_trip.validate_against(&map).unwrap().into_frame(),
                expected
            );
        }
    }

    #[test]
    fn a_recorded_play_keeps_each_gamepad_slot() {
        use rot_scene::input::{
            GamepadButton, GamepadEvent, GamepadFrame, KeyEventAccumulator, PadSlotFrame, PADS_ID,
        };
        let map: ActionMap = serde_json::from_value(json!({
            "fire": {"kind": {"type":"button", "keys":["space"], "gamepad_buttons":["south"]}}
        }))
        .unwrap();
        let mut input = KeyEventAccumulator::new(map.clone()).unwrap();
        let mut pads = GamepadFrame::default();
        pads.slots[2] = PadSlotFrame {
            connected: true,
            changed: true,
            events: vec![GamepadEvent::Button(GamepadButton::South, true)],
        };
        input.gamepad_frame(&pads);
        let mut buffer = InputRecording::new(RunKey::default(), 100);
        buffer.push(&input.take_snapshot().into_frame());
        buffer.push(&input.take_snapshot().into_frame());
        input.gamepad_frame(&GamepadFrame::default());
        buffer.push(&input.take_snapshot().into_frame());
        let RecordingOutcome::Captured { frames, .. } = buffer.finish().outcome else {
            panic!("recorded");
        };
        assert_eq!(
            serde_json::to_value(&frames).unwrap(),
            json!([
                {"$pads":{"type":"pads","3":{"connected":true,"actions":{
                    "fire":{"type":"button","held":true,"pressed":true,"released":false}}}}},
                {"$pads":{"type":"pads","3":{"connected":true,"actions":{
                    "fire":{"type":"button","held":true,"pressed":false,"released":false}}}}},
                {}
            ])
        );
        for frame in &frames {
            let replayed = frame.validate_against(&map).unwrap().into_frame();
            assert_eq!(replayed.0.get(PADS_ID), frame.0.get(PADS_ID));
        }
    }

    #[test]
    fn a_recorded_play_keeps_fingers_and_the_touch_device() {
        use rot_scene::input::{
            ActionValue, KeyEventAccumulator, MousePosition, NativeInputFrame, TouchEvent,
            TouchPhase, DEVICE_ID, TOUCHES_ID,
        };
        let map = ActionMap::new();
        let mut input = KeyEventAccumulator::new(map.clone()).unwrap();
        let finger = |finger: u64, phase, x: f32| TouchEvent {
            finger,
            phase,
            position: MousePosition {
                pixels: [x, 20.0],
                normalized: [x / 100.0, 0.5],
            },
            ui: false,
            mouse: false,
        };
        let mut buffer = InputRecording::new(RunKey::default(), 100);
        for touches in [
            vec![
                finger(1, TouchPhase::Began, 10.0),
                finger(2, TouchPhase::Began, 90.0),
            ],
            vec![finger(1, TouchPhase::Ended, 30.0)],
            vec![finger(2, TouchPhase::Cancelled, 90.0)],
            vec![],
        ] {
            input.native_frame(&NativeInputFrame {
                touches,
                ..Default::default()
            });
            buffer.push(&input.take_snapshot().into_frame());
        }
        let RecordingOutcome::Captured { frames, .. } = buffer.finish().outcome else {
            panic!("recorded");
        };
        let phases: Vec<Vec<_>> = frames
            .iter()
            .map(|frame| match frame.0.get(TOUCHES_ID) {
                Some(ActionValue::Touches { touches }) => touches
                    .iter()
                    .map(|touch| (touch.id, touch.phase))
                    .collect(),
                None => Vec::new(),
                other => panic!("{other:?}"),
            })
            .collect();
        use TouchPhase::{Began, Cancelled, Ended, Moved};
        assert_eq!(
            phases,
            [
                vec![(1, Began), (2, Began)],
                vec![(1, Ended), (2, Moved)],
                vec![(2, Cancelled)],
                vec![],
            ]
        );
        for frame in &frames {
            let file: ActionFrame =
                serde_json::from_slice(&serde_json::to_vec(frame).unwrap()).unwrap();
            let replayed = file.validate_against(&map).unwrap().into_frame();
            assert_eq!(replayed.0.get(TOUCHES_ID), frame.0.get(TOUCHES_ID));
            assert_eq!(replayed.0.get(DEVICE_ID), frame.0.get(DEVICE_ID));
        }
    }

    #[test]
    fn recording_caps_case_bytes_including_separators_and_frame_count() {
        // A neutral frame takes two bytes, then the following frame takes
        // another two plus its separator in the existing frames array.
        let key = RunKey::default();
        let empty = ActionFrame::default();
        let mut exact = InputRecording::new(key, MAX_CASE_BYTES - b"{},{}".len());
        exact.push(&empty);
        exact.push(&empty);
        assert_eq!(exact.case_bytes, MAX_CASE_BYTES);
        assert_eq!(exact.progress(), RecordingProgress::Limited { frames: 2 });
        exact.push(&empty);
        assert!(
            matches!(exact.finish().outcome, RecordingOutcome::Captured {
            frames, limit_reached: true
        } if frames.len() == 2)
        );

        let mut short = InputRecording::new(key, MAX_CASE_BYTES - 1);
        short.push(&empty);
        assert_eq!(short.progress(), RecordingProgress::Limited { frames: 0 });
        assert!(matches!(
            short.finish().outcome,
            RecordingOutcome::Interrupted(_)
        ));

        let mut long = InputRecording::new(key, 100);
        for _ in 0..=MAX_FRAMES {
            long.push(&empty);
        }
        assert_eq!(
            long.progress(),
            RecordingProgress::Limited { frames: MAX_FRAMES }
        );
    }
}

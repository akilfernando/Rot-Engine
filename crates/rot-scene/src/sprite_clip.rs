//! Named sprite clips: a list of frames played at a rate in one of three
//! modes, and the cursor that steps through a clip on the fixed tick. Play,
//! the built game and the Scene view's preview all step with `ClipCursor`.
use serde::{Deserialize, Serialize};

/// What a clip does when it reaches its last frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipMode {
    /// Starts over from the first frame.
    #[default]
    Loop,
    /// Runs back to the first frame, then forward again.
    PingPong,
    /// Stops and holds the last frame.
    Once,
}

/// A named run of frames, such as "idle" or "run".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteClip {
    pub name: String,
    /// Frames in the order they play; a frame may appear more than once.
    pub frames: Vec<u32>,
    /// Frames per second, 0.1 to 240.
    pub fps: f32,
    pub mode: ClipMode,
}

impl Default for SpriteClip {
    fn default() -> Self {
        Self {
            name: String::new(),
            frames: vec![0],
            fps: 12.0,
            mode: ClipMode::Loop,
        }
    }
}

impl SpriteClip {
    /// Most clips on one Sprite Renderer.
    pub const MAX_CLIPS: usize = 256;
    /// Most frames in one clip.
    pub const MAX_FRAMES: usize = 4096;
    /// Longest name, in bytes.
    pub const MAX_NAME: usize = 64;
}

/// The frames a cursor steps through: a clip's list, or the old
/// Animation's First Frame to Last Frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClipFrames<'a> {
    List(&'a [u32]),
    Range(u32, u32),
}

impl ClipFrames<'_> {
    pub fn len(self) -> u32 {
        match self {
            Self::List(frames) => frames.len() as u32,
            Self::Range(first, last) => last - first + 1,
        }
    }

    pub fn is_empty(self) -> bool {
        self.len() == 0
    }

    /// The frame at an index, which is below `len`.
    pub fn get(self, index: u32) -> u32 {
        match self {
            Self::List(frames) => frames[index as usize],
            Self::Range(first, _) => first + index,
        }
    }

    /// The first index showing `frame`, or else the index of the frame
    /// nearest to it; for a range that is `frame` clamped into it.
    fn nearest(self, frame: u32) -> u32 {
        match self {
            Self::List(frames) => frames
                .iter()
                .enumerate()
                .min_by_key(|(_, shown)| shown.abs_diff(frame))
                .map_or(0, |(index, _)| index as u32),
            Self::Range(first, last) => frame.clamp(first, last) - first,
        }
    }

    fn contains(self, frame: u32) -> bool {
        match self {
            Self::List(frames) => frames.contains(&frame),
            Self::Range(first, last) => (first..=last).contains(&frame),
        }
    }
}

/// How a clip plays: its frames, rate and mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playback<'a> {
    pub frames: ClipFrames<'a>,
    pub fps: f32,
    pub mode: ClipMode,
}

impl Playback<'_> {
    /// Positions in one pass: a ping-pong goes up and back down without
    /// repeating either end.
    fn period(&self) -> u64 {
        let len = u64::from(self.frames.len().max(1));
        match self.mode {
            ClipMode::PingPong if len > 1 => 2 * (len - 1),
            _ => len,
        }
    }

    /// The index into the frames a position shows. A position past the
    /// period, as from another clip, wraps into it.
    fn index(&self, position: u32) -> u32 {
        let len = self.frames.len().max(1);
        let period = self.period();
        let position = (u64::from(position) % period) as u32;
        match self.mode {
            ClipMode::PingPong if position >= len => period as u32 - position,
            _ => position.min(len - 1),
        }
    }

    /// The frame a cursor shows.
    pub fn frame(&self, cursor: &ClipCursor) -> u32 {
        self.frames.get(self.index(cursor.position))
    }
}

/// Where a clip is: its position in the played order, the seconds since
/// the shown frame came up, and whether it plays.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ClipCursor {
    pub position: u32,
    pub time: f64,
    pub playing: bool,
}

impl ClipCursor {
    /// Play from the first frame.
    pub fn start(&mut self) {
        *self = Self {
            position: 0,
            time: 0.0,
            playing: true,
        };
    }

    /// Play from where it is when it shows `shown`, a frame of the clip;
    /// otherwise, or after a one-shot finished, start over.
    pub fn play(&mut self, playback: &Playback, shown: u32) {
        let finished = playback.mode == ClipMode::Once
            && self.position + 1 >= playback.frames.len()
            && !self.playing;
        if playback.frame(self) != shown || !playback.frames.contains(shown) || finished {
            self.start();
        } else {
            self.playing = true;
        }
    }

    /// Show `frame`: the clip goes on from the first place it shows it, or
    /// from the frame nearest to it.
    pub fn seek(&mut self, playback: &Playback, frame: u32) {
        self.position = playback.frames.nearest(frame);
        self.time = 0.0;
    }

    /// Advance by `dt` seconds in whole frames. True when the shown frame
    /// changed or a one-shot finished.
    pub fn advance(&mut self, playback: &Playback, dt: f64) -> bool {
        if !self.playing || playback.frames.is_empty() {
            return false;
        }
        let fps = f64::from(playback.fps);
        self.time += dt;
        // Ticks rarely sum to a frame's length exactly; allow for rounding.
        let steps = (self.time * fps + 1e-6).floor();
        if steps < 1.0 {
            return false;
        }
        self.time = (self.time - steps / fps).max(0.0);
        let steps = steps.min(u64::MAX as f64 / 2.0) as u64;
        let before = playback.frame(self);
        let period = playback.period();
        let position = u64::from(self.position);
        if playback.mode == ClipMode::Once {
            let last = period - 1;
            self.position = position.saturating_add(steps).min(last) as u32;
            if u64::from(self.position) == last {
                self.playing = false;
                self.time = 0.0;
            }
        } else {
            self.position = ((position + steps % period) % period) as u32;
        }
        playback.frame(self) != before || !self.playing
    }
}

/// Reads a frame list such as "0-3,5" or "3-0": numbers and ranges split by
/// commas, each below `count`.
pub fn parse_frame_list(text: &str, count: u32) -> Result<Vec<u32>, String> {
    let number = |part: &str| {
        let value: u32 = part
            .trim()
            .parse()
            .map_err(|_| format!("\"{}\" is not a frame number.", part.trim()))?;
        if value >= count {
            return Err(format!(
                "Frame {value} is past the last frame, {}.",
                count.saturating_sub(1)
            ));
        }
        Ok(value)
    };
    let mut frames = Vec::new();
    for part in text.split(',').filter(|part| !part.trim().is_empty()) {
        match part.split_once('-') {
            Some((from, to)) => {
                let (from, to) = (number(from)?, number(to)?);
                if from <= to {
                    frames.extend(from..=to);
                } else {
                    frames.extend((to..=from).rev());
                }
            }
            None => frames.push(number(part)?),
        }
        if frames.len() > SpriteClip::MAX_FRAMES {
            return Err(format!(
                "A clip holds up to {} frames.",
                SpriteClip::MAX_FRAMES
            ));
        }
    }
    if frames.is_empty() {
        return Err("List at least one frame.".into());
    }
    Ok(frames)
}

/// Writes a frame list with runs of three or more as ranges: "0-3,5".
pub fn format_frame_list(frames: &[u32]) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut index = 0;
    while index < frames.len() {
        let start = frames[index];
        let step = frames
            .get(index + 1)
            .map(|next| i64::from(*next) - i64::from(start))
            .filter(|step| step.abs() == 1);
        let mut end = index;
        if let Some(step) = step {
            while end + 1 < frames.len()
                && i64::from(frames[end + 1]) - i64::from(frames[end]) == step
            {
                end += 1;
            }
        }
        if end - index >= 2 {
            parts.push(format!("{start}-{}", frames[end]));
            index = end + 1;
        } else {
            parts.push(start.to_string());
            index += 1;
        }
    }
    parts.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(playback: &Playback, cursor: &mut ClipCursor, ticks: usize, dt: f64) -> Vec<u32> {
        (0..ticks)
            .map(|_| {
                cursor.advance(playback, dt);
                playback.frame(cursor)
            })
            .collect()
    }

    #[test]
    fn a_twelve_per_second_ping_pong_steps_the_same_exact_frames_every_run() {
        let frames = [4, 5, 6, 7];
        let playback = Playback {
            frames: ClipFrames::List(&frames),
            fps: 12.0,
            mode: ClipMode::PingPong,
        };
        let sixtieth = 1.0 / 60.0;
        let mut cursor = ClipCursor::default();
        cursor.start();
        assert_eq!(playback.frame(&cursor), 4);
        let shown = run(&playback, &mut cursor, 40, sixtieth);
        // Five 60 Hz ticks to a frame: 4 for the first four ticks, then 5,
        // 6, 7, back down 6, 5, 4 and up again, never repeating an end.
        let mut expected = vec![4; 4];
        for frame in [5, 6, 7, 6, 5, 4, 5] {
            expected.extend([frame; 5]);
        }
        expected.push(6);
        assert_eq!(shown, expected);
        let mut again = ClipCursor::default();
        again.start();
        assert_eq!(run(&playback, &mut again, 40, sixtieth), shown);
        // An hour of ticks lands on the frame the period says it does.
        let mut long = ClipCursor::default();
        long.start();
        let hour = run(&playback, &mut long, 216_000, sixtieth);
        // 216,000 ticks are 43,200 frames, a whole number of 6-frame passes.
        assert_eq!(*hour.last().unwrap(), 4);
        assert_eq!(long.position, 0);
    }

    #[test]
    fn loop_wraps_and_once_holds_its_last_frame_and_starts_over_when_played() {
        let frames = [0, 2, 1];
        let looping = Playback {
            frames: ClipFrames::List(&frames),
            fps: 10.0,
            mode: ClipMode::Loop,
        };
        let mut cursor = ClipCursor::default();
        cursor.start();
        assert_eq!(run(&looping, &mut cursor, 4, 0.1), [2, 1, 0, 2]);
        let once = Playback {
            mode: ClipMode::Once,
            ..looping
        };
        let mut cursor = ClipCursor::default();
        cursor.start();
        assert_eq!(run(&once, &mut cursor, 5, 0.1), [2, 1, 1, 1, 1]);
        assert!(!cursor.playing, "a one-shot stops on its last frame");
        // A huge step does not overflow and still holds the end.
        let mut far = ClipCursor::default();
        far.start();
        far.advance(&once, 1e300);
        assert_eq!((once.frame(&far), far.playing), (1, false));
        far.start();
        far.advance(&looping, 1e300);
        assert!(far.position < 3 && far.time.is_finite());
        // Playing a finished one-shot starts it over.
        cursor.play(&once, 1);
        assert_eq!((cursor.position, cursor.playing), (0, true));
        // Playing a stopped clip on one of its frames resumes there.
        let mut stopped = ClipCursor {
            position: 1,
            time: 0.05,
            playing: false,
        };
        stopped.play(&looping, 2);
        assert_eq!((stopped.position, stopped.time), (1, 0.05));
        // On a frame the clip does not show, it starts over.
        stopped.playing = false;
        stopped.play(&looping, 7);
        assert_eq!((stopped.position, stopped.time), (0, 0.0));
    }

    #[test]
    fn seeking_goes_to_the_frame_or_the_nearest_one_and_a_range_clamps() {
        let frames = [3, 9, 6];
        let list = Playback {
            frames: ClipFrames::List(&frames),
            fps: 12.0,
            mode: ClipMode::Loop,
        };
        let mut cursor = ClipCursor::default();
        cursor.seek(&list, 6);
        assert_eq!(cursor.position, 2);
        cursor.seek(&list, 8);
        assert_eq!(cursor.position, 1, "9 is nearest to 8");
        let range = Playback {
            frames: ClipFrames::Range(1, 3),
            ..list
        };
        cursor.seek(&range, 6);
        assert_eq!(range.frame(&cursor), 3);
        cursor.seek(&range, 0);
        assert_eq!(range.frame(&cursor), 1);
        assert_eq!(range.frames.len(), 3);
    }

    #[test]
    fn frame_lists_read_ranges_both_ways_and_write_runs_back() {
        assert_eq!(parse_frame_list("0-3,5", 8).unwrap(), [0, 1, 2, 3, 5]);
        assert_eq!(parse_frame_list(" 3 - 1 , 7", 8).unwrap(), [3, 2, 1, 7]);
        assert_eq!(parse_frame_list("2,2,2", 3).unwrap(), [2, 2, 2]);
        assert!(parse_frame_list("8", 8)
            .unwrap_err()
            .contains("last frame, 7"));
        assert!(parse_frame_list("a", 8).is_err());
        assert!(parse_frame_list("", 8).is_err());
        assert!(parse_frame_list("0-4095,0", 4096).is_err());
        assert_eq!(format_frame_list(&[0, 1, 2, 3, 5]), "0-3,5");
        assert_eq!(format_frame_list(&[3, 2, 1, 7]), "3-1,7");
        assert_eq!(format_frame_list(&[0, 1, 4, 5]), "0,1,4,5");
        assert_eq!(format_frame_list(&[2, 2, 2]), "2,2,2");
        for text in ["0-3,5", "7-4,0,1", "6"] {
            let frames = parse_frame_list(text, 8).unwrap();
            assert_eq!(
                parse_frame_list(&format_frame_list(&frames), 8).unwrap(),
                frames
            );
        }
    }
}

//! The click track of a preview: a click on each beat of the sound, on the
//! mixer's own count of its beats.
use super::mixer::{Device, Route, Values, VoiceRequest};
use kira::backend::Backend;
use rot_assets::{AudioClip, ResolvedSound};
use rot_scene::{
    audio_beat::{BeatClock, BeatUnit},
    component_audio::Variation,
};
use std::sync::Arc;

const CLICK_RATE: u32 = 48_000;
/// Clicks are handed to the mixer this many beats ahead.
const AHEAD_BEATS: f64 = 4.0;

pub(super) struct ClickTrack {
    clock: BeatClock,
    next: i64,
    /// Beats up to the end of the sound.
    count: i64,
    bar: ResolvedSound,
    beat: ResolvedSound,
}

impl ClickTrack {
    /// Start the count for a sound that is about to play; none for one with
    /// no beat. The sound starts with the count when it follows it.
    pub(super) fn start<B: Backend>(sound: &ResolvedSound, device: &mut Device<B>) -> Option<Self> {
        let beat = sound.beat()?;
        let second = beat.tempo / 60.0;
        let clock = BeatClock::new(1, -beat.first_beat * second, beat.tempo, beat.beats_in_bar);
        let beats = (sound.duration_seconds() - beat.first_beat) * second;
        device.set_clock(Some(&clock), true);
        Some(Self {
            clock,
            next: 0,
            count: beats.ceil().max(0.0) as i64,
            bar: click(1_800.0),
            beat: click(1_200.0),
        })
    }

    /// Hand over the clicks that come soon.
    pub(super) fn feed<B: Backend>(&mut self, device: &mut Device<B>) {
        let until = device.line().position() + AHEAD_BEATS;
        while self.next < self.count && (self.next as f64) < until {
            let first = self.clock.count.bar_of(self.next).1 == 0;
            let (id, sound) = if first {
                ("bar-click", &self.bar)
            } else {
                ("beat-click", &self.beat)
            };
            device.play(
                id,
                sound,
                VoiceRequest {
                    managed: None,
                    bus: rot_scene::audio_mixer::MASTER_BUS.into(),
                    route: Route::Flat(None),
                    values: Values {
                        volume: 0.6,
                        pitch: 1.0,
                        looping: false,
                    },
                    variation: Variation::NONE,
                    silent: false,
                    start_position: 0.0,
                    at: Some((self.clock.run, self.next, BeatUnit::Beat)),
                    follows: false,
                },
            );
            self.next += 1;
        }
    }
}

/// A click of `pitch` hertz that dies away in 30 ms.
fn click(pitch: f32) -> ResolvedSound {
    let frames = (0..CLICK_RATE * 3 / 100).map(|frame| {
        let seconds = frame as f32 / CLICK_RATE as f32;
        let wave = (std::f32::consts::TAU * pitch * seconds).cos();
        [wave * (-seconds * 200.0).exp(); 2]
    });
    ResolvedSound::Decoded(Arc::new(AudioClip {
        beat: None,
        channels: 2,
        sample_rate: CLICK_RATE,
        frames: frames.collect(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_assets::SoundBeat;

    #[test]
    fn a_click_sounds_on_each_beat_of_the_preview() {
        let silence = ResolvedSound::Decoded(Arc::new(AudioClip {
            beat: Some(SoundBeat {
                first_beat: 0.3,
                beats_in_bar: 3,
                ..SoundBeat::new(150.0)
            }),
            channels: 2,
            sample_rate: CLICK_RATE,
            frames: vec![[0.0; 2]; CLICK_RATE as usize * 2].into(),
        }));
        let mut device = Device::new_offline(CLICK_RATE, &Default::default()).unwrap();
        let mut clicks = ClickTrack::start(&silence, &mut device).unwrap();
        let request = VoiceRequest {
            managed: None,
            bus: rot_scene::audio_mixer::MASTER_BUS.into(),
            route: Route::Flat(None),
            values: Values {
                volume: 1.0,
                pitch: 1.0,
                looping: false,
            },
            variation: Variation::NONE,
            silent: false,
            start_position: 0.0,
            at: None,
            follows: true,
        };
        device.play("preview", &silence, request);
        let mut samples = Vec::new();
        while device.has_active_voice() {
            assert!(samples.len() < CLICK_RATE as usize * 6, "it never ends");
            clicks.feed(&mut device);
            let mut some = [0.0; 960];
            device.render(&mut some);
            samples.extend(some.as_chunks::<2>().0.iter().map(|frame| frame[0]));
        }
        let mut heard: Vec<usize> = Vec::new();
        for (index, sample) in samples.iter().enumerate() {
            if sample.abs() > 0.5 && heard.last().is_none_or(|last| index - last > 9_600) {
                heard.push(index);
            }
        }
        // One block in, then every two fifths of a second.
        let expected: Vec<usize> = (0..5).map(|beat| 128 + 14_400 + beat * 19_200).collect();
        assert_eq!(heard, expected);
        assert!(ClickTrack::start(&click(100.0), &mut device).is_none());
    }
}

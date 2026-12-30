//! `rot-player --render-sequence`: play a Timeline from start to end and save
//! every picture and all of its sound, however long each picture takes.
//!
//! The run steps the game's own fixed ticks and draws at the times of the
//! pictures, so nothing depends on how fast the computer is. A picture that
//! falls between two ticks waits for the later one and shows the moment
//! between them. The clock that camera blends, auto exposure and the sound's
//! listener read is held at the moment being drawn.
use crate::player::PlayerApp;
use rot_app::sequence::{Moment, PictureRate, SequenceClock, SequenceEvent, MAX_PICTURES};
use rot_app::{Application, Content, Drawing, OffscreenGame, PictureSample, Runtime};
use rot_assets::picture_sequence::{SequenceWriter, Written, SOUND_RATE};
use rot_behavior::TimelineEntry;
use rot_scene::presentation_clock;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;

/// Play this long before the first picture is drawn but not kept, so blur,
/// anti-aliasing and exposure come from motion as in the game.
const RUN_IN_SECONDS: f64 = 0.5;
/// A Timeline that has not moved for this long is taken to wait for
/// something that no one will do.
const MAX_WAIT_SECONDS: f64 = 10.0;
/// The longest a run plays, pictures or not.
const MAX_PLAY_SECONDS: f64 = 3600.0;
/// The game's tick and the Timeline's clock differ by rounding only.
const TIME_ERROR: f64 = 1e-4;

/// What a run saves.
#[derive(Clone, Debug)]
pub struct SequenceOptions {
    /// The Timeline: its component's ID, its object's ID or its object's
    /// name. None takes the scene's only one.
    pub timeline: Option<String>,
    /// Another scene of the build than the one the game starts in.
    pub scene: Option<String>,
    pub rate: PictureRate,
    pub samples: u32,
    /// The range, in seconds of the Timeline.
    pub from: f64,
    /// None plays to its end.
    pub to: Option<f64>,
}

impl Default for SequenceOptions {
    fn default() -> Self {
        Self {
            timeline: None,
            scene: None,
            rate: PictureRate::default(),
            samples: 1,
            from: 0.0,
            to: None,
        }
    }
}

/// The game being drawn. A test draws without a graphics adapter.
pub trait Stage {
    fn game(&self) -> &Runtime<PlayerApp>;
    fn game_mut(&mut self) -> &mut Runtime<PlayerApp>;
    fn draw(&mut self, drawing: Drawing) -> Result<Option<Vec<u8>>, String>;
    fn warm_up(&mut self, seconds: f64) -> Result<(), String>;
    fn adapter(&self) -> String;
}

impl Stage for OffscreenGame<PlayerApp> {
    fn game(&self) -> &Runtime<PlayerApp> {
        self.runtime()
    }
    fn game_mut(&mut self) -> &mut Runtime<PlayerApp> {
        self.runtime_mut()
    }
    fn draw(&mut self, drawing: Drawing) -> Result<Option<Vec<u8>>, String> {
        OffscreenGame::draw(self, drawing)
    }
    fn warm_up(&mut self, seconds: f64) -> Result<(), String> {
        OffscreenGame::warm_up(self, seconds)
    }
    fn adapter(&self) -> String {
        OffscreenGame::adapter(self).to_owned()
    }
}

/// How a run ended. Its files are whole in every case.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub pictures: u64,
    pub sound_frames: u64,
    /// Why it stopped before the end of the range, when nothing failed.
    pub note: Option<String>,
    pub error: Option<String>,
}

/// Why no more pictures are drawn.
enum Stop {
    /// Something that is no fault: a cancel, a scene change.
    Note(String),
    Error(String),
}

impl From<String> for Stop {
    fn from(error: String) -> Self {
        Self::Error(error)
    }
}

/// The last tick of the range.
#[derive(Clone, Copy)]
struct End {
    tick: u64,
    /// The game went somewhere else in it (the Timeline started again, the
    /// scene changed), so its own state is no part of the range.
    cut: bool,
}

struct Held;
impl Held {
    fn at(&self, moment: Instant) {
        presentation_clock::hold(Some(moment));
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        presentation_clock::hold(None);
    }
}

struct Run<'a, S: Stage> {
    stage: &'a mut S,
    options: &'a SequenceOptions,
    clock: SequenceClock,
    cancelled: &'a dyn Fn() -> bool,
    held: Held,
    /// Instant 0 of the game's clock.
    began: Instant,
    timeline: String,
    to: f64,
    /// The last tick that ran.
    tick: u64,
    /// What the ticks up to `newest` showed, while the Timeline had begun.
    shown: VecDeque<Content>,
    newest: u64,
    /// The tick of the first picture.
    first: Option<u64>,
    end: Option<End>,
    /// Why the range ended early.
    note: Option<String>,
    /// The Timeline's time in the last tick, and for how many it stood.
    time: Option<f64>,
    still: u64,
    /// Sound from the first picture on that no picture took yet.
    sound: VecDeque<f32>,
}

/// Find the Timeline a name means.
fn find_timeline(all: &[TimelineEntry], wanted: Option<&str>) -> Result<TimelineEntry, String> {
    let names = || {
        let names: Vec<_> = all
            .iter()
            .map(|entry| format!("{} ({})", entry.object_name, entry.component_id))
            .collect();
        names.join(", ")
    };
    if all.is_empty() {
        return Err("The scene has no Timeline.".into());
    }
    let Some(wanted) = wanted else {
        return match all {
            [only] => Ok(only.clone()),
            _ => Err(format!(
                "The scene has more than one Timeline: {}.",
                names()
            )),
        };
    };
    let by = |matches: &dyn Fn(&TimelineEntry) -> bool| -> Vec<&TimelineEntry> {
        all.iter().filter(|entry| matches(entry)).collect()
    };
    for found in [
        by(&|entry| entry.component_id == wanted),
        by(&|entry| entry.object_id == wanted),
        by(&|entry| entry.object_name == wanted),
    ] {
        match found[..] {
            [] => {}
            [only] => return Ok(only.clone()),
            _ => {
                return Err(format!(
                    "More than one Timeline is on {wanted}. Name it by ID: {}.",
                    names()
                ))
            }
        }
    }
    Err(format!(
        "The scene has no Timeline {wanted}. It has: {}.",
        names()
    ))
}

/// Render a sequence into `writer`. `cancelled` is asked between draws.
pub fn run<S: Stage>(
    stage: &mut S,
    options: &SequenceOptions,
    mut writer: SequenceWriter,
    tick: Duration,
    cancelled: &dyn Fn() -> bool,
    report: &mut dyn FnMut(SequenceEvent),
) -> Outcome {
    let clock = SequenceClock::new(options.rate, options.samples, tick);
    let stopped = match Run::start(stage, options, clock, cancelled) {
        Ok(mut run) => match run.pictures(&mut writer, report) {
            Ok(()) => run.note.take().map(Stop::Note),
            Err(stop) => Some(stop),
        },
        Err(stop) => Some(stop),
    };
    let Written {
        pictures,
        sound_frames,
        error: unwritten,
    } = writer.finish();
    let (note, failed) = match stopped {
        None => (None, None),
        Some(Stop::Note(note)) => (Some(note), None),
        Some(Stop::Error(error)) => (None, Some(error)),
    };
    let outcome = Outcome {
        pictures,
        sound_frames,
        note,
        // A file that failed is why the run stopped, whatever came after.
        error: unwritten.or(failed),
    };
    report(SequenceEvent::Ended {
        pictures,
        note: outcome.note.clone(),
        error: outcome.error.clone(),
    });
    outcome
}

impl<'a, S: Stage> Run<'a, S> {
    fn start(
        stage: &'a mut S,
        options: &'a SequenceOptions,
        clock: SequenceClock,
        cancelled: &'a dyn Fn() -> bool,
    ) -> Result<Self, Stop> {
        let held = Held;
        let began = Instant::now();
        held.at(began);
        let game = stage.game_mut();
        let script = |game: &Runtime<PlayerApp>, error| game.app().error_text().unwrap_or(error);
        if let Err(error) = game.reset() {
            return Err(Stop::Error(script(game, error)));
        }
        if let Some(scene) = &options.scene {
            game.app_mut().open_scene(scene)?;
        }
        let entry = find_timeline(&game.app().timelines(), options.timeline.as_deref())?;
        let progress = (game.app())
            .timeline_progress(&entry.component_id)
            .ok_or_else(|| format!("The Timeline on {} is off.", entry.object_name))?;
        let to = options.to.unwrap_or(progress.duration);
        if !(options.from >= 0.0 && options.from < to && to <= progress.duration + TIME_ERROR) {
            return Err(Stop::Error(format!(
                "The range must be inside the Timeline, 0 to {} s.",
                progress.duration
            )));
        }
        if !progress.playing {
            game.app_mut().play_timeline(&entry.component_id);
        }
        // Scripts ask how large the screen is, which a draw tells the game.
        stage.draw(Drawing::default())?;
        stage.game_mut().set_running(true);
        Ok(Self {
            stage,
            options,
            clock,
            cancelled,
            held,
            began,
            timeline: entry.component_id,
            to,
            tick: 0,
            shown: VecDeque::new(),
            newest: 0,
            first: None,
            end: None,
            note: None,
            time: None,
            still: 0,
            sound: VecDeque::new(),
        })
    }

    fn check_cancel(&self) -> Result<(), Stop> {
        if (self.cancelled)() {
            return Err(Stop::Note("Cancelled.".into()));
        }
        Ok(())
    }

    /// Ticks to keep: the run-in, or what lies around a picture.
    fn kept(&self) -> usize {
        if self.first.is_some() {
            3
        } else {
            self.clock.seconds_to_ticks(RUN_IN_SECONDS).ceil() as usize + 3
        }
    }

    /// Run one tick, and see where the Timeline is.
    fn step(&mut self) -> Result<(), Stop> {
        self.check_cancel()?;
        let tick = self.tick + 1;
        // The sound between two ticks is counted from the first picture, as
        // the pictures' shares of it are.
        let from = self.first.unwrap_or(0);
        let frames =
            self.clock.sound_at_tick(tick - from) - self.clock.sound_at_tick(tick - 1 - from);
        let game = self.stage.game_mut();
        let sound = game.app_mut().record_sound(frames as usize);
        if self.first.is_some() {
            self.sound.extend(sound);
        }
        let seconds = self.clock.tick_seconds(tick as f64);
        self.held.at(self.began + Duration::from_secs_f64(seconds));
        let (ran, scene) = (game.tick(), game.app().scene_run());
        if let Err(error) = game.step() {
            return Err(Stop::Error(game.app().error_text().unwrap_or(error)));
        }
        if game.tick() == ran {
            self.finish(tick, true, "The game paused itself in its menu.");
            return Ok(());
        }
        self.tick = tick;
        let app = game.app();
        let progress = app.timeline_progress(&self.timeline);
        let content = app.content().clone();
        let (quit, changed) = (app.quit_requested(), app.scene_run() != scene);
        if changed {
            // Nothing is drawn between two scenes.
            self.finish(tick, true, "The game loaded another scene.");
            return Ok(());
        }
        let Some(progress) = progress else {
            self.finish(tick, true, "The game removed the Timeline.");
            return Ok(());
        };
        let Some(time) = progress.shown else {
            if self.time.is_some() {
                self.finish(tick, true, "The game stopped the Timeline.");
                return Ok(());
            }
            return self.wait(0.0);
        };
        self.shown.push_back(content);
        self.newest = tick;
        while self.shown.len() > self.kept() {
            self.shown.pop_front();
        }
        let before = self.time.replace(time);
        if progress.looping && before.is_some_and(|before| time < before) {
            // Its end was between the last tick and this one.
            self.end.get_or_insert(End { tick, cut: true });
            return Ok(());
        }
        if self.first.is_none() && time >= self.options.from - TIME_ERROR {
            self.first = Some(tick);
        }
        if time >= self.to - TIME_ERROR {
            self.end.get_or_insert(End { tick, cut: false });
            return Ok(());
        }
        if quit {
            self.finish(tick, false, "The game quit.");
            return Ok(());
        }
        if before == Some(time) {
            self.wait(time)
        } else {
            self.still = 0;
            self.most()
        }
    }

    /// End the range at a tick: with what it shows, or for a `cut` with
    /// what the tick before showed.
    fn finish(&mut self, tick: u64, cut: bool, note: &str) {
        self.end.get_or_insert(End { tick, cut });
        self.note = Some(note.into());
    }

    fn wait(&mut self, time: f64) -> Result<(), Stop> {
        self.still += 1;
        if self.clock.tick_seconds(self.still as f64) >= MAX_WAIT_SECONDS {
            return Err(Stop::Error(format!(
                "The Timeline has waited at {time:.2} s for {MAX_WAIT_SECONDS} s of play."
            )));
        }
        self.most()
    }

    fn most(&self) -> Result<(), Stop> {
        if self.clock.tick_seconds(self.tick as f64) >= MAX_PLAY_SECONDS {
            return Err(Stop::Error("The run has played for an hour.".into()));
        }
        Ok(())
    }

    /// Save every picture of the range.
    fn pictures(
        &mut self,
        writer: &mut SequenceWriter,
        report: &mut dyn FnMut(SequenceEvent),
    ) -> Result<(), Stop> {
        while self.first.is_none() && self.end.is_none() {
            self.step()?;
        }
        let Some(first) = self.first else {
            return Err(Stop::Error(format!(
                "The range did not begin. {}",
                self.note.take().unwrap_or_default()
            )));
        };
        if self.end.is_some_and(|end| end.tick <= first) {
            return Err(Stop::Error("The range is shorter than one tick.".into()));
        }
        self.run_in(first)?;
        report(SequenceEvent::Started {
            pictures: self.expected(),
            adapter: self.stage.adapter(),
        });
        let mut drawn: Option<Vec<u8>> = None;
        let mut result = Ok(());
        for picture in 0..=MAX_PICTURES {
            let stepped = self.reach(first, self.clock.moment(picture, 0));
            // The sound of the picture before is there now.
            if let Some(rgb) = drawn.take() {
                let sound = self.share(picture - 1);
                writer.picture(rgb, sound)?;
                if let Some(index) = writer.newest() {
                    report(SequenceEvent::Picture { index });
                }
            }
            match stepped {
                Ok(true) => {}
                Ok(false) => break,
                Err(stop) => {
                    result = Err(stop);
                    break;
                }
            }
            if picture == MAX_PICTURES {
                result = Err(Stop::Error(format!("A run saves {MAX_PICTURES} pictures.")));
                break;
            }
            match self.picture(first, picture) {
                Ok(rgb) => drawn = Some(rgb),
                Err(stop) => {
                    result = Err(stop);
                    break;
                }
            }
        }
        result
    }

    /// Pictures the range takes if the Timeline plays straight on.
    fn expected(&self) -> u64 {
        let game = self.stage.game();
        let speed = (game.app().timeline_progress(&self.timeline))
            .map_or(1.0, |progress| progress.speed)
            .max(1e-3);
        self.options
            .rate
            .pictures_in((self.to - self.options.from) / speed)
    }

    /// Run the ticks a moment needs. False once it is past the end.
    fn reach(&mut self, first: u64, moment: Moment) -> Result<bool, Stop> {
        while self.end.is_none() && self.tick < first + moment.needs() {
            self.step()?;
        }
        Ok(self.end.is_none_or(|end| moment.ticks < end.tick - first))
    }

    fn picture(&mut self, first: u64, picture: u64) -> Result<Vec<u8>, Stop> {
        let samples = self.clock.samples();
        for sample in 0..samples {
            let moment = self.clock.moment(picture, sample);
            self.reach(first, moment)?;
            let mut at = first as f64 + moment.in_ticks();
            if let Some(end) = self.end {
                // Past the last tick of the range its last state stays.
                at = at.min(if end.cut { end.tick - 1 } else { end.tick } as f64);
            }
            let drawing = Drawing {
                sample: PictureSample::new(sample, samples),
                keep: sample + 1 == samples,
                ..Default::default()
            };
            if let Some(rgb) = self.draw(at, drawing)? {
                return Ok(rgb);
            }
        }
        Err(Stop::Error("The last sample drew no picture.".into()))
    }

    /// Draw the game at a tick, or between two.
    fn draw(&mut self, at: f64, drawing: Drawing) -> Result<Option<Vec<u8>>, Stop> {
        self.check_cancel()?;
        let content = self.content(at);
        let seconds = self.clock.tick_seconds(at);
        self.held.at(self.began + Duration::from_secs_f64(seconds));
        let own = self.stage.game_mut().app_mut().present(content);
        let drawn = self.stage.draw(Drawing { seconds, ..drawing });
        self.stage.game_mut().app_mut().present(own);
        Ok(drawn?)
    }

    /// What the game shows at a tick, or between two.
    fn content(&self, at: f64) -> Content {
        let (tick, alpha) = (at.floor() as u64, at.fract() as f32);
        let last = self.shown.len() - 1;
        let index = last.saturating_sub(self.newest.saturating_sub(tick) as usize);
        let mut content = self.shown[index].clone();
        if alpha > 0.0 && index < last {
            let before = index
                .checked_sub(1)
                .map(|index| self.shown[index].draw_frame());
            let between = self.shown[index].draw_frame().between(
                self.shown[index + 1].draw_frame(),
                before,
                alpha,
            );
            content.set_behavior_draw_frame(&between);
        }
        content
    }

    /// Get the adapter and every history ready for the first picture: draw
    /// the pictures of the half second before it, where there is one.
    fn run_in(&mut self, first: u64) -> Result<(), Stop> {
        let oldest = self.newest + 1 - self.shown.len() as u64;
        let most = (RUN_IN_SECONDS * self.options.rate.per_second()).ceil() as u64;
        let step = self.clock.step();
        let count = (((first - oldest) as f64 / step + 1e-9).floor() as u64).min(most);
        let before = |pictures: u64| first as f64 - pictures as f64 * step;
        let at = before(count);
        let content = self.content(at);
        let seconds = self.clock.tick_seconds(at);
        self.held.at(self.began + Duration::from_secs_f64(seconds));
        let own = self.stage.game_mut().app_mut().present(content);
        let warm = self.stage.warm_up(seconds);
        self.stage.game_mut().app_mut().present(own);
        warm?;
        for pictures in (1..count).rev() {
            self.draw(before(pictures), Drawing::default())?;
        }
        Ok(())
    }

    /// The sound that plays while a picture shows.
    fn share(&mut self, picture: u64) -> Vec<f32> {
        let frames = (self.clock.sound_at_picture(picture + 1)
            - self.clock.sound_at_picture(picture)) as usize;
        let mut sound: Vec<f32> = {
            let there = (frames * 2).min(self.sound.len());
            self.sound.drain(..there).collect()
        };
        // Past the last tick the game's sound rings on.
        let missing = frames - sound.len() / 2;
        if missing > 0 {
            debug_assert!(missing <= SOUND_RATE as usize);
            sound.extend(self.stage.game_mut().app_mut().record_sound(missing));
        }
        sound
    }
}

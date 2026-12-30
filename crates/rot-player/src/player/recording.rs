//! A game played for its pictures and sound: its sound goes into memory,
//! `host.randomize` repeats, and the caller chooses what the view shows.
use super::*;
use rot_behavior::{TimelineEntry, TimelineProgress};

/// How a run that saves pictures plays the game.
#[derive(Clone, Copy, Debug)]
pub(super) struct Recording {
    /// Draw the Canvas on screen and the HUD.
    show_ui: bool,
}

impl PlayerApp {
    /// Play for pictures and sound: open no sound device, take no random
    /// seed from the computer, and leave out the UI on screen if asked to.
    /// Call it before the first Reset.
    pub fn record(&mut self, show_ui: bool) {
        self.record_as(Some(Recording { show_ui }));
    }

    pub(super) fn record_as(&mut self, recording: Option<Recording>) {
        if recording.is_some() {
            self.audio = AudioOutput::offline(Default::default());
        }
        self.recording = recording;
    }

    pub(super) fn recording_hides_ui(&self) -> bool {
        self.recording.is_some_and(|recording| !recording.show_ui)
    }

    /// A run draws slower or faster than real time, so its sounds are all in
    /// memory: a thread that streams one keeps to neither.
    pub(super) fn recorded_sounds(&self, sounds: rot_app::audio::Sounds) -> rot_app::audio::Sounds {
        if self.recording.is_none() {
            return sounds;
        }
        let whole = |(id, sound): (String, Arc<rot_assets::ResolvedSound>)| {
            let sound = match sound.in_memory() {
                Ok(whole) => Arc::new(whole),
                Err(error) => {
                    eprintln!("[Sound] {id} is streamed as it could not be read whole: {error}");
                    sound
                }
            };
            (id, sound)
        };
        sounds.into_iter().map(whole).collect()
    }

    /// The next `frames` of the game's sound, as interleaved stereo, heard
    /// from the camera of the last tick.
    pub fn record_sound(&mut self, frames: usize) -> Vec<f32> {
        let now = rot_scene::presentation_clock::now();
        self.audio.frame(self.content.draw_frame(), now);
        self.audio.render(frames)
    }

    /// Show `content` until the next tick, and return what was shown.
    pub fn present(&mut self, content: Content) -> Content {
        std::mem::replace(&mut self.content, content)
    }

    /// Go to a scene of the build before the first tick.
    pub fn open_scene(&mut self, file: &str) -> Result<(), String> {
        if self.current_file().as_deref() == Some(file) {
            return Ok(());
        }
        let (root, destination) = self.destination(file).map_err(|_| {
            let (_, catalog) = self.catalog.as_ref().expect("set with the game");
            let names: Vec<_> = catalog.scenes.iter().map(|s| s.file.as_str()).collect();
            format!(
                "The game has no scene {file}. It has: {}.",
                names.join(", ")
            )
        })?;
        self.prepare_destination(root, destination, 0)
    }

    /// Changes whenever a scene is loaded, also when it is loaded again.
    pub fn scene_run(&self) -> u64 {
        self.run_epoch
    }

    pub fn timelines(&self) -> Vec<TimelineEntry> {
        self.runtime
            .as_ref()
            .map_or_else(Vec::new, Runtime::timelines)
    }

    pub fn timeline_progress(&self, component_id: &str) -> Option<TimelineProgress> {
        self.runtime.as_ref()?.timeline_progress(component_id)
    }

    pub fn play_timeline(&mut self, component_id: &str) {
        if let Some(runtime) = &mut self.runtime {
            runtime.play_timeline(component_id);
        }
    }

    /// The last error, with its script and line where it has one.
    pub fn error_text(&self) -> Option<String> {
        self.diagnostic.as_ref().map(|error| self.error_line(error))
    }
}

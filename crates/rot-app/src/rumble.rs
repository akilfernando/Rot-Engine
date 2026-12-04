//! Gamepad rumble output. Scripts only ask for it; nothing here is read back,
//! so a replay or a headless run that never drains these commands plays the
//! same way. The real device is reached only through [`RumbleOutput`], which
//! tests replace with a recording stand-in.
use std::time::Duration;

use rot_scene::input::{Rumble, RumbleCommand};

/// Where rumble goes: the first controller, or a stand-in in tests.
pub trait RumbleOutput {
    /// Start a rumble; false when no controller can play it.
    fn play(&mut self, rumble: Rumble) -> bool;
    fn stop(&mut self);
}

/// Moments when a playing rumble must stop at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RumbleStop {
    Paused,
    Stopped,
    SceneChanged,
    FocusLost,
    Disconnected,
}

/// Starts and stops rumble on an output. A rumble also ends by itself after
/// its seconds, which are never more than [`Rumble::MAX_SECONDS`].
#[derive(Debug, Default)]
pub struct RumbleControl {
    playing: Option<Duration>,
}

impl RumbleControl {
    pub fn is_playing(&self) -> bool {
        self.playing.is_some()
    }

    pub fn command(&mut self, command: RumbleCommand, output: &mut dyn RumbleOutput) {
        match command {
            RumbleCommand::Start(rumble) if rumble.seconds > 0.0 => {
                self.playing = output
                    .play(rumble)
                    .then(|| Duration::from_secs_f32(rumble.seconds));
            }
            RumbleCommand::Start(_) | RumbleCommand::Stop => self.stop(output),
        }
    }

    /// Count down the time left; the device effect ends by itself too.
    pub fn advance(&mut self, elapsed: Duration, output: &mut dyn RumbleOutput) {
        if let Some(left) = self.playing {
            match left.checked_sub(elapsed).filter(|left| !left.is_zero()) {
                Some(left) => self.playing = Some(left),
                None => self.stop(output),
            }
        }
    }

    pub fn stop_for(&mut self, _moment: RumbleStop, output: &mut dyn RumbleOutput) {
        self.stop(output);
    }

    fn stop(&mut self, output: &mut dyn RumbleOutput) {
        if self.playing.take().is_some() {
            output.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records what a controller would have been asked to do.
    #[derive(Default)]
    struct Recorder {
        connected: bool,
        calls: Vec<String>,
    }

    impl RumbleOutput for Recorder {
        fn play(&mut self, rumble: Rumble) -> bool {
            self.calls.push(format!(
                "play {} {} {}",
                rumble.low, rumble.high, rumble.seconds
            ));
            self.connected
        }
        fn stop(&mut self) {
            self.calls.push("stop".into());
        }
    }

    fn start(seconds: f64) -> RumbleCommand {
        RumbleCommand::Start(Rumble::new(0.25, 1.0, seconds).unwrap())
    }

    #[test]
    fn rumble_stops_at_every_listed_moment() {
        for moment in [
            RumbleStop::Paused,
            RumbleStop::Stopped,
            RumbleStop::SceneChanged,
            RumbleStop::FocusLost,
            RumbleStop::Disconnected,
        ] {
            let mut output = Recorder {
                connected: true,
                ..Default::default()
            };
            let mut control = RumbleControl::default();
            control.command(start(2.0), &mut output);
            assert!(control.is_playing());
            control.stop_for(moment, &mut output);
            assert!(!control.is_playing(), "{moment:?}");
            assert_eq!(output.calls, ["play 0.25 1 2", "stop"], "{moment:?}");
            // Stopping again sends nothing more.
            control.stop_for(moment, &mut output);
            assert_eq!(output.calls.len(), 2);
        }
    }

    #[test]
    fn rumble_ends_after_its_seconds_and_a_script_can_stop_it() {
        let mut output = Recorder {
            connected: true,
            ..Default::default()
        };
        let mut control = RumbleControl::default();
        control.command(start(0.5), &mut output);
        control.advance(Duration::from_millis(300), &mut output);
        assert!(control.is_playing());
        control.advance(Duration::from_millis(300), &mut output);
        assert!(!control.is_playing());
        assert_eq!(output.calls, ["play 0.25 1 0.5", "stop"]);
        control.command(start(1.0), &mut output);
        control.command(RumbleCommand::Stop, &mut output);
        assert!(!control.is_playing());
        assert_eq!(output.calls.last().unwrap(), "stop");
        // Zero seconds stops too.
        control.command(start(1.0), &mut output);
        control.command(start(0.0), &mut output);
        assert!(!control.is_playing());
    }

    /// A game whose script asks for a rumble every tick and can change scene.
    struct Rumbling {
        content: crate::Content,
        switch: bool,
    }

    impl crate::Application for Rumbling {
        fn content(&self) -> &crate::Content {
            &self.content
        }
        fn tick(&mut self, _step: crate::Step) -> Result<(), String> {
            Ok(())
        }
        fn reset(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn take_rumble(&mut self) -> Option<RumbleCommand> {
            Some(start(1.0))
        }
        fn take_scene_switch(&mut self) -> bool {
            std::mem::take(&mut self.switch)
        }
    }

    #[test]
    fn the_runtime_stops_rumble_at_pause_stop_and_scene_change() {
        let app = Rumbling {
            content: crate::Content::new(rot_scene::Scene::demo(), Default::default()).unwrap(),
            switch: false,
        };
        let mut runtime = crate::Runtime::new(app, Duration::from_millis(10)).unwrap();
        let mut output = Recorder {
            connected: true,
            ..Default::default()
        };
        let mut control = RumbleControl::default();
        let mut drain = |runtime: &mut crate::Runtime<Rumbling>, control: &mut RumbleControl| {
            let (command, moment) = runtime.take_rumble().unwrap();
            match moment {
                Some(moment) => control.stop_for(moment, &mut output),
                None => control.command(command, &mut output),
            }
            moment
        };
        runtime.set_running(true);
        runtime.step().unwrap();
        assert_eq!(drain(&mut runtime, &mut control), None);
        assert!(control.is_playing());
        runtime.set_running(false);
        assert_eq!(drain(&mut runtime, &mut control), Some(RumbleStop::Paused));
        assert!(!control.is_playing());
        runtime.step().unwrap();
        drain(&mut runtime, &mut control);
        runtime.reset().unwrap();
        assert_eq!(drain(&mut runtime, &mut control), Some(RumbleStop::Stopped));
        assert!(!control.is_playing());
        runtime.step().unwrap();
        drain(&mut runtime, &mut control);
        runtime.app_mut().switch = true;
        runtime.step().unwrap();
        assert_eq!(
            drain(&mut runtime, &mut control),
            Some(RumbleStop::SceneChanged)
        );
        assert!(!control.is_playing());
        assert!(runtime.take_rumble().is_none());
    }

    #[test]
    fn without_a_controller_rumble_does_nothing() {
        let mut output = Recorder::default();
        let mut control = RumbleControl::default();
        control.command(start(1.0), &mut output);
        assert!(!control.is_playing());
        control.stop_for(RumbleStop::Stopped, &mut output);
        assert_eq!(output.calls, ["play 0.25 1 1"], "no stop for nothing");
    }
}

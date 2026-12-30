//! What a run that draws a Timeline to pictures asks of a game: which
//! Timelines it has, how far one has played, and a start.
use crate::timeline::TimelineCommand;
use crate::Runtime;
use rot_scene::component_scene::Component;

/// One Timeline of the running scene.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineEntry {
    pub component_id: String,
    pub object_id: String,
    /// The name its object shows.
    pub object_name: String,
}

/// Where a Timeline is after the last tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimelineProgress {
    /// The Timeline time the last tick showed; none before its first pose
    /// and after a stop.
    pub shown: Option<f64>,
    pub playing: bool,
    /// Whether it starts again at its end.
    pub looping: bool,
    /// Its length in Timeline seconds.
    pub duration: f64,
    /// Timeline seconds per second of play.
    pub speed: f64,
}

/// Lets `host.randomize` give the same numbers in every run, for a run
/// that must repeat. Kept in the Lua state's own data.
pub(crate) struct Repeatable(pub(crate) std::cell::Cell<i64>);

impl crate::Engine {
    /// Make `host.randomize` repeat from run to run, as a run that draws
    /// pictures needs. Off, it takes its seed from the computer.
    pub fn set_repeatable(&mut self) {
        self.lua.set_app_data(Repeatable(std::cell::Cell::new(0)));
    }
}

impl Runtime {
    /// The Timelines of the running scene, in Hierarchy order.
    pub fn timelines(&self) -> Vec<TimelineEntry> {
        let Some(scene) = self.component_scene() else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for object in &scene.objects {
            for component in &object.components {
                if matches!(component.kind, Component::Timeline(_)) {
                    found.push(TimelineEntry {
                        component_id: component.id.clone(),
                        object_id: object.id.clone(),
                        object_name: object.name.clone(),
                    });
                }
            }
        }
        found
    }

    /// Where a Timeline is, by its component ID; none when the scene no
    /// longer has it.
    pub fn timeline_progress(&self, component_id: &str) -> Option<TimelineProgress> {
        self.component_world
            .as_ref()?
            .timeline
            .progress(component_id)
    }

    /// Start a Timeline at the next tick, as `Timeline:play()` does.
    pub fn play_timeline(&mut self, component_id: &str) {
        if let Some(world) = &mut self.component_world {
            world
                .timeline
                .pending
                .push((component_id.to_owned(), TimelineCommand::Play));
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::timeline_tests::{level, script};
    use crate::{Engine, Limits};

    #[test]
    fn a_run_finds_starts_and_follows_a_timeline() {
        let scene = level(|timeline| timeline.play_on_start = false);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let found = runtime.timelines();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].component_id, "director-timeline");
        assert_eq!(found[0].object_id, "director");
        engine.step(&mut runtime).unwrap();
        let idle = runtime.timeline_progress("director-timeline").unwrap();
        assert_eq!((idle.shown, idle.playing), (None, false));
        assert_eq!((idle.duration, idle.speed), (1.0, 1.0));

        runtime.play_timeline("director-timeline");
        engine.step(&mut runtime).unwrap();
        let first = runtime.timeline_progress("director-timeline").unwrap();
        assert_eq!((first.shown, first.playing), (Some(0.0), true));
        for _ in 0..60 {
            engine.step(&mut runtime).unwrap();
        }
        let last = runtime.timeline_progress("director-timeline").unwrap();
        assert_eq!((last.shown, last.playing), (Some(1.0), false));
        assert_eq!(runtime.timeline_progress("gone"), None);
    }

    #[test]
    fn a_repeatable_run_gives_host_randomize_the_same_numbers() {
        let mut scene = level(|_| {});
        script(
            &mut scene,
            "door",
            r#"
            return { on_start = function(self, props, host)
                host.randomize()
                host.log(tostring(math.random(1, 1000000000)))
                host.randomize()
                host.log(tostring(math.random(1, 1000000000)))
            end }
            "#,
        );
        let numbers = |repeat: bool| {
            let mut engine = Engine::new(Limits::default()).unwrap();
            if repeat {
                engine.set_repeatable();
            }
            let runtime = engine.reset_component(&scene, 0).unwrap();
            let logs = runtime.script_logs().iter();
            logs.map(|log| log.message.clone()).collect::<Vec<_>>()
        };
        let first = numbers(true);
        assert_eq!(first.len(), 2);
        assert_ne!(first[0], first[1], "a second call still differs");
        assert_eq!(first, numbers(true));
        assert_ne!(numbers(false), numbers(false));
    }
}

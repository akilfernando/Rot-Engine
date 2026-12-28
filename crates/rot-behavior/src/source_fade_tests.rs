//! Audio Source fades as scripts see them: the commands the mixer is sent,
//! the level the getters report, and what interrupts a fade.
use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits};
use rot_scene::component_audio::{AudioSource, SourceAction, SourceFade};
use rot_scene::component_scene::{Component, ComponentInstance, ComponentScene};

/// Two looping sources, `a` at Volume 0.6 and `b` at 0.5, and a script that
/// runs `body` every tick with `f` as the frame number.
fn scene(body: &str) -> ComponentScene {
    let mut scene = empty_component_scene("fades");
    scene.objects.push(simple_object("room", None));
    for (id, volume) in [("a", 0.6), ("b", 0.5)] {
        scene.objects[0].components.push(ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::AudioSource(AudioSource {
                clip: Some("loop".into()),
                volume,
                looping: true,
                play_on_start: false,
                ..AudioSource::default()
            }),
        });
    }
    let source = format!(
        r#"
        local a, b
        local function say(h, label, source)
            h.log(string.format("%s %.4f %s", label, source.volume, tostring(source.is_playing)))
        end
        return {{
            on_start = function(_, _, h)
                a = h.self:component("AudioSource", "a")
                b = h.self:component("AudioSource", "b")
            end,
            on_update = function(_, _, _, h)
                local f = h.frame()
                {body}
            end,
        }}
        "#
    );
    attach_file_script(
        &mut scene,
        "room",
        "fades",
        "fades",
        "Assets/fades.lua",
        &source,
        Default::default(),
    );
    scene
}

struct Run {
    commands: Vec<(u64, String, SourceAction)>,
    logs: Vec<String>,
}

impl Run {
    fn new(scene: &ComponentScene, ticks: u64) -> Self {
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.set_sound_durations([("loop".to_owned(), 0.25)].into());
        let mut runtime = engine.reset_component(scene, 0).unwrap();
        let mut commands = Vec::new();
        let mut logs = Vec::new();
        for tick in 1..=ticks {
            engine.step(&mut runtime).unwrap();
            for command in runtime.audio_batch().map_or(&[][..], |b| &b.commands) {
                commands.push((tick, command.source_id.clone(), command.action));
            }
            logs.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
        }
        Self { commands, logs }
    }

    /// The level and playing state a `say` logged under `label`.
    fn said(&self, label: &str) -> (f32, bool) {
        let line = self
            .logs
            .iter()
            .find(|line| line.starts_with(&format!("{label} ")))
            .unwrap_or_else(|| panic!("no {label} in {:?}", self.logs));
        let mut parts = line.split(' ').skip(1);
        (
            parts.next().unwrap().parse().unwrap(),
            parts.next().unwrap() == "true",
        )
    }

    fn of(&self, id: &str) -> Vec<(u64, SourceAction)> {
        self.commands
            .iter()
            .filter(|(_, source, _)| source == id)
            .map(|(tick, _, action)| (*tick, *action))
            .collect()
    }
}

fn fade(level: f32, seconds: f32, equal_power: bool) -> SourceAction {
    SourceAction::Fade(SourceFade {
        level,
        seconds,
        equal_power,
        start: None,
        position: 0.0,
    })
}

#[test]
fn a_fade_out_stops_rewinds_and_gives_back_the_volume_and_getters_report_the_level() {
    let run = Run::new(
        &scene(
            r#"
            if f == 1 then a:play() end
            if f == 2 then a:fade_out(1) end
            if f == 32 then say(h, "half", a) end
            if f == 70 then say(h, "after", a) end
            "#,
        ),
        80,
    );
    let (half, playing) = run.said("half");
    eprintln!("fade out: level reported half way {half}");
    assert!((half - 0.3).abs() < 0.02, "{half}");
    assert!(playing);
    assert_eq!(run.said("after"), (0.6, false));
    let a = run.of("a");
    assert_eq!(a[0], (1, SourceAction::Play));
    assert_eq!(a[1], (2, fade(0.0, 1.0, false)));
    // One second of unscaled time later: stop, then the Volume again.
    let stop = a
        .iter()
        .position(|(_, action)| *action == SourceAction::Stop)
        .unwrap();
    assert!((61..=63).contains(&a[stop].0), "{a:?}");
    assert_eq!(a[stop + 1].1, SourceAction::SetVolume(0.6));
    assert_eq!(a.len(), stop + 2);
}

#[test]
fn a_new_fade_starts_from_the_level_reached_and_set_volume_or_play_ends_it() {
    let run = Run::new(
        &scene(
            r#"
            if f == 1 then a:play() end
            if f == 2 then a:fade_to(0.2, 0.5) end
            if f == 17 then say(h, "mid", a); a:fade_to(1.0, 0.5) end
            if f == 18 then say(h, "turned", a) end
            if f == 60 then say(h, "up", a) end
            if f == 61 then a:fade_out(2) end
            if f == 70 then a:set_volume(0.4) end
            if f == 71 then say(h, "set", a) end
            if f == 72 then a:fade_out(2) end
            if f == 80 then a:play() end
            if f == 81 then say(h, "replayed", a) end
            if f == 82 then a:fade_out(2) end
            if f == 90 then a:stop() end
            if f == 91 then say(h, "stopped", a) end
            "#,
        ),
        100,
    );
    let (mid, _) = run.said("mid");
    let (turned, _) = run.said("turned");
    eprintln!("interrupted fade: {mid} then {turned}");
    assert!((mid - 0.4).abs() < 0.03, "{mid}");
    // The second fade starts where the first had got to (one more tick on
    // from the level read during that tick), not at 0.6 or 0.2.
    assert!((mid - turned).abs() < 0.02, "{mid} {turned}");
    assert_eq!(run.said("up").0, 1.0);
    // set_volume ends a fade out at the new Volume and the source plays on.
    assert_eq!(run.said("set"), (0.4, true));
    // play on a playing source restarts it at its Volume.
    assert_eq!(run.said("replayed"), (0.4, true));
    // stop ends a fade out at once and the Volume comes back.
    assert_eq!(run.said("stopped"), (0.4, false));
    let a = run.of("a");
    assert!(a.contains(&(17, fade(1.0, 0.5, false))));
    assert!(a.contains(&(70, SourceAction::SetVolume(0.4))));
    assert!(a.contains(&(80, SourceAction::SetVolume(0.4))));
    assert!(a.contains(&(90, SourceAction::Stop)));
    assert!(a.contains(&(90, SourceAction::SetVolume(0.4))));
}

#[test]
fn a_crossfade_moves_both_sources_on_equal_power_curves() {
    let run = Run::new(
        &scene(
            r#"
            if f == 1 then a:play() end
            if f == 2 then h.audio.crossfade(a, b, 1) end
            if f == 32 then say(h, "a", a); say(h, "b", b) end
            if f == 70 then say(h, "a_end", a); say(h, "b_end", b) end
            "#,
        ),
        80,
    );
    let (a, _) = run.said("a");
    let (b, _) = run.said("b");
    // Half way, each is at cos or sin of 45 degrees of its Volume.
    let power = (a / 0.6).powi(2) + (b / 0.5).powi(2);
    eprintln!("crossfade half way: a {a}, b {b}, summed power {power}");
    assert!((power - 1.0).abs() < 0.01, "{power}");
    assert_eq!(run.said("a_end"), (0.6, false));
    assert_eq!(run.said("b_end"), (0.5, true));
    let starts: Vec<_> = run.of("b");
    assert!(matches!(
        starts[0],
        (2, SourceAction::Fade(SourceFade { level, seconds, equal_power: true, start: Some(_), position }))
            if level == 0.5 && seconds == 1.0 && position == 0.0
    ));
    assert_eq!(run.of("a")[1], (2, fade(0.0, 1.0, true)));
}

#[test]
fn a_paused_source_holds_its_fade_and_resumes_it() {
    let run = Run::new(
        &scene(
            r#"
            if f == 1 then a:play() end
            if f == 2 then a:fade_out(1) end
            if f == 17 then a:pause() end
            if f == 18 then say(h, "paused", a) end
            if f == 60 then say(h, "still", a); a:play() end
            if f == 75 then say(h, "resumed", a) end
            if f == 120 then say(h, "done", a) end
            "#,
        ),
        130,
    );
    let (paused, playing) = run.said("paused");
    assert!(!playing);
    assert_eq!(run.said("still"), (paused, false));
    let (resumed, playing) = run.said("resumed");
    assert!(playing && resumed < paused, "{paused} {resumed}");
    eprintln!("held fade: {paused} while paused, {resumed} after resume");
    assert_eq!(run.said("done"), (0.6, false));
}

#[test]
fn fade_arguments_are_checked_by_name() {
    for (call, message) in [
        ("a:fade_in(-1)", "fade seconds must be between 0 and 600"),
        ("a:fade_out(601)", "fade seconds must be between 0 and 600"),
        (
            "a:fade_to(2, 1)",
            "AudioSource volume must be between 0 and 1",
        ),
        (
            "h.audio.crossfade(a, a, 1)",
            "crossfade needs two different AudioSources",
        ),
        (
            "h.audio.crossfade(a, b, -1)",
            "fade seconds must be between 0 and 600",
        ),
    ] {
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine
            .reset_component(&scene(&format!("if f == 1 then {call} end")), 0)
            .unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert!(error.message.contains(message), "{call}: {}", error.message);
        assert!(runtime.audio_batch().is_none(), "{call}");
    }
}

#[test]
fn a_bus_fade_reports_the_level_reached_and_saves_its_target() {
    use crate::SceneSession;
    use rot_support::save_data::SaveStore;

    let temp = tempfile::tempdir().unwrap();
    let store = SaveStore::for_game(&temp.path().canonicalize().unwrap(), "Fades").unwrap();
    let scene = scene(
        r#"
        if f == 1 then h.audio.fade_bus("Music", 0.2, 1) end
        if f == 31 then h.log(string.format("music %.4f", h.audio.bus_volume("Music"))) end
        if f == 32 then h.audio.fade_bus("Music", 1, 0.5) end
        if f == 33 then h.log(string.format("turned %.4f", h.audio.bus_volume("Music"))) end
        if f == 40 then h.audio.set_paused(true) end
        if f == 70 then h.log(string.format("paused %.4f", h.audio.bus_volume("Music"))) end
        if f == 100 then h.audio.set_bus_volume("Music", 0.7) end
        if f == 101 then h.log(string.format("set %.4f", h.audio.bus_volume("Music"))) end
        "#,
    );
    let mut engine = Engine::new(Limits::default()).unwrap();
    let mut runtime = engine
        .reset_component_with_session(
            &scene,
            0,
            false,
            SceneSession::new(Vec::new(), "fades".into()).with_save_store(store.clone()),
        )
        .unwrap();
    let mut logs = Vec::new();
    let mut saved_mid_fade = None;
    for tick in 1..=110 {
        engine.step(&mut runtime).unwrap();
        logs.extend(runtime.script_logs().iter().map(|log| log.message.clone()));
        if tick == 10 {
            let mixer = runtime.audio_mixer();
            assert_eq!(mixer.settings.buses[1].volume, 0.2);
            assert!(mixer.fades.contains_key("music"));
            runtime.flush_saves();
            saved_mid_fade = Some(store.load("default").unwrap().data["rot.settings"].clone());
        }
    }
    let value = |label: &str| -> f32 {
        logs.iter()
            .find_map(|line| line.strip_prefix(&format!("{label} ")))
            .unwrap_or_else(|| panic!("{label} in {logs:?}"))
            .parse()
            .unwrap()
    };
    eprintln!(
        "bus fade: {} half way, {} after turning, {} while paused",
        value("music"),
        value("turned"),
        value("paused")
    );
    assert!((value("music") - 0.6).abs() < 0.02);
    // The second fade starts from where the first got to.
    assert!((value("turned") - value("music")).abs() < 0.05);
    // Game audio pause holds the Music bus's fade short of its target.
    let held = value("paused");
    assert!(held < 1.0 && held > value("turned"), "{held}");
    // A plain volume ends the fade.
    assert_eq!(value("set"), 0.7);
    assert!(runtime.audio_mixer().fades.is_empty());
    // What was saved mid-fade is the target, not the level on the way.
    let saved = saved_mid_fade.unwrap()["volumes"]["music"]
        .as_f64()
        .unwrap();
    assert_eq!(saved as f32, 0.2);
}

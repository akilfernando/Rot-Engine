//! Sounds on the beat, heard: whole games stepped at several tick rates and
//! rendered on an offline Output, which opens no device. The left channel
//! has the music, a click on each of its beats; the right has hits a script
//! asks for on a beat.
use super::super::{sound_beats, sound_durations, Output, Sounds};
use super::*;
use rot_assets::{AudioClip, ResolvedSound, SoundBeat};
use rot_behavior::{Engine, Limits, Runtime, SceneSession};
use rot_scene::component_scene::{ComponentScene, ScriptFile, FORMAT_VERSION};
use serde_json::{json, Value};
use std::time::Instant;

const RATE: u32 = 48_000;

/// A sound of `seconds` with a click of `level` on one channel at each of
/// `at` seconds.
fn clicks(rate: u32, seconds: f64, channel: usize, level: f32, at: &[f64]) -> AudioClip {
    let frame = |seconds: f64| (seconds * f64::from(rate)).round() as usize;
    let mut frames = vec![[0.0; 2]; frame(seconds)];
    for at in at {
        frames[frame(*at)][channel] = level;
    }
    AudioClip {
        beat: None,
        channels: 2,
        sample_rate: rate,
        frames: frames.into(),
    }
}

/// `calm` is one bar at 120 a minute; `battle` two bars at 150, with a
/// quarter of a second before its first beat; `hit` is one click; `flat` is
/// a level to hear fades by.
fn sounds() -> Sounds {
    sounds_at(RATE)
}

fn sounds_at(rate: u32) -> Sounds {
    let steps = |count: u32, from: f64, step: f64| -> Vec<f64> {
        (0..count)
            .map(|beat| from + f64::from(beat) * step)
            .collect()
    };
    let calm = AudioClip {
        beat: Some(SoundBeat::new(120.0)),
        ..clicks(rate, 2.0, 0, 0.5, &steps(4, 0.0, 0.5))
    };
    let battle = AudioClip {
        beat: Some(SoundBeat {
            first_beat: 0.2,
            ..SoundBeat::new(150.0)
        }),
        ..clicks(rate, 3.2, 0, 0.9, &steps(8, 0.0, 0.4))
    };
    let flat = AudioClip {
        beat: None,
        channels: 2,
        sample_rate: rate,
        frames: vec![[0.25, 0.0]; rate as usize * 4].into(),
    };
    [
        ("calm", calm),
        ("battle", battle),
        ("hit", clicks(rate, 0.25, 1, 0.9, &[0.0])),
        ("flat", flat),
    ]
    .map(|(id, clip)| {
        (
            id.to_owned(),
            Arc::new(ResolvedSound::Decoded(Arc::new(clip))),
        )
    })
    .into()
}

fn object(id: &str, components: Vec<Value>) -> Value {
    json!({
        "id": id, "name": id, "enabled": true, "parent": null,
        "transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
        "components": components,
    })
}

fn source(id: &str, clip: &str, extra: Value) -> Value {
    let mut source = json!({
        "id": id, "enabled": true, "type": "audio_source", "clip": clip,
        "play_on_start": false,
    });
    for (key, value) in extra.as_object().unwrap() {
        source[key] = value.clone();
    }
    source
}

/// A leading loop, as music that sets the beat is set up.
fn leading() -> Value {
    json!({"looping": true, "play_on_start": true, "sets_beat": true})
}

fn read(objects: Vec<Value>, script: &str) -> ComponentScene {
    let scene = json!({
        "format": "rot-scene",
        "format_version": FORMAT_VERSION,
        "scene": {"id": "beats", "objects": objects},
    });
    let mut scene = ComponentScene::read_json(scene.to_string().as_bytes()).expect("scene");
    let text = format!(
        r#"
        local band, a, b, hit, flat
        return {{
            on_start = function(_, _, h)
                band = h.find("band")
                a = band:component("AudioSource", "a")
                b = band:component("AudioSource", "b")
                hit = band:component("AudioSource", "hit")
                flat = band:component("AudioSource", "flat")
            end,
            on_beat = function(_, _, bar, beat, h)
                h.log(string.format("beat %d %d", bar, beat))
                if hits then hit:play_one_shot{{on = "beat"}} end
            end,
            on_update = function(_, _, _, h)
                local f, t = h.frame(), h.time()
                local function at(when) return t >= when - 1e-6 and t - h.dt() < when - 1e-6 end
                {script}
            end,
        }}
        "#
    )
    .replace("local band", "local hits = true\n        local band");
    let file = ScriptFile {
        asset_id: "director".into(),
        path: "Assets/Director.lua".into(),
        text,
    };
    scene
        .bake_script_assets([("director".to_owned(), file)].into())
        .expect("baked");
    scene
}

/// A band whose source `a` has `lead` set, and a script that runs `script`
/// each tick.
fn scene(lead: Value, script: &str) -> ComponentScene {
    let band = vec![
        source("a", "calm", lead),
        source("b", "battle", json!({"looping": true})),
        source("hit", "hit", json!({})),
        source("flat", "flat", json!({"looping": true})),
    ];
    let director = vec![json!({
        "id": "script", "enabled": true, "type": "script", "source_kind": "asset",
        "binding": {"object_id": "director", "source_id": "director", "enabled": true,
            "properties": {}},
    })];
    read(
        vec![object("band", band), object("director", director)],
        script,
    )
}

struct Game {
    engine: Engine,
    runtime: Runtime,
    output: Output,
    rate: f64,
    sample_rate: u32,
    /// Seconds the mixer has played.
    played: f64,
    samples: Vec<[f32; 2]>,
    said: Vec<String>,
}

impl Game {
    fn new(scene: &ComponentScene, rate: f64, sample_rate: u32) -> Self {
        // A device's rate may not be the sounds'; the slow tests keep to one.
        let sounds = sounds_at(if sample_rate == 8_000 { 8_000 } else { RATE });
        let mut engine = engine(rate, &sounds);
        let runtime = engine.reset_component(scene, 0).unwrap();
        let mut game = Self {
            engine,
            runtime,
            output: Output::offline_at(sounds, sample_rate),
            rate,
            sample_rate,
            played: 0.0,
            samples: Vec::new(),
            said: Vec::new(),
        };
        game.commit();
        game
    }

    fn commit(&mut self) {
        self.output
            .commit(&self.runtime, Instant::now(), Some(false));
        let said = self.runtime.script_logs().iter();
        self.said.extend(said.map(|log| log.message.clone()));
    }

    /// Render without a tick: the game stalls.
    fn stall(&mut self, seconds: f64) {
        self.played += seconds;
        let end = (self.played * f64::from(self.sample_rate)).round() as usize;
        let samples = self.output.render(end - self.samples.len());
        self.samples.extend(samples.as_chunks::<2>().0);
    }

    fn tick(&mut self) {
        self.stall(1.0 / self.rate);
        self.engine.step(&mut self.runtime).unwrap();
        self.commit();
    }

    /// Run until the game's clock reads `seconds`.
    fn until(mut self, seconds: f64) -> Self {
        while (self.runtime.tick() as f64) < seconds * self.rate - 1e-6 {
            self.tick();
        }
        self
    }

    /// The frames a channel clicks at, louder than `level`.
    fn clicks(&self, channel: usize, level: f32) -> Vec<usize> {
        let mut found: Vec<usize> = Vec::new();
        for (index, frame) in self.samples.iter().enumerate() {
            let sample = frame[channel].abs();
            if sample <= level {
                continue;
            }
            match found.last_mut() {
                // One click between two samples sounds in both.
                Some(last) if index - *last < 8 => {
                    if self.samples[*last][channel].abs() < sample {
                        *last = index;
                    }
                }
                _ => found.push(index),
            }
        }
        found
    }

    fn line(&self) -> &Line {
        self.output.device.as_ref().unwrap().line()
    }

    /// How many samples each hit is from the music's nearest click.
    fn off_the_music(&self) -> Vec<usize> {
        let music = self.clicks(0, 0.15);
        self.clicks(1, 0.3)
            .iter()
            .map(|hit| music.iter().map(|beat| beat.abs_diff(*hit)).min().unwrap())
            .collect()
    }
}

fn engine(rate: f64, sounds: &Sounds) -> Engine {
    let mut engine = Engine::new(Limits {
        fixed_dt: 1.0 / rate,
        ..Limits::default()
    })
    .unwrap();
    engine.set_sound_durations(sound_durations(sounds));
    engine.set_sound_beats(sound_beats(sounds));
    engine
}

const TICK_RATES: [f64; 3] = [20.0, 60.0, 144.0];

#[test]
fn hits_land_within_a_sample_of_the_music_at_any_tick_rate() {
    // A pause at 3 s for half a second, music a fifth faster from 5 s, and
    // a stall of half a second after 7 s.
    let script = r#"
        if at(3) then h.audio.set_paused(true) end
        if at(3.5) then h.audio.set_paused(false) end
        if at(5) then a:set_pitch(1.2) end
        if at(8.1) then a:set_pitch(0.7) end
    "#;
    for sample_rate in [44_100, 48_000] {
        for rate in TICK_RATES {
            let mut game = Game::new(&scene(leading(), script), rate, sample_rate).until(7.05);
            game.stall(0.5);
            let game = game.until(12.0);
            let off = game.off_the_music();
            // 6 beats before the pause, then 120, 144 and 84 a minute.
            assert!(off.len() >= 18, "{rate}: {} hits", off.len());
            assert!(off.iter().all(|off| *off <= 1), "{rate}: {off:?}");
            eprintln!(
                "{rate} ticks, {sample_rate} Hz: {} hits, at most {} samples off",
                off.len(),
                off.iter().max().unwrap()
            );
        }
    }
}

#[test]
fn hits_on_a_scripts_clock_keep_its_tempo_to_the_sample() {
    // Beat 1 is a tenth of a second after the clock starts, in tick 1. The
    // tempo doubles at the first beat after 3 s.
    let script = r#"
        if f == 1 then h.audio.start_clock(110); hit:play_one_shot{on = "beat"} end
        if at(3) then h.audio.set_tempo(220) end
    "#;
    for sample_rate in [44_100, 48_000] {
        let mut all = Vec::new();
        for rate in TICK_RATES {
            let game = Game::new(&scene(json!({}), script), rate, sample_rate).until(6.0);
            let hits = game.clicks(1, 0.3);
            assert!(hits.len() > 12, "{rate}: {hits:?}");
            // Each tick's sounds are read when it is committed.
            let start = 1.0 / rate + 0.1;
            // Beats 1 to 7 at 110, then twice as fast.
            for (beat, hit) in hits.iter().enumerate() {
                let slow = beat.min(6) as f64;
                let beats = slow + (beat as f64 - slow) / 2.0;
                let at = (start + beats * 60.0 / 110.0) * f64::from(sample_rate);
                // The clock starts with the block after it is read.
                let late = *hit as f64 - at;
                assert!((-1.0..=129.0).contains(&late), "{rate}: beat {beat} {late}");
            }
            let gaps: Vec<usize> = hits.windows(2).map(|two| two[1] - two[0]).collect();
            all.push(gaps);
        }
        for gaps in &all {
            for (one, two) in gaps.iter().zip(&all[0]) {
                assert!(one.abs_diff(*two) <= 1, "{all:?}");
            }
        }
    }
}

/// Why the mixer counts beats itself: a start timed by Kira's clock waits
/// for the edge of a block.
#[test]
fn kiras_own_clock_starts_a_sound_at_the_edge_of_a_block() {
    use kira::{
        backend::{Backend, Renderer},
        clock::ClockSpeed,
        sound::static_sound::StaticSoundData,
        AudioManager, AudioManagerSettings,
    };
    struct Memory(Option<Renderer>, u32);
    impl Backend for Memory {
        type Settings = u32;
        type Error = ();
        fn setup(rate: u32, _: usize) -> Result<(Self, u32), ()> {
            Ok((Self(None, rate), rate))
        }
        fn start(&mut self, renderer: Renderer) -> Result<(), ()> {
            self.0 = Some(renderer);
            Ok(())
        }
    }
    for rate in [44_100, 48_000] {
        let settings = AudioManagerSettings::<Memory> {
            backend_settings: rate,
            ..Default::default()
        };
        let mut manager = AudioManager::new(settings).unwrap();
        let mut clock = manager
            .add_clock(ClockSpeed::TicksPerMinute(123.0))
            .unwrap();
        let sound = |tick| {
            StaticSoundData {
                sample_rate: rate,
                frames: [Frame::new(1.0, 1.0)].into(),
                settings: Default::default(),
                slice: None,
            }
            .start_time(clock.time() + tick)
        };
        for tick in 1..=8 {
            manager.play(sound(tick)).unwrap();
        }
        clock.start();
        let mut samples = vec![0.0; rate as usize * 2 * 4];
        let backend = manager.backend_mut();
        assert_eq!(backend.1, rate);
        let renderer = backend.0.as_mut().unwrap();
        for chunk in samples.chunks_mut(1024) {
            renderer.on_start_processing();
            renderer.process(chunk, 2);
        }
        let heard = samples.as_chunks::<2>().0.iter().enumerate();
        let off: Vec<f64> = heard
            .filter(|(_, frame)| frame[0] > 0.5)
            .enumerate()
            .map(|(index, (frame, _))| {
                frame as f64 - (index + 1) as f64 * 60.0 / 123.0 * f64::from(rate)
            })
            .collect();
        eprintln!("Kira's clock at {rate} Hz, samples off each beat: {off:.1?}");
        assert_eq!(off.len(), 8);
        let most = off.iter().fold(0.0f64, |most, off| most.max(off.abs()));
        assert!(most > 1.0, "exact now, so the mixer's own count can go");
    }
}

#[test]
fn a_crossfade_on_a_bar_starts_the_new_loop_on_its_first_beat() {
    let script = r#"
        hits = false
        if at(2.6) then h.audio.crossfade(a, b, 0.05, {on = "bar"}) end
    "#;
    for rate in TICK_RATES {
        let mut lead = scene(leading(), script);
        // `battle` takes the clock over with its own tempo.
        for component in &mut lead.objects[0].components {
            if let rot_scene::component_scene::Component::AudioSource(source) = &mut component.kind
            {
                source.sets_beat |= component.id == "b";
            }
        }
        let game = Game::new(&lead, rate, RATE).until(8.0);
        let music = game.clicks(0, 0.15);
        let gaps: Vec<usize> = music.windows(2).map(|two| two[1] - two[0]).collect();
        // Two bars of `calm`, 24,000 samples a beat, and the beat it fades
        // from; then `battle`, whose clicks are every 19,200 and which starts
        // half way between two, at its First Beat.
        assert!(gaps[..8].iter().all(|gap| *gap == 24_000), "{gaps:?}");
        assert_eq!(gaps[8], 9_600, "{rate}: {gaps:?}");
        assert!(gaps[9..].iter().all(|gap| *gap == 19_200), "{gaps:?}");
        assert!(gaps.len() > 14);
        assert_eq!(
            game.said.iter().filter(|line| *line == "beat 3 1").count(),
            1
        );
    }
}

#[test]
fn stops_restarts_and_fades_happen_on_the_beat() {
    // Beat 1 at 0.1 s after tick 1, 60 a minute.
    let level = |script: &str| {
        let script = format!(
            "hits = false
            if f == 1 then h.audio.start_clock(60) end
            {script}"
        );
        let game = Game::new(&scene(json!({}), &script), 60.0, RATE).until(6.0);
        // The count moves from the block after the one that reads it.
        let beat = RATE as usize / 60 + 128 + RATE as usize / 10;
        move |beats: f64| {
            let at = beat as f64 + (beats - 1.0) * f64::from(RATE);
            game.samples[at as usize][0]
        }
    };
    let near = |a: f32, b: f32| (a - b).abs() < 0.004;
    let play = "if f == 30 then flat:play{on = 'beat'} end\n";
    let heard = level(play);
    assert_eq!((heard(1.999), heard(2.001)), (0.0, 0.25));
    let heard = level(&format!(
        "{play} if at(1.5) then flat:stop{{on = 'beat'}} end"
    ));
    assert_eq!((heard(2.999), heard(3.02)), (0.25, 0.0));
    assert!(near(heard(3.005), 0.125), "{}", heard(3.005));
    let heard = level(&format!(
        "{play} if at(1.5) then h.audio.crossfade(flat, hit, 1, {{on = 'beat'}}) end"
    ));
    assert_eq!(heard(2.999), 0.25);
    assert!(near(heard(3.5), 0.25 * 0.5f32.sqrt()), "{}", heard(3.5));
    assert_eq!(heard(4.1), 0.0);
    let heard = level("if f == 30 then h.audio.crossfade(hit, flat, 1, {on = 'beat'}) end");
    assert_eq!(heard(1.99), 0.0);
    assert!(near(heard(2.5), 0.25 * 0.5f32.sqrt()), "{}", heard(2.5));
    assert_eq!(heard(3.1), 0.25);
    // A restart leaves no gap: the old voice ends as the new one begins.
    let heard = level(&format!(
        "{play} if at(2) then flat:play{{on = 'beat'}} end"
    ));
    for beats in [3.98, 3.999, 4.0, 4.002, 4.005, 4.02] {
        assert!(heard(beats) >= 0.249, "{beats}: {}", heard(beats));
    }
}

#[test]
fn a_waiting_sound_is_never_heard_once_it_is_called_off() {
    let ends = [
        ("", 1),
        ("flat:stop()", 0),
        ("flat:pause()", 0),
        ("band:set_enabled(false)", 0),
        ("h.destroy(band)", 0),
        ("h.audio.stop_clock()", 0),
        ("flat:set_volume(0)", 0),
        (
            "h.audio.set_bus_volume('Music', 0); h.audio.set_bus_volume('SFX', 0)",
            0,
        ),
        // Muted by the mixer, not ended: heard once the bus is up again.
        ("h.audio.set_paused(true)", 0),
        ("flat:play{on = 'bar'}", 1),
    ];
    for (end, heard) in ends {
        let script = format!(
            "hits = false
            if f == 1 then h.audio.start_clock(60) end
            if f == 30 then flat:play{{on = 'beat'}} end
            if f == 40 then {end} end"
        );
        let game = Game::new(&scene(json!({}), &script), 60.0, RATE).until(6.0);
        let sounded = game.samples.iter().any(|frame| frame[0] != 0.0);
        assert_eq!(i32::from(sounded), heard, "{end}");
    }
}

#[test]
fn a_full_mixer_steals_for_a_sound_on_the_beat_and_never_grows() {
    let script = r#"
        hits = false
        if f == 1 then h.audio.start_clock(60) end
        if f == 30 or f == 31 then for _ = 1, 50 do
            hit:play_one_shot{on = "beat", volume = 0.01}
        end end
    "#;
    let game = Game::new(&scene(json!({}), script), 60.0, RATE).until(2.0);
    let peak = game
        .samples
        .iter()
        .fold(0.0f32, |peak, frame| peak.max(frame[1]));
    assert!((peak - 0.009 * 64.0).abs() < 0.004, "64 at once: {peak}");
    assert_eq!(game.clicks(1, 0.001).len(), 1);
}

#[test]
fn the_source_that_sets_the_beat_holds_it_while_paused() {
    let script = "
        if at(1.7) then a:pause() end
        if at(2.9) then a:play() end
    ";
    for rate in TICK_RATES {
        let game = Game::new(&scene(leading(), script), rate, RATE).until(6.0);
        let off = game.off_the_music();
        assert!(off.len() >= 8 && off.iter().all(|off| *off <= 1), "{off:?}");
        assert!(game.line().drift().abs() < 0.03, "{}", game.line().drift());
    }
}

#[test]
fn a_stall_is_made_up_without_a_jump_in_the_music() {
    let mut game = Game::new(&scene(leading(), ""), 60.0, 8_000).until(2.0);
    game.stall(0.5);
    // Half a second at 1% takes 50 s.
    let game = game.until(70.0);
    let music = game.clicks(0, 0.03);
    let gaps: Vec<usize> = music.windows(2).map(|two| two[1] - two[0]).collect();
    // 4,000 samples a beat, slower by a hundredth while it waits.
    assert!(
        gaps.iter().all(|gap| (3_999..=4_042).contains(gap)),
        "{gaps:?}"
    );
    let slowed = gaps.iter().filter(|gap| **gap > 4_030).count();
    assert!((90..=110).contains(&slowed), "{slowed} beats slowed");
    assert!(gaps[gaps.len() - 20..].iter().all(|gap| *gap <= 4_001));
    assert!(game.line().drift().abs() < DRIFT_SECONDS);
    let off = game.line().position() - game.runtime.beat_clock().unwrap().count.position;
    assert!((off * 0.5).abs() < DRIFT_SECONDS, "{off} beats");
    // Hits stay with the music all the way.
    let hits = game.clicks(1, 0.05);
    let near = |hit: &usize| music.iter().any(|beat| beat.abs_diff(*hit) <= 1);
    assert!(hits.len() > 130 && hits.iter().all(near));
}

#[test]
fn with_nothing_to_hear_the_clock_moves_to_the_game_at_once() {
    let script = "if f == 1 then h.audio.start_clock(120) end";
    let mut game = Game::new(&scene(json!({}), script), 60.0, RATE).until(2.0);
    game.stall(0.5);
    let game = game.until(4.0);
    let off = game.line().position() - game.runtime.beat_clock().unwrap().count.position;
    assert!((off * 0.5).abs() < DRIFT_SECONDS, "{off} beats");
}

#[test]
fn loops_of_one_length_are_in_step_after_ten_minutes() {
    // Two layers of one length start together; a pause of the game and one
    // of both layers come between.
    let mut layers = scene(
        leading(),
        r#"
        hits = false
        if at(30) then h.audio.set_paused(true) end
        if at(31.3) then h.audio.set_paused(false) end
        if at(60) then a:pause(); b:pause() end
        if at(61.7) then a:play(); b:play() end
        "#,
    );
    for component in &mut layers.objects[0].components {
        if let rot_scene::component_scene::Component::AudioSource(source) = &mut component.kind {
            if component.id == "b" {
                source.clip = Some("layer".into());
                source.play_on_start = true;
            }
        }
    }
    let layer = AudioClip {
        beat: Some(SoundBeat::new(120.0)),
        ..clicks(8_000, 2.0, 1, 0.9, &[0.0, 0.5, 1.0, 1.5])
    };
    let mut sounds = sounds_at(8_000);
    let layer = Arc::new(ResolvedSound::Decoded(Arc::new(layer)));
    sounds.insert("layer".into(), layer);
    let mut engine = engine(20.0, &sounds);
    let runtime = engine.reset_component(&layers, 0).unwrap();
    let mut game = Game {
        engine,
        runtime,
        output: Output::offline_at(sounds, 8_000),
        rate: 20.0,
        sample_rate: 8_000,
        played: 0.0,
        samples: Vec::new(),
        said: Vec::new(),
    };
    game.commit();
    let game = game.until(603.0);
    let (one, two) = (game.clicks(0, 0.05), game.clicks(1, 0.05));
    assert!(one.len() > 1_190, "{}", one.len());
    assert_eq!(one, two);
    // And with the count: 4,000 samples a beat to the end.
    let last: Vec<usize> = one[one.len() - 20..].to_vec();
    assert!(last.windows(2).all(|two| two[1] - two[0] == 4_000));
    let position = game.line().position();
    let since = (game.samples.len() - one.last().unwrap()) as f64 / 4_000.0;
    let beat = position - since;
    assert!((beat - beat.round()).abs() < 0.001, "{beat}");
}

#[test]
fn kept_music_keeps_its_beat_through_a_scene_change() {
    let keep = |scene: &mut ComponentScene| {
        let mut keep = scene.objects[0].components[0].clone();
        keep.id = "keep".into();
        keep.kind = rot_scene::component_scene::Component::KeepAcrossScenes;
        scene.objects[0].components.push(keep);
    };
    let mut first = scene(leading(), "if at(2.3) then h.load_scene('next') end");
    keep(&mut first);
    let mut second = scene(json!({}), "");
    second.objects.remove(0);
    let sounds = sounds();
    let mut engine_of_first = engine(60.0, &sounds);
    let session = SceneSession::new(
        vec![
            ("a.scene.json".into(), "a".into()),
            ("b.scene.json".into(), "next".into()),
        ],
        "a.scene.json".into(),
    );
    let runtime = engine_of_first
        .reset_component_with_session(&first, 0, false, session)
        .unwrap();
    let mut game = Game {
        engine: engine_of_first,
        runtime,
        output: Output::offline_at(sounds.clone(), RATE),
        rate: 60.0,
        sample_rate: RATE,
        played: 0.0,
        samples: Vec::new(),
        said: Vec::new(),
    };
    game.commit();
    while !game.runtime.has_scene_request() {
        game.tick();
    }
    game.runtime.take_scene_request();
    let arrival = game.runtime.carry_kept_into(&mut second).unwrap();
    let session = game
        .runtime
        .scene_session_for("b.scene.json".into())
        .with_kept(arrival);
    game.engine = engine(60.0, &sounds);
    game.runtime = game
        .engine
        .reset_component_with_session(&second, 0, false, session)
        .unwrap();
    let kept = game.runtime.kept_sounds();
    assert!(!kept.is_empty());
    game.output.carry(sounds, None, &kept);
    // Loading took a while; the music went on.
    game.stall(0.2);
    game.commit();
    let game = game.until(4.0);
    let gaps: Vec<usize> = game
        .clicks(0, 0.15)
        .windows(2)
        .map(|two| two[1] - two[0])
        .collect();
    assert!(gaps.len() >= 11);
    assert!(
        gaps.iter().all(|gap| (23_990..=24_250).contains(gap)),
        "{gaps:?}"
    );
    let off = game.off_the_music();
    assert!(off.len() >= 9 && off.iter().all(|off| *off <= 1), "{off:?}");
}

#[test]
fn without_a_device_scripts_see_the_same_beats() {
    let scene = scene(leading(), "if at(2) then b:play{on = 'bar'} end");
    let heard = Game::new(&scene, 60.0, RATE).until(5.0);
    let sounds = sounds();
    let mut engine = engine(60.0, &sounds);
    let runtime = engine.reset_component(&scene, 0).unwrap();
    let mut output = Output::offline_at(sounds, RATE);
    output.unavailable = true;
    let mut silent = Game {
        engine,
        runtime,
        output,
        rate: 60.0,
        sample_rate: RATE,
        played: 0.0,
        samples: Vec::new(),
        said: Vec::new(),
    };
    silent.commit();
    let mut silent = silent.until(5.0);
    assert!(heard.said.len() >= 9);
    assert_eq!(heard.said, silent.said);
    assert_eq!(
        silent.output.status(),
        super::super::OutputStatus::Unavailable
    );
    assert!(silent.samples.iter().all(|frame| *frame == [0.0; 2]));
}

#[test]
fn a_clock_changes_no_sample_of_sounds_that_do_not_use_it() {
    let heard = |script: &str| {
        let script = format!(
            "hits = false
            {script}
            if f == 5 then flat:set_volume(0.5); flat:play(); flat:set_pitch(1.1) end
            if f == 40 then flat:fade_to(0.2, 0.5) end
            if f % 17 == 0 then hit:play_one_shot(0.7) end
            if f == 90 then flat:pause() end
            if f == 100 then flat:play() end"
        );
        Game::new(&scene(json!({}), &script), 60.0, RATE)
            .until(3.0)
            .samples
    };
    let plain = heard("");
    assert!(plain.iter().any(|frame| frame[0] != 0.0));
    let clocked = heard("if f == 3 then h.audio.start_clock(133) end");
    let same = plain
        .iter()
        .zip(&clocked)
        .all(|(a, b)| a[0].to_bits() == b[0].to_bits() && a[1].to_bits() == b[1].to_bits());
    assert!(same && plain.len() == clocked.len());
}

/// A 16-bit stereo WAV file of `clip`, opened as a streamed sound.
fn streamed(folder: &std::path::Path, name: &str, clip: &AudioClip) -> Arc<ResolvedSound> {
    let bytes = clip.frames.len() as u32 * 4;
    let mut wav = Vec::from(*b"RIFF");
    wav.extend((bytes + 36).to_le_bytes());
    wav.extend(*b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1u16, 2].map(u16::to_le_bytes).concat());
    wav.extend([RATE, RATE * 4].map(u32::to_le_bytes).concat());
    wav.extend([4u16, 16].map(u16::to_le_bytes).concat());
    wav.extend(*b"data");
    wav.extend(bytes.to_le_bytes());
    for sample in clip.frames.iter().flatten() {
        wav.extend(((sample * 32_767.0) as i16).to_le_bytes());
    }
    std::fs::write(folder.join(name), wav).unwrap();
    let file = std::path::Path::new(name);
    let stream = rot_assets::SoundStream::packaged(folder, file, name).unwrap();
    Arc::new(ResolvedSound::Streaming(stream).with_beat(clip.beat))
}

#[test]
fn streamed_music_and_a_streamed_layer_started_on_a_bar_are_in_step() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let loop_on = |channel| AudioClip {
        beat: Some(SoundBeat::new(120.0)),
        ..clicks(RATE, 2.0, channel, 0.9, &[0.0, 0.5, 1.0, 1.5])
    };
    let mut sounds = sounds();
    sounds.insert("calm".into(), streamed(&root, "calm.wav", &loop_on(0)));
    sounds.insert("battle".into(), streamed(&root, "layer.wav", &loop_on(1)));
    let script = "hits = false
        if at(1) then b:play{on = 'bar'} end";
    let mut engine = engine(60.0, &sounds);
    let runtime = engine
        .reset_component(&scene(leading(), script), 0)
        .unwrap();
    let mut game = Game {
        engine,
        runtime,
        output: Output::offline_at(sounds, RATE),
        rate: 60.0,
        sample_rate: RATE,
        played: 0.0,
        samples: Vec::new(),
        said: Vec::new(),
    };
    game.commit();
    // Frames rendered when each stream was last seen waiting.
    let mut began = std::collections::BTreeMap::new();
    while game.runtime.tick() < 600 {
        // An offline render outruns a device, so wait for the decoder.
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        for cue in game.output.device.as_ref().unwrap().cues() {
            for stream in lock(&cue.shared.streams).iter() {
                let now = game.samples.len();
                let began = began.entry(Arc::as_ptr(stream)).or_insert(now);
                if cue.waiting() {
                    *began = now;
                }
                let need = now - *began + BUFFERED_FRAMES * 2;
                while stream.sent.load(Ordering::Acquire) < need {
                    assert!(Instant::now() < deadline, "the stream stopped");
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        }
        game.tick();
    }
    assert_eq!(began.len(), 2, "both are streamed");
    let gaps: Vec<usize> = game
        .clicks(0, 0.3)
        .windows(2)
        .map(|two| two[1] - two[0])
        .collect();
    assert!(gaps.len() >= 18 && gaps.iter().all(|gap| *gap == 24_000));
    // From bar 2, at 2 s, to 10 s.
    let off = game.off_the_music();
    assert!(
        off.len() >= 15 && off.iter().all(|off| *off <= 1),
        "{off:?}"
    );
}

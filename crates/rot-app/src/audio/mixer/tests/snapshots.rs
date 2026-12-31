//! Mixer snapshots heard: scripts call `host.audio`, each tick's mixer goes
//! to a device as the player sends it, and the render is read back.
use super::super::super::offline::Offline;
use super::*;
use rot_behavior::{Engine, Limits, Runtime, SceneSession, DEFAULT_FIXED_TICK};
use rot_scene::audio_mixer::{AudioMixerSettings, AudioSnapshot, BusCompressor, BusEffects, BusEq};
use rot_scene::audio_zone::{AudioReverbZone, ZoneFrame, ZoneShape};
use rot_scene::component_scene::{ComponentScene, ScriptFile, FORMAT_VERSION};

const RATE: u32 = 48_000;
/// A whole number of cycles of the tones below.
const PER_TICK: usize = 800;
const LEVEL: f32 = 0.4;

/// A loop of a tone of `cycles` in `period` samples on the left channel.
fn tone(cycles: usize, period: usize) -> ResolvedSound {
    ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: RATE,
        frames: (0..RATE as usize)
            .map(|frame| {
                let phase = (frame * cycles % period) as f32 / period as f32;
                [(std::f32::consts::TAU * phase).sin() * LEVEL, 0.0]
            })
            .collect(),
    }))
}

/// Every effect at once, on a bus.
fn all_effects() -> BusEffects {
    BusEffects {
        low_pass_hz: Some(200.0),
        high_pass_hz: Some(90.0),
        reverb: 0.5,
        reverb_size: 0.9,
        echo: 0.5,
        echo_ms: 120.0,
        eq: Some(BusEq {
            low_db: 6.0,
            ..BusEq::default()
        }),
        compressor: Some(BusCompressor::default()),
        ..BusEffects::default()
    }
}

/// Muffled (a low-pass on Music), Thin (a high-pass), Dull (Master's high shelf down), Wild
/// (every effect), Clear (none of them) and Quiet (volumes only).
fn settings() -> AudioMixerSettings {
    let snapshot = |name: &str, effects: Vec<(&str, BusEffects)>| AudioSnapshot {
        name: name.into(),
        volumes: Default::default(),
        effects: effects
            .into_iter()
            .map(|(id, effects)| (id.to_owned(), effects))
            .collect(),
    };
    let low_pass = BusEffects {
        low_pass_hz: Some(200.0),
        reverb: 0.4,
        ..BusEffects::default()
    };
    let shelf = BusEffects {
        eq: Some(BusEq {
            high_hz: 800.0,
            high_db: -24.0,
            ..BusEq::default()
        }),
        ..BusEffects::default()
    };
    let master = BusEffects {
        compressor: Some(BusCompressor::default()),
        ..shelf
    };
    let none = BusEffects::default();
    let snapshots = vec![
        snapshot(
            "Muffled",
            vec![(
                MUSIC_BUS,
                BusEffects {
                    reverb: 0.0,
                    ..low_pass
                },
            )],
        ),
        snapshot(
            "Thin",
            vec![(
                MUSIC_BUS,
                BusEffects {
                    high_pass_hz: Some(400.0),
                    ..none
                },
            )],
        ),
        snapshot("Roomy", vec![(MUSIC_BUS, low_pass)]),
        snapshot("Dull", vec![(MASTER_BUS, shelf)]),
        snapshot(
            "Wild",
            vec![(MASTER_BUS, master), (MUSIC_BUS, all_effects())],
        ),
        snapshot("Clear", vec![(MASTER_BUS, none), (MUSIC_BUS, none)]),
        AudioSnapshot {
            name: "Quiet".into(),
            volumes: [(MUSIC_BUS.into(), 0.3), (MASTER_BUS.into(), 0.8)].into(),
            effects: Default::default(),
        },
    ];
    let settings = AudioMixerSettings {
        snapshots,
        ..AudioMixerSettings::default()
    };
    settings.validate().unwrap();
    settings
}

/// A game whose script runs `body` each tick, with `f` as the frame number,
/// and a device playing its mixer.
struct Game {
    engine: Engine,
    runtime: Runtime,
    device: Device<Offline>,
}

impl Game {
    fn new(body: &str) -> Self {
        let scene = serde_json::json!({
            "format": "rot-scene",
            "format_version": FORMAT_VERSION,
            "scene": {"id": "mix", "objects": [{
                "id": "mix", "name": "Mix", "enabled": true, "parent": null,
                "transform": {"translation": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1]},
                "components": [{
                    "id": "mix-script", "enabled": true, "type": "script", "source_kind": "asset",
                    "binding": {"object_id": "mix", "source_id": "mix", "enabled": true, "properties": {}}
                }]
            }]}
        });
        let mut scene = ComponentScene::read_json(scene.to_string().as_bytes()).unwrap();
        let file = ScriptFile {
            asset_id: "mix".into(),
            path: "Assets/Mix.lua".into(),
            text: format!(
                "return {{ on_update = function(_, _, _, h) local f = h.frame() {body} end }}"
            ),
        };
        scene
            .bake_script_assets([("mix".to_owned(), file)].into())
            .unwrap();
        assert_eq!(
            (DEFAULT_FIXED_TICK.as_secs_f64() * f64::from(RATE)).round() as usize,
            PER_TICK
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let session = SceneSession::new(Vec::new(), "mix".into()).with_audio_settings(settings());
        let runtime = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        let mut device = Device::new_offline(RATE, runtime.audio_mixer()).unwrap();
        device.set_mixer(runtime.audio_mixer(), false, false);
        Self {
            engine,
            runtime,
            device,
        }
    }

    fn play(&mut self, bus: &str, period: usize) {
        self.play_cycles(bus, 1, period);
    }

    fn play_cycles(&mut self, bus: &str, cycles: usize, period: usize) {
        assert_eq!(
            self.device.play(
                bus,
                &tone(cycles, period),
                request(bus, Some(bus), Route::Flat(None))
            ),
            OutputStatus::Ready
        );
    }

    /// One tick, and what the left channel played in it.
    fn tick(&mut self) -> Vec<f32> {
        self.frame(1)
    }

    /// A drawn frame of `ticks` ticks, of which the device gets the last.
    fn frame(&mut self, ticks: usize) -> Vec<f32> {
        for _ in 0..ticks {
            self.engine.step(&mut self.runtime).unwrap();
        }
        self.device
            .set_mixer(self.runtime.audio_mixer(), false, false);
        let mut samples = vec![0.0; PER_TICK * ticks * 2];
        self.device.render(&mut samples);
        samples.iter().step_by(2).copied().collect()
    }

    fn ticks(&mut self, ticks: usize) -> Vec<f32> {
        (0..ticks).flat_map(|_| self.tick()).collect()
    }
}

/// The level of the tone in each `span` samples, 1 for the tone as it is.
fn levels(samples: &[f32], span: usize) -> Vec<f32> {
    samples
        .chunks(span)
        .map(|chunk| {
            let mean = chunk.iter().map(|sample| sample * sample).sum::<f32>() / chunk.len() as f32;
            (2.0 * mean).sqrt() / LEVEL
        })
        .collect()
}

fn largest_change(levels: &[f32]) -> f32 {
    levels
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_high_tone_falls_steadily_as_a_snapshot_brings_a_low_pass_in() {
    // 6 kHz, 8 samples to a cycle.
    let mut game = Game::new(
        r#"if f == 11 then h.audio.set_snapshot("Muffled", 2) end
           if f == 151 then h.audio.set_snapshot("Clear", 2) end"#,
    );
    game.play(MUSIC_BUS, 8);
    let before = levels(&game.ticks(10), PER_TICK);
    assert!((before[9] - 1.0).abs() < 1e-3, "{before:?}");
    let heard = game.ticks(140);
    let down = levels(&heard, PER_TICK);
    for (tick, pair) in down.windows(2).enumerate() {
        assert!(pair[1] <= pair[0] + 1e-3, "tick {tick}: {pair:?}");
    }
    eprintln!(
        "6 kHz under a 2 s move to 200 Hz: {:.3} at 0.5 s, {:.3} at 1 s, {:.4} at 2 s",
        down[30], down[60], down[125]
    );
    // It takes the time asked for: half way the cutoff is 2 kHz, and a tone
    // at 6 kHz is lowered by its share, not gone.
    assert!(down[30] > 0.3 && down[60] > 0.05, "{down:?}");
    assert!(down[60] < 0.2 && down[125] < 0.002, "{down:?}");
    let back = game.ticks(140);
    let up = levels(&back, PER_TICK);
    for (tick, pair) in up.windows(2).enumerate() {
        assert!(pair[1] >= pair[0] - 1e-3, "tick {tick}: {pair:?}");
    }
    assert!((up[139] - 1.0).abs() < 1e-3);

    // No step of the level is above that of a plain volume change.
    let mut plain = Game::new(r#"if f == 11 then h.audio.set_bus_volume("Music", 0) end"#);
    plain.play(MUSIC_BUS, 8);
    let volume = largest_change(&levels(&plain.ticks(30), 8)[8..]);
    let moved = largest_change(&levels(&heard, 8)).max(largest_change(&levels(&back, 8)));
    eprintln!("largest change in a cycle: {moved:.5}, a volume change {volume:.5}");
    assert!(moved <= volume, "{moved} against {volume}");
}

#[test]
fn going_back_gives_the_first_mix_again_sample_for_sample() {
    let mut game = Game::new(
        r#"if f == 5 then h.audio.set_snapshot("Wild", 0.5) end
           if f == 50 then h.audio.set_snapshot("Clear", 0.5) end"#,
    );
    let mut untouched = Game::new("");
    game.play(MUSIC_BUS, 100);
    untouched.play(MUSIC_BUS, 100);
    let bits = |samples: Vec<f32>| samples.iter().map(|s| s.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(game.ticks(4)), bits(untouched.ticks(4)));
    assert_ne!(bits(game.ticks(45)), bits(untouched.ticks(45)));
    // Half a second back, and the 50 ms each change glides over.
    game.ticks(40);
    untouched.ticks(40);
    let (back, first) = (game.ticks(20), untouched.ticks(20));
    assert!(first.iter().any(|sample| *sample != 0.0));
    assert_eq!(bits(back), bits(first));
}

#[test]
fn a_snapshot_of_volumes_renders_the_same_samples_as_fade_bus() {
    let render = |body: &str| {
        let mut game = Game::new(body);
        game.play(MUSIC_BUS, 100);
        let samples = game.ticks(60);
        samples.iter().map(|s| s.to_bits()).collect::<Vec<_>>()
    };
    let snapshot = render(r#"if f == 5 then h.audio.set_snapshot("Quiet", 0.5) end"#);
    let fades = render(
        r#"if f == 5 then
               h.audio.fade_bus("Master", 0.8, 0.5)
               h.audio.fade_bus("Music", 0.3, 0.5)
           end"#,
    );
    assert_eq!(snapshot, fades);
    assert_ne!(snapshot, render(""));
}

#[test]
fn a_device_that_gets_every_second_tick_ends_a_move_with_its_clock() {
    let mut game = Game::new(r#"if f == 11 then h.audio.set_snapshot("Muffled", 0.25) end"#);
    game.play(MUSIC_BUS, 100);
    game.ticks(10);
    let mut finish = game.frame(2);
    while !game.runtime.audio_mixer().effect_fades.is_empty() {
        finish = game.frame(2);
    }
    let finish = levels(&finish[PER_TICK..], PER_TICK)[0];
    let settled = levels(&game.ticks(20), PER_TICK)[19];
    assert!((finish - settled).abs() < 0.01, "{finish} then {settled}");
}

#[test]
fn a_bus_that_first_sounds_midway_starts_at_the_effects_reached() {
    let body = r#"if f == 1 then h.audio.set_snapshot("Muffled", 2) end"#;
    let mut early = Game::new(body);
    early.play(MUSIC_BUS, 8);
    let mut late = Game::new(body);
    early.ticks(40);
    late.ticks(40);
    late.play(MUSIC_BUS, 8);
    let early = levels(&early.ticks(6), PER_TICK);
    let late = levels(&late.ticks(6), PER_TICK);
    eprintln!("on the way: heard from the start {early:.3?}, midway {late:.3?}");
    // The one that was playing glides 50 ms behind the values it is sent.
    for tick in 1..6 {
        assert!(
            (late[tick] / early[tick] - 1.0).abs() < 0.12,
            "{early:?} {late:?}"
        );
    }
    assert!(late[5] > 0.05, "not at the end yet: {late:?}");
}

#[test]
fn master_moves_its_equaliser_on_the_main_track() {
    let mut game = Game::new(r#"if f == 5 then h.audio.set_snapshot("Dull", 1) end"#);
    // 6 kHz on UI, whose own track has no effects.
    game.play(UI_BUS, 8);
    game.ticks(4);
    let heard = levels(&game.ticks(80), PER_TICK);
    let db = |level: f32| 20.0 * level.log10();
    eprintln!("Master shelf: {:.2} dB half way", db(heard[32]));
    for pair in heard.windows(2) {
        assert!(pair[1] <= pair[0] + 1e-3, "{pair:?}");
    }
    assert!((db(heard[32]) + 12.0).abs() < 1.5, "{}", db(heard[32]));
    assert!((db(heard[79]) + 24.0).abs() < 1.0, "{}", db(heard[79]));
}

#[test]
fn a_reverb_zone_wins_over_a_moving_reverb_and_blends_from_what_is_reached() {
    let zone = ZoneFrame {
        zone: AudioReverbZone {
            shape: ZoneShape::Box,
            size: [4.0; 3],
            bus: MUSIC_BUS.into(),
            reverb: 0.8,
            blend_distance: 2.0,
            ..AudioReverbZone::default()
        },
        world: glam::DMat4::IDENTITY,
    };
    let frame = Arc::new(AudioFrame {
        listener: None,
        emitters: BTreeMap::new(),
        zones: vec![zone],
    });
    // Inside, 1 m into the 2 m blend, and outside.
    for (x, share) in [(0.0, 1.0), (3.0, 0.5), (9.0, 0.0)] {
        let mut game = Game::new(r#"if f == 1 then h.audio.set_snapshot("Roomy", 1) end"#);
        game.play(MUSIC_BUS, 8);
        let mut seen = Vec::new();
        for _ in 0..70 {
            game.tick();
            let pose = AudioPose {
                position: [x, 0.0, 0.0],
                forward: [0.0, 0.0, -1.0],
                up: [0.0, 1.0, 0.0],
            };
            game.device.frame(Some(&frame), Some(pose));
            let reached = game.runtime.audio_mixer().effects(MUSIC_BUS);
            let played = game.device.buses[MUSIC_BUS].sent.effects;
            // The zone sets the reverb alone, and only in its reach: the
            // rest is on its way to where the next tick has it.
            let ahead = Goal::new(game.runtime.audio_mixer(), MUSIC_BUS, true);
            let wanted = if share > 0.0 {
                reached.reverb + (0.8 - reached.reverb) * share
            } else {
                ahead.effects.reverb
            };
            assert!((played.reverb - wanted).abs() < 1e-5, "{x}: {played:?}");
            assert_eq!(played.low_pass_hz, ahead.effects.low_pass_hz);
            seen.push(reached.reverb);
        }
        assert!(seen[30] > 0.1 && seen[30] < 0.3, "{seen:?}");
        assert_eq!(seen[69], 0.4);
    }
}

#[test]
fn a_reverb_zone_out_of_reach_leaves_a_snapshots_reverb_as_it_sounds_without_one() {
    let render = |x: Option<f32>| {
        let mut game = Game::new(r#"if f == 5 then h.audio.set_snapshot("Roomy", 0.5) end"#);
        let zone = |_| ZoneFrame {
            zone: AudioReverbZone {
                bus: MUSIC_BUS.into(),
                reverb: 0.8,
                ..AudioReverbZone::default()
            },
            world: glam::DMat4::IDENTITY,
        };
        let frame = Arc::new(AudioFrame {
            listener: None,
            emitters: BTreeMap::new(),
            zones: x.iter().map(zone).collect(),
        });
        let pose = AudioPose {
            position: [x.unwrap_or(100.0), 0.0, 0.0],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
        };
        game.device.frame(Some(&frame), Some(pose));
        game.play(MUSIC_BUS, 100);
        bits(&game.ticks(60))
    };
    let without = render(None);
    assert_ne!(render(Some(0.0)), without, "inside, it is heard");
    assert!(render(Some(100.0)) == without, "100 m away it is heard");
}

#[test]
fn a_device_opened_midway_starts_at_the_master_effects_reached() {
    for snapshot in ["Dull", "Wild"] {
        let mut game = Game::new(&format!(
            r#"if f == 1 then h.audio.set_snapshot("{snapshot}", 1) end"#
        ));
        // 6 kHz on UI, whose own track has no effects.
        let sounds = BTreeMap::from([("tone".to_owned(), Arc::new(tone(1, 8)))]);
        let output = || crate::audio::Output::offline_at(sounds.clone(), RATE);
        let (mut early, mut late) = (output(), output());
        let start = |output: &mut crate::audio::Output| {
            let voice = request("tone", Some(UI_BUS), Route::Flat(None));
            output.gated(|output| output.play_voice("tone", voice));
        };
        start(&mut early);
        let mut heard = [Vec::new(), Vec::new()];
        for tick in 0..36 {
            game.engine.step(&mut game.runtime).unwrap();
            for (output, heard) in [&mut early, &mut late].into_iter().zip(&mut heard) {
                output.set_mixer(game.runtime.audio_mixer(), false);
                if tick == 30 && output.device.is_none() {
                    start(output);
                }
                let samples = output.render(PER_TICK);
                heard.extend(samples.iter().step_by(2).copied());
            }
        }
        let [early, late] = heard.map(|heard| levels(&heard[30 * PER_TICK..], PER_TICK / 4));
        eprintln!("{snapshot}: open from the start {early:.3?}, midway {late:.3?}");
        for (early, late) in early.iter().zip(&late) {
            assert!((late / early - 1.0).abs() < 0.1, "{snapshot}");
        }
    }
}

fn bits(samples: &[f32]) -> Vec<u32> {
    samples.iter().map(|sample| sample.to_bits()).collect()
}

#[test]
fn a_filter_comes_and_goes_unheard_at_the_ends_of_the_band() {
    // 20 kHz under a low-pass and 20 Hz under a high-pass: the tones an open
    // filter would already lower by 6 dB.
    for (snapshot, cycles, period, span) in [
        ("Muffled", 5, 12, PER_TICK),
        ("Thin", 1, 2_400, 3 * PER_TICK),
    ] {
        // There and back, then turned round a sixth of a second in.
        let mut game = Game::new(&format!(
            r#"if f == 13 or f == 313 then h.audio.set_snapshot("{snapshot}", 2) end
               if f == 163 or f == 323 then h.audio.set_snapshot("Clear", 2) end"#
        ));
        let mut dry = Game::new("");
        for game in [&mut game, &mut dry] {
            game.play_cycles(MUSIC_BUS, cycles, period);
            game.ticks(12);
        }
        // The move begins at the sound without a filter.
        let mut heard = game.tick();
        for (sample, dry) in heard.iter().zip(dry.tick()).take(20) {
            assert!((sample - dry).abs() < 0.01, "{snapshot}: {sample}, {dry}");
        }
        heard.extend(game.ticks(464));
        let ticks = span / PER_TICK;
        let levels = levels(&heard, span);
        assert!((levels[0] - 1.0).abs() < 0.12, "{snapshot}: {levels:.3?}");
        assert!(levels[140 / ticks] < 0.02, "{snapshot}: {levels:.3?}");
        let step = largest_change(&levels) / ticks as f32;
        eprintln!("{snapshot}: largest change in a tick {step:.3}");
        // A volume change takes 0.33 a tick, and an open filter that came in
        // whole would take 0.17.
        assert!(step < 0.12, "{snapshot}: {step} in {levels:.3?}");
        // And it ends there.
        dry.ticks(464);
        assert_eq!(bits(&game.ticks(6)), bits(&dry.ticks(6)), "{snapshot}");
    }
}

/// Kira's filter, sent what the mixer sent it before it had a filter of its
/// own.
struct KiraFilter {
    effect: Box<dyn kira::effect::Effect>,
    handle: FilterHandle,
    cutoff: Option<f32>,
}

impl KiraFilter {
    fn new(mode: kira::effect::filter::FilterMode, open: f64) -> Self {
        let (mut effect, handle) = kira::effect::EffectBuilder::build(
            FilterBuilder::new().mode(mode).cutoff(open).mix(Mix::DRY),
        );
        effect.init(RATE, 128);
        Self {
            effect,
            handle,
            cutoff: None,
        }
    }

    fn set(&mut self, cutoff: Option<f32>) {
        if self.cutoff == cutoff {
            return;
        }
        if let Some(cutoff) = cutoff {
            let tween = if self.cutoff.is_some() {
                VOLUME_TWEEN
            } else {
                IMMEDIATE
            };
            self.handle.set_cutoff(f64::from(cutoff), tween);
            self.handle.set_mix(Mix::WET, VOLUME_TWEEN);
        } else {
            self.handle.set_mix(Mix::DRY, VOLUME_TWEEN);
        }
        self.cutoff = cutoff;
    }

    fn tick(&mut self, frames: &mut [Frame]) {
        let info = kira::info::MockInfoBuilder::new().build();
        self.effect.on_start_processing();
        for block in frames.chunks_mut(128) {
            self.effect.process(block, 1.0 / f64::from(RATE), &info);
        }
    }
}

#[test]
fn a_filter_a_script_turns_on_and_off_sounds_as_it_did_before_snapshots_had_effects() {
    use kira::effect::filter::FilterMode;
    // On, moved while it fades in, off, and on again while it fades out.
    let low = [(5, 500), (6, 900), (20, 0), (21, 2_000), (40, 0), (60, 700)];
    let high = [(9, 300), (30, 60), (50, 0)];
    let mut body = String::new();
    for (name, changes) in [("low", &low[..]), ("high", &high[..])] {
        for (frame, hz) in changes {
            let hz = if *hz == 0 {
                "nil".into()
            } else {
                hz.to_string()
            };
            body +=
                &format!("if f == {frame} then h.audio.set_bus_{name}_pass(\"Music\", {hz}) end\n");
        }
    }
    let mut game = Game::new(&body);
    let mut dry = Game::new("");
    game.play(MUSIC_BUS, 100);
    dry.play(MUSIC_BUS, 100);
    let mut high_pass = KiraFilter::new(FilterMode::HighPass, 20.0);
    let mut low_pass = KiraFilter::new(FilterMode::LowPass, 20_000.0);
    let mut changed = 0;
    for tick in 1..=80 {
        for (filter, changes) in [(&mut low_pass, &low[..]), (&mut high_pass, &high[..])] {
            if let Some((_, hz)) = changes.iter().find(|(frame, _)| *frame == tick) {
                filter.set((*hz > 0).then_some(*hz as f32));
            }
        }
        let dry = dry.tick();
        let mut frames: Vec<_> = dry.iter().map(|left| Frame::new(*left, 0.0)).collect();
        high_pass.tick(&mut frames);
        low_pass.tick(&mut frames);
        let expected: Vec<f32> = frames.iter().map(|frame| frame.left).collect();
        assert_eq!(bits(&game.tick()), bits(&expected), "tick {tick}");
        changed += usize::from(bits(&expected) != bits(&dry));
    }
    assert!(changed > 60, "{changed}");
}

#[test]
fn a_move_is_all_heard_by_the_tick_its_clock_ends() {
    // A tone each snapshot lowers, and the bus it plays on.
    for (snapshot, bus, period) in [
        ("Muffled", MUSIC_BUS, 100),
        ("Thin", MUSIC_BUS, 400),
        ("Dull", UI_BUS, 8),
    ] {
        // The first two are over within a tick.
        for seconds in [0.005, 0.01, 0.02, 0.1, 0.25] {
            let mut game = Game::new(&format!(
                r#"if f == 11 then h.audio.set_snapshot("{snapshot}", {seconds}) end
                   if f == 71 then h.audio.set_snapshot("Clear", {seconds}) end"#
            ));
            game.play(bus, period);
            game.ticks(10);
            for (way, rest) in [("in", 60), ("out", 60)] {
                // The tick in which scripts and the Audio Mixer first read
                // the end of the move.
                let mut ticks = 1;
                let mut finish = game.tick();
                while !game.runtime.audio_mixer().effect_fades.is_empty() {
                    ticks += 1;
                    finish = game.tick();
                }
                let finish = levels(&finish[PER_TICK / 2..], PER_TICK / 2)[0];
                let settled = *levels(&game.ticks(rest - ticks), PER_TICK).last().unwrap();
                eprintln!("{snapshot} {way} over {seconds}: {finish:.4}, then {settled:.4}");
                assert!(
                    (finish - settled).abs() < 0.01,
                    "{snapshot} {way} over {seconds}: {finish} then {settled}"
                );
            }
        }
    }
}

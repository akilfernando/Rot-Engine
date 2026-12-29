//! The beat clock as scripts see it: what each beat tells them, which beat
//! a request is for, and what ends a request that waits.
use std::collections::BTreeMap;

use rot_scene::{
    audio_beat::BeatUnit,
    component_audio::{AtBeat, AudioSource, BeatOrder, SourceAction},
    component_scene::{Component, ComponentInstance, ComponentScene, ObjectNode},
};

use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
use crate::{Engine, Limits, Runtime, SceneRequest, SceneSession, SoundBeats};

fn durations() -> crate::SoundDurations {
    [("loop".to_owned(), 2.0), ("hit".to_owned(), 0.25)].into()
}

/// A 2 second loop at 120 beats a minute, four in a bar: one bar.
fn beats() -> SoundBeats {
    [("loop".to_owned(), rot_assets::SoundBeat::new(120.0))].into()
}

fn source(id: &str, clip: &str, change: fn(&mut AudioSource)) -> ComponentInstance {
    let mut source = AudioSource {
        clip: Some(clip.into()),
        play_on_start: false,
        ..AudioSource::default()
    };
    change(&mut source);
    ComponentInstance {
        id: id.into(),
        enabled: true,
        kind: Component::AudioSource(source),
    }
}

/// Two loops and a hit on one object, whose script runs `body` each tick
/// with `f` the frame number and logs each beat it is told of.
fn scene(lead: fn(&mut AudioSource), body: &str) -> ComponentScene {
    let mut scene = empty_component_scene("beats");
    let mut room = simple_object("room", None);
    room.components = vec![
        source("a", "loop", lead),
        source("b", "loop", |source| source.looping = true),
        source("hit", "hit", |_| {}),
    ];
    scene.objects.push(room);
    scene.objects.push(simple_object("director", None));
    let script = format!(
        r#"
        local room, a, b, hit
        local function say(h, label)
            local bar, beat, part = h.audio.beat()
            h.log(string.format("%s %s %s %s", label, tostring(bar), tostring(beat),
                part and string.format("%.3f", part) or "nil"))
        end
        return {{
            on_start = function(_, _, h)
                room = h.find("room")
                a = room:component("AudioSource", "a")
                b = room:component("AudioSource", "b")
                hit = room:component("AudioSource", "hit")
            end,
            on_beat = function(_, _, bar, beat, h)
                h.log(string.format("on_beat %d %d", bar, beat))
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
        "director",
        "beats",
        "beats",
        "Assets/beats.lua",
        &script,
        BTreeMap::new(),
    );
    scene
}

fn engine(rate: f64) -> Engine {
    let mut engine = Engine::new(Limits {
        fixed_dt: 1.0 / rate,
        ..Limits::default()
    })
    .unwrap();
    engine.set_sound_durations(durations());
    engine.set_sound_beats(beats());
    engine
}

#[derive(Default)]
struct Run {
    commands: Vec<(u64, String, SourceAction)>,
    logs: Vec<(u64, String)>,
}

impl Run {
    fn new(scene: &ComponentScene, rate: f64, ticks: u64) -> Self {
        let mut engine = engine(rate);
        let mut runtime = engine.reset_component(scene, 0).unwrap();
        let mut run = Self::default();
        run.take(0, &runtime);
        for tick in 1..=ticks {
            engine.step(&mut runtime).unwrap();
            run.take(tick, &runtime);
        }
        run
    }

    fn take(&mut self, tick: u64, runtime: &Runtime) {
        for command in runtime.audio_batch().map_or(&[][..], |b| &b.commands) {
            self.commands
                .push((tick, command.source_id.clone(), command.action));
        }
        for log in runtime.script_logs() {
            self.logs.push((tick, log.message.clone()));
        }
    }

    fn said(&self, label: &str) -> Vec<&str> {
        self.logs
            .iter()
            .filter_map(|(_, line)| line.strip_prefix(label)?.strip_prefix(' '))
            .collect()
    }

    /// The beats a source's orders are for.
    fn orders(&self, id: &str) -> Vec<(i64, BeatOrder)> {
        self.of(id)
            .into_iter()
            .filter_map(|action| match action {
                SourceAction::AtBeat(AtBeat { beat, what, .. }) => Some((beat, what)),
                _ => None,
            })
            .collect()
    }

    fn of(&self, id: &str) -> Vec<SourceAction> {
        self.commands
            .iter()
            .filter(|(_, source, _)| source == id)
            .map(|(_, _, action)| *action)
            .collect()
    }
}

#[test]
fn beats_and_requests_are_the_same_at_any_tick_rate() {
    // Asked a fifth of a beat after beat 3, then on beat 4 itself.
    let body = r#"
        if f == 1 then h.audio.start_clock(120, 3); say(h, "same tick") end
        if h.time() >= 1.2 and not once then once = true; hit:play_one_shot{on = "beat"} end
    "#;
    let mut all = Vec::new();
    for rate in [20.0, 60.0, 144.0] {
        let run = Run::new(&scene(|_| {}, body), rate, (rate * 2.3) as u64);
        assert_eq!(run.said("same tick"), ["nil nil nil"]);
        assert_eq!(
            run.said("on_beat"),
            ["1 1", "1 2", "1 3", "2 1", "2 2"],
            "{rate}"
        );
        // Each is told in the first tick at or after its beat: beat 1 is a
        // tenth of a second after the clock is asked for in tick 1.
        for (index, (tick, _)) in run
            .logs
            .iter()
            .filter(|(_, line)| line.starts_with("on_beat"))
            .enumerate()
        {
            let at = (*tick - 1) as f64 / rate;
            let beat = 0.1 + index as f64 * 0.5;
            assert!(
                at >= beat - 1e-6 && at < beat + 1.0 / rate,
                "{rate}: beat {index} at {at}"
            );
        }
        all.push(run.orders("hit"));
    }
    assert_eq!(all[0].len(), 1);
    assert_eq!(all[0][0].0, 3);
    assert!(all.iter().all(|orders| *orders == all[0]), "{all:?}");
}

#[test]
fn a_request_too_late_takes_the_next_beat_and_one_on_the_beat_the_one_after() {
    // 120 beats a minute from 0.1 s after tick 1: beat 2 is at 0.6 s, which
    // is tick 37 at 60 a second.
    let asked_at = |tick: u32| {
        let body = format!(
            r#"
            if f == 1 then h.audio.start_clock(120) end
            if f == {tick} then hit:play_one_shot(0.5, {{on = "beat"}}) end
            "#
        );
        let run = Run::new(&scene(|_| {}, &body), 60.0, 60);
        let orders = run.orders("hit");
        assert_eq!(orders.len(), 1);
        assert!(matches!(orders[0].1, BeatOrder::OneShot { gain: 0.5, .. }));
        orders[0].0
    };
    assert_eq!(asked_at(1), 0, "with the clock's own start");
    assert_eq!(asked_at(33), 1, "67 ms before the beat");
    assert_eq!(asked_at(34), 2, "50 ms before it");
    assert_eq!(asked_at(37), 2, "in the tick of the beat");
}

#[test]
fn a_waiting_sound_is_playing_and_every_way_to_end_it_ends_it() {
    let body = |ending: &str| {
        format!(
            r#"
            if f == 1 then h.audio.start_clock(120) end
            if f == 20 then b:play{{on = "bar"}} end
            if f == 21 then say(h, b.is_playing and "waiting" or "silent") end
            if f == 30 then {ending} end
            if f == 31 then say(h, b.is_playing and "still" or "ended") end
            if f == 140 then say(h, b.is_playing and "heard" or "never") end
            "#
        )
    };
    let start = |run: &Run| run.orders("b").first().map(|(beat, _)| *beat);
    let run = Run::new(&scene(|_| {}, &body("")), 60.0, 140);
    assert_eq!(start(&run), Some(4));
    assert_eq!(run.said("waiting").len(), 1);
    assert_eq!(run.said("still").len(), 1);
    assert_eq!(run.said("heard").len(), 1);
    for ending in [
        "b:stop()",
        "b:pause()",
        "b:fade_out(1)",
        "b:stop{on = 'beat'}",
        "h.audio.stop_clock()",
        "room:set_enabled(false)",
        "room:remove_component('AudioSource', 'b')",
    ] {
        let mut body = body(ending);
        if ending.contains("remove") {
            body = body.replace("b.is_playing", "false");
        }
        let run = Run::new(&scene(|_| {}, &body), 60.0, 140);
        assert_eq!(start(&run), Some(4), "{ending}");
        assert_eq!(run.said("ended").len(), 1, "{ending}");
        assert_eq!(run.said("never").len(), 1, "{ending}");
        let after = run.of("b").split_off(1);
        assert!(
            after
                .iter()
                .any(|action| matches!(action, SourceAction::CancelBeat | SourceAction::Stop)),
            "{ending}: {after:?}"
        );
    }
}

#[test]
fn a_later_request_for_the_beat_replaces_the_first_and_one_shots_add_up() {
    let body = r#"
        if f == 1 then h.audio.start_clock(120) end
        if f == 20 then b:play{on = "bar"}; b:play{on = "beat"} end
        if f == 20 then hit:play_one_shot{on = "beat"}; hit:play_one_shot{on = "beat", volume = 0.5} end
        if f == 45 then a:play() end
        if f == 46 then a:play{on = "beat"} end
        if f == 47 then b:stop{on = "beat"} end
        if f == 47 then say(h, a.is_playing and b.is_playing and "both" or "one") end
        if f == 90 then say(h, a.is_playing and not b.is_playing and "swapped" or "wrong") end
    "#;
    let run = Run::new(&scene(|_| {}, body), 60.0, 90);
    let beats = |id| -> Vec<i64> { run.orders(id).iter().map(|(beat, _)| *beat).collect() };
    assert_eq!(beats("b"), [4, 1, 2]);
    assert_eq!(beats("hit"), [1, 1]);
    assert_eq!(beats("a"), [2]);
    assert_eq!((run.said("both").len(), run.said("swapped").len()), (1, 1));
}

#[test]
fn a_tempo_change_keeps_what_was_asked_for_on_its_beat() {
    let body = r#"
        if f == 1 then h.audio.start_clock(60) end
        if f == 10 then b:play{on = "bar"} end
        if f == 20 then h.audio.set_tempo(240) end
        if f == 21 then say(h, "tempo " .. h.audio.tempo()) end
    "#;
    // Beat 2 at 1.1 s starts 240 a minute, so beat 5 is 0.75 s after it.
    let run = Run::new(&scene(|_| {}, body), 60.0, 130);
    assert_eq!(run.orders("b")[0].0, 4);
    assert_eq!(run.said("tempo").len(), 1);
    let ticks: Vec<u64> = run
        .logs
        .iter()
        .filter(|(_, line)| line.starts_with("on_beat"))
        .map(|(tick, _)| *tick)
        .collect();
    assert_eq!(ticks, [7, 67, 82, 97, 112, 127]);
}

#[test]
fn a_source_that_sets_the_beat_starts_holds_and_ends_the_clock() {
    let lead = |source: &mut AudioSource| {
        source.sets_beat = true;
        source.looping = true;
        source.play_on_start = true;
    };
    let body = r#"
        if f == 31 then say(h, "half"); a:pause() end
        if f == 60 then say(h, "held"); a:play() end
        if f == 62 then say(h, "on") end
        if f == 70 then a:set_pitch(2) end
        if f == 71 then say(h, "tempo " .. h.audio.tempo()) end
        if f == 80 then a:play() end
        if f == 81 then say(h, "again") end
        if f == 90 then a:stop() end
        if f == 91 then say(h, "gone") end
    "#;
    let run = Run::new(&scene(lead, body), 60.0, 100);
    assert_eq!(run.logs[0], (1, "on_beat 1 1".into()));
    assert_eq!(run.said("half"), ["1 2 0.033"]);
    assert_eq!(run.said("held"), ["1 2 0.033"]);
    assert_eq!(run.said("on"), ["1 2 0.100"]);
    assert_eq!(run.said("tempo 240.0").len(), 1);
    assert_eq!(run.said("again"), ["1 1 0.067"]);
    assert_eq!(run.said("gone"), ["nil nil nil"]);
}

#[test]
fn a_crossfade_on_a_bar_hands_the_clock_over() {
    let lead = |source: &mut AudioSource| {
        source.sets_beat = true;
        source.looping = true;
        source.play_on_start = true;
    };
    let mut scene = scene(
        lead,
        r#"
        if f == 30 then h.audio.crossfade(a, b, 0.5, {on = "bar"}) end
        if f == 60 then say(h, a.is_playing and b.is_playing and "both" or "one") end
        if f == 200 then say(h, not a.is_playing and b.is_playing and "over" or "wrong") end
        "#,
    );
    let Component::AudioSource(b) = &mut scene.objects[0].components[1].kind else {
        unreachable!()
    };
    b.sets_beat = true;
    b.clip = Some("fast".into());
    let mut engine = engine(60.0);
    let mut all = durations();
    all.insert("fast".into(), 1.5);
    engine.set_sound_durations(all);
    let mut fast = beats();
    let three = rot_assets::SoundBeat {
        beats_in_bar: 3,
        first_beat: 0.25,
        ..rot_assets::SoundBeat::new(240.0)
    };
    fast.insert("fast".into(), three);
    engine.set_sound_beats(fast);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    assert_eq!(runtime.beat_source(), Some("a"));
    let mut run = Run::default();
    for tick in 1..=200 {
        engine.step(&mut runtime).unwrap();
        run.take(tick, &runtime);
        let owner = if tick < 120 { "a" } else { "b" };
        assert_eq!(runtime.beat_source(), Some(owner), "tick {tick}");
    }
    assert_eq!((run.said("both").len(), run.said("over").len()), (1, 1));
    assert_eq!(run.orders("a"), [(4, BeatOrder::FadeOut(0.5))]);
    assert!(matches!(
        run.orders("b")[..],
        [(
            4,
            BeatOrder::Start {
                position: 0.25,
                fade: 0.5,
                ..
            }
        )]
    ));
    // One bar of four at 120 a minute, then bars of three at 240.
    assert_eq!(
        run.said("on_beat")[..9],
        ["1 1", "1 2", "1 3", "1 4", "2 1", "2 2", "2 3", "3 1", "3 2"]
    );
}

#[test]
fn a_paused_game_holds_the_beat_and_another_time_scale_does_not() {
    let body = r#"
        if f == 1 then h.audio.start_clock(120) end
        if f == 20 then h.set_time_scale(0.25) end
        if f == 37 then say(h, "slow") end
        if f == 40 then h.audio.set_paused(true) end
        if f == 80 then say(h, "paused"); h.audio.set_paused(false) end
        if f == 86 then say(h, "back") end
    "#;
    let run = Run::new(&scene(|_| {}, body), 60.0, 90);
    assert_eq!(run.said("slow"), ["1 2 0.000"]);
    assert_eq!(run.said("paused"), ["1 2 0.100"]);
    assert_eq!(run.said("back"), ["1 2 0.300"]);
}

#[test]
fn without_a_clock_a_request_is_done_at_once_and_options_are_checked() {
    let body = r#"
        if f == 1 then b:play{on = "bar"}; hit:play_one_shot{on = "beat", volume = 0.5} end
        if f == 2 then h.audio.set_tempo(90); h.audio.stop_clock(); say(h, "none") end
        if f == 3 then b:stop{on = "beat"} end
        if f == 4 then
            for _, bad in ipairs({
                function() b:play{on = "tick"} end,
                function() b:play{when = "beat"} end,
                function() b:play{volume = 1} end,
                function() hit:play_one_shot(2, {on = "beat"}) end,
                function() h.audio.start_clock(10) end,
                function() h.audio.start_clock(120, 0) end,
                function() h.audio.set_tempo(0 / 0) end,
            }) do
                h.log("bad " .. tostring(pcall(bad)))
            end
        end
    "#;
    let run = Run::new(&scene(|_| {}, body), 60.0, 5);
    assert_eq!(run.of("b"), [SourceAction::Play, SourceAction::Stop]);
    assert_eq!(run.of("hit"), [SourceAction::OneShot(0.5)]);
    assert_eq!(run.said("none"), ["nil nil nil"]);
    assert_eq!(run.said("bad"), vec!["false"; 7]);
}

fn kept_scene(keep: bool) -> ComponentScene {
    let mut scene = empty_component_scene("a");
    let mut music = simple_object("music", None);
    music.components.push(source("a", "loop", |source| {
        source.sets_beat = true;
        source.looping = true;
        source.play_on_start = true;
    }));
    if keep {
        music.components.push(ComponentInstance {
            id: "keep".into(),
            enabled: true,
            kind: Component::KeepAcrossScenes,
        });
    }
    scene.objects.push(music);
    scene.objects.push(simple_object("director", None));
    attach_file_script(
        &mut scene,
        "director",
        "director",
        "director",
        "Assets/director.lua",
        "return { on_update = function(_, _, _, h) if h.frame() == 40 then h.load_scene('b') end end }",
        BTreeMap::new(),
    );
    scene
}

#[test]
fn kept_music_takes_its_clock_to_the_next_scene_and_other_clocks_end() {
    for keep in [true, false] {
        let session = SceneSession::new(
            vec![
                ("a.scene.json".into(), "a".into()),
                ("b.scene.json".into(), "b".into()),
            ],
            "a.scene.json".into(),
        );
        let mut first = engine(60.0);
        let mut runtime = first
            .reset_component_with_session(&kept_scene(keep), 0, false, session)
            .unwrap();
        while !runtime.has_scene_request() {
            first.step(&mut runtime).unwrap();
        }
        let before = *runtime.beat_clock().unwrap();
        assert_eq!(
            runtime.take_scene_request(),
            Some(SceneRequest::Load("b.scene.json".into()))
        );
        let mut scene = empty_component_scene("b");
        let ground: ObjectNode = simple_object("ground", None);
        scene.objects.push(ground);
        let arrival = runtime.carry_kept_into(&mut scene).unwrap();
        let mut second = engine(60.0);
        let session = runtime
            .scene_session_for("b.scene.json".into())
            .with_kept(arrival);
        let mut next = second
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        if keep {
            assert_eq!(next.beat_clock(), Some(&before));
            assert_eq!(next.beat_source(), Some("a"));
            second.step(&mut next).unwrap();
            let moved = next.beat_clock().unwrap().count.position - before.count.position;
            assert!((moved - 2.0 / 60.0).abs() < 1e-9, "{moved}");
        } else {
            assert_eq!(next.beat_clock(), None);
        }
    }
}

#[test]
fn a_request_carries_its_unit_for_a_mixer_that_is_ahead() {
    let body = r#"
        if f == 1 then h.audio.start_clock(120) end
        if f == 20 then b:play{on = "bar"}; hit:play_one_shot{on = "beat"} end
    "#;
    let run = Run::new(&scene(|_| {}, body), 60.0, 21);
    let units: Vec<_> = run
        .commands
        .iter()
        .filter_map(|(_, _, action)| match action {
            SourceAction::AtBeat(at) => Some((at.run, at.on)),
            _ => None,
        })
        .collect();
    assert_eq!(units, [(1, BeatUnit::Bar), (1, BeatUnit::Beat)]);
}

#[test]
fn saving_and_restoring_leaves_the_clock_and_what_waits_alone() {
    let run = |save: bool| {
        let body = format!(
            r#"
            if f == 1 then a:play() end
            if {save} and f == 30 then h.save.objects("room", {{ room, h.self }}) end
            if f == 100 then
                a:set_volume(0.5)
                hit:play_one_shot{{on = "bar"}}
            end
            if {save} and f == 110 then
                assert(h.save.restore("room"))
            end
            say(h, "at")
            "#
        );
        let scene = scene(|source| source.sets_beat = true, &body);
        let folder = tempfile::tempdir().unwrap();
        let store = rot_support::save_data::SaveStore::for_game(
            &folder.path().canonicalize().unwrap(),
            "Beats",
        )
        .unwrap();
        let session =
            || SceneSession::new(Vec::new(), scene.id.clone()).with_save_store(store.clone());
        let mut engine = engine(60.0);
        let mut runtime = engine
            .reset_component_with_session(&scene, 0, false, session())
            .unwrap();
        let mut run = Run::default();
        for tick in 1..=200 {
            engine.step(&mut runtime).unwrap();
            run.take(tick, &runtime);
        }
        assert!(runtime.flush_saves().is_empty());
        // The save says nothing about the clock: a new game has none.
        let again = engine
            .reset_component_with_session(&scene, 0, false, session())
            .unwrap();
        assert_eq!(again.beat_clock(), None);
        run
    };
    let (plain, saved) = (run(false), run(true));
    assert!(plain.said("on_beat").len() >= 5);
    assert_eq!(plain.logs, saved.logs);
    assert_eq!(plain.commands, saved.commands);
}

#[test]
fn a_play_check_of_a_beat_passes_each_time_it_is_replayed() {
    use crate::play_check::{
        run_component_with_resources, CheckIdentity, Comparison, Expectation, PlayCheck, Selection,
        Status, FORMAT, VERSION,
    };
    use rot_scene::{input::ActionFrame, StateValue};
    // The room is moved to where the beat is, so the check can see it.
    let body = r#"
        if f == 1 then a:play() end
        if f == 40 then h.audio.crossfade(a, b, 2, {on = "bar"}) end
        local bar, beat, part = h.audio.beat()
        if bar then
            room:set_transform({
                translation = { bar, beat, b.is_playing and part or -part },
                rotation = { 0, 0, 0 }, scale = { 1, 1, 1 },
            })
        end
    "#;
    let scene = scene(
        |source| {
            source.sets_beat = true;
            source.looping = true;
        },
        body,
    );
    let mut engine = engine(60.0);
    let mut runtime = engine.reset_component(&scene, 0).unwrap();
    for _ in 0..200 {
        engine.step(&mut runtime).unwrap();
    }
    let seen = runtime.object_translation("room").unwrap();
    assert_eq!((seen[0], seen[1]), (2.0, 3.0), "{seen:?}");
    assert!(seen[2] > 0.0, "the second loop plays: {seen:?}");
    let digest = "1".repeat(64);
    let case = PlayCheck {
        format: FORMAT.into(),
        version: VERSION,
        name: "On the beat".into(),
        identity: CheckIdentity::for_saved_scene(
            digest.clone(),
            &scene.actions,
            digest,
            crate::DEFAULT_FIXED_TICK.as_nanos() as u64,
        )
        .unwrap(),
        frames: vec![ActionFrame::default(); 200],
        expectations: vec![Expectation {
            select: Selection::Translation {
                object_id: "room".into(),
            },
            comparison: Comparison::Equals {
                expected: StateValue::Vec3(seen.map(f64::from)),
                tolerance: Some(1e-6),
            },
        }],
        scene_load: None,
    };
    let clips = Default::default();
    let check = |beats: SoundBeats| {
        run_component_with_resources(
            &scene,
            &case,
            case.identity.clone(),
            &clips,
            crate::play_check::ComponentResources {
                sound_durations: durations(),
                sound_beats: beats,
                ..Default::default()
            },
            Default::default(),
        )
    };
    let (first, second) = (check(beats()), check(beats()));
    assert_eq!(first.status, Status::Passed, "{first:?}");
    assert_eq!(
        format!("{:?}", first.results),
        format!("{:?}", second.results)
    );
    // The check needs the sound's beat: without it there is no clock.
    assert_eq!(check(SoundBeats::default()).status, Status::AssertionFailed);
}

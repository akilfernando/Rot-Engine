use super::*;
use crate::timeline::{Timeline, MAX_TIMELINE_ENTRIES};

fn alpha(fades: &[TimelineFade], time: f64) -> f32 {
    fade_at(fades, time).map_or(0.0, |fade| fade[3])
}

/// An Out over 1..2 s, a hold, an In over 3..4 s.
fn out_hold_in() -> Vec<TimelineFade> {
    vec![
        TimelineFade::black(3.0, 4.0, FadeDirection::In),
        TimelineFade::black(1.0, 2.0, FadeDirection::Out),
    ]
}

#[test]
fn alpha_rises_through_an_out_holds_and_falls_through_an_in() {
    let fades = out_hold_in();
    assert_eq!(fade_at(&fades, 0.0), None, "clear before the first fade");
    assert_eq!(fade_at(&fades, 0.99), None);
    assert_eq!(alpha(&fades, 1.0), 0.0, "an Out starts clear");
    assert_eq!(fade_at(&fades, 1.0), None, "nothing is drawn at alpha 0");
    assert_eq!(alpha(&fades, 1.5), 0.5);
    assert_eq!(alpha(&fades, 1.75), 0.75);
    assert_eq!(alpha(&fades, 2.0), 1.0);
    assert_eq!(
        alpha(&fades, 2.5),
        1.0,
        "the colour holds between Out and In"
    );
    assert_eq!(alpha(&fades, 3.0), 1.0, "an In starts at full colour");
    assert_eq!(alpha(&fades, 3.25), 0.75);
    assert_eq!(alpha(&fades, 3.5), 0.5);
    assert_eq!(fade_at(&fades, 4.0), None, "gone after the In");
    assert_eq!(fade_at(&fades, 9.0), None);
    // Scrubbing back is a pure function of the time.
    assert_eq!(alpha(&fades, 1.5), 0.5);
    assert_eq!(fade_at(&fades, 0.5), None);

    // The colour and the ease are the entry's.
    let white = [TimelineFade {
        color: [1.0, 0.5, 0.25],
        ease: crate::timeline::TimelineEase::EaseIn,
        ..TimelineFade::black(0.0, 2.0, FadeDirection::Out)
    }];
    assert_eq!(fade_at(&white, 1.0), Some([1.0, 0.5, 0.25, 0.25]));
    // The fade that started last decides, even inside an earlier one.
    let late = [
        TimelineFade::black(0.0, 4.0, FadeDirection::Out),
        TimelineFade::black(2.0, 3.0, FadeDirection::In),
    ];
    assert_eq!(alpha(&late, 1.0), 0.25);
    assert_eq!(alpha(&late, 2.5), 0.5);
    assert_eq!(fade_at(&late, 3.5), None);
}

#[test]
fn of_two_fades_the_strongest_shows() {
    assert_eq!(strongest([None, None]), None);
    assert_eq!(
        strongest([
            Some([1.0, 1.0, 1.0, 0.25]),
            None,
            Some([0.0, 0.0, 0.0, 0.75])
        ]),
        Some([0.0, 0.0, 0.0, 0.75])
    );
}

#[test]
fn fades_round_trip_write_only_what_they_set_and_are_validated() {
    let fade = TimelineFade::black(1.0, 2.0, FadeDirection::Out);
    assert_eq!(
        serde_json::to_string(&fade).unwrap(),
        r#"{"start":1.0,"end":2.0,"direction":"out"}"#
    );
    let tinted = TimelineFade {
        color: [1.0, 1.0, 1.0],
        ease: crate::timeline::TimelineEase::Smooth,
        direction: FadeDirection::In,
        ..fade.clone()
    };
    let text = serde_json::to_string(&tinted).unwrap();
    assert_eq!(
        text,
        r#"{"start":1.0,"end":2.0,"direction":"in","color":[1.0,1.0,1.0],"ease":"smooth"}"#
    );
    assert_eq!(serde_json::from_str::<TimelineFade>(&text).unwrap(), tinted);
    assert!(serde_json::from_str::<TimelineFade>(
        r#"{"start":1,"end":2,"direction":"out","alpha":1}"#
    )
    .is_err());
    // A Timeline without fades writes no fades field.
    assert!(!serde_json::to_string(&Timeline::default())
        .unwrap()
        .contains("fades"));

    let with = |fades: Vec<TimelineFade>| {
        Timeline {
            duration: 4.0,
            fades,
            ..Timeline::default()
        }
        .validate("t", &|_: &str| true)
        .map_err(|error| error.to_string())
    };
    with(out_hold_in()).unwrap();
    let error = |edit: &dyn Fn(&mut TimelineFade)| {
        let mut fade = fade.clone();
        edit(&mut fade);
        with(vec![fade]).unwrap_err()
    };
    assert!(error(&|fade| fade.end = 1.0).contains("fade 1 needs 0 <= start < end"));
    assert!(error(&|fade| fade.end = 4.5).contains("start < end"));
    assert!(error(&|fade| fade.start = f32::NAN).contains("start < end"));
    assert!(error(&|fade| fade.color = [1.5, 0.0, 0.0]).contains("colour"));
    assert!(error(&|fade| fade.color = [f32::NAN, 0.0, 0.0]).contains("colour"));
    assert!(error(&|fade| fade.ease = crate::timeline::TimelineEase::Curve).contains("curve"));
    assert!(with(vec![fade.clone(); MAX_TIMELINE_ENTRIES + 1])
        .unwrap_err()
        .contains("fades"));
}

#[test]
fn a_timeline_file_carries_fades_and_plays_them_without_slots() {
    use crate::timeline_sequence::TimelineSequence;
    let file = TimelineSequence {
        duration: 4.0,
        fades: out_hold_in(),
        ..TimelineSequence::default()
    };
    let text = file.to_json();
    assert_eq!(TimelineSequence::read_json(text.as_bytes()).unwrap(), file);
    assert!(file.slots().is_empty());
    let component = Timeline {
        sequence: "cutscene".into(),
        ..Timeline::default()
    };
    let played = file.resolve("cutscene", &component, &[], "director");
    assert_eq!(played.timeline.fades, out_hold_in());
    assert!(played.warnings.is_empty());
    // A scene Timeline saved as a file keeps its fades.
    let scene = Timeline {
        duration: 4.0,
        fades: out_hold_in(),
        ..Timeline::default()
    };
    let (saved, bindings) = TimelineSequence::from_timeline(&scene, &[]);
    assert_eq!((saved.fades, bindings.len()), (out_hold_in(), 0));
}

#[test]
fn the_stopped_preview_draws_the_fade_at_the_playhead() {
    let timeline = Timeline {
        duration: 4.0,
        fades: out_hold_in(),
        ..Timeline::default()
    };
    let scene = crate::timeline::tests::stage(timeline.clone());
    let mut preview =
        crate::timeline_preview::TimelinePreview::new(&scene, &timeline, 1.0 / 60.0).unwrap();
    let mut at = |seconds: f64| preview.sample(seconds).unwrap().frame.screen_fade();
    assert_eq!(at(0.5), None);
    assert_eq!(at(1.5), Some([0.0, 0.0, 0.0, 0.5]));
    assert_eq!(at(2.5), Some([0.0, 0.0, 0.0, 1.0]));
    assert_eq!(at(1.25), Some([0.0, 0.0, 0.0, 0.25]), "scrubbed back");
    assert_eq!(at(4.0), None);
}

fn sparks(start: f32, end: Option<f32>) -> TimelineEffect {
    TimelineEffect {
        system: "sparks".into(),
        start,
        end,
    }
}

#[test]
fn an_effect_writes_only_what_it_sets_and_knows_where_a_time_falls() {
    assert_eq!(
        serde_json::to_string(&sparks(1.0, None)).unwrap(),
        r#"{"system":"sparks","start":1.0}"#
    );
    let ended = sparks(1.0, Some(2.0));
    let text = serde_json::to_string(&ended).unwrap();
    assert_eq!(text, r#"{"system":"sparks","start":1.0,"end":2.0}"#);
    assert_eq!(
        serde_json::from_str::<TimelineEffect>(&text).unwrap(),
        ended
    );
    assert!(serde_json::from_str::<TimelineEffect>(r#"{"system":"a","start":0,"x":1}"#).is_err());
    assert_eq!(ended.stretch(0.99, 4.0), Stretch::Before);
    assert_eq!(ended.stretch(1.0, 4.0), Stretch::During);
    assert_eq!(
        ended.stretch(2.0, 4.0),
        Stretch::After,
        "the end is excluded"
    );
    let open = sparks(1.0, None);
    assert_eq!(open.stretch(3.99, 4.0), Stretch::During);
    assert_eq!(open.stretch(4.0, 4.0), Stretch::After, "runs to the end");
}

/// The test stage with a Particle System on the lamp.
fn sparking_stage(effects: Vec<TimelineEffect>) -> crate::component_scene::ComponentScene {
    use crate::component_scene::{Component, ComponentInstance};
    let mut scene = crate::timeline::tests::stage(Timeline {
        duration: 4.0,
        effects,
        ..Timeline::default()
    });
    let lamp = scene.objects.iter_mut().find(|o| o.id == "lamp").unwrap();
    lamp.components.push(ComponentInstance {
        id: "sparks".into(),
        enabled: true,
        kind: Component::ParticleSystem(Default::default()),
    });
    scene
}

#[test]
fn effects_validate_against_the_scene_and_go_with_their_system() {
    sparking_stage(vec![sparks(1.0, Some(2.0)), sparks(0.0, None)])
        .validate()
        .unwrap();
    let error = |effect: TimelineEffect| {
        sparking_stage(vec![effect])
            .validate()
            .unwrap_err()
            .to_string()
    };
    let missing = error(TimelineEffect {
        system: "bell-audio".into(),
        ..sparks(1.0, None)
    });
    assert!(
        missing.contains("effect 1 names missing Particle System"),
        "{missing}"
    );
    assert!(error(sparks(1.0, Some(1.0))).contains("effect 1 needs 0 <= start < end"));
    assert!(
        error(sparks(4.0, None)).contains("start < end"),
        "no time left"
    );
    assert!(error(sparks(-1.0, None)).contains("start < end"));
    assert!(error(sparks(1.0, Some(4.5))).contains("start < end"));
    assert!(
        sparking_stage(vec![sparks(0.0, None); MAX_TIMELINE_ENTRIES + 1])
            .validate()
            .unwrap_err()
            .to_string()
            .contains("effects")
    );

    let mut timeline = Timeline {
        effects: vec![sparks(1.0, None)],
        ..Timeline::default()
    };
    assert!(timeline.has_own_lists());
    assert!(timeline.component_ids().any(|id| id == "sparks"));
    assert!(timeline.names_any(|_| false, |id| id == "sparks"));
    assert!(timeline.drop_references(|_| false, |id| id == "sparks"));
    assert!(timeline.effects.is_empty());
}

#[test]
fn a_timeline_file_plays_an_effect_on_its_slots_first_particle_system() {
    use crate::timeline_sequence::TimelineSequence;
    let scene = sparking_stage(vec![sparks(1.0, Some(2.0))]);
    let director = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|part| match &part.kind {
            crate::component_scene::Component::Timeline(timeline) => Some(timeline.clone()),
            _ => None,
        })
        .unwrap();
    let (file, bindings) = TimelineSequence::from_timeline(&director, &scene.objects);
    assert_eq!(
        file.effects,
        [TimelineEffect {
            system: "lamp".into(),
            ..sparks(1.0, Some(2.0))
        }]
    );
    assert_eq!(bindings["lamp"], "lamp");
    let text = file.to_json();
    assert_eq!(TimelineSequence::read_json(text.as_bytes()).unwrap(), file);
    let component = Timeline {
        sequence: "sparks-file".into(),
        bindings,
        ..Timeline::default()
    };
    let played = file.resolve("sparks-file", &component, &scene.objects, "director");
    assert_eq!(played.timeline.effects, director.effects);
    // An edit made to the played Timeline goes back to the slot.
    let mut edited = played.timeline.clone();
    edited.effects[0].end = None;
    let saved = file
        .apply_edit(
            "sparks-file",
            &component,
            &scene.objects,
            "director",
            &edited,
        )
        .unwrap();
    assert_eq!(
        saved.effects[0],
        TimelineEffect {
            system: "lamp".into(),
            ..sparks(1.0, None)
        }
    );
    // Bound to an object with no Particle System, the entry is skipped.
    let elsewhere = Timeline {
        bindings: [("lamp".to_owned(), "stage".to_owned())].into(),
        ..component
    };
    let played = file.resolve("sparks-file", &elsewhere, &scene.objects, "director");
    assert!(played.timeline.effects.is_empty());
    assert!(
        played.warnings[0].contains("Particle System"),
        "{:?}",
        played.warnings
    );
}

fn plays_lamp(start: f32, end: Option<f32>) -> TimelineNested {
    TimelineNested {
        timeline: "lamp-timeline".into(),
        start,
        end,
    }
}

/// The test stage with a second Timeline on the lamp, 2 s long, which
/// plays `back`.
fn nesting_stage(
    entries: Vec<TimelineNested>,
    back: Vec<TimelineNested>,
) -> crate::component_scene::ComponentScene {
    use crate::component_scene::{Component, ComponentInstance};
    let mut scene = crate::timeline::tests::stage(Timeline {
        duration: 4.0,
        timelines: entries,
        ..Timeline::default()
    });
    let lamp = scene.objects.iter_mut().find(|o| o.id == "lamp").unwrap();
    lamp.components.push(ComponentInstance {
        id: "lamp-timeline".into(),
        enabled: true,
        kind: Component::Timeline(Timeline {
            duration: 2.0,
            timelines: back,
            ..Timeline::default()
        }),
    });
    scene
}

#[test]
fn a_nested_timeline_maps_time_at_its_speed_and_holds_outside() {
    let entry = plays_lamp(1.0, None);
    let half = Played {
        duration: 2.0,
        speed: 0.5,
        looping: false,
    };
    assert_eq!(entry.until(6.0, half), 5.0, "its 2 s take 4 at half speed");
    assert_eq!(entry.until(4.0, half), 4.0, "cut at the outer end");
    assert!(!entry.holds(0.99, 6.0, half) && entry.holds(1.0, 6.0, half));
    assert!(entry.holds(5.0, 6.0, half) && !entry.holds(5.01, 6.0, half));
    assert_eq!(entry.child_time(2.0, half), 0.5);
    assert_eq!(entry.child_time(9.0, half), 2.0, "held at its end");
    let looping = Played {
        looping: true,
        ..half
    };
    assert_eq!(entry.until(6.0, looping), 6.0, "a loop plays to the end");
    assert_eq!(entry.child_time(6.0, looping), 0.5);
    let later = plays_lamp(3.0, Some(3.5));
    let both = [&entry, &later];
    assert_eq!(TimelineNested::edge(&both, 0.5, 6.0, half), 0.0);
    assert_eq!(TimelineNested::edge(&both, 5.5, 6.0, half), 0.25);
    assert_eq!(
        serde_json::to_string(&entry).unwrap(),
        r#"{"timeline":"lamp-timeline","start":1.0}"#
    );
}

#[test]
fn a_timeline_cannot_play_itself_directly_or_through_others() {
    nesting_stage(vec![plays_lamp(1.0, Some(3.0))], Vec::new())
        .validate()
        .unwrap();
    let error =
        |scene: crate::component_scene::ComponentScene| scene.validate().unwrap_err().to_string();
    let director = |start| TimelineNested {
        timeline: "director-timeline".into(),
        start,
        end: None,
    };
    let itself = error(nesting_stage(vec![director(0.0)], Vec::new()));
    assert!(
        itself.contains("cannot play the Timeline itself"),
        "{itself}"
    );
    let looped = error(nesting_stage(
        vec![plays_lamp(0.0, None)],
        vec![director(0.0)],
    ));
    assert!(looped.contains("which plays this one back"), "{looped}");
    let missing = error(nesting_stage(
        vec![TimelineNested {
            timeline: "bell-audio".into(),
            ..plays_lamp(0.0, None)
        }],
        Vec::new(),
    ));
    assert!(missing.contains("names missing Timeline"), "{missing}");
    let late = error(nesting_stage(vec![plays_lamp(4.0, None)], Vec::new()));
    assert!(late.contains("Timeline 1 needs 0 <= start < end"), "{late}");

    // Through a Timeline file: the lamp's file plays a slot bound to the
    // director, so the director cannot play the lamp.
    use crate::timeline_sequence::TimelineSequence;
    let mut scene = nesting_stage(vec![plays_lamp(0.0, None)], Vec::new());
    scene.timeline_sequences.insert(
        "lamp-file".into(),
        TimelineSequence {
            duration: 2.0,
            timelines: vec![TimelineNested {
                timeline: "back".into(),
                start: 0.0,
                end: None,
            }],
            ..TimelineSequence::default()
        },
    );
    for part in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
        if let (crate::component_scene::Component::Timeline(timeline), "lamp-timeline") =
            (&mut part.kind, part.id.as_str())
        {
            timeline.sequence = "lamp-file".into();
            timeline.duration = 2.0;
            timeline.bindings = [("back".to_owned(), "director".to_owned())].into();
        }
    }
    assert!(plays(&scene, "lamp-timeline", "director-timeline"));
    let through = error(scene);
    assert!(through.contains("which plays this one back"), "{through}");
}

#[test]
fn a_timeline_file_plays_a_nested_timeline_on_its_slot() {
    use crate::timeline_sequence::TimelineSequence;
    let scene = nesting_stage(vec![plays_lamp(1.0, Some(3.0))], Vec::new());
    let director = scene
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .find_map(|part| match (&part.kind, part.id.as_str()) {
            (crate::component_scene::Component::Timeline(timeline), "director-timeline") => {
                Some(timeline.clone())
            }
            _ => None,
        })
        .unwrap();
    let (file, bindings) = TimelineSequence::from_timeline(&director, &scene.objects);
    assert_eq!(file.timelines[0].timeline, "lamp");
    let text = file.to_json();
    assert_eq!(TimelineSequence::read_json(text.as_bytes()).unwrap(), file);
    let component = Timeline {
        sequence: "director-file".into(),
        bindings,
        ..Timeline::default()
    };
    let played = file.resolve("director-file", &component, &scene.objects, "director");
    assert_eq!(played.timeline.timelines, director.timelines);
    let mut edited = played.timeline.clone();
    edited.timelines[0].start = 0.5;
    let saved = file
        .apply_edit(
            "director-file",
            &component,
            &scene.objects,
            "director",
            &edited,
        )
        .unwrap();
    assert_eq!(saved.timelines[0].timeline, "lamp");
    assert_eq!(saved.timelines[0].start, 0.5);
}

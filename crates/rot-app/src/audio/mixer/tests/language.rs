//! The shown language's sound on an offline Output: an Audio Source, a one
//! shot and a cue all play it, a voice already playing finishes, and a sound
//! that is not loaded is passed over.
use super::*;
use crate::audio::{Output, OFFLINE_SAMPLE_RATE};
use rot_scene::component_audio::{AudioCommand, Emitter, SourceAction};
use rot_scene::localization::assets::LanguageAssets;
use rot_scene::SceneDrawFrame;

/// A second of a steady level on both channels.
fn level(value: f32) -> Arc<ResolvedSound> {
    Arc::new(ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: vec![[value; 2]; 8_000].into(),
    })))
}

fn draw(language: &str) -> SceneDrawFrame {
    let table =
        LanguageAssets::parse_bytes(b"asset,en,fr,de\nvoice,,voice-fr,gone\nvoice-fr,,voice,\n")
            .unwrap();
    let choices = table.choices(language, Some("fr"));
    let mut frame = SceneDrawFrame::new(rot_scene::Scene::empty("sound"), None);
    if !choices.is_empty() {
        frame.set_language_assets(Some(&Arc::new(choices)));
    }
    frame
}

fn output(language: &str) -> Output {
    let mut output = Output::offline(BTreeMap::from([
        ("voice".to_owned(), level(0.1)),
        ("voice-fr".to_owned(), level(0.3)),
    ]));
    output.set_mixer(&Arc::new(AudioMixerState::default()), false);
    speak(&mut output, language);
    output
}

/// Take a frame in `language`, as a host does each tick.
fn speak(output: &mut Output, language: &str) {
    output.frame(&draw(language), std::time::Instant::now());
    output.frame = Some(Arc::new(AudioFrame {
        listener: None,
        zones: Vec::new(),
        emitters: BTreeMap::from([(
            "speaker".to_owned(),
            Emitter {
                position: [0.0; 3],
                source: Arc::new(AudioSource {
                    clip: Some("voice".into()),
                    ..AudioSource::default()
                }),
            },
        )]),
    }));
}

fn command(action: SourceAction) -> [AudioCommand; 1] {
    [AudioCommand {
        source_id: "speaker".into(),
        action,
    }]
}

/// The level after a tenth of a second, past any start ramp.
fn heard(output: &mut Output) -> f32 {
    let samples = output.render((OFFLINE_SAMPLE_RATE / 10) as usize);
    samples[samples.len() - 2]
}

fn near(level: f32, wanted: f32) -> bool {
    (level - wanted).abs() < 0.01
}

#[test]
fn a_source_a_one_shot_and_a_cue_play_the_languages_sound() {
    type Start = fn(&mut Output);
    let starts: [Start; 3] = [
        |output| output.consume_frame(1, &command(SourceAction::Play), []),
        |output| output.consume_frame(1, &command(SourceAction::OneShot(1.0)), []),
        |output| output.consume_frame(1, &[], [("voice", 1.0, None, None)]),
    ];
    for (index, start) in starts.into_iter().enumerate() {
        // `en` has no entry of its own and falls back to `fr`; `de` names a
        // sound that is not loaded, so it does too.
        for (language, wanted) in [("fr", 0.3), ("en", 0.3), ("de", 0.3)] {
            let mut output = output(language);
            start(&mut output);
            let level = heard(&mut output);
            assert!(near(level, wanted), "{index} {language}: {level}");
        }
    }
}

#[test]
fn a_sound_already_playing_finishes_and_the_next_is_in_the_new_language() {
    let mut output = output("fr");
    output.consume_frame(1, &command(SourceAction::Play), []);
    assert!(near(heard(&mut output), 0.3));
    // The language changes under the playing voice.
    output.language = None;
    assert!(near(heard(&mut output), 0.3), "the voice went on");
    output.consume_frame(2, &command(SourceAction::Stop), []);
    output.consume_frame(3, &command(SourceAction::Play), []);
    assert!(near(heard(&mut output), 0.1));
}

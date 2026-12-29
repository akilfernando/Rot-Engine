//! A scene change on an offline Output (P5B-236): `Output::carry` keeps the
//! voices of kept sources where they are, retires every other voice, and
//! takes the next scene's commit revisions from the start, each once.
use super::*;
use crate::audio::{Output, OFFLINE_SAMPLE_RATE};
use rot_scene::component_audio::{AudioCommand, Emitter, SourceAction};

fn ramp() -> Arc<ResolvedSound> {
    Arc::new(ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
        beat: None,
        channels: 2,
        sample_rate: 8_000,
        frames: (0..16_000)
            .map(|frame| [frame as f32 / 8_000.0 * 0.1; 2])
            .collect(),
    })))
}

fn frame(ids: &[&str]) -> Arc<AudioFrame> {
    Arc::new(AudioFrame {
        listener: None,
        zones: Vec::new(),
        emitters: ids
            .iter()
            .map(|id| {
                (
                    (*id).to_owned(),
                    Emitter {
                        position: [0.0; 3],
                        source: Arc::new(AudioSource {
                            clip: Some("ramp".into()),
                            looping: true,
                            ..AudioSource::default()
                        }),
                    },
                )
            })
            .collect(),
    })
}

fn play(id: &str) -> AudioCommand {
    AudioCommand {
        source_id: id.into(),
        action: SourceAction::Play,
    }
}

fn voices(output: &Output) -> Vec<String> {
    output.source_positions().into_keys().collect()
}

fn sounds() -> crate::audio::Sounds {
    BTreeMap::from([("ramp".to_owned(), ramp())])
}

#[test]
fn carry_keeps_kept_voices_in_place_and_takes_the_next_revisions_once() {
    let mut output = Output::offline(sounds());
    output.set_mixer(&Arc::new(AudioMixerState::default()), false);
    output.frame = Some(frame(&["music", "fan"]));
    output.consume_frame(
        7,
        &[play("music"), play("fan")],
        [("ramp", 1.0, None, None)],
    );
    output.render((OFFLINE_SAMPLE_RATE / 4) as usize);
    let before = output.source_positions();
    assert_eq!(voices(&output), ["fan", "music"]);
    let at = before["music"].0;
    assert!((at - 0.25).abs() < 0.03, "{at}");

    output.carry(sounds(), None, &["music".to_owned()].into());
    // Music is where it was; the Fan and the cue are gone.
    assert_eq!(output.source_positions()["music"], before["music"]);
    assert_eq!(voices(&output), ["music"]);
    output.render((OFFLINE_SAMPLE_RATE / 10) as usize);
    let moved = output.source_positions()["music"].0 - at;
    assert!((moved - 0.1).abs() < 0.02, "{moved}");

    // The next scene counts from 0 again: its first batch is taken, a
    // repeat of it is not.
    output.frame = Some(frame(&["music", "fan"]));
    output.consume_frame(0, &[play("fan")], []);
    assert_eq!(voices(&output), ["fan", "music"]);
    output.render((OFFLINE_SAMPLE_RATE / 10) as usize);
    let fan = output.source_positions()["fan"].0;
    output.consume_frame(0, &[play("fan")], []);
    assert_eq!(output.source_positions()["fan"].0, fan, "a batch replayed");
    assert!(fan > 0.05, "{fan}");
}

#[test]
fn carry_with_nothing_kept_and_stop_silence_everything() {
    for keep_nothing in [true, false] {
        let mut output = Output::offline(sounds());
        output.set_mixer(&Arc::new(AudioMixerState::default()), false);
        output.frame = Some(frame(&["music"]));
        output.consume_frame(3, &[play("music")], []);
        output.render(800);
        assert_eq!(voices(&output), ["music"]);
        if keep_nothing {
            output.carry(sounds(), None, &Default::default());
        } else {
            output.stop();
        }
        assert!(output.device.is_none(), "the output closed");
        assert!(output.last_commit.is_none());
        assert!(output.render(800).iter().all(|sample| *sample == 0.0));
    }
}

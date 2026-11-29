use super::{OutputStatus, PlaybackGuard, MAX_ACTIVE_VOICES};
use crate::audio::device::OutputStream;
use glam::{Mat3, Quat, Vec3};
use kira::{
    backend::Backend,
    listener::ListenerHandle,
    sound::{
        static_sound::{StaticSoundData, StaticSoundHandle},
        PlaybackState,
    },
    track::{MainTrackBuilder, SpatialTrackBuilder, SpatialTrackHandle},
    AudioManager, AudioManagerSettings, Decibels, Frame, Panning, PlaybackRate, Tween,
};
use rot_assets::AudioClip;
use rot_scene::component_audio::{AudioFrame, AudioPose, AudioSource};
use std::{
    collections::BTreeMap,
    sync::{atomic::Ordering, Arc},
    time::Duration,
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Values {
    pub volume: f32,
    pub pitch: f32,
    pub looping: bool,
}

impl From<&AudioSource> for Values {
    fn from(source: &AudioSource) -> Self {
        Self {
            volume: source.volume,
            pitch: source.pitch,
            looping: source.looping,
        }
    }
}

pub(super) enum Route {
    Flat(Option<f32>),
    Source(String),
    Point([f32; 3]),
}

pub(super) struct VoiceRequest {
    pub managed: Option<String>,
    pub route: Route,
    pub values: Values,
}

struct Voice {
    dry: StaticSoundHandle,
    data: StaticSoundData,
    spatial: Option<(SpatialTrackHandle, StaticSoundHandle)>,
    request: VoiceRequest,
    gain: f32,
    paused: bool,
}

impl Voice {
    fn apply(&mut self, change: impl Fn(&mut StaticSoundHandle)) {
        change(&mut self.dry);
        if let Some((_, handle)) = &mut self.spatial {
            change(handle);
        }
    }

    fn stop(&mut self) {
        self.apply(|voice| {
            voice.stop(Tween {
                duration: Duration::ZERO,
                ..Tween::default()
            })
        });
    }

    fn pause(&mut self, globally_paused: bool) {
        if globally_paused || self.paused {
            self.apply(|voice| voice.pause(Tween::default()));
        } else {
            self.apply(|voice| voice.resume(Tween::default()));
        }
    }

    fn refresh(&mut self, frame: Option<&AudioFrame>, listener: Option<AudioPose>) {
        let (position, wet, dry) = route_mix(&self.request.route, frame, listener);
        self.gain = self.request.values.volume * (wet + dry);
        self.dry
            .set_volume(db(self.request.values.volume * dry), Tween::default());
        if let Some((track, sound)) = &mut self.spatial {
            track.set_position(Vec3::from_array(position), Tween::default());
            sound.set_volume(db(self.request.values.volume * wet), Tween::default());
        }
    }
}

pub(super) struct Device<B: Backend = OutputStream> {
    manager: AudioManager<B>,
    listener: ListenerHandle,
    pose: Option<AudioPose>,
    frame: Option<Arc<AudioFrame>>,
    clips: BTreeMap<String, StaticSoundData>,
    voices: Vec<Voice>,
    paused: bool,
}

impl Device<OutputStream> {
    pub(super) fn open(guard: Option<PlaybackGuard>) -> Result<Self, String> {
        Self::new(guard)
    }

    pub(super) fn failed(&mut self) -> bool {
        self.manager.backend_mut().failed.load(Ordering::Acquire)
    }
}

impl<B: Backend> Device<B> {
    fn new(settings: B::Settings) -> Result<Self, String>
    where
        B::Error: ToString,
        B::Settings: Default,
    {
        // Kira recycles resources on its audio callback. Spare backend slots
        // let a new voice start even when a stopped voice is still retiring.
        let mut settings = AudioManagerSettings {
            backend_settings: settings,
            main_track_builder: MainTrackBuilder::new().sound_capacity(MAX_ACTIVE_VOICES * 4),
            ..AudioManagerSettings::default()
        };
        settings.capacities.sub_track_capacity = MAX_ACTIVE_VOICES * 4;
        let mut manager = AudioManager::<B>::new(settings).map_err(|error| error.to_string())?;
        let listener = manager
            .add_listener(Vec3::ZERO, Quat::IDENTITY)
            .map_err(|error| error.to_string())?;
        Ok(Self {
            manager,
            listener,
            pose: None,
            frame: None,
            clips: BTreeMap::new(),
            voices: Vec::with_capacity(MAX_ACTIVE_VOICES),
            paused: false,
        })
    }

    fn reap(&mut self) {
        self.voices
            .retain(|voice| voice.dry.state() != PlaybackState::Stopped);
    }

    pub(super) fn has_active_voice(&self) -> bool {
        self.voices
            .iter()
            .any(|voice| voice.dry.state() != PlaybackState::Stopped)
    }

    pub(super) fn pause(&mut self, paused: bool) {
        self.paused = paused;
        self.reap();
        for voice in &mut self.voices {
            voice.pause(paused);
        }
    }

    pub(super) fn frame(&mut self, frame: Option<&Arc<AudioFrame>>, listener: Option<AudioPose>) {
        let unchanged = match (self.frame.as_ref(), frame) {
            (None, None) => true,
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            _ => false,
        };
        if unchanged && self.pose == listener {
            return;
        }
        if let Some(listener) = listener {
            let forward = Vec3::from_array(listener.forward).normalize_or_zero();
            let right = forward
                .cross(Vec3::from_array(listener.up))
                .normalize_or_zero();
            if right != Vec3::ZERO {
                let rotation =
                    Quat::from_mat3(&Mat3::from_cols(right, right.cross(forward), -forward));
                self.listener.set_orientation(rotation, Tween::default());
            }
            self.listener
                .set_position(Vec3::from_array(listener.position), Tween::default());
        }
        self.pose = listener;
        self.frame = frame.cloned();
        self.reap();
        self.voices.retain_mut(|voice| {
            if let Route::Source(id) = &voice.request.route {
                if !frame.is_some_and(|frame| frame.emitters.contains_key(id)) {
                    voice.stop();
                    return false;
                }
            }
            let frame = frame.map(AsRef::as_ref);
            if voice.spatial.is_none() && spatial_enabled(&voice.request.route, frame) {
                let (position, wet, _) = route_mix(&voice.request.route, frame, listener);
                let sound = source_sound(&voice.data, voice.request.values, wet)
                    .start_position(voice.dry.position());
                voice.spatial = play_spatial(&mut self.manager, &self.listener, position, sound);
                if self.paused || voice.paused {
                    if let Some((_, sound)) = &mut voice.spatial {
                        sound.pause(Tween::default());
                    }
                }
            }
            voice.refresh(frame, listener);
            true
        });
    }

    pub(super) fn stop_source(&mut self, id: &str) {
        if let Some(index) = self
            .voices
            .iter()
            .position(|voice| voice.request.managed.as_deref() == Some(id))
        {
            self.voices.swap_remove(index).stop();
        }
    }

    pub(super) fn pause_source(&mut self, id: &str) {
        if let Some(voice) = self.source(id) {
            voice.paused = true;
            voice.pause(false);
        }
    }

    pub(super) fn resume_source(&mut self, id: &str) -> bool {
        if let Some(voice) = self.source(id) {
            if voice.paused && voice.dry.state() != PlaybackState::Stopped {
                voice.paused = false;
                voice.pause(false);
                return true;
            }
        }
        false
    }

    fn source(&mut self, id: &str) -> Option<&mut Voice> {
        self.voices
            .iter_mut()
            .find(|voice| voice.request.managed.as_deref() == Some(id))
    }

    pub(super) fn set_source(&mut self, id: &str, values: Values) {
        let listener = self.pose;
        let frame = self.frame.clone();
        if let Some(voice) = self.source(id) {
            let old = voice.request.values;
            voice.request.values = values;
            if old.volume != values.volume {
                voice.refresh(frame.as_deref(), listener);
            }
            if old.pitch != values.pitch {
                voice.apply(|sound| {
                    sound.set_playback_rate(PlaybackRate(f64::from(values.pitch)), Tween::default())
                });
            }
            if old.looping != values.looping {
                voice.apply(|sound| {
                    if values.looping {
                        sound.set_loop_region(..);
                    } else {
                        sound.set_loop_region(None);
                    }
                });
            }
        }
    }

    pub(super) fn play(
        &mut self,
        id: &str,
        clip: &AudioClip,
        request: VoiceRequest,
    ) -> OutputStatus {
        self.reap();
        if self.voices.len() == MAX_ACTIVE_VOICES {
            let candidate = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, voice)| !voice.request.values.looping)
                .min_by(|(_, a), (_, b)| a.gain.total_cmp(&b.gain));
            let Some((index, _)) = candidate else {
                return OutputStatus::VoiceLimit;
            };
            self.voices.swap_remove(index).stop();
        }
        let data = self
            .clips
            .entry(id.to_owned())
            .or_insert_with(|| StaticSoundData {
                sample_rate: clip.sample_rate,
                frames: clip
                    .frames
                    .iter()
                    .map(|[left, right]| Frame::new(*left, *right))
                    .collect(),
                settings: Default::default(),
                slice: None,
            });
        let data = data.clone();
        let (position, wet, dry) = route_mix(&request.route, self.frame.as_deref(), self.pose);
        let spatial = if spatial_enabled(&request.route, self.frame.as_deref()) {
            let Some(voice) = play_spatial(
                &mut self.manager,
                &self.listener,
                position,
                source_sound(&data, request.values, wet),
            ) else {
                return OutputStatus::VoiceLimit;
            };
            Some(voice)
        } else {
            None
        };
        let mut dry_sound = source_sound(&data, request.values, dry);
        if let Route::Flat(Some(pan)) = request.route {
            dry_sound.settings.panning = Panning(pan).into();
        }
        let Ok(dry_handle) = self.manager.play(dry_sound) else {
            return OutputStatus::VoiceLimit;
        };
        self.voices.push(Voice {
            dry: dry_handle,
            data,
            spatial,
            gain: request.values.volume * (wet + dry),
            paused: false,
            request,
        });
        OutputStatus::Ready
    }
}

fn source_sound(data: &StaticSoundData, values: Values, gain: f32) -> StaticSoundData {
    let sound = data
        .volume(db(values.volume * gain))
        .playback_rate(PlaybackRate(f64::from(values.pitch)));
    if values.looping {
        sound.loop_region(..)
    } else {
        sound
    }
}

fn play_spatial<B: Backend>(
    manager: &mut AudioManager<B>,
    listener: &ListenerHandle,
    position: [f32; 3],
    sound: StaticSoundData,
) -> Option<(SpatialTrackHandle, StaticSoundHandle)> {
    let mut track = manager
        .add_spatial_sub_track(
            listener,
            Vec3::from_array(position),
            SpatialTrackBuilder::new()
                .attenuation_function(None)
                .sound_capacity(1)
                .sub_track_capacity(0)
                .spatialization_strength(1.0),
        )
        .ok()?;
    let handle = track.play(sound).ok()?;
    Some((track, handle))
}

fn spatial_enabled(route: &Route, frame: Option<&AudioFrame>) -> bool {
    match route {
        Route::Flat(_) => false,
        Route::Point(_) => true,
        Route::Source(id) => frame
            .and_then(|frame| frame.emitters.get(id))
            .is_some_and(|emitter| emitter.source.spatial_blend > 0.0),
    }
}

fn route_mix(
    route: &Route,
    frame: Option<&AudioFrame>,
    listener: Option<AudioPose>,
) -> ([f32; 3], f32, f32) {
    let point = AudioSource {
        spatial_blend: 1.0,
        ..AudioSource::default()
    };
    let (position, source) = match route {
        Route::Flat(_) => return ([0.0; 3], 0.0, 1.0),
        Route::Source(id) => match frame.and_then(|frame| frame.emitters.get(id)) {
            Some(emitter) => (emitter.position, emitter.source.as_ref()),
            None => return ([0.0; 3], 0.0, 0.0),
        },
        Route::Point(position) => (*position, &point),
    };
    if listener.is_none() {
        return (position, 0.0, 1.0);
    }
    let dry = 1.0 - source.spatial_blend;
    let wet = (source.spatial_mix(position, listener).gain - dry).max(0.0);
    (position, wet, dry)
}

fn db(gain: f32) -> Decibels {
    if gain <= 0.0 {
        Decibels::SILENCE
    } else {
        Decibels(20.0 * gain.log10())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kira::backend::Renderer;
    use rot_scene::component_audio::Emitter;

    struct RecordingBackend(Option<Renderer>);

    impl Backend for RecordingBackend {
        type Settings = ();
        type Error = &'static str;

        fn setup(_: (), _: usize) -> Result<(Self, u32), Self::Error> {
            Ok((Self(None), 8_000))
        }

        fn start(&mut self, renderer: Renderer) -> Result<(), Self::Error> {
            self.0 = Some(renderer);
            Ok(())
        }
    }

    impl RecordingBackend {
        fn stereo_energy(&mut self) -> [f32; 2] {
            let renderer = self.0.as_mut().unwrap();
            let mut samples = [0.0; 2048];
            renderer.on_start_processing();
            renderer.process(&mut samples, 2);
            samples[1024..]
                .as_chunks::<2>()
                .0
                .iter()
                .fold([0.0; 2], |energy, sample| {
                    [energy[0] + sample[0].powi(2), energy[1] + sample[1].powi(2)]
                })
        }
    }

    fn clip() -> AudioClip {
        AudioClip {
            channels: 2,
            sample_rate: 8_000,
            frames: (0..8_000)
                .map(|frame| [((frame as f32 * 0.172).sin() * 0.1); 2])
                .collect(),
        }
    }

    #[test]
    fn recording_backend_pan_and_falloff_follow_render_poses() {
        let mut device = Device::<RecordingBackend>::new(()).unwrap();
        let source = Arc::new(AudioSource {
            spatial_blend: 1.0,
            ..AudioSource::default()
        });
        let pose = AudioPose {
            position: [0.0; 3],
            forward: [0.0, 0.0, -1.0],
            up: [0.0, 1.0, 0.0],
        };
        let frame = |position| {
            Arc::new(AudioFrame {
                listener: Some(pose),
                emitters: [(
                    "music".into(),
                    Emitter {
                        position,
                        source: Arc::clone(&source),
                    },
                )]
                .into(),
            })
        };
        device.frame(Some(&frame([-2.0, 0.0, -1.0])), Some(pose));
        assert_eq!(
            device.play(
                "clip",
                &clip(),
                VoiceRequest {
                    managed: Some("music".into()),
                    route: Route::Source("music".into()),
                    values: Values {
                        volume: 1.0,
                        pitch: 1.0,
                        looping: true
                    },
                }
            ),
            OutputStatus::Ready
        );
        let [left_near, right_near] = device.manager.backend_mut().stereo_energy();
        assert!(left_near > right_near * 2.0, "{left_near}, {right_near}");
        device.frame(Some(&frame([8.0, 0.0, -2.0])), Some(pose));
        let [left_far, right_far] = device.manager.backend_mut().stereo_energy();
        assert!(right_far > left_far * 2.0, "{left_far}, {right_far}");
        assert!(left_far + right_far < 0.4 * (left_near + right_near));
    }

    #[test]
    fn voice_handoff_at_capacity_steals_the_quietest_eligible_voice() {
        let mut device = Device::<RecordingBackend>::new(()).unwrap();
        let clip = clip();
        let play = |device: &mut Device<RecordingBackend>, name: &str, volume, looping| {
            device.play(
                "clip",
                &clip,
                VoiceRequest {
                    managed: Some(name.into()),
                    route: Route::Flat(None),
                    values: Values {
                        volume,
                        pitch: 1.0,
                        looping,
                    },
                },
            )
        };
        assert_eq!(
            play(&mut device, "protected-loop", 0.0, true),
            OutputStatus::Ready
        );
        assert_eq!(
            play(&mut device, "quiet-shot", 0.01, false),
            OutputStatus::Ready
        );
        for _ in 2..MAX_ACTIVE_VOICES {
            assert_eq!(
                play(&mut device, "loud-shot", 0.5, false),
                OutputStatus::Ready
            );
        }
        assert_eq!(
            play(&mut device, "replacement", 0.8, false),
            OutputStatus::Ready
        );
        assert_eq!(device.voices.len(), MAX_ACTIVE_VOICES);
        assert!(device.source("protected-loop").is_some());
        assert!(device.source("replacement").is_some());
        assert!(device.source("quiet-shot").is_none());
    }
}

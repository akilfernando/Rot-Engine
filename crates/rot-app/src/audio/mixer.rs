use super::beat::{
    Buffered, ClockOrder, Cue, CueReader, Ending, Line, LineBuilder, Start, Target, VoiceCue,
};
use super::bus_effects::{
    BusEqBuilder, BusEqHandle, BusFilterBuilder, BusFilterHandle, CompressorBuilder,
    CompressorHandle, EchoBuilder, EchoHandle, Pass,
};
use super::duck::{
    DuckBuilder, DuckHandle, DuckLevels, DuckSettings, LevelFollowerBuilder, LevelFollowerHandle,
    DUCK_SLOTS,
};
use super::gain::{BusGainBuilder, Curve, GainSound, LevelControl};
use super::meter::{BusMeterBuilder, Peak};
use super::BusMonitor;
use super::{OutputStatus, PlaybackGuard, MAX_ACTIVE_VOICES};
use crate::audio::device::OutputStream;
use glam::{Mat3, Quat, Vec3};
use kira::{
    backend::Backend,
    listener::ListenerHandle,
    sound::{
        static_sound::{StaticSoundData, StaticSoundHandle},
        streaming::{Decoder, StreamingSoundData, StreamingSoundHandle},
        PlaybackState, Region, Sound, SoundData,
    },
    track::{MainTrackBuilder, SpatialTrackBuilder, SpatialTrackHandle, TrackBuilder, TrackHandle},
    AudioManager, AudioManagerSettings, Decibels, Frame, Panning, PlaybackRate, Tween,
};
use kira::{
    effect::filter::{FilterBuilder, FilterHandle},
    effect::reverb::{ReverbBuilder, ReverbHandle},
    Mix,
};
use rot_assets::{AssetError, ResolvedSound, SoundDecoder, SoundStream};
use rot_scene::audio_mixer::{BusEffects, EffectFade, FilterMix};
use rot_scene::{
    audio_beat::{BeatClock, BeatUnit},
    audio_mixer::{AudioMixerState, BusFade, MASTER_BUS, UI_BUS},
    component_audio::{
        occlusion_cutoff, AudioFrame, AudioMotion, AudioPose, AudioSource, SourceMotion, Variation,
        OCCLUSION_DECIBELS, OCCLUSION_EASE_SECONDS,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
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
    pub bus: String,
    pub route: Route,
    pub values: Values,
    /// The pick of a source with variations. Its factors scale `values`
    /// for this play only, so a later volume or pitch keeps them.
    pub variation: Variation,
    /// Start silent, for a fade in.
    pub silent: bool,
    /// Seconds into the clip the voice starts at: a Timeline sound clip's
    /// clip in and the time it has already played.
    pub start_position: f64,
    /// The beat it waits for: its run of the clock, number and unit.
    pub at: Option<(u64, i64, BeatUnit)>,
    /// It goes with the beat clock while one runs.
    pub follows: bool,
}

impl VoiceRequest {
    /// The level this voice is heard at: the volume with its pick.
    fn level(&self) -> f32 {
        self.values.volume * self.variation.volume
    }

    /// The playback rate: the pitch with its pick and a Doppler shift,
    /// held to 0.1..3.
    fn rate(&self, doppler: f32) -> PlaybackRate {
        PlaybackRate(f64::from(
            (self.values.pitch * self.variation.pitch * doppler).clamp(0.1, 3.0),
        ))
    }
}

struct StreamDecoder(SoundDecoder, Arc<Buffered>);

impl Decoder for StreamDecoder {
    type Error = AssetError;

    fn sample_rate(&self) -> u32 {
        self.0.metadata().sample_rate
    }

    fn num_frames(&self) -> usize {
        self.0.metadata().frame_count
    }

    fn decode(&mut self) -> Result<Vec<Frame>, Self::Error> {
        self.1.asked();
        let frames: Vec<_> = self
            .0
            .decode()?
            .map(|[left, right]| Frame::new(left, right))
            .collect();
        self.1.decoded(frames.len());
        Ok(frames)
    }

    fn seek(&mut self, index: usize) -> Result<usize, Self::Error> {
        self.0.seek(index)
    }
}

enum VoiceHandle {
    Static(StaticSoundHandle),
    Streaming(StreamingSoundHandle<AssetError>),
}

macro_rules! handle_method {
    ($name:ident($($arg:ident: $ty:ty),*)) => {
        fn $name(&mut self $(, $arg: $ty)*) {
            match self {
                Self::Static(handle) => handle.$name($($arg),*),
                Self::Streaming(handle) => handle.$name($($arg),*),
            }
        }
    };
}

impl VoiceHandle {
    fn state(&self) -> PlaybackState {
        match self {
            Self::Static(handle) => handle.state(),
            Self::Streaming(handle) => handle.state(),
        }
    }

    fn position(&self) -> f64 {
        match self {
            Self::Static(handle) => handle.position(),
            Self::Streaming(handle) => handle.position(),
        }
    }

    handle_method!(stop(tween: Tween));
    handle_method!(pause(tween: Tween));
    handle_method!(resume(tween: Tween));
    handle_method!(set_playback_rate(rate: PlaybackRate, tween: Tween));

    fn set_looping(&mut self, looping: bool) {
        let region = looping.then_some(Region::from(..));
        match self {
            Self::Static(handle) => handle.set_loop_region(region),
            Self::Streaming(handle) => handle.set_loop_region(region),
        }
    }
}

enum VoiceData {
    Static(Arc<StaticSoundData>),
    Streaming(SoundStream),
}

enum VoiceSound {
    Static(StaticSoundData),
    Streaming(StreamingSoundData<AssetError>),
}

/// A voice's sound with its level, its share and its pan applied by a
/// `GainSound` around it instead of by the sound's own volume.
struct GainedSound {
    sound: VoiceSound,
    level: Arc<LevelControl>,
    factor: Arc<LevelControl>,
    pan: Panning,
    publish: bool,
    cue: CueReader,
}

impl SoundData for GainedSound {
    type Handle = VoiceHandle;
    type Error = AssetError;

    fn into_sound(self) -> Result<(Box<dyn Sound>, Self::Handle), Self::Error> {
        let (inner, handle) = self.sound.into_sound()?;
        Ok((
            Box::new(GainSound::new(
                inner,
                self.level,
                self.factor,
                self.pan,
                self.publish,
                self.cue,
            )),
            handle,
        ))
    }
}

impl SoundData for VoiceSound {
    type Handle = VoiceHandle;
    type Error = AssetError;

    fn into_sound(self) -> Result<(Box<dyn Sound>, Self::Handle), Self::Error> {
        match self {
            Self::Static(sound) => sound
                .into_sound()
                .map(|(sound, handle)| (sound, VoiceHandle::Static(handle)))
                .map_err(|()| AssetError("Could not start decoded sound".into())),
            Self::Streaming(sound) => sound
                .into_sound()
                .map(|(sound, handle)| (sound, VoiceHandle::Streaming(handle))),
        }
    }
}

impl VoiceData {
    /// One path of a voice. The sound plays at 0 dB and centre; its
    /// `GainSound` applies the level, this path's share and the pan.
    fn sound(
        &self,
        request: &VoiceRequest,
        gains: &VoiceGains,
        factor: &Arc<LevelControl>,
        cue: &VoiceCue,
        (start, doppler): (f64, f32),
        pan: Option<f32>,
    ) -> Result<GainedSound, AssetError> {
        let rate = request.rate(doppler);
        let region = request.values.looping.then_some(Region::from(..));
        let mut stream = None;
        let sound = match self {
            Self::Static(data) => VoiceSound::Static(
                data.playback_rate(rate)
                    .loop_region(region)
                    .start_position(start),
            ),
            Self::Streaming(source) => {
                let decoder = source.decoder()?;
                let metadata = decoder.metadata();
                let skipped = (start * f64::from(metadata.sample_rate)) as usize;
                let left = metadata.frame_count.saturating_sub(skipped);
                let buffered = Buffered::new(left);
                stream = Some(Arc::clone(&buffered));
                VoiceSound::Streaming(
                    StreamingSoundData::from_decoder(StreamDecoder(decoder, buffered))
                        .playback_rate(rate)
                        .loop_region(region)
                        .start_position(start),
                )
            }
        };
        Ok(GainedSound {
            sound,
            level: Arc::clone(&gains.level),
            factor: Arc::clone(factor),
            pan: Panning(pan.unwrap_or_default()),
            publish: Arc::ptr_eq(factor, &gains.dry),
            cue: cue.reader(stream),
        })
    }
}

/// The levels of one voice: its volume and fades, shared by both paths,
/// and each path's share, with the shares last sent.
struct VoiceGains {
    level: Arc<LevelControl>,
    dry: Arc<LevelControl>,
    wet: Arc<LevelControl>,
    sent: (f32, f32),
}

impl VoiceGains {
    fn new(level: f32, dry: f32, wet: f32) -> Self {
        Self {
            level: LevelControl::new(level),
            dry: LevelControl::new(dry),
            wet: LevelControl::new(wet),
            sent: (dry, wet),
        }
    }

    /// Move the shares with the short ramp, only when they change.
    fn share(&mut self, dry: f32, wet: f32) {
        if self.sent.0 != dry {
            self.dry.ramp(dry, 0.0, Curve::Linear);
        }
        if self.sent.1 != wet {
            self.wet.ramp(wet, 0.0, Curve::Linear);
        }
        self.sent = (dry, wet);
    }
}

/// A voice's spatial path: its sub-track and the sound on it.
type SpatialTrack = (SpatialTrackHandle, VoiceHandle);

struct Voice {
    dry: VoiceHandle,
    data: VoiceData,
    spatial: Option<SpatialTrack>,
    request: VoiceRequest,
    gains: VoiceGains,
    gain: f32,
    paused: bool,
    /// The Doppler shift last sent to both paths.
    doppler: f32,
    /// The low-pass on the spatial path of a source with an Occlusion.
    filter: Option<FilterHandle>,
    /// The muffling last sent to the spatial path, 0 to 1.
    occlusion: f32,
    /// What it does on the beats of the clock.
    cue: VoiceCue,
    /// Paused frame for frame with the clock instead of by Kira.
    frozen: bool,
}

impl Voice {
    fn apply(&mut self, change: impl Fn(&mut VoiceHandle)) {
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

    fn ended(&self) -> bool {
        self.dry.state() == PlaybackState::Stopped || self.cue.ended()
    }

    /// Pause or go on, with the beat clock if it goes with one.
    fn pause(&mut self, clock: bool) {
        self.gains.level.hold(self.paused);
        if self.frozen || self.paused && clock && self.cue.follows {
            self.frozen = self.paused;
            self.cue.freeze(self.paused);
        } else if self.paused {
            self.apply(|voice| voice.pause(Tween::default()));
        } else {
            self.apply(|voice| voice.resume(Tween::default()));
        }
    }

    fn refresh(&mut self, frame: Option<&AudioFrame>, listener: Option<AudioPose>) {
        let (position, wet, dry) = route_mix(&self.request.route, frame, listener);
        self.gain = self.request.level() * (wet + dry);
        self.gains.share(dry, wet);
        if let Some((track, _)) = &mut self.spatial {
            track.set_position(Vec3::from_array(position), Tween::default());
        }
    }
}

const SPATIAL_PAGE_CAPACITY: usize = 16;
const VOLUME_TWEEN: Tween = Tween {
    duration: Duration::from_millis(50),
    start_time: kira::StartTime::Immediate,
    easing: kira::Easing::Linear,
};
const IMMEDIATE: Tween = Tween {
    duration: Duration::ZERO,
    ..VOLUME_TWEEN
};
/// How long a voice takes to reach a new Doppler shift. Ticks send one
/// about every 17 ms, so the rate glides instead of stepping.
const DOPPLER_TWEEN: Tween = Tween {
    duration: Duration::from_millis(100),
    ..VOLUME_TWEEN
};

/// How a source's muffling eases in and out.
const OCCLUSION_TWEEN: Tween = Tween {
    duration: Duration::from_millis((OCCLUSION_EASE_SECONDS * 1000.0) as u64),
    ..VOLUME_TWEEN
};

/// The effects that are always on a bus track, in the order sound passes
/// through them, each unheard until the bus asks for it.
struct BusHandles {
    /// A high-pass filter, mixed in when the bus has that cutoff.
    high_filter: BusFilterHandle,
    /// A low-pass filter, mixed in when the bus has a cutoff.
    filter: BusFilterHandle,
    /// The equaliser, flat when the bus has none.
    eq: BusEqHandle,
    /// An echo, mixed in by the bus's echo amount.
    echo: EchoHandle,
    /// A reverb, mixed in by the bus's reverb amount.
    reverb: ReverbHandle,
    /// The compressor, off when the bus has none.
    compressor: CompressorHandle,
    /// The Duck, off when the bus has none.
    duck: DuckHandle,
    /// Writes the bus's level for the buses that duck under it.
    follower: LevelFollowerHandle,
}

struct BusTrack {
    track: TrackHandle,
    handles: BusHandles,
    spatial_pages: Vec<TrackHandle>,
    volume: BusVolume,
    sent: Sent,
    paused: bool,
    /// The editor's Mute and Solo for this bus: a gain after the bus volume
    /// that a build never changes from 1.
    monitor: Arc<LevelControl>,
    heard: bool,
    /// The bus's peak after its volume and Mute or Solo.
    meter: Arc<Peak>,
    /// The largest reduction its compressor made since the last read, in dB.
    reduction: Arc<Peak>,
    /// How far its Duck held it down since the last read, in dB.
    ducked: Arc<Peak>,
}

/// How long a bus takes to reach a plain new volume, so it does not click.
const BUS_VOLUME_SECONDS: f32 = 0.05;

/// A bus's volume and fades, set through its `BusGain` effect, with the
/// volume and fade last sent.
struct BusVolume {
    gain: Arc<LevelControl>,
    volume: f32,
    serial: u64,
}

impl BusVolume {
    /// A bus heard at `level` now, on its way to `volume` if it is fading.
    fn new(level: f32, volume: f32, fade: Option<&BusFade>) -> Self {
        let mut bus = Self {
            gain: LevelControl::new(level),
            volume: level,
            serial: 0,
        };
        bus.set(volume, fade, None);
        bus
    }

    /// Ramp to `volume`: over what is left of a new fade, or the short ramp
    /// for a plain change. `start` jumps first, for a mixer that has not
    /// heard the earlier changes.
    fn set(&mut self, volume: f32, fade: Option<&BusFade>, start: Option<f32>) {
        let seconds = match fade {
            Some(fade) if fade.serial != self.serial => {
                self.serial = fade.serial;
                Some((fade.seconds - fade.elapsed).max(0.0))
            }
            Some(_) => None,
            None => (self.volume != volume || start.is_some()).then_some(BUS_VOLUME_SECONDS),
        };
        if let Some(seconds) = seconds {
            match start {
                Some(start) => self.gain.ramp_from(start, volume, seconds, Curve::Linear),
                None => self.gain.ramp(volume, seconds, Curve::Linear),
            }
        }
        self.volume = volume;
    }
}

/// The reverb's feedback for a Size from 0 to 1. The default Size, 0.5,
/// gives Kira's own 0.9, so a bus without a Size rings as it always has;
/// 0 is a small room and 1 a long hall.
pub(super) fn reverb_feedback(size: f32) -> f32 {
    if size <= 0.5 {
        0.9 - (0.5 - size) * 0.8
    } else {
        0.9 + (size - 0.5) * 0.16
    }
}

fn echo_seconds(ms: f32) -> f64 {
    f64::from(ms) / 1000.0
}

/// A bus track with its filters, equaliser, echo, reverb and compressor,
/// each unheard until the bus asks for it.
fn bus_track_builder(
    gain: &Arc<LevelControl>,
    monitor: &Arc<LevelControl>,
    [meter, reduction, ducked]: [&Arc<Peak>; 3],
    Goal {
        effects,
        filters: [low_mix, high_mix],
        ..
    }: Goal,
    (levels, wiring): (&Arc<DuckLevels>, DuckWiring),
) -> (TrackBuilder, BusHandles) {
    let mut builder = TrackBuilder::new()
        .sound_capacity(MAX_ACTIVE_VOICES * 2)
        .sub_track_capacity(MAX_ACTIVE_VOICES / 4);
    let high_filter = builder.add_effect(BusFilterBuilder {
        pass: Pass::High,
        cutoff: effects.high_pass_hz,
        mix: high_mix,
    });
    let filter = builder.add_effect(BusFilterBuilder {
        pass: Pass::Low,
        cutoff: effects.low_pass_hz,
        mix: low_mix,
    });
    let eq = builder.add_effect(BusEqBuilder(effects.eq));
    let echo = builder.add_effect(EchoBuilder {
        seconds: echo_seconds(effects.echo_ms),
        feedback: Decibels(effects.echo_feedback_db),
        mix: Mix(effects.echo),
    });
    let reverb = builder.add_effect(
        ReverbBuilder::new()
            .feedback(f64::from(reverb_feedback(effects.reverb_size)))
            .damping(f64::from(effects.reverb_damping))
            .mix(Mix(effects.reverb)),
    );
    let compressor = builder.add_effect(CompressorBuilder {
        compressor: effects.compressor,
        reduction: Arc::clone(reduction),
    });
    // The Duck after the effects, so a reverb or echo tail drops with the
    // bus and the compressor does not make up what the Duck takes away.
    let duck = builder.add_effect(DuckBuilder {
        levels: Arc::clone(levels),
        settings: wiring.duck,
        held: Arc::clone(ducked),
    });
    // After the effects, so the bus volume and its fades scale what they
    // give. The level other buses duck under is read after the volume and
    // this bus's own Duck, as it is heard, and before Mute and Solo, which
    // a built game never has. Then Mute and Solo, and the meter last.
    builder.add_effect(BusGainBuilder(Arc::clone(gain)));
    let follower = builder.add_effect(LevelFollowerBuilder {
        levels: Arc::clone(levels),
        slot: wiring.follower,
    });
    builder.add_effect(BusGainBuilder(Arc::clone(monitor)));
    builder.add_effect(BusMeterBuilder(Arc::clone(meter)));
    (
        builder,
        BusHandles {
            high_filter,
            filter,
            eq,
            echo,
            reverb,
            compressor,
            duck,
            follower,
        },
    )
}

impl BusTrack {
    fn new(
        track: TrackHandle,
        handles: BusHandles,
        volume: BusVolume,
        (now, ahead): (Goal, Goal),
        paused: bool,
        monitor: (Arc<LevelControl>, bool, [Arc<Peak>; 3]),
    ) -> Self {
        let (monitor, heard, [meter, reduction, ducked]) = monitor;
        let mut bus = Self {
            track,
            handles,
            spatial_pages: Vec::new(),
            volume,
            sent: Sent {
                effects: now.effects,
                fade: None,
            },
            paused: false,
            monitor,
            heard,
            meter,
            reduction,
            ducked,
        };
        bus.configure(ahead, paused);
        bus
    }

    fn configure(&mut self, goal: Goal, paused: bool) {
        let Self { handles, sent, .. } = self;
        let effects = goal.effects;
        if sent.effects.reverb != effects.reverb {
            // A reverb zone's change takes its own time.
            let tween = if goal.zoned {
                VOLUME_TWEEN
            } else {
                sent.glide(&goal, |e| e.reverb).1
            };
            handles.reverb.set_mix(Mix(effects.reverb), tween);
        }
        if sent.effects.reverb_size != effects.reverb_size {
            handles.reverb.set_feedback(
                f64::from(reverb_feedback(effects.reverb_size)),
                sent.glide(&goal, |e| e.reverb_size).1,
            );
        }
        if sent.effects.reverb_damping != effects.reverb_damping {
            handles.reverb.set_damping(
                f64::from(effects.reverb_damping),
                sent.glide(&goal, |e| e.reverb_damping).1,
            );
        }
        if sent.effects.echo != effects.echo {
            handles
                .echo
                .set_mix(Mix(effects.echo), sent.glide(&goal, |e| e.echo).1);
        }
        if sent.effects.echo_ms != effects.echo_ms {
            handles.echo.set_time(echo_seconds(effects.echo_ms));
        }
        if sent.effects.echo_feedback_db != effects.echo_feedback_db {
            handles.echo.set_feedback(
                Decibels(effects.echo_feedback_db),
                sent.glide(&goal, |e| e.echo_feedback_db).1,
            );
        }
        sent.set_dynamics(&goal, &mut handles.eq, &mut handles.compressor);
        // A filter fades in and out so a change does not click.
        let [low_mix, high_mix] = goal.filters;
        let tween = sent.filter_glide(&goal, 0, |e| e.low_pass_hz);
        handles.filter.set(effects.low_pass_hz, low_mix, tween);
        let tween = sent.filter_glide(&goal, 1, |e| e.high_pass_hz);
        handles
            .high_filter
            .set(effects.high_pass_hz, high_mix, tween);
        sent.effects = effects;
        sent.fade = goal.fade;
        if self.paused != paused {
            self.paused = paused;
            if paused {
                self.track.pause(IMMEDIATE);
            } else {
                self.track.resume(IMMEDIATE);
            }
        }
    }

    fn spatial_page(&mut self) -> Option<&mut TrackHandle> {
        let index = self
            .spatial_pages
            .iter()
            .position(|page| page.num_sub_tracks() < SPATIAL_PAGE_CAPACITY);
        if let Some(index) = index {
            return self.spatial_pages.get_mut(index);
        }
        let page = self
            .track
            .add_sub_track(
                TrackBuilder::new()
                    .sound_capacity(0)
                    .sub_track_capacity(SPATIAL_PAGE_CAPACITY),
            )
            .ok()?;
        self.spatial_pages.push(page);
        self.spatial_pages.last_mut()
    }

    /// A voice's spatial path: its own sub-track, panned toward where it
    /// is. A source with an Occlusion has a low-pass there, after the
    /// sound and before the panning, and the track's volume lowers it;
    /// `occlusion` is how muffled it starts. Others have no effect.
    fn play_spatial(
        &mut self,
        listener: &ListenerHandle,
        position: [f32; 3],
        sound: GainedSound,
        occlusion: Option<f32>,
    ) -> Option<(SpatialTrack, Option<FilterHandle>)> {
        let mut builder = SpatialTrackBuilder::new()
            .attenuation_function(None)
            .sound_capacity(1)
            .sub_track_capacity(0)
            .spatialization_strength(1.0);
        if let Some(occlusion) = occlusion {
            builder = builder.volume(occlusion_decibels(occlusion));
        }
        let filter = occlusion.map(|occlusion| {
            builder.add_effect(FilterBuilder::new().cutoff(f64::from(occlusion_cutoff(occlusion))))
        });
        let mut track = self
            .spatial_page()?
            .add_spatial_sub_track(listener, Vec3::from_array(position), builder)
            .ok()?;
        let handle = track.play(sound).ok()?;
        Some(((track, handle), filter))
    }
}

/// What a bus's effects are to reach next.
#[derive(Clone, Copy, Default)]
struct Goal {
    effects: BusEffects,
    /// How far its low-pass and high-pass are blended in.
    filters: [FilterMix; 2],
    /// A snapshot's move they are on, and where it ends.
    fade: Option<(EffectFade, BusEffects)>,
    /// Audio Reverb Zones set the reverb.
    zoned: bool,
}

impl Goal {
    /// The effects a bus has reached, or with `ahead` those at the end of
    /// this tick.
    fn new(mixer: &AudioMixerState, id: &str, ahead: bool) -> Self {
        let target = mixer.target_effects(id);
        let Some(fade) = mixer.effect_fades.get(id).copied() else {
            return Self {
                effects: target,
                filters: mixer.filters(id),
                ..Self::default()
            };
        };
        let fade = if ahead { fade.ahead() } else { fade };
        Self {
            effects: fade.reached(&target),
            filters: fade.filters(&target),
            fade: Some((fade, target)),
            zoned: false,
        }
    }

    /// The same for a bus track, with the reverb Audio Reverb Zones give it
    /// now. Master's effects are on the main track, so a source routed to
    /// Master has a track without them.
    fn track(
        mixer: &AudioMixerState,
        zones: &BTreeMap<String, f32>,
        id: &str,
        ahead: bool,
    ) -> Self {
        let mut goal = if id == MASTER_BUS {
            Self::default()
        } else {
            Self::new(mixer, id, ahead)
        };
        if let Some(reverb) = zones.get(id) {
            goal.effects.reverb = *reverb;
            goal.zoned = true;
        }
        goal
    }
}

/// The effects last sent to a track, and the move they were on.
#[derive(Default)]
struct Sent {
    effects: BusEffects,
    fade: Option<(EffectFade, BusEffects)>,
}

impl Sent {
    /// Whether a snapshot brings the effect `part` reads to `goal`, and the
    /// glide there: over one tick for a snapshot, whose own clock spreads
    /// the move, and the short ramp for a plain change.
    fn glide<T: PartialEq>(&self, goal: &Goal, part: impl Fn(&BusEffects) -> T) -> (bool, Tween) {
        self.glide_if(
            goal,
            |(fade, target)| part(&fade.from) != part(target),
            |target| part(target) == part(&goal.effects),
        )
    }

    /// The same for a filter, which may also move by its blend alone.
    fn filter_glide(
        &self,
        goal: &Goal,
        index: usize,
        cutoff: impl Fn(&BusEffects) -> Option<f32>,
    ) -> Tween {
        self.glide_if(
            goal,
            |(fade, target)| fade.filters(target)[index].moving,
            |target| cutoff(target) == cutoff(&goal.effects),
        )
        .1
    }

    fn glide_if(
        &self,
        goal: &Goal,
        moves: impl Fn(&(EffectFade, BusEffects)) -> bool,
        ends_here: impl Fn(&BusEffects) -> bool,
    ) -> (bool, Tween) {
        // A device that missed the last tick of a move still ends it so.
        let ended = || self.fade.filter(|last| moves(last) && ends_here(&last.1));
        // The goal is a tick on, or at the end if the move is over sooner.
        let left = |fade: &EffectFade| fade.seconds - (fade.elapsed - fade.step);
        let step = goal
            .fade
            .filter(|fade| moves(fade))
            .map(|(fade, _)| (fade.step, left(&fade)))
            .or_else(|| ended().map(|(fade, _)| (fade.step, fade.step)))
            .filter(|(step, _)| *step > 0.0)
            .map(|(step, left)| step.min(left.max(0.0)));
        let duration = step.map_or(VOLUME_TWEEN.duration, Duration::from_secs_f32);
        (
            step.is_some(),
            Tween {
                duration,
                ..VOLUME_TWEEN
            },
        )
    }

    /// Send the equaliser and the compressor, which Master has as well.
    fn set_dynamics(&self, goal: &Goal, eq: &mut BusEqHandle, compressor: &mut CompressorHandle) {
        let (was, now) = (&self.effects, &goal.effects);
        if was.eq != now.eq {
            let (_, tween) = self.glide(goal, |e| e.eq);
            eq.set(now.eq.as_ref(), was.eq.is_some(), tween);
        }
        if was.compressor != now.compressor {
            let (moving, tween) = self.glide(goal, |e| e.compressor);
            compressor.set(now.compressor.as_ref(), moving, tween);
        }
    }
}

fn bus_volume(mixer: &AudioMixerState, id: &str) -> f32 {
    mixer
        .settings
        .buses
        .iter()
        .find(|bus| bus.id == id)
        .map_or(1.0, |bus| bus.volume)
}

/// The volume a bus track applies, with its fade. Master's is on the main
/// track, so a source routed to Master has a track at 1.
fn bus_target(mixer: &AudioMixerState, id: &str) -> (f32, f32, Option<BusFade>) {
    if id == MASTER_BUS {
        (1.0, 1.0, None)
    } else {
        (
            mixer.level(id),
            bus_volume(mixer, id),
            mixer.fades.get(id).copied(),
        )
    }
}

/// Where a bus track's follower writes and what its Duck reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct DuckWiring {
    /// The slot for this bus's level, while another bus ducks under it.
    follower: Option<u32>,
    /// This bus's Duck, reading the slot of the bus it ducks under.
    duck: Option<DuckSettings>,
}

/// The slot that holds a bus's level, taken the first time it is needed.
/// With every slot taken, a bus has none and nothing ducks under it.
fn duck_slot(slots: &mut BTreeMap<String, u32>, id: &str) -> Option<u32> {
    if let Some(slot) = slots.get(id) {
        return Some(*slot);
    }
    let slot = u32::try_from(slots.len())
        .ok()
        .filter(|slot| (*slot as usize) < DUCK_SLOTS)?;
    slots.insert(id.to_owned(), slot);
    Some(slot)
}

/// A bus track's Duck wiring under `mixer`. Master's track never ducks and
/// is never listened to; a Duck under a bus the mixer does not have is off.
fn duck_wiring(mixer: &AudioMixerState, slots: &mut BTreeMap<String, u32>, id: &str) -> DuckWiring {
    if id == MASTER_BUS {
        return DuckWiring::default();
    }
    let buses = &mixer.settings.buses;
    let listened = buses
        .iter()
        .any(|bus| bus.id != id && bus.duck.as_ref().is_some_and(|duck| duck.listen_to == id));
    let duck = buses
        .iter()
        .find(|bus| bus.id == id)
        .and_then(|bus| bus.duck.as_ref())
        .filter(|duck| {
            duck.listen_to != id
                && duck.listen_to != MASTER_BUS
                && buses.iter().any(|bus| bus.id == duck.listen_to)
        });
    DuckWiring {
        follower: if listened { duck_slot(slots, id) } else { None },
        duck: duck
            .and_then(|duck| Some(DuckSettings::new(duck_slot(slots, &duck.listen_to)?, duck))),
    }
}

fn bus_paused(hard_paused: bool, game_paused: bool, bus: &str) -> bool {
    hard_paused || (game_paused && bus != UI_BUS)
}

pub(super) struct Device<B: Backend = OutputStream> {
    manager: AudioManager<B>,
    listener: ListenerHandle,
    pose: Option<AudioPose>,
    frame: Option<Arc<AudioFrame>>,
    /// The shifts the game worked out from motion, for sources that use them.
    motion: Option<Arc<AudioMotion>>,
    clips: BTreeMap<String, Arc<StaticSoundData>>,
    voices: Vec<Voice>,
    buses: BTreeMap<String, BusTrack>,
    /// Master's volume and fades, on the main track.
    master: BusVolume,
    /// Mute Audio, its own gain after Master's on the main track.
    mute: Arc<LevelControl>,
    muted: bool,
    /// Master's peak, after Master volume and before Mute Audio.
    master_meter: Arc<Peak>,
    /// Master's equaliser and compressor on the main track, and what they
    /// were last set to.
    master_eq: BusEqHandle,
    master_compressor: CompressorHandle,
    master_reduction: Arc<Peak>,
    master_sent: Sent,
    /// The editor's Mute and Solo per bus.
    monitor: BusMonitor,
    /// Whether Master has heard the mixer yet.
    master_heard: bool,
    /// The reverb Audio Reverb Zones give buses at the listener, for buses
    /// a zone reaches.
    zones: BTreeMap<String, f32>,
    mixer: Arc<AudioMixerState>,
    hard_paused: bool,
    game_paused: bool,
    /// The levels buses duck under, and the slot each listened bus has.
    duck_levels: Arc<DuckLevels>,
    duck_slots: BTreeMap<String, u32>,
    /// The beat clock in samples.
    line: Arc<Line>,
    /// The game's run of the clock and the count it is on the line.
    clock: Option<(u64, u64)>,
    epochs: u64,
}

impl Device<OutputStream> {
    pub(super) fn open(
        guard: Option<PlaybackGuard>,
        mixer: &AudioMixerState,
    ) -> Result<Self, String> {
        let line = Arc::<Line>::default();
        Self::new((guard, Arc::clone(&line)), line, mixer)
    }

    pub(super) fn failed(&mut self) -> bool {
        self.manager.backend_mut().failed.load(Ordering::Acquire)
    }
}

impl Device<super::offline::Offline> {
    pub(super) fn new_offline(rate: u32, mixer: &AudioMixerState) -> Result<Self, String> {
        let line = Arc::<Line>::default();
        Self::new((Arc::clone(&line), rate), line, mixer)
    }

    /// Render interleaved stereo into `samples`.
    pub(super) fn render(&mut self, samples: &mut [f32]) {
        self.manager.backend_mut().render(samples);
    }
}

impl<B: Backend> Device<B> {
    /// A device for `mixer`, which [`Device::set_mixer`] then sends.
    fn new(settings: B::Settings, line: Arc<Line>, mixer: &AudioMixerState) -> Result<Self, String>
    where
        B::Error: ToString,
        B::Settings: Default,
    {
        // Kira recycles resources on its audio callback. Spare backend slots
        // let a new voice start even when a stopped voice is still retiring.
        let master = BusVolume::new(1.0, 1.0, None);
        let mute = LevelControl::new(1.0);
        let master_meter = Peak::new();
        let master_reduction = Peak::new();
        let mut main_track_builder = MainTrackBuilder::new().sound_capacity(0);
        // Master's equaliser and compressor come before its volume, as a
        // bus's do. Opened while a snapshot moves them, they start at what is
        // reached.
        let start = if mixer.effect_fades.contains_key(MASTER_BUS) {
            Goal::new(mixer, MASTER_BUS, false)
        } else {
            Goal::default()
        };
        let master_eq = main_track_builder.add_effect(BusEqBuilder(start.effects.eq));
        let master_compressor = main_track_builder.add_effect(CompressorBuilder {
            compressor: start.effects.compressor,
            reduction: Arc::clone(&master_reduction),
        });
        main_track_builder.add_effect(BusGainBuilder(Arc::clone(&master.gain)));
        main_track_builder.add_effect(BusMeterBuilder(Arc::clone(&master_meter)));
        main_track_builder.add_effect(BusGainBuilder(Arc::clone(&mute)));
        // Last, so every voice of a block has read the beat before it moves.
        main_track_builder.add_effect(LineBuilder(Arc::clone(&line)));
        let mut settings = AudioManagerSettings {
            backend_settings: settings,
            main_track_builder,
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
            motion: None,
            clips: BTreeMap::new(),
            voices: Vec::with_capacity(MAX_ACTIVE_VOICES),
            buses: BTreeMap::new(),
            master,
            mute,
            muted: false,
            master_meter,
            master_eq,
            master_compressor,
            master_reduction,
            master_sent: Sent {
                effects: start.effects,
                fade: start.fade,
            },
            monitor: BusMonitor::default(),
            master_heard: false,
            zones: BTreeMap::new(),
            mixer: Arc::default(),
            hard_paused: false,
            game_paused: false,
            duck_levels: DuckLevels::new(),
            duck_slots: BTreeMap::new(),
            line,
            clock: None,
            epochs: 0,
        })
    }

    fn reap(&mut self) {
        self.voices.retain(|voice| !voice.ended());
        self.buses
            .retain(|id, _| self.voices.iter().any(|voice| &voice.request.bus == id));
    }

    pub(super) fn has_active_voice(&self) -> bool {
        self.voices.iter().any(|voice| !voice.ended())
    }

    pub(super) fn set_mixer(
        &mut self,
        mixer: &Arc<AudioMixerState>,
        hard_paused: bool,
        game_paused: bool,
    ) {
        let game_paused = game_paused || mixer.paused;
        let changed = !Arc::ptr_eq(&self.mixer, mixer);
        if !changed && self.hard_paused == hard_paused && self.game_paused == game_paused {
            return;
        }
        if changed {
            // A mixer that has heard nothing yet starts at the level reached.
            let start = (!self.master_heard).then(|| mixer.level(MASTER_BUS));
            self.master_heard = true;
            self.master.set(
                bus_volume(mixer, MASTER_BUS),
                mixer.fades.get(MASTER_BUS),
                start,
            );
            self.mixer = Arc::clone(mixer);
            self.zones = self.zone_reverbs();
            let goal = Goal::new(mixer, MASTER_BUS, true);
            self.master_sent
                .set_dynamics(&goal, &mut self.master_eq, &mut self.master_compressor);
            self.master_sent = Sent {
                effects: goal.effects,
                fade: goal.fade,
            };
        }
        // Master's fade waits while the host holds every bus.
        self.master.gain.hold(hard_paused);
        self.line.hold(hard_paused || game_paused);
        self.hard_paused = hard_paused;
        self.game_paused = game_paused;
        for (id, bus) in &mut self.buses {
            let (_, volume, fade) = bus_target(mixer, id);
            bus.volume.set(volume, fade.as_ref(), None);
            bus.configure(
                Goal::track(mixer, &self.zones, id, true),
                bus_paused(hard_paused, game_paused, id),
            );
            if changed {
                let wiring = duck_wiring(mixer, &mut self.duck_slots, id);
                bus.handles.duck.set(wiring.duck);
                bus.handles.follower.set(wiring.follower);
            }
        }
    }

    /// Mute Audio. A change ramps over the time a plain bus volume change
    /// takes; `immediately` starts there instead, for a device that opens
    /// muted and has played nothing yet.
    pub(super) fn set_muted(&mut self, muted: bool, immediately: bool) {
        if self.muted == muted && !immediately {
            return;
        }
        self.muted = muted;
        let level = if muted { 0.0 } else { 1.0 };
        if immediately {
            self.mute
                .ramp_from(level, level, BUS_VOLUME_SECONDS, Curve::Linear);
        } else {
            self.mute.ramp(level, BUS_VOLUME_SECONDS, Curve::Linear);
        }
    }

    /// The editor's Mute and Solo. A bus that stops or starts being heard
    /// ramps over the time a plain bus volume change takes.
    pub(super) fn set_monitor(&mut self, monitor: &BusMonitor) {
        if &self.monitor == monitor {
            return;
        }
        self.monitor = monitor.clone();
        for (id, bus) in &mut self.buses {
            let heard = monitor.heard(id);
            if bus.heard != heard {
                bus.heard = heard;
                let level = if heard { 1.0 } else { 0.0 };
                bus.monitor.ramp(level, BUS_VOLUME_SECONDS, Curve::Linear);
            }
        }
    }

    /// The peak of Master and of each bus with a track since the last read,
    /// by bus ID. A bus with no voices has no track and is left out.
    pub(super) fn peaks(&self) -> BTreeMap<String, f32> {
        let mut peaks: BTreeMap<String, f32> = self
            .buses
            .iter()
            .filter(|(id, _)| id.as_str() != MASTER_BUS)
            .map(|(id, bus)| (id.clone(), bus.meter.take()))
            .collect();
        peaks.insert(MASTER_BUS.into(), self.master_meter.take());
        peaks
    }

    /// How far each compressor pulled its bus down since the last read, in
    /// decibels, by bus ID: Master and each bus with a compressor and a
    /// track. Reading starts each over.
    pub(super) fn reductions(&self) -> BTreeMap<String, f32> {
        let mut reductions: BTreeMap<String, f32> = self
            .buses
            .iter()
            .filter(|(id, bus)| id.as_str() != MASTER_BUS && bus.sent.effects.compressor.is_some())
            .map(|(id, bus)| (id.clone(), bus.reduction.take()))
            .collect();
        let master = self.master_reduction.take();
        if self.master_sent.effects.compressor.is_some() {
            reductions.insert(MASTER_BUS.into(), master);
        }
        reductions
    }

    /// How far each Duck held its bus down since the last read, in
    /// decibels, by bus ID: each bus with a Duck and a track. Reading starts
    /// each over.
    pub(super) fn ducks(&self) -> BTreeMap<String, f32> {
        self.buses
            .iter()
            .filter(|(id, _)| {
                self.mixer
                    .settings
                    .buses
                    .iter()
                    .any(|bus| &bus.id == *id && bus.duck.is_some())
            })
            .map(|(id, bus)| (id.clone(), bus.ducked.take()))
            .collect()
    }

    /// Each zoned bus's reverb for the frame and listener now.
    fn zone_reverbs(&self) -> BTreeMap<String, f32> {
        let zones = self.frame.as_deref().map_or(&[][..], |frame| &frame.zones);
        if zones.is_empty() {
            return BTreeMap::new();
        }
        rot_scene::audio_zone::zone_reverbs(&self.mixer, zones, self.pose.map(|pose| pose.position))
    }

    /// Move each bus's reverb to what the zones give it now, if it changed.
    /// The change fades in as a script's reverb change does.
    fn refresh_zones(&mut self) {
        let zones = self.zone_reverbs();
        if zones == self.zones {
            return;
        }
        self.zones = zones;
        for (id, bus) in &mut self.buses {
            bus.configure(
                Goal::track(&self.mixer, &self.zones, id, true),
                bus_paused(self.hard_paused, self.game_paused, id),
            );
        }
    }

    fn ensure_bus(&mut self, id: &str) -> bool {
        if self.buses.contains_key(id) {
            return true;
        }
        let (level, volume, fade) = bus_target(&self.mixer, id);
        let volume = BusVolume::new(level, volume, fade.as_ref());
        let now = Goal::track(&self.mixer, &self.zones, id, false);
        let ahead = Goal::track(&self.mixer, &self.zones, id, true);
        let heard = self.monitor.heard(id);
        let monitor = LevelControl::new(if heard { 1.0 } else { 0.0 });
        let meter = Peak::new();
        let reduction = Peak::new();
        let ducked = Peak::new();
        let wiring = duck_wiring(&self.mixer, &mut self.duck_slots, id);
        let (builder, handles) = bus_track_builder(
            &volume.gain,
            &monitor,
            [&meter, &reduction, &ducked],
            now,
            (&self.duck_levels, wiring),
        );
        let Ok(track) = self.manager.add_sub_track(builder) else {
            return false;
        };
        let paused = bus_paused(self.hard_paused, self.game_paused, id);
        self.buses.insert(
            id.into(),
            BusTrack::new(
                track,
                handles,
                volume,
                (now, ahead),
                paused,
                (monitor, heard, [meter, reduction, ducked]),
            ),
        );
        true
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
        self.refresh_zones();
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
                let (position, wet, dry) = route_mix(&voice.request.route, frame, listener);
                voice.gains.share(dry, wet);
                if let Ok(sound) = voice.data.sound(
                    &voice.request,
                    &voice.gains,
                    &voice.gains.wet,
                    &voice.cue,
                    (voice.dry.position(), voice.doppler),
                    None,
                ) {
                    if let Some(bus) = self.buses.get_mut(&voice.request.bus) {
                        let motion = source_motion(&voice.request.route, self.motion.as_deref());
                        let occlusion = motion.occludable.then_some(motion.occlusion);
                        if let Some((spatial, filter)) =
                            bus.play_spatial(&self.listener, position, sound, occlusion)
                        {
                            voice.spatial = Some(spatial);
                            voice.filter = filter;
                            voice.occlusion = motion.occlusion;
                        }
                    }
                }
                if voice.paused && !voice.frozen {
                    if let Some((_, sound)) = &mut voice.spatial {
                        sound.pause(Tween::default());
                    }
                }
            }
            voice.refresh(frame, listener);
            true
        });
    }

    /// The shifts the game worked out from motion this tick. Each source
    /// voice glides to its new playback rate; a voice of a source the table
    /// leaves out plays at its own rate.
    pub(super) fn set_motion(&mut self, motion: Option<&Arc<AudioMotion>>) {
        let unchanged = match (self.motion.as_ref(), motion) {
            (None, None) => true,
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            _ => false,
        };
        if unchanged {
            return;
        }
        self.motion = motion.cloned();
        for voice in &mut self.voices {
            let shift = source_motion(&voice.request.route, motion.map(AsRef::as_ref));
            if shift.doppler != voice.doppler {
                voice.doppler = shift.doppler;
                let rate = voice.request.rate(shift.doppler);
                voice.apply(|sound| sound.set_playback_rate(rate, DOPPLER_TWEEN));
            }
            if shift.occlusion != voice.occlusion {
                if let (Some(filter), Some((track, _))) = (&mut voice.filter, &mut voice.spatial) {
                    voice.occlusion = shift.occlusion;
                    let cutoff = f64::from(occlusion_cutoff(shift.occlusion));
                    filter.set_cutoff(cutoff, OCCLUSION_TWEEN);
                    track.set_volume(occlusion_decibels(shift.occlusion), OCCLUSION_TWEEN);
                }
            }
        }
    }

    /// Stop every voice except those of the sources in `kept`, which go on
    /// where they are on their own bus tracks.
    pub(super) fn keep_sources(&mut self, kept: &BTreeSet<String>) {
        self.voices.retain_mut(|voice| {
            let keep = matches!(&voice.request.route, Route::Source(id) if kept.contains(id));
            if !keep {
                voice.stop();
            }
            keep
        });
    }

    /// Each source's voice now: its position in seconds in the clip, and
    /// whether it is paused. Read after rendering, as the output plays it.
    pub(super) fn source_positions(&self) -> BTreeMap<String, (f64, bool)> {
        // One that waits to take over is behind the one that sounds.
        let (waiting, sounding): (Vec<_>, Vec<_>) = self
            .voices
            .iter()
            .filter(|voice| !voice.ended())
            .partition(|voice| voice.cue.waiting());
        waiting
            .into_iter()
            .chain(sounding)
            .filter_map(|voice| {
                let id = voice.request.managed.clone()?;
                Some((id, (voice.dry.position(), voice.paused)))
            })
            .collect()
    }

    pub(super) fn stop_source(&mut self, id: &str) {
        // A one shot that has not begun is dropped with its source.
        let ends = |voice: &Voice| {
            voice.request.managed.as_deref() == Some(id)
                || voice.cue.waiting()
                    && matches!(&voice.request.route, Route::Source(at) if at == id)
        };
        while let Some(index) = self.voices.iter().position(ends) {
            self.voices.swap_remove(index).stop();
        }
    }

    /// The beat clock the game counts, and whether this commit starts the
    /// source that sets it. Call before the commit's commands.
    pub(super) fn set_clock(&mut self, clock: Option<&BeatClock>, leads: bool) {
        let Some(clock) = clock else {
            if self.clock.take().is_some() {
                self.line.set_clock(None);
                self.voices.retain_mut(|voice| {
                    let waits = voice.cue.waiting();
                    if waits {
                        voice.stop();
                    }
                    !waits
                });
            }
            return;
        };
        let epoch = match self.clock {
            Some((run, epoch)) if run == clock.run => epoch,
            _ => {
                self.epochs += 1;
                self.clock = Some((clock.run, self.epochs));
                self.epochs
            }
        };
        self.line.set_clock(Some(ClockOrder {
            epoch,
            count: clock.count,
            start: if leads {
                clock.origin
            } else {
                clock.count.position
            },
            held: clock.held,
        }));
    }

    pub(super) fn line(&self) -> &Arc<Line> {
        &self.line
    }

    #[cfg(test)]
    pub(super) fn cues(&self) -> impl Iterator<Item = &VoiceCue> {
        self.voices.iter().map(|voice| &voice.cue)
    }

    /// A beat of the game's clock on the line.
    fn target(&self, (run, beat, on): (u64, i64, BeatUnit)) -> Target {
        let epoch = self.clock.filter(|(now, _)| *now == run);
        Target {
            epoch: epoch.map_or(0, |(_, epoch)| epoch),
            beat,
            on,
        }
    }

    /// Drop what a source still has waiting for a beat.
    pub(super) fn cancel_beat(&mut self, id: &str) {
        self.voices.retain_mut(|voice| {
            if voice.request.managed.as_deref() != Some(id) {
                return true;
            }
            let waits = voice.cue.waiting();
            if waits {
                voice.stop();
            } else {
                voice.cue.set_end(None);
            }
            !waits
        });
    }

    /// Make way for a source's start on a beat: an earlier start that still
    /// waits is dropped, and what sounds ends there.
    fn give_way(&mut self, id: &str, at: (u64, i64, BeatUnit)) {
        let target = self.target(at);
        self.voices.retain_mut(|voice| {
            if voice.request.managed.as_deref() != Some(id) {
                return true;
            }
            let waits = voice.cue.waiting();
            if waits {
                voice.stop();
            } else if !voice.cue.ends_before(target) {
                voice.cue.set_end(Some((target, Ending::Stop)));
            }
            !waits
        });
    }

    /// End a source on a beat: the voice that plays then.
    pub(super) fn end_source(&mut self, id: &str, at: (u64, i64, BeatUnit), ending: Ending) {
        let target = self.target(at);
        let mut last = None;
        for (index, voice) in self.voices.iter().enumerate() {
            if voice.request.managed.as_deref() == Some(id)
                && (last.is_none() || voice.cue.waiting())
            {
                last = Some(index);
            }
        }
        if let Some(index) = last {
            self.voices[index].cue.set_end(Some((target, ending)));
        }
    }

    pub(super) fn pause_source(&mut self, id: &str) {
        let clock = self.clock.is_some();
        if let Some(voice) = self.source(id) {
            voice.paused = true;
            voice.pause(clock);
        }
    }

    pub(super) fn resume_source(&mut self, id: &str) -> bool {
        if let Some(voice) = self.source(id) {
            if voice.paused && !voice.ended() {
                voice.paused = false;
                voice.pause(false);
                return true;
            }
        }
        false
    }

    /// A source's voice: the one that sounds before one that waits.
    fn source(&mut self, id: &str) -> Option<&mut Voice> {
        self.voices
            .iter_mut()
            .filter(|voice| voice.request.managed.as_deref() == Some(id))
            .min_by_key(|voice| voice.cue.waiting())
    }

    pub(super) fn set_source(&mut self, id: &str, values: Values) {
        let listener = self.pose;
        let frame = self.frame.clone();
        for voice in &mut self.voices {
            if voice.request.managed.as_deref() != Some(id) {
                continue;
            }
            let old = voice.request.values;
            voice.request.values = values;
            if old.volume != values.volume {
                let level = voice.request.level();
                voice.gains.level.ramp(level, 0.0, Curve::Linear);
                voice.refresh(frame.as_deref(), listener);
            }
            if old.pitch != values.pitch {
                let rate = voice.request.rate(voice.doppler);
                // With the clock, which takes one block to its new tempo.
                let tween = Tween {
                    duration: if voice.cue.follows {
                        Duration::ZERO
                    } else {
                        Tween::default().duration
                    },
                    ..Tween::default()
                };
                voice.apply(|sound| sound.set_playback_rate(rate, tween));
            }
            if old.looping != values.looping {
                voice.apply(|sound| sound.set_looping(values.looping));
            }
        }
    }

    /// Move a source's level over `seconds` from where it is now. The
    /// volume it ends at stays for later changes.
    pub(super) fn fade_source(&mut self, id: &str, volume: f32, seconds: f32, curve: Curve) {
        let listener = self.pose;
        let frame = self.frame.clone();
        if let Some(voice) = self.source(id) {
            voice.request.values.volume = volume;
            let level = voice.request.level();
            voice.gains.level.ramp(level, seconds, curve);
            voice.refresh(frame.as_deref(), listener);
        }
    }

    /// Fade in a source's voice that waits for its beat, once it begins.
    pub(super) fn fade_waiting(&mut self, id: &str, seconds: f32) {
        for voice in &mut self.voices {
            if voice.request.managed.as_deref() == Some(id) && voice.cue.waiting() {
                let level = voice.request.level();
                voice.gains.level.ramp(level, seconds, Curve::EqualPower);
            }
        }
    }

    pub(super) fn play(
        &mut self,
        id: &str,
        clip: &ResolvedSound,
        mut request: VoiceRequest,
    ) -> OutputStatus {
        self.reap();
        if let (Some(id), Some(at)) = (&request.managed, request.at) {
            self.give_way(&id.clone(), at);
        }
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
        if self.mixer.settings.route(&request.bus) != request.bus {
            request.bus = MASTER_BUS.into();
        }
        if !self.ensure_bus(&request.bus) {
            return OutputStatus::VoiceLimit;
        }
        let start = match (request.at, self.clock) {
            (Some(at), _) => Some(Start::On(self.target(at))),
            (None, Some((_, epoch))) if request.follows && !self.line.begun(epoch) => {
                Some(Start::With(epoch))
            }
            _ => None,
        };
        let cue = Cue::voice(&self.line, start, request.follows);
        let bus = self.buses.get_mut(&request.bus).expect("live bus track");
        let data = match clip {
            ResolvedSound::Decoded(clip) => VoiceData::Static(
                self.clips
                    .entry(id.to_owned())
                    .or_insert_with(|| {
                        Arc::new(StaticSoundData {
                            sample_rate: clip.sample_rate,
                            frames: clip
                                .frames
                                .iter()
                                .map(|[left, right]| Frame::new(*left, *right))
                                .collect(),
                            settings: Default::default(),
                            slice: None,
                        })
                    })
                    .clone(),
            ),
            ResolvedSound::Streaming(stream) => VoiceData::Streaming(stream.clone()),
        };
        let (position, wet, dry) = route_mix(&request.route, self.frame.as_deref(), self.pose);
        let pan = match request.route {
            Route::Flat(pan) => pan,
            _ => None,
        };
        let level = if request.silent { 0.0 } else { request.level() };
        let gains = VoiceGains::new(level, dry, wet);
        let motion = source_motion(&request.route, self.motion.as_deref());
        let start = (request.start_position, motion.doppler);
        let Ok(dry_sound) = data.sound(&request, &gains, &gains.dry, &cue, start, pan) else {
            return OutputStatus::Unavailable;
        };
        let spatial = if spatial_enabled(&request.route, self.frame.as_deref()) {
            let Ok(wet_sound) = data.sound(&request, &gains, &gains.wet, &cue, start, None) else {
                return OutputStatus::Unavailable;
            };
            let occlusion = motion.occludable.then_some(motion.occlusion);
            let Some(voice) = bus.play_spatial(&self.listener, position, wet_sound, occlusion)
            else {
                return OutputStatus::VoiceLimit;
            };
            Some(voice)
        } else {
            None
        };
        let (spatial, filter) =
            spatial.map_or((None, None), |(spatial, filter)| (Some(spatial), filter));
        let mut spatial = spatial;
        let dry_handle = match bus.track.play(dry_sound) {
            Ok(handle) => handle,
            Err(error) => {
                if let Some((_, handle)) = &mut spatial {
                    handle.stop(Tween {
                        duration: Duration::ZERO,
                        ..Tween::default()
                    });
                }
                return if matches!(error, kira::PlaySoundError::SoundLimitReached) {
                    OutputStatus::VoiceLimit
                } else {
                    OutputStatus::Unavailable
                };
            }
        };
        self.voices.push(Voice {
            dry: dry_handle,
            data,
            spatial,
            gain: request.level() * (wet + dry),
            gains,
            paused: false,
            doppler: motion.doppler,
            occlusion: if filter.is_some() {
                motion.occlusion
            } else {
                0.0
            },
            filter,
            request,
            cue,
            frozen: false,
        });
        OutputStatus::Ready
    }
}

/// What the game worked out from motion for a source's voice; none for a
/// one-shot cue or a source the table leaves out.
fn source_motion(route: &Route, motion: Option<&AudioMotion>) -> SourceMotion {
    match (route, motion) {
        (Route::Source(id), Some(motion)) => motion.sources.get(id).copied().unwrap_or_default(),
        _ => SourceMotion::default(),
    }
}

/// How far `occlusion`, 0 to 1, lowers a spatial path.
fn occlusion_decibels(occlusion: f32) -> Decibels {
    Decibels(OCCLUSION_DECIBELS * occlusion.clamp(0.0, 1.0))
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

pub(super) fn db(gain: f32) -> Decibels {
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
    use rot_scene::{
        audio_mixer::{MUSIC_BUS, SFX_BUS},
        component_audio::Emitter,
    };

    struct RecordingBackend(Option<Renderer>, Arc<Line>);

    impl Device<RecordingBackend> {
        fn recording() -> Result<Self, String> {
            let line = Arc::<Line>::default();
            Self::new(Arc::clone(&line), line, &AudioMixerState::default())
        }
    }

    impl Backend for RecordingBackend {
        type Settings = Arc<Line>;
        type Error = &'static str;

        fn setup(line: Arc<Line>, _: usize) -> Result<(Self, u32), Self::Error> {
            Ok((Self(None, line), 8_000))
        }

        fn start(&mut self, renderer: Renderer) -> Result<(), Self::Error> {
            self.0 = Some(renderer);
            Ok(())
        }
    }

    impl RecordingBackend {
        fn record(&mut self, samples: &mut [f32]) {
            let renderer = self.0.as_mut().unwrap();
            self.1.read(|| renderer.on_start_processing());
            renderer.process(samples, 2);
        }

        fn stereo_energy(&mut self) -> [f32; 2] {
            let mut samples = [0.0; 2048];
            self.record(&mut samples);
            energy(&samples[1024..])
        }
    }

    fn energy(samples: &[f32]) -> [f32; 2] {
        samples
            .as_chunks::<2>()
            .0
            .iter()
            .fold([0.0; 2], |energy, sample| {
                [energy[0] + sample[0].powi(2), energy[1] + sample[1].powi(2)]
            })
    }

    fn clip() -> ResolvedSound {
        ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
            beat: None,
            channels: 2,
            sample_rate: 8_000,
            frames: (0..8_000)
                .map(|frame| [((frame as f32 * 0.172).sin() * 0.1); 2])
                .collect(),
        }))
    }

    fn channel_tone(channel: usize, period: usize) -> ResolvedSound {
        ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
            beat: None,
            channels: 2,
            sample_rate: 8_000,
            frames: (0..8_000)
                .map(|frame| {
                    let mut stereo = [0.0; 2];
                    stereo[channel] =
                        (std::f32::consts::TAU * (frame % period) as f32 / period as f32).sin()
                            * 0.1;
                    stereo
                })
                .collect(),
        }))
    }

    fn request(bus: &str, managed: Option<&str>, route: Route) -> VoiceRequest {
        VoiceRequest {
            managed: managed.map(str::to_owned),
            bus: bus.into(),
            route,
            values: Values {
                volume: 1.0,
                pitch: 1.0,
                looping: managed.is_some(),
            },
            variation: Variation::NONE,
            silent: false,
            start_position: 0.0,
            at: None,
            follows: false,
        }
    }

    #[test]
    fn a_bus_reverb_rings_on_after_a_sound_ends_on_that_bus_only() {
        // A tenth of a second of tone on one channel, then silence.
        let burst = |channel: usize| {
            ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
                beat: None,
                channels: 2,
                sample_rate: 8_000,
                frames: (0..800)
                    .map(|frame| {
                        let mut stereo = [0.0; 2];
                        stereo[channel] = (frame as f32 * 0.6).sin() * 0.3;
                        stereo
                    })
                    .collect(),
            }))
        };
        // Energy in the quarter second after the burst has ended.
        let tail_with = |amount: f32| {
            let mut device = Device::<RecordingBackend>::recording().unwrap();
            let mut mixer = Arc::new(AudioMixerState::default());
            Arc::make_mut(&mut mixer)
                .settings
                .buses
                .iter_mut()
                .find(|bus| bus.id == MUSIC_BUS)
                .unwrap()
                .reverb = amount;
            device.set_mixer(&mixer, false, false);
            for (id, channel, bus) in [("music", 0, MUSIC_BUS), ("ui", 1, UI_BUS)] {
                assert_eq!(
                    device.play(id, &burst(channel), request(bus, None, Route::Flat(None))),
                    OutputStatus::Ready
                );
            }
            // 1,024 frames cover the 800-frame burst.
            let during = device.manager.backend_mut().stereo_energy();
            let mut tail = [0.0; 4096];
            device.manager.backend_mut().record(&mut tail);
            (during, energy(&tail), device, mixer)
        };
        let (during, dry, _, _) = tail_with(0.0);
        assert!(during.iter().all(|energy| *energy > 1.0), "{during:?}");
        assert!(dry.iter().all(|energy| *energy < 1e-6), "no tail: {dry:?}");
        let (_, wet, mut device, mut mixer) = tail_with(0.6);
        // The reverb spreads its tail over both channels of the bus's sound;
        // the dry UI burst adds nothing after it ends.
        let ringing = wet[0] + wet[1];
        assert!(ringing > 0.05, "Music rings on: {wet:?}");

        // Clearing the reverb while the tail rings fades it out.
        Arc::make_mut(&mut mixer)
            .settings
            .buses
            .iter_mut()
            .find(|bus| bus.id == MUSIC_BUS)
            .unwrap()
            .reverb = 0.0;
        device.set_mixer(&mixer, false, false);
        device.manager.backend_mut().stereo_energy();
        let mut later = [0.0; 4096];
        device.manager.backend_mut().record(&mut later);
        let faded = energy(&later);
        assert!(
            faded[0] + faded[1] < ringing * 0.01,
            "{faded:?} after {wet:?}"
        );
    }

    #[test]
    fn a_bus_echo_repeats_a_sound_more_quietly_each_time_on_that_bus_only() {
        // A tenth of a second of tone on one channel, then silence.
        let burst = |channel: usize| {
            ResolvedSound::Decoded(Arc::new(rot_assets::AudioClip {
                beat: None,
                channels: 2,
                sample_rate: 8_000,
                frames: (0..800)
                    .map(|frame| {
                        let mut stereo = [0.0; 2];
                        stereo[channel] = (frame as f32 * 0.6).sin() * 0.3;
                        stereo
                    })
                    .collect(),
            }))
        };
        let set = |mixer: &mut Arc<AudioMixerState>, amount: f32| {
            Arc::make_mut(mixer)
                .settings
                .buses
                .iter_mut()
                .find(|bus| bus.id == MUSIC_BUS)
                .unwrap()
                .echo = amount;
        };
        // The energy of the next `frames` frames.
        fn listen(device: &mut Device<RecordingBackend>, frames: usize) -> [f32; 2] {
            let mut samples = vec![0.0; frames * 2];
            device.manager.backend_mut().record(&mut samples);
            energy(&samples)
        }
        // At 8,000 frames a second the echo is 2,640 frames behind. The burst
        // fills frames 0 to 800, so its repeats fill 2,640 to 3,440 and 5,280
        // to 6,080. Returns the energy while it plays, in the gap, in the
        // first repeat, in the next gap and in the second repeat.
        let hear = |amount: f32, clear_after_first: bool| {
            let mut device = Device::<RecordingBackend>::recording().unwrap();
            let mut mixer = Arc::new(AudioMixerState::default());
            set(&mut mixer, amount);
            device.set_mixer(&mixer, false, false);
            for (id, channel, bus) in [("music", 0, MUSIC_BUS), ("ui", 1, UI_BUS)] {
                assert_eq!(
                    device.play(id, &burst(channel), request(bus, None, Route::Flat(None))),
                    OutputStatus::Ready
                );
            }
            let during = listen(&mut device, 1_100);
            let gap = listen(&mut device, 1_300);
            let first = listen(&mut device, 1_300);
            if clear_after_first {
                set(&mut mixer, 0.0);
                device.set_mixer(&mixer, false, false);
            }
            let second_gap = listen(&mut device, 1_300);
            let second = listen(&mut device, 1_300);
            [during, gap, first, second_gap, second]
        };
        let [during, gap, first, second_gap, second] = hear(0.0, false);
        assert!(during.iter().all(|energy| *energy > 1.0), "{during:?}");
        for quiet in [gap, first, second_gap, second] {
            assert!(
                quiet.iter().all(|energy| *energy < 1e-6),
                "no echo: {quiet:?}"
            );
        }
        let [during, gap, first, second_gap, second] = hear(0.5, false);
        assert!(during[0] > 0.5 && during[1] > 1.0, "{during:?}");
        assert!(gap[0] < 1e-4, "silence before the repeat: {gap:?}");
        assert!(first[0] > 0.05, "the burst is heard again: {first:?}");
        assert!(second_gap[0] < first[0] * 0.01, "{second_gap:?}");
        assert!(second[0] > first[0] * 0.01, "and again: {second:?}");
        assert!(
            second[0] < first[0] * 0.5,
            "more quietly: {second:?} after {first:?}"
        );
        // The UI bus has no echo: its burst is never repeated.
        for quiet in [gap, first, second_gap, second] {
            assert!(quiet[1] < 1e-6, "{quiet:?}");
        }
        // Clearing the echo fades the repeats still to come.
        let cleared = hear(0.5, true)[4];
        assert!(
            cleared[0] < second[0] * 0.01,
            "{cleared:?} against {second:?}"
        );
    }

    #[test]
    fn a_bus_high_pass_thins_low_tones_on_that_bus_only() {
        // The recording runs at 8 kHz: an 80-sample period is 100 Hz and a
        // 3-sample period is 2,667 Hz.
        fn set(mixer: &mut Arc<AudioMixerState>, cutoff: Option<f32>) {
            Arc::make_mut(mixer)
                .settings
                .buses
                .iter_mut()
                .find(|bus| bus.id == MUSIC_BUS)
                .unwrap()
                .high_pass_hz = cutoff;
        }
        let energy_with = |period: usize, cutoff: Option<f32>| {
            let mut device = Device::<RecordingBackend>::recording().unwrap();
            let mut mixer = Arc::new(AudioMixerState::default());
            set(&mut mixer, cutoff);
            device.set_mixer(&mixer, false, false);
            for (id, channel, bus) in [("music", 0, MUSIC_BUS), ("ui", 1, UI_BUS)] {
                assert_eq!(
                    device.play(
                        id,
                        &channel_tone(channel, period),
                        request(bus, Some(id), Route::Flat(None))
                    ),
                    OutputStatus::Ready
                );
            }
            // Let the filter settle before measuring.
            device.manager.backend_mut().stereo_energy();
            (device.manager.backend_mut().stereo_energy(), device, mixer)
        };
        let (open, _, _) = energy_with(80, None);
        let (thinned, mut device, mut mixer) = energy_with(80, Some(1_000.0));
        assert!(open.iter().all(|energy| *energy > 1.0), "{open:?}");
        assert!(
            thinned[0] < open[0] * 0.05,
            "the low tone on Music is cut: {thinned:?} of {open:?}"
        );
        assert!(
            (thinned[1] / open[1] - 1.0).abs() < 0.02,
            "UI is untouched: {thinned:?} of {open:?}"
        );
        // A tone above the cutoff passes.
        let (high_open, _, _) = energy_with(3, None);
        let (high_thinned, _, _) = energy_with(3, Some(1_000.0));
        assert!(
            high_thinned[0] > high_open[0] * 0.6,
            "{high_thinned:?} of {high_open:?}"
        );
        // Clearing the cutoff while playing brings the low tone back.
        set(&mut mixer, None);
        device.set_mixer(&mixer, false, false);
        device.manager.backend_mut().stereo_energy();
        let restored = device.manager.backend_mut().stereo_energy();
        assert!(restored[0] > open[0] * 0.9, "{restored:?} of {open:?}");
        // With both filters only the band between them is left.
        Arc::make_mut(&mut mixer).settings.buses[1].low_pass_hz = Some(300.0);
        assert_eq!(mixer.settings.buses[1].id, MUSIC_BUS);
        set(&mut mixer, Some(1_000.0));
        device.set_mixer(&mixer, false, false);
        device.manager.backend_mut().stereo_energy();
        let both = device.manager.backend_mut().stereo_energy();
        assert!(both[0] < open[0] * 0.05, "{both:?} of {open:?}");
    }

    #[test]
    fn a_bus_low_pass_muffles_high_tones_on_that_bus_only() {
        // The recording runs at 8 kHz: a 3-sample period is 2,667 Hz and an
        // 80-sample period is 100 Hz.
        let energy_with = |period: usize, cutoff: Option<f32>| {
            let mut device = Device::<RecordingBackend>::recording().unwrap();
            let mut mixer = Arc::new(AudioMixerState::default());
            let music = Arc::make_mut(&mut mixer)
                .settings
                .buses
                .iter_mut()
                .find(|bus| bus.id == MUSIC_BUS)
                .unwrap();
            music.low_pass_hz = cutoff;
            device.set_mixer(&mixer, false, false);
            for (id, channel, bus) in [("music", 0, MUSIC_BUS), ("ui", 1, UI_BUS)] {
                assert_eq!(
                    device.play(
                        id,
                        &channel_tone(channel, period),
                        request(bus, Some(id), Route::Flat(None))
                    ),
                    OutputStatus::Ready
                );
            }
            // Let the filter settle before measuring.
            device.manager.backend_mut().stereo_energy();
            (device.manager.backend_mut().stereo_energy(), device, mixer)
        };
        let (open, _, _) = energy_with(3, None);
        let (muffled, mut device, mut mixer) = energy_with(3, Some(200.0));
        assert!(open.iter().all(|energy| *energy > 1.0), "{open:?}");
        assert!(
            muffled[0] < open[0] * 0.05,
            "the high tone on Music is cut: {muffled:?} of {open:?}"
        );
        assert!(
            (muffled[1] / open[1] - 1.0).abs() < 0.02,
            "UI is untouched: {muffled:?} of {open:?}"
        );
        // A tone below the cutoff passes.
        let (low_open, _, _) = energy_with(80, None);
        let (low_muffled, _, _) = energy_with(80, Some(200.0));
        assert!(
            low_muffled[0] > low_open[0] * 0.6,
            "{low_muffled:?} of {low_open:?}"
        );

        // Clearing the cutoff while playing brings the high tone back, and
        // setting one while playing takes it away again.
        let set =
            |device: &mut Device<RecordingBackend>, mixer: &mut Arc<AudioMixerState>, cutoff| {
                Arc::make_mut(mixer)
                    .settings
                    .buses
                    .iter_mut()
                    .find(|bus| bus.id == MUSIC_BUS)
                    .unwrap()
                    .low_pass_hz = cutoff;
                device.set_mixer(mixer, false, false);
                device.manager.backend_mut().stereo_energy();
                device.manager.backend_mut().stereo_energy()
            };
        let restored = set(&mut device, &mut mixer, None);
        assert!(
            (restored[0] / open[0] - 1.0).abs() < 0.1,
            "{restored:?} of {open:?}"
        );
        let again = set(&mut device, &mut mixer, Some(200.0));
        assert!(again[0] < open[0] * 0.05, "{again:?} of {open:?}");
    }

    #[test]
    fn recording_buses_fade_on_their_own_and_master_scales_ui() {
        let mut device = Device::<RecordingBackend>::recording().unwrap();
        assert_eq!(
            device.play(
                "music",
                &channel_tone(0, 40),
                request(MUSIC_BUS, Some("music"), Route::Flat(None))
            ),
            OutputStatus::Ready
        );
        assert_eq!(
            device.play(
                "ui",
                &channel_tone(1, 20),
                request(UI_BUS, Some("ui"), Route::Flat(None))
            ),
            OutputStatus::Ready
        );
        let baseline = device.manager.backend_mut().stereo_energy();
        assert!(baseline.iter().all(|energy| *energy > 1.));
        let mut mixer = Arc::new(AudioMixerState::default());
        Arc::make_mut(&mut mixer).settings.buses[1].volume = 0.5;
        device.set_mixer(&mixer, false, false);
        let mut transition = [0.0; 960];
        device.manager.backend_mut().record(&mut transition);
        let early = energy(&transition[..160]);
        let late = energy(&transition[800..]);
        assert!(early[0] > late[0] * 2.0, "early {early:?}, late {late:?}");
        assert!((early[1] - late[1]).abs() < 0.01, "{early:?} vs {late:?}");
        let half_music = device.manager.backend_mut().stereo_energy();
        assert!((half_music[0] / baseline[0] - 0.25).abs() < 0.02);
        assert!((half_music[1] / baseline[1] - 1.0).abs() < 0.02);

        Arc::make_mut(&mut mixer).settings.buses[0].volume = 0.5;
        device.set_mixer(&mixer, false, false);
        let half_master = device.manager.backend_mut().stereo_energy();
        for (scaled, original) in half_master.into_iter().zip(half_music) {
            assert!((scaled / original - 0.25).abs() < 0.02);
        }
    }

    #[test]
    fn recording_pause_freezes_master_direct_and_allows_only_live_ui() {
        let mut device = Device::<RecordingBackend>::recording().unwrap();
        let mut mixer = Arc::new(AudioMixerState::default());
        assert_eq!(
            device.play(
                "direct",
                &channel_tone(0, 40),
                request("deleted", Some("direct"), Route::Flat(None))
            ),
            OutputStatus::Ready
        );
        assert_eq!(device.voices[0].request.bus, MASTER_BUS);
        assert!(device.manager.backend_mut().stereo_energy()[0] > 1.0);
        device.set_mixer(&mixer, false, true);
        assert_eq!(
            device.play(
                "click",
                &channel_tone(1, 20),
                request(UI_BUS, None, Route::Flat(None))
            ),
            OutputStatus::Ready
        );
        let energy = device.manager.backend_mut().stereo_energy();
        assert_eq!(energy[0], 0.0);
        assert!(energy[1] > 1.0);
        let position = device.source("direct").unwrap().dry.position();
        device.manager.backend_mut().stereo_energy();
        assert_eq!(device.source("direct").unwrap().dry.position(), position);

        device.set_mixer(&mixer, true, true);
        assert_eq!(device.manager.backend_mut().stereo_energy(), [0.; 2]);
        Arc::make_mut(&mut mixer).paused = true;
        device.set_mixer(&mixer, false, false);
        let energy = device.manager.backend_mut().stereo_energy();
        assert_eq!(energy[0], 0.0);
        assert!(energy[1] > 1.0);
        Arc::make_mut(&mut mixer).paused = false;
        device.set_mixer(&mixer, false, false);
        assert!(device.manager.backend_mut().stereo_energy()[0] > 1.0);
        device.manager.backend_mut().stereo_energy();
        assert!(device.source("direct").unwrap().dry.position() > position);

        device.pause_source("direct");
        device.manager.backend_mut().stereo_energy();
        device.set_mixer(&mixer, true, false);
        device.manager.backend_mut().stereo_energy();
        device.set_mixer(&mixer, false, false);
        assert_eq!(device.manager.backend_mut().stereo_energy()[0], 0.0);
        assert!(device.resume_source("direct"));
        assert!(device.manager.backend_mut().stereo_energy()[0] > 1.0);
    }

    #[test]
    fn paused_output_defers_managed_non_ui_and_drops_blocked_one_shots() {
        use super::super::Output;
        use rot_scene::component_audio::SourceAction;
        let mut output = Output {
            frame: Some(Arc::new(AudioFrame {
                listener: None,
                zones: Vec::new(),
                emitters: [("music", MUSIC_BUS), ("ui", UI_BUS)]
                    .into_iter()
                    .map(|(id, bus)| {
                        (
                            id.into(),
                            Emitter {
                                position: [0.; 3],
                                source: Arc::new(AudioSource {
                                    clip: Some("unloaded".into()),
                                    bus: bus.into(),
                                    ..AudioSource::default()
                                }),
                            },
                        )
                    })
                    .collect(),
            })),
            ..Default::default()
        };
        let mut mixer = Arc::new(AudioMixerState::default());
        output.set_mixer(&mixer, true);
        output.command("music", SourceAction::OneShot(1.0));
        assert_eq!(output.status(), OutputStatus::Idle);
        output.command("music", SourceAction::Play);
        output.command("ui", SourceAction::OneShot(1.0));
        assert_eq!(output.status(), OutputStatus::MissingAsset);
        assert_eq!(
            output
                .pending_plays
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["music"]
        );
        output.pause(true);
        output.command("ui", SourceAction::Play);
        assert!(output.pending_plays.contains_key("ui"));
        output.pause(false);
        assert!(!output.pending_plays.contains_key("ui"));
        assert!(output.pending_plays.contains_key("music"));
        output.set_mixer(&mixer, false);
        assert!(output.pending_plays.is_empty());

        Arc::make_mut(&mut mixer)
            .settings
            .buses
            .retain(|bus| bus.id != UI_BUS);
        output.set_mixer(&mixer, true);
        assert!(
            output.bus_paused(UI_BUS),
            "removed UI must route to paused Master"
        );
    }

    #[test]
    #[cfg(target_os = "linux")]
    #[ignore = "release process memory probe with a three-minute stereo fixture"]
    fn three_minute_stream_starts_under_eight_mib() {
        use std::{fs, io::Write, path::Path, process::Command, thread, time::Instant};
        const FIXTURE_ROOT: &str = "ROT_TEST_STREAM_FIXTURE_ROOT";
        if let Some(root) = std::env::var_os(FIXTURE_ROOT) {
            let peak_kib = || {
                fs::read_to_string("/proc/self/status")
                    .unwrap()
                    .lines()
                    .find_map(|line| line.strip_prefix("VmHWM:"))
                    .unwrap()
                    .split_whitespace()
                    .next()
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()
            };
            let start_kib = peak_kib();
            let start = Instant::now();
            let stream =
                SoundStream::packaged(Path::new(&root), Path::new("long.wav"), "long.wav").unwrap();
            let load_time = start.elapsed();
            let sound = ResolvedSound::Streaming(stream);
            assert_eq!(sound.duration_seconds(), 180.0);
            let mut device = Device::<RecordingBackend>::recording().unwrap();
            let mut play = |id| {
                let start = Instant::now();
                assert_eq!(
                    device.play(
                        id,
                        &sound,
                        VoiceRequest {
                            managed: None,
                            bus: rot_scene::audio_mixer::SFX_BUS.into(),
                            route: Route::Flat(None),
                            values: Values {
                                volume: 1.0,
                                pitch: 1.0,
                                looping: true
                            },
                            variation: Variation::NONE,
                            silent: false,
                            start_position: 0.0,
                            at: None,
                            follows: false,
                        }
                    ),
                    OutputStatus::Ready
                );
                start.elapsed()
            };
            let first = play("long");
            let second = play("long-again");
            eprintln!("180 s WAV verification: {load_time:?}; first trigger: {first:?}; second trigger: {second:?}");
            let deadline = Instant::now() + Duration::from_secs(2);
            loop {
                let energy = device.manager.backend_mut().stereo_energy();
                if energy.iter().all(|value| *value > 0.01) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "recording backend never received PCM"
                );
                thread::sleep(Duration::from_millis(2));
            }
            let increase = peak_kib().saturating_sub(start_kib);
            eprintln!("stream startup VmHWM increase: {increase} KiB");
            assert!(increase < 8192, "stream startup exceeded the 8 MiB budget");
            return;
        }
        let staging = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        fs::create_dir_all(&staging).unwrap();
        let directory = tempfile::tempdir_in(staging).unwrap();
        let root = directory.path().canonicalize().unwrap();
        let mut file = fs::File::create(root.join("long.wav")).unwrap();
        let data_bytes = 48_000_u32 * 180 * 4;
        file.write_all(b"RIFF").unwrap();
        file.write_all(&(data_bytes + 36).to_le_bytes()).unwrap();
        file.write_all(b"WAVEfmt \x10\0\0\0\x01\0\x02\0\x80\xbb\0\0\0\xee\x02\0\x04\0\x10\0data")
            .unwrap();
        file.write_all(&data_bytes.to_le_bytes()).unwrap();
        let pcm = [0, 16, 0, 16].repeat(48_000);
        for _ in 0..180 {
            file.write_all(&pcm).unwrap();
        }
        drop(file);
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "audio::mixer::tests::three_minute_stream_starts_under_eight_mib",
                "--ignored",
                "--nocapture",
            ])
            .env(FIXTURE_ROOT, root)
            .output()
            .unwrap();
        eprint!("{}", String::from_utf8_lossy(&child.stderr));
        assert!(
            child.status.success(),
            "{}",
            String::from_utf8_lossy(&child.stdout)
        );
    }

    #[test]
    fn recording_backend_pan_and_falloff_follow_render_poses() {
        let mut device = Device::<RecordingBackend>::recording().unwrap();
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
                zones: Vec::new(),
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
                    bus: rot_scene::audio_mixer::SFX_BUS.into(),
                    route: Route::Source("music".into()),
                    values: Values {
                        volume: 1.0,
                        pitch: 1.0,
                        looping: true
                    },
                    variation: Variation::NONE,
                    silent: false,
                    start_position: 0.0,
                    at: None,
                    follows: false,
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
        let mut mixer = Arc::new(AudioMixerState::default());
        Arc::make_mut(&mut mixer).settings.buses[2].volume = 0.5;
        device.set_mixer(&mixer, false, false);
        let audio = device.manager.backend_mut().stereo_energy();
        assert!((audio[1] / right_far - 0.25).abs() < 0.03);
        assert!(device.buses.contains_key(SFX_BUS));

        let mut mixed = frame([8.0, 0.0, -2.0]);
        let emitter = Arc::make_mut(&mut mixed).emitters.get_mut("music").unwrap();
        Arc::make_mut(&mut emitter.source).spatial_blend = 0.5;
        device.frame(Some(&mixed), Some(pose));
        assert!(device.manager.backend_mut().stereo_energy()[0] > 0.01);
        Arc::make_mut(&mut mixer).settings.buses[2].volume = 0.0;
        device.set_mixer(&mixer, false, false);
        assert_eq!(device.manager.backend_mut().stereo_energy(), [0.0; 2]);
    }

    #[test]
    fn voice_handoff_at_capacity_steals_the_quietest_eligible_voice() {
        let mut device = Device::<RecordingBackend>::recording().unwrap();
        let clip = clip();
        let play = |device: &mut Device<RecordingBackend>, name: &str, volume, looping| {
            device.play(
                "clip",
                &clip,
                VoiceRequest {
                    managed: Some(name.into()),
                    bus: rot_scene::audio_mixer::SFX_BUS.into(),
                    route: Route::Flat(None),
                    values: Values {
                        volume,
                        pitch: 1.0,
                        looping,
                    },
                    variation: Variation::NONE,
                    silent: false,
                    start_position: 0.0,
                    at: None,
                    follows: false,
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

    mod fades;

    mod bus_fades;

    mod zones;

    mod mute;

    mod meter;

    mod start;

    mod effects;

    mod snapshots;

    mod duck;

    mod carry;

    mod language;

    mod motion;
    mod occlusion;
}

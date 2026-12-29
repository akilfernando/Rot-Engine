use super::{beat::Line, PlaybackGuard};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use kira::backend::{Backend, Renderer};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub(super) struct OutputStream {
    device: cpal::Device,
    config: cpal::StreamConfig,
    format: cpal::SampleFormat,
    pub(super) failed: Arc<AtomicBool>,
    guard: Option<PlaybackGuard>,
    line: Arc<Line>,
    stream: Option<cpal::Stream>,
}

impl Backend for OutputStream {
    type Settings = (Option<PlaybackGuard>, Arc<Line>);
    type Error = String;

    fn setup((guard, line): Self::Settings, _: usize) -> Result<(Self, u32), String> {
        let device = rot_support::platform::audio::requested_output()?
            .or_else(|| cpal::default_host().default_output_device())
            .ok_or("no audio output device")?;
        let supported = device
            .default_output_config()
            .map_err(|error| error.to_string())?;
        let mut config = supported.config();
        let rate = config.sample_rate;
        if let cpal::SupportedBufferSize::Range { min, max } = *supported.buffer_size() {
            config.buffer_size = cpal::BufferSize::Fixed((rate / 100).clamp(min, max));
        }
        if config.channels == 0 || rate == 0 {
            return Err("invalid audio output format".into());
        }
        Ok((
            Self {
                device,
                config,
                format: supported.sample_format(),
                failed: Arc::default(),
                guard,
                line,
                stream: None,
            },
            rate,
        ))
    }

    fn start(&mut self, renderer: Renderer) -> Result<(), String> {
        use cpal::SampleFormat::*;
        let stream = match self.format {
            F32 => self.stream::<f32>(renderer),
            F64 => self.stream::<f64>(renderer),
            I8 => self.stream::<i8>(renderer),
            I16 => self.stream::<i16>(renderer),
            I24 => self.stream::<cpal::I24>(renderer),
            I32 => self.stream::<i32>(renderer),
            I64 => self.stream::<i64>(renderer),
            U8 => self.stream::<u8>(renderer),
            U16 => self.stream::<u16>(renderer),
            U24 => self.stream::<cpal::U24>(renderer),
            U32 => self.stream::<u32>(renderer),
            U64 => self.stream::<u64>(renderer),
            _ => {
                return Err(format!(
                    "Unsupported audio device sample format {:?}",
                    self.format
                ))
            }
        }?;
        stream.play().map_err(|error| error.to_string())?;
        self.stream = Some(stream);
        Ok(())
    }
}

impl OutputStream {
    fn stream<T: cpal::SizedSample + cpal::FromSample<f32>>(
        &mut self,
        mut renderer: Renderer,
    ) -> Result<cpal::Stream, String> {
        let channels = usize::from(self.config.channels);
        let mixed_channels = channels.min(2);
        let mut scratch = [0.0; 2048];
        let failed = self.failed.clone();
        let guard = self.guard.take();
        let line = Arc::clone(&self.line);
        self.device
            .build_output_stream(
                self.config,
                move |samples: &mut [T], _| {
                    if guard.as_ref().is_some_and(|guard| !guard()) {
                        samples.fill(T::EQUILIBRIUM);
                        return;
                    }
                    line.read(|| renderer.on_start_processing());
                    let samples_per_chunk = scratch.len() / mixed_channels * channels;
                    for chunk in samples.chunks_mut(samples_per_chunk) {
                        let mixed = &mut scratch[..chunk.len() / channels * mixed_channels];
                        renderer.process(mixed, mixed_channels as u16);
                        for (out, input) in
                            chunk.chunks_mut(channels).zip(mixed.chunks(mixed_channels))
                        {
                            for (channel, sample) in out.iter_mut().zip(input) {
                                *channel = T::from_sample(*sample);
                            }
                            out[mixed_channels..].fill(T::EQUILIBRIUM);
                        }
                    }
                },
                move |error| {
                    if !failed.swap(true, Ordering::AcqRel) {
                        log::error!(target: "rot_audio", "Audio output disconnected: {error}");
                    }
                },
                None,
            )
            .map_err(|error| error.to_string())
    }
}

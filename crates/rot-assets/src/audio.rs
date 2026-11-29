//! Bounded audio decoding shared by the asset catalog and packaged runtime.
use super::{error, AssetError};
use std::{
    io::{Cursor, Read, Seek, SeekFrom},
    sync::Arc,
};

pub const MAX_SOUND_SOURCE_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_SOUND_RESOLVED_BYTES: usize = 512 * 1024 * 1024;
pub const MAX_SOUND_SECONDS: u32 = 600;
pub(super) const SOUND_CACHE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq)]
pub struct AudioClip {
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved stereo frames, with mono duplicated into both channels.
    pub frames: Arc<[[f32; 2]]>,
}

/// Validated source metadata, independent of decoded sample storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SoundMetadata {
    pub sample_rate: u32,
    pub channels: u16,
    pub frame_count: usize,
}

impl SoundMetadata {
    pub fn duration_seconds(self) -> f64 {
        self.frame_count as f64 / f64::from(self.sample_rate)
    }
}

impl AudioClip {
    pub fn duration_seconds(&self) -> f64 {
        self.frames.len() as f64 / f64::from(self.sample_rate)
    }

    pub fn payload_bytes(&self) -> usize {
        std::mem::size_of_val(self.frames.as_ref())
    }
}

/// Return the supported extension used to name an exported audio resource.
pub fn sound_extension(path: &str) -> Option<&str> {
    let (_, extension) = path.rsplit_once('.')?;
    matches!(extension, "wav" | "ogg" | "mp3" | "flac").then_some(extension)
}

/// Decode an audio resource and validate its declared file type.
pub fn decode_sound_source(path: &str, bytes: &[u8]) -> Result<AudioClip, AssetError> {
    let matches_format = match sound_extension(path) {
        Some("wav") => return decode_wav(bytes),
        Some("ogg") => bytes.starts_with(b"OggS"),
        Some("flac") => bytes.starts_with(b"fLaC"),
        Some("mp3") => {
            bytes.starts_with(b"ID3")
                || bytes.first() == Some(&0xff) && bytes.get(1).is_some_and(|b| b & 0xe0 == 0xe0)
        }
        _ => false,
    };
    if !matches_format {
        return Err(error("Audio file contents do not match the extension"));
    }
    decode_sound(bytes)
}

/// Decode accepted encoded sound bytes from an import, cache or build.
pub fn decode_sound(bytes: &[u8]) -> Result<AudioClip, AssetError> {
    if bytes.starts_with(b"RIFF") {
        return decode_wav(bytes);
    }
    let mut frames = Vec::new();
    let metadata = read_compressed(Cursor::new(bytes), |samples, channels| {
        frames.extend(
            samples
                .chunks_exact(channels)
                .map(|frame| [frame[0], frame[channels - 1]]),
        );
    })?;
    Ok(AudioClip {
        sample_rate: metadata.sample_rate,
        channels: metadata.channels,
        frames: frames.into(),
    })
}

/// Validate audio from a seekable source without retaining the decoded frames.
pub fn inspect_sound(
    mut source: impl symphonia::core::io::MediaSource,
) -> Result<SoundMetadata, AssetError> {
    let mut header = [0; 4];
    let is_wave = source.read_exact(&mut header).is_ok() && header == *b"RIFF";
    source.seek(SeekFrom::Start(0))?;
    if is_wave {
        let size = source.seek(SeekFrom::End(0))?;
        source.seek(SeekFrom::Start(0))?;
        return wav_metadata(&mut source, size);
    }
    read_compressed(source, |_, _| {})
}

fn read_compressed(
    source: impl symphonia::core::io::MediaSource,
    mut accept: impl FnMut(&[f32], usize),
) -> Result<SoundMetadata, AssetError> {
    if source
        .byte_len()
        .is_some_and(|size| size > MAX_SOUND_SOURCE_BYTES as u64)
    {
        return Err(error("Sound source exceeds MAX_SOUND_SOURCE_BYTES"));
    }
    use symphonia::core::{codecs::CodecParameters, formats::TrackType, io::MediaSourceStream};
    let invalid =
        |source: symphonia::core::errors::Error| error(format!("Invalid audio: {source}"));
    let source = MediaSourceStream::new(Box::new(source), Default::default());
    let mut reader = symphonia::default::get_probe()
        .probe(
            &Default::default(),
            source,
            Default::default(),
            Default::default(),
        )
        .map_err(invalid)?;
    let track = reader
        .default_track(TrackType::Audio)
        .ok_or_else(|| error("Missing audio track"))?;
    let Some(CodecParameters::Audio(params)) = &track.codec_params else {
        return Err(error("Missing audio codec parameters"));
    };
    let track_id = track.id;
    let rate = params
        .sample_rate
        .filter(|rate| (8_000..=48_000).contains(rate))
        .ok_or_else(|| error("Audio requires a sample rate of 8000–48000 Hz"))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &Default::default())
        .map_err(invalid)?;
    let mut source_channels = None;
    let mut frame_count = 0;
    let mut samples = Vec::<f32>::new();
    while let Some(packet) = reader.next_packet().map_err(invalid)? {
        if packet.track_id != track_id {
            continue;
        }
        let buffer = decoder.decode(&packet).map_err(invalid)?;
        let channels = buffer.spec().channels().count();
        if !matches!(channels, 1 | 2) || buffer.spec().rate() != rate {
            return Err(error(
                "Audio requires a fixed sample rate and mono or stereo channels",
            ));
        }
        if source_channels
            .replace(channels)
            .is_some_and(|previous| previous != channels)
        {
            return Err(error("Audio channel count changed during decoding"));
        }
        samples.clear();
        buffer.copy_to_vec_interleaved(&mut samples);
        frame_count += samples.len() / channels;
        if frame_count > (rate * MAX_SOUND_SECONDS) as usize {
            return Err(error("Audio duration exceeds MAX_SOUND_SECONDS"));
        }
        accept(&samples, channels);
    }
    if frame_count == 0 {
        return Err(error("Missing decoded audio samples"));
    }
    Ok(SoundMetadata {
        sample_rate: rate,
        channels: source_channels.unwrap_or(1) as u16,
        frame_count,
    })
}

/// Decode a short uncompressed, signed 16-bit mono or stereo PCM WAV.
pub fn decode_wav(bytes: &[u8]) -> Result<AudioClip, AssetError> {
    let mut reader = Cursor::new(bytes);
    let metadata = wav_metadata(&mut reader, bytes.len() as u64)?;
    let mut samples = hound::WavReader::new(reader)
        .map_err(wav_error)?
        .into_samples::<i16>();
    let mut next = || {
        samples
            .next()
            .ok_or_else(|| error("WAV PCM data is truncated"))?
            .map(|sample| f32::from(sample) / 32768.)
            .map_err(wav_error)
    };
    let mut frames = Vec::with_capacity(metadata.frame_count);
    for _ in 0..metadata.frame_count {
        let left = next()?;
        let right = if metadata.channels == 2 {
            next()?
        } else {
            left
        };
        frames.push([left, right]);
    }
    Ok(AudioClip {
        sample_rate: metadata.sample_rate,
        channels: metadata.channels,
        frames: frames.into(),
    })
}

fn wav_metadata(reader: &mut (impl Read + Seek), size: u64) -> Result<SoundMetadata, AssetError> {
    if size > MAX_SOUND_SOURCE_BYTES as u64 {
        return Err(error("WAV source exceeds 128 MiB (MAX_SOUND_SOURCE_BYTES)"));
    }
    let mut header = [0; 8];
    reader
        .read_exact(&mut header)
        .map_err(|_| error("Truncated WAV header"))?;
    let declared_size = u32::from_le_bytes(header[4..].try_into().expect("4-byte RIFF size"));
    if u64::from(declared_size) + 8 != size {
        return Err(error("WAV RIFF length does not match the file"));
    }
    reader.seek(SeekFrom::Start(0))?;
    let wav = hound::WavReader::new(&mut *reader).map_err(wav_error)?;
    let spec = wav.spec();
    if !matches!(spec.channels, 1 | 2)
        || !(8_000..=48_000).contains(&spec.sample_rate)
        || spec.bits_per_sample != 16
        || spec.sample_format != hound::SampleFormat::Int
    {
        return Err(error("WAV requires mono or stereo PCM16 at 8000–48000 Hz"));
    }
    let duration = wav.duration();
    if duration == 0 || duration > spec.sample_rate * MAX_SOUND_SECONDS {
        return Err(error(
            "WAV requires at least one frame and a duration of at most 600 seconds (MAX_SOUND_SECONDS)",
        ));
    }
    let data_start = wav.into_inner().stream_position()?;
    let expected_bytes = u64::from(duration) * u64::from(spec.channels) * 2;
    if data_start + expected_bytes > size {
        return Err(error("WAV PCM data is truncated"));
    }
    reader.seek(SeekFrom::Start(0))?;
    Ok(SoundMetadata {
        sample_rate: spec.sample_rate,
        channels: spec.channels,
        frame_count: duration as usize,
    })
}

fn wav_error(source: hound::Error) -> AssetError {
    error(format!("invalid WAV: {source}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AssetKind, AssetStatus, AssetStore, ResourcePin};
    use std::{collections::BTreeMap, fs};

    fn wav(channels: u16, sample_rate: u32, samples: impl IntoIterator<Item = i16>) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut writer = hound::WavWriter::new(
            Cursor::new(&mut bytes),
            hound::WavSpec {
                channels,
                sample_rate,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for sample in samples {
            writer.write_sample(sample).unwrap();
        }
        writer.finalize().unwrap();
        bytes
    }

    #[test]
    fn bounded_pcm16_wav_decodes_shared_frames_and_refuses_malformed_input() {
        let mono = wav(1, 48_000, [0, i16::MIN]);
        assert_eq!(
            decode_wav(&mono).unwrap().frames.as_ref(),
            [[0.; 2], [-1.; 2]]
        );
        assert_eq!(
            decode_wav(&wav(2, 8_000, [16_384, -16_384]))
                .unwrap()
                .frames
                .as_ref(),
            [[0.5, -0.5]]
        );
        assert!(decode_wav(&wav(1, 8_000, [])).is_err());
        assert!(decode_wav(&wav(1, 96_000, [0])).is_err());
        assert!(decode_wav(&wav(3, 16_000, [0; 3])).is_err());
        let too_long = decode_wav(&wav(
            1,
            8_000,
            std::iter::repeat_n(0, 8_000 * MAX_SOUND_SECONDS as usize + 1),
        ))
        .unwrap_err();
        assert!(too_long.to_string().contains("MAX_SOUND_SECONDS"));
        let mut truncated = mono.clone();
        truncated.truncate(truncated.len() - 2);
        let length = (truncated.len() as u32 - 8).to_le_bytes();
        truncated[4..8].copy_from_slice(&length);
        assert!(decode_wav(&truncated)
            .unwrap_err()
            .to_string()
            .contains("truncated"));
        assert!(decode_wav(&vec![0; MAX_SOUND_SOURCE_BYTES + 1]).is_err());
    }

    #[test]
    fn compressed_sounds_import_and_reopen() {
        let project = tempfile::tempdir().unwrap();
        let mut store = AssetStore::open(project.path()).unwrap();
        let fixtures: [(&str, &[u8]); 3] = [
            ("ogg", include_bytes!("../tests/fixtures/audio/tone.ogg")),
            ("mp3", include_bytes!("../tests/fixtures/audio/tone.mp3")),
            ("flac", include_bytes!("../tests/fixtures/audio/tone.flac")),
        ];
        for (format, bytes) in fixtures {
            assert!(bytes.len() < 100 * 1024);
            let source = format!("tone.{format}");
            fs::write(project.path().join(&source), bytes).unwrap();
            assert_eq!(
                store.import(format, &source).unwrap().kind,
                AssetKind::Sound
            );
        }
        let store = AssetStore::open(project.path()).unwrap();
        for (format, _) in fixtures {
            let clip = store.sound(format).unwrap();
            assert_eq!(clip.sample_rate, 44_100);
            assert_eq!(clip.channels, 1);
            assert!((0.23..0.32).contains(&clip.duration_seconds()), "{format}");
            assert!(clip.frames.iter().any(|frame| frame[0].abs() > 0.05));
        }
    }

    #[test]
    fn seekable_metadata_matches_decoding() {
        let wave = wav(2, 8_000, [1, -1, 2, -2]);
        for bytes in [
            wave.as_slice(),
            include_bytes!("../tests/fixtures/audio/tone.ogg"),
            include_bytes!("../tests/fixtures/audio/tone.mp3"),
            include_bytes!("../tests/fixtures/audio/tone.flac"),
        ] {
            let file = tempfile::NamedTempFile::new().unwrap();
            fs::write(file.path(), bytes).unwrap();
            let metadata = inspect_sound(fs::File::open(file.path()).unwrap()).unwrap();
            let clip = decode_sound(bytes).unwrap();
            assert_eq!(metadata.frame_count, clip.frames.len());
            assert_eq!(metadata.sample_rate, clip.sample_rate);
            assert_eq!(metadata.channels, clip.channels);
        }
    }

    #[test]
    fn a_three_minute_wav_decodes() {
        let clip = decode_wav(&wav(1, 8_000, std::iter::repeat_n(0, 8_000 * 180))).unwrap();
        assert_eq!(clip.frames.len(), 8_000 * 180);
        assert_eq!(clip.duration_seconds(), 180.0);

        // The same file goes through the project importer (2.88 MB, above the
        // old 2 MiB source limit).
        let project = tempfile::tempdir().unwrap();
        fs::write(
            project.path().join("long.wav"),
            wav(1, 8_000, std::iter::repeat_n(0, 8_000 * 180)),
        )
        .unwrap();
        let mut store = AssetStore::open(project.path()).unwrap();
        let info = store.import("long", "long.wav").unwrap();
        assert_eq!(info.kind, AssetKind::Sound);
        assert_eq!(store.sound_snapshots()["long"].duration_seconds(), 180.0);
    }

    #[test]
    fn wav_catalog_refresh_preserves_last_good_and_pins_match_exact_source() {
        let project = tempfile::tempdir().unwrap();
        let source = project.path().join("cue.wav");
        let first = wav(1, 16_000, [16_384]);
        fs::write(&source, &first).unwrap();
        let mut store = AssetStore::open(project.path()).unwrap();
        let info = store.import("cue", "cue.wav").unwrap();
        assert_eq!(info.kind, AssetKind::Sound);
        assert_eq!(store.revision(), 1);
        let registry_path = project.path().join(".rot-assets.json");
        let registry = fs::read(&registry_path).unwrap();
        let mut fields: serde_json::Value = serde_json::from_slice(&registry).unwrap();
        assert_eq!(fields["version"], 6);
        let accepted = store.sound_snapshots()["cue"].clone();
        let ids = ["cue".into()].into();
        let snapshot = store.export_snapshot(&ids).unwrap();
        let pin = crate::resource_identity(&BTreeMap::from([(
            "cue".into(),
            ResourcePin::sound(&first),
        )]));
        assert_eq!(snapshot.resource_identity().unwrap(), pin);
        fs::write(&source, b"not a wave").unwrap();
        assert!(store.refresh("cue").is_err());
        assert_eq!(store.revision(), 1);
        assert!(Arc::ptr_eq(&accepted, &store.sound_snapshots()["cue"]));
        assert!(snapshot.read_sources().is_err());
        drop(store);

        let mut reopened = AssetStore::open(project.path()).unwrap();
        assert_eq!(reopened.inspect()[0].status, AssetStatus::Invalid);
        assert_eq!(reopened.sound("cue").unwrap(), accepted.as_ref());
        assert_eq!(fs::read(&registry_path).unwrap(), registry);
        let replacement = wav(2, 8_000, [8192, -8192]);
        fs::write(&source, &replacement).unwrap();
        assert!(reopened.refresh_at(0, "cue").is_err());
        reopened.refresh("cue").unwrap();
        assert_eq!(reopened.revision(), 2);
        assert_eq!(
            reopened.sound("cue").unwrap().frames.as_ref(),
            [[0.25, -0.25]]
        );
        assert_ne!(
            reopened
                .export_snapshot(&ids)
                .unwrap()
                .resource_identity()
                .unwrap(),
            pin
        );

        fields["version"] = 5.into();
        fs::write(&registry_path, serde_json::to_vec(&fields).unwrap()).unwrap();
        assert!(AssetStore::open(project.path())
            .unwrap_err()
            .to_string()
            .contains("sound assets require asset catalog version 6"));
    }
}

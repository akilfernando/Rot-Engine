//! Build-only FLAC cooking. Decode and encode one block at a time.
use super::{
    audio::{copy_sound_source, SoundDecoder},
    cook_cache::{Artifact, CookCache},
    error, AssetError, ResourcePin, SoundEncoding, SoundMetadata, MAX_SOUND_SOURCE_BYTES,
};
use flacenc::{
    bitsink::ByteSink,
    component::{BitRepr, Stream},
    error::Verify,
    source::{Fill, FrameBuf},
};
use sha2::{Digest, Sha256};
use std::{fs::File, io::Seek};

pub const EXTENSION: &str = "flac";
const BLOCK_FRAMES: usize = 4096;
const HEADER_BYTES: usize = 42;

/// Bridges the raw project source identity and the actual encoded package bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CookedSoundPin {
    pub source_sha256: [u8; 32],
    pub encoded_sha256: [u8; 32],
    pub encoding: SoundEncoding,
    pub metadata: SoundMetadata,
}

impl CookedSoundPin {
    pub fn source_pin(self) -> ResourcePin {
        ResourcePin::sound_from_hash(self.source_sha256)
    }

    pub fn validate(self) -> bool {
        let SoundMetadata {
            sample_rate,
            channels,
            frame_count,
        } = self.metadata;
        self.encoding.precision().is_some()
            && matches!(channels, 1 | 2)
            && (8_000..=48_000).contains(&sample_rate)
            && (1..=sample_rate as usize * crate::MAX_SOUND_SECONDS as usize).contains(&frame_count)
    }

    pub fn matches_header(self, bytes: &[u8]) -> bool {
        let Some(bits) = self.encoding.precision() else {
            return false;
        };
        let Some(fields) = bytes.get(18..26).and_then(|bytes| bytes.try_into().ok()) else {
            return false;
        };
        let fields = u64::from_be_bytes(fields);
        bytes.starts_with(b"fLaC")
            && bytes[4] & 0x7f == 0
            && bytes[5..8] == [0, 0, 34]
            && fields >> 44 == u64::from(self.metadata.sample_rate)
            && ((fields >> 41) & 7) + 1 == u64::from(self.metadata.channels)
            && ((fields >> 36) & 31) + 1 == u64::from(bits)
            && fields & ((1 << 36) - 1) == self.metadata.frame_count as u64
    }
}

pub(super) fn cook(
    cache: &CookCache<'_>,
    mut file: File,
    raw: ResourcePin,
    metadata: SoundMetadata,
    encoding: SoundEncoding,
) -> Result<(Vec<u8>, CookedSoundPin), AssetError> {
    let bits = encoding
        .precision()
        .ok_or_else(|| error("Missing FLAC precision"))?;
    let mut key = Sha256::new();
    key.update(b"rot-flacenc-0.5.1-block4096-v1");
    key.update(raw.source_sha256());
    key.update([bits]);
    key.update(metadata.sample_rate.to_le_bytes());
    key.update(metadata.channels.to_le_bytes());
    key.update((metadata.frame_count as u64).to_le_bytes());
    let key = key.finalize().into();

    let pin = |bytes: &[u8]| CookedSoundPin {
        source_sha256: raw.source_sha256(),
        encoded_sha256: Sha256::digest(bytes).into(),
        encoding,
        metadata,
    };
    if let Some(bytes) = cache.read(Artifact::Audio, key, MAX_SOUND_SOURCE_BYTES) {
        let pin = pin(&bytes);
        if pin.matches_header(&bytes) {
            return Ok((bytes, pin));
        }
    }

    // An independently owned copy keeps the bytes fed to the encoder pinned
    // even if the live source changes after its initial verification.
    let mut input = tempfile::tempfile()?;
    if copy_sound_source(&mut file, &mut input)? != raw.source_sha256() {
        return Err(error("Sound source changed during cooking"));
    }
    input.rewind()?;
    let bytes = encode(SoundDecoder::new(input, metadata)?, bits)?;
    let pin = pin(&bytes);
    if !pin.matches_header(&bytes) {
        return Err(error("FLAC metadata differs from the accepted sound"));
    }
    cache.write(Artifact::Audio, key, &bytes);
    Ok((bytes, pin))
}

fn encode(mut decoder: SoundDecoder, bits: u8) -> Result<Vec<u8>, AssetError> {
    let metadata = decoder.metadata();
    let channels = usize::from(metadata.channels);
    let scale = (1u32 << (bits - 1)) as f32;
    let config = flacenc::config::Encoder::default()
        .into_verified()
        .map_err(flac_error)?;
    let mut stream = Stream::new(metadata.sample_rate as usize, channels, usize::from(bits))
        .map_err(flac_error)?;
    let mut frame_buf = FrameBuf::with_size(channels, BLOCK_FRAMES).map_err(flac_error)?;
    let mut samples = Vec::with_capacity(BLOCK_FRAMES * channels);
    let mut sink = ByteSink::new();
    let mut bytes = vec![0; HEADER_BYTES];
    let mut frames = 0;
    let mut blocks = 0;
    loop {
        let decoded = decoder.decode_batch()?;
        let mut empty = true;
        for frame in decoded {
            empty = false;
            frames += 1;
            if frames > metadata.frame_count {
                return Err(error("Sound duration changed during cooking"));
            }
            samples.extend(frame[..channels].iter().map(|sample| {
                (sample.clamp(-1.0, 1.0) * scale)
                    .round()
                    .clamp(-scale, scale - 1.0) as i32
            }));
            if samples.len() == BLOCK_FRAMES * channels {
                append_frame(
                    &mut bytes,
                    &mut sink,
                    &config,
                    &mut stream,
                    &mut frame_buf,
                    &samples,
                    blocks,
                )?;
                samples.clear();
                blocks += 1;
            }
        }
        if empty {
            break;
        }
    }
    if frames != metadata.frame_count || frames == 0 {
        return Err(error("Sound duration changed during cooking"));
    }
    if !samples.is_empty() {
        append_frame(
            &mut bytes,
            &mut sink,
            &config,
            &mut stream,
            &mut frame_buf,
            &samples,
            blocks,
        )?;
    }
    // The final block may be shorter than the nominal fixed block size.
    let info = stream.stream_info_mut();
    info.set_block_sizes(BLOCK_FRAMES, BLOCK_FRAMES)
        .map_err(flac_error)?;
    info.set_total_samples(frames);
    sink.clear();
    stream.write(&mut sink).map_err(flac_error)?;
    if sink.as_slice().len() != HEADER_BYTES {
        return Err(error("Unexpected FLAC header size"));
    }
    bytes[..HEADER_BYTES].copy_from_slice(sink.as_slice());
    Ok(bytes)
}

fn append_frame(
    bytes: &mut Vec<u8>,
    sink: &mut ByteSink,
    config: &flacenc::error::Verified<flacenc::config::Encoder>,
    stream: &mut Stream,
    frame_buf: &mut FrameBuf,
    samples: &[i32],
    index: usize,
) -> Result<(), AssetError> {
    frame_buf.fill_interleaved(samples).map_err(flac_error)?;
    let frame = flacenc::encode_fixed_size_frame(config, frame_buf, index, stream.stream_info())
        .map_err(flac_error)?;
    sink.clear();
    frame.write(sink).map_err(flac_error)?;
    if sink.as_slice().len() > MAX_SOUND_SOURCE_BYTES - bytes.len() {
        return Err(error("Cooked sound exceeds MAX_SOUND_SOURCE_BYTES"));
    }
    bytes.extend_from_slice(sink.as_slice());
    stream.stream_info_mut().update_frame_info(&frame);
    Ok(())
}

fn flac_error(failure: impl std::fmt::Debug) -> AssetError {
    error(format!("FLAC encoding failed: {failure:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        decode_sound, AssetMutation, AssetStore, ExportPayload, SoundImportSettings, SoundLoadType,
    };
    use std::{
        collections::{BTreeMap, BTreeSet},
        fs,
    };

    fn write_wave(path: &std::path::Path, channels: u16, frames: usize) {
        let mut writer = hound::WavWriter::create(
            path,
            hound::WavSpec {
                channels,
                sample_rate: 24_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for index in 0..frames {
            let sample = if index == 0 {
                14_753
            } else {
                (index % 500) as i16 * 24 - 6_000
            };
            writer.write_sample(sample).unwrap();
            if channels == 2 {
                writer.write_sample(-sample / 2).unwrap();
            }
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn audio_cooks_are_selective_reproducible_and_pin_accepted_sources() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let music = root.join("Assets/music.wav");
        let cue = root.join("Assets/cue.wav");
        write_wave(&music, 2, 12_345);
        write_wave(&cue, 1, 1);
        for (name, sidecar) in [
            (
                "music",
                r#"{"id":"music","sound_load_type":"streaming","sound_encoding":"flac_high"}"#,
            ),
            ("cue", r#"{"id":"cue","sound_encoding":"flac_balanced"}"#),
        ] {
            fs::write(root.join(format!("Assets/{name}.wav.rotmeta")), sidecar).unwrap();
        }
        let (mut store, issues) = AssetStore::open_project(root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let ids = BTreeSet::from(["music".into(), "cue".into()]);
        let cache = CookCache(root);
        let exports = |store: &AssetStore| {
            let snapshot = store.export_snapshot(&ids)?;
            let mut result = BTreeMap::new();
            snapshot.read_verified_build_payloads(&cache, |id, resource| {
                let ExportPayload::CookedSound {
                    bytes,
                    pin,
                    streaming,
                } = resource
                else {
                    panic!("missing cooked sound")
                };
                result.insert(id.to_owned(), (bytes, pin, streaming));
                Ok(())
            })?;
            Ok::<_, AssetError>(result)
        };
        let raw = fs::read(&music).unwrap();
        let first = exports(&store).unwrap();
        let (encoded, pin, streamed) = &first["music"];
        assert!(*streamed);
        assert!(encoded.len() < raw.len() / 2);
        assert_eq!(pin.source_sha256, ResourcePin::sound(&raw).source_sha256());
        let original = decode_sound(&raw).unwrap();
        assert_eq!(decode_sound(encoded).unwrap(), original);
        let (encoded, pin, streamed) = &first["cue"];
        assert!(!*streamed);
        assert_eq!(pin.metadata.frame_count, 1);
        assert_eq!(pin.metadata.channels, 1);
        let onset = decode_sound(encoded).unwrap().frames[0];
        assert!((onset[0] - 14_753.0 / 32_768.0).abs() <= 1.0 / 2048.0);
        assert_eq!(onset[0], onset[1]);

        let cook_dir = root.join(".rot-cache/cook");
        assert_eq!(fs::read_dir(&cook_dir).unwrap().count(), 2);
        assert_eq!(exports(&store).unwrap(), first);
        fs::remove_dir_all(&cook_dir).unwrap();
        assert_eq!(exports(&store).unwrap(), first);
        let raw_sound = store.sound_snapshot("music").unwrap();
        let new_settings = SoundImportSettings {
            load_type: Some(SoundLoadType::Streaming),
            encoding: SoundEncoding::FlacEconomy,
            beat: None,
        };
        let change = store
            .request_at(
                store.revision(),
                AssetMutation::SetSoundSettings {
                    id: "music".into(),
                    settings: new_settings,
                },
            )
            .unwrap()
            .prepare();
        store.publish_project_request(change, || true).unwrap();
        assert!(std::sync::Arc::ptr_eq(
            &raw_sound,
            &store.sound_snapshot("music").unwrap()
        ));
        let changed = exports(&store).unwrap();
        assert_eq!(changed["cue"], first["cue"]);
        assert_ne!(changed["music"].0, first["music"].0);
        assert_eq!(changed["music"].1.metadata, first["music"].1.metadata);
        assert_eq!(fs::read_dir(&cook_dir).unwrap().count(), 3);
        let economy = decode_sound(&changed["music"].0).unwrap();
        assert_eq!(economy.frames.len(), original.frames.len());
        assert!((economy.frames[0][0] - original.frames[0][0]).abs() <= 1.0 / 128.0);
        assert!(economy.frames[0][0] > 0.0 && economy.frames[0][1] < 0.0);

        let invalid = b"intentionally corrupt";
        fs::write(&music, invalid).unwrap();
        assert!(store.refresh("music").is_err());
        assert_eq!(
            store.asset_info("music").unwrap().sound_settings(),
            new_settings
        );
        assert!(std::sync::Arc::ptr_eq(
            &raw_sound,
            &store.sound_snapshot("music").unwrap()
        ));
        assert!(
            exports(&store).is_err(),
            "a warm cook cannot mask a mismatched source"
        );
    }
}

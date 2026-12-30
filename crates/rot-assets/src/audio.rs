//! Bounded audio decoding shared by the asset catalog and packaged runtime.
use super::{error, AssetError, SoundBeat};
use std::{
    fs::File,
    io::{BufReader, Cursor, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const MAX_SOUND_SOURCE_BYTES: usize = 128 * 1024 * 1024;
pub const MAX_SOUND_RESOLVED_BYTES: usize = 512 * 1024 * 1024;
pub const MAX_SOUND_SECONDS: u32 = 600;
pub(super) const SOUND_CACHE_VERSION: u32 = 1;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SoundLoadType {
    DecompressOnLoad,
    Streaming,
}

/// Encoding used by Build. Preview and source import keep the accepted source.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SoundEncoding {
    #[default]
    PreserveSource,
    FlacEconomy,
    FlacBalanced,
    FlacHigh,
}

impl SoundEncoding {
    pub fn is_preserve(&self) -> bool {
        *self == Self::PreserveSource
    }

    pub fn precision(self) -> Option<u8> {
        match self {
            Self::PreserveSource => None,
            Self::FlacEconomy => Some(8),
            Self::FlacBalanced => Some(12),
            Self::FlacHigh => Some(16),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundImportSettings {
    pub load_type: Option<SoundLoadType>,
    pub encoding: SoundEncoding,
    /// Tempo, beats in a bar and first beat; nothing in the audio changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat: Option<SoundBeat>,
}

impl SoundImportSettings {
    /// Whether both give the same audio, whatever the beat.
    pub fn same_audio(self, other: Self) -> bool {
        (self.load_type, self.encoding) == (other.load_type, other.encoding)
    }
}

impl SoundLoadType {
    pub fn automatic(metadata: SoundMetadata) -> Self {
        if metadata.frame_count < metadata.sample_rate as usize * 10 {
            Self::DecompressOnLoad
        } else {
            Self::Streaming
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedSound {
    Decoded(Arc<AudioClip>),
    Streaming(SoundStream),
}

impl ResolvedSound {
    pub fn decoded(&self) -> Option<&AudioClip> {
        match self {
            Self::Decoded(clip) => Some(clip),
            Self::Streaming(_) => None,
        }
    }

    pub fn metadata(&self) -> SoundMetadata {
        match self {
            Self::Decoded(clip) => SoundMetadata {
                sample_rate: clip.sample_rate,
                channels: clip.channels,
                frame_count: clip.frames.len(),
            },
            Self::Streaming(stream) => stream.metadata,
        }
    }

    pub fn duration_seconds(&self) -> f64 {
        self.metadata().duration_seconds()
    }

    /// The beat its import settings gave this sound.
    pub fn beat(&self) -> Option<SoundBeat> {
        match self {
            Self::Decoded(clip) => clip.beat,
            Self::Streaming(stream) => stream.beat,
        }
    }

    /// The same audio, shared, with this beat.
    pub fn with_beat(&self, beat: Option<SoundBeat>) -> Self {
        match self {
            Self::Decoded(clip) => Self::Decoded(Arc::new(AudioClip {
                beat,
                ..clip.as_ref().clone()
            })),
            Self::Streaming(stream) => Self::Streaming(SoundStream {
                beat,
                ..stream.clone()
            }),
        }
    }

    /// The same audio with every frame decoded. A streamed voice is read by a
    /// thread of its own, which a run that plays faster than real time gets
    /// ahead of.
    pub fn in_memory(&self) -> Result<Self, AssetError> {
        let Self::Streaming(stream) = self else {
            return Ok(self.clone());
        };
        let mut decoder = stream.decoder()?;
        let count = stream.metadata.frame_count;
        let mut frames = Vec::with_capacity(count);
        while frames.len() < count {
            frames.extend(decoder.decode()?);
        }
        frames.truncate(count);
        Ok(Self::Decoded(Arc::new(AudioClip {
            sample_rate: stream.metadata.sample_rate,
            channels: stream.metadata.channels,
            frames: frames.into(),
            beat: stream.beat,
        })))
    }

    pub fn load_type(&self) -> SoundLoadType {
        match self {
            Self::Decoded(_) => SoundLoadType::DecompressOnLoad,
            Self::Streaming(_) => SoundLoadType::Streaming,
        }
    }

    pub fn payload_bytes(&self) -> usize {
        match self {
            Self::Decoded(clip) => clip.payload_bytes(),
            Self::Streaming(_) => 0,
        }
    }
}

/// The canonical root and the relative path are rechecked for each independent voice.
/// The expected hash identifies the exact accepted bytes, even after replacing a file.
#[derive(Clone, Debug)]
pub struct SoundStream {
    root: PathBuf,
    relative: PathBuf,
    fingerprint: [u8; 32],
    metadata: SoundMetadata,
    beat: Option<SoundBeat>,
    #[cfg(unix)]
    verified: Arc<std::sync::Mutex<Option<FileStamp>>>,
}

impl PartialEq for SoundStream {
    fn eq(&self, other: &Self) -> bool {
        self.root == other.root
            && self.relative == other.relative
            && self.fingerprint == other.fingerprint
            && self.metadata == other.metadata
            && self.beat == other.beat
    }
}

impl Eq for SoundStream {}

#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    device: u64,
    inode: u64,
    size: u64,
    changed: (i64, i64),
}

#[cfg(unix)]
impl FileStamp {
    fn read(file: &File) -> Result<Self, AssetError> {
        use std::os::unix::fs::MetadataExt;
        let meta = file.metadata()?;
        Ok(Self {
            device: meta.dev(),
            inode: meta.ino(),
            size: meta.len(),
            changed: (meta.ctime(), meta.ctime_nsec()),
        })
    }
}

impl SoundStream {
    pub(crate) fn new(
        root: &Path,
        relative: PathBuf,
        fingerprint: [u8; 32],
        metadata: SoundMetadata,
    ) -> Self {
        Self {
            root: root.into(),
            relative,
            fingerprint,
            metadata,
            beat: None,
            #[cfg(unix)]
            verified: Arc::default(),
        }
    }

    /// Validate audio already located by the packaged resource resolver.
    pub fn packaged(root: &Path, relative: &Path, extension: &str) -> Result<Self, AssetError> {
        Self::packaged_with_pin(root, relative, extension, None)
    }

    pub fn packaged_with_pin(
        root: &Path,
        relative: &Path,
        extension: &str,
        cooked: Option<crate::audio_cook::CookedSoundPin>,
    ) -> Result<Self, AssetError> {
        let mut file = open_sound_file(root, relative)?;
        #[cfg(unix)]
        let stamp = FileStamp::read(&file)?;
        let pin = crate::ResourcePin::sound_file(&mut file)?;
        if let Some(cooked) = cooked {
            let mut header = [0; 42];
            file.read_exact(&mut header)?;
            file.rewind()?;
            if pin.source_sha256() != cooked.encoded_sha256 || !cooked.matches_header(&header) {
                return Err(error("Cooked sound differs from its package pin"));
            }
        }
        let metadata = inspect_sound_source(extension, file.try_clone()?)?;
        if cooked.is_some_and(|cooked| cooked.metadata != metadata) {
            return Err(error("Cooked sound differs from its accepted metadata"));
        }
        let stream = Self::new(root, relative.into(), pin.source_sha256, metadata);
        #[cfg(unix)]
        if FileStamp::read(&file)? == stamp {
            *stream.verified.lock().expect("sound stamp lock") = Some(stamp);
        }
        Ok(stream)
    }

    pub(crate) fn remember_verified(&self, _file: &File) -> Result<(), AssetError> {
        #[cfg(unix)]
        {
            *self.verified.lock().expect("sound stamp lock") = Some(FileStamp::read(_file)?);
        }
        Ok(())
    }

    pub fn decoder(&self) -> Result<SoundDecoder, AssetError> {
        let mut file = open_sound_file(&self.root, &self.relative)?;
        #[cfg(unix)]
        let stamp = FileStamp::read(&file)?;
        #[cfg(unix)]
        if *self.verified.lock().expect("sound stamp lock") == Some(stamp) {
            return SoundDecoder::new(file, self.metadata);
        }
        if crate::ResourcePin::sound_file(&mut file)?.source_sha256 != self.fingerprint {
            return Err(error("Audio source no longer matches its accepted content"));
        }
        #[cfg(unix)]
        if FileStamp::read(&file)? == stamp {
            *self.verified.lock().expect("sound stamp lock") = Some(stamp);
        }
        SoundDecoder::new(file, self.metadata)
    }
}

fn open_sound_file(root: &Path, relative: &Path) -> Result<File, AssetError> {
    // Cache paths may use reserved components, but reject symlinks here just as
    // the catalog does. Resolve the packaged path before building its locator.
    if relative.as_os_str().is_empty()
        || !relative
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
    {
        return Err(error("Invalid audio resource path"));
    }
    let mut path = root.to_path_buf();
    for part in relative.components() {
        path.push(part.as_os_str());
        super::reject_symlink(&path)?;
    }
    let canonical = path.canonicalize()?;
    if !canonical.starts_with(root) {
        return Err(error("Audio resource escapes its root"));
    }
    super::open_regular_file(&canonical)
}

pub(crate) fn copy_sound_source(
    source: &mut File,
    mut destination: impl Write,
) -> Result<[u8; 32], AssetError> {
    use sha2::{Digest, Sha256};
    if source.metadata()?.len() > MAX_SOUND_SOURCE_BYTES as u64 {
        return Err(error("Sound source exceeds MAX_SOUND_SOURCE_BYTES"));
    }
    let mut sha = Sha256::new();
    let mut buffer = [0; 32 * 1024];
    let mut remaining = MAX_SOUND_SOURCE_BYTES;
    loop {
        let count = source.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        remaining = remaining
            .checked_sub(count)
            .ok_or_else(|| error("Sound source exceeds MAX_SOUND_SOURCE_BYTES"))?;
        sha.update(&buffer[..count]);
        destination.write_all(&buffer[..count])?;
    }
    source.rewind()?;
    Ok(sha.finalize().into())
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioClip {
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved stereo frames, with mono duplicated into both channels.
    pub frames: Arc<[[f32; 2]]>,
    /// The beat from its import settings, given when a game takes it.
    pub beat: Option<SoundBeat>,
}

/// Validated source metadata, independent of decoded sample storage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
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
    check_format(path, bytes)?;
    decode_sound(bytes)
}

fn check_format(path: &str, bytes: &[u8]) -> Result<(), AssetError> {
    let matches_format = match sound_extension(path) {
        Some("wav") => bytes.starts_with(b"RIFF"),
        Some("ogg") => bytes.starts_with(b"OggS"),
        Some("flac") => bytes.starts_with(b"fLaC"),
        Some("mp3") => {
            bytes.starts_with(b"ID3")
                || bytes.first() == Some(&0xff) && bytes.get(1).is_some_and(|b| b & 0xe0 == 0xe0)
        }
        _ => false,
    };
    matches_format
        .then_some(())
        .ok_or_else(|| error("Audio file contents do not match the extension"))
}

pub fn inspect_sound_source(
    path: &str,
    mut source: impl symphonia::core::io::MediaSource,
) -> Result<SoundMetadata, AssetError> {
    let mut header = [0; 4];
    source.read_exact(&mut header)?;
    check_format(path, &header)?;
    source.rewind()?;
    inspect_sound(source)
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
        beat: None,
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

use symphonia::core::{
    audio::GenericAudioBufferRef,
    codecs::{audio::AudioDecoder, CodecParameters},
    errors::Error as SymphoniaError,
    formats::{FormatReader, TrackType},
    io::{MediaSource, MediaSourceStream},
};

struct CompressedAudio<'s> {
    reader: Box<dyn FormatReader + 's>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    rate: u32,
}

fn invalid(source: SymphoniaError) -> AssetError {
    error(format!("Invalid audio: {source}"))
}

impl<'s> CompressedAudio<'s> {
    fn new(source: impl MediaSource + 's) -> Result<Self, AssetError> {
        if source
            .byte_len()
            .is_some_and(|size| size > MAX_SOUND_SOURCE_BYTES as u64)
        {
            return Err(error("Sound source exceeds MAX_SOUND_SOURCE_BYTES"));
        }
        let source = MediaSourceStream::new(Box::new(source), Default::default());
        let reader = symphonia::default::get_probe()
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
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &Default::default())
            .map_err(invalid)?;
        Ok(Self {
            reader,
            decoder,
            track_id,
            rate,
        })
    }

    fn next(&mut self) -> Result<Option<GenericAudioBufferRef<'_>>, AssetError> {
        let packet = loop {
            match self.reader.next_packet().map_err(invalid)? {
                Some(packet) if packet.track_id == self.track_id => break packet,
                Some(_) => {}
                None => return Ok(None),
            }
        };
        let buffer = self.decoder.decode(&packet).map_err(invalid)?;
        if !matches!(buffer.spec().channels().count(), 1 | 2) || buffer.spec().rate() != self.rate {
            return Err(error(
                "Audio requires a fixed sample rate and mono or stereo channels",
            ));
        }
        Ok(Some(buffer))
    }
}

fn read_compressed(
    source: impl MediaSource,
    mut accept: impl FnMut(&[f32], usize),
) -> Result<SoundMetadata, AssetError> {
    let mut audio = CompressedAudio::new(source)?;
    let rate = audio.rate;
    let mut source_channels = None;
    let mut frame_count = 0;
    let mut samples = Vec::<f32>::new();
    while let Some(buffer) = audio.next()? {
        let channels = buffer.spec().channels().count();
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

/// One bounded decoder cursor per playing voice, including a separate cursor
/// for its spatial route. Kira owns scheduling and the playback ring buffer.
pub struct SoundDecoder {
    reader: SoundReader,
    metadata: SoundMetadata,
    samples: Vec<f32>,
    at_start: bool,
}

enum SoundReader {
    Wav(hound::WavReader<BufReader<File>>),
    Compressed {
        decoder: CompressedAudio<'static>,
        file: File,
    },
}

impl SoundDecoder {
    pub(super) fn new(mut file: File, metadata: SoundMetadata) -> Result<Self, AssetError> {
        let mut header = [0; 4];
        file.read_exact(&mut header)?;
        file.rewind()?;
        let reader = if header == *b"RIFF" {
            SoundReader::Wav(hound::WavReader::new(BufReader::new(file)).map_err(wav_error)?)
        } else {
            SoundReader::Compressed {
                decoder: CompressedAudio::new(file.try_clone()?)?,
                file,
            }
        };
        Ok(Self {
            reader,
            metadata,
            samples: Vec::new(),
            at_start: true,
        })
    }

    pub fn metadata(&self) -> SoundMetadata {
        self.metadata
    }

    pub fn decode(&mut self) -> Result<impl Iterator<Item = [f32; 2]> + '_, AssetError> {
        self.fill_samples()?;
        // Kira requests indices below the validated frame count only.
        if self.samples.is_empty() {
            return Err(error("Unexpected end of audio stream"));
        }
        Ok(self.frames())
    }

    pub(super) fn decode_batch(
        &mut self,
    ) -> Result<impl Iterator<Item = [f32; 2]> + '_, AssetError> {
        self.fill_samples()?;
        Ok(self.frames())
    }

    fn fill_samples(&mut self) -> Result<(), AssetError> {
        self.at_start = false;
        self.samples.clear();
        match &mut self.reader {
            SoundReader::Wav(reader) => {
                for sample in reader
                    .samples::<i16>()
                    .take(1024 * usize::from(self.metadata.channels))
                {
                    self.samples
                        .push(f32::from(sample.map_err(wav_error)?) / 32768.);
                }
            }
            SoundReader::Compressed { decoder, .. } => {
                while let Some(buffer) = decoder.next()? {
                    buffer.copy_to_vec_interleaved(&mut self.samples);
                    if !self.samples.is_empty() {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn frames(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        let channels = usize::from(self.metadata.channels);
        self.samples
            .chunks_exact(channels)
            .map(move |frame| [frame[0], frame[channels - 1]])
    }

    pub fn seek(&mut self, frame: usize) -> Result<usize, AssetError> {
        if self.at_start && (frame == 0 || matches!(self.reader, SoundReader::Compressed { .. })) {
            return Ok(0);
        }
        self.at_start = false;
        let frame = frame.min(self.metadata.frame_count - 1);
        match &mut self.reader {
            SoundReader::Wav(reader) => {
                reader.seek(frame as u32)?;
                Ok(frame)
            }
            SoundReader::Compressed { decoder, file } => {
                // Codec overlap and bit reservoirs can make decoded PCM differ
                // after a container seek. Replay from the original packet to
                // keep loop boundaries sample-accurate. Kira skips to the index
                // it wants on its decoding thread.
                file.rewind()?;
                *decoder = CompressedAudio::new(file.try_clone()?)?;
                self.at_start = true;
                Ok(0)
            }
        }
    }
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
        beat: None,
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
            let clip = store.sound(format).unwrap().decoded().unwrap();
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
    fn independent_streams_decode_and_seek_like_static_clips() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let wave = wav(2, 8_000, (0..8000).map(|n| (n % 293) as i16 - 146));
        for (name, bytes) in [
            ("tone.wav", wave.as_slice()),
            (
                "tone.ogg",
                include_bytes!("../tests/fixtures/audio/tone.ogg"),
            ),
            (
                "tone.mp3",
                include_bytes!("../tests/fixtures/audio/tone.mp3"),
            ),
            (
                "tone.flac",
                include_bytes!("../tests/fixtures/audio/tone.flac"),
            ),
        ] {
            fs::write(root.join(name), bytes).unwrap();
            let sound = SoundStream::packaged(&root, Path::new(name), name).unwrap();
            let clip = decode_sound_source(name, bytes).unwrap();
            let mut first = sound.decoder().unwrap();
            let mut second = sound.decoder().unwrap();
            let read_first = first.decode().unwrap().collect::<Vec<_>>();
            assert_eq!(read_first, clip.frames[..read_first.len()], "{name}");
            assert_eq!(
                second.decode().unwrap().collect::<Vec<_>>(),
                read_first,
                "{name}"
            );

            let frame = clip.frames.len() / 2;
            let mut actual = first.seek(frame).unwrap();
            assert!(actual <= frame, "{name}: {actual} > {frame}");
            loop {
                let packet = first.decode().unwrap().collect::<Vec<_>>();
                if frame < actual + packet.len() {
                    assert!(
                        (packet[frame - actual][0] - clip.frames[frame][0]).abs() < 0.01,
                        "{name}: seek {frame} landed at {actual}"
                    );
                    break;
                }
                actual += packet.len();
            }
            assert_eq!(first.seek(0).unwrap(), 0, "{name}");
            assert_eq!(
                first.decode().unwrap().collect::<Vec<_>>(),
                read_first,
                "{name}"
            );
        }
    }

    #[test]
    fn stream_rejects_replaced_missing_and_escaping_audio() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path().canonicalize().unwrap();
        let relative = Path::new("tone.wav");
        let name = root.join(relative);
        fs::write(&name, wav(1, 8_000, [123])).unwrap();
        let sound = SoundStream::packaged(&root, relative, "tone.wav").unwrap();
        fs::write(&name, wav(1, 8_000, [321])).unwrap();
        assert!(sound.decoder().is_err());
        fs::remove_file(&name).unwrap();
        assert!(sound.decoder().is_err());
        assert!(SoundStream::packaged(&root, Path::new("../tone.wav"), "tone.wav").is_err());
        #[cfg(unix)]
        {
            let outside = tempfile::NamedTempFile::new().unwrap();
            fs::write(outside.path(), wav(1, 8_000, [123])).unwrap();
            std::os::unix::fs::symlink(outside.path(), &name).unwrap();
            assert!(sound.decoder().is_err());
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
        assert_eq!(store.sound("long").unwrap().payload_bytes(), 0);
    }

    #[test]
    fn project_load_type_threshold_sidecar_reimport_and_last_good() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        fs::create_dir(root.join("Assets")).unwrap();
        let short = root.join("Assets/short.wav");
        let long = root.join("Assets/long.wav");
        fs::write(&short, wav(1, 8_000, std::iter::repeat_n(1, 79_999))).unwrap();
        fs::write(&long, wav(1, 8_000, std::iter::repeat_n(2, 80_000))).unwrap();
        let (mut store, errors) = AssetStore::open_project(root).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let id = |name| {
            store
                .inspect()
                .into_iter()
                .find(|asset| asset.source == name)
                .unwrap()
                .id
        };
        let short_id = id("Assets/short.wav");
        let long_id = id("Assets/long.wav");
        assert!(store.sound(&short_id).unwrap().decoded().is_some());
        assert_eq!(store.sound(&long_id).unwrap().payload_bytes(), 0);
        let sidecar = root.join("Assets/short.wav.rotmeta");
        let mut fields: serde_json::Value =
            serde_json::from_slice(&fs::read(&sidecar).unwrap()).unwrap();
        fields["sound_load_type"] = "streaming".into();
        fs::write(&sidecar, serde_json::to_vec(&fields).unwrap()).unwrap();
        let errors = store.update_project_files(&[sidecar].into(), || true);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            store.sound(&short_id).unwrap().load_type(),
            SoundLoadType::Streaming
        );
        let copy = "Assets/copy.wav";
        fs::copy(&short, root.join(copy)).unwrap();
        store
            .duplicate_import_settings("Assets/short.wav", copy, || true)
            .unwrap();
        assert!(store
            .update_project_files(&[root.join(copy)].into(), || true)
            .is_empty());
        let duplicate = store
            .inspect()
            .into_iter()
            .find(|info| info.source == copy)
            .unwrap();
        assert_ne!(duplicate.id, short_id);
        assert_eq!(duplicate.sound_load_type, Some(SoundLoadType::Streaming));
        let moved = "Assets/moved.wav";
        fs::rename(root.join(copy), root.join(moved)).unwrap();
        fs::rename(
            root.join("Assets/copy.wav.rotmeta"),
            root.join("Assets/moved.wav.rotmeta"),
        )
        .unwrap();
        assert!(store
            .update_project_files(&[root.join(copy), root.join(moved)].into(), || true)
            .is_empty());
        assert_eq!(store.asset_info(&duplicate.id).unwrap().source, moved);
        assert_eq!(
            store.sound(&duplicate.id).unwrap().load_type(),
            SoundLoadType::Streaming
        );
        let script = root.join("Assets/not-a-sound.lua");
        fs::write(&script, b"return {}").unwrap();
        fs::write(
            root.join("Assets/not-a-sound.lua.rotmeta"),
            br#"{"id":"wrong","sound_load_type":"streaming"}"#,
        )
        .unwrap();
        assert!(!store
            .update_project_files(&[script].into(), || true)
            .is_empty());
        assert!(store.asset_info("wrong").is_none());
        fs::write(&short, b"broken").unwrap();
        assert!(store.refresh(&short_id).is_err());
        drop(store);
        let store = AssetStore::open(root).unwrap();
        assert_eq!(
            store.asset_info(&short_id).unwrap().status,
            AssetStatus::Invalid
        );
        let ResolvedSound::Streaming(stream) = store.sound(&short_id).unwrap() else {
            panic!("accepted stream lost");
        };
        assert_eq!(
            stream.decoder().unwrap().decode().unwrap().next(),
            Some([1. / 32768.; 2])
        );
        let whole = ResolvedSound::Streaming(stream.clone())
            .in_memory()
            .unwrap();
        let clip = whole.decoded().expect("every frame in memory");
        assert_eq!(clip.frames.len(), stream.metadata.frame_count);
        assert_eq!(clip.frames[0], [1. / 32768.; 2]);
        assert_eq!(whole.in_memory().unwrap(), whole);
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
            reopened
                .sound("cue")
                .unwrap()
                .decoded()
                .unwrap()
                .frames
                .as_ref(),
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

//! The pictures and the sound of a rendered Timeline, written as they come.
//!
//! Pictures are encoded on worker threads behind a short queue: when the
//! folder is slow, [`SequenceWriter::picture`] waits, so memory stays level
//! however long the run is. Each file is written under another name and
//! renamed when whole. The WAV grows by a picture's share of the sound once
//! that picture and all before it are in place, so whatever ends a run, the
//! folder holds whole pictures numbered from 0 and sound of their length.
use std::collections::BTreeMap;
use std::io::{self, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::thread::JoinHandle;

/// The sound file beside the pictures.
pub const SOUND_FILE: &str = "sound.wav";
/// The end of a file's name until it is whole.
const PART: &str = ".part";
/// Samples per second of the sound, in each of its two channels.
pub const SOUND_RATE: u32 = 48_000;

/// The file name of picture `index`.
pub fn picture_file(index: u64) -> String {
    format!("frame_{index:06}.png")
}

fn is_output(name: &str) -> bool {
    let whole = name.strip_suffix(PART).unwrap_or(name);
    whole == SOUND_FILE
        || whole
            .strip_prefix("frame_")
            .and_then(|rest| rest.strip_suffix(".png"))
            .is_some_and(|digits| {
                digits.len() >= 6 && digits.bytes().all(|byte| byte.is_ascii_digit())
            })
}

/// What a folder holds before a run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FolderContents {
    /// Pictures and sound of an earlier run.
    pub earlier: usize,
    /// Everything else.
    pub other: usize,
}

impl FolderContents {
    /// Whether a run may start without being told to replace.
    pub fn is_empty(self) -> bool {
        self.earlier == 0 && self.other == 0
    }
}

/// Look into an output folder; one that does not exist yet is empty.
pub fn inspect_folder(folder: &Path) -> io::Result<FolderContents> {
    let entries = match std::fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
        entries => entries?,
    };
    let mut contents = FolderContents::default();
    for entry in entries {
        if is_output(&entry?.file_name().to_string_lossy()) {
            contents.earlier += 1;
        } else {
            contents.other += 1;
        }
    }
    Ok(contents)
}

/// A file being written.
pub trait Sink: Write + Seek + Send {}
impl<T: Write + Seek + Send> Sink for T {}

/// The files a run writes; a test stands in for a disk that fills.
pub trait Files: Send + Sync {
    fn create(&self, path: &Path) -> io::Result<Box<dyn Sink>>;
}

struct Disk;
impl Files for Disk {
    fn create(&self, path: &Path) -> io::Result<Box<dyn Sink>> {
        Ok(Box::new(std::fs::File::create(path)?))
    }
}

struct Job {
    index: u64,
    rgb: Vec<u8>,
    /// Interleaved stereo that plays while the picture shows.
    sound: Vec<f32>,
}

/// A 24-bit stereo WAV that grows. Every whole share of sound is on disk
/// when [`Wav::add`] returns, and closing needs no more room, so a disk that
/// fills keeps the sound it had.
struct Wav {
    file: Box<dyn Sink>,
    /// Bytes of whole shares.
    bytes: u64,
}

impl Wav {
    const HEADER: u64 = 44;
    const FRAME: u16 = 6;

    fn new(mut file: Box<dyn Sink>) -> io::Result<Self> {
        file.write_all(&Self::header(0))?;
        Ok(Self { file, bytes: 0 })
    }

    fn header(bytes: u64) -> Vec<u8> {
        let short = |bytes: u64| u32::try_from(bytes).unwrap_or(u32::MAX).to_le_bytes();
        let mut header = Vec::with_capacity(Self::HEADER as usize);
        header.extend(b"RIFF");
        header.extend(short(bytes + Self::HEADER - 8));
        header.extend(b"WAVEfmt ");
        header.extend(16u32.to_le_bytes());
        header.extend(1u16.to_le_bytes());
        header.extend(2u16.to_le_bytes());
        header.extend(SOUND_RATE.to_le_bytes());
        header.extend((SOUND_RATE * u32::from(Self::FRAME)).to_le_bytes());
        header.extend(Self::FRAME.to_le_bytes());
        header.extend(24u16.to_le_bytes());
        header.extend(b"data");
        header.extend(short(bytes));
        header
    }

    /// Add interleaved stereo.
    fn add(&mut self, sound: &[f32]) -> io::Result<()> {
        let mut share = Vec::with_capacity(sound.len() * 3);
        for sample in sound {
            let scaled = (f64::from(sample.clamp(-1.0, 1.0)) * 8_388_607.0).round() as i32;
            share.extend(&scaled.to_le_bytes()[..3]);
        }
        self.file.write_all(&share)?;
        self.bytes += share.len() as u64;
        Ok(())
    }

    fn frames(&self) -> u64 {
        self.bytes / u64::from(Self::FRAME)
    }

    /// Close the file at `path`, without the part of a share that failed.
    fn close(mut self, path: &Path) -> io::Result<()> {
        self.file.rewind()?;
        self.file.write_all(&Self::header(self.bytes))?;
        self.file.flush()?;
        drop(self.file);
        std::fs::File::options()
            .write(true)
            .open(path)?
            .set_len(Self::HEADER + self.bytes)
    }
}

struct State {
    jobs: std::collections::VecDeque<Job>,
    closed: bool,
    wav: Option<Wav>,
    /// Pictures in place whose turn in the sound has not come.
    waiting: BTreeMap<u64, Vec<f32>>,
    /// Whole pictures from 0, with their sound.
    done: u64,
    /// Every picture in place, in order or not.
    placed: Vec<u64>,
    error: Option<String>,
}

struct Shared {
    folder: PathBuf,
    size: [u32; 2],
    files: Box<dyn Files>,
    state: Mutex<State>,
    changed: Condvar,
    room: usize,
}

/// What a run left in its folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    pub pictures: u64,
    /// Samples in each channel of the sound.
    pub sound_frames: u64,
    /// Why writing stopped early.
    pub error: Option<String>,
}

pub struct SequenceWriter {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    next: u64,
    written: mpsc::Receiver<u64>,
}

/// Why a file could not be written, in words a person can act on.
fn refusal(folder: &Path, file: &str, error: &io::Error) -> String {
    let folder_gone = !folder.is_dir();
    let reason = match error.kind() {
        _ if folder_gone => format!("the folder {} is gone", folder.display()),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "the disk is full".to_owned(),
        _ => error.to_string(),
    };
    format!("{file} could not be written: {reason}.")
}

impl SequenceWriter {
    /// Ready a folder for pictures of `size`, making it if needed. A folder
    /// that holds anything is refused unless `replace` is set; then the
    /// pictures and sound of an earlier run go, and other files stay.
    pub fn new(folder: &Path, size: [u32; 2], replace: bool) -> Result<Self, String> {
        Self::with_files(folder, size, replace, Box::new(Disk))
    }

    /// [`Self::new`] on other files than the disk's.
    pub fn with_files(
        folder: &Path,
        size: [u32; 2],
        replace: bool,
        files: Box<dyn Files>,
    ) -> Result<Self, String> {
        let unusable = |error: io::Error| format!("{} cannot be used: {error}.", folder.display());
        let contents = inspect_folder(folder).map_err(unusable)?;
        if !contents.is_empty() && !replace {
            return Err(format!("{} already holds files.", folder.display()));
        }
        std::fs::create_dir_all(folder).map_err(unusable)?;
        if contents.earlier > 0 {
            for entry in std::fs::read_dir(folder).map_err(unusable)? {
                let entry = entry.map_err(unusable)?;
                if is_output(&entry.file_name().to_string_lossy()) {
                    std::fs::remove_file(entry.path()).map_err(unusable)?;
                }
            }
        }
        let part = format!("{SOUND_FILE}{PART}");
        let sink = files
            .create(&folder.join(&part))
            .map_err(|error| refusal(folder, SOUND_FILE, &error))?;
        let wav = Wav::new(sink).map_err(|error| refusal(folder, SOUND_FILE, &error))?;
        // A large picture is its own queue; small ones keep the encoders fed.
        let workers = std::thread::available_parallelism()
            .map_or(2, |count| count.get() / 2)
            .clamp(1, 4);
        let shared = Arc::new(Shared {
            folder: folder.to_owned(),
            size,
            files,
            state: Mutex::new(State {
                jobs: Default::default(),
                closed: false,
                wav: Some(wav),
                waiting: BTreeMap::new(),
                done: 0,
                placed: Vec::new(),
                error: None,
            }),
            changed: Condvar::new(),
            room: 2,
        });
        let (send, written) = mpsc::channel();
        let workers = (0..workers)
            .map(|index| {
                let (shared, send) = (Arc::clone(&shared), send.clone());
                std::thread::Builder::new()
                    .name(format!("rot-picture-{index}"))
                    .spawn(move || shared.work(&send))
                    .map_err(|error| error.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            shared,
            workers,
            next: 0,
            written,
        })
    }

    /// Hand over the next picture, as rows of RGB bytes from the top, with
    /// the interleaved stereo that plays while it shows. Waits while the
    /// queue is full. Fails once any file could not be written.
    pub fn picture(&mut self, rgb: Vec<u8>, sound: Vec<f32>) -> Result<(), String> {
        let mut state = self.shared.lock();
        loop {
            if let Some(error) = &state.error {
                return Err(error.clone());
            }
            if state.jobs.len() < self.shared.room {
                break;
            }
            state = self.shared.wait(state);
        }
        state.jobs.push_back(Job {
            index: self.next,
            rgb,
            sound,
        });
        self.next += 1;
        self.shared.changed.notify_all();
        Ok(())
    }

    /// The pictures that are now in place, from the first, since the last
    /// call: the index of the newest.
    pub fn newest(&self) -> Option<u64> {
        self.written.try_iter().last()
    }

    /// Wait for the queue, close the sound and say what is in the folder.
    /// After a failure, pictures past the first missing one are removed.
    pub fn finish(mut self) -> Written {
        self.close();
        let mut state = self.shared.lock();
        let folder = &self.shared.folder;
        let (done, wav) = (state.done, state.wav.take());
        for index in state.placed.drain(..).filter(|&index| index >= done) {
            let _ = std::fs::remove_file(folder.join(picture_file(index)));
        }
        let sound_frames = wav.as_ref().map_or(0, |wav| wav.frames());
        let part = folder.join(format!("{SOUND_FILE}{PART}"));
        let closed = match wav {
            Some(wav) if done > 0 => wav
                .close(&part)
                .and_then(|()| std::fs::rename(&part, folder.join(SOUND_FILE))),
            _ => {
                let _ = std::fs::remove_file(&part);
                Ok(())
            }
        };
        if let Err(error) = closed {
            let refused = refusal(folder, SOUND_FILE, &error);
            state.error.get_or_insert(refused);
        }
        Written {
            pictures: done,
            sound_frames,
            error: state.error.clone(),
        }
    }

    fn close(&mut self) {
        self.shared.lock().closed = true;
        self.shared.changed.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Drop for SequenceWriter {
    fn drop(&mut self) {
        self.close();
    }
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|error| error.into_inner())
    }

    fn wait<'a>(
        &self,
        state: std::sync::MutexGuard<'a, State>,
    ) -> std::sync::MutexGuard<'a, State> {
        (self.changed.wait(state)).unwrap_or_else(|error| error.into_inner())
    }

    fn work(&self, written: &mpsc::Sender<u64>) {
        loop {
            let job = {
                let mut state = self.lock();
                loop {
                    if state.error.is_some() {
                        state.jobs.clear();
                    }
                    if let Some(job) = state.jobs.pop_front() {
                        self.changed.notify_all();
                        break job;
                    }
                    if state.closed {
                        return;
                    }
                    state = self.wait(state);
                }
            };
            let file = picture_file(job.index);
            let result = self.place(&file, &job.rgb);
            let mut state = self.lock();
            match result {
                Ok(()) => {
                    state.placed.push(job.index);
                    state.waiting.insert(job.index, job.sound);
                    if let Err(error) = append(&mut state) {
                        let refused = refusal(&self.folder, SOUND_FILE, &error);
                        state.error.get_or_insert(refused);
                    } else if state.done > job.index {
                        let _ = written.send(state.done - 1);
                    }
                }
                Err(error) => {
                    let refused = refusal(&self.folder, &file, &error);
                    state.error.get_or_insert(refused);
                }
            }
            self.changed.notify_all();
        }
    }

    /// Encode and write one picture under another name, then rename it.
    fn place(&self, file: &str, rgb: &[u8]) -> io::Result<()> {
        let part = self.folder.join(format!("{file}{PART}"));
        let encode = || -> Result<(), png::EncodingError> {
            let mut encoder = png::Encoder::new(
                BufWriter::new(self.files.create(&part)?),
                self.size[0],
                self.size[1],
            );
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.set_compression(png::Compression::Fast);
            encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
            let mut writer = encoder.write_header()?;
            writer.write_image_data(rgb)?;
            writer.finish()
        };
        // The encoder's own conversion would lose what kind of error it was.
        let written = encode()
            .map_err(|error| match error {
                png::EncodingError::IoError(error) => error,
                other => other.into(),
            })
            .and_then(|()| std::fs::rename(&part, self.folder.join(file)));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        written
    }
}

/// Write the sound of every picture whose turn has come.
fn append(state: &mut State) -> io::Result<()> {
    while let Some(sound) = state.waiting.remove(&state.done) {
        let wav = state.wav.as_mut().expect("open until finish");
        wav.add(&sound)?;
        state.done += 1;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SIZE: [u32; 2] = [4, 2];

    fn picture(shade: u8) -> Vec<u8> {
        vec![shade; 4 * 2 * 3]
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn sound(folder: &Path) -> Vec<i32> {
        let reader = hound::WavReader::open(folder.join(SOUND_FILE)).unwrap();
        assert_eq!(reader.spec().sample_rate, SOUND_RATE);
        reader.into_samples().map(Result::unwrap).collect()
    }

    #[test]
    fn a_run_leaves_numbered_pictures_and_their_sound() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("new/shots");
        let mut writer = SequenceWriter::new(&folder, SIZE, false).unwrap();
        for index in 0..20u8 {
            let level = f32::from(index) / 32.0;
            writer.picture(picture(index), vec![level, -level]).unwrap();
        }
        let written = writer.finish();
        assert_eq!((written.pictures, written.sound_frames), (20, 20));
        assert_eq!(written.error, None);
        let files = names(&folder);
        assert_eq!(files.len(), 21);
        assert_eq!(files[0], "frame_000000.png");
        assert_eq!(files[19], "frame_000019.png");
        let decoder = png::Decoder::new(io::BufReader::new(
            std::fs::File::open(folder.join("frame_000007.png")).unwrap(),
        ));
        let mut reader = decoder.read_info().unwrap();
        assert!(reader.info().srgb.is_some());
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, picture(7));
        let sound = sound(&folder);
        assert_eq!(sound[2 * 16], 4_194_304, "in order, whichever came first");
        assert_eq!(sound[2 * 16 + 1], -4_194_304);
    }

    #[test]
    fn a_folder_with_files_is_refused_until_told_to_replace() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path();
        for name in [
            "frame_000000.png",
            "frame_000900.png",
            "sound.wav",
            "sound.wav.part",
            "frame_1.png",
            "notes.txt",
        ] {
            std::fs::write(folder.join(name), "old").unwrap();
        }
        let contents = inspect_folder(folder).unwrap();
        assert_eq!((contents.earlier, contents.other), (4, 2));
        let refused = SequenceWriter::new(folder, SIZE, false).err().unwrap();
        assert!(refused.ends_with("already holds files."), "{refused}");
        assert_eq!(names(folder).len(), 6, "nothing was touched");
        let mut writer = SequenceWriter::new(folder, SIZE, true).unwrap();
        writer.picture(picture(1), vec![0.0; 2]).unwrap();
        assert_eq!(writer.finish().pictures, 1);
        assert_eq!(
            names(folder),
            ["frame_000000.png", "frame_1.png", "notes.txt", "sound.wav"]
        );
    }

    #[test]
    fn a_run_with_no_picture_leaves_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let writer = SequenceWriter::new(temp.path(), SIZE, false).unwrap();
        assert_eq!(writer.finish().pictures, 0);
        assert!(names(temp.path()).is_empty());
    }

    /// A disk with room for some pictures.
    struct Full(Arc<AtomicUsize>);
    struct Filling(std::fs::File, Arc<AtomicUsize>);
    impl Write for Filling {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            // Writing over what is there needs no room.
            let end = self.0.metadata()?.len();
            if self.0.stream_position()? + bytes.len() as u64 <= end {
                return self.0.write(bytes);
            }
            // Workers write side by side: look and take in one step.
            let take = |left: usize| left.checked_sub(bytes.len());
            (self.1)
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, take)
                .map_err(|_| io::Error::from(io::ErrorKind::StorageFull))?;
            self.0.write(bytes)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.0.flush()
        }
    }
    impl Seek for Filling {
        fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
            self.0.seek(to)
        }
    }
    impl Files for Full {
        fn create(&self, path: &Path) -> io::Result<Box<dyn Sink>> {
            Ok(Box::new(Filling(
                std::fs::File::create(path)?,
                Arc::clone(&self.0),
            )))
        }
    }

    /// Write until a picture is refused, and check what is left.
    fn fails(folder: &Path, mut writer: SequenceWriter, mut each: impl FnMut(u64)) -> Written {
        let mut refused = None;
        for index in 0..10_000 {
            each(index);
            if let Err(error) = writer.picture(picture(index as u8), vec![0.5; 200]) {
                refused = Some(error);
                break;
            }
        }
        let written = writer.finish();
        assert_eq!(written.error, refused);
        assert!(written.error.is_some());
        assert_eq!(written.sound_frames, written.pictures * 100);
        if folder.is_dir() {
            let mut expected: Vec<String> = (0..written.pictures).map(picture_file).collect();
            if written.pictures > 0 {
                expected.push(SOUND_FILE.into());
            }
            assert_eq!(names(folder), expected, "whole pictures from 0, no parts");
        }
        written
    }

    #[test]
    fn a_full_disk_keeps_whole_pictures_and_their_sound() {
        let temp = tempfile::tempdir().unwrap();
        let room = Arc::new(AtomicUsize::new(3000));
        let files = Box::new(Full(Arc::clone(&room)));
        let writer = SequenceWriter::with_files(temp.path(), SIZE, false, files).unwrap();
        let begun = temp.path().join(format!("{SOUND_FILE}{PART}"));
        let written = fails(temp.path(), writer, |index| {
            // The first picture and its sound go in before the disk can fill:
            // its worker may be slower than all the others.
            while index == 3 && begun.metadata().unwrap().len() <= Wav::HEADER {
                std::thread::yield_now();
            }
        });
        assert!(written.pictures > 0);
        let error = written.error.unwrap();
        assert!(
            error.ends_with("could not be written: the disk is full."),
            "{error}"
        );
        assert_eq!(sound(temp.path()).len() as u64, written.sound_frames * 2);
    }

    /// The picture that fills the disk says so, as the sound does.
    #[test]
    fn a_picture_that_does_not_fit_says_the_disk_is_full() {
        struct NoPictures;
        impl Files for NoPictures {
            fn create(&self, path: &Path) -> io::Result<Box<dyn Sink>> {
                let file = std::fs::File::create(path)?;
                let picture = path.to_string_lossy().contains("frame_");
                let room = if picture { 0 } else { usize::MAX };
                Ok(Box::new(Filling(file, Arc::new(AtomicUsize::new(room)))))
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let files = Box::new(NoPictures);
        let writer = SequenceWriter::with_files(temp.path(), SIZE, false, files).unwrap();
        let written = fails(temp.path(), writer, |_| {});
        assert_eq!(written.pictures, 0);
        let error = written.error.unwrap();
        assert!(
            error.starts_with("frame_")
                && error.ends_with("could not be written: the disk is full."),
            "{error}"
        );
    }

    #[test]
    fn a_folder_that_goes_away_ends_the_run() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("shots");
        let writer = SequenceWriter::new(&folder, SIZE, false).unwrap();
        let written = fails(&folder, writer, |index| {
            if index == 5 {
                // In one step, so no picture meets a folder half cleared.
                // Windows refuses while a file in it is still open.
                while std::fs::rename(&folder, temp.path().join("elsewhere")).is_err() {
                    std::thread::yield_now();
                }
            }
        });
        let error = written.error.unwrap();
        assert!(error.contains("is gone."), "{error}");
    }

    #[test]
    fn a_slow_folder_holds_the_caller_back() {
        struct Slow(Arc<(Mutex<bool>, Condvar)>);
        impl Files for Slow {
            fn create(&self, path: &Path) -> io::Result<Box<dyn Sink>> {
                if path.to_string_lossy().contains("frame_") {
                    let mut open = self.0 .0.lock().unwrap();
                    while !*open {
                        open = self.0 .1.wait(open).unwrap();
                    }
                }
                Ok(Box::new(std::fs::File::create(path)?))
            }
        }
        let temp = tempfile::tempdir().unwrap();
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let files = Box::new(Slow(Arc::clone(&gate)));
        let mut writer = SequenceWriter::with_files(temp.path(), SIZE, false, files).unwrap();
        let taken = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&taken);
        let run = std::thread::spawn(move || {
            for index in 0..50 {
                writer.picture(picture(index), vec![0.0; 2]).unwrap();
                count.fetch_add(1, Ordering::SeqCst);
            }
            writer.finish()
        });
        // Four encoders and a queue of two are the most that can be held.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let held = taken.load(Ordering::SeqCst);
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        assert!(
            held <= 6,
            "{held} pictures were taken while none was written"
        );
        assert_eq!(run.join().unwrap().pictures, 50);
    }
}

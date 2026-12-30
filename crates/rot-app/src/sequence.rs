//! What a run that saves a Timeline as pictures and sound is asked for and
//! reports, and when each of its pictures is. The player renders; the editor
//! starts the player and reads the same types back.
//!
//! Every moment is counted from whole numbers: a picture's from its index
//! and the rate, a tick's from its number, a sound sample's from its place.
//! No rounding adds up, however long the run.
use rot_assets::picture_sequence::SOUND_RATE;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// How many samples a picture may take.
pub const SAMPLE_COUNTS: [u32; 4] = [1, 4, 8, 16];
/// The rates the editor offers; the command line takes any whole rate too.
pub const RATES: [&str; 8] = ["23.976", "24", "25", "29.97", "30", "50", "59.94", "60"];
const MAX_RATE: u32 = 240;
/// The most pictures one run saves: an hour at 60 pictures a second.
pub const MAX_PICTURES: u64 = 216_000;

/// Pictures per second, as a fraction: the television rates are not whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureRate {
    pictures: u32,
    seconds: u32,
}

impl Default for PictureRate {
    fn default() -> Self {
        Self {
            pictures: 30,
            seconds: 1,
        }
    }
}

impl PictureRate {
    /// Pictures per second.
    pub fn per_second(self) -> f64 {
        f64::from(self.pictures) / f64::from(self.seconds)
    }

    /// The rate as other programs read it exactly, such as `30000/1001`.
    pub fn fraction(self) -> String {
        if self.seconds == 1 {
            self.pictures.to_string()
        } else {
            format!("{}/{}", self.pictures, self.seconds)
        }
    }

    /// How many pictures `seconds` of play take.
    pub fn pictures_in(self, seconds: f64) -> u64 {
        // A whole number of pictures stays one through the rounding of f64.
        (seconds * self.per_second() - 1e-6).ceil().max(0.0) as u64
    }
}

impl std::str::FromStr for PictureRate {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let film = |pictures| {
            Ok(Self {
                pictures,
                seconds: 1001,
            })
        };
        match text {
            "23.976" => film(24_000),
            "29.97" => film(30_000),
            "59.94" => film(60_000),
            _ => match text.parse() {
                Ok(pictures) if (1..=MAX_RATE).contains(&pictures) => Ok(Self {
                    pictures,
                    seconds: 1,
                }),
                _ => Err(format!(
                    "A rate is a whole number, 1 to {MAX_RATE}, or 23.976, 29.97 or 59.94."
                )),
            },
        }
    }
}

/// When a picture's sample is: whole ticks since the first picture, and how
/// far on from there to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub ticks: u64,
    pub alpha: f64,
}

impl Moment {
    /// The tick that must have run before this moment can be drawn.
    pub fn needs(self) -> u64 {
        self.ticks + u64::from(self.alpha > 0.0)
    }

    /// Ticks since the first picture.
    pub fn in_ticks(self) -> f64 {
        self.ticks as f64 + self.alpha
    }
}

/// The exact times of a run's pictures, ticks and sound samples.
#[derive(Clone, Copy, Debug)]
pub struct SequenceClock {
    rate: PictureRate,
    samples: u32,
    /// Seconds per tick, as a fraction.
    tick: (u64, u64),
}

/// How much of the time to the next picture its samples cover: half, as a
/// film camera's shutter.
const SHUTTER: (u64, u64) = (1, 2);

impl SequenceClock {
    pub fn new(rate: PictureRate, samples: u32, tick: Duration) -> Self {
        const SECOND: u64 = 1_000_000_000;
        let nanos = tick.as_nanos().max(1) as u64;
        // A duration keeps whole nanoseconds, so 60 a second is stored a
        // third of one long. The game means the whole rate.
        let hertz = (SECOND + nanos / 2) / nanos;
        let whole = hertz > 0 && nanos.abs_diff(SECOND / hertz) <= 1;
        Self {
            rate,
            samples: samples.max(1),
            tick: if whole { (1, hertz) } else { (nanos, SECOND) },
        }
    }

    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// When sample `sample` of picture `picture` is. A picture's first
    /// sample is its own moment and the others follow it.
    pub fn moment(&self, picture: u64, sample: u32) -> Moment {
        let parts = u128::from(self.samples) * u128::from(SHUTTER.1);
        let part = u128::from(picture) * parts + u128::from(sample) * u128::from(SHUTTER.0);
        // Seconds are part * seconds / (parts * pictures); divide by a tick.
        let above = part * u128::from(self.rate.seconds) * u128::from(self.tick.1);
        let below = parts * u128::from(self.rate.pictures) * u128::from(self.tick.0);
        Moment {
            ticks: (above / below) as u64,
            alpha: (above % below) as f64 / below as f64,
        }
    }

    /// Ticks between two pictures.
    pub fn step(&self) -> f64 {
        self.seconds_to_ticks(1.0 / self.rate.per_second())
    }

    pub fn seconds_to_ticks(&self, seconds: f64) -> f64 {
        seconds * self.tick.1 as f64 / self.tick.0 as f64
    }

    pub fn tick_seconds(&self, ticks: f64) -> f64 {
        ticks * self.tick.0 as f64 / self.tick.1 as f64
    }

    /// The sound sample that tick `tick` starts at.
    pub fn sound_at_tick(&self, tick: u64) -> u64 {
        rounded(
            u128::from(tick) * u128::from(self.tick.0) * u128::from(SOUND_RATE),
            self.tick.1.into(),
        )
    }

    /// The sound sample that picture `picture` starts at; for the count of
    /// pictures, the length of the sound.
    pub fn sound_at_picture(&self, picture: u64) -> u64 {
        rounded(
            u128::from(picture) * u128::from(self.rate.seconds) * u128::from(SOUND_RATE),
            self.rate.pictures.into(),
        )
    }
}

fn rounded(above: u128, below: u128) -> u64 {
    ((above + below / 2) / below) as u64
}

/// One line of a run's progress, as `--progress` prints it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum SequenceEvent {
    /// The Timeline is found and the first picture is next.
    Started {
        /// How many pictures it takes if the Timeline plays straight on.
        pictures: u64,
        adapter: String,
    },
    /// This picture and all before it are in the folder.
    Picture { index: u64 },
    /// The run is over and its files are whole.
    Ended {
        pictures: u64,
        /// Why it ended before the end of the range, when nothing failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// What failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

/// How to join a run's files into a video with FFmpeg. Nothing here runs it.
pub fn join_command(folder: &std::path::Path, rate: PictureRate) -> String {
    let file = |name: &str| quoted(&folder.join(name).display().to_string());
    format!(
        "ffmpeg -framerate {} -i {} -i {} -c:v libx264 -crf 16 -pix_fmt yuv420p \
         -vf \"pad=ceil(iw/2)*2:ceil(ih/2)*2,scale=out_color_matrix=bt709:out_range=tv\" \
         -colorspace bt709 -color_primaries bt709 -color_trc bt709 \
         -c:a aac -b:a 256k -movflags +faststart {}",
        rate.fraction(),
        file("frame_%06d.png"),
        file(rot_assets::picture_sequence::SOUND_FILE),
        file("video.mp4"),
    )
}

/// A path as one word of a command line.
fn quoted(path: &str) -> String {
    if cfg!(windows) {
        return format!("\"{path}\"");
    }
    format!("'{}'", path.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clock(rate: &str, samples: u32) -> SequenceClock {
        let tick = Duration::from_secs_f64(1.0 / 60.0);
        SequenceClock::new(rate.parse().unwrap(), samples, tick)
    }

    #[test]
    fn pictures_fall_on_and_between_ticks_at_every_rate() {
        let at = |rate, picture| clock(rate, 1).moment(picture, 0).in_ticks();
        assert_eq!([0, 1, 2, 90].map(|n| at("60", n)), [0.0, 1.0, 2.0, 90.0]);
        assert_eq!([0, 1, 2, 90].map(|n| at("30", n)), [0.0, 2.0, 4.0, 180.0]);
        assert_eq!([0, 1, 2, 3].map(|n| at("24", n)), [0.0, 2.5, 5.0, 7.5]);
        assert_eq!([1, 5, 25].map(|n| at("25", n)), [2.4, 12.0, 60.0]);
        assert_eq!([1, 2, 240].map(|n| at("240", n)), [0.25, 0.5, 60.0]);
        // An hour on, still to the exact tick.
        let hour = clock("24", 1).moment(24 * 3600, 0);
        assert_eq!((hour.ticks, hour.alpha), (216_000, 0.0));
        let film = clock("23.976", 1).moment(24_000, 0);
        assert_eq!((film.ticks, film.alpha), (60_060, 0.0));
        let later = clock("24", 1).moment(1, 0);
        assert_eq!((later.ticks, later.alpha, later.needs()), (2, 0.5, 3));
        assert_eq!(clock("60", 1).moment(3, 0).needs(), 3);
    }

    #[test]
    fn samples_cover_half_the_time_to_the_next_picture() {
        let clock = clock("30", 4);
        let times: Vec<f64> = (0..4).map(|n| clock.moment(10, n).in_ticks()).collect();
        assert_eq!(times, [20.0, 20.25, 20.5, 20.75]);
        assert_eq!(clock.moment(11, 0).in_ticks(), 22.0);
    }

    #[test]
    fn the_sound_is_the_pictures_length_to_the_sample() {
        // 7 pictures at 24: 14000 samples. At 23.976 one is 2002 long.
        assert_eq!(clock("24", 1).sound_at_picture(7), 14_000);
        assert_eq!(clock("23.976", 1).sound_at_picture(7), 14_014);
        // 48000 does not divide by 29.97 or 59.94 pictures a second.
        assert_eq!(clock("29.97", 1).sound_at_picture(1), 1602);
        assert_eq!(clock("29.97", 1).sound_at_picture(2), 3203);
        assert_eq!(clock("59.94", 1).sound_at_picture(100), 80_080);
        assert_eq!(clock("7", 1).sound_at_picture(3), 20_571);
        for rate in RATES {
            let clock = clock(rate, 1);
            assert_eq!(clock.sound_at_tick(1), 800);
            for picture in 0..500 {
                // The sound a picture needs is there once its tick has run.
                let needs = clock.moment(picture, 0).needs();
                assert!(clock.sound_at_tick(needs) >= clock.sound_at_picture(picture));
            }
        }
    }

    #[test]
    fn a_tick_that_is_no_whole_rate_keeps_its_own_length() {
        let clock = SequenceClock::new("25".parse().unwrap(), 1, Duration::from_nanos(16_000_000));
        assert_eq!(clock.moment(2, 0).in_ticks(), 5.0);
        assert_eq!(clock.sound_at_tick(5), 3840);
    }

    #[test]
    fn rates_are_read_and_counted() {
        for rate in RATES {
            assert!(rate.parse::<PictureRate>().is_ok());
        }
        for wrong in ["0", "241", "-24", "24.5", "", "fast"] {
            assert!(wrong.parse::<PictureRate>().is_err(), "{wrong}");
        }
        let rate: PictureRate = "24".parse().unwrap();
        assert_eq!(rate.pictures_in(10.0), 240);
        assert_eq!(rate.pictures_in(0.1), 3);
        assert_eq!(rate.pictures_in(0.0), 0);
        assert_eq!(rate.fraction(), "24");
        let rate: PictureRate = "29.97".parse().unwrap();
        assert_eq!(rate.pictures_in(10.0), 300);
        assert_eq!(rate.fraction(), "30000/1001");
    }

    #[test]
    fn progress_lines_read_back() {
        let events = [
            SequenceEvent::Started {
                pictures: 3,
                adapter: "Test".into(),
            },
            SequenceEvent::Picture { index: 2 },
            SequenceEvent::Ended {
                pictures: 3,
                note: None,
                error: Some("the disk is full".into()),
            },
        ];
        for event in events {
            let line = serde_json::to_string(&event).unwrap();
            assert_eq!(serde_json::from_str::<SequenceEvent>(&line).unwrap(), event);
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_joining_command_quotes_its_folder() {
        let command = join_command(
            std::path::Path::new("/tmp/it's here"),
            "23.976".parse().unwrap(),
        );
        assert!(command.starts_with(
            r"ffmpeg -framerate 24000/1001 -i '/tmp/it'\''s here/frame_%06d.png' -i "
        ));
    }
}

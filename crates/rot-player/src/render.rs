//! The options of `rot-player --render-sequence`, and the run they start.
use rot_app::creation::CreationManifest;
use rot_app::sequence::{join_command, SequenceEvent, SAMPLE_COUNTS};
use rot_app::{HostOptions, OffscreenGame};
use rot_assets::picture_sequence::{inspect_folder, SequenceWriter, SOUND_RATE};
use rot_player::player::PlayerApp;
use rot_player::render_sequence::{run, SequenceOptions};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const HELP: &str = "  --render-sequence NAME
                        Save a Timeline as numbered PNG pictures and one WAV,
                        with no window: every picture, however long each
                        takes. NAME is its object's name or an ID. The run
                        keeps saves in memory, has no network and plays no
                        sound. A line stop on standard input ends it
  --output FOLDER       Where they go; a folder with files needs --overwrite
  --size WxH            Pixels (default: the project's window size)
  --rate R              Pictures per second, 1-240, 23.976, 29.97 or 59.94
                        (default 30)
  --samples N           1, 4, 8 or 16 moments averaged in each picture
                        (default 1)
  --from S --to S       The range, in seconds of the Timeline (default all)
  --scene FILE          A scene of the build other than the first
  --no-ui               Leave out the Canvas on screen and the HUD
  --overwrite           Replace the pictures and sound of an earlier run
  --progress            Print the run's progress as lines of JSON
";

#[derive(Debug, Default)]
pub struct RenderOptions {
    timeline: Option<String>,
    output: Option<PathBuf>,
    size: Option<[u32; 2]>,
    sequence: SequenceOptions,
    no_ui: bool,
    overwrite: bool,
    progress: bool,
    given: Vec<String>,
}

fn seconds(flag: &str, value: &str) -> Result<f64, String> {
    value
        .parse()
        .ok()
        .filter(|seconds: &f64| seconds.is_finite() && *seconds >= 0.0)
        .ok_or_else(|| format!("{flag} needs seconds, 0 or more."))
}

impl RenderOptions {
    /// Take one option and its value; false when it is not one of these.
    pub fn take(
        &mut self,
        flag: &str,
        args: &mut dyn Iterator<Item = String>,
    ) -> Result<bool, String> {
        match flag {
            "--no-ui" => self.no_ui = true,
            "--overwrite" => self.overwrite = true,
            "--progress" => self.progress = true,
            "--render-sequence" | "--output" | "--size" | "--rate" | "--samples" | "--from"
            | "--to" | "--scene" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{flag} requires a value. See --help."))?;
                match flag {
                    "--render-sequence" => self.timeline = Some(value),
                    "--output" => self.output = Some(value.into()),
                    "--size" => {
                        let size = value.split_once(['x', 'X']).and_then(|(width, height)| {
                            let side = |text: &str| text.parse().ok().filter(|&side| side > 0);
                            Some([side(width)?, side(height)?])
                        });
                        self.size = Some(size.ok_or("--size needs pixels, such as 1920x1080.")?);
                    }
                    "--rate" => self.sequence.rate = value.parse()?,
                    "--samples" => {
                        self.sequence.samples = value
                            .parse()
                            .ok()
                            .filter(|count| SAMPLE_COUNTS.contains(count))
                            .ok_or("--samples needs 1, 4, 8 or 16.")?;
                    }
                    "--from" => self.sequence.from = seconds(flag, &value)?,
                    "--to" => self.sequence.to = Some(seconds(flag, &value)?),
                    _ => self.sequence.scene = Some(value),
                }
            }
            _ => return Ok(false),
        }
        if self.given.iter().any(|given| given == flag) {
            return Err(format!("Use one {flag}."));
        }
        self.given.push(flag.into());
        Ok(true)
    }

    /// Whether a run was asked for, once every option is read.
    pub fn check(&self) -> Result<bool, String> {
        if self.timeline.is_none() {
            return match self.given.first() {
                Some(flag) => Err(format!("{flag} requires --render-sequence.")),
                None => Ok(false),
            };
        }
        if self.output.is_none() {
            return Err("--render-sequence requires --output.".into());
        }
        Ok(true)
    }

    pub fn shows_ui(&self) -> bool {
        !self.no_ui
    }
}

/// Reads standard input on a thread of its own: `stop` ends the run. So does
/// the end of the input when a program reads the progress, as it is gone.
fn stop_requested(progress: bool) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let asked = Arc::clone(&stop);
    let _ = std::thread::Builder::new()
        .name("rot-render-input".into())
        .spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if line.trim().eq_ignore_ascii_case("stop") {
                    asked.store(true, Ordering::Release);
                    return;
                }
            }
            if progress {
                asked.store(true, Ordering::Release);
            }
        });
    stop
}

/// Render the sequence. Failing after some pictures is an error too; they
/// and their sound are whole.
pub fn execute(
    app: PlayerApp,
    tick: Duration,
    manifest: CreationManifest,
    options: RenderOptions,
) -> Result<(), String> {
    let folder = options.output.expect("checked");
    let found = inspect_folder(&folder)
        .map_err(|error| format!("{} cannot be used: {error}.", folder.display()))?;
    if !found.is_empty() && !options.overwrite {
        return Err(format!(
            "{} already holds files. Pass --overwrite to replace the pictures and sound of an earlier run.",
            folder.display()
        ));
    }
    let size = options.size.unwrap_or_else(|| {
        let size = manifest.player.effective_size();
        [size.width, size.height]
    });
    let mut sequence = options.sequence;
    sequence.timeline = options.timeline;
    let began = Instant::now();
    let mut stage = OffscreenGame::new(
        app,
        HostOptions {
            title: manifest.title,
            player_window: manifest.player,
            // The packaged player's framing of a scene without a Camera.
            player_window_controls: true,
            tick_duration: tick,
            initial_camera: manifest
                .initial_camera
                .map(|camera| camera.camera_state())
                .transpose()?,
            ..Default::default()
        },
        size,
    )?;
    let writer = SequenceWriter::new(&folder, size, options.overwrite)?;
    let stop = stop_requested(options.progress);
    let mut total = 0;
    let mut told = Instant::now();
    let mut report = |event: SequenceEvent| {
        let mut out = std::io::stdout().lock();
        // A reader that went away also ends the input, which stops the run.
        let _ = if options.progress {
            let line = serde_json::to_string(&event).expect("events serialize");
            writeln!(out, "{line}").and_then(|()| out.flush())
        } else {
            match event {
                SequenceEvent::Started { pictures, adapter } => {
                    total = pictures;
                    writeln!(out, "Rendering {pictures} pictures on {adapter}.")
                }
                SequenceEvent::Picture { index } if told.elapsed() >= Duration::from_secs(2) => {
                    told = Instant::now();
                    writeln!(out, "{} of {total}", index + 1)
                }
                _ => Ok(()),
            }
        };
    };
    let cancelled = || stop.load(Ordering::Acquire);
    let outcome = run(&mut stage, &sequence, writer, tick, &cancelled, &mut report);
    if !options.progress {
        if let Some(note) = &outcome.note {
            println!("{note}");
        }
        if outcome.pictures > 0 {
            println!(
                "Saved {} pictures and {:.3} s of sound in {}, in {:.1} s.",
                outcome.pictures,
                outcome.sound_frames as f64 / f64::from(SOUND_RATE),
                folder.display(),
                began.elapsed().as_secs_f64()
            );
            println!(
                "To join them with FFmpeg:\n{}",
                join_command(&folder, sequence.rate)
            );
        }
    }
    outcome.error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Option<RenderOptions>, String> {
        let mut args = line.split_whitespace().map(str::to_owned);
        let mut options = RenderOptions::default();
        while let Some(flag) = args.next() {
            assert!(options.take(&flag, &mut args)?, "{flag}");
        }
        Ok(options.check()?.then_some(options))
    }

    #[test]
    fn a_run_reads_its_options() {
        assert!(parse("").unwrap().is_none());
        let options = parse("--render-sequence Intro --output shots")
            .unwrap()
            .unwrap();
        assert_eq!(options.timeline.as_deref(), Some("Intro"));
        assert_eq!((options.size, options.sequence.samples), (None, 1));
        assert!(options.shows_ui() && !options.overwrite);
        let options = parse(
            "--render-sequence Intro --output shots --size 640x360 --rate 23.976 --samples 8 \
             --from 1.5 --to 3 --scene two.scene.json --no-ui --overwrite --progress",
        )
        .unwrap()
        .unwrap();
        assert_eq!(options.size, Some([640, 360]));
        assert_eq!(options.sequence.samples, 8);
        assert_eq!(
            (options.sequence.from, options.sequence.to),
            (1.5, Some(3.0))
        );
        assert!(!options.shows_ui() && options.overwrite && options.progress);
        for wrong in [
            "--output shots",
            "--render-sequence Intro",
            "--render-sequence",
            "--render-sequence Intro --output shots --size 640",
            "--render-sequence Intro --output shots --size 0x360",
            "--render-sequence Intro --output shots --samples 3",
            "--render-sequence Intro --output shots --rate 0",
            "--render-sequence Intro --output shots --from -1",
            "--render-sequence Intro --output shots --rate 24 --rate 25",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }
}

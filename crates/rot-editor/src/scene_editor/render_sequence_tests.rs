//! Render Sequence follows its process: what it says, how it stops, and
//! what is left to say when it fails.
use super::*;

fn request(folder: &Path) -> Request {
    Request {
        timeline: "director-timeline".into(),
        folder: folder.to_owned(),
        size: [320, 180],
        rate: "23.976".into(),
        samples: 8,
        range: None,
        show_ui: true,
        replace: false,
    }
}

#[test]
fn the_window_s_choices_become_the_player_s_options() {
    let words = |request: &Request| -> Vec<String> {
        let command = command(Path::new("rot-player"), Path::new("/g/game.json"), request);
        let words = command.get_args();
        words
            .map(|word| word.to_string_lossy().into_owned())
            .collect()
    };
    let mut wanted = request(Path::new("/out"));
    let plain = "--creation /g/game.json --render-sequence director-timeline --output /out \
                 --size 320x180 --rate 23.976 --samples 8 --progress";
    assert_eq!(words(&wanted).join(" "), plain);
    wanted.range = Some([0.5, 2.25]);
    wanted.show_ui = false;
    wanted.replace = true;
    assert_eq!(
        words(&wanted).join(" "),
        format!("{plain} --from 0.5 --to 2.25 --no-ui --overwrite")
    );
}

/// The stand-in process is a shell script, which Windows does not have.
#[cfg(unix)]
mod process {
    use super::*;

    fn run(folder: &Path, script: &str) -> Job {
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(script);
        let log = folder.join("render.log");
        Job::run(folder.to_owned(), || {}, move |_| Ok((command, log))).unwrap()
    }

    /// Follow a run to its end; `each` sees it after every read.
    fn end(job: &mut Job, mut each: impl FnMut(&mut Job)) -> Finished {
        loop {
            if let Some(finished) = job.poll() {
                return finished;
            }
            each(job);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The lines the player prints, from the type both sides share.
    fn line(event: &SequenceEvent) -> String {
        format!("echo '{}'", serde_json::to_string(event).unwrap())
    }

    #[test]
    fn a_run_reports_its_pictures_and_its_end() {
        let folder = tempfile::tempdir().unwrap();
        let mut png = png::Encoder::new(
            std::fs::File::create(folder.path().join(picture_file(0))).unwrap(),
            1280,
            2,
        );
        png.set_color(png::ColorType::Rgb);
        png.set_depth(png::BitDepth::Eight);
        let row: Vec<u8> = (0..1280 * 2).flat_map(|_| [200, 100, 0]).collect();
        png.write_header().unwrap().write_image_data(&row).unwrap();
        let script = [
            line(&SequenceEvent::Started {
                pictures: 2,
                adapter: "test".into(),
            }),
            "echo not one of its lines".into(),
            line(&SequenceEvent::Picture { index: 0 }),
            line(&SequenceEvent::Picture { index: 1 }),
            line(&SequenceEvent::Ended {
                pictures: 2,
                note: Some("The Timeline starts again.".into()),
                error: None,
            }),
        ]
        .join("\n");
        let mut job = run(folder.path(), &script);
        let mut shown = None;
        let finished = end(&mut job, |job| {
            if let Some(picture) = job.picture.take() {
                shown = Some(picture);
            }
        });
        let (index, image) = shown.or(job.picture.take()).expect("a picture is shown");
        assert_eq!((index, image.size), (0, [640, 1]));
        assert_eq!(image.pixels[0], egui::Color32::from_rgb(200, 100, 0));
        assert_eq!((job.total, job.done), (Some(2), 2));
        assert_eq!(job.fraction(), 1.0);
        assert_eq!(
            finished,
            Finished {
                pictures: 2,
                note: Some("The Timeline starts again.".into()),
                error: None,
            }
        );
    }

    #[test]
    fn a_stopped_run_ends_itself_and_says_what_it_kept() {
        let folder = tempfile::tempdir().unwrap();
        let started = line(&SequenceEvent::Started {
            pictures: 3,
            adapter: "test".into(),
        });
        let ended = line(&SequenceEvent::Ended {
            pictures: 1,
            note: Some("Cancelled.".into()),
            error: None,
        });
        // It waits for the word, as the player does.
        let script = format!("{started}\nread word\n[ \"$word\" = stop ] && {ended}");
        let mut job = run(folder.path(), &script);
        let finished = end(&mut job, |job| {
            if job.total.is_some() {
                job.stop();
                assert!(job.stopping());
            }
        });
        assert_eq!(finished.note.as_deref(), Some("Cancelled."));
        assert_eq!(finished.error, None);
    }

    #[test]
    fn a_run_that_dies_gives_its_last_words() {
        let folder = tempfile::tempdir().unwrap();
        for (script, reason) in [
            (
                "echo first >&2; echo 'No adapter.' >&2; exit 3",
                "No adapter.",
            ),
            (
                "echo 'Rot Engine player: No disk.' >&2; echo 'See --help.' >&2; exit 2",
                "No disk.",
            ),
        ] {
            let mut job = run(folder.path(), script);
            let finished = end(&mut job, |_| {});
            assert_eq!(finished.error.as_deref(), Some(reason));
        }
        let mut silent = run(folder.path(), "exit 3");
        let finished = end(&mut silent, |_| {});
        assert_eq!(
            finished.error.as_deref(),
            Some(Text::RenderSequenceLost.plain())
        );
    }
}

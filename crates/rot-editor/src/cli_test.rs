//! `rot-editor --test`: run the saved Play Check of every scene in a project,
//! and the tests in its `Tests` folder, from a terminal, script or CI job without opening a window. The run is the
//! Play Checks dialog's Run All (`scene_editor::play_check_suite`); this
//! module reads the arguments and reports the result.
use crate::scene_editor::play_check_suite::{self as suite, Progress};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

const USAGE: &str = "Usage: rot-editor --test PROJECT [--scene FILE] [--json]

  --test PROJECT   the project folder whose Play Checks and Tests/*.lua are run
  --scene FILE     run only what starts in this scene, e.g. level-1.scene.json
  --json           print one JSON object on stdout instead of the text report

Exit codes: 0 nothing failed, 1 a check or test failed or a check is out of date, 2 bad arguments,
3 project or scene unreadable, 130 interrupted.
";
const EXIT_FAILED: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_INTERRUPTED: u8 = 130;

#[derive(Debug, PartialEq, Eq)]
struct Arguments {
    project: PathBuf,
    scene: Option<String>,
    json: bool,
}

/// Whether the command line asks for a headless Play Check run.
pub(crate) fn requested(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--test")
}

fn parse(args: &[String]) -> Result<Arguments, String> {
    let mut project = None;
    let mut scene = None;
    let mut json = false;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--test" => &mut project,
            "--scene" => &mut scene,
            "--json" if !json => {
                json = true;
                continue;
            }
            "--json" => return Err("--json is repeated".into()),
            other => return Err(format!("unknown argument: {other}")),
        };
        if slot.is_some() {
            return Err(format!("{flag} is repeated"));
        }
        match args.next() {
            Some(value) if !value.is_empty() && !value.starts_with('-') => {
                *slot = Some(value.clone())
            }
            _ => return Err(format!("{flag} needs a value")),
        }
    }
    let project = project.ok_or("--test needs a project folder")?;
    if let Some(scene) = &scene {
        let plain = Path::new(scene).file_name().and_then(|name| name.to_str());
        if plain != Some(scene.as_str()) {
            return Err(format!(
                "--scene names a file in the project folder, not a path: {scene}"
            ));
        }
    }
    Ok(Arguments {
        project: PathBuf::from(project),
        scene,
        json,
    })
}

/// Run `rot-editor --test …` and return the process exit code.
pub(crate) fn run(args: &[String]) -> ExitCode {
    let cancel = Arc::new(AtomicBool::new(false));
    let interrupt = cancel.clone();
    if parse(args).is_ok() {
        if let Err(error) = ctrlc::set_handler(move || {
            interrupt.store(true, Ordering::Relaxed);
            eprintln!("Cancelling the Play Checks…");
        }) {
            eprintln!("warning: Ctrl+C will stop without a report: {error}");
        }
    }
    let code = run_with(
        args,
        &cancel,
        None,
        &mut std::io::stdout().lock(),
        // Not locked: Ctrl+C and worker threads write there too.
        &mut std::io::stderr(),
    );
    ExitCode::from(code)
}

/// The command with its output streams and scratch folder supplied, so tests
/// can run it in-process.
fn run_with(
    args: &[String],
    cancel: &Arc<AtomicBool>,
    scratch: Option<&Path>,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let arguments = match parse(args) {
        Ok(arguments) => arguments,
        Err(error) => {
            let _ = writeln!(err, "rot-editor: {error}\n\n{USAGE}");
            return EXIT_USAGE;
        }
    };
    let result = suite::run_project(
        &arguments.project,
        arguments.scene.as_deref(),
        scratch,
        cancel,
        |step| match step {
            Progress::Started { index, total, name } => {
                let _ = write!(err, "[{} of {total}] {name}", index + 1);
            }
            Progress::Finished(status) => {
                let _ = writeln!(err, " · {}", status.label());
            }
        },
    );
    let suite = match result {
        Ok(suite) => suite,
        Err(error) => {
            let _ = writeln!(err, "rot-editor: {}", error.message);
            if arguments.json {
                let _ = writeln!(
                    out,
                    "{}",
                    serde_json::json!({"error": {"exit": error.exit, "message": error.message}})
                );
            }
            return error.exit;
        }
    };
    for warning in &suite.warnings {
        let _ = writeln!(err, "warning: {warning}");
    }
    let _ = if arguments.json {
        writeln!(out, "{}", suite.json())
    } else {
        write!(out, "{}", suite.text())
    };
    if suite.cancelled {
        EXIT_INTERRUPTED
    } else if suite.failed() {
        EXIT_FAILED
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn test_arguments_parse_the_documented_forms() {
        assert!(requested(&args("--json --test p")));
        assert!(!requested(&args("--scene a.scene.json")));
        assert_eq!(
            parse(&args("--test game")).unwrap(),
            Arguments {
                project: "game".into(),
                scene: None,
                json: false,
            }
        );
        assert_eq!(
            parse(&args("--scene level-1.scene.json --json --test game")).unwrap(),
            Arguments {
                project: "game".into(),
                scene: Some("level-1.scene.json".into()),
                json: true,
            }
        );
    }

    #[test]
    fn test_argument_errors_are_named() {
        let error = |line: &str| parse(&args(line)).unwrap_err();
        assert_eq!(error("--test"), "--test needs a value");
        assert_eq!(error("--test --json"), "--test needs a value");
        assert_eq!(error("--test p --test q"), "--test is repeated");
        assert_eq!(error("--test p --json --json"), "--json is repeated");
        assert_eq!(error("--test p --scene"), "--scene needs a value");
        assert_eq!(
            error("--test p --scene a.scene.json --scene b.scene.json"),
            "--scene is repeated"
        );
        assert_eq!(
            error("--test p --scene levels/a.scene.json"),
            "--scene names a file in the project folder, not a path: levels/a.scene.json"
        );
        assert_eq!(
            error("--json --scene a.scene.json"),
            "--test needs a project folder"
        );
        assert_eq!(error("--test p --out x"), "unknown argument: --out");
        assert_eq!(error("--test p extra"), "unknown argument: extra");
    }

    #[test]
    fn bad_arguments_exit_2_with_the_usage() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let cancel = Arc::new(AtomicBool::new(false));
        let code = run_with(&args("--test p --bogus"), &cancel, None, &mut out, &mut err);
        assert_eq!(code, EXIT_USAGE);
        assert!(out.is_empty());
        let err = String::from_utf8(err).unwrap();
        assert!(err.contains("unknown argument: --bogus"), "{err}");
        assert!(err.contains("Usage: rot-editor --test PROJECT"), "{err}");
    }

    fn run_in_process(line: &str, scratch: &Path, cancel: bool) -> (u8, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let cancel = Arc::new(AtomicBool::new(cancel));
        let code = run_with(&args(line), &cancel, Some(scratch), &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn exit_codes_follow_the_checks() {
        let project = crate::scene_editor::play_check_suite::tests::three_scenes();
        let root = project.root.display().to_string();
        let scratch = project.folder.path();
        let (code, out, err) = run_in_process(&format!("--test {root}"), scratch, false);
        assert_eq!(code, EXIT_FAILED, "{out}{err}");
        assert!(out.starts_with("Passed        a-pass.scene.json"), "{out}");
        assert!(
            out.ends_with("1 passed, 1 failed, 1 without a check\n"),
            "{out}"
        );
        assert_eq!(out.lines().count(), 4, "one line per scene and a summary");
        assert!(
            err.contains("[2 of 3] b-fail.scene.json · Failed\n"),
            "{err}"
        );

        let passing = format!("--test {root} --scene a-pass.scene.json");
        assert_eq!(run_in_process(&passing, scratch, false).0, 0);
        let unchecked = format!("--test {root} --scene c-none.scene.json");
        assert_eq!(
            run_in_process(&unchecked, scratch, false).0,
            0,
            "no check is not a failure"
        );
        let (code, _, err) = run_in_process(&format!("--test {root}"), scratch, true);
        assert_eq!(code, EXIT_INTERRUPTED, "{err}");
        let missing = format!("--test {root} --scene z.scene.json");
        let (code, _, err) = run_in_process(&missing, scratch, false);
        assert_eq!(code, suite::EXIT_UNREADABLE);
        assert!(err.contains("no scene named z.scene.json"), "{err}");
        let gone = format!("--test {root}/missing --json");
        let (code, out, _) = run_in_process(&gone, scratch, false);
        assert_eq!(code, suite::EXIT_UNREADABLE);
        let error: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(error["error"]["exit"], 3);
    }

    #[test]
    fn json_report_is_one_object_with_each_scene() {
        let project = crate::scene_editor::play_check_suite::tests::three_scenes();
        let line = format!("--json --test {}", project.root.display());
        let (code, out, _) = run_in_process(&line, project.folder.path(), false);
        assert_eq!(code, EXIT_FAILED);
        assert_eq!(out.lines().count(), 1, "{out}");
        let report: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            report["summary"],
            serde_json::json!({"scenes": 3, "passed": 1, "failed": 1, "no_check": 1})
        );
        assert_eq!(report["tests"], serde_json::json!([]));
        assert_eq!(report["total"], 3);
        assert_eq!(report["cancelled"], false);
        let scenes = report["scenes"].as_array().unwrap();
        let fields = |index: usize| {
            let mut keys: Vec<_> = scenes[index].as_object().unwrap().keys().cloned().collect();
            keys.sort();
            keys
        };
        assert_eq!(
            fields(0),
            ["check", "completed_tick", "report", "scene", "status"]
        );
        assert_eq!(scenes[0]["status"], "passed");
        assert_eq!(scenes[1]["status"], "failed");
        assert_eq!(
            scenes[1]["failures"],
            serde_json::json!([{
                "assertion": 1, "selection": "Completed Tick", "expected": "5", "actual": "3",
                "tick": 3
            }])
        );
        assert_eq!(scenes[1]["report"]["status"], "assertion_failed");
        assert_eq!(fields(2), ["scene", "status"]);
        assert_eq!(scenes[2]["status"], "no_check");
    }

    fn copy(source: &Path, target: &Path) {
        std::fs::create_dir_all(target).unwrap();
        for entry in std::fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            let destination = target.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &destination);
            } else {
                std::fs::copy(entry.path(), destination).unwrap();
            }
        }
    }

    #[test]
    fn the_button_counters_tests_pass_until_a_number_in_them_changes() {
        let scratch = crate::scene_editor::play_check_suite::tests::scratch();
        let project = scratch.path().join("Button Counter");
        let sample =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/button-counter");
        copy(&sample, &project);
        let line = ["--test".to_owned(), project.display().to_string()];
        let run = || {
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let cancel = Arc::new(AtomicBool::new(false));
            let code = run_with(&line, &cancel, Some(scratch.path()), &mut out, &mut err);
            (code, String::from_utf8(out).unwrap())
        };
        let (code, out) = run();
        assert_eq!(code, 0, "{out}");
        assert!(
            out.ends_with("2 passed, 0 failed, 2 without a check\n"),
            "{out}"
        );

        let file = project.join("Tests/counter.lua");
        let text = std::fs::read_to_string(&file).unwrap();
        let changed = text.replacen(
            "t:variable(\"presses\"), 3",
            "t:variable(\"presses\"), 4",
            1,
        );
        assert_ne!(changed, text);
        std::fs::write(&file, changed).unwrap();
        let (code, out) = run();
        assert_eq!(code, EXIT_FAILED, "{out}");
        assert!(out.contains("presses: expected 4, got 3"), "{out}");
    }

    #[test]
    fn a_failing_test_exits_1_and_its_repair_0() {
        let project = crate::scene_editor::play_check_suite::tests::Project::new();
        project.scene("hall", None);
        std::fs::create_dir(project.root.join("Tests")).unwrap();
        let line = format!("--test {} --json", project.root.display());
        let run = |ticks: u32| {
            let text = format!(
                "return {{ scene = 'hall.scene.json', tests = {{ Waits = function(t)\n\
                 t:wait_ticks(3) t:expect_equal(t:tick(), {ticks}) end }} }}"
            );
            std::fs::write(project.root.join("Tests/hall.lua"), text).unwrap();
            let (code, out, err) = run_in_process(&line, project.folder.path(), false);
            (
                code,
                serde_json::from_str::<serde_json::Value>(&out).unwrap(),
                err,
            )
        };
        let (code, report, err) = run(3);
        assert_eq!(code, 0, "{report}");
        assert!(
            err.contains("[2 of 2] Tests/hall.lua · Waits · Passed\n"),
            "{err}"
        );
        let (code, report, _) = run(4);
        assert_eq!(code, EXIT_FAILED, "{report}");
        assert_eq!(report["tests"][0]["line"], 2);
        assert_eq!(report["tests"][0]["expected"], "4");
        assert_eq!(report["tests"][0]["actual"], "3");
    }

    /// Runs the built binary on a copy of Canopy Crossing. Build it first:
    /// `cargo build -p rot-editor`, then
    /// `cargo test -p rot-editor real_binary -- --ignored`.
    #[test]
    #[ignore = "runs target/<profile>/rot-editor; build it first"]
    fn real_binary_tests_a_sample_copy() {
        let exe = std::env::current_exe().unwrap();
        let exe = exe
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .join(format!("rot-editor{}", std::env::consts::EXE_SUFFIX));
        assert!(exe.is_file(), "build {} first", exe.display());
        let scratch = crate::scene_editor::play_check_suite::tests::scratch();
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
        let project = scratch.path().join("Canopy Crossing");
        copy(&sample, &project);
        let listing = |root: &Path| {
            let mut files = Vec::new();
            let mut pending = vec![root.to_owned()];
            while let Some(dir) = pending.pop() {
                for entry in std::fs::read_dir(dir).unwrap() {
                    let entry = entry.unwrap();
                    if entry.file_type().unwrap().is_dir() {
                        pending.push(entry.path());
                    } else {
                        let meta = entry.metadata().unwrap();
                        files.push((entry.path(), meta.len(), meta.modified().unwrap()));
                    }
                }
            }
            files.sort();
            files
        };
        let before = listing(&project);
        let output = std::process::Command::new(&exe)
            .arg("--test")
            .arg(&project)
            .arg("--json")
            .env("TMPDIR", scratch.path())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(0), "{stdout}\n{stderr}");
        let report: serde_json::Value = serde_json::from_str(&stdout).unwrap();
        let level = report["scenes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|scene| scene["scene"] == "level-1.scene.json")
            .unwrap();
        assert_eq!(level["status"], "passed", "{level}");
        assert_eq!(report["summary"]["failed"], 0);
        assert_eq!(listing(&project), before, "the run changed the project");
    }
}

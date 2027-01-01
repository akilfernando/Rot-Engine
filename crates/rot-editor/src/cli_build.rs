//! `rot-editor --build`: build a project's game from a terminal, script or CI
//! job without opening a window. The build itself is the Build dialog's code
//! (`scene_editor::build_project`); this module reads the arguments and
//! reports what was made.
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

use crate::build_size::{size, SizeReport};

const USAGE: &str =
    "Usage: rot-editor --build PROJECT --out DESTINATION [--format folder|archive] [--development]
                  [--scripts run|skip] [--json]
       rot-editor --build PROJECT --config NAME [--out DESTINATION] [...]

  --build PROJECT     the project folder to build (its saved scenes and settings)
  --config NAME       a build configuration from Project Settings; other flags win over it
  --out DESTINATION   the new build folder, or the .tar.gz file for --format archive;
                      a configuration with an output folder does not need it
  --format FORMAT     folder (default) or archive (Linux only)
  --development       a Development Build: the game opens with its development controls
  --scripts CHOICE    run or skip the project's import and build scripts; needed when
                      it has any. run allows them for this build only
  --json              print one JSON object on stdout instead of the text report

Exit codes: 0 built, 1 build failed, 2 bad arguments, 3 project or scene unreadable,
4 destination exists or cannot be written, 5 player missing, 130 interrupted.
";
const EXIT_USAGE: u8 = 2;

#[derive(Debug, PartialEq, Eq)]
struct Arguments {
    project: PathBuf,
    config: Option<String>,
    out: Option<PathBuf>,
    /// The format asked for; `None` leaves it to the configuration.
    archive: Option<bool>,
    development: bool,
    json: bool,
    /// Whether the project's own scripts run; `None` when not said.
    scripts: Option<bool>,
}

/// Whether the command line asks for a headless build.
pub(crate) fn requested(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--build")
}

fn parse(args: &[String]) -> Result<Arguments, String> {
    let mut project = None;
    let mut out = None;
    let mut config = None;
    let mut format = None;
    let mut scripts = None;
    let mut json = false;
    let mut development = false;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--build" => &mut project,
            "--out" => &mut out,
            "--config" => &mut config,
            "--format" => &mut format,
            "--scripts" => &mut scripts,
            "--json" if !json => {
                json = true;
                continue;
            }
            "--json" => return Err("--json is repeated".into()),
            "--development" if !development => {
                development = true;
                continue;
            }
            "--development" => return Err("--development is repeated".into()),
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
    let project = project.ok_or("--build needs a project folder")?;
    if out.is_none() && config.is_none() {
        return Err("--out is required".into());
    }
    let archive = match format.as_deref() {
        None => None,
        Some("folder") => Some(false),
        #[cfg(target_os = "linux")]
        Some("archive") => Some(true),
        #[cfg(not(target_os = "linux"))]
        Some("archive") => return Err("--format archive is available on Linux only".into()),
        Some(other) => return Err(format!("--format must be folder or archive, not {other}")),
    };
    let scripts = match scripts.as_deref() {
        None => None,
        Some("run") => Some(true),
        Some("skip") => Some(false),
        Some(other) => return Err(format!("--scripts must be run or skip, not {other}")),
    };
    Ok(Arguments {
        project: PathBuf::from(project),
        config,
        out: out.map(PathBuf::from),
        archive,
        development,
        json,
        scripts,
    })
}

/// The dialog names an archive the same way when its format is chosen.
fn named(out: PathBuf, archive: bool) -> PathBuf {
    if !archive || out.as_os_str().to_string_lossy().ends_with(".tar.gz") {
        return out;
    }
    let mut out = out.into_os_string();
    out.push(".tar.gz");
    out.into()
}

fn build(
    arguments: &Arguments,
    player: &Path,
    cancel: &Arc<AtomicBool>,
    progress: impl FnMut(&str),
) -> Result<crate::scene_editor::ProjectBuild, crate::scene_editor::ProjectBuildError> {
    use crate::scene_editor::{build_project_with, BuildRun, ConfiguredProject};
    let absolute = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let project = absolute(&arguments.project);
    let run = BuildRun {
        cancel: cancel.clone(),
        scripts: arguments.scripts,
    };
    let Some(config) = &arguments.config else {
        let archive = arguments.archive.unwrap_or(false);
        let out = arguments.out.clone().expect("--out without --config");
        return build_project_with(
            &project,
            &absolute(&named(out, archive)),
            archive,
            arguments.development,
            player,
            &run,
            progress,
        );
    };
    let configured = ConfiguredProject::open(&project, config)?;
    let archive = arguments.archive.unwrap_or(configured.archive);
    let development = arguments.development || configured.development;
    let out = match &arguments.out {
        Some(out) => absolute(out),
        None => configured.output()?,
    };
    configured.build(
        &named(out, archive),
        archive,
        development,
        player,
        &run,
        progress,
    )
}

/// Run `rot-editor --build …` and return the process exit code.
pub(crate) fn run(args: &[String]) -> ExitCode {
    let arguments = match parse(args) {
        Ok(arguments) => arguments,
        Err(error) => {
            eprintln!("rot-editor: {error}\n\n{USAGE}");
            return ExitCode::from(EXIT_USAGE);
        }
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let interrupt = cancel.clone();
    if let Err(error) = ctrlc::set_handler(move || {
        eprintln!("Cancelling the build…");
        interrupt.store(true, Ordering::Relaxed);
    }) {
        eprintln!("warning: Ctrl+C will stop without cleaning up: {error}");
    }
    let started = Instant::now();
    let built = crate::scene_editor::installed_player()
        .and_then(|player| build(&arguments, &player, &cancel, |line| eprintln!("{line}")));
    let build = match built {
        Ok(build) => build,
        Err(error) => {
            eprintln!("rot-editor: {}", error.message);
            if arguments.json {
                println!(
                    "{}",
                    json!({"error": {"code": error.code, "exit": error.exit, "message": error.message}})
                );
            }
            return ExitCode::from(error.exit);
        }
    };
    let seconds = started.elapsed().as_secs_f64();
    for warning in build.warnings() {
        eprintln!("warning: {warning}");
    }
    match report(&build, seconds) {
        Ok(report) if arguments.json => println!("{report}"),
        Ok(report) => print!("{}", text(&report)),
        Err(error) => {
            eprintln!(
                "rot-editor: built {}, but couldn't list it: {error}",
                build.path.display()
            );
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

fn report(
    build: &crate::scene_editor::ProjectBuild,
    seconds: f64,
) -> std::io::Result<serde_json::Value> {
    let sizes = SizeReport::read(&build.path, build.archive)?;
    let largest = sizes
        .largest
        .iter()
        .map(|(path, bytes)| json!({"path": path, "bytes": bytes}))
        .collect::<Vec<_>>();
    let mut report = json!({
        "destination": build.path.display().to_string(),
        "format": if build.archive { "archive" } else { "folder" },
        "development": build.development,
        "scenes": build.scenes,
        "files": sizes.files,
        "bytes": sizes.bytes,
        "largest": largest,
        "seconds": (seconds * 100.0).round() / 100.0,
    });
    if let (files @ 1.., bytes) = sizes.languages {
        report["language_files"] = json!(files);
        report["language_bytes"] = json!(bytes);
    }
    if let Some(addressed) = &sizes.addressed {
        report["addressed_files"] = json!(addressed.files);
        report["addressed_bytes"] = json!(addressed.bytes);
        report["addressed"] = (addressed.assets.iter())
            .map(|(address, bytes)| json!({"address": address, "bytes": bytes}))
            .collect();
    }
    if let Some(name) = &build.configuration {
        report["configuration"] = json!(name);
    }
    if build.archive {
        report["archive_bytes"] = std::fs::metadata(&build.path)?.len().into();
    }
    let warnings = build.warnings();
    if !warnings.is_empty() {
        report["warnings"] = json!(warnings);
    }
    Ok(report)
}

fn text(report: &serde_json::Value) -> String {
    let number = |key: &str| report[key].as_u64().unwrap_or_default();
    let development = if report["development"] == true {
        " (development)"
    } else {
        ""
    };
    let mut text = format!(
        "Built {}\n  Format   {}{development}\n  Scenes   {}\n  Files    {} ({})\n",
        report["destination"].as_str().unwrap_or_default(),
        report["format"].as_str().unwrap_or_default(),
        number("scenes"),
        number("files"),
        size(number("bytes")),
    );
    if let Some(name) = report["configuration"].as_str() {
        text.push_str(&format!("  Config   {name}\n"));
    }
    if let Some(bytes) = report["language_bytes"].as_u64() {
        text.push_str(&format!(
            "  Language {} files ({}) used by language\n",
            number("language_files"),
            size(bytes)
        ));
    }
    if let Some(bytes) = report["addressed_bytes"].as_u64() {
        text.push_str(&format!(
            "  Address  {} files ({}) only by address\n",
            number("addressed_files"),
            size(bytes)
        ));
        let assets = report["addressed"]
            .as_array()
            .map_or(&[][..], Vec::as_slice);
        for asset in assets.iter().take(crate::build_size::LARGEST) {
            text.push_str(&format!(
                "           {:>9}  {}\n",
                size(asset["bytes"].as_u64().unwrap_or_default()),
                asset["address"].as_str().unwrap_or_default()
            ));
        }
        if let more @ 1.. = assets.len().saturating_sub(crate::build_size::LARGEST) {
            text.push_str(&format!("           and {more} more\n"));
        }
    }
    if let Some(bytes) = report["archive_bytes"].as_u64() {
        text.push_str(&format!("  Archive  {}\n", size(bytes)));
    }
    for (index, file) in report["largest"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        let label = if index == 0 { "Largest" } else { "" };
        text.push_str(&format!(
            "  {label:<8} {:>9}  {}\n",
            size(file["bytes"].as_u64().unwrap_or_default()),
            file["path"].as_str().unwrap_or_default()
        ));
    }
    text.push_str(&format!(
        "  Time     {:.1} s\n",
        report["seconds"].as_f64().unwrap_or_default()
    ));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn build_arguments_parse_the_documented_forms() {
        assert!(requested(&args("--out x --build p")));
        assert!(!requested(&args("--scene a.json")));
        assert_eq!(
            parse(&args("--build game --out dist/game")).unwrap(),
            Arguments {
                project: "game".into(),
                config: None,
                out: Some("dist/game".into()),
                archive: None,
                development: false,
                json: false,
                scripts: None,
            }
        );
        let parsed = parse(&args("--json --out dist/game --format folder --build game")).unwrap();
        assert!(parsed.json && parsed.archive == Some(false));
        #[cfg(target_os = "linux")]
        {
            let archive = parse(&args("--build game --out dist/game --format archive")).unwrap();
            assert_eq!(archive.archive, Some(true));
        }
        assert_eq!(
            named("dist/game".into(), true),
            PathBuf::from("dist/game.tar.gz")
        );
        assert_eq!(named("g.tar.gz".into(), true), PathBuf::from("g.tar.gz"));
        assert_eq!(named("dist/game".into(), false), PathBuf::from("dist/game"));
    }

    #[test]
    fn a_configuration_makes_the_destination_optional() {
        let parsed = parse(&args("--build game --config Demo --json")).unwrap();
        assert_eq!(parsed.config.as_deref(), Some("Demo"));
        assert_eq!((parsed.out, parsed.archive), (None, None));
        let error = |line: &str| parse(&args(line)).unwrap_err();
        assert_eq!(error("--build game --config"), "--config needs a value");
        assert_eq!(
            error("--build p --config A --config B"),
            "--config is repeated"
        );
        let report = json!({
            "destination": "/out/game", "format": "folder", "configuration": "Demo",
            "scenes": 1, "files": 1, "bytes": 900, "seconds": 0.5, "largest": [],
        });
        assert!(text(&report).contains("  Config   Demo\n"));
    }

    #[test]
    fn project_scripts_run_or_are_skipped_by_name() {
        let parsed = |choice: &str| {
            parse(&args(&format!("--build p --out x --scripts {choice}")))
                .map(|arguments| arguments.scripts)
        };
        assert_eq!(parsed("run"), Ok(Some(true)));
        assert_eq!(parsed("skip"), Ok(Some(false)));
        assert_eq!(
            parsed("yes").unwrap_err(),
            "--scripts must be run or skip, not yes"
        );
        assert_eq!(parsed("").unwrap_err(), "--scripts needs a value");
        assert_eq!(
            parsed("run --scripts skip").unwrap_err(),
            "--scripts is repeated"
        );
    }

    #[test]
    fn development_builds_are_asked_for_by_flag_only() {
        assert!(
            parse(&args("--build game --out dist/game --development"))
                .unwrap()
                .development
        );
        assert!(
            !parse(&args("--build game --out dist/game"))
                .unwrap()
                .development
        );
        assert_eq!(
            parse(&args("--build p --out x --development --development")).unwrap_err(),
            "--development is repeated"
        );
        let report = json!({
            "destination": "/out/game", "format": "folder", "development": true, "scenes": 1,
            "files": 1, "bytes": 900, "seconds": 0.5,
            "largest": [{"path": "application", "bytes": 900}],
        });
        assert!(text(&report).contains("  Format   folder (development)\n"));
    }

    /// A build that leaves project scenes out says so in `--json` (P5B-118).
    #[test]
    fn a_build_that_leaves_scenes_out_reports_one_warning() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("application"), b"player").unwrap();
        let mut build = crate::scene_editor::ProjectBuild {
            path: folder.path().to_owned(),
            archive: false,
            development: false,
            configuration: None,
            scenes: 1,
            left_out: vec!["Room 2.scene.json".into()],
            missing_prefabs: Vec::new(),
            check_warning: None,
            script_warnings: Vec::new(),
        };
        let report = report(&build, 0.5).unwrap();
        let warnings = report["warnings"].as_array().expect("a warnings list");
        assert_eq!(warnings.len(), 1);
        let warning = warnings[0].as_str().unwrap();
        assert!(warning.contains("Room 2.scene.json"), "{warning}");
        assert!(warning.contains("Scenes in Build"), "{warning}");
        build.left_out.clear();
        assert!(report_of(&build).get("warnings").is_none());
    }

    fn report_of(build: &crate::scene_editor::ProjectBuild) -> serde_json::Value {
        report(build, 0.5).unwrap()
    }

    #[test]
    fn build_argument_errors_are_named() {
        let error = |line: &str| parse(&args(line)).unwrap_err();
        assert_eq!(error("--build"), "--build needs a value");
        assert_eq!(error("--build --out x"), "--build needs a value");
        assert_eq!(error("--out x --build p --out y"), "--out is repeated");
        assert_eq!(error("--build p --build q --out x"), "--build is repeated");
        assert_eq!(
            error("--build p --out x --json --json"),
            "--json is repeated"
        );
        assert_eq!(error("--build p"), "--out is required");
        assert_eq!(error("--out x --json --build"), "--build needs a value");
        assert_eq!(
            error("--build p --out x --format zip"),
            "--format must be folder or archive, not zip"
        );
        assert_eq!(
            error("--build p --out x --format"),
            "--format needs a value"
        );
        assert_eq!(
            error("--build p --out x --scene s.json"),
            "unknown argument: --scene"
        );
        assert_eq!(error("--build p --out x extra"), "unknown argument: extra");
        #[cfg(not(target_os = "linux"))]
        assert_eq!(
            error("--build p --out x --format archive"),
            "--format archive is available on Linux only"
        );
    }

    #[test]
    fn build_report_text_lists_sizes_and_largest_files() {
        let report = json!({
            "destination": "/out/game", "format": "folder", "scenes": 4, "files": 3,
            "bytes": 2_500_000, "seconds": 1.26,
            "largest": [{"path": "application", "bytes": 2_000_000}, {"path": "creation.json", "bytes": 900}],
        });
        assert_eq!(
            text(&report),
            "Built /out/game\n  Format   folder\n  Scenes   4\n  Files    3 (2.5 MB)\n  Largest     2.0 MB  application\n               900 B  creation.json\n  Time     1.3 s\n"
        );
    }
}

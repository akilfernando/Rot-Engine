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

const USAGE: &str =
    "Usage: rot-editor --build PROJECT --out DESTINATION [--format folder|archive] [--json]

  --build PROJECT     the project folder to build (its saved scenes and settings)
  --out DESTINATION   the new build folder, or the .tar.gz file for --format archive
  --format FORMAT     folder (default) or archive (Linux only)
  --json              print one JSON object on stdout instead of the text report

Exit codes: 0 built, 1 build failed, 2 bad arguments, 3 project or scene unreadable,
4 destination exists or cannot be written, 5 player missing, 130 interrupted.
";
const EXIT_USAGE: u8 = 2;
const LARGEST: usize = 5;

#[derive(Debug, PartialEq, Eq)]
struct Arguments {
    project: PathBuf,
    out: PathBuf,
    archive: bool,
    json: bool,
}

/// Whether the command line asks for a headless build.
pub(crate) fn requested(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--build")
}

fn parse(args: &[String]) -> Result<Arguments, String> {
    let mut project = None;
    let mut out = None;
    let mut format = None;
    let mut json = false;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--build" => &mut project,
            "--out" => &mut out,
            "--format" => &mut format,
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
    let project = project.ok_or("--build needs a project folder")?;
    let out = out.ok_or("--out is required")?;
    let archive = match format.as_deref() {
        None | Some("folder") => false,
        #[cfg(target_os = "linux")]
        Some("archive") => true,
        #[cfg(not(target_os = "linux"))]
        Some("archive") => return Err("--format archive is available on Linux only".into()),
        Some(other) => return Err(format!("--format must be folder or archive, not {other}")),
    };
    let mut out = out;
    // The dialog names an archive the same way when its format is chosen.
    if archive && !out.ends_with(".tar.gz") {
        out.push_str(".tar.gz");
    }
    Ok(Arguments {
        project: PathBuf::from(project),
        out: PathBuf::from(out),
        archive,
        json,
    })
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
    let absolute = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let cancel = Arc::new(AtomicBool::new(false));
    let interrupt = cancel.clone();
    if let Err(error) = ctrlc::set_handler(move || {
        eprintln!("Cancelling the build…");
        interrupt.store(true, Ordering::Relaxed);
    }) {
        eprintln!("warning: Ctrl+C will stop without cleaning up: {error}");
    }
    let started = Instant::now();
    let built = crate::scene_editor::installed_player().and_then(|player| {
        crate::scene_editor::build_project(
            &absolute(&arguments.project),
            &absolute(&arguments.out),
            arguments.archive,
            &player,
            &cancel,
            |line| eprintln!("{line}"),
        )
    });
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
    let mut files = contents(build)?;
    files.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let bytes: u64 = files.iter().map(|(_, size)| size).sum();
    let largest = files
        .iter()
        .take(LARGEST)
        .map(|(path, bytes)| json!({"path": path, "bytes": bytes}))
        .collect::<Vec<_>>();
    let mut report = json!({
        "destination": build.path.display().to_string(),
        "format": if build.archive { "archive" } else { "folder" },
        "scenes": build.scenes,
        "files": files.len(),
        "bytes": bytes,
        "largest": largest,
        "seconds": (seconds * 100.0).round() / 100.0,
    });
    if build.archive {
        report["archive_bytes"] = std::fs::metadata(&build.path)?.len().into();
    }
    Ok(report)
}

/// The regular files the build contains, by path inside it.
fn contents(build: &crate::scene_editor::ProjectBuild) -> std::io::Result<Vec<(String, u64)>> {
    #[cfg(target_os = "linux")]
    if build.archive {
        let file = std::fs::File::open(&build.path)?;
        let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
        let mut files = Vec::new();
        for entry in archive.entries()? {
            let entry = entry?;
            if entry.header().entry_type().is_file() {
                files.push((entry.path()?.display().to_string(), entry.size()));
            }
        }
        return Ok(files);
    }
    let mut files = Vec::new();
    let mut pending = vec![build.path.clone()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                pending.push(entry.path());
            } else if metadata.is_file() {
                let path = entry.path();
                let relative = path.strip_prefix(&build.path).unwrap_or(&path);
                let name = relative
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                files.push((name, metadata.len()));
            }
        }
    }
    Ok(files)
}

fn size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

fn text(report: &serde_json::Value) -> String {
    let number = |key: &str| report[key].as_u64().unwrap_or_default();
    let mut text = format!(
        "Built {}\n  Format   {}\n  Scenes   {}\n  Files    {} ({})\n",
        report["destination"].as_str().unwrap_or_default(),
        report["format"].as_str().unwrap_or_default(),
        number("scenes"),
        number("files"),
        size(number("bytes")),
    );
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
                out: "dist/game".into(),
                archive: false,
                json: false,
            }
        );
        let parsed = parse(&args("--json --out dist/game --format folder --build game")).unwrap();
        assert!(parsed.json && !parsed.archive);
        #[cfg(target_os = "linux")]
        {
            let archive = parse(&args("--build game --out dist/game --format archive")).unwrap();
            assert!(archive.archive);
            assert_eq!(archive.out, PathBuf::from("dist/game.tar.gz"));
            let named = parse(&args("--build game --out g.tar.gz --format archive")).unwrap();
            assert_eq!(named.out, PathBuf::from("g.tar.gz"));
        }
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

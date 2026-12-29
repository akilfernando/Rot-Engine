//! `rot-editor --run`: run one editor script on a project's saved scene from
//! a terminal, script or CI job without opening a window. The run is the
//! Tools command's (`scene_editor::run_project_script`); this module reads
//! the arguments and reports what changed. Only a person's own command line
//! gets here: a project file, an open project and AI apps have no way to.
use crate::console::Level;
use crate::scene_editor::{run_project_script, ScriptReport, ScriptRequest};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Instant;

const USAGE: &str = "Usage: rot-editor --run PROJECT --script NAME [--scene FILE] [--arg KEY=VALUE]... [--save] [--json]

  --run PROJECT     the project folder whose saved scene the script edits
  --script NAME     a script in the project's Editor folder that Tools lists, e.g. tidy.lua
  --scene FILE      this scene in the project folder; without it, the one Open Project opens
  --arg KEY=VALUE   a value for one of the script's arguments; repeat for more
  --save            keep the changes; without it they are listed and taken back
  --json            print one JSON object on stdout instead of the text report

Exit codes: 0 ran, 1 the script failed, 2 bad arguments, 3 project, scene or script
unreadable, 4 not saved (open in an editor, changed on disk or not writable), 130 interrupted.
Every code but 0 leaves the project as it was.
";
const EXIT_USAGE: u8 = 2;

#[derive(Debug, PartialEq, Eq)]
struct Arguments {
    request: ScriptRequest,
    json: bool,
}

/// Whether the command line asks to run an editor script.
pub(crate) fn requested(args: &[String]) -> bool {
    args.iter().any(|arg| arg == "--run")
}

fn plain_name(flag: &str, folder: &str, name: &str) -> Result<(), String> {
    let plain = Path::new(name).file_name().and_then(|name| name.to_str());
    if plain != Some(name) {
        return Err(format!(
            "{flag} names a file in {folder}, not a path: {name}"
        ));
    }
    Ok(())
}

fn parse(args: &[String]) -> Result<Arguments, String> {
    let mut project = None;
    let mut script = None;
    let mut scene = None;
    let mut arguments: Vec<(String, String)> = Vec::new();
    let mut save = false;
    let mut json = false;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--run" => &mut project,
            "--script" => &mut script,
            "--scene" => &mut scene,
            "--save" | "--json" => {
                let set = if flag == "--save" {
                    &mut save
                } else {
                    &mut json
                };
                if std::mem::replace(set, true) {
                    return Err(format!("{flag} is repeated"));
                }
                continue;
            }
            "--arg" => {
                let given = args.next().and_then(|pair| pair.split_once('='));
                let Some((name, value)) = given.filter(|(name, _)| !name.is_empty()) else {
                    return Err("--arg needs KEY=VALUE".into());
                };
                if arguments.iter().any(|(known, _)| known == name) {
                    return Err(format!("--arg {name} is repeated"));
                }
                arguments.push((name.to_owned(), value.to_owned()));
                continue;
            }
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
    let project = project.ok_or("--run needs a project folder")?;
    let script = script.ok_or("--script is required")?;
    plain_name("--script", "the project's Editor folder", &script)?;
    if let Some(scene) = &scene {
        plain_name("--scene", "the project folder", scene)?;
    }
    Ok(Arguments {
        request: ScriptRequest {
            project: PathBuf::from(project),
            script,
            scene,
            arguments,
            save,
        },
        json,
    })
}

/// Run `rot-editor --run …` and return the process exit code.
pub(crate) fn run(args: &[String]) -> ExitCode {
    let cancel = Arc::new(AtomicBool::new(false));
    let interrupt = cancel.clone();
    if parse(args).is_ok() {
        if let Err(error) = ctrlc::set_handler(move || {
            interrupt.store(true, Ordering::Relaxed);
            eprintln!("Stopping the script…");
        }) {
            eprintln!("warning: Ctrl+C will stop without cleaning up: {error}");
        }
    }
    ExitCode::from(run_with(
        args,
        &cancel,
        &rot_support::discovery::directory(),
        &mut std::io::stdout().lock(),
        // Not locked: Ctrl+C and worker threads write there too.
        &mut std::io::stderr(),
    ))
}

/// The command with its output streams and the folder of open editors'
/// records supplied, so tests can run it in-process.
fn run_with(
    args: &[String],
    cancel: &Arc<AtomicBool>,
    records: &Path,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let Arguments { request, json } = match parse(args) {
        Ok(arguments) => arguments,
        Err(error) => {
            let _ = writeln!(err, "rot-editor: {error}\n\n{USAGE}");
            return EXIT_USAGE;
        }
    };
    let started = Instant::now();
    let mut log = Vec::new();
    let mut warnings = Vec::new();
    let result = run_project_script(&request, records, cancel, |level, line| {
        if level == Level::Info {
            let _ = writeln!(err, "{line}");
            log.push(line.to_owned());
        } else {
            let _ = writeln!(err, "warning: {line}");
            warnings.push(line.to_owned());
        }
    });
    match result {
        Ok(report) => {
            let _ = if json {
                let mut object = object(&report);
                object["log"] = json!(log);
                if !warnings.is_empty() {
                    object["warnings"] = json!(warnings);
                }
                let seconds = started.elapsed().as_secs_f64();
                object["seconds"] = json!((seconds * 100.0).round() / 100.0);
                writeln!(out, "{object}")
            } else {
                write!(out, "{}", text(&report))
            };
            0
        }
        Err(error) => {
            let _ = writeln!(err, "rot-editor: {}", error.message);
            if json {
                let _ = writeln!(
                    out,
                    "{}",
                    json!({
                        "error": {
                            "code": error.code, "exit": error.exit, "message": error.message,
                        },
                        "log": log,
                    })
                );
            }
            error.exit
        }
    }
}

fn object(report: &ScriptReport) -> serde_json::Value {
    json!({
        "script": report.script,
        "name": report.name,
        "scene": report.scene,
        "saved": report.saved,
        "scene_changed": report.scene_changed,
        "objects": report.objects,
        "files": report.files,
    })
}

fn text(report: &ScriptReport) -> String {
    let mut text = format!(
        "Ran {} ({}) on {}\n",
        report.script, report.name, report.scene
    );
    let objects = &report.objects;
    let counts: Vec<String> = [
        (objects.added, "added"),
        (objects.changed, "changed"),
        (objects.removed, "removed"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, what)| {
        let noun = if count == 1 { "object" } else { "objects" };
        format!("{count} {noun} {what}")
    })
    .collect();
    let scene = match (report.scene_changed, counts.is_empty()) {
        (false, _) => "no change".to_owned(),
        (true, true) => "settings changed".to_owned(),
        (true, false) => counts.join(", "),
    };
    text.push_str(&format!("  Scene    {scene}\n"));
    for (what, files) in report.files.lists() {
        for file in files {
            text.push_str(&format!("  {what:<8} {file}\n"));
        }
    }
    text.push_str(
        match (
            report.scene_changed || !report.files.is_empty(),
            report.saved,
        ) {
            (false, _) => "Nothing changed.\n",
            (true, true) => "Saved.\n",
            (true, false) => "Nothing was saved. Add --save to keep these changes.\n",
        },
    );
    text
}

#[cfg(test)]
#[path = "cli_run_tests.rs"]
pub(crate) mod tests;

//! Native authoring frontend. egui paints through wgpu's Vulkan backend only.
#[cfg(any(unix, windows))]
mod ai_apps;
mod behavior_files;
mod behavior_ui;
mod behavior_worker;
mod branding;
#[cfg(any(unix, windows))]
mod bridge;
mod build_size;
#[cfg(any(target_os = "linux", windows))]
mod cli_build;
mod cli_run;
mod cli_test;
// Shared wire primitives; each binary uses only its own side.
#[cfg(any(unix, windows))]
#[allow(unused_imports)]
use rot_support::{connection, discovery, trust};
mod console;
#[cfg(unix)]
mod directory_grant;
mod editor_theme;
mod focus;
mod input_ui;
mod manipulation;
mod platform;
mod play_connection;
mod recovery;
mod recovery_ui;
mod recovery_worker;
mod scene_editor;
mod strings;
mod ui_kit;
mod workspace;

use std::path::PathBuf;

// Backend diagnostics must remain visible even without an external logger.
struct Diagnostics;
impl log::Log for Diagnostics {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata())
            && !rot_support::platform::audio::duplicate_reactor_disconnect(
                record.target(),
                *record.args(),
            )
        {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
            console::engine_log(
                record.level(),
                format!("{}: {}", record.target(), record.args()),
            );
        }
    }

    fn flush(&self) {}
}

static DIAGNOSTICS: Diagnostics = Diagnostics;

const HELP: &str = "Rot Engine Editor — scene authoring\n\nUsage: rot-editor\n       rot-editor --scene PATH\n       rot-editor --build PROJECT [--config NAME] [--out DESTINATION] [--format folder|archive] [--development] [--scripts run|skip] [--json]\n       rot-editor --test PROJECT [--scene FILE] [--json]\n       rot-editor --run PROJECT --script NAME [--scene FILE] [--arg KEY=VALUE]... [--save] [--json]\n       rot-editor --help\n\nDefault: project hub with recent projects, Open Project and New Project.\nRequires a desktop session and Vulkan adapter. Edit → Preferences… (Ctrl+,)\n→ Shortcuts lists and remaps shortcuts.\n";

fn main() -> std::process::ExitCode {
    log::set_logger(&DIAGNOSTICS).expect("binary installs one logger");
    log::set_max_level(log::LevelFilter::Warn);
    let args: Vec<String> = std::env::args().skip(1).collect();
    if cli_test::requested(&args) {
        return cli_test::run(&args);
    }
    if cli_run::requested(&args) {
        return cli_run::run(&args);
    }
    #[cfg(any(target_os = "linux", windows))]
    if cli_build::requested(&args) {
        return cli_build::run(&args);
    }
    match run(&args) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rot-editor: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Launch {
    Hub,
    RequestNewProject,
    Scene(PathBuf),
    Help,
}

fn launch_argument(args: &[String]) -> Result<Launch, String> {
    match args {
        [] => Ok(Launch::Hub),
        [flag] if flag == "--help" || flag == "-h" => Ok(Launch::Help),
        [flag] if flag == "--request-new-project" => Ok(Launch::RequestNewProject),
        [flag, path] if flag == "--scene" && !path.starts_with('-') => {
            Ok(Launch::Scene(PathBuf::from(path)))
        }
        [flag, ..] if flag == "--scene" => {
            Err("--scene requires exactly one scene file path".into())
        }
        [flag, ..] if flag == "--request-new-project" => {
            Err("--request-new-project takes no other arguments".into())
        }
        [flag, ..] => Err(format!("unknown or repeated argument: {flag}; use --help")),
    }
}

fn run(args: &[String]) -> Result<(), String> {
    match launch_argument(args)? {
        Launch::Hub => scene_editor::run_empty(false),
        Launch::RequestNewProject => scene_editor::run_empty(true),
        Launch::Scene(path) => scene_editor::run(path),
        Launch::Help => {
            print!("{HELP}");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_fail_before_desktop_initialization() {
        assert_eq!(launch_argument(&[]).unwrap(), Launch::Hub);
        assert_eq!(launch_argument(&["--help".into()]).unwrap(), Launch::Help);
        assert_eq!(
            launch_argument(&["--scene".into(), "custom.json".into()]).unwrap(),
            Launch::Scene(PathBuf::from("custom.json"))
        );
        assert!(launch_argument(&["--scene".into()]).is_err());
        assert!(launch_argument(&["--typo".into()]).is_err());
    }

    #[test]
    fn request_new_project_accepts_only_the_fixed_flag() {
        let flag = "--request-new-project".to_owned();
        assert_eq!(
            launch_argument(std::slice::from_ref(&flag)).unwrap(),
            Launch::RequestNewProject
        );
        for suffix in ["--request-new-project", "--help", "Untitled"] {
            assert!(launch_argument(&[flag.clone(), suffix.into()]).is_err());
        }
        assert!(launch_argument(&[flag.clone(), "--scene".into(), "x.json".into()]).is_err());
        assert!(launch_argument(&["--scene".into(), flag]).is_err());
    }
}

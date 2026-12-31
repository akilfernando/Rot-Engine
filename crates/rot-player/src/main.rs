use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use rot_app::creation::{CreationManifest, DESCRIPTOR_NAME};
use rot_app::{Application, Content, HostOptions, ResourceRoot, Runtime};
use rot_player::log_file::{self, Level};
use rot_player::player::{self, PlayerApp};
use rot_scene::input::{ActionFrame, ActionMap};
use rot_support::strict_json;

mod packaged_play_check;
mod render;
mod server;

const HELP: &str = "Rot Engine Player — run packaged v23 creations

Usage: rot-player [OPTIONS]
  --creation PATH       Read an app.json creation descriptor and its relative resources
  --creation-info       Print the cumulative runtime profile, including state-driven HUD panels, and exit
  --play-check          Run the packaged play check in isolation; JSON result, exit 2 if unsuccessful
  --headless            Run fixed ticks and print JSON (script logs go to stderr);
                        stops early, still printing it, when the game quits or
                        its Game UI pauses (input.ended: ticks, quit or paused)
  --ticks N             Headless ticks, 0–10000 (default 10)
  --input-frames PATH   Headless creation JSON array, at most 1 MiB and N frames
  --commands PATH       At most 16 typed paused commands after Reset, before ordinary ticks
  --hud-activations PATH At most 32 authored button activations after sorted tick boundaries
  --frames N            Close native window after 1–10000 frames
  --development         Show native development controls and diagnostics
                        (a Development Build starts this way without the flag)
  --debug-draw          Draw the lines and shapes scripts draw with host.debug;
                        ROT_DEBUG_DRAW=1 does the same. Off by default
  --play-player N       With --play-players M: this game is player N of M (1-4)
  --play-players M      of an editor Play; scripts read host.net.play_player.
                        With --headless the run also networks, ticks in real
                        time and reports net_owners
  --mute                Play no sound
  --server              Host the start scene with no window, GPU or sound, in
                        real time until stopped: type stop, or end the input
  --port N              The port --server hosts on (default 7777)
  --address ADDRESS     Where --server listens (default 127.0.0.1, this
                        computer only; 0.0.0.0 for other computers too)
  --net-delay MS        Delay what this game sends, 0–500
  --net-jitter MS       Add a random delay up to this, 0–500
  --net-stall PERCENT   The chance each send stalls 300 ms, 0–10
  --net-loss PERCENT    The chance a UDP datagram is lost, 0–50
  --net-reorder PERCENT The chance later ones overtake it, 0–50. These five
                        test a slow connection: a Development Build or a
                        player of editor Play only
  --title-suffix TEXT   Add \" - TEXT\" to the window title
  -h, --help            Show help

Creation mode reads app.json and resources relative to its directory, uses the
authored fixed tick, and starts running after validation. Without --creation,
app.json beside the executable selects the packaged creation automatically,
independent of the working directory. An invalid or missing descriptor is an
error. --help and --creation-info do not read application content.

Exit codes: 0 when a run prints its report, including one that ended early;
2 for bad options, unreadable content or a run error. --play-check reports
its result on standard output and exits 2 when its check does not pass.";

#[derive(Default)]
struct Options {
    headless: bool,
    development: bool,
    play_check: bool,
    ticks: Option<u64>,
    frames: Option<u64>,
    creation: Option<PathBuf>,
    input_frames: Option<PathBuf>,
    commands: Option<PathBuf>,
    hud_activations: Option<PathBuf>,
    debug_draw: bool,
    /// `--play-player N --play-players M`: player N of M of an editor Play.
    play: Option<(u8, u8)>,
    mute: bool,
    title_suffix: Option<String>,
    server: bool,
    port: Option<u16>,
    address: Option<String>,
    /// `--net-delay` and the other test conditions, as given.
    net_delay: Option<u32>,
    net_jitter: Option<u32>,
    net_stall: Option<f32>,
    net_loss: Option<f32>,
    net_reorder: Option<f32>,
    /// `--render-sequence` and what goes with it.
    render: render::RenderOptions,
}

impl Options {
    fn net_conditions(&self) -> Option<Result<rot_app::NetConditions, String>> {
        if self.net_delay.is_none()
            && self.net_jitter.is_none()
            && self.net_stall.is_none()
            && self.net_loss.is_none()
            && self.net_reorder.is_none()
        {
            return None;
        }
        let conditions = rot_app::NetConditions::new(
            self.net_delay.unwrap_or(0),
            self.net_jitter.unwrap_or(0),
            self.net_stall.unwrap_or(0.0),
        );
        Some(conditions.and_then(|conditions| {
            conditions.with_loss(
                self.net_loss.unwrap_or(0.0),
                self.net_reorder.unwrap_or(0.0),
            )
        }))
    }
}

/// Why a game that is not a Development Build refuses the test conditions.
const NOT_DEVELOPMENT: &str =
    "--net-delay, --net-jitter, --net-stall, --net-loss and --net-reorder need a Development Build of this game.";

/// The most players an editor Play starts, the editor included.
const MAX_PLAY_PLAYERS: u8 = 4;
const MAX_TITLE_SUFFIX_BYTES: usize = 64;

fn play_number(flag: &str, value: &str) -> Result<u8, String> {
    value
        .parse::<u8>()
        .ok()
        .filter(|n| (1..=MAX_PLAY_PLAYERS).contains(n))
        .ok_or_else(|| format!("{flag} needs 1–{MAX_PLAY_PLAYERS}."))
}

fn parse() -> Result<Option<Options>, String> {
    parse_from(std::env::args().skip(1))
}

fn parse_from(args: impl IntoIterator<Item = String>) -> Result<Option<Options>, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    let (mut play_player, mut play_players) = (None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(None),
            "--headless" => options.headless = true,
            "--development" => options.development = true,
            "--play-check" => options.play_check = true,
            "--debug-draw" => options.debug_draw = true,
            "--mute" => options.mute = true,
            "--server" => options.server = true,
            "--port" | "--address" | "--net-delay" | "--net-jitter" | "--net-stall"
            | "--net-loss" | "--net-reorder" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{arg} requires a value. See --help."))?;
                let repeated = match arg.as_str() {
                    "--port" => options
                        .port
                        .replace(value.parse().map_err(|_| "--port needs 0–65535.")?)
                        .is_some(),
                    "--address" => options.address.replace(value).is_some(),
                    "--net-delay" | "--net-jitter" => {
                        let millis = value
                            .parse()
                            .map_err(|_| format!("{arg} needs a whole number of milliseconds."))?;
                        let slot = if arg == "--net-delay" {
                            &mut options.net_delay
                        } else {
                            &mut options.net_jitter
                        };
                        slot.replace(millis).is_some()
                    }
                    _ => {
                        let (slot, most) = match arg.as_str() {
                            "--net-stall" => (&mut options.net_stall, 10),
                            "--net-loss" => (&mut options.net_loss, 50),
                            _ => (&mut options.net_reorder, 50),
                        };
                        let percent = value
                            .parse()
                            .map_err(|_| format!("{arg} needs a per cent, 0–{most}."))?;
                        slot.replace(percent).is_some()
                    }
                };
                if repeated {
                    return Err(format!("Use one {arg}."));
                }
            }
            "--play-player" | "--play-players" | "--title-suffix" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{arg} requires a value. See --help."))?;
                let slot = match arg.as_str() {
                    "--play-player" => &mut play_player,
                    "--play-players" => &mut play_players,
                    _ => {
                        if value.is_empty()
                            || value.len() > MAX_TITLE_SUFFIX_BYTES
                            || value.chars().any(char::is_control)
                        {
                            return Err(format!(
                                "--title-suffix needs 1–{MAX_TITLE_SUFFIX_BYTES} bytes of text on one line."
                            ));
                        }
                        options.title_suffix = Some(value);
                        continue;
                    }
                };
                if slot.replace(play_number(&arg, &value)?).is_some() {
                    return Err(format!("Use one {arg}."));
                }
            }
            "--ticks" | "--frames" | "--creation" | "--input-frames" | "--commands"
            | "--hud-activations" => {
                let value = args
                    .next()
                    .ok_or_else(|| format!("{arg} requires a value. See --help."))?;
                match arg.as_str() {
                    "--creation" => options.creation = Some(value.into()),
                    "--hud-activations" => {
                        if options.hud_activations.replace(value.into()).is_some() {
                            return Err("Use one --hud-activations file".into());
                        }
                    }
                    "--commands" => {
                        if options.commands.replace(value.into()).is_some() {
                            return Err("Use one --commands file".into());
                        }
                    }
                    "--input-frames" => {
                        if options.input_frames.replace(value.into()).is_some() {
                            return Err("Use one --input-frames file".into());
                        }
                    }
                    "--ticks" => {
                        options.ticks = Some(
                            value
                                .parse()
                                .map_err(|_| "--ticks needs 0–10000.".to_string())?,
                        )
                    }
                    "--frames" => {
                        options.frames = Some(
                            value
                                .parse()
                                .map_err(|_| "--frames needs 1–10000.".to_string())?,
                        )
                    }
                    _ => unreachable!(),
                }
            }
            _ if options.render.take(&arg, &mut args)? => {}
            _ => return Err(format!("Unknown option {arg:?}. See --help.")),
        }
    }
    options.play = match (play_player, play_players) {
        (None, None) => None,
        (Some(player), Some(players)) if player <= players => Some((player, players)),
        (Some(_), Some(_)) => {
            return Err("--play-player cannot be more than --play-players.".into())
        }
        _ => return Err("Use --play-player and --play-players together.".into()),
    };
    if options.render.check()?
        && (options.headless
            || options.server
            || options.development
            || options.play_check
            || options.play.is_some()
            || options.net_conditions().is_some()
            || options.frames.is_some()
            || options.input_frames.is_some()
            || options.commands.is_some()
            || options.hud_activations.is_some())
    {
        return Err(
            "--render-sequence plays by itself, with no window; use it without --headless, --server, --development, --play-check, --play-player, --frames or input files."
                .into(),
        );
    }
    if options.play_check
        && (options.headless
            || options.development
            || options.debug_draw
            || options.play.is_some()
            || options.mute
            || options.title_suffix.is_some()
            || options.server
            || options.net_conditions().is_some()
            || options.frames.is_some()
            || options.ticks.is_some()
            || options.input_frames.is_some()
            || options.commands.is_some()
            || options.hud_activations.is_some())
    {
        return Err(
            "--play-check uses only the packaged case, fixed tick and content; supply only --creation app.json if needed"
                .into(),
        );
    }
    if options.headless && options.development {
        return Err("--development requires a native window.".into());
    }
    if options.server
        && (options.headless
            || options.development
            || options.play.is_some()
            || options.title_suffix.is_some()
            || options.ticks.is_some()
            || options.frames.is_some()
            || options.input_frames.is_some()
            || options.commands.is_some()
            || options.hud_activations.is_some())
    {
        return Err(
            "--server runs until stopped, with no window; use it without --headless, --ticks, --frames, --development, --play-player, --title-suffix or input files."
                .into(),
        );
    }
    if !options.server && (options.port.is_some() || options.address.is_some()) {
        return Err("--port and --address require --server.".into());
    }
    if let Some(conditions) = options.net_conditions() {
        conditions?;
        if options.headless && options.play.is_none() {
            return Err(
                "--net-delay and the other test conditions need a game that networks: a native window, --server or --play-player."
                    .into(),
            );
        }
    }
    if options.ticks.is_some_and(|n| n > 10_000)
        || options.frames.is_some_and(|n| !(1..=10_000).contains(&n))
    {
        return Err("Use --ticks 0–10000 or --frames 1–10000.".into());
    }
    if options.headless && options.frames.is_some() || !options.headless && options.ticks.is_some()
    {
        return Err("--ticks requires --headless; --frames requires native mode.".into());
    }
    if (options.input_frames.is_some()
        || options.commands.is_some()
        || options.hud_activations.is_some())
        && !options.headless
    {
        return Err(
            "--input-frames, --commands and --hud-activations require --headless mode".into(),
        );
    }
    Ok(Some(options))
}

fn execute(options: Options) -> Result<(), String> {
    let executable = std::env::current_exe()
        .map_err(|e| format!("Cannot locate application executable: {e}"))?;
    let path = select_creation(&options, &executable)?;
    execute_creation(options, &path)
}

fn read_input_frames(
    path: Option<&Path>,
    ticks: u64,
    actions: &ActionMap,
) -> Result<Vec<ActionFrame>, String> {
    let frames = read_action_frames(path, ticks)?;
    for (index, frame) in frames.iter().enumerate() {
        frame
            .validate_against(actions)
            .map_err(|error| format!("Input frame {}: {error}", index + 1))?;
    }
    Ok(frames)
}

fn read_action_frames(path: Option<&Path>, ticks: u64) -> Result<Vec<ActionFrame>, String> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let bytes = rot_assets::read_regular_file(path, 1024 * 1024)
        .map_err(|error| format!("Input frames {}: {error}", path.display()))?;
    let frames: Vec<ActionFrame> = serde_json::from_slice(&bytes)
        .map_err(|error| format!("Input frames require a JSON array of action frames: {error}"))?;
    if frames.len() as u64 > ticks {
        return Err("Input frame count exceeds requested headless ticks".into());
    }
    Ok(frames)
}

fn input_observation(app: &PlayerApp) -> serde_json::Value {
    app.input_observation()
        .map(|(tick, frame, origin)| {
            serde_json::json!({"tick":tick.to_string(), "frame":frame, "origin":origin})
        })
        .unwrap_or(serde_json::Value::Null)
}

fn read_commands(path: Option<&Path>) -> Result<Vec<player::CommandRequest>, String> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let bytes = rot_assets::read_regular_file(path, 1024 * 1024)
        .map_err(|error| format!("Command sequence {}: {error}", path.display()))?;
    let value = strict_json::parse(&bytes).map_err(|e| format!("Command sequence: {e}"))?;
    let commands: Vec<player::CommandRequest> = serde_json::from_value(value)
        .map_err(|e| format!("Expected an array of typed command requests: {e}"))?;
    if commands.len() > 16 {
        return Err("Use at most 16 paused commands".into());
    }
    for command in &commands {
        command.validate()?;
    }
    Ok(commands)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct HudActivationRequest {
    after_tick: String,
    button_id: String,
}

fn read_hud_activations(path: Option<&Path>, ticks: u64) -> Result<Vec<(u64, String)>, String> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let bytes = rot_assets::read_regular_file(path, 1024 * 1024)
        .map_err(|error| format!("HUD activations {}: {error}", path.display()))?;
    let value = strict_json::parse(&bytes).map_err(|error| format!("HUD activations: {error}"))?;
    let requests: Vec<HudActivationRequest> = serde_json::from_value(value).map_err(|error| {
        format!("Expected an array of authored HUD activation requests: {error}")
    })?;
    if requests.len() > 32 {
        return Err("Use at most 32 HUD activations".into());
    }
    let mut schedule = Vec::with_capacity(requests.len());
    let mut previous_tick = 0;
    for request in requests {
        let tick = request
            .after_tick
            .parse::<u64>()
            .map_err(|_| "HUD activation after_tick requires a canonical u64 decimal string")?;
        if tick.to_string() != request.after_tick || tick > ticks || tick < previous_tick {
            return Err("HUD activations require sorted canonical after_tick strings within requested ticks".into());
        }
        rot_scene::validate_id(&request.button_id).map_err(|error| error.to_string())?;
        schedule.push((tick, request.button_id));
        previous_tick = tick;
    }
    Ok(schedule)
}

fn activate_scheduled_hud(
    runtime: &mut Runtime<PlayerApp>,
    schedule: &mut std::iter::Peekable<std::vec::IntoIter<(u64, String)>>,
    receipts: &mut Vec<rot_behavior::HudActivationOutcome>,
) -> Result<(), String> {
    while schedule
        .peek()
        .is_some_and(|(tick, _)| *tick == runtime.tick())
    {
        let (_, button_id) = schedule.next().expect("peeked activation");
        receipts.push(runtime.app_mut().activate_hud_button(&button_id)?);
    }
    Ok(())
}

struct HeadlessRun {
    runtime: Runtime<PlayerApp>,
    input: serde_json::Value,
    command_receipts: Vec<serde_json::Value>,
    hud_activation_receipts: Vec<rot_behavior::HudActivationOutcome>,
}

fn headless_runtime(
    app: PlayerApp,
    dt: Duration,
    ticks: u64,
    path: Option<&Path>,
    commands_path: Option<&Path>,
    hud_activations_path: Option<&Path>,
    real_time: bool,
) -> Result<HeadlessRun, String> {
    let frames = if app.has_scene_routes() {
        read_action_frames(path, ticks)?
    } else {
        read_input_frames(path, ticks, app.authored_actions())?
    };
    let commands = read_commands(commands_path)?;
    let mut hud_activations = read_hud_activations(hud_activations_path, ticks)?
        .into_iter()
        .peekable();
    let mut frames = frames.into_iter();
    let mut runtime = Runtime::new(app, dt)?;
    runtime.reset()?;
    let mut command_receipts = Vec::new();
    for command in commands {
        player::dispatch_command(&mut runtime, &command)?;
        command_receipts.push(runtime.app().command_receipt_report());
    }
    let mut hud_activation_receipts = Vec::new();
    activate_scheduled_hud(
        &mut runtime,
        &mut hud_activations,
        &mut hud_activation_receipts,
    )?;
    let mut last_supplied = serde_json::Value::Null;
    let mut supplied = 0u64;
    let mut neutral = 0u64;
    // A game that quits, or pauses in its Game UI and waits for the player,
    // takes no further input: the replay ends there and still reports.
    let mut ended = "ticks";
    // An extra player of editor Play keeps time with the editor's game, so
    // its session's pings and joins see real seconds.
    let started = std::time::Instant::now();
    for tick in 0..ticks {
        if real_time {
            let due = started + dt.saturating_mul(u32::try_from(tick).unwrap_or(u32::MAX));
            std::thread::sleep(due.saturating_duration_since(std::time::Instant::now()));
        }
        if runtime.app().quit_requested() {
            ended = "quit";
            break;
        }
        if runtime.app().game_ui_session().is_some_and(|ui| ui.paused) {
            ended = "paused";
            break;
        }
        if let Some(frame) = frames.next() {
            let expected_tick = runtime.tick();
            player::step_with_input(&mut runtime, expected_tick, frame)?;
            last_supplied = input_observation(runtime.app());
            supplied += 1;
        } else {
            runtime.step()?;
            neutral += 1;
        }
        activate_scheduled_hud(
            &mut runtime,
            &mut hud_activations,
            &mut hud_activation_receipts,
        )?;
    }
    let input = serde_json::json!({
        "origin": if supplied == 0 { "neutral" } else { "programmatic" },
        "supplied_frames": supplied,
        "neutral_tail_ticks": neutral,
        "ended": ended,
        "unused_frames": frames.len(),
        "last_committed_input": input_observation(runtime.app()),
        "last_committed_supplied_input": last_supplied,
    });
    Ok(HeadlessRun {
        runtime,
        input,
        command_receipts,
        hud_activation_receipts,
    })
}

fn select_creation(options: &Options, executable: &Path) -> Result<PathBuf, String> {
    let descriptor = if let Some(path) = &options.creation {
        if path.file_name() != Some(std::ffi::OsStr::new(DESCRIPTOR_NAME)) {
            return Err("--creation must name an app.json descriptor".into());
        }
        path.clone()
    } else {
        executable
            .parent()
            .ok_or("Application executable has no parent directory")?
            .join(DESCRIPTOR_NAME)
    };
    match std::fs::symlink_metadata(&descriptor) {
        Ok(metadata) if metadata.is_file() => Ok(descriptor),
        Ok(_) => Err(format!(
            "Creation descriptor {} must be a regular file",
            descriptor.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(format!(
            "Missing creation descriptor {}. Run a packaged build or pass --creation PATH. See --help.",
            descriptor.display()
        )),
        Err(error) => Err(format!(
            "Cannot inspect creation descriptor {}: {error}",
            descriptor.display()
        )),
    }
}

fn transform_camera_report(
    camera: rot_scene::component_scene::TransformCameraPose,
) -> Result<serde_json::Value, String> {
    let matrices = [[960, 720], [1280, 720]]
        .into_iter()
        .map(|size| {
            let (projection, content_rect) =
                rot_app::transform_camera_output_projection(camera, size)
                    .ok_or("Transform Game Camera could not be projected")?;
            Ok(serde_json::json!({
                "aspect": size[0] as f32 / size[1] as f32,
                "output_pixels": size,
                "content_rect": content_rect,
                "view": projection.view,
                "projection": projection.projection
            }))
        })
        .collect::<Result<Vec<_>, &str>>()?;
    let mode = camera.projection.mode();
    let mut camera = serde_json::to_value(camera).map_err(|error| error.to_string())?;
    camera["type"] = serde_json::json!(mode);
    camera["matrices"] = serde_json::json!(matrices);
    Ok(camera)
}

/// Editor Play uses its own project-local store in the editor process.
/// Its other players keep progress in memory, even for an assigned game.
struct LaunchIdentity {
    save_name: Option<String>,
    discovery: rot_app::Discovery,
}

fn launch_identity(options: &Options, manifest: &CreationManifest) -> LaunchIdentity {
    let play = options.play.is_some();
    if play && manifest.game_name.is_none() {
        // An unassigned Play cook can connect directly. Never present its
        // scene title as a game identity.
        return LaunchIdentity {
            save_name: None,
            discovery: rot_app::Discovery::default(),
        };
    }
    // Older shipped manifests without a key still use their original title.
    let name = manifest.save_game_name();
    LaunchIdentity {
        discovery: rot_app::Discovery::for_game(&name),
        save_name: (!play).then_some(name),
    }
}

fn execute_creation(options: Options, descriptor: &Path) -> Result<(), String> {
    let parent = descriptor
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let root = ResourceRoot::new(parent)?;
    let mut manifest = CreationManifest::load(&root)?;
    if let Some(suffix) = &options.title_suffix {
        let title = manifest.player.effective_title(&manifest.title);
        manifest.player.title = Some(format!("{title} - {suffix}"));
    }
    // A server, like a headless run, has no window.
    let rendering = options.render.check()?;
    let windowless = options.headless || options.server || rendering;
    let player_icon = if windowless {
        None
    } else {
        manifest
            .player
            .read_icon(&root)?
            .map(|(_, icon)| std::sync::Arc::new(icon))
    };
    let tick_duration = manifest.tick_duration();
    let scene = manifest.load_runtime_scene(&root)?;
    use rot_app::creation::SceneCatalog;
    let catalog = SceneCatalog::load(&root, &scene.scene().id)?;
    let transition = rot_app::creation::StartupTransition::load(&root, &scene)?;
    let catalog = catalog
        .unwrap_or_else(|| SceneCatalog::from_startup(&scene.scene().id, transition.as_ref()));
    let parts = manifest.part_files(&root, scene.scene())?;
    let own = parts.as_deref();
    let meshes = manifest.load_meshes_without(&root, own)?;
    let textures = manifest.load_textures_without(&root, own)?;
    let atlases = manifest.load_atlases(&root, &textures)?;
    let mut app = PlayerApp::from_packed_scene(
        manifest.title.clone(),
        scene.into_scene(),
        meshes,
        textures,
        atlases,
        tick_duration,
    )?;
    app.set_part_files(parts.clone());
    app.set_addressed(rot_app::creation::AddressedGame::load(&root)?)?;
    app.set_debug_draw(debug_draw_requested(&options));
    app.allow_commands(development_mode(&options, &manifest));
    app.allow_debugger(offers_debugger(&manifest));
    if let Some((player, players)) = options.play {
        app.set_play_players(player, players);
    }
    if options.mute {
        app.set_audio_muted(true);
    }
    let identity = launch_identity(&options, &manifest);
    // The Profiler's Save Capture writes beside the log.
    let mut capture_folder = None;
    if let Some(game_name) = identity.save_name.as_deref().filter(|_| !windowless) {
        let path = start_log(
            &manifest,
            descriptor,
            game_name,
            debug_draw_requested(&options),
        );
        capture_folder = path
            .as_deref()
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        app.set_log_path(path.map(|path| path.display().to_string()));
    }
    let saved_window = if rendering {
        // A rendered sequence starts without the player's saves and settings,
        // and keeps what the game saves in memory.
        app.record(options.render.shows_ui());
        None
    } else if let Some(game_name) = identity.save_name.as_deref() {
        let store = rot_support::platform::dirs::data_dir()
            .ok_or_else(|| {
                "No absolute per-user application data directory is available.".to_owned()
            })
            .and_then(|base| {
                rot_support::save_data::SaveStore::for_game(&base, game_name)
                    .map(|store| store.with_rules(manifest.player.saves.rules(game_name)))
                    .map_err(|error| error.to_string())
            });
        match store {
            Ok(store) => {
                let window = rot_behavior::saved_window(&store);
                app.set_save_store(store);
                window
            }
            Err(error) => {
                eprintln!("[Save] {error} Saves will stay in memory.");
                log_file::line(
                    Level::Warning,
                    &format!("[Save] {error} Saves will stay in memory."),
                );
                None
            }
        }
    } else {
        None
    };
    app.set_sounds(manifest.load_sounds_without(&root, own)?);
    app.set_input_settings(manifest.input);
    app.set_audio_settings(manifest.audio.clone());
    app.set_quality_settings(manifest.player.quality_settings());
    app.set_physics_settings(manifest.physics.clone());
    app.set_game_variables(manifest.game_variables.clone());
    app.set_shader_values(manifest.shader_values.clone());
    {
        use rot_scene::localization::{
            assets::{LanguageAssets, ASSETS_FILE},
            StringTable, MAX_FILE_BYTES, STRINGS_FILE,
        };
        match root.read_optional(STRINGS_FILE, MAX_FILE_BYTES) {
            Ok(Some(bytes)) => match StringTable::parse_bytes(&bytes) {
                Ok(table) => app.set_string_table(std::sync::Arc::new(table)),
                Err(error) => localization_problem(&error),
            },
            Ok(None) => {}
            Err(error) => localization_problem(&error),
        }
        match root.read_optional(ASSETS_FILE, MAX_FILE_BYTES) {
            Ok(Some(bytes)) => match LanguageAssets::parse_bytes(&bytes) {
                Ok(assets) => app.set_language_assets(std::sync::Arc::new(assets)),
                Err(error) => localization_problem(&error),
            },
            Ok(None) => {}
            Err(error) => localization_problem(&error),
        }
        // A headless run is a check or a replay: it starts in the project's
        // default language and stays in UTC, whatever the machine is set to.
        let system = if windowless {
            std::sync::Arc::default()
        } else {
            rot_support::platform::locale::system_languages()
        };
        app.set_localization(manifest.player.localization.clone(), system);
        if !windowless {
            app.set_time_zone(rot_support::platform::time_zone::local_time_zone());
        }
        // A listed font that is missing or broken is named here and left
        // out; its characters come from the next font or the built-in one.
        let fonts =
            rot_app::game_fonts::load(&manifest.player.localization.fonts, |path, limit| {
                root.read(path, limit)
            });
        for problem in &fonts.problems {
            localization_problem(problem);
        }
        app.set_game_fonts(fonts.fonts);
    }
    app.set_clips(manifest.load_clips_without(&root, &Default::default(), own)?);
    let routed = transition.is_some() || catalog.scenes.len() > 1;
    app.set_catalog(root.clone(), catalog);
    if let Some(route) = transition {
        app.set_start_transition(root, route);
    }
    // A headless run stays offline unless it is a player of editor Play.
    let networked = !windowless || options.play.is_some() || options.server;
    if networked {
        // Unassigned Play sessions still support direct connections.
        app.enable_network(identity.discovery);
    }
    if let Some(conditions) = options.net_conditions().transpose()? {
        // A testing aid: a shipped game refuses it, unless it is one of the
        // extra players the editor's Play starts (`--play-player`).
        if !manifest.development && options.play.is_none() {
            return Err(NOT_DEVELOPMENT.into());
        }
        let player = options.play.map_or(1, |(player, _)| player);
        app.set_net_conditions(conditions.with_seed(player.into()));
        let line = format!("[Net] Test conditions on: {}", conditions.describe());
        eprintln!("{line}");
        log_file::line(Level::Warning, &line);
    }
    if options.server {
        app.set_server();
        return server::run(
            app,
            tick_duration,
            options
                .address
                .as_deref()
                .unwrap_or(server::DEFAULT_ADDRESS),
            options.port.unwrap_or(server::DEFAULT_PORT),
        );
    }
    if rendering {
        app.route_script_logs_to_stderr();
        return render::execute(app, tick_duration, manifest, options.render);
    }
    if options.headless {
        app.route_script_logs_to_stderr();
        if app.is_static_component()
            && ((!app.has_scene_routes()
                && (options.input_frames.is_some() || options.hud_activations.is_some()))
                || options.commands.is_some())
        {
            return Err("Static component hierarchies do not execute behavior input".into());
        }
        let HeadlessRun {
            runtime,
            input,
            command_receipts,
            hud_activation_receipts,
        } = headless_runtime(
            app,
            tick_duration,
            options.ticks.unwrap_or(10),
            options.input_frames.as_deref(),
            options.commands.as_deref(),
            options.hud_activations.as_deref(),
            options.play.is_some(),
        )?;
        let app = runtime.app();
        let mut output = serde_json::json!({
            "mode": "creation",
            "title": manifest.title,
            "scene_id": app.scene_id(),
            "authored_revision": "0",
            "tick": app.runtime_tick().unwrap_or(0).to_string(),
            "fixed_dt": tick_duration.as_secs_f64(),
            "runtime_speed_override": null,
            "authored_scene": app.authored_scene_json()?,
            "authored_actions": app.authored_actions(),
            "hud": app.hud_snapshot(),
            "hud_presentation": "committed",
            "runtime_state": app.runtime_state_report(),
            "initialized": true,
            "commit_revision": app.runtime_commit_revision().map(|n| n.to_string()),
            "last_step_commit_revision": app.last_step_commit_revision().map(|n| n.to_string()),
            "captured_commands": app.command_report(),
            "command_receipt": app.command_receipt_report(),
            "command_receipts": command_receipts,
            "hud_activation_receipts": hud_activation_receipts,
            "query_observations": app.query_observations(),
            "runtime_scene": app.runtime_scene_json()?,
            "input": input,
        });
        if let Some(world_matrices) = app.world_matrices_json() {
            output["world_matrices"] = world_matrices;
        }
        if options.play.is_some() {
            output["net_owners"] = serde_json::json!(app.net_owners().map(|owners| {
                owners
                    .into_iter()
                    .map(|(id, (peer, mine))| (id, serde_json::json!({"peer": peer, "mine": mine})))
                    .collect::<serde_json::Map<_, _>>()
            }));
        }
        if routed {
            output["transition_phase"] = serde_json::json!(if app.switched_scene() {
                "destination"
            } else {
                "source"
            });
            output["host_tick"] = serde_json::json!(runtime.tick().to_string());
        }
        if let Some(batch) = app.audio_batch() {
            output["audio_batch"] = serde_json::to_value(batch).map_err(|e| e.to_string())?;
        }
        if !app.authored_hud().is_default() {
            output["authored_hud"] =
                serde_json::to_value(app.authored_hud()).map_err(|error| error.to_string())?;
        }
        if let Some(camera) = app.content().transform_camera() {
            output["player_view"] = transform_camera_report(camera)?;
        } else if let Some(camera) = player_view_report(app.content())? {
            output["player_view"] = camera;
        }
        if let Some(camera) = manifest.initial_camera {
            output["initial_camera"] = serde_json::to_value(camera).map_err(|e| e.to_string())?;
        }
        if !manifest.player.is_default() {
            output["player_window"] = serde_json::json!({
                "title": manifest.player.effective_title(&manifest.title),
                "initial_size": manifest.player.effective_size(),
                "mode": manifest.player.effective_mode(),
                "mode_source": if manifest.player.mode.is_some() { "project_settings" } else { "default" },
                "product_version": manifest.player.product_version,
                "icon": manifest.player.icon,
                "quality": manifest.player.effective_quality(),
                "render_scale": manifest.player.resolved_quality().render_scale,
            });
            if let Some(size) = manifest.player.pixel_size {
                output["player_window"]["pixel_size"] = serde_json::json!(size);
            }
            if !manifest.player.saves.is_default() {
                output["player_window"]["saves"] = serde_json::json!(manifest.player.saves);
            }
        }
        println!(
            "{}",
            serde_json::to_string_pretty(&output).map_err(|e| e.to_string())?
        );
        Ok(())
    } else {
        app.prepare_start_on_worker();
        let development = development_mode(&options, &manifest);
        rot_app::run_packaged_player(
            app,
            HostOptions {
                title: manifest.title,
                player_window: manifest.player,
                saved_window,
                player_window_controls: true,
                app_id: "rot-creation".into(),
                tick_duration,
                max_frames: options.frames,
                start_running: true,
                initial_camera: manifest
                    .initial_camera
                    .map(|camera| camera.camera_state())
                    .transpose()?,
                capture_folder,
            },
            development,
            player_icon,
        )
    }
}

fn localization_problem(problem: &dyn std::fmt::Display) {
    eprintln!("[Localization] {problem}");
    log_file::line(Level::Warning, &format!("[Localization] {problem}"));
}

/// Opens the game's log next to its saves and writes the start-up facts.
/// Only a native window run writes it; `--headless` and Play Check runs
/// and editor Play do not. The path is printed once.
fn start_log(
    manifest: &CreationManifest,
    descriptor: &Path,
    game_name: &str,
    debug_draw: bool,
) -> Option<PathBuf> {
    let folder = rot_support::platform::dirs::data_dir()
        // The save folder's rules: a game name that cannot name a folder has none.
        .filter(|base| rot_support::save_data::SaveStore::for_game(base, game_name).is_ok())
        .map(|base| base.join(game_name).join("logs"));
    let path = log_file::start(folder.as_deref())?;
    eprintln!("[Log] {}", path.display());
    log_file::install_panic_hook();
    log_file::fact("Game", &manifest.title);
    log_file::fact(
        "Version",
        manifest
            .player
            .product_version
            .as_deref()
            .unwrap_or("not set"),
    );
    log_file::fact(
        "Built",
        &std::fs::metadata(descriptor)
            .and_then(|metadata| metadata.modified())
            .map_or_else(|_| "unknown".into(), utc_time),
    );
    log_file::fact("Engine", concat!("Rot ", env!("CARGO_PKG_VERSION")));
    log_file::fact("System", std::env::consts::OS);
    log_file::fact("Debug Draw", if debug_draw { "on" } else { "off" });
    Some(path)
}

/// `YYYY-MM-DD HH:MM UTC` without a date library.
fn utc_time(time: std::time::SystemTime) -> String {
    let seconds = time
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's method).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60
    )
}

/// Script debug shapes are drawn only when asked for, so a shipped game
/// never shows them by accident: `--debug-draw` or `ROT_DEBUG_DRAW=1`.
fn debug_draw_requested(options: &Options) -> bool {
    options.debug_draw || std::env::var_os("ROT_DEBUG_DRAW").is_some_and(|value| value == "1")
}

/// A native window opens in development mode for `--development` or a
/// Development Build. `--headless` never reaches here and ignores the flag.
fn development_mode(options: &Options, manifest: &CreationManifest) -> bool {
    !options.headless && (options.development || manifest.development)
}

/// Only a Development Build lets the editor's script debugger attach. A
/// release build started with `--development` never does.
fn offers_debugger(manifest: &CreationManifest) -> bool {
    manifest.development
}

fn player_view_report(content: &Content) -> Result<Option<serde_json::Value>, String> {
    let view = if let Some(view) = content
        .draw_frame()
        .hierarchy()
        .and_then(|hierarchy| hierarchy.player_view())
    {
        Some(view)
    } else {
        content
            .scene()
            .resolve_player_view()
            .map_err(|error| error.to_string())?
    };
    let Some(view) = view else {
        return Ok(None);
    };
    let mut matrices = Vec::new();
    let mut eye = None;
    for aspect in [4.0 / 3.0, 16.0 / 9.0] {
        let camera = rot_app::player_view_projection(view, aspect)
            .ok_or("Resolved player view could not be projected")?;
        eye = Some(camera.eye);
        matrices.push(serde_json::json!({
            "aspect": aspect, "view": camera.view, "projection": camera.projection
        }));
    }
    Ok(Some(serde_json::json!({
        "anchor": view.anchor, "eye": eye, "vertical_fov_degrees": view.vertical_fov_degrees,
        "matrices": matrices
    })))
}

fn main() {
    if std::env::args().skip(1).eq(["--creation-info"]) {
        println!(
            "{}",
            serde_json::json!({
                "format":"rot-runtime", "version":1,
                "descriptor_format":rot_app::creation::FORMAT,
                "descriptor_version":rot_app::creation::VERSION,
                "os":std::env::consts::OS, "arch":std::env::consts::ARCH,
                "capabilities":["initial_camera", "opaque_materials", "authored_lighting", "sun_shadows", "surface_materials", "roughness_maps", "input_actions", "spatial_queries", "runtime_state", "lifecycle_commands", "runtime_hud", "runtime_hud_controls", "runtime_hud_panels", "builtin_primitives", "static_assembly_hierarchy", "group_local_rotation", "authored_player_view", "repeatable_play_checks", "kinematic_move_and_slide", "one_shot_audio", "imported_transform_animation"],
            })
        );
        return;
    }
    let result = match parse() {
        Ok(None) => {
            let help = format!("{}  -h, --help ", render::HELP);
            println!("{}", HELP.replace("  -h, --help ", &help));
            return;
        }
        Ok(Some(options)) if options.play_check => {
            if !packaged_play_check::execute(&options) {
                std::process::exit(2);
            }
            Ok(())
        }
        Ok(Some(options)) => execute(options),
        Err(error) => Err(error),
    };
    if let Err(error) = result {
        eprintln!(
            "Rot Engine player: {error}\nFix the authored scene/package/options and retry. See --help."
        );
        log_file::line(Level::Error, &format!("Rot Engine player: {error}"));
        std::process::exit(2);
    }
    log_file::line(Level::Info, "The game closed.");
    log_file::flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(args: &[&str]) -> Result<Option<Options>, String> {
        parse_from(args.iter().map(|arg| (*arg).into()))
    }

    #[test]
    fn parser_accepts_creation_flags_and_rejects_legacy_motion_lab_flags() {
        assert!(
            options(&["--creation", "app.json", "--headless", "--ticks", "0"])
                .unwrap()
                .is_some()
        );
        assert!(options(&["--creation", "app.json", "--frames", "1"])
            .unwrap()
            .is_some());
        assert!(options(&["--play-check"]).unwrap().unwrap().play_check);
        assert!(!options(&[]).unwrap().unwrap().development);
        assert!(options(&["--development"]).unwrap().unwrap().development);
        assert!(options(&["--development", "--headless"]).is_err());
        assert!(options(&["--development", "--play-check"]).is_err());
        assert!(options(&["--play-check", "--creation", "app.json"]).is_ok());
        assert!(!options(&[]).unwrap().unwrap().debug_draw);
        assert!(options(&["--debug-draw"]).unwrap().unwrap().debug_draw);
        assert!(
            options(&["--debug-draw", "--headless"])
                .unwrap()
                .unwrap()
                .debug_draw
        );
        assert!(options(&["--debug-draw", "--play-check"]).is_err());
        let day = |seconds| utc_time(std::time::UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(day(0), "1970-01-01 00:00 UTC");
        assert_eq!(day(951_782_400), "2000-02-29 00:00 UTC");
        assert_eq!(day(1_796_428_800 + 46_860), "2026-12-05 13:01 UTC");
        assert!(options(&["--creation", "missing/app.json", "--help"])
            .unwrap()
            .is_none());

        for legacy in [
            vec!["--scene", "scene.json"],
            vec!["--generic-demo"],
            vec!["--resources", "resources"],
            vec!["--mesh", "mesh=shape.obj"],
            vec!["--speed", "2"],
        ] {
            assert!(options(&legacy).is_err(), "accepted legacy {legacy:?}");
        }
        for invalid in [
            vec!["--play-check", "--headless"],
            vec!["--play-check", "--ticks", "2"],
            vec!["--input-frames"],
            vec!["--creation", "app.json", "--input-frames", "input.json"],
            vec!["--creation", "app.json", "--commands", "commands.json"],
            vec!["--creation", "app.json", "--hud-activations", "hud.json"],
        ] {
            assert!(options(&invalid).is_err(), "accepted invalid {invalid:?}");
        }
    }

    // P5B-242: the flags editor Play passes to each extra player.
    #[test]
    fn play_player_flags_come_together_and_keep_other_flags_meaning() {
        let extra = options(&[
            "--play-player",
            "2",
            "--play-players",
            "3",
            "--mute",
            "--title-suffix",
            "Player 2",
        ])
        .unwrap()
        .unwrap();
        assert_eq!(extra.play, Some((2, 3)));
        assert!(extra.mute);
        assert_eq!(extra.title_suffix.as_deref(), Some("Player 2"));
        assert!(!extra.headless);
        let headless = options(&[
            "--headless",
            "--ticks",
            "600",
            "--play-player",
            "2",
            "--play-players",
            "2",
        ])
        .unwrap()
        .unwrap();
        assert!(headless.headless && headless.play == Some((2, 2)));
        let plain = options(&[]).unwrap().unwrap();
        assert!(plain.play.is_none() && !plain.mute && plain.title_suffix.is_none());
        for invalid in [
            vec!["--play-player", "2"],
            vec!["--play-players", "2"],
            vec!["--play-player", "3", "--play-players", "2"],
            vec!["--play-player", "0", "--play-players", "2"],
            vec!["--play-player", "1", "--play-players", "5"],
            vec!["--play-player", "x", "--play-players", "2"],
            vec![
                "--play-player",
                "1",
                "--play-player",
                "1",
                "--play-players",
                "2",
            ],
            vec!["--title-suffix", ""],
            vec!["--title-suffix", "a\nb"],
            vec!["--play-check", "--mute"],
            vec!["--play-check", "--play-player", "1", "--play-players", "1"],
        ] {
            assert!(options(&invalid).is_err(), "accepted invalid {invalid:?}");
        }
        assert!(options(&["--title-suffix", &"x".repeat(65)]).is_err());
    }

    // P5B-251: --server runs until stopped, so it takes no --ticks and has
    // no tick limit; the test conditions take checked numbers and need a
    // game that networks.
    #[test]
    fn server_and_network_condition_flags_are_checked() {
        let server = options(&["--server", "--port", "0"]).unwrap().unwrap();
        assert!(server.server && server.port == Some(0) && !server.headless);
        assert!(server.ticks.is_none());
        for invalid in [
            vec!["--server", "--ticks", "20000"],
            vec!["--server", "--ticks", "5"],
            vec!["--server", "--headless"],
            vec!["--server", "--frames", "5"],
            vec!["--server", "--development"],
            vec!["--server", "--play-player", "1", "--play-players", "2"],
            vec!["--server", "--play-check"],
            vec!["--port", "7777"],
            vec!["--address", "127.0.0.1"],
            vec!["--server", "--port", "70000"],
            vec!["--server", "--port", "1", "--port", "2"],
            vec!["--net-delay", "501"],
            vec!["--net-jitter", "-1"],
            vec!["--net-stall", "10.5"],
            vec!["--net-stall", "x"],
            vec!["--net-loss", "51"],
            vec!["--net-reorder", "NaN"],
            vec!["--net-loss", "1", "--net-loss", "2"],
            vec!["--net-delay", "10", "--net-delay", "20"],
            vec!["--headless", "--net-delay", "10"],
            vec!["--play-check", "--net-delay", "10"],
        ] {
            assert!(options(&invalid).is_err(), "accepted invalid {invalid:?}");
        }
        let message = options(&["--server", "--ticks", "20000"]).err().unwrap();
        assert!(message.contains("runs until stopped"), "{message}");
        let lossy = options(&["--server", "--net-loss", "2", "--net-reorder", "1.5"])
            .unwrap()
            .unwrap();
        let conditions = lossy.net_conditions().unwrap().unwrap();
        assert_eq!(
            (conditions.loss_percent, conditions.reorder_percent),
            (2.0, 1.5)
        );
        let slow = options(&["--server", "--net-delay", "120", "--net-stall", "0.5"])
            .unwrap()
            .unwrap();
        let conditions = slow.net_conditions().unwrap().unwrap();
        assert_eq!(
            (
                conditions.delay_ms,
                conditions.jitter_ms,
                conditions.stall_percent
            ),
            (120, 0, 0.5)
        );
        assert!(options(&[]).unwrap().unwrap().net_conditions().is_none());
        let player = options(&[
            "--headless",
            "--play-player",
            "2",
            "--play-players",
            "2",
            "--net-jitter",
            "30",
        ])
        .unwrap()
        .unwrap();
        assert!(player.net_conditions().is_some());
    }

    #[test]
    fn editor_players_never_use_exported_saves_and_only_discover_assigned_games() {
        let mut manifest: CreationManifest = serde_json::from_value(serde_json::json!({
            "format":"rot-application","version":5,"title":"Game",
            "scene":"scene.json","meshes":{},"texture_roles":{},"tick_nanos":16_666_667
        }))
        .unwrap();
        let play = options(&["--play-player", "2", "--play-players", "2"])
            .unwrap()
            .unwrap();
        let shipped = options(&[]).unwrap().unwrap();
        let local = launch_identity(&play, &manifest);
        assert!(local.save_name.is_none());
        assert_eq!(local.discovery, rot_app::Discovery::default());
        assert_eq!(
            launch_identity(&shipped, &manifest).save_name.as_deref(),
            Some("Game")
        );
        for key in ["Demo", "rot/0123456789abcdef0123456789abcdef"] {
            manifest.game_name = Some(key.into());
            let local = launch_identity(&play, &manifest);
            let game = launch_identity(&shipped, &manifest);
            assert!(local.save_name.is_none());
            assert_eq!(
                game.save_name,
                Some(rot_support::save_data::game_directory_name(key))
            );
            assert_eq!(local.discovery, game.discovery);
            assert_ne!(local.discovery, rot_app::Discovery::default());
        }
    }

    #[test]
    fn a_development_descriptor_opens_the_native_player_in_development_mode() {
        let descriptor = |development: bool| -> CreationManifest {
            let mut value = serde_json::json!({
                "format":"rot-application","version":5,"title":"Game",
                "scene":"scene.json","meshes":{},"texture_roles":{},"tick_nanos":16_666_667
            });
            if development {
                value["development"] = serde_json::json!(true);
            }
            serde_json::from_value(value).unwrap()
        };
        let native = options(&[]).unwrap().unwrap();
        let flagged = options(&["--development"]).unwrap().unwrap();
        let headless = options(&["--headless"]).unwrap().unwrap();
        assert!(!development_mode(&native, &descriptor(false)));
        assert!(development_mode(&native, &descriptor(true)));
        assert!(development_mode(&flagged, &descriptor(false)));
        assert!(offers_debugger(&descriptor(true)));
        assert!(
            !offers_debugger(&descriptor(false)),
            "--development does not"
        );
        assert!(!development_mode(&headless, &descriptor(true)));
    }

    #[test]
    fn creation_selection_and_schedule_readers_enforce_file_and_syntax_bounds() {
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("application");
        let descriptor = directory.path().join(DESCRIPTOR_NAME);
        let default = Options::default();
        assert!(select_creation(&default, &executable).is_err());

        let path = directory.path().join("input.json");
        let actions = ActionMap::new();
        std::fs::write(&path, b"[{},{}]").unwrap();
        assert_eq!(
            read_input_frames(Some(&path), 2, &actions).unwrap().len(),
            2
        );
        assert!(read_input_frames(Some(&path), 1, &actions).is_err());
        std::fs::write(&path, r#"[{"unknown":{"type":"axis1d","value":1}}]"#).unwrap();
        assert!(read_input_frames(Some(&path), 2, &actions).is_err());
        // Gamepad slots ride in a `$pads` entry; a bad slot names its frame.
        std::fs::write(
            &path,
            r#"[{"$pads":{"type":"pads","2":{"connected":true}}}]"#,
        )
        .unwrap();
        assert_eq!(
            read_input_frames(Some(&path), 1, &actions).unwrap().len(),
            1
        );
        std::fs::write(
            &path,
            r#"[{},{"$pads":{"type":"pads","2":{"actions":{"jump":{"type":"axis1d","value":1}}}}}]"#,
        )
        .unwrap();
        let error = read_input_frames(Some(&path), 2, &actions).unwrap_err();
        assert!(
            error.contains("Input frame 2") && error.contains("'$pads' slot 2"),
            "{error}"
        );

        let commands = directory.path().join("commands.json");
        std::fs::write(
            &commands,
            r#"[{"binding_id":"app","command_id":"apply","expected_commit_revision":"0","args":{}}]"#,
        )
        .unwrap();
        assert_eq!(read_commands(Some(&commands)).unwrap().len(), 1);
        std::fs::write(
            &commands,
            r#"[{"binding_id":"app","command_id":"apply","expected_commit_revision":"01","args":{}}]"#,
        )
        .unwrap();
        assert!(read_commands(Some(&commands)).is_err());

        let activations = directory.path().join("activations.json");
        std::fs::write(
            &activations,
            r#"[{"after_tick":"0","button_id":"apply"},{"after_tick":"2","button_id":"apply"}]"#,
        )
        .unwrap();
        assert_eq!(
            read_hud_activations(Some(&activations), 2).unwrap().len(),
            2
        );
        std::fs::write(
            &activations,
            r#"[{"after_tick":"2","button_id":"apply"},{"after_tick":"1","button_id":"apply"}]"#,
        )
        .unwrap();
        assert!(read_hud_activations(Some(&activations), 2).is_err());

        std::fs::write(&descriptor, b"invalid JSON").unwrap();
        assert_eq!(select_creation(&default, &executable).unwrap(), descriptor);
        std::fs::remove_file(&descriptor).unwrap();
        std::fs::create_dir(&descriptor).unwrap();
        assert!(select_creation(&default, &executable).is_err());
        #[cfg(unix)]
        {
            std::fs::remove_dir(&descriptor).unwrap();
            let target = directory.path().join("descriptor-source.json");
            std::fs::write(&target, b"{}").unwrap();
            std::os::unix::fs::symlink(&target, &descriptor).unwrap();
            assert!(select_creation(&default, &executable).is_err());
        }
        let explicit = options(&["--creation", "another-name.json"])
            .unwrap()
            .unwrap();
        assert!(select_creation(&explicit, &executable).is_err());
    }
}

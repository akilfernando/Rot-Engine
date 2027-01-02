//! Runtime host application for packaged v23 creations.

use std::{
    collections::BTreeMap,
    sync::{mpsc, Arc},
    time::Duration,
};

use rot_app::audio::{Output as AudioOutput, OutputStatus};
use rot_app::creation::{BuildScene, SceneCatalog, StartupTransition};
use rot_app::hud::{paint_hud, HudPresentationMode};
use rot_app::ResourceRoot;
use rot_app::{egui, Application, Content, MeshMap, Step, TextureMap};
use rot_behavior::{
    Diagnostic, Engine, Limits, PreparedComponentScene, Runtime, SceneRequest, SceneSession,
};
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::hud::{resolve_hud, HudCache, ResolvedHud};
use rot_scene::input::{
    ActionFrame, ActionMap, ActionValue, CursorSettings, GamepadFrame, InputKey, InputSettings,
    KeyEventAccumulator, NativeInputFrame, PhysicalInput,
};
use rot_support::save_data::SaveStore;

#[cfg(test)]
mod additive_sample_tests;
#[cfg(test)]
mod animation_clips_sample_tests;
#[cfg(test)]
mod breakables_sample_tests;
#[cfg(test)]
mod button_counter_sample_tests;
#[cfg(test)]
mod camera_tools_sample_tests;
mod commands;
#[cfg(test)]
mod debug_draw_sample_tests;
#[cfg(test)]
mod debugger_tests;
#[cfg(test)]
mod decal_sample_tests;
#[cfg(test)]
mod dive_sample_tests;
#[cfg(test)]
mod drawbridge_sample_tests;
#[cfg(test)]
mod force_volume_sample_tests;
mod held_parts;
#[cfg(test)]
mod hill_road_sample_tests;
#[cfg(test)]
mod host_decides_sample_tests;
mod hud_controls;
#[cfg(test)]
mod input_device_tests;
#[cfg(test)]
mod input_modes_sample_tests;
#[cfg(test)]
mod joint_break_tests;
mod kept;
#[cfg(test)]
mod kept_music_sample_tests;
#[cfg(test)]
mod language_assets_tests;
#[cfg(test)]
mod large_world_sample_tests;
#[cfg(test)]
mod lens_sample_tests;
#[cfg(test)]
mod light_shafts_sample_tests;
#[cfg(test)]
mod light_shapes_sample_tests;
#[cfg(test)]
mod loading_screen_sample_tests;
#[cfg(test)]
mod long_valley_sample_tests;
#[cfg(test)]
mod material_instance_sample_tests;
#[cfg(test)]
mod material_shader_sample_tests;
#[cfg(test)]
mod net_sample_tests;
#[cfg(test)]
mod net_scene_load_tests;
#[cfg(test)]
mod net_session_tests;
#[cfg(test)]
mod paper_scout_sample_tests;
#[cfg(test)]
mod platformer_2d_tests;
mod recording;
#[cfg(test)]
mod reference_sample_tests;
#[cfg(test)]
mod ribbon_sample_tests;
#[cfg(test)]
mod right_to_left_sample_tests;
#[cfg(test)]
mod save_objects_sample_tests;
mod scene_load;
#[cfg(test)]
mod screen_reflections_sample_tests;
mod server_log;
#[cfg(test)]
mod shader_value_tests;
#[cfg(test)]
mod snapshot_move_tests;
#[cfg(test)]
mod snow_storm_sample_tests;
#[cfg(test)]
mod sprite_sample_tests;
#[cfg(test)]
mod surface_layers_sample_tests;
#[cfg(test)]
mod timeline_files_sample_tests;
#[cfg(test)]
mod timeline_sample_tests;
#[cfg(test)]
mod torch_cellar_sample_tests;
#[cfg(test)]
mod touch_tests;
#[cfg(test)]
mod touch_walk_sample_tests;
#[cfg(test)]
mod two_players_sample_tests;
#[cfg(test)]
mod ui_input_sample_tests;
#[cfg(test)]
mod visual_script_test;
#[cfg(test)]
mod water_sample_tests;
#[cfg(test)]
mod windy_yard_sample_tests;
#[cfg(test)]
mod world_canvas_sample_tests;
use commands::CommandUi;
pub use commands::{dispatch_command, CommandRequest};
use hud_controls::HudControls;

#[derive(Clone)]
enum Destination {
    Startup(StartupTransition),
    Listed(BuildScene),
}

struct StartTarget {
    file: Option<String>,
    prepared: PreparedComponentScene,
    content: Content,
    sounds: rot_app::audio::Sounds,
    clips: rot_app::creation::LoadedClips,
    parts: Option<Arc<rot_app::creation::PartFiles>>,
    title: String,
}

impl StartTarget {
    /// `previous` is the running scene's clips. A clip with the same ID and
    /// payload is shared rather than decoded again; `previous` is not changed,
    /// so a failed destination leaves the running scene intact.
    fn load(
        root: &ResourceRoot,
        route: &Destination,
        dt: Duration,
        previous: &rot_app::creation::LoadedClips,
        addressed: Option<&rot_app::creation::AddressedGame>,
    ) -> Result<Self, String> {
        Self::load_counting(root, route, dt, previous, addressed, &Default::default())
    }

    /// [`Self::load`], adding one to `stages` as each of its
    /// [`rot_behavior::SCENE_LOAD_STAGES`] stages finishes.
    fn load_counting(
        root: &ResourceRoot,
        route: &Destination,
        dt: Duration,
        previous: &rot_app::creation::LoadedClips,
        addressed: Option<&rot_app::creation::AddressedGame>,
        stages: &std::sync::atomic::AtomicU8,
    ) -> Result<Self, String> {
        let done = || stages.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let (resources, manifest, runtime_scene) = match route {
            Destination::Startup(route) => route.load_destination(root)?,
            Destination::Listed(entry) => entry.load_destination(root)?,
        };
        if manifest.tick_duration() != dt {
            return Err("Start Transition scenes require the same fixed tick duration.".into());
        }
        done();
        let parts = manifest.part_files(&resources, runtime_scene.scene())?;
        let own = parts.as_deref();
        let meshes = manifest.load_meshes_without(&resources, own)?;
        done();
        let textures = manifest.load_textures_without(&resources, own)?;
        let atlases = manifest.load_atlases(&resources, &textures)?;
        done();
        let sounds = manifest.load_sounds_without(&resources, own)?;
        done();
        let clips = manifest.load_clips_without(&resources, previous, own)?;
        done();
        let prepared = PreparedComponentScene::with_addressed(
            Arc::from(runtime_scene.into_scene()),
            0,
            addressed.map(|game| game.all()),
            None,
        )
        .map_err(|error| error.to_string())?;
        let content = Content::from_packed_frame(
            prepared.initial_frame().clone(),
            meshes,
            textures,
            atlases,
        )?;
        done();
        Ok(Self {
            file: match route {
                Destination::Listed(entry) => Some(entry.file.clone()),
                Destination::Startup(_) => None,
            },
            prepared,
            content,
            sounds,
            clips,
            parts,
            title: manifest.title,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SavePublication {
    Accepted,
    Candidate,
    Discard,
}

/// Tick reports a Development Build keeps until its Profiler takes them.
const MAX_SCRIPT_REPORTS: usize = 64;

/// Standalone runtime application driving a packaged v23 scene.
pub struct PlayerApp {
    /// The game is played for its pictures and sound (`--render-sequence`).
    recording: Option<recording::Recording>,
    /// Rumble from the last committed tick, for the native host only.
    rumble: Option<rot_scene::input::RumbleCommand>,
    title: String,
    prepared: PreparedComponentScene,
    content: Content,
    /// What comes and goes with World Parts.
    parts: held_parts::HeldParts,
    fixed_dt: Duration,
    engine: Option<Engine>,
    runtime: Option<Runtime>,
    needs_reset: bool,
    diagnostic: Option<Diagnostic>,
    action_keys: KeyEventAccumulator,
    input_settings: InputSettings,
    audio_settings: rot_scene::audio_mixer::AudioMixerSettings,
    physics_settings: rot_scene::physics_settings::PhysicsSettings,
    game_variables: Vec<rot_scene::game_variables::GameVariable>,
    shader_values: Vec<rot_scene::shader_values::ShaderValue>,
    string_table: Option<Arc<rot_scene::localization::StringTable>>,
    language_assets: Option<Arc<rot_scene::localization::assets::LanguageAssets>>,
    localization: rot_scene::localization::LocalizationSettings,
    system_languages: Arc<[String]>,
    /// What `"local"` means in a script's dates; UTC when not given.
    time_zone: Arc<rot_support::platform::time_zone::TimeZone>,
    quality_settings: rot_scene::quality::QualitySettings,
    /// The window the host last reported, for `host.window.get()`.
    window_state: Option<rot_scene::window_settings::WindowState>,
    gamepad_connected: bool,
    /// Which gamepad slots hold a pad, for an accumulator made at Reset.
    gamepad_slots: [bool; rot_scene::input::MAX_GAMEPADS],
    /// The Game view's size in pixels for Lua's screen conversions.
    game_screen: Option<[u32; 2]>,
    physical_input_owned: bool,
    script_logs_to_stderr: bool,
    /// Whether `host.debug` shapes are queued and drawn (`--debug-draw`).
    debug_draw: bool,
    /// The Development Build's Profiler is on: ticks time their systems
    /// and Lua.
    script_timing: bool,
    /// Each tick's report since the host last took them, by game tick.
    script_reports: Vec<(u64, rot_behavior::script_profile::Report)>,
    /// Typed commands: allowed only in a Development Build, queued for the
    /// next ticks, and what the ticks that ran them logged.
    commands: TypedCommands,
    /// The script debugger's port, in a Development Build only.
    debugger: Option<Arc<rot_app::debug_link::Port>>,
    /// What this scene's scripts are called, for the port.
    debug_scripts: rot_behavior::debug_scripts::RunningScripts,
    /// The log file `host.log_path()` returns.
    log_path: Option<String>,
    /// `host.net.play_player` and `host.net.play_players`: (1, 1) unless
    /// the editor started this game as an extra player.
    play_players: (u8, u8),
    /// A server with no window (`--server`): what its session does is
    /// written to standard output, and why it ended is kept here.
    server: Option<server_log::ServerLog>,
    pending_input: Option<ActionFrame>,
    last_input: Option<(u64, ActionFrame, &'static str)>,
    run_epoch: u64,
    command_ui: CommandUi,
    command_receipt: Option<rot_behavior::CommandReceipt>,
    hud_cache: HudCache,
    ui_painter: rot_app::hud::GameUiPainter,
    ui_navigation: rot_app::GameUiNavigation,
    /// The Canvases in the world.
    world_ui: rot_app::GameUiWorld,
    ui_start: bool,
    host_running: bool,
    hud_controls: HudControls,
    sounds: rot_app::audio::Sounds,
    audio: AudioOutput,
    clips: rot_app::creation::LoadedClips,
    start_transition: Option<(ResourceRoot, StartupTransition)>,
    catalog: Option<(ResourceRoot, Arc<SceneCatalog>)>,
    initial_session: Option<SceneSession>,
    save_store: Option<SaveStore>,
    save_publication: SavePublication,
    queued_load: Option<String>,
    quit: bool,
    asynchronous_start: bool,
    pending_start: Option<mpsc::Receiver<Result<StartTarget, String>>>,
    host_tick_origin: u64,
    scene_switched: bool,
    scene_switch_pending_presentation: bool,
    /// Only windowed games network; headless runs stay offline. A
    /// destination scene gets a fresh driver, so a scene change closes it.
    net: Option<rot_app::NetDriver>,
    /// A tick polled the driver since the host last asked for servicing.
    net_polled: bool,
    /// The queued or prepared load is one the session's host chose
    /// (`host.net.load_scene`): the destination keeps this driver.
    net_load: bool,
    /// Objects the running scene keeps, taken when its load was queued and
    /// merged into the destination once it is prepared.
    pending_kept: Option<Arc<rot_behavior::KeptObjects>>,
    /// A script's `host.load_scene_async` being prepared on a thread while
    /// the scene plays.
    preparing: Option<scene_load::Preparing>,
}

impl PlayerApp {
    /// Load authored v23 scene and resources without executing scripts until `reset`.
    pub fn from_component_scene(
        title: String,
        scene: Box<ComponentScene>,
        meshes: MeshMap,
        textures: TextureMap,
        fixed_dt: Duration,
    ) -> Result<Self, String> {
        Self::from_packed_scene(title, scene, meshes, textures, None, fixed_dt)
    }

    /// [`Self::from_component_scene`] with a build's atlas pages.
    pub fn from_packed_scene(
        title: String,
        scene: Box<ComponentScene>,
        meshes: MeshMap,
        textures: TextureMap,
        atlases: Option<Arc<rot_assets::AtlasMap>>,
        fixed_dt: Duration,
    ) -> Result<Self, String> {
        let prepared =
            PreparedComponentScene::new(Arc::from(scene), 0).map_err(|error| error.to_string())?;
        let content = Content::from_packed_frame(
            prepared.initial_frame().clone(),
            meshes,
            textures,
            atlases,
        )?;
        Self::with_content(title, prepared, content, fixed_dt)
    }

    fn with_content(
        title: String,
        prepared: PreparedComponentScene,
        content: Content,
        fixed_dt: Duration,
    ) -> Result<Self, String> {
        if !(Duration::from_millis(1)..=Duration::from_secs(1)).contains(&fixed_dt) {
            return Err("Creation fixed tick duration must be 1 ms..=1 s".into());
        }
        let action_keys = KeyEventAccumulator::new(prepared.scene().actions.clone())
            .map_err(|e| e.to_string())?;
        Ok(Self {
            recording: None,
            rumble: None,
            title,
            prepared,
            content,
            parts: Default::default(),
            fixed_dt,
            engine: None,
            runtime: None,
            needs_reset: true,
            diagnostic: None,
            action_keys,
            input_settings: InputSettings::default(),
            audio_settings: Default::default(),
            physics_settings: Default::default(),
            game_variables: Vec::new(),
            shader_values: Vec::new(),
            string_table: None,
            language_assets: None,
            localization: Default::default(),
            system_languages: Arc::default(),
            time_zone: Arc::default(),
            quality_settings: Default::default(),
            window_state: None,
            gamepad_connected: false,
            gamepad_slots: [false; rot_scene::input::MAX_GAMEPADS],
            game_screen: None,
            physical_input_owned: false,
            script_logs_to_stderr: false,
            debug_draw: false,
            script_timing: false,
            script_reports: Vec::new(),
            commands: TypedCommands::default(),
            debugger: None,
            debug_scripts: Default::default(),
            log_path: None,
            play_players: (1, 1),
            server: None,
            pending_input: None,
            last_input: None,
            run_epoch: 0,
            command_ui: CommandUi::default(),
            command_receipt: None,
            hud_cache: HudCache::default(),
            ui_painter: Default::default(),
            ui_navigation: Default::default(),
            world_ui: Default::default(),
            ui_start: false,
            host_running: false,
            hud_controls: HudControls::default(),
            sounds: BTreeMap::new(),
            audio: AudioOutput::default(),
            clips: Default::default(),
            start_transition: None,
            catalog: None,
            initial_session: None,
            save_store: None,
            save_publication: SavePublication::Accepted,
            queued_load: None,
            quit: false,
            asynchronous_start: false,
            pending_start: None,
            host_tick_origin: 0,
            scene_switched: false,
            scene_switch_pending_presentation: false,
            net: None,
            net_polled: false,
            net_load: false,
            pending_kept: None,
            preparing: None,
        })
    }

    /// Lets the game host, join, announce and search, as `discovery` says.
    pub fn enable_network(&mut self, discovery: rot_app::Discovery) {
        self.net = Some(rot_app::NetDriver::new(discovery));
    }

    /// Queue and draw `host.debug` shapes. Off unless the game was started
    /// with `--debug-draw` or `ROT_DEBUG_DRAW=1`; then each call returns
    /// at once.
    pub fn set_debug_draw(&mut self, enabled: bool) {
        self.debug_draw = enabled;
        if let Some(engine) = &mut self.engine {
            engine.set_debug_draw(enabled);
        }
    }

    /// Take typed commands (`host.commands`), as a Development Build does.
    /// Off, every line is refused and no handler runs.
    pub fn allow_commands(&mut self, allowed: bool) {
        self.commands.allowed = allowed;
        if let Some(engine) = &mut self.engine {
            engine.set_commands_enabled(allowed);
        }
    }

    /// Let the editor's script debugger attach over the Profiler's link: in a
    /// Development Build, and not in a release build that was started with
    /// `--development`.
    pub fn allow_debugger(&mut self, development_build: bool) {
        self.debugger = development_build.then(Default::default);
    }

    /// The log file scripts read with `host.log_path()`.
    pub fn set_log_path(&mut self, path: Option<String>) {
        self.log_path = path.clone();
        if let Some(engine) = &mut self.engine {
            engine.set_log_path(path);
        }
    }

    /// Which player of the editor's Play this game is, and how many there
    /// are (`--play-player`, `--play-players`). Fixed for the run.
    pub fn set_play_players(&mut self, player: u8, players: u8) {
        self.play_players = (player, players);
        if let Some(engine) = &mut self.engine {
            engine.set_play_players(player, players);
            engine.set_play_on_after_peer_faults((player, players) == (1, 1));
        }
    }

    /// Each Net Sync object's owner while in a session: (peer, this game).
    pub fn net_owners(&self) -> Option<std::collections::BTreeMap<String, (u32, bool)>> {
        self.runtime.as_ref()?.net_owners()
    }

    /// Silence everything this game plays (`--mute`).
    pub fn set_audio_muted(&mut self, muted: bool) {
        self.audio.set_muted(muted);
    }

    /// Keep headless stdout available for the JSON report, including during scene transitions.
    pub fn route_script_logs_to_stderr(&mut self) {
        self.script_logs_to_stderr = true;
    }

    pub fn set_start_transition(&mut self, root: ResourceRoot, route: StartupTransition) {
        self.start_transition = Some((root, route));
    }

    pub fn set_catalog(&mut self, root: ResourceRoot, catalog: SceneCatalog) {
        self.catalog = Some((root, Arc::new(catalog)));
    }

    pub fn has_scene_routes(&self) -> bool {
        self.has_start_transition()
            || self
                .catalog
                .as_ref()
                .is_some_and(|(_, catalog)| catalog.scenes.len() > 1)
    }

    pub fn quit_requested(&self) -> bool {
        self.quit
    }

    pub fn has_start_transition(&self) -> bool {
        self.start_transition
            .as_ref()
            .is_some_and(|(_, route)| route.source_scene_id == self.prepared.scene().id)
    }

    pub fn prepare_start_on_worker(&mut self) {
        self.asynchronous_start = true;
    }

    pub fn start_transition_pending(&self) -> bool {
        self.pending_start.is_some()
    }

    pub fn switched_scene(&self) -> bool {
        self.scene_switched
    }

    /// The running scene's decoded clips and their cumulative cost.
    pub fn loaded_clips(&self) -> &rot_app::creation::LoadedClips {
        &self.clips
    }

    pub fn is_static_component(&self) -> bool {
        if let Some(runtime) = &self.runtime {
            return runtime.is_static_component();
        }
        let Ok(hierarchy) = ObjectHierarchy::build(&self.prepared.scene().objects) else {
            return false;
        };
        let has_script = self
            .prepared
            .scene()
            .objects
            .iter()
            .enumerate()
            .filter(|(index, _)| hierarchy.effectively_enabled[*index])
            .any(|(_, object)| {
                object.components.iter().any(|component| {
                    component.enabled && matches!(component.kind, Component::Script { .. })
                })
            });
        let has_animation = !self
            .prepared
            .scene()
            .active_animation_clip_ids(&hierarchy)
            .is_empty();
        !has_script && !has_animation
    }

    pub fn authored_actions(&self) -> &ActionMap {
        &self.prepared.scene().actions
    }

    pub fn authored_hud(&self) -> &rot_scene::hud::Hud {
        &self.prepared.scene().hud
    }

    pub fn scene_id(&self) -> &str {
        &self.prepared.scene().id
    }

    pub fn authored_scene_json(&self) -> Result<serde_json::Value, String> {
        serde_json::to_value(self.prepared.scene().as_ref()).map_err(|e| e.to_string())
    }

    pub fn runtime_scene_json(&self) -> Result<serde_json::Value, String> {
        if let Some(updated) = self
            .runtime
            .as_ref()
            .and_then(Runtime::updated_component_scene)
        {
            serde_json::to_value(updated).map_err(|e| e.to_string())
        } else {
            serde_json::to_value(self.prepared.scene().as_ref()).map_err(|e| e.to_string())
        }
    }

    pub fn world_matrices_json(&self) -> Option<serde_json::Value> {
        let runtime = self.runtime.as_ref()?;
        let scene = runtime.component_scene()?;
        let matrices = runtime.world_matrices()?;
        let map = scene
            .objects
            .iter()
            .zip(matrices)
            .map(|(object, matrix)| (&object.id, matrix.to_cols_array_2d()))
            .collect::<BTreeMap<_, _>>();
        serde_json::to_value(map).ok()
    }

    fn start_error(reason: String) -> String {
        format!("Scene transition failed. {reason} Restore the destination package and Reset.")
    }

    fn start_transition(&mut self, host_tick: u64) -> Result<(), String> {
        let (root, route) = self
            .start_transition
            .as_ref()
            .expect("transition press matched");
        self.prepare_destination(root.clone(), Destination::Startup(route.clone()), host_tick)
    }

    fn prepare_destination(
        &mut self,
        root: ResourceRoot,
        route: Destination,
        host_tick: u64,
    ) -> Result<(), String> {
        if !self.asynchronous_start {
            let addressed = self.parts.addressed();
            let target = StartTarget::load(
                &root,
                &route,
                self.fixed_dt,
                &self.clips,
                addressed.as_deref(),
            )
            .map_err(Self::start_error)?;
            return self
                .commit_start_transition(target, host_tick)
                .map_err(Self::start_error);
        }
        let (send, receive) = mpsc::sync_channel(1);
        let dt = self.fixed_dt;
        // Shares the running scene's decoded clips; no clip data is copied.
        let previous = self.clips.clone();
        let addressed = self.parts.addressed();
        std::thread::Builder::new()
            .name("rot-start-transition".into())
            .spawn(move || {
                let _ = send.send(StartTarget::load(
                    &root,
                    &route,
                    dt,
                    &previous,
                    addressed.as_deref(),
                ));
            })
            .map_err(|error| Self::start_error(error.to_string()))?;
        self.pending_start = Some(receive);
        Ok(())
    }

    fn poll_start_transition(&mut self, host_tick: u64) -> Result<(), String> {
        let result = match self
            .pending_start
            .as_ref()
            .expect("pending target")
            .try_recv()
        {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("The destination could not be prepared.".into())
            }
        };
        self.pending_start = None;
        let result = match result {
            Ok(target) => self.commit_start_transition(target, host_tick),
            Err(error) => {
                if std::mem::take(&mut self.net_load) {
                    if let Some(net) = &mut self.net {
                        net.scene_failed(&error);
                    }
                }
                Err(error)
            }
        };
        result.map_err(Self::start_error)
    }

    fn commit_start_transition(
        &mut self,
        mut target: StartTarget,
        host_tick: u64,
    ) -> Result<(), String> {
        let kept = match self.pending_kept.take() {
            Some(kept) => match self.carry_kept(&kept, &mut target) {
                Ok(arrival) => Some(arrival),
                Err(refusal) => {
                    self.refuse_load(refusal, Some(host_tick));
                    return Ok(());
                }
            },
            None => None,
        };
        let next_epoch = self
            .run_epoch
            .checked_add(1)
            .ok_or("Runtime identity exhausted")?;
        // The old scene's saves are on disk before the new one starts.
        self.finish_saves();
        let mut candidate =
            Self::with_content(target.title, target.prepared, target.content, self.fixed_dt)?;
        candidate.hold(target.parts, self.parts.addressed());
        candidate.save_publication = SavePublication::Candidate;
        candidate.save_store.clone_from(&self.save_store);
        // A load the session's host chose keeps the session; any other
        // closes it.
        let net_load = std::mem::take(&mut self.net_load);
        let carried = if net_load { self.net.take() } else { None };
        candidate.net = if net_load {
            None
        } else {
            self.net.as_ref().map(rot_app::NetDriver::restarted)
        };
        candidate.catalog = self.catalog.clone();
        // A later Reset rebuilds the session from this table and the saved
        // language; without it every localized key would resolve to nothing.
        candidate.string_table = self.string_table.clone();
        candidate.language_assets = self.language_assets.clone();
        candidate.localization = self.localization.clone();
        candidate.system_languages = self.system_languages.clone();
        candidate.time_zone = self.time_zone.clone();
        candidate.quality_settings = self.quality_settings;
        candidate.window_state = self.window_state;
        candidate.asynchronous_start = self.asynchronous_start;
        candidate.start_transition = self.start_transition.clone();
        candidate.host_running = self.host_running;
        let file = target
            .file
            .or_else(|| candidate.current_file())
            .unwrap_or_else(|| candidate.prepared.scene().id.clone());
        candidate.initial_session = self.runtime.as_ref().map(|r| {
            if carried.is_some() {
                r.net_scene_session_for(file)
            } else {
                r.scene_session_for(file).with_kept(kept)
            }
        });
        candidate.script_logs_to_stderr = self.script_logs_to_stderr;
        candidate.debug_draw = self.debug_draw;
        candidate.commands.allowed = self.commands.allowed;
        candidate.script_timing = self.script_timing;
        candidate.debugger.clone_from(&self.debugger);
        candidate.log_path = self.log_path.clone();
        candidate.play_players = self.play_players;
        if self.server.is_some() {
            candidate.server = self.server.clone();
            candidate.audio = AudioOutput::offline(Default::default());
        }
        candidate.record_as(self.recording);
        candidate.audio.set_muted(self.audio.muted());
        candidate.set_sounds(target.sounds);
        candidate.set_clips(target.clips);
        candidate.set_input_settings(self.input_settings);
        candidate.set_audio_settings(self.audio_settings.clone());
        candidate.set_physics_settings(self.physics_settings.clone());
        candidate.set_game_variables(self.game_variables.clone());
        candidate.set_shader_values(self.shader_values.clone());
        candidate.gamepad_connected = self.gamepad_connected;
        candidate.gamepad_slots = self.gamepad_slots;
        let started = candidate
            .reset()
            .and_then(|()| candidate.content.validate());
        if let Err(error) = started {
            if let Some(mut net) = carried {
                net.scene_failed(&error);
                self.net = Some(net);
            }
            return Err(error);
        }
        if let Some(mut net) = carried {
            net.scene_ready();
            candidate.net = Some(net);
        }
        candidate.carry_audio(&mut self.audio);
        candidate.physical_input_owned = self.physical_input_owned;
        let next_keys = std::mem::replace(
            &mut candidate.action_keys,
            KeyEventAccumulator::new(ActionMap::new()).expect("empty map is valid"),
        );
        self.action_keys.switch_scene(next_keys);
        std::mem::swap(&mut candidate.action_keys, &mut self.action_keys);
        candidate.run_epoch = next_epoch;
        candidate.host_tick_origin = host_tick;
        candidate.scene_switched = true;
        candidate.scene_switch_pending_presentation = true;
        // Destination startup is accepted now. The old world's separate
        // teardown must not publish over the accepted destination snapshot.
        self.save_publication = SavePublication::Discard;
        candidate.save_publication = SavePublication::Accepted;
        if let Some(port) = &self.debugger {
            port.engine_replaced();
        }
        *self = candidate;
        self.queue_saves();
        Ok(())
    }

    fn current_file(&self) -> Option<String> {
        let (_, catalog) = self.catalog.as_ref()?;
        catalog
            .scenes
            .iter()
            .find(|s| s.scene_id == self.prepared.scene().id)
            .map(|s| s.file.clone())
    }

    fn collect_scene_request(&mut self) {
        match self.runtime.as_mut().and_then(Runtime::take_scene_request) {
            Some(SceneRequest::Quit) => self.quit = true,
            Some(SceneRequest::Load(file)) => {
                self.queued_load = Some(file);
                self.net_load = false;
            }
            Some(SceneRequest::NetLoad(scene)) => {
                let listed = self.catalog.as_ref().and_then(|(_, catalog)| {
                    catalog.scenes.iter().find(|entry| entry.scene_id == scene)
                });
                match (listed, self.net.as_mut()) {
                    (Some(entry), _) => {
                        self.queued_load = Some(entry.file.clone());
                        self.net_load = true;
                    }
                    // This game's build lacks the scene: it leaves the
                    // session with the reason and keeps playing offline.
                    (None, Some(net)) => {
                        net.scene_failed(&format!(
                            "this game's Scenes in Build has no scene {scene:?}"
                        ));
                    }
                    (None, None) => {}
                }
            }
            None => {}
        }
    }

    /// Where a listed scene's package is.
    fn destination(&self, file: &str) -> Result<(ResourceRoot, Destination), String> {
        self.catalog
            .as_ref()
            .and_then(|(root, catalog)| {
                let entry = catalog.scenes.iter().find(|entry| entry.file == file)?;
                Some((root.clone(), Destination::Listed(entry.clone())))
            })
            .or_else(|| {
                // Older Start Button targets may exist outside an explicit build list.
                // They can reload themselves without exposing an unlisted load alias.
                let (root, route) = self.start_transition.as_ref()?;
                (route.target_scene_id == self.prepared.scene().id
                    && file == self.prepared.scene().id)
                    .then(|| (root.clone(), Destination::Startup(route.clone())))
            })
            .ok_or_else(|| format!("Missing packaged scene {file:?}"))
    }

    fn consume_scene_request(&mut self, host_tick: u64) -> Result<bool, String> {
        let activated = self
            .runtime
            .as_ref()
            .and_then(Runtime::activated_scene_load);
        self.collect_scene_request();
        if let Some(target) = self.take_prepared(activated) {
            return self.switch_to_prepared(target, host_tick);
        }
        match self.queued_load.take() {
            None => Ok(self.quit),
            Some(file) => {
                let destination = self.destination(&file)?;
                // A load the network session's host chose keeps nothing.
                self.pending_kept = None;
                if !self.net_load {
                    match self.runtime.as_ref().map(Runtime::kept_objects) {
                        Some(Err(refusal)) => {
                            self.refuse_load(refusal, None);
                            return Ok(false);
                        }
                        Some(Ok(kept)) => self.pending_kept = kept,
                        None => {}
                    }
                }
                self.live_step_committed();
                if let Err(error) =
                    self.prepare_destination(destination.0, destination.1, host_tick)
                {
                    if std::mem::take(&mut self.net_load) {
                        if let Some(net) = &mut self.net {
                            net.scene_failed(&error);
                        }
                    }
                    return Err(error);
                }
                Ok(true)
            }
        }
    }

    pub fn diagnostic(&self) -> Option<&Diagnostic> {
        self.diagnostic.as_ref()
    }

    pub fn set_input_settings(&mut self, settings: InputSettings) {
        self.input_settings = settings;
        self.action_keys.set_settings(settings);
    }

    pub fn set_physics_settings(&mut self, settings: rot_scene::physics_settings::PhysicsSettings) {
        self.physics_settings = settings;
    }

    /// The project's Game Variables; a new Play session starts at their
    /// defaults.
    pub fn set_game_variables(&mut self, variables: Vec<rot_scene::game_variables::GameVariable>) {
        self.game_variables = variables;
    }

    /// The project's Shader Values; a new Play session starts at their
    /// defaults.
    pub fn set_shader_values(&mut self, values: Vec<rot_scene::shader_values::ShaderValue>) {
        self.shader_values = values;
    }

    /// The game's `strings.csv`, shown in its first language until the
    /// player's saved choice or a script says otherwise.
    pub fn set_string_table(&mut self, table: Arc<rot_scene::localization::StringTable>) {
        self.string_table = Some(table);
        self.needs_reset = true;
    }

    /// The game's `localized-assets.csv`: the pictures and sounds each
    /// language uses instead of the ones the game names. Their textures and
    /// sounds are loaded with the scene's own.
    pub fn set_language_assets(
        &mut self,
        assets: Arc<rot_scene::localization::assets::LanguageAssets>,
    ) {
        self.language_assets = Some(assets);
        self.needs_reset = true;
    }

    /// The project's default and fallback languages, and the system's
    /// languages the game may start in. Pass none for a run that must not
    /// depend on the machine.
    pub fn set_localization(
        &mut self,
        settings: rot_scene::localization::LocalizationSettings,
        system_languages: Arc<[String]>,
    ) {
        self.localization = settings;
        self.system_languages = system_languages;
        self.needs_reset = true;
    }

    /// The player's time zone, for scripts that write local dates. Pass none
    /// for a run that must not depend on the machine: it stays in UTC.
    pub fn set_time_zone(&mut self, zone: Arc<rot_support::platform::time_zone::TimeZone>) {
        self.time_zone = zone;
        self.needs_reset = true;
    }

    /// The project's fonts for game text, in order.
    pub fn set_game_fonts(&mut self, fonts: Arc<rot_app::game_fonts::GameFonts>) {
        self.world_ui.set_fonts(fonts.clone());
        self.ui_navigation.set_fonts(fonts.clone());
        self.ui_painter.set_fonts(fonts);
    }

    /// The project's quality levels; the game starts at its level until
    /// the player's saved choice or a script says otherwise.
    pub fn set_quality_settings(&mut self, settings: rot_scene::quality::QualitySettings) {
        self.quality_settings = settings;
        self.needs_reset = true;
    }

    pub fn set_audio_settings(&mut self, settings: rot_scene::audio_mixer::AudioMixerSettings) {
        self.audio_settings = settings;
        self.needs_reset = true;
    }

    pub fn object_translation(&self, id: &str) -> Option<[f32; 3]> {
        self.runtime.as_ref()?.object_translation(id)
    }

    pub fn runtime_tick(&self) -> Option<u64> {
        self.runtime.as_ref().map(Runtime::tick)
    }

    pub fn runtime_state_report(
        &self,
    ) -> std::collections::BTreeMap<&str, &rot_scene::StateFields> {
        self.runtime
            .as_ref()
            .map(Runtime::state_report)
            .unwrap_or_default()
    }

    pub fn runtime_commit_revision(&self) -> Option<u64> {
        self.runtime.as_ref().map(Runtime::commit_revision)
    }

    pub fn last_step_commit_revision(&self) -> Option<u64> {
        self.runtime
            .as_ref()
            .and_then(Runtime::last_step_commit_revision)
    }

    pub fn command_report(&self) -> serde_json::Value {
        self.runtime.as_ref().map_or_else(
            || serde_json::json!([]),
            |runtime| {
                let rows: Vec<_> = runtime
                    .authoring_snapshot()
                    .bindings
                    .iter()
                    .filter(|(_, binding)| binding.target == rot_scene::BindingTarget::Application)
                    .flat_map(|(binding_id, binding)| {
                        binding.commands.iter().map(move |(id, definition)| {
                            serde_json::json!({"binding_id":binding_id,"command_id":id,
                        "source_id":binding.source_id,"enabled":binding.enabled,
                        "schema_hash":runtime.command_schema_hash(binding_id),
                        "argument_count":definition.arguments.len()})
                        })
                    })
                    .take(rot_scene::MAX_COMMANDS)
                    .collect();
                serde_json::json!(rows)
            },
        )
    }

    pub fn command_receipt_report(&self) -> serde_json::Value {
        self.command_receipt
            .as_ref()
            .map(commands::receipt_wire)
            .unwrap_or(serde_json::Value::Null)
    }

    pub fn query_observations(&self) -> &[rot_behavior::QueryObservation] {
        self.runtime
            .as_ref()
            .map_or(&[], Runtime::query_observations)
    }

    /// Bounded terminal/headless observation.
    pub fn hud_snapshot(&self) -> ResolvedHud {
        if let Some(runtime) = &self.runtime {
            let authoring = runtime.authoring_snapshot();
            resolve_hud(&authoring.hud, authoring, |binding, field| {
                runtime.state().binding(binding)?.get(field)
            })
        } else {
            resolve_hud(
                &self.prepared.authoring().hud,
                self.prepared.authoring().as_ref(),
                |binding, field| {
                    self.prepared
                        .authoring()
                        .bindings
                        .get(binding)?
                        .state_defaults
                        .get(field)
                },
            )
        }
    }

    pub fn hud_presentation_mode(&self) -> HudPresentationMode {
        match (&self.runtime, self.needs_reset) {
            (Some(_), true) => HudPresentationMode::Stale,
            (Some(_), false) => HudPresentationMode::Committed,
            (None, _) => HudPresentationMode::AuthoredPreview,
        }
    }

    pub fn fixed_dt(&self) -> Duration {
        self.fixed_dt
    }

    fn supply_next_input(&mut self, frame: ActionFrame) -> Result<(), String> {
        if self.needs_reset || self.runtime_tick().is_none() {
            return Err("Reset before supplying input".into());
        }
        if self.physical_input_owned || self.pending_input.is_some() {
            return Err("Input control or a supplied frame already owns the next step".into());
        }
        let frame = frame
            .validate_against(self.action_keys.map())
            .map_err(|e| e.to_string())?
            .into_frame();
        self.action_keys.cancel();
        self.pending_input = Some(frame);
        Ok(())
    }

    pub fn input_observation(&self) -> Option<(u64, &ActionFrame, &'static str)> {
        self.last_input
            .as_ref()
            .map(|(tick, frame, origin)| (*tick, frame, *origin))
    }

    fn latch_physical_input(
        &mut self,
        events: impl IntoIterator<Item = (PhysicalInput, bool)>,
    ) -> Result<(), String> {
        if self.needs_reset || self.pending_input.is_some() {
            self.cancel_action_input();
            return Err("Reset or finish the supplied step before claiming input".into());
        }
        self.physical_input_owned = true;
        for (input, pressed) in events {
            self.action_keys.physical_event(input, pressed);
        }
        Ok(())
    }

    fn action_help(&self, ui: &mut egui::Ui) {
        let actions = self.action_keys.map();
        if actions.is_empty() {
            return;
        }
        ui.heading("Controls");
        ui.label(
            if self.physical_input_owned
                && self
                    .game_ui_session()
                    .is_some_and(|state| state.menu_enabled)
            {
                "Scene controls active · Esc or Start for menu"
            } else if self.physical_input_owned {
                "Scene controls active · Esc to release"
            } else {
                "Run, then choose Control runtime"
            },
        );
        egui::ScrollArea::vertical()
            .id_salt("authored-action-help")
            .max_height(240.0)
            .show(ui, |ui| {
                for (id, definition) in actions {
                    let hint = rot_app::action_source_hint(&definition.kind);
                    ui.strong(definition.label.as_deref().unwrap_or(id));
                    ui.label(hint);
                    if let Some((_, frame, _)) = &self.last_input {
                        if let Some(value) = frame.0.get(id) {
                            let text = match value {
                                ActionValue::Button(value) => format!(
                                    "Held {} · Pressed {} · Released {}",
                                    value.held, value.pressed, value.released
                                ),
                                ActionValue::Axis1d { value } => format!("Value {value}"),
                                ActionValue::Axis2d { x, y } => format!("X {x:.3} · Y {y:.3}"),
                                ActionValue::Keys(keys) => keys.describe(),
                                ActionValue::Pads(pads) => pads.describe(),
                                ActionValue::Commands { lines } => lines.join(" · "),
                                ActionValue::Device { device } => device.id().to_owned(),
                                ActionValue::Touches { touches } => {
                                    rot_scene::input::describe_touches(touches)
                                }
                            };
                            ui.label(text);
                        }
                    }
                }
            });
        if let Some((tick, _, origin)) = &self.last_input {
            ui.label(format!("Last committed input: tick {tick} · {origin}"));
        }
        ui.separator();
        let authoring = self
            .runtime
            .as_ref()
            .map_or(self.prepared.authoring().as_ref(), |runtime| {
                runtime.authoring_snapshot().as_ref()
            });
        for binding in authoring
            .bindings
            .values()
            .filter(|binding| binding.enabled)
            .take(16)
        {
            if let Some(object) = self
                .content
                .scene()
                .objects
                .iter()
                .find(|object| Some(object.id.as_str()) == binding.object_id())
            {
                ui.strong(object.display_name());
                ui.label(format!("Position {:.3?}", object.transform.translation));
                ui.label(format!("Rotation {:.3?}", object.transform.rotation));
            }
        }
        ui.separator();
    }

    pub fn set_sounds(&mut self, sounds: rot_app::audio::Sounds) {
        self.sounds = self.recorded_sounds(sounds);
        self.audio.stop();
    }

    pub fn set_save_store(&mut self, store: SaveStore) {
        self.save_store = Some(store);
    }

    /// Decoded clips for the scene: a package load, or clips decoded elsewhere.
    pub fn set_clips(&mut self, clips: impl Into<rot_app::creation::LoadedClips>) {
        self.clips = clips.into();
        self.needs_reset = true;
    }

    pub fn audio_batch(&self) -> Option<&rot_behavior::AudioBatch> {
        self.runtime.as_ref()?.audio_batch()
    }

    fn dispatch_game_ui(
        &mut self,
        event: rot_scene::game_ui::UiInput,
        devices: rot_scene::input::InputDevices,
    ) -> Result<(), String> {
        if self.queued_load.is_some() || self.pending_start.is_some() || self.quit {
            return Ok(());
        }
        if event == rot_scene::game_ui::UiInput::CancelCapture {
            self.action_keys.cancel_capture();
        }
        let Some(runtime) = self.runtime.as_mut() else {
            return Ok(());
        };
        let was_paused = runtime.ui_session().paused || runtime.time_scale() == 0.0;
        let result = self
            .engine
            .as_mut()
            .expect("active engine")
            .dispatch_game_ui(runtime, &event, &devices);
        if !self.report(result)? {
            return Ok(());
        }
        let runtime = self.runtime.as_mut().expect("active runtime");
        let paused = runtime.ui_session().paused || runtime.time_scale() == 0.0;
        if was_paused != paused {
            self.action_keys.cancel();
        }
        if let Some(change) = devices.binding_change {
            self.action_keys.commit_binding_change(change);
        }
        if let Some(command) = runtime.take_binding_command() {
            self.action_keys.binding_command(command);
        }
        if let Some(command) = runtime.take_rumble_command() {
            self.rumble = Some(command);
        }
        emit_script_logs(runtime, self.script_logs_to_stderr);
        if self.parts.show(&mut self.content, runtime)? {
            self.audio.set_sounds(self.held_sounds());
        }
        self.validate_save_boundary()?;
        self.collect_scene_request();
        self.live_step_committed();
        Ok(())
    }

    fn report<T>(&mut self, result: Result<T, Diagnostic>) -> Result<T, String> {
        result.map_err(|error| {
            crate::log_file::line(crate::log_file::Level::Error, &self.error_line(&error));
            let message = serde_json::to_string(&error).expect("diagnostic serializes");
            self.diagnostic = Some(error);
            message
        })
    }
}

impl PlayerApp {
    /// A script error for the log: the script's project path and line.
    fn error_line(&self, error: &Diagnostic) -> String {
        let script = error.source_id.as_deref().map(|source| {
            self.prepared
                .scene()
                .script_files
                .get(source)
                .map_or(source, |file| file.path.as_str())
        });
        match (script, error.line, error.object_id.as_deref()) {
            (Some(script), Some(line), Some(object)) => {
                format!(
                    "Script error in {script} line {line} on {object}: {}",
                    error.message
                )
            }
            (Some(script), Some(line), None) => {
                format!("Script error in {script} line {line}: {}", error.message)
            }
            (Some(script), None, _) => format!("Script error in {script}: {}", error.message),
            (None, ..) => format!("Error: {}", error.message),
        }
    }
}

/// Lines typed into a Development Build over its Profiler link.
#[derive(Default)]
struct TypedCommands {
    allowed: bool,
    queued: std::collections::VecDeque<String>,
    /// What the ticks that ran typed lines logged, for the link to send back.
    output: Vec<String>,
}

/// Lines one game keeps waiting for ticks; more are refused.
const MAX_QUEUED_COMMANDS: usize = 64;
/// Reply lines kept for the link between frames.
const MAX_COMMAND_OUTPUT: usize = 64;

impl TypedCommands {
    fn queue(&mut self, line: String) -> Result<(), String> {
        if !self.allowed {
            return Err("Commands run only in a Development Build.".into());
        }
        if let Some(problem) = rot_scene::input::command_line_problem(&line) {
            return Err(problem.into());
        }
        if self.queued.len() >= MAX_QUEUED_COMMANDS {
            return Err("Too many commands are waiting; try again.".into());
        }
        self.queued.push_back(line);
        Ok(())
    }

    /// The lines the next tick runs, oldest first.
    fn take_tick(&mut self) -> Vec<String> {
        let count = self.queued.len().min(rot_scene::input::MAX_COMMAND_LINES);
        self.queued.drain(..count).collect()
    }

    fn note_output(&mut self, logs: &[rot_behavior::ScriptLog]) {
        for log in logs {
            if self.output.len() < MAX_COMMAND_OUTPUT {
                self.output.push(log.message.clone());
            }
        }
    }
}

fn emit_script_logs(runtime: &Runtime, to_stderr: bool) {
    emit_script_entries(runtime.script_logs(), to_stderr, runtime);
}

fn emit_script_entries(entries: &[rot_behavior::ScriptLog], to_stderr: bool, runtime: &Runtime) {
    use crate::log_file::{self, Level};
    for entry in entries {
        let warning = entry.level == rot_behavior::ScriptLogLevel::Warning;
        if to_stderr || warning {
            eprintln!("[Script][{}] {}", entry.object_id, entry.message);
        } else {
            println!("[Script][{}] {}", entry.object_id, entry.message);
        }
        let text = match &entry.location {
            Some((source, line)) => {
                // The log names the project file, as the editor's Console does.
                let path = runtime
                    .component_scene()
                    .and_then(|scene| scene.script_files.get(source))
                    .map_or(source.as_str(), |file| file.path.as_str());
                format!(
                    "[Script][{}] {} ({path}:{line})",
                    entry.object_id, entry.message
                )
            }
            None => format!("[Script][{}] {}", entry.object_id, entry.message),
        };
        log_file::line(if warning { Level::Warning } else { Level::Info }, &text);
    }
}

/// Explicit supplied-frame execution with outer-clock authority.
pub fn step_with_input(
    runtime: &mut rot_app::Runtime<PlayerApp>,
    expected_tick: u64,
    frame: ActionFrame,
) -> Result<(), String> {
    if runtime.is_running() || runtime.tick() != expected_tick {
        return Err(
            "Supplied input requires paused execution at the expected committed tick".into(),
        );
    }
    runtime.app_mut().supply_next_input(frame)?;
    runtime.step()
}

impl PlayerApp {
    fn validate_save_boundary(&mut self) -> Result<(), String> {
        self.content
            .validate()
            .inspect_err(|_| self.save_publication = SavePublication::Discard)
    }

    /// Hand an accepted tick's saves to the writer thread.
    fn queue_saves(&self) {
        if self.save_publication == SavePublication::Accepted {
            if let Some(runtime) = &self.runtime {
                runtime.queue_saves().into_iter().for_each(warn_save);
            }
        }
    }

    /// Wait until every accepted save is written.
    fn finish_saves(&self) {
        if let Some(runtime) = &self.runtime {
            if self.save_publication == SavePublication::Accepted {
                runtime.finish_saves(warn_save);
            } else {
                runtime.settle_saves(warn_save);
            }
        }
    }

    fn finish_play(&self) {
        if let Some((engine, runtime)) = self.engine.as_ref().zip(self.runtime.as_ref()) {
            let (entries, error) = engine.stop_components(runtime);
            emit_script_entries(&entries, self.script_logs_to_stderr, runtime);
            if let Some(error) = error {
                eprintln!("{error}");
                crate::log_file::line(crate::log_file::Level::Error, &error.to_string());
            }
        }
        self.finish_saves();
    }
}

fn warn_save(warning: String) {
    eprintln!("[Save] {warning}");
    crate::log_file::line(
        crate::log_file::Level::Warning,
        &format!("[Save] {warning}"),
    );
}

impl Drop for PlayerApp {
    fn drop(&mut self) {
        self.finish_play();
    }
}

fn canvas_rect(
    frame: &rot_scene::SceneDrawFrame,
    rect: egui::Rect,
    ctx: &egui::Context,
) -> egui::Rect {
    // The host supplies the primary rectangle for a split presentation.
    if frame.has_screen_camera_outputs() {
        return rect;
    }
    rot_app::blended_game_camera(frame, ctx)
        .or_else(|| frame.transform_camera())
        .and_then(|camera| camera.aspect_ratio)
        .map_or(rect, |aspect| {
            rot_app::hud::game_ui_viewport(rect, ctx.pixels_per_point(), aspect)
        })
}

impl Application for PlayerApp {
    fn content(&self) -> &Content {
        &self.content
    }

    fn initialize_native(&mut self) -> Result<(), String> {
        self.reset()
    }

    fn graphics_adapter(&mut self, adapter: &str) {
        crate::log_file::fact("Graphics adapter", adapter);
    }

    fn network_row(&self) -> Option<String> {
        self.runtime.as_ref()?.net_stats().row()
    }

    fn quality(&self) -> Option<rot_scene::quality::ResolvedQuality> {
        Some(self.runtime.as_ref()?.quality())
    }

    fn take_window_request(&mut self) -> Option<rot_scene::window_settings::WindowRequest> {
        self.runtime.as_mut()?.take_window_request()
    }

    fn window_chosen(&mut self, change: rot_scene::window_settings::WindowChange) {
        if let Some(runtime) = &mut self.runtime {
            runtime.remember_window(change);
        }
        // Outside a tick, so handed over now rather than with the next tick.
        self.queue_saves();
    }

    fn set_window_state(&mut self, state: rot_scene::window_settings::WindowState) {
        self.window_state = Some(state);
        if let Some(runtime) = &mut self.runtime {
            runtime.set_window_state(state);
        }
    }

    fn set_script_timing(&mut self, on: bool) {
        self.script_timing = on;
        self.script_reports.clear();
    }

    fn type_command(&mut self, line: String) -> Result<(), String> {
        self.commands.queue(line)
    }

    fn take_command_output(&mut self) -> Vec<String> {
        std::mem::take(&mut self.commands.output)
    }

    fn take_script_reports(&mut self) -> Option<Vec<(u64, rot_behavior::script_profile::Report)>> {
        self.script_timing
            .then(|| std::mem::take(&mut self.script_reports))
    }

    fn memory_rows(&self) -> Vec<rot_app::memory_snapshot::MemoryRow> {
        let mut rows = self
            .engine
            .as_ref()
            .map(rot_app::memory_snapshot::engine_rows)
            .unwrap_or_default();
        rows.extend(rot_app::memory_snapshot::sound_rows(&self.held_sounds()));
        let run = self.runtime.as_ref();
        rows.extend(
            run.into_iter()
                .flat_map(rot_app::memory_snapshot::address_rows),
        );
        rows
    }

    fn debugger(&self) -> Option<Arc<rot_app::debug_link::Port>> {
        self.debugger.clone()
    }

    fn sync_debugger(&mut self) -> Result<(), String> {
        let (Some(port), Some(engine)) = (&self.debugger, &mut self.engine) else {
            return Ok(());
        };
        // The scripts first: the breakpoints of a scene that just started
        // stop in its first tick.
        if let Some(runtime) = self.runtime.as_ref().filter(|_| port.held()) {
            let scene = self.prepared.scene();
            let new = self.debug_scripts.update(engine, runtime, scene);
            if new {
                let script = |script: rot_behavior::debug_scripts::RunningScript| {
                    rot_app::debug_link::Script {
                        id: script.id,
                        path: script.path,
                        hash: script.hash,
                    }
                };
                let list = self.debug_scripts.list();
                port.publish_scripts(list.into_iter().map(script).collect());
            }
        }
        let result = port.sync(engine);
        self.report(result)
    }

    fn script_path(&self, source_id: &str) -> Option<String> {
        let scene = self.prepared.scene();
        scene
            .script_files
            .get(source_id)
            .map(|file| file.path.clone())
    }

    fn service_network(&mut self) -> bool {
        let Some(net) = self.net.as_mut().filter(|net| net.in_session()) else {
            return false;
        };
        if !std::mem::take(&mut self.net_polled) {
            net.service();
        }
        true
    }

    fn reset(&mut self) -> Result<(), String> {
        self.finish_play();
        if let Some(port) = &self.debugger {
            port.unpause();
        }
        self.net = self.net.as_ref().map(rot_app::NetDriver::restarted);
        self.queued_load = None;
        self.net_load = false;
        self.quit = false;
        self.host_tick_origin = 0;
        self.scene_switch_pending_presentation = false;
        self.pending_start = None;
        self.pending_kept = None;
        self.preparing = None;
        self.audio.stop();
        self.cancel_action_input();
        self.cancel_hud_input();
        self.hud_controls.reset();
        self.ui_navigation.start_session();
        self.world_ui.start_session();
        self.ui_start = false;
        self.needs_reset = true;
        self.last_input = None;
        self.command_ui = CommandUi::default();
        let next_epoch = self
            .run_epoch
            .checked_add(1)
            .ok_or("Runtime identity exhausted")?;
        if self.engine.is_none() {
            let result = Engine::new(Limits {
                fixed_dt: self.fixed_dt.as_secs_f64(),
                ..Limits::default()
            });
            let mut engine = self.report(result)?;
            engine.set_debug_draw(self.debug_draw);
            engine.set_commands_enabled(self.commands.allowed);
            engine.set_log_path(self.log_path.clone());
            engine.set_play_players(self.play_players.0, self.play_players.1);
            // The editor's other players stop as its own Play does.
            engine.set_play_on_after_peer_faults(self.play_players == (1, 1));
            engine.set_net_server(self.server.is_some());
            if self.recording.is_some() {
                engine.set_repeatable();
            }
            self.engine = Some(engine);
        }
        // Without a save store nothing remembers the player's language, so
        // Reset carries it over from the run it replaces.
        let kept_language = self
            .runtime
            .as_ref()
            .filter(|_| self.save_store.is_none())
            .map(|runtime| runtime.locale_language().to_owned());
        let kept_quality = self
            .runtime
            .as_ref()
            .filter(|_| self.save_store.is_none())
            .map(|runtime| runtime.quality_choice());
        let kept_shake = self
            .runtime
            .as_ref()
            .filter(|_| self.save_store.is_none())
            .map(|runtime| runtime.shake_scale());
        let session = self.initial_session.take().unwrap_or_else(|| {
            let entries = self.catalog.as_ref().map_or_else(Vec::new, |(_, catalog)| {
                catalog
                    .scenes
                    .iter()
                    .map(|scene| (scene.file.clone(), scene.scene_id.clone()))
                    .collect()
            });
            let file = self
                .current_file()
                .unwrap_or_else(|| self.prepared.scene().id.clone());
            let mut session = SceneSession::new(entries, file)
                .with_audio_settings(self.audio_settings.clone())
                .with_physics_settings(self.physics_settings.clone())
                .with_game_variables(&self.game_variables)
                .with_shader_values(&self.shader_values)
                .with_time_zone(self.time_zone.clone())
                .with_gamepad_labels(self.input_settings.gamepad_labels);
            if let Some(assets) = &self.language_assets {
                session = session.with_language_assets(assets.clone());
            }
            if let Some(table) = &self.string_table {
                session = session.with_string_table(table.clone()).with_localization(
                    &self.localization,
                    &table.languages,
                    self.system_languages.clone(),
                );
            }
            if let Some(language) = &kept_language {
                session = session.with_language(language);
            }
            session = session.with_quality(self.quality_settings);
            if let Some(choice) = kept_quality {
                session = session.with_quality_choice(choice);
            }
            if let Some(scale) = kept_shake {
                session = session.with_shake_scale(scale);
            }
            match &self.save_store {
                Some(store) => session.with_save_store(store.clone()),
                None => session,
            }
        });
        let meshes = self.starting_meshes();
        let (durations, beats) = self.sound_facts();
        let addressed = self.addressed_assets();
        let engine = self.engine.as_mut().expect("initialized engine");
        engine.set_clips(self.clips.clips());
        engine.set_sound_durations(durations);
        engine.set_sound_beats(beats);
        engine.set_collision_meshes(Arc::new(meshes));
        engine.set_part_assets(self.parts.reader());
        engine.set_addressed(addressed);
        let result =
            engine.reset_prepared_component(&self.prepared, self.gamepad_connected, Some(session));
        let mut candidate = self.report(result)?;
        if let Some(state) = self.window_state {
            candidate.set_window_state(state);
        }
        let mut keys = KeyEventAccumulator::with_bindings(candidate.input_bindings())
            .map_err(|error| error.to_string())?;
        keys.set_settings(self.input_settings);
        keys.gamepad_frame(&GamepadFrame {
            connected: self.gamepad_connected,
            ..Default::default()
        });
        keys.set_pad_connections(self.gamepad_slots);
        if let Some(command) = candidate.take_binding_command() {
            keys.binding_command(command);
        }
        emit_script_logs(&candidate, self.script_logs_to_stderr);
        self.parts.show(&mut self.content, &candidate)?;
        self.validate_save_boundary()?;
        self.hud_cache.clear();
        self.runtime = Some(candidate);
        self.collect_scene_request();
        self.audio.reset(self.held_sounds());
        self.audio.pause(true);
        if let Some(runtime) = &self.runtime {
            self.audio.set_mixer(
                runtime.audio_mixer(),
                runtime.ui_session().paused || runtime.time_scale() == 0.0,
            );
        }
        self.run_epoch = next_epoch;
        self.command_receipt = None;
        self.action_keys = keys;
        self.needs_reset = false;
        self.diagnostic = None;
        if self.save_publication != SavePublication::Candidate {
            self.save_publication = SavePublication::Accepted;
        }
        self.queue_saves();
        Ok(())
    }

    fn take_scene_switch(&mut self) -> bool {
        std::mem::take(&mut self.scene_switch_pending_presentation)
    }
    fn take_rumble(&mut self) -> Option<rot_scene::input::RumbleCommand> {
        self.rumble.take()
    }

    fn playback_changed(&mut self, playing: bool) {
        self.host_running = playing;
        if playing {
            self.live_step_committed();
        } else {
            self.audio.pause(true);
        }
    }

    fn live_step_committed(&mut self) {
        if self.pending_start.is_some() {
            return;
        }
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        let commands = runtime.take_net_outbox();
        if let Some(net) = &mut self.net {
            net.apply(commands);
        }
        let runtime = self.runtime.as_ref().expect("checked above");
        self.queue_saves();
        let paused = Some(!self.host_running);
        self.audio
            .commit(runtime, rot_scene::presentation_clock::now(), paused);
    }

    fn paused_step_committed(&mut self) {
        self.live_step_committed();
    }

    fn buffered_viewport_input(&self) -> bool {
        self.needs_hud_input_phase()
    }

    fn viewport_frame_begin(&mut self, ctx: &egui::Context) -> Result<(), String> {
        self.begin_hud_frame(ctx);
        Ok(())
    }

    fn viewport_interaction(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
    ) -> Result<rot_app::ViewportInputOwnership, String> {
        Ok(self.interact_hud(ui, rect, None))
    }

    fn viewport_interaction_with_game_focus(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        game_focus: Option<egui::Id>,
    ) -> Result<rot_app::ViewportInputOwnership, String> {
        Ok(self.interact_hud(ui, rect, game_focus))
    }

    fn game_ui_session(&self) -> Option<&rot_scene::game_ui::UiSession> {
        if self.queued_load.is_some() || self.pending_start.is_some() {
            return None;
        }
        self.runtime.as_ref().map(Runtime::ui_session)
    }

    fn has_game_ui_buttons(&self) -> bool {
        self.content
            .draw_frame()
            .ui()
            .is_some_and(|ui| ui.has_buttons())
    }

    fn game_ui_takes_pointer(&self) -> bool {
        self.content
            .draw_frame()
            .ui()
            .is_some_and(|ui| ui.takes_pointer())
    }

    fn game_ui_owns_pointer(&self) -> bool {
        self.ui_navigation.owns_pointer()
    }

    fn viewport_game_ui(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        keyboard: bool,
        pointer: bool,
        pad: Option<&mut GamepadFrame>,
    ) -> Result<rot_app::GameUiInput, String> {
        let Some(runtime) = &self.runtime else {
            return Ok(Default::default());
        };
        let frame = self.content.draw_frame();
        let screen = canvas_rect(frame, rect, ui.ctx());
        // The caret blinks on the game's tick.
        let session = rot_scene::game_ui::UiSession {
            tick: runtime.tick(),
            ..runtime.ui_session().clone()
        };
        // Fitted Texts size their rectangles, and followed elements move
        // over their objects, before anything is hit.
        let fitted = self.ui_painter.place(ui.ctx(), frame, screen);
        let input = self.ui_navigation.interact(
            ui,
            screen,
            fitted.as_ref().or(frame.ui()),
            &session,
            pad,
            keyboard,
            pointer,
            self.action_keys.capture_active(),
        );
        for event in &input.events {
            self.dispatch_game_ui(
                event.clone(),
                rot_scene::input::InputDevices {
                    gamepad_connected: self.gamepad_connected,
                    binding_change: None,
                    mouse_motion: [0.0; 3],
                    game_screen: self.game_screen,
                    safe_area: Default::default(),
                    device: None,
                },
            )?;
        }
        Ok(input)
    }

    fn world_ui_takes_pointer(&self) -> bool {
        let canvases = self.content.draw_frame().ui_world();
        self.runtime.is_some()
            && (canvases.is_some_and(|canvases| canvases.takes_pointer())
                || self.world_ui.owns_pointer())
    }

    fn viewport_world_ui(
        &mut self,
        ctx: &egui::Context,
        rect: egui::Rect,
        pointer: rot_app::WorldPointer<'_>,
    ) -> Result<rot_app::GameUiInput, String> {
        let frame = self.content.draw_frame();
        let (Some(runtime), Some(canvases)) = (&self.runtime, frame.ui_world()) else {
            return Ok(Default::default());
        };
        self.world_ui
            .painter(ctx, Some(canvases), self.content.textures());
        let camera = rot_app::game_ui_camera(frame, ctx);
        let views = rot_app::game_ui_views(frame, rect, ctx.pixels_per_point(), camera);
        let screen_ui = frame.ui().filter(|ui| ui.takes_pointer());
        let input = self.world_ui.interact(
            ctx,
            canvases,
            &views,
            screen_ui.map(|_| &self.ui_navigation),
            runtime.ui_session(),
            pointer,
        );
        let devices = rot_scene::input::InputDevices {
            gamepad_connected: self.gamepad_connected,
            binding_change: None,
            mouse_motion: [0.0; 3],
            game_screen: self.game_screen,
            safe_area: Default::default(),
            device: None,
        };
        for event in &input.events {
            self.dispatch_game_ui(event.clone(), devices.clone())?;
        }
        Ok(input)
    }

    fn world_ui(&mut self, ctx: &egui::Context) -> Option<rot_app::WorldUi> {
        let canvases = self.content.draw_frame().ui_world();
        self.world_ui
            .painter(ctx, canvases, self.content.textures())
    }

    fn take_game_ui_effect(&mut self) -> rot_scene::game_ui::UiEffect {
        let mut effect = self
            .runtime
            .as_mut()
            .map(Runtime::take_ui_effect)
            .unwrap_or_default();
        effect.start &= self.has_start_transition() && self.pending_start.is_none();
        self.ui_start |= effect.start;
        effect.quit |= self.quit;
        effect
    }

    fn cancel_viewport_input(&mut self) {
        self.cancel_hud_input();
        self.ui_navigation.cancel_input();
        self.world_ui.cancel_input();
        self.cancel_action_input();
    }

    fn viewport_overlay(
        &mut self,
        painter: &egui::Painter,
        rect: egui::Rect,
    ) -> Result<(), String> {
        if self.quit {
            painter
                .ctx()
                .send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.recording_hides_ui() {
            return Ok(());
        }
        let frame = self.content.draw_frame();
        if self.recording.is_none() {
            self.audio
                .frame(frame, rot_scene::presentation_clock::now());
        }
        if !frame.ui().is_some_and(|ui| ui.has_buttons()) {
            self.ui_navigation.hide_buttons();
        }
        if let Some(canvas) = frame.ui() {
            let screen = canvas_rect(frame, rect, painter.ctx());
            let fitted = self.ui_painter.place(painter.ctx(), frame, screen);
            self.ui_painter.paint_with_navigation(
                painter,
                screen,
                fitted.as_ref().unwrap_or(canvas),
                self.content.textures(),
                Some(&self.ui_navigation),
            );
        } else {
            self.ui_painter.clear();
        }
        if self.paint_prepared_controls(painter) {
            return Ok(());
        }
        let mode = self.hud_presentation_mode();
        if let Some(runtime) = &self.runtime {
            let authoring = runtime.authoring_snapshot();
            let resolved = self
                .hud_cache
                .prepare(&authoring.hud, authoring, |binding, field| {
                    runtime.state().binding(binding)?.get(field)
                });
            paint_hud(painter, rect, &authoring.hud, resolved, mode);
        } else {
            let resolved = self.hud_cache.prepare(
                &self.prepared.authoring().hud,
                self.prepared.authoring().as_ref(),
                |binding, field| {
                    self.prepared
                        .authoring()
                        .bindings
                        .get(binding)?
                        .state_defaults
                        .get(field)
                },
            );
            paint_hud(
                painter,
                rect,
                &self.prepared.authoring().hud,
                resolved,
                mode,
            );
        }
        Ok(())
    }

    fn keyboard_actions(&self) -> Option<&ActionMap> {
        Some(self.action_keys.map())
    }

    fn action_input(&mut self, owned: bool, events: &[(InputKey, bool)]) -> Result<(), String> {
        if !owned {
            self.cancel_action_input();
            return Ok(());
        }
        self.latch_physical_input(
            events
                .iter()
                .map(|&(key, pressed)| (PhysicalInput::Key(key), pressed)),
        )
    }

    fn action_physical_input(&mut self, events: &[(PhysicalInput, bool)]) -> Result<(), String> {
        self.latch_physical_input(events.iter().copied())
    }

    fn action_native_frame(&mut self, frame: &NativeInputFrame) -> Result<(), String> {
        if self.needs_reset || self.pending_input.is_some() {
            self.cancel_action_input();
            return Err("Reset or finish the supplied step before claiming input".into());
        }
        self.physical_input_owned = true;
        if let Some(gamepad) = &frame.gamepad {
            self.gamepad_connected = gamepad.connected;
            self.gamepad_slots = gamepad.slot_connections();
        }
        self.action_keys.native_frame(frame);
        if self.has_game_ui_buttons() || self.game_ui_session().is_some_and(|ui| ui.paused) {
            let devices = self.action_keys.take_devices();
            if devices.binding_change.is_some() {
                self.dispatch_game_ui(rot_scene::game_ui::UiInput::BindingChange, devices)?;
            }
        }
        // Prompts in a paused menu follow the player too; a game that ticks
        // reads the device from its next frame.
        if self.game_ui_session().is_some_and(|ui| ui.paused) {
            let device = self.action_keys.input_device();
            if self
                .runtime
                .as_ref()
                .is_some_and(|runtime| runtime.input_device() != device)
            {
                self.dispatch_game_ui(
                    rot_scene::game_ui::UiInput::DeviceChange,
                    rot_scene::input::InputDevices {
                        gamepad_connected: self.gamepad_connected,
                        game_screen: self.game_screen,
                        safe_area: Default::default(),
                        device: Some(device),
                        ..Default::default()
                    },
                )?;
            }
        }
        Ok(())
    }

    fn touch_as_mouse(&self) -> bool {
        self.input_settings.touch_as_mouse
    }

    fn game_screen_changed(&mut self, size: Option<[u32; 2]>) {
        self.game_screen = size;
    }

    fn gamepad_connection_changed(&mut self, connected: bool) {
        self.gamepad_connected = connected;
        if !self.physical_input_owned {
            let mut frame = GamepadFrame {
                connected,
                ..GamepadFrame::default()
            };
            // Only the first pad's connection is reported here.
            for (slot, connected) in frame
                .slots
                .iter_mut()
                .zip(self.action_keys.pad_connections())
            {
                slot.connected = connected;
            }
            self.action_keys.gamepad_frame(&frame);
        }
    }

    fn binding_capture_active(&self) -> bool {
        self.action_keys.capture_active()
    }

    fn game_cursor_settings(&self) -> Option<CursorSettings> {
        Some(
            self.runtime
                .as_ref()
                .map_or_else(CursorSettings::default, |runtime| {
                    if runtime.ui_session().paused
                        || runtime.time_scale() == 0.0
                        || self.has_game_ui_buttons()
                    {
                        CursorSettings::default()
                    } else {
                        runtime.cursor_settings()
                    }
                }),
        )
    }

    fn cancel_action_input(&mut self) {
        if self.physical_input_owned {
            self.action_keys.cancel();
        }
        self.physical_input_owned = false;
        self.pending_input = None;
    }

    fn tick(&mut self, step: Step) -> Result<(), String> {
        crate::log_file::flush_due();
        // A manual Step may be the initial action after Reset. Retain any
        // persistent startup transport before the simulation replaces tick 0.
        if self.runtime_tick() == Some(0) {
            self.live_step_committed();
        }
        let supplied = self.pending_input.take();
        if self.needs_reset {
            return Err("Reset before running this packaged scene".into());
        }
        if step.dt != self.fixed_dt {
            return Err("Host Step.dt differs from the packaged fixed tick".into());
        }
        if self.pending_start.is_some() {
            return self.poll_start_transition(step.tick);
        }
        if self.quit || self.consume_scene_request(step.tick)? {
            return Ok(());
        }
        let local_tick = step
            .tick
            .checked_sub(self.host_tick_origin)
            .ok_or("Invalid host tick")?;
        if self.runtime_tick().and_then(|tick| tick.checked_add(1)) != Some(local_tick) {
            return Err("Host and behavior tick differ; Reset through the host Runtime".into());
        }
        let origin = if supplied.is_some() {
            "programmatic"
        } else if self.physical_input_owned {
            "native"
        } else {
            "neutral"
        };
        let mouse_position = self.action_keys.mouse_position();
        let mut devices = self.action_keys.take_devices();
        devices.gamepad_connected = self.gamepad_connected;
        devices.game_screen = self.game_screen;
        let mut input = supplied.unwrap_or_else(|| {
            let snapshot = self.action_keys.take_snapshot();
            devices.mouse_motion = snapshot.mouse_motion();
            snapshot.into_frame()
        });
        if let Some(runtime) = &mut self.runtime {
            runtime.merge_hud_action(&mut input);
        }
        let typed = self.commands.take_tick();
        if !typed.is_empty() {
            input.0.insert(
                rot_scene::input::COMMANDS_ID.into(),
                ActionValue::Commands {
                    lines: typed.clone(),
                },
            );
        }
        if std::mem::take(&mut self.ui_start) || self.start_transition.as_ref().is_some_and(|(_, route)| {
            self.prepared.scene().id == route.source_scene_id && matches!(input.0.get(&route.action_id), Some(ActionValue::Button(state)) if state.pressed)
        }) {
            return self.start_transition(step.tick);
        }
        self.report_scene_load();
        let runtime = self.runtime.as_mut().ok_or("Reset before running")?;
        if let Some(net) = &mut self.net {
            let events = net.poll();
            if let Some(server) = &mut self.server {
                server.events(&events);
            }
            runtime.set_net_inbox(events);
            self.net_polled = true;
        }
        let engine = self.engine.as_mut().expect("Reset initialized engine");
        if self.script_timing {
            engine.begin_script_profile();
        }
        let result = engine.step_with_device_input(runtime, &input, mouse_position, &devices);
        if let Some(port) = &self.debugger {
            port.after_tick(engine);
        }
        if self.script_timing {
            let report = engine.finish_script_profile();
            // A host that stops taking reports keeps only the latest ticks.
            if self.script_reports.len() == MAX_SCRIPT_REPORTS {
                self.script_reports.remove(0);
            }
            self.script_reports.push((runtime.tick(), report));
        }
        if result.is_err() {
            self.cancel_action_input();
            self.audio.stop();
            self.needs_reset = true;
        }
        self.report(result)?;
        self.last_input = Some((local_tick, input, origin));
        let runtime = self.runtime.as_mut().expect("active runtime");
        if let Some(change) = devices.binding_change.take() {
            self.action_keys.commit_binding_change(change);
        }
        if let Some(command) = runtime.take_binding_command() {
            self.action_keys.binding_command(command);
        }
        if let Some(command) = runtime.take_rumble_command() {
            self.rumble = Some(command);
        }
        emit_script_logs(runtime, self.script_logs_to_stderr);
        if !typed.is_empty() {
            self.commands.note_output(runtime.script_logs());
        }
        if self.parts.show(&mut self.content, runtime)? {
            self.audio.set_sounds(self.held_sounds());
        }
        self.validate_save_boundary()?;
        self.diagnostic = None;
        self.consume_scene_request(step.tick)?;
        Ok(())
    }

    fn ui(&mut self, ui: &mut egui::Ui) -> Result<(), String> {
        self.hud_action_status(ui);
        let audio_notice = match self.audio.status() {
            OutputStatus::Unavailable => Some("Audio output unavailable."),
            OutputStatus::MissingAsset => Some("A sound cue's WAV is unavailable."),
            OutputStatus::VoiceLimit => Some("Audio voice limit reached. A cue was dropped."),
            _ => None,
        };
        if let Some(notice) = audio_notice {
            ui.colored_label(ui.visuals().warn_fg_color, notice);
        }
        ui.heading(&self.title);
        if self.start_transition_pending() {
            ui.label("Preparing destination…");
        }
        self.action_help(ui);
        if let Some(error) = &self.diagnostic {
            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
        }
        Ok(())
    }

    fn ui_with_playback(&mut self, ui: &mut egui::Ui, playing: bool) -> Result<(), String> {
        self.commands_ui(ui, playing);
        self.ui(ui)
    }
}

#[cfg(test)]
mod tests {
    mod windows_locale;

    use super::*;
    use rot_app::creation::{STARTUP_TARGET_DIRECTORY, STARTUP_TRANSITION_NAME};
    use rot_scene::component_scene::{ComponentScene, ScriptFile};
    use rot_scene::input::ActionDefinition;
    use rot_scene::input::ActionKind;
    use rot_scene::{Scene, Session};

    fn canopy_physics(example: &std::path::Path) -> rot_scene::physics_settings::PhysicsSettings {
        #[derive(serde::Deserialize)]
        struct ProjectPhysics {
            physics: rot_scene::physics_settings::PhysicsSettings,
        }

        let file = std::fs::File::open(example.join(".rot-project.json")).unwrap();
        serde_json::from_reader::<_, ProjectPhysics>(file)
            .unwrap()
            .physics
    }

    fn canopy_runtime() -> (rot_app::Runtime<PlayerApp>, usize, tempfile::TempDir) {
        canopy_runtime_with_footstep_markers(true)
    }

    fn canopy_runtime_with_footstep_markers(
        with_markers: bool,
    ) -> (rot_app::Runtime<PlayerApp>, usize, tempfile::TempDir) {
        canopy_runtime_with_scene(with_markers, |_| {})
    }

    fn canopy_runtime_with_scene(
        with_markers: bool,
        prepare: impl FnOnce(&mut ComponentScene),
    ) -> (rot_app::Runtime<PlayerApp>, usize, tempfile::TempDir) {
        use std::{fs, path::Path};

        fn copy_assets(source: &Path, target: &Path) {
            fs::create_dir(target).unwrap();
            for entry in fs::read_dir(source).unwrap() {
                let entry = entry.unwrap();
                let dest = target.join(entry.file_name());
                if entry.file_type().unwrap().is_dir() {
                    copy_assets(&entry.path(), &dest);
                } else {
                    fs::copy(entry.path(), dest).unwrap();
                }
            }
        }

        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
        let temp = tempfile::tempdir().unwrap();
        copy_assets(&example.join("Assets"), &temp.path().join("Assets"));
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("level-1.scene.json")).unwrap();
        prepare(&mut scene);
        if !with_markers {
            let machine = scene
                .objects
                .iter_mut()
                .flat_map(|object| &mut object.components)
                .find_map(|component| match &mut component.kind {
                    Component::Animator { state_machine, .. } => state_machine.as_mut(),
                    _ => None,
                })
                .unwrap();
            machine
                .states
                .iter_mut()
                .find(|state| state.name == "Locomotion")
                .unwrap()
                .events
                .clear();
        }
        assert_eq!(scene.materials["runner-rig-material-0"].opacity, 1.0);
        let floor = scene
            .objects
            .iter()
            .find(|object| object.id == "platform-2")
            .unwrap();
        assert!(floor.components.iter().any(|component| matches!(
            component.kind,
            Component::Collider {
                shape: rot_scene::ColliderShape::Mesh { convex: false },
                ..
            }
        )));
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.script_modules = assets
            .infos()
            .filter(|info| {
                info.kind == rot_assets::AssetKind::Script
                    && info.source.starts_with("Assets/")
                    && info.source.ends_with(".lua")
            })
            .map(|info| {
                let (_, text) = assets.verify_script(&info.id).unwrap();
                (
                    info.source.clone(),
                    ScriptFile {
                        asset_id: info.id.clone(),
                        path: info.source.clone(),
                        text: text.to_string(),
                    },
                )
            })
            .collect();
        let route_coins = scene
            .objects
            .iter()
            .filter(|object| object.id.starts_with("coin-"))
            .count();
        scene.bake_script_assets(sources).unwrap();
        use rot_scene::component_scene::{PrefabSource, RuntimePrefab};
        for (id, path) in [
            ("coin-prefab", "Assets/Coin.prefab"),
            ("coin-burst-prefab", "Assets/Coin Burst.prefab"),
            ("enemy-burst-prefab", "Assets/Enemy Burst.prefab"),
        ] {
            let prefab = PrefabSource::open(example.join(path)).unwrap();
            let mut runtime_prefab = prefab.scene().clone();
            let prefab_files = runtime_prefab
                .script_asset_ids()
                .into_iter()
                .map(|id| {
                    let (info, text) = assets.verify_script(id).unwrap();
                    (
                        id.to_owned(),
                        ScriptFile {
                            asset_id: id.to_owned(),
                            path: info.source.clone(),
                            text: text.to_string(),
                        },
                    )
                })
                .collect();
            runtime_prefab.bake_script_assets(prefab_files).unwrap();
            scene
                .runtime_prefabs
                .insert(id.into(), RuntimePrefab::new(id, runtime_prefab).unwrap());
        }

        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Canopy Crossing".into(),
            Box::new(scene),
            assets.mesh_snapshots(),
            assets.texture_snapshots(),
            dt,
        )
        .unwrap();
        app.set_physics_settings(canopy_physics(&example));
        app.set_clips(rot_behavior::decode_clips(&assets.clip_snapshots()).unwrap());
        app.set_sounds(assets.sound_snapshots());
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();

        (runtime, route_coins, temp)
    }

    #[test]
    fn canopy_camera_arm_only_hits_ground() {
        let arm_length = |layer| {
            let (mut runtime, _, _assets) = canopy_runtime_with_scene(true, |scene| {
                let obstacle = scene
                    .objects
                    .iter_mut()
                    .find(|object| object.id == "camera-obstacle")
                    .unwrap();
                assert_eq!(obstacle.layer, 2);
                // Place the same solid box halfway along the starting camera arm.
                obstacle.transform.translation = [0.0, 2.465, 4.55];
                obstacle.layer = layer;
            });
            runtime.step().unwrap();
            let camera = runtime.app().object_translation("follow-camera").unwrap();
            let player = runtime.app().object_translation("player").unwrap();
            camera[2] - player[2]
        };
        let ground = arm_length(2);
        let enemy = arm_length(3);
        assert!(ground < 4.0, "Ground obstacle left the arm at {ground}");
        assert!(enemy > 6.0, "Enemy obstacle shortened the arm to {enemy}");
    }

    #[test]
    fn canopy_camera_looks_in_the_mouse_and_right_stick_direction() {
        use rot_scene::input::{GamepadAxis, GamepadEvent};

        let (mut runtime, _, _assets) = canopy_runtime();
        for device in ["mouse", "right stick"] {
            for direction in [1.0_f32, -1.0] {
                runtime.reset().unwrap();
                runtime.step().unwrap();
                let forward = |runtime: &rot_app::Runtime<PlayerApp>| {
                    runtime.app().content().transform_camera().unwrap().forward
                };
                let neutral = forward(&runtime);
                // Right/up, then left/down. Mouse and normalized stick Y are negative up.
                let frame = if device == "mouse" {
                    NativeInputFrame {
                        motion: [8.0 * f64::from(direction), -8.0 * f64::from(direction)],
                        ..Default::default()
                    }
                } else {
                    NativeInputFrame {
                        gamepad: Some(GamepadFrame {
                            connected: true,
                            events: vec![
                                GamepadEvent::Axis(GamepadAxis::RightX, direction),
                                GamepadEvent::Axis(GamepadAxis::RightY, -direction),
                            ],
                            ..Default::default()
                        }),
                        ..Default::default()
                    }
                };
                for _ in 0..8 {
                    runtime.app_mut().action_native_frame(&frame).unwrap();
                    runtime.step().unwrap();
                }
                let look = forward(&runtime);
                assert!(
                    (look[0] - neutral[0]) * direction > 0.1,
                    "{device}: {look:?}"
                );
                assert!(
                    (look[1] - neutral[1]) * direction > 0.1,
                    "{device}: {look:?}"
                );
                if direction > 0.0 {
                    for _ in 0..40 {
                        runtime.app_mut().action_native_frame(&frame).unwrap();
                        runtime.step().unwrap();
                    }
                    let sky = forward(&runtime);
                    assert!(sky[1] > 0.35, "{device} held up: {sky:?}");
                }
            }
        }
    }

    #[test]
    fn canopy_footsteps_follow_locomotion_markers_in_the_player() {
        use rot_scene::{component_audio::SourceAction, input::InputKey};
        for (with_markers, run) in [(true, false), (true, true), (false, false)] {
            let (mut runtime, _, _assets) = canopy_runtime_with_footstep_markers(with_markers);
            let footsteps = |runtime: &rot_app::Runtime<PlayerApp>| {
                runtime
                    .app()
                    .audio_batch()
                    .into_iter()
                    .flat_map(|batch| {
                        batch
                            .commands
                            .iter()
                            .filter(|command| command.source_id == "player-footsteps")
                    })
                    .map(|command| command.action)
                    .collect::<Vec<_>>()
            };

            for _ in 0..90 {
                runtime.step().unwrap();
                assert!(footsteps(&runtime).is_empty(), "idle should be silent");
            }

            let mut movement = vec![(InputKey::W, true)];
            if run {
                movement.push((InputKey::LeftShift, true));
            }
            runtime.app_mut().action_input(true, &movement).unwrap();
            let mut shots = 0;
            let mut reached_speed = false;
            for _ in 0..26 {
                runtime.step().unwrap();
                let game = runtime.app().runtime.as_ref().unwrap();
                let animator = &game.animator_snapshots()[0];
                assert_eq!(animator.current_state, "Locomotion");
                let rot_behavior::RuntimeParamValue::Float(speed) = animator.params["speed"] else {
                    unreachable!("Canopy locomotion speed is a Float");
                };
                let target = if run { 8.48 } else { 5.3 };
                reached_speed |= (speed - target).abs() < 0.1;
                let actions = footsteps(&runtime);
                if !actions.is_empty() {
                    let pitch = if shots % 2 == 0 { 1.05 } else { 0.92 };
                    assert_eq!(
                        actions,
                        [SourceAction::SetPitch(pitch), SourceAction::OneShot(1.0)]
                    );
                    shots += 1;
                }
            }
            assert!(
                reached_speed,
                "expected the {run:?} run modifier to reach its speed"
            );
            assert_eq!(
                shots > 0,
                with_markers,
                "only markers may produce footsteps"
            );
        }
    }

    #[test]
    fn input_sample_greets_the_typed_name_and_welcomes_on_enter() {
        use rot_scene::game_ui::UiInput;
        use std::{fs, path::Path};
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ui-input");
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("Assets")).unwrap();
        for entry in fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(
                entry.path(),
                temp.path().join("Assets").join(entry.file_name()),
            )
            .unwrap();
        }
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("name-entry.scene.json")).unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Input".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        // What the greeting and the box show now.
        let shown = |runtime: &rot_app::Runtime<PlayerApp>| {
            let game = runtime.app().runtime.as_ref().unwrap();
            let ui = game.draw_frame().ui().unwrap();
            let greeting = ui
                .overrides
                .get("greeting-text")
                .and_then(|entry| entry.text.as_deref())
                .unwrap_or("Who is there?")
                .to_owned();
            let (entry, field) = ui.input_field("name").unwrap();
            assert_eq!(
                (field.placeholder.as_str(), field.max_length),
                ("Your name", 12)
            );
            (greeting, ui.input_text(entry).unwrap().to_owned())
        };
        assert_eq!(shown(&runtime), ("Who is there?".into(), String::new()));
        let send = |runtime: &mut rot_app::Runtime<PlayerApp>, event: UiInput| {
            runtime
                .app_mut()
                .dispatch_game_ui(event, Default::default())
                .unwrap();
        };
        // A player types A, d, a: each change reaches the script.
        for typed in ["A", "Ad", "Ada"] {
            send(
                &mut runtime,
                UiInput::TextChanged("name".into(), typed.into()),
            );
            assert_eq!(
                shown(&runtime),
                (format!("Hello, {typed}"), typed.to_owned())
            );
        }
        // More than the box allows is not accepted.
        send(
            &mut runtime,
            UiInput::TextChanged("name".into(), "Ada Lovelace!".into()),
        );
        assert_eq!(shown(&runtime), ("Hello, Ada".into(), "Ada".into()));
        send(&mut runtime, UiInput::Submit("name".into()));
        assert_eq!(shown(&runtime), ("Welcome, Ada!".into(), "Ada".into()));
        // Emptied again, it asks again.
        send(
            &mut runtime,
            UiInput::TextChanged("name".into(), String::new()),
        );
        assert_eq!(shown(&runtime), ("Who is there?".into(), String::new()));
    }

    /// The checked-in localization menu, its script baked from a copy of its
    /// assets under `project`.
    fn localization_menu(project: &std::path::Path) -> ComponentScene {
        use std::{fs, path::Path};
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/localization");
        fs::create_dir(project.join("Assets")).unwrap();
        for entry in fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), project.join("Assets").join(entry.file_name())).unwrap();
        }
        let (assets, issues) = rot_assets::AssetStore::open_project(project).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("menu.scene.json")).unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        scene
    }

    /// The localization menu with a script that draws a line, a sphere and a
    /// label every tick.
    fn debug_draw_runtime(
        project: &std::path::Path,
        debug_draw: bool,
    ) -> rot_app::Runtime<PlayerApp> {
        let mut runtime = menu_with_script(
            project,
            r#"return { on_update = function(_, _, _, host)
                host.debug.line({0, 0, 0}, {1, 1, 1})
                host.debug.sphere({0, 0, 0}, 1, { duration = 5 })
                host.debug.text({0, 1, 0}, "probe")
            end }"#,
            debug_draw,
        );
        runtime.set_running(true);
        for _ in 0..3 {
            runtime.step().unwrap();
        }
        runtime
    }

    /// The localization menu with one more script, `Assets/DebugProbe.lua`.
    fn menu_with_script(
        project: &std::path::Path,
        code: &str,
        debug_draw: bool,
    ) -> rot_app::Runtime<PlayerApp> {
        use rot_scene::component_scene::{ComponentInstance, ScriptMovement};
        use rot_scene::{BehaviorBinding, BindingTarget};
        let mut scene = localization_menu(project);
        scene.script_files.insert(
            "debug-probe".into(),
            ScriptFile {
                asset_id: "asset-debug-probe".into(),
                path: "Assets/DebugProbe.lua".into(),
                text: code.into(),
            },
        );
        let owner = scene.objects[0].id.clone();
        scene.objects[0].components.push(ComponentInstance {
            id: "debug-probe".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object(owner),
                    source_id: "debug-probe".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Menu".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        app.set_string_table(localization_strings());
        if debug_draw {
            app.set_debug_draw(true);
        }
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        runtime
    }

    #[test]
    fn a_script_error_names_its_script_and_line_for_the_log() {
        let temp = tempfile::tempdir().unwrap();
        let mut runtime = menu_with_script(
            temp.path(),
            "return { on_update = function()\n    error('the door is stuck')\nend }",
            false,
        );
        runtime.set_running(true);
        assert!(runtime.step().is_err());
        let app = runtime.app();
        let line = app.error_line(app.diagnostic.as_ref().unwrap());
        assert!(
            line.starts_with("Script error in Assets/DebugProbe.lua line 2"),
            "{line}"
        );
        assert!(line.contains("the door is stuck"), "{line}");
    }

    #[test]
    fn development_profiler_times_lua_without_changing_the_tick() {
        use rot_app::Application;
        let run = |timing: bool| {
            let temp = tempfile::tempdir().unwrap();
            let mut runtime = menu_with_script(
                temp.path(),
                "return { on_update = function(t, _, _, _)
                    local s = 0
                    for i = 1, 20000 do s = s + (i % 7) end
                    t.translation[1] = t.translation[1] + s / 1000000
                end }",
                false,
            );
            runtime.app_mut().set_script_timing(timing);
            runtime.set_running(true);
            let mut lua = Vec::new();
            for _ in 0..5 {
                runtime.step().unwrap();
                lua.push(runtime.app_mut().take_script_reports());
            }
            // The Profiler names the callback rows by project path.
            assert_eq!(
                runtime.app().script_path("debug-probe").as_deref(),
                Some("Assets/DebugProbe.lua")
            );
            let game = runtime.app().runtime.as_ref().unwrap();
            let scene = game.updated_component_scene().unwrap();
            let moved = scene.objects[0].transform.translation;
            (runtime.tick(), moved, lua)
        };
        let (off_tick, off_moved, off_lua) = run(false);
        let (on_tick, on_moved, on_lua) = run(true);
        assert!(off_lua.iter().all(Option::is_none), "off, nothing is timed");
        // The built game keeps each tick's whole report: its callbacks and
        // its systems' spans.
        for reports in &on_lua {
            let [(tick, report)] = reports.as_deref().unwrap() else {
                panic!("one tick per step: {reports:?}");
            };
            assert!(*tick > 0);
            assert!(!report.totals.time.is_zero() && report.rows.len() == 1);
            assert_eq!(report.rows[0].source_id, "debug-probe");
            assert_eq!(report.ticks.len(), 1);
            assert!(report.ticks[0]
                .spans
                .iter()
                .any(|span| span.system == rot_behavior::system_profile::System::Scripts));
        }
        assert_eq!(off_tick, on_tick);
        assert_eq!(off_moved, on_moved);
        assert!(on_moved[0] > 0.0, "the script ran: {on_moved:?}");
    }

    fn debug_shape_count(runtime: &rot_app::Runtime<PlayerApp>) -> usize {
        let game = runtime.app().runtime.as_ref().unwrap();
        game.draw_frame()
            .debug_shapes()
            .map_or(0, |shapes| shapes.shapes.len())
    }

    #[test]
    fn a_built_game_queues_debug_shapes_only_with_the_flag() {
        let temp = tempfile::tempdir().unwrap();
        let plain = debug_draw_runtime(temp.path(), false);
        assert_eq!(debug_shape_count(&plain), 0, "drawn without the flag");
        let temp = tempfile::tempdir().unwrap();
        let flagged = debug_draw_runtime(temp.path(), true);
        // Three timed spheres from three ticks, this tick's line and label.
        assert_eq!(debug_shape_count(&flagged), 5);
    }

    fn localization_strings() -> Arc<rot_scene::localization::StringTable> {
        let csv = std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../examples/content/localization/strings.csv"),
        )
        .unwrap();
        Arc::new(rot_scene::localization::StringTable::parse_bytes(&csv).unwrap())
    }

    /// The localization menu's title, Play, Quit and the toggle's label, as
    /// the Canvas paints them.
    fn localization_shown(runtime: &rot_app::Runtime<PlayerApp>) -> Vec<String> {
        localization_texts(
            runtime,
            &["title-text", "play-text", "quit-text", "french-label-text"],
        )
    }

    /// What the Canvas paints for these Texts.
    fn localization_texts(runtime: &rot_app::Runtime<PlayerApp>, ids: &[&str]) -> Vec<String> {
        use rot_scene::game_ui::UiElement;
        let game = runtime.app().runtime.as_ref().unwrap();
        let ui = game.draw_frame().ui().unwrap();
        ids.iter()
            .copied()
            .map(|wanted| {
                ui.plan
                    .layers
                    .iter()
                    .flat_map(|layer| &layer.rows)
                    .flat_map(|row| &row.elements)
                    .find_map(|element| match element {
                        UiElement::Text { id, value } if id == wanted => {
                            Some(ui.text(id, value).into_owned())
                        }
                        _ => None,
                    })
                    .unwrap()
            })
            .collect()
    }

    fn choose_french(runtime: &mut rot_app::Runtime<PlayerApp>, on: bool) {
        runtime
            .app_mut()
            .dispatch_game_ui(
                rot_scene::game_ui::UiInput::ValueChanged(
                    "french".into(),
                    if on { 1.0 } else { 0.0 },
                ),
                Default::default(),
            )
            .unwrap();
    }

    #[test]
    fn localization_sample_switches_its_menu_between_two_languages() {
        let temp = tempfile::tempdir().unwrap();
        let scene = localization_menu(temp.path());
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Menu".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        // The strings come from the file; no script registers a language.
        app.set_string_table(localization_strings());
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        assert_eq!(
            localization_shown(&runtime),
            ["Rot Yard", "Play", "Quit", "French"]
        );
        // Ticking the toggle shows French at once; the title has no key.
        choose_french(&mut runtime, true);
        assert_eq!(
            localization_shown(&runtime),
            ["Rot Yard", "Jouer", "Quitter", "Français"]
        );
        choose_french(&mut runtime, false);
        assert_eq!(
            localization_shown(&runtime),
            ["Rot Yard", "Play", "Quit", "French"]
        );
    }

    #[test]
    fn localization_sample_fills_a_name_and_a_plural_in_each_language() {
        let temp = tempfile::tempdir().unwrap();
        let scene = localization_menu(temp.path());
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Menu".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let strings = localization_strings();
        assert_eq!(strings.languages, ["en", "fr", "ja"]);
        app.set_string_table(strings);
        // The machine's language does not matter: none is passed in, and the
        // project's default is Japanese.
        app.set_localization(
            rot_scene::localization::LocalizationSettings {
                default_language: Some("ja".into()),
                ..Default::default()
            },
            Default::default(),
        );
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        let shown = |runtime: &rot_app::Runtime<PlayerApp>| {
            localization_texts(runtime, &["play-text", "coins-text", "welcome-text"])
        };
        assert_eq!(
            shown(&runtime),
            ["プレイ", "コイン1,250枚", "ようこそ、Ada"]
        );
        choose_french(&mut runtime, true);
        // French groups with a no-break space.
        assert_eq!(
            shown(&runtime),
            ["Jouer", "1\u{a0}251 pièces", "Bienvenue, Ada"]
        );
        choose_french(&mut runtime, false);
        assert_eq!(shown(&runtime), ["Play", "1,252 coins", "Welcome, Ada"]);
        let logs = &runtime.app().runtime.as_ref().unwrap().script_logs();
        assert!(
            logs.iter()
                .all(|log| log.level == rot_behavior::ScriptLogLevel::Info),
            "{logs:?}"
        );
    }

    #[test]
    fn localization_reset_keeps_the_chosen_language_without_a_save_store() {
        let temp = tempfile::tempdir().unwrap();
        let scene = localization_menu(temp.path());
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Menu".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        // No set_save_store: the data directory was unavailable.
        app.set_string_table(localization_strings());
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        choose_french(&mut runtime, true);
        let french = ["Rot Yard", "Jouer", "Quitter", "Français"];
        assert_eq!(localization_shown(&runtime), french);
        runtime.reset().unwrap();
        assert_eq!(localization_shown(&runtime), french);
        runtime.step().unwrap();
        assert_eq!(localization_shown(&runtime), french);
    }

    /// How far the Cart Course's follow camera has turned after `frames`
    /// display frames that each move the mouse `per_frame` pixels right and
    /// run `ticks_per_frame` fixed ticks of `tick`, with the right stick held
    /// at `stick`.
    fn cart_course_turn(
        tick: Duration,
        frames: usize,
        ticks_per_frame: usize,
        per_frame: f64,
        stick: f32,
    ) -> f64 {
        use rot_scene::input::{GamepadAxis, GamepadEvent};
        let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/chase-camera");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("cart-course.scene.json")).unwrap();
        let id = "chase-cursor-lock".to_owned();
        let file = ScriptFile {
            asset_id: id.clone(),
            path: "Assets/look.lua".into(),
            text: std::fs::read_to_string(example.join("Assets/look.lua")).unwrap(),
        };
        scene
            .bake_script_assets(std::collections::BTreeMap::from([(id, file)]))
            .unwrap();
        let app = PlayerApp::from_component_scene(
            "Cart Course".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            tick,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, tick).unwrap();
        runtime.reset().unwrap();
        runtime
            .app_mut()
            .action_native_frame(&NativeInputFrame {
                gamepad: Some(GamepadFrame {
                    connected: true,
                    events: vec![GamepadEvent::Axis(GamepadAxis::RightX, stick)],
                    ..Default::default()
                }),
                ..Default::default()
            })
            .unwrap();
        for _ in 0..frames {
            runtime
                .app_mut()
                .action_native_frame(&NativeInputFrame {
                    motion: [per_frame, 0.0],
                    ..Default::default()
                })
                .unwrap();
            for _ in 0..ticks_per_frame {
                runtime.step().unwrap();
            }
        }
        let samples = runtime
            .app()
            .content()
            .draw_frame()
            .chase_camera_samples()
            .unwrap();
        rot_scene::chase_sample(samples, "chase-view")
            .unwrap()
            .look
            .yaw_degrees
    }

    #[test]
    fn mouse_look_turns_by_the_distance_moved_at_any_tick_rate() {
        let sixty = rot_behavior::DEFAULT_FIXED_TICK;
        let one_twenty = Duration::from_nanos(8_333_333);
        // 60 pixels × 0.075 × 120°/s ÷ 60 = 9°: six frames of 10 pixels.
        let at_60 = cart_course_turn(sixty, 6, 1, 10.0, 0.0);
        let at_120 = cart_course_turn(one_twenty, 6, 2, 10.0, 0.0);
        let at_120_each_tick = cart_course_turn(one_twenty, 12, 1, 5.0, 0.0);
        println!("mouse 60 px: {at_60}° at 60 Hz, {at_120}° and {at_120_each_tick}° at 120 Hz");
        assert!((at_60 - 9.0).abs() < 1e-4, "{at_60}");
        assert!((at_120 - at_60).abs() < 1e-4, "{at_60} {at_120}");
        assert!(
            (at_120_each_tick - at_60).abs() < 1e-4,
            "{at_120_each_tick}"
        );
        // A stick is a rate: full right for a tenth of a second is 12°.
        let stick_60 = cart_course_turn(sixty, 6, 1, 0.0, 1.0);
        let stick_120 = cart_course_turn(one_twenty, 12, 1, 0.0, 1.0);
        println!("stick 0.1 s: {stick_60}° at 60 Hz, {stick_120}° at 120 Hz");
        assert!((stick_60 - 12.0).abs() < 1e-3, "{stick_60}");
        assert!((stick_120 - 12.0).abs() < 1e-3, "{stick_120}");
    }

    #[test]
    fn localization_survives_a_scene_load_and_a_later_reset() {
        use serde_json::json;
        use std::fs;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let menu = localization_menu(&root);
        // A second packaged scene: the same menu under its own identity.
        let mut second = menu.clone();
        second.id = "localization-second".into();
        let second_dir = root.join("scenes/1");
        fs::create_dir_all(&second_dir).unwrap();
        second.save_new(second_dir.join("scene.json")).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        fs::write(
            second_dir.join("app.json"),
            serde_json::to_vec(&json!({
                "format": "rot-application", "version": 5, "title": "Second",
                "scene": "scene.json", "meshes": {}, "texture_roles": {},
                "tick_nanos": dt.as_nanos() as u64,
            }))
            .unwrap(),
        )
        .unwrap();
        let catalog = SceneCatalog::new(vec![
            BuildScene {
                scene_id: menu.id.clone(),
                file: "menu.scene.json".into(),
                manifest: "app.json".into(),
            },
            BuildScene {
                scene_id: "localization-second".into(),
                file: "second.scene.json".into(),
                manifest: "scenes/1/app.json".into(),
            },
        ])
        .unwrap();
        let mut app = PlayerApp::from_component_scene(
            "Menu".into(),
            Box::new(menu),
            MeshMap::new(),
            TextureMap::new(),
            dt,
        )
        .unwrap();
        app.set_catalog(ResourceRoot::new(&root).unwrap(), catalog);
        app.set_save_store(SaveStore::for_game(&root.join("data"), "Localization").unwrap());
        app.set_string_table(localization_strings());
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        choose_french(&mut runtime, true);
        let french = ["Rot Yard", "Jouer", "Quitter", "Français"];
        assert_eq!(localization_shown(&runtime), french);

        runtime.app_mut().queued_load = Some("second.scene.json".into());
        runtime.step().unwrap();
        assert_eq!(runtime.app().scene_id(), "localization-second");
        assert_eq!(localization_shown(&runtime), french);

        // Reset restarts the current scene from the packaged strings and the
        // saved language choice.
        runtime.reset().unwrap();
        assert_eq!(runtime.app().scene_id(), "localization-second");
        assert_eq!(localization_shown(&runtime), french);
    }

    #[test]
    fn toggle_sample_mutes_and_restores_sound() {
        use rot_scene::game_ui::UiInput;
        use std::{fs, path::Path};
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ui-toggle");
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("Assets")).unwrap();
        for entry in fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(
                entry.path(),
                temp.path().join("Assets").join(entry.file_name()),
            )
            .unwrap();
        }
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("options.scene.json")).unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Options".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        // The two toggles, the status line and the Master volume now.
        let shown = |runtime: &rot_app::Runtime<PlayerApp>| {
            let game = runtime.app().runtime.as_ref().unwrap();
            let ui = game.draw_frame().ui().unwrap();
            let on = |owner: &str| {
                let (entry, _) = ui.toggle(owner).unwrap();
                ui.toggle_on(entry).unwrap()
            };
            let status = ui
                .overrides
                .get("status-text")
                .and_then(|entry| entry.text.as_deref())
                .unwrap_or("Sound is on")
                .to_owned();
            let master = game.audio_mixer().settings.buses[0].volume;
            (on("sound"), on("subtitles"), status, master)
        };
        assert_eq!(shown(&runtime), (true, false, "Sound is on".into(), 1.0));
        let send = |runtime: &mut rot_app::Runtime<PlayerApp>, owner: &str, value: f32| {
            runtime
                .app_mut()
                .dispatch_game_ui(
                    UiInput::ValueChanged(owner.into(), value),
                    Default::default(),
                )
                .unwrap();
        };
        send(&mut runtime, "sound", 0.0);
        assert_eq!(shown(&runtime), (false, false, "Sound is off".into(), 0.0));
        // The other toggle has no script: it flips and nothing else changes.
        send(&mut runtime, "subtitles", 1.0);
        assert_eq!(shown(&runtime), (false, true, "Sound is off".into(), 0.0));
        send(&mut runtime, "sound", 1.0);
        assert_eq!(shown(&runtime), (true, true, "Sound is on".into(), 1.0));
    }

    /// The panel's position and opacity per tick, the game UI events sent,
    /// and the note under the Dropdown.
    type PanelRun = (
        Vec<([f32; 2], f32)>,
        Vec<rot_scene::game_ui::UiInput>,
        String,
    );

    /// The Toggle sample's subtitle panel: where it is and how opaque, each
    /// tick for its first 40, and the Dropdown's value and note after a
    /// player opens it and clicks Large.
    fn toggle_sample_panel_run() -> PanelRun {
        use std::{fs, path::Path};
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ui-toggle");
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("Assets")).unwrap();
        for entry in fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(
                entry.path(),
                temp.path().join("Assets").join(entry.file_name()),
            )
            .unwrap();
        }
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("options.scene.json")).unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Options".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        let panel = |runtime: &rot_app::Runtime<PlayerApp>| {
            let game = runtime.app().runtime.as_ref().unwrap();
            let ui = game.draw_frame().ui().unwrap();
            let row = ui
                .plan
                .layers
                .iter()
                .flat_map(|layer| &layer.rows)
                .find(|row| row.rect_id == "panel-rect")
                .unwrap();
            (ui.row_rect(row).unwrap().position(), ui.row_opacity(row))
        };
        let mut track = vec![panel(&runtime)];
        for _ in 0..40 {
            runtime.step().unwrap();
            track.push(panel(&runtime));
        }
        // A player clicks the Dropdown, then Large in the list that opens
        // below it. The Canvas is 1080 high on a 1920 by 1080 screen, so one
        // reference pixel is one screen pixel; the Dropdown is x 840 to 1080
        // and y 750 to 790, and its three rows of 40 sit from y 790 to 910.
        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let pass = |runtime: &mut rot_app::Runtime<PlayerApp>, events| {
            let mut sent = Vec::new();
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    sent = runtime
                        .app_mut()
                        .viewport_game_ui(ui, screen, true, true, None)
                        .unwrap()
                        .events;
                },
            );
            output.textures_delta.clear();
            sent
        };
        let button = |x, y, pressed| egui::Event::PointerButton {
            pos: egui::pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let moved = |x, y| egui::Event::PointerMoved(egui::pos2(x, y));
        let mut sent = Vec::new();
        for (x, y) in [(960.0, 770.0), (960.0, 890.0)] {
            sent.extend(pass(&mut runtime, vec![moved(x, y)]));
            sent.extend(pass(&mut runtime, vec![button(x, y, true)]));
            sent.extend(pass(&mut runtime, vec![button(x, y, false)]));
        }
        sent.extend(pass(&mut runtime, Vec::new()));
        let game = runtime.app().runtime.as_ref().unwrap();
        let ui = game.draw_frame().ui().unwrap();
        let note = ui
            .overrides
            .get("size-note-text")
            .and_then(|entry| entry.text.clone())
            .unwrap_or_default();
        let (entry, _) = ui.dropdown("subtitle-size").unwrap();
        assert_eq!(ui.dropdown_value(entry), Some(2));
        (track, sent, note.to_string())
    }

    #[test]
    fn toggle_sample_slides_its_panel_in_and_its_dropdown_sets_the_subtitle_size() {
        use rot_scene::game_ui::UiInput;
        let (track, sent, note) = toggle_sample_panel_run();
        // Authored at (0, -235): it starts 60 lower and clear, and arrives
        // opaque after half a second (30 ticks of 1/60), then holds.
        assert_eq!(track[0], ([0.0, -295.0], 0.0));
        let ticks = (0.5 / rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64()).round() as usize;
        for pair in track[..=ticks].windows(2) {
            assert!(pair[1].0[1] >= pair[0].0[1], "{pair:?}");
            assert!(pair[1].1 >= pair[0].1, "{pair:?}");
        }
        let (middle, opacity) = track[ticks / 2];
        assert!((-295.0..-235.0).contains(&middle[1]), "{middle:?}");
        assert!((0.3..0.7).contains(&opacity), "{opacity}");
        for &(at, opacity) in &track[ticks..] {
            assert!((at[1] + 235.0).abs() < 1e-3 && at[0] == 0.0, "{at:?}");
            assert!((opacity - 1.0).abs() < 1e-6, "{opacity}");
        }
        assert_eq!(sent, [UiInput::ValueChanged("subtitle-size".into(), 2.0)]);
        assert_eq!(note, "Subtitles are Large");
        // A second run gives the same values at every tick.
        assert_eq!(toggle_sample_panel_run(), (track, sent, note));
    }

    #[test]
    fn scroll_sample_lists_twelve_saves_in_a_box_that_shows_five() {
        use rot_scene::game_ui::UiInput;
        use std::{fs, path::Path};
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ui-scroll");
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("Assets")).unwrap();
        for entry in fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(
                entry.path(),
                temp.path().join("Assets").join(entry.file_name()),
            )
            .unwrap();
        }
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("save-list.scene.json")).unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Scroll".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        let game = runtime.app().runtime.as_ref().unwrap();
        let ui = game.draw_frame().ui().unwrap();
        let rows = &ui.plan.layers[0].rows;
        let list = rows.iter().position(|row| row.scroll.is_some()).unwrap();
        let scroll = rows[list].scroll.as_ref().unwrap();
        // Twelve 36-high buttons 8 apart, in a 230-high panel padded by 10.
        assert_eq!(
            (scroll.id.as_str(), scroll.horizontal, scroll.content),
            ("saves", false, 12.0 * 36.0 + 11.0 * 8.0)
        );
        assert_eq!(scroll.limit(230.0 - 20.0), 310.0, "there is 310 to scroll");
        let saves: Vec<_> = rows
            .iter()
            .filter(|row| row.clip == Some(list))
            .filter_map(|row| row.button.as_ref())
            .map(|button| button.owner.as_str())
            .collect();
        assert_eq!(saves.len(), 12, "every button is clipped by the list");
        assert_eq!((saves[0], saves[11]), ("save-01", "save-12"));

        // A player drags the list up by 100 at one pixel per reference unit:
        // the list is x 820 to 1100 and y 425 to 655 on a 1920 by 1080 screen.
        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let pass = |runtime: &mut rot_app::Runtime<PlayerApp>, events| {
            let mut sent = Vec::new();
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    sent = runtime
                        .app_mut()
                        .viewport_game_ui(ui, screen, true, true, None)
                        .unwrap()
                        .events;
                },
            );
            output.textures_delta.clear();
            sent
        };
        let button = |x, y, pressed| egui::Event::PointerButton {
            pos: egui::pos2(x, y),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let moved = |x, y| egui::Event::PointerMoved(egui::pos2(x, y));
        let hint = |runtime: &rot_app::Runtime<PlayerApp>| {
            let game = runtime.app().runtime.as_ref().unwrap();
            game.draw_frame()
                .ui()
                .unwrap()
                .overrides
                .get("hint-text")
                .and_then(|entry| entry.text.as_deref())
                .unwrap_or("Drag the list or its bar")
                .to_owned()
        };
        // Save 01 is under the press; the drag starts once it has moved 8.
        pass(
            &mut runtime,
            vec![moved(960.0, 450.0), button(960.0, 450.0, true)],
        );
        pass(&mut runtime, vec![moved(960.0, 430.0)]);
        let dragged = pass(&mut runtime, vec![moved(960.0, 330.0)]);
        assert_eq!(dragged, [UiInput::Scrolled("saves".into(), 100.0 / 310.0)]);
        assert_eq!(runtime.app().ui_navigation.scroll_position("saves"), 100.0);
        assert_eq!(
            hint(&runtime),
            "32% down the list",
            "ui_scrolled reached the script"
        );
        let released = pass(&mut runtime, vec![button(960.0, 330.0, false)]);
        assert!(released.is_empty(), "a drag clicks no save: {released:?}");

        // Top, below the list, sets the list's scroll to 0.
        pass(
            &mut runtime,
            vec![moved(960.0, 685.0), button(960.0, 685.0, true)],
        );
        let clicked = pass(&mut runtime, vec![button(960.0, 685.0, false)]);
        assert_eq!(clicked, [UiInput::Click("top".into())]);
        let after = pass(&mut runtime, Vec::new());
        assert!(
            after.is_empty(),
            "a script's scroll is not reported back: {after:?}"
        );
        assert_eq!(runtime.app().ui_navigation.scroll_position("saves"), 0.0);
        assert_eq!(hint(&runtime), "Drag the list or its bar");
    }

    /// The fountain scene with its hit-counting script, as a build holds it.
    fn baked_fountain() -> ComponentScene {
        baked_particle_sample(
            "fountain.scene.json",
            "particle-collision-floor-hits-lua",
            "Assets/floor-hits.lua",
        )
    }

    /// A scene of the particle sample with its one script.
    fn baked_particle_sample(scene: &str, script: &str, path: &str) -> ComponentScene {
        let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/particle-collision")
            .canonicalize()
            .unwrap();
        let mut scene = ComponentScene::read_project_scene(&example.join(scene)).unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                assert_eq!(id, script);
                let file = rot_scene::component_scene::ScriptFile {
                    asset_id: id.to_owned(),
                    path: path.into(),
                    text: std::fs::read_to_string(example.join(path)).unwrap(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        scene
    }

    /// The blast's rocks are meshes that land on the ground, the lamp carries
    /// its flare behind the wall, and editor Play draws both alike.
    #[test]
    fn quarry_sample_throws_rocks_and_carries_a_flare_the_same_in_editor_play() {
        use rot_scene::lens_flare::FlareSource;
        let scene =
            baked_particle_sample("quarry.scene.json", "quarry-swing-lua", "Assets/swing.lua");
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Quarry".into(),
            Box::new(scene.clone()),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
            fixed_dt: dt.as_secs_f64(),
            ..Default::default()
        })
        .unwrap();
        let mut editor = engine.reset_component(&scene, 0).unwrap();
        let rocks = |game: &rot_behavior::Runtime| {
            let frame = game.draw_frame().particles().cloned();
            frame.map_or_else(Vec::new, |frame| frame.meshes.clone())
        };
        let lamp = |game: &rot_behavior::Runtime| {
            let frame = game.draw_frame();
            let flares = frame.hierarchy().unwrap().flares().to_vec();
            let [sun, lamp] = &flares[..] else {
                panic!("the sun's flare and the lamp's: {flares:?}")
            };
            assert!(matches!(sun.source, FlareSource::Sun(_)));
            let FlareSource::Place(place) = lamp.source else {
                panic!("a lamp has a place")
            };
            place
        };
        let (mut most, mut low, mut left, mut right) = (0, 0, f32::MAX, f32::MIN);
        for tick in 0..480 {
            runtime.step().unwrap();
            engine.step(&mut editor).unwrap();
            let game = runtime.app().runtime.as_ref().unwrap();
            let thrown = rocks(game);
            for rock in &thrown {
                let (height, radius) = (rock.position[1], rock.size * 0.5);
                // A hit is found by a ray, so a slanting one sinks a little.
                assert!(height >= radius * 0.8 - 0.01, "tick {tick}: {rock:?}");
                low += usize::from(height < radius + 0.02);
            }
            most = most.max(thrown.len());
            let place = lamp(game);
            (left, right) = (left.min(place.x), right.max(place.x));
            assert_eq!(thrown, rocks(&editor), "editor Play tick {tick}");
            assert_eq!(place, lamp(&editor), "editor Play tick {tick}");
        }
        assert_eq!(most, 70, "one blast is over before the next");
        assert!(low > 0, "rocks reach the ground");
        // The wall is 1.6 wide around 3.2.
        assert!(left < 1.2 && right > 5.2, "{left} to {right}");
    }

    #[test]
    fn fountain_sample_counts_floor_hits_the_same_in_the_player_and_editor_play() {
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Fountain".into(),
            Box::new(baked_fountain()),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        let shown = |game: &rot_behavior::Runtime| {
            game.draw_frame()
                .ui()
                .and_then(|ui| ui.overrides.get("floor-hits-text"))
                .and_then(|text| text.text.clone())
                .unwrap_or_else(|| "Floor hits: 0".into())
        };
        let count = |text: &str| {
            text.strip_prefix("Floor hits: ")
                .and_then(|count| count.parse::<u64>().ok())
                .unwrap_or_else(|| panic!("{text}"))
        };
        let mut texts = Vec::new();
        for _ in 0..240 {
            runtime.step().unwrap();
            texts.push(shown(runtime.app().runtime.as_ref().unwrap()));
        }
        let counts: Vec<u64> = texts.iter().map(|text| count(text)).collect();
        eprintln!(
            "floor hits after 1, 2.5 and 4 s: {} {} {}",
            counts[59], counts[149], counts[239]
        );
        // Drops rise and fall for about 1.3 s before the first lands.
        assert_eq!(counts[60], 0, "{counts:?}");
        assert!(counts.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(counts[239] > counts[150] && counts[150] > 0, "{counts:?}");
        // Editor Play steps the same scene in the behaviour engine and shows
        // the same count tick by tick.
        let mut engine = rot_behavior::Engine::new(rot_behavior::Limits {
            fixed_dt: dt.as_secs_f64(),
            ..Default::default()
        })
        .unwrap();
        let mut editor = engine.reset_component(&baked_fountain(), 0).unwrap();
        for (tick, text) in texts.iter().enumerate() {
            engine.step(&mut editor).unwrap();
            assert_eq!(shown(&editor), *text, "editor Play tick {tick}");
        }
    }

    #[test]
    fn collision_sample_keeps_its_sparks_above_the_floor() {
        let scene = baked_fountain();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Fountain".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        // Four seconds: sparks rise, fall for about 1.3 s and bounce.
        let mut landed = 0;
        for _ in 0..240 {
            runtime.step().unwrap();
            let game = runtime.app().runtime.as_ref().unwrap();
            let Some(frame) = game.draw_frame().particles() else {
                continue;
            };
            // A spark's edge, not just its centre, stays out of the floor.
            for spark in &frame.particles {
                let (height, radius) = (spark.position[1], spark.size * 0.5);
                assert!(
                    height >= radius - 0.01,
                    "edge below the floor: {height} with radius {radius}"
                );
            }
            landed = landed.max(
                frame
                    .particles
                    .iter()
                    .filter(|spark| spark.position[1] < spark.size * 0.5 + 0.02)
                    .count(),
            );
        }
        assert!(landed > 0, "some sparks reached the floor");
    }

    #[test]
    fn brazier_sample_plays_its_flame_sheet_and_spins_trailed_sparks() {
        use std::{collections::BTreeSet, path::Path};
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/particle-collision");
        let scene =
            ComponentScene::read_project_scene(&example.join("brazier.scene.json")).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let run = || {
            let app = PlayerApp::from_component_scene(
                "Brazier".into(),
                Box::new(scene.clone()),
                Default::default(),
                Default::default(),
                dt,
            )
            .unwrap();
            let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
            runtime.reset().unwrap();
            for _ in 0..180 {
                runtime.step().unwrap();
            }
            let game = runtime.app().runtime.as_ref().unwrap();
            let frame = game.draw_frame().particles().cloned().unwrap();
            (
                frame.particles.clone(),
                frame.looks.clone(),
                frame.trail_points.clone(),
                frame.systems.clone(),
            )
        };
        let (particles, looks, trail_points, systems) = run();
        let [flame, sparks] = ["flame", "sparks"].map(|owner| {
            systems
                .iter()
                .find(|system| system.owner_id.as_deref() == Some(owner))
                .unwrap()
        });
        assert!(flame.sheet && flame.trail.is_none(), "{flame:?}");
        assert!(!sparks.sheet && sparks.trail.is_some(), "{sparks:?}");
        let flame_looks = &looks[flame.looks.unwrap()..][..flame.count];
        let frames: BTreeSet<u32> = flame_looks.iter().map(|look| look.cell & 0xffff).collect();
        assert!(
            frames.len() >= 4,
            "the flame shows several frames: {frames:?}"
        );
        assert!(frames.iter().all(|frame| *frame < 8));
        let spark_looks = &looks[sparks.looks.unwrap()..][..sparks.count];
        assert!(spark_looks.iter().any(|look| look.rotation > 0.5));
        assert!(trail_points.len() >= sparks.count, "most sparks trail");
        assert!(particles.len() == flame.count + sparks.count);
        assert_eq!(
            (particles, looks, trail_points),
            {
                let again = run();
                (again.0, again.1, again.2)
            },
            "the same each run"
        );
    }

    #[test]
    fn fireworks_sample_bursts_after_the_rockets_lifetime_and_repeats() {
        use std::path::Path;
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/particle-collision");
        let scene =
            ComponentScene::read_project_scene(&example.join("fireworks.scene.json")).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        // Each tick: how many rocket, burst and smoke particles are drawn,
        // and every particle drawn.
        let run = || {
            let app = PlayerApp::from_component_scene(
                "Fireworks".into(),
                Box::new(scene.clone()),
                Default::default(),
                Default::default(),
                dt,
            )
            .unwrap();
            let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
            runtime.reset().unwrap();
            (0..120)
                .map(|_| {
                    runtime.step().unwrap();
                    let game = runtime.app().runtime.as_ref().unwrap();
                    let frame = game.draw_frame().particles().cloned().unwrap();
                    let count = |owner: &str| {
                        frame
                            .systems
                            .iter()
                            .filter(|system| system.owner_id.as_deref() == Some(owner))
                            .map(|system| system.count)
                            .sum::<usize>()
                    };
                    (
                        [count("launcher"), count("burst"), count("smoke")],
                        frame.particles.clone(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let ticks = run();
        let counts: Vec<[usize; 3]> = ticks.iter().map(|(counts, _)| *counts).collect();
        // The rocket lives 1.1 s, 66 ticks, then bursts into 80 sparks.
        let burst = counts
            .iter()
            .position(|[_, burst, _]| *burst > 0)
            .expect("the rocket bursts");
        assert!((64..=68).contains(&burst), "burst on tick {burst}");
        assert!(counts[..burst].iter().all(|[rocket, ..]| *rocket == 1));
        assert_eq!(counts[burst], [0, 80, counts[burst][2]]);
        // The smoke rises the whole time.
        assert!(counts[100][2] > 20, "{:?}", counts[100]);
        assert_eq!(ticks, run(), "the same each run");
    }

    /// The layout sample's prompt in the player Runtime, in `language`: a
    /// click `right` of the screen's centre, and whether the Start button
    /// took it.
    fn prompt_sample_clicks(language: &str, right: f32) -> bool {
        use std::path::Path;
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ui-layout");
        let scene = ComponentScene::read_project_scene(&example.join("prompt.scene.json")).unwrap();
        let csv = std::fs::read(example.join("strings.csv")).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Prompt".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        app.set_string_table(Arc::new(
            rot_scene::localization::StringTable::parse_bytes(&csv).unwrap(),
        ));
        app.set_localization(
            rot_scene::localization::LocalizationSettings {
                default_language: Some(language.into()),
                ..Default::default()
            },
            Default::default(),
        );
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        let context = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1920.0, 1080.0));
        let mut pass = |events| {
            let mut sent = Vec::new();
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ui| {
                    sent = runtime
                        .app_mut()
                        .viewport_game_ui(ui, screen, true, true, None)
                        .unwrap()
                        .events;
                },
            );
            output.textures_delta.clear();
            sent
        };
        let at = egui::pos2(960.0 + right, 540.0);
        let mut sent = pass(vec![egui::Event::PointerMoved(at)]);
        for pressed in [true, false] {
            sent.extend(pass(vec![egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            }]));
        }
        sent.contains(&rot_scene::game_ui::UiInput::Click("start".into()))
    }

    #[test]
    fn prompt_sample_button_fits_its_label_wider_in_the_long_language() {
        // The Canvas is 720 high on a 1080-high screen: 1.5 pixels a unit.
        // The authored button is 120 wide, 90 pixels each side of centre;
        // "Start" fits about the same, "Spiel fortsetzen" much more.
        assert!(prompt_sample_clicks("en", 0.0), "the centre is the button");
        assert!(!prompt_sample_clicks("en", 150.0), "short: 150 is outside");
        assert!(prompt_sample_clicks("de", 150.0), "long: the button grew");
    }

    /// The layout sample's window clips its children: More, half past its
    /// right edge, takes a click only inside it.
    #[test]
    fn window_sample_cuts_its_children_and_their_clicks_at_its_edge() {
        use std::path::Path;
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ui-layout");
        let scene = ComponentScene::read_project_scene(&example.join("window.scene.json")).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Window".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        app.reset().unwrap();
        // One pixel a unit; the window's right edge is at x 880.
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
        let context = egui::Context::default();
        let mut clicked = |x: f32| {
            let pos = egui::pos2(x, 360.0);
            let press = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let mut sent = Vec::new();
            for events in [
                vec![egui::Event::PointerMoved(pos)],
                vec![press(true)],
                vec![press(false)],
            ] {
                let mut output = context.run_ui(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        let input = app.viewport_game_ui(ui, screen, true, true, None);
                        sent.extend(input.unwrap().events);
                    },
                );
                output.textures_delta.clear();
            }
            sent.contains(&rot_scene::game_ui::UiInput::Click("more".into()))
        };
        assert!(clicked(820.0), "the part inside the window");
        assert!(!clicked(920.0), "the part cut off");
    }

    #[test]
    fn layout_sample_stacks_its_menu_and_its_icons() {
        use rot_scene::game_ui::UiRect;
        use std::path::Path;
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/ui-layout");
        let scene = ComponentScene::read_project_scene(&example.join("menu.scene.json")).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Layout".into(),
            Box::new(scene),
            Default::default(),
            Default::default(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        let game = runtime.app().runtime.as_ref().unwrap();
        let ui = game.draw_frame().ui().unwrap();
        let rows = &ui.plan.layers[0].rows;
        let rect_of = |owner: &str| {
            rows.iter()
                .find(|row| {
                    row.button
                        .as_ref()
                        .is_some_and(|button| button.owner == owner)
                })
                .and_then(|row| row.rect.clone())
                .unwrap()
        };
        // Padding 40, 24, 40, 24 and spacing 14 under a 70-high title: each
        // 60-high button fills the padded width, 74 below the last.
        for (index, owner) in ["resume", "options", "restart", "quit"]
            .into_iter()
            .enumerate()
        {
            let top = 24.0 + 70.0 + 14.0 + index as f32 * 74.0;
            assert_eq!(
                rect_of(owner),
                UiRect::anchored([0.0, 1.0], [1.0, 1.0], [40.0, -top - 60.0], [-40.0, -top]),
                "{owner}"
            );
        }
        // The icons: 64 wide from 32 in, 22 apart, centred in a 96-high bar.
        let icons: Vec<_> = rows
            .iter()
            .filter(|row| row.button.is_none() && row.parent.is_some())
            .filter_map(|row| row.rect.clone())
            .filter(|rect| rect.anchor_min == [0.0, 0.5])
            .collect();
        assert_eq!(
            icons,
            [32.0, 118.0, 204.0].map(|left| UiRect::anchored(
                [0.0, 0.5],
                [0.0, 0.5],
                [left, -32.0],
                [left + 64.0, 32.0]
            ))
        );
        // The slots: a grid of 60 by 60 cells, three across, 10 apart, inside
        // 10 of padding: two rows of three.
        let slots: Vec<_> = rows
            .iter()
            .filter(|row| row.button.is_none() && row.parent.is_some())
            .filter_map(|row| row.rect.clone())
            .filter(|rect| rect.anchor_min == [0.0, 1.0] && rect.anchor_max == [0.0, 1.0])
            .collect();
        let expected: Vec<_> = (0..6)
            .map(|index| {
                let (x, y) = (
                    10.0 + (index % 3) as f32 * 70.0,
                    10.0 + (index / 3) as f32 * 70.0,
                );
                UiRect::anchored([0.0, 1.0], [0.0, 1.0], [x, -y - 60.0], [x + 60.0, -y])
            })
            .collect();
        assert_eq!(slots, expected);
    }

    #[test]
    fn joint_motor_sample_spins_its_wheel_and_shuttles_its_piston() {
        use std::{fs, path::Path};
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/joint-motor");
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("Assets")).unwrap();
        for entry in fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(
                entry.path(),
                temp.path().join("Assets").join(entry.file_name()),
            )
            .unwrap();
        }
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("wheel-and-piston.scene.json"))
                .unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        let wheel = scene
            .objects
            .iter()
            .position(|object| object.id == "wheel")
            .unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Joint Motor".into(),
            Box::new(scene),
            assets.mesh_snapshots(),
            assets.texture_snapshots(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();

        // The wheel's angle about Z, from where its local X axis points.
        let angle = |runtime: &rot_app::Runtime<PlayerApp>| {
            let game = runtime.app().runtime.as_ref().unwrap();
            // A transform turns about X, then Y, then Z, so its X axis ends
            // at (cos z cos y, sin z cos y, -sin y).
            let [_, y, z] = game.component_transforms().unwrap()[wheel]
                .rotation
                .map(f64::from);
            (z.sin() * y.cos()).atan2(z.cos() * y.cos())
        };
        let mut turned = 0.0;
        let mut previous = angle(&runtime);
        let mut piston = Vec::new();
        for _ in 0..900 {
            runtime.step().unwrap();
            let now = angle(&runtime);
            turned += (now - previous + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU)
                - std::f64::consts::PI;
            previous = now;
            piston.push(runtime.app().object_translation("piston").unwrap());
        }
        // Fifteen seconds at 2 radians a second, the positive way for the wheel.
        assert!((turned - 30.0).abs() < 1.5, "the wheel turned {turned} rad");
        let wheel_at = runtime.app().object_translation("wheel").unwrap();
        assert!((wheel_at[0] + 4.0).abs() < 0.02 && (wheel_at[1] - 3.0).abs() < 0.02);
        // The piston stays on its rail and runs its whole travel both ways.
        let (mut low, mut high, mut reversals) = (f32::MAX, f32::MIN, 0);
        for pair in piston.windows(3) {
            low = low.min(pair[1][0]);
            high = high.max(pair[1][0]);
            let (before, after) = (pair[1][0] - pair[0][0], pair[2][0] - pair[1][0]);
            if before * after < 0.0 && before.abs() > 1e-4 {
                reversals += 1;
            }
            assert!((pair[1][1] - 1.0).abs() < 0.02 && pair[1][2].abs() < 0.02);
        }
        assert!(low < 1.3 && high > 4.7, "travel {low}..{high}");
        assert!(reversals >= 3, "{reversals} reversals in fifteen seconds");
    }

    #[test]
    fn terrain_sample_holds_a_ball_and_a_walking_agent_on_its_hills() {
        use std::{fs, path::Path};
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/terrain");
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("Assets")).unwrap();
        for entry in fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(
                entry.path(),
                temp.path().join("Assets").join(entry.file_name()),
            )
            .unwrap();
        }
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let terrain =
            rot_assets::Terrain::parse(&fs::read(example.join("Assets/Hills.terrain")).unwrap())
                .unwrap();
        assert_eq!((terrain.columns, terrain.rows), (65, 65));
        // A dirt path (layer 1) is painted through (-1, 1), and the mesh has it.
        assert_eq!(terrain.weights.as_ref().unwrap()[33 * 65 + 31][0], 255);
        assert!(assets.mesh_snapshots().values().any(|m| m.colors.is_some()));
        // Height under a point, between the four samples around it.
        let ground = |x: f32, z: f32| {
            let (u, v) = ((x + 32.0).clamp(0.0, 63.999), (z + 32.0).clamp(0.0, 63.999));
            let (column, row) = (u as usize, v as usize);
            let (fx, fz) = (u.fract(), v.fract());
            let north = terrain.height_at(column, row) * (1.0 - fx)
                + terrain.height_at(column + 1, row) * fx;
            let south = terrain.height_at(column, row + 1) * (1.0 - fx)
                + terrain.height_at(column + 1, row + 1) * fx;
            north * (1.0 - fz) + south * fz
        };
        let mut scene =
            ComponentScene::read_project_scene(&example.join("hills.scene.json")).unwrap();
        // Rock (layer 2) repeats at a quarter of the ground's Tiling.
        let ground_material = &scene.materials["ground"];
        assert_eq!(
            (
                ground_material.terrain_layer_scale(1),
                ground_material.terrain_layer_scale(2)
            ),
            (1.0, 0.25)
        );
        // Dirt and rock bring their own normal maps; a build packages them
        // as Normal textures and the player accepts them in that role.
        let roles = rot_app::creation::DrawDependencies::from_components(&scene)
            .unwrap()
            .texture_roles;
        let textures = assets.texture_snapshots();
        for layer in 1..=2 {
            let id = ground_material.terrain_layer_normal(layer).unwrap();
            assert_eq!(roles[id], rot_assets::TextureRole::Normal, "layer {layer}");
            assert_eq!(textures[id].role, rot_assets::TextureRole::Normal);
        }
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Terrain".into(),
            Box::new(scene),
            assets.mesh_snapshots(),
            assets.texture_snapshots(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();

        let at = |runtime: &rot_app::Runtime<PlayerApp>, id: &str| {
            runtime.app().object_translation(id).unwrap()
        };
        let near = |point: [f32; 3], x: f32, z: f32| (point[0] - x).hypot(point[2] - z) < 0.3;
        let mut visits = Vec::new();
        let mut highest: f32 = 0.0;
        for _ in 0..2_400 {
            runtime.step().unwrap();
            let walker = at(&runtime, "walker");
            highest = highest.max(walker[1]);
            // The walker's origin rides 0.9 above the ground.
            let height = walker[1] - ground(walker[0], walker[2]);
            assert!(
                (0.7..1.1).contains(&height),
                "{walker:?} is {height} above ground"
            );
            let goal = if near(walker, 22.0, 22.0) {
                'a'
            } else if near(walker, -24.0, -20.0) {
                'b'
            } else {
                continue;
            };
            if visits.last() != Some(&goal) {
                visits.push(goal);
            }
        }
        assert_eq!(visits[..3], ['b', 'a', 'b'], "a full patrol: {visits:?}");
        assert!(highest > 1.5, "the route crosses raised ground: {highest}");
        // The ball fell onto the terrain and stayed on it.
        let ball = at(&runtime, "ball");
        let height = ball[1] - ground(ball[0], ball[2]);
        assert!(
            (0.6..1.5).contains(&height),
            "{ball:?} is {height} above ground"
        );
    }

    #[test]
    fn navigation_sample_patrols_between_its_goals_around_the_walls() {
        use std::{fs, path::Path};
        let example =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/content/navigation");
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir(temp.path().join("Assets")).unwrap();
        for entry in fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            fs::copy(
                entry.path(),
                temp.path().join("Assets").join(entry.file_name()),
            )
            .unwrap();
        }
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene =
            ComponentScene::read_project_scene(&example.join("patrol.scene.json")).unwrap();
        let sources = scene
            .script_asset_ids()
            .into_iter()
            .map(|id| {
                let (info, text) = assets.verify_script(id).unwrap();
                let file = ScriptFile {
                    asset_id: id.to_owned(),
                    path: info.source.clone(),
                    text: text.to_string(),
                };
                (id.to_owned(), file)
            })
            .collect();
        scene.bake_script_assets(sources).unwrap();
        let walls: Vec<([f32; 3], [f32; 3])> = scene
            .objects
            .iter()
            .filter(|object| object.id.starts_with("wall-"))
            .map(|object| (object.transform.translation, object.transform.scale))
            .collect();
        assert_eq!(walls.len(), 3);
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Navigation".into(),
            Box::new(scene),
            assets.mesh_snapshots(),
            assets.texture_snapshots(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();

        let at = |runtime: &rot_app::Runtime<PlayerApp>| {
            runtime.app().object_translation("walker").unwrap()
        };
        assert_eq!(at(&runtime), [-6.0, 0.6, -6.0]);
        let near = |point: [f32; 3], x: f32, z: f32| (point[0] - x).hypot(point[2] - z) < 0.2;
        // There and back: about 19 units each way at 2.5 units a second.
        let mut visits = Vec::new();
        for _ in 0..1_200 {
            runtime.step().unwrap();
            let point = at(&runtime);
            assert_eq!(point[1], 0.6, "the walker keeps its height above the floor");
            for (center, scale) in &walls {
                // Its centre stays out of each wall grown by its radius, less
                // the one grid cell the bake can be out by.
                let inside = (point[0] - center[0]).abs() < scale[0] / 2.0 + 0.2
                    && (point[2] - center[2]).abs() < scale[2] / 2.0 + 0.2;
                assert!(!inside, "{point:?} is inside a wall's clearance");
            }
            let goal = if near(point, 6.0, 6.0) {
                'a'
            } else if near(point, -6.0, -6.0) {
                'b'
            } else {
                continue;
            };
            if visits.last() != Some(&goal) {
                visits.push(goal);
            }
        }
        assert_eq!(visits, ['b', 'a', 'b'], "one full patrol in 20 seconds");
    }

    #[test]
    fn canopy_options_sliders_set_bus_volume_and_label_while_paused() {
        use rot_scene::game_ui::UiInput;
        let (mut runtime, _, _assets) = canopy_runtime();
        let devices = rot_scene::input::InputDevices::default;
        let send = |runtime: &mut rot_app::Runtime<PlayerApp>, event: UiInput| {
            runtime
                .app_mut()
                .dispatch_game_ui(event, devices())
                .unwrap();
        };
        send(&mut runtime, UiInput::Menu);
        send(&mut runtime, UiInput::Click("pause-options".into()));
        let tick = runtime.app().runtime_tick();
        let shown = |runtime: &rot_app::Runtime<PlayerApp>, control: &str| {
            let game = runtime.app().runtime.as_ref().unwrap();
            let ui = game.draw_frame().ui().unwrap();
            let (entry, _) = ui
                .slider(&format!("options-{control}"))
                .unwrap_or_else(|| panic!("{control} slider is on screen"));
            let label = ui
                .overrides
                .get(&format!("options-{control}-value-ui_text"))
                .and_then(|change| change.text.clone())
                .map(|text| text.to_string());
            let bus = game
                .audio_mixer()
                .settings
                .buses
                .iter()
                .find(|bus| bus.id == if control == "music" { "music" } else { "sfx" })
                .unwrap()
                .volume;
            (ui.slider_value(entry).unwrap(), label, bus)
        };
        assert_eq!(shown(&runtime, "music"), (1.0, Some("100%".into()), 1.0));
        send(
            &mut runtime,
            UiInput::ValueChanged("options-music".into(), 0.3),
        );
        assert_eq!(shown(&runtime, "music"), (0.3, Some("30%".into()), 0.3));
        send(
            &mut runtime,
            UiInput::ValueChanged("options-effects".into(), 0.0),
        );
        assert_eq!(shown(&runtime, "effects"), (0.0, Some("0%".into()), 0.0));
        assert_eq!(
            shown(&runtime, "music").2,
            0.3,
            "the other bus is untouched"
        );
        assert_eq!(
            runtime.app().runtime_tick(),
            tick,
            "paused menus do not step"
        );

        // Leaving and reopening Options shows the stored volumes again.
        send(&mut runtime, UiInput::Click("options-back".into()));
        send(&mut runtime, UiInput::Click("pause-options".into()));
        assert_eq!(shown(&runtime, "music"), (0.3, Some("30%".into()), 0.3));
    }

    #[test]
    fn platformer_replays_a_jump_onto_the_second_platform() {
        let (mut runtime, route_coins, _assets) = canopy_runtime();
        use rot_scene::{component_audio::SourceAction, particles::ParticleBlend};
        let startup = runtime.app().audio_batch().unwrap();
        let sources = &startup.commands;
        assert!(sources
            .iter()
            .any(|command| command.source_id == "level-ambience"
                && command.action == SourceAction::Play));
        assert!(
            sources
                .iter()
                .any(|command| command.source_id == "goal-hum"
                    && command.action == SourceAction::Play)
        );
        assert!(sources
            .iter()
            .any(|command| command.source_id == "trail-music"
                && command.action == SourceAction::Play));
        assert_eq!(
            runtime.app().sounds["canopy-trail-music"].load_type(),
            rot_assets::SoundLoadType::Streaming
        );
        for id in [
            "canopy-ambience",
            "canopy-goal-hum",
            "canopy-footstep",
            "canopy-jump",
            "canopy-hurt",
            "canopy-menu-click",
        ] {
            assert!(runtime.app().sounds.contains_key(id), "{id}");
        }
        let context = egui::Context::default();
        let rectangle = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(960.0, 720.0));
        let menu_key = |runtime: &mut rot_app::Runtime<PlayerApp>,
                        key,
                        expected: rot_scene::game_ui::UiInput| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(rectangle),
                    events: vec![egui::Event::Key {
                        key,
                        physical_key: Some(key),
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ui| {
                    let input = runtime
                        .app_mut()
                        .viewport_game_ui(ui, rectangle, true, true, None)
                        .unwrap();
                    assert_eq!(input.events.as_slice(), std::slice::from_ref(&expected));
                },
            );

            output.textures_delta.clear();
        };
        menu_key(
            &mut runtime,
            egui::Key::Escape,
            rot_scene::game_ui::UiInput::Menu,
        );
        assert!(runtime.app().game_ui_session().unwrap().paused);
        assert!(runtime.app().has_game_ui_buttons());
        let before = runtime.app().object_translation("player");
        runtime.step().unwrap();
        assert_eq!(runtime.tick(), 0);
        assert_eq!(runtime.app().object_translation("player"), before);
        menu_key(
            &mut runtime,
            egui::Key::Enter,
            rot_scene::game_ui::UiInput::Click("pause-resume".into()),
        );
        assert!(!runtime.app().game_ui_session().unwrap().paused);
        assert!(!runtime.app().has_game_ui_buttons());
        assert!(runtime
            .app()
            .audio_batch()
            .unwrap()
            .commands
            .iter()
            .any(|command| {
                command.source_id == "menu-click" && command.action == SourceAction::OneShot(1.0)
            }));

        // Walk off the start, wait for the respawn, then run and jump north.
        // Use native key latching and single steps to keep audio output muted.
        let recording = [
            (1, InputKey::S, true),
            (2, InputKey::M, true),
            (3, InputKey::M, false),
            (5, InputKey::M, true),
            (6, InputKey::M, false),
            (53, InputKey::S, false),
            (195, InputKey::W, true),
            (233, InputKey::Space, true),
            (234, InputKey::Space, false),
            (280, InputKey::W, false),
        ];
        let mut recording = recording.into_iter().peekable();
        let mut sounded = false;
        let mut footsteps = false;
        let mut jump_sound = false;
        let mut hurt_sounds = 0;
        let mut took_off = false;
        let mut coin_burst = false;
        let mut landing_dust = false;
        let mut flag_sparkles = false;
        for tick in 1..=600 {
            if let Some((_, key, pressed)) = recording.next_if(|event| event.0 == tick) {
                runtime
                    .app_mut()
                    .action_input(true, &[(key, pressed)])
                    .unwrap();
            }
            runtime.step().unwrap();
            sounded |= runtime
                .app()
                .audio_batch()
                .is_some_and(|batch| batch.cues.iter().any(|cue| cue.asset_id == "coin-chime"));
            if let Some(batch) = runtime.app().audio_batch() {
                hurt_sounds += batch
                    .cues
                    .iter()
                    .filter(|cue| cue.asset_id == "canopy-hurt")
                    .count();
                for command in &batch.commands {
                    if matches!(command.action, SourceAction::OneShot(_)) {
                        footsteps |= command.source_id == "player-footsteps";
                        jump_sound |= command.source_id == "player-jump";
                    }
                }
            }
            let game = runtime.app().runtime.as_ref().unwrap();
            if let Some(frame) = game.draw_frame().particles() {
                for system in &frame.systems {
                    coin_burst |= system.count == 24 && system.blend == ParticleBlend::Additive;
                    landing_dust |=
                        tick > 233 && system.count == 14 && system.blend == ParticleBlend::Alpha;
                    flag_sparkles |= tick > 360
                        && system.center[2] < -18.0
                        && system.blend == ParticleBlend::Additive;
                }
            }
            if matches!(tick, 2 | 5) {
                let music = &game.audio_mixer().settings.buses[1];
                assert_eq!(music.id, "music");
                assert_eq!(music.volume, if tick == 2 { 0.25 } else { 1.0 });
            }

            if tick == 35 {
                let fall = game.object_translation("player").unwrap();
                assert!(fall[1] < -0.35, "{fall:?}");
            }
            if tick == 194 {
                let spawn = game.object_translation("player").unwrap();
                assert!(
                    (spawn[2] - 1.45).abs() < 0.05 && spawn[1].abs() < 0.05,
                    "{spawn:?}"
                );
            }
            if tick == 220 {
                let snapshots = game.animator_snapshots();
                assert_eq!(snapshots[0].current_state, "Locomotion");
                let rot_behavior::RuntimeParamValue::Float(speed) = snapshots[0].params["speed"]
                else {
                    unreachable!("Canopy locomotion speed is a Float");
                };
                assert!((speed - 5.3).abs() < 0.1, "{speed}");
            }
            if (233..=255).contains(&tick) {
                took_off |= game.animator_snapshots()[0].current_state == "Jump";
            }
        }
        let game = runtime.app().runtime.as_ref().unwrap();
        assert_eq!(runtime.app().runtime_tick(), Some(600));
        let [x, y, z] = game.object_translation("player").unwrap();
        assert!(
            x.abs() < 0.05 && (y - 0.35).abs() < 0.06 && (-7.9..-4.4).contains(&z),
            "expected the player to stand on Fern Ledge, got {x}, {y}, {z}"
        );
        let animator = &game.animator_snapshots()[0];
        assert!(footsteps && jump_sound);
        assert_eq!(hurt_sounds, 1, "the fall should play one hurt cue");
        assert!(took_off);
        assert!(
            coin_burst,
            "a collected coin publishes its detached particle burst"
        );
        assert!(
            landing_dust,
            "the jump to Fern Ledge publishes landing dust"
        );
        assert!(
            flag_sparkles,
            "the summit flag keeps emitting after its initial loop"
        );
        assert!(
            game.draw_frame()
                .particles()
                .unwrap()
                .systems
                .iter()
                .all(|system| {
                    system.blend == ParticleBlend::Additive && system.center[2] < -18.0
                }),
            "resting on the ledge leaves only the flag effect"
        );
        assert_eq!(animator.current_state, "Locomotion");
        let rot_behavior::RuntimeParamValue::Float(speed) = animator.params["speed"] else {
            unreachable!("Canopy locomotion speed is a Float");
        };
        assert!(speed.abs() < 1e-6, "resting speed {speed}");
        assert_eq!(
            animator.params["grounded"],
            rot_behavior::RuntimeParamValue::Bool(true)
        );
        assert!(!game
            .draw_frame()
            .hierarchy()
            .unwrap()
            .skin_matrices()
            .is_empty());
        let ui = game.draw_frame().ui().unwrap();
        assert_eq!(
            ui.overrides["hud-coins-ui_text"].text.as_deref(),
            Some("Coins: 4 / 10")
        );
        assert_eq!(
            ui.overrides["hud-hearts-fill-ui_image"].fill,
            Some(2.0 / 3.0)
        );
        assert!(ui
            .plan
            .layers
            .iter()
            .flat_map(|layer| &layer.rows)
            .flat_map(|row| &row.elements)
            .any(|element| matches!(element,
                rot_scene::game_ui::UiElement::Image { value, .. }
                    if value.texture.as_deref() == Some("hud-hearts"))));
        let scene = game.updated_component_scene().unwrap();
        assert!(scene
            .objects
            .iter()
            .all(|object| !object.tags.iter().any(|tag| tag == "coin-burst")));
        let remaining_coins = scene
            .objects
            .iter()
            .filter(|object| object.id.starts_with("coin-"));
        assert_eq!(route_coins - remaining_coins.clone().count(), 4);
        assert!(remaining_coins.clone().all(|object| object.enabled));
        assert_eq!(
            scene
                .objects
                .iter()
                .filter(
                    |object| object.parent.as_deref() == Some("bonus-coin-anchor")
                        && object.enabled
                )
                .count(),
            1
        );
        assert!(sounded);
    }

    #[test]
    fn canopy_title_continues_to_saved_course_and_restores_jump() {
        use rot_scene::game_ui::UiInput;
        use rot_scene::input::{BindingCommand, CaptureTarget};
        use serde_json::json;
        use std::{fs, path::Path};

        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rot-platformer");
        let physics = canopy_physics(&example);
        let mut title =
            ComponentScene::read_project_scene(&example.join("title.scene.json")).unwrap();
        let script = |id: &str, path: &str| ScriptFile {
            asset_id: id.into(),
            path: path.into(),
            text: fs::read_to_string(example.join(path)).unwrap(),
        };
        title
            .bake_script_assets(
                [("menus-lua".into(), script("menus-lua", "Assets/menus.lua"))].into(),
            )
            .unwrap();
        title.script_modules.insert(
            "Assets/Scripts/progress.lua".into(),
            script("platformer-progress-lua", "Assets/Scripts/progress.lua"),
        );

        let mut keys = KeyEventAccumulator::new(title.actions.clone()).unwrap();
        keys.binding_command(BindingCommand::Capture(CaptureTarget {
            action: "jump".into(),
            slot: 1,
        }));
        keys.key_event(InputKey::J, true);
        let captured = keys.take_devices().binding_change.unwrap();
        let saved_jump = captured.bindings.saved_override("jump").unwrap();

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let store = SaveStore::for_game(&root.join("data"), "Canopy Crossing").unwrap();
        let save = json!({
            "highest_unlocked": 3,
            "rot.settings": {"bindings": {"jump": saved_jump}},
        });
        store
            .write("default", &Default::default(), save.as_object().unwrap())
            .unwrap();

        // The title and menu coroutine are the checked-in sample. The course
        // package needs only its real identity and compatible Jump definition.
        let course_dir = root.join("scenes/1");
        fs::create_dir_all(&course_dir).unwrap();
        let mut course =
            ComponentScene::from_legacy(&Session::new(Scene::empty("amber-summit")).unwrap())
                .unwrap();
        course
            .actions
            .insert("jump".into(), title.actions["jump"].clone());
        course.save_new(course_dir.join("scene.json")).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        fs::write(
            course_dir.join("app.json"),
            serde_json::to_vec(&json!({
                "format": "rot-application", "version": 5, "title": "Amber Summit",
                "scene": "scene.json", "meshes": {}, "texture_roles": {},
                "tick_nanos": dt.as_nanos() as u64, "physics": &physics
            }))
            .unwrap(),
        )
        .unwrap();
        let catalog = SceneCatalog::new(vec![
            BuildScene {
                scene_id: "canopy-title".into(),
                file: "title.scene.json".into(),
                manifest: "app.json".into(),
            },
            BuildScene {
                scene_id: "amber-summit".into(),
                file: "level-3.scene.json".into(),
                manifest: "scenes/1/app.json".into(),
            },
        ])
        .unwrap();
        let mut app = PlayerApp::from_component_scene(
            "Canopy Crossing".into(),
            Box::new(title),
            MeshMap::new(),
            TextureMap::new(),
            dt,
        )
        .unwrap();
        app.set_physics_settings(physics.clone());
        app.set_catalog(ResourceRoot::new(&root).unwrap(), catalog);
        app.set_save_store(store);
        let mut run = rot_app::Runtime::new(app, dt).unwrap();
        run.reset().unwrap();
        assert_eq!(
            run.app().content().draw_frame().ui().unwrap().overrides["title-play-label-ui_text"]
                .text
                .as_deref(),
            Some("Continue")
        );
        let jump = |app: &PlayerApp| {
            app.action_keys
                .effective_bindings()
                .sources("jump")
                .unwrap()[0]
                .id()
        };
        assert_eq!(jump(run.app()), "key:j");
        run.app_mut()
            .dispatch_game_ui(UiInput::Click("title-play".into()), Default::default())
            .unwrap();
        run.step().unwrap();
        assert_eq!(run.app().scene_id(), "amber-summit");
        assert_eq!(run.app().physics_settings, physics);
        assert_eq!(jump(run.app()), "key:j");
    }

    #[test]
    fn native_start_keeps_source_until_ready_and_presents_target_tick_zero() {
        let temp = tempfile::tempdir().unwrap();
        let root = ResourceRoot::new(temp.path()).unwrap();
        let target_dir = temp.path().join(STARTUP_TARGET_DIRECTORY);
        std::fs::create_dir(&target_dir).unwrap();
        let session = |id| Session::new(Scene::empty(id)).unwrap();
        let mut title = ComponentScene::from_legacy(&session("title")).unwrap();
        title.actions.insert(
            "start".into(),
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: ActionKind::Button {
                    keys: vec![InputKey::Enter],
                    mouse_buttons: vec![],
                    gamepad_buttons: vec![],
                },
            },
        );
        let mut target = ComponentScene::from_legacy(&session("target")).unwrap();
        target.actions = title.actions.clone();
        target.save_new(target_dir.join("scene.json")).unwrap();
        std::fs::write(
            target_dir.join("app.json"),
            serde_json::to_vec(&serde_json::json!({
                "format":"rot-application", "version":5, "title":"target", "scene":"scene.json",
                "meshes":{}, "textures":{}, "texture_roles":{},
                "tick_nanos":rot_behavior::DEFAULT_FIXED_TICK.as_nanos() as u64,
            }))
            .unwrap(),
        )
        .unwrap();
        let route = StartupTransition::new("title".into(), "start".into(), "target".into());
        std::fs::write(
            temp.path().join(STARTUP_TRANSITION_NAME),
            serde_json::to_vec(&route).unwrap(),
        )
        .unwrap();

        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let mut app = PlayerApp::from_component_scene(
            "Title".into(),
            Box::new(title),
            MeshMap::new(),
            TextureMap::new(),
            dt,
        )
        .unwrap();
        app.set_start_transition(root, route);
        app.prepare_start_on_worker();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        runtime.set_running(true);
        runtime
            .app_mut()
            .action_input(true, &[(InputKey::Enter, true)])
            .unwrap();
        runtime.advance(dt).unwrap();
        assert!(runtime.app().start_transition_pending());
        assert_eq!(runtime.app().content().scene().id, "title");
        assert_eq!(runtime.app().runtime_tick(), Some(0));

        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while runtime.app().start_transition_pending() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
            runtime.advance(dt * 4).unwrap();
        }
        assert_eq!(runtime.app().content().scene().id, "target");
        assert_eq!(runtime.app().runtime_tick(), Some(0));
        assert!(runtime.app().physical_input_owned);
        runtime
            .app_mut()
            .action_input(true, &[(InputKey::Enter, false)])
            .unwrap();
        runtime.advance(dt).unwrap();
        assert_eq!(runtime.app().runtime_tick(), Some(1));
        assert!(
            matches!(runtime.app().input_observation().unwrap().1.0["start"],
            ActionValue::Button(state) if state == Default::default())
        );
    }

    #[test]
    fn player_steps_dynamic_rigid_body_under_gravity() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("phys")).unwrap()).unwrap();
        scene.objects.push(rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "crate".into(),
            name: "Crate".into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform {
                translation: [0.0, 5.0, 0.0],
                ..Default::default()
            },
            components: vec![
                rot_scene::component_scene::ComponentInstance {
                    id: "crate-mesh".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::MeshRenderer {
                        geometry: rot_scene::component_scene::Geometry::Cube,
                        tint: [1.0; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                rot_scene::component_scene::ComponentInstance {
                    id: "crate-col".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::Collider {
                        role: rot_scene::ColliderRole::Blocker,
                        offset: [0.0; 3],
                        shape: rot_scene::ColliderShape::Box {
                            half_extents: [0.5; 3],
                        },
                        friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                        bounciness: 0.0,
                        one_way: None,
                        material: None,
                    },
                },
                rot_scene::component_scene::ComponentInstance {
                    id: "crate-rb".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::RigidBody {
                        body_type: rot_scene::RigidBodyType::Dynamic,
                        mass: 1.0,
                        linear_damping: 0.0,
                        angular_damping: 0.05,
                        gravity_scale: 1.0,
                        lock_translation: [false; 3],
                        lock_rotation: [false; 3],
                        ccd: false,
                        wind: 0.0,
                    },
                },
            ],
        });
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "Physics".into(),
            Box::new(scene),
            MeshMap::new(),
            TextureMap::new(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        runtime.set_running(true);
        for _ in 0..30 {
            runtime.advance(dt).unwrap();
        }
        assert_eq!(runtime.app().runtime_tick(), Some(30));
        let y = runtime
            .app()
            .runtime
            .as_ref()
            .unwrap()
            .object_translation("crate")
            .unwrap()[1];
        assert!(
            y < 4.0,
            "expected rigid body to fall below y=4.0 after 30 ticks, got y={y}"
        );
    }

    #[test]
    fn player_steps_joint_and_character_controller_scene() {
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("joint-cc")).unwrap()).unwrap();
        scene.objects.push(rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "floor".into(),
            name: "Floor".into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform {
                translation: [0.0, -0.5, 0.0],
                ..Default::default()
            },
            components: vec![rot_scene::component_scene::ComponentInstance {
                id: "floor-col".into(),
                enabled: true,
                kind: rot_scene::component_scene::Component::Collider {
                    role: rot_scene::ColliderRole::Blocker,
                    offset: [0.0; 3],
                    shape: rot_scene::ColliderShape::Box {
                        half_extents: [10.0, 0.5, 10.0],
                    },
                    friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            }],
        });
        scene.objects.push(rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "anchored".into(),
            name: "Anchored".into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform {
                translation: [3.0, 4.0, 0.0],
                ..Default::default()
            },
            components: vec![
                rot_scene::component_scene::ComponentInstance {
                    id: "anchored-col".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::Collider {
                        role: rot_scene::ColliderRole::Blocker,
                        offset: [0.0; 3],
                        shape: rot_scene::ColliderShape::Box {
                            half_extents: [0.5; 3],
                        },
                        friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                        bounciness: 0.0,
                        one_way: None,
                        material: None,
                    },
                },
                rot_scene::component_scene::ComponentInstance {
                    id: "anchored-rb".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::RigidBody {
                        body_type: rot_scene::RigidBodyType::Dynamic,
                        mass: 1.0,
                        linear_damping: 0.0,
                        angular_damping: 0.05,
                        gravity_scale: 1.0,
                        lock_translation: [false; 3],
                        lock_rotation: [false; 3],
                        ccd: false,
                        wind: 0.0,
                    },
                },
                rot_scene::component_scene::ComponentInstance {
                    id: "anchored-joint".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::Joint {
                        kind: rot_scene::component_scene::JointKind::Fixed,
                        connected_body: None,
                        anchor: [0.0; 3],
                        connected_anchor: [3.0, 4.0, 0.0],
                        axis: [0.0, 1.0, 0.0],
                        limits: None,
                        rest_length: 1.0,
                        stiffness: 100.0,
                        damping: 5.0,
                        collide_connected: false,
                        motor: None,
                        break_force: None,
                        break_torque: None,
                    },
                },
            ],
        });
        scene.script_files.insert(
            "move-cc".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "move-cc".into(),
                path: "Scripts/move_cc.lua".into(),
                text: r#"return {
    on_update = function(o, props, dt, host)
        host.self:component("CharacterController"):move({3.0, -1.0, 0.0})
    end,
}"#
                .into(),
            },
        );
        scene.objects.push(rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "walker".into(),
            name: "Walker".into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform::default(),
            components: vec![
                rot_scene::component_scene::ComponentInstance {
                    id: "walker-cc".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::CharacterController {
                        radius: 0.4,
                        height: 1.8,
                        offset: [0.0, 0.9, 0.0],
                        slope_limit_degrees: 45.0,
                        step_height: 0.3,
                        skin_width: 0.02,
                        snap_to_ground: 0.1,
                    },
                },
                rot_scene::component_scene::ComponentInstance {
                    id: "walker-script".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::Script {
                        binding: rot_scene::BehaviorBinding {
                            target: rot_scene::BindingTarget::Object("walker".into()),
                            source_id: "move-cc".into(),
                            enabled: true,
                            properties: std::collections::BTreeMap::new(),
                            state_defaults: std::collections::BTreeMap::new(),
                            commands: std::collections::BTreeMap::new(),
                        },
                        source_kind: None,
                        movement: rot_scene::component_scene::ScriptMovement::Ordinary,
                    },
                },
            ],
        });
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "JointAndCC".into(),
            Box::new(scene),
            MeshMap::new(),
            TextureMap::new(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        runtime.set_running(true);
        for _ in 0..30 {
            runtime.advance(dt).unwrap();
        }
        assert_eq!(runtime.app().runtime_tick(), Some(30));
        let anchored_y = runtime
            .app()
            .runtime
            .as_ref()
            .unwrap()
            .object_translation("anchored")
            .unwrap()[1];
        assert!((anchored_y - 4.0).abs() < 0.05);
        let walker_x = runtime
            .app()
            .runtime
            .as_ref()
            .unwrap()
            .object_translation("walker")
            .unwrap()[0];
        assert!(
            walker_x > 1.0,
            "expected walker to advance +X, got {walker_x}"
        );
    }

    #[test]
    fn player_evaluates_skinned_mesh_across_runtime_ticks() {
        let mut scene = rot_scene::component_scene::ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::empty("skinned-player")).unwrap(),
        )
        .unwrap();
        scene.script_files.insert(
            "move-bone".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "move-bone".into(),
                path: "Scripts/move_bone.lua".into(),
                text: r#"return {
    on_update = function(transform, props, dt, host)
        transform.translation[1] = transform.translation[1] + 2.0 * dt
    end,
}"#
                .into(),
            },
        );
        scene.objects.push(rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "bone".into(),
            name: "Bone".into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform::default(),
            components: vec![rot_scene::component_scene::ComponentInstance {
                id: "bone-script".into(),
                enabled: true,
                kind: rot_scene::component_scene::Component::Script {
                    binding: rot_scene::BehaviorBinding {
                        target: rot_scene::BindingTarget::Object("bone".into()),
                        source_id: "move-bone".into(),
                        enabled: true,
                        properties: std::collections::BTreeMap::new(),
                        state_defaults: std::collections::BTreeMap::new(),
                        commands: std::collections::BTreeMap::new(),
                    },
                    source_kind: None,
                    movement: rot_scene::component_scene::ScriptMovement::Ordinary,
                },
            }],
        });
        scene.objects.push(rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "body".into(),
            name: "Body".into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform::default(),
            components: vec![
                rot_scene::component_scene::ComponentInstance {
                    id: "body-mesh".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::MeshRenderer {
                        geometry: rot_scene::component_scene::Geometry::Cube,
                        tint: [1.0; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                rot_scene::component_scene::ComponentInstance {
                    id: "body-skin".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::Skin {
                        joints: vec!["bone".into()],
                        inverse_bind_matrices: vec![[
                            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0,
                            0.0, 1.0,
                        ]],
                    },
                },
            ],
        });
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        let app = PlayerApp::from_component_scene(
            "SkinnedPlayer".into(),
            Box::new(scene),
            MeshMap::new(),
            TextureMap::new(),
            dt,
        )
        .unwrap();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        runtime.set_running(true);
        for _ in 0..30 {
            runtime.advance(dt).unwrap();
        }
        let draw_frame = runtime.app().runtime.as_ref().unwrap().draw_frame();
        let skin_mats = draw_frame.hierarchy().unwrap().skin_matrices();
        assert_eq!(skin_mats.len(), 1);
        assert!(
            skin_mats[0].w_axis.x > 0.5,
            "expected Skin matrix translation to advance with animated bone, got {:?}",
            skin_mats[0].w_axis
        );
    }

    #[test]
    fn player_executes_lua_triggered_animator_state_machine_crossfade() {
        let mut scene = rot_scene::component_scene::ComponentScene::from_legacy(
            &rot_scene::Session::new(rot_scene::Scene::empty("sm-player")).unwrap(),
        )
        .unwrap();
        scene.script_files.insert(
            "anim-ctrl".into(),
            rot_scene::component_scene::ScriptFile {
                asset_id: "anim-ctrl".into(),
                path: "Scripts/anim_ctrl.lua".into(),
                text: r#"local triggered = false
return {
    on_update = function(_transform, _props, _dt, host)
        if not triggered then
            local anim = host.self:component("Animator")
            assert(anim ~= nil and anim.state == "Idle")
            anim:set_trigger("go")
            triggered = true
        end
    end,
}"#
                .into(),
            },
        );
        scene.objects.push(rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "rig".into(),
            name: "Rig".into(),
            enabled: true,
            parent: None,
            transform: rot_scene::Transform::default(),
            components: vec![
                rot_scene::component_scene::ComponentInstance {
                    id: "rig-anim".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::Animator {
                        binding: rot_scene::AnimationBinding {
                            clip: "clip_idle".into(),
                            looping: true,
                            targets: std::collections::BTreeMap::from([(
                                "Rig/Bone".into(),
                                "bone".into(),
                            )]),
                        },
                        start_playback: rot_scene::component_scene::AnimatorStart::OnPlay {},
                        playback_speed: 1.0,
                        state_machine: Some(rot_scene::AnimatorStateMachine {
                            groups: Vec::new(),
                            entry_state: "Idle".into(),
                            layers: Vec::new(),
                            parameters: std::collections::BTreeMap::from([(
                                "go".into(),
                                rot_scene::AnimatorParam::Trigger {},
                            )]),
                            states: vec![
                                rot_scene::AnimatorState {
                                    name: "Idle".into(),
                                    clip: "clip_idle".into(),
                                    blend: None,
                                    events: Vec::new(),
                                    looping: true,
                                    speed: 1.0,
                                    position: None,
                                },
                                rot_scene::AnimatorState {
                                    name: "Run".into(),
                                    clip: "clip_run".into(),
                                    blend: None,
                                    events: Vec::new(),
                                    looping: true,
                                    speed: 1.0,
                                    position: None,
                                },
                            ],
                            transitions: vec![rot_scene::AnimatorTransition {
                                from: Some("Idle".into()),
                                to: "Run".into(),
                                duration: 0.25,
                                has_exit_time: false,
                                exit_time: 1.0,
                                conditions: vec![rot_scene::AnimatorCondition::Triggered {
                                    parameter: "go".into(),
                                }],
                            }],
                        }),
                        root_motion: None,
                    },
                },
                rot_scene::component_scene::ComponentInstance {
                    id: "rig-script".into(),
                    enabled: true,
                    kind: rot_scene::component_scene::Component::Script {
                        binding: rot_scene::BehaviorBinding {
                            target: rot_scene::BindingTarget::Object("rig".into()),
                            source_id: "anim-ctrl".into(),
                            enabled: true,
                            properties: std::collections::BTreeMap::new(),
                            state_defaults: std::collections::BTreeMap::new(),
                            commands: std::collections::BTreeMap::new(),
                        },
                        source_kind: None,
                        movement: rot_scene::component_scene::ScriptMovement::Ordinary,
                    },
                },
            ],
        });
        scene.objects.push(rot_scene::component_scene::ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "bone".into(),
            name: "Bone".into(),
            enabled: true,
            parent: Some("rig".into()),
            transform: rot_scene::Transform::default(),
            components: vec![],
        });
        let hierarchy = scene.validate().unwrap();
        assert_eq!(
            scene.active_animation_clip_ids(&hierarchy),
            std::collections::BTreeSet::from(["clip_idle", "clip_run"])
        );
        let raw_clips = std::collections::BTreeMap::from([
            (
                "clip_idle".to_owned(),
                Arc::new(
                    br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
                        {"node":"Rig/Bone","property":"translation","interpolation":"step","times":[0.0],"values":[[0.0,0.0,0.0]]}]}"#
                        .to_vec(),
                ),
            ),
            (
                "clip_run".to_owned(),
                Arc::new(
                    br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
                        {"node":"Rig/Bone","property":"translation","interpolation":"step","times":[0.0],"values":[[4.0,0.0,0.0]]}]}"#
                        .to_vec(),
                ),
            ),
        ]);
        let clips = rot_behavior::decode_clips(&raw_clips).unwrap();

        let dt = std::time::Duration::from_millis(125);
        let mut app = PlayerApp::from_component_scene(
            "StateMachinePlayer".into(),
            Box::new(scene),
            MeshMap::new(),
            TextureMap::new(),
            dt,
        )
        .unwrap();
        app.set_clips(clips);
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        runtime.set_running(true);
        // Tick 1: Lua sets trigger -> transition begins (elapsed=0, x=0).
        runtime.advance(dt).unwrap();
        // Tick 2: midpoint crossfade (elapsed=0.125/0.25 -> alpha=0.5 -> x=2.0).
        runtime.advance(dt).unwrap();
        let mid_x = runtime
            .app()
            .runtime
            .as_ref()
            .unwrap()
            .object_translation("bone")
            .unwrap()[0];
        assert!(
            (mid_x - 2.0).abs() < 1e-4,
            "expected mid crossfade x=2.0, got {mid_x}"
        );
        // Tick 3: blend completes (x=4.0).
        runtime.advance(dt).unwrap();
        let end_x = runtime
            .app()
            .runtime
            .as_ref()
            .unwrap()
            .object_translation("bone")
            .unwrap()[0];
        assert!(
            (end_x - 4.0).abs() < 1e-4,
            "expected final Run pose x=4.0, got {end_x}"
        );
    }

    /// P5B-129: the same scene load as
    /// `localization_survives_a_scene_load_and_a_later_reset`, prepared on the
    /// start-transition worker as the shipped player prepares it. The test
    /// waits for the worker's result, then hands it back to the next tick, so
    /// no wall clock decides the outcome.
    #[test]
    fn localization_survives_a_scene_load_prepared_on_the_worker() {
        use serde_json::json;
        use std::fs;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let menu = localization_menu(&root);
        let mut second = menu.clone();
        second.id = "localization-second".into();
        let second_dir = root.join("scenes/1");
        fs::create_dir_all(&second_dir).unwrap();
        second.save_new(second_dir.join("scene.json")).unwrap();
        let dt = rot_behavior::DEFAULT_FIXED_TICK;
        fs::write(
            second_dir.join("app.json"),
            serde_json::to_vec(&json!({
                "format": "rot-application", "version": 5, "title": "Second",
                "scene": "scene.json", "meshes": {}, "texture_roles": {},
                "tick_nanos": dt.as_nanos() as u64,
            }))
            .unwrap(),
        )
        .unwrap();
        let catalog = SceneCatalog::new(vec![
            BuildScene {
                scene_id: menu.id.clone(),
                file: "menu.scene.json".into(),
                manifest: "app.json".into(),
            },
            BuildScene {
                scene_id: "localization-second".into(),
                file: "second.scene.json".into(),
                manifest: "scenes/1/app.json".into(),
            },
        ])
        .unwrap();
        let mut app = PlayerApp::from_component_scene(
            "Menu".into(),
            Box::new(menu),
            MeshMap::new(),
            TextureMap::new(),
            dt,
        )
        .unwrap();
        app.set_catalog(ResourceRoot::new(&root).unwrap(), catalog);
        app.set_save_store(SaveStore::for_game(&root.join("data"), "Localization").unwrap());
        app.set_string_table(localization_strings());
        app.prepare_start_on_worker();
        let mut runtime = rot_app::Runtime::new(app, dt).unwrap();
        runtime.reset().unwrap();
        choose_french(&mut runtime, true);
        let french = ["Rot Yard", "Jouer", "Quitter", "Français"];
        assert_eq!(localization_shown(&runtime), french);

        runtime.app_mut().queued_load = Some("second.scene.json".into());
        runtime.step().unwrap();
        assert!(
            runtime.app().start_transition_pending(),
            "the load is prepared on the worker"
        );
        // Wait for the worker, then let the next tick take its result.
        let prepared = runtime
            .app_mut()
            .pending_start
            .take()
            .unwrap()
            .recv()
            .unwrap();
        let (send, receive) = mpsc::sync_channel(1);
        send.send(prepared).unwrap();
        runtime.app_mut().pending_start = Some(receive);
        runtime.step().unwrap();
        assert!(!runtime.app().start_transition_pending());
        assert_eq!(runtime.app().scene_id(), "localization-second");
        assert_eq!(localization_shown(&runtime), french);

        runtime.reset().unwrap();
        assert_eq!(runtime.app().scene_id(), "localization-second");
        assert_eq!(localization_shown(&runtime), french);
    }
}

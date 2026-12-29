//! Read-only authored-scene consumer. The generic editor owns editing and persistence.

use std::{collections::BTreeMap, path::Path, sync::mpsc, time::Duration};

use rot_app::audio::{Output as AudioOutput, OutputStatus};
use rot_app::creation::StartupTransition;
use rot_app::hud::{paint_hud, HudPresentationMode};
use rot_app::ResourceRoot;
use rot_app::{egui, Application, Content, MeshMap, Step, TextureMap};
use rot_behavior::{Diagnostic, Engine, Limits, Runtime};
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::hud::{resolve_hud, HudCache, ResolvedHud};
use rot_scene::input::{
    ActionFrame, ActionMap, ActionValue, InputKey, KeyEventAccumulator, PhysicalInput,
};
use rot_scene::{Authoring, ComponentDrawPlan, PropertyValue, Session};
mod commands;
mod hud_controls;
use commands::CommandUi;
pub use commands::{dispatch_command, CommandRequest};
use hud_controls::HudControls;

pub const DEMO: &[u8] = include_bytes!("../resources/generic.scene.json");
pub const FIXED_DT: Duration = Duration::from_millis(100);
/// Old snapshots keep the original viewer quantum. Current authored content
/// shares the editor/export duration instead of a sample-specific default.
pub fn session_tick_duration(session: &Session) -> Duration {
    if session.loaded_format_version() >= 11 {
        rot_behavior::DEFAULT_FIXED_TICK
    } else {
        FIXED_DT
    }
}

pub enum LoadedScene {
    Legacy(Box<Session>),
    Component(Box<ComponentScene>),
}

/// No lock, registry, cache or authored-file writes on this resource path.
pub fn read_session(path: &Path) -> Result<Session, String> {
    let bytes = rot_assets::read_regular_file(path, rot_scene::MAX_FILE_BYTES as usize)
        .map_err(|e| format!("Scene resource {}: {e}", path.display()))?;
    Session::from_snapshot_bytes(&bytes)
        .map_err(|e| format!("Scene resource {}: {e}", path.display()))
}

/// No lock, registry, cache or authored-file writes on this resource path.
pub fn read_scene(path: &Path) -> Result<LoadedScene, String> {
    let bytes = rot_assets::read_regular_file(path, 64 * 1024 * 1024)
        .map_err(|e| format!("Scene resource {}: {e}", path.display()))?;
    match Session::from_snapshot_bytes(&bytes) {
        Ok(session) => Ok(LoadedScene::Legacy(Box::new(session))),
        Err(rot_scene::SceneError::UnsupportedVersion(version))
            if version == u64::from(rot_scene::component_scene::FORMAT_VERSION) =>
        {
            Ok(LoadedScene::Component(Box::new(
                ComponentScene::read_json(bytes.as_slice())
                    .map_err(|e| format!("Scene resource {}: {e}", path.display()))?,
            )))
        }
        Err(error) => Err(format!("Scene resource {}: {error}", path.display())),
    }
}

enum SceneSource {
    Legacy(Box<Session>),
    Component(Box<ComponentScene>),
}

impl SceneSource {
    fn actions(&self) -> &ActionMap {
        match self {
            Self::Legacy(session) => &session.authoring().actions,
            Self::Component(scene) => &scene.actions,
        }
    }

    fn hud(&self) -> &rot_scene::hud::Hud {
        match self {
            Self::Legacy(session) => &session.authoring().hud,
            Self::Component(scene) => &scene.hud,
        }
    }

    fn scene_id(&self) -> &str {
        match self {
            Self::Legacy(session) => &session.scene().id,
            Self::Component(scene) => &scene.id,
        }
    }

    fn authored_revision(&self) -> u64 {
        match self {
            Self::Legacy(session) => session.scene().revision,
            Self::Component(_) => 0,
        }
    }

    fn first_object_id(&self) -> Option<String> {
        match self {
            Self::Legacy(session) => session.scene().objects.first().map(|o| o.id.clone()),
            Self::Component(scene) => scene.objects.first().map(|o| o.id.clone()),
        }
    }

    fn has_object(&self, id: &str) -> bool {
        match self {
            Self::Legacy(session) => session.scene().objects.iter().any(|o| o.id == id),
            Self::Component(scene) => scene.objects.iter().any(|o| o.id == id),
        }
    }

    fn authoring_snapshot(&self) -> Result<Authoring, String> {
        match self {
            Self::Legacy(session) => Ok(session.authoring().clone()),
            Self::Component(scene) => {
                let hierarchy =
                    ObjectHierarchy::build(&scene.objects).map_err(|e| e.to_string())?;
                Ok(scene.authoring_snapshot(&hierarchy))
            }
        }
    }

    fn is_static_component(&self) -> bool {
        let Self::Component(scene) = self else {
            return false;
        };
        let Ok(hierarchy) = ObjectHierarchy::build(&scene.objects) else {
            return false;
        };
        let has_script = scene
            .objects
            .iter()
            .enumerate()
            .filter(|(index, _)| hierarchy.effectively_enabled[*index])
            .any(|(_, object)| {
                object.components.iter().any(|component| {
                    component.enabled && matches!(component.kind, Component::Script { .. })
                })
            });
        let has_animation = !scene.active_animation_clip_ids(&hierarchy).is_empty();
        !has_script && !has_animation
    }

    fn authored_scene_json(&self) -> Result<serde_json::Value, String> {
        match self {
            Self::Legacy(session) => {
                serde_json::to_value(session.scene()).map_err(|e| e.to_string())
            }
            Self::Component(scene) => serde_json::to_value(scene).map_err(|e| e.to_string()),
        }
    }
}

struct StartTarget {
    scene: Box<ComponentScene>,
    content: Content,
    sounds: rot_app::audio::Sounds,
    clips: rot_behavior::Clips,
    title: String,
}

impl StartTarget {
    fn load(root: &ResourceRoot, route: &StartupTransition, dt: Duration) -> Result<Self, String> {
        let (resources, manifest, runtime_scene) = route.load_destination(root)?;
        if manifest.tick_duration() != dt {
            return Err("Start Transition scenes require the same fixed tick duration.".into());
        }
        let meshes = manifest.load_meshes(&resources)?;
        let textures = manifest.load_textures(&resources)?;
        let sounds = manifest.load_sounds(&resources)?;
        let clips = manifest
            .load_clips(&resources, &Default::default())?
            .clips();
        let scene = runtime_scene.into_scene();
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default())
            .map_err(|e| e.to_string())?;
        let content = Content::from_component_frame(frame, meshes, textures)?;
        Ok(Self {
            scene,
            content,
            sounds,
            clips,
            title: manifest.title,
        })
    }
}

pub struct GenericMotionLab {
    source: SceneSource,
    content: Content,
    fixed_dt: Duration,
    engine: Option<Engine>,
    runtime: Option<Runtime>,
    speed_override: Option<f64>,
    needs_reset: bool,
    diagnostic: Option<Diagnostic>,
    selected: Option<String>,
    creation_title: Option<String>,
    action_keys: KeyEventAccumulator,
    physical_input_owned: bool,
    pending_input: Option<ActionFrame>,
    last_input: Option<(u64, ActionFrame, &'static str)>,
    run_epoch: u64,
    command_ui: CommandUi,
    command_receipt: Option<rot_behavior::CommandReceipt>,
    hud_cache: HudCache,
    hud_controls: HudControls,
    sounds: rot_app::audio::Sounds,
    audio: AudioOutput,
    clips: rot_behavior::Clips,
    start_transition: Option<(ResourceRoot, StartupTransition)>,
    asynchronous_start: bool,
    pending_start: Option<mpsc::Receiver<Result<StartTarget, String>>>,
    host_tick_origin: u64,
    scene_switched: bool,
    scene_switch_pending_presentation: bool,
}

impl GenericMotionLab {
    /// Load complete authored data, including unfinished sources and history, without running it.
    /// Engine is created lazily by Reset on this application's owning thread.
    pub fn new(session: Session, meshes: MeshMap, fixed_dt: Duration) -> Result<Self, String> {
        Self::with_textures(session, meshes, TextureMap::new(), fixed_dt)
    }

    pub fn with_textures(
        session: Session,
        meshes: MeshMap,
        textures: TextureMap,
        fixed_dt: Duration,
    ) -> Result<Self, String> {
        let content = Content::with_textures(session.scene().clone(), meshes, textures)?;
        Self::with_content(SceneSource::Legacy(Box::new(session)), content, fixed_dt)
    }

    pub fn session(&self) -> &Session {
        match &self.source {
            SceneSource::Legacy(session) => session,
            SceneSource::Component(_) => panic!("component scenes do not own a legacy Session"),
        }
    }

    pub fn from_component_scene(
        scene: Box<ComponentScene>,
        meshes: MeshMap,
        textures: TextureMap,
        fixed_dt: Duration,
    ) -> Result<Self, String> {
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default())
            .map_err(|e| e.to_string())?;
        let content = Content::from_component_frame(frame, meshes, textures)?;
        Self::with_content(SceneSource::Component(scene), content, fixed_dt)
    }

    fn with_content(
        source: SceneSource,
        content: Content,
        fixed_dt: Duration,
    ) -> Result<Self, String> {
        if !(Duration::from_millis(1)..=Duration::from_secs(1)).contains(&fixed_dt) {
            return Err("Motion comparison tick duration must be 1 ms..=1 s".into());
        }
        let selected = source.first_object_id();
        let action_keys =
            KeyEventAccumulator::new(source.actions().clone()).map_err(|e| e.to_string())?;
        Ok(Self {
            source,
            content,
            fixed_dt,
            engine: None,
            runtime: None,
            speed_override: None,
            needs_reset: true,
            diagnostic: None,
            selected,
            creation_title: None,
            action_keys,
            physical_input_owned: false,
            pending_input: None,
            last_input: None,
            run_epoch: 0,
            command_ui: CommandUi::default(),
            command_receipt: None,
            hud_cache: HudCache::default(),
            hud_controls: HudControls::default(),
            sounds: BTreeMap::new(),
            audio: AudioOutput::default(),
            clips: rot_behavior::Clips::new(),
            start_transition: None,
            asynchronous_start: false,
            pending_start: None,
            host_tick_origin: 0,
            scene_switched: false,
            scene_switch_pending_presentation: false,
        })
    }

    pub fn set_start_transition(&mut self, root: ResourceRoot, route: StartupTransition) {
        self.start_transition = Some((root, route));
    }

    pub fn has_start_transition(&self) -> bool {
        self.start_transition.is_some()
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

    pub fn is_static_component(&self) -> bool {
        self.runtime.as_ref().map_or_else(
            || self.source.is_static_component(),
            Runtime::is_static_component,
        )
    }

    pub fn authored_actions(&self) -> &ActionMap {
        self.source.actions()
    }

    pub fn authored_hud(&self) -> &rot_scene::hud::Hud {
        self.source.hud()
    }

    pub fn scene_id(&self) -> &str {
        self.source.scene_id()
    }

    pub fn authored_revision(&self) -> u64 {
        self.source.authored_revision()
    }

    pub fn authored_scene_json(&self) -> Result<serde_json::Value, String> {
        self.source.authored_scene_json()
    }

    pub fn runtime_scene_json(&self) -> Result<serde_json::Value, String> {
        match &self.source {
            SceneSource::Component(scene) => {
                if let Some(updated) = self
                    .runtime
                    .as_ref()
                    .and_then(Runtime::updated_component_scene)
                {
                    serde_json::to_value(updated).map_err(|e| e.to_string())
                } else {
                    serde_json::to_value(scene).map_err(|e| e.to_string())
                }
            }
            SceneSource::Legacy(_) => {
                serde_json::to_value(self.content.scene()).map_err(|e| e.to_string())
            }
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
        format!("Start Transition failed. {reason} Restore the destination package and Reset.")
    }

    fn start_transition(&mut self, host_tick: u64) -> Result<(), String> {
        let (root, route) = self
            .start_transition
            .as_ref()
            .expect("transition press matched");
        if !self.asynchronous_start {
            let target =
                StartTarget::load(root, route, self.fixed_dt).map_err(Self::start_error)?;
            return self
                .commit_start_transition(target, host_tick)
                .map_err(Self::start_error);
        }
        let (send, receive) = mpsc::sync_channel(1);
        let (root, route, dt) = (root.clone(), route.clone(), self.fixed_dt);
        std::thread::Builder::new()
            .name("rot-start-transition".into())
            .spawn(move || {
                let _ = send.send(StartTarget::load(&root, &route, dt));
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
        result
            .and_then(|target| self.commit_start_transition(target, host_tick))
            .map_err(Self::start_error)
    }

    fn commit_start_transition(
        &mut self,
        target: StartTarget,
        host_tick: u64,
    ) -> Result<(), String> {
        let next_epoch = self
            .run_epoch
            .checked_add(1)
            .ok_or("Runtime identity exhausted")?;
        let mut candidate = Self::with_content(
            SceneSource::Component(target.scene),
            target.content,
            self.fixed_dt,
        )?;
        candidate.set_sounds(target.sounds);
        candidate.set_clips(target.clips);
        candidate.reset()?;
        candidate.content.validate()?;
        candidate.physical_input_owned = self.physical_input_owned;
        let next_keys = KeyEventAccumulator::new(candidate.source.actions().clone())
            .expect("destination map validated");
        self.action_keys.switch_scene(next_keys);
        std::mem::swap(&mut candidate.action_keys, &mut self.action_keys);
        candidate.creation_title = Some(target.title);
        candidate.run_epoch = next_epoch;
        candidate.host_tick_origin = host_tick;
        candidate.scene_switched = true;
        candidate.scene_switch_pending_presentation = true;
        *self = candidate;
        Ok(())
    }

    pub fn diagnostic(&self) -> Option<&Diagnostic> {
        self.diagnostic.as_ref()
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
    /// Bounded terminal/headless observation. This resolves only the authored
    /// references and never creates a VM or serializes the full runtime state.
    /// Presentation identity is reported separately by the owning consumer.
    pub fn hud_snapshot(&self) -> ResolvedHud {
        if let Some(runtime) = &self.runtime {
            let authoring = runtime.authoring_snapshot();
            resolve_hud(&authoring.hud, authoring, |binding, field| {
                runtime.state().binding(binding)?.get(field)
            })
        } else if let Ok(authoring) = self.source.authoring_snapshot() {
            resolve_hud(&authoring.hud, &authoring, |binding, field| {
                authoring.bindings.get(binding)?.state_defaults.get(field)
            })
        } else {
            ResolvedHud::default()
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

    /// One explicit headless/programmatic frame. The caller must own paused
    /// stepping; this never claims native focus or leaves synthetic held state.
    fn supply_next_input(&mut self, frame: ActionFrame) -> Result<(), String> {
        if self.needs_reset || self.runtime_tick().is_none() {
            return Err("Reset before supplying input".into());
        }
        if self.physical_input_owned || self.pending_input.is_some() {
            return Err("Input control or a supplied frame already owns the next step".into());
        }
        let frame = frame
            .validate_against(self.source.actions())
            .map_err(|e| e.to_string())?
            .into_frame();
        self.action_keys.cancel();
        self.pending_input = Some(frame);
        Ok(())
    }
    /// Last successfully committed tick only, not current physical keyboard state.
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
        let actions = self.source.actions();
        if actions.is_empty() {
            return;
        }
        ui.heading("Controls");
        ui.label(if self.physical_input_owned {
            "Scene controls active · Esc to release"
        } else {
            "Run, then choose Control runtime"
        });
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
        if let Ok(authoring) = self.source.authoring_snapshot() {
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
        }
        ui.separator();
    }

    /// Present packaged content using its own identity over the same behavior/runtime path.
    pub fn set_creation_presentation(&mut self, title: String) {
        self.creation_title = Some(title);
        self.selected = None;
    }

    /// Application configuration only: never changes embedded properties, history or Save bytes.
    /// Applies to enabled bindings exposing a numeric `speed`; requires at least one match.
    pub fn set_speed_override(&mut self, speed: Option<f64>) -> Result<(), String> {
        if speed.is_some_and(|n| !n.is_finite()) {
            return Err("Runtime speed override must be finite".into());
        }
        if speed.is_some()
            && !self
                .source
                .authoring_snapshot()?
                .bindings
                .values()
                .any(|binding| {
                    binding.enabled
                        && matches!(
                            binding.properties.get("speed"),
                            Some(PropertyValue::Number(_))
                        )
                })
        {
            return Err("No enabled binding exposes a numeric speed property".into());
        }
        if self.speed_override != speed {
            self.speed_override = speed;
            self.needs_reset = true;
        }
        Ok(())
    }

    pub fn set_sounds(&mut self, sounds: rot_app::audio::Sounds) {
        self.sounds = sounds;
        self.audio.stop();
    }

    /// Accepted imported clip payloads; supplied to the engine before every Reset.
    pub fn set_clips(&mut self, clips: rot_behavior::Clips) {
        self.clips = clips;
        self.needs_reset = true;
    }

    pub fn audio_batch(&self) -> Option<&rot_behavior::AudioBatch> {
        self.runtime.as_ref()?.audio_batch()
    }

    /// Explicit caller reload; retained runtime remains visible but stale until successful Reset.
    /// The generic editor remains the authoring surface.
    pub fn replace_session(&mut self, session: Session) -> Result<(), String> {
        Content::with_textures(
            session.scene().clone(),
            self.content.meshes().clone(),
            self.content.textures().clone(),
        )?;
        let keys = KeyEventAccumulator::new(session.authoring().actions.clone())
            .map_err(|e| e.to_string())?;
        self.cancel_action_input();
        self.action_keys = keys;
        self.last_input = None;
        self.command_ui = CommandUi::default();
        self.command_receipt = None;
        self.hud_cache.clear();
        self.audio.stop();
        self.source = SceneSource::Legacy(Box::new(session));
        self.needs_reset = true;
        self.diagnostic = None;
        if !self
            .selected
            .as_deref()
            .is_some_and(|id| self.source.has_object(id))
        {
            self.selected = self.source.first_object_id();
        }
        Ok(())
    }

    fn report<T>(&mut self, result: Result<T, Diagnostic>) -> Result<T, String> {
        result.map_err(|error| {
            // Application's string boundary still retains every structured diagnostic field.
            let message = serde_json::to_string(&error).expect("diagnostic serializes");
            self.diagnostic = Some(error);
            message
        })
    }
}

/// Explicit supplied-frame execution with outer-clock authority. It never
/// pauses a playing application to make an otherwise invalid request succeed.
pub fn step_with_input(
    runtime: &mut rot_app::Runtime<GenericMotionLab>,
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

impl Application for GenericMotionLab {
    fn content(&self) -> &Content {
        &self.content
    }

    fn reset(&mut self) -> Result<(), String> {
        self.host_tick_origin = 0;
        self.scene_switch_pending_presentation = false;
        self.pending_start = None;
        self.audio.stop();
        self.cancel_action_input();
        self.cancel_hud_input();
        self.hud_controls.reset();
        self.needs_reset = true;
        self.last_input = None;
        self.command_ui = CommandUi::default();
        let next_epoch = self
            .run_epoch
            .checked_add(1)
            .ok_or("Runtime identity exhausted")?;
        let keys =
            KeyEventAccumulator::new(self.source.actions().clone()).map_err(|e| e.to_string())?;
        if self.engine.is_none() {
            let result = Engine::new(Limits {
                fixed_dt: self.fixed_dt.as_secs_f64(),
                ..Limits::default()
            });
            self.engine = Some(self.report(result)?);
        }
        let engine = self.engine.as_mut().expect("initialized engine");
        engine.set_clips(self.clips.clone());
        let result = match &self.source {
            SceneSource::Component(scene) => {
                if let Some(speed) = self.speed_override {
                    let mut overridden = (**scene).clone();
                    let mut matched = false;
                    for object in &mut overridden.objects {
                        for component in &mut object.components {
                            if let Component::Script { binding, .. } = &mut component.kind {
                                if component.enabled && binding.enabled {
                                    if let Some(PropertyValue::Number(value)) =
                                        binding.properties.get_mut("speed")
                                    {
                                        *value = speed;
                                        matched = true;
                                    }
                                }
                            }
                        }
                    }
                    if !matched {
                        return Err("No enabled binding exposes a numeric speed property; clear the runtime override".into());
                    }
                    engine.reset_component(&overridden, 0)
                } else {
                    engine.reset_component(scene, 0)
                }
            }
            SceneSource::Legacy(session) => {
                let mut authoring = session.authoring().clone();
                if let Some(speed) = self.speed_override {
                    let mut matched = false;
                    for binding in authoring.bindings.values_mut().filter(|b| b.enabled) {
                        if let Some(PropertyValue::Number(value)) =
                            binding.properties.get_mut("speed")
                        {
                            *value = speed;
                            matched = true;
                        }
                    }
                    if !matched {
                        return Err("No enabled binding exposes a numeric speed property; clear the runtime override".into());
                    }
                }
                engine.reset(session.scene(), &authoring)
            }
        };
        let candidate = self.report(result)?;
        // Engine validated transforms; meshes remain the same immutable Content resources.
        self.content.set_behavior_draw_frame(candidate.draw_frame());
        self.hud_cache.clear();
        self.runtime = Some(candidate);
        self.audio.reset(self.sounds.clone());
        self.audio.pause(true);
        self.run_epoch = next_epoch;
        self.command_receipt = None;
        self.action_keys = keys;
        self.needs_reset = false;
        self.diagnostic = None;
        Ok(())
    }

    fn take_scene_switch(&mut self) -> bool {
        std::mem::take(&mut self.scene_switch_pending_presentation)
    }

    fn playback_changed(&mut self, playing: bool) {
        self.audio.pause(!playing);
    }

    fn live_step_committed(&mut self) {
        if self.pending_start.is_some() {
            return;
        }
        if let Some(batch) = self.runtime.as_ref().and_then(Runtime::audio_batch) {
            self.audio.consume_spatial(
                batch.commit_revision,
                batch
                    .cues
                    .iter()
                    .map(|cue| (cue.asset_id.as_str(), cue.gain, cue.pan)),
            );
        }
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
    fn cancel_viewport_input(&mut self) {
        self.cancel_hud_input();
        self.cancel_action_input();
    }

    fn viewport_overlay(
        &mut self,
        painter: &egui::Painter,
        rect: egui::Rect,
    ) -> Result<(), String> {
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
            let authoring = self.source.authoring_snapshot()?;
            let resolved = self
                .hud_cache
                .prepare(&authoring.hud, &authoring, |binding, field| {
                    authoring.bindings.get(binding)?.state_defaults.get(field)
                });
            paint_hud(painter, rect, &authoring.hud, resolved, mode);
        }
        Ok(())
    }

    fn keyboard_actions(&self) -> Option<&ActionMap> {
        (!self.source.actions().is_empty()).then_some(self.source.actions())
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
    fn cancel_action_input(&mut self) {
        self.action_keys.cancel();
        self.physical_input_owned = false;
        self.pending_input = None;
    }
    fn tick(&mut self, step: Step) -> Result<(), String> {
        let supplied = self.pending_input.take();
        if self.needs_reset {
            return Err("Reset before running this authored snapshot or runtime override".into());
        }
        if step.dt != self.fixed_dt {
            return Err("Host Step.dt differs from Motion Lab's configured fixed tick".into());
        }
        if self.pending_start.is_some() {
            return self.poll_start_transition(step.tick);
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
        let mut input = supplied.unwrap_or_else(|| self.action_keys.take_snapshot().into_frame());
        if let Some(runtime) = &mut self.runtime {
            runtime.merge_hud_action(&mut input);
        }
        if self.start_transition.as_ref().is_some_and(|(_, route)| {
            matches!(input.0.get(&route.action_id), Some(ActionValue::Button(state)) if state.pressed)
        }) {
            return self.start_transition(step.tick);
        }
        let runtime = self.runtime.as_mut().ok_or("Reset before running")?;
        let result = self
            .engine
            .as_mut()
            .expect("Reset initialized engine")
            .step_with_input(runtime, &input);
        if result.is_err() {
            self.cancel_action_input();
            self.audio.stop();
            self.needs_reset = true;
        }
        self.report(result)?;
        self.last_input = Some((local_tick, input, origin));
        let runtime = self.runtime.as_ref().expect("active runtime");
        self.content.set_behavior_draw_frame(runtime.draw_frame());
        self.diagnostic = None;
        Ok(())
    }

    fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }
    fn select(&mut self, id: &str) {
        if self.creation_title.is_none() && self.source.has_object(id) {
            self.selected = Some(id.into());
        }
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
        if let Some(title) = &self.creation_title {
            ui.heading(title);
            if self.start_transition_pending() {
                ui.label("Preparing destination…");
            }
            self.action_help(ui);
            if let Some(error) = &self.diagnostic {
                ui.colored_label(ui.visuals().error_fg_color, error.to_string());
            }
            return Ok(());
        }
        self.action_help(ui);
        ui.heading(if self.source.actions().is_empty() {
            "Motion comparison"
        } else {
            "Runtime preview"
        });
        ui.label("Compare authored positions with fixed-step motion.");
        ui.small("Author sources, properties and history in the Rot Engine editor. This viewer reads a snapshot; reopen after saving changes.");
        ui.label(format!(
            "Fixed tick: {:.3} s · committed ticks: {}",
            self.fixed_dt.as_secs_f64(),
            self.runtime_tick().unwrap_or(0)
        ));
        if let Some(speed) = self.speed_override {
            ui.label(format!(
                "Runtime speed override: {speed} (authored values preserved)"
            ));
        }
        if self.needs_reset {
            ui.strong("Snapshot requires Reset before Run or Step.");
        }
        ui.separator();
        let SceneSource::Legacy(session) = &self.source else {
            return Ok(());
        };
        for authored in &session.scene().objects {
            if ui
                .selectable_label(
                    self.selected.as_deref() == Some(&authored.id),
                    authored.display_name(),
                )
                .clicked()
            {
                self.selected = Some(authored.id.clone());
            }
        }
        if let Some(object) = self
            .content
            .scene()
            .objects
            .iter()
            .find(|o| Some(&o.id) == self.selected.as_ref())
        {
            ui.separator();
            ui.strong(object.display_name());
            ui.label(format!(
                "Runtime position: {:.3?}",
                object.transform.translation
            ));
            ui.label(format!(
                "Runtime rotation (rad): {:.3?}",
                object.transform.rotation
            ));
            if let Some(authored) = session.scene().objects.iter().find(|o| o.id == object.id) {
                ui.label(format!(
                    "Authored position: {:.3?}",
                    authored.transform.translation
                ));
                let distance = object
                    .transform
                    .translation
                    .iter()
                    .zip(authored.transform.translation)
                    .map(|(runtime, authored)| f64::from(*runtime - authored).powi(2))
                    .sum::<f64>()
                    .sqrt();
                ui.label(format!("Displacement from authored: {distance:.3}"));
            }
        }
        if let Some(error) = &self.diagnostic {
            ui.colored_label(ui.visuals().error_fg_color, error.to_string());
            ui.small(format!(
                "source={} hash={} binding={} object={} phase={:?}",
                error.source_id.as_deref().unwrap_or("—"),
                error.source_hash.as_deref().unwrap_or("—"),
                error.binding_id.as_deref().unwrap_or("—"),
                error.object_id.as_deref().unwrap_or("—"),
                error.phase
            ));
            ui.label("Repair in the generic editor, save and reopen this viewer. Last committed motion remains visible.");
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
    use super::*;
    use rot_app::creation::{STARTUP_TARGET_DIRECTORY, STARTUP_TRANSITION_NAME};
    use rot_scene::component_scene::ComponentScene;
    use rot_scene::input::ActionDefinition;
    use rot_scene::input::ActionKind;

    #[test]
    fn native_start_keeps_source_until_ready_and_presents_target_tick_zero() {
        let temp = tempfile::tempdir().unwrap();
        let root = ResourceRoot::new(temp.path()).unwrap();
        let target_dir = temp.path().join(STARTUP_TARGET_DIRECTORY);
        std::fs::create_dir(&target_dir).unwrap();
        let session = |id| Session::new(rot_scene::Scene::empty(id)).unwrap();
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
        let mut app = GenericMotionLab::from_component_scene(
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
}

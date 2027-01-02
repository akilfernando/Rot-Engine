//! One owning VM thread. Commands/acks are bounded; rendered frames coalesce.
//! UI calls never wait for engine setup, evaluation, queue space or thread join.
mod input_recording;
use input_recording::InputRecording;
pub(crate) use input_recording::{RecordedPlay, RecordingOutcome, RecordingProgress};
mod scene_flow;
use scene_flow::{handle_scene_request, transition_on_press};
pub(super) use scene_flow::{PlayScenes, SceneVisit};
mod script_profile;
mod simulate;
pub(crate) use script_profile::{PlayProfile, ProfileOperation};
mod typed_commands;

use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
    Arc, Mutex,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rot_app::audio::{BusMonitor, MixSnapshot, Output as AudioOutput, OutputStatus, Sounds};
use rot_app::creation::RuntimeScene;
use rot_behavior::debug::{
    ActionSource, Breakpoint, DebugError, DebugHandle, DebugRunId, DebugSession, Resume, StopId,
    StopSnapshot,
};
use rot_behavior::{Diagnostic, Engine, Limits, Runtime};
use rot_render::profiler::memory::MemoryRow;
use rot_scene::component_scene::ComponentScene;
use rot_scene::input::{
    ActionFrame, ActionMap, ActionValue, BindingChange, BindingCommand, CursorSettings,
    InputDevices, InputSettings, KeyEventAccumulator, MousePosition, NativeInputFrame,
};
#[cfg(test)]
use rot_scene::input::{InputKey, PhysicalInput};
use rot_scene::{Authoring, Scene, Transform};
use sha2::{Digest, Sha256};

pub(super) const COMMAND_CAPACITY: usize = 2;
pub(super) const CONTROL_CAPACITY: usize = 2;
pub(super) const EVENT_CAPACITY: usize = 8;
/// One due tick per loop; overruns discard elapsed debt rather than spinning.
pub(super) const MAX_CATCHUP_TICKS: usize = 1;
pub(super) type Repaint = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct RunKey {
    pub generation: u64,
    pub reset_epoch: u64,
    pub authored_revision: u64,
}
#[derive(Clone, Debug)]
pub(super) struct Frame {
    pub scene_visit: Option<Arc<SceneVisit>>,
    pub key: RunKey,
    pub tick: u64,
    pub commit_revision: u64,
    pub last_step_commit_revision: Option<u64>,
    pub physics_revision: Option<u64>,
    pub physics_debug: Option<Arc<rot_behavior::physics_debug::Snapshot>>,
    pub commit_revision_required: bool,
    pub command_schema_hash: Option<String>,
    pub authoring: Arc<Authoring>,
    pub scene: Arc<Scene>,
    pub draw_frame: Option<rot_scene::SceneDrawFrame>,
    pub audio_enabled: bool,
    pub audio_sources:
        Option<Arc<std::collections::BTreeMap<String, rot_behavior::AudioSourceSnapshot>>>,
    /// The live mixer and each bus's peak since the last frame, for the
    /// Audio Mixer pane.
    pub audio_mix: Option<Arc<AudioMix>>,
    pub component_scene: Option<Arc<ComponentScene>>,
    pub component_transforms: Option<Arc<Vec<Transform>>>,
    pub component_world_matrices: Option<Arc<Vec<glam::DMat4>>>,
    pub component_visual_overrides: Option<Arc<rot_scene::RuntimeVisualOverrides>>,
    pub component_animators: Option<Arc<Vec<rot_behavior::AnimatorRuntimeSnapshot>>>,
    pub component_ai_controller_states: Option<Arc<std::collections::BTreeMap<String, String>>>,
    /// Running node and blackboard of each Behavior Tree, for Play Values and MCP.
    pub component_behavior_tree_states:
        Option<Arc<std::collections::BTreeMap<String, rot_behavior::BehaviorTreeSnapshot>>>,
    /// Sprite Renderers' live cells, for Play Values.
    pub component_sprite_states: Option<Arc<rot_behavior::SpriteStates>>,
    /// Net Sync objects' owners while in a session: (peer, this game).
    pub net_owners: Option<Arc<std::collections::BTreeMap<String, (u32, bool)>>>,
    /// The Stats overlay's Network row while in a session.
    pub net_row: Option<String>,
    /// The quality the game draws with, after any `host.quality` change.
    pub quality: Option<rot_scene::quality::ResolvedQuality>,
    /// What scripts asked of the window in this Play, merged. Editor Play
    /// records it for the Game view and never changes a window.
    pub window_request: Option<rot_scene::window_settings::WindowRequest>,
    pub resolved_transform_camera: Option<rot_scene::component_scene::TransformCameraPose>,
    pub variables: Arc<rot_behavior::GameVars>,
    pub state: Arc<rot_behavior::RuntimeState>,
    pub input: Option<Arc<LastConsumedInput>>,
    pub recording: Option<RecordingProgress>,
    pub cursor: CursorSettings,
    pub ui_session: rot_scene::game_ui::UiSession,
    pub capture_active: bool,
    pub active_bindings: Option<Arc<rot_scene::input::SessionBindings>>,
    pub query_observations: Option<Arc<[rot_behavior::QueryObservation]>>,
    pub script_profile: Option<Arc<PlayProfile>>,
}
impl Frame {
    pub(crate) fn behavior_tree_state(
        &self,
        component: &str,
    ) -> Option<&rot_behavior::BehaviorTreeSnapshot> {
        self.component_behavior_tree_states.as_ref()?.get(component)
    }

    pub(crate) fn ai_controller_state(&self, component: &str) -> Option<&str> {
        self.component_ai_controller_states
            .as_ref()?
            .get(component)
            .map(String::as_str)
    }

    pub(crate) fn visit_number(&self) -> Option<u64> {
        self.scene_visit.as_ref().map(|visit| visit.number)
    }

    pub fn action_map(&self) -> &ActionMap {
        self.active_bindings
            .as_ref()
            .map_or(&self.authoring.actions, |bindings| bindings.actions())
    }
    pub fn transform_camera(&self) -> Option<rot_scene::component_scene::TransformCameraPose> {
        self.resolved_transform_camera
    }
}
/// The mixer as the game has it now, with script changes and fades, and
/// the peak each bus played since the previous frame (empty when Play makes
/// no sound).
#[derive(Clone, Debug, Default)]
pub(crate) struct AudioMix {
    pub mixer: Arc<rot_scene::audio_mixer::AudioMixerState>,
    pub peaks: std::collections::BTreeMap<String, f32>,
    /// How far each compressor pulled its bus down since the previous
    /// frame, in decibels, for Master and each bus with a compressor.
    pub reductions: std::collections::BTreeMap<String, f32>,
    /// How far each Duck held its bus down since the previous frame, in
    /// decibels, for each bus with a Duck.
    pub ducks: std::collections::BTreeMap<String, f32>,
    /// The bar and beat the scene's clock is at, from 1, and its tempo.
    pub beat: Option<(i64, i64, f64)>,
}

#[derive(Clone, Debug)]
pub(super) struct AudioReport {
    pub status: OutputStatus,
    pub last_batch: Option<Arc<rot_behavior::AudioBatch>>,
    pub committed_mix: Option<CommittedAudioMix>,
    /// Mute Audio was applied to the output; tests compare it with the
    /// worker's flag.
    #[cfg(test)]
    pub muted: bool,
    /// The Mute and Solo applied to the output.
    #[cfg(test)]
    pub monitor: BusMonitor,
    /// Each Audio Source voice: seconds into its clip, and paused.
    #[cfg(test)]
    pub sources: std::collections::BTreeMap<String, (f64, bool)>,
}

#[derive(Clone, Debug)]
pub(super) struct CommittedAudioMix {
    commit: AudioCommit,
    pub snapshot: MixSnapshot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AudioCommit {
    tick: u64,
    revision: u64,
    scene_visit: Option<u64>,
}

impl CommittedAudioMix {
    pub fn matches(&self, frame: &Frame) -> bool {
        self.commit
            == (AudioCommit {
                tick: frame.tick,
                revision: frame.commit_revision,
                scene_visit: frame.scene_visit.as_ref().map(|visit| visit.number),
            })
    }

    fn capture(
        previous: Option<Self>,
        commit: Option<AudioCommit>,
        output: &AudioOutput,
    ) -> Option<Self> {
        match commit {
            Some(commit) if previous.as_ref().is_none_or(|mix| mix.commit != commit) => {
                Some(Self {
                    commit,
                    snapshot: output.mix_snapshot(),
                })
            }
            _ => previous,
        }
    }
}

pub(super) type InputMapIdentity = [u8; 32];
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum InputOrigin {
    Neutral,
    Native,
    Programmatic,
}
/// Scalar-only acknowledgement; queued events never retain full input frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub(super) struct InputReceipt {
    pub map_identity: InputMapIdentity,
    pub frame_hash: [u8; 32],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub submitted_frame_hash: Option<[u8; 32]>,
    /// The successfully committed tick, not a pending/admitted attempt.
    pub tick: u64,
    pub input_epoch: u64,
    pub origin: InputOrigin,
}
#[derive(Clone, Debug)]
pub(super) struct LastConsumedInput {
    pub receipt: InputReceipt,
    pub frame: ActionFrame,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct InputLease {
    pub key: RunKey,
    pub map_identity: InputMapIdentity,
    pub epoch: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct InputMeta {
    pub key: RunKey,
    pub map_identity: InputMapIdentity,
    pub epoch: u64,
    pub enabled: bool,
    pub claimed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InputError {
    StaleRun,
    StaleMap,
    StaleLease,
    NotPlaying,
    Unavailable,
    Busy,
    EpochExhausted,
}
struct InputSlot {
    key: RunKey,
    map_identity: InputMapIdentity,
    epoch: u64,
    claimed: bool,
    keys: KeyEventAccumulator,
    /// Console command lines waiting for the next tick.
    typed: VecDeque<String>,
}
impl InputSlot {
    fn synchronize(&mut self, epoch: u64) {
        if self.epoch != epoch {
            self.keys.cancel();
            self.claimed = false;
            self.epoch = epoch;
        }
    }
}
struct AdmittedInput {
    frame: ActionFrame,
    position: Option<MousePosition>,
    devices: InputDevices,
    map_identity: InputMapIdentity,
    epoch: u64,
    origin: InputOrigin,
}
fn map_identity(map: &ActionMap) -> InputMapIdentity {
    Sha256::digest(
        serde_json::to_vec(&rot_scene::input::action_map_identity_wire(map))
            .expect("validated action definitions serialize"),
    )
    .into()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RunInfo {
    pub key: RunKey,
    pub tick: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Playing,
    Paused,
    Invalidated,
    Stopped,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Operation {
    Reset,
    Play,
    Pause,
    Step,
    Invalidate,
    Stop,
    Command,
}
pub(super) enum Command {
    #[cfg(test)]
    Reset {
        key: RunKey,
        scene: Arc<Scene>,
        authoring: Arc<Authoring>,
        sounds: Sounds,
        clips: Arc<rot_behavior::Clips>,
    },
    ResetComponent {
        key: RunKey,
        scene: Arc<ComponentScene>,
        sounds: Sounds,
        clips: Arc<rot_behavior::Clips>,
        meshes: rot_behavior::CollisionMeshes,
        physics: Arc<rot_scene::physics_settings::PhysicsSettings>,
    },
    ReloadScript {
        key: RunKey,
        scene_id: String,
        source_id: String,
        provenance: crate::scene_editor::script_assets::ProjectSource,
        source: rot_scene::component_scene::ScriptFile,
    },
    Play {
        key: RunKey,
    },
    RecordPlay {
        key: RunKey,
        case_bytes: usize,
        expected_physics: Arc<rot_scene::physics_settings::PhysicsSettings>,
    },
    Pause {
        key: RunKey,
    },
    Step {
        key: RunKey,
    },
    ProgramStep {
        key: RunKey,
        expected_tick: u64,
        map_identity: InputMapIdentity,
        expected_input_epoch: u64,
        frame: ActionFrame,
    },
    GameUi {
        key: RunKey,
        scene_id: String,
        visit: Option<u64>,
        input: rot_scene::game_ui::UiInput,
    },
    ActivateHud {
        key: RunKey,
        activation: rot_behavior::HudActivation,
        expected_scene_id: String,
        visit: Option<u64>,
        native_epoch: Option<u64>,
    },
    Dispatch {
        key: RunKey,
        binding_id: String,
        expected_commit_revision: u64,
        command_id: String,
        arguments: rot_scene::StateFields,
    },
    Invalidate {
        key: RunKey,
    },
    Stop {
        key: RunKey,
        recorded_run: Option<RunKey>,
    },
}
impl Command {
    pub fn key(&self) -> RunKey {
        match self {
            #[cfg(test)]
            Self::Reset { key, .. } => *key,
            Self::ResetComponent { key, .. }
            | Self::ReloadScript { key, .. }
            | Self::Play { key }
            | Self::RecordPlay { key, .. }
            | Self::Pause { key }
            | Self::Step { key }
            | Self::ProgramStep { key, .. }
            | Self::ActivateHud { key, .. }
            | Self::GameUi { key, .. }
            | Self::Dispatch { key, .. }
            | Self::Invalidate { key }
            | Self::Stop { key, .. } => *key,
        }
    }
    fn operation(&self) -> Operation {
        match self {
            #[cfg(test)]
            Self::Reset { .. } => Operation::Reset,
            Self::ResetComponent { .. } => Operation::Reset,
            Self::Play { .. } | Self::RecordPlay { .. } => Operation::Play,
            Self::Pause { .. } => Operation::Pause,
            Self::Step { .. } | Self::ProgramStep { .. } => Operation::Step,
            Self::Dispatch { .. }
            | Self::ActivateHud { .. }
            | Self::GameUi { .. }
            | Self::ReloadScript { .. } => Operation::Command,
            Self::Invalidate { .. } => Operation::Invalidate,
            Self::Stop { .. } => Operation::Stop,
        }
    }
    fn priority(&self) -> bool {
        matches!(self, Self::Invalidate { .. } | Self::Stop { .. })
    }
}
#[derive(Debug)]
pub(super) enum Event {
    ScriptReload {
        key: RunKey,
        scene_id: String,
        source_id: String,
        provenance: crate::scene_editor::script_assets::ProjectSource,
        result: Result<bool, Diagnostic>,
    },
    HudActivation {
        key: RunKey,
        activation_id: u64,
        button_id: String,
        result: Result<rot_behavior::HudActivationOutcome, String>,
    },
    Command {
        key: RunKey,
        receipt: rot_behavior::CommandReceipt,
    },
    Reset {
        key: RunKey,
        run: RunInfo,
    },
    Step {
        key: RunKey,
        run: RunInfo,
        input: InputReceipt,
    },
    State {
        key: RunKey,
        state: State,
        last_good: Option<RunInfo>,
        stop_output: Option<StopOutput>,
    },
    Error {
        key: RunKey,
        operation: Operation,
        diagnostic: Diagnostic,
        last_good: Option<RunInfo>,
    },
    Rejected {
        key: RunKey,
        operation: Operation,
        message: &'static str,
        last_good: Option<RunInfo>,
    },
}

#[derive(Debug)]
pub(super) struct StopOutput {
    pub(super) logs: Vec<rot_behavior::ScriptLog>,
    pub(super) diagnostic: Option<Diagnostic>,
    pub(super) recording: Option<RecordedPlay>,
}
impl Event {
    pub fn key(&self) -> RunKey {
        match self {
            Self::Reset { key, .. }
            | Self::ScriptReload { key, .. }
            | Self::Command { key, .. }
            | Self::HudActivation { key, .. }
            | Self::Step { key, .. }
            | Self::State { key, .. }
            | Self::Error { key, .. }
            | Self::Rejected { key, .. } => *key,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RequestErrorKind {
    Busy,
    Disconnected,
    StaleKey,
    EpochExhausted,
    InvalidInput,
    StaleInput,
    DebugStopped,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RequestError {
    pub key: RunKey,
    pub kind: RequestErrorKind,
}
impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.kind {
            RequestErrorKind::Busy => {
                "Behavior worker is busy; poll events and retry this request."
            }
            RequestErrorKind::Disconnected => "Behavior worker disconnected; runtime is stopped.",
            RequestErrorKind::StaleKey => "Behavior request is stale; inspect the current run key.",
            RequestErrorKind::EpochExhausted => {
                "Behavior run/input identity exhausted; restart the editor."
            }
            RequestErrorKind::InvalidInput => {
                "Behavior input frame is invalid for the accepted action map."
            }
            RequestErrorKind::StaleInput => {
                "Behavior input identity is stale or unavailable; inspect the accepted input map."
            }
            RequestErrorKind::DebugStopped => {
                "Programmatic input cannot run while the debugger is stopped."
            }
        })
    }
}
/// Configured points are hash-bound. ResetRequired is explicit: an empty Reset
/// retains count-only hooks; adding its first point does not silently arm a VM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BreakpointState {
    Armed,
    ResetRequired,
    Disabled,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DebugRequestError {
    StaleKey,
    Busy,
    Unavailable,
    Disconnected,
    Backend(DebugError),
}
impl std::fmt::Display for DebugRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::StaleKey => f.write_str("Debugger request belongs to an obsolete run."),
            Self::Busy => f.write_str("Debugger control is busy; retry this request."),
            Self::Unavailable => f.write_str("No armed debugger for this run; Reset is required."),
            Self::Disconnected => f.write_str("Behavior worker disconnected."),
            Self::Backend(error) => write!(f, "{error}"),
        }
    }
}
#[cfg(test)]
struct TestGate {
    reached: SyncSender<()>,
    resume: Receiver<()>,
}
#[cfg(test)]
fn test_gate(gate: &Mutex<Option<TestGate>>) {
    let gate = gate.lock().unwrap_or_else(|p| p.into_inner()).take();
    if let Some(gate) = gate {
        let _ = gate.reached.send(());
        let _ = gate.resume.recv_timeout(Duration::from_secs(5));
    }
}
pub(super) struct StartTarget {
    pub runtime: RuntimeScene,
    pub sounds: Sounds,
    pub clips: rot_behavior::Clips,
    pub meshes: rot_behavior::CollisionMeshes,
}

pub(super) struct StartTransition {
    pub action_id: String,
    pub destination_file: String,
    pub target: Result<StartTarget, String>,
    pub observation: Option<Arc<crate::scene_editor::project_startup::Observation>>,
    pub sources: Option<crate::scene_editor::script_assets::ProjectSources>,
}

struct PendingLivePatch {
    key: RunKey,
    visit: Option<u64>,
    patch: rot_behavior::LiveComponentPatch,
}

struct PendingPhysicsSettings {
    key: RunKey,
    revision: u64,
    settings: rot_scene::physics_settings::PhysicsSettings,
}

impl Shared {
    fn game_screen(&self) -> Option<[u32; 2]> {
        let packed = self.game_screen.load(Ordering::Relaxed);
        let size = [(packed >> 32) as u32, packed as u32];
        (size[0] > 0 && size[1] > 0).then_some(size)
    }

    fn safe_area(&self) -> rot_scene::game_ui::safe_area::SafeArea {
        let packed = self.safe_area.load(Ordering::Relaxed);
        let edge = |index: u32| (packed >> (16 * index)) as u32 & 0xffff;
        rot_scene::game_ui::safe_area::SafeArea {
            left: edge(0),
            top: edge(1),
            right: edge(2),
            bottom: edge(3),
        }
    }
}

struct Shared {
    epoch: AtomicU64,
    /// Play may have saves to write, which closing the editor waits for.
    saves_open: AtomicBool,
    cancel: Arc<AtomicBool>,
    shutdown: AtomicBool,
    input_epoch: AtomicU64,
    hud_epoch: AtomicU64,
    input_enabled: AtomicBool,
    gamepad_connected: AtomicBool,
    /// Which gamepad slots hold a pad, one bit each.
    pad_slots: std::sync::atomic::AtomicU8,
    /// Mute Audio on the Game view.
    audio_muted: AtomicBool,
    /// How many players Play starts; the editor's game is player 1.
    play_players: std::sync::atomic::AtomicU8,
    /// The Connection beside Players: test conditions on Play's network.
    net_conditions: Mutex<Option<rot_app::NetConditions>>,
    /// The run is Simulate's: no player input and no network.
    simulate: AtomicBool,
    /// The Audio Mixer pane's Mute and Solo.
    audio_monitor: Mutex<BusMonitor>,
    /// Peaks a headless test plays in place of an audio device.
    #[cfg(test)]
    test_peaks: Mutex<Option<std::collections::BTreeMap<String, f32>>>,
    /// Compressor reductions a headless test plays in place of a device.
    #[cfg(test)]
    test_reductions: Mutex<Option<std::collections::BTreeMap<String, f32>>>,
    /// Duck readings a headless test plays in place of a device.
    #[cfg(test)]
    test_ducks: Mutex<Option<std::collections::BTreeMap<String, f32>>>,
    /// Play renders into memory, a tick per publish, in place of a device.
    #[cfg(test)]
    offline_audio: AtomicBool,
    /// The Game view's size in pixels, width high and height low; 0 for none.
    game_screen: AtomicU64,
    /// Left, top, right and bottom, 16 bits each from the lowest.
    safe_area: AtomicU64,
    capture_active: AtomicBool,
    input_settings: Mutex<InputSettings>,
    audio_settings: Mutex<rot_scene::audio_mixer::AudioMixerSettings>,
    input: Mutex<Option<InputSlot>>,
    latest: Mutex<Option<Frame>>,
    script_logs: Mutex<(u64, VecDeque<rot_behavior::ScriptLog>)>,
    script_profile_epoch: AtomicU64,
    physics_debug_epoch: AtomicU64,
    script_profile_failure: Mutex<Option<Arc<PlayProfile>>>,
    /// The Profiler's latest memory snapshot request; 0 for none.
    memory_request: AtomicU64,
    /// The Play engine's Lua heap and clips for a request, by its number.
    memory_reply: Mutex<Option<(u64, Vec<MemoryRow>)>>,
    live_patch: Mutex<Option<PendingLivePatch>>,
    physics_settings: Mutex<Option<PendingPhysicsSettings>>,
    start_transition: Mutex<Option<(RunKey, StartTransition)>>,
    play_scenes: Mutex<Option<(RunKey, PlayScenes)>>,
    audio_report: Mutex<Option<(RunKey, AudioReport)>>,
    audio_presentation: Mutex<Option<(RunKey, Instant)>>,
    debugger: Mutex<Option<(RunKey, DebugHandle)>>,
    // A generation mismatch logically clears points on New/Open. Epoch/revision
    // changes in the same document preserve the exact hash-bound configuration.
    breakpoints: Mutex<(u64, Vec<Breakpoint>)>,
    /// Where the project's Visual Script actions start, by their Lua's hash.
    debug_actions: Mutex<Vec<ActionSource>>,
    #[cfg(test)]
    activation_gate: Mutex<Option<TestGate>>,
    #[cfg(test)]
    ack_full_gate: Mutex<Option<TestGate>>,
    #[cfg(test)]
    park_gate: Mutex<Option<TestGate>>,
    #[cfg(test)]
    admission_gate: Mutex<Option<TestGate>>,
    #[cfg(test)]
    tick_commit_gate: Mutex<Option<TestGate>>,
    #[cfg(test)]
    input_gate: Mutex<Option<TestGate>>,
    #[cfg(test)]
    hud_gate: Mutex<Option<TestGate>>,
}
impl Shared {
    fn pad_slots(&self) -> [bool; rot_scene::input::MAX_GAMEPADS] {
        if self.simulated() {
            return Default::default();
        }
        let bits = self.pad_slots.load(Ordering::Relaxed);
        std::array::from_fn(|slot| bits & (1 << slot) != 0)
    }

    fn take_physics_settings(&self, key: RunKey) -> Option<PendingPhysicsSettings> {
        let mut slot = self
            .physics_settings
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot
            .as_ref()
            .is_some_and(|pending| pending.key.reset_epoch <= key.reset_epoch)
        {
            slot.take().filter(|pending| pending.key == key)
        } else {
            None
        }
    }

    /// Revocation never waits for the slot. Its next reader clears stale held
    /// state before admission; MAX is a permanent fail-closed poison value.
    fn revoke_input(&self, disable: bool) -> Result<u64, InputError> {
        if disable {
            self.input_enabled.store(false, Ordering::SeqCst);
        }
        self.capture_active.store(false, Ordering::Relaxed);
        let result = self
            .input_epoch
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |old| old.checked_add(1));
        if disable {
            self.input_enabled.store(false, Ordering::SeqCst);
        }
        match result {
            Ok(old) if old + 1 != u64::MAX => Ok(old + 1),
            _ => {
                self.input_enabled.store(false, Ordering::SeqCst);
                Err(InputError::EpochExhausted)
            }
        }
    }
    fn input_busy(&self) -> InputError {
        let _ = self.revoke_input(false);
        InputError::Busy
    }
    fn input_epoch(&self) -> Result<u64, InputError> {
        match self.input_epoch.load(Ordering::SeqCst) {
            u64::MAX => Err(InputError::EpochExhausted),
            epoch => Ok(epoch),
        }
    }
    fn wake_debugger(&self) {
        // This short ownership mutex never spans Lua evaluation, snapshot capture,
        // channel sends or I/O. Cancellation must wake even when command queues
        // are full; a failed try_lock would leave a paused hook stranded.
        let slot = self.debugger.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, handle)) = slot.as_ref() {
            handle.wake_cancelled();
        }
    }
}
pub(super) struct Worker {
    commands: Option<SyncSender<Command>>,
    controls: Option<SyncSender<Command>>,
    wake: Option<SyncSender<()>>,
    events: Receiver<Event>,
    shared: Arc<Shared>,
    current: RunKey,
    boundary_sent: Cell<bool>,
    #[cfg_attr(not(test), allow(dead_code))]
    thread: Option<JoinHandle<()>>,
    /// Disconnects when the thread ends.
    ended: Receiver<()>,
}
impl Worker {
    pub(super) fn configure_physics_debug(&self, epoch: u64) {
        self.shared
            .physics_debug_epoch
            .store(epoch, Ordering::Relaxed);
    }

    pub(super) fn configure_script_profile(&self, epoch: u64) {
        self.shared
            .script_profile_epoch
            .store(epoch, Ordering::Relaxed);
    }

    /// Ask Play for its Lua heap and decoded clips. The worker answers
    /// between ticks, or at once while paused; read it with
    /// [`Worker::take_memory`]. Returns the request's number.
    pub(super) fn request_memory(&self) -> u64 {
        let request = self.shared.memory_request.fetch_add(1, Ordering::AcqRel) + 1;
        if let Some(wake) = &self.wake {
            let _ = wake.try_send(());
        }
        request
    }

    /// The answer to memory request `request`, once.
    pub(super) fn take_memory(&self, request: u64) -> Option<Vec<MemoryRow>> {
        let mut reply = self
            .shared
            .memory_reply
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if reply.as_ref().is_some_and(|(number, _)| *number == request) {
            reply.take().map(|(_, rows)| rows)
        } else {
            None
        }
    }

    pub(super) fn take_script_profile_failure(&self, epoch: u64) -> Option<Arc<PlayProfile>> {
        self.shared
            .script_profile_failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .filter(|sample| sample.epoch == epoch && sample.key == self.current)
    }

    pub fn start(repaint: Option<Repaint>) -> Result<Self, String> {
        Self::start_with_limits(
            Limits {
                fixed_dt: rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64(),
                ..Limits::default()
            },
            repaint,
        )
    }
    fn start_with_limits(limits: Limits, repaint: Option<Repaint>) -> Result<Self, String> {
        let (commands, ordinary) = mpsc::sync_channel(COMMAND_CAPACITY);
        let (controls, priority) = mpsc::sync_channel(CONTROL_CAPACITY);
        let (wake, wakes) = mpsc::sync_channel(1);
        let (replies, events) = mpsc::sync_channel(EVENT_CAPACITY);
        let shared = Arc::new(Shared {
            epoch: AtomicU64::new(0),
            saves_open: AtomicBool::new(false),
            cancel: Arc::new(AtomicBool::new(false)),
            shutdown: AtomicBool::new(false),
            input_epoch: AtomicU64::new(0),
            hud_epoch: AtomicU64::new(0),
            input_enabled: AtomicBool::new(false),
            gamepad_connected: AtomicBool::new(false),
            pad_slots: std::sync::atomic::AtomicU8::new(0),
            audio_muted: AtomicBool::new(false),
            play_players: std::sync::atomic::AtomicU8::new(1),
            net_conditions: Mutex::default(),
            simulate: AtomicBool::new(false),
            audio_monitor: Mutex::default(),
            #[cfg(test)]
            test_peaks: Mutex::default(),
            #[cfg(test)]
            test_reductions: Mutex::default(),
            #[cfg(test)]
            test_ducks: Mutex::default(),
            #[cfg(test)]
            offline_audio: AtomicBool::new(false),
            game_screen: AtomicU64::new(0),
            safe_area: AtomicU64::new(0),
            capture_active: AtomicBool::new(false),
            input_settings: Mutex::default(),
            audio_settings: Mutex::default(),
            input: Mutex::new(None),
            latest: Mutex::new(None),
            script_logs: Mutex::default(),
            script_profile_epoch: AtomicU64::new(0),
            physics_debug_epoch: AtomicU64::new(0),
            script_profile_failure: Mutex::default(),
            memory_request: AtomicU64::new(0),
            memory_reply: Mutex::new(None),
            live_patch: Mutex::new(None),
            physics_settings: Mutex::new(None),
            start_transition: Mutex::new(None),
            play_scenes: Mutex::new(None),
            audio_report: Mutex::new(None),
            audio_presentation: Mutex::new(None),
            debugger: Mutex::new(None),
            breakpoints: Mutex::new((0, Vec::new())),
            debug_actions: Mutex::default(),
            #[cfg(test)]
            activation_gate: Mutex::new(None),
            #[cfg(test)]
            ack_full_gate: Mutex::new(None),
            #[cfg(test)]
            park_gate: Mutex::new(None),
            #[cfg(test)]
            admission_gate: Mutex::new(None),
            #[cfg(test)]
            tick_commit_gate: Mutex::new(None),
            #[cfg(test)]
            input_gate: Mutex::new(None),
            #[cfg(test)]
            hud_gate: Mutex::new(None),
        });
        let state = shared.clone();
        let (running, ended) = mpsc::sync_channel::<()>(0);
        let thread = thread::Builder::new()
            .name("rot-behavior".into())
            .spawn(move || {
                let _running = running;
                run(limits, state, ordinary, priority, wakes, replies, repaint);
            })
            .map_err(|e| e.to_string())?;
        Ok(Self {
            commands: Some(commands),
            controls: Some(controls),
            wake: Some(wake),
            events,
            shared,
            current: RunKey::default(),
            boundary_sent: Cell::new(false),
            thread: Some(thread),
            ended,
        })
    }
    /// Publish identity BEFORE cancellation. All subsequent requests use the returned
    /// key. Busy enqueue does not roll this boundary back: retry with current_key().
    pub fn advance(
        &mut self,
        generation: u64,
        authored_revision: u64,
    ) -> Result<RunKey, RequestError> {
        let _ = self.shared.revoke_input(true);
        self.cancel_native_hud_activation();
        let epoch = self
            .shared
            .epoch
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |old| old.checked_add(1))
            .map_err(|_| RequestError {
                key: self.current,
                kind: RequestErrorKind::EpochExhausted,
            })?
            + 1;
        self.current = RunKey {
            generation,
            reset_epoch: epoch,
            authored_revision,
        };
        self.boundary_sent.set(false);
        self.shared.cancel.store(true, Ordering::SeqCst);
        self.wake();
        Ok(self.current)
    }
    pub fn set_play_scenes(&mut self, key: RunKey, scenes: Option<PlayScenes>) {
        *self
            .shared
            .play_scenes
            .lock()
            .unwrap_or_else(|err| err.into_inner()) = scenes.map(|scenes| (key, scenes));
    }

    #[cfg(test)]
    pub fn set_start_transition(&mut self, key: RunKey, route: Option<StartTransition>) {
        *self
            .shared
            .start_transition
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = route.map(|route| (key, route));
    }

    /// Separate from gameplay ownership, which is revoked when a HUD button claims input.
    pub fn native_hud_epoch(&self) -> Result<u64, String> {
        let epoch = self.shared.hud_epoch.load(Ordering::SeqCst);
        (epoch != u64::MAX)
            .then_some(epoch)
            .ok_or_else(|| "HUD input identity exhausted".into())
    }
    pub fn cancel_native_hud_activation(&self) {
        let _ = self
            .shared
            .hud_epoch
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |old| {
                Some(old.saturating_add(1))
            });
        self.wake();
    }
    pub fn current_key(&self) -> RunKey {
        self.current
    }
    pub fn accepts(&self, key: RunKey) -> bool {
        key == self.current && self.shared.epoch.load(Ordering::SeqCst) == key.reset_epoch
    }
    #[cfg(test)]
    pub(super) fn gate_input_tick_for_test(&self) -> (Receiver<()>, SyncSender<()>) {
        let (reached, arrival) = mpsc::sync_channel(1);
        let (resume, release) = mpsc::sync_channel(1);
        *self.shared.input_gate.lock().unwrap() = Some(TestGate {
            reached,
            resume: release,
        });
        (arrival, resume)
    }
    #[cfg(test)]
    pub(super) fn contend_input_slot_for_test(&self) -> (SyncSender<()>, thread::JoinHandle<()>) {
        let shared = self.shared.clone();
        let (reached, arrival) = mpsc::sync_channel(1);
        let (resume, release) = mpsc::sync_channel(1);
        let holder = thread::spawn(move || {
            let _slot = shared.input.lock().unwrap();
            reached.send(()).unwrap();
            let _ = release.recv_timeout(Duration::from_secs(5));
        });
        arrival.recv_timeout(Duration::from_secs(5)).unwrap();
        (resume, holder)
    }
    pub fn observe_gamepad(&self, connected: bool) {
        self.shared
            .gamepad_connected
            .store(connected, Ordering::Relaxed);
    }

    /// Which gamepad slots hold a pad, for the input of a run that starts
    /// or resets while they are connected.
    pub fn observe_pad_slots(&self, slots: [bool; rot_scene::input::MAX_GAMEPADS]) {
        let bits = slots
            .iter()
            .enumerate()
            .fold(0, |bits, (slot, held)| bits | (u8::from(*held) << slot));
        self.shared.pad_slots.store(bits, Ordering::Relaxed);
    }

    /// Mute Audio: Play makes no sound; volumes and scripts are unchanged.
    pub fn set_audio_muted(&self, muted: bool) {
        self.shared.audio_muted.store(muted, Ordering::Relaxed);
    }

    #[cfg(test)]
    pub fn audio_muted(&self) -> bool {
        self.shared.audio_muted.load(Ordering::Relaxed)
    }

    /// How many players the next Reset's game says Play started, read by
    /// scripts as `host.net.play_players`. The editor's game is player 1.
    pub fn set_play_players(&self, players: u8) {
        self.shared.play_players.store(players, Ordering::Relaxed);
    }

    /// Simulate or Play, from the next Reset on. Set only between runs.
    pub fn set_simulate(&self, simulate: bool) {
        self.shared.simulate.store(simulate, Ordering::Relaxed);
    }

    /// The Connection beside Players: the next Reset's network sends
    /// slowly and unevenly, or as normal with `None`.
    pub fn set_net_conditions(&self, conditions: Option<rot_app::NetConditions>) {
        *self
            .shared
            .net_conditions
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = conditions;
    }

    #[cfg(test)]
    pub fn net_conditions(&self) -> Option<rot_app::NetConditions> {
        *self
            .shared
            .net_conditions
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    /// The Audio Mixer pane's Mute and Solo: only what is heard changes.
    pub fn set_audio_monitor(&self, monitor: BusMonitor) {
        *self
            .shared
            .audio_monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = monitor;
    }

    #[cfg(test)]
    pub fn audio_monitor(&self) -> BusMonitor {
        self.shared
            .audio_monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Have Play report these peaks, as a device would, in a test that
    /// opens none.
    #[cfg(test)]
    pub fn inject_audio_peaks(&self, peaks: std::collections::BTreeMap<String, f32>) {
        *self
            .shared
            .test_peaks
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(peaks);
    }

    /// Have Play report these compressor reductions, as a device would.
    #[cfg(test)]
    pub fn inject_audio_reductions(&self, reductions: std::collections::BTreeMap<String, f32>) {
        *self
            .shared
            .test_reductions
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(reductions);
    }

    /// Have Play report these Duck readings, as a device would.
    #[cfg(test)]
    pub fn inject_audio_ducks(&self, ducks: std::collections::BTreeMap<String, f32>) {
        *self
            .shared
            .test_ducks
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(ducks);
    }

    /// Have Play render its sound into memory, one tick each time it
    /// publishes, so a test hears nothing and can read each voice.
    #[cfg(test)]
    pub fn render_audio_offline(&self) {
        self.shared.offline_audio.store(true, Ordering::Relaxed);
    }

    /// Record the Game view's pixel size for Lua's screen conversions.
    pub fn observe_game_screen(&self, size: Option<[u32; 2]>) {
        let packed = size.map_or(0, |[w, h]| (u64::from(w) << 32) | u64::from(h));
        self.shared.game_screen.store(packed, Ordering::Relaxed);
    }

    /// Record what the previewed phone keeps clear, for `host.screen`.
    pub fn observe_safe_area(&self, area: rot_scene::game_ui::safe_area::SafeArea) {
        let packed = [area.left, area.top, area.right, area.bottom]
            .into_iter()
            .enumerate()
            .fold(0, |packed, (index, edge)| {
                packed | u64::from(edge.min(0xffff)) << (16 * index)
            });
        self.shared.safe_area.store(packed, Ordering::Relaxed);
    }

    pub fn set_input_settings(&self, settings: InputSettings) {
        *self
            .shared
            .input_settings
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = settings;
    }

    pub fn set_audio_settings(&self, settings: rot_scene::audio_mixer::AudioMixerSettings) {
        *self
            .shared
            .audio_settings
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = settings;
    }

    pub fn current_input_meta(&self, key: RunKey) -> Result<InputMeta, InputError> {
        if !self.accepts(key) {
            return Err(InputError::StaleRun);
        }
        let mut input = self.shared.input.try_lock().map_err(|error| match error {
            std::sync::TryLockError::WouldBlock => InputError::Busy,
            std::sync::TryLockError::Poisoned(_) => self.shared.input_busy(),
        })?;
        let epoch = self.shared.input_epoch()?;
        let slot = input.as_mut().ok_or(InputError::Unavailable)?;
        slot.synchronize(epoch);
        if slot.key != key || !self.accepts(key) {
            return Err(InputError::StaleRun);
        }
        Ok(InputMeta {
            key,
            map_identity: slot.map_identity,
            epoch,
            enabled: self.shared.input_enabled.load(Ordering::SeqCst),
            claimed: slot.claimed,
        })
    }
    /// Claims use the worker's accepted Playing mirror, never a UI play belief.
    pub fn claim_input(
        &self,
        key: RunKey,
        map_identity: InputMapIdentity,
    ) -> Result<InputLease, InputError> {
        if !self.accepts(key) {
            return Err(InputError::StaleRun);
        }
        self.shared.input_epoch()?;
        if self.shared.simulated() {
            return Err(InputError::Unavailable);
        }
        if !self.shared.input_enabled.load(Ordering::SeqCst) {
            return Err(InputError::NotPlaying);
        }
        let mut input = self
            .shared
            .input
            .try_lock()
            .map_err(|_| self.shared.input_busy())?;
        let epoch = self.shared.input_epoch()?;
        let slot = input.as_mut().ok_or(InputError::Unavailable)?;
        slot.synchronize(epoch);
        if slot.key != key || !self.accepts(key) {
            return Err(InputError::StaleRun);
        }
        if slot.map_identity != map_identity {
            return Err(InputError::StaleMap);
        }
        if !self.shared.input_enabled.load(Ordering::SeqCst) {
            return Err(InputError::NotPlaying);
        }
        slot.claimed = true;
        if self.shared.input_epoch()? != epoch || !self.shared.input_enabled.load(Ordering::SeqCst)
        {
            slot.claimed = false;
            slot.keys.cancel();
            return Err(InputError::StaleLease);
        }
        Ok(InputLease {
            key,
            map_identity,
            epoch,
        })
    }
    /// A busy slot revokes atomically, so a skipped key-up cannot stick as held.
    #[cfg(test)]
    pub fn publish_key_event(
        &self,
        lease: InputLease,
        key: InputKey,
        pressed: bool,
    ) -> Result<(), InputError> {
        self.publish_native_frame(
            lease,
            &NativeInputFrame {
                transitions: vec![(PhysicalInput::Key(key), pressed)],
                ..NativeInputFrame::default()
            },
        )
    }

    pub fn publish_native_frame(
        &self,
        lease: InputLease,
        frame: &NativeInputFrame,
    ) -> Result<(), InputError> {
        if !self.accepts(lease.key) {
            return Err(InputError::StaleRun);
        }
        let mut input = self.shared.input.try_lock().map_err(|error| {
            if matches!(error, std::sync::TryLockError::WouldBlock) && !frame.has_transitions() {
                InputError::Busy
            } else {
                self.shared.input_busy()
            }
        })?;
        let epoch = self.shared.input_epoch()?;
        let slot = input.as_mut().ok_or(InputError::Unavailable)?;
        slot.synchronize(epoch);
        if slot.key != lease.key || !self.accepts(lease.key) {
            return Err(InputError::StaleRun);
        }
        if slot.map_identity != lease.map_identity {
            return Err(InputError::StaleMap);
        }
        if epoch != lease.epoch || !slot.claimed {
            return Err(InputError::StaleLease);
        }
        if !self.shared.input_enabled.load(Ordering::SeqCst) {
            return Err(InputError::NotPlaying);
        }
        let capturing = slot.keys.capture_active();
        let device = slot.keys.input_device();
        slot.keys.native_frame(frame);
        let device_changed = slot.keys.input_device() != device;
        self.shared
            .capture_active
            .store(slot.keys.capture_active(), Ordering::Relaxed);
        if self.shared.input_epoch()? != epoch || !self.shared.input_enabled.load(Ordering::SeqCst)
        {
            slot.keys.cancel();
            slot.claimed = false;
            return Err(InputError::StaleLease);
        }
        drop(input);
        // A paused game waits for a wake to take either.
        if capturing || device_changed {
            self.wake();
        }
        Ok(())
    }
    /// Focus-only revocation permits a fresh claim if execution is still Playing.
    pub fn revoke_input(&self, key: RunKey) -> Result<u64, InputError> {
        if !self.accepts(key) {
            return Err(InputError::StaleRun);
        }
        self.shared.revoke_input(false)
    }
    fn wake(&self) {
        if self.shared.cancel.load(Ordering::SeqCst) || self.shared.shutdown.load(Ordering::SeqCst)
        {
            self.shared.wake_debugger();
        }
        if let Some(wake) = &self.wake {
            let _ = wake.try_send(());
        }
    }
    fn debug_key(&self, key: RunKey) -> Result<(), DebugRequestError> {
        if !self.accepts(key) {
            return Err(DebugRequestError::StaleKey);
        }
        if self.shared.shutdown.load(Ordering::SeqCst) {
            return Err(DebugRequestError::Disconnected);
        }
        Ok(())
    }
    /// Copies bounded configuration only on explicit UI action. Caller obtains
    /// source IDs/hashes from the current authoring document, never source labels.
    pub fn set_breakpoints(
        &self,
        key: RunKey,
        points: Vec<Breakpoint>,
    ) -> Result<BreakpointState, DebugRequestError> {
        self.debug_key(key)?;
        rot_behavior::debug::validate_breakpoints(&points).map_err(DebugRequestError::Backend)?;
        let mut configured = self
            .shared
            .breakpoints
            .try_lock()
            .map_err(|_| DebugRequestError::Busy)?;
        let slot = self
            .shared
            .debugger
            .try_lock()
            .map_err(|_| DebugRequestError::Busy)?;
        self.debug_key(key)?;
        let state = if let Some((_, handle)) = slot.as_ref().filter(|(run, _)| *run == key) {
            handle
                .set_breakpoints(points.clone())
                .map_err(DebugRequestError::Backend)?;
            BreakpointState::Armed
        } else if points.is_empty() {
            BreakpointState::Disabled
        } else {
            BreakpointState::ResetRequired
        };
        *configured = (key.generation, points);
        Ok(state)
    }
    /// Where Visual Script actions start, for this run's debugger and the
    /// ones after it. Only a run with breakpoints has a debugger.
    pub fn set_debug_actions(&self, actions: Vec<ActionSource>) -> Result<(), DebugRequestError> {
        let mut configured = self
            .shared
            .debug_actions
            .try_lock()
            .map_err(|_| DebugRequestError::Busy)?;
        let slot = self
            .shared
            .debugger
            .try_lock()
            .map_err(|_| DebugRequestError::Busy)?;
        if let Some((_, handle)) = slot.as_ref() {
            handle.set_actions(actions.clone());
        }
        *configured = actions;
        Ok(())
    }
    #[cfg(test)]
    pub fn configured_breakpoints(
        &self,
        key: RunKey,
    ) -> Result<Vec<Breakpoint>, DebugRequestError> {
        self.debug_key(key)?;
        let configured = self
            .shared
            .breakpoints
            .try_lock()
            .map_err(|_| DebugRequestError::Busy)?;
        Ok(if configured.0 == key.generation {
            configured.1.clone()
        } else {
            Vec::new()
        })
    }
    /// Owned snapshots are safe to render, but only this exact run/stop can resume.
    pub fn debug_stop(&self, key: RunKey) -> Result<Option<Arc<StopSnapshot>>, DebugRequestError> {
        self.debug_key(key)?;
        let slot = self
            .shared
            .debugger
            .try_lock()
            .map_err(|_| DebugRequestError::Busy)?;
        let stop = slot
            .as_ref()
            .filter(|(run, _)| *run == key)
            .and_then(|(_, handle)| handle.stop());
        self.debug_key(key)?;
        Ok(stop)
    }
    pub fn debug_resume(
        &self,
        key: RunKey,
        stop: StopId,
        action: Resume,
    ) -> Result<(), DebugRequestError> {
        self.debug_key(key)?;
        let slot = self
            .shared
            .debugger
            .try_lock()
            .map_err(|_| DebugRequestError::Busy)?;
        self.debug_key(key)?;
        let (_, handle) = slot
            .as_ref()
            .filter(|(run, _)| *run == key)
            .ok_or(DebugRequestError::Unavailable)?;
        if handle.stop().as_ref().map(|snapshot| snapshot.stop) != Some(stop) {
            return Err(DebugRequestError::Backend(DebugError::StaleStop));
        }
        let _ = self.shared.revoke_input(true);
        handle
            .resume(stop, action)
            .map_err(DebugRequestError::Backend)
    }
    pub fn try_request(&self, command: Command) -> Result<(), RequestError> {
        let key = command.key();
        if !self.accepts(key) {
            return Err(RequestError {
                key,
                kind: RequestErrorKind::StaleKey,
            });
        }
        let boundary = matches!(
            command,
            Command::ResetComponent { .. } | Command::Invalidate { .. } | Command::Stop { .. }
        );
        #[cfg(test)]
        let boundary = boundary || matches!(command, Command::Reset { .. });
        if boundary && (key.reset_epoch == 0 || self.boundary_sent.get()) {
            return Err(RequestError {
                key,
                kind: RequestErrorKind::StaleKey,
            });
        }
        if self.shared.shutdown.load(Ordering::SeqCst) {
            return Err(RequestError {
                key,
                kind: RequestErrorKind::Disconnected,
            });
        }
        // A valid control request neutralizes immediately, even when enqueue is
        // Busy. ProgramStep deliberately preserves its own epoch/ownership guard.
        let revoke_input = matches!(
            command,
            Command::Pause { .. }
                | Command::Step { .. }
                | Command::ResetComponent { .. }
                | Command::Invalidate { .. }
                | Command::Stop { .. }
        );
        #[cfg(test)]
        let revoke_input = revoke_input || matches!(command, Command::Reset { .. });
        if revoke_input {
            let _ = self.shared.revoke_input(true);
        }
        if matches!(
            command,
            Command::Dispatch { .. } | Command::ActivateHud { .. }
        ) {
            match self.debug_stop(key) {
                Ok(None) => {}
                Ok(Some(_)) => {
                    return Err(RequestError {
                        key,
                        kind: RequestErrorKind::DebugStopped,
                    })
                }
                Err(_) => {
                    return Err(RequestError {
                        key,
                        kind: RequestErrorKind::Busy,
                    })
                }
            }
        }
        if let Command::ProgramStep {
            map_identity,
            expected_input_epoch,
            frame,
            ..
        } = &command
        {
            {
                let debug = self.shared.debugger.try_lock().map_err(|_| RequestError {
                    key,
                    kind: RequestErrorKind::Busy,
                })?;
                if debug
                    .as_ref()
                    .is_some_and(|(run, handle)| *run == key && handle.stop().is_some())
                {
                    return Err(RequestError {
                        key,
                        kind: RequestErrorKind::DebugStopped,
                    });
                }
            }
            let mut input = self.shared.input.try_lock().map_err(|_| {
                let _ = self.shared.input_busy();
                RequestError {
                    key,
                    kind: RequestErrorKind::Busy,
                }
            })?;
            let epoch = self.shared.input_epoch().map_err(|_| RequestError {
                key,
                kind: RequestErrorKind::EpochExhausted,
            })?;
            let slot = input.as_mut().ok_or(RequestError {
                key,
                kind: RequestErrorKind::StaleInput,
            })?;
            slot.synchronize(epoch);
            if slot.key != key
                || slot.map_identity != *map_identity
                || epoch != *expected_input_epoch
                || !self.accepts(key)
            {
                return Err(RequestError {
                    key,
                    kind: RequestErrorKind::StaleInput,
                });
            }
            frame
                .validate_only_against(slot.keys.map())
                .map_err(|_| RequestError {
                    key,
                    kind: RequestErrorKind::InvalidInput,
                })?;
        }
        let sender = if command.priority() {
            &self.controls
        } else {
            &self.commands
        };
        let result = sender
            .as_ref()
            .ok_or(RequestError {
                key,
                kind: RequestErrorKind::Disconnected,
            })?
            .try_send(command)
            .map_err(|e| RequestError {
                key,
                kind: match e {
                    TrySendError::Full(_) => RequestErrorKind::Busy,
                    TrySendError::Disconnected(_) => RequestErrorKind::Disconnected,
                },
            });
        if result.is_ok() {
            if boundary {
                self.boundary_sent.set(true);
            }
            self.wake();
        }
        result
    }
    /// Coalesce full profiles per run, independent of command queue capacity
    /// and the current scene visit.
    pub fn submit_physics_settings(
        &self,
        key: RunKey,
        revision: u64,
        settings: rot_scene::physics_settings::PhysicsSettings,
    ) -> bool {
        if !self.accepts(key)
            || revision <= key.authored_revision
            || self.shared.shutdown.load(Ordering::SeqCst)
        {
            return false;
        }
        {
            let mut slot = self
                .shared
                .physics_settings
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if slot
                .as_ref()
                .is_some_and(|pending| pending.key == key && pending.revision >= revision)
            {
                return false;
            }
            *slot = Some(PendingPhysicsSettings {
                key,
                revision,
                settings,
            });
        }
        self.wake();
        true
    }

    pub fn submit_live_patch(
        &self,
        key: RunKey,
        visit: Option<u64>,
        patch: rot_behavior::LiveComponentPatch,
    ) -> bool {
        if patch.is_empty() || !self.accepts(key) || self.shared.shutdown.load(Ordering::SeqCst) {
            return false;
        }
        {
            let mut slot = self
                .shared
                .live_patch
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            match slot.as_mut() {
                Some(pending) if pending.key == key && pending.visit == visit => {
                    pending.patch.merge(patch);
                }
                Some(pending) if pending.key == key && pending.visit > visit => return false,
                _ => {
                    *slot = Some(PendingLivePatch { key, visit, patch });
                }
            }
        }
        self.wake();
        true
    }
    /// Immediate cancellation is independent of queue capacity; Busy means the
    /// priority Stop acknowledgement/cleanup must be retried with current_key().
    pub fn stop_immediate(
        &mut self,
        generation: u64,
        authored_revision: u64,
        recorded_run: Option<RunKey>,
    ) -> Result<RunKey, RequestError> {
        let advanced = self.advance(generation, authored_revision);
        // Even identity exhaustion cannot prevent cancellation or hide authored display.
        self.shared.cancel.store(true, Ordering::SeqCst);
        if let Ok(mut latest) = self.shared.latest.try_lock() {
            *latest = None;
        }
        self.wake();
        let key = advanced?;
        self.try_request(Command::Stop { key, recorded_run })?;
        Ok(key)
    }
    #[cfg(test)]
    pub fn request_shutdown(&mut self) -> Result<RunKey, RequestError> {
        let advanced = self.advance(self.current.generation, self.current.authored_revision);
        self.shared.shutdown.store(true, Ordering::SeqCst);
        self.shared.cancel.store(true, Ordering::SeqCst);
        self.wake();
        advanced
    }
    /// Filters obsolete acknowledgements before they can mutate editor state.
    pub fn poll_event(&self) -> Result<Event, TryRecvError> {
        loop {
            let event = self.events.try_recv()?;
            self.wake();
            if self.accepts(event.key()) {
                return Ok(event);
            }
        }
    }
    /// At most one latest frame is handed off. A stale frame is never automatic output.
    pub fn take_latest(&self) -> Option<Frame> {
        let mut slot = self.shared.latest.try_lock().ok()?;
        if slot.as_ref().is_some_and(|f| self.accepts(f.key)) {
            slot.take()
        } else {
            None
        }
    }
    pub fn take_script_logs(&self) -> VecDeque<rot_behavior::ScriptLog> {
        let Ok(mut pending) = self.shared.script_logs.try_lock() else {
            return VecDeque::new();
        };
        if pending.0 == self.current.generation {
            std::mem::take(&mut pending.1)
        } else {
            VecDeque::new()
        }
    }

    pub fn present_audio(&self, key: RunKey, at: Instant) {
        if !self.accepts(key) {
            return;
        }
        if let Ok(mut latest) = self.shared.audio_presentation.try_lock() {
            *latest = Some((key, at));
            self.wake();
        }
    }

    pub fn audio_report(&self, key: RunKey) -> Option<AudioReport> {
        if !self.accepts(key) {
            return None;
        }
        let report = self.shared.audio_report.try_lock().ok()?;
        report
            .as_ref()
            .filter(|(owner, _)| *owner == key)
            .map(|(_, report)| report.clone())
    }
    /// Explicit stale inspection if the shared slot has not been consumed. UI should
    /// retain its last accepted Arc itself and label its key after invalidation/failure.
    #[cfg(test)]
    pub fn last_good_frame(&self) -> Option<Frame> {
        self.shared.latest.try_lock().ok()?.clone()
    }
    #[cfg(test)]
    pub fn finished(&mut self) -> bool {
        if self.thread.as_ref().is_some_and(JoinHandle::is_finished) {
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            self.commands = None;
            self.controls = None;
            self.wake = None;
            true
        } else {
            self.thread.is_none()
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.advance(self.current.generation, self.current.authored_revision);
        self.shared.shutdown.store(true, Ordering::SeqCst);
        self.shared.cancel.store(true, Ordering::SeqCst);
        self.wake();
        // Dropping a JoinHandle detaches; the owning thread destroys Engine after cancellation.
        self.commands = None;
        self.controls = None;
        self.wake = None;
        // The process may end next, so wait for the last saves. The thread
        // says so and gives up by itself when the disk does not answer.
        if self.shared.saves_open.load(Ordering::SeqCst) {
            let limit = rot_support::save_writer::LAST_WAIT + Duration::from_secs(5);
            let _ = self.ended.recv_timeout(limit);
        }
    }
}
fn warn_save(warning: String) {
    log::warn!(target: "Save", "{warning}");
}
struct Execution {
    engine: Option<Engine>,
    runtime: Option<Runtime>,
    key: Option<RunKey>,
    playing: bool,
    due: Option<Instant>,
    last_input: Option<Arc<LastConsumedInput>>,
    recording: Option<InputRecording>,
    published_queries: Option<Arc<[rot_behavior::QueryObservation]>>,
    script_profile: Option<Arc<PlayProfile>>,
    start_transition: Option<StartTransition>,
    play_scenes: Option<PlayScenes>,
    scene_visit: Option<Arc<SceneVisit>>,
    physics_revision: Option<u64>,
    ui_start: bool,
    native_hud_action_epoch: Option<u64>,
    limits: Limits,
    audio: AudioOutput,
    audio_enabled: bool,
    audio_last_batch: Option<Arc<rot_behavior::AudioBatch>>,
    teardown_logs: Vec<rot_behavior::ScriptLog>,
    // A cancelled engine result is never published later by the Stop path.
    saves_cancelled: bool,
    /// The window requests recorded in a run, for the Game view.
    window_request: Option<(RunKey, rot_scene::window_settings::WindowRequest)>,
    net: rot_app::NetDriver,
    /// In Simulate, the answers to a script that asked for the network.
    refused_net: Option<Vec<rot_behavior::net::NetEvent>>,
}
impl Execution {
    fn interrupt_recording(&mut self, reason: &'static str) {
        if let Some(recording) = &mut self.recording {
            recording.interrupt(reason);
        }
    }

    fn visit_number(&self) -> Option<u64> {
        self.scene_visit.as_ref().map(|visit| visit.number)
    }

    fn game_paused(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(|runtime| runtime.ui_session().paused)
    }

    // A committed load or quit is serviced at the next control boundary,
    // including a request made by on_start while it opens a paused menu.
    fn waiting_for_menu(&self) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(|run| run.ui_session().paused && !run.has_scene_request())
    }

    fn info(&self) -> Option<RunInfo> {
        let tick = self.runtime.as_ref()?.tick();
        self.key.map(|key| RunInfo { key, tick })
    }

    fn stop_audio(&mut self, shared: &Shared) {
        self.audio.stop();
        self.audio_enabled = false;
        self.audio_last_batch = None;
        *shared
            .audio_report
            .lock()
            .unwrap_or_else(|p| p.into_inner()) = None;
    }

    fn publish_audio(&mut self, shared: &Shared, key: RunKey) {
        if !self.audio_enabled || !active(shared, key) {
            return;
        }
        self.audio
            .set_muted(shared.audio_muted.load(Ordering::Relaxed));
        if let Ok(monitor) = shared.audio_monitor.try_lock() {
            self.audio.set_monitor(&monitor);
        }
        let commit = if let Some(runtime) = &self.runtime {
            self.audio.commit(runtime, Instant::now(), None);
            if let Some(batch) = runtime.audio_batch() {
                self.audio_last_batch = Some(Arc::new(batch.clone()));
            }
            #[cfg(test)]
            if shared.offline_audio.load(Ordering::Relaxed) {
                let frames = f64::from(rot_app::audio::OFFLINE_SAMPLE_RATE) * self.limits.fixed_dt;
                self.audio.render(frames as usize);
            }
            Some(AudioCommit {
                tick: runtime.tick(),
                revision: runtime.commit_revision(),
                scene_visit: self.scene_visit.as_ref().map(|visit| visit.number),
            })
        } else {
            None
        };
        self.report_audio(shared, key, commit);
    }

    fn report_audio(&mut self, shared: &Shared, key: RunKey, commit: Option<AudioCommit>) {
        if !self.audio_enabled || !active(shared, key) {
            return;
        }
        let status = self.audio.status();
        let mut slot = shared
            .audio_report
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        // Changing playback state can republish the same tick with a newer
        // interpolated listener. Keep the input captured for that commit.
        let previous = slot
            .as_mut()
            .filter(|(owner, _)| *owner == key)
            .and_then(|(_, report)| report.committed_mix.take());
        let committed_mix = CommittedAudioMix::capture(previous, commit, &self.audio);
        let report = AudioReport {
            status,
            last_batch: self.audio_last_batch.clone(),
            committed_mix,
            #[cfg(test)]
            muted: self.audio.muted(),
            #[cfg(test)]
            monitor: self.audio.monitor().clone(),
            #[cfg(test)]
            sources: self.audio.source_positions(),
        };
        *slot = Some((key, report));
    }

    /// Hand an accepted tick's saves to the writer thread.
    fn queue_saves(&self) {
        if self.saves_cancelled {
            return;
        }
        if let Some(runtime) = &self.runtime {
            runtime.queue_saves().into_iter().for_each(warn_save);
        }
    }

    /// Wait until every accepted save is written.
    fn finish_saves(&self) {
        if let Some(runtime) = &self.runtime {
            if self.saves_cancelled {
                runtime.settle_saves(warn_save);
            } else {
                runtime.finish_saves(warn_save);
            }
        }
    }

    /// Editor Play keeps what scripts asked of the window and does nothing
    /// with it: the editor's own window is never resized, moved or made
    /// fullscreen, and the game keeps reading the fixed headless window.
    fn record_window_request(&mut self, key: RunKey) {
        let Some(request) = self.runtime.as_mut().and_then(|r| r.take_window_request()) else {
            return;
        };
        let earlier = self
            .window_request
            .filter(|(run, _)| *run == key)
            .map(|(_, request)| request);
        self.window_request = Some((
            key,
            earlier.map_or(request, |earlier| earlier.then(request)),
        ));
    }

    fn publish_net(&mut self) {
        if let Some(runtime) = self.runtime.as_mut() {
            let commands = runtime.take_net_outbox();
            match &mut self.refused_net {
                Some(answers) => simulate::refuse_net(&commands, answers),
                None => self.net.apply(commands),
            }
        }
    }

    fn finish_play(&self) -> Option<(Vec<rot_behavior::ScriptLog>, Option<Diagnostic>)> {
        let (engine, runtime) = self.engine.as_ref().zip(self.runtime.as_ref())?;
        Some(engine.stop_components(runtime))
    }

    fn finish_accepted_play(
        &mut self,
        shared: &Shared,
        key: RunKey,
        recording: Option<RecordedPlay>,
    ) -> Option<StopOutput> {
        let visit = self.visit_number();
        let Some((engine, runtime)) = self.engine.as_mut().zip(self.runtime.as_ref()) else {
            return recording.map(|recording| StopOutput {
                logs: Vec::new(),
                diagnostic: None,
                recording: Some(recording),
            });
        };
        let (output, captured) = script_profile::measure(shared, engine, |engine| {
            Ok::<_, std::convert::Infallible>(engine.stop_components(runtime))
        });
        let output = output.expect("teardown reports its own diagnostic");
        if let Some((epoch, report)) = captured {
            if active(shared, key) && epoch == shared.script_profile_epoch.load(Ordering::Relaxed) {
                let mut exceptional = shared
                    .script_profile_failure
                    .lock()
                    .unwrap_or_else(|error| error.into_inner());
                if exceptional.is_none() {
                    *exceptional = Some(Arc::new(PlayProfile {
                        epoch,
                        key,
                        visit,
                        scene_id: runtime.component_scene().map(|scene| scene.id.clone()),
                        tick: runtime.tick(),
                        previous_tick: runtime.tick(),
                        revision: runtime.commit_revision(),
                        operation: ProfileOperation::Stop,
                        aborted: output.1.is_some(),
                        report,
                    }));
                }
            }
        }
        self.finish_saves();
        Some(StopOutput {
            logs: output.0,
            diagnostic: output.1,
            recording,
        })
    }

    fn publish_script_logs(&mut self, shared: &Shared, key: RunKey) {
        if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
            return;
        }
        let Some(runtime) = self.runtime.as_mut() else {
            return;
        };
        if runtime.script_logs().is_empty() && self.teardown_logs.is_empty() {
            return;
        }
        let mut pending = shared.script_logs.lock().unwrap_or_else(|p| p.into_inner());
        if pending.0 != key.generation {
            pending.0 = key.generation;
            pending.1.clear();
        }
        for log in self
            .teardown_logs
            .drain(..)
            .chain(runtime.take_script_logs())
        {
            if pending.1.len() == crate::console::CAPACITY {
                pending.1.pop_front();
            }
            pending.1.push_back(log);
        }
    }

    fn stage_finish_play(&mut self) {
        if let Some((logs, error)) = self.finish_play() {
            self.teardown_logs.extend(logs);
            if let Some(error) = error {
                log::warn!("{error}");
            }
        }
    }

    fn stop(&mut self, shared: &Shared) {
        self.stop_audio(shared);
        let _ = shared.revoke_input(true);
        self.playing = false;
        self.due = None;
        self.finish_saves();
        self.runtime = None;
        shared.saves_open.store(false, Ordering::SeqCst);
        self.net = Default::default();
        self.teardown_logs.clear();
        self.start_transition = None;
        self.play_scenes = None;
        self.scene_visit = None;
        self.ui_start = false;
        self.key = None;
        self.last_input = None;
        self.recording = None;
        self.published_queries = None;
        self.script_profile = None;
        *shared.input.lock().unwrap_or_else(|p| p.into_inner()) = None;
        if let Some(engine) = self.engine.as_mut() {
            let _ = engine.set_debugger(None);
        }
        *shared.debugger.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *shared.latest.lock().unwrap_or_else(|p| p.into_inner()) = None;
        *shared.live_patch.lock().unwrap_or_else(|p| p.into_inner()) = None;
    }
}
fn active(shared: &Shared, key: RunKey) -> bool {
    shared.epoch.load(Ordering::SeqCst) == key.reset_epoch
        && !shared.shutdown.load(Ordering::SeqCst)
}
fn activate(shared: &Shared, key: RunKey) -> bool {
    if !active(shared, key) {
        return false;
    }
    #[cfg(test)]
    test_gate(&shared.activation_gate);
    shared.cancel.store(false, Ordering::SeqCst);
    // All boundary operations are SeqCst. If Stop's true precedes this false in
    // that total order, Stop's earlier epoch publication must precede the recheck,
    // so we reject and restore true. If Stop follows the recheck, its true is not
    // overwritten here. Acquire/Release alone would not prove that ordering.
    // Hooks remain Relaxed; module/precommit and actor identity gates are SeqCst.
    if !active(shared, key) {
        shared.cancel.store(true, Ordering::SeqCst);
        return false;
    }
    true
}
fn frame(shared: &Shared, execution: &mut Execution, repaint: &Option<Repaint>, state_only: bool) {
    let Some(info) = execution.info() else {
        return;
    };
    if !active(shared, info.key) || shared.cancel.load(Ordering::SeqCst) {
        execution.saves_cancelled = true;
        return;
    }
    execution.publish_script_logs(shared, info.key);
    execution.queue_saves();
    execution.publish_net();
    execution.record_window_request(info.key);
    let runtime = execution
        .runtime
        .as_ref()
        .expect("run info includes runtime");
    if !state_only {
        let observations = runtime.query_observations();
        execution.published_queries = (!observations.is_empty()).then(|| Arc::from(observations));
    }
    let query_observations = execution.published_queries.clone();
    publish_frame(
        shared,
        Frame {
            scene_visit: execution.scene_visit.clone(),
            variables: runtime.variable_snapshot(),
            state: Arc::clone(
                execution
                    .runtime
                    .as_ref()
                    .expect("run info includes runtime")
                    .state(),
            ),
            key: info.key,
            tick: info.tick,
            commit_revision: execution.runtime.as_ref().unwrap().commit_revision(),
            physics_revision: execution.physics_revision,
            physics_debug: runtime
                .physics_debug()
                .filter(|sample| sample.epoch == shared.physics_debug_epoch.load(Ordering::Relaxed))
                .cloned(),
            last_step_commit_revision: execution
                .runtime
                .as_ref()
                .unwrap()
                .last_step_commit_revision(),
            commit_revision_required: runtime.commit_revision_required(),
            command_schema_hash: runtime
                .authoring_snapshot()
                .bindings
                .iter()
                .find(|(_, binding)| binding.target == rot_scene::BindingTarget::Application)
                .and_then(|(id, _)| runtime.command_schema_hash(id))
                .map(str::to_owned),
            authoring: Arc::clone(execution.runtime.as_ref().unwrap().authoring_snapshot()),
            scene: runtime.draw_frame().snapshot(),
            draw_frame: Some(runtime.draw_frame().clone()),
            audio_enabled: execution.audio_enabled,
            audio_sources: runtime
                .draw_frame()
                .audio()
                .map(|_| Arc::new(runtime.audio_source_snapshots())),
            audio_mix: Some(Arc::new(AudioMix {
                mixer: Arc::clone(runtime.audio_mixer()),
                peaks: audio_peaks(shared, &execution.audio),
                reductions: audio_reductions(shared, &execution.audio),
                ducks: audio_ducks(shared, &execution.audio),
                beat: runtime.beat_clock().map(|clock| {
                    let (bar, beat, _) = clock.place();
                    (bar, beat, clock.count.tempo)
                }),
            })),
            component_scene: runtime.component_scene_snapshot(),
            component_transforms: runtime.component_transform_snapshot(),
            component_world_matrices: runtime.world_matrix_snapshot(),
            component_visual_overrides: runtime.visual_overrides_snapshot(),
            component_animators: {
                let snapshots = runtime.animator_snapshots();
                (!snapshots.is_empty()).then(|| Arc::new(snapshots))
            },
            component_ai_controller_states: {
                let states = runtime.ai_controller_states();
                (!states.is_empty()).then(|| Arc::new(states))
            },
            component_behavior_tree_states: {
                let states = runtime.behavior_tree_states();
                (!states.is_empty()).then(|| Arc::new(states))
            },
            component_sprite_states: runtime.sprite_states(),
            net_owners: runtime.net_owners().map(Arc::new),
            net_row: runtime.net_stats().row(),
            quality: Some(runtime.quality()),
            window_request: execution
                .window_request
                .filter(|(key, _)| *key == info.key)
                .map(|(_, request)| request),
            resolved_transform_camera: runtime.transform_camera(),
            input: execution.last_input.clone(),
            recording: execution.recording.as_ref().map(InputRecording::progress),
            cursor: if runtime.ui_session().paused
                || runtime.draw_frame().ui().is_some_and(|ui| ui.has_buttons())
            {
                CursorSettings::default()
            } else {
                runtime.cursor_settings()
            },
            ui_session: rot_scene::game_ui::UiSession {
                tick: runtime.tick(),
                ..runtime.ui_session().clone()
            },
            capture_active: shared.capture_active.load(Ordering::Relaxed),
            active_bindings: Some(runtime.input_bindings()),
            query_observations,
            script_profile: execution
                .script_profile
                .as_ref()
                .filter(|profile| {
                    profile.key == info.key
                        && profile.visit == execution.visit_number()
                        && profile.tick == info.tick
                        && profile.revision == runtime.commit_revision()
                        && profile.epoch == shared.script_profile_epoch.load(Ordering::Relaxed)
                })
                .cloned(),
        },
        repaint,
    );
}

/// Each bus's peak since the last frame; reading resets them.
fn audio_peaks(shared: &Shared, audio: &AudioOutput) -> std::collections::BTreeMap<String, f32> {
    #[cfg(test)]
    if let Some(peaks) = shared
        .test_peaks
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
    {
        return peaks;
    }
    let _ = shared;
    audio.peaks()
}

/// Each compressor's reduction since the last frame; reading resets them.
fn audio_reductions(
    shared: &Shared,
    audio: &AudioOutput,
) -> std::collections::BTreeMap<String, f32> {
    #[cfg(test)]
    if let Some(reductions) = shared
        .test_reductions
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
    {
        return reductions;
    }
    let _ = shared;
    audio.reductions()
}

/// How far each Duck held its bus down since the last frame.
fn audio_ducks(shared: &Shared, audio: &AudioOutput) -> std::collections::BTreeMap<String, f32> {
    #[cfg(test)]
    if let Some(ducks) = shared
        .test_ducks
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
    {
        return ducks;
    }
    let _ = shared;
    audio.ducks()
}

fn publish_frame(shared: &Shared, frame: Frame, repaint: &Option<Repaint>) {
    let mut latest = shared.latest.lock().unwrap_or_else(|p| p.into_inner());
    if active(shared, frame.key) && !shared.cancel.load(Ordering::SeqCst) {
        *latest = Some(frame);
    }
    drop(latest);
    if let Some(notify) = repaint {
        notify();
    }
}
fn reject(
    execution: &Execution,
    key: RunKey,
    operation: Operation,
    message: &'static str,
) -> Event {
    Event::Rejected {
        key,
        operation,
        message,
        last_good: execution.info(),
    }
}
fn prepare_reset_engine(
    execution: &mut Execution,
    shared: &Arc<Shared>,
    limits: &Limits,
    repaint: &Option<Repaint>,
    key: RunKey,
    clips: &Arc<rot_behavior::Clips>,
) -> std::ops::ControlFlow<Option<Event>, (Engine, bool)> {
    use std::ops::ControlFlow::{Break, Continue};
    let _ = shared.revoke_input(true);
    // The next run reads the files this one leaves.
    execution.finish_saves();
    execution.start_transition = None;
    execution.recording = None;
    execution.play_scenes = None;
    execution.scene_visit = None;
    execution.script_profile = None;
    execution.playing = false;
    execution.due = None;
    execution.stop_audio(shared);
    if !activate(shared, key) {
        return Break(None);
    }
    let mut engine = match Engine::with_cancellation(limits.clone(), shared.cancel.clone()) {
        Ok(mut engine) => {
            engine.set_play_players(1, shared.players());
            // The editor's Play takes typed commands from its Console and MCP.
            engine.set_commands_enabled(true);
            engine
        }
        Err(diagnostic) => {
            return Break(Some(Event::Error {
                key,
                operation: Operation::Reset,
                diagnostic,
                last_good: execution.info(),
            }))
        }
    };
    if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
        return Break(None);
    }
    let points = {
        let configured = shared.breakpoints.lock().unwrap_or_else(|p| p.into_inner());
        if configured.0 == key.generation {
            configured.1.clone()
        } else {
            Vec::new()
        }
    };
    let allow_audio = points.is_empty();
    let (session, handle) = if points.is_empty() {
        (None, None)
    } else {
        let weak = Arc::downgrade(shared);
        let notify = repaint.clone();
        let stopped: Repaint = Arc::new(move || {
            if let Some(shared) = weak.upgrade() {
                if active(&shared, key) {
                    let _ = shared.revoke_input(true);
                }
            }
            if let Some(notify) = &notify {
                notify();
            }
        });
        match DebugSession::new(
            DebugRunId::new(key.reset_epoch),
            shared.cancel.clone(),
            points,
            Some(stopped),
        ) {
            Ok((session, handle)) => {
                handle.set_actions(
                    shared
                        .debug_actions
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .clone(),
                );
                (Some(session), Some(handle))
            }
            Err(_) => {
                return Break(Some(reject(
                    execution,
                    key,
                    Operation::Reset,
                    "Invalid breakpoint configuration; repair source/hash/line and Reset.",
                )))
            }
        }
    };
    if let Err(diagnostic) = engine.set_debugger(session) {
        return Break(Some(Event::Error {
            key,
            operation: Operation::Reset,
            diagnostic,
            last_good: execution.info(),
        }));
    }
    // Install first: dropping a replaced client handle disconnects only its
    // former session and cannot cancel the newly attached VM session.
    *shared.debugger.lock().unwrap_or_else(|p| p.into_inner()) = handle.map(|handle| (key, handle));
    engine.set_clips((**clips).clone());
    Continue((engine, allow_audio))
}

struct ResetCommit {
    key: RunKey,
    engine: Engine,
    allow_audio: bool,
    sounds: Sounds,
    physics_revision: Option<u64>,
    profile: Option<(u64, String, rot_behavior::script_profile::Report)>,
}

fn finish_reset(
    execution: &mut Execution,
    shared: &Arc<Shared>,
    repaint: &Option<Repaint>,
    commit: ResetCommit,
    result: Result<Runtime, Diagnostic>,
) -> Option<Event> {
    let ResetCommit {
        key,
        engine,
        allow_audio,
        sounds,
        physics_revision,
        profile,
    } = commit;
    match result {
        Ok(mut runtime) if active(shared, key) && !shared.cancel.load(Ordering::SeqCst) => {
            execution.stage_finish_play();
            if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
                return None;
            }
            let authoring = Arc::clone(runtime.authoring_snapshot());
            let audio_enabled = allow_audio
                && (runtime
                    .component_scene()
                    .is_some_and(|scene| scene.sound_asset_references().uses_sound)
                    || authoring.bindings.values().any(|binding| {
                        binding.enabled
                            && binding
                                .properties
                                .values()
                                .any(|value| matches!(value, rot_scene::PropertyValue::SoundRef(_)))
                    }));
            let mut keys = KeyEventAccumulator::with_bindings(runtime.input_bindings())
                .expect("Reset validated the immutable action map");
            keys.set_pad_connections(shared.pad_slots());
            keys.set_settings(
                *shared
                    .input_settings
                    .lock()
                    .unwrap_or_else(|error| error.into_inner()),
            );
            if let Some(command) = runtime.take_binding_command() {
                keys.binding_command(command);
            }
            shared
                .capture_active
                .store(keys.capture_active(), Ordering::Relaxed);
            let identity = map_identity(keys.map());
            let epoch = shared.input_epoch.load(Ordering::SeqCst);
            {
                let mut input = shared.input.lock().unwrap_or_else(|p| p.into_inner());
                *input = Some(InputSlot {
                    key,
                    map_identity: identity,
                    epoch,
                    claimed: false,
                    keys,
                    typed: VecDeque::new(),
                });
                // A successful Reset installs a fully validated replacement;
                // uncertain poisoned state is never reused for execution.
                shared.input.clear_poison();
            }
            execution.start_transition = shared
                .start_transition
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .take()
                .filter(|(route_key, _)| *route_key == key)
                .map(|(_, route)| route)
                .or_else(|| {
                    let scenes = execution.play_scenes.as_ref()?;
                    scenes.legacy_route(
                        &scenes.initial_file,
                        &scenes.initial_scene,
                        runtime.physics_settings(),
                    )
                });
            execution.native_hud_action_epoch = None;
            execution.engine = Some(engine);
            execution.runtime = Some(runtime);
            let game = execution
                .play_scenes
                .as_ref()
                .and_then(|scenes| scenes.observation.discovery_name());
            execution.refused_net = shared.simulated().then(Vec::new);
            execution.net = game
                .as_deref()
                .filter(|_| execution.refused_net.is_none())
                .map(play_net)
                .unwrap_or_default();
            let conditions = *shared
                .net_conditions
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if let Some(conditions) = conditions {
                execution.net = std::mem::take(&mut execution.net).with_conditions(conditions);
            }
            execution.saves_cancelled = false;
            execution.key = Some(key);
            execution.physics_revision = physics_revision;
            execution.last_input = None;
            execution.script_profile = None;
            if let Some((epoch, _, report)) = profile {
                execution.profile_result(
                    shared,
                    ProfileOperation::Startup,
                    0,
                    false,
                    Some((epoch, report)),
                );
            }
            *shared.live_patch.lock().unwrap_or_else(|p| p.into_inner()) = None;
            if audio_enabled {
                let weak = Arc::downgrade(shared);
                let guard = Arc::new(move || {
                    weak.upgrade().is_some_and(|shared| {
                        active(&shared, key) && !shared.cancel.load(Ordering::SeqCst)
                    })
                });
                #[cfg(test)]
                if shared.offline_audio.load(Ordering::Relaxed) {
                    execution.audio = AudioOutput::offline(Sounds::new());
                }
                execution.audio.reset_scoped(sounds, Some(guard));
                execution
                    .audio
                    .set_muted(shared.audio_muted.load(Ordering::Relaxed));
                execution.audio.set_monitor(
                    &shared
                        .audio_monitor
                        .lock()
                        .unwrap_or_else(|error| error.into_inner()),
                );
                execution.audio.pause(true);
                if let Some(runtime) = &execution.runtime {
                    execution.audio.set_mixer(
                        runtime.audio_mixer(),
                        runtime.ui_session().paused || runtime.time_scale() == 0.0,
                    );
                }
                execution.audio_enabled = true;
                execution.report_audio(shared, key, None);
            }
            frame(shared, execution, repaint, false);
            Some(Event::Reset {
                key,
                run: execution.info().expect("reset committed runtime"),
            })
        }
        Ok(_) => None,
        Err(diagnostic) => {
            if let Some((epoch, scene_id, report)) = profile {
                shared.note_profile(
                    PlayProfile {
                        epoch,
                        key,
                        scene_id: Some(scene_id),
                        visit: None,
                        tick: 0,
                        previous_tick: execution.info().map_or(0, |info| info.tick),
                        revision: 0,
                        operation: ProfileOperation::Startup,
                        aborted: true,
                        report,
                    },
                    &mut execution.script_profile,
                );
            }
            Some(Event::Error {
                key,
                operation: Operation::Reset,
                diagnostic,
                last_good: execution.info(),
            })
        }
    }
}

fn process(
    command: Command,
    execution: &mut Execution,
    shared: &Arc<Shared>,
    limits: &Limits,
    repaint: &Option<Repaint>,
) -> Option<Event> {
    let key = command.key();
    let operation = command.operation();
    if !active(shared, key) {
        return None;
    }
    match command {
        Command::ResetComponent {
            scene,
            mut sounds,
            clips,
            meshes,
            physics,
            ..
        } => {
            let (mut engine, allow_audio) =
                match prepare_reset_engine(execution, shared, limits, repaint, key, &clips) {
                    std::ops::ControlFlow::Continue(candidate) => candidate,
                    std::ops::ControlFlow::Break(event) => return event,
                };
            execution.play_scenes = shared
                .play_scenes
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .take()
                .filter(|(run, _)| *run == key)
                .map(|(_, scenes)| scenes);
            if let Some(scenes) = &execution.play_scenes {
                scenes.give_addressed(&mut engine, &mut sounds);
            }
            engine.set_collision_meshes(meshes);
            engine.set_sound_durations(rot_app::audio::sound_durations(&sounds));
            engine.set_sound_beats(rot_app::audio::sound_beats(&sounds));
            let connected = shared.gamepad_connected();
            let settings = shared
                .audio_settings
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            let gamepad_labels = shared
                .input_settings
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .gamepad_labels;
            let pending_physics = shared.take_physics_settings(key);
            let physics_revision = pending_physics.as_ref().map(|pending| pending.revision);
            let physics = pending_physics.map_or(physics, |pending| Arc::new(pending.settings));
            let session = execution
                .play_scenes
                .as_ref()
                .map_or_else(
                    || rot_behavior::SceneSession::new(Vec::new(), scene.id.clone()),
                    |scenes| {
                        shared.saves_open.store(true, Ordering::SeqCst);
                        let session = rot_behavior::SceneSession::new(
                            scenes.entries.clone(),
                            scenes.initial_file.clone(),
                        )
                        .with_save_store(scenes.saves.clone())
                        .with_time_zone(rot_support::platform::time_zone::local_time_zone())
                        .with_game_variables(
                            &scenes.observation.game_variables().unwrap_or_default(),
                        )
                        .with_shader_values(&scenes.observation.shader_values().unwrap_or_default())
                        .with_quality(
                            scenes
                                .observation
                                .player_window()
                                .map(|player| player.quality_settings())
                                .unwrap_or_default(),
                        );
                        let session = match &scenes.language_assets {
                            Some(assets) => session.with_language_assets(assets.clone()),
                            None => session,
                        };
                        match &scenes.strings {
                            Some(table) => {
                                let session =
                                    session.with_string_table(table.clone()).with_localization(
                                        &scenes
                                            .observation
                                            .player_window()
                                            .map(|player| player.localization.clone())
                                            .unwrap_or_default(),
                                        &table.languages,
                                        rot_support::platform::locale::system_languages(),
                                    );
                                match &scenes.preview_language {
                                    Some(language) => session.with_preview_language(language),
                                    None => session,
                                }
                            }
                            None => session,
                        }
                    },
                )
                .with_audio_settings(settings)
                .with_shared_physics_settings(physics)
                .with_gamepad_labels(gamepad_labels);
            let (result, captured) = script_profile::measure(shared, &mut engine, |engine| {
                engine.reset_component_with_session(
                    &scene,
                    key.authored_revision,
                    connected,
                    session,
                )
            });
            finish_reset(
                execution,
                shared,
                repaint,
                ResetCommit {
                    key,
                    engine,
                    allow_audio,
                    sounds,
                    physics_revision,
                    profile: captured.map(|(epoch, report)| (epoch, scene.id.clone(), report)),
                },
                result,
            )
        }
        Command::ReloadScript {
            scene_id,
            source_id,
            provenance,
            source,
            ..
        } => {
            if execution.key != Some(key) || shared.cancel.load(Ordering::SeqCst) {
                return None;
            }
            let runtime = execution.runtime.as_mut()?;
            if runtime
                .component_scene()
                .is_none_or(|scene| scene.id != scene_id)
            {
                return None;
            }
            let engine = execution.engine.as_mut()?;
            let input_epoch = shared.input_epoch.load(Ordering::SeqCst);
            runtime.observe_gamepad_connection(shared.gamepad_connected());
            let tick = runtime.tick();
            let (result, captured) = script_profile::measure(shared, engine, |engine| {
                if source_id.starts_with("Assets/") {
                    engine.reload_project_module(runtime, source)
                } else {
                    engine.reload_component_file(runtime, &source_id, source)
                }
            });
            execution.profile_result(
                shared,
                ProfileOperation::Reload,
                tick,
                result.is_err(),
                captured,
            );
            let runtime = execution.runtime.as_mut()?;
            if matches!(result, Ok(true)) {
                if active(shared, key) && !shared.cancel.load(Ordering::SeqCst) {
                    let binding_command = runtime.take_binding_command();
                    if binding_command.is_some() {
                        commit_input_bindings(shared, key, input_epoch, None, binding_command);
                    }
                    execution.interrupt_recording("A running script changed during recording.");
                    execution.publish_audio(shared, key);
                    frame(shared, execution, repaint, false);
                } else {
                    execution.saves_cancelled = true;
                }
            }
            Some(Event::ScriptReload {
                key,
                scene_id,
                source_id,
                provenance,
                result,
            })
        }
        #[cfg(test)]
        Command::Reset {
            scene,
            authoring,
            sounds,
            clips,
            ..
        } => {
            if scene.revision != key.authored_revision {
                let _ = shared.revoke_input(true);
                execution.start_transition = None;
                execution.playing = false;
                execution.due = None;
                execution.stop_audio(shared);
                return Some(reject(
                    execution,
                    key,
                    operation,
                    "Reset revision does not match its authored snapshot.",
                ));
            }
            let (mut engine, allow_audio) =
                match prepare_reset_engine(execution, shared, limits, repaint, key, &clips) {
                    std::ops::ControlFlow::Continue(candidate) => candidate,
                    std::ops::ControlFlow::Break(event) => return event,
                };
            let result = engine.reset(&scene, &authoring);
            finish_reset(
                execution,
                shared,
                repaint,
                ResetCommit {
                    key,
                    engine,
                    allow_audio,
                    sounds,
                    physics_revision: None,
                    profile: None,
                },
                result,
            )
        }
        Command::ActivateHud {
            activation,
            expected_scene_id,
            visit,
            native_epoch,
            ..
        } => {
            let terminal = |result| {
                Some(Event::HudActivation {
                    key,
                    activation_id: activation.activation_id,
                    button_id: activation.button_id.clone(),
                    result,
                })
            };
            if execution.key != Some(key) || shared.cancel.load(Ordering::SeqCst) {
                return terminal(Err(
                    "HUD activation requires the current initialized runtime".into(),
                ));
            }
            let debug_stopped = shared
                .debugger
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .as_ref()
                .is_some_and(|(run, handle)| *run == key && handle.stop().is_some());
            if debug_stopped {
                return terminal(Err(
                    "HUD activation cannot run while the debugger is stopped".into(),
                ));
            }
            let displayed_visit = execution.visit_number();
            let Some(runtime) = execution.runtime.as_mut() else {
                return terminal(Err("Reset before activating a HUD button".into()));
            };
            if runtime.scene().id != expected_scene_id || displayed_visit != visit {
                return terminal(Err(
                    "The displayed HUD scene changed. Inspect the current run.".into(),
                ));
            }
            if execution
                .native_hud_action_epoch
                .is_some_and(|epoch| shared.hud_epoch.load(Ordering::SeqCst) != epoch)
            {
                runtime.clear_hud_action();
                execution.native_hud_action_epoch = None;
            }
            #[cfg(test)]
            test_gate(&shared.hud_gate);
            // This is the native cancellation admission boundary. Focus/Escape may
            // revoke queued intent, while an admitted atomic transaction may finish.
            if native_epoch.is_some_and(|epoch| {
                epoch == u64::MAX || shared.hud_epoch.load(Ordering::SeqCst) != epoch
            }) {
                return terminal(Err(
                    "Native HUD activation cancelled before execution".into()
                ));
            }
            use rot_behavior::HudActivationOutcome;
            let mut captured = None;
            let tick = runtime.tick();
            let result = if activation.command_schema_hash.is_empty() {
                runtime.queue_hud_action(&activation).map(|receipt| {
                    execution.native_hud_action_epoch = native_epoch;
                    HudActivationOutcome::Action(receipt)
                })
            } else {
                let (result, report) = script_profile::measure(
                    shared,
                    execution.engine.as_mut().expect("runtime owns engine"),
                    |engine| engine.activate_hud(runtime, &activation),
                );
                captured = report;
                result.map(HudActivationOutcome::Command)
            }
            .map_err(|diagnostic| diagnostic.message.to_string());
            execution.profile_result(
                shared,
                ProfileOperation::Command,
                tick,
                result.is_err(),
                captured,
            );
            if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
                return None;
            }
            if matches!(result, Ok(HudActivationOutcome::Command(_))) {
                execution.interrupt_recording("A HUD command changed the game during recording.");
                frame(shared, execution, repaint, true);
            }
            terminal(result)
        }
        Command::Dispatch {
            binding_id,
            expected_commit_revision,
            command_id,
            arguments,
            ..
        } => {
            if execution.key != Some(key)
                || execution.playing
                || shared.cancel.load(Ordering::SeqCst)
            {
                return Some(reject(
                    execution,
                    key,
                    operation,
                    "Command requires a current paused runtime.",
                ));
            }
            let Some(runtime) = execution.runtime.as_mut() else {
                return Some(reject(
                    execution,
                    key,
                    operation,
                    "Reset before invoking a command.",
                ));
            };
            let tick = runtime.tick();
            let (result, captured) = script_profile::measure(
                shared,
                execution.engine.as_mut().expect("runtime owns engine"),
                |engine| {
                    engine.dispatch_command(
                        runtime,
                        &binding_id,
                        expected_commit_revision,
                        &command_id,
                        &arguments,
                    )
                },
            );
            execution.profile_result(
                shared,
                ProfileOperation::Command,
                tick,
                result.is_err(),
                captured,
            );
            match result {
                Ok(receipt) if active(shared, key) && !shared.cancel.load(Ordering::SeqCst) => {
                    execution.interrupt_recording("A command changed the game during recording.");
                    frame(shared, execution, repaint, true);
                    Some(Event::Command { key, receipt })
                }
                Ok(_) => None,
                Err(diagnostic) => Some(Event::Error {
                    key,
                    operation,
                    diagnostic,
                    last_good: execution.info(),
                }),
            }
        }
        Command::GameUi {
            scene_id,
            visit,
            input,
            ..
        } => {
            if execution.key != Some(key)
                || shared.simulated()
                || execution.visit_number() != visit
                || execution
                    .runtime
                    .as_ref()
                    .is_none_or(|runtime| runtime.draw_frame().scene().id != scene_id)
                || shared.cancel.load(Ordering::SeqCst)
            {
                return None;
            }
            if input == rot_scene::game_ui::UiInput::CancelCapture {
                if let Some(slot) = shared
                    .input
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .as_mut()
                {
                    slot.keys.cancel_capture();
                }
                shared.capture_active.store(false, Ordering::Relaxed);
            }
            let devices = InputDevices {
                gamepad_connected: shared.gamepad_connected(),
                binding_change: None,
                mouse_motion: [0.0; 3],
                game_screen: shared.game_screen(),
                safe_area: shared.safe_area(),
                device: None,
            };
            dispatch_game_ui(execution, shared, repaint, input, devices)
        }
        Command::Invalidate { .. } => {
            execution.recording = None;
            let _ = shared.revoke_input(true);
            execution.playing = false;
            execution.due = None;
            execution.stop_audio(shared);
            *shared.live_patch.lock().unwrap_or_else(|p| p.into_inner()) = None;
            Some(Event::State {
                key,
                state: State::Invalidated,
                last_good: execution.info(),
                stop_output: None,
            })
        }
        Command::Stop { recorded_run, .. } => {
            let recording = execution.recording.take().and_then(|recording| {
                let origin = recording.key;
                (recorded_run == Some(origin)
                    && execution.key == Some(origin)
                    && key.generation == origin.generation
                    && origin.reset_epoch.checked_add(1) == Some(key.reset_epoch))
                .then(|| recording.finish())
            });
            let stop_output = execution.finish_accepted_play(shared, key, recording);
            execution.stop(shared);
            Some(Event::State {
                key,
                state: State::Stopped,
                last_good: None,
                stop_output,
            })
        }
        Command::ProgramStep {
            expected_tick,
            map_identity,
            expected_input_epoch,
            frame,
            ..
        } => {
            if execution.key != Some(key)
                || shared.cancel.load(Ordering::SeqCst)
                || execution
                    .runtime
                    .as_ref()
                    .is_none_or(|runtime| runtime.tick() != expected_tick)
                || execution.playing
                || execution.waiting_for_menu()
            {
                return Some(reject(execution, key, operation, "Programmatic Step requires the exact paused run and expected tick; no state was changed."));
            }
            {
                let debugger = shared.debugger.lock().unwrap_or_else(|p| p.into_inner());
                if debugger
                    .as_ref()
                    .is_some_and(|(run, handle)| *run == key && handle.stop().is_some())
                {
                    return Some(reject(
                        execution,
                        key,
                        operation,
                        "Programmatic Step cannot run while the debugger is stopped.",
                    ));
                }
            }
            let admitted = {
                let mut input = match shared.input.lock() {
                    Ok(input) => input,
                    Err(_) => {
                        let _ = shared.revoke_input(true);
                        execution.playing = false;
                        execution.due = None;
                        return Some(reject(
                            execution,
                            key,
                            Operation::Step,
                            "Input state is unavailable; Reset before continuing.",
                        ));
                    }
                };
                let epoch = shared.input_epoch.load(Ordering::SeqCst);
                let Some(slot) = input.as_mut() else {
                    return Some(reject(
                        execution,
                        key,
                        operation,
                        "Accepted action map is unavailable; Reset is required.",
                    ));
                };
                slot.synchronize(epoch);
                if epoch == u64::MAX
                    || epoch != expected_input_epoch
                    || slot.key != key
                    || slot.map_identity != map_identity
                    || slot.claimed
                {
                    return Some(reject(execution, key, operation, "Programmatic input run/map/epoch is stale or physical input owns this run."));
                }
                let normalized = match frame.validate_against(slot.keys.map()) {
                    Ok(frame) => frame,
                    Err(_) => {
                        return Some(reject(
                            execution,
                            key,
                            operation,
                            "Programmatic input is invalid for the accepted action map.",
                        ))
                    }
                };
                if shared.input_epoch.load(Ordering::SeqCst) != epoch || !active(shared, key) {
                    return Some(reject(
                        execution,
                        key,
                        operation,
                        "Programmatic input ownership changed before admission.",
                    ));
                }
                AdmittedInput {
                    frame: normalized.into_frame(),
                    position: None,
                    devices: InputDevices::default(),
                    map_identity,
                    epoch,
                    origin: InputOrigin::Programmatic,
                }
            };
            step_with_admitted(execution, shared, repaint, admitted)
        }
        Command::Play { .. }
        | Command::RecordPlay { .. }
        | Command::Pause { .. }
        | Command::Step { .. } => {
            if execution.key != Some(key)
                || execution.runtime.is_none()
                || shared.cancel.load(Ordering::SeqCst)
            {
                return Some(reject(
                    execution,
                    key,
                    operation,
                    "Runtime is stale or absent; Reset is required.",
                ));
            }
            match operation {
                Operation::Play => {
                    if let Command::RecordPlay {
                        case_bytes,
                        expected_physics,
                        ..
                    } = command
                    {
                        let runtime = execution.runtime.as_ref()?;
                        if execution.playing
                            || execution.recording.is_some()
                            || runtime.tick() != 0
                            || runtime.commit_revision() != 0
                            || case_bytes > rot_behavior::play_check::MAX_CASE_BYTES
                        {
                            return Some(reject(execution, key, operation,
                                "Recording requires a fresh Play run and a draft that fits the case limit."));
                        }
                        if runtime.physics_settings() != expected_physics.as_ref() {
                            return Some(reject(
                                execution,
                                key,
                                operation,
                                "The Play run started with different physics settings from the check draft.",
                            ));
                        }
                        execution.recording = Some(InputRecording::new(key, case_bytes));
                    }
                    execution.audio.pause(false);
                    execution.publish_audio(shared, key);
                    if !execution.playing {
                        execution.playing = true;
                        execution.due = (!execution.waiting_for_menu())
                            .then(|| Instant::now() + Duration::from_secs_f64(limits.fixed_dt));
                    }
                    let input_epoch = shared.input_epoch.load(Ordering::SeqCst);
                    if execution.runtime.is_some() && input_epoch != u64::MAX {
                        shared.input_enabled.store(true, Ordering::SeqCst);
                        if shared.input_epoch.load(Ordering::SeqCst) != input_epoch
                            || !active(shared, key)
                            || shared.cancel.load(Ordering::SeqCst)
                        {
                            shared.input_enabled.store(false, Ordering::SeqCst);
                        }
                    }
                    Some(Event::State {
                        key,
                        state: State::Playing,
                        last_good: execution.info(),
                        stop_output: None,
                    })
                }
                Operation::Pause => {
                    let _ = shared.revoke_input(true);
                    execution.playing = false;
                    execution.due = None;
                    execution.audio.pause(true);
                    execution.report_audio(shared, key, None);
                    Some(Event::State {
                        key,
                        state: State::Paused,
                        last_good: execution.info(),
                        stop_output: None,
                    })
                }
                Operation::Step => {
                    if execution.waiting_for_menu() {
                        return Some(reject(
                            execution,
                            key,
                            operation,
                            "Resume from the game menu before stepping.",
                        ));
                    }
                    let _ = shared.revoke_input(true);
                    execution.playing = false;
                    execution.due = None;
                    execution.audio.pause(true);
                    execution.publish_audio(shared, key);
                    step(execution, shared, repaint)
                }
                _ => unreachable!(),
            }
        }
    }
}
fn step(
    execution: &mut Execution,
    shared: &Arc<Shared>,
    repaint: &Option<Repaint>,
) -> Option<Event> {
    let key = execution.key?;
    #[cfg(test)]
    test_gate(&shared.input_gate);
    let admitted = {
        let mut input = match shared.input.lock() {
            Ok(input) => input,
            Err(_) => {
                let _ = shared.revoke_input(true);
                execution.playing = false;
                execution.due = None;
                return Some(reject(
                    execution,
                    key,
                    Operation::Step,
                    "Input state is unavailable; Reset before continuing.",
                ));
            }
        };
        let mut epoch = shared.input_epoch.load(Ordering::SeqCst);
        let slot = input.as_mut()?;
        slot.synchronize(epoch);
        if slot.key != key {
            return None;
        }
        let mut native = execution.playing
            && shared.input_enabled.load(Ordering::SeqCst)
            && epoch != u64::MAX
            && slot.claimed;
        if !native && slot.claimed {
            slot.keys.cancel();
            slot.claimed = false;
        }
        let mut snapshot = slot.keys.take_snapshot();
        let mut typed = ActionFrame::default();
        typed_commands::admit(&mut slot.typed, &mut typed);
        // Revocation does not wait for this mutex. Its last epoch read is
        // admission's linearization point; a later revoke affects later ticks.
        let final_epoch = shared.input_epoch.load(Ordering::SeqCst);
        if native && (final_epoch != epoch || !shared.input_enabled.load(Ordering::SeqCst)) {
            slot.synchronize(final_epoch);
            slot.keys.cancel();
            slot.claimed = false;
            snapshot = slot.keys.take_snapshot();
            epoch = final_epoch;
            native = false;
        }
        AdmittedInput {
            position: slot.keys.mouse_position(),
            devices: InputDevices {
                gamepad_connected: shared.gamepad_connected(),
                binding_change: slot.keys.take_devices().binding_change,
                mouse_motion: snapshot.mouse_motion(),
                game_screen: shared.game_screen(),
                safe_area: shared.safe_area(),
                device: None,
            },
            frame: {
                let mut frame = snapshot.into_frame();
                frame.0.extend(typed.0);
                frame
            },
            map_identity: slot.map_identity,
            epoch,
            origin: if native {
                InputOrigin::Native
            } else {
                InputOrigin::Neutral
            },
        }
    };
    step_with_admitted(execution, shared, repaint, admitted)
}
fn commit_input_bindings(
    shared: &Shared,
    key: RunKey,
    epoch: u64,
    change: Option<BindingChange>,
    command: Option<BindingCommand>,
) {
    if change.is_none() && command.is_none() {
        return;
    }
    let mut input = shared.input.lock().unwrap_or_else(|err| err.into_inner());
    let Some(slot) = input.as_mut().filter(|slot| slot.key == key) else {
        return;
    };
    slot.synchronize(shared.input_epoch.load(Ordering::SeqCst));
    if let Some(change) = change {
        slot.keys.commit_binding_change(change);
    }
    if let Some(command) =
        command.filter(|cmd| *cmd == BindingCommand::Reset || slot.epoch == epoch)
    {
        slot.keys.binding_command(command);
    }
    slot.map_identity = map_identity(slot.keys.map());
    shared
        .capture_active
        .store(slot.keys.capture_active(), Ordering::Relaxed);
}

fn dispatch_game_ui(
    execution: &mut Execution,
    shared: &Arc<Shared>,
    repaint: &Option<Repaint>,
    input: rot_scene::game_ui::UiInput,
    devices: InputDevices,
) -> Option<Event> {
    let key = execution.key?;
    let epoch = shared.input_epoch.load(Ordering::SeqCst);
    let runtime = execution.runtime.as_mut()?;
    let was_paused = runtime.ui_session().paused;
    let was_frozen = runtime.time_scale() == 0.0;
    let tick = runtime.tick();
    let (result, captured) =
        script_profile::measure(shared, execution.engine.as_mut()?, |engine| {
            engine.dispatch_game_ui(runtime, &input, &devices)
        });
    execution.profile_result(
        shared,
        ProfileOperation::Ui,
        tick,
        result.is_err(),
        captured,
    );
    let runtime = execution.runtime.as_mut()?;
    if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
        execution.saves_cancelled |= matches!(result, Ok(true));
        return None;
    }
    match result {
        Ok(false) => return None,
        Err(diagnostic) => {
            return Some(Event::Error {
                key,
                operation: Operation::Command,
                diagnostic,
                last_good: execution.info(),
            })
        }
        Ok(true) => {}
    }
    let paused = runtime.ui_session().paused;
    let effect = runtime.take_ui_effect();
    if effect.quit {
        execution.publish_script_logs(shared, key);
        let stop_output = execution.finish_accepted_play(shared, key, None);
        execution.stop(shared);
        return Some(Event::State {
            key,
            state: State::Stopped,
            last_good: None,
            stop_output,
        });
    }
    if paused != was_paused || was_frozen != (runtime.time_scale() == 0.0) {
        if let Ok(mut input) = shared.input.lock() {
            if let Some(slot) = input.as_mut().filter(|slot| slot.key == key) {
                slot.keys.cancel();
            }
        }
        execution.due = (execution.playing && !paused)
            .then(|| Instant::now() + Duration::from_secs_f64(execution.limits.fixed_dt));
    }
    let command = runtime.take_binding_command();
    commit_input_bindings(shared, key, epoch, devices.binding_change, command);
    if let Some(request) = runtime.take_scene_request() {
        return handle_scene_request(execution, shared, repaint, request, None);
    }
    execution.interrupt_recording("A Game UI action changed the game during recording.");
    execution.publish_audio(shared, key);
    frame(shared, execution, repaint, false);
    if effect.start && execution.start_transition.is_some() {
        execution.ui_start = true;
        let was_playing = execution.playing;
        execution.playing = true;
        shared.input_enabled.store(true, Ordering::SeqCst);
        execution.due = Some(Instant::now());
        if !was_playing {
            return Some(Event::State {
                key,
                state: State::Playing,
                last_good: execution.info(),
                stop_output: None,
            });
        }
    }
    None
}

fn step_with_admitted(
    execution: &mut Execution,
    shared: &Arc<Shared>,
    repaint: &Option<Repaint>,
    mut admitted: AdmittedInput,
) -> Option<Event> {
    let key = execution.key?;
    #[cfg(test)]
    test_gate(&shared.admission_gate);
    if !active(shared, key) {
        return None;
    }
    let mut submitted_frame_hash = None;
    if let Some(runtime) = execution.runtime.as_mut() {
        if execution
            .native_hud_action_epoch
            .take()
            .is_some_and(|epoch| shared.hud_epoch.load(Ordering::SeqCst) != epoch)
        {
            runtime.clear_hud_action();
        }
        if runtime.has_hud_action() && admitted.origin == InputOrigin::Programmatic {
            submitted_frame_hash = Some(
                Sha256::digest(
                    serde_json::to_vec(&admitted.frame).expect("validated input frame serializes"),
                )
                .into(),
            );
        }
        runtime.merge_hud_action(&mut admitted.frame);
    }
    if let Some(request) = execution.runtime.as_mut()?.take_scene_request() {
        return handle_scene_request(
            execution,
            shared,
            repaint,
            request,
            Some((&admitted, submitted_frame_hash)),
        );
    }
    if let Some(event) =
        transition_on_press(execution, shared, repaint, &admitted, submitted_frame_hash)
    {
        return Some(event);
    }
    if !active(shared, key) {
        return None;
    }
    let was_playing = execution.playing;
    let runtime = execution.runtime.as_mut()?;
    runtime.set_net_inbox(match &mut execution.refused_net {
        Some(answers) => std::mem::take(answers),
        None => execution.net.poll(),
    });
    let previous_tick = runtime.tick();
    runtime.configure_physics_debug(shared.physics_debug_epoch.load(Ordering::Relaxed));
    let (result, captured) =
        script_profile::measure(shared, execution.engine.as_mut()?, |engine| {
            engine.step_with_device_input(
                runtime,
                &admitted.frame,
                admitted.position,
                &admitted.devices,
            )
        });
    execution.profile_result(
        shared,
        ProfileOperation::Step,
        previous_tick,
        result.is_err(),
        captured,
    );
    if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
        execution.saves_cancelled |= result.is_ok();
        return None;
    }
    match result {
        Ok(()) => {
            #[cfg(test)]
            test_gate(&shared.tick_commit_gate);
            let binding_command = execution.runtime.as_mut()?.take_binding_command();
            let binding_changed = execution.recording.is_some()
                && (admitted.devices.binding_change.is_some()
                    || matches!(binding_command, Some(BindingCommand::Reset)));
            commit_input_bindings(
                shared,
                key,
                admitted.epoch,
                admitted.devices.binding_change.take(),
                binding_command,
            );
            if let Some(request) = execution.runtime.as_mut()?.take_scene_request() {
                return handle_scene_request(
                    execution,
                    shared,
                    repaint,
                    request,
                    Some((&admitted, submitted_frame_hash)),
                );
            }
            let receipt = InputReceipt {
                map_identity: admitted.map_identity,
                frame_hash: Sha256::digest(
                    serde_json::to_vec(&admitted.frame).expect("validated input frame serializes"),
                )
                .into(),
                tick: execution.runtime.as_ref()?.tick(),
                submitted_frame_hash,
                input_epoch: admitted.epoch,
                origin: admitted.origin,
            };
            if let Some(recording) = &mut execution.recording {
                // The accepted tick commits to both the recording and last_input.
                if binding_changed {
                    recording.interrupt("The input bindings changed during recording.");
                } else {
                    recording.push(&admitted.frame);
                }
            }
            execution.last_input = Some(Arc::new(LastConsumedInput {
                receipt,
                frame: admitted.frame,
            }));
            let pause = execution
                .engine
                .as_ref()
                .is_some_and(Engine::take_debug_pause_requested);
            if pause {
                let _ = shared.revoke_input(true);
                execution.playing = false;
                execution.due = None;
            }
            if pause {
                execution.audio.pause(true);
            }
            if execution.game_paused() {
                execution.due = None;
            }
            execution.publish_audio(shared, key);
            frame(shared, execution, repaint, false);
            if pause && was_playing {
                return Some(Event::State {
                    key,
                    state: State::Paused,
                    last_good: execution.info(),
                    stop_output: None,
                });
            }
            Some(Event::Step {
                key,
                run: execution.info().expect("step retains runtime"),
                input: receipt,
            })
        }
        Err(diagnostic) => {
            execution.interrupt_recording("A fixed tick failed during recording.");
            let _ = shared.revoke_input(true);
            execution.playing = false;
            execution.due = None;
            execution.stop_audio(shared);
            Some(Event::Error {
                key,
                operation: Operation::Step,
                diagnostic,
                last_good: execution.info(),
            })
        }
    }
}
fn apply_pending_physics_settings(
    execution: &mut Execution,
    shared: &Shared,
    repaint: &Option<Repaint>,
) {
    let Some(key) = execution.key else { return };
    if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
        return;
    }
    let Some(pending) = shared.take_physics_settings(key) else {
        return;
    };
    if execution
        .physics_revision
        .is_some_and(|revision| revision >= pending.revision)
    {
        return;
    }
    let Some(runtime) = &mut execution.runtime else {
        return;
    };
    let changed = runtime.set_physics_settings(pending.settings);
    execution.physics_revision = Some(pending.revision);
    if changed {
        execution.interrupt_recording("The physics settings changed during recording.");
    }
    frame(shared, execution, repaint, true);
}

fn apply_pending_live_patch(
    execution: &mut Execution,
    shared: &Arc<Shared>,
    repaint: &Option<Repaint>,
) -> Option<Event> {
    let key = execution.key?;
    if !active(shared, key) || shared.cancel.load(Ordering::SeqCst) {
        return None;
    }
    // This runs on every pass of the worker loop. Debugger controls use try_lock
    // and answer Busy while this thread holds the debugger lock, so a pass with
    // nothing to apply must not take it.
    if shared
        .live_patch
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .is_none()
    {
        return None;
    }
    let debug_stopped = shared
        .debugger
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .is_some_and(|(run, handle)| *run == key && handle.stop().is_some());
    if debug_stopped {
        return None;
    }
    let patch = {
        let mut slot = shared.live_patch.lock().unwrap_or_else(|p| p.into_inner());
        match slot.take() {
            Some(pending) if pending.key == key && pending.visit == execution.visit_number() => {
                pending.patch
            }
            Some(_) => return None,
            None => return None,
        }
    };
    let runtime = execution.runtime.as_mut()?;
    let engine = execution.engine.as_mut()?;
    match engine.apply_live_patch(runtime, &patch) {
        Ok(true) => {
            if active(shared, key) && !shared.cancel.load(Ordering::SeqCst) {
                execution
                    .interrupt_recording("A live scene edit changed the game during recording.");
                execution.publish_audio(shared, key);
                frame(shared, execution, repaint, false);
            }
            None
        }
        Ok(false) => None,
        Err(diagnostic) => {
            let _ = shared.revoke_input(true);
            execution.playing = false;
            execution.due = None;
            execution.stop_audio(shared);
            Some(Event::Error {
                key,
                operation: Operation::Command,
                diagnostic,
                last_good: execution.info(),
            })
        }
    }
}

fn next_due(scheduled: Instant, finished: Instant, dt: Duration) -> Instant {
    let next = scheduled + dt;
    if next > finished {
        next
    } else {
        finished + dt
    }
}
fn run(
    limits: Limits,
    shared: Arc<Shared>,
    commands: Receiver<Command>,
    controls: Receiver<Command>,
    wake: Receiver<()>,
    events: SyncSender<Event>,
    repaint: Option<Repaint>,
) {
    debug_assert_eq!(
        MAX_CATCHUP_TICKS, 1,
        "reactor deliberately executes one due tick per loop"
    );
    let mut execution = Execution {
        engine: None,
        runtime: None,
        key: None,
        playing: false,
        due: None,
        last_input: None,
        recording: None,
        published_queries: None,
        script_profile: None,
        start_transition: None,
        play_scenes: None,
        scene_visit: None,
        physics_revision: None,
        ui_start: false,
        native_hud_action_epoch: None,
        limits: limits.clone(),
        audio: AudioOutput::default(),
        audio_enabled: false,
        audio_last_batch: None,
        teardown_logs: Vec::new(),
        saves_cancelled: false,
        window_request: None,
        net: Default::default(),
        refused_net: None,
    };
    let mut pending: Option<Event> = None;
    let mut net_serviced = Instant::now();
    let mut memory_answered = 0;
    loop {
        if shared.shutdown.load(Ordering::SeqCst) {
            let _ = execution.finish_play();
            execution.finish_saves();
            break;
        }
        // A memory snapshot is read only when the Profiler asks for one.
        let memory_request = shared.memory_request.load(Ordering::Acquire);
        if memory_request != memory_answered {
            memory_answered = memory_request;
            let mut rows = execution
                .engine
                .as_ref()
                .map(rot_app::memory_snapshot::engine_rows)
                .unwrap_or_default();
            let run = execution.runtime.as_ref();
            rows.extend(
                run.into_iter()
                    .flat_map(rot_app::memory_snapshot::address_rows),
            );
            *shared
                .memory_reply
                .lock()
                .unwrap_or_else(|p| p.into_inner()) = Some((memory_request, rows));
            if let Some(notify) = &repaint {
                notify();
            }
        }
        if execution.key.is_some_and(|key| !active(&shared, key)) {
            execution.playing = false;
            execution.due = None;
            if execution.audio_enabled {
                execution.stop_audio(&shared);
            }
        }
        let presentation = shared
            .audio_presentation
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some((key, at)) = presentation {
            if execution.playing
                && execution.audio_enabled
                && execution.key == Some(key)
                && active(&shared, key)
            {
                if let Some(runtime) = &execution.runtime {
                    execution.audio.frame(runtime.draw_frame(), at);
                }
            }
        }
        if pending
            .as_ref()
            .is_some_and(|event| !active(&shared, event.key()))
        {
            pending = None;
        }
        // Priority boundaries remain serviceable even when mandatory ack output is full.
        if pending.is_none() {
            if let Ok(command) = controls.try_recv() {
                pending = process(command, &mut execution, &shared, &limits, &repaint);
                // Wake tokens coalesce. A stale priority entry must not consume
                // the only wake and strand a newer entry behind a blocking wait.
                continue;
            }
        }
        if let Some(event) = pending.take() {
            match events.try_send(event) {
                Ok(()) => {
                    if let Some(notify) = &repaint {
                        notify();
                    }
                }
                Err(TrySendError::Full(event)) => {
                    pending = Some(event);
                    #[cfg(test)]
                    test_gate(&shared.ack_full_gate);
                }
                Err(TrySendError::Disconnected(_)) => break,
            }
        }
        if pending.is_none() {
            apply_pending_physics_settings(&mut execution, &shared, &repaint);
            match commands.try_recv() {
                Ok(command) => {
                    pending = process(command, &mut execution, &shared, &limits, &repaint);
                    continue;
                }
                Err(TryRecvError::Disconnected) => break,
                Err(TryRecvError::Empty) => {}
            }
            if let Some(event) = apply_pending_live_patch(&mut execution, &shared, &repaint) {
                pending = Some(event);
                continue;
            }
            if execution.game_paused()
                || execution.runtime.as_ref().is_some_and(|runtime| {
                    runtime.draw_frame().ui().is_some_and(|ui| ui.has_buttons())
                })
            {
                let devices = shared.input.lock().ok().and_then(|mut input| {
                    let slot = input.as_mut()?;
                    slot.synchronize(shared.input_epoch.load(Ordering::SeqCst));
                    let devices = slot.keys.take_devices();
                    devices.binding_change.is_some().then_some(devices)
                });
                if let Some(devices) = devices {
                    pending = dispatch_game_ui(
                        &mut execution,
                        &shared,
                        &repaint,
                        rot_scene::game_ui::UiInput::BindingChange,
                        devices,
                    );
                    continue;
                }
            }
            // Prompts in a paused menu follow the player too; a game that
            // ticks reads the device from its next frame, and so does a
            // recording once it goes on.
            if execution.game_paused() && execution.recording.is_none() {
                let device = shared.input.lock().ok().and_then(|mut input| {
                    let slot = input.as_mut()?;
                    slot.synchronize(shared.input_epoch.load(Ordering::SeqCst));
                    slot.claimed.then(|| slot.keys.input_device())
                });
                let current = execution.runtime.as_ref().map(Runtime::input_device);
                if let Some(device) = device.filter(|device| current != Some(*device)) {
                    let devices = InputDevices {
                        gamepad_connected: shared.gamepad_connected(),
                        game_screen: shared.game_screen(),
                        safe_area: shared.safe_area(),
                        device: Some(device),
                        ..InputDevices::default()
                    };
                    pending = dispatch_game_ui(
                        &mut execution,
                        &shared,
                        &repaint,
                        rot_scene::game_ui::UiInput::DeviceChange,
                        devices,
                    );
                    continue;
                }
            }
            if execution.playing && execution.due.is_some_and(|due| due <= Instant::now()) {
                let scheduled = execution.due.expect("due tick checked above");
                if let Some(event) = step(&mut execution, &shared, &repaint) {
                    if !matches!(event, Event::Step { .. }) {
                        pending = Some(event);
                    }
                }
                if execution.playing && !execution.waiting_for_menu() {
                    execution.due = Some(next_due(
                        scheduled,
                        Instant::now(),
                        Duration::from_secs_f64(limits.fixed_dt),
                    ));
                }
                continue;
            }
        }
        // A coalesced wake handles commands, priority boundaries, output capacity
        // and shutdown. Paused/no-pending work blocks rather than polling/spinning.
        if pending.is_some() || !execution.playing || execution.due.is_none() {
            #[cfg(test)]
            test_gate(&shared.park_gate);
            if !park(&wake, &mut execution.net, &mut net_serviced) {
                break;
            }
        } else {
            let timeout = execution
                .due
                .unwrap_or_else(Instant::now)
                .saturating_duration_since(Instant::now());
            match wake.recv_timeout(timeout) {
                Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    execution.stop(&shared);
    // Engine and all Lua handles drop here, on this owning thread.
}

/// Waits for a wake while the game does not tick. A game in a network
/// session is serviced at least every `SERVICE_INTERVAL` meanwhile, so a
/// paused game keeps its peers; with no session this blocks until woken.
/// False once the wake channel has closed.
fn park(wake: &Receiver<()>, net: &mut rot_app::NetDriver, serviced: &mut Instant) -> bool {
    if !net.in_session() {
        return wake.recv().is_ok();
    }
    let wait = rot_app::SERVICE_INTERVAL.saturating_sub(serviced.elapsed());
    if let Err(mpsc::RecvTimeoutError::Disconnected) = wake.recv_timeout(wait) {
        return false;
    }
    if serviced.elapsed() >= rot_app::SERVICE_INTERVAL {
        net.service();
        *serviced = Instant::now();
    }
    true
}

/// Play finds and is found by built copies of the same project. Tests
/// never search or announce beyond this process.
fn play_net(game: &str) -> rot_app::NetDriver {
    if cfg!(test) {
        rot_app::NetDriver::default()
    } else {
        rot_app::NetDriver::new(rot_app::Discovery::for_game(game))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_behavior::{DiagnosticCode, LANGUAGE_ID};
    use rot_scene::{BehaviorBinding, BehaviorSource, Object, PropertyValue};
    use std::collections::BTreeMap;

    #[test]
    fn republishing_a_commit_keeps_its_listener_until_the_next_commit() {
        use rot_scene::component_scene::{TransformCameraPose, TransformProjection};

        let frame = |x| {
            rot_scene::SceneDrawFrame::new(Scene::empty("listener"), None).with_transform_camera(
                Some(TransformCameraPose {
                    eye: [x, 0.0, 0.0],
                    forward: [0.0, 0.0, -1.0],
                    up: [0.0, 1.0, 0.0],
                    projection: TransformProjection::Perspective {
                        vertical_fov_degrees: 60.0,
                    },
                    aspect_ratio: None,
                    clip: None,
                }),
            )
        };
        let commit = AudioCommit {
            tick: 1,
            revision: 1,
            scene_visit: None,
        };
        let mut output = AudioOutput::default();
        output.frame(&frame(1.0), Instant::now());
        let first = CommittedAudioMix::capture(None, Some(commit), &output);

        output.frame(&frame(2.0), Instant::now());
        let paused = CommittedAudioMix::capture(first, None, &output);
        let resumed = CommittedAudioMix::capture(paused, Some(commit), &output);
        assert_eq!(
            resumed.as_ref().unwrap().snapshot.listener_position,
            Some([1.0, 0.0, 0.0])
        );

        let next = AudioCommit {
            revision: 2,
            ..commit
        };
        let captured = CommittedAudioMix::capture(resumed, Some(next), &output).unwrap();
        assert_eq!(captured.snapshot.listener_position, Some([2.0, 0.0, 0.0]));
    }

    fn fixture(fail: bool) -> (Arc<Scene>, Arc<Authoring>) {
        let mut scene = Scene::empty("worker-test");
        scene.objects = ["a", "b"].map(|id| Object::cube(id, None)).into();
        let mut authoring = Authoring::default();
        authoring.sources.insert("source".into(),BehaviorSource{label:None,language_id:LANGUAGE_ID.into(),host_api_version:1,text:"return {update=function(o,p,dt) o.translation[1]=o.translation[1]+dt; if p.fail and dt>0 then local bad=nil+1 end; return o end}".into()});
        for id in ["a", "b"] {
            authoring.bindings.insert(
                format!("binding-{id}"),
                BehaviorBinding {
                    target: rot_scene::BindingTarget::Object(id.into()),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                    source_id: "source".into(),
                    enabled: true,
                    properties: BTreeMap::from([(
                        "fail".into(),
                        PropertyValue::Bool(fail && id == "b"),
                    )]),
                },
            );
        }
        (Arc::new(scene), Arc::new(authoring))
    }
    fn worker(limits: Limits) -> (Worker, Receiver<()>) {
        let (notify, pulses) = mpsc::sync_channel(1);
        let repaint: Repaint = Arc::new(move || {
            let _ = notify.try_send(());
        });
        (
            Worker::start_with_limits(limits, Some(repaint)).unwrap(),
            pulses,
        )
    }
    fn hud_fixture() -> (Arc<Scene>, Arc<Authoring>) {
        let (scene, _) = fixture(false);
        let mut authoring = Authoring::default();
        authoring.sources.insert("app".into(), BehaviorSource {
            label: None, language_id: LANGUAGE_ID.into(), host_api_version: 5,
            text: "return { initialize=function(p,h) return {state={count=1}} end, command=function(n,a,p,h) if n=='fail' then error('intent failure') end return {state={count=h.state('count')+1}} end, update=function(o,p,dt,h) return {} end }".into(),
        });
        authoring.bindings.insert(
            "app".into(),
            BehaviorBinding {
                target: rot_scene::BindingTarget::Application,
                source_id: "app".into(),
                enabled: true,
                properties: BTreeMap::new(),
                state_defaults: BTreeMap::from([(
                    "count".into(),
                    rot_scene::StateValue::Number(0.0),
                )]),
                commands: ["add", "fail"]
                    .into_iter()
                    .map(|id| {
                        (
                            id.into(),
                            rot_scene::CommandDefinition {
                                arguments: BTreeMap::new(),
                            },
                        )
                    })
                    .collect(),
            },
        );
        authoring.hud.enabled = true;
        authoring
            .hud
            .panels
            .push(rot_scene::hud::HudPanel::default());
        authoring.hud.panels[0].elements = ["add", "fail"]
            .into_iter()
            .map(|id| rot_scene::hud::HudLabel {
                id: id.into(),
                enabled_when: None,
                source: rot_scene::hud::HudSource::Button {
                    caption: id.into(),
                    command: rot_scene::hud::HudCommandBinding {
                        binding_id: "app".into(),
                        command_id: id.into(),
                        arguments: BTreeMap::new(),
                    },
                },
            })
            .collect();
        (scene, Arc::new(authoring))
    }
    fn hud_intent(frame: &Frame, id: u64, button: &str) -> rot_behavior::HudActivation {
        rot_behavior::HudActivation {
            activation_id: id,
            button_id: button.into(),
            definition_hash: rot_scene::hud::hud_button_identity(
                &frame.authoring.hud.panels[0],
                frame
                    .authoring
                    .hud
                    .elements()
                    .find(|row| row.id == button)
                    .unwrap(),
            )
            .unwrap(),
            command_schema_hash: frame.command_schema_hash.clone().unwrap_or_default(),
        }
    }
    // Distinct owner boundary: native revocation cancels queued work without
    // cancelling programmatic intent, and failures preserve running playback.
    #[test]
    fn hud_native_revocation_and_failed_running_command_preserve_playback() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, authoring) = hud_fixture();
        let key = reset(&mut worker, &pulses, 1, scene, authoring);
        let displayed = worker.last_good_frame().unwrap();
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        let (reached, release) = gate(&worker.shared.hud_gate);
        worker
            .try_request(Command::ActivateHud {
                key,
                activation: hud_intent(&displayed, 1, "add"),
                expected_scene_id: displayed.scene.id.clone(),
                visit: displayed.visit_number(),
                native_epoch: Some(worker.native_hud_epoch().unwrap()),
            })
            .unwrap();
        reached.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.cancel_native_hud_activation();
        release.send(()).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::HudActivation {
                activation_id: 1,
                result: Err(_),
                ..
            }
        ));
        assert!(worker.shared.input_enabled.load(Ordering::SeqCst));
        worker
            .try_request(Command::ActivateHud {
                key,
                activation: hud_intent(&displayed, 2, "fail"),
                expected_scene_id: displayed.scene.id.clone(),
                visit: displayed.visit_number(),
                native_epoch: None,
            })
            .unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::HudActivation {
                activation_id: 2,
                result: Err(_),
                ..
            }
        ));
        assert!(worker.shared.input_enabled.load(Ordering::SeqCst));
        worker
            .try_request(Command::ActivateHud {
                key,
                activation: hud_intent(&displayed, 3, "add"),
                expected_scene_id: displayed.scene.id.clone(),
                visit: displayed.visit_number(),
                native_epoch: None,
            })
            .unwrap();
        let receipt = match wait_event(&worker, &pulses) {
            Event::HudActivation {
                result: Ok(rot_behavior::HudActivationOutcome::Command(receipt)),
                ..
            } => receipt,
            event => panic!("unexpected terminal {event:?}"),
        };
        assert!(worker.shared.input_enabled.load(Ordering::SeqCst));
        assert_eq!(
            receipt.command.commit_revision,
            receipt.command.previous_commit_revision + 1
        );
        assert_eq!(
            worker
                .last_good_frame()
                .unwrap()
                .state
                .binding("app")
                .unwrap()["count"],
            rot_scene::StateValue::Number(2.0)
        );
        worker
            .try_request(Command::ActivateHud {
                key,
                activation: hud_intent(&displayed, 3, "add"),
                expected_scene_id: displayed.scene.id.clone(),
                visit: displayed.visit_number(),
                native_epoch: None,
            })
            .unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::HudActivation { result: Err(_), .. }
        ));
        let stopped = worker.stop_immediate(1, 0, None).unwrap();
        assert!(
            matches!(wait_event(&worker,&pulses),Event::State {key,state:State::Stopped,..} if key==stopped)
        );
        close(&mut worker);
    }
    // A terminal HUD reply is mandatory output. Full ack capacity must prevent
    // further VM effects until the owner drains it, including ordinary HUD FIFO.
    #[test]
    fn hud_terminal_backpressure_prevents_later_effects() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, authoring) = hud_fixture();
        let key = reset(&mut worker, &pulses, 1, scene, authoring);
        let displayed = worker.last_good_frame().unwrap();
        let (full, release) = gate(&worker.shared.ack_full_gate);
        let deadline = Instant::now() + Duration::from_secs(5);
        for _ in 0..=EVENT_CAPACITY {
            loop {
                match worker.try_request(Command::ActivateHud {
                    key,
                    activation: hud_intent(&displayed, 0, "add"),
                    expected_scene_id: displayed.scene.id.clone(),
                    visit: displayed.visit_number(),
                    native_epoch: None,
                }) {
                    Ok(()) => break,
                    Err(RequestError {
                        kind: RequestErrorKind::Busy,
                        ..
                    }) => {
                        assert!(Instant::now() < deadline);
                        thread::park_timeout(Duration::from_millis(1));
                    }
                    Err(error) => panic!("unexpected admission {error}"),
                }
            }
        }
        full.recv_timeout(Duration::from_secs(5)).unwrap();
        worker
            .try_request(Command::ActivateHud {
                key,
                activation: hud_intent(&displayed, 1, "add"),
                expected_scene_id: displayed.scene.id.clone(),
                visit: displayed.visit_number(),
                native_epoch: None,
            })
            .unwrap();
        assert_eq!(worker.last_good_frame().unwrap().commit_revision, 0);
        assert!(matches!(
            worker.poll_event().unwrap(),
            Event::HudActivation { result: Err(_), .. }
        ));
        release.send(()).unwrap();
        for _ in 0..EVENT_CAPACITY {
            assert!(matches!(
                wait_event(&worker, &pulses),
                Event::HudActivation {
                    activation_id: 0,
                    result: Err(_),
                    ..
                }
            ));
        }
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::HudActivation {
                activation_id: 1,
                result: Ok(_),
                ..
            }
        ));
        assert_eq!(worker.last_good_frame().unwrap().commit_revision, 1);
        close(&mut worker);
    }
    fn wait_event(worker: &Worker, pulses: &Receiver<()>) -> Event {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match worker.poll_event() {
                Ok(event) => return event,
                Err(TryRecvError::Disconnected) => {
                    panic!("worker disconnected before acknowledgement")
                }
                Err(TryRecvError::Empty) => {
                    pulses
                        .recv_timeout(until.saturating_duration_since(Instant::now()))
                        .expect("acknowledgement deadline");
                }
            }
        }
    }

    #[test]
    fn recording_collects_coalesced_ticks_across_pause_and_resume() {
        let (mut worker, pulses) = worker(Limits {
            fixed_dt: 0.001,
            ..Limits::default()
        });
        let (scene, authoring) = fixture(false);
        let key = reset(&mut worker, &pulses, 1, scene, authoring);
        worker
            .try_request(Command::RecordPlay {
                key,
                case_bytes: 100,
                expected_physics: Default::default(),
            })
            .unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        let pause_after = |minimum| {
            let until = Instant::now() + Duration::from_secs(5);
            while worker
                .last_good_frame()
                .is_none_or(|frame| frame.tick < minimum)
            {
                pulses
                    .recv_timeout(until.saturating_duration_since(Instant::now()))
                    .unwrap();
            }
            worker.try_request(Command::Pause { key }).unwrap();
            let Event::State {
                state: State::Paused,
                last_good: Some(info),
                ..
            } = wait_event(&worker, &pulses)
            else {
                panic!("expected the acknowledged pause");
            };
            info.tick
        };
        let paused_at = pause_after(3);
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        let final_tick = pause_after(paused_at + 3);
        let frame = worker.take_latest().unwrap();
        assert_eq!(frame.tick, final_tick);
        assert!(worker.take_latest().is_none());
        assert_eq!(
            frame.recording,
            Some(RecordingProgress::Recording {
                frames: final_tick as usize
            })
        );

        let stop_key = worker.stop_immediate(1, 0, Some(key)).unwrap();
        let Event::State {
            key: stopped,
            state: State::Stopped,
            stop_output: Some(output),
            ..
        } = wait_event(&worker, &pulses)
        else {
            panic!("expected the acknowledged stop");
        };
        assert_eq!(stopped, stop_key);
        let recorded = output.recording.unwrap();
        assert_eq!(recorded.key, key);
        let RecordingOutcome::Captured {
            frames,
            limit_reached: false,
        } = recorded.outcome
        else {
            panic!("expected the complete recording");
        };
        assert_eq!(frames, vec![ActionFrame::default(); final_tick as usize]);
        close(&mut worker);
    }

    #[test]
    fn recording_handoff_rejects_failed_ticks_and_another_runs_stop() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, broken) = fixture(true);
        let first = reset(&mut worker, &pulses, 1, scene.clone(), broken);
        worker
            .try_request(Command::RecordPlay {
                key: first,
                case_bytes: 100,
                expected_physics: Default::default(),
            })
            .unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::Error {
                operation: Operation::Step,
                ..
            }
        ));
        worker.stop_immediate(1, 0, Some(first)).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::State {
            state: State::Stopped,
            stop_output: Some(StopOutput { recording: Some(RecordedPlay {
                key, outcome: RecordingOutcome::Interrupted("A fixed tick failed during recording.")
            }), .. }), ..
        } if key == first));

        let (_, healthy) = fixture(false);
        let second = reset(&mut worker, &pulses, 1, scene, healthy);
        worker
            .try_request(Command::RecordPlay {
                key: second,
                case_bytes: 100,
                expected_physics: Default::default(),
            })
            .unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        worker.stop_immediate(1, 0, Some(first)).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Stopped,
                stop_output: Some(StopOutput {
                    recording: None,
                    ..
                }),
                ..
            }
        ));
        close(&mut worker);
    }

    #[test]
    fn recording_stop_wins_before_an_in_flight_tick_commits() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, authoring) = fixture(false);
        let key = reset(&mut worker, &pulses, 1, scene, authoring);
        let (entered, release) = gate(&worker.shared.admission_gate);
        worker
            .try_request(Command::RecordPlay {
                key,
                case_bytes: 100,
                expected_physics: Default::default(),
            })
            .unwrap();
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let stop_key = worker.stop_immediate(1, 0, Some(key)).unwrap();
        release.send(()).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::State {
            key: stopped, state: State::Stopped,
            stop_output: Some(StopOutput { recording: Some(RecordedPlay {
                outcome: RecordingOutcome::Interrupted("No input ticks were recorded."), ..
            }), .. }), ..
        } if stopped == stop_key));
        close(&mut worker);
    }

    #[test]
    fn recording_stop_includes_a_tick_accepted_before_stop() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, authoring) = fixture(false);
        let key = reset(&mut worker, &pulses, 1, scene, authoring);
        let (entered, release) = gate(&worker.shared.tick_commit_gate);
        worker
            .try_request(Command::RecordPlay {
                key,
                case_bytes: 100,
                expected_physics: Default::default(),
            })
            .unwrap();
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let stop_key = worker.stop_immediate(1, 0, Some(key)).unwrap();
        release.send(()).unwrap();
        let Event::State {
            key: stopped,
            state: State::Stopped,
            stop_output: Some(output),
            ..
        } = wait_event(&worker, &pulses)
        else {
            panic!("expected the acknowledged stop");
        };
        assert_eq!(stopped, stop_key);
        let recorded = output.recording.unwrap();
        assert_eq!(recorded.key, key);
        let RecordingOutcome::Captured {
            frames,
            limit_reached: false,
        } = recorded.outcome
        else {
            panic!("expected the recording to contain the accepted tick");
        };
        assert_eq!(frames, vec![ActionFrame::default()]);
        close(&mut worker);
    }

    #[test]
    fn recording_rejects_physics_superseded_at_reset() {
        let (mut worker, pulses) = worker(Limits::default());
        let session = rot_scene::Session::new(Scene::empty("recording-physics")).unwrap();
        let scene = Arc::new(ComponentScene::from_legacy(&session).unwrap());
        let key = worker.advance(1, 0).unwrap();
        let expected = Arc::new(rot_scene::physics_settings::PhysicsSettings::default());
        let mut queued = expected.as_ref().clone();
        queued.set_layer_name(31, Some("Obstacle".into())).unwrap();
        assert!(worker.submit_physics_settings(key, 1, queued));
        worker
            .try_request(Command::ResetComponent {
                key,
                scene,
                physics: Arc::clone(&expected),
                meshes: Default::default(),
                sounds: Default::default(),
                clips: Default::default(),
            })
            .unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
        assert_eq!(worker.last_good_frame().unwrap().physics_revision, Some(1));
        worker
            .try_request(Command::RecordPlay {
                key,
                case_bytes: 100,
                expected_physics: expected,
            })
            .unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::Rejected {
                operation: Operation::Play,
                message:
                    "The Play run started with different physics settings from the check draft.",
                last_good: Some(RunInfo { tick: 0, .. }),
                ..
            }
        ));
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        close(&mut worker);
    }

    #[test]
    fn script_profile_keeps_aborted_command_separate_from_accepted_frame() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, authoring) = hud_fixture();
        let key = reset(&mut worker, &pulses, 1, scene, authoring);
        worker.configure_script_profile(10);
        let dispatch = |id: &str, expected_commit_revision| Command::Dispatch {
            key,
            binding_id: "app".into(),
            expected_commit_revision,
            command_id: id.into(),
            arguments: BTreeMap::new(),
        };
        worker.try_request(dispatch("add", 0)).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::Command { .. }
        ));
        let frame = worker.last_good_frame().unwrap();
        let accepted = frame.script_profile.unwrap();
        assert_eq!(
            (accepted.tick, accepted.revision, accepted.epoch),
            (0, 1, 10)
        );
        assert!(!accepted.aborted);
        worker.try_request(dispatch("fail", 1)).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Error { .. }));
        let failed = worker.take_script_profile_failure(10).unwrap();
        assert!(failed.aborted);
        assert_eq!(failed.operation, ProfileOperation::Command);
        assert_eq!((failed.tick, failed.revision), (0, 1));
        assert_eq!(failed.report.totals.failed, 1);
        assert!(Arc::ptr_eq(
            &worker.last_good_frame().unwrap().script_profile.unwrap(),
            &accepted
        ));
        assert!(worker.take_script_profile_failure(10).is_none());
        close(&mut worker);
    }

    /// The Lua heap row grows with a table a script fills, and nothing is
    /// read until the Profiler asks.
    #[test]
    fn memory_snapshot_reads_the_play_lua_heap_only_on_request() {
        use rot_scene::component_scene::{Component, ComponentInstance, ScriptFile};
        let (mut worker, pulses) = worker(Limits::default());
        let mut base = Scene::empty("memory-worker");
        base.objects.push(Object::cube("cube", None));
        let mut scene =
            ComponentScene::from_legacy(&rot_scene::Session::new(base).unwrap()).unwrap();
        scene.objects[0].components.push(ComponentInstance {
            id: "growing-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: rot_scene::BindingTarget::Object("cube".into()),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                    source_id: "script".into(),
                    enabled: true,
                    properties: Default::default(),
                },
                source_kind: None,
                movement: Default::default(),
            },
        });
        scene.script_files.insert("script".into(), ScriptFile {
            asset_id: "script".into(),
            path: "Assets/Grow.lua".into(),
            text: "local kept={} return {on_update=function(o) for i=1,8000 do kept[#kept+1]={i} end end}".into(),
        });
        let key = worker.advance(1, 0).unwrap();
        worker
            .try_request(Command::ResetComponent {
                physics: Default::default(),
                meshes: Default::default(),
                key,
                scene: Arc::new(scene),
                sounds: Sounds::new(),
                clips: Default::default(),
            })
            .unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
        let lua_heap = |worker: &Worker, pulses: &Receiver<()>| {
            let request = worker.request_memory();
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                if let Some(rows) = worker.take_memory(request) {
                    let heap = rows
                        .iter()
                        .find(|row| row.kind == rot_render::profiler::memory::MemoryKind::LuaHeap)
                        .expect("a Lua heap row");
                    return heap.bytes;
                }
                let _ = pulses.recv_timeout(until.saturating_duration_since(Instant::now()));
                assert!(Instant::now() < until, "no memory reply");
            }
        };
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        assert!(
            worker.shared.memory_reply.lock().unwrap().is_none(),
            "no request, nothing read"
        );
        let before = lua_heap(&worker, &pulses);
        for _ in 0..3 {
            worker.try_request(Command::Step { key }).unwrap();
            assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        }
        assert!(worker.shared.memory_reply.lock().unwrap().is_none());
        let after = lua_heap(&worker, &pulses);
        // 24,000 more small tables are kept.
        assert!(
            after > before + 24_000 * 16,
            "Lua heap {before} then {after}"
        );
        close(&mut worker);
    }

    fn close(worker: &mut Worker) {
        worker.request_shutdown().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !worker.finished() {
            assert!(Instant::now() < until, "worker did not finish");
            thread::park_timeout(Duration::from_millis(1));
        }
    }
    fn gate(slot: &Mutex<Option<TestGate>>) -> (Receiver<()>, SyncSender<()>) {
        let (reached, wait) = mpsc::sync_channel(1);
        let (resume, release) = mpsc::sync_channel(1);
        *slot.lock().unwrap() = Some(TestGate {
            reached,
            resume: release,
        });
        (wait, resume)
    }
    fn reset(
        worker: &mut Worker,
        pulses: &Receiver<()>,
        generation: u64,
        scene: Arc<Scene>,
        authoring: Arc<Authoring>,
    ) -> RunKey {
        let key = worker.advance(generation, scene.revision).unwrap();
        worker
            .try_request(Command::Reset {
                key,
                scene,
                authoring,
                sounds: Sounds::new(),
                clips: Default::default(),
            })
            .unwrap();
        assert!(
            matches!(wait_event(worker,pulses),Event::Reset{key:accepted,run:RunInfo{tick:0,..}} if accepted==key)
        );
        key
    }

    #[test]
    fn physics_debug_keeps_the_accepted_step_across_pause_and_failure() {
        use rot_scene::component_scene::{Component, ComponentInstance, ScriptFile};

        let (mut worker, pulses) = worker(Limits::default());
        let mut base = Scene::empty("physics-debug-worker");
        base.objects.push(Object::cube("cube", None));
        let mut scene =
            ComponentScene::from_legacy(&rot_scene::Session::new(base).unwrap()).unwrap();
        scene.objects[0].components.push(ComponentInstance {
            id: "failing-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: rot_scene::BindingTarget::Object("cube".into()),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                    source_id: "script".into(),
                    enabled: true,
                    properties: Default::default(),
                },
                source_kind: None,
                movement: Default::default(),
            },
        });
        scene.script_files.insert("script".into(), ScriptFile {
            asset_id: "script".into(),
            path: "Assets/Step.lua".into(),
            text: "local tick=0; return {on_update=function(o) tick=tick+1; o.translation={tick,0,0}; if tick==3 then error('stop') end end}".into(),
        });
        worker.configure_physics_debug(9);
        let reset = |worker: &mut Worker, generation| {
            let key = worker.advance(generation, 0).unwrap();
            worker
                .try_request(Command::ResetComponent {
                    physics: Default::default(),
                    meshes: Default::default(),
                    key,
                    scene: Arc::new(scene.clone()),
                    sounds: Sounds::new(),
                    clips: Default::default(),
                })
                .unwrap();
            assert!(matches!(wait_event(worker, &pulses), Event::Reset { .. }));
            assert!(worker.last_good_frame().unwrap().physics_debug.is_none());
            key
        };
        let key = reset(&mut worker, 1);
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        let first = worker.last_good_frame().unwrap().physics_debug.unwrap();
        assert_eq!((first.tick, first.commit_revision, first.epoch), (1, 1, 9));
        assert!(first.contacts.is_empty());

        worker.try_request(Command::Pause { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Paused,
                ..
            }
        ));
        assert!(Arc::ptr_eq(
            &first,
            &worker.last_good_frame().unwrap().physics_debug.unwrap()
        ));

        worker.configure_physics_debug(10);
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        let second = worker.last_good_frame().unwrap();
        let sample = second.physics_debug.as_ref().unwrap();
        assert_eq!(
            (sample.tick, sample.commit_revision, sample.epoch),
            (2, 2, 10)
        );
        assert!(!Arc::ptr_eq(&first, sample));
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Error { .. }));
        let retained = worker.last_good_frame().unwrap();
        assert_eq!(retained.tick, second.tick);
        assert_eq!(retained.component_transforms, second.component_transforms);
        assert!(Arc::ptr_eq(sample, &retained.physics_debug.unwrap()));
        reset(&mut worker, 2);
        close(&mut worker);
    }

    #[test]
    fn component_worker_publishes_spawned_objects_and_shares_quiet_frames() {
        use rot_scene::component_scene::{Component, ComponentInstance, ScriptFile};

        let (mut worker, pulses) = worker(Limits::default());
        let mut base = Scene::empty("worker-spawn");
        base.objects = ["controller", "template"]
            .map(|id| Object::cube(id, None))
            .into();
        let mut scene =
            ComponentScene::from_legacy(&rot_scene::Session::new(base).unwrap()).unwrap();
        scene.objects[1].enabled = false;
        scene.objects[0].components.push(ComponentInstance {
            id: "spawn-controller".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: rot_scene::BindingTarget::Object("controller".into()),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                    source_id: "spawn-script".into(),
                    enabled: true,
                    properties: Default::default(),
                },
                source_kind: None,
                movement: Default::default(),
            },
        });
        scene.script_files.insert("spawn-script".into(), ScriptFile {
            asset_id: "spawn-script".into(),
            path: "Assets/Spawn.lua".into(),
            text: "local spawned; return {on_update=function(p, _, _, host) if not spawned then spawned=host.spawn(host.find('template'), p) end end}".into(),
        });
        let key = worker.advance(1, 0).unwrap();
        worker
            .try_request(Command::ResetComponent {
                physics: Default::default(),
                meshes: Default::default(),
                key,
                scene: Arc::new(scene.clone()),
                sounds: Sounds::new(),
                clips: Default::default(),
            })
            .unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
        let authored = worker.last_good_frame().unwrap();
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        let spawned = worker.last_good_frame().unwrap();
        assert_eq!(authored.component_scene.unwrap().objects.len(), 2);
        assert_eq!(spawned.component_scene.as_ref().unwrap().objects.len(), 3);
        assert_eq!(spawned.component_transforms.as_ref().unwrap().len(), 3);
        assert_eq!(spawned.component_world_matrices.as_ref().unwrap().len(), 3);
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        let quiet = worker.last_good_frame().unwrap();
        assert_eq!(quiet.tick, 2);
        assert!(Arc::ptr_eq(
            spawned.component_scene.as_ref().unwrap(),
            quiet.component_scene.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            spawned.component_transforms.as_ref().unwrap(),
            quiet.component_transforms.as_ref().unwrap()
        ));
        assert!(Arc::ptr_eq(
            spawned.component_world_matrices.as_ref().unwrap(),
            quiet.component_world_matrices.as_ref().unwrap()
        ));
        close(&mut worker);
    }

    // P5B-242: the editor's game is player 1, of 1 unless Players asks for
    // more; scripts read both values from the first Reset.
    #[test]
    fn editor_play_is_player_one_of_the_players_chosen() {
        use rot_scene::component_scene::{Component, ComponentInstance, ScriptFile};

        let scene = || {
            let mut base = Scene::empty("worker-players");
            base.objects = vec![Object::cube("session", None)];
            let mut scene =
                ComponentScene::from_legacy(&rot_scene::Session::new(base).unwrap()).unwrap();
            scene.objects[0].components.push(ComponentInstance {
                id: "players-script".into(),
                enabled: true,
                kind: Component::Script {
                    binding: BehaviorBinding {
                        target: rot_scene::BindingTarget::Object("session".into()),
                        commands: Default::default(),
                        state_defaults: Default::default(),
                        source_id: "players".into(),
                        enabled: true,
                        properties: Default::default(),
                    },
                    source_kind: None,
                    movement: Default::default(),
                },
            });
            scene.script_files.insert("players".into(), ScriptFile {
                asset_id: "players".into(),
                path: "Assets/Players.lua".into(),
                text: "return {on_start=function(_, _, host) host.log('player ' .. host.net.play_player .. ' of ' .. host.net.play_players) end}".into(),
            });
            Arc::new(scene)
        };
        let (mut worker, pulses) = worker(Limits::default());
        for (players, expected) in [(1, "player 1 of 1"), (3, "player 1 of 3")] {
            worker.set_play_players(players);
            let key = worker.advance(1, u64::from(players)).unwrap();
            worker
                .try_request(Command::ResetComponent {
                    physics: Default::default(),
                    meshes: Default::default(),
                    key,
                    scene: scene(),
                    sounds: Sounds::new(),
                    clips: Default::default(),
                })
                .unwrap();
            assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
            let logs: Vec<_> = worker
                .take_script_logs()
                .into_iter()
                .map(|log| log.message)
                .collect();
            assert_eq!(logs, [expected]);
        }
        close(&mut worker);
    }

    /// The same scene and the same worker: Simulate shows no gamepad, no
    /// other players and no network, and takes no claim; Play after it does.
    #[test]
    fn simulate_hides_the_player_and_the_network_until_the_next_play() {
        use rot_scene::component_scene::{Component, ComponentInstance, ScriptFile};
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut base = Scene::empty("worker-simulate");
        base.objects = vec![Object::cube("probe", None)];
        let mut scene =
            ComponentScene::from_legacy(&rot_scene::Session::new(base).unwrap()).unwrap();
        scene.objects[0].components.push(ComponentInstance {
            id: "probe-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: rot_scene::BindingTarget::Object("probe".into()),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                    source_id: "probe".into(),
                    enabled: true,
                    properties: Default::default(),
                },
                source_kind: None,
                movement: Default::default(),
            },
        });
        scene.script_files.insert("probe".into(), ScriptFile {
            asset_id: "probe".into(),
            path: "Assets/Probe.lua".into(),
            text: format!("local asked return {{on_start=function(_, _, h) h.on('net_status', function(e) h.log(e.status .. ' ' .. tostring(e.error)) end) end, on_update=function(_, _, _, h) if not asked then asked = true h.log('pad ' .. tostring(h.gamepad_connected()) .. ' of ' .. h.net.play_players) h.net.host({port}) end end}}"),
        });
        let scene = Arc::new(scene);
        let (mut worker, pulses) = worker(Limits::default());
        worker.observe_gamepad(true);
        worker.observe_pad_slots([true, false, false, false]);
        worker.set_play_players(3);
        for (revision, simulate) in [true, false].into_iter().enumerate() {
            let key = worker.advance(1, revision as u64).unwrap();
            worker.set_simulate(simulate);
            worker
                .try_request(Command::ResetComponent {
                    physics: Default::default(),
                    meshes: Default::default(),
                    key,
                    scene: scene.clone(),
                    sounds: Sounds::new(),
                    clips: Default::default(),
                })
                .unwrap();
            assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
            let mut logs: Vec<String> = Vec::new();
            for _ in 0..3 {
                worker.try_request(Command::Step { key }).unwrap();
                assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
                logs.extend(worker.take_script_logs().into_iter().map(|log| log.message));
            }
            let map = worker.current_input_meta(key).unwrap().map_identity;
            let claim = worker.claim_input(key, map);
            if simulate {
                assert_eq!(
                    logs,
                    [
                        "pad false of 1",
                        &format!(
                            "offline {}",
                            crate::strings::Text::SimulateNoNetwork.plain()
                        ),
                    ]
                );
                assert_eq!(claim, Err(InputError::Unavailable));
            } else {
                assert_eq!(logs[0], "pad true of 3");
                assert!(logs[1].starts_with("hosting"), "{logs:?}");
                // Paused, so there is nothing to claim yet; not refused as
                // Simulate refuses it.
                assert_eq!(claim, Err(InputError::NotPlaying));
            }
        }
        close(&mut worker);
    }

    // A paused Play that hosts a session still accepts and answers games;
    // with no session the worker parks until woken, as before.
    #[test]
    fn paused_play_services_its_session_and_parks_when_offline() {
        use rot_scene::component_scene::{Component, ComponentInstance, ScriptFile};

        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let (mut worker, pulses) = worker(Limits::default());
        let mut base = Scene::empty("worker-net");
        base.objects = vec![Object::cube("session", None)];
        let mut scene =
            ComponentScene::from_legacy(&rot_scene::Session::new(base).unwrap()).unwrap();
        scene.objects[0].components.push(ComponentInstance {
            id: "session-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: rot_scene::BindingTarget::Object("session".into()),
                    commands: Default::default(),
                    state_defaults: Default::default(),
                    source_id: "net-script".into(),
                    enabled: true,
                    properties: Default::default(),
                },
                source_kind: None,
                movement: Default::default(),
            },
        });
        scene.script_files.insert("net-script".into(), ScriptFile {
            asset_id: "net-script".into(),
            path: "Assets/Net.lua".into(),
            text: format!("return {{on_update=function(_, _, _, host) if host.net.status() == 'offline' then host.net.host({port}) end end}}"),
        });
        let key = worker.advance(1, 0).unwrap();
        worker
            .try_request(Command::ResetComponent {
                physics: Default::default(),
                meshes: Default::default(),
                key,
                scene: Arc::new(scene),
                sounds: Sounds::new(),
                clips: Default::default(),
            })
            .unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));

        // Offline and paused: once parked, nothing wakes the worker.
        let (parked, release) = gate(&worker.shared.park_gate);
        worker.wake();
        parked.recv_timeout(Duration::from_secs(5)).unwrap();
        // A wake queued before the first park (the Reset, or the wake
        // above arriving twice) may bring it back once or twice. A worker
        // on the service timer would return every interval and never give
        // a quiet window.
        let (mut parked_again, mut release_again) = gate(&worker.shared.park_gate);
        release.send(()).unwrap();
        let mut quiet = false;
        for _ in 0..4 {
            if parked_again
                .recv_timeout(3 * rot_app::SERVICE_INTERVAL)
                .is_err()
            {
                quiet = true;
                break;
            }
            let previous = release_again;
            (parked_again, release_again) = gate(&worker.shared.park_gate);
            previous.send(()).unwrap();
        }
        assert!(quiet, "an offline worker kept waking on its own");

        // One Step hosts; the worker parks again, paused at tick 1.
        worker.try_request(Command::Step { key }).unwrap();
        parked_again.recv_timeout(Duration::from_secs(5)).unwrap();
        release_again.send(()).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        // In a session it wakes on its own to service it.
        let (serviced, release) = gate(&worker.shared.park_gate);
        serviced.recv_timeout(Duration::from_secs(5)).unwrap();
        release.send(()).unwrap();

        // A game joins the paused host and is welcomed: only servicing
        // accepts it and answers.
        let mut client = rot_app::NetDriver::default();
        client.apply(vec![rot_behavior::net::NetCommand::Join {
            address: "127.0.0.1".into(),
            port,
        }]);
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut seen = Vec::new();
        while !seen.iter().any(|event| {
            matches!(
                event,
                rot_behavior::net::NetEvent::Status {
                    status: rot_behavior::net::NetStatus::Connected,
                    ..
                }
            )
        }) {
            assert!(Instant::now() < deadline, "{seen:?}");
            seen.extend(client.poll());
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(worker.last_good_frame().unwrap().tick, 1);
        close(&mut worker);
    }

    // Observe the actual constructor/VM boundary, not only a duration constant:
    // the library's historical default is distinct from the current editor quantum.
    #[test]
    fn default_worker_uses_export_quantum_without_changing_library_defaults() {
        assert_eq!(Limits::default().fixed_dt, 1.0 / 60.0);
        let (notify, pulses) = mpsc::sync_channel(1);
        let repaint: Repaint = Arc::new(move || {
            let _ = notify.try_send(());
        });
        let mut worker = Worker::start(Some(repaint)).unwrap();
        let (scene, authoring) = fixture(false);
        let mut authoring = (*authoring).clone();
        authoring.sources.get_mut("source").unwrap().text =
            "return {update=function(o,p,dt) o.translation[1]=dt*100000; return o end}".into();
        let key = reset(&mut worker, &pulses, 31, scene, Arc::new(authoring));
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        let frame = worker.last_good_frame().unwrap();
        let expected = (rot_behavior::DEFAULT_FIXED_TICK.as_secs_f64() * 100000.0) as f32;
        assert_ne!(expected, ((1.0 / 60.0) * 100000.0) as f32);
        for object in &frame.scene.objects {
            assert_eq!(object.transform.translation[0], expected);
        }
        close(&mut worker);
    }

    fn input_fixture() -> (Arc<Scene>, Arc<Authoring>) {
        let (scene, authoring) = fixture(false);
        let mut authoring = (*authoring).clone();
        let source = authoring.sources.get_mut("source").unwrap();
        source.host_api_version = rot_behavior::INPUT_HOST_API_VERSION;
        source.text = "return {update=function(o,p,dt,host)\n local b=host.button('fire')\n if dt>0 then\n  if b.held then o.translation[1]=o.translation[1]+1 end\n  if b.pressed then o.translation[2]=o.translation[2]+1 end\n  if b.released then o.translation[3]=o.translation[3]+1 end\n end\n return o\nend}".into();
        authoring.actions.insert(
            "fire".into(),
            rot_scene::input::ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: rot_scene::input::ActionKind::Button {
                    keys: vec![InputKey::A],
                    mouse_buttons: vec![],
                    gamepad_buttons: vec![],
                },
            },
        );
        (scene, Arc::new(authoring))
    }
    fn button(frame: &Frame) -> rot_scene::input::ButtonState {
        let input = frame
            .input
            .as_ref()
            .expect("successful tick has input details");
        match input.frame.0["fire"] {
            rot_scene::input::ActionValue::Button(value) => value,
            _ => panic!("wrong input kind"),
        }
    }
    fn program(key: RunKey, meta: InputMeta, tick: u64) -> Command {
        Command::ProgramStep {
            key,
            expected_tick: tick,
            map_identity: meta.map_identity,
            expected_input_epoch: meta.epoch,
            frame: ActionFrame(BTreeMap::from([(
                "fire".into(),
                rot_scene::input::ActionValue::Button(rot_scene::input::ButtonState {
                    held: true,
                    pressed: true,
                    released: false,
                }),
            )])),
        }
    }

    #[test]
    fn supplied_start_edge_commits_target_tick_zero_or_retains_exact_source() {
        for failed in [false, true] {
            let (mut worker, pulses) = worker(Limits::default());
            let (scene, authoring) = input_fixture();
            let key = worker.advance(1, scene.revision).unwrap();
            let mut target = rot_scene::component_scene::ComponentScene::from_legacy(
                &rot_scene::Session::new(Scene::empty("destination")).unwrap(),
            )
            .unwrap();
            target.actions = authoring.actions.clone();
            let target = RuntimeScene::from_components(Box::new(target)).unwrap();
            worker.set_start_transition(
                key,
                Some(StartTransition {
                    action_id: "fire".into(),
                    destination_file: "Destination.scene.json".into(),
                    target: if failed {
                        Err("Destination is missing.".into())
                    } else {
                        Ok(StartTarget {
                            meshes: Default::default(),
                            runtime: target,
                            sounds: Default::default(),
                            clips: Default::default(),
                        })
                    },
                    observation: None,
                    sources: None,
                }),
            );
            worker
                .try_request(Command::Reset {
                    key,
                    scene,
                    authoring,
                    sounds: Default::default(),
                    clips: Default::default(),
                })
                .unwrap();
            assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
            let before = worker.last_good_frame().unwrap();
            let input = worker.current_input_meta(key).unwrap();
            worker.try_request(program(key, input, 0)).unwrap();
            let event = wait_event(&worker, &pulses);
            let after = worker.last_good_frame().unwrap();
            assert_eq!(after.tick, 0);
            assert_eq!(after.commit_revision, 0);
            if failed {
                assert!(matches!(event, Event::Error { .. }));
                assert!(Arc::ptr_eq(&before.scene, &after.scene));
            } else {
                assert!(matches!(
                    event,
                    Event::Step {
                        run: RunInfo { tick: 0, .. },
                        ..
                    }
                ));
                assert_eq!(after.scene.id, "destination");
                assert!(after.input.is_none());
                worker.try_request(Command::Step { key }).unwrap();
                assert!(matches!(
                    wait_event(&worker, &pulses),
                    Event::Step {
                        run: RunInfo { tick: 1, .. },
                        ..
                    }
                ));
            }
            close(&mut worker);
        }
    }

    #[test]
    fn same_scene_handoff_rejects_outgoing_canvas_and_hud() {
        use rot_scene::component_scene::{Component, ComponentInstance, ObjectNode, ScriptFile};
        use rot_scene::game_ui::{UiButton, UiCanvas, UiInput, UiRect};
        use rot_scene::hud::{HudLabel, HudPanel, HudSource};

        let (mut worker, pulses) = worker(Limits::default());
        let mut scene = ComponentScene::from_legacy(
            &rot_scene::Session::new(Scene::empty("same-scene")).unwrap(),
        )
        .unwrap();
        scene.actions.clone_from(&input_fixture().1.actions);
        scene.hud.enabled = true;
        scene.hud.panels.push(HudPanel {
            elements: vec![HudLabel {
                id: "legacy".into(),
                enabled_when: None,
                source: HudSource::ActionButton {
                    caption: "Legacy".into(),
                    action_id: "fire".into(),
                },
            }],
            ..Default::default()
        });

        let component = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let object = |id: &str, parent: Option<&str>, components| ObjectNode {
            id: id.into(),
            name: id.into(),
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            enabled: true,
            parent: parent.map(str::to_owned),
            transform: Transform::default(),
            components,
        };
        scene.objects.extend([
            object(
                "canvas",
                None,
                vec![component(
                    "canvas-ui",
                    Component::UiCanvas(UiCanvas::default()),
                )],
            ),
            object(
                "button",
                Some("canvas"),
                vec![
                    component("button-rect", Component::UiRect(UiRect::default())),
                    component("button-ui", Component::UiButton(UiButton::default())),
                    component(
                        "button-script",
                        Component::Script {
                            binding: BehaviorBinding {
                                target: rot_scene::BindingTarget::Object("button".into()),
                                source_id: "click".into(),
                                enabled: true,
                                properties: Default::default(),
                                state_defaults: Default::default(),
                                commands: Default::default(),
                            },
                            source_kind: None,
                            movement: Default::default(),
                        },
                    ),
                ],
            ),
        ]);
        scene.script_files.insert(
            "click".into(),
            ScriptFile {
                asset_id: "click".into(),
                path: "Assets/Click.lua".into(),
                text: "return {on_click=function(pose) pose.translation[1] = 2 end}".into(),
            },
        );

        let key = worker.advance(1, 0).unwrap();
        worker.set_start_transition(
            key,
            Some(StartTransition {
                action_id: "fire".into(),
                destination_file: "Same.scene.json".into(),
                target: Ok(StartTarget {
                    runtime: RuntimeScene::from_components(Box::new(scene.clone())).unwrap(),
                    meshes: Default::default(),
                    sounds: Default::default(),
                    clips: Default::default(),
                }),
                observation: None,
                sources: None,
            }),
        );
        worker
            .try_request(Command::ResetComponent {
                physics: Default::default(),
                key,
                scene: Arc::new(scene),
                sounds: Default::default(),
                clips: Default::default(),
                meshes: Default::default(),
            })
            .unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
        let outgoing = worker.last_good_frame().unwrap();
        assert_eq!(outgoing.physics_revision, None);
        let mut physics = rot_scene::physics_settings::PhysicsSettings::default();
        physics.set_layer_name(31, Some("Obstacle".into())).unwrap();
        let queue_controls = |displayed: &Frame| {
            worker
                .try_request(Command::GameUi {
                    key,
                    scene_id: displayed.scene.id.clone(),
                    visit: displayed.visit_number(),
                    input: UiInput::Click("button".into()),
                })
                .unwrap();
            worker
                .try_request(Command::ActivateHud {
                    key,
                    activation: hud_intent(displayed, 1, "legacy"),
                    expected_scene_id: displayed.scene.id.clone(),
                    visit: displayed.visit_number(),
                    native_epoch: None,
                })
                .unwrap();
        };

        let (parked, resume_worker) = gate(&worker.shared.park_gate);
        worker.wake();
        parked.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(worker.submit_physics_settings(key, 1, physics.clone()));
        physics.set_collision(31, 0, false).unwrap();
        assert!(worker.submit_physics_settings(key, 2, physics.clone()));
        assert!(!worker.submit_physics_settings(key, 1, physics.clone()));
        let (reached, release) = gate(&worker.shared.admission_gate);
        worker
            .try_request(program(key, worker.current_input_meta(key).unwrap(), 0))
            .unwrap();
        resume_worker.send(()).unwrap();
        reached.recv_timeout(Duration::from_secs(5)).unwrap();
        queue_controls(&outgoing);
        release.send(()).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::HudActivation { result: Err(_), .. }
        ));

        let incoming = worker.last_good_frame().unwrap();
        assert_eq!(incoming.key, outgoing.key);
        assert_eq!(incoming.scene.id, outgoing.scene.id);
        assert_ne!(incoming.visit_number(), outgoing.visit_number());
        assert_eq!(incoming.commit_revision, 0);
        assert_eq!(incoming.physics_revision, Some(2));
        assert_eq!(
            incoming.component_transforms.as_deref().unwrap()[1].translation[0],
            0.0
        );

        let (admitted, resume_controls) = gate(&worker.shared.hud_gate);
        queue_controls(&incoming);
        admitted.recv_timeout(Duration::from_secs(5)).unwrap();
        let (parked, resume_worker) = gate(&worker.shared.park_gate);
        physics.set_collision(31, 0, true).unwrap();
        assert!(worker.submit_physics_settings(key, 3, physics));
        assert!(worker.submit_live_patch(
            key,
            outgoing.visit_number(),
            rot_behavior::LiveComponentPatch {
                transforms: [(
                    "button".into(),
                    Transform {
                        translation: [99.0, 0.0, 0.0],
                        ..Default::default()
                    }
                )]
                .into(),
                ..Default::default()
            }
        ));
        resume_controls.send(()).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::HudActivation { result: Ok(_), .. }
        ));
        parked.recv_timeout(Duration::from_secs(5)).unwrap();
        let acted = worker.last_good_frame().unwrap();
        assert_eq!(acted.commit_revision, 1);
        assert_eq!(acted.physics_revision, Some(3));
        assert_eq!(acted.tick, incoming.tick);
        assert_eq!(acted.visit_number(), incoming.visit_number());
        assert_eq!(
            acted.component_transforms.as_deref().unwrap()[1].translation[0],
            2.0
        );
        resume_worker.send(()).unwrap();
        close(&mut worker);
    }

    // Unique actor boundary: a new edge after admission survives, while a busy
    // key-up/control enqueue revokes independently of either mutex or queue space.
    #[test]
    fn native_input_admission_preserves_new_edges_and_busy_paths_fail_closed() {
        let (mut worker, pulses) = worker(Limits {
            fixed_dt: 0.001,
            ..Limits::default()
        });
        let (scene, authoring) = input_fixture();
        let key = reset(&mut worker, &pulses, 20, scene, authoring);
        let meta = worker.current_input_meta(key).unwrap();
        assert_eq!(
            worker.claim_input(key, meta.map_identity),
            Err(InputError::NotPlaying)
        );
        let (before, release_before) = gate(&worker.shared.input_gate);
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        before.recv_timeout(Duration::from_secs(5)).unwrap();
        let lease = worker.claim_input(key, meta.map_identity).unwrap();
        worker.publish_key_event(lease, InputKey::A, true).unwrap();
        let (admitted, release_admitted) = gate(&worker.shared.admission_gate);
        release_before.send(()).unwrap();
        admitted.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.publish_key_event(lease, InputKey::A, false).unwrap();
        worker.publish_key_event(lease, InputKey::A, true).unwrap();
        let (before_second, release_second) = gate(&worker.shared.input_gate);
        release_admitted.send(()).unwrap();
        before_second.recv_timeout(Duration::from_secs(5)).unwrap();
        let first = worker.last_good_frame().unwrap();
        assert_eq!(first.tick, 1);
        assert_eq!(
            button(&first),
            rot_scene::input::ButtonState {
                held: true,
                pressed: true,
                released: false
            }
        );
        let (second, release_after_second) = gate(&worker.shared.admission_gate);
        release_second.send(()).unwrap();
        second.recv_timeout(Duration::from_secs(5)).unwrap();
        {
            let _held_slot = worker.shared.input.lock().unwrap();
            let before_inspection = worker.shared.input_epoch.load(Ordering::SeqCst);
            assert_eq!(worker.current_input_meta(key), Err(InputError::Busy));
            assert_eq!(
                worker.shared.input_epoch.load(Ordering::SeqCst),
                before_inspection,
                "read-only contention must not revoke control or discard a tap"
            );
            assert_eq!(
                worker.publish_key_event(lease, InputKey::A, false),
                Err(InputError::Busy)
            );
        }
        assert_eq!(
            worker.publish_key_event(lease, InputKey::A, false),
            Err(InputError::StaleLease)
        );
        let current = worker.current_input_meta(key).unwrap();
        assert!(!current.claimed);
        assert!(current.enabled);
        worker.claim_input(key, current.map_identity).unwrap(); // Fresh ownership is permitted.
        worker.try_request(program(key, current, 2)).unwrap();
        worker.try_request(program(key, current, 2)).unwrap();
        assert_eq!(
            worker.try_request(Command::Pause { key }).unwrap_err().kind,
            RequestErrorKind::Busy
        );
        assert!(!worker.current_input_meta(key).unwrap().enabled);
        let (third, release_third) = gate(&worker.shared.input_gate);
        release_after_second.send(()).unwrap();
        for _ in 0..2 {
            assert!(matches!(
                wait_event(&worker, &pulses),
                Event::Rejected {
                    operation: Operation::Step,
                    ..
                }
            ));
        }
        third.recv_timeout(Duration::from_secs(5)).unwrap();
        let second = worker.last_good_frame().unwrap();
        assert_eq!(second.tick, 2);
        assert_eq!(
            button(&second),
            rot_scene::input::ButtonState {
                held: true,
                pressed: true,
                released: true
            }
        );
        assert_eq!(
            second.input.as_ref().unwrap().receipt.origin,
            InputOrigin::Native
        );
        assert_eq!(
            worker.claim_input(key, current.map_identity),
            Err(InputError::NotPlaying)
        );
        worker.try_request(Command::Pause { key }).unwrap();
        release_third.send(()).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Paused,
                last_good: Some(RunInfo { tick: 3, .. }),
                ..
            }
        ));
        let neutral = worker.last_good_frame().unwrap();
        assert_eq!(button(&neutral), rot_scene::input::ButtonState::default());
        assert_eq!(
            neutral.input.as_ref().unwrap().receipt.origin,
            InputOrigin::Neutral
        );
        assert_eq!(neutral.scene, second.scene);
        let poison = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _slot = worker.shared.input.lock().unwrap();
            panic!("intentional input mutex poison");
        }));
        assert!(poison.is_err());
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::Rejected {
                operation: Operation::Step,
                last_good: Some(RunInfo { tick: 3, .. }),
                ..
            }
        ));
        assert_eq!(worker.last_good_frame().unwrap().scene, neutral.scene);
        let (scene, authoring) = input_fixture();
        let key = reset(&mut worker, &pulses, key.generation, scene, authoring);
        assert!(!worker.shared.input.is_poisoned());
        assert!(!worker.current_input_meta(key).unwrap().claimed);
        worker
            .shared
            .input_epoch
            .store(u64::MAX - 1, Ordering::SeqCst);
        assert_eq!(worker.revoke_input(key), Err(InputError::EpochExhausted));
        assert_eq!(worker.revoke_input(key), Err(InputError::EpochExhausted));
        assert_eq!(worker.shared.input_epoch.load(Ordering::SeqCst), u64::MAX);
        assert_eq!(
            worker.claim_input(key, current.map_identity),
            Err(InputError::EpochExhausted)
        );
        close(&mut worker);
    }

    // Unique command boundary: same-tick supplied requests are not replayable,
    // and a queued Play rejects ProgramStep without implicitly pausing execution.
    #[test]
    fn program_steps_pin_tick_map_epoch_and_never_pause_queued_play() {
        let (mut worker, pulses) = worker(Limits {
            fixed_dt: 0.001,
            ..Limits::default()
        });
        let (scene, authoring) = input_fixture();
        let key = reset(&mut worker, &pulses, 21, scene, authoring);
        let meta = worker.current_input_meta(key).unwrap();
        let (parked, release) = gate(&worker.shared.park_gate);
        worker.wake();
        parked.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.try_request(program(key, meta, 0)).unwrap();
        worker.try_request(program(key, meta, 0)).unwrap();
        release.send(()).unwrap();
        let receipt = match wait_event(&worker, &pulses) {
            Event::Step {
                run: RunInfo { tick: 1, .. },
                input,
                ..
            } => input,
            event => panic!("unexpected {event:?}"),
        };
        assert_eq!(receipt.origin, InputOrigin::Programmatic);
        assert_eq!(receipt.map_identity, meta.map_identity);
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::Rejected {
                last_good: Some(RunInfo { tick: 1, .. }),
                ..
            }
        ));
        let consumed = worker.last_good_frame().unwrap().input.unwrap();
        assert_eq!(consumed.receipt, receipt);
        let hash: [u8; 32] = Sha256::digest(serde_json::to_vec(&consumed.frame).unwrap()).into();
        assert_eq!(receipt.frame_hash, hash);
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::Step {
                run: RunInfo { tick: 2, .. },
                input: InputReceipt {
                    origin: InputOrigin::Neutral,
                    ..
                },
                ..
            }
        ));
        let neutral = worker.last_good_frame().unwrap();
        assert_eq!(button(&neutral), rot_scene::input::ButtonState::default());
        assert!(neutral
            .scene
            .objects
            .iter()
            .all(|object| object.transform.translation == [1.0, 1.0, 0.0]));
        let current = worker.current_input_meta(key).unwrap();
        for id in ["unknown", "fire"] {
            let mut malformed = program(key, current, 2);
            if let Command::ProgramStep { frame, .. } = &mut malformed {
                frame.0.insert(
                    id.into(),
                    rot_scene::input::ActionValue::Axis1d { value: 0.0 },
                );
            }
            assert_eq!(
                worker.try_request(malformed).unwrap_err().kind,
                RequestErrorKind::InvalidInput
            );
            assert_eq!(
                worker.current_input_meta(key).unwrap(),
                current,
                "validation-only rejection cannot change input authority"
            );
            let retained = worker.last_good_frame().unwrap();
            assert_eq!(retained.tick, neutral.tick);
            assert_eq!(retained.scene, neutral.scene);
        }
        let (parked, release) = gate(&worker.shared.park_gate);
        worker.wake();
        parked.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.try_request(Command::Play { key }).unwrap();
        worker.try_request(program(key, current, 2)).unwrap();
        let (first_tick, release_first) = gate(&worker.shared.input_gate);
        release.send(()).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::Rejected {
                operation: Operation::Step,
                ..
            }
        ));
        first_tick.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(worker.current_input_meta(key).unwrap().enabled);
        let lease = worker.claim_input(key, current.map_identity).unwrap();
        let current = worker.current_input_meta(key).unwrap();
        worker.try_request(program(key, current, 2)).unwrap();
        let (next_tick, release_next) = gate(&worker.shared.input_gate);
        release_first.send(()).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::Rejected {
                operation: Operation::Step,
                ..
            }
        ));
        next_tick.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(worker.current_input_meta(key).unwrap().claimed);
        worker.publish_key_event(lease, InputKey::A, false).unwrap();
        release_next.send(()).unwrap();
        close(&mut worker);
    }

    // Unique actual-hook boundary: input disables before anyone inspects the
    // debug snapshot; resume preserves the admitted frame but future ticks neutralize.
    #[test]
    fn actual_debug_stop_revokes_without_inspection_and_old_run_cannot_publish() {
        let (mut worker, pulses) = worker(Limits {
            fixed_dt: 0.001,
            ..Limits::default()
        });
        let (scene, authoring) = input_fixture();
        let initial = reset(&mut worker, &pulses, 22, scene.clone(), authoring.clone());
        let point = Breakpoint {
            source_id: "source".into(),
            source_hash: rot_behavior::source_hash(&authoring.sources["source"].text),
            line: 8,
            binding_id: Some("binding-a".into()),
        };
        worker.set_breakpoints(initial, vec![point]).unwrap();
        let key = reset(&mut worker, &pulses, 22, scene, authoring);
        let meta = worker.current_input_meta(key).unwrap();
        let (before, release) = gate(&worker.shared.input_gate);
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        before.recv_timeout(Duration::from_secs(5)).unwrap();
        let lease = worker.claim_input(key, meta.map_identity).unwrap();
        worker.publish_key_event(lease, InputKey::A, true).unwrap();
        release.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while worker.shared.input_enabled.load(Ordering::SeqCst) {
            pulses
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .expect("actual hook revocation deadline");
        }
        assert_eq!(
            worker.claim_input(key, meta.map_identity),
            Err(InputError::NotPlaying)
        );
        assert_eq!(
            worker.publish_key_event(lease, InputKey::A, false),
            Err(InputError::StaleLease)
        );
        let stopped = wait_stop(&worker, &pulses, key);
        assert_eq!(stopped.attempted_tick, 1);
        worker.set_breakpoints(key, Vec::new()).unwrap();
        let (next, release_next) = gate(&worker.shared.input_gate);
        let epoch = worker.current_input_meta(key).unwrap().epoch;
        worker
            .debug_resume(key, stopped.stop, Resume::Continue)
            .unwrap();
        assert!(worker.current_input_meta(key).unwrap().epoch > epoch);
        next.recv_timeout(Duration::from_secs(5)).unwrap();
        let first = worker.last_good_frame().unwrap();
        assert_eq!(first.tick, 1);
        assert_eq!(
            button(&first),
            rot_scene::input::ButtonState {
                held: true,
                pressed: true,
                released: false
            }
        );
        worker.try_request(Command::Pause { key }).unwrap();
        release_next.send(()).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Paused,
                last_good: Some(RunInfo { tick: 2, .. }),
                ..
            }
        ));
        let second = worker.last_good_frame().unwrap();
        assert_eq!(button(&second), rot_scene::input::ButtonState::default());
        assert_eq!(second.scene, first.scene);
        // Continuing a debugger stop never re-arms the old lease. A deliberate
        // Play/Control request can re-enable a fresh claim on the same run.
        let (fresh_tick, release_fresh) = gate(&worker.shared.input_gate);
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        fresh_tick.recv_timeout(Duration::from_secs(5)).unwrap();
        let current = worker.current_input_meta(key).unwrap();
        assert!(!current.claimed);
        let fresh_lease = worker.claim_input(key, current.map_identity).unwrap();
        assert_ne!(fresh_lease.epoch, lease.epoch);
        worker
            .publish_key_event(fresh_lease, InputKey::A, true)
            .unwrap();
        let (fresh_admitted, release_admitted) = gate(&worker.shared.admission_gate);
        release_fresh.send(()).unwrap();
        fresh_admitted.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.try_request(Command::Pause { key }).unwrap();
        release_admitted.send(()).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Paused,
                last_good: Some(RunInfo { tick: 3, .. }),
                ..
            }
        ));
        assert!(button(&worker.last_good_frame().unwrap()).pressed);
        let new_key = worker.advance(23, 0).unwrap();
        assert_ne!(new_key, key);
        assert_eq!(
            worker.publish_key_event(lease, InputKey::A, true),
            Err(InputError::StaleRun)
        );
        assert_eq!(worker.revoke_input(key), Err(InputError::StaleRun));
        close(&mut worker);
    }

    fn debug_fixture() -> (Arc<Scene>, Arc<Authoring>, Breakpoint) {
        let (scene, authoring) = fixture(false);
        let mut authoring = (*authoring).clone();
        let source = authoring.sources.get_mut("source").unwrap();
        source.text = "return {update=function(o,p,dt)\n o.translation[1]=o.translation[1]+dt\n return o\nend}".into();
        let point = Breakpoint {
            source_id: "source".into(),
            source_hash: rot_behavior::source_hash(&source.text),
            line: 3,
            binding_id: Some("binding-a".into()),
        };
        (scene, Arc::new(authoring), point)
    }
    fn wait_stop(worker: &Worker, pulses: &Receiver<()>, key: RunKey) -> Arc<StopSnapshot> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match worker.debug_stop(key) {
                Ok(Some(stop)) => return stop,
                Ok(None) | Err(DebugRequestError::Busy) => {}
                Err(error) => panic!("{error}"),
            }
            pulses
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .expect("debug stop deadline");
        }
    }
    // Unique actor boundary: a hook pause exposes no staged viewport; Next at
    // root return pauses automatic Play only after both bindings commit. Config
    // survives same-document Reset and old run/stop identities cannot resume it.
    #[test]
    fn debugger_next_commits_atomically_and_configuration_requires_explicit_reset() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, authoring, point) = debug_fixture();
        let initial = reset(&mut worker, &pulses, 1, scene.clone(), authoring.clone());
        assert_eq!(
            worker
                .set_breakpoints(initial, vec![point.clone()])
                .unwrap(),
            BreakpointState::ResetRequired
        );
        assert!(worker.debug_stop(initial).unwrap().is_none());
        let key = reset(&mut worker, &pulses, 1, scene.clone(), authoring.clone());
        assert_eq!(
            worker.configured_breakpoints(key).unwrap().as_slice(),
            std::slice::from_ref(&point)
        );
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        let stopped = wait_stop(&worker, &pulses, key);
        assert_eq!(stopped.run, DebugRunId::new(key.reset_epoch));
        assert_eq!(stopped.committed_tick, 0);
        let before = worker.last_good_frame().unwrap();
        assert_eq!(before.tick, 0);
        assert_eq!(*before.scene, *scene);
        worker
            .debug_resume(key, stopped.stop, Resume::Next)
            .unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Paused,
                last_good: Some(RunInfo { tick: 1, .. }),
                ..
            }
        ));
        let committed = worker.last_good_frame().unwrap();
        assert_eq!(committed.tick, 1);
        assert!(committed
            .scene
            .objects
            .iter()
            .all(|o| (o.transform.translation[0] - 1.0 / 60.0).abs() < 1e-6));
        assert!(matches!(
            worker.debug_resume(key, stopped.stop, Resume::Continue),
            Err(DebugRequestError::Backend(DebugError::StaleStop))
        ));
        worker.try_request(Command::Step { key }).unwrap();
        let second = wait_stop(&worker, &pulses, key);
        assert_ne!(second.stop, stopped.stop);
        worker
            .debug_resume(key, second.stop, Resume::Continue)
            .unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::Step {
                run: RunInfo { tick: 2, .. },
                ..
            }
        ));
        // Removing points updates an armed session; Reset then restores count-only.
        assert_eq!(
            worker.set_breakpoints(key, vec![]).unwrap(),
            BreakpointState::Armed
        );
        let quiet = reset(&mut worker, &pulses, 1, scene, authoring);
        assert_eq!(
            worker.set_breakpoints(quiet, vec![]).unwrap(),
            BreakpointState::Disabled
        );
        assert_eq!(
            worker.debug_resume(key, second.stop, Resume::Next),
            Err(DebugRequestError::StaleKey)
        );
        worker.set_breakpoints(quiet, vec![point]).unwrap();
        let replaced = worker.advance(2, 0).unwrap();
        assert!(worker.configured_breakpoints(replaced).unwrap().is_empty());
        close(&mut worker);
    }
    // Debugger controls use try_lock and answer Busy while the worker holds the
    // debugger lock. A pass with no pending live patch must leave that lock alone,
    // or every control call races the worker's idle loop.
    #[test]
    fn idle_pass_does_not_take_the_debugger_lock() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, authoring) = fixture(false);
        reset(&mut worker, &pulses, 1, scene, authoring);
        // Park the worker first, so the next wake is exactly one idle pass.
        let (parked, release) = gate(&worker.shared.park_gate);
        worker.wake();
        parked.recv_timeout(Duration::from_secs(5)).unwrap();
        let held = worker.shared.debugger.lock().unwrap();
        let (parked_again, release_again) = gate(&worker.shared.park_gate);
        release.send(()).unwrap();
        worker.wake();
        let idle_pass = parked_again.recv_timeout(Duration::from_secs(2));
        drop(held);
        let _ = release_again.send(());
        idle_pass.expect("an idle pass waited for the debugger lock");
        close(&mut worker);
    }
    // Unique actor boundary: queued controls cannot wake a hook; cancellation
    // must notify its separate condition variable before any queue capacity exists.
    #[test]
    fn paused_debugger_stop_invalidate_and_shutdown_wake_without_actor_service() {
        for case in 0..6 {
            let command_case = case >= 3;
            let action = case % 3;
            let (mut worker, pulses) = worker(Limits::default());
            let (scene, authoring, mut point) = debug_fixture();
            let authoring = if command_case {
                let mut authoring = (*authoring).clone();
                let source = authoring.sources.get_mut("source").unwrap();
                source.host_api_version = rot_behavior::LIFECYCLE_HOST_API_VERSION;
                source.text="return {command=function(n,a,p,h)\n local next=h.state('count')+1\n return {state={count=next}}\nend, update=function(o,p,dt,h) return {} end}".into();
                point.source_hash = rot_behavior::source_hash(&source.text);
                point.binding_id = Some("application".into());
                authoring.bindings.clear();
                authoring.bindings.insert(
                    "application".into(),
                    BehaviorBinding {
                        target: rot_scene::BindingTarget::Application,
                        source_id: "source".into(),
                        enabled: true,
                        properties: BTreeMap::new(),
                        state_defaults: BTreeMap::from([(
                            "count".into(),
                            rot_scene::StateValue::Number(0.0),
                        )]),
                        commands: BTreeMap::from([(
                            "change".into(),
                            rot_scene::CommandDefinition {
                                arguments: BTreeMap::new(),
                            },
                        )]),
                    },
                );
                Arc::new(authoring)
            } else {
                authoring
            };
            let key = worker.advance(3, 0).unwrap();
            assert_eq!(
                worker.set_breakpoints(key, vec![point]).unwrap(),
                BreakpointState::ResetRequired
            );
            worker
                .try_request(Command::Reset {
                    key,
                    scene: scene.clone(),
                    authoring: authoring.clone(),
                    sounds: Sounds::new(),
                    clips: Default::default(),
                })
                .unwrap();
            assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
            if command_case {
                worker
                    .try_request(Command::Dispatch {
                        key,
                        binding_id: "application".into(),
                        expected_commit_revision: 0,
                        command_id: "change".into(),
                        arguments: BTreeMap::new(),
                    })
                    .unwrap();
            } else {
                worker.try_request(Command::Step { key }).unwrap();
            }
            let stopped = wait_stop(&worker, &pulses, key);
            if command_case {
                assert_eq!(stopped.phase, rot_behavior::Phase::Command);
                assert_eq!(stopped.attempted_tick, 0);
                assert_eq!(
                    (stopped.commit_revision, stopped.attempted_commit_revision),
                    (0, 1)
                );
                assert_eq!(
                    worker
                        .try_request(Command::Dispatch {
                            key,
                            binding_id: "application".into(),
                            expected_commit_revision: 0,
                            command_id: "change".into(),
                            arguments: BTreeMap::new()
                        })
                        .unwrap_err()
                        .kind,
                    RequestErrorKind::DebugStopped
                );
                assert_eq!(
                    worker
                        .last_good_frame()
                        .unwrap()
                        .state
                        .binding("application")
                        .unwrap()["count"],
                    rot_scene::StateValue::Number(0.0)
                );
            }
            assert_eq!(*worker.last_good_frame().unwrap().scene, *scene);
            match action {
                0 => {
                    worker.try_request(Command::Play { key }).unwrap();
                    worker.try_request(Command::Pause { key }).unwrap();
                    // Seed real priority capacity while Lua cannot service it.
                    // These entries become stale at Stop's epoch publication.
                    for _ in 0..CONTROL_CAPACITY {
                        assert!(worker
                            .controls
                            .as_ref()
                            .unwrap()
                            .try_send(Command::Invalidate { key })
                            .is_ok());
                    }
                    let result = worker.stop_immediate(4, 0, None);
                    let current = worker.current_key();
                    assert!(worker.shared.cancel.load(Ordering::SeqCst));
                    if let Err(error) = result {
                        assert_eq!(error.kind, RequestErrorKind::Busy);
                        let until = Instant::now() + Duration::from_secs(5);
                        loop {
                            match worker.try_request(Command::Stop {
                                key: current,
                                recorded_run: None,
                            }) {
                                Ok(()) => break,
                                Err(error) if error.kind == RequestErrorKind::Busy => {
                                    assert!(Instant::now() < until);
                                    thread::park_timeout(Duration::from_millis(1));
                                }
                                Err(error) => panic!("{error}"),
                            }
                        }
                    }
                    assert_eq!(
                        worker.debug_resume(key, stopped.stop, Resume::Continue),
                        Err(DebugRequestError::StaleKey)
                    );
                    assert!(matches!(
                        wait_event(&worker, &pulses),
                        Event::State {
                            state: State::Stopped,
                            ..
                        }
                    ));
                    assert!(worker.last_good_frame().is_none());
                    close(&mut worker);
                }
                1 => {
                    let invalidated = worker.advance(3, 1).unwrap();
                    worker
                        .try_request(Command::Invalidate { key: invalidated })
                        .unwrap();
                    assert!(matches!(
                        wait_event(&worker, &pulses),
                        Event::State {
                            state: State::Invalidated,
                            last_good: Some(RunInfo { tick: 0, .. }),
                            ..
                        }
                    ));
                    assert_eq!(
                        worker.debug_resume(key, stopped.stop, Resume::Next),
                        Err(DebugRequestError::StaleKey)
                    );
                    assert_eq!(*worker.last_good_frame().unwrap().scene, *scene);
                    reset(&mut worker, &pulses, 3, scene, authoring);
                    close(&mut worker);
                }
                _ => close(&mut worker),
            }
        }
    }

    // Unique risk: Stop between the initial epoch check and cancel clear must not
    // revive a queued old Reset. Real bounded channels also expose Busy without a
    // UI send/join wait, even while the owning thread is gated in earlier work.
    #[test]
    fn superseding_stop_wins_activation_race_and_busy_shutdown_drop_never_wait() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, authoring) = fixture(false);
        let (entered, release) = gate(&worker.shared.activation_gate);
        let old = worker.advance(1, 0).unwrap();
        worker
            .try_request(Command::Reset {
                key: old,
                scene: scene.clone(),
                authoring: authoring.clone(),
                sounds: Sounds::new(),
                clips: Default::default(),
            })
            .unwrap();
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        worker.try_request(Command::Play { key: old }).unwrap();
        worker.try_request(Command::Pause { key: old }).unwrap();
        assert_eq!(
            worker
                .try_request(Command::Step { key: old })
                .unwrap_err()
                .kind,
            RequestErrorKind::Busy
        );
        let stopped = worker.stop_immediate(2, 0, None).unwrap();
        assert!(worker.shared.cancel.load(Ordering::SeqCst));
        release.send(()).unwrap();
        assert!(
            matches!(wait_event(&worker,&pulses),Event::State{key,state:State::Stopped,last_good:None,..} if key==stopped)
        );
        assert!(worker.shared.cancel.load(Ordering::SeqCst));
        assert!(worker.take_latest().is_none());
        assert!(worker.last_good_frame().is_none());
        assert_eq!(
            worker
                .try_request(Command::Step { key: old })
                .unwrap_err()
                .kind,
            RequestErrorKind::StaleKey
        );
        close(&mut worker);

        let (mut worker, _) = self::worker(Limits::default());
        let (entered, release) = gate(&worker.shared.activation_gate);
        let key = worker.advance(1, 0).unwrap();
        worker
            .try_request(Command::Reset {
                key,
                scene,
                authoring,
                sounds: Sounds::new(),
                clips: Default::default(),
            })
            .unwrap();
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        for generation in 2..=3 {
            let key = worker.advance(generation, 0).unwrap();
            worker.try_request(Command::Invalidate { key }).unwrap();
        }
        let key = worker.advance(4, 0).unwrap();
        assert_eq!(
            worker
                .try_request(Command::Stop {
                    key,
                    recorded_run: None
                })
                .unwrap_err()
                .kind,
            RequestErrorKind::Busy
        );
        worker.request_shutdown().unwrap();
        let owning_thread = worker.thread.take().unwrap();
        drop(worker); // Blocking Drop would deadlock before release.
        release.send(()).unwrap();
        owning_thread.join().unwrap();
    }

    // Unique risk: a coalesced wake cannot strand a current control behind an
    // already-stale control when a paused worker returns to its blocking wait.
    #[test]
    fn parked_worker_drains_stale_priority_without_another_ui_wake() {
        let (mut worker, _) = worker(Limits::default());
        let (entered, release) = gate(&worker.shared.park_gate);
        worker.wake();
        entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let stale = worker.advance(1, 0).unwrap();
        worker
            .try_request(Command::Invalidate { key: stale })
            .unwrap();
        let current = worker.stop_immediate(2, 0, None).unwrap();
        release.send(()).unwrap();
        // No poll_event (which wakes on consumed output), queue retry or other UI
        // action occurs before this direct receive observes the current ack.
        assert!(
            matches!(worker.events.recv_timeout(Duration::from_secs(5)).unwrap(), Event::State { key, state: State::Stopped, last_good: None, .. } if key == current)
        );
        close(&mut worker);
    }

    // Unique risk: actor routing must preserve last-good runtime across failed Reset
    // and roll back both objects/tick on a later-binding failure, without authored writes.
    #[test]
    fn failed_ticks_and_resets_preserve_last_good_runtime_and_authored_input() {
        let (mut worker, pulses) = worker(Limits::default());
        let (scene, authoring) = fixture(true);
        let first = reset(&mut worker, &pulses, 7, scene.clone(), authoring.clone());
        worker.try_request(Command::Step { key: first }).unwrap();
        assert!(
            matches!(wait_event(&worker,&pulses),Event::Error{key,operation:Operation::Step,last_good:Some(RunInfo{tick:0,..}),..} if key==first)
        );
        let retained = worker.last_good_frame().unwrap();
        assert_eq!(retained.tick, 0);
        assert_eq!(*retained.scene, *scene);
        let mut invalid = (*authoring).clone();
        invalid.sources.get_mut("source").unwrap().text = "return function unfinished(".into();
        let attempted = worker.advance(7, 0).unwrap();
        worker
            .try_request(Command::Reset {
                key: attempted,
                scene: scene.clone(),
                authoring: Arc::new(invalid),
                sounds: Sounds::new(),
                clips: Default::default(),
            })
            .unwrap();
        match wait_event(&worker, &pulses) {
            Event::Error {
                key,
                operation: Operation::Reset,
                diagnostic,
                last_good: Some(info),
            } => {
                assert_eq!(key, attempted);
                assert_eq!(diagnostic.code, DiagnosticCode::Compile);
                assert_eq!(diagnostic.source_id.as_deref(), Some("source"));
                assert!(diagnostic.source_hash.is_some());
                assert_eq!(
                    info,
                    RunInfo {
                        key: first,
                        tick: 0
                    }
                );
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(worker.take_latest().is_none());
        assert_eq!(worker.last_good_frame().unwrap().key, first);
        let (_, valid) = fixture(false);
        let repaired = reset(&mut worker, &pulses, 7, scene.clone(), valid);
        worker.try_request(Command::Step { key: repaired }).unwrap();
        assert!(
            matches!(wait_event(&worker,&pulses),Event::Step{key,run:RunInfo{tick:1,..},..} if key==repaired)
        );
        let good = worker.last_good_frame().unwrap();
        for object in &good.scene.objects {
            assert!((object.transform.translation[0] - 1.0 / 60.0).abs() < 1e-6);
        }
        assert_eq!(scene.objects[0].transform.translation[0], 0.0);
        assert_eq!(scene.objects[1].transform.translation[0], 0.0);
        let invalidated = worker.advance(7, 1).unwrap();
        worker
            .try_request(Command::Invalidate { key: invalidated })
            .unwrap();
        assert!(
            matches!(wait_event(&worker,&pulses),Event::State{state:State::Invalidated,last_good:Some(RunInfo{key,..}),..} if key==repaired)
        );
        assert!(worker.take_latest().is_none());
        assert_eq!(worker.last_good_frame().unwrap().key, repaired);
        let stopped = worker.stop_immediate(8, 0, None).unwrap();
        assert!(
            matches!(wait_event(&worker,&pulses),Event::State{key,state:State::Stopped,last_good:None,..} if key==stopped)
        );
        assert!(worker.last_good_frame().is_none());
        close(&mut worker);
    }

    // Unique risk: play frames must coalesce instead of queueing, paused Step must
    // commit exactly once, output backpressure/disconnect must not prevent shutdown,
    // and a long scheduling stall cannot create unbounded catch-up debt.
    #[test]
    fn play_pause_step_coalesce_frames_and_ack_backpressure_allows_shutdown() {
        let (mut worker, pulses) = worker(Limits {
            fixed_dt: 0.001,
            ..Limits::default()
        });
        let (scene, authoring) = fixture(false);
        let key = reset(&mut worker, &pulses, 1, scene, authoring);
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        let until = Instant::now() + Duration::from_secs(5);
        while worker.last_good_frame().is_none_or(|frame| frame.tick < 3) {
            pulses
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .unwrap();
        }
        worker.try_request(Command::Pause { key }).unwrap();
        let tick = match wait_event(&worker, &pulses) {
            Event::State {
                state: State::Paused,
                last_good: Some(info),
                ..
            } => info.tick,
            other => panic!("unexpected {other:?}"),
        };
        assert!(tick >= 3);
        let displayed = worker.take_latest().unwrap();
        assert_eq!(displayed.tick, tick);
        assert!(worker.take_latest().is_none());
        worker.try_request(Command::Step { key }).unwrap();
        assert!(
            matches!(wait_event(&worker,&pulses),Event::Step{run:RunInfo{tick:next,..},..} if next==tick+1)
        );
        assert_eq!(displayed.tick, tick);
        worker.try_request(Command::Pause { key }).unwrap();
        assert!(
            matches!(wait_event(&worker,&pulses),Event::State{last_good:Some(RunInfo{tick:next,..}),..} if next==tick+1)
        );
        let (full, release) = gate(&worker.shared.ack_full_gate);
        // Fill the real bounded acknowledgement channel without consuming it. The
        // private gate fires only once production try_send observes actual Full.
        for _ in 0..EVENT_CAPACITY + COMMAND_CAPACITY + 2 {
            match worker.try_request(Command::Pause { key }) {
                Ok(()) => {}
                Err(error) if error.kind == RequestErrorKind::Busy => {
                    thread::park_timeout(Duration::from_millis(1));
                }
                Err(error) => panic!("{error}"),
            }
        }
        // Finish feeding until the Full observation, using a bounded test deadline.
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match full.try_recv() {
                Ok(()) => break,
                Err(TryRecvError::Empty) => {
                    assert!(Instant::now() < until);
                    let _ = worker.try_request(Command::Pause { key });
                    thread::park_timeout(Duration::from_millis(1));
                }
                Err(e) => panic!("{e}"),
            }
        }
        worker.request_shutdown().unwrap();
        release.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !worker.finished() {
            assert!(Instant::now() < until);
            thread::park_timeout(Duration::from_millis(1));
        }
        let base = Instant::now();
        let dt = Duration::from_millis(10);
        assert_eq!(
            next_due(base, base + Duration::from_millis(2), dt),
            base + dt
        );
        assert_eq!(
            next_due(base, base + Duration::from_secs(10), dt),
            base + Duration::from_secs(10) + dt
        );
    }

    #[test]
    fn live_patch_coalesces_and_updates_paused_and_playing_component_run() {
        use rot_scene::component_scene::{
            Component, ComponentInstance, ComponentScene, Geometry, ObjectNode,
        };
        use rot_scene::{BehaviorBinding, BindingTarget, Light, PropertyValue};

        let (mut worker, pulses) = worker(Limits {
            fixed_dt: 0.01,
            ..Limits::default()
        });
        let mut scene = ComponentScene {
            folders: Default::default(),
            id: "live-worker".into(),
            objects: vec![ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: "box".into(),
                name: "Box".into(),
                enabled: true,
                parent: None,
                transform: Transform::default(),
                components: vec![ComponentInstance {
                    id: "mesh".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.0; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                }],
            }],
            prefabs: BTreeMap::new(),
            runtime_prefabs: BTreeMap::new(),
            open_parts: Vec::new(),
            materials: BTreeMap::new(),
            display: Default::default(),
            background: None,
            sky: None,
            sky_image: None,
            fog: None,
            post_process: None,
            screen_color: None,
            ambient: None,
            sources: BTreeMap::from([(
                "asset-lua-src".into(),
                rot_scene::BehaviorSource {
                    label: Some("Scripts/box.lua".into()),
                    language_id: LANGUAGE_ID.into(),
                    host_api_version: rot_behavior::INPUT_HOST_API_VERSION,
                    text: "return { on_update = function(t, p) t.translation[1] = t.translation[1] + p.step end }".into(),
                },
            )]),
            script_files: BTreeMap::new(),
            script_modules: BTreeMap::new(),
            animation_clips: BTreeMap::new(),
            timeline_sequences: BTreeMap::new(),
            actions: BTreeMap::new(),
            hud: Default::default(),
            gameplay_camera: None,
            gravity: None,
            shadow_distance: None,
            wind: None,
            baked_lighting: None,
            lightmap_texels_per_metre: None,
            physics_materials: Default::default(),
        };
        let mut light_obj = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "lamp".into(),
            name: "Lamp".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "lamp-light".into(),
                enabled: true,
                kind: Component::Light {
                    color: [1.0, 1.0, 1.0],
                    intensity: 1.0,
                    kind: Light::point(None).kind,
                    affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                    cookie: None,
                    light_shafts: false,
                },
            }],
        };
        scene.objects.push(light_obj.clone());
        let mut box_node = scene.objects[0].clone();
        box_node.components.push(ComponentInstance {
            id: "script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("box".into()),
                    source_id: "asset-lua-src".into(),
                    enabled: true,
                    properties: BTreeMap::from([("step".into(), PropertyValue::Number(1.0))]),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: rot_scene::component_scene::ScriptMovement::Ordinary,
            },
        });
        scene.objects[0] = box_node;

        let key = worker.advance(1, 0).unwrap();
        worker
            .try_request(Command::ResetComponent {
                physics: Default::default(),
                meshes: Default::default(),
                key,
                scene: Arc::new(scene.clone()),
                sounds: Default::default(),
                clips: Arc::default(),
            })
            .unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Reset { .. }));
        let _initial = worker.take_latest().unwrap();

        // Coalesced live patch while paused: move `lamp` twice and update `lamp-light` intensity.
        let mut p1 = rot_behavior::LiveComponentPatch::default();
        p1.transforms.insert(
            "lamp".into(),
            Transform {
                translation: [1.0, 0.0, 0.0],
                ..Transform::default()
            },
        );
        let mut p2 = rot_behavior::LiveComponentPatch::default();
        p2.transforms.insert(
            "lamp".into(),
            Transform {
                translation: [7.0, 2.0, 0.0],
                ..Transform::default()
            },
        );
        if let Component::Light { intensity, .. } = &mut light_obj.components[0].kind {
            *intensity = 12.0;
        }
        p1.components
            .push(("lamp".into(), light_obj.components[0].clone()));

        // Coalescing applies to patches that are pending together. Hold the
        // worker between passes so it cannot publish p1 before p2 arrives.
        let (parked, release) = gate(&worker.shared.park_gate);
        worker.wake();
        parked.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(worker.submit_live_patch(key, None, p1));
        assert!(worker.submit_live_patch(key, None, p2));
        release.send(()).unwrap();

        let until = Instant::now() + Duration::from_secs(5);
        let paused_frame = loop {
            if let Some(f) = worker.take_latest() {
                if f.component_transforms.as_ref().unwrap()[1].translation == [7.0, 2.0, 0.0] {
                    break f;
                }
            }
            assert!(Instant::now() < until);
            pulses
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .unwrap();
        };
        assert_eq!(paused_frame.tick, 0);
        assert_eq!(paused_frame.commit_revision, 1);
        assert_eq!(
            paused_frame
                .draw_frame
                .as_ref()
                .unwrap()
                .hierarchy()
                .unwrap()
                .lighting()
                .light("lamp-light")
                .unwrap()
                .intensity,
            12.0
        );

        // Resume Play and verify ticks continue running while a live script-property patch arrives.
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        let mut p3 = rot_behavior::LiveComponentPatch::default();
        if let Component::Script { binding, .. } = &mut scene.objects[0].components[1].kind {
            binding
                .properties
                .insert("step".into(), PropertyValue::Number(10.0));
        }
        p3.components
            .push(("box".into(), scene.objects[0].components[1].clone()));
        assert!(worker.submit_live_patch(key, None, p3));
        let until = Instant::now() + Duration::from_secs(5);
        let running = loop {
            if let Some(f) = worker.last_good_frame() {
                if f.tick >= 3
                    && f.component_transforms.as_ref().unwrap()[0].translation[0] > f.tick as f32
                {
                    break f;
                }
            }
            assert!(Instant::now() < until);
            pulses
                .recv_timeout(until.saturating_duration_since(Instant::now()))
                .unwrap();
        };
        assert_eq!(
            running.component_transforms.as_ref().unwrap()[1].translation,
            [7.0, 2.0, 0.0]
        );

        worker.request_shutdown().unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while !worker.finished() {
            assert!(Instant::now() < until);
            thread::park_timeout(Duration::from_millis(1));
        }
    }

    /// An example scene from `examples/content/<example>` with its scripts
    /// baked from the example's `Assets` folder.
    fn baked_example(example: &str, scene: &str) -> ComponentScene {
        use rot_scene::component_scene::ScriptFile;
        let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content")
            .join(example);
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("Assets")).unwrap();
        for entry in std::fs::read_dir(example.join("Assets")).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(
                entry.path(),
                temp.path().join("Assets").join(entry.file_name()),
            )
            .unwrap();
        }
        let (assets, issues) = rot_assets::AssetStore::open_project(temp.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        let mut scene = ComponentScene::read_project_scene(&example.join(scene)).unwrap();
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

    fn reset_component(
        worker: &mut Worker,
        pulses: &Receiver<()>,
        scene: ComponentScene,
    ) -> RunKey {
        let key = worker.advance(1, 0).unwrap();
        worker
            .try_request(Command::ResetComponent {
                physics: Default::default(),
                meshes: Default::default(),
                key,
                scene: Arc::new(scene),
                sounds: Sounds::new(),
                clips: Default::default(),
            })
            .unwrap();
        assert!(matches!(wait_event(worker, pulses), Event::Reset { .. }));
        key
    }

    #[test]
    fn input_sample_edits_and_submits_a_note_and_a_password_in_editor_play() {
        use rot_scene::game_ui::UiInput;

        let scene = baked_example("ui-input", "notes-and-password.scene.json");
        let mut worker = Worker::start_with_limits(Limits::default(), None).unwrap();
        let key = worker.advance(1, 0).unwrap();
        worker
            .try_request(Command::ResetComponent {
                key,
                scene: Arc::new(scene),
                sounds: Sounds::new(),
                clips: Default::default(),
                meshes: Default::default(),
                physics: Default::default(),
            })
            .unwrap();
        let reset = worker.events.recv().unwrap();
        assert!(matches!(reset, Event::Reset { .. }), "{reset:?}");
        let start = worker.last_good_frame().unwrap();
        let send = |input, note, password, status| {
            worker
                .try_request(Command::GameUi {
                    key,
                    scene_id: start.scene.id.clone(),
                    visit: start.visit_number(),
                    input,
                })
                .unwrap();
            // Pause is queued after GameUi and acknowledges without stepping.
            // If an input was ignored, the old frame fails the assertions.
            worker.try_request(Command::Pause { key }).unwrap();
            let ack = worker.events.recv().unwrap();
            assert!(
                matches!(
                    ack,
                    Event::State {
                        state: State::Paused,
                        ..
                    }
                ),
                "{ack:?}"
            );
            let frame = worker.last_good_frame().unwrap();
            assert_eq!(frame.tick, 0);
            let ui = frame.draw_frame.as_ref().unwrap().ui().unwrap();
            for (object, expected) in [("note", note), ("password", password)] {
                let (entry, _) = ui.input_field(object).unwrap();
                assert_eq!(ui.input_text(entry), Some(expected), "{object}");
            }
            assert_eq!(ui.overrides["status-text"].text.as_deref(), Some(status));
        };

        // The Game view sends full text after typing, Shift+Enter and paste.
        // Use the same text and ordered callbacks as the player sample test.
        let note = "Two lines\nbring rope\nbring water";
        for text in ["Two lines", "Two lines\n", note] {
            send(
                UiInput::TextChanged("note".into(), text.into()),
                text,
                "",
                "Note changed",
            );
        }
        send(UiInput::Submit("note".into()), note, "", "Note submitted");
        let password = "e\u{301}👩‍🚀سلام";
        send(
            UiInput::TextChanged("password".into(), password.into()),
            note,
            password,
            "Password changed",
        );
        send(
            UiInput::Submit("password".into()),
            note,
            password,
            "Password submitted",
        );

        worker.request_shutdown().unwrap();
        worker.thread.take().unwrap().join().unwrap();
    }

    /// P5B-129: in editor Play a scroll of the Game view's list reaches the
    /// list's `ui_scrolled` listeners, as it does in a built game (P5B-101).
    #[test]
    fn a_scroll_reaches_ui_scrolled_listeners_in_editor_play() {
        use rot_scene::game_ui::UiInput;
        let (mut worker, pulses) = worker(Limits::default());
        let key = reset_component(
            &mut worker,
            &pulses,
            baked_example("ui-scroll", "save-list.scene.json"),
        );
        worker.try_request(Command::Step { key }).unwrap();
        assert!(matches!(wait_event(&worker, &pulses), Event::Step { .. }));
        let hint = |frame: &Frame| {
            frame
                .draw_frame
                .as_ref()
                .and_then(|draw| draw.ui())
                .and_then(|ui| ui.overrides.get("hint-text"))
                .and_then(|entry| entry.text.clone())
        };
        let shown = worker.last_good_frame().unwrap();
        assert_eq!(hint(&shown), None, "the hint starts as authored");
        // What the Game view sends when a player drags the list up by 100.
        worker
            .try_request(Command::GameUi {
                key,
                scene_id: shown.scene.id.clone(),
                visit: shown.visit_number(),
                input: UiInput::Scrolled("saves".into(), 100.0 / 310.0),
            })
            .unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        let scrolled = loop {
            let frame = worker.last_good_frame().unwrap();
            if hint(&frame).is_some() {
                break frame;
            }
            assert!(
                Instant::now() < until,
                "the scroll never reached the script"
            );
            let _ = pulses.recv_timeout(Duration::from_millis(20));
        };
        assert_eq!(hint(&scrolled).as_deref(), Some("32% down the list"));
        close(&mut worker);
    }

    /// P5B-129: mouse motion the Game view publishes in editor Play turns the
    /// Cart Course's follow camera by the distance moved (P5B-126): 60
    /// pixels are 9° whatever the tick rate. As a rate, one 120 Hz tick
    /// would turn 4.5°.
    #[test]
    fn mouse_look_reaches_the_follow_camera_as_a_distance_in_editor_play() {
        let (mut worker, pulses) = worker(Limits {
            fixed_dt: 1.0 / 120.0,
            ..Limits::default()
        });
        let key = reset_component(
            &mut worker,
            &pulses,
            baked_example("chase-camera", "cart-course.scene.json"),
        );
        let yaw = |frame: &Frame| {
            let samples = frame
                .draw_frame
                .as_ref()
                .unwrap()
                .chase_camera_samples()
                .unwrap();
            rot_scene::chase_sample(samples, "chase-view")
                .unwrap()
                .look
                .yaw_degrees
        };
        assert_eq!(yaw(&worker.last_good_frame().unwrap()), 0.0);
        let meta = worker.current_input_meta(key).unwrap();
        let (first, release_first) = gate(&worker.shared.input_gate);
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        first.recv_timeout(Duration::from_secs(5)).unwrap();
        let lease = worker.claim_input(key, meta.map_identity).unwrap();
        worker
            .publish_native_frame(
                lease,
                &NativeInputFrame {
                    motion: [60.0, 0.0],
                    ..NativeInputFrame::default()
                },
            )
            .unwrap();
        let (second, release_second) = gate(&worker.shared.input_gate);
        release_first.send(()).unwrap();
        second.recv_timeout(Duration::from_secs(5)).unwrap();
        let moved = worker.last_good_frame().unwrap();
        assert_eq!(moved.tick, 1);
        let turned = yaw(&moved);
        assert!((turned - 9.0).abs() < 1e-4, "60 pixels turned {turned}°");
        // The motion is used once: the next tick adds nothing.
        let (third, release_third) = gate(&worker.shared.input_gate);
        release_second.send(()).unwrap();
        third.recv_timeout(Duration::from_secs(5)).unwrap();
        let after = worker.last_good_frame().unwrap();
        assert_eq!(after.tick, 2);
        assert!((yaw(&after) - turned).abs() < 1e-9, "{}", yaw(&after));
        worker.try_request(Command::Pause { key }).unwrap();
        release_third.send(()).unwrap();
        close(&mut worker);
    }
    /// P5B-265: what the Game view publishes in editor Play switches a
    /// Text's prompt, and so does input while the game's menu pauses it.
    #[test]
    fn a_prompt_follows_the_device_in_editor_play_and_in_a_paused_menu() {
        use rot_scene::game_ui::UiElement;
        use rot_scene::input::MenuInput;
        let text = serde_json::json!({"format": "rot-scene", "format_version": 23, "scene": {
            "id": "prompt", "objects": [
                {"id": "player", "name": "Player", "enabled": true, "parent": null,
                    "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                        "scale": [1.0, 1.0, 1.0]},
                    "components": [{"id": "script", "enabled": true, "type": "script",
                        "binding": {"object_id": "player", "source_id": "prompt-script",
                            "enabled": true, "properties": {}},
                        "source_kind": "asset"}]},
                {"id": "canvas", "name": "Canvas", "enabled": true, "parent": null,
                    "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                        "scale": [1.0, 1.0, 1.0]},
                    "components": [
                        {"id": "canvas-canvas", "enabled": true, "type": "ui_canvas"}]},
                {"id": "hint", "name": "Hint", "enabled": true, "parent": "canvas",
                    "transform": {"translation": [0.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0],
                        "scale": [1.0, 1.0, 1.0]},
                    "components": [
                        {"id": "hint-rect", "enabled": true, "type": "ui_rect"},
                        {"id": "hint-text", "enabled": true, "type": "ui_text",
                            "text": "{action:jump}"}]}
            ]
        }});
        let mut scene = ComponentScene::read_json(text.to_string().as_bytes()).unwrap();
        scene.actions = serde_json::from_value(serde_json::json!({"jump": {"kind":
            {"type": "button", "keys": ["space"], "gamepad_buttons": ["south"]}}}))
        .unwrap();
        let script = r#"return { on_update = function(_, _, _, host)
          if host.input_device() == "gamepad" then host.ui.pause(true) end
        end }"#;
        let file = rot_scene::component_scene::ScriptFile {
            asset_id: "prompt-script".into(),
            path: "Assets/prompt.lua".into(),
            text: script.into(),
        };
        scene
            .bake_script_assets([("prompt-script".to_owned(), file)].into())
            .unwrap();

        let (mut worker, pulses) = worker(Limits::default());
        let key = reset_component(&mut worker, &pulses, scene);
        let until = |worker: &Worker, wanted: &str| {
            let deadline = Instant::now() + Duration::from_secs(60);
            loop {
                let frame = worker.last_good_frame().unwrap();
                let ui = frame
                    .draw_frame
                    .as_ref()
                    .and_then(|draw| draw.ui())
                    .unwrap();
                let rows = &ui.plan.layers[0].rows;
                let element = rows.iter().find_map(|row| row.elements.first()).unwrap();
                let UiElement::Text { id, value } = element else {
                    panic!("a Text");
                };
                let shown = ui.text(id, value).into_owned();
                if shown == wanted {
                    return frame.tick;
                }
                assert!(Instant::now() < deadline, "still {shown}, not {wanted}");
                let _ = pulses.recv_timeout(Duration::from_millis(20));
            }
        };
        until(&worker, "Space");
        let meta = worker.current_input_meta(key).unwrap();
        worker.try_request(Command::Play { key }).unwrap();
        assert!(matches!(
            wait_event(&worker, &pulses),
            Event::State {
                state: State::Playing,
                ..
            }
        ));
        let lease = worker.claim_input(key, meta.map_identity).unwrap();
        let south = NativeInputFrame {
            gamepad: Some(rot_scene::input::GamepadFrame {
                connected: true,
                events: vec![rot_scene::input::GamepadEvent::Button(
                    rot_scene::input::GamepadButton::South,
                    true,
                )],
                ..Default::default()
            }),
            ..Default::default()
        };
        worker.publish_native_frame(lease, &south).unwrap();
        let paused = until(&worker, "South");
        // The script paused the game in that tick; its menu takes a key.
        let menu = NativeInputFrame {
            menu: MenuInput {
                keyboard: true,
                ..Default::default()
            },
            ..Default::default()
        };
        worker.publish_native_frame(lease, &menu).unwrap();
        assert_eq!(until(&worker, "Space"), paused, "no tick ran");
        close(&mut worker);
    }
}

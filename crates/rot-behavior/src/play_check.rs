//! Bounded, isolated fixed-step checks against a captured authored session.
use crate::play_test::PlayTestAssets;
use crate::scene_change::{start_next_scene, NextScene};
use crate::{Diagnostic, DiagnosticCode, Engine, Limits, Runtime, SceneRequest, SceneSession};
use rot_scene::{
    component_scene::ComponentScene, input::ActionFrame, physics_settings::PhysicsSettings,
    Session, StateValue,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

pub const FORMAT: &str = "rot-play-check";
pub const VERSION: u32 = 1;
pub const PACKAGED_PATH: &str = "resources/play-check.json";
pub const MAX_CASE_BYTES: usize = 1024 * 1024;
/// One minute at the standard fixed tick.
pub const MAX_FRAMES: usize = 3600;
pub const MAX_EXPECTATIONS: usize = 8;
pub const MAX_EXPECTED_TEXT_BYTES: usize = 256;
pub const MAX_RUN_TIME: Duration = Duration::from_secs(5);

pub fn sidecar_path(scene: &Path) -> PathBuf {
    scene.with_extension("play-check.json")
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// Pin the ordered file key and scene name pairs passed to the Play session.
pub fn build_scene_list_sha256(entries: &[(String, String)]) -> String {
    hash(&serde_json::to_vec(entries).expect("string pairs serialize to JSON"))
}

fn is_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CheckIdentity {
    pub scene_sha256: String,
    pub action_map_sha256: String,
    pub resources_sha256: String,
    pub tick_nanos: u64,
}

impl CheckIdentity {
    pub fn capture(
        session: &Session,
        resources_sha256: String,
        tick_nanos: u64,
    ) -> Result<Self, String> {
        let bytes = session
            .snapshot_bytes()
            .map_err(|error| error.to_string())?;
        Self::for_saved_scene(
            hash(&bytes),
            &session.authoring().actions,
            resources_sha256,
            tick_nanos,
        )
    }

    pub fn for_saved_scene(
        scene_sha256: String,
        actions: &rot_scene::input::ActionMap,
        resources_sha256: String,
        tick_nanos: u64,
    ) -> Result<Self, String> {
        if !is_hash(&scene_sha256)
            || !is_hash(&resources_sha256)
            || !(1_000_000..=1_000_000_000).contains(&tick_nanos)
        {
            return Err(
                "play check requires scene and resource digests and fixed tick of 1ms..=1s".into(),
            );
        }
        let actions = serde_json::to_vec(&rot_scene::input::action_map_identity_wire(actions))
            .map_err(|error| error.to_string())?;
        Ok(Self {
            scene_sha256,
            action_map_sha256: hash(&actions),
            resources_sha256,
            tick_nanos,
        })
    }

    fn validate(&self) -> Result<(), String> {
        if ![
            &self.scene_sha256,
            &self.action_map_sha256,
            &self.resources_sha256,
        ]
        .into_iter()
        .all(|digest| is_hash(digest))
            || !(1_000_000..=1_000_000_000).contains(&self.tick_nanos)
        {
            return Err("invalid play check scene, action, resource or fixed-tick identity".into());
        }
        Ok(())
    }

    pub fn stale_fields(&self, current: &Self) -> Vec<&'static str> {
        [
            (self.scene_sha256 != current.scene_sha256, "scene/source"),
            (
                self.action_map_sha256 != current.action_map_sha256,
                "input map",
            ),
            (
                self.resources_sha256 != current.resources_sha256,
                "resources",
            ),
            (self.tick_nanos != current.tick_nanos, "fixed tick"),
        ]
        .into_iter()
        .filter_map(|(different, label)| different.then_some(label))
        .collect()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayCheck {
    pub format: String,
    pub version: u32,
    pub name: String,
    pub identity: CheckIdentity,
    pub frames: Vec<ActionFrame>,
    pub expectations: Vec<Expectation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_load: Option<ExpectedSceneLoad>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExpectedSceneLoad {
    pub file: String,
    pub scene_id: String,
    pub identity: CheckIdentity,
    pub build_scenes_sha256: String,
}

impl PlayCheck {
    /// Whether the recording carries typed commands (`$commands`), which
    /// only the editor and a Development Build may run.
    pub fn has_typed_commands(&self) -> bool {
        self.frames
            .iter()
            .any(|frame| frame.0.contains_key(rot_scene::input::COMMANDS_ID))
    }
}

impl ExpectedSceneLoad {
    fn validate(&self, source: &CheckIdentity) -> Result<(), String> {
        rot_scene::validate_scene_file(&self.file).map_err(|error| error.to_string())?;
        rot_scene::validate_id(&self.scene_id).map_err(|error| error.to_string())?;
        self.identity.validate()?;
        if !is_hash(&self.build_scenes_sha256) {
            return Err("invalid Scenes in Build identity".into());
        }
        if self.identity.tick_nanos != source.tick_nanos {
            return Err("both scenes must use the same fixed tick".into());
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    pub select: Selection,
    pub comparison: Comparison,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Selection {
    Tick,
    Translation { object_id: String },
    ObjectEnabled { object_id: String },
    State { binding_id: String, field: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Comparison {
    Equals {
        expected: StateValue,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tolerance: Option<f64>,
    },
    Range {
        min: f64,
        max: f64,
    },
}

impl PlayCheck {
    pub fn validate(&self) -> Result<(), String> {
        if self.format != FORMAT || self.version != VERSION {
            return Err("expected rot-play-check version 1".into());
        }
        if self.name.is_empty()
            || self.name.len() > 128
            || self.name.trim() != self.name
            || self.name.chars().any(char::is_control)
        {
            return Err("play check name requires 1..128 UTF-8 bytes without controls or surrounding whitespace".into());
        }
        let count = self.expectations.len() + usize::from(self.scene_load.is_some());
        if self.frames.is_empty()
            || self.frames.len() > MAX_FRAMES
            || !(1..=MAX_EXPECTATIONS).contains(&count)
        {
            return Err(format!(
                "play check requires 1..{MAX_FRAMES} frames and 1..{MAX_EXPECTATIONS} expectations"
            ));
        }
        self.identity.validate()?;
        if let Some(load) = &self.scene_load {
            load.validate(&self.identity)
                .map_err(|error| format!("scene load expectation: {error}"))?;
        }
        for (index, expectation) in self.expectations.iter().enumerate() {
            expectation
                .validate()
                .map_err(|error| format!("expectation {}: {error}", index + 1))?;
        }
        Ok(())
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_CASE_BYTES {
            return Err(format!("play check exceeds {MAX_CASE_BYTES} bytes"));
        }
        let case: Self = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        case.validate()?;
        Ok(case)
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(|error| error.to_string())?;
        if bytes.len() > MAX_CASE_BYTES {
            return Err(format!("play check exceeds {MAX_CASE_BYTES} bytes"));
        }
        Ok(bytes)
    }
}

impl Expectation {
    fn validate(&self) -> Result<(), String> {
        let id = |value: &str| rot_scene::validate_id(value).map_err(|error| error.to_string());
        match &self.select {
            Selection::Tick => (),
            Selection::Translation { object_id } | Selection::ObjectEnabled { object_id } => {
                id(object_id)?;
            }
            Selection::State { binding_id, field } => {
                id(binding_id)?;
                id(field)?;
            }
        }
        match &self.comparison {
            Comparison::Equals {
                expected,
                tolerance,
            } => {
                expected.validate().map_err(|error| error.to_string())?;
                if matches!(expected, StateValue::Text(value) if value.len() > MAX_EXPECTED_TEXT_BYTES)
                {
                    return Err("expected state text exceeds 256 UTF-8 bytes".into());
                }
                if tolerance.is_some_and(|n| !n.is_finite() || n < 0.)
                    || tolerance.is_some()
                        && !matches!(expected, StateValue::Number(_) | StateValue::Vec3(_))
                {
                    return Err(
                        "optional nonnegative finite tolerance requires a number or vec3".into(),
                    );
                }
                match (&self.select, expected) {
                    (Selection::Tick, StateValue::Number(value))
                        if (0.0..=MAX_FRAMES as f64).contains(value)
                            && value.fract() == 0.
                            && tolerance.is_none() => {}
                    (Selection::Tick, _) => {
                        return Err(format!(
                            "tick requires an exact integer expectation in 0..={MAX_FRAMES}"
                        ));
                    }
                    (Selection::Translation { .. }, StateValue::Vec3(_))
                    | (Selection::ObjectEnabled { .. }, StateValue::Bool(_))
                    | (Selection::State { .. }, _) => (),
                    (Selection::ObjectEnabled { .. }, _) => {
                        return Err("object enabled requires a boolean expectation".into())
                    }
                    (Selection::Translation { .. }, _) => {
                        return Err("translation requires a vec3 expectation".into())
                    }
                }
            }
            Comparison::Range { min, max } => {
                if !min.is_finite() || !max.is_finite() || min > max {
                    return Err("range requires finite ordered bounds".into());
                }
                if !matches!(self.select, Selection::State { .. }) {
                    return Err("range requires a numeric state selector".into());
                }
            }
        }
        Ok(())
    }

    fn observe(
        &self,
        scene: &rot_scene::Scene,
        tick: u64,
        runtime: Option<&Runtime>,
    ) -> Option<StateValue> {
        match &self.select {
            Selection::Tick => Some(StateValue::Number(tick as f64)),
            Selection::Translation { object_id } => {
                if let Some(translation) =
                    runtime.and_then(|runtime| runtime.object_translation(object_id))
                {
                    return Some(StateValue::Vec3(translation.map(f64::from)));
                }
                scene
                    .objects
                    .iter()
                    .find(|object| object.id == *object_id)
                    .map(|object| StateValue::Vec3(object.transform.translation.map(f64::from)))
            }
            Selection::ObjectEnabled { object_id } => {
                runtime?.object_enabled(object_id).map(StateValue::Bool)
            }
            Selection::State { binding_id, field } => {
                runtime?.state().binding(binding_id)?.get(field).cloned()
            }
        }
    }

    fn matches(&self, actual: &StateValue) -> bool {
        match (&self.comparison, actual) {
            (
                Comparison::Equals {
                    expected: StateValue::Number(expected),
                    tolerance,
                },
                StateValue::Number(actual),
            ) => expected == actual || (*expected - *actual).abs() <= tolerance.unwrap_or(0.),
            (
                Comparison::Equals {
                    expected: StateValue::Vec3(expected),
                    tolerance,
                },
                StateValue::Vec3(actual),
            ) => expected
                .iter()
                .zip(actual)
                .all(|(e, a)| e == a || (*e - *a).abs() <= tolerance.unwrap_or(0.)),
            (Comparison::Equals { expected, .. }, actual) => expected == actual,
            (Comparison::Range { min, max }, StateValue::Number(actual)) => {
                (min..=max).contains(&actual)
            }
            (Comparison::Range { .. }, _) => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Passed,
    AssertionFailed,
    InvalidCase,
    Stale,
    ScriptError,
    Cancelled,
    TimedOut,
}

#[derive(Clone, Debug, Serialize)]
pub struct AssertionResult {
    pub index: usize,
    pub expectation: Expectation,
    pub actual: Option<StateValue>,
    pub actual_truncated: bool,
    pub passed: bool,
    /// For a failed assertion, the tick it was evaluated at.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tick: Option<u64>,
    /// For a failed assertion on an object, the object's world position.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world_position: Option<[f64; 3]>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub status: Status,
    pub name: String,
    pub identity: CheckIdentity,
    pub case_sha256: String,
    pub completed_tick: u64,
    pub results: Vec<AssertionResult>,
    pub diagnostic: Option<String>,
    /// The script and line of a script error, when the runtime knows them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<ScriptLocation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene_load: Option<SceneLoadResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SceneLoadRoom {
    pub file: String,
    pub scene_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SceneLoadResult {
    pub expected: SceneLoadRoom,
    pub actual: SceneLoadRoom,
    /// One-based index of the admitted input frame that installed the destination.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transition_frame: Option<u64>,
    pub passed: bool,
}

/// Where a script error happened: the script's source ID and its line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ScriptLocation {
    pub source_id: String,
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene_file: Option<String>,
}

impl Report {
    fn finish(mut self, status: Status, diagnostic: impl Into<String>) -> Self {
        self.status = status;
        self.diagnostic = Some(diagnostic.into().chars().take(512).collect());
        self
    }
    fn script_error(mut self, failure: Diagnostic, attempted_file: Option<String>) -> Self {
        let scene_file = attempted_file.or_else(|| {
            self.scene_load
                .as_ref()
                .map(|load| load.actual.file.clone())
        });
        self.script = failure.source_id.as_deref().map(|source| ScriptLocation {
            source_id: source.to_owned(),
            line: failure.line,
            scene_file,
        });
        let status = if failure.code == DiagnosticCode::Cancelled {
            Status::Cancelled
        } else {
            Status::ScriptError
        };
        self.finish(status, failure.to_string())
    }
}

/// Run a private snapshot with a fresh Lua VM. Cancellation uses the existing
/// instruction hook. The elapsed budget is observed between bounded runtime
/// transactions, so it can overrun by at most one admitted Reset or Step.
pub fn run(
    session: &Session,
    case: &PlayCheck,
    resources_sha256: &str,
    tick_nanos: u64,
    clips: &crate::Clips,
    cancel: Arc<AtomicBool>,
) -> Report {
    let identity = CheckIdentity::capture(session, resources_sha256.into(), tick_nanos);
    run_with_identity(session, case, identity, clips, cancel)
}

pub fn run_with_identity(
    session: &Session,
    case: &PlayCheck,
    identity: Result<CheckIdentity, String>,
    clips: &crate::Clips,
    cancel: Arc<AtomicBool>,
) -> Report {
    run_with_source(
        CheckSource::Behavior(session, clips),
        case,
        identity,
        None,
        cancel,
    )
}

/// Run a Play Check directly against an authored/baked v23 `ComponentScene` using `ComponentRuntime`.
pub fn run_component(
    scene: &ComponentScene,
    case: &PlayCheck,
    identity: CheckIdentity,
    clips: &crate::Clips,
    cancel: Arc<AtomicBool>,
) -> Report {
    run_component_with_meshes(scene, case, identity, clips, Arc::default(), cancel)
}

/// Run a component check with the same accepted collision meshes as Play.
pub fn run_component_with_meshes(
    scene: &ComponentScene,
    case: &PlayCheck,
    identity: CheckIdentity,
    clips: &crate::Clips,
    meshes: crate::CollisionMeshes,
    cancel: Arc<AtomicBool>,
) -> Report {
    run_component_with_assets(
        scene,
        case,
        identity,
        clips,
        meshes,
        Default::default(),
        cancel,
    )
}

/// Keep the v1 resource identity for the default project collision profile
/// and no Game Variables, the collision identity while there are none, and
/// either while the project has no Shader Values, whose defaults a script
/// can read.
pub fn component_resource_identity(
    assets_sha256: String,
    physics: &PhysicsSettings,
    game_variables: &[rot_scene::game_variables::GameVariable],
    shader_values: &[rot_scene::shader_values::ShaderValue],
) -> Result<String, String> {
    let bytes = match (physics.is_default(), game_variables.is_empty()) {
        (true, true) => None,
        (false, true) => Some(serde_json::to_vec(&(
            "rot-play-check-physics",
            assets_sha256.as_str(),
            physics,
        ))),
        (_, false) => Some(serde_json::to_vec(&(
            "rot-play-check-game-variables",
            assets_sha256.as_str(),
            physics,
            game_variables,
        ))),
    };
    let identity = match bytes {
        None => assets_sha256,
        Some(bytes) => hash(&bytes.map_err(|error| error.to_string())?),
    };
    if shader_values.is_empty() {
        return Ok(identity);
    }
    serde_json::to_vec(&("rot-play-check-shader-values", identity, shader_values))
        .map(|bytes| hash(&bytes))
        .map_err(|error| error.to_string())
}

#[derive(Default)]
pub struct ComponentResources {
    pub meshes: crate::CollisionMeshes,
    pub sound_durations: crate::SoundDurations,
    /// The beat each sound's import settings give it.
    pub sound_beats: crate::SoundBeats,
    pub physics: Arc<PhysicsSettings>,
    /// The project's Game Variables; each run starts at their defaults.
    pub game_variables: Arc<[rot_scene::game_variables::GameVariable]>,
    /// The project's Shader Values; each run starts at their defaults.
    pub shader_values: Arc<[rot_scene::shader_values::ShaderValue]>,
    /// What scripts can load by address, also in a scene the check loads.
    pub addressed: Option<Arc<crate::addressed::Addressed>>,
}

/// Run against the accepted mesh, animation and sound metadata used by Play.
pub fn run_component_with_assets(
    scene: &ComponentScene,
    case: &PlayCheck,
    identity: CheckIdentity,
    clips: &crate::Clips,
    meshes: crate::CollisionMeshes,
    sound_durations: crate::SoundDurations,
    cancel: Arc<AtomicBool>,
) -> Report {
    run_component_with_resources(
        scene,
        case,
        identity,
        clips,
        ComponentResources {
            meshes,
            sound_durations,
            ..Default::default()
        },
        cancel,
    )
}

/// Run against the accepted assets and project collision profile used by Play.
pub fn run_component_with_resources(
    scene: &ComponentScene,
    case: &PlayCheck,
    identity: CheckIdentity,
    clips: &crate::Clips,
    resources: ComponentResources,
    cancel: Arc<AtomicBool>,
) -> Report {
    run_with_source(
        CheckSource::Component(scene, clips, resources),
        case,
        Ok(identity),
        None,
        cancel,
    )
}

/// The verified saved destination and ordered Scenes in Build for a routed case.
pub struct SceneLoadTarget<'a> {
    pub source_file: String,
    pub file: String,
    pub entries: Vec<(String, String)>,
    pub identity: CheckIdentity,
    pub scene: &'a ComponentScene,
    pub clips: &'a crate::Clips,
    pub resources: ComponentResources,
}

/// Run one declared scene load using preverified authored scenes and assets.
pub fn run_component_with_scene_load(
    scene: &ComponentScene,
    case: &PlayCheck,
    identity: CheckIdentity,
    clips: &crate::Clips,
    resources: ComponentResources,
    target: SceneLoadTarget<'_>,
    cancel: Arc<AtomicBool>,
) -> Report {
    run_with_source(
        CheckSource::Component(scene, clips, resources),
        case,
        Ok(identity),
        Some(target),
        cancel,
    )
}

fn validate_scene_load(
    expected: &ExpectedSceneLoad,
    source: &ComponentScene,
    resources: &ComponentResources,
    target: &SceneLoadTarget<'_>,
) -> Result<(), (Status, String)> {
    rot_scene::validate_scene_file(&target.source_file)
        .map_err(|error| (Status::InvalidCase, error.to_string()))?;
    if target.source_file == expected.file {
        return Err((
            Status::InvalidCase,
            "Choose a destination different from the starting scene.".into(),
        ));
    }
    if target.file != expected.file
        || target.scene.id != expected.scene_id
        || !target
            .entries
            .iter()
            .any(|(file, id)| file == &expected.file && id == &expected.scene_id)
        || target
            .entries
            .iter()
            .any(|(file, id)| file == &target.source_file && id != &source.id)
        || build_scene_list_sha256(&target.entries) != expected.build_scenes_sha256
    {
        return Err((
            Status::Stale,
            "Changed scene load destination or Scenes in Build; re-pin the case explicitly.".into(),
        ));
    }
    let stale = expected.identity.stale_fields(&target.identity);
    if !stale.is_empty() {
        return Err((
            Status::Stale,
            format!(
                "Changed destination {}; re-pin the case explicitly.",
                stale.join(", ")
            ),
        ));
    }
    if resources.physics != target.resources.physics {
        return Err((
            Status::InvalidCase,
            "Both scenes must use the same project collision profile.".into(),
        ));
    }
    Ok(())
}

enum SceneLoadFailure {
    Request(String),
    Reset(Diagnostic),
}

fn install_scene_load(
    source_engine: &Engine,
    source: &Runtime,
    target: &mut Option<SceneLoadTarget<'_>>,
    request: SceneRequest,
) -> Result<(Engine, Runtime, SceneLoadRoom), SceneLoadFailure> {
    let file = match request {
        SceneRequest::Load(file) => file,
        // Play Checks run offline, so no host chooses a scene.
        SceneRequest::NetLoad(_) => {
            return Err(SceneLoadFailure::Request(
                "A network scene load is unavailable in a Play Check.".into(),
            ));
        }
        SceneRequest::Quit => {
            return Err(SceneLoadFailure::Request(
                "Quit is unavailable in a saved scene load check.".into(),
            ));
        }
    };
    let target = target.take().ok_or_else(|| {
        SceneLoadFailure::Request(format!(
            "Requested a second scene load to {file:?}; use a separate Play Check."
        ))
    })?;
    if file != target.file {
        return Err(SceneLoadFailure::Request(format!(
            "Requested scene {file:?}; this Play Check expects {:?}.",
            target.file
        )));
    }
    let assets = PlayTestAssets {
        clips: target.clips.clone(),
        meshes: target.resources.meshes,
        sound_durations: target.resources.sound_durations,
        sound_beats: target.resources.sound_beats,
    };
    // Kept objects join the destination as they would in Play.
<<<<<<< HEAD
    let next = NextScene::with_kept(source, target.scene).map_err(SceneLoadFailure::Request)?;
    let (engine, next) = start_next_scene(source_engine, source, file.clone(), next, assets)
||||||| dc7681ef2
    let mut scene = target.scene.clone();
    let kept = source
        .carry_kept_into(&mut scene)
        .map_err(SceneLoadFailure::Request)?;
    let mut meshes = target.resources.meshes;
    let mut sound_durations = target.resources.sound_durations;
    let mut sound_beats = target.resources.sound_beats;
    if kept.is_some() {
        // Kept sources' sounds come with them, as the player adopts the
        // running scene's sounds the destination lacks.
        for (id, seconds) in &source_engine.sound_durations {
            sound_durations.entry(id.clone()).or_insert(*seconds);
        }
        for (id, beat) in source_engine.sound_beats.iter() {
            sound_beats.entry(id.clone()).or_insert(*beat);
        }
        let missing: Vec<_> = source_engine
            .collision_meshes
            .iter()
            .filter(|(id, _)| !meshes.contains_key(*id))
            .collect();
        if !missing.is_empty() {
            let all = Arc::make_mut(&mut meshes);
            for (id, mesh) in missing {
                all.insert(id.clone(), mesh.clone());
            }
        }
    }
    let session = source.scene_session_for(file.clone()).with_kept(kept);
    let mut engine = Engine::with_cancellation(
        source_engine.limits.clone(),
        Arc::clone(&source_engine.cancel),
    )
    .map_err(SceneLoadFailure::Reset)?;
    engine.set_commands_enabled(source_engine.commands_enabled);
    engine.set_clips(target.clips.clone());
    engine.set_collision_meshes(meshes);
    engine.set_sound_durations(sound_durations);
    engine.set_sound_beats(sound_beats);
    let next = engine
        .reset_component_with_session(&scene, 0, false, session)
=======
    let mut scene = target.scene.clone();
    let kept = source
        .carry_kept_into(&mut scene)
        .map_err(SceneLoadFailure::Request)?;
    let mut meshes = target.resources.meshes;
    let mut sound_durations = target.resources.sound_durations;
    let mut sound_beats = target.resources.sound_beats;
    if kept.is_some() {
        // Kept sources' sounds come with them, as the player adopts the
        // running scene's sounds the destination lacks.
        for (id, seconds) in &source_engine.sound_durations {
            sound_durations.entry(id.clone()).or_insert(*seconds);
        }
        for (id, beat) in source_engine.sound_beats.iter() {
            sound_beats.entry(id.clone()).or_insert(*beat);
        }
        let missing: Vec<_> = source_engine
            .collision_meshes
            .iter()
            .filter(|(id, _)| !meshes.contains_key(*id))
            .collect();
        if !missing.is_empty() {
            let all = Arc::make_mut(&mut meshes);
            for (id, mesh) in missing {
                all.insert(id.clone(), mesh.clone());
            }
        }
    }
    let session = source.scene_session_for(file.clone()).with_kept(kept);
    let mut engine = Engine::with_cancellation(
        source_engine.limits.clone(),
        Arc::clone(&source_engine.cancel),
    )
    .map_err(SceneLoadFailure::Reset)?;
    engine.set_commands_enabled(source_engine.commands_enabled);
    engine.set_clips(target.clips.clone());
    engine.set_collision_meshes(meshes);
    engine.set_sound_durations(sound_durations);
    engine.set_sound_beats(sound_beats);
    engine.set_addressed(source_engine.addressed.clone());
    let next = engine
        .reset_component_with_session(&scene, 0, false, session)
>>>>>>> 9566a567e688f04375435bc1aabaa405bfca09d5
        .map_err(SceneLoadFailure::Reset)?;
    if next.has_scene_request() {
        return Err(SceneLoadFailure::Request(format!(
            "Destination {file:?} requested another load or Quit during startup; use a separate Play Check."
        )));
    }
    Ok((
        engine,
        next,
        SceneLoadRoom {
            file,
            scene_id: target.scene.id.clone(),
        },
    ))
}

enum CheckSource<'a> {
    Behavior(&'a Session, &'a crate::Clips),
    Component(&'a ComponentScene, &'a crate::Clips, ComponentResources),
}

fn run_with_source(
    source: CheckSource<'_>,
    case: &PlayCheck,
    identity: Result<CheckIdentity, String>,
    mut target: Option<SceneLoadTarget<'_>>,
    cancel: Arc<AtomicBool>,
) -> Report {
    let deadline = Instant::now() + MAX_RUN_TIME;
    let mut report = Report {
        status: Status::InvalidCase,
        name: case.name.chars().take(128).collect(),
        identity: CheckIdentity {
            scene_sha256: case.identity.scene_sha256.chars().take(64).collect(),
            action_map_sha256: case.identity.action_map_sha256.chars().take(64).collect(),
            resources_sha256: case.identity.resources_sha256.chars().take(64).collect(),
            tick_nanos: case.identity.tick_nanos,
        },
        case_sha256: String::new(),
        completed_tick: 0,
        results: Vec::new(),
        diagnostic: None,
        script: None,
        scene_load: None,
    };
    let bytes = match case.encode() {
        Ok(bytes) => bytes,
        Err(error) => return report.finish(Status::InvalidCase, error),
    };
    report.case_sha256 = hash(&bytes);
    let current = match identity {
        Ok(identity) => identity,
        Err(error) => return report.finish(Status::InvalidCase, error),
    };
    let stale = case.identity.stale_fields(&current);
    if !stale.is_empty() {
        return report.finish(
            Status::Stale,
            format!(
                "Changed {}; re-pin the case explicitly without replacing its expectations.",
                stale.join(", ")
            ),
        );
    }
    let scene_load = match (&case.scene_load, target.as_ref(), &source) {
        (None, None, _) => None,
        (Some(expected), Some(target), CheckSource::Component(scene, _, resources)) => {
            if let Err((status, message)) = validate_scene_load(expected, scene, resources, target)
            {
                return report.finish(status, message);
            }
            Some(SceneLoadResult {
                expected: SceneLoadRoom {
                    file: expected.file.clone(),
                    scene_id: expected.scene_id.clone(),
                },
                actual: SceneLoadRoom {
                    file: target.source_file.clone(),
                    scene_id: scene.id.clone(),
                },
                transition_frame: None,
                passed: false,
            })
        }
        (Some(_), _, _) => {
            return report.finish(
                Status::InvalidCase,
                "Run this saved scene load check with its prepared project destination.",
            );
        }
        (None, Some(_), _) => {
            return report.finish(
                Status::InvalidCase,
                "This Play Check has no saved scene load expectation.",
            );
        }
    };
    if matches!(&source, CheckSource::Behavior(session, _) if !session.scene().hierarchy.is_empty())
    {
        return report.finish(
            Status::InvalidCase,
            "Play checks currently require a flat scene.",
        );
    }
    let actions = match &source {
        CheckSource::Behavior(session, _) => &session.authoring().actions,
        CheckSource::Component(scene, _, _) => &scene.actions,
    };
    for (index, frame) in case.frames.iter().enumerate() {
        if let Err(error) = frame.validate_only_against(actions) {
            return report.finish(
                Status::InvalidCase,
                format!("input frame {}: {error}", index + 1),
            );
        }
    }
    let stopped = || {
        if cancel.load(Ordering::Acquire) {
            Some((Status::Cancelled, "Play check cancelled."))
        } else if Instant::now() >= deadline {
            Some((
                Status::TimedOut,
                "Play check exceeded the five-second runtime budget.",
            ))
        } else {
            None
        }
    };
    if let Some((status, message)) = stopped() {
        return report.finish(status, message);
    }
    let (scene, runtime) = match source {
        CheckSource::Component(component_scene, clips, resources) => {
            let limits = Limits {
                fixed_dt: Duration::from_nanos(current.tick_nanos).as_secs_f64(),
                ..Limits::default()
            };
            let mut engine = match Engine::with_cancellation(limits, cancel.clone()) {
                Ok(engine) => engine,
                Err(failure) => return report.script_error(failure, None),
            };
            // A check replays its recording, typed commands included. A
            // packaged check in a build that is not a Development Build
            // refuses a recording with commands before it gets here.
            engine.set_commands_enabled(true);
            engine.set_clips(clips.clone());
            engine.set_collision_meshes(resources.meshes);
            engine.set_sound_durations(resources.sound_durations);
            engine.set_sound_beats(resources.sound_beats);
            engine.set_addressed(resources.addressed);
            let (entries, source_file) = target.as_mut().map_or_else(
                || (Vec::new(), component_scene.id.clone()),
                |target| {
                    (
                        std::mem::take(&mut target.entries),
                        target.source_file.clone(),
                    )
                },
            );
            let session = SceneSession::new(entries, source_file)
                .with_shared_physics_settings(resources.physics)
                .with_game_variables(&resources.game_variables)
                .with_shader_values(&resources.shader_values);
            let mut runtime =
                match engine.reset_component_with_session(component_scene, 0, false, session) {
                    Ok(runtime) => runtime,
                    Err(failure) => {
                        let file = scene_load.map(|load| load.actual.file);
                        return report.script_error(failure, file);
                    }
                };
            report.scene_load = scene_load;
            for (index, frame) in case.frames.iter().enumerate() {
                if let Some((status, message)) = stopped() {
                    return report.finish(status, message);
                }
                let routed = report.scene_load.is_some();
                let mut request = routed.then(|| runtime.take_scene_request()).flatten();
                let frame_number = index as u64 + 1;
                // A request left by startup consumes this frame as a handoff,
                // without stepping either scene. An ordinary step can in turn
                // commit a crossing at this frame's boundary.
                if request.is_none() {
                    if let Err(failure) = engine.step_with_input(&mut runtime, frame) {
                        return report.script_error(failure, None);
                    }
                    report.completed_tick = if routed { frame_number } else { runtime.tick() };
                    if routed {
                        request = runtime.take_scene_request();
                    }
                }
                if let Some(request) = request {
                    if let Some((status, message)) = stopped() {
                        return report.finish(status, message);
                    }
                    match install_scene_load(&engine, &runtime, &mut target, request) {
                        Ok((next_engine, next, room)) => {
                            runtime = next;
                            engine = next_engine;
                            report.completed_tick = frame_number;
                            let load = report.scene_load.as_mut().expect("routed scene load");
                            load.actual = room;
                            load.transition_frame = Some(frame_number);
                        }
                        Err(SceneLoadFailure::Request(message)) => {
                            return report.finish(Status::AssertionFailed, message);
                        }
                        Err(SceneLoadFailure::Reset(failure)) => {
                            let file = report
                                .scene_load
                                .as_ref()
                                .map(|load| load.expected.file.clone());
                            return report.script_error(failure, file);
                        }
                    }
                }
            }
            (None, Some(runtime))
        }
        CheckSource::Behavior(session, clips) => {
            let limits = Limits {
                fixed_dt: Duration::from_nanos(current.tick_nanos).as_secs_f64(),
                ..Limits::default()
            };
            let mut engine = match Engine::with_cancellation(limits, cancel.clone()) {
                Ok(engine) => engine,
                Err(failure) => return report.script_error(failure, None),
            };
            // A check replays its recording, typed commands included. A
            // packaged check in a build that is not a Development Build
            // refuses a recording with commands before it gets here.
            engine.set_commands_enabled(true);
            engine.set_clips(clips.clone());
            let mut runtime = match engine.reset(session.scene(), session.authoring()) {
                Ok(runtime) => runtime,
                Err(failure) => return report.script_error(failure, None),
            };
            for frame in &case.frames {
                if let Some((status, message)) = stopped() {
                    return report.finish(status, message);
                }
                if let Err(failure) = engine.step_with_input(&mut runtime, frame) {
                    return report.script_error(failure, None);
                }
                report.completed_tick = runtime.tick();
            }
            (Some(session.scene()), Some(runtime))
        }
    };
    let scene = runtime
        .as_ref()
        .map_or_else(|| scene.expect("static or session scene"), Runtime::scene);
    if let Some((status, message)) = stopped() {
        return report.finish(status, message);
    }
    report.results = case
        .expectations
        .iter()
        .enumerate()
        .map(|(index, expectation)| {
            let mut actual = expectation.observe(scene, report.completed_tick, runtime.as_ref());
            let passed = actual
                .as_ref()
                .is_some_and(|actual| expectation.matches(actual));
            let mut actual_truncated = false;
            if let Some(StateValue::Text(text)) = actual.as_mut() {
                if text.len() > MAX_EXPECTED_TEXT_BYTES {
                    text.truncate(text.floor_char_boundary(MAX_EXPECTED_TEXT_BYTES));
                    actual_truncated = true;
                }
            }
            let world_position = match &expectation.select {
                Selection::Translation { object_id } | Selection::ObjectEnabled { object_id }
                    if !passed =>
                {
                    runtime
                        .as_ref()
                        .and_then(|runtime| runtime.object_world_position(object_id))
                }
                _ => None,
            };
            AssertionResult {
                index,
                expectation: expectation.clone(),
                actual,
                actual_truncated,
                passed,
                tick: (!passed).then_some(report.completed_tick),
                world_position,
            }
        })
        .collect();
    if let Some(load) = report.scene_load.as_mut() {
        load.passed = load.transition_frame.is_some() && load.actual == load.expected;
    }
    report.status = if report.results.iter().all(|result| result.passed)
        && report.scene_load.as_ref().is_none_or(|load| load.passed)
    {
        Status::Passed
    } else {
        Status::AssertionFailed
    };
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::{input::ActionValue, Scene};

    const RESOURCE_HASH: &str = "1111111111111111111111111111111111111111111111111111111111111111";
    const TICK: u64 = 16_666_667;

    fn fixture(session: &Session, frames: Vec<ActionFrame>) -> PlayCheck {
        PlayCheck {
            format: FORMAT.into(),
            version: VERSION,
            name: "Move twice".into(),
            identity: CheckIdentity::capture(session, RESOURCE_HASH.into(), TICK).unwrap(),
            frames,
            expectations: vec![Expectation {
                select: Selection::Tick,
                comparison: Comparison::Equals {
                    expected: StateValue::Number(2.),
                    tolerance: None,
                },
            }],
            scene_load: None,
        }
    }

    #[test]
    fn long_v1_checks_keep_strict_frame_tick_and_byte_bounds() {
        let session = Session::new(Scene::demo()).unwrap();
        let mut case = fixture(&session, vec![ActionFrame::default(); MAX_FRAMES]);
        case.expectations[0].comparison = Comparison::Equals {
            expected: StateValue::Number(MAX_FRAMES as f64),
            tolerance: None,
        };
        let bytes = case.encode().unwrap();
        let decoded = PlayCheck::decode(&bytes).unwrap();
        assert_eq!(decoded.frames.len(), MAX_FRAMES);

        case.frames.push(ActionFrame::default());
        assert!(case.encode().unwrap_err().contains("frames"));
        case.frames.pop();
        case.expectations[0].comparison = Comparison::Equals {
            expected: StateValue::Number((MAX_FRAMES + 1) as f64),
            tolerance: None,
        };
        assert!(case.encode().unwrap_err().contains("tick"));

        let mut unknown: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        unknown["extra"] = serde_json::Value::Bool(true);
        assert!(PlayCheck::decode(&serde_json::to_vec(&unknown).unwrap())
            .unwrap_err()
            .contains("unknown field"));
        let mut oversized = bytes;
        oversized.resize(MAX_CASE_BYTES + 1, b' ');
        assert!(PlayCheck::decode(&oversized)
            .unwrap_err()
            .contains("exceeds"));

        let frame = ActionFrame(
            ["a", "b", "c"]
                .into_iter()
                .map(|action| (action.repeat(128), ActionValue::Axis1d { value: 1.0 }))
                .collect(),
        );
        let case = fixture(&session, vec![frame; MAX_FRAMES]);
        assert!(case.encode().unwrap_err().contains("exceeds"));
    }

    #[test]
    fn object_enabled_expectations_require_a_valid_id_and_exact_boolean() {
        let mut expectation = Expectation {
            select: Selection::ObjectEnabled {
                object_id: "level-complete".into(),
            },
            comparison: Comparison::Equals {
                expected: StateValue::Bool(true),
                tolerance: None,
            },
        };
        assert!(expectation.validate().is_ok());
        expectation.comparison = Comparison::Equals {
            expected: StateValue::Number(1.),
            tolerance: None,
        };
        assert!(expectation.validate().unwrap_err().contains("boolean"));
        expectation.comparison = Comparison::Range { min: 0., max: 1. };
        assert!(expectation.validate().is_err());
        expectation.select = Selection::ObjectEnabled {
            object_id: "not a valid ID".into(),
        };
        assert!(expectation.validate().unwrap_err().contains("id requires"));
    }

    #[test]
    fn legacy_left_mouse_binding_preserves_saved_input_identity() {
        let legacy = br#"{"fire":{"label":"Fire","kind":{"type":"button","keys":["f"],"primary_mouse":true}}}"#;
        let actions: rot_scene::input::ActionMap = serde_json::from_slice(legacy).unwrap();
        let identity = CheckIdentity::for_saved_scene(
            RESOURCE_HASH.into(),
            &actions,
            RESOURCE_HASH.into(),
            TICK,
        )
        .unwrap();
        assert_eq!(identity.action_map_sha256, hash(legacy));
        assert!(String::from_utf8(serde_json::to_vec(&actions).unwrap())
            .unwrap()
            .contains("mouse_buttons"));
    }

    #[test]
    fn final_reports_distinguish_mismatch_stale_invalid_and_cancellation() {
        let session = Session::new(Scene::empty("play-check")).unwrap();
        let mut case = fixture(&session, vec![ActionFrame::default(); 2]);
        let cancel = Arc::new(AtomicBool::new(false));
        let run_case = |case: &PlayCheck| {
            run(
                &session,
                case,
                RESOURCE_HASH,
                TICK,
                &Default::default(),
                cancel.clone(),
            )
        };
        let bytes = case.encode().unwrap();
        let pass = run_case(&PlayCheck::decode(&bytes).unwrap());
        assert_eq!(pass.status, Status::Passed);
        assert_eq!(pass.results[0].actual, Some(StateValue::Number(2.)));
        assert!(pass.results[0].passed);
        assert_eq!(pass.completed_tick, 2);
        assert_eq!(
            run(
                &session,
                &case,
                &"2".repeat(64),
                TICK,
                &Default::default(),
                cancel.clone()
            )
            .status,
            Status::Stale
        );

        case.expectations.push(Expectation {
            select: Selection::State {
                binding_id: "missing".into(),
                field: "total".into(),
            },
            comparison: Comparison::Range { min: 0., max: 2. },
        });
        let fail = run_case(&case);
        assert_eq!(fail.status, Status::AssertionFailed);
        assert_eq!(fail.results[1].actual, None);
        assert!(!fail.results[1].passed);
        case.frames[1]
            .0
            .insert("missing-action".into(), ActionValue::Axis1d { value: 1.0 });
        let invalid = run_case(&case);
        assert_eq!(invalid.status, Status::InvalidCase);
        assert_eq!(invalid.completed_tick, 0);
        assert!(invalid.diagnostic.unwrap().contains("input frame 2"));
        case.frames[1].0.clear();
        cancel.store(true, Ordering::Release);
        assert_eq!(run_case(&case).status, Status::Cancelled);
        assert_eq!(session.scene().revision, 0);
    }

    const SOURCE: &str = "First Room.scene.json";
    const DESTINATION: &str = "Atrium.scene.json";
    const OTHER: &str = "Other.scene.json";

    const CROSS_ON_FORWARD: &str = r#"local count = 0
        return {on_update = function(_, _, _, host)
            if host.axis("forward") == 1 then count = count + 1 end
            if count == 21 then
                host.globals.admitted = count
                host.load_scene("atrium")
            end
        end}"#;
    const ARRIVE: &str = r#"return {
        on_start = function(pose, _, host)
            assert(host.globals.admitted == 21)
            pose.translation[1] = 5
        end,
        on_update = function(pose)
            pose.translation[1] = pose.translation[1] + 1
        end,
    }"#;

    struct RoutedFixture {
        source: ComponentScene,
        target: ComponentScene,
        entries: Vec<(String, String)>,
        case: PlayCheck,
    }

    impl RoutedFixture {
        fn new(source: &str, destination: &str) -> Self {
            use crate::lua_component_tests::{
                attach_file_script, empty_component_scene, simple_object,
            };
            let make_room = |id: &str, code: &str| {
                let mut scene = empty_component_scene(id);
                scene.objects.push(simple_object("driver", None));
                attach_file_script(
                    &mut scene,
                    "driver",
                    "room-script",
                    id,
                    &format!("Assets/{id}.lua"),
                    code,
                    Default::default(),
                );
                scene.actions = serde_json::from_str(
                    r#"{"forward":{"kind":{"type":"axis1d","negative":["s"],"positive":["w"]}}}"#,
                )
                .unwrap();
                scene
            };
            let source = make_room("first-room", source);
            let target = make_room("atrium", destination);
            let entries = vec![
                (SOURCE.into(), source.id.clone()),
                (DESTINATION.into(), target.id.clone()),
                (OTHER.into(), "other".into()),
            ];
            let identity = |scene: &ComponentScene| {
                CheckIdentity::for_saved_scene(
                    hash(scene.id.as_bytes()),
                    &scene.actions,
                    RESOURCE_HASH.into(),
                    TICK,
                )
                .unwrap()
            };
            let mut case = fixture(
                &Session::new(Scene::empty("legacy")).unwrap(),
                vec![ActionFrame::default(); 21],
            );
            case.identity = identity(&source);
            case.expectations.clear();
            case.scene_load = Some(ExpectedSceneLoad {
                file: DESTINATION.into(),
                scene_id: target.id.clone(),
                identity: identity(&target),
                build_scenes_sha256: build_scene_list_sha256(&entries),
            });
            Self {
                source,
                target,
                entries,
                case,
            }
        }

        fn forward(&mut self) {
            let frame = ActionFrame([("forward".into(), ActionValue::Axis1d { value: 1. })].into());
            self.case.frames.fill(frame);
        }

        fn run(&self) -> Report {
            self.run_with(&Default::default(), &Default::default())
        }

        fn run_with(&self, clips: &crate::Clips, destination: &crate::Clips) -> Report {
            run_component_with_scene_load(
                &self.source,
                &self.case,
                self.case.identity.clone(),
                clips,
                Default::default(),
                SceneLoadTarget {
                    source_file: SOURCE.into(),
                    file: DESTINATION.into(),
                    entries: self.entries.clone(),
                    identity: CheckIdentity::for_saved_scene(
                        hash(self.target.id.as_bytes()),
                        &self.target.actions,
                        RESOURCE_HASH.into(),
                        TICK,
                    )
                    .unwrap(),
                    scene: &self.target,
                    clips: destination,
                    resources: Default::default(),
                },
                Arc::default(),
            )
        }
    }

    fn equal_to(select: Selection, expected: StateValue) -> Expectation {
        Expectation {
            select,
            comparison: Comparison::Equals {
                expected,
                tolerance: None,
            },
        }
    }

    #[test]
    fn routed_check_crosses_on_final_forward_frame_and_examines_destination() {
        let mut fixture = RoutedFixture::new(CROSS_ON_FORWARD, ARRIVE);
        fixture.forward();
        fixture.case.expectations.push(equal_to(
            Selection::Translation {
                object_id: "driver".into(),
            },
            StateValue::Vec3([5., 0., 0.]),
        ));
        fixture
            .case
            .expectations
            .push(equal_to(Selection::Tick, StateValue::Number(21.)));
        let report = fixture.run();
        assert_eq!(report.status, Status::Passed, "{report:?}");
        assert_eq!(report.completed_tick, 21);
        let load = report.scene_load.unwrap();
        assert_eq!(load.transition_frame, Some(21));
        assert_eq!(load.actual.file, DESTINATION);
        assert_eq!(load.actual.scene_id, "atrium");
        assert_eq!(load.actual, load.expected);

        for expectation in &mut fixture.case.expectations {
            match expectation.select {
                Selection::Translation { .. } => {
                    expectation.comparison = Comparison::Equals {
                        expected: StateValue::Vec3([6., 0., 0.]),
                        tolerance: None,
                    };
                }
                Selection::Tick => {
                    expectation.comparison = Comparison::Equals {
                        expected: StateValue::Number(22.),
                        tolerance: None,
                    };
                }
                _ => unreachable!(),
            }
        }
        fixture.case.frames.push(ActionFrame::default());
        let continued = fixture.run();
        assert_eq!(continued.status, Status::Passed, "{continued:?}");
        assert_eq!(continued.completed_tick, 22);
        assert_eq!(continued.scene_load.unwrap().transition_frame, Some(21));
    }

    #[test]
    fn routed_check_finds_a_kept_object_in_the_destination() {
        let mut fixture = RoutedFixture::new(
            r#"return {
                on_start = function(_, _, host) host.keep(host.find("badge")) end,
                on_update = function(_, _, _, host) host.load_scene("atrium") end,
            }"#,
            "return {on_update = function() end}",
        );
        let mut badge = crate::lua_component_tests::simple_object("badge", None);
        badge.transform.translation = [2., 3., 0.];
        fixture.source.objects.push(badge);
        fixture.case.frames.truncate(1);
        fixture.case.expectations.push(equal_to(
            Selection::Translation {
                object_id: "badge".into(),
            },
            StateValue::Vec3([2., 3., 0.]),
        ));
        let report = fixture.run();
        assert_eq!(report.status, Status::Passed, "{report:?}");
        assert_eq!(report.scene_load.unwrap().actual.scene_id, "atrium");

        // Without the keep, the destination has no badge to examine.
        fixture.source.objects[0].components.clear();
        crate::lua_component_tests::attach_file_script(
            &mut fixture.source,
            "driver",
            "room-script",
            "first-room",
            "Assets/first-room.lua",
            r#"return {on_update = function(_, _, _, host) host.load_scene("atrium") end}"#,
            Default::default(),
        );
        let report = fixture.run();
        assert_ne!(report.status, Status::Passed, "{report:?}");
    }

    #[test]
    fn a_routed_check_uses_only_the_clips_of_the_destination() {
        use crate::visual_script_runtime_fields_tests::{clip, CLIP};
        let mut fixture = RoutedFixture::new(
            r#"return {
                on_start = function(_, _, host) host.keep(host.find("badge")) end,
                on_update = function(_, _, _, host) host.load_scene("atrium") end,
            }"#,
            "return {on_update = function() end}",
        );
        let object = crate::lua_component_tests::simple_object;
        let mut badge = object("badge", None);
        let player = serde_json::json!({"id": "badge-animator", "enabled": true,
            "type": "animator",
            "binding": {"clip": CLIP, "looping": true, "targets": {"Rig": "rig"}}});
        badge
            .components
            .push(serde_json::from_value(player).unwrap());
        fixture.source.objects.push(badge);
        fixture.source.objects.push(object("rig", Some("badge")));
        fixture.case.frames.truncate(1);
        fixture
            .case
            .expectations
            .push(equal_to(Selection::Tick, StateValue::Number(1.)));
        let clips: crate::Clips = [(CLIP.to_owned(), clip())].into();
        // A saved check keeps the result it had before play tests came.
        let report = fixture.run_with(&clips, &Default::default());
        assert_eq!(report.status, Status::ScriptError, "{report:?}");
        assert!(
            report.diagnostic.as_ref().unwrap().contains(CLIP),
            "{report:?}"
        );
        let report = fixture.run_with(&clips, &clips);
        assert_eq!(report.status, Status::Passed, "{report:?}");
    }

    #[test]
    fn neutral_routed_check_finishes_source_and_fails_only_room_assertion() {
        let mut fixture = RoutedFixture::new(CROSS_ON_FORWARD, ARRIVE);
        let route_only = fixture.case.encode().unwrap();
        assert!(PlayCheck::decode(&route_only)
            .unwrap()
            .expectations
            .is_empty());
        fixture.case.expectations = vec![equal_to(Selection::Tick, StateValue::Number(21.))];
        let report = fixture.run();
        assert_eq!(report.status, Status::AssertionFailed, "{report:?}");
        assert_eq!(report.completed_tick, 21);
        assert!(report.results[0].passed);
        let load = report.scene_load.unwrap();
        assert_eq!(load.transition_frame, None);
        assert_eq!(load.actual.file, SOURCE);
        assert_eq!(load.actual.scene_id, "first-room");
        assert_eq!(load.expected.file, DESTINATION);
        assert!(!load.passed);

        fixture.case.expectations =
            vec![equal_to(Selection::Tick, StateValue::Number(21.)); MAX_EXPECTATIONS];
        assert!(fixture.case.encode().unwrap_err().contains("expectations"));
    }

    #[test]
    fn source_startup_load_admits_a_frame_without_stepping_either_scene() {
        let mut fixture = RoutedFixture::new(
            r#"return {
                on_start = function(_, _, host) host.load_scene("atrium") end,
                on_update = function() error("starting room stepped") end,
            }"#,
            r#"return {on_update = function() error("destination stepped") end}"#,
        );
        fixture.case.frames.truncate(1);
        let report = fixture.run();
        assert_eq!(report.status, Status::Passed, "{report:?}");
        assert_eq!(report.completed_tick, 1);
        assert_eq!(report.scene_load.unwrap().transition_frame, Some(1));
    }

    #[test]
    fn routed_check_refuses_wrong_load_quit_and_nested_requests() {
        let valid = r#"return {on_update = function(_, _, _, host) host.load_scene("atrium") end}"#;
        let wrong = r#"return {on_update = function(_, _, _, host) host.load_scene("other") end}"#;
        let quit = r#"return {on_update = function(_, _, _, host) host.quit() end}"#;
        let reload = r#"return {on_update = function(_, _, _, host) host.reload_scene() end}"#;
        let nested = r#"return {on_start = function(_, _, host) host.reload_scene() end}"#;
        for (source, target, message, actual, crossing, tick) in [
            (wrong, "return {}", OTHER, SOURCE, None, 1),
            (quit, "return {}", "Quit", SOURCE, None, 1),
            (valid, reload, "second scene load", DESTINATION, Some(1), 2),
            (valid, nested, "during startup", SOURCE, None, 1),
        ] {
            let mut fixture = RoutedFixture::new(source, target);
            fixture.case.frames.truncate(tick as usize);
            let report = fixture.run();
            assert_eq!(report.status, Status::AssertionFailed, "{report:?}");
            assert_eq!(report.completed_tick, tick);
            assert!(report.diagnostic.as_deref().unwrap().contains(message));
            let load = report.scene_load.unwrap();
            assert_eq!(load.actual.file, actual);
            assert_eq!(load.transition_frame, crossing);
            assert!(!load.passed);
        }
    }

    #[test]
    fn failed_destination_reset_stays_in_source_and_cites_destination_script() {
        let mut fixture = RoutedFixture::new(
            CROSS_ON_FORWARD,
            r#"return {on_start = function() error("destination rejected startup") end}"#,
        );
        fixture.forward();
        let report = fixture.run();
        assert_eq!(report.status, Status::ScriptError, "{report:?}");
        assert_eq!(report.completed_tick, 21);
        assert!(report
            .diagnostic
            .unwrap()
            .contains("destination rejected startup"));
        let script = report.script.unwrap();
        assert_eq!(script.source_id, "atrium");
        assert_eq!(script.scene_file.as_deref(), Some(DESTINATION));
        let load = report.scene_load.unwrap();
        assert_eq!(load.actual.file, SOURCE);
        assert_eq!(load.transition_frame, None);
    }

    #[test]
    fn failed_source_reset_cites_source_script_without_an_actual_room() {
        let fixture = RoutedFixture::new(
            r#"return {on_start = function() error("source rejected startup") end}"#,
            ARRIVE,
        );
        let report = fixture.run();
        assert_eq!(report.status, Status::ScriptError, "{report:?}");
        assert_eq!(report.completed_tick, 0);
        assert!(report.scene_load.is_none());
        let script = report.script.unwrap();
        assert_eq!(script.source_id, "first-room");
        assert_eq!(script.scene_file.as_deref(), Some(SOURCE));
    }

    #[test]
    fn routed_check_refuses_order_changes_stale_pins_and_missing_preparation() {
        let mut fixture = RoutedFixture::new(CROSS_ON_FORWARD, ARRIVE);
        let old_hash = build_scene_list_sha256(&fixture.entries);
        fixture.entries.swap(0, 2);
        assert_ne!(old_hash, build_scene_list_sha256(&fixture.entries));
        let order = fixture.run();
        assert_eq!(order.status, Status::Stale);
        assert!(order.diagnostic.unwrap().contains("Scenes in Build"));

        fixture.entries.swap(0, 2);
        let target = fixture.case.scene_load.as_mut().unwrap();
        target.identity.scene_sha256 = "2".repeat(64);
        let source_edit = fixture.run();
        assert_eq!(source_edit.status, Status::Stale);
        assert!(source_edit
            .diagnostic
            .unwrap()
            .contains("destination scene/source"));
        assert_eq!(source_edit.completed_tick, 0);

        let missing = run_component(
            &fixture.source,
            &fixture.case,
            fixture.case.identity.clone(),
            &Default::default(),
            Arc::default(),
        );
        assert_eq!(missing.status, Status::InvalidCase);
        assert!(missing
            .diagnostic
            .unwrap()
            .contains("prepared project destination"));
    }

    #[test]
    fn ordinary_v1_case_and_report_keep_their_wire_bytes() {
        let session = Session::new(Scene::empty("v1-wire")).unwrap();
        let case = fixture(&session, vec![ActionFrame::default(); 2]);
        let identity = serde_json::to_string(&case.identity).unwrap();
        let old = format!(
            concat!(
                r#"{{"format":"rot-play-check","version":1,"name":"Move twice","identity":{},"frames":[{{}},{{}}],"expectations":[{{"#,
                r#""select":{{"type":"tick"}},"comparison":{{"type":"equals","expected":{{"type":"number","value":2.0}}}}}}]}}"#,
            ),
            identity,
        );
        let bytes = PlayCheck::decode(old.as_bytes()).unwrap().encode().unwrap();
        assert_eq!(bytes, old.as_bytes());

        let report = run(
            &session,
            &case,
            RESOURCE_HASH,
            TICK,
            &Default::default(),
            Arc::default(),
        );
        let old_report = format!(
            concat!(
                r#"{{"status":"passed","name":"Move twice","identity":{},"case_sha256":"{}","completed_tick":2,"results":[{{"index":0,"expectation":{{"#,
                r#""select":{{"type":"tick"}},"comparison":{{"type":"equals","expected":{{"type":"number","value":2.0}}}}}},"actual":{{"type":"number","value":2.0}},"actual_truncated":false,"passed":true}}],"diagnostic":null}}"#,
            ),
            identity,
            hash(&bytes),
        );
        assert_eq!(serde_json::to_string(&report).unwrap(), old_report);
    }

    #[test]
    #[ignore = "real saved Scene21 fixture and named action frames"]
    fn saved_typed_check_fails_after_speed_change_passes_after_repair_and_keeps_preview() {
        use rot_scene::PropertyValue;
        let directory = PathBuf::from(std::env::var_os("ROT_TEST_PLAY_CHECK_FIXTURE").unwrap());
        let path = directory.join("scene.json");
        let original = std::fs::read(&path).unwrap();
        let frames: Vec<ActionFrame> =
            serde_json::from_slice(&std::fs::read(directory.join("input.json")).unwrap()).unwrap();
        let mut session = Session::from_snapshot_bytes(&original).unwrap();
        let mut case = fixture(&session, frames);
        case.expectations.extend([
            Expectation {
                select: Selection::Translation {
                    object_id: "subject".into(),
                },
                comparison: Comparison::Equals {
                    expected: StateValue::Vec3([2., 0., 0.]),
                    tolerance: None,
                },
            },
            Expectation {
                select: Selection::State {
                    binding_id: "subject-movement".into(),
                    field: "total".into(),
                },
                comparison: Comparison::Range { min: 2., max: 2. },
            },
        ]);

        let mut engine = Engine::new(Limits {
            fixed_dt: Duration::from_nanos(TICK).as_secs_f64(),
            ..Limits::default()
        })
        .unwrap();
        let mut preview = engine.reset(session.scene(), session.authoring()).unwrap();
        engine
            .step_with_input(&mut preview, &case.frames[0])
            .unwrap();
        let run_case = |session: &Session, case: &PlayCheck| {
            run(
                session,
                case,
                RESOURCE_HASH,
                TICK,
                &Default::default(),
                Arc::new(AtomicBool::new(false)),
            )
        };
        assert_eq!(run_case(&session, &case).status, Status::Passed);
        let mut changed = session.binding("subject-movement").unwrap().clone();
        changed
            .properties
            .insert("speed".into(), PropertyValue::Number(2.));
        session
            .set_binding(session.scene().revision, "subject-movement", Some(changed))
            .unwrap();
        assert_eq!(run_case(&session, &case).status, Status::Stale);
        case.identity = CheckIdentity::capture(&session, RESOURCE_HASH.into(), TICK).unwrap();
        let before = session.snapshot_bytes().unwrap();
        let fail = run_case(&session, &case);
        assert_eq!(fail.status, Status::AssertionFailed);
        assert_eq!(fail.results[1].actual, Some(StateValue::Vec3([4., 0., 0.])));
        assert_eq!(fail.results[2].actual, Some(StateValue::Number(4.)));
        assert_eq!(before, session.snapshot_bytes().unwrap());
        session.undo(session.scene().revision).unwrap();
        case.identity = CheckIdentity::capture(&session, RESOURCE_HASH.into(), TICK).unwrap();
        let after = run_case(&session, &case);
        assert_eq!(after.status, Status::Passed);
        assert_eq!(preview.tick(), 1);
        assert_eq!(
            preview.state().binding("subject-movement").unwrap()["total"],
            StateValue::Number(1.)
        );
        assert_eq!(std::fs::read(path).unwrap(), original);
    }
}

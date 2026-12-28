//! Staging AI Controllers and Behavior Trees for a tick, and running the
//! Lua functions Script Task and Script Check nodes name.
//!
//! A scene whose trees have script nodes stages them while the tick's
//! callback is still live, after every script has run, so a function's own
//! writes join the tick's. Each call starts a fresh per-call instruction
//! budget, as a script callback does; a call that runs out of it, runs out
//! of memory, raises an error or returns something else fails its node.
//! Cancelling, or the whole tick's budget running out, still fails the tick.
use super::*;
use crate::behavior_tree::{BoardWrite, ScriptAnswer, ScriptCall, ScriptRunner, TreeLog};
use crate::hearing::Noise;
use crate::navigation::NavQueries;

/// Whether an object's AI runs: its own and its parents' enabled flags as
/// scripts toggled them this tick, or as they stand.
pub(super) fn controller_enabled<'a>(
    world: &'a ComponentWorld,
    toggles: Option<&'a BTreeMap<usize, bool>>,
) -> impl Fn(usize) -> bool + 'a {
    let toggles = toggles.filter(|toggles| !world.ai.is_empty() && !toggles.is_empty());
    move |owner| {
        let Some(toggles) = toggles else {
            return world
                .visual_overrides
                .object_enabled
                .get(&owner)
                .copied()
                .unwrap_or(world.hierarchy.effectively_enabled[owner]);
        };
        std::iter::successors(Some(owner), |&row| world.hierarchy.parents[row]).all(|row| {
            toggles
                .get(&row)
                .copied()
                .unwrap_or(world.scene.objects[row].enabled)
        })
    }
}

/// Stage the AI against the tick's staged poses.
#[allow(clippy::too_many_arguments)]
pub(super) fn stage_ai(
    world: &ComponentWorld,
    time: f64,
    next: u64,
    staged: Option<&[Transform]>,
    enabled: impl Fn(usize) -> bool,
    queries: &NavQueries,
    (board_writes, noises): (&[BoardWrite], &[Noise]),
    scripts: Option<ScriptRunner<'_>>,
) -> AiStage {
    let position = |owner: usize| {
        let Some(local) = staged else {
            return world.world_matrices[owner].w_axis.truncate();
        };
        let mut point = DVec3::from_array(local[owner].translation.map(f64::from));
        let mut parent = world.hierarchy.parents[owner];
        while let Some(row) = parent {
            point = local[row].affine_matrix().transform_point3(point);
            parent = world.hierarchy.parents[row];
        }
        point
    };
    let forward = |owner: usize| {
        let Some(local) = staged else {
            return world.world_matrices[owner].transform_vector3(DVec3::Z);
        };
        std::iter::successors(Some(owner), |&row| world.hierarchy.parents[row])
            .fold(DVec3::Z, |axis, row| {
                local[row].affine_matrix().transform_vector3(axis)
            })
    };
    let physics = world.physics.as_ref().map(|physics| physics.borrow());
    world.ai.stage(
        &world.nav,
        time,
        NonZeroU64::new(next).expect("simulation ticks start at one"),
        enabled,
        position,
        crate::ai_controller::TreeInputs {
            physics: physics.as_deref(),
            queries,
            parents: &world.hierarchy.parents,
            forward: &forward,
            writes: board_writes,
            noises,
            scripts,
        },
    )
}

/// Script node failures as Console warnings from the tree.
pub(super) fn tree_logs(scene: &ComponentScene, logs: &[TreeLog]) -> Vec<crate::ScriptLog> {
    logs.iter()
        .map(|log| crate::ScriptLog {
            binding_id: log.tree.clone(),
            object_id: scene.objects[log.owner].id.clone(),
            level: crate::ScriptLogLevel::Warning,
            message: log.message.clone(),
            location: None,
        })
        .collect()
}

/// How a returned value reads in a log line.
fn describe(value: &mlua::Value) -> String {
    match value {
        mlua::Value::String(text) => {
            let text = text.to_string_lossy();
            let short: String = text.chars().take(32).collect();
            if short.len() < text.len() {
                format!("\"{short}…\"")
            } else {
                format!("\"{short}\"")
            }
        }
        mlua::Value::Boolean(value) => value.to_string(),
        mlua::Value::Integer(value) => value.to_string(),
        mlua::Value::Number(value) => value.to_string(),
        mlua::Value::Nil => "nothing".to_owned(),
        other => other.type_name().to_owned(),
    }
}

impl Engine {
    /// Run one Script Task's or Script Check's function. An error that must
    /// fail the whole tick is kept in `abort`; the node fails meanwhile.
    pub(super) fn tree_script(
        &self,
        callback: &CurrentCallback,
        call: ScriptCall<'_>,
        abort: &RefCell<Option<Diagnostic>>,
    ) -> ScriptAnswer {
        if abort.borrow().is_some() {
            return ScriptAnswer::Failed(String::new());
        }
        let function = call.function.to_owned();
        let task = call.task;
        self.binding_count.set(0);
        let Some(result) = callback.run_tree_function(call) else {
            return ScriptAnswer::Failed(format!("No Script on this object offers {function}."));
        };
        let value = match result {
            Ok(value) => value,
            Err(error) => {
                return match self.failure.get() {
                    Some(DiagnosticCode::InstructionLimit)
                        if self.tick_count.get() <= self.limits.tick_instructions =>
                    {
                        self.failure.set(None);
                        ScriptAnswer::Failed(format!(
                            "{function} stopped at the instruction limit."
                        ))
                    }
                    Some(_) => {
                        *abort.borrow_mut() =
                            Some(self.error(error, Phase::Update, DiagnosticCode::Runtime));
                        ScriptAnswer::Failed(String::new())
                    }
                    None if crate::lua_pcall::memory(&error) => {
                        ScriptAnswer::Failed(format!("{function} ran out of memory."))
                    }
                    None => {
                        let text = error.to_string();
                        let first = text.lines().next().unwrap_or_default();
                        let first = first.strip_prefix("runtime error: ").unwrap_or(first);
                        ScriptAnswer::Failed(format!("{function} failed: {first}"))
                    }
                };
            }
        };
        if task {
            if let mlua::Value::String(text) = &value {
                match &*text.as_bytes() {
                    b"running" => return ScriptAnswer::Running,
                    b"success" => return ScriptAnswer::Success,
                    b"failure" => return ScriptAnswer::Failure,
                    _ => {}
                }
            }
            ScriptAnswer::Failed(format!(
                "{function} returned {}; return \"running\", \"success\" or \"failure\".",
                describe(&value)
            ))
        } else {
            match value {
                mlua::Value::Boolean(true) => ScriptAnswer::Success,
                mlua::Value::Boolean(false) => ScriptAnswer::Failure,
                other => ScriptAnswer::Failed(format!(
                    "{function} returned {}; return true or false.",
                    describe(&other)
                )),
            }
        }
    }
}

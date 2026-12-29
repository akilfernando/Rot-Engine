//! `on_predict(state, input, dt, host)`: a step that can run again, after
//! every `on_update` and coroutine of a tick and before `on_late_update`.
//!
//! The object's transform is what a run leaves in `state`. What else moved
//! the object since, such as another script, goes into the state before the
//! next run. `lua_predict.rs` runs the script; this decides when.
use super::*;
use crate::lua_predict::{ActionList, Moved, Ran, StepWorld};
use crate::net_predict::{PredictInput, PredictState};
use crate::physics::predict::Asker;

/// An object's local position and Euler rotation.
type Place = ([f32; 3], [f32; 3]);

/// Steps of the population's objects, kept between ticks.
#[derive(Clone, Debug, Default)]
pub(crate) struct PredictRuntime {
    slots: BTreeMap<String, PredictSlot>,
}

#[derive(Clone, Debug)]
struct PredictSlot {
    /// The Script component that runs.
    script: String,
    state: Arc<PredictState>,
    /// Where the last tick put the object.
    shown: Place,
}

/// A script's last state by object, for `host.net.state`.
pub(crate) type PredictedStates = Arc<BTreeMap<String, Arc<PredictState>>>;

impl PredictRuntime {
    /// Forgets objects that are gone.
    pub(crate) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.slots.retain(|object, _| keep(object));
    }

    pub(crate) fn states(&self) -> PredictedStates {
        let state =
            |(object, slot): (&String, &PredictSlot)| (object.clone(), Arc::clone(&slot.state));
        Arc::new(self.slots.iter().map(state).collect())
    }
}

fn place(transform: &Transform) -> Place {
    (transform.translation, transform.rotation)
}

fn bits((translation, rotation): Place) -> [[u32; 3]; 2] {
    [translation, rotation].map(|vector| vector.map(f32::to_bits))
}

/// What moved an object other than its own steps.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Outside {
    shift: [f32; 3],
    turn: Option<[f32; 3]>,
}

impl Outside {
    fn between(before: Place, after: Place) -> Option<Self> {
        let [before_bits, after_bits] = [bits(before), bits(after)];
        (before_bits != after_bits).then(|| Self {
            shift: std::array::from_fn(|axis| after.0[axis] - before.0[axis]),
            turn: (before_bits[1] != after_bits[1]).then_some(after.1),
        })
    }

    fn apply(self, state: &mut PredictState) {
        for (axis, shift) in self.shift.into_iter().enumerate() {
            state.translation[axis] += shift;
        }
        if let Some(turn) = self.turn {
            state.rotation = turn;
        }
    }
}

/// What the pass needs from the running tick.
pub(super) struct PredictPass<'a> {
    pub(super) world: &'a ComponentWorld,
    pub(super) authoring: &'a Authoring,
    pub(super) input: &'a ValidatedActionFrame,
    pub(super) actions: &'a rot_scene::input::ActionMap,
    /// The tick's length on the game clock.
    pub(super) dt: f64,
    pub(super) debugger_armed: bool,
}

/// What the pass changes when the tick commits.
#[derive(Default)]
pub(super) struct PredictStage {
    pub(super) runtime: PredictRuntime,
    pub(super) warnings: Vec<String>,
    /// A step moved its object.
    pub(super) moved: bool,
}

/// One object's script, ready to run.
struct Step<'a> {
    engine: &'a Engine,
    source_id: &'a str,
    text: &'a str,
    hash: String,
    world: Rc<StepWorld>,
}

impl Step<'_> {
    fn run(&self, state: &PredictState, input: &Arc<PredictInput>) -> mlua::Result<Ran> {
        let script = (self.source_id, self.text, self.hash.as_str());
        self.engine.predict_once(script, &self.world, state, input)
    }
}

impl Engine {
    /// Runs the step of each object that has one. `None` when none has.
    pub(super) fn run_predictions(
        &self,
        callback: &CurrentCallback,
        modules: &Modules,
        staged: &mut Option<Vec<Transform>>,
        pass: &PredictPass<'_>,
    ) -> Result<Option<PredictStage>, Diagnostic> {
        let world = pass.world;
        if !self.predicts.get() {
            return Ok(None);
        }
        let mut stage = PredictStage {
            runtime: world.predict.clone(),
            ..PredictStage::default()
        };
        // The first enabled script of an object moves it.
        let mut runners = BTreeMap::new();
        for (index, slot) in world.scripts.iter().enumerate() {
            let predicts = slot.active
                && modules.instances[index]
                    .as_ref()
                    .is_some_and(Module::predicts)
                && !(world.lifecycle_pending
                    && !world.hierarchy.effectively_enabled[slot.owner_index]);
            if predicts && runners.contains_key(&slot.owner_index) {
                stage.warnings.push(format!(
                    "{}: only the first of its scripts with on_predict runs it",
                    slot.owner_id
                ));
            } else if predicts {
                runners.insert(slot.owner_index, index);
            }
        }
        if runners.is_empty() {
            return Ok(None);
        }
        let _span = self.system_span(crate::system_profile::System::Scripts);
        // What scripts wrote so far is where the steps start.
        stage.moved = callback.flush_pending_transforms(&world.local_transforms, staged);
        let actions = Rc::new(ActionList::new(pass.actions));
        let input = Arc::new(PredictInput::of(pass.input));
        for (owner, index) in runners {
            let slot = &world.scripts[index];
            let binding = &pass.authoring.bindings[&slot.component_id];
            let Some(source) = pass.authoring.sources.get(&binding.source_id) else {
                continue;
            };
            let module = modules.instances[index].as_ref().expect("checked module");
            let step = Step {
                engine: self,
                source_id: &binding.source_id,
                text: &source.text,
                hash: module.source_hash.clone(),
                world: Rc::new(step_world(world, owner, module, &actions, pass.dt)),
            };
            if pass.debugger_armed {
                if let Some(session) = self.debugger.borrow_mut().as_mut() {
                    session.context(crate::debug::Context {
                        source_id: binding.source_id.clone(),
                        source_hash: module.source_hash.clone(),
                        binding_id: slot.component_id.clone(),
                        object_id: Some(slot.owner_id.clone()),
                        phase: Phase::Update,
                    });
                }
            }
            let here = place(&staged.as_deref().unwrap_or(&world.local_transforms)[owner]);
            let result = {
                let snapshot = callback.snapshot();
                let _slot = lua_component::push_slot_override(&snapshot, index);
                self.predict_here(&mut stage.runtime, slot, here, &step, &input)
            };
            if pass.debugger_armed {
                if let Some(session) = self.debugger.borrow_mut().as_mut() {
                    session.clear();
                }
            }
            let moved = result.map_err(|error| {
                self.error(error, Phase::Update, DiagnosticCode::Runtime)
                    .context(&slot.component_id, binding, Some(source))
            })?;
            let shown = stage.runtime.slots[&slot.owner_id].shown;
            stage.moved |= self.show(callback, staged, world, owner, shown, &step, moved);
        }
        Ok(Some(stage))
    }

    /// Runs this tick's step of an object nobody else decides about.
    fn predict_here(
        &self,
        runtime: &mut PredictRuntime,
        script: &ComponentScriptSlot,
        here: Place,
        step: &Step<'_>,
        input: &Arc<PredictInput>,
    ) -> mlua::Result<Option<Moved>> {
        let known = runtime
            .slots
            .get(&script.owner_id)
            .filter(|slot| slot.script == script.component_id);
        let mut state = known.map_or_else(
            || PredictState::at(here.0, here.1),
            |slot| PredictState::clone(&slot.state),
        );
        if let Some(outside) = known.and_then(|slot| Outside::between(slot.shown, here)) {
            outside.apply(&mut state);
        }
        let ran = step.run(&state, input)?;
        if self.failure.get().is_some() {
            return Err(mlua::Error::runtime("on_predict reached a limit"));
        }
        runtime.slots.insert(
            script.owner_id.clone(),
            PredictSlot {
                script: script.component_id.clone(),
                shown: (ran.state.translation, ran.state.rotation),
                state: Arc::new(ran.state),
            },
        );
        Ok(ran.moved)
    }

    /// Puts an object where its steps left it, and its character's body
    /// there too. Returns whether it moved.
    #[allow(clippy::too_many_arguments)]
    fn show(
        &self,
        callback: &CurrentCallback,
        staged: &mut Option<Vec<Transform>>,
        world: &ComponentWorld,
        owner: usize,
        shown: Place,
        step: &Step<'_>,
        moved: Option<Moved>,
    ) -> bool {
        let committed = &world.local_transforms;
        let mut pose = staged.as_deref().unwrap_or(committed)[owner].clone();
        let changed = bits(place(&pose)) != bits(shown);
        (pose.translation, pose.rotation) = shown;
        let (translation, rotation) = step
            .world
            .to_world(shown.0.map(f64::from), shown.1.map(f64::from));
        callback.stage_writes(|writes| {
            if let Some(staged) = writes.cc_staged_transforms.get_mut(&owner) {
                *staged = pose.clone();
            }
            let Some((moved, controller)) = moved.zip(step.world.controller.clone()) else {
                return false;
            };
            writes
                .character_moves
                .push(crate::physics::CharacterMoveWrite {
                    component_id: controller,
                    world_translation: translation.to_array(),
                    world_rotation: rotation.to_array(),
                    grounded: moved.grounded,
                    is_sliding: moved.is_sliding,
                    collisions: moved.collisions,
                });
            true
        });
        if changed {
            stage_transform_write(committed, staged, owner, pose);
        }
        changed
    }
}

fn step_world(
    world: &ComponentWorld,
    owner: usize,
    module: &Module,
    actions: &Rc<ActionList>,
    dt: f64,
) -> StepWorld {
    let controller = world
        .physics
        .as_ref()
        .and_then(|physics| physics.borrow().controller_of(owner).map(str::to_owned));
    StepWorld {
        physics: world.physics.clone(),
        controller,
        asker: Asker {
            owner,
            hierarchy: Arc::clone(&world.hierarchy),
        },
        parent: world.hierarchy.parents[owner]
            .map(|parent| (world.world_matrices[parent], world.world_rotations[parent])),
        scene: Arc::clone(&world.scene),
        actions: Rc::clone(actions),
        properties: module.props.clone(),
        dt,
    }
}

#[cfg(test)]
impl Engine {
    /// `object`'s step by itself, to run again and again in a test.
    pub(crate) fn with_step<T>(
        &self,
        runtime: &Runtime,
        object: &str,
        test: impl FnOnce(&dyn Fn(&PredictState, &PredictInput) -> Ran) -> T,
    ) -> T {
        let world = runtime.component_world.as_ref().unwrap();
        let modules = world.modules.as_ref().unwrap().borrow();
        let slots = world.scripts.iter().zip(&modules.instances);
        let (slot, module) = slots
            .filter_map(|(slot, module)| Some((slot, module.as_ref()?)))
            .find(|(slot, module)| slot.owner_id == object && module.predicts())
            .unwrap();
        let actions = Rc::new(ActionList::new(&world.scene.actions));
        let owner = slot.owner_index;
        let components = &world.scene.objects[owner].components;
        let source = components
            .iter()
            .find_map(|component| match &component.kind {
                Component::Script { binding, .. } if component.id == slot.component_id => {
                    Some(&binding.source_id)
                }
                _ => None,
            });
        let source_id = source.unwrap();
        let step = Step {
            engine: self,
            source_id,
            text: &world.scene.script_files[source_id].text,
            hash: module.source_hash.clone(),
            world: Rc::new(step_world(world, owner, module, &actions, 1.0 / 60.0)),
        };
        test(&|state, input| step.run(state, &Arc::new(input.clone())).unwrap())
    }
}

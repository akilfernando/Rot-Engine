//! `on_predict(state, input, dt, host)`: a step that can run again, after
//! every `on_update` and coroutine of a tick and before `on_late_update`.
//!
//! The object's transform is what a run leaves in `state`. What else moved
//! the object since, such as another script, goes into the state before the
//! next run. `lua_predict.rs` runs the script; this decides when.
//!
//! With **Host Decides** on its Net Sync, an object is stepped in two
//! games. The one that plays it runs each tick at once and sends the input;
//! the host runs the same input and answers with the state; where the two
//! differ, the playing game goes on from the host's (`predict_net.rs`). A
//! run that repeats a tick, or that starts from what another game had a part
//! in, never ends the tick: it is left out and the Console says so.
use std::collections::VecDeque;

use super::*;
use crate::lua_predict::{ActionList, Moved, Ran, StepWorld};
use crate::net::{NetCommand, NetEvent, NetState, NetStatus};
use crate::net_predict::{PredictInput, PredictState, MAX_INPUT_TICKS};
use crate::net_reach::Reach;
use crate::net_sync::{interval_ticks, net_sync_of};
use crate::physics::predict::Asker;
use crate::predict_net::{bits, Answer, Glide, Outside, Own, Place, Record, Stream, MESSAGE_TICKS};

/// Instructions one correction may take in all. Past it the object waits
/// where it got to for the next answer.
const CORRECTION_INSTRUCTIONS: u64 = 1_000_000;

/// Steps of the population's objects, kept between ticks.
#[derive(Clone, Debug, Default)]
pub(crate) struct PredictRuntime {
    slots: BTreeMap<String, PredictSlot>,
    /// On the host, what came from the games that play objects. Kept when
    /// control moves on, so that old inputs stay old when it returns.
    streams: BTreeMap<String, Stream>,
    /// In the other games, the number of the last input of each object they
    /// played in this session.
    numbers: BTreeMap<String, u64>,
    /// The ticks of the last second's corrections.
    corrected: VecDeque<u64>,
}

#[derive(Clone, Debug)]
struct PredictSlot {
    /// The Script component that runs.
    script: String,
    state: Arc<PredictState>,
    /// Where the last tick put the object.
    shown: Place,
    /// What is left of a correction the picture has yet to follow.
    glide: Option<Glide>,
    /// While this game plays the object and the host decides.
    own: Option<Own>,
    /// Another game had a part in the state, by its input or its answer.
    /// From then on nothing about it may end the tick.
    shared: bool,
}

/// A script's last state by object, for `host.net.state`.
pub(crate) type PredictedStates = Arc<BTreeMap<String, Arc<PredictState>>>;

impl PredictRuntime {
    /// Forgets objects that are gone.
    pub(crate) fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        self.slots.retain(|object, _| keep(object));
        self.streams.retain(|object, _| keep(object));
        self.numbers.retain(|object, _| keep(object));
    }

    pub(crate) fn states(&self) -> PredictedStates {
        let state =
            |(object, slot): (&String, &PredictSlot)| (object.clone(), Arc::clone(&slot.state));
        Arc::new(self.slots.iter().map(state).collect())
    }

    /// Whether this game moves `object` ahead of the host's word on it.
    pub(crate) fn plays(&self, object: &str) -> bool {
        self.slots
            .get(object)
            .is_some_and(|slot| slot.own.is_some())
    }

    /// Objects in whose state another game had a part.
    pub(crate) fn shared(&self) -> impl Iterator<Item = &str> {
        let shared = self.slots.iter().filter(|(_, slot)| slot.shared);
        shared.map(|(object, _)| object.as_str())
    }

    /// Corrections in the last second; `None` while this game plays nothing
    /// that the host decides about.
    pub(crate) fn corrections(&self) -> Option<u32> {
        let plays = self.slots.values().any(|slot| slot.own.is_some());
        plays.then_some(self.corrected.len() as u32)
    }

    /// A session started or ended: every object goes on from where it is.
    pub(crate) fn end_session(&mut self) {
        self.streams.clear();
        self.numbers.clear();
        self.corrected.clear();
        for slot in self.slots.values_mut() {
            slot.own = None;
        }
    }
}

fn place(transform: &Transform) -> Place {
    (transform.translation, transform.rotation)
}

fn place_of(state: &PredictState) -> Place {
    (state.translation, state.rotation)
}

/// What this game does about an object with a step.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    /// Steps it for itself: it controls it, or no game is connected.
    Alone,
    /// The host plays it itself and decides: the same step, by whole ticks.
    Host,
    /// The host runs what this peer plays.
    Remote(u32),
    /// Plays it, and the host decides.
    Plays,
    /// Another game moves it.
    Watches,
}

fn role(net: &NetState, object: &str, host_decides: bool) -> Role {
    let Some(owner) = net.owner(object) else {
        return Role::Alone;
    };
    let own = Some(owner) == net.id;
    let hosts = net.status == NetStatus::Hosting;
    match (host_decides, own, hosts) {
        (false, true, _) => Role::Alone,
        (true, true, true) => Role::Host,
        (true, true, false) => Role::Plays,
        (true, false, true) => Role::Remote(owner),
        (_, false, _) => Role::Watches,
    }
}

/// What the pass needs from the running tick.
pub(super) struct PredictPass<'a> {
    pub(super) world: &'a ComponentWorld,
    pub(super) authoring: &'a Authoring,
    pub(super) input: &'a ValidatedActionFrame,
    pub(super) actions: &'a rot_scene::input::ActionMap,
    /// The tick being computed.
    pub(super) now: u64,
    /// The tick's length on the game clock, and as it is.
    pub(super) dt: f64,
    pub(super) fixed_dt: f64,
    /// The session after this tick's events, and those events.
    pub(super) net: &'a NetState,
    pub(super) events: &'a [NetEvent],
    pub(super) debugger_armed: bool,
}

/// What the pass changes when the tick commits.
#[derive(Default)]
pub(super) struct PredictStage {
    pub(super) runtime: PredictRuntime,
    pub(super) warnings: Vec<String>,
    /// Inputs for the host, or its answers.
    pub(super) commands: Vec<NetCommand>,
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
    /// What a place is checked against, for a state another game had a part
    /// in.
    reach: Option<Reach>,
}

impl Step<'_> {
    fn run(&self, state: &PredictState, input: &Arc<PredictInput>) -> mlua::Result<Ran> {
        let script = (self.source_id, self.text, self.hash.as_str());
        self.engine.predict_once(script, &self.world, state, input)
    }

    /// Whether the tick can commit the object where `state` has it.
    fn check(&self, state: &PredictState) -> Result<(), String> {
        self.reach
            .as_ref()
            .map_or(Ok(()), |reach| reach.check_place(place_of(state)))
    }

    /// A run whose error, or limit, is only told, and so is a place that
    /// the tick could not commit.
    fn attempt(&self, state: &PredictState, input: &Arc<PredictInput>) -> Result<Ran, String> {
        let engine = self.engine;
        let ticks = engine.tick_count.get();
        let result = self.run(state, input);
        match engine.failure.get() {
            // Play is stopping, which the tick finds out by itself.
            Some(DiagnosticCode::Cancelled) => return Err("Play stopped".into()),
            Some(_) => {
                engine.failure.set(None);
                engine.tick_count.set(ticks);
                return Err("it reached a limit".into());
            }
            None => engine.tick_count.set(ticks),
        }
        let ran = result.map_err(|error| {
            let text = error.to_string();
            text.lines().next().unwrap_or_default().to_owned()
        })?;
        self.check(&ran.state)?;
        Ok(ran)
    }
}

/// One object in one tick.
struct Turn<'a> {
    object: &'a str,
    step: Step<'a>,
    now: u64,
    /// Ticks between two messages about it.
    interval: u64,
    /// What moved it since its last step.
    outside: Option<Outside>,
    events: &'a [NetEvent],
    actions: &'a rot_scene::input::ActionMap,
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
        if pass
            .events
            .iter()
            .any(|event| matches!(event, NetEvent::Status { .. }))
        {
            stage.runtime.end_session();
        }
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
        // An object whose script was switched off follows the host again.
        for (object, slot) in &mut stage.runtime.slots {
            let runs = world
                .object_indices
                .get(object)
                .is_some_and(|owner| runners.contains_key(owner));
            if !runs {
                slot.own = None;
            }
        }
        if runners.is_empty() {
            return Ok(Some(stage));
        }
        let _span = self.system_span(crate::system_profile::System::Scripts);
        // What scripts wrote so far is where the steps start.
        stage.moved = callback.flush_pending_transforms(&world.local_transforms, staged);
        let actions = Rc::new(ActionList::new(pass.actions));
        let input = Arc::new(PredictInput::of(pass.input));
        for (owner, index) in runners {
            let slot = &world.scripts[index];
            let sync = net_sync_of(&world.scene, owner);
            let role = role(
                pass.net,
                &slot.owner_id,
                sync.is_some_and(|sync| sync.host_decides),
            );
            if role == Role::Watches {
                stage.runtime.slots.remove(&slot.owner_id);
                continue;
            }
            let binding = &pass.authoring.bindings[&slot.component_id];
            let Some(source) = pass.authoring.sources.get(&binding.source_id) else {
                continue;
            };
            let module = modules.instances[index].as_ref().expect("checked module");
            // Two games agree only on a whole tick.
            let dt = match role {
                Role::Alone => pass.dt,
                _ => pass.fixed_dt,
            };
            let local = staged.as_deref().unwrap_or(&world.local_transforms);
            let here = place(&local[owner]);
            let known = stage.runtime.slots.remove(&slot.owner_id);
            let mut kept = known
                .filter(|known| known.script == slot.component_id)
                .unwrap_or_else(|| PredictSlot {
                    script: slot.component_id.clone(),
                    state: Arc::new(PredictState::at(here.0, here.1)),
                    shown: here,
                    glide: None,
                    own: None,
                    shared: false,
                });
            kept.shared |= matches!(role, Role::Remote(_) | Role::Plays);
            let reach = kept.shared.then(|| Reach::new(world.below(), local, owner));
            let step = Step {
                engine: self,
                source_id: &binding.source_id,
                text: &source.text,
                hash: module.source_hash.clone(),
                world: Rc::new(step_world(world, owner, module, &actions, dt)),
                reach,
            };
            let turn = Turn {
                object: &slot.owner_id,
                step,
                now: pass.now,
                interval: sync.map_or(1, |sync| {
                    interval_ticks(sync.send_rate, pass.fixed_dt).min(MESSAGE_TICKS)
                }),
                outside: Outside::between(kept.shown, here),
                events: pass.events,
                actions: pass.actions,
            };
            let context = || crate::debug::Context {
                source_id: binding.source_id.clone(),
                source_hash: module.source_hash.clone(),
                binding_id: slot.component_id.clone(),
                object_id: Some(slot.owner_id.clone()),
                phase: Phase::Update,
            };
            let result = {
                let snapshot = callback.snapshot();
                let _slot = lua_component::push_slot_override(&snapshot, index);
                match role {
                    Role::Remote(peer) => Ok(turn.remote(&mut stage, &mut kept, peer)),
                    Role::Plays => turn.plays(&mut stage, &mut kept, &input, || {
                        self.debug_context(pass.debugger_armed, context);
                    }),
                    _ => {
                        self.debug_context(pass.debugger_armed, context);
                        turn.alone(&mut stage, &mut kept, &input)
                    }
                }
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
            let truth = place_of(&kept.state);
            (kept.shown, kept.glide) = kept.glide.map_or((truth, None), |glide| glide.step(truth));
            if let Some(reach) = &turn.step.reach {
                // The picture may pass where the object cannot be, and a push
                // may have moved it there.
                if reach.check_place(kept.shown).is_err() {
                    kept.glide = None;
                    let held = reach.check_place(truth).is_err();
                    kept.shown = if held { here } else { truth };
                }
            }
            stage.moved |= self.show(
                callback, staged, world, owner, kept.shown, &turn.step, moved,
            );
            stage.runtime.slots.insert(slot.owner_id.clone(), kept);
        }
        Ok(Some(stage))
    }

    /// Lets an armed debugger stop in the run that follows.
    fn debug_context(&self, armed: bool, context: impl FnOnce() -> crate::debug::Context) {
        if armed {
            if let Some(session) = self.debugger.borrow_mut().as_mut() {
                session.context(context());
            }
        }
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

impl Turn<'_> {
    fn with_outside(&self, state: &PredictState) -> PredictState {
        let mut state = state.clone();
        if let Some(outside) = self.outside {
            outside.apply(&mut state);
        }
        state
    }

    /// This tick's step in the game that decides.
    fn alone(
        &self,
        stage: &mut PredictStage,
        kept: &mut PredictSlot,
        input: &Arc<PredictInput>,
    ) -> mlua::Result<Option<Moved>> {
        kept.own = None;
        let state = self.with_outside(&kept.state);
        let ran = if kept.shared {
            match self.step.attempt(&state, input) {
                Ok(ran) => ran,
                Err(error) => {
                    // It starts anew from its place, without the fields that
                    // another game had a part in.
                    let (translation, rotation) = place_of(&state);
                    kept.state = Arc::new(PredictState::at(translation, rotation));
                    self.left_out(stage, &error);
                    return Ok(None);
                }
            }
        } else {
            self.run(&state, input)?
        };
        kept.state = Arc::new(ran.state);
        Ok(ran.moved)
    }

    fn left_out(&self, stage: &mut PredictStage, error: &str) {
        let object = self.object;
        stage
            .warnings
            .push(format!("{object}: a step was left out: {error}"));
    }

    /// A run that counts: an error in it is the tick's.
    fn run(&self, state: &PredictState, input: &Arc<PredictInput>) -> mlua::Result<Ran> {
        let ran = self.step.run(state, input)?;
        if self.step.engine.failure.get().is_some() {
            return Err(mlua::Error::runtime("on_predict reached a limit"));
        }
        Ok(ran)
    }

    /// On the host: the steps of what `peer` sent for an object it plays.
    fn remote(&self, stage: &mut PredictStage, kept: &mut PredictSlot, peer: u32) -> Option<Moved> {
        kept.own = None;
        let stream = stage
            .runtime
            .streams
            .entry(self.object.to_owned())
            .or_insert_with(|| Stream::new(peer));
        if stream.peer != peer {
            *stream = Stream::new(peer);
        }
        stream.play(self.now);
        for event in self.events {
            match event {
                NetEvent::Input {
                    from,
                    object,
                    number,
                    inputs,
                } if *from == peer
                    && object == self.object
                    && inputs.iter().all(|input| input.fits(self.actions)) =>
                {
                    stream.take(*number, inputs);
                }
                _ => {}
            }
        }
        // What the host itself did to the object counts at once.
        let mut state = self.with_outside(&kept.state);
        let mut moved = None;
        for input in stream.due() {
            match self.step.attempt(&state, &input) {
                Ok(ran) => {
                    state = ran.state;
                    moved = ran.moved.or(moved);
                }
                Err(error) => stage.warnings.push(format!(
                    "{}: a step of peer {peer} was left out: {error}",
                    self.object
                )),
            }
        }
        if state != *kept.state {
            kept.state = Arc::new(state);
        }
        if stream.answers(self.now, self.interval, &kept.state) {
            stage.commands.push(NetCommand::Answer {
                peer,
                object: self.object.to_owned(),
                tick: self.now,
                used: stream.used(),
                state: Arc::clone(&kept.state),
            });
        }
        moved
    }

    /// In the game that plays an object the host decides about: takes the
    /// host's answer, then this tick's step.
    fn plays(
        &self,
        stage: &mut PredictStage,
        kept: &mut PredictSlot,
        input: &Arc<PredictInput>,
        last_run: impl FnOnce(),
    ) -> mlua::Result<Option<Moved>> {
        let mut own = kept.own.take().unwrap_or_else(|| {
            let number = stage.runtime.numbers.get(self.object).copied();
            Own::new(Arc::clone(&kept.state), number.unwrap_or(0))
        });
        for event in self.events {
            match event {
                NetEvent::Answer {
                    object,
                    tick,
                    used,
                    state,
                } if object == self.object => match self.step.check(state) {
                    Ok(()) => own.hear(Answer {
                        tick: *tick,
                        used: *used,
                        state: Arc::clone(state),
                    }),
                    Err(error) => stage.warnings.push(format!(
                        "{}: an answer from the host was left out: {error}",
                        self.object
                    )),
                },
                _ => {}
            }
        }
        let before = place_of(own.state());
        if let Some(again) = own.settle() {
            stage.runtime.corrected.push_back(self.now);
            if let Err(warning) = self.again(&mut own, again) {
                stage
                    .warnings
                    .push(format!("{}: a correction stopped: {warning}", self.object));
            }
            kept.glide = Glide::corrected(kept.glide, before, place_of(own.state()));
        }
        let second = (1.0 / self.step.world.dt).round() as u64;
        let corrected = &mut stage.runtime.corrected;
        while (corrected.front()).is_some_and(|at| at + second <= self.now) {
            corrected.pop_front();
        }
        let mut moved = None;
        if own.has_room() {
            last_run();
            let mut state = self.with_outside(own.state());
            match self.step.attempt(&state, input) {
                Ok(ran) => {
                    moved = ran.moved;
                    state = ran.state;
                }
                Err(error) => self.left_out(stage, &error),
            }
            own.push(Record {
                input: Arc::clone(input),
                outside: self.outside,
                state: Arc::new(state),
            });
        }
        kept.state = Arc::clone(own.state());
        let numbers = &mut stage.runtime.numbers;
        numbers.insert(self.object.to_owned(), own.newest());
        let due = own
            .sent_at
            .is_none_or(|at| self.now.saturating_sub(at) >= self.interval);
        // Each input goes out three times, so that a lost message, or two
        // in a row, costs nothing.
        let inputs = own.tail((3 * self.interval as usize).clamp(6, MAX_INPUT_TICKS));
        if due && !inputs.is_empty() {
            own.sent_at = Some(self.now);
            stage.commands.push(NetCommand::Input {
                object: self.object.to_owned(),
                number: own.newest(),
                inputs,
            });
        }
        kept.own = Some(own);
        Ok(moved)
    }

    /// Runs the ticks after the host's answer again, from its state.
    fn again(&self, own: &mut Own, records: Vec<Record>) -> Result<(), String> {
        let mut left = CORRECTION_INSTRUCTIONS;
        let mut result = Ok(());
        for record in records {
            let mut state = PredictState::clone(own.state());
            if let Some(outside) = record.outside {
                outside.apply(&mut state);
            }
            if result.is_ok() && left == 0 {
                result = Err("running the ticks again took too long".into());
            }
            if result.is_ok() {
                match self.step.attempt(&state, &record.input) {
                    Ok(ran) => {
                        left = left.saturating_sub(ran.instructions);
                        state = ran.state;
                    }
                    Err(error) => result = Err(error),
                }
            }
            own.push(Record {
                state: Arc::new(state),
                ..record
            });
        }
        result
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
            reach: None,
        };
        test(&|state, input| step.run(state, &Arc::new(input.clone())).unwrap())
    }
}

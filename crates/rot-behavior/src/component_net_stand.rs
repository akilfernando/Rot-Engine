//! Keeping a tick going when what another game sent cannot be used.
//!
//! What a peer sent is taken back and the tick is worked out again; the
//! Console names the peer. A tick that fails without a peer's doing fails
//! as it always did.
use super::*;
use crate::net::{parse_net_object_id, NetState, SpawnAction};
use crate::net_reach::{place, resolve_settled, Below, Placed};
use crate::net_sync::{NetSyncWrites, PeerWarning};
use crate::predict_net::Place;

/// How often a tick works its population out again for the spawns of one
/// peer, to find the ones that can be used among those that cannot.
const SPAWN_TRIES: usize = 8;

/// World matrices, rotations and the frame drawn from them.
pub(super) type Frames = (Vec<DMat4>, Vec<DQuat>, rot_scene::SceneDrawFrame);

impl ComponentWorld {
    /// What is below and on each object of this population.
    pub(crate) fn below(&self) -> Rc<Below> {
        self.kept_below.of(self)
    }

    /// The objects whose places other games had a part in, with what to try
    /// for each instead.
    pub(super) fn placed(
        &self,
        state: Option<&NetState>,
        writes: Option<&NetSyncWrites>,
        predict: &component_predict::PredictRuntime,
    ) -> Vec<Placed> {
        let committed = &self.local_transforms;
        let mut placed = self.net_sync.placed(
            state,
            writes,
            (&self.scene, &self.object_indices),
            committed,
        );
        for object in predict.shared() {
            let Some(&index) = self.object_indices.get(object) else {
                continue;
            };
            placed.retain(|placed| placed.index != index);
            let authored = place(&self.scene.objects[index].transform);
            placed.push(Placed::new(index, vec![place(&committed[index]), authored]));
        }
        placed
    }

    /// The physics of a population that will take the place of this one.
    pub(super) fn rebuild_physics(
        &self,
        population: &RebuiltPopulation,
        fixed_dt: f64,
        breaks_land: bool,
        layers: CollisionLayers<'_>,
    ) -> Result<Option<Rc<RefCell<PhysicsState>>>, Diagnostic> {
        let previous = self.physics.as_ref().map(|physics| physics.borrow());
        let physics = PhysicsState::rebuild_preserving_velocities(
            previous.as_deref(),
            &population.scene,
            &population.hierarchy,
            &population.local,
            &population.world,
            &population.rotations,
            &population.colliders,
            &self.collision_meshes,
            fixed_dt,
            !self.scripts.is_empty(),
            layers,
        )?;
        Ok(physics.map(|mut physics| {
            if let Some(previous) = previous
                .as_ref()
                .filter(|_| population.components_changed || breaks_land)
            {
                physics.carry_contacts(previous);
            }
            Rc::new(RefCell::new(physics))
        }))
    }

    /// [`Self::resolve_staged_transforms`] for this population, with the
    /// places of `placed` taken back when it fails. Returns those that were,
    /// by object ID.
    pub(super) fn resolve_settled(
        &self,
        local: &mut [Transform],
        overrides: &RuntimeVisualOverrides,
        placed: impl FnOnce() -> Vec<Placed>,
    ) -> Result<(Frames, Vec<(String, Place)>), Diagnostic> {
        let (frames, held) = resolve_settled(
            local,
            placed,
            || self.below(),
            |local| {
                self.resolve_staged_transforms(
                    &self.scene,
                    &self.hierarchy,
                    &self.colliders,
                    &self.draw_plan,
                    local,
                    overrides,
                )
            },
        )?;
        let id = |(index, place): (usize, Place)| (self.scene.objects[index].id.clone(), place);
        Ok((frames, held.into_iter().map(id).collect()))
    }
}

impl ComponentWorld {
    /// Whether another game had a part in where an object is, by itself or
    /// through a parent.
    pub(super) fn was_placed(&self, index: usize) -> bool {
        self.met_others
            && std::iter::successors(Some(index), |&index| self.hierarchy.parents[index]).any(
                |index| {
                    let id = &self.scene.objects[index].id;
                    self.net_sync.was_placed(id) || self.predict.shared().any(|object| object == id)
                },
            )
    }

    /// The resolve after a physics step. In a game that met others, bodies
    /// that cannot stand where they came to stay where they were as well
    /// and are added to `lost`.
    pub(super) fn resolve_after_physics(
        &self,
        local: &mut Vec<Transform>,
        placed: impl FnOnce() -> Vec<Placed>,
        lost: &mut Vec<usize>,
    ) -> Result<(Frames, Vec<(String, Place)>), Diagnostic> {
        let mut bodies = HashSet::new();
        let before = &self.local_transforms;
        let after = if self.met_others {
            local.clone()
        } else {
            Vec::new()
        };
        let resolved = self.resolve_settled(local, &self.visual_overrides, || {
            if !self.met_others {
                return Vec::new();
            }
            let mut all = placed();
            for (index, (was, is)) in before.iter().zip(&after).enumerate() {
                if !same_transform(was, is) {
                    bodies.insert(index);
                    all.retain(|placed| placed.index != index);
                    all.push(Placed::new(index, vec![place(was)]));
                }
            }
            all
        });
        let (frames, mut held) = match resolved {
            Ok(resolved) => resolved,
            // Everything where it was before the step, which stood.
            Err(_) if self.met_others => {
                local.clone_from(before);
                lost.extend(&bodies);
                let (frames, _) = self.resolve_settled(local, &self.visual_overrides, Vec::new)?;
                return Ok((frames, Vec::new()));
            }
            Err(error) => return Err(error),
        };
        held.retain(|(object, _)| {
            let index = self.object_indices[object];
            let body = bodies.contains(&index);
            if body {
                lost.push(index);
            }
            !body
        });
        Ok((frames, held))
    }

    /// Stops the bodies that would have left the world, or taken something
    /// with them, where they are. Returns what to tell about them.
    pub(super) fn halt_lost(&self, lost: &[usize]) -> Vec<String> {
        let Some(physics) = self.physics.as_ref().filter(|_| !lost.is_empty()) else {
            return Vec::new();
        };
        let mut physics = physics.borrow_mut();
        physics.halt(lost, &self.world_matrices, &self.world_rotations);
        let object = |&index: &usize| &self.scene.objects[index].id;
        lost.iter()
            .map(|index| format!("{}: stopped at the end of the world", object(index)))
            .collect()
    }
}

/// Faults in the game's own scripts while they handle what other games did.
/// In the editor one ends the tick, and Play stops to show it. In a built
/// game a player could end everybody's that way, so it is logged instead.
pub(super) struct PeerFaults {
    /// The tick's instructions before the first message.
    before: u64,
    pub(super) warnings: Vec<PeerWarning>,
}

impl PeerFaults {
    pub(super) fn new(engine: &Engine) -> Self {
        Self {
            before: engine.tick_count.get(),
            warnings: Vec::new(),
        }
    }

    /// Whether `fault` is the tick's.
    pub(super) fn stop(&self, engine: &Engine, fault: &Diagnostic) -> bool {
        !engine.plays_on_after_peer_faults() || fault.code == DiagnosticCode::Cancelled
    }

    /// Logs a fault of `peer`'s doing. `false` when the tick has no more
    /// instructions for messages.
    pub(super) fn tell(
        &mut self,
        engine: &Engine,
        peer: u32,
        kind: &'static str,
        name: &str,
        fault: &Diagnostic,
    ) -> bool {
        self.warnings
            .push(PeerWarning::fault(peer, kind, name, &fault.message));
        let ticks = engine.tick_count.get();
        engine.forget_failure(ticks);
        ticks < engine.limits.tick_instructions
    }

    /// After the last message: the game's own callbacks have the
    /// instructions they would have had without any.
    pub(super) fn finish(&self, engine: &Engine) {
        if engine.plays_on_after_peer_faults() {
            engine.tick_count.set(self.before);
        }
    }
}

pub(super) fn has_spawns(actions: &[SpawnAction]) -> bool {
    let mut actions = actions.iter();
    actions.any(|action| matches!(action, SpawnAction::Spawn { .. }))
}

/// Runs `attempt` on this tick's network spawns and removals. When it fails
/// with them and not without, the spawns that make it fail are left out.
/// A fault in a script is the tick's whoever caused it, unless `contained`.
pub(super) fn sift_spawns<T>(
    actions: &[SpawnAction],
    warnings: &mut Vec<PeerWarning>,
    contained: bool,
    mut attempt: impl FnMut(&[SpawnAction]) -> Result<T, Diagnostic>,
) -> Result<T, Diagnostic> {
    let ends = |error: &Diagnostic| match error.code {
        DiagnosticCode::Cancelled => true,
        DiagnosticCode::Compile
        | DiagnosticCode::Runtime
        | DiagnosticCode::InstructionLimit
        | DiagnosticCode::MemoryLimit => !contained,
        _ => false,
    };
    let error = match attempt(actions) {
        Ok(done) => return Ok(done),
        Err(error) => error,
    };
    let mut peers = BTreeMap::<u32, Vec<usize>>::new();
    for (row, action) in actions.iter().enumerate() {
        if let SpawnAction::Spawn { object, .. } = action {
            let peer = parse_net_object_id(object).map_or(0, |(peer, _)| peer);
            peers.entry(peer).or_default().push(row);
        }
    }
    if peers.is_empty() || ends(&error) {
        return Err(error);
    }
    let mut out: HashSet<usize> = peers.values().flatten().copied().collect();
    let without = |out: &HashSet<usize>| -> Vec<SpawnAction> {
        let rows = actions.iter().enumerate();
        rows.filter(|(row, _)| !out.contains(row))
            .map(|(_, action)| action.clone())
            .collect()
    };
    let mut best = attempt(&without(&out))?;
    for (peer, rows) in peers {
        let mut refused = None;
        let mut waiting = vec![rows.clone()];
        for _ in 0..SPAWN_TRIES {
            let Some(mut rows) = waiting.pop() else {
                break;
            };
            let mut trial = out.clone();
            trial.retain(|row| !rows.contains(row));
            match attempt(&without(&trial)) {
                Ok(done) => (best, out) = (done, trial),
                Err(error) if ends(&error) => return Err(error),
                Err(error) if rows.len() == 1 => refused = Some((rows[0], error)),
                Err(_) => {
                    let rest = rows.split_off(rows.len() / 2);
                    waiting.extend([rest, rows]);
                }
            }
        }
        // Those there was no time to try are left out as well.
        let why = refused.as_ref().map_or("", |(_, error)| &*error.message);
        let row = refused.as_ref().map_or_else(
            || rows.iter().find(|row| out.contains(row)).copied(),
            |(row, _)| Some(*row),
        );
        if let Some(SpawnAction::Spawn { asset, .. }) = row.map(|row| &actions[row]) {
            warnings.push(PeerWarning::spawn(peer, asset, why));
        }
    }
    Ok(best)
}

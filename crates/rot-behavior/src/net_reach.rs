//! Whether an object may be where another game had a part in putting it,
//! and what to do when it may not.
//!
//! A tick fails when something in it cannot stand where it is: a collider,
//! a light or what an orbit camera looks at outside the world, or a round
//! collider that a parent's uneven scale would squash. Play stops then, as
//! it should for a mistake in the scene or its scripts. A pose from another
//! game must not do that, and its numbers may be fine while something below
//! the object, or below a parent, is not. So Net Sync and Host Decides ask
//! here, with the check the tick itself makes, and [`Below::settle`] finds
//! which of the places other games gave to take back.
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use std::sync::Arc;

use glam::{DMat4, DQuat, DVec3, EulerRot};
use rot_scene::component_scene::ObjectHierarchy;
use rot_scene::{ColliderShape, ComponentDrawPlan, PlacedPart, Transform};

use crate::component_runtime::ComponentWorld;
use crate::predict_net::Place;
use crate::spatial::{world_collider_transform, ComponentColliderSlot};

/// A place and its rotation, in the world or below another.
type Pose = (DMat4, DQuat);

fn pose(transform: &Transform) -> Pose {
    let [x, y, z] = transform.rotation.map(f64::from);
    let rotation = DQuat::from_euler(EulerRot::ZYX, z, y, x);
    let vector = |values: [f32; 3]| DVec3::from_array(values.map(f64::from));
    (
        DMat4::from_scale_rotation_translation(
            vector(transform.scale),
            rotation,
            vector(transform.translation),
        ),
        rotation,
    )
}

fn on(parent: Pose, child: Pose) -> Pose {
    (parent.0 * child.0, parent.1 * child.1)
}

fn put(transform: &mut Transform, (translation, rotation): Place) {
    transform.translation = translation;
    transform.rotation = rotation;
}

pub(crate) fn place(transform: &Transform) -> Place {
    (transform.translation, transform.rotation)
}

/// Something that can fail to stand.
#[derive(Debug)]
enum Part {
    /// By its row among the colliders.
    Collider(usize),
    Drawn(PlacedPart),
}

/// What each object of a population has below and on it. Found when it is
/// first asked for, and again only after the population changed.
#[derive(Debug)]
pub(crate) struct Below {
    hierarchy: Arc<ObjectHierarchy>,
    colliders: Arc<Vec<ComponentColliderSlot>>,
    plan: Arc<ComponentDrawPlan>,
    /// The first object below each, and the next one beside it.
    first: Vec<Option<usize>>,
    next: Vec<Option<usize>>,
    parts: HashMap<usize, Vec<Part>>,
    /// Objects an orbit camera looks at.
    watched: BTreeSet<usize>,
}

/// The last [`Below`] of a world.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptBelow(RefCell<Option<Rc<Below>>>);

impl KeptBelow {
    pub(crate) fn of(&self, world: &ComponentWorld) -> Rc<Below> {
        let mut kept = self.0.borrow_mut();
        if let Some(below) = kept.as_ref().filter(|below| {
            Arc::ptr_eq(&below.hierarchy, &world.hierarchy)
                && Arc::ptr_eq(&below.colliders, &world.colliders)
                && Arc::ptr_eq(&below.plan, &world.draw_plan)
        }) {
            return Rc::clone(below);
        }
        let below = Below::new(
            Arc::clone(&world.hierarchy),
            Arc::clone(&world.colliders),
            Arc::clone(&world.draw_plan),
        );
        Rc::clone(kept.insert(Rc::new(below)))
    }
}

/// An object another game had a part in placing, by its index, with the
/// places to try in its stead, the best first.
#[derive(Clone, Debug)]
pub(crate) struct Placed {
    pub(crate) index: usize,
    pub(crate) instead: Vec<Place>,
    /// How many of those it has come to.
    pub(crate) used: usize,
}

impl Placed {
    pub(crate) fn new(index: usize, instead: Vec<Place>) -> Self {
        Self {
            index,
            instead,
            used: 0,
        }
    }
}

/// Local transforms, some of them other than those a tick has so far.
pub(crate) struct Locals<'a> {
    base: &'a [Transform],
    /// Where an object is on its way to, over `base`.
    goals: HashMap<usize, Place>,
}

impl<'a> Locals<'a> {
    pub(crate) fn new(base: &'a [Transform]) -> Self {
        Self {
            base,
            goals: HashMap::new(),
        }
    }

    pub(crate) fn put(&mut self, index: usize, place: Place) {
        self.goals.insert(index, place);
    }

    fn back_to(&mut self, index: usize, goal: Option<Place>) {
        match goal {
            Some(goal) => self.goals.insert(index, goal),
            None => self.goals.remove(&index),
        };
    }

    fn get(&self, index: usize) -> Transform {
        let mut transform = self.base[index].clone();
        if let Some(goal) = self.goals.get(&index) {
            put(&mut transform, *goal);
        }
        transform
    }
}

impl Below {
    pub(crate) fn new(
        hierarchy: Arc<ObjectHierarchy>,
        colliders: Arc<Vec<ComponentColliderSlot>>,
        plan: Arc<ComponentDrawPlan>,
    ) -> Self {
        let parents = &hierarchy.parents;
        let mut first = vec![None; parents.len()];
        let mut next = vec![None; parents.len()];
        for (index, parent) in parents.iter().enumerate() {
            if let Some(parent) = *parent {
                next[index] = first[parent].replace(index);
            }
        }
        let mut parts = HashMap::<usize, Vec<Part>>::new();
        for (row, slot) in colliders.iter().enumerate() {
            // A mesh is checked where it is built.
            if !matches!(slot.collider.shape, ColliderShape::Mesh { .. }) {
                let on = parts.entry(slot.owner_index).or_default();
                on.push(Part::Collider(row));
            }
        }
        let mut watched = BTreeSet::new();
        for (owner, part) in plan.placed_parts() {
            if part.follows() {
                watched.insert(owner);
            }
            parts.entry(owner).or_default().push(Part::Drawn(part));
        }
        Self {
            first,
            next,
            parts,
            watched,
            hierarchy,
            colliders,
            plan,
        }
    }

    /// Whether the place of `index` can be wrong while its numbers are
    /// fine. An object with nothing above, below or behind it cannot.
    pub(crate) fn matters(&self, index: usize) -> bool {
        self.hierarchy.parents[index].is_some()
            || self.first[index].is_some()
            || self.watched.contains(&index)
    }

    /// Calls `visit` for `index` and everything below it, parents first.
    fn walk(&self, index: usize, mut visit: impl FnMut(usize)) {
        let mut waiting = vec![index];
        while let Some(index) = waiting.pop() {
            visit(index);
            let mut child = self.first[index];
            while let Some(index) = child {
                waiting.push(index);
                child = self.next[index];
            }
        }
    }

    /// The objects in and below `roots` that have something to check.
    pub(crate) fn owners(&self, roots: impl IntoIterator<Item = usize>) -> BTreeSet<usize> {
        let mut owners = BTreeSet::new();
        for root in roots {
            self.walk(root, |index| {
                if self.parts.contains_key(&index) {
                    owners.insert(index);
                }
            });
        }
        owners
    }

    /// Every object that has something to check.
    pub(crate) fn all(&self) -> BTreeSet<usize> {
        self.parts.keys().copied().collect()
    }

    /// Whether what is on `index` stands with the object at `matrix`: the
    /// one check that Net Sync and Host Decides share.
    fn check(&self, index: usize, local: &Transform, (matrix, turn): Pose) -> Result<(), String> {
        let Some(parts) = self.parts.get(&index) else {
            return Ok(());
        };
        let has_parent = self.hierarchy.parents[index].is_some();
        let mut transform = None;
        for part in parts {
            match part {
                Part::Collider(row) => {
                    if transform.is_none() {
                        transform =
                            Some(world_collider_transform(local, matrix, turn, has_parent)?);
                    }
                    let transform = transform.as_ref().expect("found above");
                    self.colliders[*row]
                        .collider
                        .resolve(transform)
                        .map_err(|error| error.to_string())?;
                }
                Part::Drawn(part) => part
                    .check(matrix, turn)
                    .map_err(|error| error.to_string())?,
            }
        }
        Ok(())
    }

    fn stands(&self, index: usize, locals: &Locals<'_>) -> bool {
        let local = locals.get(index);
        let mut world = pose(&local);
        let mut above = self.hierarchy.parents[index];
        while let Some(index) = above {
            world = on(pose(&locals.get(index)), world);
            above = self.hierarchy.parents[index];
        }
        self.check(index, &local, world).is_ok()
    }

    /// Whether everything on `owners` stands.
    pub(crate) fn all_stand(&self, owners: &BTreeSet<usize>, locals: &Locals<'_>) -> bool {
        owners.iter().all(|&owner| self.stands(owner, locals))
    }

    /// Takes back places other games gave until everything on `owners`
    /// stands. What fails without their doing, or whatever is done with
    /// their objects, is left as it is, for the tick to find.
    pub(crate) fn settle(
        &self,
        owners: &BTreeSet<usize>,
        locals: &mut Locals<'_>,
        placed: &mut [&mut Placed],
    ) {
        let rows: HashMap<usize, usize> = placed
            .iter()
            .enumerate()
            .map(|(row, placed)| (placed.index, row))
            .collect();
        let mut owners = owners.clone();
        loop {
            let failing: Vec<usize> = owners
                .iter()
                .copied()
                .filter(|&owner| !self.stands(owner, locals))
                .collect();
            if failing.is_empty() {
                return;
            }
            for owner in failing {
                // The nearest first: a parent may be fine for the rest.
                let mut path = Vec::new();
                let mut above = Some(owner);
                while let Some(index) = above {
                    path.extend(rows.get(&index).copied());
                    above = self.hierarchy.parents[index];
                }
                let before: Vec<_> = path
                    .iter()
                    .map(|&row| {
                        let goal = locals.goals.get(&placed[row].index).copied();
                        (goal, placed[row].used)
                    })
                    .collect();
                while !self.stands(owner, locals) {
                    if self.move_one(owner, locals, placed, &path)
                        || move_all(locals, placed, &path)
                    {
                        continue;
                    }
                    for (&row, (goal, used)) in path.iter().zip(before) {
                        locals.back_to(placed[row].index, goal);
                        placed[row].used = used;
                    }
                    owners.remove(&owner);
                    break;
                }
            }
        }
    }

    /// The topmost object above `index`, or itself.
    pub(crate) fn root(&self, mut index: usize) -> usize {
        while let Some(parent) = self.hierarchy.parents[index] {
            index = parent;
        }
        index
    }

    /// [`Self::settle`] for `placed`, first with the objects of `left` moved
    /// out of the way: those that let more of `placed` be, and no others.
    pub(crate) fn settle_with(
        &self,
        owners: &BTreeSet<usize>,
        locals: &mut Locals<'_>,
        placed: &mut [&mut Placed],
        left: &mut [&mut Placed],
    ) {
        let goals = |locals: &Locals<'_>, all: &[&mut Placed]| -> Vec<Option<Place>> {
            let goal = |placed: &&mut Placed| locals.goals.get(&placed.index).copied();
            all.iter().map(goal).collect()
        };
        let refused = |all: &[&mut Placed]| all.iter().filter(|placed| placed.used > 0).count();
        let (were, left_were) = (goals(locals, placed), goals(locals, left));
        self.settle(owners, locals, left);
        let mut helped = false;
        if refused(left) > 0 {
            self.settle(owners, locals, placed);
            let with = (refused(placed), goals(locals, placed));
            let used: Vec<usize> = placed.iter().map(|placed| placed.used).collect();
            let moved = goals(locals, left);
            // And without.
            back(locals, placed, &were);
            back(locals, left, &left_were);
            placed.iter_mut().for_each(|placed| placed.used = 0);
            self.settle(owners, locals, placed);
            helped = with.0 < refused(placed);
            if helped {
                back(locals, placed, &with.1);
                back(locals, left, &moved);
                for (placed, used) in placed.iter_mut().zip(used) {
                    placed.used = used;
                }
            }
        } else {
            self.settle(owners, locals, placed);
        }
        // Each that need not have moved stays.
        let stand: Vec<usize> = owners
            .iter()
            .copied()
            .filter(|&owner| self.stands(owner, locals))
            .collect();
        for (left, was) in left.iter_mut().zip(left_were) {
            if left.used == 0 {
                continue;
            }
            let moved = locals.goals.get(&left.index).copied();
            locals.back_to(left.index, was);
            if !helped || stand.iter().all(|&owner| self.stands(owner, locals)) {
                left.used = 0;
            } else {
                locals.back_to(left.index, moved);
            }
        }
    }

    /// Moves the one object of `path` that lets `owner` stand by itself, to
    /// the best place that does.
    fn move_one(
        &self,
        owner: usize,
        locals: &mut Locals<'_>,
        placed: &mut [&mut Placed],
        path: &[usize],
    ) -> bool {
        let steps = path.iter().map(|&row| placed[row].instead.len()).max();
        for step in 0..steps.unwrap_or(0) {
            for &row in path {
                let placed = &mut *placed[row];
                let Some(&place) = placed.instead.get(step).filter(|_| step >= placed.used) else {
                    continue;
                };
                let before = locals.goals.insert(placed.index, place);
                if self.stands(owner, locals) {
                    placed.used = step + 1;
                    return true;
                }
                locals.back_to(placed.index, before);
            }
        }
        false
    }
}

/// A tick's own check of everything, `resolve`, run again with places other
/// games gave taken back while it fails. `local` is left as it stood.
/// Returns the objects that were moved, each with its new place. The first
/// error is the tick's when nothing helps.
pub(crate) fn resolve_settled<T, E>(
    local: &mut [Transform],
    placed: impl FnOnce() -> Vec<Placed>,
    below: impl FnOnce() -> Rc<Below>,
    mut resolve: impl FnMut(&[Transform]) -> Result<T, E>,
) -> Result<(T, Vec<(usize, Place)>), E> {
    let error = match resolve(local) {
        Ok(resolved) => return Ok((resolved, Vec::new())),
        Err(error) => error,
    };
    let mut placed = placed();
    if placed.is_empty() {
        return Err(error);
    }
    let below = below();
    let mut locals = Locals::new(local);
    let mut all: Vec<&mut Placed> = placed.iter_mut().collect();
    below.settle(&below.all(), &mut locals, &mut all);
    let goals = locals.goals;
    for (index, goal) in goals {
        put(&mut local[index], goal);
    }
    loop {
        if let Ok(resolved) = resolve(local) {
            let held = placed.iter().filter(|placed| placed.used > 0);
            let held = held.map(|placed| (placed.index, place(&local[placed.index])));
            return Ok((resolved, held.collect()));
        }
        // The tick checks more than is known here: everything goes back.
        let mut moved = false;
        for placed in &mut placed {
            if let Some(&next) = placed.instead.get(placed.used) {
                put(&mut local[placed.index], next);
                placed.used += 1;
                moved = true;
            }
        }
        if !moved {
            return Err(error);
        }
    }
}

/// Puts `all` back to where they were going.
fn back(locals: &mut Locals<'_>, all: &[&mut Placed], goals: &[Option<Place>]) {
    for (placed, goal) in all.iter().zip(goals) {
        locals.back_to(placed.index, *goal);
    }
}

/// Moves the objects of `path` that are least far along to their next place.
/// `false` when none has one left.
fn move_all(locals: &mut Locals<'_>, placed: &mut [&mut Placed], path: &[usize]) -> bool {
    let left = |placed: &Placed| placed.used < placed.instead.len();
    let Some(least) = path
        .iter()
        .filter(|&&row| left(placed[row]))
        .map(|&row| placed[row].used)
        .min()
    else {
        return false;
    };
    for &row in path {
        let placed = &mut *placed[row];
        if placed.used == least && left(placed) {
            locals.put(placed.index, placed.instead[least]);
            placed.used += 1;
        }
    }
    true
}

/// An object, its parents and everything below it, as this tick has them:
/// for a step that may run many times over.
pub(crate) struct Reach {
    below: Rc<Below>,
    owner: usize,
    scale: [f32; 3],
    parent: Option<Pose>,
    /// What can fail to stand: its index, its place seen from the object,
    /// and its own transform.
    parts: Vec<(usize, Pose, Transform)>,
}

impl Reach {
    pub(crate) fn new(below: Rc<Below>, local: &[Transform], owner: usize) -> Self {
        let parents = &below.hierarchy.parents;
        let mut parent = None;
        let mut above = parents[owner];
        while let Some(index) = above {
            let here = pose(&local[index]);
            parent = Some(parent.map_or(here, |lower| on(here, lower)));
            above = parents[index];
        }
        let mut parts = Vec::new();
        let mut seen: HashMap<usize, Pose> = HashMap::new();
        below.walk(owner, |index| {
            let seen_at = if index == owner {
                (DMat4::IDENTITY, DQuat::IDENTITY)
            } else {
                let above = parents[index].expect("below the object");
                on(seen[&above], pose(&local[index]))
            };
            if below.first[index].is_some() {
                seen.insert(index, seen_at);
            }
            if below.parts.contains_key(&index) {
                parts.push((index, seen_at, local[index].clone()));
            }
        });
        Self {
            owner,
            scale: local[owner].scale,
            parent,
            parts,
            below,
        }
    }

    pub(crate) fn check_place(&self, (translation, rotation): Place) -> Result<(), String> {
        let object = Transform {
            translation,
            rotation,
            scale: self.scale,
        };
        object.validate().map_err(|error| error.to_string())?;
        let here = pose(&object);
        let here = self.parent.map_or(here, |parent| on(parent, here));
        for (index, seen, local) in &self.parts {
            let local = if *index == self.owner { &object } else { local };
            self.below.check(*index, local, on(here, *seen))?;
        }
        Ok(())
    }
}

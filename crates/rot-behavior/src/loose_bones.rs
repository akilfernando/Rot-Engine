//! `Animator:set_loose`: bones that physics moves while the Animator keeps
//! playing the rest.
//!
//! Every bone with a Rigid Body at or below the object of the call has a
//! weight. At 1 physics alone has it, at 0 the clip does. In between a motor
//! pulls it to where the clip has it, harder as the weight falls. A bone
//! below a loose one stays with physics whatever its own weight, since what
//! it hangs from is there.
//!
//! In a tick the Animator still poses a loose bone: with its layers, a blend
//! from a pose, Timeline clips and IK. That pose is only what the bone is
//! pulled to. The bone itself keeps its place against its parent until
//! physics moves it, so scripts and the bones below it see it where it is
//! drawn. Bones without a body play on from their loose parent.
//!
//! A bone given back keeps the difference it has from that pose and loses it
//! over [`RETURN_SECONDS`], as `play_from_pose` does. The difference goes on
//! after IK, which so never sees a bone on its way.
use std::collections::HashMap;
use std::sync::Arc;

use glam::{DQuat, DVec3};
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::{RigidBodyType, Transform};

use super::animator::RuntimeAnimatorState;
use super::component_runtime::ComponentWorld;
use super::lua_component::CallbackWrites;
use super::physics::loose::{Character, LooseFrames, LoosePose};
use super::physics::{BodyVelocity, PhysicsState};
use super::same_transform;
use super::two_bone_ik::{rotation_of, with_rotation};

/// How long a bone takes back into the clip once it is given back.
pub(super) const RETURN_SECONDS: f64 = 0.25;
/// How fast a bone swings back to the clip without a Strength, in swings per
/// second at weight 0.
pub(super) const DEFAULT_STRENGTH: f64 = 5.0;
pub(super) const MAX_STRENGTH: f64 = 60.0;

/// What scripts ask for, applied in call order at the tick's commit.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ask {
    Set(Request),
    /// Put the loose bones at or below an object back as a save had them.
    Restore(usize, Vec<Restored>),
}

/// A script's `set_loose`.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Request {
    /// The Animator's component.
    pub(super) animator: String,
    pub(super) object: usize,
    pub(super) weight: f64,
    /// Go to the weight over this long.
    pub(super) seconds: f64,
    /// Kept as it is when left out.
    pub(super) strength: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fade {
    pub(super) to: f64,
    pub(super) left: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct LooseBone {
    pub(super) object: usize,
    pub(super) animator: String,
    pub(super) weight: f64,
    pub(super) fade: Option<Fade>,
    pub(super) strength: f64,
    /// The pose for channels no clip keys.
    rest: Transform,
    /// Where the clip has the bone this tick, with IK once that has solved.
    clip: Transform,
    /// How far from that pose the bone was drawn a tick ago.
    apart: Option<Apart>,
    /// How fast that changed in the last two ticks, the later one first.
    rates: [Option<Rate>; 2],
    /// Put here this tick by a restore, at this velocity and spin.
    placed: Option<(Transform, BodyVelocity)>,
}

impl LooseBone {
    /// Where the bone is drawn while physics has yet to move it.
    fn held<'a>(&'a self, drawn: &'a [Transform]) -> &'a Transform {
        self.placed
            .as_ref()
            .map_or(&drawn[self.object], |(pose, _)| pose)
    }
}

/// A loose bone as a save had it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Restored {
    pub(super) object: usize,
    pub(super) animator: String,
    pub(super) weight: f64,
    pub(super) strength: f64,
    pub(super) fade: Option<Fade>,
    pub(super) position: [f32; 3],
    pub(super) rotation: [f32; 3],
    pub(super) velocity: BodyVelocity,
}

/// What one pose has over another, in the parent's space.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Apart {
    turn: DQuat,
    shift: DVec3,
}

impl Apart {
    fn of(pose: &Transform, over: &Transform) -> Self {
        let turn = (rotation_of(pose) * rotation_of(over).inverse()).normalize();
        Self {
            turn: if turn.w < 0.0 { -turn } else { turn },
            shift: vector(pose.translation) - vector(over.translation),
        }
    }
}

/// How an [`Apart`] changes, a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rate {
    spin: DVec3,
    drift: DVec3,
}

impl Rate {
    fn of(now: &Apart, before: &Apart, seconds: f64) -> Option<Self> {
        let turned = now.turn * before.turn.inverse();
        let turned = if turned.w < 0.0 { -turned } else { turned };
        (seconds > 0.0).then(|| Self {
            spin: turned.to_scaled_axis() / seconds,
            drift: (now.shift - before.shift) / seconds,
        })
    }

    /// The slower of two ticks: a clip cut to another place looks like one
    /// very fast tick, which no bone made.
    fn slower([now, before]: [Option<Self>; 2]) -> Self {
        let less = |a: DVec3, b: DVec3| {
            if b.length_squared() < a.length_squared() {
                b
            } else {
                a
            }
        };
        match (now, before) {
            (Some(now), Some(before)) => Self {
                spin: less(now.spin, before.spin),
                drift: less(now.drift, before.drift),
            },
            (now, _) => now.unwrap_or_default(),
        }
    }
}

/// A bone given back, on its way into the clip.
#[derive(Clone, Debug, PartialEq)]
struct Returning {
    object: usize,
    animator: String,
    rest: Transform,
    /// Where the clip has the bone, with IK once that has solved.
    clip: Transform,
    /// What the bone had over the clip when it was given back, and how that
    /// was changing. Without one it is measured after IK.
    from: Option<Apart>,
    rate: Rate,
    elapsed: f64,
}

impl Returning {
    /// How far the clip has taken over, from 0 to 1, slow at both ends.
    fn taken(&self) -> f64 {
        let at = (self.elapsed / RETURN_SECONDS).clamp(0.0, 1.0);
        at * at * (3.0 - 2.0 * at)
    }

    /// Lay what is left of the difference over the clip's pose. It starts
    /// with the bone's own speed and ends with the clip's.
    fn lay(&self, from: &Apart, transform: &mut Transform) {
        let at = self.elapsed / RETURN_SECONDS;
        let left = 1.0 - self.taken();
        let gone = RETURN_SECONDS * at * (1.0 - at) * (1.0 - at);
        let turn =
            DQuat::from_scaled_axis(self.rate.spin * gone) * DQuat::IDENTITY.slerp(from.turn, left);
        let shift = from.shift * left + self.rate.drift * gone;
        let mut next = with_rotation(transform, turn * rotation_of(transform));
        next.translation = (vector(transform.translation) + shift)
            .to_array()
            .map(|value| value as f32);
        *transform = next;
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct LooseBones {
    /// In hierarchy order.
    bones: Vec<LooseBone>,
    returning: Vec<Returning>,
    /// How long the last tick was that the clips moved in.
    step: f64,
    /// The population changed: a bone may hang from a loose one now.
    joined: bool,
}

fn vector(value: [f32; 3]) -> DVec3 {
    DVec3::from_array(value.map(f64::from))
}

/// Whether a clip posed twice in a tick has a bone somewhere else.
fn cut(now: &Transform, before: &Transform) -> bool {
    let apart = Apart::of(now, before);
    apart.turn.to_scaled_axis().length() > 1e-3 || apart.shift.length() > 1e-3
}

/// The body type of an object physics can take: it has a Rigid Body that is
/// not Static.
pub(super) fn movable(scene: &ComponentScene, object: usize) -> bool {
    scene.objects[object].components.iter().any(|part| {
        part.enabled
            && matches!(&part.kind, Component::RigidBody { body_type, .. }
                if *body_type != RigidBodyType::Static)
    })
}

/// The objects at or below `object` that can be loose.
pub(super) fn bones_at(
    scene: &ComponentScene,
    parents: &[Option<usize>],
    object: usize,
) -> Vec<usize> {
    let up = |index: usize| std::iter::successors(Some(index), |&row| parents[row]);
    (0..scene.objects.len())
        .filter(|&index| movable(scene, index))
        .filter(|&index| up(index).any(|row| row == object))
        .filter(|&index| up(index).all(|row| scene.objects[row].enabled))
        .collect()
}

/// The nearest object with a body or a Character Controller from a
/// character's Animator up, and whether it is surely the character's own. A
/// body further up may as well be a lift the character stands on.
fn holder(
    scene: &ComponentScene,
    parents: &[Option<usize>],
    animator: usize,
) -> Option<(usize, bool)> {
    let controls = |row: usize| {
        scene.objects[row]
            .components
            .iter()
            .any(|part| part.enabled && matches!(part.kind, Component::CharacterController { .. }))
    };
    std::iter::successors(Some(animator), |&row| parents[row])
        .find(|&row| movable(scene, row) || controls(row))
        .map(|row| (row, row == animator || controls(row)))
}

impl LooseBones {
    pub(super) fn is_empty(&self) -> bool {
        self.bones.is_empty() && self.returning.is_empty()
    }

    pub(super) fn holds(&self, object: usize) -> bool {
        self.bones.iter().any(|bone| bone.object == object)
    }

    /// How loose `object` is now, 0 for a bone the clip has.
    pub(super) fn weight(&self, object: usize) -> f64 {
        self.bones
            .iter()
            .find(|bone| bone.object == object)
            .map_or(0.0, |bone| bone.weight)
    }

    pub(super) fn bones(&self) -> &[LooseBone] {
        &self.bones
    }

    /// Step the fades and the ways back.
    pub(super) fn advance(&mut self, dt: f64) {
        for bone in &mut self.bones {
            if let Some(fade) = &mut bone.fade {
                if fade.left <= dt + 1e-9 {
                    bone.weight = fade.to;
                    bone.fade = None;
                } else {
                    bone.weight += (fade.to - bone.weight) * dt / fade.left;
                    fade.left -= dt;
                }
            }
        }
        for bone in &mut self.returning {
            bone.elapsed += dt;
        }
    }

    /// Before clips pose: put the bones where they are without one, so no
    /// channel stays as physics left it.
    /// With `animator`, only its bones.
    pub(super) fn before_sample(&self, animator: Option<&str>, transforms: &mut [Transform]) {
        let of = |id: &str| animator.is_none_or(|animator| animator == id);
        for bone in self.bones.iter().filter(|bone| of(&bone.animator)) {
            transforms[bone.object].clone_from(&bone.rest);
        }
        for bone in self.returning.iter().filter(|bone| of(&bone.animator)) {
            transforms[bone.object].clone_from(&bone.rest);
        }
    }

    /// After every clip has posed, in a tick `dt` long: note where they have
    /// the bones and put those back where they were drawn. With `animator`,
    /// its clips were posed again in the same tick, and only its bones.
    pub(super) fn after_sample(
        &mut self,
        animator: Option<&str>,
        drawn: &[Transform],
        transforms: &mut [Transform],
        dt: f64,
    ) {
        if animator.is_none() {
            self.returning
                .retain(|bone| bone.elapsed < RETURN_SECONDS - 1e-9);
        }
        let of = |id: &str| animator.is_none_or(|animator| animator == id);
        for bone in self.bones.iter_mut().filter(|bone| of(&bone.animator)) {
            let clip = &transforms[bone.object];
            if animator.is_none() {
                let apart = Apart::of(&drawn[bone.object], &bone.clip);
                let rate = bone
                    .apart
                    .and_then(|before| Rate::of(&apart, &before, self.step));
                bone.apart = Some(apart);
                bone.rates = [rate, bone.rates[0]];
            } else if cut(clip, &bone.clip) {
                bone.apart = None;
                bone.rates = [None; 2];
            }
            bone.clip.clone_from(clip);
            transforms[bone.object].clone_from(&drawn[bone.object]);
        }
        for bone in self.returning.iter_mut().filter(|bone| of(&bone.animator)) {
            bone.clip.clone_from(&transforms[bone.object]);
            transforms[bone.object].clone_from(&drawn[bone.object]);
        }
        if animator.is_none() {
            self.step = dt;
        }
    }

    /// After `play_from_pose` put an Animator's bones where its blend starts:
    /// measure every difference from there, and draw them where they were.
    pub(super) fn started_from_pose(
        &mut self,
        animator: &str,
        scene: &ComponentScene,
        drawn: &[Transform],
        transforms: &mut [Transform],
    ) {
        for bone in self
            .bones
            .iter_mut()
            .filter(|bone| bone.animator == animator)
        {
            bone.apart = None;
            bone.rates = [None; 2];
            bone.rest.clone_from(&scene.objects[bone.object].transform);
            bone.clip = std::mem::replace(&mut transforms[bone.object], drawn[bone.object].clone());
        }
        for bone in &mut self.returning {
            if bone.animator == animator {
                bone.from = None;
                bone.rate = Rate::default();
                bone.elapsed = 0.0;
                bone.rest.clone_from(&scene.objects[bone.object].transform);
                bone.clip =
                    std::mem::replace(&mut transforms[bone.object], drawn[bone.object].clone());
            }
        }
    }

    /// Set the weight of each bone at or below the object of `request`.
    /// `local` has this tick's poses, `rest_of` where a bone has the channels
    /// no clip keys. Bones that `refused` names are left to whoever has them.
    pub(super) fn request(
        &mut self,
        request: &Request,
        (scene, parents): (&ComponentScene, &[Option<usize>]),
        drawn: &[Transform],
        local: &mut [Transform],
        rest_of: impl Fn(usize) -> Transform,
        refused: impl Fn(usize) -> bool,
    ) {
        for object in bones_at(scene, parents, request.object) {
            if refused(object) {
                continue;
            }
            let row = self.bones.iter().position(|bone| bone.object == object);
            if row.is_none() && request.weight <= 0.0 {
                continue;
            }
            let row = row.unwrap_or_else(|| {
                let back = self.returning.iter().position(|bone| bone.object == object);
                let (rest, clip) = match back {
                    Some(back) => {
                        let back = self.returning.remove(back);
                        (back.rest, back.clip)
                    }
                    None => (rest_of(object), local[object].clone()),
                };
                local[object].clone_from(&drawn[object]);
                self.bones.push(LooseBone {
                    object,
                    animator: request.animator.clone(),
                    weight: 0.0,
                    fade: None,
                    strength: DEFAULT_STRENGTH,
                    rest,
                    clip,
                    apart: None,
                    rates: [None; 2],
                    placed: None,
                });
                self.bones.len() - 1
            });
            let bone = &mut self.bones[row];
            if let Some(strength) = request.strength {
                bone.strength = strength;
            }
            if request.seconds > 0.0 {
                bone.fade = Some(Fade {
                    to: request.weight,
                    left: request.seconds,
                });
            } else {
                bone.weight = request.weight;
                bone.fade = None;
            }
        }
    }

    /// Put the bones at or below `root` back as a save had them. Any other
    /// loose bone there goes back to its clip. `request` has let `bones` go.
    fn restore(&mut self, root: usize, bones: &[Restored], parents: &[Option<usize>]) {
        for bone in &mut self.bones {
            let mut up = std::iter::successors(Some(bone.object), |&row| parents[row]);
            if !up.any(|row| row == root) {
                continue;
            }
            let Some(saved) = bones.iter().find(|saved| saved.object == bone.object) else {
                bone.weight = 0.0;
                bone.fade = None;
                continue;
            };
            bone.weight = saved.weight;
            bone.strength = saved.strength;
            bone.fade = saved.fade;
            bone.apart = None;
            bone.rates = [None; 2];
            let pose = Transform {
                translation: saved.position,
                rotation: saved.rotation,
                scale: bone.clip.scale,
            };
            bone.placed = Some((pose, saved.velocity));
        }
    }

    /// Give back every bone of an Animator, or all of the bones `gone` names.
    pub(super) fn end(&mut self, gone: impl Fn(&str, usize) -> bool) {
        for bone in &mut self.bones {
            if gone(&bone.animator, bone.object) {
                bone.weight = 0.0;
                bone.fade = None;
            }
        }
    }

    /// Give back the bones whose weight came to 0, except below a bone that
    /// stays. `local` has them where they are drawn. They start back in this
    /// tick, `dt` long, or in the next one when it is 0.
    pub(super) fn settle(&mut self, hierarchy: &ObjectHierarchy, local: &[Transform], dt: f64) {
        if self.bones.is_empty() {
            return;
        }
        let mut place = vec![usize::MAX; hierarchy.order.len()];
        for (at, &index) in hierarchy.order.iter().enumerate() {
            place[index] = at;
        }
        self.bones.sort_by_key(|bone| place[bone.object]);
        let mut stays: HashMap<usize, bool> = HashMap::new();
        for bone in &self.bones {
            let held = std::iter::successors(hierarchy.parents[bone.object], |&row| {
                hierarchy.parents[row]
            })
            .any(|row| stays.get(&row) == Some(&true));
            stays.insert(
                bone.object,
                held || bone.weight > 0.0 || bone.fade.is_some(),
            );
        }
        let (returning, step) = (&mut self.returning, self.step);
        self.bones.retain(|bone| {
            if stays[&bone.object] {
                return true;
            }
            // Between ticks the pose drawn last is newer than `apart`.
            let (from, rates) = if dt > 0.0 {
                (bone.apart, bone.rates)
            } else {
                let now = Apart::of(&local[bone.object], &bone.clip);
                let rate = bone.apart.and_then(|before| Rate::of(&now, &before, step));
                (None, [rate, bone.rates[0]])
            };
            returning.push(Returning {
                object: bone.object,
                animator: bone.animator.clone(),
                rest: bone.rest.clone(),
                clip: bone.clip.clone(),
                from,
                rate: Rate::slower(rates),
                elapsed: dt,
            });
            false
        });
    }

    /// Before IK solves: show it the bones where the clip has them, or where
    /// a script put one no clip keys.
    pub(super) fn before_ik(&mut self, drawn: &[Transform], transforms: &mut [Transform]) {
        let loose = self
            .bones
            .iter_mut()
            .map(|bone| (bone.object, &mut bone.clip, &mut bone.rest));
        let returning = self
            .returning
            .iter_mut()
            .map(|bone| (bone.object, &mut bone.clip, &mut bone.rest));
        for (object, clip, rest) in loose.chain(returning) {
            let transform = &mut transforms[object];
            if same_transform(transform, &drawn[object]) {
                transform.clone_from(clip);
            } else {
                clip.clone_from(transform);
                rest.clone_from(transform);
            }
        }
    }

    /// After IK: its pose is what the bones are pulled to, and they are drawn
    /// where they were. Those on their way back have what is left of the
    /// difference over it.
    pub(super) fn after_ik(&mut self, drawn: &[Transform], transforms: &mut [Transform]) {
        for bone in &mut self.bones {
            let clip = std::mem::replace(&mut transforms[bone.object], bone.held(drawn).clone());
            transforms[bone.object].scale = clip.scale;
            bone.clip = clip;
        }
        for bone in &mut self.returning {
            let transform = &mut transforms[bone.object];
            bone.clip.clone_from(transform);
            let from = *bone
                .from
                .get_or_insert_with(|| Apart::of(&drawn[bone.object], &bone.clip));
            bone.lay(&from, transform);
        }
    }

    /// Draw the bones a restore put back where it put them, whatever IK made
    /// of them.
    fn keep_placed(&self, transforms: &mut [Transform]) {
        for bone in &self.bones {
            if let Some((pose, _)) = &bone.placed {
                transforms[bone.object].clone_from(pose);
            }
        }
    }

    /// Let go of bones that hang from a loose one by their Joint and are not
    /// loose: switched on again, or new. They are as loose as what they hang
    /// from.
    fn join(
        &mut self,
        (scene, parents): (&ComponentScene, &[Option<usize>]),
        drawn: &[Transform],
        local: &mut [Transform],
        rest_of: impl Fn(&str, usize) -> Transform,
        refused: impl Fn(usize) -> bool,
    ) {
        if !std::mem::take(&mut self.joined) {
            return;
        }
        for object in 0..scene.objects.len() {
            let connected =
                scene.objects[object]
                    .components
                    .iter()
                    .find_map(|part| match &part.kind {
                        Component::Joint { connected_body, .. } if part.enabled => {
                            connected_body.as_deref()
                        }
                        _ => None,
                    });
            let Some(connected) = connected.filter(|_| !self.holds(object)) else {
                continue;
            };
            let above = std::iter::successors(parents[object], |&row| parents[row])
                .find(|&row| scene.objects[row].id == connected);
            let from = self.bones.iter().find(|bone| Some(bone.object) == above);
            let Some(from) = from.cloned() else {
                continue;
            };
            let before = self.bones.len();
            self.request(
                &Request {
                    animator: from.animator.clone(),
                    object,
                    weight: 1.0,
                    seconds: 0.0,
                    strength: Some(from.strength),
                },
                (scene, parents),
                drawn,
                local,
                |object| rest_of(&from.animator, object),
                &refused,
            );
            for bone in &mut self.bones[before..] {
                bone.weight = from.weight;
                bone.fade = from.fade;
            }
        }
    }

    /// Follow a changed population. Bones of an Animator that is gone or off
    /// are nobody's: they stay as they are.
    pub(super) fn remap(
        &mut self,
        remap: Option<&[Option<usize>]>,
        (scene, hierarchy): (&ComponentScene, &ObjectHierarchy),
        runs: impl Fn(&str) -> bool,
    ) {
        self.joined = true;
        let there = |object: usize| hierarchy.effectively_enabled[object] && movable(scene, object);
        let next = |object: usize| {
            match remap {
                Some(remap) => remap.get(object).copied().flatten(),
                None => Some(object),
            }
            .filter(|&object| there(object))
        };
        self.bones.retain_mut(|bone| {
            let object = next(bone.object).filter(|_| runs(&bone.animator));
            bone.object = object.unwrap_or(bone.object);
            object.is_some()
        });
        self.returning.retain_mut(|bone| {
            let object = next(bone.object).filter(|_| runs(&bone.animator));
            bone.object = object.unwrap_or(bone.object);
            object.is_some()
        });
    }

    /// What physics needs of each bone.
    pub(super) fn poses(
        &self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        owner_of: impl Fn(&str) -> Option<usize>,
    ) -> Vec<LoosePose<'_>> {
        let mut characters: HashMap<&str, Character> = HashMap::new();
        self.bones
            .iter()
            .map(|bone| LoosePose {
                owner: bone.object,
                clip: &bone.clip,
                placed: bone.placed.as_ref().map(|(_, velocity)| *velocity),
                pull: bone.strength * (1.0 - bone.weight).clamp(0.0, 1.0),
                character: *characters.entry(&bone.animator).or_insert_with(|| {
                    owner_of(&bone.animator).map_or((bone.object, None), |animator| {
                        (animator, holder(scene, &hierarchy.parents, animator))
                    })
                }),
            })
            .collect()
    }
}

impl ComponentWorld {
    /// This tick's loose bones to work on, or none.
    pub(super) fn staged_loose(&self) -> Option<LooseBones> {
        (!self.loose.is_empty()).then(|| {
            let mut loose = (*self.loose).clone();
            for bone in &mut loose.bones {
                bone.placed = None;
            }
            loose
        })
    }

    /// Bones the scripts' `on_start` let go. Returns the poses when a restore
    /// put some elsewhere.
    pub(super) fn start_loose(&mut self, writes: &CallbackWrites) -> Option<Vec<Transform>> {
        if writes.loose.is_empty() {
            return None;
        }
        let mut loose = LooseBones::default();
        let mut local = self.local_transforms.as_ref().clone();
        self.request_loose(&mut loose, writes, &mut local, &[], &|_| false);
        loose.settle(&self.hierarchy, &local, 0.0);
        loose.after_ik(&self.local_transforms, &mut local);
        self.loose = Arc::new(loose);
        let restores = |ask: &Ask| matches!(ask, Ask::Restore(..));
        writes.loose.iter().any(restores).then_some(local)
    }

    /// After the first IK: bones a restore in `on_start` put back stay there.
    pub(super) fn keep_placed_loose(&self, local: &mut [Transform]) {
        self.loose.keep_placed(local);
    }

    /// Where a bone has the channels no clip keys: where the blend from a
    /// pose puts them, or where they were before IK turned the bone.
    fn loose_rest(
        &self,
        states: &[RuntimeAnimatorState],
        animator: &str,
        object: usize,
    ) -> Transform {
        let row = self
            .animations
            .iter()
            .position(|row| row.component_id == animator);
        row.and_then(|row| states.get(row)?.from_pose.as_ref()?.rest(object).cloned())
            .unwrap_or_else(|| {
                self.two_bone_ik
                    .unsolved(object, &self.local_transforms[object])
            })
    }

    /// What `set_loose` and restores ask for, in call order.
    fn request_loose(
        &self,
        loose: &mut LooseBones,
        writes: &CallbackWrites,
        local: &mut [Transform],
        states: &[RuntimeAnimatorState],
        refused: &dyn Fn(usize) -> bool,
    ) {
        let parents = &self.hierarchy.parents;
        let mut let_go = |loose: &mut LooseBones, request: &Request| {
            loose.request(
                request,
                (&self.scene, parents),
                &self.local_transforms,
                local,
                |object| self.loose_rest(states, &request.animator, object),
                refused,
            );
        };
        for ask in &writes.loose {
            match ask {
                Ask::Set(request) => let_go(loose, request),
                Ask::Restore(root, bones) => {
                    for bone in bones.iter().filter(|bone| !refused(bone.object)) {
                        let request = Request {
                            animator: bone.animator.clone(),
                            object: bone.object,
                            weight: 1.0,
                            seconds: 0.0,
                            strength: None,
                        };
                        let_go(loose, &request);
                    }
                    loose.restore(*root, bones, parents);
                }
            }
        }
    }

    /// Apply this tick's requests and give back what is due, then show IK the
    /// clip's poses. `net` is the session, while there is one: a bone it
    /// moves for another game is not let loose.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn stage_loose(
        &self,
        staged: &mut Option<LooseBones>,
        writes: Option<&CallbackWrites>,
        states: &[RuntimeAnimatorState],
        follows: &dyn Fn(usize) -> bool,
        net: Option<&crate::net::NetState>,
        local: &mut Option<Vec<Transform>>,
        dt: f64,
        warnings: &mut Vec<String>,
    ) {
        let asks = writes.is_some_and(|writes| !writes.loose.is_empty());
        if staged.is_none() && !asks {
            return;
        }
        let loose = staged.get_or_insert_with(LooseBones::default);
        let local = local.get_or_insert_with(|| self.local_transforms.as_ref().clone());
        let row = |id: &str| {
            self.animations
                .iter()
                .position(|row| row.component_id == id)
        };
        let elsewhere =
            |object: usize| net.is_some_and(|net| !net.is_owner(&self.scene.objects[object].id));
        loose.join(
            (&self.scene, &self.hierarchy.parents),
            &self.local_transforms,
            local,
            |animator, object| self.loose_rest(states, animator, object),
            elsewhere,
        );
        if let Some(writes) = writes.filter(|_| asks) {
            for ask in &writes.loose {
                let Ask::Set(request) = ask else {
                    continue;
                };
                let Some(row) = row(&request.animator) else {
                    continue;
                };
                if follows(row) {
                    warnings.push(format!(
                        "{}: set_loose is ignored while another game controls it with \
                         Sync Animator; check host.net.is_owner first",
                        self.animations[row].object_id
                    ));
                    continue;
                }
                let bones = bones_at(&self.scene, &self.hierarchy.parents, request.object);
                if let Some(bone) = bones.into_iter().find(|&bone| elsewhere(bone)) {
                    warnings.push(format!(
                        "{}: set_loose leaves it alone while another game controls it; \
                         check host.net.is_owner first",
                        self.scene.objects[bone].id
                    ));
                }
            }
            self.request_loose(loose, writes, local, states, &elsewhere);
        }
        loose.end(|animator, object| elsewhere(object) || row(animator).is_some_and(follows));
        loose.settle(&self.hierarchy, local, dt);
        loose.before_ik(&self.local_transforms, local);
    }

    /// Forget loose bones whose Animator or body a live edit took.
    pub(super) fn prune_loose(&mut self) {
        if self.loose.is_empty() {
            return;
        }
        let animations = Arc::clone(&self.animations);
        Arc::make_mut(&mut self.loose).remap(None, (&self.scene, &self.hierarchy), |id| {
            animations.iter().any(|row| row.component_id == id)
        });
    }

    /// Hand physics the loose bones as the tick committed them. `dt` is how
    /// far the clips went since the last call, 0 when they stand.
    pub(super) fn sync_loose(&self, physics: &mut PhysicsState, dt: f64) {
        if self.loose.is_empty() && !physics.has_loose() {
            return;
        }
        let animator = |id: &str| {
            let row = self.animations.iter().find(|row| row.component_id == id)?;
            self.object_indices.get(&row.object_id).copied()
        };
        let poses = self.loose.poses(&self.scene, &self.hierarchy, animator);
        physics.sync_loose(
            &poses,
            &LooseFrames {
                hierarchy: &self.hierarchy,
                local: &self.local_transforms,
                matrices: &self.world_matrices,
                rotations: &self.world_rotations,
            },
            dt,
        );
    }
}

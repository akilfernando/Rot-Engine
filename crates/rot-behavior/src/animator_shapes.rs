//! Blend shape weights an Animator plays: the weight tracks of its clips,
//! blended by blend tree, cross-fade and layer as its poses are.
//!
//! An Animator drives a shape of a Mesh Renderer when any clip it may play
//! has a track for it, as it drives an object any clip poses. While a clip
//! without that track plays, the renderer's own weight in the scene stands
//! in, so a cross-fade between the two goes to and from that weight.
use super::*;
use rot_scene::component_scene::{Component, ComponentScene, Geometry};
use rot_scene::{RuntimeVisualOverrides, ShapeWeights};

use crate::component_runtime::ComponentWorld;

/// One shape of one Mesh Renderer.
#[derive(Clone, Debug)]
struct Slot {
    /// The renderer's object; none once it is destroyed.
    object: Option<usize>,
    component: String,
    name: String,
}

/// The slots one clip has tracks for.
#[derive(Clone, Debug)]
struct ClipSlots {
    clip: Arc<Clip>,
    /// Slot, the node's place in the clip's shapes and the name's in those.
    tracks: Vec<(usize, usize, usize)>,
}

impl ClipSlots {
    /// Each slot this clip keys, with its weight at clip seconds `time`.
    fn sample(&self, time: f32) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.tracks.iter().map(move |&(slot, node, name)| {
            let weight = self.clip.shapes()[node].sample(name, time);
            (slot, f64::from(weight))
        })
    }
}

/// The shapes one Animator drives; most Animators have none.
#[derive(Clone, Debug, Default)]
pub(crate) struct ResolvedShapes {
    slots: Vec<Slot>,
    clips: Vec<ClipSlots>,
    /// For each layer, the slots inside its mask.
    layers: Vec<Vec<bool>>,
}

/// What [`ResolvedShapes::resolve`] reads of the scene.
pub(crate) struct ShapeScene<'a> {
    pub scene: &'a ComponentScene,
    pub indices: &'a HashMap<String, usize>,
    pub parents: &'a [Option<usize>],
    pub meshes: &'a BTreeMap<String, Arc<rot_assets::Mesh>>,
}

impl ShapeScene<'_> {
    /// The Mesh Renderers a clip's node names: the one on its object, and
    /// those on the child objects a mesh of several materials is placed as.
    /// Objects the Animator maps to other nodes are not among them.
    fn renderers<'a>(
        &'a self,
        binding: &'a rot_scene::AnimationBinding,
        node: &str,
    ) -> impl Iterator<Item = (usize, &'a str, &'a rot_assets::Mesh)> + 'a {
        let object = binding
            .targets
            .get(node)
            .and_then(|id| self.indices.get(id))
            .copied();
        let parts = object.into_iter().flat_map(move |parent| {
            self.parents
                .iter()
                .enumerate()
                .filter(move |(index, above)| {
                    **above == Some(parent)
                        && !binding
                            .targets
                            .values()
                            .any(|id| *id == self.scene.objects[*index].id)
                })
                .map(|(index, _)| index)
        });
        object.into_iter().chain(parts).flat_map(move |index| {
            self.scene.objects[index].components.iter().filter_map(
                move |component| match &component.kind {
                    Component::MeshRenderer {
                        geometry: Geometry::Imported { asset },
                        ..
                    } => Some((
                        index,
                        component.id.as_str(),
                        self.meshes.get(asset)?.as_ref(),
                    )),
                    _ => None,
                },
            )
        })
    }
}

impl ResolvedShapes {
    /// Find the renderers and names the weight tracks of an Animator's clips
    /// move. None when no clip has one that fits.
    pub fn resolve(
        animation: &ResolvedComponentAnimation,
        binding: &rot_scene::AnimationBinding,
        scene: &ShapeScene<'_>,
    ) -> Option<Box<Self>> {
        let mut clips: Vec<&Arc<Clip>> = Vec::new();
        animation.for_each_clip(|clip| {
            if !clip.shapes().is_empty() && !clips.iter().any(|held| Arc::ptr_eq(held, clip)) {
                clips.push(clip);
            }
        });
        let mut out = Self::default();
        for clip in clips {
            let mut tracks = Vec::new();
            for (node, shapes) in clip.shapes().iter().enumerate() {
                for (object, component, mesh) in scene.renderers(binding, &shapes.node) {
                    for (at, name) in shapes.names.iter().enumerate() {
                        if mesh.shape(name).is_some() {
                            tracks.push((out.slot(object, component, name), node, at));
                        }
                    }
                }
            }
            if !tracks.is_empty() {
                out.clips.push(ClipSlots {
                    clip: Arc::clone(clip),
                    tracks,
                });
            }
        }
        if out.slots.is_empty() {
            return None;
        }
        if let ResolvedAnimatorMode::StateMachine(machine) = &animation.mode {
            out.layers = machine
                .layers
                .iter()
                .map(|layer| {
                    out.slots
                        .iter()
                        .map(|slot| {
                            std::iter::successors(slot.object, |&node| scene.parents[node])
                                .any(|node| node == layer.mask_root)
                        })
                        .collect()
                })
                .collect();
        }
        Some(Box::new(out))
    }

    fn slot(&mut self, object: usize, component: &str, name: &str) -> usize {
        let known = self
            .slots
            .iter()
            .position(|slot| slot.component == component && slot.name == name);
        known.unwrap_or_else(|| {
            self.slots.push(Slot {
                object: Some(object),
                component: component.to_owned(),
                name: name.to_owned(),
            });
            self.slots.len() - 1
        })
    }

    /// Follow objects to their places after some came or went.
    pub fn remap(&mut self, remap: &[Option<usize>]) {
        for slot in &mut self.slots {
            slot.object = slot.object.and_then(|object| remap[object]);
        }
    }

    fn tracks(&self, clip: &Arc<Clip>) -> Option<&ClipSlots> {
        self.clips.iter().find(|held| Arc::ptr_eq(&held.clip, clip))
    }

    /// The scene's own weight of every slot.
    fn authored(&self, scene: &ComponentScene) -> Vec<f64> {
        self.slots
            .iter()
            .map(|slot| {
                slot.object
                    .and_then(|object| weights_of(scene, object, &slot.component))
                    .map_or(0.0, |weights| f64::from(weights.get(&slot.name)))
            })
            .collect()
    }

    /// Add `scale` parts of `clip` at `seconds`, the scene's weight where it
    /// has no track.
    fn add_clip(&self, clip: &Arc<Clip>, time: f32, scale: f64, authored: &[f64], out: &mut [f64]) {
        for (out, rest) in out.iter_mut().zip(authored) {
            *out += scale * rest;
        }
        for (slot, weight) in self.tracks(clip).into_iter().flat_map(|c| c.sample(time)) {
            out[slot] += scale * (weight - authored[slot]);
        }
    }

    fn add_state(
        &self,
        machine: &ResolvedStateMachine,
        state: &RuntimeAnimatorState,
        (index, phase): (usize, f64),
        scale: f64,
        authored: &[f64],
        out: &mut [f64],
    ) {
        let playing = &machine.states[index];
        let motion = playing.motion.weights(&state.params);
        let phase = if playing.looping {
            phase.fract()
        } else {
            phase.min(1.0)
        };
        let mut add = |clip: &ResolvedClip, weight: f64| {
            let time = clip.clip.local_time(phase * clip.duration, false);
            self.add_clip(&clip.clip, time, scale * weight, authored, out);
        };
        if !motion.many.is_empty() {
            for &(clip, weight) in &motion.many {
                add(clip, weight);
            }
            return;
        }
        let second = motion.second.map_or(0.0, |(_, weight)| weight);
        add(motion.first, 1.0 - second);
        if let Some((clip, weight)) = motion.second {
            add(clip, weight);
        }
    }

    /// Every slot's weight in a state machine: its states with their
    /// cross-fade, then its layers.
    fn state_machine(
        &self,
        machine: &ResolvedStateMachine,
        state: &RuntimeAnimatorState,
        authored: &[f64],
    ) -> Vec<f64> {
        let mut out = vec![0.0; self.slots.len()];
        let alpha = state.blend.map_or(1.0, |blend| blend.alpha());
        let current = (state.current_state, state.state_time);
        self.add_state(machine, state, current, alpha, authored, &mut out);
        if let Some(blend) = state.blend.filter(|_| alpha < 1.0) {
            let from = (blend.from_state, blend.from_phase);
            self.add_state(machine, state, from, 1.0 - alpha, authored, &mut out);
        }
        for (layer, inside) in machine.layers.iter().zip(&self.layers) {
            let weight = layer.weight(state);
            let Some(tracks) = self.tracks(&layer.clip).filter(|_| weight > 0.0) else {
                continue;
            };
            let time = layer.clip.local_time(state.layer_time, true);
            let reference = layer
                .additive_reference
                .map(|seconds| layer.clip.local_time(seconds, false));
            for (at, (slot, value)) in tracks.sample(time).enumerate() {
                if !inside[slot] {
                    continue;
                }
                out[slot] += weight
                    * match reference {
                        None => value - out[slot],
                        Some(reference) => {
                            let (_, node, name) = tracks.tracks[at];
                            value - f64::from(layer.clip.shapes()[node].sample(name, reference))
                        }
                    };
            }
        }
        out
    }

    /// The weights an Animator gives its shapes now, by renderer. `seconds`
    /// is a plain clip's time while it plays.
    pub fn play(
        &self,
        animation: &ResolvedComponentAnimation,
        state: &RuntimeAnimatorState,
        seconds: Option<f64>,
        scene: &ComponentScene,
        out: &mut ShapeSet,
    ) {
        let authored = self.authored(scene);
        let weights = match &animation.mode {
            ResolvedAnimatorMode::SingleClip { clip, looping, .. } => {
                let Some(seconds) = seconds else {
                    return;
                };
                let time = clip.local_time(seconds * state.playback_speed, *looping);
                let mut weights = vec![0.0; self.slots.len()];
                self.add_clip(clip, time, 1.0, &authored, &mut weights);
                // Shapes only a Timeline's clip moves are left to it.
                let tracks = self.tracks(clip).into_iter().flat_map(|c| &c.tracks);
                for &(slot, ..) in tracks {
                    self.put(slot, weights[slot], out);
                }
                return;
            }
            ResolvedAnimatorMode::StateMachine(machine) if state.started => {
                self.state_machine(machine, state, &authored)
            }
            ResolvedAnimatorMode::StateMachine(_) => return,
        };
        for (slot, weight) in weights.into_iter().enumerate() {
            self.put(slot, weight, out);
        }
    }

    /// The weights of a clip a Timeline plays over the Animator.
    pub fn play_timeline(&self, clip: &Arc<Clip>, seconds: f64, out: &mut ShapeSet) {
        let time = clip.local_time(seconds, true);
        for (slot, weight) in self.tracks(clip).into_iter().flat_map(|c| c.sample(time)) {
            self.put(slot, weight, out);
        }
    }

    fn put(&self, slot: usize, weight: f64, out: &mut ShapeSet) {
        let slot = &self.slots[slot];
        if let Some(object) = slot.object {
            let weight = weight.clamp(0.0, 1.0) as f32;
            out.set(object, &slot.component, &slot.name, weight);
        }
    }
}

/// The weights the scene gives a Mesh Renderer.
pub(crate) fn weights_of<'a>(
    scene: &'a ComponentScene,
    object: usize,
    component: &str,
) -> Option<&'a ShapeWeights> {
    let mut parts = scene.objects.get(object)?.components.iter();
    match &parts.find(|part| part.id == component)?.kind {
        Component::MeshRenderer { shapes, .. } => Some(shapes),
        _ => None,
    }
}

/// Give a renderer's weights in Play the ones an edit of the scene changed.
/// The others stay as the game set them.
pub(crate) fn follow_edit(held: &mut ShapeWeights, before: &ShapeWeights, after: &ShapeWeights) {
    for (name, _) in before.iter().chain(after.iter()) {
        if before.get(name) != after.get(name) {
            held.set(name, after.get(name));
        }
    }
}

impl ComponentWorld {
    /// This Play's overrides with the shapes Animators play now: their own
    /// clips, then the clips Timelines show over them. `seconds` holds the
    /// time of each plain clip that plays. None when no weight changed.
    pub(crate) fn play_shapes(
        &self,
        states: &[RuntimeAnimatorState],
        seconds: &[Option<f64>],
        timelines: &[crate::timeline::ClipShown],
    ) -> Option<RuntimeVisualOverrides> {
        let mut set = ShapeSet::default();
        for (index, animation) in self.animations.iter().enumerate() {
            if let Some(shapes) = &animation.shapes {
                shapes.play(
                    animation,
                    &states[index],
                    seconds[index],
                    &self.scene,
                    &mut set,
                );
            }
        }
        for shown in timelines {
            let animation = &self.animations[shown.animator];
            if let Some((shapes, pose)) = animation
                .shapes
                .as_ref()
                .zip(animation.timeline_clips.get(&shown.clip))
            {
                shapes.play_timeline(&pose.clip, shown.seconds, &mut set);
            }
        }
        self.with_shapes(&set)
    }

    /// This Play's overrides with `set` over them; none when nothing changed.
    pub(crate) fn with_shapes(&self, set: &ShapeSet) -> Option<RuntimeVisualOverrides> {
        if set.is_empty() {
            return None;
        }
        let mut shapes = self.visual_overrides.shapes.clone();
        set.write_over(&mut shapes, &self.scene);
        (shapes != self.visual_overrides.shapes).then(|| RuntimeVisualOverrides {
            shapes,
            ..self.visual_overrides.as_ref().clone()
        })
    }
}

impl ResolvedComponentAnimation {
    /// Every clip this Animator may play.
    fn for_each_clip<'a>(&'a self, mut visit: impl FnMut(&'a Arc<Clip>)) {
        match &self.mode {
            ResolvedAnimatorMode::SingleClip { clip, .. } => visit(clip),
            ResolvedAnimatorMode::StateMachine(machine) => {
                for state in &machine.states {
                    match &state.motion {
                        ResolvedMotion::Clip(clip) => visit(&clip.clip),
                        ResolvedMotion::Blend { children, .. } => {
                            children.iter().for_each(|child| visit(&child.clip.clip));
                        }
                        ResolvedMotion::Blend2d { clips, .. } => {
                            clips.iter().for_each(|clip| visit(&clip.clip));
                        }
                    }
                }
                machine.layers.iter().for_each(|layer| visit(&layer.clip));
            }
        }
        self.timeline_clips
            .values()
            .for_each(|pose| visit(&pose.clip));
    }
}

/// Weights set this tick, by Mesh Renderer component, with its object, and
/// shape. A later one replaces an earlier one, so scripts go last.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ShapeSet(BTreeMap<String, (usize, BTreeMap<String, f32>)>);

impl ShapeSet {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn set(&mut self, object: usize, component: &str, name: &str, weight: f32) {
        let (_, shapes) = match self.0.get_mut(component) {
            Some(shapes) => shapes,
            None => self
                .0
                .entry(component.to_owned())
                .or_insert_with(|| (object, BTreeMap::new())),
        };
        match shapes.get_mut(name) {
            Some(kept) => *kept = weight,
            None => {
                shapes.insert(name.to_owned(), weight);
            }
        }
    }

    /// Put these weights over `now`: the weights of every renderer whose
    /// own differ from the scene's.
    pub fn write_over(
        &self,
        now: &mut BTreeMap<String, Arc<ShapeWeights>>,
        scene: &ComponentScene,
    ) {
        for (component, (object, shapes)) in &self.0 {
            let Some(scene) = weights_of(scene, *object, component) else {
                continue;
            };
            let mut weights = now
                .get(component)
                .map_or_else(|| scene.clone(), |held| held.as_ref().clone());
            for (name, weight) in shapes {
                weights.set(name, *weight);
            }
            if weights == *scene {
                now.remove(component);
            } else if now.get(component).is_none_or(|held| **held != weights) {
                now.insert(component.clone(), Arc::new(weights));
            }
        }
    }
}

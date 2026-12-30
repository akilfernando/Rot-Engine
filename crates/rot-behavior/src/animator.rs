//! Runtime animation state machine evaluation, cross-fade blending, and live inspection.

use super::animator_from_pose::FromPose;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use rot_scene::blend_space::BlendSpace;
use rot_scene::{apply_layered_motion_poses_with, AnimatorLayerBlending, LayerPoseSample};
use rot_scene::{
    hold_height, hold_in_place, AnimatorCondition, AnimatorEvent, AnimatorParam,
    AnimatorStateMachine, BlendedPoseScratch, Clip, MotionPoseSample, PoseSample, RootClip,
    SceneError, Transform, MAX_TRANSITION_DURATION_SECS,
};

use super::root_motion::{ResolvedRootMotion, RootMove};

#[path = "animator_shapes.rs"]
pub(super) mod shapes;

/// Runtime value stored for a single [`AnimatorParam`] during Play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RuntimeParamValue {
    Bool(bool),
    Float(f32),
    Int(i32),
    Trigger(bool),
}

impl From<&AnimatorParam> for RuntimeParamValue {
    fn from(param: &AnimatorParam) -> Self {
        match *param {
            AnimatorParam::Bool { default } => Self::Bool(default),
            AnimatorParam::Float { default } => Self::Float(default),
            AnimatorParam::Int { default } => Self::Int(default),
            AnimatorParam::Trigger {} => Self::Trigger(false),
        }
    }
}

/// Live snapshot of an enabled `Animator` component exposed to the editor during Play.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatorRuntimeSnapshot {
    pub object_id: String,
    pub component_id: String,
    pub has_state_machine: bool,
    pub current_state: String,
    pub normalized_time: f32,
    pub is_transitioning: bool,
    /// The state a cross-fade into `current_state` comes from.
    pub blend_from: Option<String>,
    /// How far the cross-fade is, 0 to 1; 0 when there is none.
    pub blend_progress: f32,
    pub playback_speed: f32,
    pub states: Vec<String>,
    pub params: BTreeMap<String, RuntimeParamValue>,
}

/// Live `Play Values` or debug edit targeting one running `Animator` component.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveAnimatorParamPatch {
    SetBool {
        component_id: String,
        parameter: String,
        value: bool,
    },
    SetFloat {
        component_id: String,
        parameter: String,
        value: f32,
    },
    SetInt {
        component_id: String,
        parameter: String,
        value: i32,
    },
    FireTrigger {
        component_id: String,
        parameter: String,
    },
    PlayState {
        component_id: String,
        state: String,
        crossfade: f32,
    },
}

impl LiveAnimatorParamPatch {
    pub fn component_id(&self) -> &str {
        match self {
            Self::SetBool { component_id, .. }
            | Self::SetFloat { component_id, .. }
            | Self::SetInt { component_id, .. }
            | Self::FireTrigger { component_id, .. }
            | Self::PlayState { component_id, .. } => component_id,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ResolvedAnimatorState {
    pub(super) name: String,
    motion: ResolvedMotion,
    events: Vec<AnimatorEvent>,
    looping: bool,
    speed: f64,
}

#[derive(Clone, Debug)]
struct ResolvedClip {
    id: String,
    clip: Arc<Clip>,
    tracks: Vec<(usize, usize)>,
    duration: f64,
    /// The root bone's tracks when the Animator uses Root Motion.
    root: Option<RootClip>,
}

impl ResolvedClip {
    fn root_between(&self, from: f64, to: f64, looping: bool) -> RootMove {
        self.root.as_ref().map_or(RootMove::IDENTITY, |root| {
            RootMove::new(root.step(&self.clip, from, to, looping))
        })
    }

    fn root_start(&self) -> Option<RootMove> {
        self.root.as_ref().map(root_rest)
    }
}

/// Where a clip holds the root bone: its first frame's ground frame and height.
fn root_rest(root: &RootClip) -> RootMove {
    RootMove {
        ground: root.start(),
        rise: root.start_height(),
    }
}

#[derive(Clone, Debug)]
struct ResolvedBlendChild {
    clip: ResolvedClip,
    threshold: f64,
}

#[derive(Clone, Debug)]
enum ResolvedMotion {
    Clip(ResolvedClip),
    Blend {
        parameter: usize,
        children: Vec<ResolvedBlendChild>,
    },
    /// A two-parameter tree: clips in child order and their positions.
    Blend2d {
        parameters: [usize; 2],
        clips: Vec<ResolvedClip>,
        space: BlendSpace,
    },
}

impl ResolvedMotion {
    fn clips_mut(&mut self) -> Box<dyn Iterator<Item = &mut ResolvedClip> + '_> {
        match self {
            Self::Clip(clip) => Box::new(std::iter::once(clip)),
            Self::Blend { children, .. } => {
                Box::new(children.iter_mut().map(|child| &mut child.clip))
            }
            Self::Blend2d { clips, .. } => Box::new(clips.iter_mut()),
        }
    }
}

struct MotionWeights<'a> {
    first: &'a ResolvedClip,
    second: Option<(&'a ResolvedClip, f64)>,
    /// A two-parameter tree's clips with weight, in child order; their
    /// weights sum to one and `first` and `second` are unused. Empty otherwise.
    many: Vec<(&'a ResolvedClip, f64)>,
}

impl<'a> MotionWeights<'a> {
    fn single(first: &'a ResolvedClip) -> Self {
        Self {
            first,
            second: None,
            many: Vec::new(),
        }
    }

    /// Clip events come from the clip with the greatest weight; an exact tie
    /// goes to the earlier child, as in a one-parameter tree.
    fn dominant_clip_id(&self) -> &str {
        if !self.many.is_empty() {
            let mut best = self.many[0];
            for &(clip, weight) in &self.many[1..] {
                if weight > best.1 {
                    best = (clip, weight);
                }
            }
            return &best.0.id;
        }
        match self.second {
            Some((clip, weight)) if weight > 0.5 => &clip.id,
            _ => &self.first.id,
        }
    }

    fn duration(&self) -> f64 {
        if !self.many.is_empty() {
            return self
                .many
                .iter()
                .map(|(clip, weight)| clip.duration * weight)
                .sum();
        }
        let first = self.first.duration;
        self.second.map_or(first, |(second, weight)| {
            first * (1.0 - weight) + second.duration * weight
        })
    }

    /// The root's move between two phases, blended with the pose's weights.
    fn root_between(&self, from: f64, to: f64, looping: bool) -> RootMove {
        let mut out = RootMove::IDENTITY;
        if !self.many.is_empty() {
            for (clip, weight) in &self.many {
                out.add_weighted(clip.root_between(from, to, looping), *weight);
            }
            return out;
        }
        let second = self.second.map_or(0.0, |(_, weight)| weight);
        out.add_weighted(self.first.root_between(from, to, looping), 1.0 - second);
        if let Some((clip, weight)) = self.second {
            out.add_weighted(clip.root_between(from, to, looping), weight);
        }
        out
    }

    /// Where the root bone is held, blended with the pose's weights.
    fn root_start(&self, out: &mut RootMove, weight: f64) {
        if !self.many.is_empty() {
            for (clip, blend) in &self.many {
                if let Some(start) = clip.root_start() {
                    out.add_weighted(start, weight * blend);
                }
            }
            return;
        }
        let second = self.second.map_or(0.0, |(_, weight)| weight);
        if let Some(start) = self.first.root_start() {
            out.add_weighted(start, weight * (1.0 - second));
        }
        if let Some((clip, blend)) = self.second {
            if let Some(start) = clip.root_start() {
                out.add_weighted(start, weight * blend);
            }
        }
    }

    fn sample(&self, phase: f64, looping: bool) -> MotionPoseSample<'a> {
        let phase = if looping {
            phase.fract()
        } else {
            phase.min(1.0)
        };
        let sample = |clip: &'a ResolvedClip| PoseSample {
            clip: clip.clip.as_ref(),
            tracks: &clip.tracks,
            seconds: phase * clip.duration,
            looping: false,
        };
        if !self.many.is_empty() {
            return MotionPoseSample::weighted(
                self.many
                    .iter()
                    .map(|&(clip, weight)| (sample(clip), weight)),
            )
            .expect("a two-parameter blend has a clip with weight");
        }
        MotionPoseSample {
            first: sample(self.first),
            second: self.second.map(|(second, weight)| (sample(second), weight)),
            more: Vec::new(),
        }
    }
}

impl ResolvedMotion {
    fn weights(&self, params: &[RuntimeParamValue]) -> MotionWeights<'_> {
        let (parameter, children) = match self {
            Self::Clip(clip) => return MotionWeights::single(clip),
            Self::Blend {
                parameter,
                children,
            } => (*parameter, children),
            Self::Blend2d {
                parameters,
                clips,
                space,
            } => {
                let point = parameters.map(|parameter| {
                    let RuntimeParamValue::Float(value) = params[parameter] else {
                        unreachable!("validated Float blend parameter");
                    };
                    f64::from(value)
                });
                let mut weights = Vec::with_capacity(clips.len());
                space.weights(point, &mut weights);
                let many: Vec<_> = clips
                    .iter()
                    .zip(weights)
                    .filter(|(_, weight)| *weight > 0.0)
                    .collect();
                return MotionWeights {
                    first: many[0].0,
                    second: None,
                    many,
                };
            }
        };
        let RuntimeParamValue::Float(value) = params[parameter] else {
            unreachable!("validated Float blend parameter");
        };
        let value = f64::from(value);
        let upper = children.partition_point(|child| child.threshold <= value);
        if upper == 0 {
            return MotionWeights::single(&children[0].clip);
        }
        let low = &children[upper - 1];
        if upper == children.len() || low.threshold == value {
            return MotionWeights::single(&low.clip);
        }
        let high = &children[upper];
        MotionWeights {
            first: &low.clip,
            second: Some((
                &high.clip,
                (value - low.threshold) / (high.threshold - low.threshold),
            )),
            many: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ResolvedCondition {
    IsTrue(usize),
    IsFalse(usize),
    Triggered(usize),
    FloatGreater(usize, f32),
    FloatLess(usize, f32),
    IntEquals(usize, i32),
    IntNotEquals(usize, i32),
    IntGreater(usize, i32),
    IntLess(usize, i32),
}

impl ResolvedCondition {
    fn param_index(self) -> usize {
        match self {
            Self::IsTrue(i)
            | Self::IsFalse(i)
            | Self::Triggered(i)
            | Self::FloatGreater(i, _)
            | Self::FloatLess(i, _)
            | Self::IntEquals(i, _)
            | Self::IntNotEquals(i, _)
            | Self::IntGreater(i, _)
            | Self::IntLess(i, _) => i,
        }
    }

    fn matches(self, params: &[RuntimeParamValue]) -> bool {
        match (self, params[self.param_index()]) {
            (Self::IsTrue(_), RuntimeParamValue::Bool(v)) => v,
            (Self::IsFalse(_), RuntimeParamValue::Bool(v)) => !v,
            (Self::Triggered(_), RuntimeParamValue::Trigger(v)) => v,
            (Self::FloatGreater(_, rhs), RuntimeParamValue::Float(lhs)) => lhs > rhs,
            (Self::FloatLess(_, rhs), RuntimeParamValue::Float(lhs)) => lhs < rhs,
            (Self::IntEquals(_, rhs), RuntimeParamValue::Int(lhs)) => lhs == rhs,
            (Self::IntNotEquals(_, rhs), RuntimeParamValue::Int(lhs)) => lhs != rhs,
            (Self::IntGreater(_, rhs), RuntimeParamValue::Int(lhs)) => lhs > rhs,
            (Self::IntLess(_, rhs), RuntimeParamValue::Int(lhs)) => lhs < rhs,
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct ResolvedTransition {
    pub(super) to: usize,
    pub(super) duration: f64,
    pub(super) has_exit_time: bool,
    pub(super) exit_time: f64,
    pub(super) conditions: Vec<ResolvedCondition>,
}

#[derive(Clone, Debug)]
struct ResolvedLayer {
    clip: Arc<Clip>,
    mask_root: usize,
    tracks: Vec<(usize, usize)>,
    weight: f64,
    weight_parameter: Option<usize>,
    /// Additive layers: the reference time in clip seconds.
    additive_reference: Option<f64>,
    /// The root bone's tracks when the Animator uses Root Motion and the
    /// mask holds the root bone.
    root: Option<RootClip>,
}

impl ResolvedLayer {
    fn weight(&self, state: &RuntimeAnimatorState) -> f64 {
        self.weight_parameter.map_or(self.weight, |parameter| {
            let RuntimeParamValue::Float(multiplier) = state.params[parameter] else {
                unreachable!("validated Float layer parameter");
            };
            (self.weight * f64::from(multiplier)).clamp(0.0, 1.0)
        })
    }

    /// Combine this layer's root `value` into `out` as its pose combines:
    /// an override layer moves the channels it keys toward its own, an
    /// additive one adds them, each scaled by the layer's weight.
    fn root_into(&self, root: &RootClip, weight: f64, value: RootMove, out: &mut RootMove) {
        let translation = if root.keys_translation() { weight } else { 0.0 };
        let rotation = if root.keys_rotation() { weight } else { 0.0 };
        if self.additive_reference.is_some() {
            out.add_channels(value, translation, rotation);
        } else {
            out.blend_toward(value, translation, rotation);
        }
    }

    fn sample(&self, state: &RuntimeAnimatorState) -> Option<LayerPoseSample<'_>> {
        let weight = self.weight(state);
        (state.started && weight > 0.0).then_some(LayerPoseSample {
            sample: PoseSample {
                clip: &self.clip,
                tracks: &self.tracks,
                seconds: state.layer_time,
                looping: true,
            },
            weight,
            additive_reference: self.additive_reference,
        })
    }
}

#[derive(Clone, Debug)]
pub(super) struct ResolvedStateMachine {
    pub(super) entry_state: usize,
    pub(super) states: Vec<ResolvedAnimatorState>,
    pub(super) state_indices: HashMap<String, usize>,
    pub(super) param_names: Vec<String>,
    pub(super) param_indices: HashMap<String, usize>,
    pub(super) param_defaults: Vec<RuntimeParamValue>,
    pub(super) transitions: Vec<ResolvedTransition>,
    /// For each state, the transitions that can leave it in the order they
    /// are tried: its own, then its groups' from the nearest out.
    outgoing: Vec<Vec<usize>>,
    /// The Any State transitions, tried after `outgoing`.
    from_any: Vec<usize>,
    layers: Vec<ResolvedLayer>,
    pub(super) touched_objects: Vec<usize>,
    pub(super) object_to_local: HashMap<usize, usize>,
    /// Object index of the Root Motion bone.
    pub(super) root_node: Option<usize>,
    /// Root Motion's Include Height: the bone holds its starting height.
    pub(super) root_height: bool,
}

#[derive(Clone, Debug)]
pub(super) enum ResolvedAnimatorMode {
    SingleClip {
        clip: Arc<Clip>,
        resolved_tracks: Vec<(usize, usize)>,
        looping: bool,
    },
    StateMachine(Box<ResolvedStateMachine>),
}

/// A model clip a Timeline plays on an Animator, its tracks found once when
/// Play starts.
#[derive(Clone, Debug)]
pub(super) struct TimelineClipPose {
    pub(super) clip: Arc<Clip>,
    /// Track index and object index, as a single clip's.
    pub(super) tracks: Vec<(usize, usize)>,
    /// The clip's root tracks, for an Animator with Root Motion.
    pub(super) root: Option<RootClip>,
}

impl TimelineClipPose {
    /// Pose the clip at clip seconds `seconds`, repeating past its end.
    pub(super) fn apply(&self, seconds: f64, out: &mut [Transform]) -> Result<(), SceneError> {
        self.clip.apply_indexed(&self.tracks, true, seconds, out)
    }

    /// The root's travel from clip seconds `from` to `to`, unwrapped
    /// across repeats.
    pub(super) fn root_travel(&self, from: f64, to: f64) -> RootMove {
        let (Some(root), duration) = (&self.root, f64::from(self.clip.duration())) else {
            return RootMove::IDENTITY;
        };
        if duration <= 0.0 {
            return RootMove::IDENTITY;
        }
        RootMove::new(root.step(&self.clip, from / duration, to / duration, true))
    }
}

#[derive(Clone, Debug)]
pub(super) struct ResolvedComponentAnimation {
    pub(super) object_id: String,
    pub(super) component_id: String,
    pub(super) button: Option<String>,
    pub(super) mode: ResolvedAnimatorMode,
    pub(super) root_motion: Option<ResolvedRootMotion>,
    /// Clips Timelines play on this Animator, by clip ID; empty for most.
    pub(super) timeline_clips: BTreeMap<String, TimelineClipPose>,
    /// The blend shapes its clips move; none for most.
    pub(super) shapes: Option<Box<shapes::ResolvedShapes>>,
}

impl ResolvedComponentAnimation {
    pub(super) fn for_each_target_index(&self, mut visit: impl FnMut(usize)) {
        for pose in self.timeline_clips.values() {
            for &(_, idx) in &pose.tracks {
                visit(idx);
            }
        }
        match &self.mode {
            ResolvedAnimatorMode::SingleClip {
                resolved_tracks, ..
            } => {
                for &(_, idx) in resolved_tracks {
                    visit(idx);
                }
            }
            ResolvedAnimatorMode::StateMachine(sm) => {
                for &idx in &sm.touched_objects {
                    visit(idx);
                }
            }
        }
    }

    pub(super) fn remap_objects(&mut self, remap: &[Option<usize>]) {
        if self
            .root_motion
            .as_mut()
            .is_some_and(|root| !root.remap(remap))
        {
            self.root_motion = None;
        }
        if let ResolvedAnimatorMode::StateMachine(machine) = &mut self.mode {
            machine.root_node = self.root_motion.as_ref().map(|root| root.node);
        }
        if let Some(shapes) = &mut self.shapes {
            shapes.remap(remap);
        }
        let remap_tracks = |tracks: &mut Vec<(usize, usize)>| {
            tracks.retain_mut(|(_, index)| {
                let Some(next) = remap[*index] else {
                    return false;
                };
                *index = next;
                true
            });
        };
        for pose in self.timeline_clips.values_mut() {
            remap_tracks(&mut pose.tracks);
        }
        match &mut self.mode {
            ResolvedAnimatorMode::SingleClip {
                resolved_tracks, ..
            } => remap_tracks(resolved_tracks),
            ResolvedAnimatorMode::StateMachine(machine) => {
                for state in &mut machine.states {
                    for clip in state.motion.clips_mut() {
                        remap_tracks(&mut clip.tracks);
                    }
                }
                machine.layers.retain_mut(|layer| {
                    let Some(next) = remap[layer.mask_root] else {
                        return false;
                    };
                    layer.mask_root = next;
                    remap_tracks(&mut layer.tracks);
                    true
                });
                machine.touched_objects = machine
                    .touched_objects
                    .iter()
                    .filter_map(|&index| remap[index])
                    .collect();
                machine.object_to_local = machine
                    .touched_objects
                    .iter()
                    .enumerate()
                    .map(|(local, &index)| (index, local))
                    .collect();
            }
        }
    }

    pub(super) fn has_state_machine(&self) -> bool {
        matches!(self.mode, ResolvedAnimatorMode::StateMachine(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct ActiveBlend {
    pub(super) from_state: usize,
    pub(super) from_phase: f64,
    pub(super) elapsed: f64,
    pub(super) duration: f64,
}

impl ActiveBlend {
    fn alpha(&self) -> f64 {
        (self.elapsed / self.duration).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct RuntimeAnimatorState {
    pub(super) started: bool,
    pub(super) playback_speed: f64,
    pub(super) current_state: usize,
    /// Elapsed seconds for a plain clip, or unwrapped normalized phase for a state machine.
    pub(super) state_time: f64,
    /// Elapsed seconds shared by the instance's independently looping layers.
    pub(super) layer_time: f64,
    pub(super) blend: Option<ActiveBlend>,
    pub(super) params: Vec<RuntimeParamValue>,
    /// Whether Root Motion is on; scripts switch it during Play.
    pub(super) root_motion: bool,
    /// The blend `play_from_pose` started, over whatever plays.
    pub(super) from_pose: Option<FromPose>,
    /// The speed came from another game, until a script here sets one.
    pub(super) lent: bool,
}

impl RuntimeAnimatorState {
    pub(super) fn from_resolved(
        resolved: &ResolvedComponentAnimation,
        authored_speed: f64,
    ) -> Self {
        match &resolved.mode {
            ResolvedAnimatorMode::SingleClip { .. } => Self {
                started: resolved.button.is_none(),
                playback_speed: authored_speed,
                current_state: 0,
                state_time: 0.0,
                layer_time: 0.0,
                blend: None,
                params: Vec::new(),
                root_motion: resolved.root_motion.is_some(),
                from_pose: None,
                lent: false,
            },
            ResolvedAnimatorMode::StateMachine(sm) => Self {
                started: resolved.button.is_none(),
                playback_speed: authored_speed,
                current_state: sm.entry_state,
                state_time: 0.0,
                layer_time: 0.0,
                blend: None,
                params: sm.param_defaults.clone(),
                root_motion: resolved.root_motion.is_some(),
                from_pose: None,
                lent: false,
            },
        }
    }

    /// Before this tick's sample: step a blend from a captured pose.
    pub(super) fn step_from_pose(&mut self, dt: f64, transforms: &mut [Transform]) {
        if let Some(from_pose) = &mut self.from_pose {
            from_pose.before_sample(dt, transforms);
        }
    }

    /// After a sample: lay the rest of the captured pose over it, and drop
    /// the blend once nothing is left.
    pub(super) fn apply_from_pose(&mut self, transforms: &mut [Transform]) {
        if let Some(from_pose) = &self.from_pose {
            from_pose.apply(transforms);
            if from_pose.finished() {
                self.from_pose = None;
            }
        }
    }

    pub(super) fn normalized_time(&self, resolved: &ResolvedComponentAnimation) -> f32 {
        match &resolved.mode {
            ResolvedAnimatorMode::SingleClip { .. } => 0.0,
            ResolvedAnimatorMode::StateMachine(_) => self.state_time as f32,
        }
    }

    pub(super) fn weight(&self, state_index: usize) -> f64 {
        if !self.started {
            return 0.0;
        }
        let alpha = self.blend.map_or(1.0, |blend| blend.alpha());
        let target = if state_index == self.current_state {
            alpha
        } else {
            0.0
        };
        let source = if self
            .blend
            .is_some_and(|blend| state_index == blend.from_state)
        {
            1.0 - alpha
        } else {
            0.0
        };
        target + source
    }
}

#[derive(Clone, Debug)]
pub(super) enum AnimatorWrite {
    SetBool {
        animator_index: usize,
        param_index: usize,
        value: bool,
    },
    SetFloat {
        animator_index: usize,
        param_index: usize,
        value: f32,
    },
    SetInt {
        animator_index: usize,
        param_index: usize,
        value: i32,
    },
    SetTrigger {
        animator_index: usize,
        param_index: usize,
        active: bool,
    },
    Play {
        animator_index: usize,
        state_index: usize,
        crossfade: f64,
    },
    SetSpeed {
        animator_index: usize,
        speed: f64,
    },
    SetRootMotion {
        animator_index: usize,
        enabled: bool,
    },
}

impl AnimatorWrite {
    pub(super) fn animator_index(&self) -> usize {
        match self {
            Self::SetBool { animator_index, .. }
            | Self::SetFloat { animator_index, .. }
            | Self::SetInt { animator_index, .. }
            | Self::SetTrigger { animator_index, .. }
            | Self::Play { animator_index, .. }
            | Self::SetSpeed { animator_index, .. }
            | Self::SetRootMotion { animator_index, .. } => *animator_index,
        }
    }
}

pub(super) fn resolve_state_machine(
    owner_id: &str,
    sm: &AnimatorStateMachine,
    binding: &rot_scene::AnimationBinding,
    clips: &BTreeMap<String, Arc<Clip>>,
    object_indices: &HashMap<String, usize>,
    parents: &[Option<usize>],
    root: Option<(&str, &Transform)>,
) -> Result<ResolvedStateMachine, String> {
    sm.validate(owner_id).map_err(|error| error.to_string())?;
    let root_node = root.and_then(|(node, _)| {
        binding
            .targets
            .get(node)
            .and_then(|id| object_indices.get(id))
            .copied()
    });
    let mut param_names = Vec::with_capacity(sm.parameters.len());
    let mut param_indices = HashMap::with_capacity(sm.parameters.len());
    let mut param_defaults = Vec::with_capacity(sm.parameters.len());
    for (idx, (name, param)) in sm.parameters.iter().enumerate() {
        param_names.push(name.clone());
        param_indices.insert(name.clone(), idx);
        param_defaults.push(RuntimeParamValue::from(param));
    }

    let mut states = Vec::with_capacity(sm.states.len());
    let mut state_indices = HashMap::with_capacity(sm.states.len());
    let mut touched_set = HashSet::new();
    for (idx, state) in sm.states.iter().enumerate() {
        let mut resolve_clip = |id: &str| {
            let clip = clips.get(id).ok_or_else(|| {
                format!(
                    "animation state {:?} on {owner_id} uses clip {id}, which has no accepted content; Refresh its model or choose an existing clip",
                    state.name
                )
            })?;
            let tracks = clip
                .resolve_indexed_tracks(binding, object_indices)
                .map_err(|error| error.to_string())?;
            touched_set.extend(tracks.iter().map(|&(_, target_index)| target_index));
            Ok::<_, String>(ResolvedClip {
                id: id.to_owned(),
                clip: Arc::clone(clip),
                tracks,
                duration: f64::from(clip.duration()),
                root: root.map(|(node, authored)| RootClip::resolve(clip, node, authored)),
            })
        };
        let motion = if let Some((blend, space)) = state
            .blend
            .as_ref()
            .and_then(|blend| Some((blend, blend.space()?)))
        {
            ResolvedMotion::Blend2d {
                parameters: [
                    param_indices[&blend.parameter],
                    param_indices[blend.parameter_y.as_ref().expect("two-parameter tree")],
                ],
                clips: blend
                    .children
                    .iter()
                    .map(|child| resolve_clip(&child.clip))
                    .collect::<Result<_, _>>()?,
                space: space.expect("validated blend positions"),
            }
        } else if let Some(blend) = &state.blend {
            let children = blend
                .children
                .iter()
                .map(|child| {
                    Ok::<_, String>(ResolvedBlendChild {
                        clip: resolve_clip(&child.clip)?,
                        threshold: f64::from(child.threshold),
                    })
                })
                .collect::<Result<_, _>>()?;
            ResolvedMotion::Blend {
                parameter: param_indices[&blend.parameter],
                children,
            }
        } else {
            ResolvedMotion::Clip(resolve_clip(&state.clip)?)
        };
        state_indices.insert(state.name.clone(), idx);
        states.push(ResolvedAnimatorState {
            name: state.name.clone(),
            motion,
            events: state.events.clone(),
            looping: state.looping,
            speed: f64::from(state.speed),
        });
    }
    let mut layers = Vec::with_capacity(sm.layers.len());
    for layer in &sm.layers {
        let mask_root = binding
            .targets
            .get(&layer.mask_root)
            .and_then(|id| object_indices.get(id))
            .copied()
            .ok_or_else(|| {
                format!(
                    "animation layer {:?} on {owner_id} uses unmapped node {:?}",
                    layer.name, layer.mask_root
                )
            })?;
        let clip = clips.get(&layer.clip).ok_or_else(|| {
            format!(
                "animation layer {:?} on {owner_id} uses clip {}, which has no accepted content; Refresh its model or choose an existing clip",
                layer.name, layer.clip
            )
        })?;
        let mut tracks = clip
            .resolve_indexed_tracks(binding, object_indices)
            .map_err(|error| error.to_string())?;
        tracks.retain(|&(_, target)| {
            std::iter::successors(Some(target), |&node| parents[node]).any(|node| node == mask_root)
        });
        tracks.shrink_to_fit();
        touched_set.extend(tracks.iter().map(|&(_, target)| target));
        // The layer moves the root only when its mask holds the root bone.
        let layer_root = root
            .zip(root_node)
            .filter(|&(_, node)| tracks.iter().any(|&(_, target)| target == node))
            .map(|((node, authored), _)| RootClip::resolve(clip, node, authored))
            .filter(RootClip::keyed);
        layers.push(ResolvedLayer {
            clip: Arc::clone(clip),
            mask_root,
            tracks,
            weight: f64::from(layer.weight),
            weight_parameter: layer
                .weight_parameter
                .as_ref()
                .map(|name| param_indices[name]),
            additive_reference: (layer.blending == AnimatorLayerBlending::Additive)
                .then(|| f64::from(layer.reference_time.unwrap_or(0.0))),
            root: layer_root,
        });
    }
    let mut touched_objects: Vec<usize> = touched_set.into_iter().collect();
    touched_objects.sort_unstable();
    let object_to_local: HashMap<usize, usize> = touched_objects
        .iter()
        .enumerate()
        .map(|(local, &obj)| (obj, local))
        .collect();

    let mut transitions = Vec::with_capacity(sm.transitions.len());
    for transition in &sm.transitions {
        let to = state_indices[sm.entry_of(&transition.to)];
        let mut conditions = Vec::with_capacity(transition.conditions.len());
        for cond in &transition.conditions {
            let pid = param_indices[cond.parameter()];
            conditions.push(match *cond {
                AnimatorCondition::IsTrue { .. } => ResolvedCondition::IsTrue(pid),
                AnimatorCondition::IsFalse { .. } => ResolvedCondition::IsFalse(pid),
                AnimatorCondition::Triggered { .. } => ResolvedCondition::Triggered(pid),
                AnimatorCondition::FloatGreater { value, .. } => {
                    ResolvedCondition::FloatGreater(pid, value)
                }
                AnimatorCondition::FloatLess { value, .. } => {
                    ResolvedCondition::FloatLess(pid, value)
                }
                AnimatorCondition::IntEquals { value, .. } => {
                    ResolvedCondition::IntEquals(pid, value)
                }
                AnimatorCondition::IntNotEquals { value, .. } => {
                    ResolvedCondition::IntNotEquals(pid, value)
                }
                AnimatorCondition::IntGreater { value, .. } => {
                    ResolvedCondition::IntGreater(pid, value)
                }
                AnimatorCondition::IntLess { value, .. } => ResolvedCondition::IntLess(pid, value),
            });
        }
        transitions.push(ResolvedTransition {
            to,
            duration: f64::from(transition.duration),
            has_exit_time: transition.has_exit_time,
            exit_time: f64::from(transition.exit_time),
            conditions,
        });
    }

    Ok(ResolvedStateMachine {
        entry_state: state_indices[&sm.entry_state],
        states,
        state_indices,
        param_names,
        param_indices,
        param_defaults,
        transitions,
        outgoing: sm.outgoing_transitions(),
        from_any: (0..sm.transitions.len())
            .filter(|&index| sm.transitions[index].from.is_none())
            .collect(),
        layers,
        touched_objects,
        object_to_local,
        root_node,
        root_height: false,
    })
}

fn transition_ready(state: &RuntimeAnimatorState, transition: &ResolvedTransition) -> bool {
    if transition.has_exit_time && state.state_time + 1e-6 < transition.exit_time {
        return false;
    }
    transition
        .conditions
        .iter()
        .all(|cond| cond.matches(&state.params))
}

fn fire_transition(state: &mut RuntimeAnimatorState, transition: &ResolvedTransition) {
    for cond in &transition.conditions {
        if let ResolvedCondition::Triggered(pid) = *cond {
            state.params[pid] = RuntimeParamValue::Trigger(false);
        }
    }
    if transition.duration > 0.0 {
        state.blend = Some(ActiveBlend {
            from_state: state.current_state,
            from_phase: state.state_time,
            elapsed: 0.0,
            duration: transition.duration,
        });
    } else {
        state.blend = None;
    }
    state.current_state = transition.to;
    state.state_time = 0.0;
}

/// Evaluate at most one eligible state transition if not already mid-cross-fade:
/// the current state's own, then its groups', then Any State's, which never
/// restart the current state.
pub(super) fn evaluate_transitions(
    sm: &ResolvedStateMachine,
    state: &mut RuntimeAnimatorState,
) -> bool {
    if !state.started || state.blend.is_some() {
        return false;
    }
    let any = sm
        .from_any
        .iter()
        .filter(|&&index| sm.transitions[index].to != state.current_state);
    for &index in sm.outgoing[state.current_state].iter().chain(any) {
        let transition = &sm.transitions[index];
        if transition_ready(state, transition) {
            fire_transition(state, transition);
            return true;
        }
    }
    false
}

const MAX_ANIMATION_EVENTS_PER_TICK: usize = 4_096;
/// The same for all Animators whose speed another game set. Theirs count
/// apart, and past this the markers an Animator crossed in the tick are left
/// out: what a peer sent does not fail the tick.
const MAX_LENT_EVENTS_PER_TICK: usize = 1_024;

pub(super) struct AnimationEvent<'a> {
    pub(super) owner: &'a str,
    pub(super) name: &'a str,
    /// A Timeline event's value; Animator markers carry none.
    pub(super) value: Option<&'a rot_scene::timeline::TimelineEventValue>,
    phase: f64,
    marker_time: f32,
    marker_index: usize,
}

impl<'a> AnimationEvent<'a> {
    /// An event from something other than an Animator, kept in the order given.
    pub(super) fn named(
        owner: &'a str,
        name: &'a str,
        value: Option<&'a rot_scene::timeline::TimelineEventValue>,
    ) -> Self {
        Self {
            owner,
            name,
            value,
            phase: 0.0,
            marker_time: 0.0,
            marker_index: 0,
        }
    }
}

/// More markers were crossed than there was room for.
struct TooMany;

fn gather_crossings<'a>(
    authored: &'a [AnimatorEvent],
    owner: &'a str,
    dominant_clip: &str,
    looping: bool,
    old_phase: f64,
    next_phase: f64,
    (out, room): (&mut Vec<AnimationEvent<'a>>, usize),
) -> Result<(), TooMany> {
    if authored.is_empty() || next_phase <= old_phase {
        return Ok(());
    }
    let start = out.len();
    let old_cycle = old_phase.floor();
    let next_cycle = next_phase.floor();
    for (marker_index, marker) in authored.iter().enumerate() {
        if marker
            .clip
            .as_deref()
            .is_some_and(|clip| clip != dominant_clip)
        {
            continue;
        }
        let time = f64::from(marker.time);
        let at_entry = old_phase == 0.0 && time == 0.0;
        let (first_cycle, count) = if looping {
            let first = if time <= old_phase.fract() {
                old_cycle + 1.0
            } else {
                old_cycle
            };
            let last = if time > next_phase.fract() {
                next_cycle - 1.0
            } else {
                next_cycle
            };
            (first, ((last - first + 1.0).max(0.0)) as usize)
        } else {
            (0.0, usize::from(old_phase < time && time <= next_phase))
        };
        if count.saturating_add(usize::from(at_entry)) > room - (out.len() - start) {
            out.truncate(start);
            return Err(TooMany);
        }
        let crossing = |phase| AnimationEvent {
            owner,
            name: &marker.name,
            value: None,
            phase,
            marker_time: marker.time,
            marker_index,
        };
        if at_entry {
            out.push(crossing(0.0));
        }
        for cycle in 0..count {
            out.push(crossing(first_cycle + cycle as f64 + time));
        }
    }
    out[start..].sort_unstable_by(|a, b| {
        a.phase
            .total_cmp(&b.phase)
            // At a loop boundary the ending marker precedes the next loop's entry marker.
            .then_with(|| b.marker_time.total_cmp(&a.marker_time))
            .then_with(|| a.marker_index.cmp(&b.marker_index))
    });
    Ok(())
}

/// Advance the active state clock and any active cross-fade by `dt` seconds.
/// Returns the root bone's move over the step when Root Motion is on.
pub(super) fn step_state_machine<'a>(
    sm: &'a ResolvedStateMachine,
    owner: &'a str,
    state: &mut RuntimeAnimatorState,
    dt: f64,
    events: &mut Vec<AnimationEvent<'a>>,
    lent: &mut usize,
) -> Result<RootMove, SceneError> {
    if !state.started {
        return Ok(RootMove::IDENTITY);
    }
    let root = advance_state_machine(sm, owner, state, dt, (events, lent), state.root_motion)?;
    evaluate_transitions(sm, state);
    Ok(root)
}

/// Like [`step_state_machine`] for an Animator that follows another game's
/// (Net Sync's **Sync Animator**): its clocks run and its markers fire, but
/// it takes no transition of its own and moves no Root Motion target.
pub(super) fn step_following<'a>(
    sm: &'a ResolvedStateMachine,
    owner: &'a str,
    state: &mut RuntimeAnimatorState,
    dt: f64,
    events: &mut Vec<AnimationEvent<'a>>,
    lent: &mut usize,
) -> Result<(), SceneError> {
    if state.started {
        advance_state_machine(sm, owner, state, dt, (events, lent), false)?;
    }
    Ok(())
}

fn advance_state_machine<'a>(
    sm: &'a ResolvedStateMachine,
    owner: &'a str,
    state: &mut RuntimeAnimatorState,
    dt: f64,
    (events, lent): (&mut Vec<AnimationEvent<'a>>, &mut usize),
    root_motion: bool,
) -> Result<RootMove, SceneError> {
    let rooted = sm.root_node.is_some() && root_motion;
    let target = &sm.states[state.current_state];
    let target_weights = target.motion.weights(&state.params);
    let delta = dt * state.playback_speed;
    let next_phase = state.state_time + delta * target.speed / target_weights.duration();
    if !target.events.is_empty() {
        let before = events.len();
        let room = if state.lent {
            MAX_LENT_EVENTS_PER_TICK - *lent
        } else {
            (MAX_ANIMATION_EVENTS_PER_TICK + *lent).saturating_sub(before)
        };
        let crossed = gather_crossings(
            &target.events,
            owner,
            target_weights.dominant_clip_id(),
            target.looping,
            state.state_time,
            next_phase,
            (events, room),
        );
        if state.lent {
            *lent += events.len() - before;
        } else {
            crossed.map_err(|TooMany| {
                SceneError::Invalid(format!(
                    "Animator on {owner} exceeds {MAX_ANIMATION_EVENTS_PER_TICK} animation events in one tick"
                ))
            })?;
        }
    }
    let mut root = if rooted {
        target_weights.root_between(state.state_time, next_phase, target.looping)
    } else {
        RootMove::IDENTITY
    };
    state.state_time = next_phase;
    let layer_from = state.layer_time;
    if !sm.layers.is_empty() {
        state.layer_time += delta;
    }
    if let Some(blend) = &mut state.blend {
        let source = &sm.states[blend.from_state];
        let source_weights = source.motion.weights(&state.params);
        let from_phase = blend.from_phase;
        blend.from_phase += delta * source.speed / source_weights.duration();
        blend.elapsed += dt;
        if rooted {
            // Blend the incoming and outgoing moves as the pose is blended.
            let alpha = blend.alpha();
            let outgoing =
                source_weights.root_between(from_phase, blend.from_phase, source.looping);
            let incoming = root;
            root = RootMove::IDENTITY;
            root.add_weighted(incoming, alpha);
            root.add_weighted(outgoing, 1.0 - alpha);
        }
        if blend.elapsed >= blend.duration {
            state.blend = None;
        }
    }
    if rooted {
        // Layers whose mask holds the root move it as they move its pose,
        // in list order over the base motion.
        for layer in &sm.layers {
            let Some(layer_root) = &layer.root else {
                continue;
            };
            let weight = layer.weight(state);
            let duration = f64::from(layer.clip.duration());
            if weight <= 0.0 || duration <= 0.0 {
                continue;
            }
            let travel = RootMove::new(layer_root.step(
                &layer.clip,
                layer_from / duration,
                state.layer_time / duration,
                true,
            ));
            layer.root_into(layer_root, weight, travel, &mut root);
        }
    }
    Ok(root)
}

/// Sample (and optionally cross-fade blend) the state machine's current pose.
pub(super) fn sample_state_machine(
    sm: &ResolvedStateMachine,
    state: &RuntimeAnimatorState,
    authored: &[Transform],
    scratch: &mut BlendedPoseScratch,
    out: &mut [Transform],
) -> Result<(), SceneError> {
    let sample = |index: usize, phase: f64| {
        let motion = &sm.states[index];
        motion
            .motion
            .weights(&state.params)
            .sample(phase, motion.looping)
    };
    let from = state
        .blend
        .map(|blend| sample(blend.from_state, blend.from_phase));
    let alpha = state.blend.map_or(1.0, |blend| blend.alpha());
    apply_layered_motion_poses_with(
        authored,
        &sm.touched_objects,
        &sm.object_to_local,
        from,
        sample(state.current_state, state.state_time),
        alpha,
        sm.layers.iter().filter_map(|layer| layer.sample(state)),
        scratch,
        out,
    )?;
    if let Some(node) = sm.root_node.filter(|_| state.root_motion) {
        // The bone stays where the blended clips start; its travel and turn
        // move the Root Motion target instead.
        let mut rest = RootMove::IDENTITY;
        let weigh = |index: usize, weight: f64, rest: &mut RootMove| {
            sm.states[index]
                .motion
                .weights(&state.params)
                .root_start(rest, weight);
        };
        weigh(state.current_state, alpha, &mut rest);
        if let Some(blend) = state.blend {
            weigh(blend.from_state, 1.0 - alpha, &mut rest);
        }
        // An override layer over the root moves where it is held as well;
        // an additive one adds travel only.
        for layer in sm.layers.iter().filter(|_| state.started) {
            let Some(layer_root) = layer
                .root
                .as_ref()
                .filter(|_| layer.additive_reference.is_none())
            else {
                continue;
            };
            let weight = layer.weight(state);
            if weight > 0.0 {
                layer.root_into(layer_root, weight, root_rest(layer_root), &mut rest);
            }
        }
        hold_in_place(&mut out[node], rest.ground);
        if sm.root_height {
            hold_height(&mut out[node], rest.rise);
        }
        out[node].validate()?;
    }
    Ok(())
}

/// Hold a single clip's root bone at the clip's first frame while Root Motion is on.
pub(super) fn hold_single_clip_root(
    resolved: &ResolvedComponentAnimation,
    state: &RuntimeAnimatorState,
    out: &mut [Transform],
) {
    if let Some(root) = resolved.root_motion.as_ref().filter(|_| state.root_motion) {
        if let Some(clip) = &root.single {
            hold_in_place(&mut out[root.node], clip.start());
            if root.height {
                hold_height(&mut out[root.node], clip.start_height());
            }
        }
    }
}

pub(super) fn apply_play_state(
    state: &mut RuntimeAnimatorState,
    state_index: usize,
    crossfade: f64,
) {
    state.started = true;
    if crossfade > 0.0 && state_index != state.current_state {
        state.blend = Some(ActiveBlend {
            from_state: state.current_state,
            from_phase: state.state_time,
            elapsed: 0.0,
            duration: crossfade.min(f64::from(MAX_TRANSITION_DURATION_SECS)),
        });
    } else {
        state.blend = None;
    }
    state.current_state = state_index;
    state.state_time = 0.0;
}

pub(super) fn apply_animator_write(
    resolved: &ResolvedComponentAnimation,
    state: &mut RuntimeAnimatorState,
    write: &AnimatorWrite,
) -> (bool, bool) {
    match write {
        AnimatorWrite::SetBool {
            param_index, value, ..
        } => {
            state.params[*param_index] = RuntimeParamValue::Bool(*value);
            (true, false)
        }
        AnimatorWrite::SetFloat {
            param_index, value, ..
        } => {
            state.params[*param_index] = RuntimeParamValue::Float(*value);
            (true, false)
        }
        AnimatorWrite::SetInt {
            param_index, value, ..
        } => {
            state.params[*param_index] = RuntimeParamValue::Int(*value);
            (true, false)
        }
        AnimatorWrite::SetTrigger {
            param_index,
            active,
            ..
        } => {
            state.params[*param_index] = RuntimeParamValue::Trigger(*active);
            (true, false)
        }
        AnimatorWrite::Play {
            state_index,
            crossfade,
            ..
        } => {
            if resolved.has_state_machine() {
                apply_play_state(state, *state_index, *crossfade);
            }
            (false, true)
        }
        AnimatorWrite::SetSpeed { speed, .. } => {
            state.playback_speed = *speed;
            state.lent = false;
            (false, true)
        }
        AnimatorWrite::SetRootMotion { enabled, .. } => {
            state.root_motion = *enabled && resolved.root_motion.is_some();
            (false, true)
        }
    }
}

pub(super) fn snapshot_for(
    resolved: &ResolvedComponentAnimation,
    state: &RuntimeAnimatorState,
) -> AnimatorRuntimeSnapshot {
    match &resolved.mode {
        ResolvedAnimatorMode::SingleClip { .. } => AnimatorRuntimeSnapshot {
            object_id: resolved.object_id.clone(),
            component_id: resolved.component_id.clone(),
            has_state_machine: false,
            current_state: String::new(),
            normalized_time: 0.0,
            is_transitioning: false,
            blend_from: None,
            blend_progress: 0.0,
            playback_speed: state.playback_speed as f32,
            states: Vec::new(),
            params: BTreeMap::new(),
        },
        ResolvedAnimatorMode::StateMachine(sm) => {
            let mut params = BTreeMap::new();
            for (name, &value) in sm.param_names.iter().zip(&state.params) {
                params.insert(name.clone(), value);
            }
            AnimatorRuntimeSnapshot {
                object_id: resolved.object_id.clone(),
                component_id: resolved.component_id.clone(),
                has_state_machine: true,
                current_state: sm.states[state.current_state].name.clone(),
                normalized_time: state.normalized_time(resolved),
                is_transitioning: state.blend.is_some(),
                blend_from: state
                    .blend
                    .as_ref()
                    .map(|blend| sm.states[blend.from_state].name.clone()),
                blend_progress: state
                    .blend
                    .as_ref()
                    .map_or(0.0, |blend| blend.alpha() as f32),
                playback_speed: state.playback_speed as f32,
                states: sm.states.iter().map(|s| s.name.clone()).collect(),
                params,
            }
        }
    }
}

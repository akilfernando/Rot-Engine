//! Scene preview of a two-parameter Blend Tree at a blend point. The pose
//! comes from the same weights and pose blend as Play, so a preview at a
//! point and normalised time shows what Play shows there.
use super::Error;
use crate::strings::Text;
use rot_scene::{
    apply_blended_motion_poses, blend_space::BlendSpace, hold_in_place, AnimatorEvent,
    AnimatorStateMachine, BlendedPoseScratch, Clip, MotionPoseSample, Planar, PoseSample, RootClip,
    Transform,
};
use std::collections::{BTreeMap, HashMap, HashSet};

fn unavailable() -> Error {
    (
        "stale_preview",
        Text::AnimatorPreviewSourceUnavailable.plain().into(),
    )
}

fn clip_unavailable() -> Error {
    (
        "clip_unavailable",
        Text::AnimatorClipUnavailable.plain().into(),
    )
}

/// A state's clips and positions, decoded before the preview's nodes exist.
pub(super) struct Prepared<'a> {
    clips: Vec<(&'a str, Clip)>,
    space: BlendSpace,
    point: [f32; 2],
    events: Vec<AnimatorEvent>,
    root_node: Option<&'a str>,
}

impl<'a> Prepared<'a> {
    pub(super) fn new(
        store: &rot_assets::AssetStore,
        machine: Option<&'a AnimatorStateMachine>,
        state: &str,
        root_node: Option<&'a str>,
    ) -> Result<Self, Error> {
        let machine = machine.ok_or_else(unavailable)?;
        let state = machine
            .states
            .iter()
            .find(|candidate| candidate.name == state)
            .ok_or_else(unavailable)?;
        let blend = state.blend.as_ref().ok_or_else(unavailable)?;
        let space = blend.space().ok_or_else(unavailable)?.map_err(|_| {
            (
                "invalid_arguments",
                Text::AnimatorBlendPositionTaken.plain().into(),
            )
        })?;
        let default = |name: Option<&str>| match name.and_then(|name| machine.parameters.get(name))
        {
            Some(rot_scene::AnimatorParam::Float { default }) => *default,
            _ => 0.0,
        };
        let clips = blend
            .children
            .iter()
            .map(|child| {
                let bytes = store.clip(&child.clip).ok_or_else(clip_unavailable)?;
                let clip =
                    Clip::decode(bytes).map_err(|error| ("clip_unavailable", error.to_string()))?;
                Ok((child.clip.as_str(), clip))
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            clips,
            space,
            point: [
                default(Some(&blend.parameter)),
                default(blend.parameter_y.as_deref()),
            ],
            events: state.events.clone(),
            root_node,
        })
    }

    pub(super) fn first_clip(&self) -> &str {
        self.clips[0].0
    }

    /// The objects the clips drive.
    pub(super) fn targets<'t>(
        &self,
        targets: &'t BTreeMap<String, String>,
    ) -> Result<HashSet<&'t str>, Error> {
        self.clips
            .iter()
            .flat_map(|(_, clip)| clip.tracks())
            .map(|track| {
                targets
                    .get(&track.node)
                    .map(String::as_str)
                    .ok_or(("invalid_clip", Text::AnimatorMissingTargets.plain().into()))
            })
            .collect()
    }

    /// Bind each clip's tracks to the preview's nodes.
    pub(super) fn resolve(
        self,
        targets: &BTreeMap<String, String>,
        nodes: &HashMap<&str, usize>,
        authored: &[Transform],
    ) -> Result<(BlendPoses, Vec<AnimatorEvent>), Error> {
        let node_of = |path: &str| {
            targets
                .get(path)
                .and_then(|id| nodes.get(id.as_str()))
                .copied()
        };
        let mut touched = Vec::new();
        let mut clips = Vec::with_capacity(self.clips.len());
        for (_, clip) in self.clips {
            let tracks = clip
                .tracks()
                .iter()
                .enumerate()
                .map(|(index, track)| {
                    node_of(&track.node)
                        .map(|node| (index, node))
                        .ok_or(("invalid_clip", Text::AnimatorMissingTargets.plain().into()))
                })
                .collect::<Result<Vec<_>, Error>>()?;
            touched.extend(tracks.iter().map(|&(_, node)| node));
            let root = self.root_node.and_then(|path| {
                let node = node_of(path)?;
                Some((RootClip::resolve(&clip, path, &authored[node]), node))
            });
            clips.push(BlendClip { clip, tracks, root });
        }
        touched.sort_unstable();
        touched.dedup();
        let local = touched
            .iter()
            .enumerate()
            .map(|(local, &node)| (node, local))
            .collect();
        let mut poses = BlendPoses {
            clips,
            space: self.space,
            point: self.point,
            weights: Vec::new(),
            touched,
            local,
            authored: authored.to_vec(),
            key_times: Vec::new(),
        };
        poses.set_point(self.point);
        Ok((poses, self.events))
    }
}

struct BlendClip {
    clip: Clip,
    tracks: Vec<(usize, usize)>,
    root: Option<(RootClip, usize)>,
}

pub(super) struct BlendPoses {
    clips: Vec<BlendClip>,
    space: BlendSpace,
    point: [f32; 2],
    /// Each clip's weight at the point, in child order.
    weights: Vec<f64>,
    /// Preview nodes the clips drive, and each one's index among them.
    touched: Vec<usize>,
    local: HashMap<usize, usize>,
    authored: Vec<Transform>,
    /// Each clip's key times, in the blend's seconds at the point.
    key_times: Vec<Vec<f32>>,
}

impl BlendPoses {
    pub(super) fn point(&self) -> [f32; 2] {
        self.point
    }

    pub(super) fn set_point(&mut self, point: [f32; 2]) {
        self.point = point;
        self.space.weights(point.map(f64::from), &mut self.weights);
        let duration = f64::from(self.duration());
        self.key_times = self
            .clips
            .iter()
            .zip(&self.weights)
            .filter(|(_, weight)| **weight > 0.0)
            .flat_map(|(clip, _)| {
                let length = f64::from(clip.clip.duration());
                clip.clip.tracks().iter().map(move |track| {
                    track
                        .times
                        .iter()
                        .map(|time| (f64::from(*time) / length * duration) as f32)
                        .collect()
                })
            })
            .collect();
    }

    /// The length of one loop at the point: the clips' lengths, weighted.
    pub(super) fn duration(&self) -> f32 {
        self.clips
            .iter()
            .zip(&self.weights)
            .map(|(clip, weight)| f64::from(clip.clip.duration()) * weight)
            .sum::<f64>() as f32
    }

    pub(super) fn key_times(&self) -> &[Vec<f32>] {
        &self.key_times
    }

    /// Pose the nodes at a normalised time, as Play poses this state's motion.
    pub(super) fn sample(
        &self,
        phase: f64,
        locals: &mut [Transform],
    ) -> Result<(), rot_scene::SceneError> {
        let phase = phase.clamp(0.0, 1.0);
        let samples = self.clips.iter().zip(&self.weights).map(|(clip, weight)| {
            (
                PoseSample {
                    clip: &clip.clip,
                    tracks: &clip.tracks,
                    seconds: phase * f64::from(clip.clip.duration()),
                    looping: false,
                },
                *weight,
            )
        });
        let motion = MotionPoseSample::weighted(samples).expect("a clip has weight");
        let mut scratch = BlendedPoseScratch::default();
        apply_blended_motion_poses(
            &self.authored,
            &self.touched,
            &self.local,
            None,
            motion,
            1.0,
            &mut scratch,
            locals,
        )?;
        // With Root Motion the root bone is held where the clips start, as in Play.
        let mut rest = Planar::IDENTITY;
        let mut root_node = None;
        for (clip, weight) in self.clips.iter().zip(&self.weights) {
            if let Some((root, node)) = &clip.root {
                if *weight > 0.0 {
                    rest.add_weighted(root.start(), *weight);
                }
                root_node = Some(*node);
            }
        }
        if let Some(node) = root_node {
            hold_in_place(&mut locals[node], rest);
        }
        Ok(())
    }
}

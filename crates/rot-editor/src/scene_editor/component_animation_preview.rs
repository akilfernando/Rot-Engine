//! Scene-only sampling of an Animator clip, with authored event markers, or
//! of a Timeline's tracks.
use super::super::component_animator_motion::{option, picker};
use super::ComponentWorkspace;
use crate::{scene_editor::component_shapes, strings::Text, ui_kit};
use eframe::egui;
use glam::{DMat4, DQuat, EulerRot};
use rot_render::component_preview::ComponentPreview;
use rot_scene::{
    component_scene::{Component, ComponentInstance, ComponentScene},
    sorting_layers::SortingLayers,
    timeline::{Timeline, TimelineClip, TimelineTrack},
    timeline_preview::{pose_clips, PreviewClip},
    timeline_property::{self, ResolvedProperty, TimelinePropertyTrack, TimelineValue},
    AnimatorEvent, AnimatorStateMachine, Clip, Transform,
};
use std::{
    cell::Cell,
    collections::{BTreeSet, HashMap, HashSet},
};

type Error = (&'static str, String);

#[derive(Clone, Copy)]
pub(in crate::scene_editor) enum PreviewKey {
    Previous,
    Next,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct AdjacentKeys {
    previous: Option<f32>,
    next: Option<f32>,
}

impl AdjacentKeys {
    #[cfg(test)]
    fn at(clip: &Clip, seconds: f32) -> Self {
        Self::around(
            clip.tracks().iter().map(|track| track.times.as_slice()),
            seconds,
        )
    }

    /// The nearest key before and after a time, over every track's rising times.
    fn around<'a>(tracks: impl Iterator<Item = &'a [f32]>, seconds: f32) -> Self {
        let mut adjacent = Self::default();
        for times in tracks {
            let index = times.partition_point(|&time| time < seconds);
            if let Some(previous) = index.checked_sub(1).map(|index| times[index]) {
                adjacent.previous = Some(
                    adjacent
                        .previous
                        .map_or(previous, |best| best.max(previous)),
                );
            }
            // The clip validates strictly increasing times within each track.
            let after = index + usize::from(times.get(index) == Some(&seconds));
            if let Some(&next) = times.get(after) {
                adjacent.next = Some(adjacent.next.map_or(next, |best| best.min(next)));
            }
        }
        adjacent
    }

    fn get(self, key: PreviewKey) -> Option<f32> {
        match key {
            PreviewKey::Previous => self.previous,
            PreviewKey::Next => self.next,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::scene_editor) enum PreviewSource {
    #[default]
    Binding,
    State {
        name: String,
        child: Option<String>,
    },
    /// A state's two-parameter Blend Tree at the preview's blend point.
    Blend {
        name: String,
    },
}

impl PreviewSource {
    fn resolve<'a>(
        &self,
        binding_clip: &'a str,
        machine: Option<&'a AnimatorStateMachine>,
    ) -> Option<(&'a str, Vec<AnimatorEvent>)> {
        let (name, child) = match self {
            Self::Binding => return Some((binding_clip, Vec::new())),
            Self::Blend { .. } => return None,
            Self::State { name, child } => (name, child),
        };
        let state = machine?.states.iter().find(|state| state.name == *name)?;
        let clip = match (&state.blend, child) {
            (None, None) => state.clip.as_str(),
            (Some(blend), Some(id)) => blend
                .children
                .iter()
                .find(|child| child.clip == *id)?
                .clip
                .as_str(),
            _ => return None,
        };
        let events = state
            .events
            .iter()
            .filter(|event| event.clip.as_deref().is_none_or(|id| id == clip))
            .cloned()
            .collect();
        Some((clip, events))
    }
}

#[derive(Clone, Copy)]
pub(in crate::scene_editor) struct PreviewControls<'a> {
    pub(in crate::scene_editor) component_id: &'a str,
    seconds: f32,
    duration: f32,
    adjacent: AdjacentKeys,
    source: &'a PreviewSource,
    events: &'a [AnimatorEvent],
    reveal_controls: &'a Cell<bool>,
    /// A two-parameter preview's state and blend point.
    pub(in crate::scene_editor) blend: Option<(&'a str, [f32; 2])>,
}

impl PreviewControls<'_> {
    /// The previewed time, in seconds.
    pub(in crate::scene_editor) fn seconds(&self) -> f32 {
        self.seconds
    }
}

pub(super) struct AnimationPreview {
    revision: u64,
    asset_revision: u64,
    pub(super) owner_id: String,
    pub(super) component_id: String,
    clip_id: String,
    source: PreviewSource,
    events: Vec<AnimatorEvent>,
    #[cfg_attr(not(any(unix, windows)), allow(dead_code))]
    model_hash: String,
    poses: Poses,
    has_spots: bool,
    nodes: Vec<Node>,
    pub(super) projection: ComponentPreview,
    pub(super) seconds: f32,
    adjacent: AdjacentKeys,
    reveal_controls: Cell<bool>,
    /// A Timeline's keyed fields, shown on a private copy of the scene.
    values: Option<Box<Values>>,
    /// An Animation Player's clip file (asset ID, hash) the poses came from.
    clip_file: Option<(String, String)>,
}

/// A private copy of the scene that a Timeline's property tracks write to
/// at each previewed time, and how the Scene view draws it. The session's
/// scene is never written.
struct Values {
    tracks: Vec<(TimelinePropertyTrack, ResolvedProperty)>,
    scene: ComponentScene,
    hidden: BTreeSet<String>,
    /// Left out by Isolate Selection: drawn not at all, lights kept.
    lights_only: BTreeSet<String>,
    locked: BTreeSet<String>,
    layers: SortingLayers,
    /// The project's meshes, for Path Meshes that follow the ground.
    meshes: rot_scene::path_mesh::MeshMap,
    /// Prefab Mode: Lit sprites without a Light 2D keep their colours.
    in_prefab: bool,
    /// Owner index, component index, field and value at the previewed time.
    shown: Vec<(usize, usize, String, TimelineValue)>,
}

impl Values {
    /// Write each track's value at a time and project the copy again.
    fn sample(&mut self, seconds: f32) -> Result<ComponentPreview, Error> {
        self.shown.clear();
        for (track, found) in &self.tracks {
            let Some(value) = track.sample(seconds, found.field) else {
                continue;
            };
            let component = &mut self.scene.objects[found.owner].components[found.component];
            timeline_property::write_field(component, &track.field, &value)
                .map_err(|error| ("preview_unavailable", error.to_string()))?;
            self.shown
                .push((found.owner, found.component, track.field.clone(), value));
        }
        rot_render::component_preview::project_editor_keeping_lights(
            &self.scene,
            &self.hidden,
            &self.lights_only,
            self.locked.clone(),
            &self.layers,
        )
        .and_then(|(mut projection, _)| {
            projection.set_ground(&self.scene, &self.meshes)?;
            Ok(if self.in_prefab {
                projection.with_own_sprite_colors()
            } else {
                projection
            })
        })
        .map_err(|error| ("preview_unavailable", error.to_string()))
    }
}

/// A component of the selected object as the Inspector draws it during a
/// preview, and as it was saved.
pub(super) struct ShownComponent {
    index: usize,
    saved: ComponentInstance,
    shown: ComponentInstance,
    fields: Vec<String>,
}

/// What poses the previewed objects.
enum Poses {
    /// An imported clip; each channel drives a node. With Root Motion the
    /// root bone is held in place, as in Play, and nothing else moves.
    Clip {
        clip: Clip,
        channels: Vec<(usize, usize)>,
        root: Option<(rot_scene::RootClip, usize)>,
        /// The blend shapes its weight tracks move.
        shapes: Vec<component_shapes::ClipShape>,
    },
    /// A Timeline; each track drives a node with the pose Play will use,
    /// and each clip shown poses its Animator's bones as Play does.
    Timeline {
        tracks: Vec<(TimelineTrack, usize)>,
        key_times: Vec<Vec<f32>>,
        duration: f32,
        entries: Vec<TimelineClip>,
        clips: Vec<PreviewClip>,
    },
    /// A two-parameter Blend Tree at a blend point, posed as Play poses it.
    Blend(Box<blend::BlendPoses>),
}

impl Poses {
    fn duration(&self) -> f32 {
        match self {
            Self::Clip { clip, .. } => clip.duration(),
            Self::Timeline { duration, .. } => *duration,
            Self::Blend(blend) => blend.duration(),
        }
    }

    fn adjacent(&self, seconds: f32) -> AdjacentKeys {
        match self {
            Self::Blend(blend) => {
                AdjacentKeys::around(blend.key_times().iter().map(Vec::as_slice), seconds)
            }
            Self::Clip { clip, .. } => {
                let poses = clip.tracks().iter().map(|track| track.times.as_slice());
                let shapes = clip.shapes().iter().map(|track| track.times.as_slice());
                AdjacentKeys::around(poses.chain(shapes), seconds)
            }
            Self::Timeline { key_times, .. } => {
                AdjacentKeys::around(key_times.iter().map(Vec::as_slice), seconds)
            }
        }
    }

    /// Write each driven node's local transform at a time.
    fn sample(&self, seconds: f32, nodes: &mut [Node]) -> Result<(), Error> {
        match self {
            Self::Clip {
                clip,
                channels,
                root,
                ..
            } => {
                for &(channel, node) in channels {
                    clip.sample_channel(channel, seconds, &mut nodes[node].local)
                        .map_err(|error| ("invalid_clip", error.to_string()))?;
                }
                if let Some((root, node)) = root {
                    rot_scene::hold_in_place(&mut nodes[*node].local, root.start());
                }
            }
            Self::Timeline {
                tracks,
                entries,
                clips,
                ..
            } => {
                for (track, node) in tracks {
                    if let Some(pose) = track.sample(seconds) {
                        nodes[*node].local = pose;
                    }
                }
                if !clips.is_empty() {
                    let mut locals: Vec<Transform> =
                        nodes.iter().map(|node| node.local.clone()).collect();
                    pose_clips(entries, clips, f64::from(seconds), &mut locals)
                        .map_err(|error| ("invalid_clip", error.to_string()))?;
                    for (node, local) in nodes.iter_mut().zip(locals) {
                        node.local = local;
                    }
                }
            }
            Self::Blend(blend) => {
                let phase = if blend.duration() > 0.0 {
                    f64::from(seconds) / f64::from(blend.duration())
                } else {
                    0.0
                };
                let mut locals: Vec<Transform> =
                    nodes.iter().map(|node| node.local.clone()).collect();
                blend
                    .sample(phase, &mut locals)
                    .map_err(|error| ("invalid_clip", error.to_string()))?;
                for (node, local) in nodes.iter_mut().zip(locals) {
                    node.local = local;
                }
            }
        }
        Ok(())
    }
}

#[path = "component_blend_preview.rs"]
mod blend;

struct Node {
    object_index: usize,
    parent: Option<usize>,
    parent_world: DMat4,
    parent_rotation: DQuat,
    authored: Transform,
    local: Transform,
    world: DMat4,
    rotation: DQuat,
    draws: Vec<usize>,
    lights: Vec<(String, bool)>,
}

fn euler(transform: &Transform) -> DQuat {
    let [x, y, z] = transform.rotation.map(f64::from);
    DQuat::from_euler(EulerRot::ZYX, z, y, x)
}

impl AnimationPreview {
    pub(super) fn preview_worlds(&self) -> impl Iterator<Item = (usize, DMat4)> + '_ {
        self.nodes
            .iter()
            .map(|node| (node.object_index, node.world))
    }

    fn prepare(
        editor: &ComponentWorkspace,
        owner_id: &str,
        component_id: &str,
        source: PreviewSource,
    ) -> Result<Self, Error> {
        let scene = editor.session.scene();
        let (owner_index, owner) = scene
            .objects
            .iter()
            .enumerate()
            .find(|(_, object)| object.id == owner_id)
            .ok_or((
                "object_not_found",
                "Choose an existing Animator owner.".into(),
            ))?;
        let component = owner
            .components
            .iter()
            .find(|component| component.id == component_id)
            .ok_or((
                "component_not_found",
                "Choose an exact Animator component.".into(),
            ))?;
        if !component.enabled || !owner.enabled {
            return Err((
                "animation_disabled",
                "Enable the component and its owner to preview.".into(),
            ));
        }

        let mut ancestor = editor.parents[owner_index];
        while let Some(index) = ancestor {
            if !scene.objects[index].enabled {
                return Err((
                    "animation_disabled",
                    "Enable the owner's ancestors to preview.".into(),
                ));
            }
            ancestor = editor.parents[index];
        }
        let base = editor
            .preview
            .as_ref()
            .map_err(|error| ("preview_unavailable", error.to_string()))?;

        // What will pose the objects, and which objects it names.
        enum Prepared<'a> {
            Clip {
                clip: Clip,
                clip_id: &'a str,
                events: Vec<AnimatorEvent>,
                model_hash: String,
                asset_revision: u64,
                targets: &'a std::collections::BTreeMap<String, String>,
                root_node: Option<&'a str>,
            },
            Timeline(&'a Timeline),
            Blend {
                prepared: blend::Prepared<'a>,
                model_hash: String,
                asset_revision: u64,
                targets: &'a std::collections::BTreeMap<String, String>,
            },
        }
        // An Animation Player previews its clip resolved on its object, as
        // Play would run it.
        let (player_timeline, clip_file) = match &component.kind {
            Component::AnimationPlayer(player) => {
                let unavailable = || {
                    (
                        "clip_unavailable",
                        "Choose a readable Animation Clip to preview.".to_owned(),
                    )
                };
                let file = editor
                    .animation_clip_files
                    .get(&player.clip)
                    .ok_or_else(unavailable)?;
                let clip = rot_scene::animation_clip::AnimationClip::read_json(&file.bytes)
                    .map_err(|_| unavailable())?;
                (
                    Some(clip.resolve(player, owner).timeline),
                    Some((file.id.clone(), file.hash.clone())),
                )
            }
            // A Timeline that plays a Timeline file previews the file bound
            // to this scene, as Play resolves it.
            Component::Timeline(timeline) if !timeline.sequence.is_empty() => (
                Some(
                    rot_scene::timeline_sequence::resolve_timeline(
                        timeline,
                        &editor.timeline_sequences,
                        &scene.objects,
                        &owner.id,
                    )
                    .timeline,
                ),
                editor
                    .timeline_files
                    .get(&timeline.sequence)
                    .map(|file| (file.id.clone(), file.hash.clone())),
            ),
            _ => (None, None),
        };
        let prepared = match &component.kind {
            Component::AnimationPlayer(_) => {
                let timeline = player_timeline.as_ref().expect("resolved above");
                if timeline.tracks.is_empty()
                    && timeline.property_tracks.is_empty()
                    && timeline.clips.is_empty()
                {
                    return Err((
                        "animation_disabled",
                        "Add keys that change something to the clip to preview it.".into(),
                    ));
                }
                Prepared::Timeline(timeline)
            }
            Component::Animator {
                binding,
                state_machine,
                root_motion,
                ..
            } => {
                let store = editor
                    .assets
                    .as_ref()
                    .ok_or(("assets_loading", "Wait for project assets.".into()))?;
                if let PreviewSource::Blend { name } = &source {
                    let prepared = blend::Prepared::new(
                        store,
                        state_machine.as_ref(),
                        name,
                        root_motion.as_ref().map(|root| root.node.as_str()),
                    )?;
                    let (model, _) = store.clip_owner(prepared.first_clip()).ok_or((
                        "clip_unavailable",
                        Text::AnimatorClipUnavailable.plain().into(),
                    ))?;
                    Prepared::Blend {
                        model_hash: model.hash.clone(),
                        prepared,
                        asset_revision: store.revision(),
                        targets: &binding.targets,
                    }
                } else {
                    let (clip_id, events) = source
                        .resolve(&binding.clip, state_machine.as_ref())
                        .ok_or((
                        "stale_preview",
                        Text::AnimatorPreviewSourceUnavailable.plain().into(),
                    ))?;
                    let (model, _) = store.clip_owner(clip_id).ok_or((
                        "clip_unavailable",
                        Text::AnimatorClipUnavailable.plain().into(),
                    ))?;
                    let bytes = store.clip(clip_id).ok_or((
                        "clip_unavailable",
                        Text::AnimatorClipUnavailable.plain().into(),
                    ))?;
                    Prepared::Clip {
                        clip: Clip::decode(bytes)
                            .map_err(|error| ("clip_unavailable", error.to_string()))?,
                        clip_id,
                        events,
                        model_hash: model.hash.clone(),
                        asset_revision: store.revision(),
                        targets: &binding.targets,
                        root_node: root_motion.as_ref().map(|root| root.node.as_str()),
                    }
                }
            }
            Component::Timeline(timeline) => {
                let timeline = player_timeline.as_ref().unwrap_or(timeline);
                if timeline.tracks.is_empty()
                    && timeline.property_tracks.is_empty()
                    && timeline.clips.is_empty()
                {
                    return Err((
                        "animation_disabled",
                        "Add a track to the Timeline to preview it.".into(),
                    ));
                }
                Prepared::Timeline(timeline)
            }
            _ => {
                return Err((
                    "invalid_arguments",
                    "Choose an Animator, Timeline or Animation Player component.".into(),
                ))
            }
        };
        let tracked: HashSet<&str> = match &prepared {
            Prepared::Clip { clip, targets, .. } => clip
                .tracks()
                .iter()
                .map(|track| {
                    targets
                        .get(&track.node)
                        .map(String::as_str)
                        .ok_or(("invalid_clip", Text::AnimatorMissingTargets.plain().into()))
                })
                .collect::<Result<_, _>>()?,
            // A clip drives the bones its Animator places.
            Prepared::Timeline(timeline) => timeline
                .tracks
                .iter()
                .map(|track| track.target.as_str())
                .chain(timeline.clips.iter().flat_map(|clip| {
                    scene
                        .objects
                        .iter()
                        .flat_map(|object| &object.components)
                        .filter(|component| component.id == clip.animator)
                        .filter_map(|component| match &component.kind {
                            Component::Animator { binding, .. } => Some(binding),
                            _ => None,
                        })
                        .flat_map(|binding| binding.targets.values().map(String::as_str))
                }))
                .collect(),
            Prepared::Blend {
                prepared, targets, ..
            } => prepared.targets(targets)?,
        };
        let mut nodes = Vec::<Node>::new();
        let mut indexed = HashMap::new();
        for &(index, _) in &editor.rows {
            let object = &scene.objects[index];
            let parent_index = editor.parents[index];
            let parent = parent_index
                .and_then(|parent| indexed.get(scene.objects[parent].id.as_str()).copied());
            if parent.is_none() && !tracked.contains(object.id.as_str()) {
                continue;
            }
            indexed.insert(object.id.as_str(), nodes.len());
            let parent_world = if parent.is_none() {
                parent_index.map_or(DMat4::IDENTITY, |index| editor.preview_world[index])
            } else {
                DMat4::IDENTITY
            };
            let lights = object
                .components
                .iter()
                .filter_map(|component| {
                    let Component::Light { kind, .. } = &component.kind else {
                        return None;
                    };
                    base.scene()
                        .lighting
                        .light(&component.id)
                        .map(|_| (component.id.clone(), kind.is_turned()))
                })
                .collect();
            nodes.push(Node {
                object_index: index,
                parent,
                parent_world,
                parent_rotation: DQuat::IDENTITY,
                authored: object.transform.clone(),
                local: object.transform.clone(),
                world: DMat4::IDENTITY,
                rotation: DQuat::IDENTITY,
                draws: Vec::new(),
                lights,
            });
        }
        for (row, draw) in base.scene().objects.iter().enumerate() {
            if let Some(&index) = indexed.get(draw.id.as_str()) {
                nodes[index].draws.push(row);
            }
        }
        let has_spots = nodes
            .iter()
            .any(|node| node.lights.iter().any(|(_, spot)| *spot));
        if has_spots {
            for &(index, _) in &editor.rows {
                if let Some(&node) = indexed.get(scene.objects[index].id.as_str()) {
                    if nodes[node].parent.is_none() {
                        nodes[node].parent_rotation = editor.parents[index]
                            .map_or(DQuat::IDENTITY, |parent| {
                                scene.world_rotation(parent, &editor.parents)
                            });
                    }
                }
            }
        }
        let values = match &prepared {
            Prepared::Timeline(timeline) if !timeline.property_tracks.is_empty() => {
                let tracks = timeline_property::resolve_all(scene, timeline);
                (!tracks.is_empty()).then(|| {
                    let mut hidden = BTreeSet::new();
                    let mut lights_only = BTreeSet::new();
                    let mut locked = BTreeSet::new();
                    for (index, flags) in editor.view_flags.iter().enumerate() {
                        let id = &scene.objects[index].id;
                        if flags.eye {
                            hidden.insert(id.clone());
                        } else if flags.hidden {
                            lights_only.insert(id.clone());
                        }
                        if flags.locked {
                            locked.insert(id.clone());
                        }
                    }
                    Box::new(Values {
                        in_prefab: editor.prefab_stage.is_some(),
                        tracks,
                        scene: scene.clone(),
                        hidden,
                        lights_only,
                        locked,
                        layers: editor.physics_settings.sorting_layers().clone(),
                        meshes: editor.meshes.clone(),
                        shown: Vec::new(),
                    })
                })
            }
            _ => None,
        };
        let (poses, clip_id, events, model_hash, asset_revision) = match prepared {
            Prepared::Clip {
                clip,
                clip_id,
                events,
                model_hash,
                asset_revision,
                targets,
                root_node,
            } => {
                let channels = clip
                    .tracks()
                    .iter()
                    .enumerate()
                    .map(|(channel, track)| {
                        indexed
                            .get(targets[&track.node].as_str())
                            .copied()
                            .map(|node| (channel, node))
                            .ok_or(("invalid_clip", Text::AnimatorMissingTargets.plain().into()))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let root = root_node.and_then(|path| {
                    let node = *indexed.get(targets.get(path)?.as_str())?;
                    let authored = &nodes[node].authored;
                    Some((rot_scene::RootClip::resolve(&clip, path, authored), node))
                });
                (
                    Poses::Clip {
                        shapes: component_shapes::clip_shapes(
                            &clip,
                            targets,
                            scene,
                            &editor.parents,
                            &editor.meshes,
                        ),
                        clip,
                        channels,
                        root,
                    },
                    clip_id.to_owned(),
                    events,
                    model_hash,
                    asset_revision,
                )
            }
            Prepared::Timeline(timeline) => (
                Poses::Timeline {
                    // A clip the project cannot read, or one whose bones are
                    // hidden, poses nothing.
                    clips: PreviewClip::resolve_all(
                        scene,
                        timeline,
                        &|id| {
                            let bytes = editor.assets.as_ref()?.clip(id)?;
                            Clip::decode(bytes).ok().map(std::sync::Arc::new)
                        },
                        &|id| indexed.get(id).copied(),
                        &|node| nodes[node].authored.clone(),
                    ),
                    entries: timeline.clips.clone(),
                    // A target that is hidden has no node and is left alone.
                    tracks: timeline
                        .tracks
                        .iter()
                        .filter_map(|track| {
                            Some((track.clone(), *indexed.get(track.target.as_str())?))
                        })
                        .collect(),
                    key_times: timeline
                        .tracks
                        .iter()
                        .map(|track| track.keys.iter().map(|key| key.time).collect())
                        .chain(
                            timeline
                                .property_tracks
                                .iter()
                                .map(|track| track.keys.iter().map(|key| key.time).collect()),
                        )
                        .chain(
                            timeline
                                .clips
                                .iter()
                                .map(|clip| vec![clip.time, clip.time + clip.length]),
                        )
                        .collect(),
                    duration: timeline.duration,
                },
                String::new(),
                Vec::new(),
                String::new(),
                // Clips are read from the project's assets, so the poses
                // follow them; tracks are in the scene alone.
                if timeline.clips.is_empty() {
                    0
                } else {
                    editor
                        .assets
                        .as_ref()
                        .map_or(0, rot_assets::AssetStore::revision)
                },
            ),
            Prepared::Blend {
                prepared,
                model_hash,
                asset_revision,
                targets,
            } => {
                let authored: Vec<Transform> =
                    nodes.iter().map(|node| node.authored.clone()).collect();
                let (poses, events) = prepared.resolve(targets, &indexed, &authored)?;
                (
                    Poses::Blend(Box::new(poses)),
                    String::new(),
                    events,
                    model_hash,
                    asset_revision,
                )
            }
        };
        Ok(Self {
            revision: editor.session.revision(),
            asset_revision,
            owner_id: owner_id.into(),
            component_id: component_id.into(),
            clip_id,
            source,
            events,
            model_hash,
            poses,
            has_spots,
            nodes,
            projection: base.clone(),
            seconds: f32::NAN,
            adjacent: AdjacentKeys::default(),
            reveal_controls: Cell::new(false),
            values,
            clip_file,
        })
    }

    fn matches(&self, editor: &ComponentWorkspace) -> bool {
        // A Timeline's tracks are in the scene; a model clip, its own or a
        // Timeline's, depends on assets.
        self.revision == editor.session.revision()
            && self.clip_file.as_ref().is_none_or(|(id, hash)| {
                editor
                    .animation_clip_files
                    .get(id)
                    .or_else(|| editor.timeline_files.get(id))
                    .is_some_and(|file| &file.hash == hash)
            })
            && match &self.poses {
                Poses::Timeline { entries, .. } => {
                    entries.is_empty()
                        || editor
                            .assets
                            .as_ref()
                            .map_or(0, rot_assets::AssetStore::revision)
                            == self.asset_revision
                }
                Poses::Clip { .. } | Poses::Blend(_) => editor
                    .assets
                    .as_ref()
                    .is_some_and(|store| store.revision() == self.asset_revision),
            }
    }

    /// The blend point of a two-parameter preview: its state and point.
    pub(super) fn blend_point(&self) -> Option<(&str, [f32; 2])> {
        let (PreviewSource::Blend { name }, Poses::Blend(blend)) = (&self.source, &self.poses)
        else {
            return None;
        };
        Some((name, blend.point()))
    }

    /// Move a two-parameter preview's blend point, keeping its normalised time.
    fn set_blend_point(&mut self, point: [f32; 2]) -> Result<bool, Error> {
        let Poses::Blend(blend) = &mut self.poses else {
            return Err((
                "stale_preview",
                Text::AnimatorPreviewSourceUnavailable.plain().into(),
            ));
        };
        if !point.iter().all(|value| value.is_finite()) || blend.point() == point {
            return Ok(false);
        }
        let phase = if blend.duration() > 0.0 && self.seconds.is_finite() {
            f64::from(self.seconds) / f64::from(blend.duration())
        } else {
            0.0
        };
        blend.set_point(point);
        let seconds = (phase * f64::from(blend.duration())).min(f64::from(blend.duration()));
        self.seconds = f32::NAN;
        self.seek(seconds)
    }

    fn seek(&mut self, seconds: f64) -> Result<bool, Error> {
        if !(0.0..=f64::from(self.poses.duration())).contains(&seconds) {
            return Err((
                "invalid_arguments",
                "Enter a time from zero through the duration.".into(),
            ));
        }
        let seconds = seconds as f32;
        if self.seconds == seconds {
            return Ok(false);
        }
        for node in &mut self.nodes {
            node.local.clone_from(&node.authored);
        }
        self.poses.sample(seconds, &mut self.nodes)?;
        if let Some(values) = self.values.as_mut() {
            // Rows, lights and objects match the scene's own projection.
            self.projection = values.sample(seconds)?;
        }
        for index in 0..self.nodes.len() {
            let node = &self.nodes[index];
            let (parent_world, parent_rotation) =
                node.parent
                    .map_or((node.parent_world, node.parent_rotation), |parent| {
                        let parent = &self.nodes[parent];
                        (parent.world, parent.rotation)
                    });
            let world = parent_world * node.local.affine_matrix();
            if !world.is_finite() {
                return Err((
                    "preview_unavailable",
                    "The sampled world transform exceeds renderer precision.".into(),
                ));
            }
            let rotation = if self.has_spots {
                (parent_rotation * euler(&node.local)).normalize()
            } else {
                DQuat::IDENTITY
            };
            let node = &mut self.nodes[index];
            node.world = world;
            node.rotation = rotation;
        }
        let draws = self
            .nodes
            .iter()
            .flat_map(|node| node.draws.iter().map(|&row| (row, node.world)));
        let lights = self.nodes.iter().flat_map(|node| {
            node.lights
                .iter()
                .map(|(id, spot)| (id.as_str(), node.world, spot.then_some(node.rotation)))
        });
        self.projection
            .set_sampled_rows(draws, lights)
            .map_err(|error| ("preview_unavailable", error.to_string()))?;
        if let Poses::Clip { clip, shapes, .. } = &self.poses {
            for shape in shapes {
                let weight = shape.sample(clip, seconds);
                self.projection
                    .set_shape(&shape.component, shape.name(clip), weight);
            }
        }
        if self.projection.tracks_world_transforms() {
            self.projection
                .update_object_worlds(
                    self.nodes
                        .iter()
                        .map(|node| (node.object_index, node.world)),
                )
                .map_err(|error| ("preview_unavailable", error.to_string()))?;
        }
        self.seconds = seconds;
        self.adjacent = self.poses.adjacent(seconds);
        Ok(true)
    }

    pub(super) fn controls(&self) -> PreviewControls<'_> {
        PreviewControls {
            component_id: &self.component_id,
            seconds: self.seconds,
            duration: self.poses.duration(),
            adjacent: self.adjacent,
            source: &self.source,
            events: &self.events,
            reveal_controls: &self.reveal_controls,
            blend: self.blend_point(),
        }
    }

    /// Keyed values at the previewed time: owner index, component index,
    /// field and value.
    pub(super) fn shown_values(&self) -> &[(usize, usize, String, TimelineValue)] {
        self.values.as_ref().map_or(&[], |values| &values.shown)
    }

    #[cfg(any(unix, windows))]
    pub(super) fn observation(&self) -> serde_json::Value {
        serde_json::json!({
            "owner_id":self.owner_id, "component_id":self.component_id,
            "clip_id":self.clip_id, "model_hash":self.model_hash,
            "asset_revision":self.asset_revision.to_string(),
            "seconds":self.seconds, "duration":self.poses.duration(),
            "previous_key_seconds":self.adjacent.previous, "next_key_seconds":self.adjacent.next,
        })
    }
}

pub(in crate::scene_editor) enum PreviewEdit {
    OpenSequencer(String),
    /// Save a Timeline's track as a new Animation Clip file: component, track.
    SaveTrackAsClip(String, usize),
    /// Save a Timeline's lists as a new Timeline file and play it: component.
    SaveAsTimelineFile(String),
    Start(String),
    Seek(String, f64),
    Step(String, PreviewKey),
    Source(String, PreviewSource),
    /// Preview a state's two-parameter blend at a point: component, state, point.
    BlendPoint(String, String, [f32; 2]),
    Clear,
}

/// The Preview button that opens a preview at the start.
fn start(ui: &mut egui::Ui, component_id: &str, enabled: bool) -> Option<PreviewEdit> {
    ui.add_enabled(enabled, egui::Button::new(Text::AnimationPreview.plain()))
        .on_hover_text(Text::AnimationPreviewTip.plain())
        .clicked()
        .then(|| PreviewEdit::Start(component_id.into()))
}

/// Scene preview controls are independent of the component draft.
pub(in crate::scene_editor) fn controls(
    ui: &mut egui::Ui,
    component_id: &str,
    enabled: bool,
    active: Option<PreviewControls<'_>>,
    state_machine: Option<&AnimatorStateMachine>,
    assets: Option<&rot_assets::AssetStore>,
) -> Option<PreviewEdit> {
    let Some(active) = active else {
        return start(ui, component_id, enabled);
    };
    let source = state_machine.and_then(|machine| {
        if !machine.layers.is_empty() {
            ui.weak(Text::AnimatorLayerClipPreview.plain());
        }
        ui.add_enabled_ui(enabled, |ui| {
            preview_source_picker(ui, active.source, machine, assets)
        })
        .inner
    });
    let mut seconds = f64::from(active.seconds);
    let range = 0.0..=f64::from(active.duration);
    let sliding =
        ui_kit::property_row_with_label(ui, Text::AnimationPreviewTime.plain(), |ui, label| {
            ui.spacing_mut().slider_width = ui.available_width().max(28.0);
            let response = ui
                .add_enabled(
                    enabled,
                    egui::Slider::new(&mut seconds, range)
                        .handle_shape(egui::style::HandleShape::Circle)
                        .smart_aim(false)
                        .show_value(false),
                )
                .labelled_by(label);
            paint_event_marks(ui, &response, active.events);
            response
        });
    let (keys, typed) = key_controls(
        ui,
        component_id,
        enabled,
        active,
        &mut seconds,
        sliding.rect,
    );
    keys.or_else(|| source.map(|source| PreviewEdit::Source(component_id.into(), source)))
        .or_else(|| {
            (sliding.changed() || typed).then(|| PreviewEdit::Seek(component_id.into(), seconds))
        })
}

/// A Timeline's controls below its sheet, which takes the place of the slider.
pub(in crate::scene_editor) fn timeline_controls(
    ui: &mut egui::Ui,
    component_id: &str,
    enabled: bool,
    active: Option<PreviewControls<'_>>,
    sheet: egui::Rect,
) -> Option<PreviewEdit> {
    let Some(active) = active else {
        return start(ui, component_id, enabled);
    };
    let mut seconds = f64::from(active.seconds);
    let (keys, typed) = key_controls(ui, component_id, enabled, active, &mut seconds, sheet);
    keys.or_else(|| typed.then(|| PreviewEdit::Seek(component_id.into(), seconds)))
}

/// The typed time, then Previous Key, Next Key and Exit Preview. Returns a
/// Step or Clear edit, and whether the typed time changed.
fn key_controls(
    ui: &mut egui::Ui,
    component_id: &str,
    enabled: bool,
    active: PreviewControls<'_>,
    seconds: &mut f64,
    scrubber: egui::Rect,
) -> (Option<PreviewEdit>, bool) {
    let reveal_controls = active.reveal_controls.replace(false);
    let typing =
        ui_kit::property_row_with_label(ui, Text::AnimationPreviewSeconds.plain(), |ui, label| {
            ui.add_enabled(
                enabled,
                egui::DragValue::new(seconds)
                    .range(0.0..=f64::from(active.duration))
                    .speed(0.01)
                    .max_decimals(6),
            )
            .labelled_by(label)
        });
    let key_row = ui.horizontal_wrapped(|ui| {
        let previous = ui
            .add_enabled(
                enabled && active.adjacent.previous.is_some(),
                egui::Button::new(Text::AnimationPreviewPreviousKey.plain()),
            )
            .on_hover_text(Text::AnimationPreviewPreviousKeyTip.plain());
        let next = ui
            .add_enabled(
                enabled && active.adjacent.next.is_some(),
                egui::Button::new(Text::AnimationPreviewNextKey.plain()),
            )
            .on_hover_text(Text::AnimationPreviewNextKeyTip.plain());
        let exit = ui
            .button(Text::AnimationPreviewExit.plain())
            .on_hover_text(Text::AnimationPreviewExitTip.plain());
        for response in [&previous, &next, &exit] {
            if response.gained_focus() {
                response.scroll_to_me(None);
            }
        }
        (previous.clicked(), next.clicked(), exit.clicked())
    });
    if reveal_controls {
        ui.scroll_to_rect(
            scrubber.union(typing.rect).union(key_row.response.rect),
            None,
        );
    }
    let (previous, next, exit) = key_row.inner;
    let edit = if exit {
        Some(PreviewEdit::Clear)
    } else if previous || next {
        let key = if previous {
            PreviewKey::Previous
        } else {
            PreviewKey::Next
        };
        Some(PreviewEdit::Step(component_id.into(), key))
    } else {
        None
    };
    (edit, typing.changed())
}

fn preview_source_picker(
    ui: &mut egui::Ui,
    source: &PreviewSource,
    machine: &AnimatorStateMachine,
    assets: Option<&rot_assets::AssetStore>,
) -> Option<PreviewSource> {
    let active_state = match source {
        PreviewSource::Binding => None,
        PreviewSource::State { name, .. } | PreviewSource::Blend { name } => Some(name.as_str()),
    };
    let model_clip = Text::AnimatorPreviewModelClip.plain();
    let mut selected = None;
    picker(
        ui,
        "preview_state",
        Text::AnimatorPreviewState,
        active_state.unwrap_or(model_clip),
        |ui| {
            if option(ui, active_state.is_none(), model_clip) {
                if active_state.is_some() {
                    selected = Some(PreviewSource::Binding);
                }
                return true;
            }
            for state in &machine.states {
                let active = active_state == Some(state.name.as_str());
                if option(ui, active, &state.name) {
                    if !active {
                        let two = state
                            .blend
                            .as_ref()
                            .is_some_and(|blend| blend.parameter_y.is_some());
                        selected = Some(if two {
                            PreviewSource::Blend {
                                name: state.name.clone(),
                            }
                        } else {
                            PreviewSource::State {
                                name: state.name.clone(),
                                child: state
                                    .blend
                                    .as_ref()
                                    .and_then(|blend| blend.children.first())
                                    .map(|child| child.clip.clone()),
                            }
                        });
                    }
                    return true;
                }
            }
            false
        },
    );
    let child = match source {
        PreviewSource::State {
            name,
            child: Some(id),
        } => Some((name, Some(id))),
        PreviewSource::Blend { name } => Some((name, None)),
        _ => None,
    };
    if let Some((name, id)) = child {
        let blend = machine
            .states
            .iter()
            .find(|state| state.name == *name)
            .and_then(|state| state.blend.as_ref());
        if let Some(blend) = blend {
            let display_name = |id: &str| {
                assets.and_then(|store| store.clip_owner(id)).map_or(
                    Text::AnimatorPreviewSourceUnavailable.plain(),
                    |(_, name)| name,
                )
            };
            let whole = Text::AnimatorPreviewBlend.plain();
            picker(
                ui,
                "preview_child",
                Text::AnimatorPreviewChild,
                id.map_or(whole, |id| display_name(id)),
                |ui| {
                    if blend.parameter_y.is_some() && option(ui, id.is_none(), whole) {
                        if id.is_some() {
                            selected = Some(PreviewSource::Blend { name: name.clone() });
                        }
                        return true;
                    }
                    let mut shown = std::collections::BTreeSet::new();
                    for child in &blend.children {
                        if shown.insert(&child.clip)
                            && option(ui, Some(&child.clip) == id, display_name(&child.clip))
                        {
                            if Some(&child.clip) != id {
                                selected = Some(PreviewSource::State {
                                    name: name.clone(),
                                    child: Some(child.clip.clone()),
                                });
                            }
                            return true;
                        }
                    }
                    false
                },
            );
        }
    }
    selected
}

fn paint_event_marks(ui: &egui::Ui, response: &egui::Response, events: &[AnimatorEvent]) {
    if events.is_empty() || !ui.is_rect_visible(response.rect) {
        return;
    }
    // egui's circular slider knob insets both endpoints by its radius.
    let radius = response.rect.height() / 2.5;
    let range = response.rect.x_range().shrink(radius);
    let bottom = response.rect.bottom();
    let stroke = egui::Stroke::new(
        ui_kit::tokens::SPACE_XXS,
        ui.visuals().selection.stroke.color,
    );
    let mut hovered = Vec::new();
    let pointer = response.hover_pos();
    for event in events {
        let x = egui::lerp(range, event.time);
        ui.painter()
            .vline(x, bottom - ui_kit::tokens::SPACE_XS..=bottom, stroke);
        if pointer.is_some_and(|pos| (pos.x - x).abs() <= ui_kit::tokens::SPACE_XS) {
            hovered.push(event.name.as_str());
        }
    }
    if !hovered.is_empty() {
        response.clone().on_hover_text(hovered.join("\n"));
    }
}

impl ComponentWorkspace {
    /// Put the previewed values on the selected object's draft so the
    /// Inspector shows them. Only a component the draft has not changed is
    /// shown this way. Hand the result to `restore_previewed_values` once the
    /// Inspector has drawn, before anything compares the draft.
    pub(super) fn show_previewed_values(&mut self) -> Vec<ShownComponent> {
        let Some(owner) = self.inspected_index else {
            return Vec::new();
        };
        let Some(preview) = self.current_animation_preview() else {
            return Vec::new();
        };
        let (Some(draft), Some(saved)) =
            (self.draft.as_ref(), self.session.scene().objects.get(owner))
        else {
            return Vec::new();
        };
        let mut shown: Vec<ShownComponent> = Vec::new();
        for (_, index, field, value) in preview
            .shown_values()
            .iter()
            .filter(|(object, ..)| *object == owner)
        {
            let (Some(part), Some(saved)) =
                (draft.components.get(*index), saved.components.get(*index))
            else {
                continue;
            };
            if part != saved {
                continue;
            }
            let entry = match shown.iter().position(|entry| entry.index == *index) {
                Some(at) => &mut shown[at],
                None => {
                    shown.push(ShownComponent {
                        index: *index,
                        saved: saved.clone(),
                        shown: saved.clone(),
                        fields: Vec::new(),
                    });
                    shown.last_mut().expect("pushed")
                }
            };
            if timeline_property::write_field(&mut entry.shown, field, value).is_ok() {
                entry.fields.push(field.clone());
            }
        }
        let draft = self.draft.as_mut().expect("selected draft");
        for entry in &shown {
            draft.components[entry.index].clone_from(&entry.shown);
        }
        shown
    }

    /// Put the saved values back on the draft. A field the creator changed
    /// in the Inspector keeps the change, which commits as any edit does.
    pub(super) fn restore_previewed_values(&mut self, shown: Vec<ShownComponent>) {
        let Some(draft) = self.draft.as_mut() else {
            return;
        };
        for entry in shown {
            let Some(part) = draft.components.get_mut(entry.index) else {
                continue;
            };
            if *part == entry.shown {
                *part = entry.saved;
                continue;
            }
            if part.id != entry.saved.id {
                continue;
            }
            for field in &entry.fields {
                let previewed = timeline_property::read_field(&entry.shown, field);
                if timeline_property::read_field(part, field) == previewed {
                    if let Some(saved) = timeline_property::read_field(&entry.saved, field) {
                        let _ = timeline_property::write_field(part, field, &saved);
                    }
                }
            }
        }
    }

    pub(super) fn current_animation_preview(&self) -> Option<&AnimationPreview> {
        self.animation_preview
            .as_ref()
            .filter(|preview| preview.matches(self))
    }

    pub(super) fn clear_animation_preview(&mut self) -> bool {
        if self.animation_preview.take().is_none() {
            return false;
        }
        #[cfg(any(unix, windows))]
        self.invalidate_display_capture();
        true
    }

    pub(super) fn validate_animation_preview(&mut self) {
        if self.current_animation_preview().is_none() || self.runtime.in_play_mode() {
            self.clear_animation_preview();
        }
    }

    fn animation_preview_available(&self) -> Result<(), Error> {
        if self.runtime.in_play_mode() {
            return Err((
                "play_active",
                "Stop Play before previewing an Animator.".into(),
            ));
        }
        if self.authored_edit_pending() || self.ai_transition_pending() {
            return Err((
                "drafts_pending",
                "Finish the pending edit before previewing an Animator.".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn step_animation_preview_key(
        &mut self,
        owner: &str,
        component: &str,
        key: PreviewKey,
    ) -> Result<bool, Error> {
        self.animation_preview_available()?;
        let preview = self
            .current_animation_preview()
            .filter(|preview| preview.owner_id == owner && preview.component_id == component)
            .ok_or((
                "stale_preview",
                "Open the exact Animator preview before stepping keys.".into(),
            ))?;
        let Some(seconds) = preview.adjacent.get(key) else {
            return Ok(false);
        };
        self.seek_animation_preview_ready(owner, component, f64::from(seconds))
    }

    pub(super) fn seek_animation_preview(
        &mut self,
        owner: &str,
        component: &str,
        seconds: f64,
    ) -> Result<bool, Error> {
        self.animation_preview_available()?;
        self.seek_animation_preview_ready(owner, component, seconds)
    }

    fn seek_animation_preview_ready(
        &mut self,
        owner: &str,
        component: &str,
        seconds: f64,
    ) -> Result<bool, Error> {
        let changed = if self
            .current_animation_preview()
            .is_some_and(|preview| preview.owner_id == owner && preview.component_id == component)
        {
            self.animation_preview
                .as_mut()
                .expect("current preview")
                .seek(seconds)?
        } else {
            let mut preview =
                AnimationPreview::prepare(self, owner, component, PreviewSource::Binding)?;
            preview.seek(seconds)?;
            self.animation_preview = Some(preview);
            self.collider_tool.exit();
            true
        };
        if changed {
            #[cfg(any(unix, windows))]
            self.invalidate_display_capture();
        }
        Ok(changed)
    }

    fn set_animation_preview_source(
        &mut self,
        owner: &str,
        component: &str,
        source: PreviewSource,
    ) -> Result<bool, Error> {
        self.animation_preview_available()?;
        let active = self
            .current_animation_preview()
            .filter(|preview| preview.owner_id == owner && preview.component_id == component)
            .ok_or((
                "stale_preview",
                Text::AnimatorPreviewSourceUnavailable.plain().into(),
            ))?;
        if active.source == source {
            return Ok(false);
        }
        let phase = if active.poses.duration() > 0.0 {
            f64::from(active.seconds) / f64::from(active.poses.duration())
        } else {
            0.0
        };
        let mut preview = AnimationPreview::prepare(self, owner, component, source)?;
        preview.seek(phase * f64::from(preview.poses.duration()))?;
        self.animation_preview = Some(preview);
        #[cfg(any(unix, windows))]
        self.invalidate_display_capture();
        Ok(true)
    }

    /// Preview a state's two-parameter blend at a point, opening the preview
    /// when it is not open on that state. The scene is not changed.
    pub(super) fn preview_blend_point(
        &mut self,
        owner: &str,
        component: &str,
        state: &str,
        point: [f32; 2],
    ) -> Result<bool, Error> {
        self.animation_preview_available()?;
        let open = self.current_animation_preview().is_some_and(|preview| {
            preview.owner_id == owner
                && preview.component_id == component
                && preview.blend_point().is_some_and(|(name, _)| name == state)
        });
        if !open {
            let mut preview = AnimationPreview::prepare(
                self,
                owner,
                component,
                PreviewSource::Blend { name: state.into() },
            )?;
            preview.seek(0.0)?;
            self.animation_preview = Some(preview);
            self.collider_tool.exit();
        }
        let changed = self
            .animation_preview
            .as_mut()
            .expect("an open blend preview")
            .set_blend_point(point)?;
        if changed || !open {
            #[cfg(any(unix, windows))]
            self.invalidate_display_capture();
        }
        Ok(changed || !open)
    }

    /// The open Timeline preview, when the selected object's draft differs
    /// from the scene only in that Timeline: its owner, component and time.
    fn timeline_preview_to_keep(&self) -> Option<(String, String, f32)> {
        let preview = self
            .current_animation_preview()
            .filter(|preview| matches!(preview.poses, Poses::Timeline { .. }))?;
        let draft = self.draft.as_ref()?;
        let committed = self.session.scene().objects.get(self.inspected_index?)?;
        if draft.id != preview.owner_id || committed.id != draft.id {
            return None;
        }
        let timeline = |object: &rot_scene::component_scene::ObjectNode| {
            object
                .components
                .iter()
                .position(|component| {
                    component.id == preview.component_id
                        && matches!(component.kind, Component::Timeline(_))
                })
                .map(|index| (index, object.components[index].kind.clone()))
        };
        let (index, kind) = timeline(committed)?;
        // The draft with the committed Timeline must be the committed object.
        let mut rest = draft.clone();
        let (draft_index, _) = timeline(&rest)?;
        if draft_index != index {
            return None;
        }
        rest.components[index].kind = kind;
        (rest == *committed).then(|| {
            (
                preview.owner_id.clone(),
                preview.component_id.clone(),
                preview.seconds,
            )
        })
    }

    /// Run an Inspector commit. When it changes only the previewed Timeline,
    /// the preview is prepared again at the same time instead of closing.
    pub(super) fn keep_timeline_preview_across(&mut self, commit: impl FnOnce(&mut Self)) {
        let kept = self.timeline_preview_to_keep();
        let revision = self.session.revision();
        commit(self);
        let Some((owner, component, seconds)) = kept else {
            return;
        };
        if self.session.revision() == revision || self.current_animation_preview().is_some() {
            return;
        }
        let Ok(mut preview) =
            AnimationPreview::prepare(self, &owner, &component, PreviewSource::Binding)
        else {
            return;
        };
        let seconds = seconds.min(preview.poses.duration());
        if preview.seek(f64::from(seconds)).is_ok() {
            self.animation_preview = Some(preview);
            #[cfg(any(unix, windows))]
            self.invalidate_display_capture();
        }
    }

    pub(super) fn apply_animation_preview_ui(&mut self, owner: &str, edit: PreviewEdit) {
        let result = match edit {
            PreviewEdit::OpenSequencer(component) => {
                self.open_sequencer(owner, &component);
                return;
            }
            PreviewEdit::SaveTrackAsClip(component, track) => {
                let (level, message) =
                    match self.save_timeline_track_as_clip(owner, &component, track) {
                        Ok(source) => (crate::console::Level::Info, format!("Saved {source}.")),
                        Err(error) => (crate::console::Level::Warning, error),
                    };
                self.console.push(level, "Animation", message);
                return;
            }
            PreviewEdit::SaveAsTimelineFile(component) => {
                let (level, message) = match self.save_timeline_as_file(owner, &component) {
                    Ok(source) => (crate::console::Level::Info, format!("Saved {source}.")),
                    Err(error) => (crate::console::Level::Warning, error),
                };
                self.console.push(level, "Timeline", message);
                return;
            }
            PreviewEdit::Start(component) => {
                let result = self.seek_animation_preview(owner, &component, 0.0);
                if let Some(preview) = self.animation_preview.as_ref().filter(|_| result.is_ok()) {
                    preview.reveal_controls.set(true);
                }
                result
            }
            PreviewEdit::Seek(component, seconds) => {
                self.seek_animation_preview(owner, &component, seconds)
            }
            PreviewEdit::Step(component, key) => {
                self.step_animation_preview_key(owner, &component, key)
            }
            PreviewEdit::Source(component, source) => {
                self.set_animation_preview_source(owner, &component, source)
            }
            PreviewEdit::BlendPoint(component, state, point) => {
                self.preview_blend_point(owner, &component, &state, point)
            }
            PreviewEdit::Clear => {
                self.clear_animation_preview();
                return;
            }
        };
        self.error = result.err().map(|(_, error)| error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The timeline sample with a rider parented to its lift, opened in an editor.
    fn timeline_editor(
        edit: impl FnOnce(&mut rot_scene::component_scene::ComponentScene),
    ) -> (tempfile::TempDir, ComponentWorkspace, String, Timeline) {
        use rot_scene::component_scene::{ComponentScene, ComponentSession};
        let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/content/timeline/lift-and-door.scene.json");
        let mut scene = ComponentScene::read_project_scene(&sample).unwrap();
        let mut rider = scene
            .objects
            .iter()
            .find(|object| object.id == "post-a")
            .unwrap()
            .clone();
        rider.id = "rider".into();
        rider.name = "Rider".into();
        rider.parent = Some("lift".into());
        rider.transform.translation = [0.0, 2.0, 0.0];
        rider.transform.scale = [1.0; 3];
        for (index, component) in rider.components.iter_mut().enumerate() {
            component.id = format!("rider-part-{index}");
        }
        scene.objects.push(rider);
        edit(&mut scene);
        let (component, timeline) = scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .find_map(|component| match &component.kind {
                Component::Timeline(timeline) => Some((component.id.clone(), timeline.clone())),
                _ => None,
            })
            .unwrap();
        let project = tempfile::tempdir().unwrap();
        let path = project.path().join("scene.json");
        scene.save_new(&path).unwrap();
        let editor = ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        (project, editor, component, timeline)
    }

    /// World height of an object's first draw in a projection.
    fn height(projection: &ComponentPreview, id: &str) -> f64 {
        let row = projection
            .scene()
            .objects
            .iter()
            .position(|object| object.id == id)
            .unwrap();
        f64::from(projection.draw_matrices()[row].w_axis.y)
    }

    #[test]
    fn an_animation_player_previews_its_clip_from_its_objects_saved_pose() {
        let (_project, mut editor, _, _) = timeline_editor(|scene| {
            let post = scene
                .objects
                .iter_mut()
                .find(|object| object.id == "post-a")
                .unwrap();
            post.components
                .push(rot_scene::component_scene::ComponentInstance {
                    id: "post-a-player".into(),
                    enabled: true,
                    kind: Component::AnimationPlayer(rot_scene::animation_clip::AnimationPlayer {
                        clip: "clip-bob".into(),
                        ..Default::default()
                    }),
                });
        });
        // Not loaded yet: no preview.
        assert!(editor
            .seek_animation_preview("post-a", "post-a-player", 0.5)
            .is_err());
        let bytes: std::sync::Arc<[u8]> = br#"{"duration": 2.0, "keys": [{"time": 0.0, "translation": [9.0, 50.0, 9.0]}, {"time": 1.0, "translation": [9.0, 51.5, 9.0]}]}"#.as_slice().into();
        editor.animation_clip_files.insert(
            "clip-bob".into(),
            rot_assets::AnimationClipFile {
                id: "clip-bob".into(),
                source: "Assets/Bob.anim.json".into(),
                hash: "one".into(),
                bytes: bytes.clone(),
            },
        );
        let committed = editor.preview.as_ref().unwrap().clone();
        let saved = height(&committed, "post-a");
        editor
            .seek_animation_preview("post-a", "post-a-player", 1.0)
            .unwrap();
        let preview = editor.current_animation_preview().unwrap();
        // Up 1.5 from where the post stands, not at the clip's own 51.5.
        assert!((height(&preview.projection, "post-a") - saved - 1.5).abs() < 1e-4);
        assert!(!editor.session.is_dirty());
        // A changed clip file ends the preview's poses.
        editor
            .animation_clip_files
            .get_mut("clip-bob")
            .unwrap()
            .hash = "two".into();
        assert!(editor.current_animation_preview().is_none());
    }

    #[test]
    fn a_timeline_preview_poses_its_targets_and_their_children_without_editing_the_scene() {
        let (_project, mut editor, component, timeline) = timeline_editor(|_| {});
        let original = editor.session.scene().clone();
        let revision = editor.session.revision();
        let committed = editor.preview.as_ref().unwrap().clone();
        let track = |target: &str| {
            timeline
                .tracks
                .iter()
                .find(|track| track.target == target)
                .unwrap()
        };
        for seconds in [0.0, 1.25, 2.5, 3.0, 4.9, 6.0] {
            assert!(editor
                .seek_animation_preview("director", &component, f64::from(seconds))
                .is_ok());
            let preview = editor.current_animation_preview().unwrap();
            assert_eq!(preview.seconds, seconds);
            for target in ["lift", "door"] {
                let expected = f64::from(track(target).sample(seconds).unwrap().translation[1]);
                let shown = height(&preview.projection, target);
                assert!(
                    (shown - expected).abs() < 1e-4,
                    "{target} at {seconds}: {shown} for {expected}"
                );
            }
            // The rider sits 2 units up in the lift's space, which is 0.4 high.
            let lift = height(&preview.projection, "lift");
            let rider = height(&preview.projection, "rider");
            assert!((rider - lift - 0.8).abs() < 1e-4, "{rider} over {lift}");
            // Objects without a track stay where they are.
            assert_eq!(
                height(&preview.projection, "post-a"),
                height(&committed, "post-a")
            );
        }
        assert_eq!(editor.session.scene(), &original);
        assert_eq!(editor.session.revision(), revision);
        assert!(!editor.session.is_dirty());
        // The scene's own projection never moved.
        assert_eq!(
            editor.preview.as_ref().unwrap().draw_matrices(),
            committed.draw_matrices()
        );

        // Keys of both tracks, in order, forwards then back.
        editor
            .seek_animation_preview("director", &component, 0.0)
            .unwrap();
        let mut visited = Vec::new();
        while editor
            .step_animation_preview_key("director", &component, PreviewKey::Next)
            .unwrap()
        {
            visited.push(editor.current_animation_preview().unwrap().seconds);
        }
        // The sample's property tracks add the title's key at 5 s, and its
        // jump clip its start at 4.5 s and its end at 5.5 s.
        assert_eq!(visited, [1.0, 2.5, 3.5, 4.5, 5.0, 5.5, 6.0]);
        editor
            .step_animation_preview_key("director", &component, PreviewKey::Previous)
            .unwrap();
        assert_eq!(editor.current_animation_preview().unwrap().seconds, 5.5);
        let controls = editor.current_animation_preview().unwrap().controls();
        assert_eq!((controls.seconds, controls.duration), (5.5, 6.0));

        assert!(editor
            .seek_animation_preview("director", &component, 6.5)
            .is_err());
        assert!(editor.clear_animation_preview());
        assert!(editor.current_animation_preview().is_none());
    }

    #[test]
    fn a_timeline_preview_stays_through_a_timeline_edit_ends_on_another_and_refuses_what_cannot_play(
    ) {
        let (_project, mut editor, component, _) = timeline_editor(|_| {});
        editor.select(Some("director".into()));
        editor
            .seek_animation_preview("director", &component, 2.5)
            .unwrap();
        assert!(editor.current_animation_preview().is_some());
        // An Inspector edit to the Timeline prepares the preview again at the
        // same time, showing the edited keys.
        let edit_timeline = |editor: &mut ComponentWorkspace, change: &dyn Fn(&mut Timeline)| {
            let draft = editor.draft.as_mut().unwrap();
            for part in &mut draft.components {
                if let Component::Timeline(timeline) = &mut part.kind {
                    change(timeline);
                }
            }
        };
        let revision = editor.session.revision();
        edit_timeline(&mut editor, &|timeline| {
            timeline.tracks[0].keys[1].translation[1] += 1.0;
        });
        editor.keep_timeline_preview_across(|editor| assert!(editor.apply()));
        assert_ne!(
            editor.session.revision(),
            revision,
            "the edit was committed"
        );
        let preview = editor.current_animation_preview().expect("still open");
        assert_eq!(preview.seconds, 2.5);
        let lift = editor
            .session
            .scene()
            .objects
            .iter()
            .find(|o| o.id == "lift")
            .unwrap();
        let track = match &editor.session.scene().objects[editor.selected_index.unwrap()]
            .components
            .iter()
            .find(|part| part.id == component)
            .unwrap()
            .kind
        {
            Component::Timeline(timeline) => timeline.tracks[0].clone(),
            _ => unreachable!(),
        };
        assert_eq!(track.target, lift.id);
        let expected = f64::from(track.sample(2.5).unwrap().translation[1]);
        assert!((height(&preview.projection, "lift") - expected).abs() < 1e-4);
        // A shorter duration keeps the time inside it.
        edit_timeline(&mut editor, &|timeline| {
            timeline.duration = 2.0;
            for track in &mut timeline.tracks {
                track.keys.retain(|key| key.time <= 2.0);
            }
            for track in &mut timeline.property_tracks {
                track.keys.retain(|key| key.time <= 2.0);
            }
            for event in &mut timeline.events {
                event.time = event.time.min(2.0);
            }
            timeline.activations.clear();
            timeline.audio.clear();
            timeline.camera_cuts.clear();
            timeline.animations.clear();
            timeline.clips.clear();
        });
        editor.keep_timeline_preview_across(|editor| assert!(editor.apply()));
        assert_eq!(
            editor.current_animation_preview().map(|p| p.seconds),
            Some(2.0)
        );
        // Any other change to the object closes it, as before.
        editor.draft.as_mut().unwrap().name = "Renamed".into();
        editor.keep_timeline_preview_across(|editor| assert!(editor.apply()));
        assert!(editor.current_animation_preview().is_none());
        editor
            .seek_animation_preview("director", &component, 1.0)
            .unwrap();
        editor.command(crate::workspace::Action::CreateEmpty);
        assert!(
            editor.current_animation_preview().is_none(),
            "an edit drops the preview"
        );
        editor.validate_animation_preview();

        let refused = |edit: &dyn Fn(&mut rot_scene::component_scene::ComponentScene)| {
            let (_project, mut editor, component, _) = timeline_editor(edit);
            editor
                .seek_animation_preview("director", &component, 1.0)
                .unwrap_err()
                .0
        };
        fn timeline_of(
            scene: &mut rot_scene::component_scene::ComponentScene,
        ) -> &mut rot_scene::component_scene::ComponentInstance {
            scene
                .objects
                .iter_mut()
                .flat_map(|object| &mut object.components)
                .find(|component| matches!(component.kind, Component::Timeline(_)))
                .unwrap()
        }
        assert_eq!(
            refused(&|scene| {
                if let Component::Timeline(timeline) = &mut timeline_of(scene).kind {
                    timeline.tracks.clear();
                    timeline.property_tracks.clear();
                    timeline.clips.clear();
                }
            }),
            "animation_disabled",
            "no tracks or clips"
        );
        assert_eq!(
            refused(&|scene| timeline_of(scene).enabled = false),
            "animation_disabled",
            "a disabled Timeline"
        );
        // A hidden target is left alone and the rest still previews.
        let (_project, mut editor, component, _) = timeline_editor(|scene| {
            scene
                .objects
                .iter_mut()
                .find(|object| object.id == "door")
                .unwrap()
                .enabled = false;
        });
        editor
            .seek_animation_preview("director", &component, 2.5)
            .unwrap();
        let preview = editor.current_animation_preview().unwrap();
        assert!((height(&preview.projection, "lift") - 3.2).abs() < 1e-4);
        // A mesh on the same object is not a Timeline.
        let (_project, mut editor, _, _) = timeline_editor(|_| {});
        let mesh = editor
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == "lift")
            .unwrap()
            .components[0]
            .id
            .clone();
        assert_eq!(
            editor
                .seek_animation_preview("lift", &mesh, 0.0)
                .unwrap_err()
                .0,
            "invalid_arguments"
        );
    }

    /// The lamp's light keyed from 3 at 0 s to 0 at 6 s, with the lamp on
    /// throughout instead of for a second.
    fn dimming(scene: &mut rot_scene::component_scene::ComponentScene) {
        let lamp = scene.objects.iter_mut().find(|o| o.id == "lamp").unwrap();
        lamp.enabled = true;
        use rot_scene::timeline::TimelineEase;
        use rot_scene::timeline_property::TimelinePropertyKey;
        let key = |time: f32, value: f32| TimelinePropertyKey {
            time,
            value: TimelineValue::Number(value),
            ease: TimelineEase::Linear,
            curve: None,
        };
        for part in scene.objects.iter_mut().flat_map(|o| &mut o.components) {
            if let Component::Timeline(timeline) = &mut part.kind {
                timeline.activations.clear();
                timeline.property_tracks.push(TimelinePropertyTrack {
                    target: "lamp".into(),
                    component: "lamp-light".into(),
                    field: "intensity".into(),
                    keys: vec![key(0.0, 3.0), key(6.0, 0.0)],
                });
            }
        }
    }

    fn lamp_intensity(projection: &ComponentPreview) -> f32 {
        projection
            .scene()
            .lighting
            .light("lamp-light")
            .expect("the lamp's light")
            .intensity
    }

    fn scene_bytes(project: &tempfile::TempDir) -> Vec<u8> {
        std::fs::read(project.path().join("scene.json")).unwrap()
    }

    /// Change the selected object's draft and commit it as the Inspector does.
    fn commit(editor: &mut ComponentWorkspace, change: impl FnOnce(&mut ObjectNode)) {
        change(editor.draft.as_mut().unwrap());
        editor.keep_timeline_preview_across(|editor| assert!(editor.apply()));
    }

    use rot_scene::component_scene::ObjectNode;

    #[test]
    fn a_property_preview_shows_values_in_the_scene_view_and_inspector_and_saves_nothing() {
        let (project, mut editor, component, _) = timeline_editor(dimming);
        assert!(editor.save());
        let saved = scene_bytes(&project);
        let revision = editor.session.revision();
        let history = editor.session.history_position();
        editor.select(Some("lamp".into()));
        for (seconds, expected) in [(0.0, 3.0), (1.5, 2.25), (3.0, 1.5), (6.0, 0.0)] {
            editor
                .seek_animation_preview("director", &component, seconds)
                .unwrap();
            let preview = editor.current_animation_preview().unwrap();
            assert!(
                (lamp_intensity(&preview.projection) - expected).abs() < 1e-5,
                "Scene view at {seconds}"
            );
            // The Inspector draws the draft with the previewed value...
            let shown = editor.show_previewed_values();
            let light = &editor.draft.as_ref().unwrap().components[1];
            assert_eq!(
                timeline_property::read_field(light, "intensity"),
                Some(TimelineValue::Number(expected)),
            );
            // ...and the saved value is back before anything compares it.
            editor.restore_previewed_values(shown);
            assert!(!editor.inspector_changed(), "nothing to commit");
        }
        // Key steps include property tracks' keys, the title's at 5 s, and
        // the ends of clips: the jump's at 5.5 s.
        editor
            .step_animation_preview_key("director", &component, PreviewKey::Previous)
            .unwrap();
        assert_eq!(editor.current_animation_preview().unwrap().seconds, 5.5);
        editor
            .step_animation_preview_key("director", &component, PreviewKey::Previous)
            .unwrap();
        assert_eq!(editor.current_animation_preview().unwrap().seconds, 5.0);
        // The scene's own projection and the session never changed.
        assert_eq!(lamp_intensity(editor.preview.as_ref().unwrap()), 3.0);
        assert_eq!(editor.session.revision(), revision);
        assert_eq!(editor.session.history_position(), history);
        assert!(!editor.session.is_dirty());
        assert!(editor.save());
        assert_eq!(scene_bytes(&project), saved, "saved bytes are unchanged");
        assert!(editor.clear_animation_preview());
        assert!(editor.save());
        assert_eq!(scene_bytes(&project), saved);
    }

    #[test]
    fn an_inspector_edit_during_a_property_preview_keeps_only_what_the_creator_changed() {
        let (_project, mut editor, component, _) = timeline_editor(dimming);
        editor.select(Some("lamp".into()));
        editor
            .seek_animation_preview("director", &component, 3.0)
            .unwrap();
        let shown = editor.show_previewed_values();
        // The creator sets the light's colour while the preview shows 1.5.
        let light = &mut editor.draft.as_mut().unwrap().components[1];
        timeline_property::write_field(light, "color", &TimelineValue::Rgb([0.2, 0.4, 0.6]))
            .unwrap();
        editor.restore_previewed_values(shown);
        let light = &editor.draft.as_ref().unwrap().components[1];
        assert_eq!(
            timeline_property::read_field(light, "intensity"),
            Some(TimelineValue::Number(3.0)),
            "the saved intensity is kept"
        );
        assert_eq!(
            timeline_property::read_field(light, "color"),
            Some(TimelineValue::Rgb([0.2, 0.4, 0.6]))
        );
    }

    /// The saved bytes after `edit`, with a preview open at 3 s through it or
    /// with none.
    fn saved_after(
        previewing: bool,
        selected: &str,
        edit: impl FnOnce(&mut ComponentWorkspace, &str),
    ) -> (Vec<u8>, bool) {
        let (project, mut editor, component, _) = timeline_editor(dimming);
        // Selecting closes a preview, so it comes first.
        editor.select(Some(selected.into()));
        if previewing {
            editor
                .seek_animation_preview("director", &component, 3.0)
                .unwrap();
            assert!(lamp_intensity(&editor.current_animation_preview().unwrap().projection) < 3.0);
        }
        edit(&mut editor, &component);
        let open = editor.current_animation_preview().is_some();
        assert!(editor.save());
        (scene_bytes(&project), open)
    }

    #[test]
    fn deleting_the_track_the_timeline_or_the_lamp_mid_preview_saves_what_no_preview_saves() {
        let remove_track = |editor: &mut ComponentWorkspace, _: &str| {
            commit(editor, |director| {
                if let Component::Timeline(timeline) = &mut director.components[0].kind {
                    timeline.property_tracks.clear();
                }
            });
        };
        let (with, open) = saved_after(true, "director", |editor, component| {
            remove_track(editor, component);
            let preview = editor.current_animation_preview().unwrap();
            assert_eq!(lamp_intensity(&preview.projection), 3.0, "the saved value");
        });
        assert_eq!(with, saved_after(false, "director", remove_track).0);
        assert!(open, "the transform tracks still preview");

        let remove_timeline = |editor: &mut ComponentWorkspace, _: &str| {
            commit(editor, |director| drop(director.components.remove(0)));
        };
        let (with, open) = saved_after(true, "director", remove_timeline);
        assert_eq!(with, saved_after(false, "director", remove_timeline).0);
        assert!(!open);

        let remove_lamp = |editor: &mut ComponentWorkspace, _: &str| {
            editor.command(crate::workspace::Action::Delete);
        };
        let (with, open) = saved_after(true, "lamp", remove_lamp);
        let (without, _) = saved_after(false, "lamp", remove_lamp);
        assert_eq!(with, without);
        assert!(!open);
        assert!(
            !String::from_utf8(with).unwrap().contains("\"lamp-light\""),
            "the lamp's track went with it"
        );
    }

    #[test]
    fn switching_scenes_mid_preview_leaves_the_saved_scene_as_it_was() {
        let (project, mut editor, component, _) = timeline_editor(dimming);
        assert!(editor.save());
        let saved = scene_bytes(&project);
        editor
            .seek_animation_preview("director", &component, 3.0)
            .unwrap();
        let other = project.path().join("other.scene.json");
        std::fs::copy(project.path().join("scene.json"), &other).unwrap();
        // Opening another scene saves this one first, as the editor does.
        assert!(editor.open_document(&other, true).is_some());
        assert_eq!(scene_bytes(&project), saved);
    }

    #[test]
    fn animator_preview_source_selects_only_shared_and_selected_clip_events() {
        let machine: AnimatorStateMachine = serde_json::from_value(json!({
            "entry_state":"Locomotion",
            "parameters":{"speed":{"type":"float","default":0}},
            "states":[
                {"name":"Locomotion","blend":{"parameter":"speed","children":[
                    {"clip":"walk","threshold":0}, {"clip":"run","threshold":1}
                ]},"events":[
                    {"time":0.25,"name":"shared"},
                    {"time":0.5,"name":"step","clip":"walk"},
                    {"time":0.75,"name":"sprint","clip":"run"}
                ]},
                {"name":"Jump","clip":"jump","events":[{"time":0,"name":"takeoff"}]}
            ]
        }))
        .unwrap();
        let state = |name: &str, child: Option<&str>| PreviewSource::State {
            name: name.into(),
            child: child.map(str::to_owned),
        };
        for (source, expected_clip, expected_events) in [
            (PreviewSource::Binding, "base", vec![]),
            (
                state("Locomotion", Some("walk")),
                "walk",
                vec!["shared", "step"],
            ),
            (
                state("Locomotion", Some("run")),
                "run",
                vec!["shared", "sprint"],
            ),
            (state("Jump", None), "jump", vec!["takeoff"]),
        ] {
            let (clip, events) = source.resolve("base", Some(&machine)).unwrap();
            assert_eq!(clip, expected_clip);
            assert_eq!(
                events
                    .iter()
                    .map(|event| event.name.as_str())
                    .collect::<Vec<_>>(),
                expected_events
            );
        }
        assert!(state("Locomotion", Some("jump"))
            .resolve("base", Some(&machine))
            .is_none());
    }

    #[test]
    fn adjacent_source_keys_are_strict_across_uneven_tracks() {
        let clip = Clip::decode(
            &serde_json::to_vec(&json!({
                "format":"rot-clip","version":1,"duration":8,
                "tracks":[
                    {"node":"Arm","property":"translation","interpolation":"linear",
                        "times":[1,3,7],"values":[[0,0,0],[1,0,0],[2,0,0]]},
                    {"node":"Arm","property":"rotation","interpolation":"step",
                        "times":[2,3,4,6],"values":[[0,0,0,1],[0,0,1,0],[0,0,0,1],[0,0,1,0]]}
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        for (seconds, previous, next) in [
            (0., None, Some(1.)),
            (1., None, Some(2.)),
            (2.5, Some(2.), Some(3.)),
            (3., Some(2.), Some(4.)),
            (5., Some(4.), Some(6.)),
            (7., Some(6.), None),
            (8., Some(7.), None),
        ] {
            assert_eq!(
                AdjacentKeys::at(&clip, seconds),
                AdjacentKeys { previous, next }
            );
        }
    }
}

#[cfg(test)]
#[path = "component_blend_preview_tests.rs"]
mod blend_tests;

#[cfg(test)]
#[path = "component_timeline_clip_preview_tests.rs"]
mod timeline_clip_tests;

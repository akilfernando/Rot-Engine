//! Bake one model's clip onto another model's skeleton through their
//! humanoid maps. The result is an ordinary clip of the target: it animates
//! the target's own bones and passes the same checks as an imported clip.
//!
//! Per mapped bone, in model space, the source bone's world rotation change
//! from its rest pose is applied to the target bone's rest world rotation;
//! the target's local rotation is then taken relative to its animated
//! parent. The hips move by the source hips' travel scaled by the ratio of
//! the two rest hips heights. Every other bone keeps its rest pose.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use glam::{DMat4, DQuat, DVec3, EulerRot};

use crate::glb::{
    resource_id, validate_clip_poses, ClipFile, ClipPayload, ClipTrack, Interpolation,
    MAX_CLIP_BYTES, MAX_CLIP_KEYS, MAX_CLIP_TRACKS, MAX_TRACK_KEYS,
};
use crate::humanoid::{HumanBone, HumanoidMap};
use crate::{
    error, AssetError, ClipProperty, ClipTarget, ModelClip, ModelInfo, ModelNode, MAX_MODEL_CLIPS,
};

/// A model's name for people: its file name without the extension.
pub fn model_name(info: &ModelInfo) -> &str {
    std::path::Path::new(&info.source)
        .file_stem()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(&info.id)
}

/// Replace `target`'s retargeted copies with ones baked from the accepted
/// `models` and clip `payloads`. Returns the new copies' payloads by clip
/// ID; `target.retarget_problems` says why a source gave none.
pub(crate) fn bake_copies(
    target: &mut ModelInfo,
    models: &BTreeMap<String, ModelInfo>,
    payloads: &BTreeMap<String, Arc<Vec<u8>>>,
) -> BTreeMap<String, Vec<u8>> {
    target.clips.retain(|_, clip| clip.from.is_none());
    target.retarget_problems.clear();
    let mut baked = BTreeMap::new();
    if target.retarget_from.is_empty() {
        return baked;
    }
    let name = model_name(target).to_owned();
    let mut problems = Vec::new();
    let target_map = match crate::humanoid::map(target) {
        Ok(map) => map,
        Err(failure) => {
            target.retarget_problems = vec![format!("{name} takes no clips: {failure}")];
            return baked;
        }
    };
    let mut names: BTreeSet<String> = target.clips.keys().cloned().collect();
    let mut copies = Vec::new();
    for source_id in &target.retarget_from {
        let Some(source) = models.get(source_id) else {
            problems.push(format!(
                "{name} takes clips from {source_id:?}, which is not an imported model."
            ));
            continue;
        };
        let source_name = model_name(source);
        let source_map = match crate::humanoid::map(source) {
            Ok(map) => map,
            Err(failure) => {
                problems.push(format!(
                    "{name} takes no clips from {source_name}: {failure}"
                ));
                continue;
            }
        };
        if source.own_clips().next().is_none() {
            problems.push(format!("{source_name} has no clips of its own for {name}."));
        }
        // A clip that moves only blend shapes has no bones to copy.
        for (clip_name, clip) in source.own_clips().filter(|(_, c)| !c.targets.is_empty()) {
            if names.len() >= MAX_MODEL_CLIPS {
                problems.push(format!(
                    "{name} has {MAX_MODEL_CLIPS} clips; the rest of {source_name}'s are left out."
                ));
                break;
            }
            let Some(payload) = payloads.get(&clip.id) else {
                problems.push(format!(
                    "{source_name} clip {clip_name:?} has no accepted content; refresh {source_name}."
                ));
                continue;
            };
            let base = format!("{clip_name} ({source_name})");
            let copy_name = if names.contains(&base) {
                (2..)
                    .map(|suffix| format!("{base} ({suffix})"))
                    .find(|candidate| !names.contains(candidate))
                    .expect("finite clip names")
            } else {
                base
            };
            match retarget_clip(
                &copy_name,
                source,
                payload,
                &source_map,
                target,
                &target_map,
            ) {
                Ok(copy) => {
                    let id = resource_id(&target.id, "clip", &copy_name);
                    names.insert(copy_name.clone());
                    baked.insert(id.clone(), copy.bytes);
                    copies.push((
                        copy_name,
                        ModelClip {
                            id,
                            duration: copy.duration,
                            targets: copy.targets,
                            shapes: Vec::new(),
                            from: Some(source_id.clone()),
                        },
                    ));
                }
                Err(failure) => problems.push(format!(
                    "{name} takes no copy of {source_name} clip {clip_name:?}: {failure}"
                )),
            }
        }
    }
    target.clips.extend(copies);
    target.retarget_problems = problems;
    baked
}

/// The most models one model takes clips from.
pub const MAX_RETARGET_SOURCES: usize = 8;

/// A model's Take Clips From list: other models, each once.
pub fn validate_retarget_from(id: &str, sources: &[String]) -> Result<(), AssetError> {
    if sources.len() > MAX_RETARGET_SOURCES {
        return Err(error(format!(
            "Take Clips From lists at most {MAX_RETARGET_SOURCES} models."
        )));
    }
    for (row, source) in sources.iter().enumerate() {
        if source == id {
            return Err(error("A model cannot take clips from itself."));
        }
        if source.is_empty() || source.len() > 128 {
            return Err(error("Take Clips From needs model IDs."));
        }
        if sources[..row].contains(source) {
            return Err(error(format!("Take Clips From lists {source:?} twice.")));
        }
    }
    Ok(())
}

/// A rotation change smaller than this, in radians, is no change.
const STILL_ANGLE: f64 = 1e-6;
/// A hips move shorter than this, in model units, is no move.
const STILL_DISTANCE: f64 = 1e-6;

/// One baked clip of the target model.
#[derive(Clone, Debug, PartialEq)]
pub struct RetargetedClip {
    pub duration: f32,
    /// Sorted, unique animated node properties of the target.
    pub targets: Vec<ClipTarget>,
    /// The encoded `rot-clip` payload.
    pub bytes: Vec<u8>,
}

type Local = (DVec3, DQuat, DVec3);

/// A model's nodes with parents first, and their rest transforms.
pub(crate) struct Skeleton<'a> {
    pub(crate) paths: Vec<&'a str>,
    pub(crate) parents: Vec<Option<usize>>,
    pub(crate) rest: Vec<Local>,
    pub(crate) index: BTreeMap<&'a str, usize>,
}

fn rest_local(node: &ModelNode) -> Local {
    let [x, y, z] = node.rotation.map(f64::from);
    (
        DVec3::from(node.translation.map(f64::from)),
        DQuat::from_euler(EulerRot::ZYX, z, y, x),
        DVec3::from(node.scale.map(f64::from)),
    )
}

impl<'a> Skeleton<'a> {
    pub(crate) fn new(info: &'a ModelInfo) -> Self {
        let paths = crate::humanoid::hierarchy_order(info);
        let index: BTreeMap<&str, usize> = paths
            .iter()
            .enumerate()
            .map(|(row, path)| (*path, row))
            .collect();
        let parents = paths
            .iter()
            .map(|path| {
                info.nodes[*path]
                    .parent
                    .as_deref()
                    .and_then(|parent| index.get(parent).copied())
            })
            .collect();
        let rest = paths
            .iter()
            .map(|path| rest_local(&info.nodes[*path]))
            .collect();
        Self {
            paths,
            parents,
            rest,
            index,
        }
    }

    /// The rest pose with `tracks` sampled at `time` over it.
    pub(crate) fn sampled(&self, tracks: &[(usize, &ClipTrack)], time: f32) -> Vec<Local> {
        let mut locals = self.rest.clone();
        for &(row, track) in tracks {
            let value = track.sample(time);
            let local = &mut locals[row];
            match track.property {
                ClipProperty::Translation => local.0 = DVec3::from_slice(&value),
                ClipProperty::Rotation => local.1 = DQuat::from_slice(&value).normalize(),
                ClipProperty::Scale => local.2 = DVec3::from_slice(&value),
            }
        }
        locals
    }

    /// Each node's model-space rotation and matrix.
    pub(crate) fn world(&self, locals: &[Local]) -> Vec<(DQuat, DMat4)> {
        let mut world: Vec<(DQuat, DMat4)> = Vec::with_capacity(locals.len());
        for (row, &(translation, rotation, scale)) in locals.iter().enumerate() {
            let (parent_rotation, parent_matrix) = self.parents[row]
                .map_or((DQuat::IDENTITY, DMat4::IDENTITY), |parent| world[parent]);
            world.push((
                (parent_rotation * rotation).normalize(),
                parent_matrix
                    * DMat4::from_scale_rotation_translation(scale, rotation, translation),
            ));
        }
        world
    }

    /// The clip's tracks by node row; a track on a missing node is an error.
    pub(crate) fn tracks<'t>(
        &self,
        tracks: &'t [ClipTrack],
    ) -> Result<Vec<(usize, &'t ClipTrack)>, AssetError> {
        tracks
            .iter()
            .map(|track| {
                self.index
                    .get(track.node.as_str())
                    .map(|&row| (row, track))
                    .ok_or_else(|| {
                        error(format!(
                            "the clip animates {:?}, which is not a node of its model",
                            track.node
                        ))
                    })
            })
            .collect()
    }
}

/// The sorted union of every track's key times, evenly thinned to the
/// per-track key limit.
fn key_times(tracks: &[ClipTrack]) -> Vec<f32> {
    let mut times: Vec<f32> = tracks
        .iter()
        .flat_map(|track| track.times.iter().copied())
        .collect();
    times.sort_by(f32::total_cmp);
    times.dedup();
    if times.len() <= MAX_TRACK_KEYS {
        return times;
    }
    let last = times.len() - 1;
    (0..MAX_TRACK_KEYS)
        .map(|key| times[(key * last + (MAX_TRACK_KEYS - 1) / 2) / (MAX_TRACK_KEYS - 1)])
        .collect()
}

fn row(skeleton: &Skeleton<'_>, map: &HumanoidMap, bone: HumanBone) -> Result<usize, AssetError> {
    let path = map
        .get(&bone)
        .ok_or_else(|| error(format!("No bone found for the humanoid {}.", bone.label())))?;
    skeleton.index.get(path.as_str()).copied().ok_or_else(|| {
        error(format!(
            "Humanoid {} names {path:?}, which is not a node of this model.",
            bone.label()
        ))
    })
}

fn track(
    node: &str,
    property: ClipProperty,
    interpolation: Interpolation,
    times: &[f32],
    values: Vec<Vec<f32>>,
) -> ClipTrack {
    ClipTrack {
        node: node.to_owned(),
        property,
        interpolation,
        times: times.to_vec(),
        values,
    }
}

/// Bake `clip`, a `rot-clip` payload of `source`, into a clip of `target`.
/// `name` labels errors. The same input always gives the same bytes.
pub fn retarget_clip(
    name: &str,
    source: &ModelInfo,
    clip: &[u8],
    source_map: &HumanoidMap,
    target: &ModelInfo,
    target_map: &HumanoidMap,
) -> Result<RetargetedClip, AssetError> {
    let fail = |reason: String| error(format!("Clip {name:?}: {reason}"));
    if clip.len() > MAX_CLIP_BYTES {
        return Err(fail("the source clip exceeds 4 MiB".into()));
    }
    let file: ClipFile = serde_json::from_slice(clip)?;
    if file.format != "rot-clip" || file.version != 1 || file.tracks.is_empty() {
        return Err(fail(
            "the source is not a rot-clip version 1 payload".into(),
        ));
    }
    let from = Skeleton::new(source);
    let to = Skeleton::new(target);
    let tracks = from.tracks(&file.tracks).map_err(|e| fail(e.to_string()))?;
    let hips = (
        row(&from, source_map, HumanBone::Hips)?,
        row(&to, target_map, HumanBone::Hips)?,
    );
    // Each target node driven by a source bone, by row.
    let mut driver: Vec<Option<usize>> = vec![None; to.paths.len()];
    for &bone in target_map.keys() {
        if source_map.contains_key(&bone) {
            driver[row(&to, target_map, bone)?] = Some(row(&from, source_map, bone)?);
        }
    }
    let times = key_times(&file.tracks);
    let interpolation = if file
        .tracks
        .iter()
        .all(|track| track.interpolation == Interpolation::Step)
    {
        Interpolation::Step
    } else {
        Interpolation::Linear
    };
    let from_rest = from.world(&from.rest);
    let to_rest = to.world(&to.rest);
    let height = |world: &[(DQuat, DMat4)], row: usize| world[row].1.w_axis.y;
    let (from_height, to_height) = (height(&from_rest, hips.0), height(&to_rest, hips.1));
    let ratio = if from_height.abs() > 1e-4 && to_height.abs() > 1e-4 {
        to_height / from_height
    } else {
        1.0
    };
    let position = |world: &[(DQuat, DMat4)], row: usize| world[row].1.w_axis.truncate();

    // Sampled target rotations of driven rows, and the hips translation.
    let mut rotations: BTreeMap<usize, Vec<DQuat>> = driver
        .iter()
        .enumerate()
        .filter(|(_, source)| source.is_some())
        .map(|(row, _)| (row, Vec::with_capacity(times.len())))
        .collect();
    let mut hips_translation = Vec::with_capacity(times.len());
    for &time in &times {
        let posed = from.world(&from.sampled(&tracks, time));
        let mut world: Vec<(DQuat, DMat4)> = Vec::with_capacity(to.paths.len());
        for row in 0..to.paths.len() {
            let (parent_rotation, parent_matrix) =
                to.parents[row].map_or((DQuat::IDENTITY, DMat4::IDENTITY), |parent| world[parent]);
            let (mut translation, mut rotation, scale) = to.rest[row];
            if let Some(source) = driver[row] {
                let change = posed[source].0 * from_rest[source].0.inverse();
                let target_world = (change * to_rest[row].0).normalize();
                rotation = (parent_rotation.inverse() * target_world).normalize();
                if let Some(keys) = rotations.get_mut(&row) {
                    // Keep neighbouring keys in one hemisphere so they blend
                    // the short way.
                    if keys
                        .last()
                        .is_some_and(|last: &DQuat| last.dot(rotation) < 0.0)
                    {
                        rotation = -rotation;
                    }
                    keys.push(rotation);
                }
            }
            if row == hips.1 {
                let travel = position(&posed, hips.0) - position(&from_rest, hips.0);
                let at = position(&to_rest, row) + travel * ratio;
                translation = parent_matrix.inverse().transform_point3(at);
                hips_translation.push(translation);
            }
            world.push((
                (parent_rotation * rotation).normalize(),
                parent_matrix
                    * DMat4::from_scale_rotation_translation(scale, rotation, translation),
            ));
        }
    }

    let mut out = Vec::new();
    let rest_translation = to.rest[hips.1].0;
    if hips_translation
        .iter()
        .any(|at| at.distance(rest_translation) > STILL_DISTANCE)
    {
        let values = hips_translation
            .iter()
            .map(|at| at.to_array().map(|n| n as f32).to_vec())
            .collect();
        out.push(track(
            to.paths[hips.1],
            ClipProperty::Translation,
            interpolation,
            &times,
            values,
        ));
    }
    for (row, keys) in rotations {
        let rest = to.rest[row].1;
        if keys
            .iter()
            .all(|key| key.angle_between(rest) <= STILL_ANGLE)
        {
            continue;
        }
        let values = keys
            .iter()
            .map(|key| key.to_array().map(|n| n as f32).to_vec())
            .collect();
        out.push(track(
            to.paths[row],
            ClipProperty::Rotation,
            interpolation,
            &times,
            values,
        ));
    }
    if out.is_empty() {
        return Err(fail("it moves none of the humanoid bones".into()));
    }
    out.sort_by(|a, b| (&a.node, a.property).cmp(&(&b.node, b.property)));
    if out.len() > MAX_CLIP_TRACKS
        || out.iter().map(|track| track.times.len()).sum::<usize>() > MAX_CLIP_KEYS
    {
        return Err(fail("the copy exceeds the clip track or key limits".into()));
    }
    validate_clip_poses(&target.nodes, name, &out)?;
    let bytes = serde_json::to_vec(&ClipPayload {
        format: "rot-clip",
        version: 1,
        duration: file.duration,
        tracks: &out,
        shapes: &[],
    })?;
    if bytes.len() > MAX_CLIP_BYTES {
        return Err(fail("the copy exceeds the 4 MiB clip payload limit".into()));
    }
    Ok(RetargetedClip {
        duration: file.duration,
        targets: out
            .iter()
            .map(|track| ClipTarget {
                node: track.node.clone(),
                property: track.property,
            })
            .collect(),
        bytes,
    })
}

//! glTF morph targets as blend shapes: names, sparse accessors, and the
//! weights of nodes, meshes and animations.
use super::{
    at, error, u32_at, Animation, AssetError, Channel, ClipFallbacks, Decoder, Interpolation,
    MAX_CLIP_SECONDS, MAX_TRACK_KEYS, MAX_VERTICES,
};
use crate::{
    shapes::{MeshShape, MAX_MESH_SHAPES, MAX_SHAPE_NAME_BYTES},
    triangle_normal, Mesh, Vertex,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::collections::BTreeMap;

pub(super) const TARGETS_OMITTED: &str = "Morph targets omitted.";
pub(super) const WEIGHTS_OMITTED: &str = ": morph target weights omitted.";

/// A move shorter than this share of the mesh's size is no move.
const STILL_SHARE: f32 = 1e-6;
/// A change of a unit normal smaller than this on every axis is none.
const STILL_TURN: f32 = 1e-4;

/// The shapes one import names in its warnings.
const MAX_WARNINGS: usize = 64;

/// The accessors of one morph target. Its other attributes are not read.
#[derive(Clone, Copy, Debug, Deserialize)]
pub(super) struct Target {
    #[serde(rename = "POSITION")]
    positions: Option<usize>,
    #[serde(rename = "NORMAL")]
    normals: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Sparse {
    count: usize,
    indices: SparseIndices,
    values: SparseValues,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SparseIndices {
    buffer_view: usize,
    #[serde(default)]
    byte_offset: usize,
    component_type: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SparseValues {
    buffer_view: usize,
    #[serde(default)]
    byte_offset: usize,
}

/// One node's shape weights in a clip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ClipShapeTrack {
    pub(crate) node: String,
    pub(crate) names: Vec<String>,
    pub(crate) interpolation: Interpolation,
    pub(crate) times: Vec<f32>,
    /// For each key, one weight per name.
    pub(crate) values: Vec<Vec<f32>>,
}

/// The shapes of the mesh being read, and what to say about them.
#[derive(Default)]
pub(super) struct Shapes {
    /// Names by source mesh, made once.
    names: BTreeMap<usize, Vec<String>>,
    /// Shapes that moved something, by source mesh and target.
    moved: BTreeMap<usize, Vec<bool>>,
    /// The weights nodes start with, by path, where one is above 0.
    defaults: BTreeMap<String, BTreeMap<String, f32>>,
    warnings: Vec<String>,
}

/// A source name as a shape's: trimmed, printable and short.
fn clean(name: &str) -> String {
    let mut name: String = name
        .trim()
        .chars()
        .map(|c| if c.is_control() { '-' } else { c })
        .collect();
    truncate(&mut name, MAX_SHAPE_NAME_BYTES);
    name
}

fn truncate(name: &mut String, bytes: usize) {
    while name.len() > bytes {
        name.pop();
    }
    name.truncate(name.trim_end().len());
}

/// Names for `count` targets: the mesh's own where it has them, "Shape 1"
/// and so on where not, and "(2)" after a name used before.
fn shape_names(extras: Option<&RawValue>, count: usize) -> Vec<String> {
    #[derive(Deserialize)]
    struct Extras {
        #[serde(default, rename = "targetNames")]
        names: Vec<serde_json::Value>,
    }
    let given = extras
        .and_then(|raw| serde_json::from_str::<Extras>(raw.get()).ok())
        .map(|extras| extras.names)
        .unwrap_or_default();
    let mut names: Vec<String> = Vec::with_capacity(count);
    for at in 0..count {
        let name = given
            .get(at)
            .and_then(|name| name.as_str())
            .map(clean)
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("Shape {}", at + 1));
        let unique = if names.contains(&name) {
            (2..)
                .map(|number| {
                    let suffix = format!(" ({number})");
                    let mut base = name.clone();
                    truncate(&mut base, MAX_SHAPE_NAME_BYTES - suffix.len());
                    base + &suffix
                })
                .find(|name| !names.contains(name))
                .expect("finite shape names")
        } else {
            name
        };
        names.push(unique);
    }
    names
}

/// How the vertices of a built mesh came from the source's.
pub(super) struct Built<'a> {
    pub mesh: &'a Mesh,
    /// Each vertex's source index.
    pub sources: &'a [u32],
    /// The length of each source normal, or None when the mesh got flat
    /// normals of its own.
    pub normal_lengths: Option<&'a [f32]>,
}

impl Decoder<'_> {
    /// The names of a source mesh's targets, at most [`MAX_MESH_SHAPES`].
    pub(super) fn mesh_shape_names(&mut self, mesh: usize) -> Vec<String> {
        if let Some(names) = self.shapes.names.get(&mesh) {
            return names.clone();
        }
        let source = &self.doc.meshes[mesh];
        let count = source
            .primitives
            .iter()
            .map(|primitive| primitive.targets.len())
            .max()
            .unwrap_or(0);
        let names = shape_names(source.extras.as_deref(), count.min(MAX_MESH_SHAPES));
        if count > MAX_MESH_SHAPES {
            let mut name = clean(&source.name);
            if name.is_empty() {
                name = format!("#{mesh}");
            }
            self.shapes.warnings.push(format!(
                "Mesh {name:?}: kept the first {MAX_MESH_SHAPES} of {count} blend shapes."
            ));
        }
        self.shapes.names.insert(mesh, names.clone());
        self.shapes.moved.insert(mesh, vec![false; names.len()]);
        names
    }

    /// The blend shapes of one primitive of source mesh `mesh`. One that
    /// cannot be read is left out with a warning; one that moves nothing
    /// here is left out, and named by [`Self::shape_warnings`] when it
    /// moves nothing anywhere.
    pub(super) fn primitive_shapes(
        &mut self,
        mesh: usize,
        targets: &[Target],
        built: &Built<'_>,
        count: usize,
    ) -> Vec<MeshShape> {
        let names = self.mesh_shape_names(mesh);
        let mut shapes = Vec::new();
        for (at, (target, name)) in targets.iter().zip(names).enumerate() {
            let read = |accessor: Option<usize>| {
                accessor
                    .map(|accessor| self.deltas(accessor, count))
                    .transpose()
            };
            let rows = read(target.positions).and_then(|p| Ok((p, read(target.normals)?)));
            match rows {
                Ok((positions, normals)) => {
                    let shape = shape(name, positions.as_deref(), normals.as_deref(), built);
                    if !shape.vertices.is_empty() {
                        self.shapes.moved.get_mut(&mesh).expect("named mesh")[at] = true;
                        shapes.push(shape);
                    }
                }
                Err(failure) => {
                    self.shapes.moved.get_mut(&mesh).expect("named mesh")[at] = true;
                    let mut reason = failure.to_string();
                    truncate(&mut reason, 256);
                    self.shapes
                        .warnings
                        .push(format!("Blend shape {name:?} left out: {reason}."));
                }
            }
        }
        shapes
    }

    /// What the import says about shapes, once every mesh is read.
    pub(super) fn shape_warnings(&mut self) -> Vec<String> {
        let mut warnings = std::mem::take(&mut self.shapes.warnings);
        for (mesh, moved) in &self.shapes.moved {
            for (name, _) in self.shapes.names[mesh]
                .iter()
                .zip(moved)
                .filter(|(_, moved)| !**moved)
            {
                warnings.push(format!("Blend shape {name:?} left out: it moves nothing."));
            }
        }
        warnings.sort_unstable();
        warnings.dedup();
        if warnings.len() > MAX_WARNINGS {
            let more = warnings.len() - MAX_WARNINGS;
            warnings.truncate(MAX_WARNINGS);
            warnings.push(format!("{more} more blend shapes were left out."));
        }
        warnings
    }

    /// The weights a node starts with, by name: its own, or its mesh's.
    /// Zeros are left out.
    pub(super) fn default_weights(
        &mut self,
        node: usize,
        mesh: usize,
        path: &str,
    ) -> BTreeMap<String, f32> {
        let names = self.mesh_shape_names(mesh);
        let weights = self.doc.nodes[node]
            .weights
            .as_ref()
            .or(self.doc.meshes[mesh].weights.as_ref());
        let Some(weights) = weights else {
            return BTreeMap::new();
        };
        let weights: BTreeMap<String, f32> = names
            .into_iter()
            .zip(weights)
            .filter(|(_, weight)| **weight > 0.0)
            .map(|(name, weight)| (name, weight.min(1.0) as f32))
            .collect();
        if !weights.is_empty() {
            self.shapes.defaults.insert(path.into(), weights.clone());
        }
        weights
    }

    /// A VEC3 of 32-bit numbers for each of `count` vertices, with the
    /// accessor's sparse rows over its dense ones, or over zeros.
    fn deltas(&self, index: usize, count: usize) -> Result<Vec<[f32; 3]>, AssetError> {
        let accessor = at(&self.doc.accessors, index, "accessor")?;
        if accessor.count != count {
            return Err(error("it has another number of vertices than its mesh"));
        }
        if accessor.shape != "VEC3" || accessor.component_type != 5126 || accessor.normalized {
            return Err(error("it is not stored as 32-bit numbers"));
        }
        let number = |bytes: &[u8]| -> [f32; 3] {
            std::array::from_fn(|axis| f32::from_bits(u32_at(bytes, axis * 4)))
        };
        let mut rows = if accessor.buffer_view.is_some() {
            self.rows(index, "VEC3", 3, 5126, count)?
                .map(number)
                .collect()
        } else {
            vec![[0.0; 3]; count]
        };
        if let Some(sparse) = &accessor.sparse {
            let sparse: Sparse = serde_json::from_str(sparse.get())
                .map_err(|_| error("its sparse rows cannot be read"))?;
            let width = match sparse.indices.component_type {
                5121 => 1,
                5123 => 2,
                5125 => 4,
                _ => return Err(error("its sparse indices have an unknown type")),
            };
            if sparse.count == 0 || sparse.count > count {
                return Err(error("its sparse rows are more than its vertices"));
            }
            let ids = self.packed(
                sparse.indices.buffer_view,
                sparse.indices.byte_offset,
                sparse.count,
                width,
                width,
            )?;
            let values = self.packed(
                sparse.values.buffer_view,
                sparse.values.byte_offset,
                sparse.count,
                12,
                4,
            )?;
            let mut last = None;
            for (id, value) in ids.chunks_exact(width).zip(values.as_chunks::<12>().0) {
                let id = match width {
                    1 => usize::from(id[0]),
                    2 => usize::from(u16::from_le_bytes([id[0], id[1]])),
                    _ => u32_at(id, 0) as usize,
                };
                if id >= count || last.is_some_and(|last| last >= id) {
                    return Err(error("its sparse indices are out of order or range"));
                }
                last = Some(id);
                rows[id] = number(value);
            }
        }
        if !rows
            .iter()
            .flatten()
            .all(|value| value.is_finite() && value.abs() <= 1_000_000.0)
        {
            return Err(error("it holds a number that is not finite or too large"));
        }
        Ok(rows)
    }

    /// `count` rows of `width` bytes with nothing between them.
    fn packed(
        &self,
        view: usize,
        offset: usize,
        count: usize,
        width: usize,
        alignment: usize,
    ) -> Result<&[u8], AssetError> {
        let (view, bytes) = self.view(view)?;
        let end = count
            .checked_mul(width)
            .and_then(|length| length.checked_add(offset))
            .ok_or_else(|| error("its sparse rows overflow"))?;
        if view.byte_stride.is_some()
            || view.target.is_some()
            || !view
                .byte_offset
                .checked_add(offset)
                .is_some_and(|start| start.is_multiple_of(alignment))
        {
            return Err(error("its sparse rows have an invalid layout"));
        }
        bytes
            .get(offset..end)
            .ok_or_else(|| error("its sparse rows leave their buffer"))
    }

    /// A clip's weights channel. None, with a note in `fallbacks`, when its
    /// node has no shapes. A channel that cannot be read is left out: the
    /// rest of the clip still plays.
    pub(super) fn shape_track(
        &self,
        animation: &Animation,
        channel: &Channel,
        fallbacks: &mut ClipFallbacks,
    ) -> Result<Option<ClipShapeTrack>, AssetError> {
        let Some((target, path)) = channel
            .target
            .node
            .and_then(|node| Some((node, self.paths.get(&node)?.clone())))
        else {
            fallbacks.missing_target = true;
            return Ok(None);
        };
        // The number of weights a key holds counts every target of the
        // mesh, those past the limit too.
        let mesh = self.doc.nodes[target].mesh;
        let targets = mesh.map_or(0, |mesh| {
            self.doc.meshes[mesh]
                .primitives
                .iter()
                .map(|primitive| primitive.targets.len())
                .max()
                .unwrap_or(0)
        });
        let Some(names) = mesh.and_then(|mesh| self.shapes.names.get(&mesh)) else {
            fallbacks.no_shapes = true;
            return Ok(None);
        };
        let sampler = at(&animation.samplers, channel.sampler, "animation sampler")?;
        let interpolation = match sampler.interpolation.as_deref().unwrap_or("LINEAR") {
            "STEP" => Interpolation::Step,
            "LINEAR" => Interpolation::Linear,
            "CUBICSPLINE" => {
                fallbacks.cubic_spline = true;
                Interpolation::Linear
            }
            _ => return Err(error("unknown sampler interpolation")),
        };
        let cubic = sampler.interpolation.as_deref() == Some("CUBICSPLINE");
        let times: Vec<f32> = self
            .rows(sampler.input, "SCALAR", 1, 5126, MAX_VERTICES)?
            .map(|row| f32::from_bits(u32_at(row, 0)))
            .collect();
        if times.len() > MAX_TRACK_KEYS
            || !times
                .iter()
                .all(|t| t.is_finite() && (0.0..=MAX_CLIP_SECONDS).contains(t))
            || times.windows(2).any(|pair| pair[0] >= pair[1])
        {
            return Err(error(
                "key times must be 1..1024 strictly increasing seconds within 0..600",
            ));
        }
        let weights = self.weights(sampler.output, times.len() * targets * 3)?;
        // A cubic key holds its incoming tangents, its values, then its
        // outgoing tangents.
        let stride = targets * if cubic { 3 } else { 1 };
        if weights.len() != times.len() * stride {
            return Err(error("each weights key needs one number per morph target"));
        }
        let mut clamped = false;
        let values = weights
            .chunks_exact(stride)
            .map(|key| {
                key[if cubic { targets } else { 0 }..][..names.len()]
                    .iter()
                    .map(|&weight| {
                        clamped |= !(0.0..=1.0).contains(&weight);
                        weight.clamp(0.0, 1.0)
                    })
                    .collect()
            })
            .collect();
        fallbacks.clamped_weights |= clamped;
        Ok(Some(ClipShapeTrack {
            node: path,
            names: names.clone(),
            interpolation,
            times,
            values,
        }))
    }

    /// A SCALAR accessor of weights: 32-bit numbers, or whole numbers that
    /// stand for 0 to 1 or -1 to 1.
    fn weights(&self, index: usize, most: usize) -> Result<Vec<f32>, AssetError> {
        let accessor = at(&self.doc.accessors, index, "accessor")?;
        let component = accessor.component_type;
        let width = match component {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            5126 => 4,
            _ => return Err(error("their numbers have an unknown type")),
        };
        if accessor.shape != "SCALAR"
            || accessor.normalized != (component != 5126)
            || accessor.count == 0
            || accessor.count > most
        {
            return Err(error("their numbers have an unknown layout"));
        }
        let view = accessor
            .buffer_view
            .ok_or_else(|| error("they have no buffer"))?;
        let (view, bytes) = self.view(view)?;
        let end = accessor
            .count
            .checked_mul(width)
            .and_then(|length| length.checked_add(accessor.byte_offset));
        let bytes = end
            .filter(|_| {
                accessor.sparse.is_none()
                    && view.byte_stride.is_none()
                    && accessor.byte_offset.is_multiple_of(width)
                    && view.byte_offset.is_multiple_of(width)
            })
            .and_then(|end| bytes.get(accessor.byte_offset..end))
            .ok_or_else(|| error("their numbers have an unknown layout"))?;
        bytes
            .chunks_exact(width)
            .map(|row| {
                let value = match component {
                    5120 => (f32::from(row[0] as i8) / 127.0).max(-1.0),
                    5121 => f32::from(row[0]) / 255.0,
                    5122 => (f32::from(i16::from_le_bytes([row[0], row[1]])) / 32767.0).max(-1.0),
                    5123 => f32::from(u16::from_le_bytes([row[0], row[1]])) / 65535.0,
                    _ => f32::from_bits(u32_at(row, 0)),
                };
                value
                    .is_finite()
                    .then_some(value)
                    .ok_or_else(|| error("a weight is not finite"))
            })
            .collect()
    }

    /// Leave out the shapes a clip never moves from the weight their node
    /// starts with: exporters write every shape of a mesh into each clip,
    /// and a clip that holds one still would take it from other clips. A
    /// clip of nothing else keeps them all.
    pub(super) fn drop_still_shapes(&self, tracks: &mut Vec<ClipShapeTrack>, only_shapes: bool) {
        let still: Vec<Vec<bool>> = tracks
            .iter()
            .map(|track| {
                let defaults = self.shapes.defaults.get(&track.node);
                (0..track.names.len())
                    .map(|at| {
                        let rest = defaults
                            .and_then(|defaults| defaults.get(&track.names[at]))
                            .copied()
                            .unwrap_or(0.0);
                        track.values.iter().all(|key| key[at] == rest)
                    })
                    .collect()
            })
            .collect();
        if only_shapes && still.iter().flatten().all(|still| *still) {
            return;
        }
        for (track, still) in tracks.iter_mut().zip(&still) {
            let mut keep = still.iter().map(|still| !still);
            track.names.retain(|_| keep.next().expect("one per name"));
            for key in &mut track.values {
                let mut keep = still.iter().map(|still| !still);
                key.retain(|_| keep.next().expect("one per name"));
            }
        }
        tracks.retain(|track| !track.names.is_empty());
    }
}

/// One shape of a built mesh, from what its target adds to each source
/// vertex.
fn shape(
    name: String,
    positions: Option<&[[f32; 3]]>,
    normals: Option<&[[f32; 3]]>,
    built: &Built<'_>,
) -> MeshShape {
    let vertices = &built.mesh.vertices;
    let still = extent(vertices) * STILL_SHARE;
    let mut turns = vec![[0.0; 3]; vertices.len()];
    match (built.normal_lengths, normals, positions) {
        // An authored normal was made unit length; its change goes along.
        (Some(lengths), Some(normals), _) => {
            for (turn, &source) in turns.iter_mut().zip(built.sources) {
                let length = lengths[source as usize];
                *turn = normals[source as usize].map(|value| (value / length).clamp(-100.0, 100.0));
            }
        }
        // Flat faces stay flat: the change to the moved face's normal.
        (None, _, Some(positions)) => {
            for corners in built.mesh.indices.as_chunks::<3>().0 {
                let moved = corners.map(|corner| {
                    let delta = positions[built.sources[corner as usize] as usize];
                    let from = vertices[corner as usize].position;
                    std::array::from_fn(|axis| from[axis] + delta[axis])
                });
                if let Some(normal) = triangle_normal(moved) {
                    for &corner in corners {
                        let from = vertices[corner as usize].normal;
                        turns[corner as usize] =
                            std::array::from_fn(|axis| normal[axis] - from[axis]);
                    }
                }
            }
        }
        _ => {}
    }
    let mut shape = MeshShape {
        name,
        ..MeshShape::default()
    };
    for (vertex, (&source, turn)) in built.sources.iter().zip(turns).enumerate() {
        let delta = positions.map_or([0.0; 3], |rows| rows[source as usize]);
        let moves = delta.iter().any(|value| value.abs() > still);
        if moves || turn.iter().any(|value| value.abs() > STILL_TURN) {
            shape.vertices.push(vertex as u32);
            shape.positions.push(delta);
            shape.normals.push(turn);
        }
    }
    shape
}

/// The longest side of the box around `vertices`.
fn extent(vertices: &[Vertex]) -> f32 {
    (0..3)
        .map(|axis| {
            let values = vertices.iter().map(|vertex| vertex.position[axis]);
            let low = values.clone().fold(f32::INFINITY, f32::min);
            values.fold(f32::NEG_INFINITY, f32::max) - low
        })
        .fold(0.0, f32::max)
}

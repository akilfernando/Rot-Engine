//! Blend shapes of a mesh: named changes to its vertices, each played by a
//! weight from 0 to 1. A shape keeps only the vertices it moves.
//!
//! In a cooked mesh the shapes follow the indices, and a bit of the vertex
//! count says they are there, so a mesh without shapes keeps its bytes.
use crate::{error, AssetError, Mesh, MAX_CACHE_BYTES, MAX_MESH_VERTICES};
use serde::{Deserialize, Serialize};

/// The most shapes one mesh keeps.
pub const MAX_MESH_SHAPES: usize = 64;
/// The longest shape name, in bytes.
pub const MAX_SHAPE_NAME_BYTES: usize = 64;

/// The bit of a cooked mesh's vertex count that says shapes follow.
pub(crate) const COOKED_FLAG: u32 = 1 << 27;

/// The farthest one shape moves a vertex on one axis, as positions go.
const MAX_MOVE: f32 = 1_000_000.0;
/// Differences of unit normals reach 2. Authored ones may be longer.
const MAX_TURN: f32 = 1_000.0;

/// One blend shape. The three lists run in step, in vertex order.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct MeshShape {
    pub name: String,
    /// The vertices it moves, ascending.
    pub vertices: Vec<u32>,
    /// What a weight of 1 adds to each one's position.
    pub positions: Vec<[f32; 3]>,
    /// What a weight of 1 adds to each one's normal, before it is made unit
    /// length again.
    pub normals: Vec<[f32; 3]>,
}

impl MeshShape {
    /// Its share of [`Mesh::payload_bytes`].
    pub fn payload_bytes(&self) -> usize {
        self.name.len() + self.vertices.len() * 28
    }

    /// The least and most it adds to a position at weight 1, on each axis.
    /// Both hold 0, which is what the vertices it leaves alone get.
    pub fn reach(&self) -> [[f32; 3]; 2] {
        self.positions
            .iter()
            .fold([[0.0; 3]; 2], |[low, high], delta| {
                [
                    std::array::from_fn(|axis| low[axis].min(delta[axis])),
                    std::array::from_fn(|axis| high[axis].max(delta[axis])),
                ]
            })
    }
}

/// Whether `name` can be a shape's.
pub fn valid_shape_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SHAPE_NAME_BYTES
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

impl Mesh {
    pub fn shape(&self, name: &str) -> Option<&MeshShape> {
        self.shapes.iter().find(|shape| shape.name == name)
    }

    /// The vertices with `weights` played: what the renderer's vertex stage
    /// works out before skinning, on the CPU.
    pub fn shaped_vertices<'a>(
        &self,
        weights: impl IntoIterator<Item = (&'a str, f32)>,
    ) -> Vec<crate::Vertex> {
        let mut vertices = self.vertices.clone();
        for (name, weight) in weights {
            let Some(shape) = self.shape(name) else {
                continue;
            };
            for (row, &vertex) in shape.vertices.iter().enumerate() {
                let vertex = &mut vertices[vertex as usize];
                for axis in 0..3 {
                    vertex.position[axis] += shape.positions[row][axis] * weight;
                    vertex.normal[axis] += shape.normals[row][axis] * weight;
                }
            }
        }
        for vertex in &mut vertices {
            let length = vertex.normal.iter().map(|n| n * n).sum::<f32>().sqrt();
            if length > 1e-6 {
                vertex.normal = vertex.normal.map(|n| n / length);
            }
        }
        vertices
    }

    /// Reject shapes with bad names, order or numbers.
    pub(crate) fn validate_shapes(&self) -> Result<(), AssetError> {
        let bad = |shape: &MeshShape| {
            !valid_shape_name(&shape.name)
                || shape.vertices.is_empty()
                || shape.positions.len() != shape.vertices.len()
                || shape.normals.len() != shape.vertices.len()
                || shape.vertices.windows(2).any(|pair| pair[0] >= pair[1])
                || shape
                    .vertices
                    .last()
                    .is_some_and(|&last| last as usize >= self.vertices.len())
                || !within(&shape.positions, MAX_MOVE)
                || !within(&shape.normals, MAX_TURN)
        };
        if self.shapes.len() > MAX_MESH_SHAPES
            || self.shapes.iter().any(bad)
            || (1..self.shapes.len()).any(|at| {
                self.shapes[..at]
                    .iter()
                    .any(|shape| shape.name == self.shapes[at].name)
            })
        {
            return Err(error("mesh contains invalid blend shapes"));
        }
        Ok(())
    }
}

/// Whether every number is finite and at most `limit` from 0.
fn within(rows: &[[f32; 3]], limit: f32) -> bool {
    rows.iter()
        .flatten()
        .all(|value| value.is_finite() && value.abs() <= limit)
}

/// The cooked length of `shapes`, their count included; 0 for none.
pub(crate) fn cooked_length(shapes: &[MeshShape]) -> usize {
    if shapes.is_empty() {
        return 0;
    }
    4 + shapes
        .iter()
        .map(|shape| 8 + shape.payload_bytes())
        .sum::<usize>()
}

/// Append `shapes`: their count, then each one's name length, vertex count,
/// name, vertices, position changes and normal changes.
pub(crate) fn encode(shapes: &[MeshShape], bytes: &mut Vec<u8>) {
    if shapes.is_empty() {
        return;
    }
    let mut word = |value: u32| bytes.extend_from_slice(&value.to_le_bytes());
    word(shapes.len() as u32);
    for shape in shapes {
        word(shape.name.len() as u32);
        word(shape.vertices.len() as u32);
    }
    for shape in shapes {
        bytes.extend_from_slice(shape.name.as_bytes());
        for &vertex in &shape.vertices {
            bytes.extend_from_slice(&vertex.to_le_bytes());
        }
        for value in shape.positions.iter().chain(&shape.normals).flatten() {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
}

/// Read what [`encode`] wrote. `bytes` must hold exactly that.
pub(crate) fn decode(bytes: &[u8]) -> Result<Vec<MeshShape>, AssetError> {
    let mut rest = bytes;
    let fail = || error("invalid binary mesh blend shapes");
    let count = word(&mut rest).ok_or_else(fail)? as usize;
    if !(1..=MAX_MESH_SHAPES).contains(&count) || bytes.len() > MAX_CACHE_BYTES {
        return Err(fail());
    }
    let sizes = (0..count)
        .map(|_| {
            let name = word(&mut rest)? as usize;
            let vertices = word(&mut rest)? as usize;
            (name <= MAX_SHAPE_NAME_BYTES && vertices <= MAX_MESH_VERTICES)
                .then_some((name, vertices))
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(fail)?;
    let shapes = sizes
        .into_iter()
        .map(|(name, vertices)| {
            let name = std::str::from_utf8(take(&mut rest, name)?).ok()?.to_owned();
            let ids = take(&mut rest, vertices * 4)?;
            let positions = take(&mut rest, vertices * 12)?;
            let normals = take(&mut rest, vertices * 12)?;
            Some(MeshShape {
                name,
                vertices: ids
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|bytes| u32::from_le_bytes(*bytes))
                    .collect(),
                positions: rows(positions),
                normals: rows(normals),
            })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(fail)?;
    if !rest.is_empty() {
        return Err(fail());
    }
    Ok(shapes)
}

fn take<'a>(rest: &mut &'a [u8], length: usize) -> Option<&'a [u8]> {
    let (taken, after) = rest.split_at_checked(length)?;
    *rest = after;
    Some(taken)
}

fn word(rest: &mut &[u8]) -> Option<u32> {
    take(rest, 4).map(|bytes| u32::from_le_bytes(bytes.try_into().expect("four bytes")))
}

fn rows(bytes: &[u8]) -> Vec<[f32; 3]> {
    bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|row| {
            std::array::from_fn(|axis| {
                f32::from_le_bytes(row[axis * 4..][..4].try_into().expect("four bytes"))
            })
        })
        .collect()
}

/// The shapes of a mesh made of the source vertices `kept`, in that order.
/// A shape that moves none of them is left out.
pub(crate) fn pick(shapes: &[MeshShape], kept: &[usize]) -> Vec<MeshShape> {
    shapes
        .iter()
        .filter_map(|shape| {
            let mut picked = MeshShape {
                name: shape.name.clone(),
                ..MeshShape::default()
            };
            for (at, &source) in kept.iter().enumerate() {
                if let Ok(row) = shape.vertices.binary_search(&(source as u32)) {
                    picked.vertices.push(at as u32);
                    picked.positions.push(shape.positions[row]);
                    picked.normals.push(shape.normals[row]);
                }
            }
            (!picked.vertices.is_empty()).then_some(picked)
        })
        .collect()
}

/// For each vertex, its rows in every shape as numbers to compare: two
/// vertices with different lists do not move together.
pub(crate) fn move_keys(mesh: &Mesh) -> Vec<Vec<u32>> {
    if mesh.shapes.is_empty() {
        return Vec::new();
    }
    let mut keys = vec![Vec::new(); mesh.vertices.len()];
    for (index, shape) in mesh.shapes.iter().enumerate() {
        for (row, &vertex) in shape.vertices.iter().enumerate() {
            let key: &mut Vec<u32> = &mut keys[vertex as usize];
            key.push(index as u32);
            key.extend(
                shape.positions[row]
                    .iter()
                    .chain(&shape.normals[row])
                    .map(|value| value.to_bits()),
            );
        }
    }
    keys
}

//! Cut a convex, closed mesh into convex pieces: the regions nearest to each
//! of a number of points strewn inside it from a seed. Every piece is closed;
//! what was the mesh's surface keeps its normals and UVs, and the cuts are
//! flat and kept apart so they can have a material of their own.
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::Write as _;
use std::path::Path;

use glam::{DVec2, DVec3};
use serde_json::json;

use crate::{Mesh, Vertex};

pub const MIN_PIECES: usize = 4;
pub const MAX_PIECES: usize = 32;
/// The most triangles the mesh to cut may have.
pub const MAX_CUT_TRIANGLES: usize = 5_000;
/// How often the points move to the middle of their region, so that no
/// region is a sliver.
const EVEN_OUT: usize = 2;

#[derive(Clone, Debug, PartialEq)]
pub enum FractureError {
    Pieces(usize),
    TooManyTriangles(usize),
    /// Edges that do not join exactly two faces.
    Open(usize),
    Concave,
    /// It holds no volume.
    Flat,
    Cancelled,
    /// The cuts did not add up; another seed can.
    Failed,
}

impl fmt::Display for FractureError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pieces(count) => write!(
                formatter,
                "{count} pieces: choose {MIN_PIECES} to {MAX_PIECES}."
            ),
            Self::TooManyTriangles(count) => write!(
                formatter,
                "The mesh has {count} triangles; at most {MAX_CUT_TRIANGLES} can be cut."
            ),
            Self::Open(edges) => write!(
                formatter,
                "The mesh is open: {edges} of its edges do not join two faces."
            ),
            Self::Concave => write!(
                formatter,
                "The mesh is not convex: it has a dent, a hole or separate parts."
            ),
            Self::Flat => write!(formatter, "The mesh is flat: it holds no volume."),
            Self::Cancelled => write!(formatter, "Cancelled."),
            Self::Failed => write!(formatter, "The cuts did not fit. Try another seed."),
        }
    }
}

impl std::error::Error for FractureError {}

/// One piece, in the units of the mesh it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// Its centre of mass. The meshes are laid out around it.
    pub center: [f32; 3],
    /// Its part of the whole volume, 0 to 1.
    pub share: f64,
    /// All its faces, closed.
    pub whole: Mesh,
    /// What was the surface of the mesh; `None` for a piece from the middle.
    pub outside: Option<Mesh>,
    /// The cuts, with flat normals and UVs of one unit a repeat.
    pub inside: Mesh,
}

#[derive(Clone, Copy, Debug)]
struct Corner {
    at: DVec3,
    normal: DVec3,
    uv: DVec2,
}

#[derive(Clone, Debug)]
struct Face {
    corners: Vec<Corner>,
    cut: bool,
}

/// SplitMix64, so that a seed means the same on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }
}

/// Cut `mesh` into `count` pieces. `size` is the scale it is seen at, so a
/// stretched object still breaks into even lumps. `cancelled` is asked
/// between cuts.
pub fn fracture(
    mesh: &Mesh,
    size: [f32; 3],
    count: usize,
    seed: u64,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Piece>, FractureError> {
    if !(MIN_PIECES..=MAX_PIECES).contains(&count) {
        return Err(FractureError::Pieces(count));
    }
    let triangles = mesh.indices.len() / 3;
    if triangles > MAX_CUT_TRIANGLES {
        return Err(FractureError::TooManyTriangles(triangles));
    }
    let size = DVec3::from_array(size.map(f64::from)).abs();
    let (faces, extent) = body(mesh, size)?;
    let planes = planes(&faces, extent, cancelled)?;
    let (volume, _) = measure(&faces);

    let mut random = Random(seed);
    let (low, high) = bounds(&faces);
    let mut points = Vec::with_capacity(count);
    let mut tries = 0;
    while points.len() < count {
        tries += 1;
        if tries > 100_000 {
            return Err(FractureError::Failed);
        }
        let at = low + (high - low) * DVec3::new(random.next(), random.next(), random.next());
        if planes.iter().all(|(normal, far)| normal.dot(at) < *far) {
            points.push(at);
        }
    }
    let mut cells = Vec::new();
    for round in 0..=EVEN_OUT {
        cells.clear();
        for index in 0..count {
            if cancelled() {
                return Err(FractureError::Cancelled);
            }
            let cell = region(&faces, &points, index, extent);
            let (volume, center) = measure(&cell);
            if volume <= 0.0 || !center.is_finite() {
                return Err(FractureError::Failed);
            }
            cells.push((cell, volume, center));
        }
        if round < EVEN_OUT {
            points = cells.iter().map(|(_, _, center)| *center).collect();
        }
    }
    let sum: f64 = cells.iter().map(|(_, volume, _)| volume).sum();
    if (sum / volume - 1.0).abs() > 1.0e-4 || cells.iter().any(|(cell, ..)| open_edges(cell) > 0) {
        return Err(FractureError::Failed);
    }
    Ok(cells
        .into_iter()
        .map(|(cell, own, center)| {
            let mesh = |keep: &dyn Fn(&Face) -> bool, uvs| {
                build(
                    cell.iter().filter(|face| keep(face)),
                    center,
                    size,
                    extent,
                    uvs,
                )
            };
            let has_uvs = mesh_has_uvs(&cell);
            Piece {
                center: (center / size).as_vec3().to_array(),
                share: own / volume,
                whole: mesh(&|_| true, false),
                outside: cell
                    .iter()
                    .any(|face| !face.cut)
                    .then(|| mesh(&|face| !face.cut, has_uvs)),
                inside: mesh(&|face| face.cut, true),
            }
        })
        .collect())
}

/// Corners without a UV hold NaN.
fn mesh_has_uvs(cell: &[Face]) -> bool {
    cell.iter()
        .filter(|face| !face.cut)
        .all(|face| face.corners.iter().all(|corner| corner.uv.is_finite()))
}

/// The triangles of the mesh with corners that lie together made one, or why
/// it does not enclose a volume. Also its largest extent.
fn body(mesh: &Mesh, size: DVec3) -> Result<(Vec<Face>, f64), FractureError> {
    let points: Vec<DVec3> = mesh
        .vertices
        .iter()
        .map(|vertex| DVec3::from_array(vertex.position.map(f64::from)) * size)
        .collect();
    let (low, high) = points.iter().fold(
        (DVec3::INFINITY, DVec3::NEG_INFINITY),
        |(low, high), point| (low.min(*point), high.max(*point)),
    );
    let extent = (high - low).max_element();
    if !(extent.is_finite() && extent > 0.0) {
        return Err(FractureError::Flat);
    }
    let points = weld(&points, extent * 1.0e-5);
    let uvs = mesh.texcoords.as_ref().filter(|_| mesh.has_complete_uvs());
    let mut faces: Vec<Face> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|triangle| {
            let corners = triangle.map(|index| {
                let index = index as usize;
                Corner {
                    at: points[index],
                    normal: DVec3::from_array(mesh.vertices[index].normal.map(f64::from)),
                    uv: uvs.map_or(DVec2::NAN, |uvs| {
                        DVec2::from_array(uvs[index].map(f64::from))
                    }),
                }
            });
            let [a, b, c] = corners.map(|corner| corner.at);
            (a != b && b != c && c != a).then(|| Face {
                corners: corners.to_vec(),
                cut: false,
            })
        })
        .collect();
    let open = open_edges(&faces);
    if open > 0 {
        return Err(FractureError::Open(open));
    }
    let (volume, _) = measure(&faces);
    if volume.abs() < extent.powi(3) * 1.0e-6 {
        return Err(FractureError::Flat);
    }
    if volume < 0.0 {
        for face in &mut faces {
            face.corners.reverse();
        }
    }
    Ok((faces, extent))
}

/// Each point, or the first one before it no further than `near`.
fn weld(points: &[DVec3], near: f64) -> Vec<DVec3> {
    let mut cells: HashMap<[i64; 3], Vec<DVec3>> = HashMap::new();
    points
        .iter()
        .map(|point| {
            let cell = (*point / near).floor().as_i64vec3().to_array();
            for step in 0..27 {
                let next = [
                    cell[0] + step % 3 - 1,
                    cell[1] + step / 3 % 3 - 1,
                    cell[2] + step / 9 - 1,
                ];
                let found = cells
                    .get(&next)
                    .and_then(|known| known.iter().find(|known| known.distance(*point) <= near));
                if let Some(found) = found {
                    return *found;
                }
            }
            cells.entry(cell).or_default().push(*point);
            *point
        })
        .collect()
}

fn key(at: DVec3) -> [u64; 3] {
    // Adding 0 makes -0 the same point as 0.
    at.to_array().map(|axis| (axis + 0.0).to_bits())
}

/// How many edges do not run once each way.
fn open_edges(faces: &[Face]) -> usize {
    let mut edges: BTreeMap<_, [usize; 2]> = BTreeMap::new();
    for face in faces {
        for (index, corner) in face.corners.iter().enumerate() {
            let next = &face.corners[(index + 1) % face.corners.len()];
            let (a, b) = (key(corner.at), key(next.at));
            let way = usize::from(a > b);
            edges
                .entry(if a < b { (a, b) } else { (b, a) })
                .or_default()[way] += 1;
        }
    }
    edges.values().filter(|ways| **ways != [1, 1]).count()
}

fn bounds(faces: &[Face]) -> (DVec3, DVec3) {
    faces.iter().flat_map(|face| &face.corners).fold(
        (DVec3::INFINITY, DVec3::NEG_INFINITY),
        |(low, high), corner| (low.min(corner.at), high.max(corner.at)),
    )
}

/// The faces' normals and distances, if every corner lies behind every face.
fn planes(
    faces: &[Face],
    extent: f64,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<(DVec3, f64)>, FractureError> {
    let mut points: Vec<DVec3> = faces
        .iter()
        .flat_map(|face| face.corners.iter().map(|corner| corner.at))
        .collect();
    points.sort_unstable_by_key(|point| key(*point));
    points.dedup();
    let mut planes = Vec::new();
    for face in faces {
        if cancelled() {
            return Err(FractureError::Cancelled);
        }
        let [a, b, c] = [0, 1, 2].map(|index| face.corners[index].at);
        let cross = (b - a).cross(c - a);
        // Rounding turns a face thinner than this too far to say anything
        // about its direction.
        let longest = (b - a).length().max((c - b).length()).max((a - c).length());
        if cross.length() <= longest * extent * 1.0e-4 {
            continue;
        }
        let normal = cross.normalize();
        let far = normal.dot(a);
        if points
            .iter()
            .any(|point| normal.dot(*point) - far > extent * 1.0e-3)
        {
            return Err(FractureError::Concave);
        }
        planes.push((normal, far));
    }
    Ok(planes)
}

/// The volume and the centre of mass.
fn measure(faces: &[Face]) -> (f64, DVec3) {
    let Some(origin) = faces.first().map(|face| face.corners[0].at) else {
        return (0.0, DVec3::NAN);
    };
    let (mut volume, mut center) = (0.0, DVec3::ZERO);
    for face in faces {
        let a = face.corners[0].at - origin;
        for pair in face.corners[1..].windows(2) {
            let (b, c) = (pair[0].at - origin, pair[1].at - origin);
            let part = a.dot(b.cross(c)) / 6.0;
            volume += part;
            center += (a + b + c) * (part / 4.0);
        }
    }
    (volume, origin + center / volume)
}

/// What of the body lies nearer to point `index` than to any other.
fn region(faces: &[Face], points: &[DVec3], index: usize, extent: f64) -> Vec<Face> {
    let own = points[index];
    let mut others: Vec<DVec3> = points
        .iter()
        .enumerate()
        .filter(|(other, _)| *other != index)
        .map(|(_, at)| *at)
        .collect();
    // The nearest cut away the most.
    others.sort_by(|a, b| {
        let near = |at: &DVec3| at.distance_squared(own);
        near(a).total_cmp(&near(b))
    });
    let mut cell = faces.to_vec();
    for other in others {
        let normal = (other - own).normalize_or_zero();
        if normal == DVec3::ZERO {
            return Vec::new();
        }
        cell = clip(
            cell,
            normal,
            normal.dot((own + other) * 0.5),
            extent * 1.0e-6,
        );
    }
    cell
}

/// The part of a convex body behind a plane, closed again with one flat face.
fn clip(faces: Vec<Face>, normal: DVec3, far: f64, near: f64) -> Vec<Face> {
    let side = |at: DVec3| {
        let off = normal.dot(at) - far;
        if off.abs() <= near {
            0.0
        } else {
            off
        }
    };
    if faces
        .iter()
        .all(|face| face.corners.iter().all(|corner| side(corner.at) <= 0.0))
    {
        return faces;
    }
    let mut kept = Vec::with_capacity(faces.len() + 1);
    let mut rim: BTreeMap<[u64; 3], DVec3> = BTreeMap::new();
    for face in faces {
        if face.corners.iter().all(|corner| side(corner.at) >= 0.0) {
            continue;
        }
        let mut corners = Vec::with_capacity(face.corners.len() + 1);
        for (index, corner) in face.corners.iter().enumerate() {
            let next = &face.corners[(index + 1) % face.corners.len()];
            let (here, there) = (side(corner.at), side(next.at));
            if here <= 0.0 {
                corners.push(*corner);
                if here == 0.0 {
                    rim.insert(key(corner.at), corner.at);
                }
            }
            if here * there < 0.0 {
                // From the same end for both faces at this edge, so that
                // both get the very same point.
                let (a, b, from, to) = if key(corner.at) < key(next.at) {
                    (corner, next, here, there)
                } else {
                    (next, corner, there, here)
                };
                let along = from / (from - to);
                let cut = Corner {
                    at: a.at.lerp(b.at, along),
                    normal: a.normal.lerp(b.normal, along),
                    uv: a.uv.lerp(b.uv, along),
                };
                rim.insert(key(cut.at), cut.at);
                corners.push(cut);
            }
        }
        if corners.len() >= 3 {
            kept.push(Face {
                corners,
                cut: face.cut,
            });
        }
    }
    if rim.len() >= 3 {
        let middle = rim.values().sum::<DVec3>() / rim.len() as f64;
        let (across, up) = axes(normal);
        let mut corners: Vec<Corner> = rim
            .into_values()
            .map(|at| Corner {
                at,
                normal,
                uv: DVec2::new(across.dot(at), up.dot(at)),
            })
            .collect();
        let angle = |corner: &Corner| {
            let arm = corner.at - middle;
            up.dot(arm).atan2(across.dot(arm))
        };
        corners.sort_by(|a, b| angle(a).total_cmp(&angle(b)));
        kept.push(Face { corners, cut: true });
    }
    kept
}

/// Two directions in the plane with this normal, counterclockwise about it.
fn axes(normal: DVec3) -> (DVec3, DVec3) {
    let across = if normal.y.abs() < 0.9 {
        DVec3::Y.cross(normal)
    } else {
        DVec3::X.cross(normal)
    }
    .normalize();
    (across, normal.cross(across))
}

/// A mesh around `center`, back in the source's own units.
fn build<'a>(
    faces: impl Iterator<Item = &'a Face>,
    center: DVec3,
    size: DVec3,
    extent: f64,
    with_uvs: bool,
) -> Mesh {
    let mut vertices = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for face in faces {
        let first = vertices.len() as u32;
        let count = face.corners.len() as u32;
        let mut push = |corner: &Corner| {
            // A cut's normal is one of the scaled body; the source's own are
            // in its units already.
            let normal = if face.cut {
                corner.normal * size
            } else {
                corner.normal
            };
            vertices.push(Vertex {
                position: ((corner.at - center) / size).as_vec3().to_array(),
                normal: normal.normalize_or(DVec3::Y).as_vec3().to_array(),
            });
            uvs.push(corner.uv.as_vec2().to_array());
        };
        face.corners.iter().for_each(&mut push);
        let start = face.corners[0].at;
        let thin = face.corners[1..].windows(2).any(|pair| {
            (pair[0].at - start).cross(pair[1].at - start).length() < extent * extent * 1.0e-9
        });
        if thin && count > 3 {
            // Corners in a line with the first: fan from the middle instead.
            let each = 1.0 / f64::from(count);
            push(&Corner {
                at: face.corners.iter().map(|corner| corner.at).sum::<DVec3>() * each,
                normal: face.corners.iter().map(|corner| corner.normal).sum(),
                uv: face.corners.iter().map(|corner| corner.uv).sum::<DVec2>() * each,
            });
            for index in 0..count {
                indices.extend([first + count, first + index, first + (index + 1) % count]);
            }
        } else {
            for index in 1..count - 1 {
                indices.extend([first, first + index, first + index + 1]);
            }
        }
    }
    Mesh {
        vertices,
        indices,
        texcoords: with_uvs.then_some(uvs),
        tangents: None,
        skin_joints: None,
        skin_weights: None,
        colors: None,
        shapes: Vec::new(),
        terrain: false,
    }
}

/// The meshes as one GLB file, each a node with its name.
pub fn meshes_glb(meshes: &[(String, &Mesh)]) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    let (mut views, mut accessors) = (Vec::new(), Vec::new());
    let (mut nodes, mut records) = (Vec::new(), Vec::new());
    for (name, mesh) in meshes {
        let mut add = |bytes: Vec<u8>, component: u32, kind: &str, count: usize| {
            views.push(json!({"buffer":0,"byteOffset":bin.len(),"byteLength":bytes.len()}));
            bin.extend(bytes);
            accessors.push(json!({
                "bufferView":views.len() - 1,"componentType":component,"count":count,"type":kind
            }));
            accessors.len() - 1
        };
        let floats = |values: &mut dyn Iterator<Item = f32>| -> Vec<u8> {
            values.flat_map(f32::to_le_bytes).collect()
        };
        let count = mesh.vertices.len();
        let position = add(
            floats(&mut mesh.vertices.iter().flat_map(|vertex| vertex.position)),
            5126,
            "VEC3",
            count,
        );
        let normal = add(
            floats(&mut mesh.vertices.iter().flat_map(|vertex| vertex.normal)),
            5126,
            "VEC3",
            count,
        );
        let mut attributes = json!({"POSITION":position,"NORMAL":normal});
        if let Some(uvs) = &mesh.texcoords {
            // V runs down in glTF.
            attributes["TEXCOORD_0"] = json!(add(
                floats(&mut uvs.iter().flat_map(|[u, v]| [*u, 1.0 - v])),
                5126,
                "VEC2",
                count,
            ));
        }
        let indices = add(
            mesh.indices
                .iter()
                .flat_map(|id| id.to_le_bytes())
                .collect(),
            5125,
            "SCALAR",
            mesh.indices.len(),
        );
        let (low, high) = mesh.vertices.iter().fold(
            ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]),
            |(low, high), vertex| {
                let at = vertex.position;
                (
                    [0, 1, 2].map(|axis| low[axis].min(at[axis])),
                    [0, 1, 2].map(|axis| high[axis].max(at[axis])),
                )
            },
        );
        accessors[position]["min"] = json!(low);
        accessors[position]["max"] = json!(high);
        nodes.push(json!({"name":name,"mesh":records.len()}));
        records.push(json!({"primitives":[{"attributes":attributes,"indices":indices}]}));
    }
    let document = json!({
        "asset":{"version":"2.0","generator":"Rot Create Pieces"},
        "scenes":[{"nodes":(0..nodes.len()).collect::<Vec<_>>()}],
        "scene":0,
        "nodes":nodes,
        "meshes":records,
        "buffers":[{"byteLength":bin.len()}],
        "bufferViews":views,
        "accessors":accessors,
    });
    let mut text = serde_json::to_vec(&document).expect("plain JSON");
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut bytes = b"glTF".to_vec();
    bytes.extend(2_u32.to_le_bytes());
    bytes.extend(((28 + text.len() + bin.len()) as u32).to_le_bytes());
    bytes.extend((text.len() as u32).to_le_bytes());
    bytes.extend(b"JSON");
    bytes.extend(text);
    bytes.extend((bin.len() as u32).to_le_bytes());
    bytes.extend(b"BIN\0");
    bytes.extend(bin);
    bytes
}

/// Write a new model file in Assets, whole at once, under `stem` or the first
/// numbered name that is free here and with the extension `beside`. Returns
/// its path in the project.
pub fn publish_model(
    project_root: &Path,
    stem: &str,
    beside: &str,
    bytes: &[u8],
) -> std::io::Result<String> {
    let folder = project_root.join("Assets");
    std::fs::create_dir_all(&folder)?;
    let mut staged = tempfile::NamedTempFile::new_in(&folder)?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    for number in 1..10_000 {
        let name = if number == 1 {
            stem.to_owned()
        } else {
            format!("{stem} {number}")
        };
        let taken = |extension: &str| {
            let path = folder.join(format!("{name}.{extension}"));
            path.symlink_metadata().is_ok()
        };
        if taken("glb") || taken(beside) {
            continue;
        }
        match staged.persist_noclobber(folder.join(format!("{name}.glb"))) {
            Ok(_) => return Ok(format!("Assets/{name}.glb")),
            Err(failed) if failed.error.kind() == std::io::ErrorKind::AlreadyExists => {
                staged = failed.file;
            }
            Err(failed) => return Err(failed.error),
        }
    }
    Err(std::io::Error::other(
        "Assets has no free name for the pieces.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A solid from its faces, each a flat ring seen counterclockwise.
    fn solid(faces: &[Vec<[f32; 3]>]) -> Mesh {
        let (mut vertices, mut texcoords, mut indices) = (Vec::new(), Vec::new(), Vec::new());
        for ring in faces {
            let at = |index: usize| glam::Vec3::from_array(ring[index]);
            let normal = (at(1) - at(0)).cross(at(2) - at(0)).normalize();
            let first = vertices.len() as u32;
            for (index, position) in ring.iter().enumerate() {
                vertices.push(Vertex {
                    position: *position,
                    normal: normal.to_array(),
                });
                let turn = index as f32 / ring.len() as f32 * std::f32::consts::TAU;
                texcoords.push([0.5 + turn.cos() * 0.5, 0.5 + turn.sin() * 0.5]);
            }
            for index in 1..ring.len() as u32 - 1 {
                indices.extend([first, first + index, first + index + 1]);
            }
        }
        Mesh {
            vertices,
            indices,
            texcoords: Some(texcoords),
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        }
    }

    /// An upright prism, one unit high, over a regular polygon.
    fn prism(sides: usize, radius: f32) -> Mesh {
        let corner = |side: usize, y: f32| {
            let turn = (side % sides) as f32 / sides as f32 * std::f32::consts::TAU
                + std::f32::consts::FRAC_PI_4;
            [turn.sin() * radius, y, turn.cos() * radius]
        };
        let mut faces: Vec<Vec<[f32; 3]>> = (0..sides)
            .map(|side| {
                vec![
                    corner(side, -0.5),
                    corner(side + 1, -0.5),
                    corner(side + 1, 0.5),
                    corner(side, 0.5),
                ]
            })
            .collect();
        faces.push((0..sides).map(|side| corner(side, 0.5)).collect());
        faces.push((0..sides).rev().map(|side| corner(side, -0.5)).collect());
        solid(&faces)
    }

    fn cube() -> Mesh {
        prism(4, std::f32::consts::FRAC_1_SQRT_2)
    }

    fn sphere() -> Mesh {
        let (rows, sides) = (10, 16);
        let at = |row: usize, side: usize| {
            let fall = row as f32 / rows as f32 * std::f32::consts::PI;
            let turn = (side % sides) as f32 / sides as f32 * std::f32::consts::TAU;
            let ring = if row == 0 || row == rows {
                0.0
            } else {
                fall.sin()
            };
            [
                ring * turn.sin() * 0.5,
                fall.cos() * 0.5,
                ring * turn.cos() * 0.5,
            ]
        };
        let mut faces = Vec::new();
        for row in 0..rows {
            for side in 0..sides {
                let mut ring = vec![at(row + 1, side), at(row + 1, side + 1)];
                if row + 1 == rows {
                    ring.pop();
                }
                ring.push(at(row, side + 1));
                if row > 0 {
                    ring.push(at(row, side));
                }
                faces.push(ring);
            }
        }
        solid(&faces)
    }

    fn cut(mesh: &Mesh, count: usize, seed: u64) -> Result<Vec<Piece>, FractureError> {
        fracture(mesh, [1.0; 3], count, seed, &|| false)
    }

    /// A mesh's triangles as faces, corners that lie together made one.
    fn faces(mesh: &Mesh, size: DVec3) -> Vec<Face> {
        let points: Vec<DVec3> = mesh
            .vertices
            .iter()
            .map(|vertex| DVec3::from_array(vertex.position.map(f64::from)) * size)
            .collect();
        let points = weld(&points, 1.0e-6);
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|triangle| Face {
                corners: triangle
                    .map(|index| Corner {
                        at: points[index as usize],
                        normal: DVec3::ZERO,
                        uv: DVec2::ZERO,
                    })
                    .to_vec(),
                cut: false,
            })
            .collect()
    }

    #[test]
    fn pieces_are_closed_convex_and_add_up_to_the_whole() {
        for (name, mesh, size) in [
            ("box", &cube(), [1.0_f32, 1.0, 1.0]),
            ("plank", &cube(), [4.0, 0.2, 1.0]),
            ("cylinder", &prism(24, 0.5), [1.0; 3]),
            ("sphere", &sphere(), [2.0; 3]),
            ("prism", &prism(3, 0.5), [1.0; 3]),
        ] {
            let scaled = DVec3::from_array(size.map(f64::from));
            let (whole, _) = measure(&body(mesh, scaled).unwrap().0);
            for count in [4, 8, 32] {
                for seed in 0..6 {
                    let told = format!("{name}, {count} pieces, seed {seed}");
                    let pieces = fracture(mesh, size, count, seed, &|| false)
                        .unwrap_or_else(|error| panic!("{told}: {error}"));
                    assert_eq!(pieces.len(), count, "{told}");
                    let mut sum = 0.0;
                    for piece in &pieces {
                        let faces = faces(&piece.whole, scaled);
                        assert_eq!(open_edges(&faces), 0, "{told}");
                        assert!(planes(&faces, 1.0, &|| false).is_ok(), "{told}");
                        let (volume, center) = measure(&faces);
                        assert!((volume / whole - piece.share).abs() < 1.0e-5, "{told}");
                        assert!(volume > whole / count as f64 * 0.05, "{told}: a sliver");
                        assert!(center.length() < 1.0e-4, "{told}: {center}");
                        sum += volume;
                        // Outside and inside are the whole, split in two.
                        let split = piece.inside.indices.len()
                            + piece.outside.as_ref().map_or(0, |mesh| mesh.indices.len());
                        assert_eq!(split, piece.whole.indices.len(), "{told}");
                        assert!(piece.inside.has_complete_uvs());
                    }
                    assert!(
                        (sum / whole - 1.0).abs() < 1.0e-5,
                        "{told}: {sum} of {whole}"
                    );
                }
            }
        }
    }

    /// The cuts are flat: every corner of a cut triangle has the triangle's
    /// own normal, also when the object is stretched.
    #[test]
    fn cut_faces_have_flat_normals_and_the_surface_keeps_its_own() {
        for size in [[1.0; 3], [3.0, 0.5, 1.0]] {
            for piece in fracture(&cube(), size, 12, 3, &|| false).unwrap() {
                for triangle in piece.inside.indices.as_chunks::<3>().0 {
                    let corners = triangle.map(|index| &piece.inside.vertices[index as usize]);
                    let [a, b, c] =
                        corners.map(|corner| DVec3::from_array(corner.position.map(f64::from)));
                    let cross = (b - a).cross(c - a);
                    if cross.length() < 1.0e-6 {
                        continue;
                    }
                    for corner in corners {
                        let normal = DVec3::from_array(corner.normal.map(f64::from));
                        assert!(normal.dot(cross.normalize()) > 0.999, "{normal} {cross}");
                    }
                }
                for vertex in piece.outside.iter().flat_map(|mesh| &mesh.vertices) {
                    let normal = vertex.normal.map(f32::abs);
                    assert_eq!(normal.iter().filter(|axis| **axis > 0.999).count(), 1);
                }
            }
        }
    }

    #[test]
    fn the_same_seed_cuts_the_same_and_another_does_not() {
        let first = cut(&cube(), 10, 7).unwrap();
        assert_eq!(first, cut(&cube(), 10, 7).unwrap());
        assert_ne!(first, cut(&cube(), 10, 8).unwrap());
    }

    #[test]
    fn a_mesh_that_cannot_be_cut_says_why() {
        let refused = |mesh: &Mesh| cut(mesh, 8, 1).unwrap_err();
        let mut open = cube();
        open.indices.truncate(open.indices.len() - 6);
        assert_eq!(refused(&open), FractureError::Open(4));
        let mut plane = cube();
        plane.indices.drain(6..);
        assert_eq!(refused(&plane), FractureError::Open(4), "only its rim");
        // Push the middle of one face in: a pyramid-shaped dent.
        let mut dented = cube();
        let face: Vec<u32> = dented.indices[..6].to_vec();
        let mut rim = face.clone();
        rim.sort_unstable();
        rim.dedup();
        assert_eq!(rim.len(), 4);
        let middle = dented.vertices.len() as u32;
        dented.vertices.push(Vertex {
            position: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
        });
        dented.texcoords = None;
        dented.indices.drain(..6);
        let edges =
            [[0, 1], [1, 2], [2, 0], [3, 4], [4, 5], [5, 3]].map(|[a, b]| [face[a], face[b]]);
        for [a, b] in edges {
            if !edges.contains(&[b, a]) {
                dented.indices.extend([a, b, middle]);
            }
        }
        assert_eq!(refused(&dented), FractureError::Concave);
        // Two cubes side by side are closed but not one convex body.
        let mut two = cube();
        let count = two.vertices.len() as u32;
        two.indices
            .extend(cube().indices.iter().map(|index| index + count));
        two.vertices
            .extend(cube().vertices.into_iter().map(|mut vertex| {
                vertex.position[0] += 3.0;
                vertex
            }));
        two.texcoords = None;
        assert_eq!(refused(&two), FractureError::Concave);
        let mut flat = cube();
        for vertex in &mut flat.vertices {
            vertex.position[1] *= 1.0e-7;
        }
        assert!(matches!(
            refused(&flat),
            FractureError::Flat | FractureError::Open(_)
        ));
        assert_eq!(cut(&cube(), 3, 1), Err(FractureError::Pieces(3)));
        assert_eq!(cut(&cube(), 33, 1), Err(FractureError::Pieces(33)));
        assert_eq!(
            fracture(&cube(), [1.0; 3], 8, 1, &|| true),
            Err(FractureError::Cancelled)
        );
    }

    /// An inside-out mesh is turned the right way round.
    #[test]
    fn an_inside_out_mesh_is_cut_like_any_other() {
        let mut inverted = cube();
        for triangle in inverted.indices.as_chunks_mut::<3>().0 {
            triangle.swap(0, 1);
        }
        assert_eq!(cut(&inverted, 6, 2).unwrap().len(), 6);
    }

    #[test]
    fn the_pieces_import_as_one_model() {
        let pieces = cut(&cube(), 5, 4).unwrap();
        let named: Vec<(String, &Mesh)> = pieces
            .iter()
            .enumerate()
            .map(|(index, piece)| (format!("Piece {index}"), &piece.inside))
            .collect();
        let project = tempfile::tempdir().unwrap();
        let publish = || publish_model(project.path(), "Crate", "prefab", &meshes_glb(&named));
        assert_eq!(publish().unwrap(), "Assets/Crate.glb");
        let (store, problems) = crate::AssetStore::open_project(project.path()).unwrap();
        assert_eq!(problems, Vec::<String>::new());
        let model = store.models().next().expect("the model");
        assert_eq!(model.nodes.len(), 5);
        for (name, mesh) in &named {
            let id = model.nodes[name].mesh_id.as_ref().unwrap();
            let read = store.mesh(id).unwrap();
            assert_eq!(read.indices.len(), mesh.indices.len());
            // V is turned over in the file and back.
            for (read, wrote) in read
                .texcoords
                .as_ref()
                .unwrap()
                .iter()
                .zip(mesh.texcoords.as_ref().unwrap())
            {
                assert!((read[1] - wrote[1]).abs() < 1.0e-5);
            }
        }
        std::fs::write(project.path().join("Assets/Crate 2.prefab"), "").unwrap();
        assert_eq!(publish().unwrap(), "Assets/Crate 3.glb");
    }
}

//! FBX polygon meshes to welded triangle lists, one per material.
use super::super::{error, AssetError, MAX_MESH_TRIANGLES, MAX_MESH_VERTICES};
use super::container::{Node, Property};
use super::scene::{quoted, Warnings};
use super::skin::{Influences, MAX_INFLUENCES};
use glam::{DMat3, DMat4, DVec2, DVec3};
use std::collections::{BTreeMap, HashMap};

/// Concave polygons with more corners are fan-triangulated with a warning.
const MAX_EAR_CLIP_CORNERS: usize = 256;
/// The GLB importer's vertex coordinate bound.
const MAX_COORDINATE: f64 = 1_000_000.;

#[derive(Debug, Default, PartialEq)]
pub(super) struct Primitive {
    /// Index into the model's materials.
    pub material: Option<usize>,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Option<Vec<[f32; 2]>>,
    /// Linear RGBA.
    pub colors: Option<Vec<[f32; 4]>>,
    /// Skin joint slots and weights, four per vertex.
    pub joints: Option<Vec<[u16; MAX_INFLUENCES]>>,
    pub weights: Option<Vec<[f32; MAX_INFLUENCES]>>,
    pub indices: Vec<u32>,
}

/// Maps file-space vertices of one model into its node space in Rot.
pub(super) struct VertexTransform {
    matrix: DMat4,
    normals: DMat3,
    /// The transform mirrors, so triangle winding must be reversed.
    flip: bool,
}

impl VertexTransform {
    pub(super) fn new(matrix: DMat4) -> Self {
        let linear = DMat3::from_mat4(matrix);
        Self {
            matrix,
            normals: linear.inverse().transpose(),
            flip: linear.determinant() < 0.,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mapping {
    PolygonVertex,
    Vertex,
    Polygon,
    AllSame,
}

/// One layer element: where its values sit for each corner.
struct Layer<'a> {
    mapping: Mapping,
    values: Values<'a>,
    index: Option<&'a [i32]>,
    width: usize,
}

enum Values<'a> {
    F64(&'a [f64]),
    F32(&'a [f32]),
    I32(&'a [i32]),
}

impl Values<'_> {
    fn len(&self) -> usize {
        match self {
            Self::F64(v) => v.len(),
            Self::F32(v) => v.len(),
            Self::I32(v) => v.len(),
        }
    }

    fn get(&self, index: usize) -> Option<f64> {
        match self {
            Self::F64(v) => v.get(index).copied(),
            Self::F32(v) => v.get(index).map(|&n| f64::from(n)),
            Self::I32(v) => v.get(index).map(|&n| f64::from(n)),
        }
    }
}

fn values(property: Option<&Property>) -> Option<Values<'_>> {
    match property? {
        Property::F64s(v) => Some(Values::F64(v)),
        Property::F32s(v) => Some(Values::F32(v)),
        Property::I32s(v) => Some(Values::I32(v)),
        _ => None,
    }
}

fn int_array(property: Option<&Property>) -> Option<&[i32]> {
    match property? {
        Property::I32s(v) => Some(v),
        _ => None,
    }
}

struct Corner {
    polygon: usize,
    /// Position in `PolygonVertexIndex`.
    corner: usize,
    vertex: usize,
}

impl<'a> Layer<'a> {
    /// The first layer of a kind (lowest layer index), and how many exist.
    fn find(
        geometry: &'a Node,
        element: &'static str,
        data: &'static str,
        index: &[&str],
        width: usize,
        mesh: &str,
        warnings: &mut Warnings,
    ) -> Result<(Option<Self>, usize), AssetError> {
        let mut layers: Vec<&Node> = geometry.children_named(element).collect();
        layers.sort_by_key(|layer| layer.property(0).and_then(Property::as_i64).unwrap_or(0));
        let count = layers.len();
        let Some(layer) = layers.first() else {
            return Ok((None, 0));
        };
        let text = |field: &str| {
            layer
                .child(field)
                .and_then(|c| c.property(0))
                .and_then(Property::as_bytes)
                .unwrap_or(&[])
        };
        let mapping = match text("MappingInformationType") {
            b"ByPolygonVertex" => Mapping::PolygonVertex,
            b"ByVertex" | b"ByVertice" | b"ByControlPoint" => Mapping::Vertex,
            b"ByPolygon" => Mapping::Polygon,
            b"AllSame" => Mapping::AllSame,
            other => {
                warnings.add(format!(
                    "Mesh {}: {element} mapped {} omitted.",
                    quoted(mesh),
                    quoted(&String::from_utf8_lossy(other))
                ));
                return Ok((None, count));
            }
        };
        let indexed = match text("ReferenceInformationType") {
            b"Direct" => false,
            b"IndexToDirect" | b"Index" => true,
            other => {
                return Err(error(format!(
                    "FBX mesh {}: {element} reference type {} is unknown",
                    quoted(mesh),
                    quoted(&String::from_utf8_lossy(other))
                )))
            }
        };
        let values = values(layer.child(data).and_then(|c| c.property(0))).ok_or_else(|| {
            error(format!(
                "FBX mesh {}: {element} has no {data} array",
                quoted(mesh)
            ))
        })?;
        if values.len() % width != 0 {
            return Err(error(format!(
                "FBX mesh {}: {data} length is not a multiple of {width}",
                quoted(mesh)
            )));
        }
        // Material layers store slot numbers directly under either reference.
        let index = if indexed && element != "LayerElementMaterial" {
            Some(
                index
                    .iter()
                    .find_map(|name| int_array(layer.child(name).and_then(|c| c.property(0))))
                    .ok_or_else(|| {
                        error(format!(
                            "FBX mesh {}: {element} is indexed but has no index array",
                            quoted(mesh)
                        ))
                    })?,
            )
        } else {
            None
        };
        Ok((
            Some(Self {
                mapping,
                values,
                index,
                width,
            }),
            count,
        ))
    }

    /// The value row for a corner, or an error naming the layer.
    fn row(&self, corner: &Corner) -> Option<usize> {
        let slot = match self.mapping {
            Mapping::PolygonVertex => corner.corner,
            Mapping::Vertex => corner.vertex,
            Mapping::Polygon => corner.polygon,
            Mapping::AllSame => 0,
        };
        let row = match self.index {
            Some(index) => usize::try_from(*index.get(slot)?).ok()?,
            None => slot,
        };
        (row < self.values.len() / self.width).then_some(row)
    }

    fn read<const N: usize>(&self, corner: &Corner) -> Option<[f64; N]> {
        let row = self.row(corner)?;
        let mut out = [0.; N];
        for (i, value) in out.iter_mut().enumerate().take(self.width) {
            *value = self.values.get(row * self.width + i)?;
        }
        Some(out)
    }
}

fn srgb_to_linear(value: f64) -> f64 {
    let value = value.clamp(0., 1.);
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

#[derive(Default)]
struct Builder {
    primitive: Primitive,
    welded: HashMap<[u32; 18], u32>,
}

impl Builder {
    fn push(&mut self, vertex: &CornerData) -> Result<(), AssetError> {
        let key = [
            vertex.position[0].to_bits(),
            vertex.position[1].to_bits(),
            vertex.position[2].to_bits(),
            vertex.normal[0].to_bits(),
            vertex.normal[1].to_bits(),
            vertex.normal[2].to_bits(),
            vertex.uv.map_or(0, |uv| uv[0].to_bits()),
            vertex.uv.map_or(0, |uv| uv[1].to_bits()),
            vertex.color.map_or(0, |c| c[0].to_bits()),
            vertex.color.map_or(0, |c| c[1].to_bits()),
            vertex.color.map_or(0, |c| c[2].to_bits()),
            vertex.color.map_or(0, |c| c[3].to_bits()),
            vertex
                .skin
                .map_or(0, |(j, _)| u32::from(j[0]) | (u32::from(j[1]) << 16)),
            vertex
                .skin
                .map_or(0, |(j, _)| u32::from(j[2]) | (u32::from(j[3]) << 16)),
            vertex.skin.map_or(0, |(_, w)| w[0].to_bits()),
            vertex.skin.map_or(0, |(_, w)| w[1].to_bits()),
            vertex.skin.map_or(0, |(_, w)| w[2].to_bits()),
            vertex.skin.map_or(0, |(_, w)| w[3].to_bits()),
        ];
        let next = self.primitive.positions.len();
        let index = match self.welded.get(&key) {
            Some(&index) => index,
            None => {
                if next >= MAX_MESH_VERTICES {
                    return Err(error(format!(
                        "FBX mesh has more than {MAX_MESH_VERTICES} vertices"
                    )));
                }
                let index = u32::try_from(next).map_err(|_| error("FBX mesh is too large"))?;
                self.welded.insert(key, index);
                let p = &mut self.primitive;
                p.positions.push(vertex.position);
                p.normals.push(vertex.normal);
                if let (Some(uvs), Some(uv)) = (&mut p.uvs, vertex.uv) {
                    uvs.push(uv);
                }
                if let (Some(colors), Some(color)) = (&mut p.colors, vertex.color) {
                    colors.push(color);
                }
                if let (Some(joints), Some(weights), Some((j, w))) =
                    (&mut p.joints, &mut p.weights, vertex.skin)
                {
                    joints.push(j);
                    weights.push(w);
                }
                index
            }
        };
        self.primitive.indices.push(index);
        Ok(())
    }
}

struct CornerData {
    position: [f32; 3],
    normal: [f32; 3],
    uv: Option<[f32; 2]>,
    color: Option<[f32; 4]>,
    skin: Option<([u16; MAX_INFLUENCES], [f32; MAX_INFLUENCES])>,
}

fn newell(points: &[DVec3]) -> DVec3 {
    let mut normal = DVec3::ZERO;
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        normal += DVec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    normal
}

fn cross(o: DVec2, a: DVec2, b: DVec2) -> f64 {
    (a - o).perp_dot(b - o)
}

/// Triangles as corner indices in the polygon's winding. `None` when the
/// polygon cannot be clipped cleanly (self-intersecting or too large).
fn triangulate(points: &[DVec3]) -> (Vec<[usize; 3]>, bool) {
    let n = points.len();
    let fan = || (1..n - 1).map(|i| [0, i, i + 1]).collect::<Vec<_>>();
    if n == 3 {
        return (vec![[0, 1, 2]], true);
    }
    let normal = newell(points);
    let axis = normal.abs().max_position();
    let flat: Vec<DVec2> = points
        .iter()
        .map(|p| match axis {
            0 => DVec2::new(p.y, p.z),
            1 => DVec2::new(p.z, p.x),
            _ => DVec2::new(p.x, p.y),
        })
        .collect();
    let area: f64 = (0..n)
        .map(|i| flat[i].perp_dot(flat[(i + 1) % n]))
        .sum::<f64>();
    if area == 0. || !area.is_finite() {
        // Degenerate: every triangle is empty and the importer skips them.
        return (fan(), true);
    }
    let orientation = area.signum();
    let convex =
        (0..n).all(|i| cross(flat[i], flat[(i + 1) % n], flat[(i + 2) % n]) * orientation >= 0.);
    if convex {
        return (fan(), true);
    }
    if n > MAX_EAR_CLIP_CORNERS {
        return (fan(), false);
    }
    let mut remaining: Vec<usize> = (0..n).collect();
    let mut triangles = Vec::with_capacity(n - 2);
    let mut cursor = 0;
    let mut misses = 0;
    while remaining.len() > 3 {
        let m = remaining.len();
        let i = cursor % m;
        let (a, b, c) = (
            remaining[(i + m - 1) % m],
            remaining[i],
            remaining[(i + 1) % m],
        );
        let (pa, pb, pc) = (flat[a], flat[b], flat[c]);
        let ear = cross(pa, pb, pc) * orientation > 0.
            && remaining.iter().all(|&k| {
                if k == a || k == b || k == c {
                    return true;
                }
                let p = flat[k];
                if p == pa || p == pb || p == pc {
                    return true;
                }
                let inside = cross(pa, pb, p) * orientation >= 0.
                    && cross(pb, pc, p) * orientation >= 0.
                    && cross(pc, pa, p) * orientation >= 0.;
                !inside
            });
        if ear {
            triangles.push([a, b, c]);
            remaining.remove(i);
            misses = 0;
            cursor = i;
        } else {
            misses += 1;
            cursor = i + 1;
            if misses > m {
                return (fan(), false);
            }
        }
    }
    triangles.push([remaining[0], remaining[1], remaining[2]]);
    (triangles, true)
}

/// The number of control points in a geometry, if it has any.
pub(super) fn control_points(geometry: &Node) -> usize {
    values(geometry.child("Vertices").and_then(|c| c.property(0))).map_or(0, |v| v.len() / 3)
}

/// Build one primitive per material slot used by the mesh. `skin` holds
/// per-control-point influences when the mesh is skinned.
pub(super) fn build(
    geometry: &Node,
    mesh: &str,
    transform: &VertexTransform,
    slots: &[usize],
    skin: Option<&Influences>,
    warnings: &mut Warnings,
) -> Result<Vec<Primitive>, AssetError> {
    let named = |what: &str| error(format!("FBX mesh {}: {what}", quoted(mesh)));
    let Some(vertices) = values(geometry.child("Vertices").and_then(|c| c.property(0))) else {
        return Ok(Vec::new());
    };
    if vertices.len() % 3 != 0 {
        return Err(named("vertex array length is not a multiple of three"));
    }
    let vertex_count = vertices.len() / 3;
    let polygon_indices = int_array(
        geometry
            .child("PolygonVertexIndex")
            .and_then(|c| c.property(0)),
    )
    .ok_or_else(|| named("has vertices but no PolygonVertexIndex array"))?;
    let (normals, _) = Layer::find(
        geometry,
        "LayerElementNormal",
        "Normals",
        &["NormalsIndex", "NormalIndex"],
        3,
        mesh,
        warnings,
    )?;
    let (uvs, uv_sets) = Layer::find(
        geometry,
        "LayerElementUV",
        "UV",
        &["UVIndex"],
        2,
        mesh,
        warnings,
    )?;
    if uv_sets > 1 {
        warnings.add(format!(
            "Mesh {}: only the first of {uv_sets} UV sets imported.",
            quoted(mesh)
        ));
    }
    let (colors, _) = Layer::find(
        geometry,
        "LayerElementColor",
        "Colors",
        &["ColorIndex"],
        4,
        mesh,
        warnings,
    )?;
    let (materials, _) = Layer::find(
        geometry,
        "LayerElementMaterial",
        "Materials",
        &[],
        1,
        mesh,
        warnings,
    )?;
    let materials = materials.filter(|layer| {
        let usable = matches!(layer.mapping, Mapping::AllSame | Mapping::Polygon);
        if !usable {
            warnings.add(format!(
                "Mesh {}: per-corner material mapping read as one material.",
                quoted(mesh)
            ));
        }
        usable
    });
    let position = |vertex: usize| -> Option<DVec3> {
        let base = vertex.checked_mul(3)?;
        Some(DVec3::new(
            vertices.get(base)?,
            vertices.get(base + 1)?,
            vertices.get(base + 2)?,
        ))
    };
    let mut builders: BTreeMap<usize, Builder> = BTreeMap::new();
    let mut triangles = 0_usize;
    let mut fanned = 0_usize;
    let mut skipped = 0_usize;
    let mut warned_slot = false;
    let mut polygon = 0;
    let mut corners: Vec<Corner> = Vec::new();
    let mut points: Vec<DVec3> = Vec::new();
    for (offset, &raw) in polygon_indices.iter().enumerate() {
        let end = raw < 0;
        let vertex = usize::try_from(if end { !raw } else { raw })
            .ok()
            .filter(|&v| v < vertex_count)
            .ok_or_else(|| named("polygon refers to a missing vertex"))?;
        corners.push(Corner {
            polygon,
            corner: offset,
            vertex,
        });
        points.push(position(vertex).ok_or_else(|| named("polygon refers to a missing vertex"))?);
        if !end {
            continue;
        }
        if corners.len() < 3 {
            skipped += 1;
        } else {
            let slot = match &materials {
                Some(layer) => {
                    let row = layer.row(&corners[0]).map(|row| layer.values.get(row));
                    match row.flatten() {
                        Some(value) if value >= 0. => value as usize,
                        _ => {
                            return Err(named("material layer refers to a missing entry"));
                        }
                    }
                }
                None => 0,
            };
            let slot = if slots.is_empty() {
                0
            } else if slot < slots.len() {
                slot
            } else {
                if !warned_slot {
                    warned_slot = true;
                    warnings.add(format!(
                        "Mesh {}: polygons use a missing material slot; first material used.",
                        quoted(mesh)
                    ));
                }
                0
            };
            let (mut list, clean) = triangulate(&points);
            if !clean {
                fanned += 1;
            }
            if transform.flip {
                for triangle in &mut list {
                    triangle.swap(1, 2);
                }
            }
            triangles += list.len();
            if triangles > MAX_MESH_TRIANGLES {
                return Err(named(&format!(
                    "has more than {MAX_MESH_TRIANGLES} triangles"
                )));
            }
            let flat_normal = (transform.normals * newell(&points)).normalize_or_zero();
            let builder = builders.entry(slot).or_insert_with(|| {
                let mut builder = Builder::default();
                builder.primitive.material = slots.get(slot).copied();
                builder.primitive.uvs = uvs.as_ref().map(|_| Vec::new());
                builder.primitive.colors = colors.as_ref().map(|_| Vec::new());
                builder.primitive.joints = skin.map(|_| Vec::new());
                builder.primitive.weights = skin.map(|_| Vec::new());
                builder
            });
            let mut data = Vec::with_capacity(corners.len());
            for (corner, &point) in corners.iter().zip(&points) {
                let p = transform.matrix.transform_point3(point);
                if !p.is_finite() || p.abs().max_element() > MAX_COORDINATE {
                    return Err(named("has non-finite or out-of-range vertex positions"));
                }
                let normal = match &normals {
                    Some(layer) => {
                        let n = layer
                            .read::<3>(corner)
                            .ok_or_else(|| named("normal layer refers to a missing entry"))?;
                        (transform.normals * DVec3::from_array(n)).normalize_or_zero()
                    }
                    None => flat_normal,
                };
                let uv = match &uvs {
                    Some(layer) => {
                        let [u, v] = layer
                            .read::<2>(corner)
                            .ok_or_else(|| named("UV layer refers to a missing entry"))?;
                        if !(u.is_finite() && v.is_finite())
                            || u.abs().max(v.abs()) > MAX_COORDINATE
                        {
                            return Err(named("has non-finite or out-of-range UVs"));
                        }
                        // FBX V points up; glTF V points down.
                        Some([u as f32, (1. - v) as f32])
                    }
                    None => None,
                };
                let color = match &colors {
                    Some(layer) => {
                        let [r, g, b, a] = layer
                            .read::<4>(corner)
                            .ok_or_else(|| named("colour layer refers to a missing entry"))?;
                        let finite = |x: f64| if x.is_finite() { x } else { 0. };
                        Some([
                            srgb_to_linear(finite(r)) as f32,
                            srgb_to_linear(finite(g)) as f32,
                            srgb_to_linear(finite(b)) as f32,
                            finite(a).clamp(0., 1.) as f32,
                        ])
                    }
                    None => None,
                };
                let skin = match skin {
                    Some(influences) => {
                        let vertex = corner.vertex;
                        let (Some(&joints), Some(&weights)) = (
                            influences.joints.get(vertex),
                            influences.weights.get(vertex),
                        ) else {
                            return Err(named("skin does not cover every vertex"));
                        };
                        if weights.iter().all(|&w| w <= 0.) {
                            return Err(named(&format!("vertex {vertex} has no skin weights")));
                        }
                        Some((joints, weights))
                    }
                    None => None,
                };
                data.push(CornerData {
                    position: p.as_vec3().to_array(),
                    normal: normal.as_vec3().to_array(),
                    uv,
                    color,
                    skin,
                });
            }
            for triangle in list {
                for corner in triangle {
                    let vertex = data
                        .get(corner)
                        .ok_or_else(|| named("triangulation failed"))?;
                    builder.push(vertex)?;
                }
            }
        }
        corners.clear();
        points.clear();
        polygon += 1;
    }
    if !corners.is_empty() {
        return Err(named("polygon list does not end its last polygon"));
    }
    if skipped > 0 {
        warnings.add(format!(
            "Mesh {}: {skipped} point or line polygon(s) skipped.",
            quoted(mesh)
        ));
    }
    if fanned > 0 {
        warnings.add(format!(
            "Mesh {}: {fanned} polygon(s) could not be ear-clipped and were fanned.",
            quoted(mesh)
        ));
    }
    Ok(builders
        .into_values()
        .map(|builder| builder.primitive)
        .filter(|primitive| !primitive.indices.is_empty())
        .collect())
}

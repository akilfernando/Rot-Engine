//! CPU bake of sky and bounced light into static scenery: into its vertices
//! and, where its mesh has a [lightmap layout](crate::lightmap_layout), into
//! each texel of the lightmap.
//!
//! Every receiving vertex and texel casts [`RAYS`] cosine-weighted rays through a BVH
//! of the static triangles. A ray that escapes takes the sky's radiance; a
//! ray that hits takes the real-time lights once (each with a shadow ray)
//! and the surface's emission, times its albedo. The mean is the vertex's
//! diffuse light in the units of the surface shader's `irr`: cosine-
//! weighted mean radiance.
//!
//! Directions come from a hash of the vertex's quantized world position and
//! normal, and work is split into fixed chunks, so a bake is byte-identical
//! for any number of threads.
pub use crate::bake_area_light::AreaLight;
use crate::lightmap_layout::Layout;
use glam::Vec3;
use std::{
    f32::consts::TAU,
    num::NonZeroUsize,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// Rays cast from each vertex.
pub const RAYS: usize = 64;
/// Vertices in one unit of work.
const CHUNK: usize = 256;
/// A vertex whose rays mostly see back faces is inside other geometry.
const BURIED_HITS: usize = RAYS / 2;
/// How far toward its triangles a buried vertex is tried again.
const NUDGES: [f32; 4] = [0.125, 0.25, 0.5, 0.75];

/// How a surface sends light back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Response {
    /// Lit: albedo times `diffuse` times the light arriving. Metallic-
    /// roughness materials scale by their diffuse share over pi; legacy
    /// materials by one, as the surface shader does.
    Lit { diffuse: f32 },
    /// Unlit: shows its albedo whatever the light.
    Unlit,
}

/// One static renderer's triangles in world space.
#[derive(Clone, Debug)]
pub struct Surface {
    pub positions: Vec<Vec3>,
    /// Unit world-space normals.
    pub normals: Vec<Vec3>,
    pub indices: Vec<u32>,
    /// Albedo per vertex; empty when the whole surface is `color`.
    pub albedo: Vec<Vec3>,
    pub color: Vec3,
    pub emission: Vec3,
    pub response: Response,
    /// Back faces reflect as front faces do.
    pub double_sided: bool,
    /// Blocks the real-time lights' shadow rays: Cast Shadows is not Off.
    pub casts_shadows: bool,
    /// Its vertices are baked.
    pub receives: bool,
}

impl Surface {
    fn albedo_at(&self, triangle: [u32; 3], u: f32, v: f32) -> Vec3 {
        if self.albedo.is_empty() {
            return self.color;
        }
        let [a, b, c] = triangle.map(|index| self.albedo[index as usize]);
        a * (1.0 - u - v) + b * u + c * v
    }
}

/// A spot cone, packed as the surface shader reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// Unit direction from the light toward what it lights.
    pub axis: Vec3,
    /// Squared chord at the outer edge.
    pub outer_chord_sq: f32,
    pub inverse_width: f32,
}

/// A real-time light, with its colour times intensity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Light {
    Directional {
        to_light: Vec3,
        color: Vec3,
    },
    Local {
        position: Vec3,
        color: Vec3,
        inverse_range_sq: f32,
        spot: Option<Spot>,
    },
    Area(AreaLight),
}

/// The sky's radiance as nine L2 coefficients, as the real-time diffuse sky
/// integrates it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sky(pub [Vec3; 9]);

impl Sky {
    pub fn radiance(&self, direction: Vec3) -> Vec3 {
        let basis = crate::ibl_gpu::sh_basis_constants(direction);
        self.0
            .iter()
            .zip(basis)
            .fold(Vec3::ZERO, |sum, (coefficient, y)| sum + *coefficient * y)
    }
}

/// Everything one bake reads.
#[derive(Clone, Debug, Default)]
pub struct Input {
    pub surfaces: Vec<Surface>,
    pub lights: Vec<Light>,
    /// The picture a light shines through, by its place in `lights`.
    pub cookies: std::collections::BTreeMap<usize, crate::bake_cookie::Cookie>,
    pub sky: Option<Sky>,
}

/// Why a bake stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

/// Baked light: one value per receiving vertex, surface after surface, then
/// each lightmap's texels row by row.
#[derive(Clone, Debug, PartialEq)]
pub struct Traced {
    pub values: Vec<[f32; 3]>,
    /// For each receiving surface: its index in the input and first value.
    pub spans: Vec<(usize, usize)>,
    /// For each receiving surface with a lightmap: its index in the input
    /// and the value of its first texel.
    pub maps: Vec<(usize, usize)>,
    /// Buried vertices moved toward their triangles to see out.
    pub nudged: usize,
    /// Buried vertices that took their neighbours' light.
    pub rejected: usize,
}

/// Threads a bake uses on this machine, leaving one for the editor.
pub fn default_threads() -> NonZeroUsize {
    let available = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    NonZeroUsize::new(available.saturating_sub(1).clamp(1, 8)).expect("at least one")
}

/// Receiving vertices of `input`: what `progress` counts up to.
pub fn receiving_vertices(input: &Input) -> usize {
    input
        .surfaces
        .iter()
        .filter(|surface| surface.receives)
        .map(|surface| surface.positions.len())
        .sum()
}

/// Bake every receiving vertex. `progress` counts finished vertices.
pub fn trace(
    input: &Input,
    threads: NonZeroUsize,
    cancel: &AtomicBool,
    progress: &AtomicUsize,
) -> Result<Traced, Cancelled> {
    trace_with_lightmaps(input, &[], threads, cancel, progress)
}

/// What [`trace_with_lightmaps`] counts up to: receiving vertices and the
/// texels of the receiving surfaces' lightmaps.
pub fn work(input: &Input, layouts: &[Option<Layout>]) -> usize {
    receiving_vertices(input)
        + input
            .surfaces
            .iter()
            .zip(layouts)
            .filter(|(surface, _)| surface.receives)
            .filter_map(|(_, layout)| layout.as_ref())
            .map(|layout| layout.texels() as usize)
            .sum::<usize>()
}

/// Bake every receiving vertex, then every texel of the lightmaps in
/// `layouts`, one per surface or none. `progress` counts vertices and
/// texels.
pub fn trace_with_lightmaps(
    input: &Input,
    layouts: &[Option<Layout>],
    threads: NonZeroUsize,
    cancel: &AtomicBool,
    progress: &AtomicUsize,
) -> Result<Traced, Cancelled> {
    let bvh = Bvh::build(&input.surfaces);
    let mut spans = Vec::new();
    let mut work = Vec::new();
    for (index, surface) in input.surfaces.iter().enumerate() {
        if surface.receives {
            spans.push((index, work.len()));
            work.extend((0..surface.positions.len() as u32).map(|vertex| (index as u32, vertex)));
        }
    }
    let adjacency: Vec<Option<Adjacency>> = input
        .surfaces
        .iter()
        .map(|surface| surface.receives.then(|| Adjacency::new(surface)))
        .collect();
    let tracer = Tracer {
        input,
        bvh: &bvh,
        adjacency: &adjacency,
    };
    let mut values = vec![[0.0; 3]; work.len()];
    let mut states = vec![VertexState::Open; work.len()];
    let finished = run(
        &mut values,
        &mut states,
        &work,
        threads,
        cancel,
        progress,
        |&(surface, vertex)| tracer.vertex(surface as usize, vertex as usize),
    );
    if !finished || cancel.load(Ordering::Acquire) {
        return Err(Cancelled);
    }
    let nudged = states
        .iter()
        .filter(|state| **state == VertexState::Nudged)
        .count();
    let rejected = fill_rejected(input, &adjacency, &spans, &mut values, &states);
    drop(states);
    let maps = lightmaps::trace(
        &tracer,
        layouts,
        &spans,
        &mut values,
        threads,
        cancel,
        progress,
    )?;
    Ok(Traced {
        values,
        spans,
        maps,
        nudged,
        rejected,
    })
}

/// Run `each` over `work` in fixed chunks on `threads`, writing values and
/// states. False when cancelled.
fn run<W: Sync>(
    values: &mut [[f32; 3]],
    states: &mut [VertexState],
    work: &[W],
    threads: NonZeroUsize,
    cancel: &AtomicBool,
    progress: &AtomicUsize,
    each: impl Fn(&W) -> ([f32; 3], VertexState) + Sync,
) -> bool {
    let chunks: Vec<_> = values
        .chunks_mut(CHUNK)
        .zip(states.chunks_mut(CHUNK))
        .zip(work.chunks(CHUNK))
        .collect();
    let threads = threads.get().min(chunks.len().max(1));
    let mut lanes: Vec<Vec<_>> = (0..threads).map(|_| Vec::new()).collect();
    for (index, chunk) in chunks.into_iter().enumerate() {
        lanes[index % threads].push(chunk);
    }
    std::thread::scope(|scope| {
        let handles: Vec<_> = lanes
            .into_iter()
            .map(|lane| {
                let each = &each;
                scope.spawn(move || {
                    for ((values, states), work) in lane {
                        if cancel.load(Ordering::Acquire) {
                            return false;
                        }
                        for ((value, state), item) in
                            values.iter_mut().zip(states.iter_mut()).zip(work)
                        {
                            (*value, *state) = each(item);
                        }
                        progress.fetch_add(work.len(), Ordering::Relaxed);
                    }
                    true
                })
            })
            .collect();
        handles
            .into_iter()
            .all(|handle| handle.join().expect("bake thread"))
    })
}

/// Whether each point is inside solid scenery: more than a quarter of
/// [`RAYS`] rays spread over the sphere meet the back of a one-sided
/// surface. A Light Probe there would see only the inside of a wall.
pub fn buried(input: &Input, points: &[Vec3]) -> Vec<bool> {
    let bvh = Bvh::build(&input.surfaces);
    points
        .iter()
        .map(|&point| {
            point.is_finite()
                && (0..RAYS)
                    .filter(|&index| {
                        let [u, v] = sample(index, [0.0; 2]);
                        let z = 1.0 - 2.0 * u;
                        let ring = (1.0 - z * z).max(0.0).sqrt();
                        let (sin, cos) = (TAU * v).sin_cos();
                        let direction = Vec3::new(ring * cos, ring * sin, z);
                        bvh.closest(point, direction).is_some_and(|hit| {
                            hit.back && !input.surfaces[hit.surface as usize].double_sided
                        })
                    })
                    .count()
                    * 4
                    > RAYS
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VertexState {
    Open,
    Nudged,
    Rejected,
}

/// A buried vertex that no nudge freed takes the mean of the vertices it
/// shares triangles with that are not buried. Runs in vertex order after
/// tracing, so it does not depend on threads.
fn fill_rejected(
    input: &Input,
    adjacency: &[Option<Adjacency>],
    spans: &[(usize, usize)],
    values: &mut [[f32; 3]],
    states: &[VertexState],
) -> usize {
    let mut rejected = 0;
    let original = values.to_vec();
    for &(surface_index, first) in spans {
        let surface = &input.surfaces[surface_index];
        let adjacency = adjacency[surface_index]
            .as_ref()
            .expect("receiving surface");
        for vertex in 0..surface.positions.len() {
            if states[first + vertex] != VertexState::Rejected {
                continue;
            }
            rejected += 1;
            let mut sum = Vec3::ZERO;
            let mut count = 0u32;
            for &triangle in adjacency.triangles(vertex) {
                for corner in triangle_indices(surface, triangle as usize) {
                    let corner = corner as usize;
                    if corner != vertex && states[first + corner] != VertexState::Rejected {
                        sum += Vec3::from_array(original[first + corner]);
                        count += 1;
                    }
                }
            }
            if count > 0 {
                values[first + vertex] = (sum / count as f32).to_array();
            }
        }
    }
    rejected
}

fn triangle_indices(surface: &Surface, triangle: usize) -> [u32; 3] {
    let at = triangle * 3;
    [
        surface.indices[at],
        surface.indices[at + 1],
        surface.indices[at + 2],
    ]
}

/// The triangles around each vertex of a surface.
struct Adjacency {
    starts: Vec<u32>,
    triangles: Vec<u32>,
}

impl Adjacency {
    fn new(surface: &Surface) -> Self {
        let count = surface.positions.len();
        let mut starts = vec![0u32; count + 1];
        let valid = |index: &u32| (*index as usize) < count;
        for index in surface.indices.iter().filter(|index| valid(index)) {
            starts[*index as usize + 1] += 1;
        }
        for vertex in 0..count {
            starts[vertex + 1] += starts[vertex];
        }
        let mut cursor = starts.clone();
        let mut triangles = vec![0u32; starts[count] as usize];
        for (triangle, corners) in surface.indices.as_chunks::<3>().0.iter().enumerate() {
            for index in corners.iter().filter(|index| valid(index)) {
                let slot = &mut cursor[*index as usize];
                triangles[*slot as usize] = triangle as u32;
                *slot += 1;
            }
        }
        Self { starts, triangles }
    }

    fn triangles(&self, vertex: usize) -> &[u32] {
        &self.triangles[self.starts[vertex] as usize..self.starts[vertex + 1] as usize]
    }
}

pub(crate) struct Tracer<'a> {
    pub(crate) input: &'a Input,
    bvh: &'a Bvh,
    adjacency: &'a [Option<Adjacency>],
}

/// What one set of rays from one point saw.
struct Gathered {
    light: Vec3,
    back_faces: usize,
}

impl Tracer<'_> {
    fn vertex(&self, surface_index: usize, vertex: usize) -> ([f32; 3], VertexState) {
        let surface = &self.input.surfaces[surface_index];
        let adjacency = self.adjacency[surface_index]
            .as_ref()
            .expect("receiving surface");
        let around = adjacency.triangles(vertex);
        // The middle of its own triangles, which a wall it pokes into does
        // not cover.
        let centre = (!around.is_empty()).then(|| {
            around.iter().fold(Vec3::ZERO, |sum, &triangle| {
                let corners = triangle_indices(surface, triangle as usize)
                    .map(|index| surface.positions[index as usize]);
                sum + (corners[0] + corners[1] + corners[2]) / 3.0
            }) / around.len() as f32
        });
        self.point(surface.positions[vertex], surface.normals[vertex], centre)
    }

    /// The light at one point of a receiving surface. A point inside other
    /// geometry is tried again nearer `centre`.
    pub(crate) fn point(
        &self,
        position: Vec3,
        normal: Vec3,
        centre: Option<Vec3>,
    ) -> ([f32; 3], VertexState) {
        let normal = normal.normalize_or_zero();
        if normal == Vec3::ZERO || !position.is_finite() {
            return ([0.0; 3], VertexState::Rejected);
        }
        let shift = sample_shift(position, normal);
        let frame = Frame::new(normal);
        let first = self.gather(position, normal, frame, shift);
        if first.back_faces <= BURIED_HITS {
            return (finish(first.light), VertexState::Open);
        }
        let mut best = first;
        if let Some(centre) = centre {
            for fraction in NUDGES {
                let moved = position + (centre - position) * fraction;
                let tried = self.gather(moved, normal, frame, shift);
                let free = tried.back_faces <= BURIED_HITS;
                if tried.back_faces < best.back_faces {
                    best = tried;
                }
                if free {
                    return (finish(best.light), VertexState::Nudged);
                }
            }
        }
        (finish(best.light), VertexState::Rejected)
    }

    fn gather(&self, position: Vec3, normal: Vec3, frame: Frame, shift: [f32; 2]) -> Gathered {
        let origin = position + normal * offset(position);
        let mut light = Vec3::ZERO;
        let mut back_faces = 0;
        for index in 0..RAYS {
            let direction = frame.cosine(sample(index, shift));
            match self.bvh.closest(origin, direction) {
                None => {
                    if let Some(sky) = &self.input.sky {
                        light += sky.radiance(direction);
                    }
                }
                Some(hit) => {
                    let surface = &self.input.surfaces[hit.surface as usize];
                    let facing = hit.facing_normal;
                    if hit.back && !surface.double_sided {
                        back_faces += 1;
                        continue;
                    }
                    let facing = if hit.back { -facing } else { facing };
                    light += self.leaving(surface, &hit, origin + direction * hit.t, facing);
                }
            }
        }
        Gathered {
            light: light / RAYS as f32,
            back_faces,
        }
    }

    /// Light leaving a hit point toward the ray's origin.
    fn leaving(&self, surface: &Surface, hit: &Hit, point: Vec3, facing: Vec3) -> Vec3 {
        let corners = triangle_indices(surface, hit.triangle as usize);
        let albedo = surface.albedo_at(corners, hit.u, hit.v);
        let diffuse = match surface.response {
            Response::Unlit => return albedo,
            Response::Lit { diffuse } => diffuse,
        };
        let [a, b, c] = corners.map(|index| surface.normals[index as usize]);
        let smooth = (a * (1.0 - hit.u - hit.v) + b * hit.u + c * hit.v).normalize_or_zero();
        let normal = if smooth.dot(facing) > 0.0 {
            smooth
        } else {
            facing
        };
        albedo * diffuse * self.direct(point, normal, facing) + surface.emission
    }

    /// Light from the real-time lights arriving at a point, times the
    /// cosine, with a shadow ray to each.
    fn direct(&self, point: Vec3, normal: Vec3, facing: Vec3) -> Vec3 {
        let origin = point + facing * offset(point);
        let mut total = Vec3::ZERO;
        for (index, light) in self.input.lights.iter().enumerate() {
            // The light its picture lets through, if it has one.
            let through = |light: Vec3| match self.input.cookies.get(&index) {
                Some(cookie) => light * cookie.at(point),
                None => light,
            };
            match *light {
                Light::Directional { to_light, color } => {
                    let direction = to_light.normalize_or_zero();
                    let nl = normal.dot(direction);
                    if nl > 0.0 && !self.bvh.blocked(origin, direction, f32::INFINITY) {
                        total += through(color * nl);
                    }
                }
                Light::Local {
                    position,
                    color,
                    inverse_range_sq,
                    spot,
                } => {
                    let delta = position - point;
                    let d2 = delta.length_squared();
                    let direction = delta / d2.max(1e-8).sqrt();
                    let nl = normal.dot(direction);
                    if nl <= 0.0 {
                        continue;
                    }
                    let q = (d2 * inverse_range_sq).min(1.0);
                    let smooth = 1.0 - q * q;
                    let mut attenuation = smooth * smooth / (1.0 + d2);
                    if let Some(spot) = spot {
                        let chord = delta / d2.max(1e-30).sqrt() - spot.axis;
                        let angular = ((spot.outer_chord_sq - chord.length_squared())
                            * spot.inverse_width)
                            .clamp(0.0, 1.0);
                        attenuation *= angular * angular;
                    }
                    if attenuation <= 0.0 {
                        continue;
                    }
                    let to_light = position - origin;
                    let distance = to_light.length();
                    if !self
                        .bvh
                        .blocked(origin, to_light / distance, distance * 0.9999)
                    {
                        total += through(color * nl * attenuation);
                    }
                }
                Light::Area(light) => {
                    total += light.arriving(point, normal, sample_shift(point, facing), |to| {
                        let to_light = to - origin;
                        let distance = to_light.length();
                        !self
                            .bvh
                            .blocked(origin, to_light / distance, distance * 0.9999)
                    });
                }
            }
        }
        total
    }
}

fn finish(light: Vec3) -> [f32; 3] {
    light.max(Vec3::ZERO).min(Vec3::splat(65_504.0)).to_array()
}

/// How far rays start off a surface: a little more for points far from the
/// origin, where f32 positions are coarser.
fn offset(point: Vec3) -> f32 {
    1.0e-4 * point.abs().max_element().max(1.0)
}

fn mix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^ (x >> 16)
}

/// A shift of the shared sample set from the vertex's position on a
/// millimetre grid and its normal in 1/256 steps: vertices that touch on
/// separate pieces cast the same rays.
fn sample_shift(position: Vec3, normal: Vec3) -> [f32; 2] {
    let grid = (position * 1024.0).round();
    let facing = (normal * 256.0).round();
    let mut hash = 0x9e37_79b9u32;
    for value in [grid.x, grid.y, grid.z, facing.x, facing.y, facing.z] {
        hash = mix(hash ^ (value as i32 as u32));
    }
    let second = mix(hash ^ 0x85eb_ca6b);
    let unit = |bits: u32| (bits >> 8) as f32 / 16_777_216.0;
    [unit(hash), unit(second)]
}

/// Point `index` of the Hammersley set, shifted by `shift` and wrapped.
fn sample(index: usize, shift: [f32; 2]) -> [f32; 2] {
    let u = (index as f32 + 0.5) / RAYS as f32;
    let v = (index as u32).reverse_bits() as f32 / 4_294_967_296.0;
    [(u + shift[0]).fract(), (v + shift[1]).fract()]
}

/// An orthonormal frame around a unit normal (Duff et al. 2017).
#[derive(Clone, Copy)]
struct Frame {
    tangent: Vec3,
    bitangent: Vec3,
    normal: Vec3,
}

impl Frame {
    fn new(normal: Vec3) -> Self {
        let sign = 1.0_f32.copysign(normal.z);
        let a = -1.0 / (sign + normal.z);
        let b = normal.x * normal.y * a;
        Self {
            tangent: Vec3::new(
                1.0 + sign * normal.x * normal.x * a,
                sign * b,
                -sign * normal.x,
            ),
            bitangent: Vec3::new(b, sign + normal.y * normal.y * a, -normal.y),
            normal,
        }
    }

    /// A cosine-weighted direction for a point of the unit square.
    fn cosine(&self, [u, v]: [f32; 2]) -> Vec3 {
        let radius = u.sqrt();
        let (sin, cos) = (TAU * v).sin_cos();
        let height = (1.0 - u).max(0.0).sqrt();
        (self.tangent * (radius * cos) + self.bitangent * (radius * sin) + self.normal * height)
            .normalize()
    }
}

/// Triangles of every occluding surface, with a bounding volume hierarchy.
struct Bvh {
    triangles: Vec<Triangle>,
    nodes: Vec<Node>,
}

#[derive(Clone, Copy)]
struct Triangle {
    a: Vec3,
    ab: Vec3,
    ac: Vec3,
    /// Unit geometric normal on the side the vertex normals face.
    facing: Vec3,
    surface: u32,
    index: u32,
    casts_shadows: bool,
}

#[derive(Clone, Copy)]
struct Node {
    min: Vec3,
    max: Vec3,
    /// A leaf's first triangle, or an inner node's second child.
    first: u32,
    /// Triangles in a leaf; zero for an inner node, whose first child
    /// follows it.
    count: u32,
}

struct Hit {
    t: f32,
    u: f32,
    v: f32,
    surface: u32,
    triangle: u32,
    facing_normal: Vec3,
    /// The ray met the back of the surface.
    back: bool,
}

const LEAF: usize = 4;
const BINS: usize = 16;
/// Deeper ranges stay leaves, so a traversal stack of `STACK` never
/// overflows.
const MAX_DEPTH: usize = 96;
const STACK: usize = MAX_DEPTH + 4;

impl Bvh {
    fn build(surfaces: &[Surface]) -> Self {
        let mut triangles = Vec::new();
        for (surface_index, surface) in surfaces.iter().enumerate() {
            for (index, corners) in surface.indices.as_chunks::<3>().0.iter().enumerate() {
                let Some(points) = corners
                    .iter()
                    .map(|&corner| surface.positions.get(corner as usize).copied())
                    .collect::<Option<Vec<_>>>()
                else {
                    continue;
                };
                let (a, b, c) = (points[0], points[1], points[2]);
                let geometric = (b - a).cross(c - a);
                if !geometric.is_finite() || geometric.length_squared() <= 1e-24 {
                    continue;
                }
                let smooth: Vec3 = corners
                    .iter()
                    .map(|&corner| surface.normals[corner as usize])
                    .sum();
                let facing = if geometric.dot(smooth) < 0.0 {
                    -geometric.normalize()
                } else {
                    geometric.normalize()
                };
                triangles.push(Triangle {
                    a,
                    ab: b - a,
                    ac: c - a,
                    facing,
                    surface: surface_index as u32,
                    index: index as u32,
                    casts_shadows: surface.casts_shadows,
                });
            }
        }
        let mut bvh = Self {
            triangles,
            nodes: Vec::new(),
        };
        if !bvh.triangles.is_empty() {
            let count = bvh.triangles.len();
            bvh.split(0, count, 0);
        }
        bvh
    }

    fn bounds(triangle: &Triangle) -> (Vec3, Vec3) {
        let b = triangle.a + triangle.ab;
        let c = triangle.a + triangle.ac;
        (triangle.a.min(b).min(c), triangle.a.max(b).max(c))
    }

    fn centroid(triangle: &Triangle) -> Vec3 {
        triangle.a + (triangle.ab + triangle.ac) / 3.0
    }

    /// Build the node for `triangles[start..end]` and return its index.
    fn split(&mut self, start: usize, end: usize, depth: usize) -> usize {
        let (mut min, mut max) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for triangle in &self.triangles[start..end] {
            let (a, b) = Self::bounds(triangle);
            min = min.min(a);
            max = max.max(b);
            let centre = Self::centroid(triangle);
            low = low.min(centre);
            high = high.max(centre);
        }
        let node = self.nodes.len();
        self.nodes.push(Node {
            min,
            max,
            first: start as u32,
            count: (end - start) as u32,
        });
        if end - start <= LEAF || depth >= MAX_DEPTH {
            return node;
        }
        let Some(middle) = self.partition(start, end, low, high) else {
            return node;
        };
        self.split(start, middle, depth + 1);
        let second = self.split(middle, end, depth + 1);
        self.nodes[node].first = second as u32;
        self.nodes[node].count = 0;
        node
    }

    /// Split by the surface area heuristic over binned centroids. None
    /// keeps the range as one leaf.
    fn partition(&mut self, start: usize, end: usize, low: Vec3, high: Vec3) -> Option<usize> {
        let extent = high - low;
        let mut best: Option<(f32, usize, usize)> = None;
        for axis in 0..3 {
            if extent[axis] <= 1e-12 {
                continue;
            }
            let scale = BINS as f32 / extent[axis];
            let bin_of = |triangle: &Triangle| {
                (((Self::centroid(triangle)[axis] - low[axis]) * scale) as usize).min(BINS - 1)
            };
            let mut counts = [0usize; BINS];
            let mut boxes = [(Vec3::INFINITY, Vec3::NEG_INFINITY); BINS];
            for triangle in &self.triangles[start..end] {
                let bin = bin_of(triangle);
                let (a, b) = Self::bounds(triangle);
                counts[bin] += 1;
                boxes[bin] = (boxes[bin].0.min(a), boxes[bin].1.max(b));
            }
            let area = |(a, b): (Vec3, Vec3)| {
                let d = (b - a).max(Vec3::ZERO);
                d.x * d.y + d.y * d.z + d.z * d.x
            };
            let mut left_area = [0.0f32; BINS];
            let mut left_count = [0usize; BINS];
            let mut running = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            let mut total = 0;
            for bin in 0..BINS {
                running = (running.0.min(boxes[bin].0), running.1.max(boxes[bin].1));
                total += counts[bin];
                left_area[bin] = area(running);
                left_count[bin] = total;
            }
            let mut running = (Vec3::INFINITY, Vec3::NEG_INFINITY);
            let mut right = 0;
            for bin in (1..BINS).rev() {
                running = (running.0.min(boxes[bin].0), running.1.max(boxes[bin].1));
                right += counts[bin];
                let left = left_count[bin - 1];
                if left == 0 || right == 0 {
                    continue;
                }
                let cost = left_area[bin - 1] * left as f32 + area(running) * right as f32;
                if best.is_none_or(|(old, _, _)| cost < old) {
                    best = Some((cost, axis, bin));
                }
            }
        }
        let (_, axis, bin) = best?;
        let scale = BINS as f32 / extent[axis];
        let goes_left = |triangle: &Triangle| {
            (((Self::centroid(triangle)[axis] - low[axis]) * scale) as usize).min(BINS - 1) < bin
        };
        let mut middle = start;
        for index in start..end {
            if goes_left(&self.triangles[index]) {
                self.triangles.swap(index, middle);
                middle += 1;
            }
        }
        (middle > start && middle < end).then_some(middle)
    }

    fn slab(node: &Node, origin: Vec3, inverse: Vec3, limit: f32) -> Option<f32> {
        let t1 = (node.min - origin) * inverse;
        let t2 = (node.max - origin) * inverse;
        let near = t1.min(t2).max_element().max(0.0);
        let far = t1.max(t2).min_element().min(limit);
        (near <= far).then_some(near)
    }

    /// Möller-Trumbore: distance and barycentrics of a hit in (0, limit).
    fn intersect(
        triangle: &Triangle,
        origin: Vec3,
        direction: Vec3,
        limit: f32,
    ) -> Option<(f32, f32, f32)> {
        let p = direction.cross(triangle.ac);
        let det = triangle.ab.dot(p);
        if det.abs() < 1e-12 {
            return None;
        }
        let inverse = 1.0 / det;
        let s = origin - triangle.a;
        let u = s.dot(p) * inverse;
        if !(0.0..=1.0).contains(&u) {
            return None;
        }
        let q = s.cross(triangle.ab);
        let v = direction.dot(q) * inverse;
        if v < 0.0 || u + v > 1.0 {
            return None;
        }
        let t = triangle.ac.dot(q) * inverse;
        (t > 0.0 && t < limit).then_some((t, u, v))
    }

    fn closest(&self, origin: Vec3, direction: Vec3) -> Option<Hit> {
        if self.nodes.is_empty() {
            return None;
        }
        let inverse = direction.recip();
        let mut best: Option<(f32, f32, f32, usize)> = None;
        let mut stack = [0u32; STACK];
        let mut depth = 1;
        while depth > 0 {
            depth -= 1;
            let node = &self.nodes[stack[depth] as usize];
            let limit = best.map_or(f32::INFINITY, |hit| hit.0);
            if Self::slab(node, origin, inverse, limit).is_none() {
                continue;
            }
            if node.count > 0 {
                let first = node.first as usize;
                for index in first..first + node.count as usize {
                    let limit = best.map_or(f32::INFINITY, |hit| hit.0);
                    if let Some((t, u, v)) =
                        Self::intersect(&self.triangles[index], origin, direction, limit)
                    {
                        best = Some((t, u, v, index));
                    }
                }
                continue;
            }
            let near = stack[depth] as usize + 1;
            let far = node.first as usize;
            let near_t = Self::slab(&self.nodes[near], origin, inverse, limit);
            let far_t = Self::slab(&self.nodes[far], origin, inverse, limit);
            // Visit the nearer child first: push it last.
            let (first, second) = match (near_t, far_t) {
                (Some(a), Some(b)) if b < a => (Some(near), Some(far)),
                (Some(_), Some(_)) => (Some(far), Some(near)),
                (Some(_), None) => (None, Some(near)),
                (None, Some(_)) => (None, Some(far)),
                (None, None) => (None, None),
            };
            for child in [first, second].into_iter().flatten() {
                if depth < stack.len() {
                    stack[depth] = child as u32;
                    depth += 1;
                }
            }
        }
        best.map(|(t, u, v, index)| {
            let triangle = &self.triangles[index];
            Hit {
                t,
                u,
                v,
                surface: triangle.surface,
                triangle: triangle.index,
                facing_normal: triangle.facing,
                back: triangle.facing.dot(direction) > 0.0,
            }
        })
    }

    /// Whether a shadow-casting triangle lies between `origin` and `limit`.
    fn blocked(&self, origin: Vec3, direction: Vec3, limit: f32) -> bool {
        if self.nodes.is_empty() || !direction.is_finite() {
            return false;
        }
        let inverse = direction.recip();
        let mut stack = [0u32; STACK];
        let mut depth = 1;
        while depth > 0 {
            depth -= 1;
            let index = stack[depth] as usize;
            let node = &self.nodes[index];
            if Self::slab(node, origin, inverse, limit).is_none() {
                continue;
            }
            if node.count > 0 {
                let first = node.first as usize;
                if self.triangles[first..first + node.count as usize]
                    .iter()
                    .any(|triangle| {
                        triangle.casts_shadows
                            && Self::intersect(triangle, origin, direction, limit).is_some()
                    })
                {
                    return true;
                }
                continue;
            }
            for child in [index + 1, node.first as usize] {
                if depth < stack.len() {
                    stack[depth] = child as u32;
                    depth += 1;
                }
            }
        }
        false
    }
}

#[path = "bake_lightmaps.rs"]
mod lightmaps;

#[cfg(test)]
#[path = "bake_lighting_tests.rs"]
mod tests;

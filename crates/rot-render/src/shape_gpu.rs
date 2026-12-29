//! Blend shapes in the vertex stage.
//!
//! One storage buffer holds the shapes of every mesh drawn with one: a mesh
//! is written into it the first time a weight above 0 draws it, so a model
//! whose shapes all rest costs no GPU memory. A shape is a block of words
//! that lists the vertices it moves, and how far (`encode`).
//!
//! An object with active shapes appends one row to the frame's skin
//! matrices: the start of up to eight blocks and their weights. Its instance
//! names that row in the bits above its joint count, so objects that share a
//! mesh still batch and each keeps its own face. `shape_move` in the vertex
//! shaders reads both and moves the vertex before skinning.
use super::*;
use rot_assets::Mesh;
use rot_scene::{ShapeWeights, MAX_ACTIVE_SHAPES};

/// The bits of an instance's last `normal1` lane that hold its joint count.
const JOINT_BITS: u32 = 10;
/// Words a block's start is a multiple of: the row holds starts in these
/// steps, as floats, which are exact to 2^24 of them or 256 MiB.
const STEP_WORDS: usize = 4;

/// How many joints an instance is skinned by; 0 for a rigid one.
pub(super) fn joint_count(instance: &Instance) -> usize {
    (instance.normal[1][3].to_bits() & ((1 << JOINT_BITS) - 1)) as usize
}

/// The row of an instance's active shapes, or none.
pub(super) fn row_of(instance: &Instance) -> Option<usize> {
    let row = instance.normal[1][3].to_bits() >> JOINT_BITS;
    (row > 0).then(|| row as usize - 1)
}

/// Name `row` in the lane that holds an instance's joint count.
pub(super) fn set_row(instance: &mut Instance, row: usize) {
    let joints = instance.normal[1][3].to_bits() & ((1 << JOINT_BITS) - 1);
    instance.normal[1][3] = f32::from_bits(joints | (row as u32 + 1) << JOINT_BITS);
}

/// The shapes of `mesh` that `weights` plays: each one's index and weight,
/// the largest [`MAX_ACTIVE_SHAPES`] first, equal weights in mesh order.
/// Names the mesh does not have are left out.
pub(crate) fn active(mesh: &Mesh, weights: &ShapeWeights) -> Vec<(usize, f32)> {
    let mut active: Vec<(usize, f32)> = mesh
        .shapes
        .iter()
        .enumerate()
        .map(|(index, shape)| (index, weights.get(&shape.name)))
        .filter(|(_, weight)| *weight > 0.0)
        .collect();
    active.sort_by(|a, b| b.1.total_cmp(&a.1));
    active.truncate(MAX_ACTIVE_SHAPES);
    active
}

/// The vertices the GPU draws `mesh` with before skinning, or none while
/// every shape rests.
pub(crate) fn posed(
    mesh: &Mesh,
    weights: Option<&ShapeWeights>,
) -> Option<Vec<rot_assets::Vertex>> {
    let active = active(mesh, weights?);
    (!active.is_empty()).then(|| {
        mesh.shaped_vertices(
            active
                .iter()
                .map(|&(index, weight)| (mesh.shapes[index].name.as_str(), weight)),
        )
    })
}

/// The least and most each shape of `mesh` adds to a position at weight 1.
/// Worked out once for a mesh: it reads every vertex the shapes move.
fn reaches(mesh: &Arc<Mesh>) -> Arc<[[Vec3; 2]]> {
    type Known = BTreeMap<usize, (Weak<Mesh>, Arc<[[Vec3; 2]]>)>;
    static KNOWN: std::sync::Mutex<Known> = std::sync::Mutex::new(BTreeMap::new());
    let mut known = KNOWN.lock().unwrap_or_else(|poison| poison.into_inner());
    let key = Arc::as_ptr(mesh) as usize;
    // The weak reference keeps the address from being used again.
    if let Some((_, reaches)) = known.get(&key) {
        return Arc::clone(reaches);
    }
    known.retain(|_, (mesh, _)| mesh.strong_count() > 0);
    let reaches: Arc<[[Vec3; 2]]> = mesh
        .shapes
        .iter()
        .map(|shape| shape.reach().map(Vec3::from))
        .collect();
    known.insert(key, (Arc::downgrade(mesh), Arc::clone(&reaches)));
    reaches
}

/// How far from its rest place `weights` can move a vertex of `mesh`, on each
/// axis either way. Only objects that play a shape get larger bounds.
pub(super) fn pad(mesh: &Arc<Mesh>, weights: Option<&ShapeWeights>) -> Vec3 {
    Active::new(Some(mesh), weights).map_or(Vec3::ZERO, |active| active.pad())
}

/// A drawn mesh with its active shapes.
pub(super) struct Active<'a> {
    mesh: &'a Arc<Mesh>,
    shapes: Vec<(usize, f32)>,
}

impl<'a> Active<'a> {
    pub fn new(mesh: Option<&'a Arc<Mesh>>, weights: Option<&ShapeWeights>) -> Option<Self> {
        let mesh = mesh.filter(|mesh| !mesh.shapes.is_empty())?;
        let shapes = active(mesh, weights?);
        (!shapes.is_empty()).then_some(Self { mesh, shapes })
    }

    /// See [`pad`].
    pub fn pad(&self) -> Vec3 {
        let reaches = reaches(self.mesh);
        let mut reach = [Vec3::ZERO; 2];
        for &(index, weight) in &self.shapes {
            reach[0] += reaches[index][0] * weight;
            reach[1] += reaches[index][1] * weight;
        }
        (-reach[0]).max(reach[1])
    }

    /// Append the row the shaders read and one with the padding, which only
    /// the culling of shadows reads. Returns the first one's place in the
    /// skin matrices, where `rows` follow `bones` joints. Starts are counted
    /// from the mesh's own first block; [`Buffer::place`] adds where it is.
    pub fn push(&self, bones: usize, rows: &mut Vec<Mat4>) -> usize {
        let mut row = [0.0f32; 16];
        for (at, &(index, weight)) in self.shapes.iter().enumerate() {
            row[at] = (block_start(self.mesh, index) / STEP_WORDS) as f32;
            row[MAX_ACTIVE_SHAPES + at] = weight;
        }
        rows.push(Mat4::from_cols_array(&row));
        rows.push(Mat4::from_translation(self.pad()));
        bones + rows.len() - 2
    }
}

/// The padding [`Active::push`] wrote for an instance; none at rest.
pub(super) fn instance_pad(instance: &Instance, matrices: &[Mat4]) -> Option<Vec3> {
    let row = row_of(instance)?;
    Some(matrices.get(row + 1)?.w_axis.truncate())
}

/// The skin matrices of a frame and then its shape rows.
pub(super) fn matrices(bones: &[Mat4], rows: &[Mat4]) -> Vec<Mat4> {
    [bones, rows].concat()
}

/// Room added to a skinned mesh's joint boxes for shapes that move its
/// vertices by `pad` before skinning.
pub(super) fn pad_joints(joints: &[Option<(Vec3, Vec3)>], pad: Vec3) -> Vec<Option<(Vec3, Vec3)>> {
    joints
        .iter()
        .map(|joint| joint.map(|(center, extents)| (center, extents + pad)))
        .collect()
}

fn block_words(mesh: &Mesh, index: usize) -> usize {
    let words = mesh.vertices.len().div_ceil(32) * 2 + mesh.shapes[index].vertices.len() * 6;
    words.next_multiple_of(STEP_WORDS)
}

fn block_start(mesh: &Mesh, index: usize) -> usize {
    (0..index).map(|before| block_words(mesh, before)).sum()
}

/// The blocks of every shape of `mesh`. Each starts with two words for every
/// 32 vertices: the ones it moves, as bits, and where the first of them is
/// in the block. Then six floats for each: its move and its normal's change.
fn encode(mesh: &Mesh) -> Vec<u32> {
    let mut words = Vec::with_capacity(block_start(mesh, mesh.shapes.len()));
    for shape in &mesh.shapes {
        let start = words.len();
        let header = mesh.vertices.len().div_ceil(32) * 2;
        words.resize(start + header, 0);
        for &vertex in &shape.vertices {
            words[start + vertex as usize / 32 * 2] |= 1 << (vertex % 32);
        }
        let mut first = header as u32;
        for group in words[start..].as_chunks_mut::<2>().0 {
            group[1] = first;
            first += group[0].count_ones() * 6;
        }
        for (position, normal) in shape.positions.iter().zip(&shape.normals) {
            words.extend(position.iter().chain(normal).map(|value| value.to_bits()));
        }
        words.resize(words.len().next_multiple_of(STEP_WORDS), 0);
    }
    words
}

struct Placed {
    mesh: Weak<Mesh>,
    /// The first of its blocks, in steps.
    start: usize,
}

/// The storage buffer every view reads.
pub(super) struct Buffer {
    buffer: wgpu::Buffer,
    placed: Vec<Placed>,
    used: usize,
    /// Changes when the buffer is another one or its meshes moved.
    generation: u64,
    refused: bool,
}

impl Buffer {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            buffer: storage(device, 1),
            placed: Vec::new(),
            used: 0,
            generation: 0,
            refused: false,
        }
    }

    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Bytes on the GPU; 16 while nothing plays a shape.
    #[cfg(test)]
    pub fn bytes(&self) -> u64 {
        self.buffer.size()
    }

    /// Hold every mesh of `meshes`. A mesh keeps its place while it lives; a
    /// full buffer is replaced by one with the living meshes. The old one
    /// stays with the frames that bound it.
    pub fn hold<'a>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        meshes: impl Iterator<Item = &'a Arc<Mesh>>,
    ) {
        let mut wanted: Vec<&Arc<Mesh>> = Vec::new();
        for mesh in meshes {
            if !wanted.iter().any(|held| Arc::ptr_eq(held, mesh)) {
                wanted.push(mesh);
            }
        }
        wanted.retain(|mesh| self.start(mesh).is_none());
        if wanted.is_empty() {
            return;
        }
        let steps = |mesh: &Mesh| block_start(mesh, mesh.shapes.len()) / STEP_WORDS;
        let added: usize = wanted.iter().map(|mesh| steps(mesh)).sum();
        let capacity = self.buffer.size() as usize / (STEP_WORDS * 4);
        if self.used + added > capacity {
            let kept: Vec<Arc<Mesh>> = self
                .placed
                .iter()
                .filter_map(|placed| placed.mesh.upgrade())
                .collect();
            let live: usize = kept.iter().map(|mesh| steps(mesh)).sum::<usize>() + added;
            let limits = device.limits();
            let limit = limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size) as usize
                / (STEP_WORDS * 4);
            let capacity = live.next_power_of_two().min(limit);
            self.buffer = storage(device, capacity);
            self.placed.clear();
            self.used = 0;
            self.generation += 1;
            for mesh in kept.iter().chain(wanted) {
                self.place_mesh(queue, mesh, capacity);
            }
        } else {
            for mesh in wanted {
                self.place_mesh(queue, mesh, capacity);
            }
        }
    }

    fn place_mesh(&mut self, queue: &wgpu::Queue, mesh: &Arc<Mesh>, capacity: usize) {
        let words = encode(mesh);
        let steps = words.len() / STEP_WORDS;
        if self.used + steps > capacity {
            if !self.refused {
                eprintln!("Blend shapes need more GPU memory than one buffer holds; some rest");
                self.refused = true;
            }
            return;
        }
        queue.write_buffer(
            &self.buffer,
            (self.used * STEP_WORDS * 4) as u64,
            bytemuck::cast_slice(&words),
        );
        self.placed.push(Placed {
            mesh: Arc::downgrade(mesh),
            start: self.used,
        });
        self.used += steps;
    }

    fn start(&self, mesh: &Arc<Mesh>) -> Option<usize> {
        self.placed
            .iter()
            .find(|placed| std::ptr::eq(placed.mesh.as_ptr(), Arc::as_ptr(mesh)))
            .map(|placed| placed.start)
    }

    /// Point a row's starts at where its mesh is. A mesh the buffer does not
    /// hold rests.
    pub fn place(&self, row: &mut [f32; 16], mesh: &Arc<Mesh>) {
        let Some(start) = self.start(mesh) else {
            *row = [0.0; 16];
            return;
        };
        for block in &mut row[..MAX_ACTIVE_SHAPES] {
            *block += start as f32;
        }
    }
}

/// The layout entry of the buffer, which only vertex stages read.
pub(super) fn layout_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(4),
        },
        count: None,
    }
}

fn storage(device: &wgpu::Device, steps: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("scene blend shapes"),
        size: (steps.max(1) * STEP_WORDS * 4) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// `instances` with every shape at rest, for a custom scene shader that
/// does not read the shapes.
pub(super) fn at_rest(instances: &[Instance]) -> Vec<Instance> {
    instances
        .iter()
        .map(|instance| {
            let mut instance = *instance;
            instance.normal[1][3] = f32::from_bits(joint_count(&instance) as u32);
            instance
        })
        .collect()
}

/// The instances of `groups` with active shapes: each one's row and mesh.
pub(super) fn shaped(groups: &[DrawGroup]) -> impl Iterator<Item = (usize, &Arc<Mesh>)> {
    groups.iter().flat_map(|group| {
        let mesh = group.mesh.as_ref().filter(|mesh| !mesh.shapes.is_empty());
        mesh.into_iter().flat_map(|mesh| {
            group
                .instances
                .iter()
                .filter_map(move |instance| row_of(instance).map(|row| (row, mesh)))
        })
    })
}

#[cfg(test)]
#[path = "shape_gpu_tests.rs"]
mod tests;

//! Motion vectors for objects that move. While motion blur or temporal
//! anti-aliasing runs, each opaque or masked draw row has a key: its
//! object's ID and how many rows of that object came before it. A view
//! keeps the rows' model matrices and bones by game time, like
//! [`super::post_motion::History`], and after the opaque pass draws only
//! the instances whose transform or bones changed into a one-sample
//! Rg16Float target: the offset in NDC from where each pixel is now to
//! where it was at the previous step, from matrices without TAA's offset.
//! Everywhere else the target holds [`UNSET`] and the effects move the
//! pixel with the camera, through its depth.
//!
//! A row with a new key, an object enabled again and a move longer than
//! [`JUMP_METRES_PER_TICK`] have no previous transform. Blended draws,
//! Foliage plants and materials that move vertices draw no vectors.
use super::post_motion::{continues, shot_key, Frame, ShotKey};
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use rot_scene::post_effects::MOTION_BLUR_TICK_SECONDS;
use std::{
    collections::{BTreeMap, HashMap},
    ops::Range,
    sync::{Arc, OnceLock},
};

pub(super) const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

/// What the target holds where no draw wrote a vector. The effects read a
/// value at or above half of it as unset.
pub(super) const UNSET: f32 = 32768.0;

/// The farthest a draw may move in one 1/60 s tick, in metres, before the
/// move counts as a jump. 10 m a tick is 600 m/s: faster than any vehicle
/// or character a game moves as a mesh, so a longer move is a respawn or a
/// teleport, and drawing it would smear the object along the jump. A
/// shorter jump blurs for one frame, as a jump of the camera does.
pub(super) const JUMP_METRES_PER_TICK: f32 = 10.0;

/// No row: the instance draws no vector.
const NONE: u32 = u32::MAX;

/// Whether a view may draw motion blur or TAA, so its draw rows need keys.
/// The scene pass decides for certain, with the display and shading mode.
pub(super) fn wanted(
    post: Option<&rot_scene::PostProcess>,
    navigation: &crate::NavigationOptions,
) -> bool {
    post.is_some_and(|post| {
        navigation.motion_blur && post.motion_blur.strength > 0.0
            || navigation.temporal_aa && post.anti_aliasing == rot_scene::AntiAliasing::Taa
    })
}

/// A draw row's identity from one frame to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    /// The owner object's ID, hashed.
    object: u64,
    /// Rows of the same object before this one, in plan order.
    occurrence: u32,
}

impl Key {
    #[cfg(test)]
    pub fn of(id: &str, occurrence: u32) -> Self {
        Self {
            object: hash_id(id),
            occurrence,
        }
    }
}

/// FNV-1a: a fast, fixed hash of an object ID.
pub(super) fn hash_id(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The rows of one frame that may draw vectors, and the row each instance
/// of the instance buffer came from.
#[derive(Debug, Default)]
pub(crate) struct Rows {
    keys: Vec<Key>,
    models: Vec<Mat4>,
    /// A skinned row's first bone and bone count; (0, 0) when rigid.
    skins: Vec<(u32, u32)>,
    /// The frame's bones and then its blend shape rows, kept only when a
    /// row is skinned or plays a shape.
    bones: Vec<Mat4>,
    /// Rows that play a blend shape: where in `bones` it says which, and the
    /// mesh drawn. No entry while every shape of a row rests.
    shapes: BTreeMap<u32, (usize, Arc<rot_assets::Mesh>)>,
    /// For each instance, its row or [`NONE`].
    instances: Vec<u32>,
}

impl Rows {
    #[cfg(test)]
    pub fn keys(&self) -> &[Key] {
        &self.keys
    }

    /// Each instance's row key, in instance-buffer order.
    #[cfg(test)]
    pub fn instance_keys(&self) -> Vec<Option<Key>> {
        self.instances
            .iter()
            .map(|&row| self.keys.get(row as usize).copied())
            .collect()
    }
}

/// Collects [`Rows`] while draw groups are built, one plan row at a time.
pub(crate) struct RowsBuilder<'a> {
    rows: Rows,
    /// Each plan row's entry in `rows`, by its index in the plan.
    slots: Vec<u32>,
    /// The last row's object and occurrence. The rows of one object follow
    /// one another in the plan.
    last: Option<(&'a str, u32)>,
}

impl<'a> RowsBuilder<'a> {
    pub fn new(plan_rows: usize) -> Self {
        Self {
            rows: Rows::default(),
            slots: vec![NONE; plan_rows],
            last: None,
        }
    }

    /// The occurrence of the next plan row of object `id`. Call it for
    /// every ordinary row, drawn or not, so a row keeps its number while
    /// another of its object's rows is hidden.
    pub fn occurrence(&mut self, id: &'a str) -> u32 {
        let occurrence = match self.last {
            Some((last, count)) if last == id => count + 1,
            _ => 0,
        };
        self.last = Some((id, occurrence));
        occurrence
    }

    /// Plan row `row` can draw vectors.
    pub fn record(&mut self, row: usize, id: &str, occurrence: u32, model: Mat4, skin: (u32, u32)) {
        self.record_hashed(row, hash_id(id), occurrence, model, skin);
    }

    /// [`Self::record`] with the ID's hash, for the many particles of one
    /// system.
    pub fn record_hashed(
        &mut self,
        row: usize,
        object: u64,
        occurrence: u32,
        model: Mat4,
        skin: (u32, u32),
    ) {
        let Some(slot) = self.slots.get_mut(row) else {
            return;
        };
        *slot = self.rows.keys.len() as u32;
        self.rows.keys.push(Key { object, occurrence });
        self.rows.models.push(model);
        self.rows.skins.push(skin);
    }

    /// The row just recorded plays the shapes in row `at` of the matrices
    /// `finish` takes, on `mesh`.
    pub fn record_shapes(&mut self, at: usize, mesh: &Arc<rot_assets::Mesh>) {
        if let Some(slot) = self.rows.keys.len().checked_sub(1) {
            self.rows.shapes.insert(slot as u32, (at, Arc::clone(mesh)));
        }
    }

    /// `order` names each instance's plan row in instance-buffer order.
    pub fn finish(mut self, order: &[usize], bones: &[Mat4], shapes: &[Mat4]) -> Rows {
        self.rows.instances = order
            .iter()
            .map(|&row| self.slots.get(row).copied().unwrap_or(NONE))
            .collect();
        if !self.rows.shapes.is_empty() || self.rows.skins.iter().any(|skin| skin.1 > 0) {
            self.rows.bones = crate::shape_gpu::matrices(bones, shapes);
        }
        self.rows
    }
}

/// One drawn step of game time: the camera and the rows.
struct Snapshot {
    view_projection: Mat4,
    rows: Arc<Rows>,
    /// Rows by key, made the first time a row is not where it was; a key
    /// held by two rows finds neither.
    index: OnceLock<HashMap<Key, u32>>,
}

impl Snapshot {
    /// Where the row with `key`, at `slot` this frame, was in this one.
    fn find(&self, key: Key, slot: u32) -> Option<usize> {
        if self.rows.keys.get(slot as usize) == Some(&key) {
            return Some(slot as usize);
        }
        let index = self.index.get_or_init(|| {
            let mut index = HashMap::with_capacity(self.rows.keys.len());
            for (slot, key) in self.rows.keys.iter().enumerate() {
                index
                    .entry(*key)
                    .and_modify(|found| *found = NONE)
                    .or_insert(slot as u32);
            }
            index
        });
        index
            .get(&key)
            .copied()
            .filter(|&found| found != NONE)
            .map(|found| found as usize)
    }
}

/// What one frame draws its vectors against.
pub(super) struct Step<'a> {
    previous: &'a Snapshot,
    /// Whole 60 Hz ticks since the previous step, at least 1.
    ticks: u32,
    /// This draw is the first at its game time.
    advanced: bool,
}

/// The rows one view drew, by game time.
#[derive(Default)]
struct History {
    key: Option<ShotKey>,
    time: f32,
    current: Option<Snapshot>,
    previous: Option<(f32, Snapshot)>,
}

impl History {
    /// Record this frame and return what it draws vectors against, or None
    /// after a reset. The history moves forward only when game time does
    /// and starts again on the same cuts as motion blur and TAA.
    fn advance(
        &mut self,
        frame: Frame,
        view_projection: Mat4,
        projection: Mat4,
        size: [u32; 2],
        rows: Arc<Rows>,
    ) -> Option<Step<'_>> {
        let key = Some(shot_key(frame, projection, size));
        let snapshot = Snapshot {
            view_projection,
            rows,
            index: OnceLock::new(),
        };
        if self.key != key || !continues(frame.time - self.time) {
            *self = Self {
                key,
                time: frame.time,
                current: Some(snapshot),
                previous: None,
            };
            return None;
        }
        let advanced = frame.time > self.time;
        if advanced {
            self.previous = self.current.take().map(|current| (self.time, current));
            self.time = frame.time;
        }
        self.current = Some(snapshot);
        let (time, previous) = self.previous.as_ref()?;
        Some(Step {
            previous,
            ticks: ((frame.time - time) / MOTION_BLUR_TICK_SECONDS)
                .round()
                .max(1.0) as u32,
            advanced,
        })
    }
}

/// Where one instance was, as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(super) struct Previous {
    model: [[f32; 4]; 4],
    /// x, y: the previous bones; z: 0 rigid, 1 previous bones, 2 a matrix
    /// from this step's world space to the previous one's. w: one more than
    /// the previous row of blend shapes, 0 at rest or [`SAME_SHAPES`].
    skin: [u32; 4],
}

/// Draw the previous position with this step's blend shapes.
const SAME_SHAPES: u32 = u32::MAX;

impl Previous {
    fn rigid(model: Mat4) -> Self {
        Self {
            model: model.to_cols_array_2d(),
            skin: [0; 4],
        }
    }

    fn bones((first, count): (u32, u32)) -> Self {
        Self {
            model: Mat4::IDENTITY.to_cols_array_2d(),
            skin: [first, count, 1, 0],
        }
    }

    fn object(moved: Mat4) -> Self {
        Self {
            model: moved.to_cols_array_2d(),
            skin: [0, 0, 2, 0],
        }
    }

    fn with_shapes(mut self, shapes: u32) -> Self {
        self.skin[3] = shapes;
        self
    }

    /// The shader reads the previous frame's matrices for it.
    fn reads_matrices(&self) -> bool {
        self.skin[2] == 1 || !matches!(self.skin[3], 0 | SAME_SHAPES)
    }
}

/// Whether a matrix's origin moved no further than `reach`; false for a
/// distance that is not a number.
fn within(a: Mat4, b: Mat4, reach: f32) -> bool {
    a.w_axis.truncate().distance(b.w_axis.truncate()) <= reach
}

/// The blend shapes a row played at the previous step, as [`Previous`] holds
/// them, and whether they changed. `drawn` is the instance's mesh: a row that
/// drew another one then counts as unchanged.
fn previous_shapes(
    rows: &Rows,
    slot: u32,
    before: &Rows,
    then: usize,
    drawn: Option<&Arc<rot_assets::Mesh>>,
) -> (u32, bool) {
    let was = before.shapes.get(&(then as u32));
    let now = rows.shapes.get(&slot);
    let foreign = |row: Option<&(usize, Arc<rot_assets::Mesh>)>| {
        row.is_some_and(|(_, mesh)| !drawn.is_some_and(|drawn| Arc::ptr_eq(drawn, mesh)))
    };
    if foreign(was) || foreign(now) {
        return (SAME_SHAPES, false);
    }
    let value = |rows: &Rows, row: Option<&(usize, Arc<rot_assets::Mesh>)>| {
        row.and_then(|(at, _)| rows.bones.get(*at)).copied()
    };
    (
        was.map_or(0, |(at, _)| *at as u32 + 1),
        value(rows, now) != value(before, was),
    )
}

/// Where the instance of row `slot` was at the previous step, or None when
/// it draws no vector: it did not move, it is new or enabled again, or it
/// jumped.
fn previous_of(
    rows: &Rows,
    slot: u32,
    before: &Snapshot,
    ticks: u32,
    drawn: Option<&Arc<rot_assets::Mesh>>,
) -> Option<Previous> {
    let at = slot as usize;
    let (key, model, skin) = (rows.keys[at], rows.models[at], rows.skins[at]);
    let then = before.find(key, slot)?;
    let (was, was_skin) = (before.rows.models[then], before.rows.skins[then]);
    let reach = JUMP_METRES_PER_TICK * ticks as f32;
    if !within(model, was, reach) {
        return None;
    }
    let (shapes, played) = previous_shapes(rows, slot, &before.rows, then, drawn);
    if skin.1 == 0 {
        return (played || model != was).then(|| Previous::rigid(was).with_shapes(shapes));
    }
    let bones = |rows: &Rows, (first, count): (u32, u32)| {
        rows.bones
            .get(first as usize..first as usize + count as usize)
            .map(<[Mat4]>::to_vec)
    };
    let now = bones(rows, skin)?;
    match bones(&before.rows, was_skin).filter(|then| then.len() == now.len()) {
        Some(then) => {
            if !played && then == now && model == was {
                return None;
            }
            if !now.iter().zip(&then).all(|(a, b)| within(*a, *b, reach)) {
                return None;
            }
            Some(Previous::bones(was_skin).with_shapes(shapes))
        }
        // Another joint count: the object's own motion.
        None => (model != was).then(|| Previous::object(was * model.inverse())),
    }
}

/// Group index and instance range, in draw order.
type Draws = Vec<(usize, Range<u32>)>;

/// Which instances a frame draws vectors for, and where they were.
pub(super) struct Plan {
    draws: Draws,
    /// One per drawn instance, in the order of `draws`.
    records: Vec<Previous>,
    uniform: VelocityUniform,
    size: [u32; 2],
    /// The previous rows, when a draw reads their bones.
    bones: Option<Arc<Rows>>,
    advanced: bool,
}

impl Plan {
    /// The pass draws: something moved.
    pub fn draws(&self) -> bool {
        !self.draws.is_empty()
    }
}

/// A group's alpha mode and the instances the colour pass draws of it.
pub(super) struct DrawnGroup<'a> {
    pub blended: bool,
    pub mesh: Option<&'a Arc<rot_assets::Mesh>>,
    pub range: Range<u32>,
}

/// The instances of `groups` that moved, with where they were.
fn plan_draws<'a>(
    rows: &Rows,
    step: &Step<'_>,
    groups: impl Iterator<Item = DrawnGroup<'a>>,
    instance_count: usize,
    appended_sources: &[u32],
) -> (Draws, Vec<Previous>, bool) {
    let mut draws: Draws = Vec::new();
    let mut records = Vec::new();
    let mut uses_bones = false;
    for (group, drawn) in groups.enumerate() {
        if drawn.blended {
            continue;
        }
        for index in drawn.range {
            let source = if (index as usize) < instance_count {
                Some(index)
            } else {
                appended_sources
                    .get(index as usize - instance_count)
                    .copied()
            };
            let Some(previous) = source
                .and_then(|source| rows.instances.get(source as usize).copied())
                .filter(|&slot| slot != NONE)
                .and_then(|slot| previous_of(rows, slot, step.previous, step.ticks, drawn.mesh))
            else {
                continue;
            };
            uses_bones |= previous.reads_matrices();
            records.push(previous);
            match draws.last_mut() {
                Some((last, range)) if *last == group && range.end == index => range.end += 1,
                _ => draws.push((group, index..index + 1)),
            }
        }
    }
    (draws, records, uses_bones)
}

#[repr(C, align(16))]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct VelocityUniform {
    drawn: [f32; 16],
    current: [f32; 16],
    previous: [f32; 16],
    depth_z: [f32; 4],
    depth_w: [f32; 4],
}

/// The pipelines for one kind of scene depth: one sample or several.
struct Variant {
    layout: wgpu::BindGroupLayout,
    /// By double-sided, then skinned.
    pipelines: [[wgpu::RenderPipeline; 2]; 2],
}

/// The velocity pipelines, made the first time a view draws vectors.
#[derive(Default)]
pub(super) struct Shared {
    variants: [Option<Variant>; 2],
}

impl Shared {
    fn variant(&mut self, device: &wgpu::Device, multisampled: bool) -> &Variant {
        self.variants[usize::from(multisampled)].get_or_insert_with(|| {
            let storage = |binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            };
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("velocity layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: wgpu::BufferSize::new(
                                size_of::<VelocityUniform>() as u64
                            ),
                        },
                        count: None,
                    },
                    storage(1),
                    storage(2),
                    storage(3),
                    storage(4),
                    storage(6),
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled,
                        },
                        count: None,
                    },
                ],
            });
            let source = include_str!("post_velocity.wgsl");
            let source = if multisampled {
                source.replace("texture_depth_2d", "texture_depth_multisampled_2d")
            } else {
                source.to_owned()
            };
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("velocity"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("velocity pipeline layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let attributes = wgpu::vertex_attr_array![0 => Float32x3];
            let skin_attributes = wgpu::vertex_attr_array![4 => Uint16x4, 5 => Float32x4];
            let pipelines = [false, true].map(|double_sided| {
                [0_u64, size_of::<super::SkinVertex>() as u64].map(|skin_stride| {
                    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("velocity"),
                        layout: Some(&pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: &shader,
                            entry_point: Some("vs"),
                            compilation_options: Default::default(),
                            buffers: &[
                                Some(wgpu::VertexBufferLayout {
                                    array_stride: size_of::<super::Vertex>() as u64,
                                    step_mode: wgpu::VertexStepMode::Vertex,
                                    attributes: &attributes,
                                }),
                                Some(wgpu::VertexBufferLayout {
                                    array_stride: skin_stride,
                                    step_mode: wgpu::VertexStepMode::Vertex,
                                    attributes: &skin_attributes,
                                }),
                            ],
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &shader,
                            entry_point: Some("fs"),
                            compilation_options: Default::default(),
                            targets: &[Some(FORMAT.into())],
                        }),
                        primitive: wgpu::PrimitiveState {
                            cull_mode: (!double_sided).then_some(wgpu::Face::Back),
                            ..Default::default()
                        },
                        depth_stencil: None,
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    })
                })
            });
            Variant { layout, pipelines }
        })
    }
}

/// The buffers a bind group was made for, by identity.
type BindKey = [wgpu::Buffer; 5];

struct Targets {
    size: [u32; 2],
    output: wgpu::TextureView,
    uniform: wgpu::Buffer,
    /// One [`Previous`] per instance of the instance buffer.
    previous: wgpu::Buffer,
    previous_bones: wgpu::Buffer,
    /// The rows whose bones `previous_bones` holds, and the generation of
    /// the blend shape buffer they point into.
    uploaded_bones: Option<(Arc<Rows>, u64)>,
    bind: Option<(BindKey, wgpu::TextureView, bool, wgpu::BindGroup)>,
}

/// The vectors one effect reads: the target, or a neutral image.
#[derive(Clone, Copy)]
pub(super) struct Vectors<'a> {
    pub view: &'a wgpu::TextureView,
    /// Read them: they hold this frame's vectors.
    pub set: bool,
}

/// What the effects read from one frame's vectors.
#[derive(Clone, Copy)]
pub(super) struct Output<'a> {
    pub view: &'a wgpu::TextureView,
    /// Some draw wrote vectors this frame.
    pub set: bool,
    /// The vectors reach back to the previous draw: game time moved on.
    pub advanced: bool,
}

/// One view's motion vectors: nothing at all while motion blur and TAA are
/// off.
#[derive(Default)]
pub(super) struct View {
    history: History,
    targets: Option<Targets>,
    /// Instances drawn into the target by the last frame.
    drawn: usize,
    /// Probes compare against reprojection through depth alone.
    #[cfg(test)]
    pub camera_only: bool,
}

/// What one frame's vector pass reads.
pub(super) struct Input<'a> {
    pub frame: Frame,
    /// The camera without TAA's offset, and with it.
    pub view_projection: Mat4,
    pub drawn: Mat4,
    pub projection: Mat4,
    pub size: [u32; 2],
    pub rows: &'a Arc<Rows>,
    pub instance_count: usize,
    pub appended_sources: &'a [u32],
    /// Motion blur draws this frame. Without it only TAA reads the
    /// vectors, and only on the first draw of a step of game time.
    pub blur: bool,
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    bytes: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(64),
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl View {
    /// Whether this view holds the velocity target.
    #[cfg(test)]
    pub fn allocated(&self) -> bool {
        self.targets.is_some()
    }

    /// Instances the last frame drew vectors for.
    #[cfg(test)]
    pub fn drawn(&self) -> usize {
        self.drawn
    }

    /// The target, for probes that read it.
    #[cfg(test)]
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        self.targets.as_ref().map(|t| t.output.texture())
    }

    /// Neither motion blur nor TAA runs: drop the history and the target.
    pub fn release(&mut self) {
        self.history = History::default();
        self.targets = None;
        self.drawn = 0;
    }

    pub fn invalidate_views(&mut self) {
        if let Some(targets) = &mut self.targets {
            targets.bind = None;
        }
    }

    /// Record this frame in the history and choose what moved. Makes the
    /// target while motion blur or TAA runs.
    pub fn plan<'a>(
        &mut self,
        device: &wgpu::Device,
        input: Input<'_>,
        groups: impl Iterator<Item = DrawnGroup<'a>>,
    ) -> Plan {
        if self.targets.as_ref().is_none_or(|t| t.size != input.size) {
            let output = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("velocity"),
                    size: wgpu::Extent3d {
                        width: input.size[0],
                        height: input.size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | if cfg!(test) {
                            wgpu::TextureUsages::COPY_SRC
                        } else {
                            wgpu::TextureUsages::empty()
                        },
                    view_formats: &[],
                })
                .create_view(&Default::default());
            self.targets = Some(Targets {
                size: input.size,
                output,
                uniform: buffer(
                    device,
                    "velocity uniform",
                    size_of::<VelocityUniform>() as u64,
                    wgpu::BufferUsages::UNIFORM,
                ),
                previous: buffer(device, "velocity previous", 0, wgpu::BufferUsages::STORAGE),
                previous_bones: buffer(
                    device,
                    "velocity previous bones",
                    0,
                    wgpu::BufferUsages::STORAGE,
                ),
                uploaded_bones: None,
                bind: None,
            });
        }
        let rows = Arc::clone(input.rows);
        let step = self.history.advance(
            input.frame,
            input.view_projection,
            input.projection,
            input.size,
            Arc::clone(&rows),
        );
        let inverse = input.projection.inverse();
        let mut plan = Plan {
            draws: Vec::new(),
            records: Vec::new(),
            uniform: VelocityUniform {
                drawn: input.drawn.to_cols_array(),
                current: input.view_projection.to_cols_array(),
                previous: input.view_projection.to_cols_array(),
                depth_z: inverse.row(2).to_array(),
                depth_w: inverse.row(3).to_array(),
            },
            size: input.size,
            bones: None,
            advanced: false,
        };
        #[cfg(test)]
        if self.camera_only {
            return plan;
        }
        if let Some(step) = step.filter(|step| input.blur || step.advanced) {
            let (draws, records, uses_bones) = plan_draws(
                &rows,
                &step,
                groups,
                input.instance_count,
                input.appended_sources,
            );
            plan.draws = draws;
            plan.records = records;
            plan.uniform.previous = step.previous.view_projection.to_cols_array();
            plan.bones = uses_bones.then(|| Arc::clone(&step.previous.rows));
            plan.advanced = step.advanced;
        }
        plan
    }

    /// Draw the vectors of the instances `plan` chose and return what the
    /// effects read, or None while the view holds no target.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        shared: &mut Shared,
        scene: Scene<'_>,
        plan: Plan,
        debugger: Option<&mut crate::frame_debugger::Builder>,
        timer: &mut crate::profiler::PassTimer<'_>,
    ) -> Option<Output<'_>> {
        let targets = self.targets.as_mut()?;
        self.drawn = plan.records.len();
        if !plan.draws() {
            return Some(Output {
                view: &targets.output,
                set: false,
                advanced: plan.advanced,
            });
        }
        let record_bytes = size_of::<Previous>() as u64;
        let wanted = scene.instance_capacity as u64 * record_bytes;
        if targets.previous.size() < wanted {
            // Doubling, so a slowly growing scene does not remake it each frame.
            targets.previous = buffer(
                device,
                "velocity previous",
                wanted.next_power_of_two(),
                wgpu::BufferUsages::STORAGE,
            );
        }
        let mut cursor = 0;
        for (_, range) in &plan.draws {
            let count = range.len();
            queue.write_buffer(
                &targets.previous,
                u64::from(range.start) * record_bytes,
                bytemuck::cast_slice(&plan.records[cursor..cursor + count]),
            );
            cursor += count;
        }
        if let Some(rows) = &plan.bones {
            if !targets
                .uploaded_bones
                .as_ref()
                .is_some_and(|(uploaded, generation)| {
                    Arc::ptr_eq(uploaded, rows) && *generation == scene.shapes.generation()
                })
            {
                let bytes = (rows.bones.len() * size_of::<Mat4>()) as u64;
                if targets.previous_bones.size() < bytes {
                    targets.previous_bones = buffer(
                        device,
                        "velocity previous bones",
                        bytes.next_power_of_two(),
                        wgpu::BufferUsages::STORAGE,
                    );
                }
                let mut raw: Vec<[f32; 16]> = rows.bones.iter().map(Mat4::to_cols_array).collect();
                for (row, mesh) in rows.shapes.values() {
                    scene.shapes.place(&mut raw[*row], mesh);
                }
                queue.write_buffer(&targets.previous_bones, 0, bytemuck::cast_slice(&raw));
                targets.uploaded_bones = Some((Arc::clone(rows), scene.shapes.generation()));
            }
        }
        queue.write_buffer(&targets.uniform, 0, bytemuck::bytes_of(&plan.uniform));
        let multisampled = scene.samples > 1;
        let variant = shared.variant(device, multisampled);
        let key: BindKey = [
            scene.instances.clone(),
            scene.skin_matrices.clone(),
            targets.previous.clone(),
            targets.previous_bones.clone(),
            scene.shapes.buffer().clone(),
        ];
        if targets.bind.as_ref().is_none_or(|(k, depth, samples, _)| {
            *k != key || depth != scene.depth || *samples != multisampled
        }) {
            let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("velocity bind"),
                layout: &variant.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: targets.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: scene.instances.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: scene.skin_matrices.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: targets.previous.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: targets.previous_bones.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(scene.depth),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: scene.shapes.buffer().as_entire_binding(),
                    },
                ],
            });
            targets.bind = Some((key, scene.depth.clone(), multisampled, bind));
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("velocity pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.output,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(UNSET),
                            g: f64::from(UNSET),
                            b: 0.0,
                            a: 0.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                timestamp_writes: timer.render(crate::profiler::GpuPass::Velocity),
                ..Default::default()
            });
            pass.set_bind_group(0, &targets.bind.as_ref().expect("made").3, &[]);
            for (group, range) in plan.draws {
                let group = &scene.groups[group];
                let mesh = scene.builtins.group_mesh(group, scene.meshes);
                let (double_sided, skinned) = (group.double_sided, mesh.skin.is_some());
                pass.set_pipeline(
                    &variant.pipelines[usize::from(double_sided)][usize::from(skinned)],
                );
                pass.set_vertex_buffer(0, mesh.vertices.slice(..));
                pass.set_vertex_buffer(
                    1,
                    mesh.skin.as_ref().unwrap_or(scene.default_skin).slice(..),
                );
                pass.set_index_buffer(
                    group.index_buffer(mesh).slice(..),
                    wgpu::IndexFormat::Uint32,
                );
                group.draw_in_view(&mut pass, mesh, range);
            }
        }
        if let Some(debugger) = debugger {
            use crate::frame_debugger::{Event, Kind, Pass, Preview};
            let event = Event {
                instances: self.drawn as u32,
                ..Event::new(Pass::Velocity, Kind::Pass, plan.size)
            };
            debugger.snapshot(device, encoder, event, &targets.output, Preview::Velocity);
        }
        Some(Output {
            view: &targets.output,
            set: true,
            advanced: plan.advanced,
        })
    }
}

/// What the pass draws with from the scene.
pub(super) struct Scene<'a> {
    pub groups: &'a [super::DrawGroup],
    pub builtins: &'a super::BuiltinMeshes,
    pub meshes: &'a std::collections::BTreeMap<String, super::GpuMesh>,
    pub default_skin: &'a wgpu::Buffer,
    pub instances: &'a wgpu::Buffer,
    pub instance_capacity: usize,
    pub skin_matrices: &'a wgpu::Buffer,
    pub shapes: &'a super::shape_gpu::Buffer,
    pub depth: &'a wgpu::TextureView,
    pub samples: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::{Quat, Vec3};

    const SIZE: [u32; 2] = [320, 180];
    const TICK: f32 = 1.0 / 60.0;

    fn projection() -> Mat4 {
        Mat4::perspective_rh(60_f32.to_radians(), 16.0 / 9.0, 0.1, 100.0)
    }

    fn frame(time: f32) -> Frame {
        Frame::new(time, ("camera", "scene"))
    }

    fn at(x: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, 0.0, -5.0))
    }

    /// Plan rows of `(object ID, x)`, one instance each, in order.
    fn rows(objects: &[(&str, f32)]) -> Arc<Rows> {
        let mut builder = RowsBuilder::new(objects.len());
        for (row, (id, x)) in objects.iter().enumerate() {
            let occurrence = builder.occurrence(id);
            builder.record(row, id, occurrence, at(*x), (0, 0));
        }
        let order: Vec<usize> = (0..objects.len()).collect();
        Arc::new(builder.finish(&order, &[], &[]))
    }

    fn groups(count: usize) -> impl Iterator<Item = DrawnGroup<'static>> {
        std::iter::once(DrawnGroup {
            mesh: None,
            blended: false,
            range: 0..count as u32,
        })
    }

    /// The instances one frame draws vectors for, and their previous x.
    fn moved(history: &mut History, time: f32, rows: Arc<Rows>) -> Option<Vec<(u32, f32)>> {
        let count = rows.instances.len();
        let step = history.advance(
            frame(time),
            projection(),
            projection(),
            SIZE,
            Arc::clone(&rows),
        )?;
        let (draws, records, _) = plan_draws(&rows, &step, groups(count), count, &[]);
        let indices = draws.into_iter().flat_map(|(_, range)| range);
        Some(
            indices
                .zip(records)
                .map(|(index, record)| (index, record.model[3][0]))
                .collect(),
        )
    }

    #[test]
    fn a_moved_row_draws_against_its_previous_step_and_redraws_the_same() {
        let mut history = History::default();
        assert_eq!(
            moved(&mut history, 1.0, rows(&[("bar", 0.0), ("wall", 0.0)])),
            None
        );
        // The next tick: the bar moved, the wall did not.
        let next = rows(&[("bar", 0.25), ("wall", 0.0)]);
        assert_eq!(
            moved(&mut history, 1.0 + TICK, Arc::clone(&next)),
            Some(vec![(0, 0.0)])
        );
        // Drawn again at the same tick: the same vectors.
        assert_eq!(moved(&mut history, 1.0 + TICK, next), Some(vec![(0, 0.0)]));
        // Still for a tick: nothing moved, no pass.
        assert_eq!(
            moved(
                &mut history,
                1.0 + 2.0 * TICK,
                rows(&[("bar", 0.25), ("wall", 0.0)])
            ),
            Some(vec![])
        );
    }

    #[test]
    fn each_cut_and_a_new_or_returning_row_has_no_previous_transform() {
        let started = || {
            let mut history = History::default();
            moved(&mut history, 1.0, rows(&[("bar", 0.0)]));
            history
        };
        let moved_bar = || rows(&[("bar", 1.0)]);
        // The same cuts that start motion blur and TAA again.
        for (name, time) in [
            ("time going backwards", 0.5),
            ("a step over 0.1 s", 1.2),
            ("time that is not a number", f32::NAN),
        ] {
            let mut history = started();
            assert_eq!(moved(&mut history, time, moved_bar()), None, "{name}");
        }
        let mut history = started();
        assert!(history
            .advance(
                Frame::new(1.0 + TICK, ("other camera", "scene")),
                projection(),
                projection(),
                SIZE,
                moved_bar(),
            )
            .is_none());
        let mut history = started();
        assert!(history
            .advance(
                frame(1.0 + TICK),
                projection(),
                projection(),
                [160, 90],
                moved_bar()
            )
            .is_none());
        // A spawned row has no key the previous step knew.
        let mut history = started();
        assert_eq!(
            moved(
                &mut history,
                1.0 + TICK,
                rows(&[("spawned", 3.0), ("bar", 1.0)])
            ),
            Some(vec![(1, 0.0)])
        );
        // A row disabled for a tick and enabled again: the tick it returns
        // has nothing to draw against.
        let mut history = started();
        moved(&mut history, 1.0 + TICK, rows(&[]));
        assert_eq!(
            moved(&mut history, 1.0 + 2.0 * TICK, rows(&[("bar", 2.0)])),
            Some(vec![])
        );
        assert_eq!(
            moved(&mut history, 1.0 + 3.0 * TICK, rows(&[("bar", 2.5)])),
            Some(vec![(0, 2.0)])
        );
    }

    #[test]
    fn a_move_longer_than_ten_metres_a_tick_is_a_jump() {
        let mut history = History::default();
        moved(&mut history, 1.0, rows(&[("near", 0.0), ("far", 0.0)]));
        // 9.9 m in a tick still moves; 10.1 m jumps.
        assert_eq!(
            moved(
                &mut history,
                1.0 + TICK,
                rows(&[("near", 9.9), ("far", 10.1)])
            ),
            Some(vec![(0, 0.0)])
        );
        // Over three ticks the reach is three times as long.
        assert_eq!(
            moved(
                &mut history,
                1.0 + 4.0 * TICK,
                rows(&[("near", 35.0), ("far", 41.0)])
            ),
            Some(vec![(0, 9.9)])
        );
        // A jumped bone is a jump too.
        let skinned = |bone: f32| {
            let mut builder = RowsBuilder::new(1);
            builder.occurrence("hero");
            builder.record(0, "hero", 0, Mat4::IDENTITY, (0, 2));
            Arc::new(builder.finish(&[0], &[Mat4::IDENTITY, at(bone)], &[]))
        };
        let mut history = History::default();
        moved(&mut history, 1.0, skinned(0.0));
        assert_eq!(
            moved(&mut history, 1.0 + TICK, skinned(0.5)).unwrap().len(),
            1
        );
        assert_eq!(
            moved(&mut history, 1.0 + 2.0 * TICK, skinned(12.0)),
            Some(vec![])
        );
    }

    #[test]
    fn two_draw_components_on_one_object_keep_their_own_keys() {
        // Two renderers on one object, then the first is turned off: the
        // second keeps its number only while the first still counts, so
        // hidden rows are counted too.
        let mut builder = RowsBuilder::new(3);
        let ids = ["crate", "crate", "lamp"];
        let numbers: Vec<u32> = ids.iter().map(|id| builder.occurrence(id)).collect();
        assert_eq!(numbers, [0, 1, 0]);
        let both = rows(&[("crate", 0.0), ("crate", 1.0)]);
        assert_eq!(both.keys()[0].object, both.keys()[1].object);
        assert_ne!(both.keys()[0], both.keys()[1]);
        let mut history = History::default();
        moved(&mut history, 1.0, Arc::clone(&both));
        // Each moves against its own previous transform.
        assert_eq!(
            moved(
                &mut history,
                1.0 + TICK,
                rows(&[("crate", 0.5), ("crate", 1.5)])
            ),
            Some(vec![(0, 0.0), (1, 1.0)])
        );
        // A key two rows share finds neither once rows move.
        let mut history = History::default();
        moved(
            &mut history,
            1.0,
            rows(&[("a", 0.0), ("b", 0.0), ("a", 0.0)]),
        );
        let shifted = moved(&mut history, 1.0 + TICK, rows(&[("b", 0.5), ("a", 0.5)]));
        assert_eq!(shifted, Some(vec![(0, 0.0)]), "only b finds its row");
        // A row found where it was a step ago is matched by position.
        assert_eq!(hash_id("crate"), hash_id("crate"));
        assert_ne!(hash_id("crate"), hash_id("lamp"));
    }

    #[test]
    fn skinned_rows_use_previous_bones_when_the_joint_count_matches() {
        let skinned = |model: Mat4, bones: &[Mat4]| {
            let mut builder = RowsBuilder::new(1);
            builder.occurrence("hero");
            builder.record(0, "hero", 0, model, (0, bones.len() as u32));
            Arc::new(builder.finish(&[0], bones, &[]))
        };
        let pose = |angle: f32| {
            [
                Mat4::IDENTITY,
                Mat4::from_rotation_translation(Quat::from_rotation_z(angle), Vec3::Y),
            ]
        };
        let step = |before: Arc<Rows>, after: Arc<Rows>| {
            let mut history = History::default();
            history.advance(frame(1.0), Mat4::IDENTITY, projection(), SIZE, before);
            let step = history
                .advance(
                    frame(1.0 + TICK),
                    Mat4::IDENTITY,
                    projection(),
                    SIZE,
                    Arc::clone(&after),
                )
                .unwrap();
            previous_of(&after, 0, step.previous, step.ticks, None)
        };
        // An arm turns under a still object: previous bones.
        assert_eq!(
            step(
                skinned(Mat4::IDENTITY, &pose(0.0)),
                skinned(Mat4::IDENTITY, &pose(0.3))
            ),
            Some(Previous::bones((0, 2)))
        );
        // Nothing changed: no vector.
        assert_eq!(
            step(
                skinned(Mat4::IDENTITY, &pose(0.3)),
                skinned(Mat4::IDENTITY, &pose(0.3))
            ),
            None
        );
        // Another joint count: the object's own motion, from now to then.
        let moved = step(
            skinned(at(0.0), &pose(0.0)[..1]),
            skinned(at(0.5), &pose(0.0)),
        )
        .unwrap();
        assert_eq!(moved.skin[2], 2);
        let back = Mat4::from_cols_array_2d(&moved.model);
        assert!(back.abs_diff_eq(Mat4::from_translation(Vec3::new(-0.5, 0.0, 0.0)), 1e-6));
    }

    #[test]
    fn instances_map_to_rows_and_occlusion_copies_to_their_sources() {
        let mut history = History::default();
        let first = rows(&[("a", 0.0), ("b", 0.0)]);
        history.advance(frame(1.0), projection(), projection(), SIZE, first);
        let next = rows(&[("a", 0.5), ("b", 0.5)]);
        let step = history
            .advance(
                frame(1.0 + TICK),
                projection(),
                projection(),
                SIZE,
                Arc::clone(&next),
            )
            .unwrap();
        // Occlusion drew instance 1 from a copy at 2.
        let drawn = [DrawnGroup {
            mesh: None,
            blended: false,
            range: 2..3,
        }];
        let (draws, records, _) = plan_draws(&next, &step, drawn.into_iter(), 2, &[1]);
        assert_eq!(draws, [(0, 2..3)]);
        assert_eq!(records, [Previous::rigid(at(0.0))]);
        // Blended groups draw no vectors.
        let blended = [DrawnGroup {
            mesh: None,
            blended: true,
            range: 0..2,
        }];
        assert!(plan_draws(&next, &step, blended.into_iter(), 2, &[])
            .0
            .is_empty());
    }
}

//! Lens flares in one view.
//!
//! The CPU puts each source in the picture ([`ViewFlares::new`]); the GPU
//! reads the scene depth at 32 points over it and keeps the share that is
//! not covered in a buffer the flare's shapes are then drawn with. Nothing
//! comes back to the CPU, so no frame waits for one.
//!
//! The share follows game time. A view keeps two buffers: what the last step
//! of game time ended with, and what this one gives. Each draw takes the
//! first and moves it toward its own reading, so a redraw of the same moment,
//! as while paused, gives the same picture. A cut, a long step or a flare the
//! last step did not have starts at the reading itself.
use super::material_gpu::{BindingKey, MaterialTextureInputs};
use super::post_motion::{continues, Frame};
use super::DrawScene;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3};
use rot_scene::lens_flare::{DrawFlare, FlareShape, FlareSource, LensFlare};
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

/// Game time in which a flare covers about two thirds of the way to a new
/// reading.
const FADE_SECONDS: f32 = 0.08;
/// Half the angle a Directional light's source takes, in radians: about twice
/// the real sun's, so its edge fades over a few steps.
const SUN_RADIUS: f32 = 0.01;
/// The share of the way from the middle of the view to its edge at which a
/// flare begins to fade.
const EDGE_START: f32 = 0.85;
/// A streak's thickness as a share of its length.
const STREAK_THICKNESS: f32 = 0.02;

/// `Source` in `flares.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(super) struct Source {
    center: [f32; 2],
    depth: f32,
    earlier: u32,
    radius: [f32; 2],
    pad: [f32; 2],
}

/// One shape's vertex stream in `flares.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(super) struct Element {
    center_half: [f32; 4],
    color_softness: [f32; 4],
    turn: [f32; 2],
    source: u32,
    shape: u32,
}

/// Elements that draw one picture, or none.
#[derive(Clone, Debug)]
struct Draw {
    range: Range<u32>,
    key: BindingKey,
    texture: Option<Arc<rot_assets::Texture>>,
}

/// The flares whose sources are in a view, ready for the GPU.
#[derive(Clone, Debug, Default)]
pub(super) struct ViewFlares {
    sources: Vec<Source>,
    /// Which flare each source is, for the fade.
    keys: Vec<u64>,
    elements: Vec<Element>,
    draws: Vec<Draw>,
    aspect: f32,
    /// This view's place in game time; None where flares do not fade.
    frame: Option<Frame>,
}

/// Where a source is in a view: its middle and half size in clip space, and
/// the depth of its near side.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placed {
    center: Vec2,
    radius: Vec2,
    depth: f32,
}

/// None for a source behind the camera or outside the view, and for a
/// Directional light in an orthographic view, where it has no one place.
fn place(source: FlareSource, radius: f32, view: Mat4, projection: Mat4) -> Option<Placed> {
    let scale = Vec2::new(projection.x_axis.x, projection.y_axis.y).abs();
    let placed = match source {
        FlareSource::Sun(toward) => {
            let clip = projection * view.transform_vector3(toward).extend(0.0);
            if clip.w <= 1.0e-6 {
                return None;
            }
            Placed {
                center: clip.truncate().truncate() / clip.w,
                radius: scale * SUN_RADIUS,
                // Only what the scene drew nothing over is as far as this.
                depth: 1.0,
            }
        }
        FlareSource::Place(position) => {
            let seen = view.transform_point3(position);
            let clip = projection * seen.extend(1.0);
            if clip.w <= 1.0e-6 || clip.z < 0.0 {
                return None;
            }
            // From the source's near side, so a bulb's own glass hides
            // nothing.
            let near = projection * (seen + Vec3::Z * radius).extend(1.0);
            let depth = if near.w <= 1.0e-6 || near.z <= 0.0 {
                0.0
            } else {
                (near.z / near.w).min(1.0)
            };
            Placed {
                center: clip.truncate().truncate() / clip.w,
                radius: scale * radius / clip.w,
                depth,
            }
        }
    };
    let finite = placed.center.is_finite() && placed.radius.is_finite() && placed.depth.is_finite();
    (finite && placed.center.abs().max_element() < 1.0).then_some(placed)
}

/// 1 over most of the view, down to 0 at its edge.
fn edge_fade(center: Vec2) -> f32 {
    let out = (center.abs().max_element() - EDGE_START) / (1.0 - EDGE_START);
    let out = out.clamp(0.0, 1.0);
    1.0 - out * out * (3.0 - 2.0 * out)
}

fn is_hdr(display: rot_scene::DisplayProfile) -> bool {
    matches!(display, rot_scene::DisplayProfile::SurfaceHdr { .. })
}

fn hash(id: &str) -> u64 {
    super::post_velocity::hash_id(id)
}

impl ViewFlares {
    /// What the flares of a frame draw through `view` and `projection`. None
    /// when no source is in it, so such a view does nothing for flares.
    /// `fades` where the view shows the game.
    pub fn new(
        draw: &DrawScene<'_>,
        textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
        (view, projection): (Mat4, Mat4),
        time: f32,
        fades: bool,
    ) -> Option<Arc<Self>> {
        if draw.flares.is_empty() || !is_hdr(draw.scene.display) {
            return None;
        }
        let aspect = projection.y_axis.y.abs() / projection.x_axis.x.abs();
        let mut flares = Self {
            aspect: if aspect.is_finite() { aspect } else { 1.0 },
            frame: fades.then(|| Frame::new(time, (draw.camera_key, draw.scene.id.as_str()))),
            ..Self::default()
        };
        // Pictures by their ID, and the plain shapes under none.
        let mut groups: BTreeMap<Option<&str>, Vec<Element>> = BTreeMap::new();
        for flare in draw.flares {
            if flares.sources.len() == LensFlare::MAX_IN_VIEW {
                break;
            }
            if draw.skips(&flare.owner_id) {
                continue;
            }
            let Some(placed) = place(flare.source, flare.flare.source_radius, view, projection)
            else {
                continue;
            };
            let source = flares.sources.len() as u32;
            flares.push_elements(flare, placed, source, textures, &mut groups);
            flares.keys.push(hash(&flare.component_id));
            flares.sources.push(Source {
                center: placed.center.to_array(),
                depth: placed.depth,
                earlier: NONE,
                radius: placed.radius.to_array(),
                pad: [0.0; 2],
            });
        }
        for (id, elements) in groups {
            let start = flares.elements.len() as u32;
            flares.elements.extend(elements);
            let texture = id.and_then(|id| textures.get(id)).cloned();
            let mut name = id.map(str::to_owned);
            super::qualify_asset_id(&mut name, texture.as_ref());
            flares.draws.push(Draw {
                range: start..flares.elements.len() as u32,
                key: BindingKey {
                    texture: name,
                    sampling: 3, // Linear filtering and clamp addressing.
                    ..Default::default()
                },
                texture,
            });
        }
        (!flares.draws.is_empty()).then(|| Arc::new(flares))
    }

    fn push_elements<'a>(
        &self,
        flare: &'a DrawFlare,
        placed: Placed,
        source: u32,
        textures: &BTreeMap<String, Arc<rot_assets::Texture>>,
        groups: &mut BTreeMap<Option<&'a str>, Vec<Element>>,
    ) {
        let look = &flare.flare;
        let level = look.intensity * edge_fade(placed.center);
        for element in &look.elements {
            // A Texture element without a Base Color picture shows nothing.
            let picture = match element.shape {
                FlareShape::Texture => {
                    let found = element.texture.as_deref().and_then(|id| {
                        let texture = textures.get(id)?;
                        (texture.role == rot_assets::TextureRole::BaseColor)
                            .then_some((id, texture))
                    });
                    match found {
                        Some(found) => Some(found),
                        None => continue,
                    }
                }
                _ => None,
            };
            let half = element.size * look.size;
            let height = match (element.shape, picture) {
                (FlareShape::Streak, _) => half * STREAK_THICKNESS,
                (_, Some((_, texture))) => {
                    half * texture.height as f32 / texture.width.max(1) as f32
                }
                _ => half,
            };
            let center = placed.center * (1.0 - element.position);
            let light = level * element.brightness;
            let channel = |at: usize| light * element.color[at] * look.color[at] * flare.light[at];
            let turn = Vec2::from_angle(element.angle.to_radians());
            groups
                .entry(picture.map(|(id, _)| id))
                .or_default()
                .push(Element {
                    center_half: [center.x, center.y, half, height],
                    color_softness: [channel(0), channel(1), channel(2), element.softness],
                    turn: turn.to_array(),
                    source,
                    shape: match element.shape {
                        FlareShape::Disc => 0,
                        FlareShape::Ring => 1,
                        FlareShape::Streak => 2,
                        FlareShape::Texture => 3,
                    },
                });
        }
    }

    pub fn material_inputs(
        &self,
    ) -> impl Iterator<Item = (&BindingKey, MaterialTextureInputs<'_>)> {
        self.draws
            .iter()
            .filter(|draw| draw.texture.is_some())
            .map(|draw| {
                let inputs = MaterialTextureInputs {
                    texture: draw.texture.as_ref(),
                    ..Default::default()
                };
                (&draw.key, inputs)
            })
    }
}

/// `earlier` of a source the last step did not have.
const NONE: u32 = u32::MAX;

/// Which flare each value of a view's two buffers belongs to.
#[derive(Default)]
struct Fades {
    shot: u64,
    time: f32,
    /// The flares of this step's buffer.
    now: Vec<u64>,
    /// The flares of the last step's, and its game time.
    before: Option<(f32, Vec<u64>)>,
    /// Which of the two buffers is this step's.
    current: usize,
}

impl Fades {
    /// Take in one draw of `keys`; returns how far it goes to its own reading.
    fn advance(&mut self, frame: Option<Frame>, keys: &[u64]) -> f32 {
        let Some(frame) = frame else {
            *self = Self::default();
            return 1.0;
        };
        if self.shot != frame.shot || !continues(frame.time - self.time) {
            self.before = None;
        } else if frame.time > self.time {
            self.before = Some((self.time, std::mem::take(&mut self.now)));
            self.current ^= 1;
        }
        self.shot = frame.shot;
        self.time = frame.time;
        self.now.clear();
        self.now.extend_from_slice(keys);
        self.before.as_ref().map_or(1.0, |(time, _)| {
            1.0 - (-(frame.time - time) / FADE_SECONDS).exp()
        })
    }

    fn earlier(&self, key: u64) -> u32 {
        self.before
            .as_ref()
            .and_then(|(_, keys)| keys.iter().position(|had| *had == key))
            .map_or(NONE, |slot| slot as u32)
    }
}

fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

/// The pipelines every view shares, made with the first flare drawn.
pub(super) struct FlareShared {
    /// For single-sample and multisampled depth.
    measure: [(wgpu::BindGroupLayout, wgpu::ComputePipeline); 2],
    draw_layout: wgpu::BindGroupLayout,
    shape: wgpu::RenderPipeline,
    picture: wgpu::RenderPipeline,
}

/// One view's buffers.
struct Buffers {
    measure: wgpu::Buffer,
    view: wgpu::Buffer,
    sources: wgpu::Buffer,
    visible: [wgpu::Buffer; 2],
    elements: wgpu::Buffer,
}

/// One view's flares. It holds no buffers until it draws one.
#[derive(Default)]
pub(super) struct Flares {
    fades: Fades,
    buffers: Option<Buffers>,
}

fn buffer_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BufferBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl FlareShared {
    pub fn new(device: &wgpu::Device, material: &wgpu::BindGroupLayout) -> Self {
        use wgpu::{BufferBindingType, ShaderStages};
        const READ: BufferBindingType = BufferBindingType::Storage { read_only: true };
        const WRITE: BufferBindingType = BufferBindingType::Storage { read_only: false };
        let shader = device.create_shader_module(wgpu::include_wgsl!("flares.wgsl"));
        let measure = [(4, false, "measure_single"), (5, true, "measure_many")].map(
            |(binding, multisampled, entry)| {
                let stage = ShaderStages::COMPUTE;
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("Lens flare visibility"),
                    entries: &[
                        buffer_entry(0, stage, BufferBindingType::Uniform),
                        buffer_entry(1, stage, READ),
                        buffer_entry(2, stage, READ),
                        buffer_entry(3, stage, WRITE),
                        wgpu::BindGroupLayoutEntry {
                            binding,
                            visibility: stage,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Depth,
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled,
                            },
                            count: None,
                        },
                    ],
                });
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("Lens flare visibility"),
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
                let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("Lens flare visibility"),
                    layout: Some(&pipeline_layout),
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    cache: None,
                });
                (layout, pipeline)
            },
        );
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Lens flare shapes"),
            entries: &[
                buffer_entry(0, ShaderStages::VERTEX, BufferBindingType::Uniform),
                buffer_entry(1, ShaderStages::VERTEX, READ),
            ],
        });
        let pipeline = |entry, pictures: Option<&wgpu::BindGroupLayout>| {
            let groups = [Some(&draw_layout), pictures];
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Lens flare shapes"),
                bind_group_layouts: &groups[..1 + usize::from(pictures.is_some())],
                immediate_size: 0,
            });
            let add = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Lens flare shapes"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: size_of::<Element>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x4, 1 => Float32x4, 2 => Float32x2, 3 => Uint32x2
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: super::HDR_COLOR,
                        blend: Some(wgpu::BlendState {
                            color: add,
                            alpha: add,
                        }),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            measure,
            shape: pipeline("fs_shape", None),
            picture: pipeline("fs_picture", Some(material)),
            draw_layout,
        }
    }
}

impl Buffers {
    /// Room for every flare a view can draw, so none is made again.
    fn new(device: &wgpu::Device) -> Self {
        use wgpu::BufferUsages as Usage;
        let make = |label, size: usize, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: usage | Usage::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let flares = LensFlare::MAX_IN_VIEW;
        let shown = || {
            make(
                "Lens flare visibility",
                flares * size_of::<f32>(),
                Usage::STORAGE,
            )
        };
        Self {
            measure: make("Lens flare fade", 16, Usage::UNIFORM),
            view: make("Lens flare view", 16, Usage::UNIFORM),
            sources: make(
                "Lens flare sources",
                flares * size_of::<Source>(),
                Usage::STORAGE,
            ),
            visible: [shown(), shown()],
            elements: make(
                "Lens flare elements",
                flares * LensFlare::MAX_ELEMENTS * size_of::<Element>(),
                Usage::VERTEX,
            ),
        }
    }
}

/// What drawing a view's flares reads and draws over.
pub(super) struct FlareInput<'a> {
    pub shared: &'a FlareShared,
    pub flares: &'a ViewFlares,
    pub materials: &'a super::material_gpu::MaterialGpu,
    pub samples: u32,
    pub depth: &'a wgpu::TextureView,
    pub color: &'a wgpu::TextureView,
}

impl Flares {
    /// Read how much of each source shows, then add the shapes to `color`.
    pub fn run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: FlareInput<'_>,
        timer: &mut crate::profiler::PassTimer<'_>,
    ) {
        use crate::profiler::GpuPass;
        let FlareInput {
            shared,
            flares,
            materials,
            samples,
            depth,
            color,
        } = input;
        let weight = self.fades.advance(flares.frame, &flares.keys);
        let buffers = self.buffers.get_or_insert_with(|| Buffers::new(device));
        let sources: Vec<Source> = flares
            .sources
            .iter()
            .zip(&flares.keys)
            .map(|(source, key)| Source {
                earlier: self.fades.earlier(*key),
                ..*source
            })
            .collect();
        queue.write_buffer(&buffers.sources, 0, bytemuck::cast_slice(&sources));
        queue.write_buffer(
            &buffers.measure,
            0,
            bytemuck::bytes_of(&[weight, 0.0, 0.0, 0.0]),
        );
        queue.write_buffer(
            &buffers.view,
            0,
            bytemuck::bytes_of(&[flares.aspect, 0.0, 0.0, 0.0]),
        );
        queue.write_buffer(&buffers.elements, 0, bytemuck::cast_slice(&flares.elements));
        let now = &buffers.visible[self.fades.current];
        let before = &buffers.visible[self.fades.current ^ 1];
        let many = usize::from(samples > 1);
        let (layout, pipeline) = &shared.measure[many];
        let measured = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Lens flare visibility"),
            layout,
            entries: &[
                entry(0, &buffers.measure),
                entry(1, &buffers.sources),
                entry(2, before),
                entry(3, now),
                wgpu::BindGroupEntry {
                    binding: 4 + many as u32,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
            ],
        });
        let shapes = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Lens flare shapes"),
            layout: &shared.draw_layout,
            entries: &[entry(0, &buffers.view), entry(1, now)],
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Lens flare visibility"),
                timestamp_writes: timer.compute(GpuPass::Flares),
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &measured, &[]);
            pass.dispatch_workgroups(sources.len() as u32, 1, 1);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Lens flares"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            timestamp_writes: timer.render(GpuPass::Flares),
            ..Default::default()
        });
        pass.set_bind_group(0, &shapes, &[]);
        pass.set_vertex_buffer(0, buffers.elements.slice(..));
        for draw in &flares.draws {
            if draw.texture.is_some() {
                pass.set_pipeline(&shared.picture);
                pass.set_bind_group(1, materials.bind(&draw.key), &[]);
            } else {
                pass.set_pipeline(&shared.shape);
            }
            pass.draw(0..6, draw.range.clone());
        }
    }
}

#[cfg(test)]
#[path = "flares_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "flares_probe.rs"]
mod probe;

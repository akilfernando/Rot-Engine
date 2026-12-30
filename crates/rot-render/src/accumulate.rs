//! A picture made of several samples, for a run that draws a Timeline to
//! files: each sample is a whole draw at its own moment and its own place
//! inside the pixel, and their average in linear light is what the display
//! transform sees. Nothing here is made for a view that draws one sample.
use crate::post_lens::{sampler_entry, texture_entry, uniform_entry};
use bytemuck::{Pod, Zeroable};
use glam::Vec2;

/// Wide enough that sixteen samples add up without a visible step.
const SUM_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// The most samples one picture takes.
pub const MAX_PICTURE_SAMPLES: u32 = 16;

/// Which of a picture's samples a draw is. The picture shows once the last
/// one is drawn; the draws before it show their own sample.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureSample {
    index: u32,
    count: u32,
}

impl PictureSample {
    /// Sample `index` of `count`; none for a picture of one sample, which
    /// draws as a game does.
    pub fn new(index: u32, count: u32) -> Option<Self> {
        (count > 1 && count <= MAX_PICTURE_SAMPLES && index < count)
            .then_some(Self { index, count })
    }

    /// Where inside the pixel this sample looks, in pixels: the points
    /// cover the pixel evenly and their middle is the pixel's own.
    pub(super) fn offset(self) -> Vec2 {
        let point = |index| crate::post_taa::jitter(index + 1);
        let middle = (0..self.count).map(point).sum::<Vec2>() / self.count as f32;
        point(self.index) - middle
    }

    pub(super) fn index(self) -> u32 {
        self.index
    }

    pub(super) fn is_last(self) -> bool {
        self.index + 1 == self.count
    }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SampleUniform {
    values: [f32; 4],
    texel: [f32; 4],
}

/// What one sample adds.
pub(super) struct Added<'a> {
    pub size: [u32; 2],
    pub scene: &'a wgpu::TextureView,
    pub bloom: &'a wgpu::TextureView,
    pub occlusion: &'a wgpu::TextureView,
    /// White, and the black that stands for the sum before the first sample.
    pub neutral: (&'a wgpu::TextureView, &'a wgpu::TextureView),
    pub bloom_intensity: f32,
    pub occluded: bool,
    pub hdr: bool,
}

/// One view's sum of samples.
pub(super) struct Accumulator {
    size: [u32; 2],
    layout: wgpu::BindGroupLayout,
    add: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    sampler: wgpu::Sampler,
    sums: [wgpu::TextureView; 2],
    picture: wgpu::TextureView,
}

impl Accumulator {
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("picture samples layout"),
            entries: &[
                uniform_entry(0, size_of::<SampleUniform>()),
                texture_entry(1, false),
                texture_entry(2, false),
                sampler_entry(3),
                texture_entry(4, true),
                texture_entry(5, true),
            ],
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("accumulate.wgsl"));
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("picture samples pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |label, format| {
            crate::post_gpu::create_fullscreen_pipeline(
                device,
                label,
                &shader,
                &pipeline_layout,
                "fs_add",
                format,
                false,
            )
        };
        let image = |label, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Self {
            size,
            add: pipeline("picture sample add", SUM_FORMAT),
            finish: pipeline("picture sample finish", crate::HDR_COLOR),
            layout,
            uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("picture sample uniform"),
                size: size_of::<SampleUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("picture sample sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            sums: [
                image("picture sum a", SUM_FORMAT),
                image("picture sum b", SUM_FORMAT),
            ],
            picture: image("picture average", crate::HDR_COLOR),
        }
    }

    /// Add a sample. After the last one, returns the finished average.
    pub fn add(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        sample: PictureSample,
        added: Added<'_>,
    ) -> Option<&wgpu::TextureView> {
        let flag = |on: bool| f32::from(u8::from(on));
        let uniform = SampleUniform {
            values: [
                1.0 / sample.count as f32,
                added.bloom_intensity,
                flag(added.occluded),
                flag(added.hdr),
            ],
            texel: [
                1.0 / added.size[0] as f32,
                1.0 / added.size[1] as f32,
                0.0,
                0.0,
            ],
        };
        queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let index = sample.index as usize;
        let before = if index == 0 {
            added.neutral.1
        } else {
            &self.sums[(index + 1) % 2]
        };
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("picture sample bind"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(added.scene),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(before),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(added.bloom),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(added.occlusion),
                },
            ],
        });
        let last = sample.is_last();
        let (pipeline, target) = if last {
            (&self.finish, &self.picture)
        } else {
            (&self.add, &self.sums[index % 2])
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("picture sample pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);
        last.then_some(&self.picture)
    }
}

/// Add this draw to its picture, and return the average after the last
/// sample. A draw that is a picture of its own frees what samples used.
pub(super) fn draw<'a>(
    view: &'a mut Option<Accumulator>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    picture: Option<PictureSample>,
    added: Added<'_>,
) -> Option<&'a wgpu::TextureView> {
    let Some(sample) = picture else {
        *view = None;
        return None;
    };
    if view.as_ref().is_some_and(|sums| sums.size != added.size) {
        *view = None;
    }
    let sums = view.get_or_insert_with(|| Accumulator::new(device, added.size));
    sums.add(device, queue, encoder, sample, added)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_samples_of_a_picture_stay_in_the_pixel_around_its_middle() {
        assert_eq!(PictureSample::new(0, 1), None, "one sample draws as a game");
        assert_eq!(PictureSample::new(4, 4), None);
        assert_eq!(PictureSample::new(0, 17), None);
        for count in [4, 8, 16] {
            let offsets: Vec<Vec2> = (0..count)
                .map(|index| PictureSample::new(index, count).unwrap().offset())
                .collect();
            let middle = offsets.iter().sum::<Vec2>() / count as f32;
            assert!(middle.length() < 1e-6, "{count}: {middle}");
            assert!(offsets
                .iter()
                .all(|offset| offset.abs().max_element() < 0.6));
            for (index, offset) in offsets.iter().enumerate() {
                assert!(offsets[..index].iter().all(|other| other != offset));
            }
        }
    }

    #[test]
    fn the_sample_shader_is_valid() {
        use wgpu::naga;
        let source = include_str!("accumulate.wgsl");
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .expect("the sample shader validates");
    }
}

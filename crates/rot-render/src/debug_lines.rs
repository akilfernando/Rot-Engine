//! Script debug shapes (`host.debug`): their line pieces are drawn into the
//! scene target after every scene draw, in the last scene pass, and their
//! labels are painted over the scene image with the Game UI's text before
//! the Game UI. A frame without shapes allocates and draws nothing here.
//!
//! Cost while shapes show: no pass or target; at most two draws (pieces
//! hidden behind geometry, then pieces on top), six vertices a piece, and
//! a 40-byte instance a piece uploaded when the shapes change. At the
//! 2,048-shape cap of spheres (72 pieces each) that is 147,456 pieces,
//! 884,736 vertices and 5.9 MB.
use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui;
use glam::{Mat4, Vec4};
use rot_scene::debug_draw::{DebugSegment, DebugShapes};

/// Bytes of one piece: two points and a linear colour.
pub(super) const PIECE_BYTES: u64 = 40;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Piece {
    from: [f32; 3],
    to: [f32; 3],
    color: [f32; 4],
}

/// The line width in output pixels: 2, or the output height over 540 when
/// that is more (4 at 2160 pixels), so lines stay readable on large screens.
pub(super) fn width_pixels(output_height: u32) -> f32 {
    (output_height as f32 / 540.0).round().max(2.0)
}

/// Half the width in target pixels at `render_scale`. A scaled-down target
/// keeps at least one pixel, which the composite then scales up.
fn half_width_target(output_height: u32, render_scale: f32) -> f32 {
    0.5 * (width_pixels(output_height) * render_scale).max(1.0)
}

/// The shapes a view draws pieces for: none when no shape has a piece.
pub(super) fn with_pieces(shapes: Option<&Arc<DebugShapes>>) -> Option<Arc<DebugShapes>> {
    shapes.filter(|shapes| shapes.segment_count() > 0).cloned()
}

fn linear(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

/// Shared pipelines, made on the first frame with shapes.
pub(super) struct DebugLinesShared {
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    /// By target format, sample count and whether depth hides a piece.
    pipelines: HashMap<(wgpu::TextureFormat, u32, bool), wgpu::RenderPipeline>,
}

impl DebugLinesShared {
    pub(super) fn new(device: &wgpu::Device, camera_layout: &wgpu::BindGroupLayout) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Debug lines"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Debug lines"),
            bind_group_layouts: &[Some(camera_layout), Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::include_wgsl!("debug_lines.wgsl"));
        Self {
            layout,
            pipeline_layout,
            shader,
            pipelines: HashMap::new(),
        }
    }

    fn ensure(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat, samples: u32) {
        for depth_test in [true, false] {
            let (layout, shader) = (&self.pipeline_layout, &self.shader);
            self.pipelines
                .entry((format, samples, depth_test))
                .or_insert_with(|| pipeline(device, layout, shader, format, samples, depth_test));
        }
    }
}

fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    format: wgpu::TextureFormat,
    samples: u32,
    depth_test: bool,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(if depth_test {
            "Debug lines behind geometry"
        } else {
            "Debug lines on top"
        }),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: PIECE_BYTES,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &wgpu::vertex_attr_array![
                    0 => Float32x3, 1 => Float32x3, 2 => Float32x4
                ],
            })],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: super::DEPTH,
            depth_write_enabled: Some(false),
            depth_compare: Some(if depth_test {
                wgpu::CompareFunction::LessEqual
            } else {
                wgpu::CompareFunction::Always
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

/// One view's pieces on the GPU.
pub(super) struct DebugLinesGpu {
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    pieces: Option<wgpu::Buffer>,
    capacity: u64,
    /// The shapes uploaded last, so an unchanged set is not sent again.
    uploaded: Option<Arc<DebugShapes>>,
    /// Pieces hidden behind geometry, then pieces on top.
    counts: [u32; 2],
    uniform_value: [f32; 4],
}

/// What a frame with shapes added, for the frame's metrics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    pub draws: usize,
    pub pieces: u32,
    pub uploaded_bytes: u64,
}

impl DebugLinesGpu {
    pub(super) fn new(device: &wgpu::Device, shared: &DebugLinesShared) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Debug lines size"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Debug lines size"),
            layout: &shared.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        Self {
            uniform,
            bind,
            pieces: None,
            capacity: 0,
            uploaded: None,
            counts: [0; 2],
            uniform_value: [0.0; 4],
        }
    }

    /// Upload `shapes` if they changed and the target size; returns the
    /// bytes sent.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        shared: &mut DebugLinesShared,
        shapes: &Arc<DebugShapes>,
        (format, samples): (wgpu::TextureFormat, u32),
        target_size: [u32; 2],
        output_height: u32,
        render_scale: f32,
    ) -> u64 {
        shared.ensure(device, format, samples);
        let value = [
            target_size[0] as f32,
            target_size[1] as f32,
            half_width_target(output_height, render_scale),
            0.0,
        ];
        let mut sent = 0;
        if value != self.uniform_value {
            queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&value));
            self.uniform_value = value;
            sent += 16;
        }
        if self
            .uploaded
            .as_ref()
            .is_some_and(|uploaded| Arc::ptr_eq(uploaded, shapes))
        {
            return sent;
        }
        let mut hidden = Vec::new();
        let mut on_top = Vec::new();
        for shape in &shapes.shapes {
            shape.segments(|segment: DebugSegment| {
                let [r, g, b, a] = segment.color;
                let piece = Piece {
                    from: segment.from,
                    to: segment.to,
                    color: [linear(r), linear(g), linear(b), a],
                };
                if segment.depth_test {
                    hidden.push(piece);
                } else {
                    on_top.push(piece);
                }
            });
        }
        self.counts = [hidden.len() as u32, on_top.len() as u32];
        hidden.append(&mut on_top);
        let bytes = hidden.len() as u64 * PIECE_BYTES;
        if bytes > self.capacity {
            self.capacity = bytes.next_power_of_two();
            self.pieces = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Debug line pieces"),
                size: self.capacity,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(buffer) = self.pieces.as_ref().filter(|_| bytes > 0) {
            queue.write_buffer(buffer, 0, bytemuck::cast_slice(&hidden));
        }
        self.uploaded = Some(Arc::clone(shapes));
        sent + bytes
    }

    /// Draw into the open last scene pass: pieces behind geometry first.
    pub(super) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        shared: &DebugLinesShared,
        camera_bind: &wgpu::BindGroup,
        (format, samples): (wgpu::TextureFormat, u32),
    ) -> Drawn {
        let Some(pieces) = &self.pieces else {
            return Drawn::default();
        };
        let mut drawn = Drawn::default();
        pass.set_bind_group(0, camera_bind, &[]);
        pass.set_bind_group(1, &self.bind, &[]);
        pass.set_vertex_buffer(0, pieces.slice(..));
        let [hidden, on_top] = self.counts;
        for (depth_test, range) in [(true, 0..hidden), (false, hidden..hidden + on_top)] {
            if range.is_empty() {
                continue;
            }
            pass.set_pipeline(&shared.pipelines[&(format, samples, depth_test)]);
            pass.draw(0..6, range.clone());
            drawn.draws += 1;
            drawn.pieces += range.len() as u32;
        }
        drawn
    }
}

/// Paint the labels at their projected points over the scene image, with
/// a dark outline so they read on any background. Labels behind the
/// camera or outside `rect` are skipped.
pub(super) fn paint_labels(
    painter: &egui::Painter,
    rect: egui::Rect,
    view_projection: Mat4,
    shapes: &DebugShapes,
) {
    let painter = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let font = egui::FontId::proportional(14.0);
    for (position, text, [r, g, b, a]) in shapes.texts() {
        let clip = view_projection * Vec4::new(position[0], position[1], position[2], 1.0);
        if clip.w <= 0.0 || clip.z < 0.0 {
            continue;
        }
        let ndc = clip.truncate() / clip.w;
        if ndc.x.abs() > 1.0 || ndc.y.abs() > 1.0 || ndc.z > 1.0 {
            continue;
        }
        let point = egui::pos2(
            rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(),
            rect.top() + (0.5 - ndc.y * 0.5) * rect.height(),
        );
        let color = egui::Color32::from_rgba_unmultiplied(
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
            (a * 255.0).round() as u8,
        );
        let galley = painter.layout_no_wrap(text.to_owned(), font.clone(), color);
        let origin = point - galley.size() * 0.5;
        let outline = egui::Color32::from_black_alpha((a * 200.0).round() as u8);
        for offset in [
            egui::vec2(-1.0, 0.0),
            egui::vec2(1.0, 0.0),
            egui::vec2(0.0, -1.0),
            egui::vec2(0.0, 1.0),
        ] {
            painter.galley_with_override_text_color(origin + offset, galley.clone(), outline);
        }
        painter.galley(origin, galley, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_two_pixels_and_grow_with_the_output() {
        assert_eq!(width_pixels(720), 2.0);
        assert_eq!(width_pixels(1080), 2.0);
        assert_eq!(width_pixels(1440), 3.0);
        assert_eq!(width_pixels(2160), 4.0);
        // At half render scale a 1080p line is one target pixel, scaled up
        // to two; never thinner than one target pixel.
        assert_eq!(half_width_target(1080, 0.5), 0.5);
        assert_eq!(half_width_target(1080, 0.25), 0.5);
        assert_eq!(half_width_target(2160, 0.5), 1.0);
    }
}

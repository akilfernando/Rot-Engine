use super::*;
use crate::frame_debugger::{Builder, Event, Kind, Pass, Preview, Trace};
use crate::terrain_draw::{draw_parts, Parts};

pub(super) struct Draw {
    pub group: usize,
    pub slot: usize,
    pub tile: Option<[u32; 4]>,
    pub range: std::ops::Range<u32>,
    pub parts: Parts,
}

impl ShadowGpu {
    pub(super) fn capture_shadow_pass(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        debugger: &mut Builder,
        geometry: &Geometry<'_>,
        output: (Pass, u32),
        recorded: Trace<Draw>,
    ) {
        let (kind, edge) = output;
        let size = [edge; 2];
        let scratch = if debugger.has_preview_space(kind) {
            debugger.shadow_scratch(device, size)
        } else {
            None
        };
        let clear = Event::new(kind, Kind::Clear, size);
        if let Some(view) = &scratch {
            drop(depth_pass(encoder, view, wgpu::LoadOp::Clear(1.0)));
            debugger.snapshot(device, encoder, clear, view, Preview::Depth);
        } else {
            debugger.event(clear);
        }
        debugger.omitted(recorded.omitted);
        for draw in recorded.ops {
            let group = &geometry.groups[draw.group];
            let mesh = geometry.mesh(group);
            let event =
                debugger.mesh_event(kind, size, group, draw.parts.indices(), draw.range.clone());
            if let Some(view) = scratch
                .as_ref()
                .filter(|_| debugger.has_preview_space(kind))
            {
                {
                    let mut pass = depth_pass(encoder, view, wgpu::LoadOp::Load);
                    self.bind_shadow_slot(&mut pass, geometry, draw.slot);
                    if let Some([x, y, w, h]) = draw.tile {
                        pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0., 1.);
                        pass.set_scissor_rect(x, y, w, h);
                    }
                    self.bind_shadow_mesh(&mut pass, geometry, group, mesh);
                    draw_parts(&mut pass, &draw.parts, draw.range);
                }
                debugger.snapshot(device, encoder, event, view, Preview::Depth);
            } else {
                debugger.event(event);
            }
        }
        debugger.pass_end(kind, size);
    }
}

fn depth_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<f32>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Frame Debugger shadow depth"),
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

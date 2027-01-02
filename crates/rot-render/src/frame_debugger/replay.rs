//! Incremental replay of the exact color and selection draw streams.

use super::*;
use crate::terrain_draw::Drawn;
use crate::{SceneCallback, ScenePipelines, SharedResources, Target, ViewResources};

#[derive(Clone, Copy)]
pub(crate) enum ColorOp {
    Mesh(usize),
    Sky,
    Grid,
    Particles(usize),
    WorldUi(usize),
}

pub(crate) struct SelectionOp {
    pub group: usize,
    pub range: std::ops::Range<u32>,
}

pub(crate) struct ColorReplay<'a> {
    pub device: &'a wgpu::Device,
    pub source: &'a Target,
    pub renderer: &'a SharedResources,
    pub view: &'a ViewResources,
    pub scene: &'a SceneCallback,
    pub pipelines: &'a ScenePipelines,
    pub grid: Option<&'a wgpu::RenderPipeline>,
}

pub(crate) struct ColorScratch {
    color: wgpu::TextureView,
    multisample: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
}

impl ColorReplay<'_> {
    pub fn record(
        &self,
        debugger: &mut Builder,
        encoder: &mut wgpu::CommandEncoder,
        events: &[ColorOp],
    ) -> Option<ColorScratch> {
        let target = self.source;
        let scene = self.scene;
        let r = self.renderer;
        let view = self.view;
        let scratch = (debugger.has_preview_space(Pass::Color)
            && debugger.reserve_scratch(crate::format_target_bytes(
                target.size,
                target.samples,
                target.format,
            )))
        .then(|| ColorScratch::new(self.device, target));
        if let Some(scratch) = &scratch {
            let mut attachment = target.color_attachment(scene.show_editor_grid, scene.background);
            attachment.view = scratch.multisample.as_ref().unwrap_or(&scratch.color);
            attachment.resolve_target = scratch.multisample.as_ref().map(|_| &scratch.color);
            attachment.ops.store = wgpu::StoreOp::Store;
            drop(color_depth_pass(
                encoder,
                attachment,
                &scratch.depth,
                wgpu::LoadOp::Clear(1.0),
            ));
            debugger.snapshot(
                self.device,
                encoder,
                Event::new(Pass::Color, Kind::Clear, target.size),
                &scratch.color,
                Preview::Color,
            );
        } else {
            debugger.event(Event::new(Pass::Color, Kind::Clear, target.size));
        }
        for op in events {
            let event = match *op {
                ColorOp::Mesh(index) => {
                    let group = &scene.groups[index];
                    let mesh = r.builtins.group_mesh(group, &r.meshes);
                    debugger.mesh_event(
                        Pass::Color,
                        target.size,
                        group,
                        group.parts_in_view(mesh).indices(),
                        group.visible_range.clone(),
                    )
                }
                ColorOp::Sky => Event {
                    vertices: 3,
                    instances: 1,
                    ..Event::new(Pass::Color, Kind::Sky, target.size)
                },
                ColorOp::Grid => Event {
                    vertices: crate::editor_grid::VERTICES,
                    instances: 1,
                    ..Event::new(Pass::Color, Kind::Grid, target.size)
                },
                ColorOp::Particles(index) => {
                    let draw = &scene.particles.as_ref().expect("recorded particles").draws[index];
                    Event {
                        vertices: 6,
                        // Billboards, and the six-vertex ribbon segments
                        // drawn before them for a system with trails.
                        instances: draw.instances() + draw.trail_segments(),
                        texture: draw
                            .material_inputs()
                            .0
                            .texture
                            .as_deref()
                            .map(crate::authored_asset_id)
                            .map(str::to_owned),
                        ..Event::new(Pass::Color, Kind::Particles, target.size)
                    }
                }
                ColorOp::WorldUi(index) => Event {
                    vertices: 6,
                    instances: 1,
                    owner: scene
                        .world_ui()
                        .map(|canvases| canvases.object(index).into()),
                    ..Event::new(Pass::Color, Kind::WorldUi, target.size)
                },
            };
            if let Some(scratch) = scratch
                .as_ref()
                .filter(|_| debugger.has_preview_space(Pass::Color))
            {
                {
                    let mut pass = color_depth_pass(
                        encoder,
                        scratch.load_color(),
                        &scratch.depth,
                        wgpu::LoadOp::Load,
                    );
                    match *op {
                        ColorOp::Mesh(index) => {
                            bind_scene(&mut pass, view);
                            let group = &scene.groups[index];
                            match view.lights_for(group) {
                                Some(lights) => {
                                    let range = group.visible_range.clone();
                                    lights.draw(&mut pass, r, group, range);
                                }
                                None => draw_mesh(&mut pass, r, self.pipelines, group),
                            }
                        }
                        ColorOp::Sky => view.ibl.render_sky(&mut pass, &view.lighting.bind),
                        ColorOp::Grid => draw_grid(
                            &mut pass,
                            self.grid.expect("recorded grid"),
                            &view.camera_bind,
                        ),
                        ColorOp::Particles(index) => {
                            let draw =
                                &scene.particles.as_ref().expect("recorded particles").draws[index];
                            view.particles
                                .as_ref()
                                .expect("recorded particle pipeline")
                                .draw(
                                    &mut pass,
                                    r.particle_pipelines.as_ref().expect("particle pipelines"),
                                    draw,
                                    &r.materials,
                                    &view.lighting.bind,
                                    (target.format, target.samples),
                                );
                        }
                        ColorOp::WorldUi(index) => {
                            view.world_ui.draw(
                                &mut pass,
                                r.world_ui.as_ref().expect("recorded canvas pipeline"),
                                index,
                                &view.lighting.bind,
                                (target.format, target.samples),
                            );
                        }
                    }
                }
                debugger.snapshot(self.device, encoder, event, &scratch.color, Preview::Color);
            } else {
                debugger.event(event);
            }
        }
        debugger.pass_end(Pass::Color, target.size);
        scratch
    }

    pub fn selection(
        &self,
        debugger: &mut Builder,
        encoder: &mut wgpu::CommandEncoder,
        scratch: Option<&ColorScratch>,
        pipelines: &crate::SelectionPipelines,
        draws: &[SelectionOp],
    ) {
        let target = self.source;
        let r = self.renderer;
        let view = self.view;
        let scene = self.scene;
        let mask = scratch
            .filter(|_| debugger.has_preview_space(Pass::Selection))
            .map(|_| {
                let color = scratch_color(self.device, target.size, crate::SELECTION_MASK, 1, true);
                let msaa = (target.samples > 1).then(|| {
                    scratch_color(
                        self.device,
                        target.size,
                        crate::SELECTION_MASK,
                        target.samples,
                        false,
                    )
                });
                (color, msaa)
            });
        let clear = Event::new(Pass::Selection, Kind::Clear, target.size);
        if let (Some(scratch), Some((color, msaa))) = (scratch, &mask) {
            drop(color_depth_pass(
                encoder,
                color_attachment(
                    color,
                    msaa.as_ref(),
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                ),
                &scratch.depth,
                wgpu::LoadOp::Load,
            ));
            debugger.snapshot(self.device, encoder, clear, color, Preview::Mask);
        } else {
            debugger.event(clear);
        }
        for draw in draws {
            let group = &scene.groups[draw.group];
            let mesh = r.builtins.group_mesh(group, &r.meshes);
            let event = debugger.mesh_event(
                Pass::Selection,
                target.size,
                group,
                group.parts_in_view(mesh).indices(),
                draw.range.clone(),
            );
            if let (Some(scratch), Some((color, msaa))) = (
                scratch.filter(|_| debugger.has_preview_space(Pass::Selection)),
                &mask,
            ) {
                {
                    let mut pass = color_depth_pass(
                        encoder,
                        color_attachment(color, msaa.as_ref(), wgpu::LoadOp::Load),
                        &scratch.depth,
                        wgpu::LoadOp::Load,
                    );
                    pass.set_bind_group(0, &view.camera_bind, &[]);
                    bind_selection(&mut pass, r, pipelines, group);
                    group.draw_in_view(&mut pass, mesh, draw.range.clone());
                }
                debugger.snapshot(self.device, encoder, event, color, Preview::Mask);
            } else {
                debugger.event(event);
            }
        }
        debugger.pass_end(Pass::Selection, target.size);
    }
}

/// The scene's groups, with the far depth for material functions that read
/// it. The replay draws into a depth it is writing, so it cannot read it.
pub(crate) fn bind_scene(pass: &mut wgpu::RenderPass<'_>, view: &ViewResources) {
    bind_scene_lit(pass, view, &view.lighting.bind);
}

/// The scene's groups with a lighting group of the caller's choice: the
/// one with the scene's depth in the blended pass of a split frame.
pub(crate) fn bind_scene_lit(
    pass: &mut wgpu::RenderPass<'_>,
    view: &ViewResources,
    lighting: &wgpu::BindGroup,
) {
    pass.set_bind_group(0, &view.camera_bind, &[]);
    pass.set_bind_group(2, lighting, &[]);
    pass.set_bind_group(3, view.shadows.bind(), &[]);
}

pub(crate) fn draw_mesh(
    pass: &mut wgpu::RenderPass<'_>,
    r: &SharedResources,
    pipelines: &ScenePipelines,
    group: &crate::DrawGroup,
) {
    draw_mesh_range(pass, r, pipelines, group, group.visible_range.clone());
}

pub(crate) fn draw_mesh_range(
    pass: &mut wgpu::RenderPass<'_>,
    r: &SharedResources,
    pipelines: &ScenePipelines,
    group: &crate::DrawGroup,
    range: std::ops::Range<u32>,
) -> Drawn {
    // A material with a surface function draws with its own variation of
    // the HDR bank; elsewhere, and when its source failed, as built in.
    let pipelines = r.lod_fades.for_group(group).unwrap_or_else(|| {
        group
            .binding
            .surface
            .as_deref()
            .and_then(|source| r.surface_pipelines(pipelines, source))
            .unwrap_or(pipelines)
    });
    draw_mesh_with(pass, r, pipelines, group, range)
}

/// A group's mesh and material with pipelines of the caller's choice.
pub(crate) fn draw_mesh_with(
    pass: &mut wgpu::RenderPass<'_>,
    r: &SharedResources,
    pipelines: &ScenePipelines,
    group: &crate::DrawGroup,
    range: std::ops::Range<u32>,
) -> Drawn {
    pass.set_bind_group(1, r.materials.bind(&group.binding), &[]);
    let mesh = r.builtins.group_mesh(group, &r.meshes);
    pass.set_pipeline(pipelines.for_mesh(mesh, group.double_sided, group.alpha_mode));
    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
    pass.set_vertex_buffer(1, mesh.uvs.as_ref().unwrap_or(&r.zero_uv).slice(..));
    pass.set_vertex_buffer(
        2,
        mesh.tangents
            .as_ref()
            .unwrap_or(&r.default_tangent)
            .slice(..),
    );
    pass.set_vertex_buffer(3, mesh.skin.as_ref().unwrap_or(&r.default_skin).slice(..));
    pass.set_index_buffer(
        group.index_buffer(mesh).slice(..),
        wgpu::IndexFormat::Uint32,
    );
    group.draw_in_view(pass, mesh, range)
}

pub(crate) fn draw_grid(
    pass: &mut wgpu::RenderPass<'_>,
    grid: &wgpu::RenderPipeline,
    camera: &wgpu::BindGroup,
) {
    pass.set_pipeline(grid);
    pass.set_bind_group(0, camera, &[]);
    pass.draw(0..crate::editor_grid::VERTICES, 0..1);
}

pub(crate) fn bind_selection<'a>(
    pass: &mut wgpu::RenderPass<'_>,
    r: &'a SharedResources,
    pipelines: &crate::SelectionPipelines,
    group: &crate::DrawGroup,
) -> &'a crate::GpuMesh {
    let mesh = r.builtins.group_mesh(group, &r.meshes);
    pass.set_pipeline(pipelines.for_sided(group.double_sided, mesh.skin.is_some()));
    pass.set_vertex_buffer(0, mesh.vertices.slice(..));
    pass.set_vertex_buffer(1, mesh.skin.as_ref().unwrap_or(&r.default_skin).slice(..));
    pass.set_index_buffer(
        group.index_buffer(mesh).slice(..),
        wgpu::IndexFormat::Uint32,
    );
    mesh
}

impl ColorScratch {
    fn new(device: &wgpu::Device, target: &Target) -> Self {
        Self {
            color: scratch_color(device, target.size, target.format, 1, true),
            multisample: (target.samples > 1)
                .then(|| scratch_color(device, target.size, target.format, target.samples, false)),
            depth: texture(
                device,
                target.size,
                crate::DEPTH,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
                target.samples,
            )
            .create_view(&Default::default()),
        }
    }

    fn load_color(&self) -> wgpu::RenderPassColorAttachment<'_> {
        color_attachment(&self.color, self.multisample.as_ref(), wgpu::LoadOp::Load)
    }
}

fn scratch_color(
    device: &wgpu::Device,
    size: [u32; 2],
    format: wgpu::TextureFormat,
    samples: u32,
    resolve: bool,
) -> wgpu::TextureView {
    let mut usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
    if resolve {
        usage |= wgpu::TextureUsages::TEXTURE_BINDING;
    }
    texture(device, size, format, usage, samples).create_view(&Default::default())
}

fn color_attachment<'a>(
    view: &'a wgpu::TextureView,
    msaa: Option<&'a wgpu::TextureView>,
    load: wgpu::LoadOp<wgpu::Color>,
) -> wgpu::RenderPassColorAttachment<'a> {
    wgpu::RenderPassColorAttachment {
        view: msaa.unwrap_or(view),
        resolve_target: msaa.map(|_| view),
        depth_slice: None,
        ops: wgpu::Operations {
            load,
            store: wgpu::StoreOp::Store,
        },
    }
}

fn color_depth_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    color: wgpu::RenderPassColorAttachment<'_>,
    depth: &wgpu::TextureView,
    load: wgpu::LoadOp<f32>,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Frame Debugger replay"),
        color_attachments: &[Some(color)],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}

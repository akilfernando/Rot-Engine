//! Drawing a terrain chunk by chunk: which of its triangles one view draws,
//! and the index buffer they are drawn from.
//!
//! Every terrain in view is a draw group of its own. Its triangles stand in
//! one index buffer, chunk after chunk, each at the step the camera chose, so
//! a pass draws a few ranges of it: the chunks in view, or for a shadow those
//! the light sees. Shadows use the camera's steps. Ground drawn at one step
//! and lit through the shadow of another would shade itself.
use std::{
    ops::Range,
    sync::{Arc, OnceLock},
};

use glam::Mat4;
use rot_assets::Mesh;

use crate::{
    frustum::{self, Frustum},
    terrain_chunks::CHUNK,
    terrain_detail::{terrain_detail, DetailView, TerrainDetail},
    DrawGroup, GpuMesh,
};

/// One terrain as one view draws it.
#[derive(Clone)]
pub(super) struct TerrainDraw {
    detail: Arc<TerrainDetail>,
    steps: Vec<usize>,
    /// Where each chunk's indices start, and after the last where they end.
    starts: Vec<u32>,
    /// The ranges of indices the camera sees.
    in_view: Vec<Range<u32>>,
    /// Set by [`IndexBuffers::prepare`] once the mesh itself is on the
    /// graphics card. Without it the whole mesh is drawn.
    indices: OnceLock<wgpu::Buffer>,
}

/// Whether a mesh starts as a terrain does. It keeps the many meshes that
/// are not one from being looked up.
fn may_be_terrain(mesh: &Mesh) -> bool {
    let (vertices, &[here, south, east, again, below, across, ..]) =
        (&mesh.vertices, mesh.indices.as_slice())
    else {
        return false;
    };
    vertices.len() > CHUNK * CHUNK
        && vertices[0].position[2] == vertices[1].position[2]
        && vertices[0].position[0] < vertices[1].position[0]
        && (east, again) == (here + 1, here + 1)
        && (below, across) == (south, south + 1)
}

impl TerrainDraw {
    /// How `view` draws `mesh` where it stands in `world`, if it is a terrain
    /// whose chunks are known by now. `seen` is false for one that only
    /// casts a shadow into the view.
    pub fn new(
        mesh: &Arc<Mesh>,
        world: Mat4,
        view: &DetailView,
        frustum: Option<&Frustum>,
        seen: bool,
    ) -> Option<Self> {
        if !may_be_terrain(mesh) {
            return None;
        }
        let detail = terrain_detail(mesh)?;
        let steps = detail.steps(world, view);
        let mut end = 0;
        let mut starts = vec![0];
        for chunk in 0..detail.chunks.len() {
            end += 3 * detail.chunks.triangle_count(chunk, &steps) as u32;
            starts.push(end);
        }
        let mut draw = Self {
            detail,
            steps,
            starts,
            in_view: Vec::new(),
            indices: OnceLock::new(),
        };
        if seen {
            draw.in_view = draw.ranges(world, frustum);
        }
        Some(draw)
    }

    /// The triangles the camera sees.
    pub fn triangles_in_view(&self) -> u64 {
        u64::from(count(&self.in_view)) / 3
    }

    /// The indices of the chunks inside `frustum`, neighbors joined.
    fn ranges(&self, world: Mat4, frustum: Option<&Frustum>) -> Vec<Range<u32>> {
        let mut ranges: Vec<Range<u32>> = Vec::new();
        for (chunk, &(center, extents)) in self.detail.boxes.iter().enumerate() {
            let range = self.starts[chunk]..self.starts[chunk + 1];
            if range.is_empty()
                || frustum.is_some_and(|frustum| {
                    let (center, extents) = frustum::world_aabb(world, center, extents);
                    !frustum.intersects_aabb(center, extents)
                })
            {
                continue;
            }
            match ranges.last_mut() {
                Some(last) if last.end == range.start => last.end = range.end,
                _ => ranges.push(range),
            }
        }
        ranges
    }

    fn write_indices(&self, indices: &mut Vec<u32>) {
        indices.clear();
        for chunk in 0..self.steps.len() {
            self.detail.chunks.triangles(chunk, &self.steps, indices);
        }
        debug_assert_eq!(indices.len() as u32, self.starts[self.steps.len()]);
    }

    /// Whether both draw the same triangles from the same index buffer.
    fn same_indices(&self, detail: &Arc<TerrainDetail>, steps: &[usize]) -> bool {
        Arc::ptr_eq(&self.detail, detail) && self.steps == steps
    }

    /// What decides how it looks, for a view that keeps its picture.
    pub fn look(&self) -> (&[usize], &[Range<u32>]) {
        (&self.steps, &self.in_view)
    }
}

fn count(ranges: &[Range<u32>]) -> u32 {
    ranges.iter().map(|range| range.end - range.start).sum()
}

/// What one group drew.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Drawn {
    pub calls: usize,
    /// Indices for each instance.
    pub indices: u32,
}

/// The parts of a group's index buffer a pass draws.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Parts {
    /// All of a mesh, by its number of indices.
    Whole(u32),
    /// Some chunks of a terrain.
    Chunks(Vec<Range<u32>>),
}

impl Parts {
    pub fn indices(&self) -> u32 {
        match self {
            Self::Whole(count) => *count,
            Self::Chunks(ranges) => count(ranges),
        }
    }
}

impl DrawGroup {
    /// Its terrain, once there are indices to draw it from.
    fn ready_terrain(&self) -> Option<(&TerrainDraw, &wgpu::Buffer)> {
        let terrain = self.terrain.as_ref()?;
        Some((terrain, terrain.indices.get()?))
    }

    /// The indices to bind for this group.
    pub(super) fn index_buffer<'a>(&'a self, mesh: &'a GpuMesh) -> &'a wgpu::Buffer {
        self.ready_terrain()
            .map_or(&mesh.indices, |(_, indices)| indices)
    }

    /// What the camera sees of it.
    pub(super) fn parts_in_view(&self, mesh: &GpuMesh) -> Parts {
        match self.ready_terrain() {
            Some((terrain, _)) => Parts::Chunks(terrain.in_view.clone()),
            None => Parts::Whole(mesh.count),
        }
    }

    /// What a light sees of it, also behind the camera.
    pub(super) fn parts_in_light(&self, mesh: &GpuMesh, frustum: Option<&Frustum>) -> Parts {
        let terrain = self.ready_terrain().map(|(terrain, _)| terrain);
        self.select_in_light(terrain, mesh.count, frustum)
    }

    /// The choice itself, which needs no graphics card: `terrain` is this
    /// group's once its indices are there, `count` all of the mesh.
    fn select_in_light(
        &self,
        terrain: Option<&TerrainDraw>,
        count: u32,
        frustum: Option<&Frustum>,
    ) -> Parts {
        match (terrain, self.instances.first()) {
            (Some(terrain), Some(instance)) => {
                Parts::Chunks(terrain.ranges(Mat4::from_cols_array_2d(&instance.model), frustum))
            }
            _ => Parts::Whole(count),
        }
    }

    /// Draw `instances` of what the camera sees; the caller has bound
    /// [`Self::index_buffer`].
    pub(super) fn draw_in_view(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        mesh: &GpuMesh,
        instances: Range<u32>,
    ) -> Drawn {
        match self.ready_terrain() {
            Some((terrain, _)) => draw_ranges(pass, &terrain.in_view, instances),
            None => draw_ranges(pass, std::slice::from_ref(&(0..mesh.count)), instances),
        }
    }
}

/// Draw `instances` of some parts of the bound index buffer.
pub(super) fn draw_parts(
    pass: &mut wgpu::RenderPass<'_>,
    parts: &Parts,
    instances: Range<u32>,
) -> Drawn {
    match parts {
        Parts::Whole(count) => draw_ranges(pass, std::slice::from_ref(&(0..*count)), instances),
        Parts::Chunks(ranges) => draw_ranges(pass, ranges, instances),
    }
}

fn draw_ranges(
    pass: &mut wgpu::RenderPass<'_>,
    ranges: &[Range<u32>],
    instances: Range<u32>,
) -> Drawn {
    for range in ranges {
        pass.draw_indexed(range.clone(), 0, instances.clone());
    }
    Drawn {
        calls: ranges.len(),
        indices: count(ranges),
    }
}

/// The index buffers of the terrains in one view. Each is written again only
/// when a chunk of its terrain changes step.
#[derive(Default)]
pub(super) struct IndexBuffers {
    kept: Vec<Kept>,
    scratch: Vec<u32>,
}

struct Kept {
    detail: Arc<TerrainDetail>,
    steps: Vec<usize>,
    buffer: wgpu::Buffer,
}

impl IndexBuffers {
    /// Give every terrain of `groups` its indices. `mesh_is_here` says
    /// whether the group's own mesh is on the graphics card; until it is, the
    /// group draws what stands in for it.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        groups: &[DrawGroup],
        mesh_is_here: impl Fn(&DrawGroup) -> bool,
    ) {
        let mut before = std::mem::take(&mut self.kept);
        let terrains = || {
            groups
                .iter()
                .filter(|group| mesh_is_here(group))
                .filter_map(|group| group.terrain.as_ref())
        };
        // Those that did not change first, so none loses its buffer to
        // another.
        for terrain in terrains() {
            if let Some(at) = before
                .iter()
                .position(|kept| terrain.same_indices(&kept.detail, &kept.steps))
            {
                let kept = before.swap_remove(at);
                let _ = terrain.indices.set(kept.buffer.clone());
                self.kept.push(kept);
            }
        }
        for terrain in terrains() {
            if terrain.indices.get().is_some() {
                continue;
            }
            terrain.write_indices(&mut self.scratch);
            let bytes: &[u8] = bytemuck::cast_slice(&self.scratch);
            let wanted = bytes.len() as u64;
            // A buffer this view no longer needs, unless it is far too large.
            let at = before
                .iter()
                .position(|kept| (wanted..=wanted * 4).contains(&kept.buffer.size()));
            let buffer = match at {
                Some(at) => before.swap_remove(at).buffer,
                None => device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Rot Engine terrain chunks"),
                    // Room for some chunks to come closer.
                    size: wanted + wanted / 2,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
            };
            queue.write_buffer(&buffer, 0, bytes);
            let _ = terrain.indices.set(buffer.clone());
            self.kept.push(Kept {
                detail: Arc::clone(&terrain.detail),
                steps: terrain.steps.clone(),
                buffer,
            });
        }
    }

    pub fn bytes(&self) -> u64 {
        self.kept.iter().map(|kept| kept.buffer.size()).sum()
    }
}

#[cfg(test)]
#[path = "terrain_draw_tests.rs"]
mod tests;

//! Scene-view collider wires. The player has no editor overlay.
use super::{collider_component, resolve_collider, ComponentWorkspace, Projector, WorldCollider};
use crate::behavior_worker::Frame;
use eframe::egui;
use glam::{DMat4, DQuat, DVec3};
use rot_assets::Mesh;
use rot_scene::{
    component_scene::{Component, ComponentScene, Geometry, ObjectHierarchy, RigidBodyType},
    ColliderShape, ResolvedShape, Transform,
};
use std::{
    collections::{HashMap, HashSet},
    f64::consts::{PI, TAU},
    sync::{Arc, Weak},
};

#[derive(Default)]
pub(super) struct Outlines {
    source: Option<Source>,
    // Object and component indices in this exact scene, plus inherited dynamic body state.
    slots: Vec<(usize, usize, bool)>,
    meshes: HashMap<(usize, bool), CachedMesh>,
    parents: Option<Vec<Option<usize>>>,
}

enum Source {
    Authored(u64),
    Play(Weak<ComponentScene>),
}

struct CachedMesh {
    // A weak reference reserves the address while the entry exists. Built-ins are static.
    asset: Option<Weak<Mesh>>,
    vertices: Vec<DVec3>,
    edges: Vec<[usize; 2]>,
    /// The ground between the borders of a terrain, painted lighter.
    inner: Vec<[usize; 2]>,
}

impl CachedMesh {
    fn alive(&self) -> bool {
        self.asset
            .as_ref()
            .is_none_or(|asset| asset.strong_count() > 0)
    }
}

impl Outlines {
    pub(super) fn invalidate(&mut self) {
        self.source = None;
    }

    fn prepare(
        &mut self,
        scene: &ComponentScene,
        revision: u64,
        live: Option<&Arc<ComponentScene>>,
    ) {
        let current = match (&self.source, live) {
            (Some(Source::Authored(previous)), None) => *previous == revision,
            (Some(Source::Play(previous)), Some(live)) => previous.as_ptr() == Arc::as_ptr(live),
            _ => false,
        };
        if current {
            return;
        }
        self.source = Some(live.map_or(Source::Authored(revision), |s| {
            Source::Play(Arc::downgrade(s))
        }));
        self.meshes.retain(|_, mesh| mesh.alive());
        self.slots.clear();
        self.parents = None;
        let mut indices = None;
        for (row, object) in scene.objects.iter().enumerate() {
            for (slot, component) in object.components.iter().enumerate() {
                let Component::Collider { shape, .. } = component.kind else {
                    continue;
                };
                let mut dynamic = false;
                if matches!(shape, ColliderShape::Mesh { convex: false }) {
                    let indices = indices.get_or_insert_with(|| {
                        scene
                            .objects
                            .iter()
                            .enumerate()
                            .map(|(row, o)| (o.id.as_str(), row))
                            .collect::<HashMap<_, _>>()
                    });
                    let mut owner = Some(object);
                    while let Some(o) = owner {
                        if let Some(body_type) = o.components.iter().find_map(|c| match c.kind {
                            Component::RigidBody { body_type, .. } if c.enabled => Some(body_type),
                            _ => None,
                        }) {
                            dynamic = body_type == RigidBodyType::Dynamic;
                            break;
                        }
                        owner = o
                            .parent
                            .as_deref()
                            .and_then(|p| indices.get(p))
                            .map(|&i| &scene.objects[i]);
                    }
                }
                self.slots.push((row, slot, dynamic));
            }
        }
    }
}

impl ComponentWorkspace {
    pub(in crate::scene_editor) fn transient_worlds(
        &self,
        worlds: &[DMat4],
    ) -> HashMap<usize, DMat4> {
        let mut previews = HashMap::new();
        self.transform_tool.preview_worlds(worlds, &mut previews);
        if let Some(scrub) = &self.inspector_scrub {
            previews.extend(scrub.preview_worlds());
        } else if let Some(animation) = self.current_animation_preview() {
            previews.extend(animation.preview_worlds());
        }
        previews
    }

    /// A selected Decal's box as a wire and an arrow along its projection,
    /// local -Y, from the top face's centre to the bottom's.
    pub(in crate::scene_editor::component_workspace) fn draw_decal_outlines(
        &self,
        ui: &egui::Ui,
        viewport: &rot_render::ViewportInteraction,
    ) {
        if self.selection.is_empty() {
            return;
        }
        let scene = self.shown_scene();
        let worlds = self.preview_world.as_slice();
        let mut previews = None;
        let mut camera = Projector::new(viewport);
        camera.rect = viewport.player_content.unwrap_or(viewport.rect);
        let painter = ui.painter().with_clip_rect(camera.rect);
        let palette = crate::editor_theme::colors(ui);
        for (row, object) in scene.objects.iter().enumerate() {
            if !self.selection.contains(&object.id) {
                continue;
            }
            let Some(decal) = object.components.iter().find_map(|c| match &c.kind {
                Component::Decal(decal) => Some(decal),
                _ => None,
            }) else {
                continue;
            };
            let previews = previews.get_or_insert_with(|| self.transient_worlds(worlds));
            let Some(world) = previews.get(&row).or_else(|| worlds.get(row)) else {
                continue;
            };
            let matrix = *world * decal.box_matrix();
            let point = |x: f64, y: f64, z: f64| matrix.transform_point3(DVec3::new(x, y, z));
            let stroke = egui::Stroke::new(1.75, palette.accent);
            let border = egui::Stroke::new(3.25, palette.background.gamma_multiply(0.7));
            let line = |a, b| {
                if let Some(segment) = projected_segment(camera, a, b) {
                    painter.line_segment(segment, border);
                    painter.line_segment(segment, stroke);
                }
            };
            let corner = |index: usize| {
                let side = |bit: usize| if index & bit == 0 { -0.5 } else { 0.5 };
                point(side(1), side(2), side(4))
            };
            for a in 0..8 {
                for axis in [1, 2, 4] {
                    if a & axis == 0 {
                        line(corner(a), corner(a | axis));
                    }
                }
            }
            let tip = point(0.0, -0.5, 0.0);
            line(point(0.0, 0.5, 0.0), tip);
            for (x, z) in [(0.15, 0.0), (-0.15, 0.0), (0.0, 0.15), (0.0, -0.15)] {
                line(point(x, -0.3, z), tip);
            }
        }
    }

    pub(in crate::scene_editor::component_workspace) fn draw_collider_outlines(
        &mut self,
        ui: &egui::Ui,
        viewport: &rot_render::ViewportInteraction,
        frame: Option<&Frame>,
    ) {
        if !self.view.navigation.show_colliders && self.selection.is_empty() {
            return;
        }
        let live = frame.and_then(|f| f.component_scene.as_ref());
        if frame.is_some() && live.is_none() {
            return;
        }
        let stamp = self.shown_stamp();
        let worlds = frame
            .and_then(|f| f.component_world_matrices.as_deref())
            .map_or(self.preview_world.as_slice(), Vec::as_slice);
        let poses = frame.and_then(|f| f.component_transforms.as_deref());
        let edit_mode = self.collider_tool.component.as_deref();
        let tool_paints = live.is_none() && ui.input(|input| input.focused);
        // Changed while the scene is read, and put back at the end.
        let mut outlines = std::mem::take(&mut self.collider_tool.outlines);
        let scene = live.map_or_else(|| self.shown_scene(), Arc::as_ref);
        outlines.prepare(scene, stamp, live);
        if outlines.slots.is_empty() {
            self.collider_tool.outlines = outlines;
            return;
        }
        let preview_worlds = if frame.is_none() {
            self.transient_worlds(worlds)
        } else {
            HashMap::new()
        };
        // The mesh outline would cover the ground that is being shaped.
        #[cfg(any(target_os = "linux", windows))]
        let shaping = self.terrain_being_shaped().map(str::to_owned);
        #[cfg(not(any(target_os = "linux", windows)))]
        let shaping: Option<String> = None;
        let mut camera = Projector::new(viewport);
        camera.rect = viewport.player_content.unwrap_or(viewport.rect);
        let painter = ui.painter().with_clip_rect(camera.rect);
        let palette = crate::editor_theme::colors(ui);
        for &(row, slot, dynamic) in &outlines.slots {
            let object = &scene.objects[row];
            let component = &object.components[slot];
            let selected = self.selection.contains(&object.id);
            if (!selected && !self.view.navigation.show_colliders)
                || (!self.view.navigation.show_colliders
                    && shaping.as_deref() == Some(object.id.as_str())
                    && matches!(
                        component.kind,
                        Component::Collider {
                            shape: ColliderShape::Mesh { .. },
                            ..
                        }
                    ))
                || (tool_paints
                    && edit_mode == Some(component.id.as_str())
                    && matches!(
                        component.kind,
                        Component::Collider {
                            shape: ColliderShape::Box { .. } | ColliderShape::Sphere { .. },
                            ..
                        }
                    ))
                || (self
                    .session
                    .scene()
                    .objects
                    .get(row)
                    .is_some_and(|o| o.id == object.id)
                    && self.view_flags.get(row).is_some_and(|f| f.hidden))
            {
                continue;
            }
            let preview_world = preview_worlds.get(&row);
            let Some(world) = preview_world.or_else(|| worlds.get(row)) else {
                continue;
            };
            let Some(collider) = collider_component(component) else {
                continue;
            };
            let root_pose = (preview_world.is_none() && object.parent.is_none())
                .then(|| poses.and_then(|p| p.get(row)).unwrap_or(&object.transform));
            let resolved = match resolve_collider(root_pose, *world, collider) {
                Ok(resolved) => resolved,
                Err(_) if object.parent.is_some() => {
                    // The solver composes rigid rotations separately from nonuniform ancestor scale.
                    // The legacy drag handles require an orthogonal basis; outlines do not.
                    if outlines.parents.is_none() {
                        outlines.parents = ObjectHierarchy::build(&scene.objects)
                            .ok()
                            .map(|h| h.parents);
                    }
                    let Some(parents) = &outlines.parents else {
                        continue;
                    };
                    let rotation = inherited_rotation(
                        scene,
                        parents,
                        poses.map(Vec::as_slice),
                        worlds,
                        &preview_worlds,
                        row,
                    );
                    let Ok(pose) = rot_behavior::world_collider_transform(
                        &object.transform,
                        *world,
                        rotation,
                        true,
                    ) else {
                        continue;
                    };
                    let Ok(resolved) = resolve_collider(Some(&pose), *world, collider) else {
                        continue;
                    };
                    resolved
                }
                Err(_) => continue,
            };
            let color = palette.success;
            let color = if selected {
                color
            } else {
                color.gamma_multiply(0.7)
            };
            let color = if component.enabled && object.enabled {
                color
            } else {
                color.gamma_multiply(0.45)
            };
            let stroke = egui::Stroke::new(if selected { 1.75 } else { 1.0 }, color);
            let border =
                egui::Stroke::new(stroke.width + 1.5, palette.background.gamma_multiply(0.7));
            let mut line = |a, b| {
                if let Some(segment) = projected_segment(camera, a, b) {
                    painter.line_segment(segment, border);
                    painter.line_segment(segment, stroke);
                }
            };
            match resolved {
                WorldCollider::Box(bounds) => {
                    let corners = bounds.corners().map(DVec3::from_array);
                    for a in 0..8 {
                        for axis in [1, 2, 4] {
                            if a & axis == 0 {
                                line(corners[a], corners[a | axis]);
                            }
                        }
                    }
                }
                WorldCollider::Sphere(sphere) => {
                    let ResolvedShape::Sphere { radius } = sphere.shape else {
                        unreachable!()
                    };
                    let center = DVec3::from_array(sphere.center);
                    for (a, b) in [
                        (DVec3::X, DVec3::Y),
                        (DVec3::Y, DVec3::Z),
                        (DVec3::Z, DVec3::X),
                    ] {
                        arc(center, a * radius, b * radius, TAU, &mut line);
                    }
                }
                WorldCollider::Capsule(capsule) => {
                    let ResolvedShape::Capsule {
                        radius,
                        half_height,
                    } = capsule.shape
                    else {
                        unreachable!()
                    };
                    let center = DVec3::from_array(capsule.center);
                    let rot = DQuat::from_array(capsule.rotation);
                    let (x, y, z) = (rot * DVec3::X, rot * DVec3::Y, rot * DVec3::Z);
                    let top = center + y * half_height;
                    let bottom = center - y * half_height;
                    for (c, up) in [(top, y), (bottom, -y)] {
                        arc(c, x * radius, z * radius, TAU, &mut line);
                        arc(c, x * radius, up * radius, PI, &mut line);
                        arc(c, z * radius, up * radius, PI, &mut line);
                    }
                    for dir in [x, -x, z, -z] {
                        line(top + dir * radius, bottom + dir * radius);
                    }
                }
                WorldCollider::Polygon(matrix, outline, depth) => {
                    let half = depth * 0.5;
                    let corner = |[x, y]: [f32; 2], z: f64| {
                        matrix.transform_point3(DVec3::new(f64::from(x), f64::from(y), z))
                    };
                    let points = outline.points();
                    for (index, &point) in points.iter().enumerate() {
                        let next = points[(index + 1) % points.len()];
                        for z in [-half, half] {
                            line(corner(point, z), corner(next, z));
                        }
                        line(corner(point, -half), corner(point, half));
                    }
                }
                WorldCollider::Mesh(matrix) => {
                    // A Path Mesh is solid as it is drawn, in place of the
                    // Geometry.
                    let made = rot_scene::path_mesh::of(&object.components).and_then(|(id, _)| {
                        let Some(frame) = frame else {
                            let made = self.shown_projection()?.path_mesh(row)?;
                            return Some(Arc::clone(&made.mesh));
                        };
                        let id = rot_scene::path_mesh::PathMesh::mesh_id(id);
                        let meshes = frame.draw_frame.as_ref()?.generated_meshes();
                        meshes.get(&id).cloned()
                    });
                    let geometry = object.components.iter().find_map(|c| match &c.kind {
                        Component::MeshRenderer { geometry, .. } => Some(geometry),
                        _ => None,
                    });
                    let (mesh, asset) = match (&made, geometry) {
                        (Some(made), _) => (made.as_ref(), Some(made)),
                        (None, None) => continue,
                        (None, Some(Geometry::Cube)) => (rot_scene::builtin_cube(), None),
                        (None, Some(Geometry::Primitive { shape })) => {
                            (rot_scene::builtin_mesh(*shape).as_ref(), None)
                        }
                        (None, Some(Geometry::Imported { asset })) => {
                            let Some(mesh) = self.meshes.get(asset) else {
                                continue;
                            };
                            (mesh.as_ref(), Some(mesh))
                        }
                    };
                    let convex =
                        dynamic || matches!(collider.shape, ColliderShape::Mesh { convex: true });
                    let key = (std::ptr::from_ref(mesh) as usize, convex);
                    if !outlines.meshes.contains_key(&key) {
                        // A road being changed, or ground under a brush, makes
                        // a mesh a frame.
                        outlines.meshes.retain(|_, mesh| mesh.alive());
                    }
                    let wire = outlines.meshes.entry(key).or_insert_with(|| {
                        // Only ground: a model laid out as a grid shows its
                        // own edges, with every hole.
                        if let Some(asset) = asset.filter(|one| one.terrain && !convex) {
                            if let Some(grid) = rot_scene::height_grid(asset) {
                                return ground_lines(asset, &grid);
                            }
                        }
                        let (vertices, faces) =
                            rot_behavior::mesh_collider_outline(mesh, DMat4::IDENTITY, convex)
                                .unwrap_or_default();
                        outline(&vertices, &faces, asset.map(Arc::downgrade))
                    });
                    for &[a, b] in &wire.edges {
                        line(
                            matrix.transform_point3(wire.vertices[a]),
                            matrix.transform_point3(wire.vertices[b]),
                        );
                    }
                    // Thin, so that the ground stays in sight.
                    let thin = egui::Stroke::new(1.0, color.gamma_multiply(0.5));
                    for &edge in &wire.inner {
                        let [a, b] = edge.map(|at| matrix.transform_point3(wire.vertices[at]));
                        if let Some(segment) = projected_segment(camera, a, b) {
                            painter.line_segment(segment, thin);
                        }
                    }
                }
            }
        }
        self.collider_tool.outlines = outlines;
    }
}

fn inherited_rotation(
    scene: &ComponentScene,
    parents: &[Option<usize>],
    poses: Option<&[Transform]>,
    worlds: &[DMat4],
    previews: &HashMap<usize, DMat4>,
    mut row: usize,
) -> DQuat {
    let mut rotation = DQuat::IDENTITY;
    loop {
        let parent = parents[row];
        let local = if let Some(world) = previews.get(&row) {
            let local = parent
                .map(|p| previews.get(&p).unwrap_or(&worlds[p]).inverse() * *world)
                .unwrap_or(*world);
            local.to_scale_rotation_translation().1
        } else {
            let pose = poses.map_or(&scene.objects[row].transform, |poses| &poses[row]);
            let [x, y, z] = pose.rotation.map(f64::from);
            DQuat::from_euler(glam::EulerRot::ZYX, z, y, x)
        };
        rotation = local * rotation;
        match parent {
            Some(p) => row = p,
            None => return rotation,
        }
    }
}

fn arc(center: DVec3, a: DVec3, b: DVec3, angle: f64, line: &mut impl FnMut(DVec3, DVec3)) {
    let segments = if angle == PI { 16 } else { 32 };
    let mut last = center + a;
    for i in 1..=segments {
        let (s, c) = (angle * f64::from(i) / f64::from(segments)).sin_cos();
        let next = center + c * a + s * b;
        line(last, next);
        last = next;
    }
}

// Clip before division so a large floor or a collider crossing the near plane keeps its outline.
pub(super) fn projected_segment(camera: Projector, a: DVec3, b: DVec3) -> Option<[egui::Pos2; 2]> {
    let a = camera.matrix * a.extend(1.);
    let b = camera.matrix * b.extend(1.);
    if !a.is_finite() || !b.is_finite() {
        return None;
    }
    let planes = |p: glam::DVec4| [p.w + p.x, p.w - p.x, p.w + p.y, p.w - p.y, p.z, p.w - p.z];
    let (mut start, mut end) = (0f64, 1f64);
    for (left, right) in planes(a).into_iter().zip(planes(b)) {
        if left < 0. && right < 0. {
            return None;
        }
        if left < 0. {
            start = start.max(left / (left - right));
        }
        if right < 0. {
            end = end.min(left / (left - right));
        }
    }
    if start > end {
        return None;
    }
    let screen = |t| {
        let p = a.lerp(b, t);
        (p.w > 0.).then(|| {
            egui::pos2(
                camera.rect.center().x + camera.rect.width() * 0.5 * (p.x / p.w) as f32,
                camera.rect.center().y - camera.rect.height() * 0.5 * (p.y / p.w) as f32,
            )
        })
    };
    Some([screen(start)?, screen(end)?])
}

/// The most edges a mesh's outline paints. Each costs the CPU two shapes in
/// every frame.
const MAX_EDGES: usize = 2_048;

/// The most gaps between a terrain's lines each way, and the most pieces along
/// one line.
const GROUND_LINES: usize = 16;
const GROUND_PIECES: usize = 64;

/// A mesh's edges, or those of a coarser copy when there are too many.
fn outline(points: &[[f64; 3]], faces: &[[u32; 3]], asset: Option<Weak<Mesh>>) -> CachedMesh {
    let mut wire = feature_edges(points, faces, asset.clone());
    if wire.edges.len() <= MAX_EDGES {
        return wire;
    }
    let (mut low, mut high) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
    for &point in points {
        low = low.min(point.into());
        high = high.max(point.into());
    }
    let size = (high - low).max_element();
    for cells in [32.0, 24.0, 16.0, 12.0, 8.0, 6.0] {
        // The first vertex in a cell of the lattice stands for all in it.
        let mut first = HashMap::new();
        let stands: Vec<u32> = (0..)
            .zip(points)
            .map(|(index, &point)| {
                let cell = ((DVec3::from(point) - low) / size * cells).round();
                *first.entry(cell.as_ivec3()).or_insert(index)
            })
            .collect();
        let mut seen = HashSet::new();
        let fewer: Vec<_> = faces
            .iter()
            .map(|face| face.map(|index| stands[index as usize]))
            .filter(|&[a, b, c]| {
                let mut same = [a, b, c];
                same.sort_unstable();
                a != b && b != c && c != a && seen.insert(same)
            })
            .collect();
        wire = feature_edges(points, &fewer, asset.clone());
        if wire.edges.len() <= MAX_EDGES {
            return wire;
        }
    }
    wire.edges.truncate(MAX_EDGES);
    wire
}

/// A terrain's border, and some lines over the ground between that follow its
/// heights. A piece that would pass a square with no ground on either side is
/// left out, so no line runs over a hole.
fn ground_lines(mesh: &Arc<Mesh>, grid: &rot_scene::HeightGrid) -> CachedMesh {
    let [columns, rows] = grid.samples();
    let holes = grid.holes();
    let solid = |column: usize, row: usize| {
        column + 1 < columns
            && row + 1 < rows
            && !holes
                .get(row * (columns - 1) + column)
                .is_some_and(|open| *open)
    };
    // Every nth sample, and always the last.
    let stops = |samples: usize, most: usize| {
        let last = samples - 1;
        let step = last.div_ceil(most);
        (0..last).step_by(step).chain([last]).collect::<Vec<_>>()
    };
    let mut wire = CachedMesh {
        asset: Some(Arc::downgrade(mesh)),
        vertices: Vec::new(),
        edges: Vec::new(),
        inner: Vec::new(),
    };
    for along_x in [true, false] {
        let (length, across) = if along_x {
            (columns, rows)
        } else {
            (rows, columns)
        };
        for line in stops(across, GROUND_LINES) {
            let border = line == 0 || line + 1 == across;
            for piece in stops(length, GROUND_PIECES).windows(2) {
                let ground = |side: usize, at: usize| {
                    if along_x {
                        solid(at, side)
                    } else {
                        solid(side, at)
                    }
                };
                if (piece[0]..piece[1])
                    .any(|at| !ground(line, at) && (line == 0 || !ground(line - 1, at)))
                {
                    continue;
                }
                let start = wire.vertices.len();
                for &at in piece {
                    let (column, row) = if along_x { (at, line) } else { (line, at) };
                    let position = mesh.vertices[row * columns + column].position;
                    wire.vertices.push(DVec3::from(position.map(f64::from)));
                }
                let edges = if border {
                    &mut wire.edges
                } else {
                    &mut wire.inner
                };
                edges.push([start, start + 1]);
            }
        }
    }
    wire
}

// Weld split renderer vertices for display. Keep boundaries and creases, and omit coplanar diagonals.
fn feature_edges(points: &[[f64; 3]], faces: &[[u32; 3]], asset: Option<Weak<Mesh>>) -> CachedMesh {
    let mut vertices = Vec::new();
    let mut unique = HashMap::new();
    let remap: Vec<_> = points
        .iter()
        .map(|&p| {
            *unique
                .entry(p.map(|v| if v == 0. { 0 } else { v.to_bits() }))
                .or_insert_with(|| {
                    vertices.push(DVec3::from(p));
                    vertices.len() - 1
                })
        })
        .collect();
    let mut adjacent = HashMap::new();
    for &face in faces {
        let [a, b, c] = face.map(|i| remap[i as usize]);
        let Some(normal) = (vertices[b] - vertices[a])
            .cross(vertices[c] - vertices[a])
            .try_normalize()
        else {
            continue;
        };
        for (i, j) in [(a, b), (b, c), (c, a)] {
            let entry = adjacent
                .entry([i.min(j), i.max(j)])
                .or_insert((normal, 0, false));
            entry.1 += 1;
            entry.2 |= normal.dot(entry.0).abs() < 1. - 1e-7;
        }
    }
    let edges = adjacent
        .into_iter()
        .filter_map(|(edge, (_, count, crease))| (count != 2 || crease).then_some(edge))
        .collect();
    CachedMesh {
        asset,
        vertices,
        edges,
        inner: Vec::new(),
    }
}

#[cfg(test)]
#[path = "collider_outline_bound_tests.rs"]
pub(super) mod bound_tests;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_rotated_child_under_nonuniform_scale_uses_the_solver_orientation() {
        let scene: ComponentScene = serde_json::from_value(serde_json::json!({
            "id": "sheared",
            "objects": [
                {"id":"base","name":"Base","enabled":true,"parent":null,"components":[],
                 "transform":{"translation":[0,0,0],"rotation":[0,0,0.25],"scale":[2,1,1]}},
                {"id":"child","name":"Child","enabled":true,"parent":"base","components":[],
                 "transform":{"translation":[0,0,0],"rotation":[0,0,0.5],"scale":[1,1,1]}}
            ]
        }))
        .unwrap();
        let hierarchy = ObjectHierarchy::build(&scene.objects).unwrap();
        let worlds = scene.world_matrices().unwrap();
        let rotation = inherited_rotation(
            &scene,
            &hierarchy.parents,
            None,
            &worlds,
            &HashMap::new(),
            1,
        );
        assert!(rotation.abs_diff_eq(DQuat::from_rotation_z(0.75), 1e-12));
        let collider = rot_scene::Collider {
            enabled: true,
            role: rot_scene::ColliderRole::Blocker,
            offset: [0.; 3],
            shape: ColliderShape::Box {
                half_extents: [0.5; 3],
            },
        };
        assert!(resolve_collider(None, worlds[1], collider).is_err());
        let pose = rot_behavior::world_collider_transform(
            &scene.objects[1].transform,
            worlds[1],
            rotation,
            true,
        )
        .unwrap();
        let WorldCollider::Box(bounds) =
            resolve_collider(Some(&pose), worlds[1], collider).unwrap()
        else {
            panic!("expected box");
        };
        assert!(bounds.rotation.abs_diff_eq(rotation, 1e-6));
    }

    #[test]
    fn a_near_plane_crossing_starts_at_the_visible_intersection() {
        let camera = Projector {
            matrix: DMat4::IDENTITY,
            inverse: DMat4::IDENTITY,
            rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(100., 100.)),
        };
        let segment =
            projected_segment(camera, DVec3::new(-1., 0., -0.5), DVec3::new(1., 0., 0.5)).unwrap();
        assert_eq!(segment, [egui::pos2(50., 50.), egui::pos2(100., 50.)]);
        assert!(
            projected_segment(camera, DVec3::new(0., 0., -2.), DVec3::new(1., 0., -1.)).is_none()
        );
    }

    #[test]
    fn split_vertices_on_a_flat_mesh_keep_the_boundary_and_drop_the_diagonal() {
        let points = [
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 0., 1.],
            [0., 0., 0.],
            [1., 0., 1.],
            [0., 0., 1.],
        ];
        let wire = feature_edges(&points, &[[0, 1, 2], [3, 4, 5]], None);
        assert_eq!(wire.vertices.len(), 4);
        assert_eq!(wire.edges.len(), 4);
        assert!(!wire.edges.contains(&[0, 2]));
    }
}

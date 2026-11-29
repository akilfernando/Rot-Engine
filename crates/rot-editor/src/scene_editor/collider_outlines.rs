//! Scene-view collider wires. The player has no editor overlay.
use super::{collider_component, resolve_collider, ComponentWorkspace, Projector, WorldCollider};
use crate::behavior_worker::Frame;
use eframe::egui;
use glam::{DMat4, DQuat, DVec3};
use rot_assets::Mesh;
use rot_scene::{
    component_scene::{Component, ComponentScene, Geometry, RigidBodyType},
    ColliderShape, ResolvedShape,
};
use std::{
    collections::HashMap,
    f64::consts::{PI, TAU},
    sync::{Arc, Weak},
};

#[derive(Default)]
pub(super) struct Outlines {
    source: Option<Source>,
    // Object and component indices in this exact scene, plus inherited dynamic body state.
    slots: Vec<(usize, usize, bool)>,
    meshes: HashMap<(usize, bool), CachedMesh>,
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
        self.meshes.retain(|_, mesh| {
            mesh.asset
                .as_ref()
                .is_none_or(|asset| asset.strong_count() > 0)
        });
        self.slots.clear();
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
    pub(in crate::scene_editor::component_workspace) fn draw_collider_outlines(
        &mut self,
        ui: &egui::Ui,
        viewport: &rot_render::ViewportInteraction,
        frame: Option<&Frame>,
    ) {
        if !self.navigation.show_colliders && self.selection.is_empty() {
            return;
        }
        let live = frame.and_then(|f| f.component_scene.as_ref());
        if frame.is_some() && live.is_none() {
            return;
        }
        let scene = live.map_or_else(|| self.session.scene(), Arc::as_ref);
        let worlds = frame
            .and_then(|f| f.component_world_matrices.as_deref())
            .map_or(self.preview_world.as_slice(), Vec::as_slice);
        let poses = frame.and_then(|f| f.component_transforms.as_deref());
        let animation_current = frame.is_none() && self.current_animation_preview().is_some();
        let edit_mode = self.collider_tool.component.as_deref();
        let tool_paints = live.is_none() && ui.input(|input| input.focused);
        let outlines = &mut self.collider_tool.outlines;
        outlines.prepare(scene, self.session.revision(), live);
        if outlines.slots.is_empty() {
            return;
        }
        let mut preview_worlds = HashMap::new();
        if frame.is_none() {
            self.transform_tool
                .preview_worlds(worlds, &mut preview_worlds);
            if let Some(scrub) = &self.inspector_scrub {
                preview_worlds.extend(scrub.preview_worlds());
            } else if let Some(animation) = self
                .animation_preview
                .as_ref()
                .filter(|_| animation_current)
            {
                preview_worlds.extend(animation.preview_worlds());
            }
        }
        let mut camera = Projector::new(viewport);
        camera.rect = viewport.player_content.unwrap_or(viewport.rect);
        let painter = ui.painter().with_clip_rect(camera.rect);
        let palette = crate::editor_theme::colors(ui);
        for &(row, slot, dynamic) in &outlines.slots {
            let object = &scene.objects[row];
            let component = &object.components[slot];
            let selected = self.selection.contains(&object.id);
            if (!selected && !self.navigation.show_colliders)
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
            let Ok(resolved) = resolve_collider(root_pose, *world, collider) else {
                continue;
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
                WorldCollider::Mesh(matrix) => {
                    let Some(geometry) = object.components.iter().find_map(|c| match &c.kind {
                        Component::MeshRenderer { geometry, .. } => Some(geometry),
                        _ => None,
                    }) else {
                        continue;
                    };
                    let (mesh, asset) = match geometry {
                        Geometry::Cube => (rot_scene::builtin_cube(), None),
                        Geometry::Primitive { shape } => {
                            (rot_scene::builtin_mesh(*shape).as_ref(), None)
                        }
                        Geometry::Imported { asset } => {
                            let Some(mesh) = self.meshes.get(asset) else {
                                continue;
                            };
                            (mesh.as_ref(), Some(mesh))
                        }
                    };
                    let convex =
                        dynamic || matches!(collider.shape, ColliderShape::Mesh { convex: true });
                    let wire = outlines
                        .meshes
                        .entry((std::ptr::from_ref(mesh) as usize, convex))
                        .or_insert_with(|| {
                            let (vertices, faces) =
                                rot_behavior::mesh_collider_outline(mesh, DMat4::IDENTITY, convex)
                                    .unwrap_or_default();
                            feature_edges(&vertices, &faces, asset.map(Arc::downgrade))
                        });
                    for &[a, b] in &wire.edges {
                        line(
                            matrix.transform_point3(wire.vertices[a]),
                            matrix.transform_point3(wire.vertices[b]),
                        );
                    }
                }
            }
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
fn projected_segment(camera: Projector, a: DVec3, b: DVec3) -> Option<[egui::Pos2; 2]> {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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

//! A pointer drag changes only a disposable draw snapshot until release.
use super::ComponentWorkspace;
use crate::{
    manipulation::{nearby_euler, paint_gizmo, Pivot, Tool},
    strings::Text,
};
use eframe::egui;
use glam::{DMat3, DMat4, DQuat, DVec3, EulerRot};
use rot_render::{component_preview::ComponentPreview, ViewportInteraction};
use rot_scene::Transform;
use std::collections::HashMap;
use transform_gizmo_egui::{
    math::{
        DMat4 as GizmoMatrix, DQuat as GizmoRotation, DVec3 as GizmoVector,
        Transform as GizmoTransform,
    },
    prelude::*,
};

pub(super) struct TransformTool {
    pub enabled: bool,
    pub tool: Tool,
    pub pivot: Pivot,
    pub local: bool,
    pub snap: bool,
    pub snap_distance: f32,
    pub snap_degrees: f32,
    pub snap_scale: f32,
    target: Option<Target>,
    target_dirty: bool,
    gesture: Option<Gesture>,
    pub(super) surface_armed: bool,
    surface_drag: Option<SurfaceDrag>,
    /// Tools → Snap Vertex to Vertex is armed.
    pub(super) vertex_armed: bool,
    vertex: vertex_snap::VertexState,
    gizmo: Gizmo,
    pointer_release: PointerRelease,
}

impl Default for TransformTool {
    fn default() -> Self {
        Self {
            enabled: false,
            tool: Tool::Translate,
            pivot: Pivot::Center,
            local: false,
            snap: false,
            snap_distance: 0.5,
            snap_degrees: 15.0,
            snap_scale: 0.1,
            target: None,
            target_dirty: true,
            gesture: None,
            surface_armed: false,
            surface_drag: None,
            vertex_armed: false,
            vertex: Default::default(),
            gizmo: Gizmo::default(),
            pointer_release: PointerRelease::Idle,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::scene_editor) enum PointerRelease {
    #[default]
    Idle,
    Pending,
    InFrame(u64),
}

impl PointerRelease {
    pub(in crate::scene_editor) fn suppress(
        &mut self,
        frame: u64,
        down: bool,
        pressed: bool,
        released: bool,
    ) -> bool {
        *self = match *self {
            Self::Pending if released || !down && !pressed => Self::InFrame(frame),
            Self::InFrame(release) if release != frame => Self::Idle,
            state => state,
        };
        *self != Self::Idle
    }
}

struct Target {
    proxy: GizmoTransform,
    roots: Vec<usize>,
    active: usize,
}

struct Gesture {
    revision: u64,
    cursor_start: egui::Pos2,
    proxy: GizmoTransform,
    start: GizmoTransform,
    settings: Settings,
    roots: Vec<TransformRoot>,
    preview: ComponentPreview,
}

pub(super) fn surface_primary_is_plain(input: &egui::InputState) -> bool {
    input.modifiers.is_none()
        && !input.pointer.button_down(egui::PointerButton::Secondary)
        && !input.pointer.button_down(egui::PointerButton::Middle)
        && !input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::PointerButton { button: egui::PointerButton::Primary, modifiers, .. }
                    if !modifiers.is_none()
            )
        })
}

struct SurfaceDrag {
    draw_rows: Vec<usize>,
    variable_support: bool,
    asset_revision: Option<u64>,
    sample: Option<(egui::Pos2, egui::Rect, rot_render::CameraMatrices)>,
    contact: bool,
}

struct TransformRoot {
    index: usize,
    parent_basis: DMat3,
    parent_inverse: DMat3,
    parent_world: Option<DMat4>,
    parent_rotation: Option<DQuat>,
    origin: DVec3,
    original: Transform,
    local: Transform,
    candidate: Transform,
    nodes: Vec<PreviewNode>,
    draw_rows: Vec<(usize, DVec3)>,
    object_translations: Vec<(usize, DVec3)>,
    lights: Vec<(String, DVec3)>,
}

#[derive(Clone, Copy)]
struct Settings {
    tool: Tool,
    pivot: Pivot,
    local: bool,
    snap: bool,
    distance: f32,
    angle: f32,
    scale: f32,
}

struct PreviewNode {
    object_index: usize,
    parent: Option<usize>,
    authored_local: DMat4,
    authored_rotation: [f32; 3],
    world: DMat4,
    draws: Vec<usize>,
    lights: Vec<(String, bool)>,
}

#[derive(Clone, Copy)]
enum Delta {
    Move(DVec3),
    Rotate { world: DQuat, view_axis: bool },
    Scale(DVec3),
}

impl TransformTool {
    fn settings(&self) -> Settings {
        Settings {
            tool: self.tool,
            pivot: self.pivot,
            local: self.local,
            snap: self.snap,
            distance: self.snap_distance,
            angle: self.snap_degrees.to_radians(),
            scale: self.snap_scale,
        }
    }

    pub fn active(&self) -> bool {
        self.gesture.is_some()
    }

    pub fn preview(&self) -> Option<&ComponentPreview> {
        self.gesture.as_ref().map(|gesture| &gesture.preview)
    }

    pub(super) fn handle_hovered(&self) -> bool {
        self.enabled && self.gizmo.is_focused()
    }

    pub(super) fn preview_worlds(&self, authored: &[DMat4], out: &mut HashMap<usize, DMat4>) {
        let Some(gesture) = &self.gesture else { return };
        for root in &gesture.roots {
            if gesture.settings.tool == Tool::Translate {
                let delta = root.parent_basis
                    * (DVec3::from(root.local.translation.map(f64::from))
                        - DVec3::from(root.original.translation.map(f64::from)));
                for &(row, position) in &root.object_translations {
                    let mut world = authored[row];
                    world.w_axis = (position + delta).extend(1.0);
                    out.insert(row, world);
                }
            } else {
                out.extend(
                    root.nodes
                        .iter()
                        .map(|node| (node.object_index, node.world)),
                );
            }
        }
    }

    pub fn invalidate_target(&mut self) {
        self.target = None;
        self.target_dirty = true;
    }

    /// Disarm Snap Selection to Surface and Snap Vertex to Vertex, ending
    /// a snap drag without changing the scene.
    pub(super) fn cancel_surface(&mut self) {
        let dragging = self.surface_drag.is_some() || self.vertex.drag.is_some();
        self.surface_armed = false;
        self.vertex_armed = false;
        self.vertex = Default::default();
        if dragging {
            self.cancel();
        }
    }

    pub(super) fn snap_armed(&self) -> bool {
        self.surface_armed || self.vertex_armed
    }

    pub fn cancel(&mut self) {
        self.surface_armed = false;
        self.surface_drag = None;
        // An idle armed vertex mode survives an unfocused frame or a scene
        // refresh; a vertex drag ends and disarms it.
        if self.vertex.drag.is_some() {
            self.vertex_armed = false;
            self.vertex = Default::default();
        }
        if self.gesture.take().is_some() {
            self.pointer_release = PointerRelease::Pending;
            self.gizmo = Gizmo::default();
        }
    }
}

pub(super) struct InspectorScrub {
    revision: u64,
    originals: Vec<(usize, Transform)>,
    last_applied: Vec<Transform>,
    roots: Vec<ScrubRoot>,
    preview: ComponentPreview,
}

struct ScrubRoot {
    parent_world: Option<DMat4>,
    parent_rotation: Option<DQuat>,
    nodes: Vec<ScrubNode>,
}

struct ScrubNode {
    object_index: usize,
    parent: Option<usize>,
    selected_slot: Option<usize>,
    authored_local: DMat4,
    authored_rotation: [f32; 3],
    world: DMat4,
    draws: Vec<usize>,
    lights: Vec<(String, bool)>,
}

impl InspectorScrub {
    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn originals(&self) -> &[(usize, Transform)] {
        &self.originals
    }

    pub(super) fn preview(&self) -> &ComponentPreview {
        &self.preview
    }

    pub(super) fn preview_worlds(&self) -> impl Iterator<Item = (usize, DMat4)> + '_ {
        self.roots.iter().flat_map(|root| {
            root.nodes
                .iter()
                .map(|node| (node.object_index, node.world))
        })
    }

    pub(super) fn stage(&mut self, candidates: &[Transform]) -> bool {
        if candidates.len() != self.originals.len() {
            return false;
        }
        if candidates == self.last_applied.as_slice() {
            return true;
        }
        if candidates
            .iter()
            .any(|candidate| candidate.validate().is_err())
        {
            return false;
        }
        for root in &mut self.roots {
            for index in 0..root.nodes.len() {
                let node = &root.nodes[index];
                let local = node
                    .selected_slot
                    .map_or(node.authored_local, |slot| candidates[slot].affine_matrix());
                let world = node.parent.map_or_else(
                    || root.parent_world.map_or(local, |parent| parent * local),
                    |parent| root.nodes[parent].world * local,
                );
                if !world.is_finite() {
                    return false;
                }
                root.nodes[index].world = world;
            }
        }
        let draws = self.roots.iter().flat_map(|root| {
            root.nodes
                .iter()
                .flat_map(|node| node.draws.iter().map(|&row| (row, node.world)))
        });
        let lights = self.roots.iter().flat_map(|root| {
            let nodes = &root.nodes;
            let parent_rotation = root.parent_rotation;
            nodes.iter().enumerate().flat_map(move |(index, node)| {
                node.lights.iter().map(move |(id, spot)| {
                    let rotation = spot.then(|| {
                        let mut local = DQuat::IDENTITY;
                        let mut current = index;
                        loop {
                            let current_node = &nodes[current];
                            let rot = current_node
                                .selected_slot
                                .map_or(current_node.authored_rotation, |slot| {
                                    candidates[slot].rotation
                                });
                            local = euler_rotation(rot) * local;
                            let Some(parent) = current_node.parent else {
                                break;
                            };
                            current = parent;
                        }
                        parent_rotation.expect("spot root orientation") * local
                    });
                    (id.as_str(), node.world, rotation)
                })
            })
        });
        if self.preview.set_sampled_rows(draws, lights).is_err() {
            return false;
        }
        if self.preview.tracks_world_transforms()
            && self
                .preview
                .update_object_worlds(self.roots.iter().flat_map(|root| {
                    root.nodes
                        .iter()
                        .map(|node| (node.object_index, node.world))
                }))
                .is_err()
        {
            return false;
        }
        self.last_applied.clone_from_slice(candidates);
        true
    }
}

impl ComponentWorkspace {
    pub(super) fn begin_inspector_scrub(
        &self,
        selected_indices: Vec<usize>,
    ) -> Option<InspectorScrub> {
        if selected_indices.is_empty() {
            return None;
        }
        let objects = &self.session.scene().objects;
        let preview = self.preview.as_ref().ok()?;
        let mut slot_by_object = HashMap::with_capacity(selected_indices.len());
        let mut originals = Vec::with_capacity(selected_indices.len());
        let mut last_applied = Vec::with_capacity(selected_indices.len());
        for index in selected_indices {
            if slot_by_object.contains_key(&index) {
                continue;
            }
            let transform = objects.get(index)?.transform.clone();
            let slot = originals.len();
            slot_by_object.insert(index, slot);
            last_applied.push(transform.clone());
            originals.push((index, transform));
        }

        let mut roots = Vec::new();
        let mut moved = HashMap::new();
        let mut positions = vec![0; objects.len()];
        let mut subtree: Option<(usize, usize)> = None;
        for &(index, depth) in &self.rows {
            if subtree.is_some_and(|(start, _)| depth <= start) {
                subtree = None;
            }
            if subtree.is_none() && slot_by_object.contains_key(&index) {
                let root_slot = roots.len();
                roots.push(ScrubRoot {
                    parent_world: self.parents[index].map(|parent| self.preview_world[parent]),
                    parent_rotation: None,
                    nodes: Vec::new(),
                });
                subtree = Some((depth, root_slot));
            }
            if let Some((_, root_slot)) = subtree {
                let owner = &objects[index];
                let world = self.preview_world[index];
                let lights: Vec<_> = owner
                    .components
                    .iter()
                    .filter_map(|component| {
                        preview
                            .scene()
                            .lighting
                            .light(&component.id)
                            .map(|light| (component.id.clone(), light.kind.is_turned()))
                    })
                    .collect();
                let root = &mut roots[root_slot];
                let position = root.nodes.len();
                let parent = if position == 0 {
                    None
                } else {
                    self.parents[index].map(|parent| positions[parent])
                };
                positions[index] = position;
                if root.parent_rotation.is_none() && lights.iter().any(|(_, spot)| *spot) {
                    let mut root_index = index;
                    while let Some(p) = self.parents[root_index] {
                        if moved.contains_key(objects[p].id.as_str()) {
                            root_index = p;
                        } else {
                            break;
                        }
                    }
                    root.parent_rotation =
                        Some(self.parents[root_index].map_or(DQuat::IDENTITY, |parent| {
                            self.session.scene().world_rotation(parent, &self.parents)
                        }));
                }
                moved.insert(owner.id.as_str(), (root_slot, position));
                root.nodes.push(ScrubNode {
                    object_index: index,
                    parent,
                    selected_slot: slot_by_object.get(&index).copied(),
                    authored_local: owner.transform.affine_matrix(),
                    authored_rotation: owner.transform.rotation,
                    world,
                    draws: Vec::new(),
                    lights,
                });
            }
        }
        for (row, object) in preview.scene().objects.iter().enumerate() {
            if let Some(&(root_slot, node)) = moved.get(object.id.as_str()) {
                roots[root_slot].nodes[node].draws.push(row);
            }
        }
        Some(InspectorScrub {
            revision: self.session.revision(),
            originals,
            last_applied,
            roots,
            preview: preview.clone(),
        })
    }
}

impl ComponentWorkspace {
    fn transform_target(&self) -> Result<Option<Target>, Text> {
        if self.selection.is_empty() {
            return Ok(None);
        }
        let objects = &self.session.scene().objects;
        let mut roots = Vec::new();
        let mut included_depth = None;
        for &(index, depth) in &self.rows {
            if included_depth.is_some_and(|start| depth <= start) {
                included_depth = None;
            }
            if included_depth.is_none() && self.selection.contains(&objects[index].id) {
                included_depth = Some(depth);
                if self.view_flags.get(index).is_some_and(|flags| flags.hidden) {
                    return Err(Text::ComponentTransformHidden);
                }
                // Lock excludes pointer picking. Hierarchy selection stays editable.
                roots.push(index);
            }
        }
        let Some(&first) = roots.first() else {
            return Ok(None);
        };
        let mut anchor = self
            .selection_anchor
            .as_deref()
            .and_then(|id| objects.iter().position(|object| object.id == id));
        let mut active = first;
        while let Some(index) = anchor {
            if roots.contains(&index) {
                active = index;
                break;
            }
            anchor = self.parents[index];
        }
        let mut orientation = rotation(&objects[active].transform);
        let mut ancestor = self.parents[active];
        while let Some(index) = ancestor {
            orientation = rotation(&objects[index].transform) * orientation;
            ancestor = self.parents[index];
        }
        let center = if self.transform_tool.pivot == Pivot::Center {
            roots
                .iter()
                .map(|&index| self.preview_world[index].w_axis.truncate())
                .sum::<DVec3>()
                / roots.len() as f64
        } else {
            self.preview_world[active].w_axis.truncate()
        };
        Ok(Some(Target {
            proxy: GizmoTransform {
                translation: GizmoVector::from_array(center.to_array()).into(),
                rotation: GizmoRotation::from_array(orientation.normalize().to_array()).into(),
                scale: GizmoVector::ONE.into(),
            },
            roots,
            active,
        }))
    }

    /// Play Values uses the displayed runtime poses. The gizmo remains a
    /// visual guide while Play transforms are edited through the Inspector.
    fn live_gizmo_proxy(
        &self,
        target: &Target,
        frame: &crate::behavior_worker::Frame,
    ) -> Option<GizmoTransform> {
        let live = frame.component_scene.as_ref()?;
        let worlds = frame.component_world_matrices.as_ref()?;
        let poses = frame.component_transforms.as_ref()?;
        let objects = &self.session.scene().objects;
        let is_same = |index: usize| {
            Some(&objects[index].id) == live.objects.get(index).map(|object| &object.id)
        };
        let position = |index| {
            if !is_same(index) {
                return None;
            }
            worlds
                .get(index)
                .map(|world: &DMat4| world.w_axis.truncate())
        };
        let center = if self.transform_tool.pivot == Pivot::Center {
            target.roots.iter().try_fold(DVec3::ZERO, |sum, &index| {
                position(index).map(|position| sum + position)
            })? / target.roots.len() as f64
        } else {
            position(target.active)?
        };
        let (mut orientation, mut ancestor) = (DQuat::IDENTITY, Some(target.active));
        while let Some(index) = ancestor {
            if !is_same(index) {
                return None;
            }
            orientation = rotation(poses.get(index)?) * orientation;
            ancestor = self.parents[index];
        }
        Some(GizmoTransform {
            translation: GizmoVector::from_array(center.to_array()).into(),
            rotation: GizmoRotation::from_array(orientation.normalize().to_array()).into(),
            ..target.proxy
        })
    }

    fn refresh_transform_target(&mut self) {
        if self.transform_tool.target_dirty && self.transform_tool.gesture.is_none() {
            self.transform_tool.target_dirty = false;
            match self.transform_target() {
                Ok(target) => {
                    self.transform_tool.target = target;
                    if self.error.as_deref() == Some(Text::ComponentTransformHidden.plain()) {
                        self.error = None;
                    }
                }
                Err(error) => self.error = Some(error.plain().into()),
            }
        }
    }

    fn begin_transform(&self, cursor_start: egui::Pos2) -> Option<Gesture> {
        let target = self.transform_tool.target.as_ref()?;
        let objects = &self.session.scene().objects;
        let preview = self.preview.as_ref().ok()?;
        let mut roots: Vec<_> = target
            .roots
            .iter()
            .map(|&index| {
                let parent_world = self.parents[index].map(|parent| self.preview_world[parent]);
                let parent_basis = parent_world.map_or(DMat3::IDENTITY, DMat3::from_mat4);
                let original = objects[index].transform.clone();
                TransformRoot {
                    index,
                    parent_basis,
                    parent_inverse: parent_basis.inverse(),
                    parent_world,
                    parent_rotation: None,
                    origin: self.preview_world[index].w_axis.truncate(),
                    local: original.clone(),
                    candidate: original.clone(),
                    original,
                    nodes: Vec::new(),
                    draw_rows: Vec::new(),
                    object_translations: Vec::new(),
                    lights: Vec::new(),
                }
            })
            .collect();
        if roots.iter().any(|root| !root.parent_inverse.is_finite()) {
            return None;
        }

        let selected: HashMap<_, _> = target
            .roots
            .iter()
            .copied()
            .enumerate()
            .map(|(root, index)| (index, root))
            .collect();
        let moving = self.transform_tool.tool == Tool::Translate;
        let mut moved = HashMap::new();
        let mut positions = vec![0; objects.len()];
        let mut subtree = None;
        for &(index, depth) in &self.rows {
            if subtree.is_some_and(|(start, _)| depth <= start) {
                subtree = None;
            }
            if let Some(&root) = selected.get(&index) {
                subtree = Some((depth, root));
            }
            if let Some((_, root)) = subtree {
                let owner = &objects[index];
                let world = self.preview_world[index];
                let lights = owner.components.iter().filter_map(|component| {
                    preview
                        .scene()
                        .lighting
                        .light(&component.id)
                        .map(|light| (component.id.clone(), light.kind.is_turned()))
                });
                let selected = &mut roots[root];
                let position = selected.nodes.len();
                moved.insert(owner.id.as_str(), (root, position, world.w_axis.truncate()));
                if moving {
                    selected
                        .object_translations
                        .push((index, world.w_axis.truncate()));
                    selected
                        .lights
                        .extend(lights.map(|(id, _)| (id, world.w_axis.truncate())));
                } else {
                    let parent = if index == selected.index {
                        None
                    } else {
                        self.parents[index].map(|parent| positions[parent])
                    };
                    positions[index] = position;
                    let lights: Vec<_> = lights.collect();
                    if selected.parent_rotation.is_none() && lights.iter().any(|(_, spot)| *spot) {
                        selected.parent_rotation = Some(
                            self.parents[selected.index].map_or(DQuat::IDENTITY, |parent| {
                                self.session.scene().world_rotation(parent, &self.parents)
                            }),
                        );
                    }
                    selected.nodes.push(PreviewNode {
                        object_index: index,
                        parent,
                        authored_local: owner.transform.affine_matrix(),
                        authored_rotation: owner.transform.rotation,
                        world,
                        draws: Vec::new(),
                        lights,
                    });
                }
            }
        }
        for (row, object) in preview.scene().objects.iter().enumerate() {
            if let Some(&(root, node, original)) = moved.get(object.id.as_str()) {
                if moving {
                    roots[root].draw_rows.push((row, original));
                } else {
                    roots[root].nodes[node].draws.push(row);
                }
            }
        }
        Some(Gesture {
            revision: self.session.revision(),
            cursor_start,
            proxy: target.proxy,
            start: target.proxy,
            settings: self.transform_tool.settings(),
            roots,
            preview: preview.clone(),
        })
    }

    /// Own one plain primary drag on the authored Scene after existing handles.
    pub(super) fn draw_surface_snap(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        blocked: bool,
    ) -> bool {
        if !self.transform_tool.surface_armed {
            return false;
        }
        let (focused, cursor, pressed, down, released, plain, escape) = ui.input(|input| {
            let button = egui::PointerButton::Primary;
            (
                input.focused
                    && !input
                        .events
                        .iter()
                        .any(|event| matches!(event, egui::Event::WindowFocused(false))),
                input.pointer.interact_pos(),
                input.pointer.button_pressed(button),
                input.pointer.button_down(button),
                input.pointer.button_released(button),
                surface_primary_is_plain(input),
                input.key_pressed(egui::Key::Escape),
            )
        });
        let owned = self.transform_tool.surface_drag.is_some();
        let cursor = cursor.filter(|point| {
            viewport.response.contains_pointer()
                && viewport.rect.intersect(ui.clip_rect()).contains(*point)
        });
        if blocked
            || !focused
            || escape
            || (owned && (cursor.is_none() || !plain || (!down && !released)))
        {
            self.transform_tool.cancel_surface();
            ui.ctx().request_repaint();
            return owned;
        }
        let Some(cursor) = cursor else { return false };
        let asset_revision = self.assets.as_ref().map(rot_assets::AssetStore::revision);
        if !owned {
            if !plain || !pressed || !down {
                return false;
            }
            let Some(gesture) = self.begin_transform(cursor) else {
                self.transform_tool.cancel_surface();
                return false;
            };
            let mut draw_rows = gesture
                .roots
                .iter()
                .flat_map(|root| root.draw_rows.iter().map(|&(row, _)| row))
                .collect::<Vec<_>>();
            draw_rows.sort_unstable();
            let variable_support = gesture.preview.has_variable_surface_support(&draw_rows);
            self.transform_tool.gesture = Some(gesture);
            self.transform_tool.surface_drag = Some(SurfaceDrag {
                asset_revision,
                draw_rows,
                variable_support,
                sample: None,
                contact: false,
            });
            ui.ctx().request_repaint();
            return true;
        }
        let gesture = self
            .transform_tool
            .gesture
            .as_mut()
            .expect("surface owns the transform");
        let drag = self
            .transform_tool
            .surface_drag
            .as_mut()
            .expect("active surface drag");
        if gesture.revision != self.session.revision() || drag.asset_revision != asset_revision {
            self.transform_tool.cancel_surface();
            ui.ctx().request_repaint();
            return true;
        }

        let matrices = (viewport.view, viewport.projection);
        let sample = (cursor, viewport.rect, matrices);
        if drag.sample != Some(sample)
            && (drag.sample.is_some() || cursor.distance(gesture.cursor_start) >= 3.0)
        {
            drag.sample = Some(sample);
            let original = self.preview.as_ref().expect("validated authored drag");
            let hit = original.surface_at(&self.meshes, matrices, viewport.rect, cursor, |row| {
                drag.draw_rows.binary_search(&row).is_ok()
            });
            let contact = if let Some(hit) = hit {
                gesture.stage_on_surface(original, &self.meshes, matrices, drag, hit.surface)
            } else {
                gesture.proxy = gesture.start;
                gesture.stage(Delta::Move(DVec3::ZERO)).then_some(false)
            };
            let Some(contact) = contact else {
                self.transform_tool.cancel_surface();
                self.error = Some(Text::ComponentMoveOutsideRange.plain().into());
                ui.ctx().request_repaint();
                return true;
            };
            drag.contact = contact;
            ui.ctx().request_repaint();
        }
        if released {
            let commit = drag.contact;
            let gesture = self
                .transform_tool
                .gesture
                .take()
                .expect("active surface transform");
            self.transform_tool.cancel_surface();
            self.transform_tool.pointer_release =
                PointerRelease::InFrame(ui.ctx().cumulative_frame_nr());
            if commit {
                self.commit_transform(gesture);
            }
            ui.ctx().request_repaint();
        }
        true
    }

    /// The handles in a Scene view the pointer is not in: they follow the
    /// object, also while it is dragged in another view, and take no press.
    pub(super) fn show_transform_handles(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        frame: Option<&crate::behavior_worker::Frame>,
    ) {
        if !self.transform_tool.enabled
            || self.preview.is_err()
            || self.transform_tool.surface_drag.is_some()
            || self.transform_tool.vertex.drag.is_some()
        {
            return;
        }
        self.refresh_transform_target();
        let tool = &self.transform_tool;
        let Some(target) = tool.target.as_ref() else {
            return;
        };
        let gesture = tool.gesture.as_ref();
        let proxy = match frame {
            Some(frame) => self.live_gizmo_proxy(target, frame),
            None => Some(gesture.map_or(target.proxy, |gesture| gesture.proxy)),
        };
        let Some(proxy) = proxy else {
            return;
        };
        let settings = gesture.map_or_else(|| tool.settings(), |gesture| gesture.settings);
        let mut gizmo = Gizmo::new(gizmo_config(ui, viewport, settings, settings.snap));
        let _ = gizmo.update(
            GizmoInteraction {
                cursor_pos: (f32::MIN, f32::MIN),
                hovered: false,
                drag_started: false,
                dragging: false,
            },
            &[proxy],
        );
        paint_gizmo(ui, viewport.rect, &gizmo);
    }

    pub(super) fn draw_transform_tool(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        blocked: bool,
        frame: Option<&crate::behavior_worker::Frame>,
    ) -> bool {
        if self.transform_tool.surface_drag.is_some() || self.transform_tool.vertex.drag.is_some() {
            return false;
        }
        let inactive = !self.transform_tool.enabled || self.preview.is_err();
        if inactive && self.transform_tool.pointer_release == PointerRelease::Idle {
            return false;
        }
        let (focused, cursor, pressed, down, released, escape, snap_modifier) = ui.input(|input| {
            (
                input.focused,
                input.pointer.hover_pos(),
                input.pointer.button_pressed(egui::PointerButton::Primary),
                input.pointer.button_down(egui::PointerButton::Primary),
                input.pointer.button_released(egui::PointerButton::Primary),
                input.key_pressed(egui::Key::Escape),
                input.modifiers.ctrl,
            )
        });
        let suppressed = self.transform_tool.pointer_release != PointerRelease::Idle
            && self.transform_tool.pointer_release.suppress(
                ui.ctx().cumulative_frame_nr(),
                down,
                pressed,
                released,
            );
        if inactive {
            return suppressed;
        }
        self.refresh_transform_target();
        let owned_before = self.transform_tool.active();
        if owned_before
            && (blocked
                || !focused
                || escape
                || cursor.is_none()
                || self
                    .transform_tool
                    .gesture
                    .as_ref()
                    .is_some_and(|gesture| gesture.revision != self.session.revision()))
        {
            self.transform_tool.cancel();
            ui.ctx().request_repaint();
            return true;
        }
        let Some(target) = self.transform_tool.target.as_ref() else {
            return owned_before || suppressed;
        };
        let proxy = if let Some(frame) = frame {
            let Some(proxy) = self.live_gizmo_proxy(target, frame) else {
                return suppressed;
            };
            proxy
        } else {
            self.transform_tool
                .gesture
                .as_ref()
                .map_or(target.proxy, |gesture| gesture.proxy)
        };
        let settings = self.transform_tool.gesture.as_ref().map_or_else(
            || self.transform_tool.settings(),
            |gesture| gesture.settings,
        );
        self.transform_tool.gizmo.update_config(gizmo_config(
            ui,
            viewport,
            settings,
            settings.snap || snap_modifier,
        ));
        let cursor = cursor.unwrap_or_default();
        let permitted = focused && !blocked && !escape && !suppressed;
        let hovered = permitted && viewport.response.hovered() && viewport.rect.contains(cursor);
        let update = self.transform_tool.gizmo.update(
            GizmoInteraction {
                hovered,
                drag_started: hovered && pressed,
                dragging: permitted && (down || pressed || owned_before),
                cursor_pos: (cursor.x, cursor.y),
            },
            &[proxy],
        );
        if hovered && pressed && self.transform_tool.gizmo.is_focused() && !owned_before {
            self.transform_tool.cancel_surface();
            self.transform_tool.gesture = self.begin_transform(cursor);
            if self.transform_tool.gesture.is_none() {
                self.transform_tool.gizmo = Gizmo::default();
                self.transform_tool.pointer_release = PointerRelease::Pending;
                self.error = Some(Text::ComponentMoveOutsideRange.plain().into());
                return true;
            }
        }
        if let (Some((result, transforms)), Some(gesture)) =
            (update, &mut self.transform_tool.gesture)
        {
            let delta = gesture.delta(result, transforms[0], cursor);
            if !gesture.stage(delta) {
                self.transform_tool.cancel();
                self.error = Some(
                    match delta {
                        Delta::Move(_) => Text::ComponentMoveOutsideRange,
                        Delta::Rotate { .. } => Text::ComponentRotateUnsupported,
                        Delta::Scale(factors) if factors.min_element() <= 0.0 => {
                            Text::ComponentScalePositive
                        }
                        Delta::Scale(_) => Text::ComponentScaleUnsupported,
                    }
                    .plain()
                    .into(),
                );
                ui.ctx().request_repaint();
                return true;
            }
            gesture.proxy = transforms[0];
        }

        paint_gizmo(ui, viewport.rect, &self.transform_tool.gizmo);
        if !down {
            if let Some(gesture) = self.transform_tool.gesture.take() {
                self.transform_tool.gizmo = Gizmo::default();
                self.transform_tool.pointer_release =
                    PointerRelease::InFrame(ui.ctx().cumulative_frame_nr());
                self.commit_transform(gesture);
                ui.ctx().request_repaint();
                return true;
            }
        }
        if self.transform_tool.active() {
            ui.ctx().request_repaint();
        }
        owned_before || self.transform_tool.active() || suppressed
    }

    fn commit_transform(&mut self, gesture: Gesture) {
        let mut edits: Vec<_> = gesture
            .roots
            .into_iter()
            .filter(|root| root.local != root.original)
            .map(|root| {
                let mut object = self.session.scene().objects[root.index].clone();
                object.transform = root.local;
                object
            })
            .collect();
        if edits.is_empty() || self.session.revision() != gesture.revision {
            return;
        }
        self.record_keys(&mut edits);
        match self.session.put_objects(gesture.revision, edits) {
            Ok(_) => {
                self.session
                    .label_edit(gesture.revision, Text::ComponentTransform.plain());
                self.finish_record(gesture.revision);
                self.error = None;
                self.refresh();
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }
}

fn gizmo_config(
    ui: &egui::Ui,
    viewport: &ViewportInteraction,
    settings: Settings,
    snapping: bool,
) -> GizmoConfig {
    let matrix = |matrix: [[f32; 4]; 4]| {
        GizmoMatrix::from_cols_array_2d(&matrix.map(|column| column.map(f64::from))).into()
    };
    GizmoConfig {
        view_matrix: matrix(viewport.view),
        projection_matrix: matrix(viewport.gizmo_projection),
        viewport: viewport.rect,
        pixels_per_point: ui.ctx().pixels_per_point(),
        modes: match settings.tool {
            Tool::Translate => GizmoMode::all_translate(),
            Tool::Rotate => GizmoMode::all_rotate(),
            Tool::Scale => GizmoMode::all_scale(),
        },
        orientation: if settings.local {
            GizmoOrientation::Local
        } else {
            GizmoOrientation::Global
        },
        snapping,
        snap_distance: settings.distance,
        snap_angle: settings.angle,
        snap_scale: settings.scale,
        signed_scale: true,
        ..Default::default()
    }
}

impl Gesture {
    fn delta(&self, result: GizmoResult, proxy: GizmoTransform, cursor: egui::Pos2) -> Delta {
        let reset = cursor == self.cursor_start;
        match result {
            GizmoResult::Translation { .. } => Delta::Move(if reset {
                DVec3::ZERO
            } else {
                position(proxy) - position(self.start)
            }),
            GizmoResult::Rotation {
                axis,
                total,
                is_view_axis,
                ..
            } => {
                let mut axis = DVec3::new(axis.x, axis.y, axis.z);
                if self.settings.local && !is_view_axis {
                    axis = basis(self.start) * axis;
                }
                let turns = (total / std::f64::consts::TAU).round();
                // Snap increments come from a f32 angle. A snapped revolution
                // can differ from an exact turn by that input precision.
                let full_turn = turns != 0.0
                    && (total - turns * std::f64::consts::TAU).abs()
                        <= 4.0 * f64::from(f32::EPSILON) * turns.abs();
                Delta::Rotate {
                    world: if reset || full_turn {
                        DQuat::IDENTITY
                    } else {
                        DQuat::from_axis_angle(axis.normalize(), -total)
                    },
                    view_axis: is_view_axis,
                }
            }
            GizmoResult::Scale { total } => Delta::Scale(if reset {
                DVec3::ONE
            } else {
                DVec3::new(total.x, total.y, total.z)
            }),
            GizmoResult::Arcball { total, .. } => Delta::Rotate {
                world: DQuat::from_xyzw(total.v.x, total.v.y, total.v.z, total.s),
                view_axis: true,
            },
        }
    }

    fn stage_on_surface(
        &mut self,
        original: &ComponentPreview,
        meshes: &rot_app::MeshMap,
        matrices: rot_render::CameraMatrices,
        drag: &SurfaceDrag,
        hit: rot_render::SurfacePoint,
    ) -> Option<bool> {
        let pivot = position(self.start);
        let point = DVec3::from_array(hit.position);
        let normal = DVec3::from_array(hit.normal);
        let support = |preview: &ComponentPreview, origin| {
            preview.surface_support(
                meshes,
                matrices,
                drag.draw_rows.iter().copied(),
                origin,
                normal,
            )
        };
        let mut delta = point - pivot - support(original, pivot) * normal;
        if !self.stage(Delta::Move(delta)) {
            return None;
        }
        if drag.variable_support {
            // The destination may cross an LOD threshold or change a joint
            // contribution. Refine contact against that staged geometry.
            let tolerance = 2e-6 * point.abs().max_element().max(1.0);
            let mut residual = support(&self.preview, point);
            for _ in 0..3 {
                if residual.abs() <= tolerance {
                    break;
                }
                delta -= residual * normal;
                if !self.stage(Delta::Move(delta)) {
                    return None;
                }
                residual = support(&self.preview, point);
            }
            if residual.abs() > tolerance {
                self.proxy = self.start;
                return self.stage(Delta::Move(DVec3::ZERO)).then_some(false);
            }
        }
        self.proxy = GizmoTransform {
            translation: GizmoVector::from_array((pivot + delta).to_array()).into(),
            ..self.start
        };
        Some(true)
    }

    fn stage(&mut self, delta: Delta) -> bool {
        let start = self.start;
        let mut settings = self.settings;
        if self.roots.len() == 1 {
            settings.pivot = Pivot::Individual;
        }
        // Solve every root before applying any preview updates. The caller
        // drops the transient snapshot if a candidate exceeds render precision.
        for root in &mut self.roots {
            let Some(candidate) = root.candidate(delta, settings, start) else {
                return false;
            };
            root.candidate = candidate;
        }
        self.roots
            .iter_mut()
            .all(|root| root.candidate == root.local || root.stage(&mut self.preview, delta))
    }
}

impl TransformRoot {
    fn candidate(
        &self,
        delta: Delta,
        settings: Settings,
        start: GizmoTransform,
    ) -> Option<Transform> {
        let mut candidate = self.original.clone();
        let local_pos = DVec3::from_array(candidate.translation.map(f64::from));
        let pivot = if settings.pivot == Pivot::Individual {
            self.origin
        } else {
            position(start)
        };
        let frame = if settings.local {
            basis(start)
        } else {
            DQuat::IDENTITY
        };
        let local_individual = settings.local && settings.pivot == Pivot::Individual;
        let linear = match delta {
            Delta::Move(displacement) => {
                candidate.translation = self.stored_translation(local_pos, displacement)?;
                return Some(candidate);
            }
            Delta::Rotate {
                world: delta,
                view_axis,
            } => {
                if !delta.is_finite() {
                    return None;
                }
                if delta.xyz().length_squared() <= 1e-24 {
                    return Some(candidate);
                }
                if local_individual && !view_axis {
                    let local = frame.conjugate() * delta * frame;
                    let next = (rotation(&candidate) * local).normalize();
                    candidate.rotation = authored_rotation(next, &candidate)?;
                    candidate.validate().ok()?;
                    return Some(candidate);
                }
                DMat3::from_quat(delta)
            }
            Delta::Scale(factors) => {
                if !factors.is_finite() || factors.min_element() <= 0.0 {
                    return None;
                }
                if (factors - DVec3::ONE).abs().max_element() <= 1e-12 {
                    return Some(candidate);
                }
                let uniform = factors.x == factors.y && factors.y == factors.z;
                if uniform || local_individual {
                    candidate.scale = (DVec3::from_array(candidate.scale.map(f64::from)) * factors)
                        .as_vec3()
                        .to_array();
                    if !local_individual {
                        let displacement = (self.origin - pivot) * (factors.x - 1.0);
                        candidate.translation = self.stored_translation(local_pos, displacement)?;
                    }
                    candidate.validate().ok()?;
                    return Some(candidate);
                }
                let frame = DMat3::from_quat(frame);
                frame * DMat3::from_diagonal(factors) * frame.transpose()
            }
        };

        // Equivalent to inverse(parent) · delta_about_pivot · start_world.
        // Solve the displacement separately to avoid subtracting large absolute
        // coordinates twice and preserve an unchanged local position exactly.
        let offset = self.origin - pivot;
        let displacement = linear * offset - offset;
        let original = DMat3::from_mat4(candidate.affine_matrix());
        let world_axes = linear * (self.parent_basis * original);
        let axes = self.parent_inverse * world_axes;
        let lengths = DVec3::new(
            axes.x_axis.length(),
            axes.y_axis.length(),
            axes.z_axis.length(),
        );
        if !lengths.is_finite() || lengths.min_element() <= 0.0 {
            return None;
        }
        let normalized = axes * DMat3::from_diagonal(lengths.recip());
        if normalized.determinant() <= 0.0
            || normalized.x_axis.dot(normalized.y_axis).abs() > 4e-6
            || normalized.x_axis.dot(normalized.z_axis).abs() > 4e-6
            || normalized.y_axis.dot(normalized.z_axis).abs() > 4e-6
        {
            return None;
        }

        candidate.translation = self.stored_translation(local_pos, displacement)?;
        candidate.rotation =
            authored_rotation(DQuat::from_mat3(&normalized).normalize(), &candidate)?;
        candidate.scale = lengths.as_vec3().to_array();
        candidate.validate().ok()?;
        let stored = candidate.affine_matrix();
        let stored_axes = DMat3::from_mat4(stored);
        if !close_basis(stored_axes, axes)
            || !close_basis(self.parent_basis * stored_axes, world_axes)
        {
            return None;
        }
        Some(candidate)
    }

    fn stored_translation(&self, local: DVec3, displacement: DVec3) -> Option<[f32; 3]> {
        let requested = local + self.parent_inverse * displacement;
        if !requested.is_finite() || requested.abs().max_element() > 10_000.0 {
            return None;
        }
        let stored = requested.as_vec3().as_dvec3();
        let world = self
            .parent_world
            .map_or(stored, |parent| parent.transform_point3(stored));
        if !close_vector(stored, requested) || !close_vector(world, self.origin + displacement) {
            return None;
        }
        Some(stored.as_vec3().to_array())
    }

    fn stage(&mut self, preview: &mut ComponentPreview, delta: Delta) -> bool {
        let candidate = &self.candidate;
        if matches!(delta, Delta::Move(_)) {
            let original = DVec3::from_array(self.original.translation.map(f64::from));
            let local = DVec3::from_array(candidate.translation.map(f64::from));
            let displacement = self.parent_basis * (local - original);
            if preview
                .set_translated_rows(&self.draw_rows, &self.lights, displacement)
                .is_err()
            {
                return false;
            }
            if preview.tracks_world_transforms()
                && preview
                    .translate_object_worlds(&self.object_translations, displacement)
                    .is_err()
            {
                return false;
            }
        } else {
            let local = candidate.affine_matrix();
            let world = self.parent_world.map_or(local, |parent| parent * local);
            for index in 0..self.nodes.len() {
                let node = &self.nodes[index];
                let world = node.parent.map_or(world, |parent| {
                    self.nodes[parent].world * node.authored_local
                });
                if !world.is_finite() {
                    return false;
                }
                self.nodes[index].world = world;
            }
            let draws = self
                .nodes
                .iter()
                .flat_map(|node| node.draws.iter().map(|&row| (row, node.world)));
            let nodes = &self.nodes;
            let parent_rotation = self.parent_rotation;
            let lights = nodes.iter().enumerate().flat_map(|(index, node)| {
                node.lights.iter().map(move |(id, spot)| {
                    let rotation = spot.then(|| {
                        let mut local = DQuat::IDENTITY;
                        let mut current = index;
                        while let Some(parent) = nodes[current].parent {
                            local = euler_rotation(nodes[current].authored_rotation) * local;
                            current = parent;
                        }
                        parent_rotation.expect("spot root orientation")
                            * rotation(candidate)
                            * local
                    });
                    (id.as_str(), node.world, rotation)
                })
            });
            if preview.set_transformed_rows(draws, lights).is_err() {
                return false;
            }
            if preview.tracks_world_transforms()
                && preview
                    .update_object_worlds(
                        self.nodes
                            .iter()
                            .map(|node| (node.object_index, node.world)),
                    )
                    .is_err()
            {
                return false;
            }
        }
        self.local.clone_from(candidate);
        true
    }
}

fn close_vector(stored: DVec3, requested: DVec3) -> bool {
    requested.is_finite()
        && (stored - requested)
            .abs()
            .cmple(requested.abs().max(DVec3::ONE) * 2e-6)
            .all()
}

fn close_basis(stored: DMat3, requested: DMat3) -> bool {
    close_vector(stored.x_axis, requested.x_axis)
        && close_vector(stored.y_axis, requested.y_axis)
        && close_vector(stored.z_axis, requested.z_axis)
}

fn position(proxy: GizmoTransform) -> DVec3 {
    DVec3::from_array(GizmoVector::from(proxy.translation).to_array())
}

fn basis(proxy: GizmoTransform) -> DQuat {
    DQuat::from_array(GizmoRotation::from(proxy.rotation).to_array())
}

fn rotation(transform: &Transform) -> DQuat {
    euler_rotation(transform.rotation)
}

pub(super) fn authored_rotation(next: DQuat, original: &Transform) -> Option<[f32; 3]> {
    let nearby = nearby_euler(
        GizmoRotation::from_array(next.to_array()),
        original.rotation,
    )
    .map(|value| value as f32);
    let same = |rotation| (euler_rotation(rotation) * next.conjugate()).xyz().length() <= 1e-6;
    if nearby.iter().all(|value| value.abs() <= 10_000.0) && same(nearby) {
        return Some(nearby);
    }
    let (z, y, x) = next.to_euler(EulerRot::ZYX);
    let canonical = [x as f32, y as f32, z as f32];
    same(canonical).then_some(canonical)
}

fn euler_rotation(rotation: [f32; 3]) -> DQuat {
    let [x, y, z] = rotation.map(f64::from);
    DQuat::from_euler(EulerRot::ZYX, z, y, x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::{ComponentScene, ComponentSession, ObjectNode};
    use rot_scene::{Scene, Session, Transform};

    fn surface_scene() -> ComponentScene {
        use rot_scene::{
            component_scene::{Component, ComponentInstance, Geometry},
            Primitive,
        };
        let mut scene =
            ComponentScene::from_legacy(&Session::new(Scene::empty("surface")).unwrap()).unwrap();
        let node =
            |id: &str, parent: Option<&str>, transform, geometry: Option<Geometry>| ObjectNode {
                id: id.into(),
                name: id.into(),
                parent: parent.map(str::to_owned),
                enabled: true,
                transform,
                components: geometry
                    .into_iter()
                    .map(|geometry| ComponentInstance {
                        id: format!("{id}-mesh"),
                        enabled: true,
                        kind: Component::MeshRenderer {
                            geometry,
                            tint: [1.; 4],
                            material: None,
                            lod_levels: Vec::new(),
                            cross_fade: false,
                            shapes: Default::default(),
                            cast_shadows: Default::default(),
                            is_static: false,
                        },
                    })
                    .collect(),
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
            };
        scene.objects = vec![
            node(
                "slope",
                None,
                Transform {
                    rotation: [std::f32::consts::FRAC_PI_2, 0.3, 0.0],
                    scale: [0.5, 1., 0.5],
                    ..Default::default()
                },
                Some(Geometry::Primitive {
                    shape: Primitive::Plane,
                }),
            ),
            node(
                "rotated",
                None,
                Transform {
                    translation: [-4., 1., 3.],
                    rotation: [0.25, 0.18, 0.4],
                    scale: [1.3, 0.7, 1.15],
                },
                None,
            ),
            node(
                "prop",
                Some("rotated"),
                Transform {
                    translation: [0.3, -0.5, 0.],
                    rotation: [0.55, -0.2, 0.15],
                    scale: [0.4, 0.6, 0.45],
                },
                Some(Geometry::Cube),
            ),
            node(
                "child",
                Some("prop"),
                Transform {
                    translation: [1.0, -0.75, -0.7],
                    ..Default::default()
                },
                Some(Geometry::Cube),
            ),
            node(
                "other",
                None,
                Transform {
                    translation: [-2., 0.5, 2.],
                    scale: [0.3, 0.5, 0.55],
                    ..Default::default()
                },
                Some(Geometry::Cube),
            ),
        ];
        scene
    }

    fn test_surface_view() -> (egui::Rect, rot_render::CameraMatrices) {
        use glam::{Mat4, Vec3};
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 800.));
        let view = Mat4::look_at_rh(Vec3::new(0., 0., 8.), Vec3::ZERO, Vec3::Y).to_cols_array_2d();
        let projection = Mat4::orthographic_rh(-4., 4., -4., 4., 0.01, 20.).to_cols_array_2d();
        (rect, (view, projection))
    }

    fn surface_frame(
        ctx: &egui::Context,
        editor: &mut ComponentWorkspace,
        events: Vec<egui::Event>,
        blocked: bool,
    ) -> bool {
        let (rect, (view, projection)) = test_surface_view();
        let mut owned = false;
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            },
            |ui| {
                let response = ui.interact(
                    rect,
                    egui::Id::unique("test-surface"),
                    egui::Sense::CLICK | egui::Sense::DRAG,
                );
                owned = editor.draw_surface_snap(
                    ui,
                    &ViewportInteraction {
                        receipt: Default::default(),
                        rect,
                        player_content: None,
                        response,
                        picked: None,
                        box_selection: None,
                        fit_attempted: false,
                        fit_error: None,
                        view,
                        projection,
                        gizmo_projection: projection,
                    },
                    blocked,
                );
            },
        )
        .drop_without_applying_deltas();
        owned
    }

    fn surface_editor(path: std::path::PathBuf, scene: ComponentScene) -> ComponentWorkspace {
        let mut editor = ComponentWorkspace::new(path, ComponentSession::new(scene).unwrap());
        editor.selection = ["prop", "child", "other"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        editor.rebuild_draft();
        editor.command(crate::workspace::Action::SnapSelectionToSurface);
        assert!(editor.transform_tool.surface_armed);
        editor.transform_tool.target = editor.transform_target().unwrap();
        editor
    }

    fn surface_button(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn surface_snap_leaves_modified_primary_gestures_available() {
        let dir = tempfile::tempdir().unwrap();
        let start = egui::pos2(390., 400.);
        for modifiers in [
            egui::Modifiers::CTRL,
            egui::Modifiers::SHIFT,
            egui::Modifiers::ALT,
        ] {
            let ctx = egui::Context::default();
            let mut editor = surface_editor(dir.path().join("surface.scene.json"), surface_scene());
            surface_frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerMoved(start)],
                false,
            );
            assert!(!surface_frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers,
                }],
                false
            ));
            assert!(editor.transform_tool.surface_armed);
            assert!(!editor.transform_tool.active());
        }
    }

    #[test]
    fn surface_snap_drag_stages_group_support_and_undoes_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let scene = surface_scene();
        let mut editor = surface_editor(dir.path().join("surface.scene.json"), scene.clone());
        let ctx = egui::Context::default();
        let start = egui::pos2(390., 400.);
        let target = egui::pos2(460., 410.);
        let (rect, matrices) = test_surface_view();
        let hit = editor
            .preview
            .as_ref()
            .unwrap()
            .surface_at(&editor.meshes, matrices, rect, target, |_| false)
            .unwrap();
        assert_eq!(hit.object_id, "slope");
        let selection = editor.selection.clone();
        assert!(!surface_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(start)],
            false
        ));
        assert_eq!(editor.session.revision(), 0);
        assert!(surface_frame(
            &ctx,
            &mut editor,
            vec![surface_button(start, true)],
            false
        ));
        assert!(surface_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(target)],
            false
        ));
        let preview = editor.transform_tool.preview().unwrap();
        let support = preview.surface_support(
            &editor.meshes,
            matrices,
            [1, 2, 3].into_iter(),
            DVec3::from_array(hit.surface.position),
            DVec3::from_array(hit.surface.normal),
        );
        assert!(support.abs() < 1e-6, "support error {support}");
        assert_eq!(editor.session.scene(), &scene);

        assert!(surface_frame(
            &ctx,
            &mut editor,
            vec![surface_button(target, false)],
            false
        ));
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(editor.selection, selection);
        assert!(!editor.transform_tool.surface_armed);
        let after = editor.session.scene();
        for (before, after) in scene.objects.iter().zip(&after.objects) {
            assert_eq!(before.transform.rotation, after.transform.rotation);
            assert_eq!(before.transform.scale, after.transform.scale);
        }
        assert_ne!(
            after.objects[2].transform.translation,
            scene.objects[2].transform.translation
        );
        assert_ne!(
            after.objects[4].transform.translation,
            scene.objects[4].transform.translation
        );
        assert_eq!(after.objects[3], scene.objects[3]);
        editor.command(crate::workspace::Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    #[ignore = "explicit release benchmark; samples CPU ray queries and active editor preview"]
    fn benchmark_surface_snap_5000() {
        use std::{hint::black_box, time::Instant};
        let dir = tempfile::tempdir().unwrap();
        let mut scene = surface_scene();
        scene.objects.extend(
            rot_render::benchmark::scene(5_000)
                .unwrap()
                .objects
                .into_iter()
                .take(4_995)
                .map(|mut object| {
                    object.transform.translation[1] = 4.2;
                    object
                }),
        );
        assert_eq!(scene.objects.len(), 5_000);
        let mut editor = surface_editor(dir.path().join("benchmark.scene.json"), scene);
        let ctx = egui::Context::default();
        let origin = egui::pos2(390., 400.);
        surface_frame(
            &ctx,
            &mut editor,
            vec![egui::Event::PointerMoved(origin)],
            false,
        );
        assert!(surface_frame(
            &ctx,
            &mut editor,
            vec![surface_button(origin, true)],
            false
        ));
        let (rect, matrices) = test_surface_view();
        let mut ordinary = Vec::with_capacity(120);
        let mut snapping = Vec::with_capacity(120);
        let cursor = |index| egui::pos2(450. + (index % 12) as f32, 410.);
        let mut count = 0;
        for index in 0..130 {
            let point = cursor(index);
            let start = Instant::now();
            let hit = black_box(editor.preview.as_ref().unwrap().pick_at(
                &editor.meshes,
                matrices,
                rect,
                point,
            ));
            let pick_time = start.elapsed().as_secs_f64() * 1_000.;
            let start = Instant::now();
            let owned = surface_frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerMoved(point)],
                false,
            );
            let snap_time = start.elapsed().as_secs_f64() * 1_000.;
            if index >= 10 {
                ordinary.push(pick_time);
                snapping.push(snap_time);
            }
            count += usize::from(
                owned
                    && hit.as_deref() == Some("slope")
                    && editor
                        .transform_tool
                        .surface_drag
                        .as_ref()
                        .is_some_and(|drag| drag.contact),
            );
        }
        assert_eq!(count, 130);
        assert_eq!(editor.session.revision(), 0);
        surface_frame(
            &ctx,
            &mut editor,
            vec![surface_button(cursor(129), false)],
            false,
        );
        assert_eq!(editor.session.revision(), 1);
        for (workload, samples) in [
            ("ordinary pick", &mut ordinary),
            ("surface query and staged preview", &mut snapping),
        ] {
            samples.sort_by(f64::total_cmp);
            println!(
                "5000 draw rows · {workload} · p50 {:.3} ms · p95 {:.3} ms · n={}",
                samples[60],
                samples[113],
                samples.len()
            );
        }
    }

    #[test]
    fn surface_snap_cancellation_and_release_miss_leave_authored_state_clean() {
        let dir = tempfile::tempdir().unwrap();
        let scene = surface_scene();
        let start = egui::pos2(390., 400.);
        let hit = egui::pos2(460., 410.);
        for failure in [
            "miss",
            "escape",
            "outside",
            "focus",
            "blocked",
            "stale_asset",
            "play",
        ] {
            let mut editor = surface_editor(dir.path().join("cancel.scene.json"), scene.clone());
            let selection = editor.selection.clone();
            let ctx = egui::Context::default();
            surface_frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerMoved(start)],
                false,
            );
            assert!(surface_frame(
                &ctx,
                &mut editor,
                vec![surface_button(start, true)],
                false
            ));
            assert!(surface_frame(
                &ctx,
                &mut editor,
                vec![egui::Event::PointerMoved(hit)],
                false
            ));
            assert!(editor.transform_tool.surface_drag.as_ref().unwrap().contact);
            let mut release = hit;
            match failure {
                "miss" => release = egui::pos2(765., 400.),
                "outside" => release = egui::pos2(900., 400.),
                "escape" => {
                    surface_frame(
                        &ctx,
                        &mut editor,
                        vec![egui::Event::Key {
                            key: egui::Key::Escape,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        }],
                        false,
                    );
                }
                "focus" => {
                    surface_frame(
                        &ctx,
                        &mut editor,
                        vec![egui::Event::WindowFocused(false)],
                        false,
                    );
                }
                "blocked" => {
                    surface_frame(&ctx, &mut editor, vec![], true);
                }
                "stale_asset" => {
                    editor
                        .transform_tool
                        .surface_drag
                        .as_mut()
                        .unwrap()
                        .asset_revision = Some(u64::MAX)
                }
                "play" => editor.transform_tool.cancel(),
                _ => unreachable!(),
            }
            surface_frame(
                &ctx,
                &mut editor,
                vec![
                    egui::Event::PointerMoved(release),
                    surface_button(release, false),
                ],
                false,
            );
            assert_eq!(editor.session.scene(), &scene, "{failure}");
            assert_eq!(editor.session.revision(), 0, "{failure}");
            assert_eq!(editor.selection, selection, "{failure}");
            assert!(editor.transform_tool.preview().is_none(), "{failure}");
            assert!(!editor.transform_tool.surface_armed, "{failure}");
        }
    }

    #[test]
    fn viewport_move_preview_uses_quantized_root_translation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("precision.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].parent = Some("large-scale".into());
        scene.objects[0].transform.translation = [4096., 0., 0.];
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "large-scale".into(),
            name: "Large Scale".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                scale: [1000.; 3],
                ..Default::default()
            },
            components: Vec::new(),
        });
        let mut editor = ComponentWorkspace::new(path, ComponentSession::new(scene).unwrap());
        editor.select(Some(editor.session.scene().objects[0].id.clone()));
        editor.transform_tool.target = editor.transform_target().ok().flatten();
        let mut gesture = editor.begin_transform(egui::Pos2::ZERO).unwrap();
        let original = gesture.preview.draw_matrices()[0].w_axis;

        // 0.2 world units under this parent rounds away in the stored
        // local position, although the world renderer could show the shift.
        assert!(gesture.stage(Delta::Move(DVec3::new(0.2, 0., 0.))));
        assert_eq!(gesture.preview.draw_matrices()[0].w_axis, original);
        assert!(gesture.stage(Delta::Move(DVec3::new(0.3, 0., 0.))));
        let moved = gesture.preview.draw_matrices()[0].w_axis;
        assert_eq!(moved.x - original.x, 0.5);
        editor.commit_transform(gesture);
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(
            editor.preview.as_ref().unwrap().draw_matrices()[0].w_axis,
            moved
        );
    }

    #[test]
    fn viewport_scale_solves_parent_space_and_rejects_mixed_shear_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("world-space.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].transform.rotation = [0., 0., std::f32::consts::FRAC_PI_2];
        scene.objects[1].parent = Some("wrapper".into());
        scene.objects[1].transform.rotation = [0., 0., 0.4];
        scene.objects[2].parent = Some(scene.objects[1].id.clone());
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "wrapper".into(),
            name: "Wrapper".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                rotation: [0.2, 0.3, 0.1],
                scale: [2.0, 0.75, 1.0],
                ..Default::default()
            },
            components: Vec::new(),
        });
        let original_world = scene.world_matrices().unwrap();
        assert!(Transform::try_from_affine(original_world[1]).is_err());
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.transform_tool.tool = Tool::Scale;
        editor.transform_tool.pivot = Pivot::Active;
        editor.selection = scene.objects[..3]
            .iter()
            .map(|object| object.id.clone())
            .collect();
        editor.selection_anchor = Some(scene.objects[2].id.clone());
        editor.transform_tool.target = editor.transform_target().unwrap();
        let mut gesture = editor.begin_transform(egui::Pos2::ZERO).unwrap();

        assert_eq!(position(gesture.start), original_world[1].w_axis.truncate());
        assert_eq!(gesture.roots.len(), 2);
        let world_x = Delta::Scale(DVec3::new(1.6, 1., 1.));
        let valid_root = gesture.roots[0]
            .candidate(world_x, gesture.settings, gesture.start)
            .unwrap();
        assert_eq!(valid_root.rotation, scene.objects[0].transform.rotation);
        assert_eq!(valid_root.scale[0], scene.objects[0].transform.scale[0]);
        assert!(!gesture.stage(world_x));
        assert_eq!(editor.session.scene(), &scene);
        assert_eq!(
            gesture.preview.draw_matrices(),
            editor.preview.as_ref().unwrap().draw_matrices()
        );
        assert!(gesture.roots.iter().all(|root| root.local == root.original));

        assert!(gesture.stage(Delta::Scale(DVec3::splat(1.4))));
        let pivot = original_world[1].w_axis.truncate();
        let shared = DMat4::from_translation(pivot)
            * DMat4::from_scale(DVec3::splat(1.4))
            * DMat4::from_translation(-pivot);
        let staged = gesture.preview.draw_matrices().to_vec();
        for (draw, before) in staged.iter().zip(original_world.iter()) {
            assert!(draw.abs_diff_eq((shared * before).as_mat4(), 2e-6));
        }
        editor.commit_transform(gesture);
        assert_eq!(editor.session.revision(), 1);
        assert_eq!(editor.preview.as_ref().unwrap().draw_matrices(), staged);
        let committed = editor.session.scene();
        assert_eq!(
            committed.objects[1].transform.rotation,
            scene.objects[1].transform.rotation
        );
        assert_eq!(committed.objects[2], scene.objects[2]);
    }

    #[test]
    fn viewport_local_axis_rotation_preserves_sheared_child_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("local-space.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        let parent = scene.objects[0].id.clone();
        scene.objects[0].transform.scale = [2., 0.5, 1.5];
        scene.objects[1].parent = Some(parent);
        scene.objects[1].transform.rotation = [0.2, 0.5, 0.3];
        scene.objects[1].transform.scale = [0.8, 1.2, 2.4];
        scene.objects[2].parent = Some(scene.objects[1].id.clone());
        scene.objects[2].transform.translation = [0., 9999., 0.];
        assert!(Transform::try_from_affine(scene.world_matrices().unwrap()[1]).is_err());
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.select(Some(scene.objects[1].id.clone()));
        editor.transform_tool.tool = Tool::Rotate;
        editor.transform_tool.local = true;
        assert_eq!(editor.transform_tool.pivot, Pivot::Center);
        editor.transform_tool.target = editor.transform_target().unwrap();
        let mut gesture = editor.begin_transform(egui::Pos2::ZERO).unwrap();
        let axis = basis(gesture.start) * DVec3::X;
        let delta = |angle| Delta::Rotate {
            world: DQuat::from_axis_angle(axis, angle),
            view_axis: false,
        };
        assert!(gesture.stage(delta(0.6)));
        let before = &scene.objects[1].transform;
        let expected = rotation(before) * DQuat::from_rotation_x(0.6);
        let after = &gesture.roots[0].local;
        assert!(rotation(after).abs_diff_eq(expected, 1e-6));
        assert_eq!(after.translation, before.translation);
        assert_eq!(after.scale, before.scale);

        // A long lever arm magnifies ordinary f32 Euler quantization. Draw
        // this descendant from the pose we can actually save.
        let mut authored = scene.clone();
        authored.objects[1].transform.clone_from(after);
        assert_eq!(
            gesture.preview.draw_matrices()[2],
            authored.world_matrices().unwrap()[2].as_mat4()
        );

        assert!(gesture.stage(delta(std::f64::consts::TAU)));
        assert_eq!(gesture.roots[0].local, *before);
        editor.commit_transform(gesture);
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.session.scene(), &scene);
    }

    #[test]
    fn viewport_transform_checks_roundtrip_per_world_axis() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("precision.scene.json");
        let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
        scene.objects[0].parent = Some("wrapper".into());
        scene.objects[0].transform.translation = [0., 9999., 0.];
        scene.objects[1].transform.translation = [9000., 0.0008, 0.];
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "wrapper".into(),
            name: "Wrapper".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: [9000., -9999., 0.],
                ..Default::default()
            },
            components: Vec::new(),
        });
        let mut editor =
            ComponentWorkspace::new(path, ComponentSession::new(scene.clone()).unwrap());
        editor.selection = scene.objects[..2]
            .iter()
            .map(|object| object.id.clone())
            .collect();
        editor.transform_tool.target = editor.transform_target().unwrap();
        editor.transform_tool.tool = Tool::Scale;
        let mut gesture = editor.begin_transform(egui::Pos2::ZERO).unwrap();

        // The shared center is (9000, 0.0004, 0). A 2x scale asks the
        // child for world y = -0.0004, which local y = 9999 cannot store.
        assert!(!gesture.stage(Delta::Scale(DVec3::splat(2.))));
        assert!(gesture.roots.iter().all(|root| root.local == root.original));
        editor.commit_transform(gesture);
        editor.transform_tool.tool = Tool::Translate;
        let mut gesture = editor.begin_transform(egui::Pos2::ZERO).unwrap();
        assert!(!gesture.stage(Delta::Move(DVec3::new(0., -0.0004, 0.))));
        assert!(gesture.roots.iter().all(|root| root.local == root.original));
        editor.commit_transform(gesture);
        assert_eq!(editor.session.revision(), 0);
        assert_eq!(editor.session.scene(), &scene);
    }
}

#[cfg(test)]
#[path = "component_transform_record_tests.rs"]
mod record_tests;

#[path = "component_vertex_snap.rs"]
mod vertex_snap;

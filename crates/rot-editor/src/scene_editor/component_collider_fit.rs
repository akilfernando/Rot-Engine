//! Fit one authored Collider using the same indexed geometry the renderer draws.
use super::{
    component_inspector::{geometry_name, mesh_renderer_heading},
    ComponentWorkspace,
};
use crate::{editor_theme, strings::Text};
use eframe::egui;
use rot_assets::{Mesh, TextureFormat};
use rot_scene::{
    component_scene::{Component, Geometry},
    Collider, ColliderShape,
};
use serde_json::{json, Value};

type FitError = (&'static str, String);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FitKind {
    Box,
    Sphere,
    Capsule,
}

impl FitKind {
    fn from_shape(shape: &ColliderShape) -> Option<Self> {
        match shape {
            ColliderShape::Box { .. } => Some(Self::Box),
            ColliderShape::Sphere { .. } => Some(Self::Sphere),
            ColliderShape::Capsule { .. } => Some(Self::Capsule),
            ColliderShape::Mesh { .. } | ColliderShape::Polygon { .. } => None,
        }
    }

    pub(super) fn from_operation(operation: &Value) -> Option<Self> {
        match operation.as_str()? {
            "fit_box_to_mesh" => Some(Self::Box),
            "fit_sphere_to_mesh" => Some(Self::Sphere),
            "fit_capsule_to_mesh" => Some(Self::Capsule),
            _ => None,
        }
    }

    fn shape_message(
        self,
        box_message: &'static str,
        sphere_message: Text,
        capsule_message: Text,
    ) -> String {
        match self {
            Self::Box => box_message.into(),
            Self::Sphere => sphere_message.plain().into(),
            Self::Capsule => capsule_message.plain().into(),
        }
    }
}

pub(super) struct Picker {
    revision: u64,
    asset_revision: u64,
    owner: String,
    collider: String,
    kind: FitKind,
    choices: Vec<(String, String)>,
    first_frame: bool,
}

impl ComponentWorkspace {
    pub(super) fn begin_collider_fit(&mut self, collider: String) {
        if self.authored_edit_pending()
            || self.runtime.in_play_mode()
            || self.ai_transition_pending()
        {
            return;
        }
        let Some(row) = self.inspected_index else {
            return;
        };
        let owner = &self.session.scene().objects[row];
        let Some(Component::Collider { shape, .. }) = owner
            .components
            .iter()
            .find(|component| component.id == collider)
            .map(|component| &component.kind)
        else {
            return;
        };
        if matches!(shape, ColliderShape::Polygon { .. }) {
            let revision = self.session.revision();
            let owner = owner.id.clone();
            match self.fit_polygon_to_sprite(revision, &owner, &collider) {
                Ok(()) => self.error = None,
                Err(message) => self.error = Some(message.plain().into()),
            }
            return;
        }
        let Some(kind) = FitKind::from_shape(shape) else {
            return;
        };
        let choices = owner
            .components
            .iter()
            .filter_map(|component| match &component.kind {
                Component::MeshRenderer { geometry, .. } => Some((&component.id, geometry)),
                _ => None,
            })
            .enumerate()
            .map(|(index, (id, geometry))| {
                let heading = mesh_renderer_heading(Some(index + 1));
                let name = geometry_name(geometry, &self.asset_browser);
                (id.clone(), format!("{heading} · {name} · {id}"))
            })
            .collect::<Vec<_>>();
        let picker = Picker {
            revision: self.session.revision(),
            asset_revision: self.material_asset_revision(),
            owner: owner.id.clone(),
            collider,
            kind,
            choices,
            first_frame: true,
        };
        if picker.choices.len() <= 1 {
            self.submit_collider_fit(picker, None);
        } else {
            self.collider_fit = Some(picker);
        }
    }

    pub(super) fn show_collider_fit(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.collider_fit.take() else {
            return;
        };
        if self.session.revision() != picker.revision
            || self.material_asset_revision() != picker.asset_revision
            || self
                .draft
                .as_ref()
                .is_none_or(|draft| draft.id != picker.owner)
            || self.ai_transition_pending()
        {
            self.error = Some(Text::BoxFitRetry.plain().into());
            return;
        }
        let response = egui::Modal::new(egui::Id::unique("box_collider_mesh_fit"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.set_width(ui.available_width().min(420.0));
                ui.heading(Text::BoxFitChooseRenderer.plain());
                let mut choice = None;
                let mut scroll = egui::ScrollArea::vertical().max_height(230.0);
                if picker.first_frame {
                    scroll = scroll.vertical_scroll_offset(0.0);
                }
                scroll.show(ui, |ui| {
                    for (index, (_, label)) in picker.choices.iter().enumerate() {
                        let response = ui
                            .add(egui::Button::new(label).truncate())
                            .on_hover_text(label);
                        if picker.first_frame && index == 0 {
                            response.request_focus();
                        }
                        if !picker.first_frame && response.clicked() {
                            choice = Some(index);
                        }
                    }
                });
                let cancel = ui.button(Text::ComponentCancel.plain()).clicked();
                (choice, cancel)
            });
        if response.inner.1
            || response.is_top_modal
                && ctx
                    .input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            return;
        }
        if let Some(choice) = response.inner.0 {
            let renderer = picker.choices[choice].0.clone();
            self.submit_collider_fit(picker, Some(&renderer));
        } else {
            picker.first_frame = false;
            self.collider_fit = Some(picker);
        }
    }

    fn submit_collider_fit(&mut self, picker: Picker, renderer: Option<&str>) {
        match self.fit_collider_to_mesh(
            picker.kind,
            picker.revision,
            Some(picker.asset_revision),
            &picker.owner,
            &picker.collider,
            renderer,
        ) {
            Ok(fit) => {
                self.error = None;
                self.collider_fit_feedback = fit
                    .minimum_size_hint()
                    .map(|hint| (self.session.revision(), picker.collider, hint));
            }
            Err((_, message)) => self.error = Some(message),
        }
    }

    pub(super) fn fit_collider_to_mesh(
        &mut self,
        kind: FitKind,
        revision: u64,
        asset_revision: Option<u64>,
        owner_id: &str,
        collider_id: &str,
        renderer_id: Option<&str>,
    ) -> Result<Fit, FitError> {
        if revision != self.session.revision() {
            return Err(("stale_revision", Text::BoxFitRetry.plain().into()));
        }
        if self.runtime.in_play_mode() {
            return Err((
                "play_active",
                kind.shape_message(
                    "Stop Play before fitting a Box Collider.",
                    Text::SphereFitStopPlay,
                    Text::CapsuleFitStopPlay,
                ),
            ));
        }
        if self.authored_edit_pending() || self.ai_transition_pending() {
            return Err(("drafts_pending", Text::ColliderFinishEdit.plain().into()));
        }
        let (owner_index, owner) = self
            .session
            .scene()
            .objects
            .iter()
            .enumerate()
            .find(|(_, owner)| owner.id == owner_id)
            .ok_or((
                "object_not_found",
                "The collider owner no longer exists.".into(),
            ))?;
        let collider_index = owner
            .components
            .iter()
            .position(|component| component.id == collider_id)
            .ok_or((
                "component_not_found",
                kind.shape_message(
                    "Choose a Box Collider on this object.",
                    Text::SphereFitChooseCollider,
                    Text::CapsuleFitChooseCollider,
                ),
            ))?;
        let collider = &owner.components[collider_index];
        let (role, friction, bounciness, one_way) = match collider.kind {
            Component::Collider {
                role,
                shape,
                friction,
                bounciness,
                one_way,
                ..
            } if FitKind::from_shape(&shape) == Some(kind) => (role, friction, bounciness, one_way),
            _ => {
                return Err((
                    "invalid_collider",
                    kind.shape_message(
                        "Fit to Mesh needs a Box Collider.",
                        Text::SphereFitWrongCollider,
                        Text::CapsuleFitWrongCollider,
                    ),
                ))
            }
        };
        let sprite_fit = (kind == FitKind::Box && renderer_id.is_none())
            .then(|| super::component_two_d::sprite_box(owner))
            .flatten();
        let (renderer, center, fitted) = if let Some((sprite, half_extents, center)) = sprite_fit {
            (
                sprite,
                center,
                FittedShape::Box {
                    half_extents,
                    minimum_axes: Vec::new(),
                },
            )
        } else {
            let mut renderers =
                owner
                    .components
                    .iter()
                    .filter_map(|component| match &component.kind {
                        Component::MeshRenderer { geometry, .. } => {
                            Some((component.id.as_str(), geometry))
                        }
                        _ => None,
                    });
            let (renderer, geometry) = if let Some(id) = renderer_id {
                renderers.find(|(renderer, _)| *renderer == id).ok_or((
                    "component_not_found",
                    "Choose a Mesh Renderer on the collider's object.".into(),
                ))?
            } else {
                let renderer = renderers.next().ok_or((
                    "mesh_renderer_required",
                    kind.shape_message(
                        "Add a Mesh Renderer to the Box Collider's object.",
                        Text::SphereFitNeedsMesh,
                        Text::CapsuleFitNeedsMesh,
                    ),
                ))?;
                if renderers.next().is_some() {
                    return Err((
                        "ambiguous_mesh_renderer",
                        "Choose a specific Mesh Renderer.".into(),
                    ));
                }
                renderer
            };

            // A Path Mesh is drawn in place of the Geometry.
            let made = self.drawn_path_mesh(owner_index, renderer);
            let mesh = match geometry {
                _ if made.is_some() => made.as_deref().expect("checked above"),
                Geometry::Cube => rot_render::builtin_cube(),
                Geometry::Primitive { shape } => rot_render::builtin_mesh(*shape).as_ref(),
                Geometry::Imported { asset } => {
                    if asset_revision.is_none() {
                        return Err((
                            "asset_revision_required",
                            "Inspect the mesh and pin expected_asset_revision.".into(),
                        ));
                    }
                    if self.assets_loading() {
                        return Err(("assets_loading", "Wait for project assets to load.".into()));
                    }
                    if asset_revision != Some(self.material_asset_revision()) {
                        return Err((
                            "stale_asset_revision",
                            "Inspect the project assets again.".into(),
                        ));
                    }
                    self.assets
                        .as_ref()
                        .and_then(|store| store.mesh(asset))
                        .ok_or((
                            "mesh_unavailable",
                            format!(
                                "Mesh {asset} has no accepted geometry. Restore or reassign it."
                            ),
                        ))?
                }
            };
            let (center, fitted) = match kind {
                FitKind::Box => {
                    let (center, half_extents, minimum_axes) = indexed_bounds(mesh)?;
                    (
                        center,
                        FittedShape::Box {
                            half_extents,
                            minimum_axes,
                        },
                    )
                }
                FitKind::Sphere => {
                    let (center, radius, minimum) = indexed_sphere(mesh)?;
                    (center, FittedShape::Sphere { radius, minimum })
                }
                FitKind::Capsule => {
                    let (center, radius, height) = indexed_capsule(mesh)?;
                    (center, FittedShape::Capsule { radius, height })
                }
            };
            (renderer.to_owned(), center, fitted)
        };

        let new_collider = Collider {
            enabled: collider.enabled,
            role,
            offset: center,
            shape: match fitted {
                FittedShape::Box { half_extents, .. } => ColliderShape::Box { half_extents },
                FittedShape::Sphere { radius, .. } => ColliderShape::Sphere { radius },
                FittedShape::Capsule { radius, height } => {
                    ColliderShape::Capsule { radius, height }
                }
            },
        };
        new_collider
            .validate()
            .map_err(|error| ("invalid_fit", error.to_string()))?;
        let mut object = owner.clone();
        object.components[collider_index].kind = Component::Collider {
            role,
            offset: center,
            shape: new_collider.shape,
            friction,
            bounciness,
            one_way,
            material: None,
        };
        let next = self
            .session
            .put_object(revision, object)
            .map_err(|error| ("invalid_fit", error.to_string()))?;
        if next != revision {
            self.refresh();
        }
        Ok(Fit {
            renderer,
            center,
            fitted,
            changed: next != revision,
        })
    }
}

impl ComponentWorkspace {
    /// Replaces a Polygon Collider's points with the outline of the opaque
    /// pixels in the current frame of the first Sprite Renderer on its
    /// object, as one Undo step.
    pub(super) fn fit_polygon_to_sprite(
        &mut self,
        revision: u64,
        owner_id: &str,
        collider_id: &str,
    ) -> Result<(), Text> {
        if revision != self.session.revision() {
            return Err(Text::BoxFitRetry);
        }
        if self.runtime.in_play_mode()
            || self.authored_edit_pending()
            || self.ai_transition_pending()
        {
            return Err(Text::ColliderFinishEdit);
        }
        let owner = self
            .session
            .scene()
            .objects
            .iter()
            .find(|owner| owner.id == owner_id)
            .ok_or(Text::BoxFitRetry)?;
        let sprite = owner
            .components
            .iter()
            .find_map(|component| match &component.kind {
                Component::SpriteRenderer(sprite) if component.enabled => Some(sprite),
                _ => None,
            })
            .filter(|sprite| sprite.texture.is_some())
            .ok_or(Text::PolygonFitNeedsSprite)?;
        let texture = sprite
            .texture
            .as_deref()
            .and_then(|id| self.assets.as_ref()?.texture(id))
            .filter(|texture| {
                matches!(
                    texture.format,
                    TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Unorm
                )
            })
            .ok_or(Text::PolygonFitNoPixels)?;
        let mip = texture.mips.first().ok_or(Text::PolygonFitNoPixels)?;
        let [tile_x, tile_y, left, top] = sprite
            .uv_transform_flipped(sprite.frame, false, false)
            .map(f64::from);
        let image = rot_scene::collider_polygon::SpriteImage {
            size: [mip.width, mip.height],
            rgba: &mip.bytes,
            frame: [left, top, tile_x, tile_y],
            quad: sprite.quad(sprite.frame, false, false),
            flip: [sprite.flip_x, sprite.flip_y],
        };
        let points =
            rot_scene::collider_polygon::fit_to_sprite(&image).map_err(|error| match error {
                rot_scene::collider_polygon::FitError::Empty => Text::PolygonFitEmpty,
                rot_scene::collider_polygon::FitError::TooDetailed => Text::PolygonFitTooDetailed,
            })?;
        let mut object = owner.clone();
        let Some(Component::Collider { offset, shape, .. }) = object
            .components
            .iter_mut()
            .find(|component| component.id == collider_id)
            .map(|component| &mut component.kind)
        else {
            return Err(Text::BoxFitRetry);
        };
        let ColliderShape::Polygon { depth, .. } = *shape else {
            return Err(Text::BoxFitRetry);
        };
        // The outline is drawn around the object's origin, so the centre
        // moves there in X and Y.
        *offset = [0.0, 0.0, offset[2]];
        *shape = ColliderShape::Polygon { points, depth };
        let next = self
            .session
            .put_object(revision, object)
            .map_err(|_| Text::BoxFitRetry)?;
        if next != revision {
            self.session
                .label_edit(next, Text::PolygonFitToSprite.plain());
            self.refresh();
        }
        Ok(())
    }
}

enum FittedShape {
    Box {
        half_extents: [f32; 3],
        minimum_axes: Vec<&'static str>,
    },
    Sphere {
        radius: f32,
        minimum: bool,
    },
    Capsule {
        radius: f32,
        height: f32,
    },
}

pub(super) struct Fit {
    renderer: String,
    center: [f32; 3],
    fitted: FittedShape,
    changed: bool,
}

impl Fit {
    fn minimum_size_hint(&self) -> Option<Text> {
        match &self.fitted {
            FittedShape::Box { minimum_axes, .. } if !minimum_axes.is_empty() => {
                Some(Text::BoxFitMinimumSize)
            }
            FittedShape::Sphere { minimum: true, .. } => Some(Text::SphereFitMinimumRadius),
            _ => None,
        }
    }

    pub(super) fn response(&self, object: &str, collider: &str, dirty: bool) -> Value {
        let mut result = json!({"object_id":object,"component_id":collider,"renderer_component_id":self.renderer,
            "center":self.center,"changed":self.changed,"dirty":dirty});
        match &self.fitted {
            FittedShape::Box {
                half_extents,
                minimum_axes,
            } => {
                result["half_extents"] = json!(half_extents);
                result["minimum_axes"] = json!(minimum_axes);
            }
            FittedShape::Sphere { radius, .. } => {
                result["radius"] = json!(radius);
            }
            FittedShape::Capsule { radius, height } => {
                result["radius"] = json!(radius);
                result["height"] = json!(height);
            }
        }
        result
    }
}

type Bounds = ([f32; 3], [f32; 3], Vec<&'static str>);

fn indexed_min_max(mesh: &Mesh) -> Result<([f64; 3], [f64; 3]), FitError> {
    let invalid_mesh = || {
        (
            "mesh_unavailable",
            "This mesh has no usable indexed triangles.".into(),
        )
    };
    if mesh.indices.is_empty() || !mesh.indices.len().is_multiple_of(3) {
        return Err(invalid_mesh());
    }
    let mut low = glam::Vec3::splat(f32::INFINITY);
    let mut high = glam::Vec3::splat(f32::NEG_INFINITY);
    for &index in &mesh.indices {
        let vertex = mesh.vertices.get(index as usize).ok_or_else(invalid_mesh)?;
        let position = glam::Vec3::from_array(vertex.position);
        if !position.is_finite() {
            return Err(invalid_mesh());
        }
        low = low.min(position);
        high = high.max(position);
    }
    Ok((
        low.to_array().map(f64::from),
        high.to_array().map(f64::from),
    ))
}

fn indexed_bounds(mesh: &Mesh) -> Result<Bounds, FitError> {
    let (low, high) = indexed_min_max(mesh)?;
    let mut center = [0.0; 3];
    let mut half_extents = [0.0; 3];
    let mut minimum_axes = Vec::new();
    // Refit around the stored f32 center so quantizing it cannot cut off an edge.
    for (axis, label) in ["x", "y", "z"].into_iter().enumerate() {
        center[axis] = ((low[axis] + high[axis]) * 0.5) as f32;
        let mid = f64::from(center[axis]);
        let extent = (mid - low[axis]).max(high[axis] - mid);
        if extent > 1000.0 || mid.abs() > 10_000.0 {
            return Err((
                "invalid_fit",
                "These local mesh bounds exceed the Box Collider's Center or Size limits.".into(),
            ));
        }
        if extent < 0.001 {
            minimum_axes.push(label);
        }
        let narrowed = extent as f32;
        let enclosing = if f64::from(narrowed) < extent {
            narrowed.next_up()
        } else {
            narrowed
        };
        half_extents[axis] = enclosing.max(0.001);
    }
    Ok((center, half_extents, minimum_axes))
}

// Fit again around the quantized center actually stored in the Collider.
fn indexed_sphere(mesh: &Mesh) -> Result<([f32; 3], f32, bool), FitError> {
    let (low, high) = indexed_min_max(mesh)?;
    let center = std::array::from_fn(|axis| ((low[axis] + high[axis]) * 0.5) as f32);
    let fit_error = || ("invalid_fit", Text::SphereFitLimits.plain().into());
    if center.iter().any(|coordinate| coordinate.abs() > 10_000.0) {
        return Err(fit_error());
    }
    let stored_center = glam::Vec3::from_array(center).as_dvec3();
    let mut farthest_squared = 0.0_f64;
    // The shared bounds pass has already validated every referenced index.
    for &index in &mesh.indices {
        let position = glam::Vec3::from_array(mesh.vertices[index as usize].position).as_dvec3();
        farthest_squared = farthest_squared.max((position - stored_center).length_squared());
    }
    if farthest_squared > 1000.0_f64.powi(2) {
        return Err(fit_error());
    }
    let mut radius = farthest_squared.sqrt() as f32;
    if f64::from(radius).powi(2) < farthest_squared {
        radius = radius.next_up();
    }
    Ok((center, radius.max(0.001), radius < 0.001))
}

fn indexed_capsule(mesh: &Mesh) -> Result<([f32; 3], f32, f32), FitError> {
    let (min, max) = indexed_min_max(mesh)?;
    let center = std::array::from_fn(|axis| ((min[axis] + max[axis]) * 0.5) as f32);
    let delta = |id: u32| {
        glam::DVec3::from_array(mesh.vertices[id as usize].position.map(f64::from))
            - glam::DVec3::from_array(center.map(f64::from))
    };
    let radius = mesh
        .indices
        .iter()
        .map(|&id| {
            let v = delta(id);
            v.x.hypot(v.z)
        })
        .fold(f64::from(0.001_f32), f64::max);
    let round_up = |value: f64| {
        let rounded = value as f32;
        if f64::from(rounded) < value {
            rounded.next_up()
        } else {
            rounded
        }
    };
    let radius = round_up(radius);
    let radius_squared = f64::from(radius).powi(2);
    let stem_half = mesh
        .indices
        .iter()
        .map(|&id| {
            let v = delta(id);
            let cap_height = (radius_squared - v.x * v.x - v.z * v.z).max(0.0).sqrt();
            v.y.abs() - cap_height
        })
        .fold(0.0, f64::max);
    let height = round_up(2.0 * (f64::from(radius) + stem_half));
    Ok((center, radius, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use rot_scene::{
        component_scene::{ComponentInstance, ComponentScene, ComponentSession},
        ColliderRole, Scene, SceneError, Session,
    };

    #[test]
    fn box_fit_to_builtin_plane_uses_existing_minimum_thickness() {
        let mesh = rot_render::builtin_mesh(rot_scene::Primitive::Plane);
        let (center, half_extents, minimum_axes) = indexed_bounds(mesh).unwrap();
        assert_eq!(center, [0.; 3]);
        assert_eq!(half_extents, [5., 0.001, 5.]);
        assert_eq!(minimum_axes, ["y"]);
    }

    #[test]
    fn bounds_use_only_indices_and_refuse_invalid_geometry() {
        let mut mesh = Mesh {
            vertices: [
                [1.5, -2.0, 4.0],
                [4.5, -2.0, 4.0],
                [1.5, 1.0, 4.0],
                [999.0; 3],
            ]
            .into_iter()
            .map(|position| rot_assets::Vertex {
                position,
                normal: [0.0, 0.0, 1.0],
            })
            .collect(),
            indices: vec![0, 1, 2],
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        };
        assert_eq!(
            indexed_bounds(&mesh).unwrap(),
            ([3.0, -0.5, 4.0], [1.5, 1.5, 0.001], vec!["z"])
        );
        mesh.vertices[0].position[0] = 9999.0;
        assert_eq!(indexed_bounds(&mesh).unwrap_err().0, "invalid_fit");
        mesh.indices[2] = 20;
        assert_eq!(indexed_bounds(&mesh).unwrap_err().0, "mesh_unavailable");
    }

    #[test]
    fn sphere_encloses_referenced_points_without_using_the_box_diagonal() {
        let mut mesh = Mesh {
            vertices: [
                [1.5, -0.5, 4.0],
                [4.5, 0.0, 4.0],
                [3.0, -2.0, 4.0],
                [3.0, 1.0, 4.0],
                [3.0, -0.5, 5.0],
                [3.0, -0.5, 3.0],
                [9999.0; 3],
            ]
            .into_iter()
            .map(|position| rot_assets::Vertex {
                position,
                normal: [0.0, 0.0, 1.0],
            })
            .collect(),
            indices: vec![0, 3, 4, 1, 2, 5],
            texcoords: None,
            tangents: None,
            skin_joints: None,
            skin_weights: None,
            colors: None,
            shapes: Vec::new(),
            terrain: false,
        };
        let (center, radius, minimum) = indexed_sphere(&mesh).unwrap();
        assert_eq!(center, [3.0, -0.5, 4.0]);
        assert!(!minimum);
        assert!(f64::from(radius).powi(2) >= 2.5);
        assert!(f64::from(radius.next_down()).powi(2) < 2.5);
        assert!(radius < 2.0, "do not fit empty AABB corners");

        mesh.indices = vec![0, 0, 0];
        assert_eq!(
            indexed_sphere(&mesh).unwrap(),
            ([1.5, -0.5, 4.0], 0.001, true)
        );
        mesh.indices[2] = 20;
        assert_eq!(indexed_sphere(&mesh).unwrap_err().0, "mesh_unavailable");
        mesh.indices[2] = 6;
        assert_eq!(indexed_sphere(&mesh).unwrap_err().0, "invalid_fit");
    }

    #[cfg(unix)]
    #[test]
    fn guarded_fit_resolves_exact_renderer_and_changes_only_box_geometry() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("yard.scene.json");
        std::fs::create_dir(directory.path().join("Assets")).unwrap();
        std::fs::write(
            directory.path().join("Assets/Barrier.obj"),
            "v 1 -2 4\nv 5 -2 4\nv 1 2 4\nf 1 2 3\n",
        )
        .unwrap();
        let mut store = rot_assets::AssetStore::open(directory.path()).unwrap();
        store.import("barrier", "Assets/Barrier.obj").unwrap();
        let legacy = Session::new(Scene::demo()).unwrap();
        let mut scene = ComponentScene::from_legacy(&legacy).unwrap();
        let renderer = ComponentInstance {
            id: "barrier-mesh".into(),
            enabled: false,
            kind: Component::MeshRenderer {
                geometry: Geometry::Imported {
                    asset: "barrier".into(),
                },
                material: None,
                tint: [1.0; 4],
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        };
        let sensor = ComponentInstance {
            id: "trigger".into(),
            enabled: false,
            kind: Component::Collider {
                role: ColliderRole::Sensor,
                offset: [0.0; 3],
                shape: ColliderShape::default(),
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        };
        let sphere = ComponentInstance {
            id: "sphere".into(),
            enabled: false,
            kind: Component::Collider {
                role: ColliderRole::Sensor,
                offset: [1.0; 3],
                shape: ColliderShape::Sphere { radius: 1.0 },
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        };
        scene.objects[0]
            .components
            .extend([renderer, sphere, sensor]);
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        editor.assets = Some(store.project_snapshot());

        let mut args = json!({
            "expected_session_token":"guard","expected_revision":"0",
            "edits":[{"operation":"fit_box_to_mesh","object_id":"left","component_id":"trigger"}],
        });
        let submit = |editor: &mut ComponentWorkspace, args: &Value| {
            editor.ai_command("guard", "scene_components_edit", args)
        };
        assert_eq!(
            submit(&mut editor, &args)["error"]["code"],
            "ambiguous_mesh_renderer"
        );
        args["edits"][0]["renderer_component_id"] = json!("trigger");
        assert_eq!(
            submit(&mut editor, &args)["error"]["code"],
            "component_not_found"
        );
        args["edits"][0]["renderer_component_id"] = json!("barrier-mesh");
        assert_eq!(
            submit(&mut editor, &args)["error"]["code"],
            "asset_revision_required"
        );
        args["expected_asset_revision"] = json!((store.revision() + 1).to_string());
        assert_eq!(
            submit(&mut editor, &args)["error"]["code"],
            "stale_asset_revision"
        );
        assert_eq!(editor.session.scene(), &scene);
        assert!(matches!(editor.session.undo(0), Err(SceneError::NoUndo)));

        args["expected_asset_revision"] = json!(store.revision().to_string());
        let result = submit(&mut editor, &args);
        assert_eq!(result["result"]["revision"], "1", "{result}");
        assert_eq!(result["result"]["renderer_component_id"], "barrier-mesh");
        assert_eq!(result["result"]["center"], json!([3.0, 0.0, 4.0]));
        assert_eq!(result["result"]["minimum_axes"], json!(["z"]));
        let mut expected = scene.clone();
        expected.objects[0].components.last_mut().unwrap().kind = Component::Collider {
            role: ColliderRole::Sensor,
            offset: [3.0, 0.0, 4.0],
            shape: ColliderShape::Box {
                half_extents: [2.0, 2.0, 0.001],
            },
            friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
            bounciness: 0.0,
            one_way: None,
            material: None,
        };
        assert_eq!(editor.session.scene(), &expected);
        args["expected_revision"] = json!("1");
        let no_op = submit(&mut editor, &args);
        assert_eq!(no_op["result"]["changed"], false);
        assert_eq!(editor.session.revision(), 1);

        editor.command(crate::workspace::Action::Undo);
        assert_eq!(editor.session.scene(), &scene);
        editor.command(crate::workspace::Action::Redo);
        assert_eq!(editor.session.scene(), &expected);
        assert!(editor.save());
        assert_eq!(ComponentSession::open(&path).unwrap().scene(), &expected);

        args["edits"][0]["operation"] = json!("fit_sphere_to_mesh");
        args["expected_revision"] = json!("3");
        assert_eq!(
            submit(&mut editor, &args)["error"]["code"],
            "invalid_collider"
        );
        args["edits"][0]["component_id"] = json!("sphere");
        args["expected_revision"] = json!("2");
        assert_eq!(
            submit(&mut editor, &args)["error"]["code"],
            "stale_revision"
        );
        args["expected_revision"] = json!("3");
        args["expected_asset_revision"] = json!((store.revision() + 1).to_string());
        assert_eq!(
            submit(&mut editor, &args)["error"]["code"],
            "stale_asset_revision"
        );
        assert_eq!(editor.session.scene(), &expected);

        editor.select(Some("left".into()));
        editor.begin_collider_fit("sphere".into());
        let picker = editor
            .collider_fit
            .take()
            .expect("multiple renderers use the Inspector picker");
        assert!(picker.kind == FitKind::Sphere);
        assert_eq!(picker.choices.len(), 2);
        editor.submit_collider_fit(picker, Some("barrier-mesh"));
        let after_sphere = editor.session.scene().clone();
        assert_eq!(editor.session.revision(), 4);
        let mut expected_sphere = expected.clone();
        expected_sphere.objects[0]
            .components
            .iter_mut()
            .find(|component| component.id == "sphere")
            .unwrap()
            .kind = Component::Collider {
            role: ColliderRole::Sensor,
            offset: [3.0, 0.0, 4.0],
            shape: ColliderShape::Sphere {
                radius: 2.0_f32.sqrt().next_up() * 2.0,
            },
            friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
            bounciness: 0.0,
            one_way: None,
            material: None,
        };
        assert_eq!(after_sphere, expected_sphere);

        args["expected_revision"] = json!("4");
        args["expected_asset_revision"] = json!(store.revision().to_string());
        let no_op = submit(&mut editor, &args);
        assert_eq!(no_op["result"]["changed"], false, "{no_op}");
        assert_eq!(no_op["result"]["renderer_component_id"], "barrier-mesh");
        assert_eq!(no_op["result"]["center"], json!([3.0, 0.0, 4.0]));
        assert_eq!(
            no_op["result"]["radius"].as_f64().unwrap() as f32,
            2.0_f32.sqrt().next_up() * 2.0
        );
        assert!(no_op["result"].get("half_extents").is_none());

        editor.command(crate::workspace::Action::Undo);
        assert_eq!(editor.session.scene(), &expected);
        editor.command(crate::workspace::Action::Redo);
        assert_eq!(editor.session.scene(), &expected_sphere);
        assert!(editor.save());
        assert_eq!(
            ComponentSession::open(path).unwrap().scene(),
            &expected_sphere
        );
    }
}

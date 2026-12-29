//! The terrain brush and its shared editor/MCP transaction.

use super::{draw_terrain_brush_ring, ComponentWorkspace, Projector};
use crate::{scene_editor::component_field, strings::Text, ui_kit, workspace::Action};
use eframe::egui;
use glam::{DMat4, DVec3};
use rot_assets::{AssetKind, AssetStatus, Terrain};
use rot_render::ViewportInteraction;
use rot_scene::{
    component_scene::{Component, ComponentInstance, Geometry, ObjectNode},
    foliage::{
        Brush, BrushMode, Foliage, Placement, Placements, MAX_BRUSH_RADIUS, MAX_PLACEMENTS,
        MAX_STAMP_COUNT,
    },
    SceneError,
};

pub(in crate::scene_editor::component_workspace) struct Tool {
    owner: Option<String>,
    terrain: Option<(String, u64, Terrain)>,
    brush: Brush,
}

impl Default for Tool {
    fn default() -> Self {
        Self {
            owner: None,
            terrain: None,
            brush: Brush {
                mode: BrushMode::Paint,
                radius: 2.0,
                center: [0.0; 2],
                count: Brush::default_count(),
                seed: 0,
            },
        }
    }
}

impl Tool {
    pub(in crate::scene_editor::component_workspace) fn exit(&mut self) {
        self.owner = None;
        self.terrain = None;
    }

    fn fields(&mut self, ui: &mut egui::Ui) -> bool {
        let mode = |mode| match mode {
            BrushMode::Paint => Text::TerrainSculptPaint.plain(),
            BrushMode::Erase => Text::FoliageEraseMode.plain(),
        };
        ui_kit::property_row_with_label(ui, Text::FoliageMode.plain(), |ui, label| {
            egui::ComboBox::from_id_salt("foliage_mode")
                .width(ui.available_width())
                .selected_text(mode(self.brush.mode))
                .show_ui(ui, |ui| {
                    for choice in [BrushMode::Paint, BrushMode::Erase] {
                        ui.selectable_value(&mut self.brush.mode, choice, mode(choice));
                    }
                })
                .response
                .labelled_by(label)
                .on_hover_text(Text::FoliageModeHint.plain());
        });
        ui_kit::property_row_with_label(ui, Text::TerrainSculptRadius.plain(), |ui, label| {
            component_field::number(
                ui,
                &mut self.brush.radius,
                Text::TerrainSculptRadius,
                0.05,
                0.001..=MAX_BRUSH_RADIUS,
            )
            .labelled_by(label)
            .on_hover_text(Text::FoliageRadiusHint.plain());
        });
        if self.brush.mode == BrushMode::Paint {
            ui_kit::property_row_with_label(ui, Text::FoliageCount.plain(), |ui, label| {
                component_field::number(
                    ui,
                    &mut self.brush.count,
                    Text::FoliageCount,
                    1.0,
                    1..=MAX_STAMP_COUNT,
                )
                .labelled_by(label)
                .on_hover_text(Text::FoliageCountHint.plain());
            });
            ui_kit::property_row_with_label(ui, Text::FoliageSeed.plain(), |ui, label| {
                component_field::number(
                    ui,
                    &mut self.brush.seed,
                    Text::FoliageSeed,
                    1.0,
                    0..=u32::MAX,
                )
                .labelled_by(label)
                .on_hover_text(Text::FoliageSeedHint.plain());
            });
        }
        ui_kit::property_row_with_label(ui, Text::FoliageStampPosition.plain(), |ui, label| {
            ui.columns(2, |columns| {
                for ((axis, value), column) in [Text::ComponentAxisX, Text::ComponentAxisZ]
                    .into_iter()
                    .zip(&mut self.brush.center)
                    .zip(columns)
                {
                    component_field::number(column, value, axis, 0.05, -1_000_000.0..=1_000_000.0)
                        .labelled_by(label)
                        .on_hover_text(Text::FoliagePositionHint.plain());
                }
            });
        });
        ui_kit::button(ui, Text::FoliageStamp.plain())
            .on_hover_text(Text::FoliageStampHint.plain())
            .clicked()
    }
}

struct Target<'a> {
    terrain: usize,
    asset: &'a str,
    component: &'a ComponentInstance,
}

impl ComponentWorkspace {
    fn foliage_terrain_mesh(&self, row: usize) -> Option<&str> {
        let store = self.assets.as_ref()?;
        self.session
            .scene()
            .objects
            .get(row)?
            .components
            .iter()
            .find_map(|component| {
                let Component::MeshRenderer {
                    geometry: Geometry::Imported { asset },
                    ..
                } = &component.kind
                else {
                    return None;
                };
                let info = store.asset_info(asset)?;
                (component.enabled
                    && info.kind == AssetKind::Mesh
                    && info.status == AssetStatus::Ready
                    && info.source.ends_with(".terrain"))
                .then_some(asset.as_str())
            })
    }

    pub(super) fn foliage_object_available(&self, row: usize) -> bool {
        if self
            .view_flags
            .get(row)
            .is_some_and(|flags| flags.hidden || flags.locked)
        {
            return false;
        }
        let objects = &self.session.scene().objects;
        std::iter::successors(Some(row), |&row| self.parents.get(row).copied().flatten())
            .all(|row| objects.get(row).is_some_and(|object| object.enabled))
    }

    fn foliage_target(&self, row: usize) -> Option<Target<'_>> {
        if !self.foliage_object_available(row) {
            return None;
        }
        let component = self.session.scene().objects[row]
            .components
            .iter()
            .find(|part| part.enabled && matches!(part.kind, Component::Foliage(_)))?;
        let terrain = self.parents.get(row).copied().flatten()?;
        std::iter::successors(Some(terrain), |&row| {
            self.parents.get(row).copied().flatten()
        })
        .find_map(|terrain| {
            let asset = self.foliage_terrain_mesh(terrain)?;
            Some(Target {
                terrain,
                asset,
                component,
            })
        })
    }

    pub(in crate::scene_editor::component_workspace) fn can_create_foliage(&self) -> bool {
        !self.runtime.in_play_mode()
            && self.selection.len() == 1
            && self.selected_index.is_some_and(|row| {
                self.foliage_object_available(row) && self.foliage_terrain_mesh(row).is_some()
            })
    }

    pub(in crate::scene_editor::component_workspace) fn can_paint_foliage(&self) -> bool {
        !self.runtime.in_play_mode()
            && self.scene_view_active()
            && self.selection.len() == 1
            && self.current_animation_preview().is_none()
            && self
                .selected_index
                .is_some_and(|row| self.foliage_target(row).is_some())
    }

    pub(in crate::scene_editor::component_workspace) fn create_foliage(&mut self) {
        if !self.can_create_foliage() || !self.apply() {
            return;
        }
        let result = self
            .fresh_object_ids(None, "foliage")
            .and_then(|(id, component_id)| {
                let parent = self
                    .selected_index
                    .map(|row| self.session.scene().objects[row].id.clone());
                let revision = self.session.revision();
                self.insert_object(ObjectNode {
                    id,
                    name: Text::ComponentFoliage.plain().into(),
                    parent,
                    enabled: true,
                    tags: Vec::new(),
                    layer: 0,
                    layer_generation: 0,
                    transform: Default::default(),
                    components: vec![ComponentInstance {
                        id: component_id,
                        enabled: true,
                        kind: Component::Foliage(Foliage::default()),
                    }],
                })?;
                self.session
                    .label_edit(revision, Text::FoliageCreate.plain());
                Ok(())
            });
        self.error = result.err().map(|error| error.to_string());
    }

    pub(in crate::scene_editor::component_workspace) fn toggle_foliage_tool(&mut self) {
        let selected = self
            .selected_index
            .map(|row| &self.session.scene().objects[row].id);
        if selected == self.foliage_tool.owner.as_ref() {
            self.foliage_tool.exit();
        } else if self.can_paint_foliage() {
            self.foliage_tool.owner = selected.cloned();
            self.foliage_tool.terrain = None;
            self.transform_tool.cancel_surface();
            self.transform_tool.enabled = false;
            self.collider_tool.exit();
            #[cfg(any(target_os = "linux", windows))]
            {
                self.terrain_tool.exit();
                self.close_terrain_shape();
            }
        }
    }

    pub(in crate::scene_editor::component_workspace) fn draw_foliage_inspector(
        &mut self,
        ui: &mut egui::Ui,
        blocked: bool,
    ) {
        // Foliage tools act on the selection; a locked Inspector may show
        // another object, whose buttons then stay disabled.
        let detached = self.inspector_detached();
        let Some(row) = self.inspected_index else {
            return;
        };
        let can_create = if detached {
            !self.runtime.in_play_mode()
                && self.foliage_object_available(row)
                && self.foliage_terrain_mesh(row).is_some()
        } else {
            self.can_create_foliage()
        };
        if can_create {
            ui.add_enabled_ui(!blocked && !detached, |ui| {
                let response = ui_kit::button(ui, Text::FoliageCreate.plain())
                    .on_hover_text(self.workspace.shortcut_hint(Action::CreateFoliage));
                let response = if detached {
                    response.on_disabled_hover_text(Text::InspectorLockedTool.plain())
                } else {
                    response
                };
                if response.clicked() {
                    self.command(Action::CreateFoliage);
                }
            });
        }
        let object = &self.session.scene().objects[row];
        let Some(part) = object
            .components
            .iter()
            .find(|part| matches!(part.kind, Component::Foliage(_)))
        else {
            return;
        };
        let (owner, component) = (object.id.clone(), part.id.clone());
        let active = self.foliage_tool.owner.as_ref() == Some(&owner);
        let available = !detached && self.can_paint_foliage();
        let unavailable = if detached {
            Text::InspectorLockedTool
        } else {
            Text::FoliageNeedsTerrain
        };
        ui.push_id("foliage_brush", |ui| {
            ui.add_enabled_ui(!blocked && available, |ui| {
                let label = if active {
                    Text::FoliageStopPaint
                } else {
                    Text::FoliagePaint
                };
                if ui_kit::button(ui, label.plain())
                    .on_hover_text(self.workspace.shortcut_hint(Action::PaintFoliage))
                    .on_disabled_hover_text(unavailable.plain())
                    .clicked()
                {
                    self.command(Action::PaintFoliage);
                }
                if active && self.foliage_tool.fields(ui) {
                    self.stamp_foliage_from_ui(&owner, &component, self.foliage_tool.brush);
                }
            });
        });
    }

    pub(in crate::scene_editor::component_workspace) fn draw_foliage_tool(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        blocked: bool,
    ) -> bool {
        let Some(owner) = self.foliage_tool.owner.as_ref() else {
            return false;
        };
        let Some(row) = self.selected_index.filter(|&row| {
            self.can_paint_foliage() && &self.session.scene().objects[row].id == owner
        }) else {
            self.foliage_tool.exit();
            return false;
        };
        if ui.input(|input| input.key_pressed(egui::Key::Escape))
            && !ui.ctx().egui_wants_keyboard_input()
        {
            self.foliage_tool.exit();
            return true;
        }
        let cursor = ui.input(|input| input.pointer.hover_pos());
        let Some(cursor) = cursor.filter(|cursor| {
            viewport.rect.contains(*cursor) && viewport.response.contains_pointer()
        }) else {
            return true;
        };
        let Some(target) = self.foliage_target(row) else {
            return true;
        };
        let (terrain_row, asset, component) = (
            target.terrain,
            target.asset.to_owned(),
            target.component.id.clone(),
        );
        let Some(store) = self.assets.as_ref() else {
            return true;
        };
        let revision = store.revision();
        if self
            .foliage_tool
            .terrain
            .as_ref()
            .is_none_or(|(id, previous, _)| id != &asset || *previous != revision)
        {
            match store.read_accepted_terrain(&asset) {
                Ok(terrain) => self.foliage_tool.terrain = Some((asset.clone(), revision, terrain)),
                Err(error) => {
                    if viewport.response.clicked() {
                        self.error = Some(error.to_string());
                    }
                    return true;
                }
            }
        }
        let Some(terrain) = self
            .foliage_tool
            .terrain
            .as_ref()
            .map(|(_, _, terrain)| terrain)
        else {
            return true;
        };
        let Some(preview) = self.preview.as_ref().ok() else {
            return true;
        };
        let terrain_id = &self.session.scene().objects[terrain_row].id;
        let Some(hit) = preview.surface_at(
            &self.meshes,
            (viewport.view, viewport.projection),
            viewport.rect,
            cursor,
            |row| {
                preview.scene().objects.get(row).is_none_or(|draw| {
                    &draw.id != terrain_id || draw.mesh.as_deref() != Some(&asset)
                })
            },
        ) else {
            return true;
        };
        let world = self.preview_world[terrain_row];
        let center = world
            .inverse()
            .transform_point3(DVec3::from(hit.surface.position))
            .as_vec3()
            .to_array();
        draw_terrain_brush_ring(
            ui,
            Projector::new(viewport),
            world,
            center,
            self.foliage_tool.brush.radius,
            |x, z| terrain.mesh_height_at_point(x, z),
        );
        if viewport.response.clicked() && !blocked {
            let brush = Brush {
                center: [center[0], center[2]],
                ..self.foliage_tool.brush
            };
            self.foliage_tool.brush.center = brush.center;
            let owner = owner.clone();
            self.stamp_foliage_from_ui(&owner, &component, brush);
        }
        true
    }

    fn stamp_foliage_from_ui(&mut self, owner: &str, component: &str, brush: Brush) {
        let revision = self.session.revision();
        let asset_revision = self
            .assets
            .as_ref()
            .map_or(0, rot_assets::AssetStore::revision);
        self.error = self
            .stamp_foliage(owner, component, brush, revision, asset_revision)
            .err()
            .map(|(_, message)| message);
    }

    pub(in crate::scene_editor::component_workspace) fn stamp_foliage_from_mcp(
        &mut self,
        edit: &serde_json::Value,
        revision: u64,
        asset_revision: Option<u64>,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        let invalid = || {
            (
                "invalid_arguments",
                Text::FoliageInvalidStamp.plain().into(),
            )
        };
        let asset_revision = asset_revision.ok_or_else(invalid)?;
        if edit.as_object().is_none_or(|fields| fields.len() != 4) {
            return Err(invalid());
        }
        let id = |key| {
            edit[key]
                .as_str()
                .filter(|id| rot_scene::validate_id(id).is_ok())
                .ok_or_else(invalid)
        };
        let (owner, component) = (id("object_id")?, id("component_id")?);
        let brush: Brush = serde_json::from_value(edit["brush"].clone()).map_err(|_| invalid())?;
        let (changed, count) =
            self.stamp_foliage(owner, component, brush, revision, asset_revision)?;
        Ok(serde_json::json!({
            "object_id":owner, "component_id":component, "changed":changed,
            "placement_count":count, "dirty":self.session.is_dirty(),
        }))
    }

    /// Whether the imported mesh a Foliage or a Render As Mesh Particle
    /// System newly draws is there; one it drew before may be gone.
    pub(in crate::scene_editor::component_workspace) fn validate_drawn_mesh(
        &self,
        before: &ObjectNode,
        component: &ComponentInstance,
        asset_revision: Option<u64>,
    ) -> Result<(), (&'static str, String)> {
        let name = match &component.kind {
            Component::Foliage(_) => "Foliage",
            Component::ParticleSystem(_) => "Particle",
            _ => return Ok(()),
        };
        let Some((Geometry::Imported { asset }, ..)) = component.kind.render_geometry() else {
            return Ok(());
        };
        let retained = before.components.iter().any(|old| {
            old.id == component.id
                && matches!(old.kind.render_geometry(),
                    Some((Geometry::Imported { asset: old }, ..)) if old == asset)
        });
        if !retained {
            self.require_component_asset_revision(asset_revision)?;
            if !self.meshes.contains_key(asset)
                || self
                    .assets
                    .as_ref()
                    .and_then(|store| store.asset_info(asset))
                    .is_some_and(|info| info.status != AssetStatus::Ready)
            {
                return Err((
                    "mesh_unavailable",
                    format!("{name} mesh {asset} is unavailable."),
                ));
            }
        }
        Ok(())
    }

    pub(in crate::scene_editor::component_workspace) fn stamp_foliage(
        &mut self,
        owner: &str,
        component: &str,
        brush: Brush,
        revision: u64,
        asset_revision: u64,
    ) -> Result<(bool, usize), (&'static str, String)> {
        let invalid = |error: SceneError| ("invalid_arguments", error.to_string());
        brush.validate().map_err(invalid)?;
        if self.session.revision() != revision {
            return Err(("stale_revision", Text::FoliageSceneChanged.plain().into()));
        }
        if self.runtime.in_play_mode() {
            return Err(("play_active", Text::FoliageStopPlay.plain().into()));
        }
        if self.authored_edit_pending() || self.ai_transition_pending() || self.assets_loading() {
            return Err(("drafts_pending", Text::FoliageWait.plain().into()));
        }
        let store = self.assets.as_ref().ok_or_else(|| {
            (
                "asset_unavailable",
                Text::FoliageNeedsTerrain.plain().into(),
            )
        })?;
        if store.revision() != asset_revision {
            return Err((
                "stale_asset_revision",
                Text::FoliageAssetsChanged.plain().into(),
            ));
        }
        let scene = self.session.scene();
        let row = scene
            .objects
            .iter()
            .position(|object| object.id == owner)
            .ok_or_else(|| ("object_not_found", Text::FoliageMissing.plain().into()))?;
        let target = self
            .foliage_target(row)
            .filter(|target| target.component.id == component)
            .ok_or_else(|| {
                (
                    "invalid_arguments",
                    Text::FoliageNeedsTerrain.plain().into(),
                )
            })?;
        let terrain = store
            .read_accepted_terrain(target.asset)
            .map_err(|error| ("asset_unavailable", error.to_string()))?;
        let Component::Foliage(foliage) = &target.component.kind else {
            unreachable!()
        };
        let world = scene.world_matrices().map_err(invalid)?;
        let terrain_to_group = world[row].inverse() * world[target.terrain];
        let Some(placements) =
            stamp(&terrain, &foliage.placements, terrain_to_group, brush).map_err(invalid)?
        else {
            return Ok((false, foliage.placements.len()));
        };
        let label = match brush.mode {
            BrushMode::Paint => Text::FoliagePaint,
            BrushMode::Erase => Text::FoliageErase,
        };
        let count = placements.len();
        let mut object = scene.objects[row].clone();
        let Component::Foliage(foliage) = &mut object
            .components
            .iter_mut()
            .find(|part| part.id == component)
            .expect("validated foliage component")
            .kind
        else {
            unreachable!()
        };
        foliage.placements = placements;
        self.session.put_object(revision, object).map_err(invalid)?;
        self.session.label_edit(revision, label.plain());
        self.refresh();
        Ok((true, count))
    }
}

/// Page placement tuples without copying or serializing the underlying forest.
pub(in crate::scene_editor::component_workspace) fn inspect(
    object: &ObjectNode,
    component: &ComponentInstance,
    foliage: &Foliage,
    offset: usize,
) -> Option<serde_json::Value> {
    let remaining = foliage.placements.as_slice().get(offset..)?;
    let page = &remaining[..remaining.len().min(32)];
    Some(serde_json::json!({
        "object_id":object.id,
        "parent_id":object.parent,
        "component":{
            "id":component.id, "type":"foliage", "enabled":component.enabled,
            "geometry":foliage.geometry, "material":foliage.material,
            "placements":page,
        },
        "placement_count":foliage.placements.len(),
        "next_placements_offset":(remaining.len() > page.len()).then(|| (offset + page.len()).to_string()),
    }))
}

fn stamp(
    terrain: &Terrain,
    previous: &Placements,
    terrain_to_group: DMat4,
    brush: Brush,
) -> Result<Option<Placements>, SceneError> {
    let [x, z] = brush.center;
    let group_to_terrain = terrain_to_group.inverse();
    if !terrain_to_group.is_finite() || !group_to_terrain.is_finite() {
        return Err(SceneError::Invalid(
            Text::FoliageBadTransform.plain().into(),
        ));
    }
    let mut next = Vec::new();
    match brush.mode {
        BrushMode::Paint => {
            let mut state = u64::from(brush.seed);
            let mut random = || {
                state = state.wrapping_add(0x9e3779b97f4a7c15);
                let mut bits = state;
                bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
                ((bits ^ (bits >> 31)) >> 40) as f32 / (1 << 24) as f32
            };
            for _ in 0..brush.count {
                let distance = brush.radius * random().sqrt();
                let (sin, cos) = (std::f32::consts::TAU * random()).sin_cos();
                let (x, z) = (x + cos * distance, z + sin * distance);
                let yaw = std::f32::consts::TAU * random();
                let scale = 0.8 + 0.4 * random();
                if let Some(y) = terrain.ground_at_point(x, z) {
                    let position =
                        terrain_to_group.transform_point3(DVec3::new(x.into(), y.into(), z.into()));
                    next.push(Placement::new(position.as_vec3().to_array(), yaw, scale)?);
                }
            }
            if next.is_empty() {
                return Ok(None);
            }
            let size = previous.len() + next.len();
            if size > MAX_PLACEMENTS {
                return Err(SceneError::Invalid(Text::FoliageLimit.plain().into()));
            }
            let mut combined = Vec::with_capacity(size);
            combined.extend_from_slice(previous.as_slice());
            combined.append(&mut next);
            next = combined;
        }
        BrushMode::Erase => {
            let radius_squared = f64::from(brush.radius).powi(2);
            let keep = |placement: &&Placement| {
                let point = group_to_terrain
                    .transform_point3(DVec3::from(placement.position().map(f64::from)));
                (point.x - f64::from(x)).powi(2) + (point.z - f64::from(z)).powi(2) > radius_squared
            };
            if previous.as_slice().iter().all(|placement| keep(&placement)) {
                return Ok(None);
            }
            next.extend(previous.as_slice().iter().filter(keep).copied());
        }
    }
    Placements::new(next).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::component_scene::{ComponentScene, ComponentSession};
    use serde_json::json;

    const SAMPLE: &str = "../../examples/content/foliage/";

    fn sample() -> (tempfile::TempDir, ComponentWorkspace) {
        let root = tempfile::tempdir().unwrap();
        let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE);
        std::fs::create_dir(root.path().join("Assets")).unwrap();
        for asset in std::fs::read_dir(source.join("Assets")).unwrap() {
            let asset = asset.unwrap();
            std::fs::copy(
                asset.path(),
                root.path().join("Assets").join(asset.file_name()),
            )
            .unwrap();
        }
        let mut scene = ComponentScene::open(source.join("foxglove-ridge.scene.json")).unwrap();
        scene.objects[2].transform.translation = [-3., 4., 11.];
        scene.objects[2].transform.rotation = [0.12, 0.57, 0.0];
        scene.objects[2].transform.scale = [1.6, 0.8, 2.3];
        scene.objects[3].transform.translation = [1.1, 0.8, -4.3];
        scene.objects[3].transform.rotation = [0.3, -0.7, 0.2];
        scene.objects[3].transform.scale = [0.6, 1.2, 0.9];
        let Component::Foliage(foliage) = &mut scene.objects[3].components[0].kind else {
            panic!()
        };
        foliage.placements = Placements::default();
        let path = root.path().join("foxglove-ridge.scene.json");
        scene.save_new(&path).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let (assets, issues) = rot_assets::AssetStore::open_project(root.path()).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        editor.meshes = assets.mesh_snapshots();
        editor.assets = Some(assets);
        editor.refresh();
        (root, editor)
    }

    fn placements(scene: &ComponentScene) -> Placements {
        let Component::Foliage(foliage) = &scene.objects[3].components[0].kind else {
            panic!()
        };
        foliage.placements.clone()
    }

    #[test]
    fn foliage_is_not_planted_over_a_hole() {
        let mut terrain = Terrain::flat([32.0, 32.0], 8.0, 33, 33).unwrap();
        let brush = Brush {
            mode: BrushMode::Paint,
            center: [0.0, 0.0],
            radius: 6.0,
            count: 200,
            seed: 7,
        };
        let plant = |terrain: &Terrain, brush| {
            stamp(terrain, &Placements::default(), DMat4::IDENTITY, brush).unwrap()
        };
        let all = plant(&terrain, brush).unwrap();
        terrain
            .sculpt(&rot_assets::TerrainBrush {
                mode: rot_assets::TerrainBrushMode::Hole { fill: false },
                center: [0.0, 0.0],
                radius: 4.0,
                strength: 1.0,
                height: 0.0,
            })
            .unwrap();
        let beside = plant(&terrain, brush).unwrap();
        assert!(beside.len() > 20 && beside.len() < all.len());
        for placement in beside.as_slice() {
            let [x, _, z] = placement.position();
            assert!(terrain.ground_at_point(x, z).is_some(), "{x}, {z}");
            assert!(all.as_slice().contains(placement), "the rest stay put");
        }
        let inside = Brush {
            radius: 2.0,
            ..brush
        };
        assert!(plant(&terrain, inside).is_none(), "nothing to plant on");
    }

    #[test]
    fn manual_and_mcp_foliage_share_exact_placements_revision_and_history() {
        let (_root, mut editor) = sample();
        let first = Brush {
            mode: BrushMode::Paint,
            center: [-7.0, -5.0],
            radius: 2.,
            count: 80,
            seed: 7,
        };
        let second = Brush {
            center: [9.0, 7.0],
            seed: 41,
            ..first
        };
        let erase = Brush {
            mode: BrushMode::Erase,
            ..first
        };
        let asset_revision = editor.assets.as_ref().unwrap().revision();
        let mcp = |editor: &mut ComponentWorkspace, brush, expected_asset_revision| {
            editor.ai_command("session", "scene_components_edit", &json!({
                "expected_session_token":"session",
                "expected_revision":editor.session.revision().to_string(),
                "expected_asset_revision":expected_asset_revision,
                "edits":[{"operation":"stamp_foliage","object_id":"bayberry","component_id":"bayberry-foliage","brush":brush}],
            }))
        };
        editor.stamp_foliage_from_ui("bayberry", "bayberry-foliage", first);
        let manual = placements(editor.session.scene());
        assert_eq!(manual.len(), 80, "{:?}", editor.error);
        let world = editor.session.scene().world_matrices().unwrap();
        let terrain = editor
            .assets
            .as_ref()
            .unwrap()
            .read_accepted_terrain("foliage-foxglove-ridge")
            .unwrap();
        for placement in manual.as_slice() {
            let point = (world[2].inverse() * world[3])
                .transform_point3(DVec3::from(placement.position().map(f64::from)));
            let height = terrain
                .mesh_height_at_point(point.x as f32, point.z as f32)
                .unwrap();
            assert!((f64::from(height) - point.y).abs() < 1e-5);
        }
        editor.command(Action::Undo);
        assert!(placements(editor.session.scene()).is_empty());
        let stale = mcp(&mut editor, first, (asset_revision + 1).to_string());
        assert_eq!(stale["ok"], false, "{stale}");
        let before = editor.session.revision();
        let hit = mcp(&mut editor, first, asset_revision.to_string());
        assert_eq!(hit["ok"], true, "{hit}");
        assert_eq!(placements(editor.session.scene()), manual);
        assert_eq!(editor.session.revision(), before + 1);
        assert_eq!(
            mcp(&mut editor, second, asset_revision.to_string())["ok"],
            true
        );
        let both = placements(editor.session.scene());
        assert_eq!(both.len(), 160);
        let detailed = editor.ai_command(
            "session",
            "scene_components_inspect",
            &json!({
                "object_id":"bayberry","component_id":"bayberry-foliage","placements_offset":"128"
            }),
        );
        assert_eq!(detailed["result"]["placement_count"], 160, "{detailed}");
        assert_eq!(
            detailed["result"]["component"]["placements"]
                .as_array()
                .unwrap()
                .len(),
            32
        );
        assert_eq!(
            detailed["result"]["next_placements_offset"],
            serde_json::Value::Null
        );

        editor.stamp_foliage_from_ui("bayberry", "bayberry-foliage", erase);
        let remains = placements(editor.session.scene());
        assert_eq!(remains.as_slice(), &both.as_slice()[80..]);
        let revision = editor.session.revision();
        for no_change in [
            Brush {
                center: [900., -900.],
                ..first
            },
            erase,
        ] {
            let response = mcp(&mut editor, no_change, asset_revision.to_string());
            assert_eq!(response["ok"], true, "{response}");
            assert_eq!(response["result"]["changed"], false);
        }
        let invalid = mcp(
            &mut editor,
            Brush {
                radius: 0.,
                ..first
            },
            asset_revision.to_string(),
        );
        assert_eq!(invalid["ok"], false, "{invalid}");
        assert_eq!(editor.session.revision(), revision);

        editor.command(Action::Undo);
        assert_eq!(placements(editor.session.scene()), both);
        editor.command(Action::Redo);
        assert_eq!(placements(editor.session.scene()), remains);
        editor.session.save(&editor.path).unwrap();
        assert_eq!(
            placements(ComponentSession::open(&editor.path).unwrap().scene()),
            remains
        );
    }
}

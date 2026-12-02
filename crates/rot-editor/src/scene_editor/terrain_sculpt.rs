//! Scene view brush for the selected object's terrain. A click queues one
//! stamp with the asset worker, which rewrites and reimports the file.
use super::{outlines::projected_segment, ComponentWorkspace, Projector};
use crate::{editor_theme, scene_editor::project_assets::FileAction, strings::Text};
use eframe::egui;
use glam::{DMat4, DVec3};
use rot_assets::{Terrain, TerrainBrush, TerrainBrushMode};
use rot_render::ViewportInteraction;
use rot_scene::component_scene::{Component, Geometry, ObjectNode};
use std::path::PathBuf;

/// Straight pieces in the brush ring.
const RING_SEGMENTS: usize = 48;

pub(in crate::scene_editor::component_workspace) struct Tool {
    target: Option<Target>,
    mode: TerrainBrushMode,
    radius: f32,
    /// Units of height for Raise and Lower.
    strength: f32,
    /// 0 to 1 for Smooth, Flatten and Paint.
    blend: f32,
    /// The height Flatten moves toward.
    height: f32,
    /// The ground layer Paint brushes on: 0 is the base.
    layer: u8,
}

struct Target {
    object: String,
    asset: String,
    source: PathBuf,
    terrain: Option<Terrain>,
    /// The asset revision `terrain` was read at.
    revision: Option<u64>,
    error: Option<String>,
}

impl Default for Tool {
    fn default() -> Self {
        Self {
            target: None,
            mode: TerrainBrushMode::Raise,
            radius: 0.0,
            strength: 0.0,
            blend: 0.5,
            height: 0.0,
            layer: 0,
        }
    }
}

enum Request {
    Stamp(TerrainBrush),
    Undo,
    Exit,
}

fn mode_label(mode: TerrainBrushMode) -> &'static str {
    match mode {
        TerrainBrushMode::Raise => Text::TerrainSculptRaise,
        TerrainBrushMode::Lower => Text::TerrainSculptLower,
        TerrainBrushMode::Smooth => Text::TerrainSculptSmooth,
        TerrainBrushMode::Flatten => Text::TerrainSculptFlatten,
        TerrainBrushMode::Paint { .. } => Text::TerrainSculptPaint,
    }
    .plain()
}

/// The mesh asset an object shows, and the material it shows it with.
fn shown_renderer(object: &ObjectNode) -> Option<(&str, Option<&str>)> {
    object
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::MeshRenderer {
                geometry: Geometry::Imported { asset },
                material,
                ..
            } if component.enabled => Some((asset.as_str(), material.as_deref())),
            _ => None,
        })
}

/// The mesh asset an object shows.
fn shown_mesh(object: &ObjectNode) -> Option<&str> {
    shown_renderer(object).map(|(asset, _)| asset)
}

impl Tool {
    pub(in crate::scene_editor::component_workspace) fn active(&self) -> bool {
        self.target.is_some()
    }

    pub(in crate::scene_editor::component_workspace) fn exit(&mut self) {
        self.target = None;
    }

    /// The brush a click at `center` makes. Shift swaps Raise and Lower.
    fn brush(&self, center: [f32; 2], invert: bool) -> TerrainBrush {
        let mode = match (self.mode, invert) {
            (TerrainBrushMode::Raise, true) => TerrainBrushMode::Lower,
            (TerrainBrushMode::Lower, true) => TerrainBrushMode::Raise,
            (TerrainBrushMode::Paint { .. }, _) => TerrainBrushMode::Paint { layer: self.layer },
            (mode, _) => mode,
        };
        TerrainBrush {
            mode,
            center,
            radius: self.radius,
            strength: match mode {
                TerrainBrushMode::Raise | TerrainBrushMode::Lower => self.strength,
                TerrainBrushMode::Smooth
                | TerrainBrushMode::Flatten
                | TerrainBrushMode::Paint { .. } => self.blend,
            },
            height: self.height,
        }
    }

    /// Read the file again when the assets have changed since it was read.
    fn sync(&mut self, root: &std::path::Path, revision: u64) {
        let Some(target) = &mut self.target else {
            return;
        };
        if target.revision == Some(revision) {
            return;
        }
        target.revision = Some(revision);
        match target
            .source
            .to_str()
            .ok_or_else(|| "Asset path must be Unicode.".to_owned())
            .and_then(|source| {
                rot_assets::read_project_terrain(root, source).map_err(|error| error.to_string())
            }) {
            Ok((terrain, _)) => {
                if self.radius <= 0.0 {
                    // A first brush sized to the terrain: an eighth of its
                    // shorter side, and never smaller than two samples.
                    let step = (terrain.size[0] / (terrain.columns - 1) as f32)
                        .max(terrain.size[1] / (terrain.rows - 1) as f32);
                    self.radius = (terrain.size[0].min(terrain.size[1]) / 8.0).max(step * 2.0);
                    self.strength = terrain.height / 10.0;
                    self.height = terrain.height / 2.0;
                }
                self.height = self.height.min(terrain.height);
                target.terrain = Some(terrain);
                target.error = None;
            }
            Err(error) => {
                target.terrain = None;
                target.error = Some(error);
            }
        }
    }

    /// The controls above the view. `layers` names the ground layers Paint
    /// can choose, the base first. Returns what was asked for and whether
    /// the pointer is over them.
    fn bar(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        busy: bool,
        problem: Option<&str>,
        layers: &[String],
    ) -> (Option<Request>, bool) {
        let mut request = None;
        let top = self
            .target
            .as_ref()
            .and_then(|target| target.terrain.as_ref())
            .map_or(*rot_assets::TERRAIN_EXTENT.end(), |terrain| terrain.height);
        let area = egui::Area::new(egui::Id::unique("terrain-sculpt-bar"))
            .order(egui::Order::Foreground)
            .fixed_pos(viewport.rect.left_top() + egui::vec2(8.0, 44.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(Text::TerrainSculpt.plain());
                        egui::ComboBox::from_id_salt("terrain-sculpt-mode")
                            .selected_text(mode_label(self.mode))
                            .show_ui(ui, |ui| {
                                for mode in TerrainBrushMode::ALL {
                                    ui.selectable_value(&mut self.mode, mode, mode_label(mode));
                                }
                            })
                            .response
                            .on_hover_text(Text::TerrainSculptHint.plain());
                        ui.label(Text::TerrainSculptRadius.plain());
                        ui.add(
                            egui::DragValue::new(&mut self.radius)
                                .speed(0.1)
                                .range(0.05..=*rot_assets::TERRAIN_EXTENT.end()),
                        );
                        ui.label(Text::TerrainSculptStrength.plain());
                        match self.mode {
                            TerrainBrushMode::Raise | TerrainBrushMode::Lower => ui.add(
                                egui::DragValue::new(&mut self.strength)
                                    .speed(0.05)
                                    .range(0.01..=top),
                            ),
                            TerrainBrushMode::Smooth
                            | TerrainBrushMode::Flatten
                            | TerrainBrushMode::Paint { .. } => ui.add(
                                egui::DragValue::new(&mut self.blend)
                                    .speed(0.01)
                                    .range(0.01..=1.0),
                            ),
                        };
                        if self.mode.paints() {
                            self.layer_choice(ui, layers);
                        }
                        if self.mode == TerrainBrushMode::Flatten {
                            ui.label(Text::TerrainSculptHeight.plain());
                            ui.add(
                                egui::DragValue::new(&mut self.height)
                                    .speed(0.05)
                                    .range(0.0..=top),
                            );
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new(Text::TerrainSculptUndo.plain()))
                            .clicked()
                        {
                            request = Some(Request::Undo);
                        }
                        if ui.button(Text::ComponentCloseEditor.plain()).clicked() {
                            request = Some(Request::Exit);
                        }
                    });
                    let problem = self
                        .target
                        .as_ref()
                        .and_then(|target| target.error.as_deref())
                        .or(problem);
                    if let Some(problem) = problem {
                        ui.colored_label(editor_theme::colors(ui).warning, problem);
                    } else {
                        ui.small(Text::TerrainSculptHint.plain());
                    }
                });
            });
        (request, area.response.contains_pointer())
    }

    /// Paint's Layer choice, named after each layer's texture file.
    fn layer_choice(&mut self, ui: &mut egui::Ui, layers: &[String]) {
        self.layer = self.layer.min(layers.len().saturating_sub(1) as u8);
        ui.label(Text::TerrainSculptLayer.plain());
        let response = egui::ComboBox::from_id_salt("terrain-sculpt-layer")
            .selected_text(
                layers
                    .get(usize::from(self.layer))
                    .map_or("", String::as_str),
            )
            .show_ui(ui, |ui| {
                for (index, name) in layers.iter().enumerate() {
                    ui.selectable_value(&mut self.layer, index as u8, name);
                }
            })
            .response;
        if layers.len() < 2 {
            response.on_hover_text(Text::TerrainSculptNoLayers.plain());
        }
    }

    /// Where the pointer's ray meets the terrain, in the terrain's own space.
    fn hit(&self, projector: Projector, cursor: egui::Pos2, world: DMat4) -> Option<[f32; 3]> {
        let terrain = self.target.as_ref()?.terrain.as_ref()?;
        let rect = projector.rect;
        let x = 2.0 * f64::from((cursor.x - rect.left()) / rect.width()) - 1.0;
        let y = 1.0 - 2.0 * f64::from((cursor.y - rect.top()) / rect.height());
        let near = projector.inverse.project_point3(DVec3::new(x, y, 0.0));
        let far = projector.inverse.project_point3(DVec3::new(x, y, 0.99));
        let inverse = world.inverse();
        if !inverse.is_finite() {
            return None;
        }
        let origin = inverse.transform_point3(near);
        let direction = inverse.transform_vector3(far - near);
        terrain.ray_hit(
            origin.to_array().map(|value| value as f32),
            direction.to_array().map(|value| value as f32),
        )
    }

    /// A ring on the ground at the brush's rim and a dot at its centre.
    fn ring(&self, ui: &egui::Ui, projector: Projector, world: DMat4, center: [f32; 3]) {
        let Some(terrain) = self.target.as_ref().and_then(|t| t.terrain.as_ref()) else {
            return;
        };
        let painter = ui.painter().with_clip_rect(projector.rect);
        let color = editor_theme::colors(ui).accent;
        let point = |index: usize| {
            let angle = index as f32 / RING_SEGMENTS as f32 * std::f32::consts::TAU;
            let (x, z) = (
                center[0] + self.radius * angle.cos(),
                center[2] + self.radius * angle.sin(),
            );
            // Off the terrain's edge the ring stays at the centre's height.
            let y = terrain.height_at_point(x, z).unwrap_or(center[1]);
            world.transform_point3(DVec3::new(f64::from(x), f64::from(y), f64::from(z)))
        };
        for index in 0..RING_SEGMENTS {
            if let Some(points) = projected_segment(projector, point(index), point(index + 1)) {
                painter.line_segment(points, egui::Stroke::new(3.5, egui::Color32::BLACK));
                painter.line_segment(points, egui::Stroke::new(1.5, color));
            }
        }
        let middle = world.transform_point3(DVec3::from_array(center.map(f64::from)));
        if let Some((pixel, _)) = projector.screen(middle) {
            painter.circle_filled(pixel, 4.0, egui::Color32::BLACK);
            painter.circle_filled(pixel, 2.5, color);
        }
    }
}

impl ComponentWorkspace {
    /// The selected object and the terrain mesh asset it shows.
    fn sculpt_target(&self) -> Option<(String, String, PathBuf)> {
        let object = self
            .selected_index
            .and_then(|index| self.session.scene().objects.get(index))?;
        let asset = shown_mesh(object)?;
        let source = self.terrain_source(asset)?;
        Some((object.id.clone(), asset.to_owned(), source))
    }

    /// The ground layers of the selected terrain's material, the base first,
    /// each named after its texture file.
    fn paint_layer_names(&self) -> Vec<String> {
        let scene = self.session.scene();
        let material = self
            .selected_index
            .and_then(|index| scene.objects.get(index))
            .and_then(shown_renderer)
            .and_then(|(_, material)| scene.materials.get(material?));
        let name = |id: &str| {
            self.assets
                .as_ref()
                .and_then(|store| store.asset_info(id))
                .map_or(id, |info| {
                    info.source.rsplit('/').next().unwrap_or(&info.source)
                })
                .to_owned()
        };
        let base = material
            .and_then(|material| material.base_color_texture.as_deref())
            .map_or_else(|| Text::TerrainSculptBaseLayer.plain().to_owned(), name);
        std::iter::once(base)
            .chain(
                material
                    .into_iter()
                    .flat_map(|material| &material.terrain_layers)
                    .map(|id| name(id)),
            )
            .collect()
    }

    pub(in crate::scene_editor::component_workspace) fn can_sculpt_terrain(&self) -> bool {
        !self.runtime.in_play_mode()
            && self.scene_view_active()
            && self.current_animation_preview().is_none()
            && self.sculpt_target().is_some()
    }

    /// Turn the brush on for the selected terrain, or off.
    pub(in crate::scene_editor::component_workspace) fn toggle_terrain_tool(&mut self) {
        if self.terrain_tool.active() {
            self.terrain_tool.exit();
        } else if !self.can_sculpt_terrain() {
            self.error = Some(Text::TerrainSculptNeedsTerrain.plain().into());
        } else if let Some((object, asset, source)) = self.sculpt_target() {
            self.transform_tool.cancel_surface();
            self.collider_tool.exit();
            self.transform_tool.enabled = false;
            self.terrain_tool.target = Some(Target {
                object,
                asset,
                source,
                terrain: None,
                revision: None,
                error: None,
            });
        }
    }

    /// Draw the brush and its controls. Returns whether the tool owns clicks
    /// in the view this frame.
    pub(in crate::scene_editor::component_workspace) fn draw_terrain_tool(
        &mut self,
        ui: &egui::Ui,
        viewport: &ViewportInteraction,
        blocked: bool,
    ) -> bool {
        let Some(target) = &self.terrain_tool.target else {
            return false;
        };
        // The tool lasts while the same object shows the same terrain.
        let still = self
            .sculpt_target()
            .is_some_and(|(object, asset, _)| object == target.object && asset == target.asset);
        let index = self.selected_index;
        let world = index.and_then(|index| {
            let matrices = self.session.scene().world_matrices().ok()?;
            matrices.get(index).copied()
        });
        let (Some(world), true, false) = (world, still, self.runtime.in_play_mode()) else {
            self.terrain_tool.exit();
            return false;
        };
        if let Some(store) = &self.assets {
            let (root, revision) = (store.root().to_owned(), store.revision());
            self.terrain_tool.sync(&root, revision);
        }
        let busy = blocked || self.asset_import.is_some() || self.ai_asset_write.is_some();
        let problem = self.asset_import_error.clone();
        let layers = self.paint_layer_names();
        let (mut request, over_bar) =
            self.terrain_tool
                .bar(ui, viewport, busy, problem.as_deref(), &layers);
        let (cursor, escape, shift) = ui.input(|input| {
            (
                input.pointer.hover_pos(),
                input.key_pressed(egui::Key::Escape),
                input.modifiers.shift,
            )
        });
        if escape && !ui.ctx().egui_wants_keyboard_input() {
            request = Some(Request::Exit);
        }
        let projector = Projector::new(viewport);
        let hit = cursor
            .filter(|point| !over_bar && viewport.rect.contains(*point))
            .and_then(|point| self.terrain_tool.hit(projector, point, world));
        if let Some(hit) = hit {
            self.terrain_tool.ring(ui, projector, world, hit);
            if request.is_none() && !busy && viewport.response.clicked() {
                request = Some(Request::Stamp(
                    self.terrain_tool.brush([hit[0], hit[2]], shift),
                ));
            }
        }
        let source = self
            .terrain_tool
            .target
            .as_ref()
            .map(|target| target.source.clone());
        let catalog = self.assets.as_ref().map(|store| store.state_identity());
        match (request, source, catalog) {
            (Some(Request::Exit), ..) => self.terrain_tool.exit(),
            (Some(Request::Stamp(brush)), Some(source), Some(catalog)) => {
                self.submit_asset_action(catalog, FileAction::SculptTerrain { source, brush });
            }
            (Some(Request::Undo), Some(source), Some(catalog)) => {
                self.submit_asset_action(catalog, FileAction::UndoTerrain(source));
            }
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_swaps_raise_and_lower_and_blend_modes_use_the_blend() {
        let mut tool = Tool {
            radius: 3.0,
            strength: 2.0,
            blend: 0.25,
            height: 4.0,
            ..Default::default()
        };
        let raise = tool.brush([1.0, -2.0], false);
        assert_eq!(
            (raise.mode, raise.center, raise.radius, raise.strength),
            (TerrainBrushMode::Raise, [1.0, -2.0], 3.0, 2.0)
        );
        assert_eq!(tool.brush([0.0, 0.0], true).mode, TerrainBrushMode::Lower);
        tool.mode = TerrainBrushMode::Lower;
        assert_eq!(tool.brush([0.0, 0.0], true).mode, TerrainBrushMode::Raise);
        tool.mode = TerrainBrushMode::Flatten;
        let flat = tool.brush([0.0, 0.0], true);
        assert_eq!(
            (flat.mode, flat.strength, flat.height),
            (TerrainBrushMode::Flatten, 0.25, 4.0)
        );
        tool.mode = TerrainBrushMode::Smooth;
        assert_eq!(tool.brush([0.0, 0.0], false).strength, 0.25);
        assert!(tool.brush([0.0, 0.0], false).validate().is_ok());
        // Paint brushes the chosen layer with the blend; Shift changes nothing.
        tool.mode = TerrainBrushMode::Paint { layer: 0 };
        tool.layer = 2;
        let paint = tool.brush([0.0, 0.0], true);
        assert_eq!(
            (paint.mode, paint.strength),
            (TerrainBrushMode::Paint { layer: 2 }, 0.25)
        );
        assert!(paint.validate().is_ok());
    }

    #[test]
    fn the_first_brush_is_sized_to_the_terrain_it_reads() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Assets")).unwrap();
        let terrain = Terrain {
            size: [64.0, 32.0],
            height: 8.0,
            columns: 65,
            rows: 33,
            heights: vec![0; 65 * 33],
            weights: None,
        };
        std::fs::write(
            dir.path().join("Assets/Hills.terrain"),
            terrain.to_bytes().unwrap(),
        )
        .unwrap();
        let mut tool = Tool {
            target: Some(Target {
                object: "ground".into(),
                asset: "hills".into(),
                source: "Assets/Hills.terrain".into(),
                terrain: None,
                revision: None,
                error: None,
            }),
            ..Default::default()
        };
        tool.sync(dir.path(), 3);
        assert_eq!(tool.target.as_ref().unwrap().terrain, Some(terrain));
        assert_eq!((tool.radius, tool.strength, tool.height), (4.0, 0.8, 4.0));
        // The same revision is not read again; a new one is, and a missing
        // file is reported instead of keeping stale heights.
        std::fs::remove_file(dir.path().join("Assets/Hills.terrain")).unwrap();
        tool.sync(dir.path(), 3);
        assert!(tool.target.as_ref().unwrap().terrain.is_some());
        tool.sync(dir.path(), 4);
        let target = tool.target.as_ref().unwrap();
        assert!(target.terrain.is_none() && target.error.is_some());
        assert_eq!(tool.radius, 4.0, "the creator's brush is kept");
    }

    #[test]
    fn a_pointer_ray_lands_on_the_terrain_under_it() {
        let terrain = Terrain {
            size: [16.0, 16.0],
            height: 10.0,
            columns: 9,
            rows: 9,
            heights: vec![u16::MAX / 2; 81],
            weights: None,
        };
        let tool = Tool {
            target: Some(Target {
                object: "ground".into(),
                asset: "hills".into(),
                source: "Assets/Hills.terrain".into(),
                terrain: Some(terrain),
                revision: Some(1),
                error: None,
            }),
            ..Default::default()
        };
        // Looking straight down from 30 up at the point (2, -3) of an object
        // moved to (100, 0, 50): the centre of the view is that point.
        let world = DMat4::from_translation(DVec3::new(100.0, 0.0, 50.0));
        let eye = DVec3::new(102.0, 30.0, 47.0);
        let view = DMat4::look_at_rh(eye, eye - DVec3::Y, DVec3::NEG_Z);
        let projection = DMat4::perspective_rh(1.0, 1.0, 0.1, 500.0);
        let matrix = projection * view;
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(400.0, 400.0));
        let projector = Projector {
            matrix,
            inverse: matrix.inverse(),
            rect,
        };
        let hit = tool.hit(projector, rect.center(), world).unwrap();
        assert!(
            (hit[0] - 2.0).abs() < 0.02
                && (hit[1] - 5.0).abs() < 0.02
                && (hit[2] + 3.0).abs() < 0.02,
            "{hit:?}"
        );
        // A pointer toward the corner of the view misses the 16-unit square.
        let wide = DMat4::perspective_rh(2.6, 1.0, 0.1, 500.0) * view;
        let projector = Projector {
            matrix: wide,
            inverse: wide.inverse(),
            rect,
        };
        assert!(tool.hit(projector, rect.left_top(), world).is_none());
    }
}

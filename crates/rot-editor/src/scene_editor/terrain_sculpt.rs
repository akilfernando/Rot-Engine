//! Scene view brush for the selected object's terrain. Holding the button
//! and dragging stamps the tool's own copy of the heights, which the Scene
//! view shows at once; release queues the whole stroke with the asset
//! worker, which rewrites and reimports the file. The written stroke is one
//! step on Edit > Undo.
use super::super::terrain_pictures::{chooser, Choice};
use super::super::terrain_shape_rows::{erosion_rows, noise_rows, stamp_rows};
use super::{ComponentWorkspace, Projector};
use crate::{
    editor_theme,
    scene_editor::project_assets::{StampPicture, TerrainEdit},
    strings::Text,
    ui_kit::tokens::SPACE_S,
};
use eframe::egui;
use egui::AtomExt as _;
use glam::{DMat4, DVec3};
use rot_assets::{
    Mesh, Terrain, TerrainBrush, TerrainBrushMode, TerrainErosion, TerrainJoin, TerrainNoise,
    TerrainPicture, TerrainStamp,
};
use rot_render::ViewportInteraction;
use rot_scene::component_scene::{Component, Geometry, ObjectNode};
use std::{path::PathBuf, sync::Arc};

#[path = "terrain_stroke.rs"]
mod stroke;
use stroke::Stroke;

pub(in crate::scene_editor::component_workspace) struct Tool {
    target: Option<Target>,
    mode: TerrainBrushMode,
    radius: f32,
    /// Units of height for Raise, Lower and Noise, which build up.
    strength: f32,
    /// Units of height for Stamp, which is pressed once.
    stamp_height: f32,
    /// 0 to 1 for Smooth, Flatten, Paint and Erode. Hole has no strength.
    blend: f32,
    /// The height Flatten moves toward.
    height: f32,
    /// The ground layer Paint brushes on: 0 is the base.
    layer: u8,
    noise: TerrainNoise,
    stamp: TerrainStamp,
    erosion: TerrainErosion,
    /// The picture Stamp presses, and the pixels once they are read.
    choice: Choice,
    picture: Option<Arc<TerrainPicture>>,
    /// The ground as it was before the stamp that is being dragged.
    unstamped: Option<Terrain>,
    /// The drag in progress, and whether Shift began it.
    stroke: Option<(Stroke, bool)>,
    /// The sculpted copy's mesh, shown in place of the file's while a stroke
    /// is held.
    preview: Option<Arc<Mesh>>,
    /// The last ground a preview was made of, and its mesh: the next one is
    /// made from these and the rows that differ.
    made: Option<(Terrain, Arc<Mesh>)>,
    /// A mesh asset whose shown mesh must go back to the imported one.
    revert: Option<String>,
    /// A mesh asset whose stroke the asset worker is writing.
    committed: Option<String>,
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
            stamp_height: 0.0,
            blend: 0.5,
            height: 0.0,
            layer: 0,
            noise: TerrainNoise::DEFAULT,
            stamp: TerrainStamp::DEFAULT,
            erosion: TerrainErosion::DEFAULT,
            choice: Choice::default(),
            picture: None,
            unstamped: None,
            stroke: None,
            preview: None,
            made: None,
            revert: None,
            committed: None,
        }
    }
}

enum Request {
    Exit,
}

fn mode_label(mode: TerrainBrushMode) -> &'static str {
    match mode {
        TerrainBrushMode::Raise => Text::TerrainSculptRaise,
        TerrainBrushMode::Lower => Text::TerrainSculptLower,
        TerrainBrushMode::Smooth => Text::TerrainSculptSmooth,
        TerrainBrushMode::Flatten => Text::TerrainSculptFlatten,
        TerrainBrushMode::Paint { .. } => Text::TerrainSculptPaint,
        TerrainBrushMode::Hole { .. } => Text::TerrainSculptHole,
        TerrainBrushMode::Noise(_) => Text::TerrainSculptNoise,
        TerrainBrushMode::Stamp(_) => Text::TerrainSculptStamp,
        TerrainBrushMode::Erode(_) => Text::TerrainSculptErode,
    }
    .plain()
}

/// What the brush does with the pointer and Shift.
fn mode_hint(mode: TerrainBrushMode) -> &'static str {
    match mode {
        TerrainBrushMode::Hole { .. } => Text::TerrainSculptHoleHint,
        TerrainBrushMode::Stamp(_) => Text::TerrainSculptStampHint,
        TerrainBrushMode::Noise(_) | TerrainBrushMode::Erode(_) => Text::TerrainSculptShapeHint,
        _ => Text::TerrainSculptHint,
    }
    .plain()
}

fn is_stamp(mode: TerrainBrushMode) -> bool {
    matches!(mode, TerrainBrushMode::Stamp(_))
}

/// The size and turn a stamp gets when its picture's right side is dragged
/// to `reach` from its middle. `None` when that is less than one sample.
fn dragged_stamp(reach: [f32; 2], step: f32) -> Option<(f32, f32)> {
    let radius = reach[0].hypot(reach[1]);
    (radius >= step).then(|| (radius, (-reach[1]).atan2(reach[0]).to_degrees()))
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
pub(in crate::scene_editor::component_workspace) fn shown_mesh(
    object: &ObjectNode,
) -> Option<&str> {
    shown_renderer(object).map(|(asset, _)| asset)
}

impl Tool {
    pub(in crate::scene_editor::component_workspace) fn active(&self) -> bool {
        self.target.is_some()
    }

    /// Put the brush away. A stroke in progress is dropped.
    pub(in crate::scene_editor::component_workspace) fn exit(&mut self) {
        self.cancel_stroke();
        self.target = None;
        self.made = None;
    }

    /// A stroke is held: the brush owns the pointer until release.
    pub(in crate::scene_editor::component_workspace) fn stroking(&self) -> bool {
        self.stroke.is_some()
    }

    /// Start a stroke with a stamp at `center` on the tool's copy. Returns
    /// whether the copy changed.
    fn press(&mut self, center: [f32; 2], invert: bool, now: f64) -> bool {
        let brush = self.brush(center, invert);
        if self.stroke.is_some() || brush.validate().is_err() {
            return false;
        }
        if is_stamp(brush.mode) {
            if self.picture.is_none() {
                return false;
            }
            self.unstamped = self
                .target
                .as_ref()
                .and_then(|target| target.terrain.clone());
        }
        self.stroke = Some((Stroke::begin(brush, now), invert));
        self.stamp_copy(&brush)
    }

    /// The held pointer is over `center`: stamp there when the stroke takes
    /// it. Returns whether the copy changed.
    fn drag(&mut self, center: [f32; 2], now: f64) -> bool {
        let Some(invert) = self.stroke.as_ref().map(|(_, invert)| *invert) else {
            return false;
        };
        if is_stamp(self.mode) {
            return self.drag_stamp(center, invert);
        }
        let brush = self.brush(center, invert);
        match self
            .stroke
            .as_mut()
            .and_then(|(stroke, _)| stroke.follow(brush, now))
        {
            Some(brush) => self.stamp_copy(&brush),
            None => false,
        }
    }

    /// The pointer pulls the stamp's right side: its distance is the size
    /// and its direction the turn. The next click starts with both.
    fn drag_stamp(&mut self, pointer: [f32; 2], invert: bool) -> bool {
        let (Some(anchor), Some(unstamped)) = (
            self.stroke.as_ref().and_then(|(stroke, _)| stroke.first()),
            &self.unstamped,
        ) else {
            return false;
        };
        let step = (unstamped.size[0] / (unstamped.columns - 1) as f32)
            .max(unstamped.size[1] / (unstamped.rows - 1) as f32);
        let reach = [pointer[0] - anchor.center[0], pointer[1] - anchor.center[1]];
        let Some((radius, turn)) = dragged_stamp(reach, step) else {
            return false;
        };
        if (self.radius, self.stamp.turn) == (radius, turn) {
            return false;
        }
        (self.radius, self.stamp.turn) = (radius, turn);
        let brush = self.brush(anchor.center, invert);
        if let (Some(target), Some((stroke, _))) = (&mut self.target, &mut self.stroke) {
            target.terrain = Some(unstamped.clone());
            stroke.replace(brush);
        }
        self.stamp_copy(&brush)
    }

    /// Whether the stroke holds as many stamps as one write takes.
    fn stroke_full(&self) -> bool {
        self.stroke
            .as_ref()
            .is_some_and(|(stroke, _)| stroke.full())
    }

    pub(in crate::scene_editor::component_workspace) fn object(&self) -> Option<&str> {
        Some(self.target.as_ref()?.object.as_str())
    }

    /// Where the stamp that is being dragged stands.
    fn anchor(&self) -> Option<[f32; 2]> {
        self.unstamped.as_ref()?;
        Some(self.stroke.as_ref()?.0.first()?.center)
    }

    /// End the stroke and hand over its stamps, in order.
    fn release(&mut self) -> Option<Vec<TerrainBrush>> {
        let (stroke, _) = self.stroke.take()?;
        self.preview = None;
        self.unstamped = None;
        Some(stroke.finish())
    }

    /// Drop the stroke: its stamps are never written, the copy is read
    /// from the file again and the Scene view goes back to the imported mesh.
    fn cancel_stroke(&mut self) -> bool {
        if self.stroke.take().is_none() {
            return false;
        }
        self.preview = None;
        self.unstamped = None;
        self.forget_copy();
        true
    }

    /// Read the copy from the file again at the next frame.
    pub(in crate::scene_editor::component_workspace) fn reread(&mut self) {
        if let Some(target) = &mut self.target {
            target.revision = None;
        }
    }

    /// Read the copy from the file at the next frame, and show the imported
    /// mesh again.
    fn forget_copy(&mut self) {
        if let Some(target) = &mut self.target {
            target.revision = None;
            self.revert = Some(target.asset.clone());
        }
    }

    /// Apply a stamp to the copy and bring the mesh the view shows up to it.
    fn stamp_copy(&mut self, brush: &TerrainBrush) -> bool {
        let Some(terrain) = self
            .target
            .as_mut()
            .and_then(|target| target.terrain.as_mut())
        else {
            return false;
        };
        if !terrain
            .sculpt_with(brush, self.picture.as_deref())
            .unwrap_or(false)
        {
            return false;
        }
        let mesh = match self.made.take() {
            Some((before, mesh)) => terrain.remesh(&before, Arc::unwrap_or_clone(mesh)),
            None => terrain.to_mesh(),
        };
        match mesh {
            Ok(mesh) => {
                let mesh = Arc::new(mesh);
                self.made = Some((terrain.clone(), mesh.clone()));
                self.preview = Some(mesh);
            }
            Err(error) => {
                if let Some(target) = &mut self.target {
                    target.error = Some(error.to_string());
                }
            }
        }
        true
    }

    /// The mesh asset and the mesh to show for it while a stroke is held.
    fn shown_preview(&self) -> Option<(&str, &Arc<Mesh>)> {
        self.stroke.as_ref()?;
        Some((self.target.as_ref()?.asset.as_str(), self.preview.as_ref()?))
    }

    /// The brush a click at `center` makes. Shift swaps Raise and Lower,
    /// fills holes instead of cutting them, and turns a stamp upside down.
    fn brush(&self, center: [f32; 2], invert: bool) -> TerrainBrush {
        let mode = match (self.mode, invert) {
            (TerrainBrushMode::Raise, true) => TerrainBrushMode::Lower,
            (TerrainBrushMode::Lower, true) => TerrainBrushMode::Raise,
            (TerrainBrushMode::Paint { .. }, _) => TerrainBrushMode::Paint { layer: self.layer },
            (TerrainBrushMode::Hole { .. }, fill) => TerrainBrushMode::Hole { fill },
            (TerrainBrushMode::Noise(_), _) => TerrainBrushMode::Noise(self.noise),
            (TerrainBrushMode::Erode(_), _) => TerrainBrushMode::Erode(self.erosion),
            (TerrainBrushMode::Stamp(_), invert) => TerrainBrushMode::Stamp(TerrainStamp {
                join: match (self.stamp.join, invert) {
                    (TerrainJoin::Add, true) => TerrainJoin::Subtract,
                    (TerrainJoin::Subtract, true) => TerrainJoin::Add,
                    (TerrainJoin::Highest, true) => TerrainJoin::Lowest,
                    (TerrainJoin::Lowest, true) => TerrainJoin::Highest,
                    (join, false) => join,
                },
                ..self.stamp
            }),
            (mode, _) => mode,
        };
        TerrainBrush {
            mode,
            center,
            radius: self.radius,
            strength: match mode {
                TerrainBrushMode::Raise | TerrainBrushMode::Lower | TerrainBrushMode::Noise(_) => {
                    self.strength
                }
                TerrainBrushMode::Stamp(_) => self.stamp_height,
                TerrainBrushMode::Smooth
                | TerrainBrushMode::Flatten
                | TerrainBrushMode::Paint { .. }
                | TerrainBrushMode::Erode(_) => self.blend,
                // Whole squares: no strength to choose.
                TerrainBrushMode::Hole { .. } => 1.0,
            },
            height: self.height,
        }
    }

    /// Read the file again when the assets have changed since it was read.
    fn sync(&mut self, root: &std::path::Path, revision: u64) {
        let Some(target) = &mut self.target else {
            return;
        };
        // A held stroke keeps the copy it is stamping.
        if target.revision == Some(revision) || self.stroke.is_some() {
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
                    self.stamp_height = terrain.height / 2.0;
                    self.noise.size = (self.radius * 2.0).min(*rot_assets::TERRAIN_EXTENT.end());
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

    /// The controls along the bottom of the view. `layers` names the ground layers Paint
    /// can choose, the base first.
    fn bar(
        &mut self,
        ui: &egui::Ui,
        viewport: egui::Rect,
        problem: Option<&str>,
        layers: &[String],
        store: Option<&rot_assets::AssetStore>,
    ) -> egui::InnerResponse<Option<Request>> {
        let top = self
            .target
            .as_ref()
            .and_then(|target| target.terrain.as_ref())
            .map_or(*rot_assets::TERRAIN_EXTENT.end(), |terrain| terrain.height);
        let bounds = viewport.shrink(SPACE_S);
        egui::Area::new(egui::Id::unique("terrain-sculpt-bar"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::LEFT_BOTTOM, egui::Vec2::ZERO)
            .constrain_to(bounds)
            .default_width(bounds.width())
            .show(ui.ctx(), |ui| {
                ui.set_max_width(bounds.width());
                let mut request = None;
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(Text::TerrainSculpt.plain());
                        let mode = egui::ComboBox::from_id_salt("terrain-sculpt-mode")
                            .selected_text(mode_label(self.mode))
                            .show_ui(ui, |ui| {
                                for mode in TerrainBrushMode::ALL {
                                    ui.selectable_value(&mut self.mode, mode, mode_label(mode));
                                }
                            })
                            .response
                            .on_hover_text(mode_hint(self.mode));
                        mode.widget_info(|| {
                            egui::WidgetInfo::labeled(
                                egui::Role::ComboBox,
                                mode.enabled(),
                                mode_label(self.mode),
                            )
                        });
                        ui.add(
                            egui::DragValue::new(&mut self.radius)
                                .speed(0.1)
                                .range(0.05..=*rot_assets::TERRAIN_EXTENT.end())
                                .prefix((Text::TerrainSculptRadius.plain(), " ")),
                        );
                        let strength = match self.mode {
                            TerrainBrushMode::Raise
                            | TerrainBrushMode::Lower
                            | TerrainBrushMode::Noise(_) => Some((&mut self.strength, 0.05, top)),
                            TerrainBrushMode::Stamp(_) => Some((&mut self.stamp_height, 0.05, top)),
                            TerrainBrushMode::Smooth
                            | TerrainBrushMode::Flatten
                            | TerrainBrushMode::Paint { .. }
                            | TerrainBrushMode::Erode(_) => Some((&mut self.blend, 0.01, 1.0)),
                            TerrainBrushMode::Hole { .. } => None,
                        };
                        if let Some((strength, speed, most)) = strength {
                            ui.add(
                                egui::DragValue::new(strength)
                                    .speed(speed)
                                    .range(0.01..=most)
                                    .prefix((Text::TerrainSculptStrength.plain(), " ")),
                            );
                        }
                        if self.mode.paints() {
                            self.layer_choice(ui, layers);
                        }
                        if self.mode == TerrainBrushMode::Flatten {
                            ui.add(
                                egui::DragValue::new(&mut self.height)
                                    .speed(0.05)
                                    .range(0.0..=top)
                                    .prefix((Text::TerrainSculptHeight.plain(), " ")),
                            );
                        }
                        if is_stamp(self.mode) {
                            chooser(ui, &mut self.choice, store);
                        }
                        if self.mode.shapes() {
                            self.shape_settings(ui);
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
                        ui.small(mode_hint(self.mode));
                    }
                });
                request
            })
    }

    /// A menu with the rest of what Noise, Stamp and Erode can be told.
    fn shape_settings(&mut self, ui: &mut egui::Ui) {
        use egui::containers::menu::{MenuButton, MenuConfig};
        let keep_open =
            MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        MenuButton::new(Text::TerrainSculptSettings.plain())
            .config(keep_open)
            .ui(ui, |ui| {
                ui.set_width(260.0);
                match self.mode {
                    TerrainBrushMode::Noise(_) => noise_rows(ui, &mut self.noise),
                    TerrainBrushMode::Stamp(_) => stamp_rows(ui, &mut self.stamp),
                    _ => erosion_rows(ui, &mut self.erosion),
                }
            })
            .0
            .on_hover_text(Text::TerrainSculptSettingsTip.plain());
    }

    /// Paint's Layer choice, named after each layer's texture file.
    fn layer_choice(&mut self, ui: &mut egui::Ui, layers: &[String]) {
        self.layer = self.layer.min(layers.len().saturating_sub(1) as u8);
        let selected = layers
            .get(usize::from(self.layer))
            .map_or("", String::as_str);
        let response = egui::ComboBox::from_id_salt("terrain-sculpt-layer")
            .truncate()
            .selected_text((
                Text::TerrainSculptLayer.plain(),
                selected
                    .atom_max_width(ui.spacing().combo_width)
                    .atom_shrink(true),
            ))
            .show_ui(ui, |ui| {
                for (index, name) in layers.iter().enumerate() {
                    ui.selectable_value(&mut self.layer, index as u8, name);
                }
            })
            .response;
        if layers.len() < 2 {
            response.on_hover_text(Text::TerrainSculptNoLayers.plain());
        } else {
            response.on_hover_text(selected);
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
        super::draw_terrain_brush_ring(ui, projector, world, center, self.radius, |x, z| {
            terrain.height_at_point(x, z)
        });
    }
}

impl ComponentWorkspace {
    /// The selected object and the terrain mesh asset it shows.
    pub(in crate::scene_editor::component_workspace) fn sculpt_target(
        &self,
    ) -> Option<(String, String, PathBuf)> {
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
        self.selected_index
            .and_then(|index| self.session.scene().objects.get(index))
            .map_or_else(Vec::new, |object| self.ground_layer_names(object))
    }

    /// The ground layers of the material an object shows a terrain with.
    pub(in crate::scene_editor::component_workspace) fn ground_layer_names(
        &self,
        object: &ObjectNode,
    ) -> Vec<String> {
        let scene = self.session.scene();
        let material =
            shown_renderer(object).and_then(|(_, material)| scene.materials.get(material?));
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
            self.close_terrain_shape();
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
        let busy = blocked || self.asset_worker_busy() || self.ai_asset_write.is_some();
        let mut problem = self.asset_import_error.clone();
        if is_stamp(self.terrain_tool.mode) && !self.terrain_tool.stroking() {
            let picture = self.terrain_pictures.get(
                &self.terrain_tool.choice,
                self.assets.as_ref(),
                ui.ctx(),
            );
            self.terrain_tool.picture = match picture {
                Some(Ok(picture)) => Some(picture),
                Some(Err(error)) => {
                    problem = Some(error);
                    None
                }
                None => None,
            };
        }
        let layers = self.paint_layer_names();
        // An open list or menu takes the click and the Escape that close it.
        let popup = egui::Popup::is_any_open(ui.ctx());
        let bar = self.terrain_tool.bar(
            ui,
            viewport.rect,
            problem.as_deref(),
            &layers,
            self.assets.as_ref(),
        );
        let mut request = bar.inner;
        let over_bar = bar.response.contains_pointer();
        let (cursor, escape, shift, pressed, held, alt, unfocused, now) = ui.input(|input| {
            (
                input.pointer.hover_pos(),
                input.key_pressed(egui::Key::Escape),
                input.modifiers.shift,
                input.pointer.primary_pressed(),
                input.pointer.primary_down(),
                input.modifiers.alt,
                // The window losing focus, not a window that never had it:
                // a hidden test window has no focus but still gets events.
                input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::WindowFocused(false))),
                input.time,
            )
        });
        if escape && !popup && !ui.ctx().egui_wants_keyboard_input() {
            // Escape drops a held stroke, or puts the brush away.
            if !self.cancel_terrain_stroke() {
                request = Some(Request::Exit);
            }
        }
        if unfocused {
            self.cancel_terrain_stroke();
        }
        let projector = Projector::new(viewport);
        let hit = cursor
            .filter(|point| !over_bar && viewport.rect.contains(*point))
            .and_then(|point| self.terrain_tool.hit(projector, point, world));
        if let Some(hit) = hit {
            let center = [hit[0], hit[2]];
            if self.terrain_tool.stroking() {
                if held {
                    self.drag_terrain_stroke(center, now);
                }
            } else if pressed
                && !popup
                && viewport.response.hovered()
                && request.is_none()
                && !busy
                && !alt
            {
                self.begin_terrain_stroke(center, shift, now);
            }
            // A dragged stamp keeps its middle; the ring stays with it.
            let hit = match self.terrain_tool.anchor() {
                Some([x, z]) => [x, hit[1], z],
                None => hit,
            };
            self.terrain_tool.ring(ui, projector, world, hit);
        }
        if self.terrain_tool.stroking() {
            if !held || self.terrain_tool.stroke_full() {
                self.finish_terrain_stroke();
            } else {
                // Raise, Lower and Smooth keep stamping while held still.
                ui.ctx().request_repaint();
            }
        }
        if let Some(Request::Exit) = request {
            self.terrain_tool.exit();
        }
        true
    }

    /// Show the stroke's mesh at once in place of the imported one.
    fn show_terrain_preview(&mut self) {
        if let Some((asset, mesh)) = self.terrain_tool.shown_preview() {
            if !self
                .meshes
                .get(asset)
                .is_some_and(|shown| Arc::ptr_eq(shown, mesh))
            {
                self.meshes.insert(asset.to_owned(), Arc::clone(mesh));
                self.ground_preview();
            }
        }
    }

    /// Keep a held stroke's mesh on screen when an asset snapshot arrives,
    /// and put the imported mesh back once a stroke is dropped or failed.
    pub(in crate::scene_editor::component_workspace) fn terrain_preview_frame(&mut self) {
        self.show_terrain_preview();
        if let Some(asset) = self.terrain_tool.revert.take() {
            self.show_imported_terrain(&asset);
        }
        self.terrain_shape_preview_frame();
    }

    /// Show the mesh of the file as it is imported.
    pub(in crate::scene_editor::component_workspace) fn show_imported_terrain(
        &mut self,
        asset: &str,
    ) {
        let imported = self
            .assets
            .as_ref()
            .and_then(|store| store.mesh_snapshots().remove(asset));
        if let Some(mesh) = imported {
            self.meshes.insert(asset.to_owned(), mesh);
            self.ground_preview();
        }
    }

    /// The button went down over the terrain: the first stamp of a stroke.
    fn begin_terrain_stroke(&mut self, center: [f32; 2], invert: bool, now: f64) {
        if self.terrain_tool.press(center, invert, now) {
            self.show_terrain_preview();
        }
    }

    /// The held pointer moved to `center`, or stayed there.
    fn drag_terrain_stroke(&mut self, center: [f32; 2], now: f64) {
        if self.terrain_tool.drag(center, now) {
            self.show_terrain_preview();
        }
    }

    /// Drop a held stroke. Returns whether one was held.
    pub(in crate::scene_editor::component_workspace) fn cancel_terrain_stroke(&mut self) -> bool {
        let dropped = self.terrain_tool.cancel_stroke();
        if dropped {
            self.terrain_preview_frame();
        }
        dropped
    }

    /// The button is up, or the stroke is full: write its stamps with one
    /// file write, which becomes one Undo step when the worker reports it.
    /// The preview stays until the reimported mesh arrives.
    fn finish_terrain_stroke(&mut self) {
        let Some(brushes) = self.terrain_tool.release() else {
            return;
        };
        let target = self
            .terrain_tool
            .target
            .as_ref()
            .map(|target| (target.asset.clone(), target.source.clone()));
        let catalog = self.assets.as_ref().map(|store| store.state_identity());
        let (Some((asset, source)), Some(catalog)) = (target, catalog) else {
            self.terrain_tool.forget_copy();
            self.terrain_preview_frame();
            return;
        };
        let queued = self.asset_import.is_none();
        let picture = brushes
            .iter()
            .any(|brush| is_stamp(brush.mode))
            .then(|| self.terrain_tool.picture.clone())
            .flatten()
            .map(StampPicture::Ready);
        self.submit_terrain_edit(
            catalog,
            TerrainEdit::Sculpt {
                source,
                brushes,
                picture,
            },
        );
        if queued && self.asset_import.is_some() {
            self.terrain_tool.committed = Some(asset);
        } else {
            self.terrain_tool.forget_copy();
            self.terrain_preview_frame();
        }
    }

    /// The asset worker answered a stroke. On failure the copy is read
    /// again and the imported mesh shown; on success the new snapshot
    /// brings the written mesh.
    pub(in crate::scene_editor::component_workspace) fn settle_terrain_stroke(
        &mut self,
        errors: &[String],
    ) {
        let Some(asset) = self.terrain_tool.committed.take() else {
            return;
        };
        if let Some(target) = &mut self.terrain_tool.target {
            target.revision = None;
        }
        if !errors.is_empty() {
            self.terrain_tool.revert = Some(asset);
            self.terrain_preview_frame();
        }
    }
}

#[cfg(test)]
#[path = "terrain_sculpt_shape_tests.rs"]
mod shape_tests;

#[cfg(test)]
mod tests {
    use super::super::super::terrain_pictures::Shipped;
    use super::*;

    #[test]
    fn paint_bar_wraps_inside_the_scene_when_the_dock_narrows() {
        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        let mut tool = Tool {
            mode: TerrainBrushMode::Paint { layer: 1 },
            layer: 1,
            ..Default::default()
        };
        let layers = [
            "Grass.png".to_owned(),
            format!("{} Rock.png", "Very Long Texture Name ".repeat(6)),
        ];
        let mut layout = |width| {
            let viewport =
                egui::Rect::from_min_size(egui::pos2(200.0, 80.0), egui::vec2(width, 500.0));
            let mut bar = egui::Rect::NOTHING;
            for _ in 0..2 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1280.0, 800.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        bar = tool.bar(ui, viewport, None, &layers, None).response.rect;
                    },
                );
                output.textures_delta.clear();
            }
            // The first pass measures the area before egui settles its anchor.
            assert!(viewport.contains_rect(bar), "{viewport:?} clips {bar:?}");
            assert!(
                (bar.bottom() - (viewport.bottom() - SPACE_S)).abs() <= 0.5,
                "terrain controls should sit below the viewport's view controls: {bar:?}"
            );
            bar
        };
        let wide = layout(880.0);
        let narrow = layout(380.0);
        assert!(narrow.height() > wide.height());
        assert_eq!(layout(880.0), wide);
    }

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
        // Hole cuts, and fills while Shift is held.
        tool.mode = TerrainBrushMode::Hole { fill: false };
        for fill in [false, true] {
            let hole = tool.brush([0.0, 0.0], fill);
            assert_eq!(hole.mode, TerrainBrushMode::Hole { fill });
            assert!(hole.validate().is_ok());
        }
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
            holes: None,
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
            holes: None,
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

    /// A tool holding a flat 16 by 16 terrain of 9 by 9 samples, with a
    /// brush of radius 4: a quarter radius is 1 unit.
    pub(super) fn stroke_tool(mode: TerrainBrushMode) -> Tool {
        Tool {
            target: Some(Target {
                object: "ground".into(),
                asset: "hills".into(),
                source: "Assets/Hills.terrain".into(),
                terrain: Some(Terrain {
                    size: [16.0, 16.0],
                    height: 10.0,
                    columns: 9,
                    rows: 9,
                    heights: vec![u16::MAX / 2; 81],
                    weights: None,
                    holes: None,
                }),
                revision: Some(1),
                error: None,
            }),
            mode,
            radius: 4.0,
            strength: 1.0,
            stamp_height: 5.0,
            blend: 0.5,
            height: 2.0,
            ..Default::default()
        }
    }

    fn centers(brushes: &[TerrainBrush]) -> Vec<[f32; 2]> {
        brushes.iter().map(|brush| brush.center).collect()
    }

    #[test]
    fn a_drag_stamps_every_quarter_radius_and_release_gives_the_stroke() {
        let mut tool = stroke_tool(TerrainBrushMode::Raise);
        assert!(!tool.stroking());
        assert!(tool.press([0.0, 0.0], false, 10.0), "the copy rises");
        assert!(tool.stroking());
        let middle = |tool: &Tool| {
            let terrain = tool.target.as_ref().unwrap().terrain.as_ref().unwrap();
            terrain.height_at(4, 4)
        };
        let raised = middle(&tool);
        assert!(raised > 5.9, "{raised}");
        assert!(tool.preview.is_some(), "the copy's mesh is ready to show");
        // Under a quarter radius from the last stamp adds nothing.
        assert!(!tool.drag([0.9, 0.0], 10.01));
        assert!(tool.drag([1.0, 0.0], 10.02));
        assert!(!tool.drag([1.5, 0.5], 10.03));
        assert!(tool.drag([1.0, 1.5], 10.04));
        assert!(middle(&tool) > raised);
        let brushes = tool.release().expect("a stroke was held");
        assert_eq!(centers(&brushes), [[0.0, 0.0], [1.0, 0.0], [1.0, 1.5]]);
        assert!(brushes
            .iter()
            .all(|brush| brush.mode == TerrainBrushMode::Raise && brush.radius == 4.0));
        assert!(!tool.stroking() && tool.preview.is_none());
        assert!(tool.release().is_none());
        assert!(!tool.drag([5.0, 5.0], 11.0), "no stroke, no stamp");
    }

    /// Each stamp starts from the last mesh, also when the ground under it
    /// was put back: by a drag that sizes a stamp, or by reading the file.
    #[test]
    fn the_view_shows_the_mesh_of_the_copy_after_every_stamp() {
        fn check(tool: &Tool) {
            let copy = tool.target.as_ref().unwrap().terrain.as_ref().unwrap();
            assert!(**tool.preview.as_ref().unwrap() == copy.to_mesh().unwrap());
        }
        let mut tool = stroke_tool(TerrainBrushMode::Raise);
        let file = tool.target.as_ref().unwrap().terrain.clone();
        assert!(tool.press([-5.0, -5.0], false, 0.0));
        check(&tool);
        assert!(tool.drag([5.0, 4.0], 0.1));
        check(&tool);
        // Escape, and the file is read again.
        assert!(tool.cancel_stroke());
        tool.target.as_mut().unwrap().terrain = file;
        assert!(tool.press([4.0, 5.0], false, 1.0));
        check(&tool);
        tool.release();
        tool.mode = TerrainBrushMode::Stamp(TerrainStamp::DEFAULT);
        tool.picture = Some(Arc::new(Shipped::Mountain.picture().unwrap()));
        assert!(tool.press([0.0, 0.0], false, 2.0));
        check(&tool);
        for reach in [[7.0, 0.0], [0.0, 3.0]] {
            assert!(tool.drag(reach, 2.1));
            check(&tool);
        }
        tool.exit();
        assert!(tool.made.is_none(), "nothing is kept without the brush");
    }

    #[test]
    fn a_single_click_is_a_stroke_of_one_stamp_and_shift_holds_for_the_stroke() {
        let mut tool = stroke_tool(TerrainBrushMode::Raise);
        tool.press([2.0, -1.0], true, 0.0);
        tool.drag([4.0, -1.0], 0.01);
        let brushes = tool.release().unwrap();
        assert_eq!(centers(&brushes), [[2.0, -1.0], [4.0, -1.0]]);
        assert!(brushes
            .iter()
            .all(|brush| brush.mode == TerrainBrushMode::Lower));
        tool.press([2.0, -1.0], false, 1.0);
        assert_eq!(tool.release().unwrap(), [tool.brush([2.0, -1.0], false)]);
    }

    #[test]
    fn holding_still_restamps_the_brushes_that_build_up() {
        for mode in TerrainBrushMode::ALL {
            if is_stamp(mode) {
                continue; // One stamp, which a drag sizes and turns.
            }
            let mut tool = stroke_tool(mode);
            tool.press([0.0, 0.0], false, 5.0);
            assert!(!tool.drag([0.0, 0.0], 5.05), "{mode:?} before 100 ms");
            tool.drag([0.0, 0.0], 5.11);
            tool.drag([0.0, 0.0], 5.15);
            tool.drag([0.0, 0.0], 5.25);
            let count = tool.release().unwrap().len();
            let holds = matches!(
                mode,
                TerrainBrushMode::Raise
                    | TerrainBrushMode::Lower
                    | TerrainBrushMode::Smooth
                    | TerrainBrushMode::Noise(_)
                    | TerrainBrushMode::Erode(_)
            );
            assert_eq!(count, if holds { 3 } else { 1 }, "{mode:?}");
        }
    }

    #[test]
    fn escape_drops_the_stroke_and_reads_the_file_again() {
        let mut tool = stroke_tool(TerrainBrushMode::Raise);
        assert!(!tool.cancel_stroke(), "nothing to drop");
        assert!(tool.revert.is_none());
        tool.press([0.0, 0.0], false, 0.0);
        tool.drag([3.0, 0.0], 0.1);
        assert!(tool.cancel_stroke());
        assert!(!tool.stroking() && tool.release().is_none());
        assert!(tool.preview.is_none());
        let target = tool.target.as_ref().unwrap();
        assert_eq!(target.revision, None, "the copy is read again");
        assert_eq!(tool.revert.as_deref(), Some("hills"));
        // Putting the brush away mid-stroke drops it too.
        let mut tool = stroke_tool(TerrainBrushMode::Smooth);
        tool.press([0.0, 0.0], false, 0.0);
        tool.exit();
        assert!(!tool.stroking() && tool.target.is_none());
        assert_eq!(tool.revert.as_deref(), Some("hills"));
    }

    #[test]
    fn a_stroke_ends_at_the_cap_and_a_held_stroke_keeps_its_copy() {
        let mut tool = stroke_tool(TerrainBrushMode::Paint { layer: 0 });
        tool.layer = 1;
        tool.press([-7.0, -7.0], false, 0.0);
        let mut x = -7.0;
        let mut step = 0;
        while !tool.stroke_full() {
            step += 1;
            assert!(step < 1_000, "the stroke never filled");
            x += 1.0;
            if x > 7.0 {
                x = -7.0;
            }
            tool.drag([x, (step % 3) as f32], f64::from(step));
        }
        assert!(
            !tool.drag([0.0, 7.0], 5_000.0),
            "a full stroke takes no more"
        );
        // An asset snapshot mid-stroke does not reread the copy.
        let dir = tempfile::tempdir().unwrap();
        tool.sync(dir.path(), 99);
        assert!(tool.target.as_ref().unwrap().terrain.is_some());
        assert_eq!(tool.target.as_ref().unwrap().revision, Some(1));
        let brushes = tool.release().unwrap();
        assert_eq!(brushes.len(), rot_assets::MAX_TERRAIN_STROKE);
        assert!(brushes
            .iter()
            .all(|brush| brush.mode == TerrainBrushMode::Paint { layer: 1 }));
    }

    #[test]
    fn the_scene_view_shows_the_stroke_until_the_written_mesh_replaces_it() {
        use rot_scene::{
            component_scene::{ComponentScene, ComponentSession},
            Scene, Session,
        };
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = root.join("scene.json");
        ComponentScene::from_legacy(&Session::new(Scene::empty("terrain")).unwrap())
            .unwrap()
            .save_new(&path)
            .unwrap();
        std::fs::create_dir(root.join("Assets")).unwrap();
        let flat = Terrain {
            size: [16.0, 16.0],
            height: 10.0,
            columns: 9,
            rows: 9,
            heights: vec![0; 81],
            weights: None,
            holes: None,
        };
        let file = root.join("Assets/Field.terrain");
        let first = flat.to_bytes().unwrap();
        std::fs::write(&file, &first).unwrap();
        let mut editor =
            ComponentWorkspace::new(path.clone(), ComponentSession::open(&path).unwrap());
        let ctx = egui::Context::default();
        let wait = |editor: &mut ComponentWorkspace,
                    what: &str,
                    done: &dyn Fn(&ComponentWorkspace) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !done(editor) {
                assert!(Instant::now() < deadline, "{what}");
                editor.asset_import_frame(&ctx, false);
                editor.poll_assets(&ctx);
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let field = |editor: &ComponentWorkspace| {
            editor.assets.as_ref().and_then(|store| {
                store
                    .infos()
                    .find(|info| info.source == "Assets/Field.terrain")
                    .map(|info| info.id.clone())
            })
        };
        wait(&mut editor, "assets never loaded", &|editor| {
            field(editor).is_some()
        });
        let id = field(&editor).unwrap();
        // The middle vertex of the 9 by 9 mesh the view draws.
        let shown = |editor: &ComponentWorkspace| editor.meshes[&id].vertices[40].position[1];
        assert_eq!(shown(&editor), 0.0);
        let revision = editor.assets.as_ref().unwrap().revision();
        editor.terrain_tool = Tool {
            target: Some(Target {
                object: "ground".into(),
                asset: id.clone(),
                source: "Assets/Field.terrain".into(),
                terrain: None,
                revision: None,
                error: None,
            }),
            ..Default::default()
        };
        editor.terrain_tool.sync(root, revision);
        editor.terrain_tool.radius = 4.0;
        editor.terrain_tool.strength = 2.0;

        // Escape mid-stroke: the view goes back to the file's mesh.
        editor.begin_terrain_stroke([0.0, 0.0], false, 0.0);
        assert!((shown(&editor) - 2.0).abs() < 1e-3, "{}", shown(&editor));
        assert!(editor.viewport_edit_active(), "the stroke owns the view");
        assert!(editor.cancel_terrain_stroke());
        assert_eq!(shown(&editor), 0.0);
        assert!(!editor.viewport_edit_active());
        editor.terrain_tool.sync(root, revision);
        assert_eq!(std::fs::read(&file).unwrap(), first, "nothing was written");

        // A drag shows each stamp at once.
        editor.begin_terrain_stroke([0.0, 0.0], false, 1.0);
        let pressed = shown(&editor);
        editor.drag_terrain_stroke([1.0, 0.0], 1.01);
        let dragged = shown(&editor);
        assert!(dragged > pressed && pressed > 0.0, "{pressed} {dragged}");
        // A snapshot that arrives mid-stroke does not undo the preview.
        std::fs::write(
            root.join("Assets/Extra.obj"),
            "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n",
        )
        .unwrap();
        wait(&mut editor, "the new file never imported", &|editor| {
            editor.assets.as_ref().unwrap().revision() != revision
        });
        assert_eq!(shown(&editor), dragged, "the snapshot kept the preview");
        assert_eq!(std::fs::read(&file).unwrap(), first, "nothing written yet");

        // Release writes the stroke once; the written mesh takes over.
        editor.finish_terrain_stroke();
        assert!(!editor.terrain_tool.stroking());
        assert_eq!(shown(&editor), dragged, "no flicker back on release");
        wait(&mut editor, "the stroke never landed", &|editor| {
            editor.asset_import.is_none() && editor.terrain_tool.committed.is_none()
        });
        wait(&mut editor, "the written mesh never arrived", &|editor| {
            let store = editor.assets.as_ref().unwrap();
            Arc::ptr_eq(&editor.meshes[&id], &store.mesh_snapshots()[&id])
        });
        assert!(
            (shown(&editor) - dragged).abs() < 1e-3,
            "{}",
            shown(&editor)
        );
        let written = Terrain::parse(&std::fs::read(&file).unwrap()).unwrap();
        assert!((written.height_at(4, 4) - dragged).abs() < 1e-3);
        // The released stroke is one step on Edit > Undo.
        assert_eq!(editor.session.history_position(), (1, 1));
        assert_eq!(editor.session.history_label(true), Some("Sculpt Terrain"));
    }
}

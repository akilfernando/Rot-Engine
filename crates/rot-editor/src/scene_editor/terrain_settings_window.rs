//! Tools > Terrain Settings: the selected terrain's size, height and
//! samples, a new terrain beside it, and edges that meet its neighbors.
//!
//! Every button is one job of the asset worker. What a neighbor is comes from
//! where the objects stand, in this scene and in those open beside it.
use super::component_collider::terrain_sculpt::shown_mesh;
use super::terrain_shape_rows::{row, units};
use super::ComponentWorkspace;
use crate::editor_theme;
use crate::scene_editor::combo_focus::ComboFocus;
use crate::scene_editor::project_assets::{Beside, TerrainEdit};
use crate::strings::Text;
use eframe::egui::{self, Key};
use glam::{DMat3, DMat4, DQuat, DVec3, EulerRot};
use rot_assets::{AssetStateIdentity, Mesh, Terrain, TerrainSide, TERRAIN_EXTENT};
use rot_scene::component_scene::{Component, ComponentScene, Geometry, ObjectNode};
use rot_scene::{ColliderShape, SceneError};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Settings {
    pub(super) size: [f32; 2],
    pub(super) height: f32,
    pub(super) samples: [usize; 2],
}

impl Settings {
    pub(super) fn of(terrain: &Terrain) -> Self {
        Self {
            size: terrain.size,
            height: terrain.height,
            samples: [terrain.columns, terrain.rows],
        }
    }

    /// The job that gives a terrain file these settings.
    pub(super) fn edit(self, source: PathBuf) -> TerrainEdit {
        TerrainEdit::Resample {
            source,
            size: self.size,
            height: self.height,
            columns: self.samples[0],
            rows: self.samples[1],
        }
    }
}

struct Open {
    object: String,
    asset: String,
    source: PathBuf,
    /// The state of the assets the file was read at.
    seen: Option<AssetStateIdentity>,
    /// What the file holds, and what the rows show.
    file: Option<Settings>,
    draft: Option<Settings>,
    error: Option<String>,
    /// An answer that is no fault, such as that the edges meet already.
    note: Option<Text>,
    /// The asset worker has a job from this window.
    waiting: bool,
    /// The first row takes the keyboard when the window opens.
    focus: bool,
}

#[derive(Default)]
pub(super) struct SettingsWindow {
    open: Option<Open>,
}

impl SettingsWindow {
    pub(super) fn busy(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.waiting)
    }
}

impl Open {
    fn sync(&mut self, root: &Path, now: AssetStateIdentity) {
        if self.waiting || self.seen.as_ref() == Some(&now) {
            return;
        }
        if self.seen.replace(now).is_some() {
            // Something changed since the last answer.
            self.note = None;
        }
        let read = self
            .source
            .to_str()
            .ok_or_else(|| "Asset path must be Unicode.".to_owned())
            .and_then(|source| {
                rot_assets::read_project_terrain(root, source).map_err(|error| error.to_string())
            });
        match read {
            Ok((terrain, _)) => {
                let file = Settings::of(&terrain);
                if self.file != Some(file) {
                    self.file = Some(file);
                    self.draft = Some(file);
                }
            }
            Err(error) => {
                self.file = None;
                self.error = Some(error);
            }
        }
    }

    fn changed(&self) -> bool {
        self.file.is_some() && self.draft != self.file
    }
}

/// A side as the Scene view's axes name it.
pub(super) fn side_name(side: TerrainSide) -> &'static str {
    match side {
        TerrainSide::West => "-X",
        TerrainSide::East => "+X",
        TerrainSide::North => "-Z",
        TerrainSide::South => "+Z",
    }
}

/// A terrain mesh's footprint and the distance between its samples.
#[derive(Clone, Copy, Debug)]
struct Footprint {
    size: [f64; 2],
    step: [f64; 2],
}

impl Footprint {
    fn of(mesh: &Mesh) -> Option<Self> {
        let first = mesh.vertices.first()?.position;
        let last = mesh.vertices.last()?.position;
        let columns = mesh
            .vertices
            .iter()
            .position(|vertex| vertex.position[2] != first[2])?;
        let rows = mesh.vertices.len() / columns;
        let size = [0, 2].map(|axis| f64::from(last[axis]) - f64::from(first[axis]));
        (columns > 1 && rows > 1).then(|| Self {
            size,
            step: [size[0] / (columns - 1) as f64, size[1] / (rows - 1) as f64],
        })
    }
}

/// How far apart in the world two edges may be that count as one: about what
/// 32-bit positions round away some thousand units from the origin. However
/// few samples a terrain has, more than that is a gap.
const SLIP: f64 = 0.001;

/// The side of `ours` that another terrain stands at, if any, and how much
/// higher it stands, or why the two cannot be joined. `place` takes the
/// other's own space to that of `ours`, and `unit` is how long one of ours is
/// in the world along X and Z.
fn stands_at(
    ours: Footprint,
    other: Footprint,
    place: DMat4,
    unit: [f64; 2],
) -> Option<(TerrainSide, Result<f32, Text>)> {
    let [mut low, mut high] = [[f64::MAX; 2], [f64::MIN; 2]];
    for (x, z) in [(-0.5, -0.5), (-0.5, 0.5), (0.5, -0.5), (0.5, 0.5)] {
        let corner = place.transform_point3(DVec3::new(x * other.size[0], 0.0, z * other.size[1]));
        for (axis, value) in [corner.x, corner.z].into_iter().enumerate() {
            low[axis] = low[axis].min(value);
            high[axis] = high[axis].max(value);
        }
    }
    let half = ours.size.map(|size| size / 2.0);
    let (side, gap) = [
        (TerrainSide::West, 0, -half[0] - high[0]),
        (TerrainSide::East, 0, low[0] - half[0]),
        (TerrainSide::North, 1, -half[1] - high[1]),
        (TerrainSide::South, 1, low[1] - half[1]),
    ]
    .into_iter()
    .filter(|&(_, axis, gap): &(TerrainSide, usize, f64)| {
        // More than half of the shorter edge, so not only at a corner.
        let along = 1 - axis;
        let shared = high[along].min(half[along]) - low[along].max(-half[along]);
        let shorter = ours.size[along].min(high[along] - low[along]);
        // A gap or an overlap up to one and a half samples, counted the way
        // the side faces, is a slip of the hand.
        gap.abs() <= ours.step[axis] * 1.5 && shared > shorter / 2.0
    })
    .min_by(|one, other| one.2.abs().total_cmp(&other.2.abs()))
    .map(|(side, _, gap)| (side, gap))?;
    if !DMat3::from_mat4(place).abs_diff_eq(DMat3::IDENTITY, 1e-6) {
        return Some((side, Err(Text::TerrainMatchTurned)));
    }
    let along_z = matches!(side, TerrainSide::West | TerrainSide::East);
    let axis = usize::from(along_z);
    let shift = [place.w_axis.x, place.w_axis.z][axis];
    // Edges of another length are refused for that when they are compared.
    let same_length = (ours.size[axis] - other.size[axis]).abs() < ours.step[axis] / 2.0;
    let apart = |distance: f64, axis: usize| distance.abs() * unit[axis] > SLIP;
    if apart(gap, 1 - axis) || (same_length && apart(shift, axis)) {
        return Some((side, Err(Text::TerrainMatchApart)));
    }
    Some((side, Ok(place.w_axis.y as f32)))
}

/// Whether an object and all it is under are enabled.
fn enabled(scene: &ComponentScene, object: &ObjectNode) -> bool {
    let mut at = Some(object);
    // As many steps as there are objects, should a parent lead back.
    for _ in 0..scene.objects.len() {
        let Some(object) = at else {
            return true;
        };
        if !object.enabled {
            return false;
        }
        at = object
            .parent
            .as_ref()
            .and_then(|parent| scene.objects.iter().find(|one| one.id == *parent));
    }
    at.is_none()
}

impl ComponentWorkspace {
    fn terrain_footprint(&self, asset: &str) -> Option<Footprint> {
        self.terrain_source(asset)?;
        let meshes = self.assets.as_ref()?.mesh_snapshots();
        Footprint::of(meshes.get(asset)?)
    }

    /// The terrains that stand at the sides of an object's terrain, in every
    /// open scene, or why one of them cannot be joined.
    fn terrains_beside(&self, object: &str) -> Vec<(TerrainSide, Result<Beside, String>)> {
        let mut found = Vec::new();
        let active = self.session.scene();
        let mut ours = None;
        let others = self.open_scenes.others.iter();
        let scenes = std::iter::once(active)
            .chain(others.map(|scene| scene.document.session.scene()))
            .collect::<Vec<_>>();
        for (index, scene) in scenes.into_iter().enumerate() {
            let Ok(worlds) = scene.world_matrices() else {
                continue;
            };
            if index == 0 {
                ours = (scene.objects.iter())
                    .position(|one| one.id == object)
                    .and_then(|at| {
                        let asset = shown_mesh(&scene.objects[at])?;
                        let footprint = self.terrain_footprint(asset)?;
                        let unit = [worlds[at].x_axis, worlds[at].z_axis];
                        let unit = unit.map(|axis| axis.truncate().length());
                        Some((worlds[at].inverse(), unit, asset, footprint))
                    });
            }
            let Some((from_world, unit, asset, footprint)) = ours else {
                return found;
            };
            for (other, world) in scene.objects.iter().zip(&worlds) {
                if (index == 0 && other.id == object) || !enabled(scene, other) {
                    continue;
                }
                let Some((mesh, source)) =
                    shown_mesh(other).and_then(|mesh| Some((mesh, self.terrain_source(mesh)?)))
                else {
                    continue;
                };
                let Some((side, rise)) = self
                    .terrain_footprint(mesh)
                    .and_then(|other| stands_at(footprint, other, from_world * *world, unit))
                else {
                    continue;
                };
                let rise = if mesh == asset {
                    Err(Text::TerrainMatchItself)
                } else {
                    rise
                };
                let beside = rise
                    .map(|rise| Beside { side, source, rise })
                    .map_err(|why| why.plain().replace("{side}", side_name(side)));
                found.push((side, beside));
            }
        }
        found
    }

    /// The job that makes an object's terrain meet the terrains beside it, or
    /// only the one on `side`, whatever stands at the others.
    pub(super) fn match_terrain_edges(
        &self,
        object: &str,
        source: PathBuf,
        side: Option<TerrainSide>,
    ) -> Result<TerrainEdit, String> {
        let neighbors = self
            .terrains_beside(object)
            .into_iter()
            .filter(|(at, _)| side.is_none_or(|side| side == *at))
            .map(|(_, beside)| beside)
            .collect::<Result<Vec<_>, _>>()?;
        if neighbors.is_empty() {
            return Err(Text::TerrainMatchNone.plain().into());
        }
        Ok(TerrainEdit::Match { source, neighbors })
    }

    /// The job that carries an object's terrain on past one side.
    pub(super) fn neighbor_terrain(
        &self,
        object: &str,
        source: PathBuf,
        side: TerrainSide,
    ) -> Result<TerrainEdit, String> {
        if self.terrains_beside(object).iter().any(|one| one.0 == side) {
            return Err(Text::TerrainNeighborTaken.plain().into());
        }
        Ok(TerrainEdit::Neighbor { source, side })
    }

    /// The new terrain beside `object` has imported: an object with the same
    /// material, collider, parent, turn and scale stands at that side, as
    /// one Undo step.
    pub(super) fn place_neighbor(
        &mut self,
        object: &str,
        side: TerrainSide,
        asset: String,
        source: &Path,
    ) {
        let scene = self.session.scene();
        let first = scene.objects.iter().find(|one| one.id == object).cloned();
        let (Some(first), Some(footprint)) = (first, self.terrain_footprint(&asset)) else {
            self.error = Some(
                Text::TerrainCreatedNotPlaced
                    .plain()
                    .replace("{path}", &source.to_string_lossy()),
            );
            return;
        };
        let [width, length] = footprint.size;
        let away = match side {
            TerrainSide::West => DVec3::new(-width, 0.0, 0.0),
            TerrainSide::East => DVec3::new(width, 0.0, 0.0),
            TerrainSide::North => DVec3::new(0.0, 0.0, -length),
            TerrainSide::South => DVec3::new(0.0, 0.0, length),
        };
        let revision = self.session.revision();
        let result = self
            .fresh_object_ids(None, "terrain")
            .and_then(|(id, component)| {
                let mut transform = first.transform;
                let [x, y, z] = transform.rotation.map(f64::from);
                let scaled = away * glam::Vec3::from(transform.scale).as_dvec3();
                let moved = DQuat::from_euler(EulerRot::ZYX, z, y, x) * scaled;
                transform.translation = (glam::Vec3::from(transform.translation).as_dvec3()
                    + moved)
                    .as_vec3()
                    .to_array();
                transform.validate()?;
                let components = first
                    .components
                    .into_iter()
                    .filter_map(|mut part| {
                        part.id = match &mut part.kind {
                            Component::MeshRenderer {
                                geometry: Geometry::Imported { asset: shown },
                                lod_levels,
                                ..
                            } => {
                                *shown = asset.clone();
                                // They show the first terrain's ground.
                                lod_levels.clear();
                                component.clone()
                            }
                            Component::Collider {
                                shape: ColliderShape::Mesh { .. },
                                ..
                            } => format!("{id}-collider"),
                            _ => return None,
                        };
                        Some(part)
                    })
                    .collect();
                self.insert_object(ObjectNode {
                    id,
                    name: source
                        .file_stem()
                        .map_or_else(|| first.name, |name| name.to_string_lossy().into_owned()),
                    transform,
                    components,
                    ..first
                })
            });
        (self.session).label_edit(revision, Text::TerrainAddNeighbor.plain());
        self.error = result.err().map(|error: SceneError| error.to_string());
    }

    /// Open Terrain Settings for the selected terrain, or close it.
    pub(super) fn toggle_terrain_settings(&mut self) {
        if self.terrain_settings.open.is_some() {
            self.close_terrain_settings();
            return;
        }
        let target = self.can_shape_terrain().then(|| self.sculpt_target());
        let Some((object, asset, source)) = target.flatten() else {
            self.error = Some(Text::TerrainSculptNeedsTerrain.plain().into());
            return;
        };
        self.terrain_tool.exit();
        self.terrain_preview_frame();
        self.close_terrain_shape();
        self.terrain_settings.open = Some(Open {
            object,
            asset,
            source,
            seen: None,
            file: None,
            draft: None,
            error: None,
            note: None,
            waiting: false,
            focus: true,
        });
    }

    pub(super) fn close_terrain_settings(&mut self) {
        self.terrain_settings.open = None;
    }

    /// Follow the scene and the file. The window goes away with its terrain.
    fn update_terrain_settings(&mut self) {
        let Some(open) = &self.terrain_settings.open else {
            return;
        };
        let object = (self.session.scene().objects.iter()).find(|one| one.id == open.object);
        let shows = object.and_then(shown_mesh) == Some(open.asset.as_str());
        let source = self.terrain_source(&open.asset).filter(|_| shows);
        let (Some(source), false, None) = (source, self.runtime.in_play_mode(), &self.prefab_stage)
        else {
            self.close_terrain_settings();
            return;
        };
        let (Some(store), Some(open)) = (&self.assets, &mut self.terrain_settings.open) else {
            return;
        };
        if open.source != source {
            open.source = source;
            open.seen = None;
        }
        open.sync(store.root(), store.state_identity());
    }

    fn apply_terrain_settings(&mut self) {
        let Some(open) = &self.terrain_settings.open else {
            return;
        };
        let Some(draft) = open.draft.filter(|_| open.changed()) else {
            return;
        };
        let edit = draft.edit(open.source.clone());
        self.submit_terrain_settings(Ok(edit));
    }

    fn match_open_terrain(&mut self, side: Option<TerrainSide>) {
        if let Some(open) = &self.terrain_settings.open {
            let edit = self.match_terrain_edges(&open.object, open.source.clone(), side);
            self.submit_terrain_settings(edit);
        }
    }

    fn add_terrain_neighbor(&mut self, side: TerrainSide) {
        let Some(open) = &self.terrain_settings.open else {
            return;
        };
        let object = open.object.clone();
        let edit = self.neighbor_terrain(&object, open.source.clone(), side);
        if self.submit_terrain_settings(edit) {
            self.terrain_placement = Some(None);
            self.terrain_beside = Some((object, side));
        }
    }

    /// Hand one job to the asset worker, or show why there is none.
    fn submit_terrain_settings(&mut self, edit: Result<TerrainEdit, String>) -> bool {
        let busy = self.terrain_worker_busy();
        let result = edit.and_then(|edit| {
            let catalog = (self.assets.as_ref())
                .filter(|_| !busy)
                .map(|store| store.state_identity())
                .ok_or(Text::AssetOperationBusy.plain())?;
            self.submit_terrain_edit(catalog, edit);
            match self.asset_import {
                Some(_) => Ok(()),
                None => Err(self.asset_import_error.clone().unwrap_or_default()),
            }
        });
        let queued = result.is_ok();
        if let Some(open) = &mut self.terrain_settings.open {
            open.waiting = queued;
            open.error = result.err();
            open.note = None;
        }
        queued
    }

    /// The asset worker answered. The window stays for the next change.
    pub(super) fn settle_terrain_settings(&mut self, errors: &[String], unchanged: Option<Text>) {
        if let Some(open) = (self.terrain_settings.open.as_mut()).filter(|open| open.waiting) {
            open.waiting = false;
            open.error = errors.first().cloned();
            open.note = unchanged;
            open.seen = None;
        }
    }

    pub(super) fn show_terrain_settings(&mut self, ctx: &egui::Context) {
        self.update_terrain_settings();
        let busy = self.terrain_worker_busy();
        let Some(open) = &mut self.terrain_settings.open else {
            return;
        };
        let mut stay = true;
        let (mut close, mut apply, mut meet, mut add) = (false, false, None, None);
        let screen = ctx.content_rect();
        egui::Window::new(Text::TerrainSettings.plain())
            .id(egui::Id::unique("terrain_settings"))
            .open(&mut stay)
            .collapsible(false)
            .resizable(false)
            .pivot(egui::Align2::RIGHT_TOP)
            .default_pos(screen.right_top() + egui::vec2(-16.0, 96.0))
            .show(ctx, |ui| {
                ui.set_width(300.0);
                let mut focused = false;
                if let Some(draft) = &mut open.draft {
                    ui.add_enabled_ui(!open.waiting, |ui| {
                        let kept = open.file.map_or(draft.samples, |file| file.samples);
                        focused = settings_rows(ui, draft, kept, std::mem::take(&mut open.focus));
                    });
                }
                // Enter and Escape are this window's while one of its rows
                // has the keyboard.
                if focused {
                    apply = ui.input(|input| input.key_pressed(Key::Enter));
                    close = ui.input(|input| input.key_pressed(Key::Escape));
                }
                let ready = open.changed() && !busy;
                ui.horizontal(|ui| {
                    close |= ui
                        .button(Text::TerrainSettingsClose.plain())
                        .on_hover_text(Text::TerrainSettingsCloseTip.plain())
                        .clicked();
                    apply |= ui
                        .add_enabled_ui(ready, |ui| {
                            editor_theme::primary_button(ui, Text::TerrainShapeApply.plain())
                                .on_hover_text(Text::TerrainSettingsApplyTip.plain())
                                .on_disabled_hover_text(Text::TerrainSettingsWait.plain())
                        })
                        .inner
                        .clicked();
                });
                ui.separator();
                ui.add_enabled_ui(!busy, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(Text::TerrainAddNeighbor.plain());
                        for side in TerrainSide::ALL {
                            let name = side_name(side);
                            let tip = Text::TerrainAddNeighborTip.plain();
                            if ui
                                .button(name)
                                .on_hover_text(tip.replace("{side}", name))
                                .clicked()
                            {
                                add = Some(side);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui
                            .button(Text::TerrainMatchAll.plain())
                            .on_hover_text(Text::TerrainMatchEdgesTip.plain())
                            .clicked()
                        {
                            meet = Some(None);
                        }
                        for side in TerrainSide::ALL {
                            let name = side_name(side);
                            let tip = Text::TerrainMatchSideTip.plain();
                            if ui
                                .button(name)
                                .on_hover_text(tip.replace("{side}", name))
                                .clicked()
                            {
                                meet = Some(Some(side));
                            }
                        }
                    });
                });
                if let Some(error) = &open.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                } else if let Some(note) = open.note {
                    ui.label(note.plain());
                } else if open.waiting {
                    ui.small(Text::TerrainShapeApplying.plain());
                }
            });
        if close || !stay {
            self.close_terrain_settings();
        } else if let Some(side) = add {
            self.add_terrain_neighbor(side);
        } else if let Some(side) = meet {
            self.match_open_terrain(side);
        } else if apply && !busy {
            self.apply_terrain_settings();
        }
    }
}

/// The rows. Returns whether one of them has the keyboard, or had it until
/// this frame's Enter or Escape.
/// `samples` are the file's: the choice is what keeps the shape they have.
fn settings_rows(
    ui: &mut egui::Ui,
    draft: &mut Settings,
    samples: [usize; 2],
    focus: bool,
) -> bool {
    let mut focused = false;
    let mut first = focus;
    let mut note = |response: egui::Response| {
        if std::mem::take(&mut first) {
            response.request_focus();
        }
        focused |= response.has_focus() || response.lost_focus();
        response
    };
    let [width, length] = &mut draft.size;
    for (name, tip, value) in [
        (Text::TerrainWidth, Text::TerrainWidthTip, width),
        (Text::TerrainLength, Text::TerrainLengthTip, length),
        (
            Text::TerrainHeightRange,
            Text::TerrainHeightRangeTip,
            &mut draft.height,
        ),
    ] {
        row(ui, name, tip, |ui| note(units(ui, value, TERRAIN_EXTENT)));
    }
    // The list has Enter and Escape for itself.
    row(ui, Text::TerrainSamples, Text::TerrainSamplesTip, |ui| {
        let name = |[columns, rows]: [usize; 2]| {
            (Text::TerrainSamplesCount.plain())
                .replace("{x}", &columns.to_string())
                .replace("{z}", &rows.to_string())
        };
        let keys = ComboFocus::capture(ui, "terrain_samples");
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt("terrain_samples")
            .selected_text(name(draft.samples))
            .show_ui(ui, |ui| {
                for counts in rot_assets::terrain_sample_counts(samples) {
                    picked |= ui
                        .selectable_value(&mut draft.samples, counts, name(counts))
                        .clicked();
                }
            })
            .response;
        keys.restore(ui, &response, picked);
        response
    });
    let apart = |axis: usize| {
        let step = draft.size[axis] / (draft.samples[axis] - 1) as f32;
        format!("{}", (step * 1000.0).round() / 1000.0)
    };
    ui.small(
        Text::TerrainSpacing
            .plain()
            .replace("{x}", &apart(0))
            .replace("{z}", &apart(1)),
    );
    focused
}

#[cfg(test)]
#[path = "terrain_settings_window_tests.rs"]
mod tests;

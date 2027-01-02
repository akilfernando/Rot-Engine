//! Tools > Shape Terrain: noise, a stamp or erosion over the whole of the
//! selected object's terrain, and paint by slope and height.
//!
//! A thread works on a copy and hands back the finished file and its mesh.
//! The Scene view shows that mesh in place of the imported one; the file, the
//! scene and Undo are untouched until Apply, which writes the finished bytes
//! as one step, and only over the file the work began from. One piece of work
//! runs at a time. When a setting changes, work that has run for a while is
//! stopped and the newest settings follow it, so the mesh is made again once
//! for each piece of work that finishes, not once for each change.
use super::component_collider::terrain_sculpt::shown_mesh;
use super::terrain_pictures::{chooser, Choice};
use super::terrain_shape_rows::{erosion_rows, noise_rows, row, stamp_rows, units};
use super::ComponentWorkspace;
use crate::scene_editor::project_assets::TerrainEdit;
use crate::strings::Text;
use crate::{editor_theme, ui_kit};
use eframe::egui::{self, DragValue};
use rot_assets::{
    AssetStateIdentity, Mesh, Terrain, TerrainBrush, TerrainBrushMode, TerrainErosion,
    TerrainNoise, TerrainPaintRules, TerrainPicture, TerrainShape, TerrainStamp,
    MAX_TERRAIN_EROSION_PASSES, TERRAIN_EXTENT,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Work younger than this is let finish when a setting changes, so dragging
/// a number shows the ground on the way.
const LET_FINISH: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Noise,
    Stamp,
    Erosion,
    Paint,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Settings {
    pub(super) kind: Kind,
    pub(super) noise: TerrainNoise,
    pub(super) noise_height: f32,
    pub(super) picture: Choice,
    pub(super) stamp: TerrainStamp,
    pub(super) center: [f32; 2],
    pub(super) radius: f32,
    pub(super) stamp_height: f32,
    pub(super) erosion: TerrainErosion,
    pub(super) strength: f32,
    pub(super) passes: u32,
    pub(super) paint: bool,
    pub(super) rules: TerrainPaintRules,
}

impl Settings {
    /// Settings that suit a terrain, with `layers` ground layers to paint.
    fn for_terrain(terrain: &Terrain, layers: usize) -> Self {
        let side = terrain.size[0].min(terrain.size[1]);
        let layer = |wanted: usize| wanted.min(layers.saturating_sub(1)) as u8;
        Self {
            kind: Kind::Noise,
            noise: TerrainNoise {
                size: (side / 3.0).max(*TERRAIN_EXTENT.start()),
                ..TerrainNoise::DEFAULT
            },
            noise_height: terrain.height / 2.0,
            picture: Choice::default(),
            stamp: TerrainStamp::DEFAULT,
            center: [0.0; 2],
            radius: (side / 4.0).max(*TERRAIN_EXTENT.start()),
            stamp_height: terrain.height / 2.0,
            erosion: TerrainErosion::DEFAULT,
            strength: 0.5,
            passes: 10,
            paint: false,
            rules: TerrainPaintRules {
                ground: 0,
                steep: layer(2),
                steep_from: 35.0,
                high: layer(3),
                high_from: terrain.height * 0.6,
            },
        }
    }

    fn rules(&self) -> Option<TerrainPaintRules> {
        (self.paint || self.kind == Kind::Paint).then_some(self.rules)
    }
}

/// What a piece of work starts from.
#[derive(Clone)]
struct Input {
    settings: Settings,
    picture: Option<Arc<TerrainPicture>>,
}

impl PartialEq for Input {
    fn eq(&self, other: &Self) -> bool {
        let same_picture = match (&self.picture, &other.picture) {
            (None, None) => true,
            (Some(one), Some(two)) => Arc::ptr_eq(one, two),
            _ => false,
        };
        same_picture && self.settings == other.settings
    }
}

impl Input {
    fn shape(&self) -> Option<TerrainShape> {
        let settings = &self.settings;
        match settings.kind {
            Kind::Noise => Some(TerrainShape::Noise {
                noise: settings.noise,
                height: settings.noise_height,
            }),
            Kind::Stamp => Some(TerrainShape::Stamp {
                brush: TerrainBrush {
                    mode: TerrainBrushMode::Stamp(settings.stamp),
                    center: settings.center,
                    radius: settings.radius,
                    strength: settings.stamp_height,
                    height: 0.0,
                },
                picture: self.picture.clone()?,
            }),
            Kind::Erosion => Some(TerrainShape::Erosion {
                erosion: settings.erosion,
                strength: settings.strength,
                passes: settings.passes,
            }),
            Kind::Paint => None,
        }
    }
}

/// A finished piece of work.
struct Made {
    /// The file's new bytes, or `None` when they would be the same.
    after: Option<Arc<[u8]>>,
    mesh: Arc<Mesh>,
    /// Samples that stopped at the lowest or highest ground.
    stopped: usize,
}

struct Work {
    input: Input,
    started: Instant,
    cancel: Arc<AtomicBool>,
    /// Thousandths done.
    progress: Arc<AtomicU32>,
    reply: Receiver<Result<Option<Made>, String>>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

struct Open {
    object: String,
    asset: String,
    source: PathBuf,
    /// The state of the assets the file was read at. A file that went away
    /// changes it, and not the asset revision.
    seen: Option<AssetStateIdentity>,
    read: Option<(Arc<Terrain>, Arc<[u8]>)>,
    work: Option<Work>,
    made: Option<(Input, Result<Made, String>)>,
    /// Why the file could not be read or written.
    error: Option<String>,
    /// Why the chosen picture cannot be a stamp.
    picture_error: Option<String>,
    applying: bool,
    /// The imported mesh when Apply began.
    before_apply: Option<Arc<Mesh>>,
}

#[derive(Default)]
pub(super) struct ShapeWindow {
    open: Option<Open>,
    /// The settings, and the terrain asset they were first sized for.
    settings: Option<(String, Settings)>,
}

fn work(
    terrain: &Terrain,
    input: &Input,
    progress: rot_assets::TerrainProgress<'_>,
) -> Result<Option<Made>, String> {
    let shape = input.shape();
    let rules = input.settings.rules();
    let Some(shaped) = terrain
        .shaped(shape.as_ref(), rules.as_ref(), progress)
        .map_err(|error| error.to_string())?
    else {
        return Ok(None);
    };
    let after = if shaped.terrain == *terrain {
        None
    } else {
        Some(
            shaped
                .terrain
                .to_bytes()
                .map_err(|error| error.to_string())?
                .into(),
        )
    };
    let mesh = shaped
        .terrain
        .to_mesh()
        .map_err(|error| error.to_string())?;
    Ok(Some(Made {
        after,
        mesh: Arc::new(mesh),
        stopped: shaped.stopped,
    }))
}

impl ShapeWindow {
    /// Apply waits for the asset worker.
    pub(super) fn applying(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.applying)
    }
}

impl Open {
    /// Read the file again when the assets have changed since. Work and a
    /// preview of other bytes are dropped.
    fn sync(&mut self, root: &Path, now: AssetStateIdentity) {
        if self.seen.as_ref() == Some(&now) {
            return;
        }
        self.seen = Some(now);
        let read = self
            .source
            .to_str()
            .ok_or_else(|| "Asset path must be Unicode.".to_owned())
            .and_then(|source| {
                rot_assets::read_project_terrain(root, source).map_err(|error| error.to_string())
            });
        match read {
            Ok((terrain, bytes)) => {
                if self
                    .read
                    .as_ref()
                    .is_some_and(|(_, before)| **before == *bytes)
                {
                    return;
                }
                self.read = Some((Arc::new(terrain), bytes.into()));
                self.error = None;
            }
            Err(error) => {
                self.read = None;
                self.error = Some(error);
            }
        }
        self.work = None;
        self.made = None;
    }

    /// Take in finished work, and start what the settings ask for now.
    /// Returns whether the shown mesh changed.
    fn step(&mut self, ctx: &egui::Context, wanted: Option<Input>) -> bool {
        let mut changed = false;
        if let Some(running) = &self.work {
            match running.reply.try_recv() {
                Ok(result) => {
                    let input = running.input.clone();
                    self.work = None;
                    // `None` was stopped for newer settings.
                    if let Some(made) = result.transpose() {
                        self.made = Some((input, made));
                        changed = true;
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    let failed = Err(Text::TerrainShapeFailed.plain().to_owned());
                    self.made = Some((running.input.clone(), failed));
                    self.work = None;
                    changed = true;
                }
                Err(TryRecvError::Empty) => {
                    if wanted.as_ref() != Some(&running.input)
                        && running.started.elapsed() >= LET_FINISH
                    {
                        running.cancel.store(true, Ordering::Relaxed);
                    }
                    ctx.request_repaint_after(Duration::from_millis(50));
                }
            }
        }
        let (Some(input), Some((terrain, _)), None) = (wanted, &self.read, &self.work) else {
            return changed;
        };
        if self.made.as_ref().is_some_and(|(made, _)| *made == input) {
            return changed;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU32::new(0));
        let (reply, receiver) = sync_channel(1);
        let started = std::thread::Builder::new()
            .name("rot-shape-terrain".into())
            .spawn({
                let (terrain, input) = (Arc::clone(terrain), input.clone());
                let (cancel, progress) = (Arc::clone(&cancel), Arc::clone(&progress));
                let wake = ctx.clone();
                move || {
                    let made = work(&terrain, &input, &mut |done| {
                        progress.store((done * 1000.0) as u32, Ordering::Relaxed);
                        !cancel.load(Ordering::Relaxed)
                    });
                    let _ = reply.send(made);
                    wake.request_repaint();
                }
            });
        match started {
            Ok(_) => {
                self.work = Some(Work {
                    input,
                    started: Instant::now(),
                    cancel,
                    progress,
                    reply: receiver,
                });
            }
            Err(error) => self.made = Some((input, Err(error.to_string()))),
        }
        changed
    }

    /// The mesh the Scene view shows in place of the imported one.
    fn preview(&self) -> Option<&Arc<Mesh>> {
        match &self.made {
            Some((_, Ok(made))) => Some(&made.mesh),
            _ => None,
        }
    }

    /// The bytes before and after, when what is shown is what the settings
    /// ask for and it changes the file.
    fn ready(&self, wanted: Option<&Input>) -> Option<[Arc<[u8]>; 2]> {
        let (input, Ok(made)) = self.made.as_ref()? else {
            return None;
        };
        if Some(input) != wanted || self.applying {
            return None;
        }
        Some([Arc::clone(&self.read.as_ref()?.1), made.after.clone()?])
    }
}

impl ComponentWorkspace {
    pub(super) fn can_shape_terrain(&self) -> bool {
        !self.runtime.in_play_mode()
            && self.prefab_stage.is_none()
            && self.current_animation_preview().is_none()
            && self.sculpt_target().is_some()
    }

    /// The object whose terrain the brush or the window works on.
    pub(super) fn terrain_being_shaped(&self) -> Option<&str> {
        let window = self.terrain_shape.open.as_ref();
        window
            .map(|open| open.object.as_str())
            .or_else(|| self.terrain_tool.object())
    }

    /// Open Shape Terrain on the selected object's terrain, or close it.
    pub(super) fn toggle_terrain_shape(&mut self) {
        if self.terrain_shape.open.is_some() {
            self.close_terrain_shape();
            return;
        }
        let target = self.can_shape_terrain().then(|| self.sculpt_target());
        let Some((object, asset, source)) = target.flatten() else {
            self.error = Some(Text::TerrainSculptNeedsTerrain.plain().into());
            return;
        };
        // Two previews of one mesh would fight.
        self.terrain_tool.exit();
        self.terrain_preview_frame();
        self.close_terrain_settings();
        self.terrain_shape.open = Some(Open {
            object,
            asset,
            source,
            seen: None,
            read: None,
            work: None,
            made: None,
            error: None,
            picture_error: None,
            applying: false,
            before_apply: None,
        });
    }

    /// Put the window away: stop its work and show the imported mesh. The
    /// file has not been touched.
    pub(super) fn close_terrain_shape(&mut self) {
        // What puts this window away, another tool or a bake, does so to
        // Terrain Settings too.
        self.close_terrain_settings();
        if let Some(open) = self.terrain_shape.open.take() {
            if open.preview().is_some() {
                self.show_imported_terrain(&open.asset);
            }
        }
    }

    /// Keep the preview on screen when an asset snapshot arrives.
    pub(super) fn terrain_shape_preview_frame(&mut self) {
        let Some(open) = &self.terrain_shape.open else {
            return;
        };
        let Some(mesh) = open.preview() else {
            return;
        };
        if !self
            .meshes
            .get(&open.asset)
            .is_some_and(|shown| Arc::ptr_eq(shown, mesh))
        {
            self.meshes.insert(open.asset.clone(), Arc::clone(mesh));
            self.ground_preview();
        }
    }

    /// Follow the scene, the file and the work. Returns what the settings
    /// ask for, or `None` when the window is closed or a picture is missing.
    fn update_terrain_shape(&mut self, ctx: &egui::Context) -> Option<Input> {
        let open = self.terrain_shape.open.as_ref()?;
        let shows = self
            .session
            .scene()
            .objects
            .iter()
            .find(|object| object.id == open.object)
            .and_then(shown_mesh)
            == Some(open.asset.as_str());
        let source = self.terrain_source(&open.asset);
        let (Some(source), true, false, None) = (
            source,
            shows,
            self.runtime.in_play_mode(),
            &self.prefab_stage,
        ) else {
            self.close_terrain_shape();
            return None;
        };
        let store = self.assets.as_ref()?;
        let layers = self.shaped_layer_names().len();
        let open = self.terrain_shape.open.as_mut()?;
        if open.source != source {
            open.source = source;
            open.seen = None;
        }
        if !open.applying {
            open.sync(store.root(), store.state_identity());
        }
        let shown = open.preview().is_some();
        if let Some((terrain, _)) = &open.read {
            if self
                .terrain_shape
                .settings
                .as_ref()
                .is_none_or(|(asset, _)| *asset != open.asset)
            {
                let settings = Settings::for_terrain(terrain, layers);
                self.terrain_shape.settings = Some((open.asset.clone(), settings));
            }
        }
        let (_, settings) = self.terrain_shape.settings.clone()?;
        let picture = (settings.kind == Kind::Stamp)
            .then(|| {
                self.terrain_pictures
                    .get(&settings.picture, Some(store), ctx)
            })
            .map(Option::transpose);
        open.picture_error = None;
        let wanted = match picture {
            None => Some(Input {
                settings,
                picture: None,
            }),
            Some(Ok(picture)) => picture.map(|picture| Input {
                settings,
                picture: Some(picture),
            }),
            Some(Err(error)) => {
                open.picture_error = Some(error);
                None
            }
        };
        if !open.applying && open.step(ctx, wanted.clone()) && open.preview().is_none() && shown {
            let asset = open.asset.clone();
            self.show_imported_terrain(&asset);
        }
        self.terrain_shape_preview_frame();
        wanted
    }

    /// The ground layers of the terrain in the window, the base first.
    fn shaped_layer_names(&self) -> Vec<String> {
        let open = self.terrain_shape.open.as_ref();
        self.session
            .scene()
            .objects
            .iter()
            .find(|object| open.is_some_and(|open| open.object == object.id))
            .map_or_else(Vec::new, |object| self.ground_layer_names(object))
    }

    /// Write what is shown, as one Undo step.
    fn apply_terrain_shape(&mut self, wanted: Option<&Input>) {
        let Some(open) = &self.terrain_shape.open else {
            return;
        };
        let Some([before, after]) = open.ready(wanted) else {
            return;
        };
        let Some(catalog) = self.assets.as_ref().map(|store| store.state_identity()) else {
            return;
        };
        let label = if wanted.is_some_and(|input| input.settings.kind == Kind::Paint) {
            Text::HistoryPaintTerrain
        } else {
            Text::LabelShapeTerrain
        };
        let source = open.source.clone();
        let imported = self.imported_mesh(&open.asset);
        let idle = !self.terrain_worker_busy();
        if idle {
            self.submit_terrain_edit(
                catalog,
                TerrainEdit::Replace {
                    source,
                    before,
                    after,
                    label,
                },
            );
        }
        let queued = idle && self.asset_import.is_some();
        let failed = self.asset_import_error.clone();
        if let Some(open) = &mut self.terrain_shape.open {
            open.applying = queued;
            open.before_apply = imported;
            open.error = if queued { None } else { failed };
        }
    }

    pub(super) fn terrain_worker_busy(&self) -> bool {
        self.asset_worker_busy() || self.ai_asset_write.is_some() || self.terrain_reply.is_some()
    }

    /// The asset worker answered Apply. The window closes once the file is
    /// written; the new snapshot brings the mesh that is already shown.
    pub(super) fn settle_terrain_shape(&mut self, errors: &[String]) {
        let Some(open) = self
            .terrain_shape
            .open
            .as_mut()
            .filter(|open| open.applying)
        else {
            return;
        };
        if let Some(error) = errors.first() {
            open.applying = false;
            open.error = Some(error.clone());
            return;
        }
        let Some(open) = self.terrain_shape.open.take() else {
            return;
        };
        // The snapshot with the written file can come before this answer. The
        // preview was put over its mesh then, so show that mesh again.
        let now = self.imported_mesh(&open.asset);
        if !now.is_none_or(|now| {
            let before = open.before_apply.as_ref();
            before.is_some_and(|before| Arc::ptr_eq(before, &now))
        }) {
            self.show_imported_terrain(&open.asset);
        }
    }

    fn imported_mesh(&self, asset: &str) -> Option<Arc<Mesh>> {
        self.assets.as_ref()?.mesh_snapshots().remove(asset)
    }

    pub(super) fn show_terrain_shape(&mut self, ctx: &egui::Context) {
        let wanted = self.update_terrain_shape(ctx);
        if self.terrain_shape.open.is_none() {
            return;
        }
        let layers = self.shaped_layer_names();
        let busy = self.terrain_worker_busy();
        let mut stay = true;
        let (mut cancel, mut apply) = (false, false);
        let screen = ctx.content_rect();
        egui::Window::new(Text::LabelShapeTerrain.plain())
            .id(egui::Id::unique("shape_terrain"))
            .open(&mut stay)
            .collapsible(false)
            .resizable(false)
            // Over the Inspector, which leaves the Scene view free.
            .pivot(egui::Align2::RIGHT_TOP)
            .default_pos(screen.right_top() + egui::vec2(-16.0, 96.0))
            .show(ctx, |ui| {
                ui.set_width(300.0);
                let open = self.terrain_shape.open.as_ref().expect("checked above");
                let applying = open.applying;
                if let Some((_, settings)) = &mut self.terrain_shape.settings {
                    egui::ScrollArea::vertical()
                        .max_height((screen.height() - 260.0).max(120.0))
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.add_enabled_ui(!applying, |ui| {
                                settings_rows(ui, settings, self.assets.as_ref(), &layers);
                            });
                        });
                }
                ui.separator();
                status(ui, open);
                let ready = open.ready(wanted.as_ref()).is_some() && !busy;
                ui.horizontal(|ui| {
                    cancel = ui
                        .button(Text::ComponentCancel.plain())
                        .on_hover_text(Text::TerrainShapeCancelTip.plain())
                        .clicked();
                    apply = ui
                        .add_enabled_ui(ready, |ui| {
                            editor_theme::primary_button(ui, Text::TerrainShapeApply.plain())
                                .on_hover_text(Text::TerrainShapeApplyTip.plain())
                                .on_disabled_hover_text(Text::TerrainShapeApplyWait.plain())
                        })
                        .inner
                        .clicked();
                });
            });
        if cancel || !stay {
            self.close_terrain_shape();
        } else if apply {
            self.apply_terrain_shape(wanted.as_ref());
        }
    }
}

/// How far the work is, or what there is to say about its result.
fn status(ui: &mut egui::Ui, open: &Open) {
    let failed = match &open.made {
        Some((_, Err(error))) => Some(error),
        _ => None,
    };
    let error = open.error.as_ref().or(open.picture_error.as_ref());
    if let Some(error) = error.or(failed) {
        ui.colored_label(ui.visuals().error_fg_color, error);
        return;
    }
    if let Some(work) = &open.work {
        let done = work.progress.load(Ordering::Relaxed) as f32 / 1000.0;
        ui.add(
            egui::ProgressBar::new(done).text(
                Text::TerrainShapeWorking
                    .plain()
                    .replace("{percent}", &format!("{:.0}", done * 100.0)),
            ),
        );
        return;
    }
    let note = match &open.made {
        _ if open.applying => Text::TerrainShapeApplying.plain().to_owned(),
        Some((_, Ok(made))) if made.after.is_none() => Text::TerrainShapeSame.plain().to_owned(),
        Some((_, Ok(made))) if made.stopped > 0 => Text::TerrainShapeStopped
            .plain()
            .replace("{count}", &made.stopped.to_string()),
        Some((_, Ok(_))) => Text::TerrainShapePreview.plain().to_owned(),
        _ => Text::TerrainShapeReading.plain().to_owned(),
    };
    ui.small(note);
}

fn settings_rows(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    store: Option<&rot_assets::AssetStore>,
    layers: &[String],
) {
    ui.horizontal_wrapped(|ui| {
        for (kind, label, tip) in [
            (
                Kind::Noise,
                Text::TerrainShapeNoise,
                Text::TerrainShapeNoiseTip,
            ),
            (
                Kind::Stamp,
                Text::TerrainShapeStamp,
                Text::TerrainShapeStampTip,
            ),
            (
                Kind::Erosion,
                Text::TerrainShapeErosion,
                Text::TerrainShapeErosionTip,
            ),
            (
                Kind::Paint,
                Text::TerrainShapePaint,
                Text::TerrainShapePaintTip,
            ),
        ] {
            ui.selectable_value(&mut settings.kind, kind, label.plain())
                .on_hover_text(tip.plain());
        }
    });
    ui.separator();
    match settings.kind {
        Kind::Noise => {
            row(
                ui,
                Text::TerrainSculptHeight,
                Text::TerrainNoiseHeightTip,
                |ui| units(ui, &mut settings.noise_height, TERRAIN_EXTENT),
            );
            noise_rows(ui, &mut settings.noise);
        }
        Kind::Stamp => {
            row(
                ui,
                Text::TerrainStampPicture,
                Text::TerrainStampPictureTip,
                |ui| chooser(ui, &mut settings.picture, store),
            );
            for (axis, name) in [Text::TerrainStampX, Text::TerrainStampZ]
                .into_iter()
                .enumerate()
            {
                row(ui, name, Text::TerrainStampCenterTip, |ui| {
                    units(ui, &mut settings.center[axis], -1e6..=1e6)
                });
            }
            row(
                ui,
                Text::TerrainSculptRadius,
                Text::TerrainStampRadiusTip,
                |ui| units(ui, &mut settings.radius, TERRAIN_EXTENT),
            );
            row(
                ui,
                Text::TerrainSculptHeight,
                Text::TerrainStampHeightTip,
                |ui| units(ui, &mut settings.stamp_height, TERRAIN_EXTENT),
            );
            stamp_rows(ui, &mut settings.stamp);
        }
        Kind::Erosion => {
            row(
                ui,
                Text::TerrainSculptStrength,
                Text::TerrainErosionStrengthTip,
                |ui| {
                    ui.add(
                        DragValue::new(&mut settings.strength)
                            .speed(0.01)
                            .range(0.01..=1.0),
                    )
                },
            );
            row(
                ui,
                Text::TerrainErosionPasses,
                Text::TerrainErosionPassesTip,
                |ui| {
                    ui.add(
                        DragValue::new(&mut settings.passes)
                            .speed(0.1)
                            .range(1..=MAX_TERRAIN_EROSION_PASSES),
                    )
                },
            );
            erosion_rows(ui, &mut settings.erosion);
        }
        Kind::Paint => {}
    }
    if settings.kind != Kind::Paint {
        ui_kit::checkbox_row(ui, &mut settings.paint, Text::TerrainShapePaintToo.plain())
            .on_hover_text(Text::TerrainShapePaintTooTip.plain());
    }
    if settings.rules().is_none() {
        return;
    }
    if layers.len() < 2 {
        ui.label(Text::TerrainSculptNoLayers.plain());
    }
    let layer = |ui: &mut egui::Ui, name: Text, tip: Text, layer: &mut u8| {
        *layer = (*layer).min(layers.len().saturating_sub(1) as u8);
        row(ui, name, tip, |ui| {
            egui::ComboBox::from_id_salt(name.plain())
                .truncate()
                .selected_text(layers.get(usize::from(*layer)).map_or("", String::as_str))
                .show_ui(ui, |ui| {
                    for (index, name) in layers.iter().enumerate() {
                        ui.selectable_value(layer, index as u8, name);
                    }
                })
                .response
        });
    };
    let rules = &mut settings.rules;
    layer(
        ui,
        Text::TerrainPaintGround,
        Text::TerrainPaintGroundTip,
        &mut rules.ground,
    );
    layer(
        ui,
        Text::TerrainPaintSteep,
        Text::TerrainPaintSteepTip,
        &mut rules.steep,
    );
    row(
        ui,
        Text::TerrainPaintSteepFrom,
        Text::TerrainPaintSteepFromTip,
        |ui| {
            ui.add(
                DragValue::new(&mut rules.steep_from)
                    .speed(0.5)
                    .range(5.0..=80.0)
                    .suffix("°"),
            )
        },
    );
    layer(
        ui,
        Text::TerrainPaintHigh,
        Text::TerrainPaintHighTip,
        &mut rules.high,
    );
    row(
        ui,
        Text::TerrainPaintHighFrom,
        Text::TerrainPaintHighFromTip,
        |ui| units(ui, &mut rules.high_from, 0.0..=*TERRAIN_EXTENT.end()),
    );
}

#[cfg(test)]
#[path = "terrain_shape_window_tests.rs"]
mod tests;

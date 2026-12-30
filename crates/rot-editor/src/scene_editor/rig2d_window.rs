//! The Rig 2D window: the sprite's picture with its bones, mesh and weights,
//! and a test pose. Nothing reaches the project until Apply.
use super::super::component_sprite::{button, number};
use super::draft::{Draft, Grab, Picture};
use crate::scene_editor::component_field;
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_assets::rig2d::{Rig2d, RigBrush, RigBrushMode, RigSettings};
use rot_assets::Texture;
use rot_scene::sprite::SpriteRenderer;
use std::sync::Arc;

/// Longest side of the copy of the picture the window draws.
const SHOWN: u32 = 2048;
/// How near the pointer must be to a bone, in points.
const REACH: f32 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Close {
    Apply,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Bones,
    Weights,
    Pose,
}

pub(in crate::scene_editor) struct Window {
    /// The object whose sprite is being rigged.
    pub(super) owner: String,
    /// The rig file's asset ID and path; none until the first Apply.
    pub(super) file: Option<(String, String)>,
    /// The file's bytes when it was opened.
    pub(super) before: Option<Arc<[u8]>>,
    /// The rig as it was opened.
    pub(super) opened: Option<Rig2d>,
    pub(super) draft: Draft,
    /// The picture the window was last given.
    texture: Arc<Texture>,
    image: Option<egui::TextureHandle>,
    pub(super) tab: Tab,
    pub(super) settings: RigSettings,
    pub(super) mode: RigBrushMode,
    pub(super) radius: f32,
    pub(super) strength: f32,
    /// Put the bones into the scene on Apply.
    pub(super) create_bones: bool,
    pub(super) error: Option<String>,
    /// How many times the picture is larger than fits, and its middle in the
    /// view, as a share of its size.
    zoom: f32,
    middle: [f32; 2],
    /// Where the brush of a stroke pressed last.
    dab: Option<[f32; 2]>,
}

impl Window {
    pub(super) fn open(
        owner: String,
        sprite: &SpriteRenderer,
        texture: Arc<Texture>,
        file: Option<(String, String, Rig2d, Arc<[u8]>)>,
        boned: bool,
    ) -> Result<Self, String> {
        let picture = Picture::of(sprite, &texture)?;
        let (file, opened, before) = match file {
            Some((id, source, rig, bytes)) => (Some((id, source)), Some(rig), Some(bytes)),
            None => (None, None, None),
        };
        let radius = (picture.size()[0].max(picture.size()[1]) as f32 / 10.0).max(1.0);
        let draft = Draft::open(picture, opened.clone())?;
        Ok(Self {
            owner,
            file,
            before,
            opened,
            settings: draft.rig().settings,
            draft,
            texture,
            image: None,
            tab: Tab::Bones,
            mode: RigBrushMode::Add,
            radius,
            strength: 0.3,
            create_bones: !boned,
            error: None,
            zoom: 1.0,
            middle: [0.5; 2],
            dab: None,
        })
    }

    /// Take the picture again when its file changed on disk. The bones and
    /// the mesh stay until Make Mesh.
    pub(super) fn follow(&mut self, sprite: &SpriteRenderer, texture: &Arc<Texture>) {
        if Arc::ptr_eq(&self.texture, texture) {
            return;
        }
        self.texture = texture.clone();
        match Picture::of(sprite, texture) {
            Ok(picture) => {
                self.draft.picture = picture;
                self.image = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn show(&mut self, ctx: &egui::Context) -> Option<Close> {
        let modal = egui::Modal::new(egui::Id::unique("rig-2d"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                let screen = ui.ctx().content_rect();
                ui.set_width((screen.width() - 96.0).clamp(360.0, 1180.0));
                ui.heading(Text::Rig2dWindow.plain());
                let height = (screen.height() - 230.0).clamp(220.0, 760.0);
                ui.horizontal_top(|ui| {
                    let canvas = (ui.available_width() - 300.0).max(200.0);
                    ui.vertical(|ui| {
                        self.canvas(ui, egui::vec2(canvas, height));
                        let hint = match self.tab {
                            Tab::Bones => Text::Rig2dBonesHelp,
                            Tab::Weights => Text::Rig2dWeightsHelp,
                            Tab::Pose => Text::Rig2dPoseHelp,
                        };
                        ui.label(egui::RichText::new(hint.plain()).weak());
                    });
                    ui.vertical(|ui| {
                        ui.set_width(280.0);
                        egui::ScrollArea::vertical()
                            .max_height(height)
                            .show(ui, |ui| self.side(ui));
                    });
                });
                if let Some(error) = &self.error {
                    ui_kit::status_warning(ui, error).on_hover_text(error);
                }
                self.footer(ui)
            });
        let typing = ctx.text_edit_focused();
        let (mut undo, mut redo, mut delete) = (false, false, false);
        if modal.is_top_modal && !typing {
            ctx.input_mut(|input| {
                let command = egui::Modifiers::COMMAND;
                redo = input.consume_key(command | egui::Modifiers::SHIFT, egui::Key::Z);
                undo = input.consume_key(command, egui::Key::Z);
                delete = input.consume_key(egui::Modifiers::NONE, egui::Key::Delete);
            });
        }
        if undo {
            self.draft.undo();
        }
        if redo {
            self.draft.redo();
        }
        if let Some(bone) = self
            .draft
            .selected
            .filter(|_| delete && self.tab == Tab::Bones)
        {
            self.draft.remove(bone);
        }
        let escape = modal.is_top_modal
            && !egui::Popup::is_any_open(ctx)
            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        if escape {
            Some(Close::Cancel)
        } else {
            modal.inner
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui) -> Option<Close> {
        ui.horizontal(|ui| {
            for (label, ready, redo) in [
                (Text::Rig2dUndo, self.draft.can_undo(), false),
                (Text::Rig2dRedo, self.draft.can_redo(), true),
            ] {
                let hint = if redo {
                    Text::Rig2dRedoHint
                } else {
                    Text::Rig2dUndoHint
                };
                if button(ui, label, ready, hint) {
                    if redo {
                        self.draft.redo();
                    } else {
                        self.draft.undo();
                    }
                }
            }
            let bones = !self.draft.rig().bones.is_empty();
            ui.add_enabled(
                bones,
                egui::Checkbox::new(&mut self.create_bones, Text::Rig2dCreateBones.plain()),
            )
            .on_hover_text(Text::Rig2dCreateBonesHint.plain())
            .on_disabled_hover_text(Text::Rig2dNoBonesYet.plain());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let apply = editor_theme::primary_button(ui, Text::Rig2dApply.plain())
                    .on_hover_text(Text::Rig2dApplyHint.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::Rig2dApply, apply.id);
                let cancel = ui_kit::button(ui, Text::ComponentCancel.plain())
                    .on_hover_text(Text::Rig2dCancelHint.plain());
                if apply.clicked() {
                    Some(Close::Apply)
                } else if cancel.clicked() {
                    Some(Close::Cancel)
                } else {
                    None
                }
            })
            .inner
        })
        .inner
    }

    fn side(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            for (tab, label, hint) in [
                (Tab::Bones, Text::Rig2dBones, Text::Rig2dBonesHint),
                (Tab::Weights, Text::Rig2dWeights, Text::Rig2dWeightsHint),
                (Tab::Pose, Text::Rig2dPose, Text::Rig2dPoseHint),
            ] {
                if ui
                    .selectable_label(self.tab == tab, label.plain())
                    .on_hover_text(hint.plain())
                    .clicked()
                {
                    self.draft.release();
                    self.tab = tab;
                }
            }
        });
        if self.draft.picture_changed() {
            ui_kit::status_warning(ui, Text::Rig2dPictureChanged.plain());
        }
        match self.tab {
            Tab::Bones => {
                self.bone_list(ui);
                self.bone_fields(ui);
                self.mesh_fields(ui);
            }
            Tab::Weights => {
                self.bone_list(ui);
                self.brush_fields(ui);
            }
            Tab::Pose => {
                self.bone_list(ui);
                let turned = self.draft.turns.iter().any(|turn| *turn != 0.0);
                if button(ui, Text::Rig2dPoseReset, turned, Text::Rig2dPoseResetHint) {
                    self.draft.turns.fill(0.0);
                }
            }
        }
    }

    /// The bones, each under the one it is on.
    fn bone_list(&mut self, ui: &mut egui::Ui) {
        ui_kit::section_title(ui, Text::Rig2dBones.plain());
        let rig = self.draft.rig();
        if rig.bones.is_empty() {
            ui.label(egui::RichText::new(Text::Rig2dNoBonesYet.plain()).weak());
            return;
        }
        let parents = rig.parents();
        let mut rows: Vec<(usize, usize)> = Vec::with_capacity(parents.len());
        let mut open: Vec<(usize, usize)> = (0..parents.len())
            .rev()
            .filter(|&bone| parents[bone].is_none())
            .map(|bone| (bone, 0))
            .collect();
        while let Some((bone, depth)) = open.pop() {
            rows.push((bone, depth));
            let below = (0..parents.len()).rev();
            open.extend(
                below
                    .filter(|&at| parents[at] == Some(bone))
                    .map(|at| (at, depth + 1)),
            );
        }
        let mut picked = None;
        for (bone, depth) in rows {
            ui.horizontal(|ui| {
                ui.add_space(depth as f32 * ui_kit::tokens::SPACE_M);
                let shown = self.draft.selected == Some(bone);
                if ui.selectable_label(shown, &rig.bones[bone].name).clicked() {
                    picked = Some(bone);
                }
            });
        }
        if picked.is_some() {
            self.draft.selected = picked;
        }
    }

    fn bone_fields(&mut self, ui: &mut egui::Ui) {
        let Some(index) = self.draft.selected else {
            return;
        };
        let bone = self.draft.rig().bones[index].clone();
        ui.push_id(("rig-bone", index), |ui| {
            ui_kit::property_row_with_label(ui, Text::Rig2dName.plain(), |ui, id| {
                let mut name = bone.name.clone();
                let width = ui.available_width();
                let response = component_field::text(ui, &mut name, |edit| {
                    edit.desired_width(width).char_limit(Rig2d::MAX_BONE_NAME)
                })
                .labelled_by(id)
                .on_hover_text(Text::Rig2dNameHint.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::Rig2dName, response.id);
                let _ = response;
                if name != bone.name {
                    let taken = !self.draft.rename(index, &name);
                    self.error = taken.then(|| Text::Rig2dNameTaken.plain().to_owned());
                }
            });
            ui_kit::property_row_with_label(ui, Text::Rig2dParent.plain(), |ui, id| {
                let none = Text::Rig2dNoParent.plain();
                let mut chosen = None;
                egui::ComboBox::from_id_salt("rig-parent")
                    .width(ui.available_width())
                    .truncate()
                    .selected_text(bone.parent.as_deref().unwrap_or(none))
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(bone.parent.is_none(), none).clicked() {
                            chosen = Some(None);
                        }
                        for other in self.draft.parents_for(index) {
                            let name = &self.draft.rig().bones[other].name;
                            let held = bone.parent.as_ref() == Some(name);
                            if ui.selectable_label(held, name).clicked() {
                                chosen = Some(Some(other));
                            }
                        }
                    })
                    .response
                    .labelled_by(id)
                    .on_hover_text(Text::Rig2dParentHint.plain());
                if let Some(parent) = chosen {
                    self.draft.set_parent(index, parent);
                }
            });
            let mut order = bone.order;
            if number(
                ui,
                Text::Rig2dOrder,
                &mut order,
                0.05,
                -100..=100,
                Text::Rig2dOrderHint,
            ) {
                self.draft.set_order(index, order);
            }
            if button(ui, Text::Rig2dDelete, true, Text::Rig2dDeleteHint) {
                self.draft.remove(index);
            }
        });
    }

    fn mesh_fields(&mut self, ui: &mut egui::Ui) {
        ui_kit::section_title(ui, Text::Rig2dMesh.plain());
        number(
            ui,
            Text::Rig2dDetail,
            &mut self.settings.detail,
            0.05,
            RigSettings::DETAIL,
            Text::Rig2dDetailHint,
        );
        let mut alpha = u32::from(self.settings.alpha);
        number(
            ui,
            Text::Rig2dAlpha,
            &mut alpha,
            0.2,
            1..=255,
            Text::Rig2dAlphaHint,
        );
        self.settings.alpha = alpha as u8;
        if button(ui, Text::Rig2dMakeMesh, true, Text::Rig2dMakeMeshHint) {
            self.error = self.draft.make_mesh(self.settings).err();
        }
        let rig = self.draft.rig();
        ui.label(
            Text::Rig2dMeshSize
                .plain()
                .replace("{points}", &rig.points.len().to_string())
                .replace("{triangles}", &rig.triangles.len().to_string()),
        );
    }

    fn brush_fields(&mut self, ui: &mut egui::Ui) {
        ui_kit::section_title(ui, Text::Rig2dBrush.plain());
        ui_kit::property_row_with_label(ui, Text::Rig2dBrushMode.plain(), |ui, _| {
            for (mode, label, hint) in [
                (RigBrushMode::Add, Text::Rig2dAdd, Text::Rig2dAddHint),
                (
                    RigBrushMode::Subtract,
                    Text::Rig2dSubtract,
                    Text::Rig2dSubtractHint,
                ),
                (
                    RigBrushMode::Smooth,
                    Text::Rig2dSmooth,
                    Text::Rig2dSmoothHint,
                ),
            ] {
                ui.selectable_value(&mut self.mode, mode, label.plain())
                    .on_hover_text(hint.plain());
            }
        });
        let most = Rig2d::MAX_FRAME as f32;
        number(
            ui,
            Text::Rig2dRadius,
            &mut self.radius,
            0.2,
            0.5..=most,
            Text::Rig2dRadiusHint,
        );
        number(
            ui,
            Text::Rig2dStrength,
            &mut self.strength,
            0.01,
            0.01..=1.0,
            Text::Rig2dStrengthHint,
        );
        let differ = !self.draft.worked_out() && !self.draft.rig().bones.is_empty();
        if button(ui, Text::Rig2dWorkOut, differ, Text::Rig2dWorkOutHint) {
            self.draft.work_out_weights();
        }
    }

    /// The picture fitted into `size`, then zoomed about the pointer with
    /// the wheel and moved with the middle or right button.
    fn canvas(&mut self, ui: &mut egui::Ui, size: egui::Vec2) {
        let (area, response) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::Rig2dWindow, response.id);
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, ui.visuals().extreme_bg_color);
        let rect = self.draft.rig().rect;
        let frame = [rect[2] as f32, rect[3] as f32];
        let fit = (area.width() / frame[0]).min(area.height() / frame[1]) * 0.94;
        if let Some(pointer) = response.hover_pos() {
            let wheel = ui.input(|input| input.smooth_scroll_delta.y);
            if wheel != 0.0 {
                let before = self.place(area, frame, fit, pointer);
                self.zoom = (self.zoom * (wheel * 0.004).exp()).clamp(1.0, 32.0);
                let after = self.place(area, frame, fit, pointer);
                for side in 0..2 {
                    self.middle[side] += (before[side] - after[side]) / frame[side];
                }
            }
        }
        let other = [egui::PointerButton::Middle, egui::PointerButton::Secondary];
        if other.iter().any(|button| response.dragged_by(*button)) {
            let by = response.drag_delta() / (fit * self.zoom);
            self.middle[0] -= by.x / frame[0];
            self.middle[1] -= by.y / frame[1];
        }
        self.middle = self.middle.map(|side| side.clamp(0.0, 1.0));
        let scale = fit * self.zoom;
        self.pointer(&response, area, frame, fit);
        let corner = area.center()
            - egui::vec2(self.middle[0] * frame[0], self.middle[1] * frame[1]) * scale;
        let to_screen = |[x, y]: [f32; 2]| corner + egui::vec2(x, y) * scale;
        painter.rect_stroke(
            egui::Rect::from_min_size(corner, egui::vec2(frame[0], frame[1]) * scale),
            0.0,
            egui::Stroke::new(1.0, ui.visuals().weak_text_color()),
            egui::StrokeKind::Outside,
        );
        self.draw(ui, &painter, &to_screen);
        if self.tab == Tab::Weights {
            if let Some(pointer) = response.hover_pos() {
                let color = ui.visuals().selection.stroke.color;
                painter.circle_stroke(pointer, self.radius * scale, egui::Stroke::new(1.0, color));
            }
        }
    }

    /// The place in the picture under a point of the window.
    fn place(&self, area: egui::Rect, frame: [f32; 2], fit: f32, at: egui::Pos2) -> [f32; 2] {
        let by = (at - area.center()) / (fit * self.zoom);
        [
            self.middle[0] * frame[0] + by.x,
            self.middle[1] * frame[1] + by.y,
        ]
    }

    fn pointer(&mut self, response: &egui::Response, area: egui::Rect, frame: [f32; 2], fit: f32) {
        let primary = egui::PointerButton::Primary;
        let reach = REACH / (fit * self.zoom);
        let at = (response.interact_pointer_pos()).map(|at| self.place(area, frame, fit, at));
        // A drag starts where the button went down, not where it was
        // noticed.
        let pressed = (response.ctx.input(|input| input.pointer.press_origin()))
            .map(|at| self.place(area, frame, fit, at));
        let started = response.drag_started_by(primary);
        let held = response.dragged_by(primary);
        if let Some(at) = at {
            match self.tab {
                Tab::Bones => {
                    if started {
                        self.error = None;
                        let fresh = response.ctx.input(|input| input.modifiers.shift);
                        self.draft.press(pressed.unwrap_or(at), reach, fresh);
                    }
                    if held {
                        if let Err(error) = self.draft.drag(at, reach) {
                            self.error = Some(error);
                        }
                    }
                    if response.clicked_by(primary) {
                        self.draft.selected = match self.draft.at(at, reach) {
                            Grab::Start(bone) | Grab::Tip(bone) | Grab::Whole(bone, _) => {
                                Some(bone)
                            }
                            Grab::New(_) => None,
                        };
                    }
                }
                Tab::Weights => {
                    // Pressed again only after it moved, so holding still
                    // does not run to full.
                    let moved = |last: [f32; 2]| {
                        (at[0] - last[0]).hypot(at[1] - last[1]) >= self.radius * 0.2
                    };
                    let press = (held && self.dab.is_none_or(moved))
                        || (response.clicked_by(primary) && self.dab.is_none());
                    if let Some(bone) = self.draft.selected.filter(|_| press) {
                        self.dab = Some(at);
                        self.draft.paint(&RigBrush {
                            bone,
                            mode: self.mode,
                            center: at,
                            radius: self.radius,
                            strength: self.strength,
                        });
                    }
                }
                Tab::Pose => {
                    if started || response.clicked_by(primary) {
                        self.draft.press_pose(pressed.unwrap_or(at), reach);
                    }
                    if held {
                        self.draft.drag_pose(at);
                    }
                }
            }
        }
        if response.drag_stopped() || response.clicked() {
            self.draft.release();
            self.dab = None;
        }
    }

    fn draw(
        &mut self,
        ui: &egui::Ui,
        painter: &egui::Painter,
        to_screen: &dyn Fn([f32; 2]) -> egui::Pos2,
    ) {
        let image = self.image(ui.ctx());
        let corners = self.draft.corners();
        let draft = &self.draft;
        let rig = draft.rig();
        let posed = self.tab == Tab::Pose;
        let points = if posed {
            draft.posed_points()
        } else {
            rig.points.clone()
        };
        let [width, height] = [rig.rect[2] as f32, rig.rect[3] as f32];
        let mesh = |picture: bool, color: &dyn Fn(usize) -> egui::Color32| {
            let mut mesh = if picture {
                egui::Mesh::with_texture(image.id())
            } else {
                egui::Mesh::default()
            };
            mesh.vertices = (points.iter().zip(&rig.points).enumerate())
                .map(|(index, (&at, rest))| egui::epaint::Vertex {
                    pos: to_screen(at),
                    uv: if picture {
                        egui::pos2(rest[0] / width, rest[1] / height)
                    } else {
                        egui::epaint::WHITE_UV
                    },
                    color: color(index),
                })
                .collect();
            mesh.indices.extend(corners.iter());
            mesh
        };
        if posed {
            painter.add(mesh(true, &|_| egui::Color32::WHITE));
        } else {
            // The whole picture, so that what the mesh leaves out shows.
            let whole = egui::Rect::from_min_max(to_screen([0.0; 2]), to_screen([width, height]));
            let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
            painter.image(image.id(), whole, uv, egui::Color32::WHITE);
        }
        let accent = ui.visuals().selection.stroke.color;
        if let Some(bone) = draft.selected.filter(|_| self.tab == Tab::Weights) {
            painter.add(mesh(false, &|index| {
                let share = (rig.weights[index].iter())
                    .find(|(held, _)| *held as usize == bone)
                    .map_or(0.0, |(_, share)| *share);
                accent.gamma_multiply(share * 0.85)
            }));
        }
        if !posed {
            let line = egui::Stroke::new(1.0, ui.visuals().text_color().gamma_multiply(0.35));
            for corners in &rig.triangles {
                let corners = corners.map(|corner| to_screen(rig.points[corner as usize]));
                painter.add(egui::Shape::closed_line(corners.to_vec(), line));
            }
        }
        let bones = if posed {
            draft.posed_bones()
        } else {
            (rig.bones.iter())
                .map(|bone| (bone.from, bone.to))
                .collect()
        };
        let plain = ui.visuals().text_color();
        for (index, (from, to)) in bones.into_iter().enumerate() {
            let color = if draft.selected == Some(index) {
                accent
            } else {
                plain
            };
            draw_bone(painter, to_screen(from), to_screen(to), color);
        }
    }

    /// The frame as an egui texture, made smaller when it is very large.
    fn image(&mut self, ctx: &egui::Context) -> egui::TextureHandle {
        if let Some(image) = &self.image {
            return image.clone();
        }
        let picture = &self.draft.picture;
        let [width, height] = picture.size();
        let step = width.max(height).div_ceil(SHOWN).max(1);
        let size = [width, height].map(|side| side.div_ceil(step) as usize);
        let mut rgba = Vec::with_capacity(size[0] * size[1] * 4);
        for y in (0..height).step_by(step as usize) {
            for x in (0..width).step_by(step as usize) {
                let at = (y as usize * width as usize + x as usize) * 4;
                rgba.extend_from_slice(&picture.rgba[at..at + 4]);
            }
        }
        let image = egui::ColorImage::from_rgba_unmultiplied(size, &rgba);
        let handle = ctx.load_texture("rig-2d", image, egui::TextureOptions::NEAREST);
        self.image = Some(handle.clone());
        handle
    }
}

/// A slim diamond from where the bone turns to its tip.
fn draw_bone(painter: &egui::Painter, from: egui::Pos2, to: egui::Pos2, color: egui::Color32) {
    let along = to - from;
    let side = egui::vec2(-along.y, along.x).normalized() * (along.length() * 0.12).min(7.0);
    let wide = from + along * 0.2;
    painter.add(egui::Shape::convex_polygon(
        vec![from, wide + side, to, wide - side],
        color.gamma_multiply(0.45),
        egui::Stroke::new(1.5, color),
    ));
    painter.circle_filled(from, 4.0, color);
    painter.circle_stroke(to, 3.0, egui::Stroke::new(1.5, color));
}

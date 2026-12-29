//! A Canvas in the world while editing: its Inspector rows, its outline in
//! the Scene view, and its picture by itself in Edit Canvas.
use super::component_game_ui::selection;
use super::*;
use crate::scene_editor::component_field;
use crate::ui_kit;
use rot_scene::game_ui::world::{
    UiFaceCamera, UiWorldCanvas, UiWorldFrame, MAX_CANVAS_METRES, MAX_CANVAS_REACH,
    MAX_PIXELS_PER_METRE,
};
use rot_scene::game_ui::{UiCanvas, UiFrame};
use rot_scene::physics_settings::{PhysicsSettings, LAYER_COUNT};
use std::sync::Arc;

/// Space, and what a Canvas in the world adds.
pub(super) fn fields(ui: &mut egui::Ui, canvas: &mut UiCanvas, layers: Option<&PhysicsSettings>) {
    let mut world = canvas.world.is_some();
    ui_kit::with_row_tip(ui, Some(Text::UiSpaceHint.plain()), |ui| {
        selection(
            ui,
            Text::UiSpace,
            &mut world,
            &[(false, Text::UiSpaceScreen), (true, Text::UiSpaceWorld)],
        );
    });
    if world != canvas.world.is_some() {
        canvas.world = world.then(UiWorldCanvas::default);
        // Only a screen has a notch.
        canvas.safe_area &= !world;
    }
    let Some(world) = &mut canvas.world else {
        return;
    };
    let mut metres = |label, hint, value: &mut f32, range| {
        number(ui, label, hint, value, 0.01, range, " m");
    };
    let sides = 0.01..=MAX_CANVAS_METRES;
    let [width, height] = &mut world.size;
    metres(Text::UiWidth, Text::UiWorldSizeHint, width, sides.clone());
    metres(Text::UiHeight, Text::UiWorldSizeHint, height, sides);
    number(
        ui,
        Text::UiPixelsPerMetre,
        Text::UiPixelsPerMetreHint,
        &mut world.pixels_per_metre,
        1.0,
        1.0..=MAX_PIXELS_PER_METRE,
        "",
    );
    if world.pixels_limited() {
        let [width, height] = world.pixels();
        ui_kit::property_row(ui, Text::UiPictureSize.plain(), |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!("{width} × {height}"))
                        .color(ui.visuals().warn_fg_color),
                )
                .truncate(),
            )
            .on_hover_text(Text::UiPictureSizeHint.plain());
        });
    }
    ui_kit::with_row_tip(ui, Some(Text::UiFaceCameraHint.plain()), |ui| {
        selection(
            ui,
            Text::UiFaceCamera,
            &mut world.face_camera,
            &[
                (UiFaceCamera::Off, Text::TimelineValueOff),
                (UiFaceCamera::Upright, Text::UiFaceCameraUpright),
                (UiFaceCamera::Full, Text::UiFaceCameraFull),
            ],
        );
    });
    let sided = ui_kit::checkbox_row(ui, &mut world.double_sided, Text::DoubleSided.plain())
        .on_hover_text(Text::UiDoubleSidedHint.plain());
    if sided.changed() {
        component_field::note(ui, Text::DoubleSided);
    }
    number(
        ui,
        Text::UiReach,
        Text::UiReachHint,
        &mut world.reach,
        0.1,
        0.0..=MAX_CANVAS_REACH,
        " m",
    );
    if let Some(layers) = layers.filter(|_| world.reach > 0.0) {
        blocked_by(ui, &mut world.blocked_by, layers);
    }
}

fn number(
    ui: &mut egui::Ui,
    label: Text,
    hint: Text,
    value: &mut f32,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number_with_suffix(ui, value, label, speed, range, suffix)
            .labelled_by(id)
            .on_hover_text(hint.plain());
    });
}

/// One tick for each named project layer, as a Light's Affects Layers.
fn blocked_by(ui: &mut egui::Ui, blocked: &mut u32, layers: &PhysicsSettings) {
    let before = *blocked;
    ui_kit::property_row_with_label(ui, Text::UiBlockedBy.plain(), |ui, label| {
        ui.vertical(|ui| {
            for layer in 0..LAYER_COUNT as u8 {
                let Some(name) = layers.name(layer) else {
                    continue;
                };
                let bit = 1u32 << layer;
                let mut on = *blocked & bit != 0;
                let tick = ui
                    .push_id(("canvas-blocked", layer), |ui| ui.checkbox(&mut on, name))
                    .inner
                    .labelled_by(label)
                    .on_hover_text(Text::UiBlockedByHint.plain());
                if tick.changed() {
                    *blocked ^= bit;
                }
            }
        });
    });
    if *blocked != before {
        component_field::note(ui, Text::UiBlockedBy);
    }
}

impl ComponentWorkspace {
    /// The project's fonts for the Canvases in the world of the scene shown;
    /// nothing without one.
    pub(super) fn world_canvas_fonts(&mut self) -> Option<Arc<rot_app::game_fonts::GameFonts>> {
        let playing = self.runtime.displayed_frame();
        let playing = playing.and_then(|frame| frame.draw_frame.as_ref()?.ui_world());
        let stopped = self.preview.as_ref().ok();
        if playing.is_none() && stopped.and_then(|preview| preview.ui_world()).is_none() {
            return None;
        }
        Some(self.game_project_fonts().fonts.clone())
    }
}

/// The world canvas a selected object is or is in, as a frame of its own
/// with its width over its height, for Edit Canvas.
pub(in crate::scene_editor) fn to_design(
    frame: &UiWorldFrame,
    parents: &[Option<usize>],
    selected: Option<usize>,
) -> Option<(
    UiFrame,
    Option<Arc<rot_scene::game_ui::fit::UiFitPlan>>,
    f32,
)> {
    std::iter::successors(selected, |&index| parents.get(index).copied().flatten()).find_map(
        |index| {
            let canvas =
                (frame.plan.canvases.iter()).position(|entry| entry.owner_index == index)?;
            let entry = &frame.plan.canvases[canvas];
            let [width, height] = entry.settings.pixels();
            let aspect = width as f32 / height as f32;
            Some((frame.ui(canvas), entry.fit.clone(), aspect))
        },
    )
}

/// The edges of the selected canvases where the Scene view draws them.
pub(super) fn draw_outlines(
    ui: &egui::Ui,
    interaction: &rot_render::ViewportInteraction,
    frame: &UiWorldFrame,
    selected: impl Fn(&str) -> bool,
) {
    let view_projection = glam::Mat4::from_cols_array_2d(&interaction.projection)
        * glam::Mat4::from_cols_array_2d(&interaction.view);
    let edges = rot_render::world_ui::edges(frame, view_projection, interaction.rect, selected);
    let painter = ui.painter().with_clip_rect(interaction.rect);
    let stroke = egui::Stroke::new(1.5, crate::editor_theme::colors(ui).accent);
    for [from, to] in edges {
        painter.line_segment([from, to], stroke);
    }
}

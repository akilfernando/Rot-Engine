//! The rows that set a terrain shape, shared by the Shape Terrain window and
//! the Sculpt Terrain bar's Settings.
use crate::strings::Text;
use crate::ui_kit;
use eframe::egui::{self, DragValue};
use rot_assets::{TerrainErosion, TerrainJoin, TerrainNoise, TerrainStamp, TERRAIN_EXTENT};

pub(super) fn row(
    ui: &mut egui::Ui,
    name: Text,
    tip: Text,
    add: impl FnOnce(&mut egui::Ui) -> egui::Response,
) {
    ui_kit::with_row_tip(ui, Some(tip.plain()), |ui| {
        ui_kit::property_row_with_label(ui, name.plain(), |ui, label| {
            add(ui).labelled_by(label).on_hover_text(tip.plain());
        });
    });
}

fn check(ui: &mut egui::Ui, value: &mut bool, name: Text, tip: Text) {
    ui_kit::checkbox_row(ui, value, name.plain()).on_hover_text(tip.plain());
}

/// Units along the ground or up.
pub(super) fn units(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> egui::Response {
    let speed = f64::from(value.abs().max(1.0)) * 0.01;
    ui.add(DragValue::new(value).speed(speed).range(range))
}

pub(super) fn noise_rows(ui: &mut egui::Ui, noise: &mut TerrainNoise) {
    row(
        ui,
        Text::TerrainNoiseSeed,
        Text::TerrainNoiseSeedTip,
        |ui| ui.add(DragValue::new(&mut noise.seed)),
    );
    row(
        ui,
        Text::TerrainNoiseSize,
        Text::TerrainNoiseSizeTip,
        |ui| units(ui, &mut noise.size, TERRAIN_EXTENT),
    );
    row(
        ui,
        Text::TerrainNoiseDetail,
        Text::TerrainNoiseDetailTip,
        |ui| ui.add(DragValue::new(&mut noise.detail).speed(0.05).range(1..=8)),
    );
    row(
        ui,
        Text::TerrainNoiseRoughness,
        Text::TerrainNoiseRoughnessTip,
        |ui| {
            ui.add(
                DragValue::new(&mut noise.roughness)
                    .speed(0.01)
                    .range(0.0..=1.0),
            )
        },
    );
    row(
        ui,
        Text::TerrainNoiseTerraces,
        Text::TerrainNoiseTerracesTip,
        |ui| {
            let response = ui.add(
                DragValue::new(&mut noise.terraces)
                    .speed(0.05)
                    .range(0..=32),
            );
            // One step is no terrace; the shape takes 0 or 2 and up.
            if noise.terraces == 1 {
                noise.terraces = 2;
            }
            response
        },
    );
    check(
        ui,
        &mut noise.ridges,
        Text::TerrainNoiseRidges,
        Text::TerrainNoiseRidgesTip,
    );
}

pub(super) fn stamp_rows(ui: &mut egui::Ui, stamp: &mut TerrainStamp) {
    row(
        ui,
        Text::TerrainStampJoin,
        Text::TerrainStampJoinTip,
        |ui| {
            let label = |join| {
                match join {
                    TerrainJoin::Add => Text::TerrainStampAdd,
                    TerrainJoin::Subtract => Text::TerrainStampSubtract,
                    TerrainJoin::Highest => Text::TerrainStampHighest,
                    TerrainJoin::Lowest => Text::TerrainStampLowest,
                }
                .plain()
            };
            egui::ComboBox::from_id_salt("terrain-stamp-join")
                .selected_text(label(stamp.join))
                .show_ui(ui, |ui| {
                    for join in TerrainJoin::ALL {
                        ui.selectable_value(&mut stamp.join, join, label(join));
                    }
                })
                .response
        },
    );
    row(
        ui,
        Text::TerrainStampTurn,
        Text::TerrainStampTurnTip,
        |ui| {
            ui.add(
                DragValue::new(&mut stamp.turn)
                    .speed(1.0)
                    .range(-360.0..=360.0)
                    .suffix("°"),
            )
        },
    );
    row(
        ui,
        Text::TerrainStampFalloff,
        Text::TerrainStampFalloffTip,
        |ui| {
            ui.add(
                DragValue::new(&mut stamp.falloff)
                    .speed(0.01)
                    .range(0.0..=1.0),
            )
        },
    );
}

pub(super) fn erosion_rows(ui: &mut egui::Ui, erosion: &mut TerrainErosion) {
    check(
        ui,
        &mut erosion.water,
        Text::TerrainErosionWater,
        Text::TerrainErosionWaterTip,
    );
    check(
        ui,
        &mut erosion.slides,
        Text::TerrainErosionSlides,
        Text::TerrainErosionSlidesTip,
    );
    row(
        ui,
        Text::TerrainErosionRest,
        Text::TerrainErosionRestTip,
        |ui| {
            ui.add_enabled(
                erosion.slides,
                DragValue::new(&mut erosion.rest)
                    .speed(0.5)
                    .range(5.0..=80.0)
                    .suffix("°"),
            )
        },
    );
    row(
        ui,
        Text::TerrainNoiseSeed,
        Text::TerrainErosionSeedTip,
        |ui| ui.add_enabled(erosion.water, DragValue::new(&mut erosion.seed)),
    );
}

//! Inspector rows for a Lens Flare: a preset, the whole flare's Intensity,
//! Color, Size and Source Radius, a small picture of it, and its elements.
use super::component_field;
use super::component_game_ui::texture_row;
use super::component_particles::{choice, number};
use crate::scene_editor::component_workspace::component_inspector::AddComponent;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_assets::AssetStore;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::lens_flare::{FlareElement, FlarePreset, FlareShape, LensFlare};

const PRESETS: [(FlarePreset, Text); 3] = [
    (FlarePreset::Sun, Text::FlareSun),
    (FlarePreset::Lamp, Text::FlareLamp),
    (FlarePreset::Streak, Text::FlareStreak),
];
const SHAPES: [(FlareShape, Text); 4] = [
    (FlareShape::Disc, Text::FlareDisc),
    (FlareShape::Ring, Text::FlareRing),
    (FlareShape::Streak, Text::FlareStreak),
    (FlareShape::Texture, Text::UiTexture),
];

/// An object holds one Lens Flare.
pub(in crate::scene_editor) fn can_add(kind: &AddComponent, owner: &ObjectNode) -> bool {
    !matches!(kind, AddComponent::LensFlare)
        || !(owner.components.iter()).any(|part| matches!(part.kind, Component::LensFlare(_)))
}

pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    flare: &mut LensFlare,
    assets: Option<&AssetStore>,
    legacy_display: bool,
) {
    ui_kit::property_row_with_label(ui, Text::FlarePreset.plain(), |ui, _| {
        ui.horizontal_wrapped(|ui| {
            for (preset, name) in PRESETS {
                if ui
                    .button(name.plain())
                    .on_hover_text(Text::FlarePresetHint.plain())
                    .clicked()
                {
                    let look = preset.flare();
                    flare.elements = look.elements;
                    flare.size = look.size;
                    flare.source_radius = look.source_radius;
                    component_field::note(ui, Text::FlarePreset);
                }
            }
        });
    });
    picture(ui, flare);
    let tip = |ui: &mut egui::Ui, hint: Text, row: &mut dyn FnMut(&mut egui::Ui)| {
        ui_kit::with_row_tip(ui, Some(hint.plain()), row);
    };
    tip(ui, Text::FlareIntensityHint, &mut |ui| {
        let range = LensFlare::INTENSITY;
        number(
            ui,
            Text::Intensity,
            &mut flare.intensity,
            0.02,
            range,
            false,
            "",
        );
    });
    tint(ui, &mut flare.color, Text::FlareColorHint);
    tip(ui, Text::FlareSizeHint, &mut |ui| {
        number(
            ui,
            Text::ComponentSize,
            &mut flare.size,
            0.01,
            LensFlare::SIZE,
            false,
            "",
        );
    });
    tip(ui, Text::FlareSourceRadiusHint, &mut |ui| {
        let range = LensFlare::SOURCE_RADIUS;
        number(
            ui,
            Text::FlareSourceRadius,
            &mut flare.source_radius,
            0.01,
            range,
            false,
            "",
        );
    });
    ui_kit::section(ui, Text::FlareElements.plain(), true, |ui| {
        let mut remove = None;
        for (index, element) in flare.elements.iter_mut().enumerate() {
            ui.push_id(("flare-element", index), |ui| {
                let shape = SHAPES.iter().find(|(shape, _)| *shape == element.shape);
                let name = shape.map_or("", |(_, name)| name.plain());
                egui::CollapsingHeader::new(format!("{} · {name}", index + 1))
                    .id_salt("flare-element")
                    .show(ui, |ui| {
                        element_rows(ui, element, assets);
                        if ui_kit::button(ui, Text::FlareRemoveElement.plain())
                            .on_hover_text(Text::FlareRemoveElementHint.plain())
                            .clicked()
                        {
                            remove = Some(index);
                        }
                    });
            });
        }
        if let Some(index) = remove {
            flare.elements.remove(index);
            component_field::note(ui, Text::FlareElements);
        }
        let room = flare.elements.len() < LensFlare::MAX_ELEMENTS;
        let add = ui
            .add_enabled(room, egui::Button::new(Text::FlareAddElement.plain()))
            .on_hover_text(Text::FlareAddElementHint.plain())
            .on_disabled_hover_text(Text::FlareElementsFull.plain());
        if add.clicked() {
            flare.elements.push(FlareElement::default());
            component_field::note(ui, Text::FlareElements);
        }
    });
    if legacy_display {
        ui.weak(Text::FlareSurfaceHdrOnly.plain());
    }
}

fn element_rows(ui: &mut egui::Ui, element: &mut FlareElement, assets: Option<&AssetStore>) {
    ui_kit::with_row_tip(ui, Some(Text::FlareShapeHint.plain()), |ui| {
        choice(ui, Text::FlareShape, &mut element.shape, false, &SHAPES)
    });
    let textured = element.shape == FlareShape::Texture;
    if textured {
        let words = (Text::UiTexture, Text::FlareTextureHint);
        texture_row(ui, &mut element.texture, assets, false, words);
    }
    tint(ui, &mut element.color, Text::FlareElementColorHint);
    let rows = [
        (
            Text::FlareBrightness,
            Text::FlareBrightnessHint,
            &mut element.brightness,
            FlareElement::BRIGHTNESS,
            "",
        ),
        (
            Text::FlarePosition,
            Text::FlarePositionHint,
            &mut element.position,
            FlareElement::POSITION,
            "",
        ),
        (
            Text::ComponentSize,
            Text::FlareElementSizeHint,
            &mut element.size,
            FlareElement::SIZE,
            "",
        ),
        (
            Text::FlareAngle,
            Text::FlareAngleHint,
            &mut element.angle,
            FlareElement::ANGLE,
            "°",
        ),
        (
            Text::FlareSoftness,
            Text::FlareSoftnessHint,
            &mut element.softness,
            FlareElement::SOFTNESS,
            "",
        ),
    ];
    for (label, hint, value, range, suffix) in rows {
        // A picture has edges of its own.
        if textured && label == Text::FlareSoftness {
            continue;
        }
        let step = if label == Text::FlareAngle { 1.0 } else { 0.01 };
        ui_kit::with_row_tip(ui, Some(hint.plain()), |ui| {
            number(ui, label, value, step, range, false, suffix)
        });
    }
}

fn tint(ui: &mut egui::Ui, color: &mut [f32; 3], hint: Text) {
    ui_kit::property_row_with_label(ui, Text::UiColor.plain(), |ui, row| {
        // The button can round a colour it only draws.
        let mut picked = *color;
        if ui
            .color_edit_button_rgb(&mut picked)
            .labelled_by(row)
            .on_hover_text(hint.plain())
            .changed()
        {
            *color = picked.map(|channel| channel.clamp(0.0, 1.0));
            component_field::note(ui, Text::UiColor);
        }
    });
}

/// Rings of a shape's light in the small picture, from its middle out.
const RINGS: usize = 12;
const AROUND: usize = 32;

/// As `falloff` in `flares.wgsl`.
fn falloff(distance: f32, softness: f32) -> f32 {
    let start = 1.0 - softness.max(0.02);
    let along = ((distance - start) / (1.0 - start)).clamp(0.0, 1.0);
    1.0 - along * along * (3.0 - 2.0 * along)
}

/// How bright a shape is `distance` of the way from its middle to its edge.
/// A picture shows as a plain disc here.
fn light(element: &FlareElement, distance: f32) -> f32 {
    let softness = element.softness;
    match element.shape {
        FlareShape::Ring => {
            let half_width = 0.05 + 0.15 * softness;
            falloff((distance - (1.0 - half_width)).abs() / half_width, softness)
        }
        FlareShape::Texture => falloff(distance, 0.1),
        FlareShape::Disc | FlareShape::Streak => {
            let glow = (1.0 - distance).powi(3);
            falloff(distance, softness) * (1.0 - softness) + glow * softness
        }
    }
}

/// The flare over a dark view, with its source at the upper left.
fn picture(ui: &mut egui::Ui, flare: &LensFlare) {
    let size = egui::vec2(ui.available_width(), 96.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    response.on_hover_text(Text::FlarePictureHint.plain());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, egui::Color32::from_rgb(10, 12, 18));
    let source = egui::vec2(rect.width() * -0.3, rect.height() * -0.22);
    for element in &flare.elements {
        let half = element.size * flare.size * rect.height() * 0.5;
        let height = match element.shape {
            FlareShape::Streak => (half * 0.02).max(1.0),
            _ => half,
        };
        let center = rect.center() + source * (1.0 - element.position);
        let turn = egui::emath::Rot2::from_angle(-element.angle.to_radians());
        let mut mesh = egui::Mesh::default();
        for ring in 0..=RINGS {
            let distance = ring as f32 / RINGS as f32;
            let level = flare.intensity * element.brightness * light(element, distance);
            let [r, g, b] = std::array::from_fn(|channel| {
                let light = level * element.color[channel] * flare.color[channel];
                ((1.0 - (-2.0 * light).exp()) * 255.0) as u8
            });
            // No alpha: egui then adds the colour to what is behind it.
            let color = egui::Color32::from_rgba_premultiplied(r, g, b, 0);
            for step in 0..AROUND {
                let angle = step as f32 / AROUND as f32 * std::f32::consts::TAU;
                let at = egui::vec2(angle.cos() * half, angle.sin() * height) * distance;
                mesh.colored_vertex(center + turn * at, color);
            }
        }
        for ring in 0..RINGS {
            for step in 0..AROUND {
                let next = (step + 1) % AROUND;
                let [a, b, c, d] = [
                    ring * AROUND + step,
                    ring * AROUND + next,
                    (ring + 1) * AROUND + step,
                    (ring + 1) * AROUND + next,
                ]
                .map(|vertex| vertex as u32);
                mesh.add_triangle(a, b, c);
                mesh.add_triangle(b, d, c);
            }
        }
        painter.add(mesh);
    }
}

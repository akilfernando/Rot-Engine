use super::{
    component_declared_properties::{reference_field, ReferenceKind, References, Reveal},
    component_sound_audition::{Preview, SoundAudition},
    ComponentWorkspace,
};
use crate::{
    scene_editor::{combo_focus::ComboFocus, component_field, lighting_viewport},
    strings::Text,
    ui_kit,
};
use eframe::egui;
use rot_scene::{
    audio_mixer::AudioMixerSettings,
    component_audio::{AudioSource, Rolloff},
    component_scene::Component,
};
use transform_gizmo_egui::math::DVec3;

pub(in crate::scene_editor) fn source_fields(
    ui: &mut egui::Ui,
    id: &str,
    source: &mut AudioSource,
    references: &References<'_>,
    audition: &mut SoundAudition,
    allow_preview: bool,
) -> Option<Reveal> {
    let (chosen, reveal, _) =
        ui_kit::property_row_with_label(ui, Text::AudioClip.plain(), |ui, label| {
            reference_field(
                ui,
                (Text::AudioClip.plain(), label),
                ReferenceKind::Sound,
                source.clip.as_deref(),
                references,
                false,
            )
        });
    if let Some(clip) = chosen {
        source.clip = clip;
        component_field::note(ui, Text::AudioClip);
    }
    bus_field(ui, &mut source.bus, references.audio);
    values(ui, source);
    audition.controls(
        ui,
        Preview::Source {
            gain: f64::from(source.volume),
            pitch: source.pitch,
        },
        source.clip.as_deref(),
        references.assets,
        !allow_preview,
        Some(id),
    );
    reveal
}

pub(in crate::scene_editor) fn bus_name<'a>(audio: &'a AudioMixerSettings, id: &str) -> &'a str {
    audio
        .buses
        .iter()
        .find(|bus| bus.id == id)
        .map_or(Text::AudioMissingBus.plain(), |bus| bus.name.as_str())
}

fn bus_field(ui: &mut egui::Ui, current: &mut String, audio: &AudioMixerSettings) {
    let label = Text::AudioBus;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let salt = "source-bus";
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(bus_name(audio, current))
            .show_ui(ui, |ui| {
                for bus in &audio.buses {
                    if ui.selectable_label(*current == bus.id, &bus.name).clicked() {
                        chosen = *current != bus.id;
                        current.clone_from(&bus.id);
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id);
        focus.restore(ui, &response, chosen);
        if chosen {
            component_field::note(ui, label);
        }
    });
}

pub(in crate::scene_editor) fn values(ui: &mut egui::Ui, source: &mut AudioSource) {
    for (label, value, speed, range) in [
        (Text::AudioVolume, &mut source.volume, 0.01, 0.0..=1.0),
        (Text::AudioPitch, &mut source.pitch, 0.01, 0.1..=3.0),
    ] {
        number(ui, label, value, speed, range);
    }
    for (label, value) in [
        (Text::AudioLoop, &mut source.looping),
        (Text::AudioPlayOnStart, &mut source.play_on_start),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
            if ui.checkbox(value, "").labelled_by(label_id).changed() {
                component_field::note(ui, label);
            }
        });
    }
    number(
        ui,
        Text::AudioSpatialBlend,
        &mut source.spatial_blend,
        0.01,
        0.0..=1.0,
    );
    number(
        ui,
        Text::AudioMinDistance,
        &mut source.min_distance,
        0.1,
        0.001..=source.max_distance,
    );
    number(
        ui,
        Text::AudioMaxDistance,
        &mut source.max_distance,
        0.1,
        source.min_distance..=1e6,
    );
    ui_kit::property_row_with_label(ui, Text::AudioRolloff.plain(), |ui, label_id| {
        let salt = "audio-rolloff";
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .selected_text(rolloff_label(source.rolloff).plain())
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                for value in [Rolloff::Logarithmic, Rolloff::Linear] {
                    if ui
                        .selectable_value(&mut source.rolloff, value, rolloff_label(value).plain())
                        .clicked()
                    {
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id);
        focus.restore(ui, &response, chosen);
        if chosen {
            component_field::note(ui, Text::AudioRolloff);
        }
    });
}

pub(in crate::scene_editor) fn rolloff_label(rolloff: Rolloff) -> Text {
    match rolloff {
        Rolloff::Logarithmic => Text::AudioLogarithmic,
        Rolloff::Linear => Text::AudioLinear,
    }
}

fn number(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut f32,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number(ui, value, label, speed, range)
            .labelled_by(id)
            .on_hover_text(label.plain());
    });
}

pub(super) struct Guide {
    owner: usize,
    radii: [f32; 2],
}

pub(super) fn guides(
    scene: &rot_scene::component_scene::ComponentScene,
    rows: &[(usize, usize)],
    parents: &[Option<usize>],
) -> Vec<Guide> {
    let mut enabled = vec![false; scene.objects.len()];
    let mut guides = Vec::new();
    for &(owner, _) in rows {
        let object = &scene.objects[owner];
        enabled[owner] = object.enabled && parents[owner].is_none_or(|id| enabled[id]);
        if enabled[owner] {
            guides.extend(object.components.iter().filter_map(|component| {
                if let Component::AudioSource(source) = &component.kind {
                    component.enabled.then_some(Guide {
                        owner,
                        radii: [source.min_distance, source.max_distance],
                    })
                } else {
                    None
                }
            }));
        }
    }
    guides
}

impl ComponentWorkspace {
    pub(super) fn draw_audio_guides(
        &self,
        ui: &egui::Ui,
        viewport: &rot_render::ViewportInteraction,
    ) -> Option<String> {
        if self.audio_guides.is_empty() {
            return None;
        }
        let scene = self.session.scene();
        let rect = viewport.rect;
        let vp = lighting_viewport::view_projection(viewport);
        let painter = ui.painter().with_clip_rect(rect);
        let colors = crate::editor_theme::colors(ui);
        let mut picked = None::<(f32, &str)>;
        let hit = viewport
            .response
            .clicked()
            .then(|| viewport.response.interact_pointer_pos())
            .flatten();
        for guide in &self.audio_guides {
            if self
                .view_flags
                .get(guide.owner)
                .is_some_and(|flags| flags.hidden)
            {
                continue;
            }
            let Some(world) = self.preview_world.get(guide.owner) else {
                continue;
            };
            let center = DVec3::from_array(world.w_axis.truncate().to_array());
            let object = &scene.objects[guide.owner];
            let selected = self.selection.contains(&object.id);
            let color = if selected {
                colors.accent
            } else {
                colors.secondary
            };
            if let Some((position, depth)) = lighting_viewport::project(rect, vp, center) {
                speaker(&painter, position, color);
                if hit.is_some_and(|hit| hit.distance(position) < 10.0)
                    && !self
                        .view_flags
                        .get(guide.owner)
                        .is_some_and(|flags| flags.locked)
                    && picked.is_none_or(|(current, _)| depth < current)
                {
                    picked = Some((depth, &object.id));
                }
            }
            if selected {
                range_sphere(&painter, rect, vp, center, guide.radii[0], color);
                range_sphere(
                    &painter,
                    rect,
                    vp,
                    center,
                    guide.radii[1],
                    color.gamma_multiply(0.55),
                );
            }
        }
        picked.map(|(_, id)| id.to_owned())
    }
}

fn range_sphere(
    painter: &egui::Painter,
    rect: egui::Rect,
    vp: transform_gizmo_egui::math::DMat4,
    center: DVec3,
    radius: f32,
    color: egui::Color32,
) {
    let radius = f64::from(radius);
    let stroke = egui::Stroke::new(1.0, color);
    for (x, y) in [
        (DVec3::X, DVec3::Y),
        (DVec3::X, DVec3::Z),
        (DVec3::Y, DVec3::Z),
    ] {
        let circle = |step| {
            let angle = std::f64::consts::TAU * f64::from(step) / 48.0;
            center + radius * (x * angle.cos() + y * angle.sin())
        };
        let mut previous = circle(0);
        for step in 1..=48 {
            let next = circle(step);
            if let Some(points) = lighting_viewport::segment(rect, vp, previous, next) {
                painter.line_segment(points, stroke);
            }
            previous = next;
        }
    }
}

fn speaker(painter: &egui::Painter, position: egui::Pos2, color: egui::Color32) {
    let p = |x, y| position + egui::vec2(x, y);
    painter.circle_filled(position, 10.0, egui::Color32::from_black_alpha(190));
    let stroke = egui::Stroke::new(1.3, color);
    painter.add(egui::Shape::closed_line(
        vec![
            p(-6.0, -2.0),
            p(-3.0, -2.0),
            p(0.5, -5.0),
            p(0.5, 5.0),
            p(-3.0, 2.0),
            p(-6.0, 2.0),
        ],
        stroke,
    ));
    painter.add(egui::Shape::line(
        vec![p(3.5, -3.5), p(5.5, 0.0), p(3.5, 3.5)],
        stroke,
    ));
}

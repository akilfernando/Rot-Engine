//! Reflection Probe controls and the selected object's Scene guide.
use super::{combo_focus::ComboFocus, component_field, lighting_viewport};
use crate::{editor_theme, strings::Text, ui_kit};
use eframe::egui;
use rot_assets::{AssetInfo, AssetKind, AssetStatus, AssetStore, TextureSourceFormat};
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::ReflectionProbe;
use std::path::Path;

#[derive(Clone, Copy)]
pub(super) enum Progress {
    Capturing { faces: u32, total: u32 },
    Cancelling,
    Publishing,
}

#[derive(Clone, Copy)]
pub(super) enum Edit {
    Bake,
    Cancel,
}

#[derive(Default)]
pub(super) struct Controls {
    pub(super) can_bake: bool,
    /// The components the running bake captures, and how far it is.
    pub(super) active: Option<(Vec<String>, Progress)>,
}

impl Controls {
    /// The running bake's progress when it captures `id`.
    pub(super) fn progress_of(&self, id: &str) -> Option<Progress> {
        self.active
            .as_ref()
            .filter(|(ids, _)| ids.iter().any(|active| active == id))
            .map(|(_, progress)| *progress)
    }
}

/// The running bake's state and a Cancel button, or the Bake button.
pub(super) fn bake_row(
    ui: &mut egui::Ui,
    id: &str,
    enabled: bool,
    controls: &Controls,
    capturing: Text,
    tip: Text,
) -> Option<Edit> {
    match controls.progress_of(id) {
        Some(phase) => {
            let text = match phase {
                Progress::Capturing { faces, total } => capturing
                    .plain()
                    .replace("{faces}", &faces.to_string())
                    .replace("{total}", &total.to_string()),
                Progress::Cancelling => Text::ReflectionProbeCancelling.plain().into(),
                Progress::Publishing => Text::ReflectionProbePublishing.plain().into(),
            };
            ui.weak(text);
            if !matches!(phase, Progress::Capturing { .. }) {
                None
            } else {
                let button = ui_kit::button(ui, Text::ReflectionProbeCancel.plain());
                (button.clicked()
                    || (button.has_focus()
                        && ui.input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                        })))
                .then_some(Edit::Cancel)
            }
        }
        None => ui
            .add_enabled_ui(
                controls.can_bake && enabled && controls.active.is_none(),
                |ui| ui_kit::button(ui, Text::ReflectionProbeBake.plain()),
            )
            .inner
            .on_hover_text(tip.plain())
            .on_disabled_hover_text(Text::ReflectionProbeBakeUnavailable.plain())
            .clicked()
            .then_some(Edit::Bake),
    }
}

pub(super) fn ready_panorama<'a>(assets: &'a AssetStore, id: &str) -> Option<&'a AssetInfo> {
    let info = assets.asset_info(id)?;
    (is_hdr(info) && assets.texture(id).is_some()).then_some(info)
}

fn is_hdr(info: &AssetInfo) -> bool {
    info.kind == AssetKind::Texture
        && info.status == AssetStatus::Ready
        && TextureSourceFormat::from_path(Path::new(&info.source)) == Some(TextureSourceFormat::Hdr)
}

pub(super) fn changed_panoramas<'a>(
    before: &'a ObjectNode,
    after: &'a ObjectNode,
) -> impl Iterator<Item = &'a str> {
    after.components.iter().filter_map(move |component| {
        let Component::ReflectionProbe(probe) = &component.kind else {
            return None;
        };
        let panorama = probe.panorama.as_deref()?;
        (!before.components.iter().any(|old| {
            old.id == component.id
                && matches!(&old.kind, Component::ReflectionProbe(probe)
                if probe.panorama.as_deref() == Some(panorama))
        }))
        .then_some(panorama)
    })
}

pub(super) fn fields(
    ui: &mut egui::Ui,
    id: &str,
    probe: &mut ReflectionProbe,
    enabled: bool,
    assets: Option<&AssetStore>,
    controls: &Controls,
) -> (bool, Option<Edit>) {
    let previous = probe.radius;
    let mut changed = number(
        ui,
        Text::ReflectionProbeRadius,
        &mut probe.radius,
        f32::MIN_POSITIVE..=f32::MAX,
    );
    if probe.radius != previous {
        probe.blend_distance = probe.blend_distance.min(probe.radius);
    }
    changed |= number(
        ui,
        Text::ReflectionProbeBlend,
        &mut probe.blend_distance,
        0.0..=probe.radius,
    );
    changed |= number(
        ui,
        Text::ReflectionProbeYaw,
        &mut probe.yaw_degrees,
        0.0..=360.0,
    );
    changed |= number(
        ui,
        Text::ReflectionProbeIntensity,
        &mut probe.intensity,
        0.0..=f32::MAX,
    );
    changed |= panorama_picker(ui, &mut probe.panorama, assets);
    let action = bake_row(
        ui,
        id,
        enabled,
        controls,
        Text::ReflectionProbeBaking,
        Text::ReflectionProbeBakeTip,
    );
    (changed, action)
}

pub(super) fn number(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
) -> bool {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        component_field::number(ui, value, label, 0.05, range)
            .labelled_by(label_id)
            .changed()
    })
}

fn panorama_picker(
    ui: &mut egui::Ui,
    panorama: &mut Option<String>,
    assets: Option<&AssetStore>,
) -> bool {
    let current = panorama.as_deref();
    let ready = current.and_then(|id| ready_panorama(assets?, id));
    let name = ready.map_or(
        current.unwrap_or(Text::ComponentNoTexture.plain()),
        |info| info.source.rsplit('/').next().unwrap_or(&info.source),
    );
    let mut choice = current;
    ui_kit::property_row_with_label(ui, Text::ReflectionProbePanorama.plain(), |ui, label| {
        let salt = "reflection_panorama";
        let focus = ComboFocus::capture(ui, salt);
        let response = egui::ComboBox::from_id_salt(salt)
            .selected_text(name)
            .truncate()
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                if option(ui, current.is_none(), Text::ComponentNoTexture.plain()) {
                    choice = None;
                    return true;
                }
                if let Some(assets) = assets {
                    for info in assets
                        .infos()
                        .filter(|info| is_hdr(info) && assets.texture(&info.id).is_some())
                    {
                        if option(ui, current == Some(info.id.as_str()), &info.source) {
                            choice = Some(info.id.as_str());
                            return true;
                        }
                    }
                }
                false
            });
        focus.restore(ui, &response.response, response.inner.unwrap_or(false));
        response.response.labelled_by(label).on_hover_text(name);
    });
    if choice != current {
        *panorama = choice.map(str::to_owned);
        component_field::note(ui, Text::ReflectionProbePanorama);
        return true;
    }
    if current.is_some() && ready.is_none() {
        ui_kit::status_warning(ui, Text::ReflectionProbeMissingPanorama.plain());
    }
    false
}

fn option(ui: &mut egui::Ui, selected: bool, label: &str) -> bool {
    if ui
        .add(egui::Button::selectable(selected, label).truncate())
        .on_hover_text(label)
        .clicked()
    {
        ui.close();
        true
    } else {
        false
    }
}

pub(super) fn guide(
    ui: &egui::Ui,
    viewport: &rot_render::ViewportInteraction,
    center: [f64; 3],
    (radius, blend_distance): (f32, f32),
) {
    use transform_gizmo_egui::math::DVec3;
    let center = DVec3::from_array(center);
    let projection = lighting_viewport::view_projection(viewport);
    let palette = editor_theme::colors(ui);
    let painter = ui.painter().with_clip_rect(viewport.rect);
    let sphere = |radius: f32, stroke: egui::Stroke| {
        let radius = f64::from(radius);
        for (a, b) in [
            (DVec3::X, DVec3::Y),
            (DVec3::X, DVec3::Z),
            (DVec3::Y, DVec3::Z),
        ] {
            let mut previous = center + radius * a;
            for step in 1..=48 {
                let theta = f64::from(step) * std::f64::consts::TAU / 48.0;
                let next = center + radius * (theta.cos() * a + theta.sin() * b);
                if let Some(segment) =
                    lighting_viewport::segment(viewport.rect, projection, previous, next)
                {
                    painter.line_segment(segment, stroke);
                }
                previous = next;
            }
        }
    };
    sphere(radius, egui::Stroke::new(1.4, palette.accent));
    if blend_distance > 0.0 && radius > blend_distance {
        sphere(
            radius - blend_distance,
            egui::Stroke::new(1.0, palette.secondary),
        );
    }
}

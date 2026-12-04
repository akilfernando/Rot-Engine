//! Shared application mark and About dialog.
use crate::strings::Text;
use std::sync::{Arc, OnceLock};
#[cfg(any(unix, windows))]
use std::time::Duration;

use eframe::egui::{self, ColorImage, IconData, TextureHandle, TextureOptions};

use crate::editor_theme;

const ICON: &[u8] = include_bytes!("../assets/org.rot.editor.png");
const MUSHROOM: &[u8] = include_bytes!("../assets/rot-mushroom.png");
const ABOUT: &str = "rot_engine_about";
const THIRD_PARTY_NOTICES: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/blob/main/THIRD_PARTY_NOTICES.txt"
);

/// The mushroom app icon, also installed as the Linux launcher icon.
pub fn window_icon() -> Arc<IconData> {
    static DECODED: OnceLock<Arc<IconData>> = OnceLock::new();
    DECODED
        .get_or_init(|| {
            Arc::new(
                eframe::icon_data::from_png_bytes(ICON).expect("bundled Rot Engine icon is PNG"),
            )
        })
        .clone()
}

/// Upload the supplied artwork once per context.
fn texture(ctx: &egui::Context, monochrome: bool) -> TextureHandle {
    let key = egui::Id::unique(("rot_mushroom_texture", monochrome));
    if let Some(texture) = ctx.data(|data| data.get_temp::<TextureHandle>(key)) {
        return texture;
    }
    let mut icon =
        eframe::icon_data::from_png_bytes(MUSHROOM).expect("bundled Rot Engine logo is PNG");
    if monochrome {
        for pixel in icon.rgba.as_chunks_mut::<4>().0 {
            // Keep the artwork's alpha and shading so the same mark can be tinted.
            let value = pixel[0].saturating_add(5);
            pixel[..3].fill(value);
        }
    }
    let image =
        ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
    let texture = ctx.load_texture("Rot Engine mushroom", image, TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(key, texture.clone()));
    texture
}

pub fn mark(ui: &mut egui::Ui, size: f32) {
    padded_mark(ui, size, egui::Margin::symmetric(6, 3));
}

fn padded_mark(ui: &mut egui::Ui, size: f32, padding: egui::Margin) {
    let texture = texture(ui.ctx(), false);
    let source = texture.size_vec2();
    let scale = size / source.x.max(source.y);
    egui::Frame::new().inner_margin(padding).show(ui, |ui| {
        ui.add(egui::Image::new((texture.id(), source * scale)).alt_text("Rot Engine logo"));
    });
}

/// The mushroom, tinted, as a clickable control. `label` names it for
/// screen readers and the tooltip.
#[cfg(any(unix, windows))]
pub fn connection_indicator(
    ui: &mut egui::Ui,
    tint: egui::Color32,
    label: &str,
    animate: bool,
) -> egui::Response {
    use crate::ui_kit::tokens::{CONTROL_HEIGHT, ICON_TOOLBAR};
    let button = ui.add(
        egui::Button::new("")
            .min_size(egui::Vec2::splat(CONTROL_HEIGHT))
            .frame_when_inactive(false),
    );
    let painter = ui.painter();
    let center = button.rect.center();
    if editor_theme::style(ui.ctx()) == editor_theme::Style::Rot {
        let texture = texture(ui.ctx(), true);
        let source = texture.size_vec2();
        let full =
            egui::Rect::from_center_size(center, source * (ICON_TOOLBAR / source.y.max(source.x)));
        let size = full.size() * logo_growth(ui, button.id, animate);
        let rect = egui::Rect::from_min_size(
            egui::pos2(center.x - size.x / 2.0, full.bottom() - size.y),
            size,
        );
        painter.image(
            texture.id(),
            rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::Pos2::new(1.0, 1.0)),
            tint,
        );
    } else {
        // A plain link icon gives the neutral style a matching hit target and state.
        let stroke = egui::Stroke::new(1.5, tint);
        for direction in [-1.0, 1.0] {
            let end = center + egui::vec2(direction * 4.0, 0.0);
            painter.rect_stroke(
                egui::Rect::from_center_size(end, egui::vec2(8.0, 7.0)),
                3.0,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
    }
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, button.enabled(), label));
    editor_theme::paint_focus_ring(ui, &button);
    button
}

#[cfg(any(unix, windows))]
fn logo_growth(ui: &egui::Ui, id: egui::Id, animate: bool) -> egui::Vec2 {
    let (now, visible) = ui.input(|input| (input.time, input.viewport().visible() != Some(false)));
    if !animate || !visible {
        return egui::Vec2::splat(1.0);
    }
    let start = ui
        .ctx()
        .data_mut(|data| *data.get_temp_mut_or(id.with("grow"), now));
    let (size, next_change) = growth_frame((now - start).max(0.0));
    ui.ctx().request_repaint_after(next_change);
    size
}

#[cfg(any(unix, windows))]
fn growth_frame(elapsed: f64) -> (egui::Vec2, Duration) {
    const SETTLE: f64 = 0.33;
    const GROW: f64 = 1.17;
    const REST: f64 = 12.0;
    const SAMPLE: f64 = 1.0 / 12.0;
    let phase = elapsed % (SETTLE + GROW + REST);
    if phase >= SETTLE + GROW {
        return (
            egui::Vec2::splat(1.0),
            Duration::from_secs_f64(SETTLE + GROW + REST - phase),
        );
    }
    let (progress, until_transition) = if phase < SETTLE {
        (1.0 - phase / SETTLE, SETTLE - phase)
    } else {
        ((phase - SETTLE) / GROW, SETTLE + GROW - phase)
    };
    let ease = (progress * progress * (3.0 - 2.0 * progress)) as f32;
    let width = 0.48 + 0.52 * ease * ease;
    let height = 0.35 + 0.65 * ease;
    let delay = until_transition.clamp(0.016, SAMPLE);
    (egui::vec2(width, height), Duration::from_secs_f64(delay))
}

#[cfg(any(unix, windows))]
pub fn idle_tint(ui: &egui::Ui) -> egui::Color32 {
    if ui.visuals().dark_mode {
        egui::Color32::from_gray(151)
    } else {
        egui::Color32::from_gray(99)
    }
}

pub fn is_about_open(ctx: &egui::Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(egui::Id::unique(ABOUT)))
        .unwrap_or(false)
}

pub fn open_about(ctx: &egui::Context) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(ABOUT), true));
    ctx.memory_mut(|memory| {
        if let Some(focused) = memory.focused() {
            memory.surrender_focus(focused);
        }
    });
}

pub fn show_about(ctx: &egui::Context) {
    if !is_about_open(ctx) {
        return;
    }
    let response = egui::Modal::new(egui::Id::unique(ABOUT)).show(ctx, |ui| {
        let width = (ctx.content_rect().width() - 48.0).clamp(170.0, 400.0);
        ui.set_width(width);
        ui.horizontal(|ui| {
            let mark_size = if width < 300.0 { 66.0 } else { 122.0 };
            ui.vertical(|ui| {
                padded_mark(ui, mark_size, egui::Margin::symmetric(10, 8));
                crate::ui_kit::motif::about_threads(ui, mark_size + 20.0);
            });
            ui.add_space(8.0);
            ui.vertical(|ui| {
                ui.heading(Text::RotEngine.plain());
                ui.weak(
                    Text::AboutVersion
                        .plain()
                        .replace("{version}", env!("CARGO_PKG_VERSION")),
                );
                let tagline = crate::strings::tr(ctx, crate::strings::Text::AboutTagline);
                if !tagline.is_empty() {
                    ui.label(tagline);
                }
                ui.label(Text::AboutLicense.plain());
                ui.hyperlink_to(Text::AboutNotices.plain(), THIRD_PARTY_NOTICES);
                ui.hyperlink_to(
                    Text::AboutDocumentation.plain(),
                    env!("CARGO_PKG_REPOSITORY"),
                );
                ui.separator();
                let close = editor_theme::primary_button(ui, Text::AboutClose.plain());
                if ctx.memory(|memory| memory.focused().is_none()) {
                    close.request_focus();
                }
                close.clicked()
            })
            .inner
        })
        .inner
    });
    if response.inner || response.should_close() {
        ctx.data_mut(|data| data.remove::<bool>(egui::Id::unique(ABOUT)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(unix, windows))]
    #[test]
    fn mushroom_grows_then_rests_before_the_next_cycle() {
        let (full, _) = growth_frame(0.0);
        let (bud, _) = growth_frame(0.33);
        let (sprout, next) = growth_frame(0.85);
        let (rest, sleep) = growth_frame(1.5);
        assert_eq!(full, egui::Vec2::splat(1.0));
        assert!(bud.x < sprout.x && bud.y < sprout.y && sprout.y < full.y);
        assert!(next < Duration::from_millis(85));
        assert_eq!(rest, full);
        assert_eq!(sleep, Duration::from_secs(12));
        assert_eq!(growth_frame(14.0), growth_frame(0.5));
    }

    #[cfg(unix)]
    #[test]
    fn rot_indicator_tints_the_mushroom_for_each_connection_state() {
        for (state, color) in [
            ("Connected", editor_theme::ROT_RED),
            ("Disconnected", egui::Color32::from_gray(151)),
        ] {
            let ctx = egui::Context::default();
            editor_theme::configure(&ctx);
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                let tint = if state == "Connected" {
                    editor_theme::ROT_RED
                } else {
                    idle_tint(ui)
                };
                connection_indicator(ui, tint, state, false);
            });
            output.textures_delta.clear();
            let meshes = ctx.tessellate(output.shapes, output.pixels_per_point);
            assert!(
                meshes.iter().any(|shape| {
                    matches!(&shape.primitive, egui::epaint::Primitive::Mesh(mesh)
                    if mesh.vertices.iter().any(|vertex| vertex.color == color))
                }),
                "missing mushroom tint for {state}"
            );
        }
    }

    #[test]
    fn about_closes_with_escape_and_focused_enter() {
        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        let frame = |key: Option<egui::Key>| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 240.0),
                    )),
                    events: key
                        .map(|key| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        })
                        .into_iter()
                        .collect(),
                    ..Default::default()
                },
                |ui| show_about(ui.ctx()),
            );
            output.textures_delta.clear();
        };

        for key in [egui::Key::Escape, egui::Key::Enter] {
            open_about(&ctx);
            frame(None);
            frame(None);
            assert!(is_about_open(&ctx));
            assert!(ctx.memory(|memory| memory.focused()).is_some());
            frame(Some(key));
            assert!(!is_about_open(&ctx), "{key:?} must close About");
            frame(None);
        }
    }
}

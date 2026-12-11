use std::io::Cursor;

use base64::prelude::*;
use eframe::egui;
use serde_json::Value;

use crate::{editor_theme, scene_editor::capture_commands::MAX_PNG, strings::Text};

const MAX_EDGE: usize = 512;

pub(super) struct GameCapture {
    id: u64,
    size: [usize; 2],
    png: Vec<u8>,
    caption: String,
}

impl GameCapture {
    pub(super) fn record(current: &mut Option<Self>, result: &Value) {
        if let Some(capture) = Self::from_receipt(result, current.as_ref().map(|image| image.id)) {
            *current = Some(capture);
        }
    }

    fn from_receipt(result: &Value, retained_id: Option<u64>) -> Option<Self> {
        if result["status"] != "ready"
            || result["view"] != "game"
            || result["mime_type"] != "image/png"
            || result["runtime_stale"] == true
        {
            return None;
        }
        let id = result["capture_id"].as_str()?.parse().ok()?;
        if retained_id.is_some_and(|previous| previous >= id) {
            return None;
        }
        let edge = |key| {
            let value = usize::try_from(result[key].as_u64()?).ok()?;
            (1..=MAX_EDGE).contains(&value).then_some(value)
        };
        let size = [edge("width")?, edge("height")?];
        let image = result["image_base64"].as_str()?;
        if image.is_empty() || image.len() > MAX_PNG.div_ceil(3) * 4 {
            return None;
        }
        let png = BASE64_STANDARD.decode(image).ok()?;
        if png.len() > MAX_PNG {
            return None;
        }
        let tick = result["runtime_tick"]
            .as_str()
            .and_then(|tick| tick.parse::<u64>().ok());
        let seconds = result["timeline_preview"]["seconds"]
            .as_f64()
            .filter(|seconds| seconds.is_finite());
        let caption = if let Some(tick) = tick {
            Text::AgentGameCaptureTick
                .plain()
                .replace("{tick}", &tick.to_string())
        } else if let Some(seconds) = seconds {
            Text::AgentGameCaptureTimeline
                .plain()
                .replace("{seconds}", &format!("{seconds:.3}"))
        } else {
            Text::AgentGameCaptureFrame.plain().into()
        };
        Some(Self {
            id,
            size,
            png,
            caption,
        })
    }

    fn decode(&self) -> Option<egui::ColorImage> {
        let decoder = png::Decoder::new_with_limits(
            Cursor::new(&self.png),
            png::Limits {
                bytes: 2 * 1024 * 1024,
            },
        );
        let mut reader = decoder.read_info().ok()?;
        let info = reader.info();
        if [info.width as usize, info.height as usize] != self.size {
            return None;
        }
        let len = reader.output_buffer_size()?;
        if len > self.size[0] * self.size[1] * 4 {
            return None;
        }
        let mut pixels = vec![0; len];
        let frame = reader.next_frame(&mut pixels).ok()?;
        if frame.bit_depth != png::BitDepth::Eight {
            return None;
        }
        let pixels = &pixels[..frame.buffer_size()];
        match frame.color_type {
            png::ColorType::Rgb => Some(egui::ColorImage::from_rgb(self.size, pixels)),
            png::ColorType::Rgba => {
                Some(egui::ColorImage::from_rgba_unmultiplied(self.size, pixels))
            }
            _ => None,
        }
    }

    fn fit(&self, bounds: egui::Vec2) -> egui::Vec2 {
        let size = egui::vec2(self.size[0] as f32, self.size[1] as f32);
        size * (bounds.x / size.x).min(bounds.y / size.y)
    }
}

#[derive(Default)]
pub(super) struct CaptureView {
    texture: Option<(u64, Option<egui::TextureHandle>)>,
    used_texture: bool,
    open: Option<OpenImage>,
    return_focus: Option<egui::Id>,
}

struct OpenImage {
    capture_id: u64,
    button_id: egui::Id,
    focused: bool,
}

impl CaptureView {
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn thumbnail(&mut self, ui: &mut egui::Ui, capture: &GameCapture, max_height: f32) {
        ui.horizontal(|ui| {
            let size = capture.fit(egui::vec2(
                (ui.available_width() * 0.45).clamp(1.0, 140.0),
                max_height,
            ));
            let (_, rect) = ui.allocate_space(size + egui::Vec2::splat(4.0));
            if ui.is_rect_visible(rect) {
                if let Some(texture) = self.texture(ui.ctx(), capture) {
                    let button_id = ui.make_persistent_id(("agent_game_capture", capture.id));
                    let response = ui.interact(rect, button_id, egui::Sense::click());
                    if ui.is_enabled() && self.return_focus == Some(button_id) {
                        response.request_focus();
                        self.return_focus = None;
                    }
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled(),
                            Text::AgentOpenGameCapture.plain(),
                        )
                    });
                    let visuals = ui.style().interact(&response);
                    ui.painter()
                        .rect_filled(rect, visuals.corner_radius, visuals.bg_fill);
                    egui::Image::new((texture, size)).paint_at(ui, rect.shrink(2.0));
                    editor_theme::paint_focus_ring(ui, &response);
                    if response
                        .on_hover_text(Text::AgentOpenGameCapture.plain())
                        .clicked()
                    {
                        self.open = Some(OpenImage {
                            capture_id: capture.id,
                            button_id,
                            focused: false,
                        });
                        ui.ctx().request_repaint();
                    }
                }
            }
            ui.add(egui::Label::new(egui::RichText::new(&capture.caption).weak()).truncate())
                .on_hover_text(&capture.caption);
        });
    }

    pub(super) fn show_open_image(
        &mut self,
        ctx: &egui::Context,
        capture: Option<&GameCapture>,
    ) -> bool {
        let Some(mut open) = self.open.take() else {
            return false;
        };
        let Some(capture) = capture.filter(|image| image.id == open.capture_id) else {
            return false;
        };
        let Some(texture) = self.texture(ctx, capture) else {
            return false;
        };
        let viewport = ctx.content_rect().size();
        // Leave room for the heading, caption, Close button and a margin around the dialog.
        let bounds = (viewport - egui::vec2(40.0, 128.0))
            .max(egui::Vec2::splat(1.0))
            .min(egui::vec2(720.0, 540.0));
        let modal = egui::Modal::new(egui::Id::unique(("agent_capture_modal", capture.id)))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                crate::ui_kit::dialog_heading(ui, Text::AgentGameCapture.plain());
                ui.weak(&capture.caption);
                ui.image((texture, capture.fit(bounds)));
                let close = ui.button(Text::AgentGameCaptureClose.plain());
                if !open.focused {
                    close.request_focus();
                    open.focused = true;
                }
                close.clicked()
            });
        if modal.inner || modal.should_close() {
            self.return_focus = Some(open.button_id);
            ctx.request_repaint();
        } else {
            self.open = Some(open);
        }
        true
    }

    fn texture(&mut self, ctx: &egui::Context, capture: &GameCapture) -> Option<egui::TextureId> {
        if self
            .texture
            .as_ref()
            .is_none_or(|(id, _)| *id != capture.id)
        {
            let texture = capture.decode().map(|image| {
                ctx.load_texture("Agent Game capture", image, egui::TextureOptions::LINEAR)
            });
            self.texture = Some((capture.id, texture));
        }
        self.used_texture = true;
        self.texture
            .as_ref()?
            .1
            .as_ref()
            .map(egui::TextureHandle::id)
    }

    pub(super) fn finish_pass(&mut self) {
        if !std::mem::take(&mut self.used_texture) {
            self.texture = None;
            self.open = None;
            self.return_focus = None;
        }
    }
}

#[cfg(test)]
pub(super) fn test_receipt(id: u64) -> Value {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 2, 1);
        encoder.set_color(png::ColorType::Rgb);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[1, 2, 3, 4, 5, 6])
            .unwrap();
    }
    serde_json::json!({
        "capture_id": id.to_string(), "status": "ready", "view": "game",
        "width": 2, "height": 1, "mime_type": "image/png",
        "runtime_tick": "61", "image_base64": BASE64_STANDARD.encode(bytes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_keeps_the_returned_pixels_and_metadata() {
        let mut receipt = test_receipt(7);
        let mut capture = None;
        GameCapture::record(&mut capture, &receipt);
        let captured = capture.as_ref().unwrap();
        assert_eq!(captured.caption, "Game · tick 61");
        assert_eq!(
            captured.decode().unwrap().pixels,
            [
                egui::Color32::from_rgb(1, 2, 3),
                egui::Color32::from_rgb(4, 5, 6),
            ]
        );
        receipt["runtime_tick"] = Value::Null;
        receipt["timeline_preview"] = serde_json::json!({"seconds": 1.25});
        GameCapture::record(&mut capture, &receipt);
        assert_eq!(capture.as_ref().unwrap().caption, "Game · tick 61");
        receipt["capture_id"] = "8".into();
        GameCapture::record(&mut capture, &receipt);
        assert_eq!(capture.unwrap().caption, "Game · 1.250 s");
    }

    #[test]
    fn only_a_bounded_ready_game_image_can_be_decoded() {
        for (key, invalid) in [
            ("status", "pending".into()),
            ("view", "scene".into()),
            ("runtime_stale", true.into()),
            ("width", (MAX_EDGE + 1).into()),
            (
                "image_base64",
                BASE64_STANDARD.encode(vec![0; MAX_PNG + 1]).into(),
            ),
        ] {
            let mut receipt = test_receipt(7);
            receipt[key] = invalid;
            assert!(GameCapture::from_receipt(&receipt, None).is_none(), "{key}");
        }
        let mut receipt = test_receipt(7);
        receipt["width"] = 1.into();
        assert!(GameCapture::from_receipt(&receipt, None)
            .unwrap()
            .decode()
            .is_none());
    }

    #[test]
    fn the_texture_is_reused_and_released_when_unpainted() {
        let ctx = egui::Context::default();
        let capture = GameCapture::from_receipt(&test_receipt(7), None).unwrap();
        let mut view = CaptureView::default();
        let original = view.texture(&ctx, &capture).unwrap();
        view.finish_pass();
        assert_eq!(view.texture(&ctx, &capture), Some(original));
        view.finish_pass();
        view.finish_pass();
        assert!(view.texture.is_none());
    }

    #[test]
    fn escape_is_consumed_by_the_open_image_and_returns_to_its_thumbnail() {
        let ctx = egui::Context::default();
        let capture = GameCapture::from_receipt(&test_receipt(7), None).unwrap();
        let button_id = egui::Id::unique("capture-test-button");
        let mut view = CaptureView {
            open: Some(OpenImage {
                capture_id: 7,
                button_id,
                focused: false,
            }),
            ..CaptureView::default()
        };
        let frame = |view: &mut CaptureView, events| {
            ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..egui::RawInput::default()
                },
                |ui| {
                    assert!(view.show_open_image(ui.ctx(), Some(&capture)));
                    assert!(!ui.input(|input| input.key_pressed(egui::Key::Escape)));
                },
            )
            .textures_delta
            .clear();
            view.finish_pass();
        };
        frame(&mut view, vec![]);
        assert!(view.is_open());
        frame(
            &mut view,
            vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        assert!(!view.is_open());
        assert_eq!(view.return_focus, Some(button_id));
    }
}

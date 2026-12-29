//! Phone sizes for the Game view: a screen's shape in pixels, its rounded
//! corners, its cut-out and the edges a phone asks a game to keep clear.
//! All of it belongs to the editor: it is painted over the picture and never
//! into it, no project or scene file holds it, and a phone in the size menu
//! is saved as its plain resolution.
//!
//! The sizes are three common shapes with rounded numbers from published
//! screen layouts, not one maker's exact drawing.
use crate::strings::Text;
use crate::workspace::GameViewSize;
use eframe::egui;
use egui::{pos2, vec2, Color32, Pos2, Rect, Stroke};
use rot_scene::game_ui::safe_area::{SafeArea, SafeParts};

/// A phone held upright. Pixels count from the top left.
#[derive(Debug, PartialEq)]
pub(in crate::scene_editor) struct Phone {
    pub(super) name: Text,
    size: [u32; 2],
    /// The radius of the screen's corners.
    corner: f32,
    /// Left, top, width and height; its ends are round.
    cutout: [f32; 4],
    /// The cut-out joins the top edge, so only its lower corners are round.
    joined: bool,
    /// Left, top, right and bottom to keep clear, upright.
    upright: [u32; 4],
    /// The same with the phone's top on the left.
    sideways: [u32; 4],
}

pub(super) const PHONES: [Phone; 3] = [
    Phone {
        name: Text::PhoneHole,
        size: [1080, 2400],
        corner: 90.0,
        cutout: [502.0, 30.0, 76.0, 76.0],
        joined: false,
        upright: [0, 120, 0, 48],
        sideways: [120, 0, 0, 48],
    },
    Phone {
        name: Text::PhoneNotch,
        size: [1170, 2532],
        corner: 140.0,
        cutout: [270.0, 0.0, 630.0, 96.0],
        joined: true,
        upright: [0, 141, 0, 102],
        sideways: [141, 0, 141, 63],
    },
    Phone {
        name: Text::PhonePill,
        size: [1180, 2556],
        corner: 165.0,
        cutout: [402.0, 33.0, 376.0, 110.0],
        joined: false,
        upright: [0, 177, 0, 102],
        sideways: [177, 0, 177, 63],
    },
];

/// The phone the Game view shows, one way round.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::scene_editor) struct PhoneView {
    phone: &'static Phone,
    sideways: bool,
}

impl PhoneView {
    /// Every size in the menu: each phone upright, then on its side.
    pub(super) fn all() -> impl Iterator<Item = Self> {
        PHONES
            .iter()
            .flat_map(|phone| [false, true].map(|sideways| Self { phone, sideways }))
    }

    /// The phone with exactly this size, whichever way it was chosen.
    pub(super) fn of(size: GameViewSize) -> Option<Self> {
        let resolution = size.resolution?;
        if size != GameViewSize::fixed(resolution) {
            return None;
        }
        Self::all().find(|view| view.size() == resolution)
    }

    pub(super) fn name(self) -> Text {
        self.phone.name
    }

    pub(super) fn size(self) -> [u32; 2] {
        let [width, height] = self.phone.size;
        if self.sideways {
            [height, width]
        } else {
            [width, height]
        }
    }

    pub(super) fn safe_area(self) -> SafeArea {
        let [left, top, right, bottom] = if self.sideways {
            self.phone.sideways
        } else {
            self.phone.upright
        };
        SafeArea {
            left,
            top,
            right,
            bottom,
        }
    }

    /// What the Canvas drawn at `content` keeps clear, when the phone's
    /// screen is the picture at `rect`. Bars beside the Canvas, as a camera
    /// with a fixed shape leaves, count towards it.
    pub(super) fn safe_parts(self, rect: Rect, content: Rect) -> SafeParts {
        let area = self.safe_area();
        let scale = self.scale(rect);
        if !content.is_positive() || !rect.is_positive() {
            return SafeParts::default();
        }
        let free = Rect::from_min_max(
            rect.min + vec2(area.left as f32, area.top as f32) * scale,
            rect.max - vec2(area.right as f32, area.bottom as f32) * scale,
        );
        let size = content.size();
        let parts = SafeParts {
            left: ((free.left() - content.left()) / size.x).max(0.0),
            top: ((free.top() - content.top()) / size.y).max(0.0),
            right: ((content.right() - free.right()) / size.x).max(0.0),
            bottom: ((content.bottom() - free.bottom()) / size.y).max(0.0),
        };
        if parts.left + parts.right >= 1.0 || parts.top + parts.bottom >= 1.0 {
            return SafeParts::default();
        }
        parts
    }

    /// The cut-out in the picture drawn at `rect`.
    fn cutout(self, rect: Rect) -> Rect {
        let [x, y, width, height] = self.phone.cutout;
        let (min, size) = if self.sideways {
            // The top of the phone is on the left.
            let across = self.phone.size[0] as f32;
            (pos2(y, across - x - width), vec2(height, width))
        } else {
            (pos2(x, y), vec2(width, height))
        };
        let scale = self.scale(rect);
        Rect::from_min_size(rect.min + min.to_vec2() * scale, size * scale)
    }

    fn scale(self, rect: Rect) -> f32 {
        rect.width() / self.size()[0] as f32
    }

    /// Whether a press here lands on the cut-out, where no screen is.
    pub(super) fn covers(self, rect: Rect, at: Pos2) -> bool {
        self.cutout(rect).contains(at)
    }

    /// Paint the corners and the cut-out over the picture at `rect`.
    pub(super) fn paint(self, painter: &egui::Painter, rect: Rect) {
        let radius = self.phone.corner * self.scale(rect);
        for (corner, x, y) in [
            (rect.left_top(), 1.0, 1.0),
            (rect.right_top(), -1.0, 1.0),
            (rect.right_bottom(), -1.0, -1.0),
            (rect.left_bottom(), 1.0, -1.0),
        ] {
            painter.add(outside_arc(corner, vec2(x, y), radius));
        }
        let cutout = self.cutout(rect);
        let round = cutout.width().min(cutout.height()) / 2.0;
        let round = round.min(f32::from(u8::MAX)) as u8;
        let mut corners = egui::CornerRadius::same(round);
        if self.phone.joined {
            corners.nw = 0;
            if self.sideways {
                corners.sw = 0;
            } else {
                corners.ne = 0;
            }
        }
        painter.rect(
            cutout,
            corners,
            Color32::BLACK,
            // Visible over a dark game too.
            Stroke::new(1.0, Color32::from_gray(70)),
            egui::StrokeKind::Inside,
        );
    }
}

/// The size menu's phones, one in a row: upright, then on its side, and how
/// the mouse is a finger on them. True when one was chosen.
pub(super) fn size_rows(
    ui: &mut egui::Ui,
    choice: &mut GameViewSize,
    window: rot_app::creation::PlayerWindowSize,
) -> bool {
    let mut chosen = false;
    egui::Grid::new("game-phones").show(ui, |ui| {
        for view in PhoneView::all() {
            let fixed = GameViewSize::fixed(view.size());
            let name = fixed.label(window);
            let response = if view.sideways {
                let [width, height] = view.size();
                let selected = *choice == fixed;
                let response = ui.selectable_value(choice, fixed, format!("{width} × {height}"));
                // By itself the size does not say which phone it is.
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::Button, true, selected, name.text())
                });
                response
            } else {
                ui.selectable_value(choice, fixed, name)
            };
            chosen |= response.on_hover_text(Text::PhoneHint.plain()).clicked();
            if view.sideways {
                ui.end_row();
            }
        }
    });
    ui.weak(Text::PhoneFingers.plain());
    chosen
}

/// The part of a square corner outside its rounded one. `inward` points from
/// the corner into the picture.
fn outside_arc(corner: Pos2, inward: egui::Vec2, radius: f32) -> egui::Mesh {
    const STEPS: u32 = 16;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(corner, Color32::BLACK);
    let center = corner + inward * radius;
    for step in 0..=STEPS {
        let (sin, cos) = (std::f32::consts::FRAC_PI_2 * step as f32 / STEPS as f32).sin_cos();
        mesh.colored_vertex(
            center - vec2(inward.x * cos, inward.y * sin) * radius,
            Color32::BLACK,
        );
        if step > 0 {
            mesh.add_triangle(0, step, step + 1);
        }
    }
    mesh
}

/// Fingers the mouse stands for while Play runs on a phone size: Ctrl gives
/// a finger and its mirror about the middle of the picture, for a pinch;
/// with Shift as well, one finger.
#[derive(Default)]
pub(super) struct MouseFingers {
    down: Option<Down>,
}

#[derive(Clone, Copy)]
struct Down {
    at: Pos2,
    mirror: bool,
}

/// No window toolkit numbers a device like this.
const DEVICE: egui::TouchDeviceId = egui::TouchDeviceId(u64::MAX);

fn finger(id: u64, phase: egui::TouchPhase, pos: Pos2) -> egui::Event {
    egui::Event::Touch {
        device_id: DEVICE,
        id: egui::TouchId(id),
        phase,
        pos,
        force: None,
    }
}

fn mirrored(rect: Rect, at: Pos2) -> Pos2 {
    (rect.center().to_vec2() * 2.0 - at.to_vec2()).to_pos2()
}

impl MouseFingers {
    /// Where the fingers are, for the marks drawn under them.
    pub(super) fn shown(&self, rect: Rect) -> impl Iterator<Item = Pos2> {
        let down = self.down;
        down.into_iter().flat_map(move |down| {
            [Some(down.at), down.mirror.then(|| mirrored(rect, down.at))]
                .into_iter()
                .flatten()
        })
    }

    /// Put touch events beside the mouse's, in the order a touch screen's
    /// come: a finger's own, then the mouse events of the first one. A press
    /// on the cut-out is taken out. `phone` is none when nothing is to be
    /// changed; a finger still down is then cancelled.
    pub(super) fn read(
        &mut self,
        phone: Option<PhoneView>,
        rect: Rect,
        events: &mut Vec<egui::Event>,
    ) {
        use egui::TouchPhase::{Cancel, End, Move, Start};
        let Some(phone) = phone else {
            if let Some(down) = self.down.take() {
                let second = mirrored(rect, down.at);
                events.push(finger(0, Cancel, down.at));
                if down.mirror {
                    events.push(finger(1, Cancel, second));
                }
            }
            return;
        };
        let mut read = Vec::with_capacity(events.len());
        for event in events.drain(..) {
            let phase = match event {
                egui::Event::PointerButton {
                    pos,
                    button,
                    pressed: true,
                    modifiers,
                } => {
                    if rect.contains(pos) && phone.covers(rect, pos) {
                        continue;
                    }
                    let starts = button == egui::PointerButton::Primary
                        && modifiers.command
                        && rect.contains(pos);
                    if starts {
                        self.down = Some(Down {
                            at: pos,
                            mirror: !modifiers.shift,
                        });
                    }
                    starts.then_some(Start)
                }
                egui::Event::Touch {
                    phase: Start, pos, ..
                } if phone.covers(rect, pos) => continue,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } => Some(End),
                egui::Event::PointerMoved(pos) => {
                    if let Some(down) = &mut self.down {
                        down.at = pos;
                    }
                    Some(Move)
                }
                egui::Event::PointerGone | egui::Event::WindowFocused(false) => Some(Cancel),
                _ => None,
            };
            let Some((phase, down)) = phase.zip(self.down) else {
                read.push(event);
                continue;
            };
            if matches!(phase, End | Cancel) {
                self.down = None;
            }
            read.push(finger(0, phase, down.at));
            read.push(event);
            if down.mirror {
                read.push(finger(1, phase, mirrored(rect, down.at)));
            }
        }
        *events = read;
    }
}

/// Mark where the mouse's fingers are.
pub(super) fn paint_fingers(painter: &egui::Painter, fingers: impl Iterator<Item = Pos2>) {
    for at in fingers {
        painter.circle(
            at,
            12.0,
            Color32::from_white_alpha(70),
            Stroke::new(1.5, Color32::from_black_alpha(160)),
        );
    }
}

#[cfg(test)]
#[path = "game_phone_tests.rs"]
mod tests;

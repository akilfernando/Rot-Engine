//! A frame's CPU detail: the Play ticks it ran with each engine system's
//! span, and the Lua callbacks. Built from the runtime's report by the
//! editor and a Development Build, and drawn here so both show it alike.

use super::Frame;
use eframe::egui;
use std::borrow::Cow;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CpuFrame {
    /// Each tick the frame ran or showed, in order.
    pub ticks: Vec<Tick>,
    /// Lua callbacks over those ticks, slowest first.
    pub scripts: Vec<ScriptRow>,
    /// Callbacks beyond the rows: microseconds and calls.
    pub other_scripts: (f64, u64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tick {
    /// The Play tick number, when known.
    pub number: Option<u64>,
    pub total_us: f64,
    /// Each system's span, in the order the tick ran them.
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub system: Cow<'static, str>,
    /// From the tick's start.
    pub start_us: f64,
    pub duration_us: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptRow {
    pub script: String,
    pub callback: String,
    pub self_us: f64,
    pub calls: u64,
}

/// The system that holds the Lua callback rows.
pub const SCRIPTS: &str = "Scripts";

impl CpuFrame {
    pub fn tick_us(&self) -> f64 {
        self.ticks.iter().map(|tick| tick.total_us).sum()
    }

    /// Each system's time over every tick, in the order first run.
    pub fn systems(&self) -> Vec<(&str, f64)> {
        let mut systems: Vec<(&str, f64)> = Vec::new();
        for span in self.ticks.iter().flat_map(|tick| &tick.spans) {
            match systems.iter_mut().find(|(name, _)| *name == span.system) {
                Some((_, us)) => *us += span.duration_us,
                None => systems.push((&span.system, span.duration_us)),
            }
        }
        systems
    }
}

const MS: f64 = 1000.0;

/// A label on the left and its value right-aligned in a fixed column, kept
/// clear of the pane's right edge.
fn row(ui: &mut egui::Ui, label: &str, value: &str) -> egui::Response {
    const VALUE_WIDTH: f32 = 104.0;
    ui.horizontal(|ui| {
        let height = ui.spacing().interact_size.y;
        let gaps = 3.0 * ui.spacing().item_spacing.x;
        let width = (ui.available_width() - VALUE_WIDTH - gaps).max(48.0);
        let left = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(egui::vec2(width, height), left, |ui| {
            ui.set_min_width(width);
            ui.add(egui::Label::new(label).truncate());
        });
        let right = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(egui::vec2(VALUE_WIDTH, height), right, |ui| {
            ui.set_min_width(VALUE_WIDTH);
            ui.label(value);
        });
    })
    .response
}

fn ms(us: f64) -> String {
    format!("{:.3} ms", us / MS)
}

/// The GPU Passes list for `frame`, in pass order. The composite and UI
/// draw inside egui's own pass, which is not timed.
pub fn gpu_passes_ui(ui: &mut egui::Ui, frame: &Frame, state: &str) {
    use super::Gpu;
    if frame.render.gpu == Gpu::Unsupported {
        ui.weak("GPU timing is not supported on this adapter");
        return;
    }
    if frame.render.passes.is_empty() {
        ui.weak(state);
    }
    for (pass, us) in frame.render.passes.iter() {
        row(ui, pass.label(), &ms(us));
    }
    row(ui, "Composite and UI", "Not Measured")
        .on_hover_text("Drawn in the UI's own pass, which has no timestamps");
}

/// The Systems tree for `frame`: its ticks with each system, Scripts with
/// the callback rows, then Render Prepare and the rest of the CPU work.
/// `tick_on_ui_thread` says the tick ran inside CPU Work (a built game)
/// rather than on the editor's Play worker.
pub fn systems_ui(ui: &mut egui::Ui, frame: &Frame, tick_on_ui_thread: bool) {
    let cpu = frame.cpu.as_deref();
    let tick_us = cpu.map_or(0.0, CpuFrame::tick_us);
    match cpu.filter(|cpu| !cpu.ticks.is_empty()) {
        Some(cpu) => {
            let title = match cpu.ticks.as_slice() {
                [tick] => match tick.number {
                    Some(number) => format!("Tick {number}"),
                    None => "Tick".to_owned(),
                },
                ticks => format!("Ticks ({})", ticks.len()),
            };
            egui::CollapsingHeader::new(format!("{title}  {}", ms(tick_us)))
                .id_salt("profile-systems-tick")
                .default_open(true)
                .show(ui, |ui| {
                    let systems = cpu.systems();
                    for (name, us) in &systems {
                        if *name == SCRIPTS && !cpu.scripts.is_empty() {
                            egui::CollapsingHeader::new(format!("{name}  {}", ms(*us)))
                                .id_salt("profile-systems-scripts")
                                .show(ui, |ui| scripts_ui(ui, cpu));
                        } else {
                            row(ui, name, &ms(*us));
                        }
                    }
                    let rest = tick_us - systems.iter().map(|(_, us)| us).sum::<f64>();
                    if rest > 0.0 {
                        row(ui, "Other Tick Work", &ms(rest))
                            .on_hover_text("Setup and commits between the systems above");
                    }
                });
            timeline_ui(ui, cpu);
        }
        None => {
            row(ui, "Tick", "No Play Tick");
        }
    }
    let prepare = frame.render.prepare_us;
    row(
        ui,
        "Render Prepare",
        &prepare.map_or_else(|| "Unavailable".to_owned(), ms),
    );
    let other = frame.cpu_ms.map(|cpu_ms| {
        let tick = if tick_on_ui_thread { tick_us } else { 0.0 };
        (cpu_ms * MS - prepare.unwrap_or(0.0) - tick).max(0.0)
    });
    row(
        ui,
        "Other CPU Work",
        &other.map_or_else(|| "Unavailable".to_owned(), ms),
    )
    .on_hover_text(if tick_on_ui_thread {
        "CPU Work less the ticks and Render Prepare"
    } else {
        "CPU Work less Render Prepare; Play ticks run on their own thread"
    });
}

fn scripts_ui(ui: &mut egui::Ui, cpu: &CpuFrame) {
    for script in &cpu.scripts {
        row(
            ui,
            &format!("{} · {}", script.script, script.callback),
            &format!("{} · {}", ms(script.self_us), script.calls),
        )
        .on_hover_text(format!(
            "{} {}: self time {}, {} calls",
            script.script,
            script.callback,
            ms(script.self_us),
            script.calls
        ));
    }
    let (us, calls) = cpu.other_scripts;
    if calls != 0 {
        row(ui, "Other Callbacks", &format!("{} · {calls}", ms(us)));
    }
}

/// A bar of the ticks' system spans laid end to end by start offset.
fn timeline_ui(ui: &mut egui::Ui, cpu: &CpuFrame) {
    let total = cpu.tick_us();
    let height = ui.spacing().interact_size.y;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    if total <= 0.0 || !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    painter.rect_filled(rect, 2, visuals.faint_bg_color);
    let fills = [visuals.selection.bg_fill, visuals.widgets.inactive.bg_fill];
    let scale = rect.width() as f64 / total;
    let mut offset = 0.0;
    let mut hovered = None;
    let pointer = response.hover_pos();
    for tick in &cpu.ticks {
        for (index, span) in tick.spans.iter().enumerate() {
            let left = rect.left() + ((offset + span.start_us) * scale) as f32;
            let width = ((span.duration_us * scale) as f32).max(1.0);
            let bar = egui::Rect::from_min_size(
                egui::pos2(left, rect.top()),
                egui::vec2(width, rect.height()),
            );
            painter.rect_filled(bar, 0, fills[index % 2]);
            if width > 40.0 {
                painter.text(
                    bar.left_center() + egui::vec2(3.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    &span.system,
                    egui::TextStyle::Small.resolve(ui.style()),
                    visuals.text_color(),
                );
            }
            if pointer.is_some_and(|pointer| bar.contains(pointer)) {
                hovered = Some(span);
            }
        }
        offset += tick.total_us;
    }
    response.on_hover_text(match hovered {
        Some(span) => format!(
            "{} · {} at {}",
            span.system,
            ms(span.duration_us),
            ms(span.start_us)
        ),
        None => "The tick's systems by start time".to_owned(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(system: &'static str, start_us: f64, duration_us: f64) -> Span {
        Span {
            system: Cow::Borrowed(system),
            start_us,
            duration_us,
        }
    }

    #[test]
    fn systems_sum_each_system_across_ticks_in_first_run_order() {
        let cpu = CpuFrame {
            ticks: vec![
                Tick {
                    number: Some(4),
                    total_us: 100.0,
                    spans: vec![span("Input", 0.0, 5.0), span("Physics", 10.0, 50.0)],
                },
                Tick {
                    number: Some(5),
                    total_us: 80.0,
                    spans: vec![span("Input", 0.0, 4.0), span("Particles", 60.0, 6.0)],
                },
            ],
            ..Default::default()
        };
        assert_eq!(cpu.tick_us(), 180.0);
        assert_eq!(
            cpu.systems(),
            [("Input", 9.0), ("Physics", 50.0), ("Particles", 6.0)]
        );
    }
}

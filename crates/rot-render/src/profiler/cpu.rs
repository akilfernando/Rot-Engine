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
    /// Named markers (`host.profile`), each parent before its children.
    pub markers: Vec<MarkerRow>,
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

/// A named marker's time under one callback row.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkerRow {
    pub script: String,
    pub callback: String,
    pub name: String,
    /// The marker it ran inside, as an index into [`CpuFrame::markers`].
    pub parent: Option<usize>,
    /// Whole time inside it, nested markers included.
    pub total_us: f64,
    pub calls: u64,
    /// The longest single call.
    pub max_us: f64,
}

impl CpuFrame {
    /// The markers under `script` and `callback` in tree order, each with
    /// its depth (0 for a marker directly in the callback).
    pub fn markers_of<'a>(
        &'a self,
        script: &'a str,
        callback: &'a str,
    ) -> impl Iterator<Item = (usize, &'a MarkerRow)> + 'a {
        let mut order = Vec::new();
        let mut stack: Vec<(usize, usize)> = self
            .markers
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, m)| m.parent.is_none() && m.script == script && m.callback == callback)
            .map(|(index, _)| (index, 0))
            .collect();
        while let Some((index, depth)) = stack.pop() {
            order.push((depth, &self.markers[index]));
            stack.extend(
                self.markers
                    .iter()
                    .enumerate()
                    .rev()
                    .filter(|(_, m)| m.parent == Some(index))
                    .map(|(child, _)| (child, depth + 1)),
            );
        }
        order.into_iter()
    }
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
        for (depth, marker) in cpu.markers_of(&script.script, &script.callback) {
            ui.horizontal(|ui| {
                ui.add_space(12.0 * (depth + 1) as f32);
                row(
                    ui,
                    &marker.name,
                    &format!("{} · {}", ms(marker.total_us), marker.calls),
                )
            })
            .inner
            .on_hover_text(format!(
                "Marker {}: {} in all, {} calls, longest {}",
                marker.name,
                ms(marker.total_us),
                marker.calls,
                ms(marker.max_us)
            ));
        }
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

    #[test]
    fn markers_list_under_their_callback_parent_first() {
        let marker = |name: &str, parent| MarkerRow {
            script: "a.lua".into(),
            callback: "on_update".into(),
            name: name.into(),
            parent,
            total_us: 1.0,
            calls: 1,
            max_us: 1.0,
        };
        let tree = CpuFrame {
            markers: vec![
                marker("outer", None),
                marker("second", None),
                marker("inner", Some(0)),
            ],
            ..Default::default()
        };
        let order: Vec<_> = tree
            .markers_of("a.lua", "on_update")
            .map(|(depth, m)| (depth, m.name.as_str()))
            .collect();
        assert_eq!(order, [(0, "outer"), (1, "inner"), (0, "second")]);
        assert_eq!(tree.markers_of("b.lua", "on_update").count(), 0);
    }
}

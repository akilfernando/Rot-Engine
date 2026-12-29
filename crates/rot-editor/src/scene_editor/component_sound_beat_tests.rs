use super::*;

/// The one check box, whose name is the label beside it.
const HAS_BEAT: &str = "CheckBox ";

/// The rows over and over, with what they last asked to save.
struct Rows {
    ctx: egui::Context,
    time: f64,
    saved: Option<SoundBeat>,
    saves: usize,
    buttons: Vec<(String, egui::Rect)>,
}

impl Rows {
    fn new(saved: Option<SoundBeat>) -> Self {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.enable_accesskit();
        let mut rows = Self {
            ctx,
            time: 0.0,
            saved,
            saves: 0,
            buttons: Vec::new(),
        };
        rows.frame(vec![]);
        rows
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 1.0 / 60.0;
        let mut asked = None;
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 300.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                egui::Grid::new("rows").num_columns(2).show(ui, |ui| {
                    asked = Some(rows(ui, "tune", self.saved));
                });
            },
        );
        output.textures_delta.clear();
        let nodes = output.platform_output.accesskit_update.unwrap().nodes;
        self.buttons = nodes
            .into_iter()
            .filter_map(|(_, node)| {
                let bounds = node.bounds()?;
                let rect = egui::Rect::from_min_max(
                    egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                    egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                );
                let name = node.label().unwrap_or_default().to_owned();
                Some((format!("{:?} {name}", node.role()), rect))
            })
            .collect();
        let asked = asked.expect("drawn");
        if asked != self.saved {
            self.saved = asked;
            self.saves += 1;
        }
    }

    fn click(&mut self, name: &str) {
        let place = |(found, _): &&(String, egui::Rect)| found == name;
        let pos = self
            .buttons
            .iter()
            .find(place)
            .unwrap_or_else(|| panic!("{name} in {:?}", self.buttons))
            .1
            .center();
        for pressed in [true, false] {
            let button = egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(pos), button]);
        }
    }

    fn shows(&self, name: &str) -> bool {
        self.buttons.iter().any(|(found, _)| found == name)
    }
}

#[test]
fn taps_set_the_tempo_and_save_it_once_when_they_stop() {
    let mut rows = Rows::new(None);
    assert!(!rows.shows("Button Tap"));
    rows.click(HAS_BEAT);
    assert_eq!(rows.saved, Some(SoundBeat::new(120.0)));
    rows.frame(vec![]);
    let saves = rows.saves;
    let start = rows.time;
    for tap in 0..6 {
        // 93 a minute, two frames to a click.
        rows.time = start + f64::from(tap) * 60.0 / 93.0;
        rows.click("Button Tap");
    }
    assert_eq!(rows.saves, saves, "saved while tapping");
    rows.time += TAP_SECONDS;
    rows.frame(vec![]);
    assert_eq!(rows.saved, Some(SoundBeat::new(93.0)));
    rows.frame(vec![]);
    assert_eq!(rows.saves, saves + 1);
    rows.click(HAS_BEAT);
    assert_eq!(rows.saved, None);
}

#[test]
fn a_tempo_comes_from_the_time_between_taps() {
    assert_eq!(tapped_tempo(&[1.0]), None);
    assert_eq!(tapped_tempo(&[1.0, 1.0]), None);
    assert_eq!(tapped_tempo(&[1.0, 1.51, 1.99, 2.5]), Some(120.0));
    assert_eq!(tapped_tempo(&[1.0, 1.01]), Some(400.0));
}

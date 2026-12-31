//! The gradient field on its own: what the pointer and the keys do, and that
//! each drag writes the gradient once.
use super::*;

struct Rig {
    ctx: egui::Context,
    time: f64,
    gradient: Gradient,
    /// Every gradient the field wrote, which is one Undo step each.
    writes: Vec<Gradient>,
}

impl Rig {
    fn new(gradient: Gradient) -> Self {
        let ctx = egui::Context::default();
        editor_theme::configure(&ctx);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut rig = Self {
            ctx,
            time: 0.0,
            gradient,
            writes: Vec::new(),
        };
        rig.frame(vec![]);
        rig.frame(vec![]);
        rig
    }

    /// With the editor open.
    fn open(gradient: Gradient) -> Self {
        let mut rig = Self::new(gradient);
        assert!(rig.rect(Text::GradientStops).is_none(), "closed at first");
        rig.click(rig.rect(Text::Gradient).unwrap().center());
        assert!(rig.rect(Text::GradientStops).is_some(), "a click opens it");
        rig
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.02;
        let before = self.gradient.clone();
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600.0, 900.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                gradient_field(ui, "Gradient", &mut self.gradient, Text::GradientStopsTip);
            },
        );
        output.textures_delta.clear();
        if self.gradient != before {
            self.gradient.validate().unwrap();
            self.writes.push(self.gradient.clone());
        }
    }

    fn key(&mut self, key: egui::Key) {
        self.frame(
            [true, false]
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .to_vec(),
        );
    }

    fn move_to(&mut self, pos: egui::Pos2) {
        self.frame(vec![egui::Event::PointerMoved(pos)]);
    }

    fn pointer(&mut self, pos: egui::Pos2, pressed: bool) {
        self.frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]);
    }

    fn click(&mut self, pos: egui::Pos2) {
        // Far enough from the last click not to pair with it.
        self.time += 1.0;
        self.pointer(pos, true);
        self.pointer(pos, false);
        self.frame(vec![]);
    }

    fn double_click(&mut self, pos: egui::Pos2) {
        self.click(pos);
        self.pointer(pos, true);
        self.pointer(pos, false);
        self.frame(vec![]);
    }

    fn drag(&mut self, from: egui::Pos2, to: egui::Pos2) {
        self.pointer(from, true);
        for step in 1..=4 {
            self.move_to(from + (to - from) * step as f32 / 4.0);
        }
    }

    fn id(&self, field: Text) -> egui::Id {
        component_field::test_field(&self.ctx, field).unwrap()
    }

    fn rect(&self, field: Text) -> Option<egui::Rect> {
        let id = component_field::test_field(&self.ctx, field)?;
        Some(self.ctx.read_response(id)?.rect)
    }

    fn focus(&mut self, field: Text) {
        let id = self.id(field);
        self.ctx.memory_mut(|memory| memory.request_focus(id));
        self.frame(vec![]);
    }

    fn at(&self, lane: Lane, time: f32) -> egui::Pos2 {
        stop_at(self.rect(Text::GradientStops).unwrap(), lane, time)
    }

    fn type_into(&mut self, field: Text, text: &str) {
        self.focus(field);
        let all = egui::Modifiers::COMMAND;
        self.frame(vec![
            egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: all,
            },
            egui::Event::Text(text.into()),
        ]);
    }
}

/// Red, green in the middle, blue; solid until the middle, then clear.
fn three() -> Gradient {
    let color = |time, color| ColorStop { time, color };
    let alpha = |time, alpha| AlphaStop { time, alpha };
    Gradient {
        colors: vec![
            color(0.0, [1.0, 0.0, 0.0]),
            color(0.5, [0.0, 1.0, 0.0]),
            color(1.0, [0.0, 0.0, 1.0]),
        ],
        alphas: vec![alpha(0.0, 1.0), alpha(0.5, 1.0), alpha(1.0, 0.0)],
    }
}

#[test]
fn a_stop_drag_writes_once_on_release_and_escape_cancels_it() {
    let mut rig = Rig::open(three());
    assert!(rig.writes.is_empty(), "opening writes nothing");
    let (from, to) = (rig.at(Lane::Color, 0.5), rig.at(Lane::Color, 0.75));
    rig.drag(from, to);
    assert!(rig.writes.is_empty(), "nothing during the drag");
    rig.key(egui::Key::Escape);
    rig.move_to(from);
    rig.pointer(to, false);
    rig.frame(vec![]);
    assert!(rig.writes.is_empty(), "Escape cancels");
    assert!(rig.rect(Text::GradientStops).is_some(), "and stays open");

    rig.drag(from, to);
    rig.pointer(to, false);
    rig.frame(vec![]);
    assert_eq!(rig.writes.len(), 1, "one write a drag");
    assert!((rig.gradient.colors[1].time - 0.75).abs() < 0.005);
    assert_eq!(rig.gradient.colors[1].color, [0.0, 1.0, 0.0]);
    assert_eq!(rig.gradient.alphas, three().alphas, "the other lane stays");

    // A stop is held between its neighbours.
    let (from, past) = (rig.at(Lane::Alpha, 0.5), rig.at(Lane::Alpha, 0.0));
    rig.drag(from, past - egui::vec2(50.0, 0.0));
    rig.pointer(past - egui::vec2(50.0, 0.0), false);
    rig.frame(vec![]);
    assert_eq!(rig.writes.len(), 2);
    assert_eq!(rig.gradient.alphas[1].time, STEP);
}

#[test]
fn stops_are_added_and_deleted_with_the_pointer_within_their_limits() {
    let mut rig = Rig::open(three());
    rig.double_click(rig.at(Lane::Alpha, 0.75));
    assert_eq!(rig.writes.len(), 1);
    let added = rig.gradient.alphas[2];
    assert!((added.time - 0.75).abs() < 0.005, "{added:?}");
    assert!(
        (added.alpha - 0.5).abs() < 0.01,
        "as it was there: {added:?}"
    );
    rig.double_click(rig.at(Lane::Color, 0.25));
    assert_eq!(rig.writes.len(), 2);
    assert_eq!(rig.gradient.colors.len(), 4);
    // The new stop is chosen, so Delete Stop removes it.
    rig.click(rig.rect(Text::GradientDeleteStop).unwrap().center());
    assert_eq!(rig.gradient.colors, three().colors);

    // The button fills the widest gap, up to eight stops.
    for count in 4..=8 {
        rig.click(rig.rect(Text::GradientAddColor).unwrap().center());
        assert_eq!(rig.gradient.colors.len(), count);
    }
    let writes = rig.writes.len();
    rig.click(rig.rect(Text::GradientAddColor).unwrap().center());
    rig.double_click(rig.at(Lane::Color, 0.03));
    assert_eq!(rig.writes.len(), writes, "eight is the most");

    // Two are the fewest.
    for _ in 0..8 {
        rig.click(rig.rect(Text::GradientDeleteStop).unwrap().center());
    }
    assert_eq!(rig.gradient.colors.len(), 2);
}

#[test]
fn the_keys_reach_every_control_choose_stops_and_delete_them() {
    let mut rig = Rig::new(three());
    rig.focus(Text::Gradient);
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert!(rig.rect(Text::GradientStops).is_some(), "Enter opens it");
    let mut reached = Vec::new();
    for _ in 0..8 {
        rig.key(egui::Key::Tab);
        reached.extend(rig.ctx.memory(|memory| memory.focused()));
    }
    for field in [
        Text::GradientStops,
        Text::GradientAddColor,
        Text::GradientAddAlpha,
        Text::GradientDeleteStop,
        Text::GradientLocation,
        Text::GradientColor,
    ] {
        assert!(reached.contains(&rig.id(field)), "{field:?} by Tab");
    }

    // The arrows choose a stop and keep the focus; Delete removes it.
    rig.focus(Text::GradientStops);
    rig.key(egui::Key::ArrowRight);
    rig.key(egui::Key::ArrowUp);
    let stops = rig.id(Text::GradientStops);
    assert!(rig.ctx.memory(|memory| memory.has_focus(stops)));
    assert!(rig.writes.is_empty(), "choosing writes nothing");
    rig.key(egui::Key::Delete);
    assert_eq!(rig.writes.len(), 1);
    assert_eq!(
        rig.gradient
            .alphas
            .iter()
            .map(|stop| stop.time)
            .collect::<Vec<_>>(),
        [0.0, 1.0]
    );
    rig.key(egui::Key::Delete);
    assert_eq!(rig.writes.len(), 1, "two stay");
    rig.key(egui::Key::Escape);
    rig.frame(vec![]);
    assert!(rig.rect(Text::GradientStops).is_none(), "Escape closes it");
}

#[test]
fn a_typed_location_goes_to_the_stop_it_was_typed_for() {
    let mut rig = Rig::open(three());
    rig.click(rig.at(Lane::Color, 0.5));
    rig.type_into(Text::GradientLocation, "0.4");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.gradient.colors[1].time, 0.4);
    // A press on another stop while typing.
    rig.type_into(Text::GradientLocation, "0.6");
    rig.click(rig.at(Lane::Alpha, 1.0));
    assert_eq!(rig.gradient.colors[1].time, 0.6);
    assert_eq!(rig.gradient.alphas, three().alphas);
    assert_eq!(rig.writes.len(), 2);
    rig.type_into(Text::GradientAlpha, "0.25");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(rig.gradient.alphas[2].alpha, 0.25);
    assert_eq!(rig.writes.len(), 3);
}

#[test]
fn a_drag_in_the_colour_picker_writes_once_and_escape_cancels_it() {
    let mut rig = Rig::open(three());
    let button = rig.rect(Text::GradientColor).unwrap();
    rig.click(button.center());
    assert!(rig.writes.is_empty(), "opening the picker writes nothing");
    // Somewhere in the picker below the button that changes the colour.
    let popup = button.left_bottom() + egui::vec2(60.0, 60.0);
    let grab = (0..20)
        .map(|row| popup + egui::vec2(0.0, row as f32 * 12.0))
        .find(|pos| {
            rig.time += 1.0;
            rig.pointer(*pos, true);
            rig.pointer(*pos, false);
            rig.frame(vec![]);
            !rig.writes.is_empty()
        })
        .expect("the picker changes the colour");
    rig.writes.clear();
    let before = rig.gradient.clone();
    rig.drag(grab, grab + egui::vec2(80.0, 0.0));
    assert!(rig.writes.is_empty(), "nothing during the drag");
    rig.pointer(grab + egui::vec2(80.0, 0.0), false);
    rig.frame(vec![]);
    assert_eq!(rig.writes.len(), 1, "one write a drag");
    assert_ne!(rig.gradient.colors[0], before.colors[0]);
    assert_eq!(rig.gradient.colors[1..], before.colors[1..]);

    let kept = rig.gradient.clone();
    rig.drag(grab, grab + egui::vec2(120.0, 0.0));
    rig.key(egui::Key::Escape);
    rig.move_to(grab + egui::vec2(20.0, 0.0));
    rig.pointer(grab + egui::vec2(20.0, 0.0), false);
    rig.frame(vec![]);
    assert_eq!(rig.gradient, kept, "Escape cancels");
}

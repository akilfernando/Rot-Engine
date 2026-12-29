//! The shared canvas on its own: hit tests under pan and zoom, box
//! selection, moving several boxes and Delete, with each box, pin and link
//! found by its accessible name.
use super::*;

pub(in crate::scene_editor) struct Rig {
    pub(in crate::scene_editor) ctx: egui::Context,
    time: f64,
}

impl Rig {
    pub(in crate::scene_editor) fn new() -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        Self { ctx, time: 0.0 }
    }

    /// Run one frame of `draw` and return the accessible names and bounds.
    pub(in crate::scene_editor) fn frame(
        &mut self,
        events: Vec<egui::Event>,
        mut draw: impl FnMut(&mut egui::Ui),
    ) -> Vec<(String, Rect)> {
        self.time += 1.0 / 60.0;
        // A backend reports held modifiers as they change, not only on events.
        let mut events = events;
        if let Some(modifiers) = events.iter().find_map(|event| match event {
            egui::Event::PointerButton { modifiers, .. } => Some(*modifiers),
            _ => None,
        }) {
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
        }
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| draw(ui),
        );
        output.textures_delta.clear();
        output
            .platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .iter()
                    .filter_map(|(_, node)| {
                        let bounds = node.bounds()?;
                        Some((
                            node.label()?.to_owned(),
                            Rect::from_min_max(
                                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                            ),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// The bounds of the control named `name`.
pub(in crate::scene_editor) fn named(labels: &[(String, Rect)], name: &str) -> Rect {
    labels
        .iter()
        .find(|(label, _)| label == name)
        .unwrap_or_else(|| {
            panic!(
                "no control named {name:?} in {:?}",
                labels.iter().map(|(label, _)| label).collect::<Vec<_>>()
            )
        })
        .1
}

pub(in crate::scene_editor) fn press(
    at: Pos2,
    pressed: bool,
    modifiers: egui::Modifiers,
) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers,
    }
}

/// Three boxes in a row; a pin on the right of the first; a line from the
/// first to the second.
fn scene() -> Scene {
    let node = |x: f32, name: &str| Node {
        rect: Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(120.0, 60.0)),
        name: name.into(),
        edge_wires: false,
        movable: true,
    };
    Scene {
        nodes: vec![
            node(0.0, "First"),
            node(200.0, "Second"),
            node(400.0, "Third"),
        ],
        pins: vec![Pin {
            node: 0,
            at: egui::pos2(120.0, 30.0),
            name: "First: Output".into(),
            starts_wire: true,
        }],
        links: vec![Link {
            path: Path::Line(egui::pos2(120.0, 30.0), egui::pos2(200.0, 30.0)),
            name: "First to Second".into(),
        }],
    }
}

/// One frame of the canvas over `scene`; returns its events and names.
fn draw(
    rig: &mut Rig,
    canvas: &mut Canvas,
    scene: &Scene,
    events: Vec<egui::Event>,
) -> (Vec<Event>, Vec<(String, Rect)>) {
    let mut out = Vec::new();
    let labels = rig.frame(events, |ui| {
        let (rect, _, events) = canvas.begin(ui, egui::vec2(700.0, 500.0), scene, "Graph");
        out = events;
        canvas.finish(ui, rect, scene);
    });
    (out, labels)
}

/// Press at `from`, move to `to` in two steps and release there.
fn drag(
    rig: &mut Rig,
    canvas: &mut Canvas,
    scene: &Scene,
    from: Pos2,
    to: Pos2,
    modifiers: egui::Modifiers,
) -> Vec<Event> {
    let mut events = Vec::new();
    for step in [
        vec![egui::Event::PointerMoved(from)],
        vec![press(from, true, modifiers)],
        vec![egui::Event::PointerMoved(from.lerp(to, 0.5))],
        vec![egui::Event::PointerMoved(to)],
        vec![press(to, false, modifiers)],
    ] {
        events.extend(draw(rig, canvas, scene, step).0);
    }
    events
}

fn click(rig: &mut Rig, canvas: &mut Canvas, scene: &Scene, at: Pos2, modifiers: egui::Modifiers) {
    drag(rig, canvas, scene, at, at, modifiers);
}

#[test]
fn graph_canvas_hit_tests_and_names_follow_pan_and_zoom() {
    let scene = scene();
    let mut canvas = Canvas {
        pan: egui::vec2(70.0, 45.0),
        zoom: 0.6,
        fit: false,
        ..Default::default()
    };
    let mut rig = Rig::new();
    let (_, labels) = draw(&mut rig, &mut canvas, &scene, Vec::new());
    // Each box, pin and link is named where it is drawn.
    let view = canvas.view(named(&labels, "Graph"));
    let second = named(&labels, "Second");
    assert!((second.min - view.rect(scene.nodes[1].rect).min).length() < 0.5);
    assert!(named(&labels, "First: Output").contains(view.point(scene.pins[0].at)));
    named(&labels, "First to Second");

    click(
        &mut rig,
        &mut canvas,
        &scene,
        second.center(),
        egui::Modifiers::NONE,
    );
    assert_eq!(canvas.selected, Some(1));
    // A press on the pin, not the box under it, starts a wire, and its drop
    // names the box it lands on.
    let pin = named(&labels, "First: Output").center();
    let third = named(&labels, "Third").center();
    let events = drag(
        &mut rig,
        &mut canvas,
        &scene,
        pin,
        third,
        egui::Modifiers::NONE,
    );
    assert!(
        events.contains(&Event::Connect {
            from: Source::Pin(0),
            at: third,
            over: Some(2)
        }),
        "{events:?}"
    );
    // The link is selected by a click near it.
    let link = named(&labels, "First to Second").center();
    click(
        &mut rig,
        &mut canvas,
        &scene,
        link + egui::vec2(0.0, 3.0),
        egui::Modifiers::NONE,
    );
    assert_eq!((canvas.link, canvas.selected), (Some(0), None));

    // The wheel zooms about the pointer: the graph point under it stays.
    let under = view.graph(third);
    draw(
        &mut rig,
        &mut canvas,
        &scene,
        vec![
            egui::Event::PointerMoved(third),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 80.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Unknown,
            },
        ],
    );
    for _ in 0..30 {
        draw(&mut rig, &mut canvas, &scene, Vec::new());
    }
    assert!(canvas.zoom > 0.6);
    let rect = named(&labels, "Graph");
    assert!((canvas.view(rect).point(under) - third).length() < 0.5);
    let (_, labels) = draw(&mut rig, &mut canvas, &scene, Vec::new());
    click(
        &mut rig,
        &mut canvas,
        &scene,
        named(&labels, "Third").center(),
        egui::Modifiers::NONE,
    );
    assert_eq!(canvas.selected, Some(2));

    // Frame All puts every box in view.
    canvas.pan = egui::vec2(-5000.0, 0.0);
    canvas.fit = true;
    let (_, labels) = draw(&mut rig, &mut canvas, &scene, Vec::new());
    let rect = named(&labels, "Graph");
    for node in ["First", "Second", "Third"] {
        assert!(rect.contains_rect(named(&labels, node)), "{node}");
    }
}

#[test]
fn graph_canvas_box_selects_moves_several_and_deletes() {
    let scene = scene();
    let mut canvas = Canvas {
        pan: egui::vec2(40.0, 120.0),
        zoom: 0.8,
        fit: false,
        ..Default::default()
    };
    let mut rig = Rig::new();
    let (_, labels) = draw(&mut rig, &mut canvas, &scene, Vec::new());
    let [first, second, third] = ["First", "Second", "Third"].map(|name| named(&labels, name));
    // A box over the first two boxes from empty space above them.
    let from = first.left_top() - egui::vec2(10.0, 20.0);
    let to = second.center();
    drag(
        &mut rig,
        &mut canvas,
        &scene,
        from,
        to,
        egui::Modifiers::NONE,
    );
    assert_eq!(canvas.nodes, BTreeSet::from([0, 1]));
    // Shift adds a click; a plain click on empty space clears.
    click(
        &mut rig,
        &mut canvas,
        &scene,
        third.center(),
        egui::Modifiers::SHIFT,
    );
    assert_eq!(canvas.nodes, BTreeSet::from([0, 1, 2]));
    click(&mut rig, &mut canvas, &scene, from, egui::Modifiers::NONE);
    assert!(canvas.nodes.is_empty() && canvas.selected.is_none());
    drag(
        &mut rig,
        &mut canvas,
        &scene,
        from,
        to,
        egui::Modifiers::NONE,
    );

    // Dragging one selected box moves them all; the end reports the total.
    let events = drag(
        &mut rig,
        &mut canvas,
        &scene,
        first.center(),
        first.center() + egui::vec2(40.0, 24.0),
        egui::Modifiers::NONE,
    );
    let moved: Vec2 = events
        .iter()
        .filter_map(|event| match event {
            Event::Move(by) => Some(*by),
            _ => None,
        })
        .fold(Vec2::ZERO, |sum, by| sum + by);
    assert!(
        (moved - egui::vec2(50.0, 30.0)).length() < 0.01,
        "{moved:?}"
    );
    assert!(
        matches!(events.last(), Some(Event::MoveEnd(total)) if (*total - moved).length() < 0.01)
    );
    assert_eq!(canvas.nodes, BTreeSet::from([0, 1]));
    assert_eq!(canvas.selected, Some(0));

    // Delete with the canvas focused asks to delete the selection.
    let key = |key| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    let (events, _) = draw(&mut rig, &mut canvas, &scene, vec![key(egui::Key::Delete)]);
    assert_eq!(events, vec![Event::Delete]);
    // Not when nothing is selected.
    canvas.select_only(None);
    let (events, _) = draw(&mut rig, &mut canvas, &scene, vec![key(egui::Key::Delete)]);
    assert!(events.is_empty());
}

//! Notes, labels, read-only rows and rows side by side in the Inspector,
//! found by their text and by the accessible tree.
use super::super::script_hint_tests::{texts, Rig};
use super::super::*;
use rot_scene::PropertyValue;
use serde_json::json;

const SCRIPT: &str = r#"return {
    properties = {
        mode = { "walk", options = { "walk", "fly" } },
        hover = false,
        shadow = true,
        locked = false,
        speed = 4,
    },
    layout = {
        { label = "Surface" },
        { note = "Only while flying.", show_if = { mode = "fly" } },
        { note = "Applies to every walker in the scene." },
        { "locked", read_only = true },
        { row = { "hover", "shadow" } },
        "mode",
    },
    on_update = function() end,
}"#;

/// Frames with the accessible tree on.
struct Frames {
    time: f64,
}

/// One accessible node: its role, label or value, bounds, whether it is
/// disabled, and the labels it is labelled by.
#[derive(Debug)]
struct Node {
    id: egui::accesskit::NodeId,
    role: egui::accesskit::Role,
    name: String,
    rect: egui::Rect,
    disabled: bool,
    labelled_by: Vec<egui::accesskit::NodeId>,
}

impl Frames {
    fn new(rig: &Rig) -> Self {
        rig.ctx.enable_accesskit();
        Self { time: 100.0 }
    }

    fn frame(
        &mut self,
        rig: &mut Rig,
        events: Vec<egui::Event>,
    ) -> (Vec<egui::epaint::ClippedShape>, Vec<Node>) {
        self.time += 0.02;
        let ctx = rig.ctx.clone();
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1920.0, 1400.0),
                )),
                time: Some(self.time),
                events,
                ..Default::default()
            },
            |ui| {
                rig.editor.show_workspace(ui, false);
            },
        );
        output.textures_delta.clear();
        let nodes = output
            .platform_output
            .accesskit_update
            .map(|update| {
                update
                    .nodes
                    .into_iter()
                    .filter_map(|(id, node)| {
                        let bounds = node.bounds()?;
                        Some(Node {
                            id,
                            role: node.role(),
                            name: node
                                .label()
                                .or_else(|| node.value())
                                .unwrap_or_default()
                                .to_owned(),
                            rect: egui::Rect::from_min_max(
                                egui::pos2(bounds.x0 as f32, bounds.y0 as f32),
                                egui::pos2(bounds.x1 as f32, bounds.y1 as f32),
                            ),
                            disabled: node.is_disabled(),
                            labelled_by: node.labelled_by().to_vec(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        (output.shapes, nodes)
    }

    fn click(&mut self, rig: &mut Rig, at: egui::Pos2) {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(rig, vec![egui::Event::PointerMoved(at)]);
        self.frame(rig, vec![button(true)]);
        self.frame(rig, vec![button(false)]);
        self.frame(rig, vec![]);
    }
}

/// The control a property row's label names.
fn control<'a>(nodes: &'a [Node], label: &str) -> &'a Node {
    let label = nodes
        .iter()
        .find(|node| node.role == egui::accesskit::Role::Label && node.name == label)
        .unwrap_or_else(|| panic!("no label {label}"));
    nodes
        .iter()
        .find(|node| node.labelled_by.contains(&label.id))
        .unwrap_or_else(|| panic!("nothing labelled {}", label.name))
}

fn top(shapes: &[egui::epaint::ClippedShape], text: &str) -> Option<egui::Rect> {
    texts(shapes)
        .into_iter()
        .find(|(drawn, _)| drawn == text)
        .map(|(_, rect)| rect)
}

fn saved(rig: &Rig, name: &str) -> Option<PropertyValue> {
    rig.saved().get(name).cloned()
}

#[test]
fn a_label_a_note_a_read_only_row_and_a_side_by_side_row_are_drawn_in_order() {
    let mut rig = Rig::with_script(SCRIPT, json!({}), |_| {});
    let mut frames = Frames::new(&rig);
    frames.frame(&mut rig, vec![]);
    let (shapes, nodes) = frames.frame(&mut rig, vec![]);
    let at = |text: &str| top(&shapes, text).unwrap_or_else(|| panic!("{text} is not drawn"));
    let order = [
        "Surface",
        "Applies to every walker in the scene.",
        "locked",
        "hover",
        "mode",
    ];
    for pair in order.windows(2) {
        assert!(at(pair[0]).top() < at(pair[1]).top(), "{pair:?}");
    }
    // A note is weak text; a label is plain text.
    let color = |text: &str| {
        shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(drawn) if drawn.galley.job.text == text => {
                    Some(drawn.galley.job.sections[0].format.color)
                }
                _ => None,
            })
            .unwrap()
    };
    assert_ne!(
        color("Applies to every walker in the scene."),
        color("Surface")
    );
    // show_if on a note: hidden while mode is walk.
    assert!(top(&shapes, "Only while flying.").is_none());
    // Side by side: the same line, hover left of shadow.
    let (hover, shadow) = (at("hover"), at("shadow"));
    assert!((hover.center().y - shadow.center().y).abs() < 1.0);
    assert!(hover.right() < shadow.left());
    assert!(!control(&nodes, "hover").disabled && !control(&nodes, "shadow").disabled);
    assert!(control(&nodes, "locked").disabled, "read-only");

    // MCP reports the read-only row, and can still set it.
    let rows = rig.rows();
    let locked = rows.iter().find(|row| row["name"] == "locked").unwrap();
    assert_eq!(locked["read_only"], true, "{locked}");
    let hover_row = rows.iter().find(|row| row["name"] == "hover").unwrap();
    assert!(hover_row.get("read_only").is_none(), "{hover_row}");

    // Choosing fly shows the note.
    let set = rig.mcp(json!({"operation":"set_script_text","name":"mode","value":"fly"}));
    assert_eq!(set["ok"], true, "{set}");
    let (shapes, _) = frames.frame(&mut rig, vec![]);
    let flying = top(&shapes, "Only while flying.").expect("the note shows for fly");
    assert!(top(&shapes, "Surface").unwrap().top() < flying.top());
}

#[test]
fn a_read_only_row_refuses_edits_and_each_side_by_side_field_is_one_undo_step() {
    let mut rig = Rig::with_script(SCRIPT, json!({}), |_| {});
    let before = rig.editor.session.scene().clone();
    let mut frames = Frames::new(&rig);
    frames.frame(&mut rig, vec![]);
    let (_, nodes) = frames.frame(&mut rig, vec![]);

    // Clicking the read-only checkbox, and pressing Space on it, edits nothing.
    let locked = control(&nodes, "locked").rect.center();
    frames.click(&mut rig, locked);
    frames.frame(
        &mut rig,
        [true, false]
            .map(|pressed| egui::Event::Key {
                key: egui::Key::Space,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .into(),
    );
    assert_eq!(rig.editor.session.revision(), 0, "read-only");
    assert_eq!(saved(&rig, "locked"), None);

    // Each field of the side-by-side row is its own edit.
    let hover = control(&nodes, "hover").rect.center();
    let shadow = control(&nodes, "shadow").rect.center();
    frames.click(&mut rig, hover);
    assert_eq!(rig.editor.session.revision(), 1);
    assert_eq!(saved(&rig, "hover"), Some(PropertyValue::Bool(true)));
    assert_eq!(saved(&rig, "shadow"), None);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::ScriptPropertyValue.plain())
    );
    frames.click(&mut rig, shadow);
    assert_eq!(rig.editor.session.revision(), 2);
    assert_eq!(saved(&rig, "shadow"), Some(PropertyValue::Bool(false)));

    rig.editor.command(Action::Undo);
    assert_eq!(saved(&rig, "shadow"), None, "Undo takes back shadow only");
    assert_eq!(saved(&rig, "hover"), Some(PropertyValue::Bool(true)));
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
}

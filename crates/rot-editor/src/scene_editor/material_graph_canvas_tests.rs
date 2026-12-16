//! The Material Graph on the shared canvas, driven by the names of its
//! nodes, ports and wires.
use super::*;
use crate::scene_editor::graph_canvas::tests::{named, press, Rig};

fn draw(rig: &mut Rig, draft: &mut Draft, events: Vec<egui::Event>) -> Vec<(String, Rect)> {
    rig.frame(events, |ui| draft.canvas(ui, egui::vec2(700.0, 500.0)))
}

fn drag(rig: &mut Rig, draft: &mut Draft, from: Pos2, to: Pos2) {
    for step in [
        vec![egui::Event::PointerMoved(from)],
        vec![press(from, true, egui::Modifiers::NONE)],
        vec![egui::Event::PointerMoved(from.lerp(to, 0.5))],
        vec![egui::Event::PointerMoved(to)],
        vec![press(to, false, egui::Modifiers::NONE)],
    ] {
        draw(rig, draft, step);
    }
}

#[test]
fn material_graph_nodes_ports_and_wires_are_found_and_driven_by_name() {
    let mut draft = Draft::new(MaterialGraph::default());
    let mut rig = Rig::new();
    let labels = draw(&mut rig, &mut draft, Vec::new());
    named(&labels, Text::MaterialGraphTitle.plain());
    let base = named(&labels, "Base Color · base");
    let output = named(&labels, "Output · output");
    named(&labels, "Output · output: Color");
    named(&labels, "Base Color · base to Output · output: Color");

    // A click on a node found by name selects it.
    drag(&mut rig, &mut draft, base.center(), base.center());
    assert_eq!(draft.canvas.selected, Some(0));
    assert!(output.is_positive());

    // A wire from the Base Color output to the Emission input.
    let from = named(&labels, "Base Color · base: Output").center();
    let to = named(&labels, "Output · output: Emission").center();
    drag(&mut rig, &mut draft, from, to);
    assert_eq!(
        draft.graph.nodes[1].kind.input(MaterialPort::Emission),
        Some("base")
    );
    assert_eq!(draft.canvas.selected, Some(1));

    // Delete on a selected wire disconnects it and nothing else.
    let labels = draw(&mut rig, &mut draft, Vec::new());
    let wire = named(&labels, "Base Color · base to Output · output: Emission").center();
    drag(&mut rig, &mut draft, wire, wire);
    assert!(draft.canvas.link.is_some());
    draw(
        &mut rig,
        &mut draft,
        vec![egui::Event::Key {
            key: egui::Key::Delete,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    assert_eq!(
        draft.graph.nodes[1].kind.input(MaterialPort::Emission),
        None
    );
    assert_eq!(
        draft.graph.nodes[1].kind.input(MaterialPort::Color),
        Some("base")
    );
    assert_eq!(draft.graph.nodes.len(), 2);
}

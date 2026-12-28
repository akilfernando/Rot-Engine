//! Every interactive control in the core panes explains itself on hover:
//! its AccessKit description says more than its own name. The workspace is
//! drawn at 1280×800 with an object that has the common components.
use super::{component_inspector::AddComponent, tests::Rig, *};
use egui::accesskit::{Action as Access, Node, NodeId, Role};
use rot_scene::{component_scene::ComponentScene, Scene, Session};
use std::collections::HashMap;

/// Controls that may go without a tip, and why.
const ALLOWED: &[(&str, Role, &str)] = &[
    (
        "Inspector",
        Role::ScrollBar,
        "egui's scroll bar has no tooltip hook; dragging it is self-evident",
    ),
    (
        "Assets",
        Role::Splitter,
        "egui's panel divider has no tooltip hook; it is named Resize panel",
    ),
];

type Nodes<'a> = HashMap<NodeId, &'a Node>;

fn frame(rig: &mut Rig, editor: &mut ComponentWorkspace) -> egui::FullOutput {
    rig.time += 1.0 / 60.0;
    let mut output = rig.ctx.run_ui(
        egui::RawInput {
            focused: true,
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            time: Some(rig.time),
            ..Default::default()
        },
        |ui| {
            editor.show_workspace(ui, true);
        },
    );
    output.textures_delta.clear();
    output
}

fn settle(rig: &mut Rig, editor: &mut ComponentWorkspace) -> egui::FullOutput {
    for _ in 0..3 {
        frame(rig, editor);
    }
    frame(rig, editor)
}

fn pane_rect(editor: &ComponentWorkspace, pane: Pane) -> Option<egui::Rect> {
    let tree = editor.dock.as_ref()?;
    tree.tiles.rect(tile_of(tree, pane)?)
}

fn center(node: &Node) -> Option<egui::Pos2> {
    let bounds = node.bounds()?;
    Some(egui::pos2(
        ((bounds.x0 + bounds.x1) / 2.0) as f32,
        ((bounds.y0 + bounds.y1) / 2.0) as f32,
    ))
}

/// The control's own name: its label, the label it is named by, or the
/// value it shows.
fn name(node: &Node, nodes: &Nodes<'_>) -> String {
    let by: Vec<_> = node
        .labelled_by()
        .iter()
        .filter_map(|id| nodes.get(id))
        .filter_map(|label| label.label().or(label.value()))
        .collect();
    node.label()
        .filter(|label| !label.is_empty())
        .map(str::to_owned)
        .or_else(|| (!by.is_empty()).then(|| by.join(" ")))
        .or_else(|| node.value().map(str::to_owned))
        .unwrap_or_default()
        .trim()
        .to_owned()
}

/// Without a trailing shortcut such as " (Ctrl+P)", and without "…".
fn bare(text: &str) -> String {
    let text = text.trim().trim_end_matches('…');
    let text = match text.rfind(" (") {
        Some(at) if text.ends_with(')') => &text[..at],
        _ => text,
    };
    text.trim().to_lowercase()
}

/// A tip says more than the control's name: it is present and is not the
/// label, the label it is named by or the value, with or without a
/// shortcut.
fn explained(node: &Node, nodes: &Nodes<'_>) -> bool {
    let Some(tip) = node
        .description()
        .map(str::trim)
        .filter(|tip| !tip.is_empty())
    else {
        return false;
    };
    let tip = bare(tip);
    let own = [
        node.label().map(bare),
        Some(bare(&name(node, nodes))),
        node.value().map(bare),
    ];
    !own.into_iter().flatten().any(|own| own == tip)
}

fn interactive(node: &Node) -> bool {
    node.supports_action(Access::Focus)
        || (node.supports_action(Access::Click) && node.role() != Role::Label)
}

/// Controls without an explanation in `area`. `rows` are the names of the
/// scene's objects: a Hierarchy row is the object itself, and its tip is
/// the full name, which a narrow pane cuts short.
fn unexplained(
    output: &egui::FullOutput,
    area: &str,
    rect: egui::Rect,
    rows: &[String],
) -> Vec<String> {
    let tree = output.platform_output.accesskit_update.as_ref().unwrap();
    let nodes: Nodes<'_> = tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
    let controls: Vec<&Node> = tree
        .nodes
        .iter()
        .map(|(_, node)| node)
        .filter(|node| interactive(node) && center(node).is_some_and(|at| rect.contains(at)))
        .collect();
    assert!(
        controls.len() >= 3,
        "{area} has {} controls",
        controls.len()
    );
    let mut missing: Vec<String> = controls
        .into_iter()
        .filter(|node| !explained(node, &nodes))
        .filter(|node| {
            !(area == "Hierarchy"
                && node.role() == Role::Button
                && rows.contains(&name(node, &nodes)))
        })
        .filter(|node| {
            !ALLOWED
                .iter()
                .any(|(pane, role, _)| *pane == area && *role == node.role())
        })
        .map(|node| {
            format!(
                "{area}: {:?} {:?} (tip {:?}) at {:?}",
                node.role(),
                name(node, &nodes),
                node.description(),
                center(node).map(|at| (at.x.round(), at.y.round()))
            )
        })
        .collect();
    missing.sort();
    missing.dedup();
    missing
}

fn audited_scene() -> ComponentScene {
    let mut scene = ComponentScene::from_legacy(&Session::new(Scene::demo()).unwrap()).unwrap();
    let components = &mut scene.objects[0].components;
    components.push(AddComponent::Collider.instance("audit-collider".into()));
    components.push(AddComponent::RigidBody.instance("audit-body".into()));
    let mut light = scene.objects[0].clone();
    light.id = "audit-light".into();
    light.name = "Audit Light".into();
    light.parent = None;
    light.components = vec![AddComponent::Light.instance("audit-light-component".into())];
    scene.objects.push(light);
    scene
}

#[test]
fn core_pane_controls_explain_themselves() {
    let mut rig = Rig::new();
    rig.ctx.enable_accesskit();
    let mut editor = rig.editor_with(audited_scene());
    let rows: Vec<String> = editor
        .session
        .scene()
        .objects
        .iter()
        .map(|object| object.name.clone())
        .collect();
    settle(&mut rig, &mut editor);
    let mut missing = Vec::new();

    let first = editor.session.scene().objects[0].id.clone();
    editor.select(Some(first));
    let output = settle(&mut rig, &mut editor);
    // The main toolbar: between the menu bar and the dock's tabs.
    let toolbar_bottom = pane_rect(&editor, Pane::Hierarchy).unwrap().top() - 30.0;
    for (area, rect) in [
        ("Hierarchy", pane_rect(&editor, Pane::Hierarchy)),
        ("Inspector", pane_rect(&editor, Pane::Inspector)),
        ("Scene", pane_rect(&editor, Pane::Scene)),
        ("Assets", pane_rect(&editor, Pane::Assets)),
        (
            "Toolbar",
            Some(egui::Rect::from_x_y_ranges(
                0.0..=1280.0,
                30.0..=toolbar_bottom,
            )),
        ),
    ] {
        missing.extend(unexplained(&output, area, rect.expect(area), &rows));
    }

    editor.select(Some("audit-light".into()));
    let output = settle(&mut rig, &mut editor);
    let inspector = pane_rect(&editor, Pane::Inspector).unwrap();
    missing.extend(unexplained(&output, "Inspector", inspector, &rows));

    editor.show_pane(Pane::Console, false);
    let output = settle(&mut rig, &mut editor);
    let console = pane_rect(&editor, Pane::Console).expect("Console");
    missing.extend(unexplained(&output, "Console", console, &rows));

    missing.sort();
    missing.dedup();
    assert!(
        missing.is_empty(),
        "{} controls without a tip:\n{}",
        missing.len(),
        missing.join("\n")
    );
}

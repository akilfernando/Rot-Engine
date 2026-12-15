//! The multi-object Inspector drawn in the workspace: a Camera number
//! scrubbed across cameras, the range a refused number names, and Tab
//! through every control a multi-selection gained.
use super::component_inspector::AddComponent;
use super::component_inspector_commit_tests::Rig;
use super::*;
use egui::accesskit::{Node, NodeId, Role};
use rot_scene::component_scene::{CameraView, ComponentInstance, ComponentScene, TransformLens};
use rot_scene::particles::{ParticleNoise, ParticleSystem, SubEmitter};
use rot_scene::AnimationBinding;
use std::collections::{BTreeSet, HashMap};

const SELECTED: [&str; 3] = ["left", "center", "right"];

/// `left`, `center` and `right` selected, each holding `build`'s
/// components and a child `part-n` with a plain Particle System that an
/// Animator can drive and a Sub Emitter can fire.
fn rig(build: impl Fn(usize, &str) -> Vec<ComponentInstance>) -> Rig {
    let mut rig = Rig::new(|scene: &mut ComponentScene| {
        for (index, id) in SELECTED.iter().enumerate() {
            let object = scene
                .objects
                .iter_mut()
                .find(|object| object.id == *id)
                .unwrap_or_else(|| panic!("demo object {id}"));
            object.components = build(index, id);
            let mut part = object.clone();
            part.parent = Some(part.id.clone());
            part.id = format!("part-{index}");
            part.name = format!("Part {index}");
            part.components = vec![ComponentInstance {
                id: format!("part-system-{index}"),
                enabled: true,
                kind: Component::ParticleSystem(ParticleSystem::default()),
            }];
            scene.objects.push(part);
        }
    });
    rig.editor.selection = SELECTED.iter().map(|id| id.to_string()).collect();
    rig.editor.rebuild_draft();
    rig.frame(vec![]);
    rig.frame(vec![]);
    rig
}

fn camera(index: usize) -> ComponentInstance {
    ComponentInstance {
        id: format!("camera-{index}"),
        enabled: true,
        kind: Component::Camera {
            view: CameraView::transform_perspective(40.0 + 10.0 * index as f32),
            priority: index as i32,
            output: None,
            post_processing: Default::default(),
            hidden_layers: 0,
        },
    }
}

fn field_of_view(scene: &ComponentScene, id: &str) -> f32 {
    let object = scene.objects.iter().find(|object| object.id == id).unwrap();
    let Component::Camera {
        view: CameraView::Transform(TransformLens::Perspective(lens)),
        ..
    } = &object.components[0].kind
    else {
        panic!("perspective camera")
    };
    lens.vertical_fov_degrees
}

fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, egui::Rect)> {
    shapes
        .iter()
        .filter_map(|shape| match &shape.shape {
            egui::epaint::Shape::Text(text) => Some((
                text.galley.job.text.clone(),
                egui::Rect::from_min_size(text.pos, text.galley.size()),
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn a_camera_field_of_view_scrubs_across_cameras_and_commits_one_undo_step() {
    let mut rig = rig(|index, _| vec![camera(index)]);
    let before = rig.editor.session.scene().clone();
    let shapes = rig.frame(vec![]);
    let label = texts(&shapes)
        .into_iter()
        .find(|(text, _)| text == Text::CameraVerticalFov.plain())
        .expect("Vertical FOV row")
        .1
        .center();
    rig.frame(vec![
        egui::Event::PointerMoved(label),
        egui::Event::PointerButton {
            pos: label,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        },
    ]);
    let mut shown = Vec::new();
    for step in 1..=5 {
        shown = rig.frame(vec![egui::Event::PointerMoved(
            label + egui::vec2(20.0 * step as f32, 0.0),
        )]);
    }
    // The shared field follows the drag; nothing is stored until release.
    assert!(
        texts(&shown).iter().any(|(text, _)| text == "+=25"),
        "live relative value"
    );
    assert_eq!(rig.editor.session.revision(), 0);
    rig.frame(vec![egui::Event::PointerButton {
        pos: label + egui::vec2(100.0, 0.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    rig.frame(vec![]);
    rig.assert_change(before, Text::CameraVerticalFov.plain(), |scene| {
        for (index, id) in SELECTED.iter().enumerate() {
            assert_eq!(field_of_view(scene, id), 65.0 + 10.0 * index as f32);
        }
    });
}

#[test]
fn a_refused_number_on_several_objects_names_its_range() {
    let mut rig = rig(|index, _| vec![AddComponent::Light.instance(format!("light-{index}"))]);
    rig.type_in(Text::Intensity, "30");
    rig.key(egui::Key::Enter);
    let shapes = rig.frame(vec![]);
    assert!(
        texts(&shapes)
            .iter()
            .any(|(text, _)| text == "Enter 0 to 16."),
        "refusal names the range: {:?}",
        texts(&shapes)
            .into_iter()
            .map(|(text, _)| text)
            .collect::<Vec<_>>()
    );
    assert_eq!(rig.editor.session.revision(), 0);
}

/// One of each kind a multi-selection gained but Nav Agent, which cannot
/// share an object with a Character Controller. The Particle System has
/// Noise and a Sub Emitter that fires the child's system.
fn new_kinds(index: usize, _: &str) -> Vec<ComponentInstance> {
    let part = format!("part-{index}");
    let kinds = [
        camera(index).kind,
        Component::SpriteRenderer(rot_scene::sprite::SpriteRenderer {
            flip_x: index == 0,
            ..Default::default()
        }),
        Component::Animator {
            binding: AnimationBinding {
                clip: "walk".into(),
                looping: false,
                targets: [("Root".into(), part.clone())].into(),
            },
            start_playback: Default::default(),
            playback_speed: 1.0 + index as f32,
            state_machine: None,
            // Mixed, so Include Height shows.
            root_motion: (index == 0).then(|| rot_scene::RootMotion {
                node: "Root".into(),
                target: None,
                include_height: false,
            }),
        },
        Component::AnimationPlayer(Default::default()),
        Component::CharacterController {
            radius: 0.3,
            height: 2.0,
            offset: [0.0; 3],
            slope_limit_degrees: 45.0,
            step_height: 0.3,
            skin_width: 0.02,
            snap_to_ground: 0.1,
        },
        Component::ParticleSystem(ParticleSystem {
            noise: Some(ParticleNoise::default()),
            sub_emitters: vec![SubEmitter {
                trigger: Default::default(),
                target: part.clone(),
                count: 3,
            }],
            ..Default::default()
        }),
    ];
    kinds
        .into_iter()
        .enumerate()
        .map(|(kind, component)| ComponentInstance {
            id: format!("new-{index}-{kind}"),
            enabled: true,
            kind: component,
        })
        .collect()
}

/// The control's name: its label, or the label it is named by.
fn name(node: &Node, nodes: &HashMap<NodeId, &Node>) -> String {
    node.label()
        .filter(|label| !label.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            node.labelled_by()
                .iter()
                .filter_map(|id| {
                    let label = nodes.get(id)?;
                    label.label().or(label.value())
                })
                .next()
                .map(str::to_owned)
        })
        .unwrap_or_default()
}

/// Its tip: its own description, or that of the row label naming it.
fn tip(node: &Node, nodes: &HashMap<NodeId, &Node>) -> Option<String> {
    node.description()
        .or_else(|| {
            node.labelled_by()
                .iter()
                .find_map(|id| nodes.get(id)?.description())
        })
        .map(str::to_owned)
}

/// Tab from `first` through the Inspector, opening the sections named in
/// `open` as Enter would; every control focused, by name, and those whose
/// tip is missing or only repeats the name.
fn tab_walk(rig: &mut Rig, first: Text, open: &[&str]) -> (BTreeSet<String>, BTreeSet<String>) {
    rig.ctx.enable_accesskit();
    rig.frame(vec![]);
    let first = component_field::test_field(&rig.ctx, first).expect("first field");
    rig.ctx.memory_mut(|memory| memory.request_focus(first));
    let mut reached = BTreeSet::new();
    let mut untipped = BTreeSet::new();
    let mut previous = None;
    for _ in 0..120 {
        let mut output = rig.frame_output(vec![]);
        let focused = output
            .platform_output
            .accesskit_update
            .take()
            .filter(|tree| Some(tree.focus) != previous);
        if let Some(tree) = focused {
            previous = Some(tree.focus);
            let nodes: HashMap<NodeId, &Node> =
                tree.nodes.iter().map(|(id, node)| (*id, node)).collect();
            if let Some(node) = nodes.get(&tree.focus) {
                let name = name(node, &nodes);
                if open.contains(&name.as_str()) && node.role() != Role::Label {
                    rig.key(egui::Key::Enter);
                }
                if !tip(node, &nodes)
                    .is_some_and(|tip| !tip.trim().is_empty() && tip.trim() != name)
                {
                    untipped.insert(name.clone());
                }
                reached.insert(name);
            }
        }
        rig.key(egui::Key::Tab);
    }
    (reached, untipped)
}

fn assert_walk(rig: &mut Rig, first: Text, expected: &[&str]) {
    let (reached, untipped) = tab_walk(rig, first, &["Noise", "Sub Emitters"]);
    let missing: Vec<_> = expected
        .iter()
        .filter(|name| !reached.contains(**name))
        .collect();
    assert!(
        missing.is_empty(),
        "Tab missed {missing:?}; reached {reached:?}"
    );
    let without_tip: Vec<_> = expected
        .iter()
        .filter(|name| untipped.contains(**name))
        .collect();
    assert!(without_tip.is_empty(), "no tip on {without_tip:?}");
}

#[test]
fn tab_reaches_every_new_multi_object_control_and_each_has_a_name_and_tip() {
    assert_walk(
        &mut rig(new_kinds),
        Text::CameraPriority,
        &[
            // Camera
            "Priority",
            "Projection",
            "Vertical FOV",
            // Sprite Renderer
            "Texture",
            "Color",
            "Flip X",
            "Flip Y",
            "Sorting Layer",
            "Sorting Order",
            // Animator
            "Playback Speed",
            "Apply Root Motion",
            "Include Height",
            // Animation Player
            "Play On Start",
            "Loop",
            "Speed",
            // Character Controller
            "Radius",
            "Height",
            "Slope Limit",
            "Step Height",
            "Skin Width",
            "Snap To Ground",
            // Particle System: Noise and a Sub Emitter
            "Use Noise",
            "Strength",
            "Frequency",
            "Scroll Speed",
            "Trigger",
            "Count",
        ],
    );
    let mut agents = rig(|index, _| {
        vec![ComponentInstance {
            id: format!("agent-{index}"),
            enabled: true,
            kind: Component::NavAgent(Default::default()),
        }]
    });
    assert_walk(
        &mut agents,
        Text::NavSpeed,
        &[
            "Speed",
            "Stopping Distance",
            "Radius",
            "Slope Limit",
            "Avoid Other Agents",
        ],
    );
}

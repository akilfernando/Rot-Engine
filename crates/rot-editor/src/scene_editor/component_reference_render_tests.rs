//! The generated component reference names the labels the Inspector draws.
use super::Rig;
use crate::scene_editor::component_help::reference_tests::{samples, Shown, ENTRIES};
use crate::scene_editor::component_help::type_key;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentInstance};

fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(text) => out.push(text.galley.text().to_owned()),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, out)),
        _ => {}
    }
}

/// Put the sample on the selected object, with what the scene requires beside it.
fn place(scene: &mut rot_scene::component_scene::ComponentScene, key: &str, sample: &Component) {
    use crate::scene_editor::component_inspector::AddComponent;
    let mut before = Vec::new();
    match key {
        // Two Bone IK bends the object's parent and grandparent.
        "two_bone_ik" => {
            scene.objects[0].parent = Some(scene.objects[1].id.clone());
            scene.objects[1].parent = Some(scene.objects[2].id.clone());
        }
        // An Animator drives objects under its own.
        "animator" => scene.objects[1].parent = Some(scene.objects[0].id.clone()),
        "vehicle" | "joint" => before.push(AddComponent::RigidBody),
        "ui_button" | "ui_slider" | "ui_toggle" | "ui_input_field" | "ui_layout"
        | "ui_dropdown" => before.push(AddComponent::UiRect),
        "ai_controller" | "behavior_tree" => before.push(AddComponent::NavAgent),
        _ => {}
    }
    for (index, add) in before.into_iter().enumerate() {
        scene.objects[0]
            .components
            .push(add.instance(format!("required-{index}")));
    }
    let mut kind = sample.clone();
    let owner = scene.objects[0].id.clone();
    match &mut kind {
        // A script belongs to the object it is on.
        Component::Script { binding, .. } => {
            binding.target = rot_scene::BindingTarget::Object(owner)
        }
        // An Animator drives at least one object under its own.
        Component::Animator { binding, .. } => {
            binding.targets = [("node".into(), scene.objects[1].id.clone())].into()
        }
        _ => {}
    }
    scene.objects[0].components.push(ComponentInstance {
        id: "tested-component".into(),
        enabled: true,
        kind,
    });
}

#[test]
fn component_reference_labels_are_drawn_by_the_inspector() {
    let refused: Vec<_> = samples()
        .iter()
        .filter_map(|sample| {
            let mut scene = rot_scene::component_scene::ComponentScene::from_legacy(
                &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
            )
            .unwrap();
            scene.objects[0].components.clear();
            place(&mut scene, type_key(sample), sample);
            let dir = tempfile::tempdir().unwrap();
            scene
                .save_new(dir.path().join("scene.json"))
                .err()
                .map(|error| format!("{}: {error}", type_key(sample)))
        })
        .collect();
    assert!(
        refused.is_empty(),
        "samples the scene refuses: {refused:#?}"
    );
    let mut missing = Vec::new();
    for sample in samples() {
        let key = type_key(&sample);
        let entry = ENTRIES.iter().find(|entry| entry.key == key).unwrap();
        let mut rig = Rig::with_size(
            tempfile::tempdir().unwrap(),
            egui::vec2(1920.0, 4000.0),
            |scene| place(scene, key, &sample),
        );
        let mut drawn = Vec::new();
        for clipped in rig.frame(vec![]) {
            texts(&clipped.shape, &mut drawn);
        }
        for field in entry.fields {
            if let (Shown::Always, Some(label)) = (field.shown, field.labels.first()) {
                if !drawn.iter().any(|text| text == label.plain()) {
                    missing.push(format!("{key}.{}: {}", field.key, label.plain()));
                }
            }
        }
    }
    assert!(
        missing.is_empty(),
        "labels the Inspector did not draw: {missing:#?}"
    );
}

fn click(rig: &mut Rig, position: egui::Pos2) {
    rig.frame(vec![egui::Event::PointerMoved(position)]);
    for pressed in [true, false] {
        rig.frame(vec![egui::Event::PointerButton {
            pos: position,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
}

fn text_at(rig: &mut Rig, wanted: &str) -> Option<egui::Pos2> {
    rig.frame(vec![])
        .into_iter()
        .find_map(|shape| match shape.shape {
            egui::epaint::Shape::Text(text) if text.galley.text() == wanted => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
}

// The platform opener is the recording stand-in in tests (platform/shell.rs),
// so these clicks reach the same code a creator's click does and open nothing.
#[test]
fn open_help_in_a_component_header_menu_opens_its_reference_heading() {
    use crate::scene_editor::component_inspector::AddComponent;
    use crate::strings::Text;
    let _ = crate::platform::shell::take_opened();
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::RigidBody.instance("body".into()));
    });
    let before = rig.editor.session.scene().clone();
    let options = super::component_field::test_field(&rig.ctx, Text::ComponentOptions).unwrap();
    let button = rig.ctx.read_response(options).unwrap().rect.center();
    click(&mut rig, button);
    let item = text_at(&mut rig, Text::ComponentOpenHelp.plain()).expect("Open Help in the menu");
    click(&mut rig, item);
    rig.frame(vec![]);
    assert_eq!(
        crate::platform::shell::take_opened(),
        [format!(
            "{}#rigid-body",
            crate::scene_editor::component_help::REFERENCE_URL
        )]
    );
    assert_eq!(
        rig.editor.session.scene(),
        &before,
        "Open Help changes nothing"
    );
    assert_eq!(rig.editor.session.revision(), 0);
}

#[test]
fn help_documentation_opens_the_guide_through_the_same_opener() {
    let _ = crate::platform::shell::take_opened();
    let mut rig = Rig::new(|_| {});
    rig.editor.command(crate::workspace::Action::Documentation);
    rig.frame(vec![]);
    let opened = crate::platform::shell::take_opened();
    assert_eq!(opened.len(), 1);
    assert!(
        opened[0].ends_with("/blob/main/docs/guide/README.md"),
        "{opened:?}"
    );
}

#[test]
fn authoring_guides_filter_and_open_the_reference_without_editing_the_scene() {
    use crate::workspace::Action;

    let _ = crate::platform::shell::take_opened();
    let mut rig = Rig::new(|_| {});
    rig.editor.command(Action::CreateCube);
    let revision = rig.editor.session.revision();
    let scene = rig.editor.session.scene().clone();
    assert!(rig.editor.session.is_dirty());

    rig.editor.command(Action::AuthoringGuides);
    rig.frame(vec![]);
    rig.frame(vec![egui::Event::Text("FRAMING".into())]);
    assert!(text_at(&mut rig, "Walk Controller").is_none());
    let framing = text_at(&mut rig, "Third-person camera framing").expect("filtered guide link");
    click(&mut rig, framing);
    assert_eq!(
        crate::platform::shell::take_opened(),
        [format!(
            "{}/blob/main/docs/guide/scene.md#set-up-a-third-person-camera",
            env!("CARGO_PKG_REPOSITORY")
        )],
    );

    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let control = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
    rig.frame(vec![key(egui::Key::Z, control)]);
    rig.frame(vec![key(egui::Key::S, control)]);
    rig.frame(vec![key(egui::Key::Escape, egui::Modifiers::NONE)]);
    assert!(rig.editor.authoring_guides.is_none());
    assert_eq!(rig.editor.session.revision(), revision);
    assert_eq!(rig.editor.session.scene(), &scene);
    assert!(rig.editor.session.is_dirty());
}

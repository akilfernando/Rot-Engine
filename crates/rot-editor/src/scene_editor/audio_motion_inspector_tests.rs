//! An Audio Source's Doppler, Occlusion and Blocking Layers in the
//! Inspector: each change one Undo step that saves and reopens, and the
//! defaults write nothing.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::scene_editor::component_workspace::component_audio::blocking_tick;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_audio::AudioSource;
use rot_scene::component_scene::{Component, ComponentSession};

const WALLS: u8 = 4;

fn source_rig() -> Rig {
    let mut rig = Rig::new(|scene| {
        scene.objects[0]
            .components
            .push(AddComponent::AudioSource.instance("radio".into()));
    });
    let observed = rig.editor.observed_physics().unwrap();
    let before = rig.editor.physics_settings.clone();
    let mut after = before.clone();
    after.set_layer_name(WALLS, Some("Walls".into())).unwrap();
    rig.editor
        .publish_physics_edit(&observed, &before, after, Text::PhysicsLayers)
        .unwrap();
    rig.frame(vec![]);
    rig.frame(vec![]);
    rig
}

fn source(rig: &Rig) -> AudioSource {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::AudioSource(source) => source.clone(),
        _ => unreachable!(),
    }
}

fn saved(rig: &mut Rig) -> String {
    assert!(rig.editor.save());
    std::fs::read_to_string(&rig.editor.path).unwrap()
}

#[test]
fn doppler_occlusion_and_blocking_layers_are_each_one_undo_step() {
    let mut rig = source_rig();
    let untouched = rig.editor.session.scene().clone();
    let file = saved(&mut rig);
    for field in ["doppler", "occlusion"] {
        assert!(!file.contains(field), "defaults write nothing: {file}");
    }
    let mut steps = Vec::new();
    for (field, value, label) in [
        (Text::AudioDoppler, "1.5", Text::AudioDoppler),
        (Text::AudioOcclusion, "0.7", Text::AudioOcclusion),
    ] {
        steps.push(rig.editor.session.scene().clone());
        rig.type_in(field, value);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(rig.editor.session.history_label(true), Some(label.plain()));
    }
    let typed = source(&rig);
    assert_eq!((typed.doppler, typed.occlusion), (1.5, 0.7));
    assert_eq!(
        typed.occlusion_layers,
        u32::MAX,
        "every layer blocks at first"
    );

    // Default and Walls are listed, ticked; unnamed slots are not.
    assert!(blocking_tick(&rig.ctx, 0).is_some());
    assert!(blocking_tick(&rig.ctx, 5).is_none());
    steps.push(rig.editor.session.scene().clone());
    let id = blocking_tick(&rig.ctx, WALLS).expect("the Walls tick was drawn");
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert_eq!(source(&rig).occlusion_layers, !(1 << WALLS));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::AudioBlockingLayers.plain())
    );

    let file = saved(&mut rig);
    for written in [
        "\"doppler\": 1.5",
        "\"occlusion\": 0.7",
        "\"occlusion_layers\"",
    ] {
        assert!(file.contains(written), "{written}: {file}");
    }
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    for expected in steps.iter().rev() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
    assert_eq!(rig.editor.session.scene(), &untouched);
}

#[test]
fn sets_beat_is_one_undo_step_and_writes_nothing_when_off() {
    let mut rig = source_rig();
    let untouched = rig.editor.session.scene().clone();
    let before = saved(&mut rig);
    assert!(!before.contains("sets_beat"), "{before}");
    let id = component_field::test_field(&rig.ctx, Text::AudioSetsBeat).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert!(source(&rig).sets_beat);
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::AudioSetsBeat.plain())
    );
    assert!(saved(&mut rig).contains("\"sets_beat\": true"));
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );
    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &untouched);
    assert_eq!(saved(&mut rig), before);
}

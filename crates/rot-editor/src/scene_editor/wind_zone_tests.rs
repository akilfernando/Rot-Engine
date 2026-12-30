//! A Wind Zone in the Inspector and through `scene_components_edit`, and the
//! Wind of the bodies and particles it blows.
use super::Rig;
use crate::scene_editor::component_field;
use crate::scene_editor::component_inspector::AddComponent;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentSession};
use rot_scene::wind_zone::{WindShape, WindZone};
use serde_json::json;

fn rig(kind: AddComponent) -> Rig {
    Rig::new(|scene| {
        let part = kind.instance("part".into());
        scene.objects[0].components.push(part);
    })
}

fn kind(rig: &Rig) -> &Component {
    &rig.editor.session.scene().objects[0].components[0].kind
}

#[test]
fn each_field_is_one_undo_step_and_survives_reopening() {
    let mut rig = rig(AddComponent::WindZone);
    assert_eq!(*kind(&rig), Component::WindZone(WindZone::default()));
    let mut scenes = vec![rig.editor.session.scene().clone()];
    // A vector row's last field is Z.
    let typed = [
        (Text::ComponentSize, "3"),
        (Text::WindZoneStrength, "1.5"),
        (Text::WindZoneGusts, "0.75"),
        (Text::WindZoneSpeed, "2"),
        (Text::WindZoneFalloff, "0"),
    ];
    for (count, (field, value)) in typed.into_iter().enumerate() {
        rig.type_in(field, value);
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        let session = &rig.editor.session;
        assert_eq!(session.history_position(), (count + 1, count + 1));
        assert_eq!(session.history_label(true), Some(field.plain()));
        scenes.push(session.scene().clone());
    }
    let id = component_field::test_field(&rig.ctx, Text::WindZoneOutward).unwrap();
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Space);
    rig.frame(vec![]);
    assert_eq!(
        *kind(&rig),
        Component::WindZone(WindZone {
            size: [4.0, 4.0, 3.0],
            outward: true,
            strength: 1.5,
            gusts: 0.75,
            speed: 2.0,
            falloff: 0.0,
            ..WindZone::default()
        })
    );
    // A box has no Radius, and the whole scene has no edge.
    assert!(component_field::test_field(&rig.ctx, Text::WindZoneRadius).is_none());
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"wind_zone\""), "{saved}");
    let reopened = ComponentSession::open(&rig.editor.path).unwrap();
    assert_eq!(reopened.scene(), rig.editor.session.scene());
    for expected in scenes.iter().rev() {
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), expected);
    }
}

#[test]
fn a_body_and_a_particle_system_take_wind_from_the_inspector() {
    // A Particle System's Wind is in its Main section, closed at first.
    let open = |rig: &mut Rig| {
        let shapes = rig.frame(vec![]);
        let main = shapes.iter().find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.job.text == Text::ParticleMain.plain() => {
                Some(text.galley.rect.translate(text.pos.to_vec2()).center())
            }
            _ => None,
        });
        let pos = main.expect("the Main section");
        for pressed in [true, false] {
            rig.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        rig.frame(vec![]);
        rig.frame(vec![]);
    };
    for (component, closed) in [
        (AddComponent::RigidBody, false),
        (AddComponent::ParticleSystem, true),
    ] {
        let mut rig = rig(component);
        if closed {
            open(&mut rig);
        }
        let wind = |rig: &Rig| match kind(rig) {
            Component::RigidBody { wind, .. } => *wind,
            Component::ParticleSystem(system) => system.wind,
            _ => unreachable!(),
        };
        assert_eq!(wind(&rig), 0.0);
        let calm = serde_json::to_string(kind(&rig)).unwrap();
        assert!(!calm.contains("wind"), "{calm}");
        rig.type_in(Text::WindAmount, "2.5");
        rig.key(egui::Key::Enter);
        rig.frame(vec![]);
        assert_eq!(wind(&rig), 2.5);
        assert_eq!(rig.editor.session.history_position(), (1, 1));
        assert!(rig.editor.save());
        let reopened = ComponentSession::open(&rig.editor.path).unwrap();
        assert_eq!(reopened.scene(), rig.editor.session.scene());
    }
}

#[test]
fn mcp_writes_a_zone_reads_it_back_and_refuses_values_out_of_range() {
    let mut rig = rig(AddComponent::WindZone);
    let object = rig.editor.session.scene().objects[0].id.clone();
    let edit = |rig: &mut Rig, mut fields: serde_json::Value| {
        let revision = rig.editor.session.revision().to_string();
        let component = fields.as_object_mut().unwrap();
        component.insert("id".into(), json!("part"));
        component.insert("enabled".into(), json!(true));
        component.insert("type".into(), json!("wind_zone"));
        rig.editor.ai_command(
            "scene",
            "scene_components_edit",
            &json!({
                "expected_session_token":"scene","expected_revision":revision,
                "edits":[{"operation":"replace","object_id":object,"component":fields}]
            }),
        )
    };
    let before = rig.editor.session.scene().clone();
    for refused in [
        json!({"strength":-1.0}),
        json!({"strength":10.5}),
        json!({"gusts":1.5}),
        json!({"speed":11.0}),
        json!({"falloff":-0.1}),
        json!({"radius":0.0}),
        json!({"size":[1.0,1.0,0.0]}),
        json!({"shape":"cone"}),
        json!({"force":3.0}),
    ] {
        let reply = edit(&mut rig, refused.clone());
        assert_eq!(reply["ok"], false, "{refused}: {reply}");
        assert_eq!(rig.editor.session.scene(), &before);
    }
    let reply = edit(
        &mut rig,
        json!({"shape":"sphere","radius":3.5,"outward":true,"strength":2.0,"gusts":0.0}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(
        *kind(&rig),
        Component::WindZone(WindZone {
            shape: WindShape::Sphere,
            radius: 3.5,
            outward: true,
            strength: 2.0,
            gusts: 0.0,
            ..WindZone::default()
        })
    );
    let read = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":object,"component_id":"part"}),
    );
    assert_eq!(read["ok"], true, "{read}");
    let text = read.to_string();
    assert!(
        text.contains("\"radius\":3.5") && text.contains("sphere"),
        "{text}"
    );
}

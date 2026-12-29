//! A Mesh Renderer's Static flag in the Inspector and through
//! `scene_components_edit`: each change is one Undo step, it is saved only
//! when on, and a replace that leaves it out keeps it. The same for
//! Cross-Fade.
use super::Rig;
use crate::scene_editor::component_field;
use crate::strings::Text;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentInstance, ComponentSession, Geometry};
use serde_json::{json, Value};

fn mesh_rig() -> Rig {
    Rig::new(|scene| {
        scene.objects[0].components.push(ComponentInstance {
            id: "kit-mesh".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
    })
}

fn is_static(rig: &Rig) -> bool {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::MeshRenderer { is_static, .. } => *is_static,
        _ => unreachable!(),
    }
}

#[test]
fn ticking_static_is_one_undo_step_saved_only_when_on() {
    let mut rig = mesh_rig();
    let before = rig.editor.session.scene().clone();
    let tick = component_field::test_field(&rig.ctx, Text::MeshStatic).expect("Static is drawn");
    rig.ctx.memory_mut(|memory| memory.request_focus(tick));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert!(is_static(&rig));
    assert_eq!(rig.editor.session.history_position(), (1, 1));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::MeshStatic.plain())
    );
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"static\": true"), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );

    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(!saved.contains("\"static\""), "off is not written");
}

fn edit(rig: &mut Rig, component: Value) -> Value {
    let object = rig.editor.session.scene().objects[0].id.clone();
    let revision = rig.editor.session.revision().to_string();
    rig.editor.ai_command(
        "scene",
        "scene_components_edit",
        &json!({
            "expected_session_token":"scene","expected_revision":revision,
            "edits":[{"operation":"replace","object_id":object,"component":component}]
        }),
    )
}

#[test]
fn mcp_sets_static_and_a_replace_without_it_keeps_it() {
    let mut rig = mesh_rig();
    let before = rig.editor.session.scene().clone();
    let renderer = |extra: Value| {
        let mut component = json!({
            "id":"kit-mesh","enabled":true,"type":"mesh_renderer",
            "geometry":{"type":"cube"},"tint":[1,1,1,1]
        });
        component
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        component
    };
    let set = edit(&mut rig, renderer(json!({"static":true})));
    assert_eq!(set["ok"], true, "{set}");
    assert!(is_static(&rig));
    assert_eq!(rig.editor.session.history_position(), (1, 1));

    let tinted = edit(&mut rig, renderer(json!({"tint":[0.5,0.5,0.5,1]})));
    assert_eq!(tinted["ok"], true, "{tinted}");
    assert!(is_static(&rig), "an omitted static keeps the current value");

    let object = rig.editor.session.scene().objects[0].id.clone();
    let inspected = rig.editor.ai_command(
        "scene",
        "scene_components_inspect",
        &json!({"object_id":object,"component_id":"kit-mesh"}),
    );
    assert_eq!(inspected["result"]["component"]["static"], true);

    let cleared = edit(&mut rig, renderer(json!({"static":false})));
    assert_eq!(cleared["ok"], true, "{cleared}");
    assert!(!is_static(&rig));
    for _ in 0..3 {
        rig.editor.command(Action::Undo);
    }
    assert_eq!(rig.editor.session.scene(), &before);
}

#[test]
fn static_ticked_over_a_mixed_selection_sets_every_renderer_in_one_undo_step() {
    let mut rig = Rig::new(|scene| {
        for (index, is_static) in [(0, false), (1, true)] {
            scene.objects[index].components = vec![ComponentInstance {
                id: format!("kit-mesh-{index}"),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    tint: [1.0; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static,
                },
            }];
        }
    });
    rig.editor.selection = ["left".to_owned(), "center".to_owned()].into();
    rig.editor.rebuild_draft();
    rig.frame(vec![]);
    let before = rig.editor.session.scene().clone();
    let tick = component_field::test_field(&rig.ctx, Text::MeshStatic).expect("Static is drawn");
    rig.ctx.memory_mut(|memory| memory.request_focus(tick));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, Text::MeshStatic.plain(), |scene| {
        for object in &scene.objects[..2] {
            assert!(
                matches!(
                    object.components[0].kind,
                    Component::MeshRenderer {
                        is_static: true,
                        ..
                    }
                ),
                "{}",
                object.id
            );
        }
    });
}

fn cross_fade(rig: &Rig) -> bool {
    match &rig.editor.session.scene().objects[0].components[0].kind {
        Component::MeshRenderer { cross_fade, .. } => *cross_fade,
        _ => unreachable!(),
    }
}

/// Cross-Fade is offered once there are levels to fade between, as one Undo
/// step, and is saved only when on.
#[test]
fn cross_fade_is_offered_with_levels_and_saved_only_when_on() {
    let rig = mesh_rig();
    assert!(component_field::test_field(&rig.ctx, Text::MeshCrossFade).is_none());

    let mut rig = Rig::new(|scene| {
        scene.objects[0].components.push(ComponentInstance {
            id: "kit-mesh".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: vec![rot_scene::component_scene::MeshLodLevel {
                    screen_height: 0.5,
                    geometry: Geometry::Cube,
                }],
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        });
    });
    let before = rig.editor.session.scene().clone();
    let tick = component_field::test_field(&rig.ctx, Text::MeshCrossFade).expect("it is drawn");
    rig.ctx.memory_mut(|memory| memory.request_focus(tick));
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    assert!(cross_fade(&rig));
    assert_eq!(
        rig.editor.session.history_label(true),
        Some(Text::MeshCrossFade.plain())
    );
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(saved.contains("\"cross_fade\": true"), "{saved}");
    assert_eq!(
        ComponentSession::open(&rig.editor.path).unwrap().scene(),
        rig.editor.session.scene()
    );

    rig.editor.command(Action::Undo);
    assert_eq!(rig.editor.session.scene(), &before);
    assert!(rig.editor.save());
    let saved = std::fs::read_to_string(&rig.editor.path).unwrap();
    assert!(!saved.contains("cross_fade"), "off is not written");
}

#[test]
fn mcp_sets_cross_fade_and_a_replace_without_it_keeps_it() {
    let mut rig = mesh_rig();
    let renderer = |extra: Value| {
        let mut component = json!({
            "id":"kit-mesh","enabled":true,"type":"mesh_renderer",
            "geometry":{"type":"cube"},"tint":[1,1,1,1]
        });
        component
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        component
    };
    let set = edit(&mut rig, renderer(json!({"cross_fade":true})));
    assert_eq!(set["ok"], true, "{set}");
    assert!(cross_fade(&rig));
    let kept = edit(&mut rig, renderer(json!({"static":true})));
    assert_eq!(kept["ok"], true, "{kept}");
    assert!(cross_fade(&rig) && is_static(&rig));
    let cleared = edit(&mut rig, renderer(json!({"cross_fade":false})));
    assert_eq!(cleared["ok"], true, "{cleared}");
    assert!(!cross_fade(&rig) && is_static(&rig));
}

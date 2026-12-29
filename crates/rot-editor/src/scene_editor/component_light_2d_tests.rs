//! A Light 2D and the Lit switch in the Inspector, the Object menu and
//! through MCP.
use super::component_inspector_commit_tests::Rig;
use super::*;
use crate::workspace::Action;
use rot_scene::component_scene::{ComponentInstance, ComponentScene};
use rot_scene::light_2d::{Light2d, Light2dKind};
use rot_scene::sprite::SpriteRenderer;
use serde_json::json;

fn rig(kind: Component) -> Rig {
    let mut rig = Rig::new(|scene| {
        scene.objects[0].components.push(ComponentInstance {
            id: "part".into(),
            enabled: true,
            kind,
        })
    });
    // Sections open over a few frames.
    for _ in 0..3 {
        rig.frame(vec![]);
    }
    rig
}

fn light(scene: &ComponentScene) -> Light2d {
    match &scene.objects[0].components[0].kind {
        Component::Light2d(light) => light.clone(),
        other => panic!("not a light: {other:?}"),
    }
}

fn find(shape: &egui::Shape, text: &str, found: &mut Option<egui::Pos2>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| find(shape, text, found)),
        egui::Shape::Text(drawn) if drawn.galley.job.text == text => {
            *found = Some(drawn.pos + drawn.galley.rect.center().to_vec2());
        }
        _ => {}
    }
}

/// Where the last `text` is drawn.
fn drawn(rig: &mut Rig, text: &str) -> Option<egui::Pos2> {
    let mut found = None;
    for clipped in rig.frame(vec![]) {
        find(&clipped.shape, text, &mut found);
    }
    found
}

#[test]
fn a_typed_radius_and_a_layer_tick_are_one_undo_step_each() {
    let mut rig = rig(Component::Light2d(Light2d::default()));
    let before = rig.editor.session.scene().clone();
    rig.type_in(Text::Light2dOuterRadius, "2.5");
    rig.key(egui::Key::Enter);
    rig.frame(vec![]);
    rig.assert_change(before, Text::Light2dOuterRadius.plain(), |scene| {
        let expected = Light2d {
            outer_radius: 2.5,
            ..Light2d::default()
        };
        assert_eq!(light(scene), expected);
    });
    // A Global light has no radius to show.
    let global = Light2d {
        kind: Light2dKind::Global,
        ..Light2d::default()
    };
    let mut rig = self::rig(Component::Light2d(global));
    assert!(drawn(&mut rig, Text::Light2dOuterRadius.plain()).is_none());
    assert!(drawn(&mut rig, Text::Light2dMinOrder.plain()).is_some());
}

#[test]
fn a_lit_sprite_says_when_no_light_reaches_it() {
    let sprite = |lit| {
        Component::SpriteRenderer(SpriteRenderer {
            lit,
            sorting_order: 5,
            ..SpriteRenderer::default()
        })
    };
    let hint = Text::SpriteDarkHint.plain();
    assert!(drawn(&mut rig(sprite(false)), hint).is_none());
    let mut dark = rig(sprite(true));
    assert!(drawn(&mut dark, hint).is_some());
    for (light, reached) in [
        (Light2d::default(), true),
        (
            Light2d {
                max_order: 4,
                ..Light2d::default()
            },
            false,
        ),
        (
            Light2d {
                intensity: 0.0,
                ..Light2d::default()
            },
            false,
        ),
    ] {
        let mut lit = Rig::new(|scene| {
            for (index, kind) in [sprite(true), Component::Light2d(light)]
                .into_iter()
                .enumerate()
            {
                scene.objects[index].components.push(ComponentInstance {
                    id: format!("part-{index}"),
                    enabled: true,
                    kind,
                });
            }
        });
        for _ in 0..3 {
            lit.frame(vec![]);
        }
        assert_eq!(drawn(&mut lit, hint).is_none(), reached);
    }
}

#[test]
fn a_light_is_made_from_the_2d_menu_and_edited_through_mcp() {
    let mut rig = rig(Component::SpriteRenderer(SpriteRenderer::default()));
    let count = rig.editor.session.scene().objects.len();
    rig.editor.command(Action::CreateLight2d);
    let made = rig.editor.session.scene().objects.last().unwrap().clone();
    assert_eq!(made.name, "Light 2D");
    assert_eq!(made.components.len(), 1);
    assert_eq!(
        made.components[0].kind,
        Component::Light2d(Light2d::default())
    );
    let edit = |rig: &mut Rig, object: &str, component: serde_json::Value| {
        rig.editor.ai_command(
            "session",
            "scene_components_edit",
            &json!({
                "expected_session_token":"session",
                "expected_revision":rig.editor.session.revision().to_string(),
                "edits":[{"operation":"replace", "object_id":object, "component":component}],
            }),
        )
    };
    let id = made.components[0].id.clone();
    let torch = json!({"id":id, "enabled":true, "type":"light_2d", "color":[1.0,0.5,0.0],
        "angle":90, "min_order":-2, "max_order":2});
    let changed = edit(&mut rig, &made.id, torch);
    assert_eq!(changed["ok"], true, "{changed}");
    let owner = rig.editor.session.scene().objects[0].id.clone();
    let lit = json!({"id":"part", "enabled":true, "type":"sprite_renderer", "lit":true});
    let changed = edit(&mut rig, &owner, lit);
    assert_eq!(changed["ok"], true, "{changed}");
    let scene = rig.editor.session.scene();
    assert!(rot_scene::light_2d::is_lit(
        &scene.objects[0].components[0].kind
    ));
    let revision = rig.editor.session.revision();
    let bad = json!({"id":id, "enabled":true, "type":"light_2d", "inner_radius":9});
    let refused = edit(&mut rig, &made.id, bad);
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(rig.editor.session.revision(), revision);
    for _ in 0..3 {
        rig.editor.command(Action::Undo);
    }
    assert_eq!(rig.editor.session.scene().objects.len(), count);
}

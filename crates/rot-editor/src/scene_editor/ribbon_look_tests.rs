//! Width Curve and Use Gradient of the Line and Trail Renderers in the
//! Inspector: Undo steps, what they switch off, and Save.
use super::*;
use rot_scene::ribbon::{EndCap, LineRenderer, TrailRenderer};
use rot_scene::Gradient;

fn press(rig: &mut Rig, field: Text) {
    let id = component_field::test_field(&rig.ctx, field)
        .unwrap_or_else(|| panic!("Missing {}", field.plain()));
    rig.ctx.memory_mut(|memory| memory.request_focus(id));
    rig.frame(vec![]);
    rig.key(egui::Key::Enter);
    // The rows above the switch follow it a frame later.
    rig.frame(vec![]);
    rig.frame(vec![]);
}

fn enabled(rig: &Rig, field: Text) -> bool {
    let id = component_field::test_field(&rig.ctx, field).unwrap();
    rig.ctx.read_response(id).unwrap().enabled()
}

fn kind(rig: &Rig) -> Component {
    rig.editor.session.scene().objects[0].components[0]
        .kind
        .clone()
}

/// The start width, the curve's ends and the gradient of either ribbon.
fn look(rig: &Rig) -> (f32, Option<[f64; 2]>, Option<Gradient>) {
    let (start, curve, gradient) = match kind(rig) {
        Component::LineRenderer(line) => (line.start_width, line.width_curve, line.gradient),
        Component::TrailRenderer(trail) => (trail.start_width, trail.width_curve, trail.gradient),
        other => panic!("{other:?}"),
    };
    let ends = curve.map(|curve| [0.0, 1.0].map(|time| curve.evaluate(time)));
    (start, ends, gradient)
}

#[test]
fn width_curve_and_gradient_are_one_undo_step_each_and_save() {
    let (start_color, end_color) = ([1.0, 0.5, 0.0, 1.0], [0.0, 0.5, 1.0, 0.0]);
    let line = Component::LineRenderer(LineRenderer {
        start_width: 0.5,
        end_width: 0.25,
        start_color,
        end_color,
        ..Default::default()
    });
    let trail = Component::TrailRenderer(TrailRenderer {
        start_width: 0.5,
        end_width: 0.25,
        start_color,
        end_color,
        ..Default::default()
    });
    for ribbon in [line, trail] {
        let mut rig = Rig::new(|scene| {
            scene.objects[0].components.push(ComponentInstance {
                id: "ribbon".into(),
                enabled: true,
                kind: ribbon.clone(),
            });
        });
        assert!(enabled(&rig, Text::RibbonEndWidth));
        let mut history = vec![rig.editor.session.scene().clone()];

        press(&mut rig, Text::RibbonWidthCurve);
        assert_eq!(rig.editor.session.history_position(), (1, 1));
        assert_eq!(look(&rig), (0.5, Some([1.0, 0.5]), None), "as it looked");
        assert!(!enabled(&rig, Text::RibbonEndWidth));
        assert!(enabled(&rig, Text::RibbonStartWidth));
        history.push(rig.editor.session.scene().clone());

        press(&mut rig, Text::RibbonUseGradient);
        assert_eq!(rig.editor.session.history_position(), (2, 2));
        let gradient = Gradient::between(start_color, end_color);
        assert_eq!(look(&rig).2, Some(gradient.clone()), "as it looked");
        history.push(rig.editor.session.scene().clone());

        // The field is the card's: a stop added there is one step too.
        press(&mut rig, Text::Gradient);
        assert_eq!(rig.editor.session.history_position(), (2, 2), "only opens");
        press(&mut rig, Text::GradientAddColor);
        assert_eq!(rig.editor.session.history_position(), (3, 3));
        assert_eq!(
            rig.editor.session.history_label(true),
            Some(Text::Gradient.plain())
        );
        let stops = look(&rig).2.unwrap();
        assert_eq!(stops.colors.len(), 3);
        assert_eq!(stops.alphas, gradient.alphas);

        let shown = rig.editor.session.scene().clone();
        assert!(rig.editor.save());
        let reopened = ComponentSession::open(&rig.editor.path).unwrap();
        assert_eq!(reopened.scene(), &shown);

        while let Some(expected) = history.pop() {
            rig.editor.command(Action::Undo);
            assert_eq!(rig.editor.session.scene(), &expected);
        }
        rig.frame(vec![]);
        // On and off again leaves nothing behind.
        for field in [Text::RibbonWidthCurve, Text::RibbonUseGradient] {
            press(&mut rig, field);
            press(&mut rig, field);
        }
        assert_eq!(kind(&rig), ribbon);
    }
}

/// Widths a curve cannot multiply Start Width to stay as saved, and the
/// Inspector says so.
#[test]
fn a_width_curve_never_changes_the_saved_widths() {
    let says = |rig: &mut Rig, text: Text| {
        rig.frame(vec![]).iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(shown)
                if shown.galley.job.text.contains(text.plain()))
        })
    };
    let (none, over) = (Text::RibbonWidthCurveNoStart, Text::RibbonWidthCurveCapped);
    for (start_width, end_width, ends, note) in [
        (0.0, 1.0, [0.0, 1.0], Some(none)),
        (0.0, 0.0, [1.0, 1.0], Some(none)),
        (0.001, 10.0, [1.0, 1_000.0], Some(over)),
        (0.5, 0.25, [1.0, 0.5], None),
    ] {
        let line = Component::LineRenderer(LineRenderer {
            start_width,
            end_width,
            ..Default::default()
        });
        let trail = Component::TrailRenderer(TrailRenderer {
            start_width,
            end_width,
            ..Default::default()
        });
        for ribbon in [line, trail] {
            let mut rig = Rig::new(|scene| {
                scene.objects[0].components.push(ComponentInstance {
                    id: "ribbon".into(),
                    enabled: true,
                    kind: ribbon.clone(),
                });
            });
            press(&mut rig, Text::RibbonWidthCurve);
            assert_eq!(look(&rig), (start_width, Some(ends), None));
            for text in [none, over] {
                assert_eq!(says(&mut rig, text), note == Some(text), "{start_width}");
            }
            press(&mut rig, Text::RibbonWidthCurve);
            assert_eq!(kind(&rig), ribbon, "both widths are as they were");
            assert!(!says(&mut rig, none) && !says(&mut rig, over));
            assert!(rig.editor.save());
            let reopened = ComponentSession::open(&rig.editor.path).unwrap();
            assert_eq!(reopened.scene().objects[0].components[0].kind, ribbon);
        }
    }
}

/// Clicks the last text drawn that says `label`: a list is over the rest.
fn click(rig: &mut Rig, label: &str) {
    let shapes = rig.frame(vec![]);
    let at = shapes.iter().rev().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.job.text == label => {
            Some(text.galley.rect.translate(text.pos.to_vec2()).center())
        }
        _ => None,
    });
    let pos = at.unwrap_or_else(|| panic!("no {label}"));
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
}

#[test]
fn texture_settings_show_with_a_texture_and_are_one_undo_step_each() {
    let texture = Some("rope".to_owned());
    let line = Component::LineRenderer(LineRenderer {
        texture: texture.clone(),
        ..Default::default()
    });
    let trail = Component::TrailRenderer(TrailRenderer {
        texture,
        ..Default::default()
    });
    for ribbon in [line, trail] {
        let mut rig = Rig::new(|scene| {
            scene.objects[0].components.push(ComponentInstance {
                id: "ribbon".into(),
                enabled: true,
                kind: ribbon.clone(),
            });
        });
        let settings = |rig: &Rig| {
            let shown = match kind(rig) {
                Component::LineRenderer(line) => serde_json::to_value(line),
                Component::TrailRenderer(trail) => serde_json::to_value(trail),
                other => panic!("{other:?}"),
            };
            let shown = shown.unwrap();
            ["texture", "texture_mode", "tile_length", "scroll"].map(|key| shown[key].clone())
        };
        let shown = |rig: &Rig, field| component_field::test_field(&rig.ctx, field).is_some();
        let none = serde_json::Value::Null;
        let mut history = vec![rig.editor.session.scene().clone()];
        assert!(!shown(&rig, Text::RibbonTileLength), "only for Tile");

        click(&mut rig, Text::RibbonStretch.plain());
        click(&mut rig, Text::RibbonTile.plain());
        assert_eq!(rig.editor.session.history_position(), (1, 1));
        let label = rig.editor.session.history_label(true);
        assert_eq!(label, Some(Text::RibbonTextureMode.plain()));
        history.push(rig.editor.session.scene().clone());
        for (count, (field, value)) in [(Text::RibbonTileLength, "0.5"), (Text::RibbonScroll, "-2")]
            .into_iter()
            .enumerate()
        {
            rig.type_in(field, value);
            rig.key(egui::Key::Enter);
            rig.frame(vec![]);
            let position = rig.editor.session.history_position();
            assert_eq!(position, (count + 2, count + 2));
            history.push(rig.editor.session.scene().clone());
        }
        let set: [serde_json::Value; 4] = ["rope".into(), "tile".into(), 0.5.into(), (-2.0).into()];
        assert_eq!(settings(&rig), set);
        let saved = rig.editor.session.scene().clone();
        assert!(rig.editor.save());
        let reopened = ComponentSession::open(&rig.editor.path).unwrap();
        assert_eq!(reopened.scene(), &saved);

        // Without its texture the settings wait, out of sight.
        click(&mut rig, "rope");
        click(&mut rig, Text::UiNoTexture.plain());
        assert_eq!(rig.editor.session.history_position(), (4, 4));
        assert_eq!(settings(&rig)[0], none);
        assert_eq!(settings(&rig)[2], 0.5);
        rig.frame(vec![]);
        while let Some(expected) = history.pop() {
            rig.editor.command(Action::Undo);
            assert_eq!(rig.editor.session.scene(), &expected);
        }
        assert_eq!(kind(&rig), ribbon);
    }
}

#[test]
fn a_ribbons_texture_is_listed_among_its_uses() {
    let mut rig = Rig::new(|scene| {
        let texture = Some("rope".to_owned());
        let line = LineRenderer {
            texture: texture.clone(),
            ..Default::default()
        };
        let trail = TrailRenderer {
            texture,
            ..Default::default()
        };
        let kinds = [
            Component::LineRenderer(line),
            Component::TrailRenderer(trail),
        ];
        for (id, kind) in ["line", "trail"].into_iter().zip(kinds) {
            scene.objects[0].components.push(ComponentInstance {
                id: id.into(),
                enabled: true,
                kind,
            });
        }
    });
    let asked = serde_json::json!({"usage_asset_id": "rope"});
    let answer = rig.editor.ai_command("scene", "asset_inspect", &asked);
    let uses = answer["result"]["uses"].as_array().expect("uses");
    let slots: Vec<_> = uses.iter().map(|one| one["slot"].clone()).collect();
    assert_eq!(slots, ["line_renderer", "trail_renderer"], "{answer}");
}

#[test]
fn loop_and_end_cap_are_one_undo_step_each_and_save() {
    let ribbons = [
        Component::LineRenderer(LineRenderer::default()),
        Component::TrailRenderer(TrailRenderer::default()),
    ];
    for ribbon in ribbons {
        let mut rig = Rig::new(|scene| {
            scene.objects[0].components.push(ComponentInstance {
                id: "ribbon".into(),
                enabled: true,
                kind: ribbon.clone(),
            });
        });
        let before = rig.editor.session.scene().clone();
        click(&mut rig, Text::RibbonFlat.plain());
        click(&mut rig, Text::RibbonRound.plain());
        assert_eq!(rig.editor.session.history_position(), (1, 1));
        let label = rig.editor.session.history_label(true);
        assert_eq!(label, Some(Text::RibbonEndCap.plain()));
        let rounded = rig.editor.session.scene().clone();
        let is_line = matches!(ribbon, Component::LineRenderer(_));
        let field = component_field::test_field(&rig.ctx, Text::LineLoop);
        assert_eq!(field.is_some(), is_line, "a trail has no Loop");
        if is_line {
            press(&mut rig, Text::LineLoop);
            assert_eq!(rig.editor.session.history_position(), (2, 2));
            // Two points make no loop, so there are ends to shape.
            click(&mut rig, Text::RibbonRound.plain());
            click(&mut rig, Text::RibbonFlat.plain());
            assert_eq!(rig.editor.session.history_position(), (3, 3));
            rig.editor.command(Action::Undo);
            rig.frame(vec![]);
            press(&mut rig, Text::LineAddPoint);
            assert_eq!(rig.editor.session.history_position(), (3, 3));
            // The ends met: the list no longer opens.
            click(&mut rig, Text::RibbonRound.plain());
            let shapes = rig.frame(vec![]);
            assert!(!shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.job.text == Text::RibbonFlat.plain())));
        }
        match kind(&rig) {
            Component::LineRenderer(line) => {
                assert_eq!((line.looped, line.end_cap), (true, EndCap::Round));
            }
            Component::TrailRenderer(trail) => assert_eq!(trail.end_cap, EndCap::Round),
            other => panic!("{other:?}"),
        }
        let shown = rig.editor.session.scene().clone();
        assert!(rig.editor.save());
        let reopened = ComponentSession::open(&rig.editor.path).unwrap();
        assert_eq!(reopened.scene(), &shown);
        if is_line {
            // The point and Loop.
            rig.editor.command(Action::Undo);
            rig.editor.command(Action::Undo);
        }
        assert_eq!(rig.editor.session.scene(), &rounded);
        rig.editor.command(Action::Undo);
        assert_eq!(rig.editor.session.scene(), &before);
    }
}

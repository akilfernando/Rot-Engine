//! Width Curve and Use Gradient of the Line and Trail Renderers in the
//! Inspector: Undo steps, what they switch off, and Save.
use super::*;
use rot_scene::ribbon::{LineRenderer, TrailRenderer};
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

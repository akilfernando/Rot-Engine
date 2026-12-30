//! What a Behavior Tree senses, for the views: each Can See node's reach
//! about its agent and, in Play, the places Find Spot last looked at.
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::Arc;

use super::Outline;
use crate::behavior_worker::Frame;
use crate::ui_kit::palette::Palette;
use glam::{DMat4, DVec3};
use rot_behavior::SpotReport;
use rot_scene::behavior_tree::{BehaviorTree, BtNode, FULL_ANGLE};
use rot_scene::component_scene::Component;
use rot_scene::debug_draw::{DebugShape, DebugShapeKind};
use rot_scene::SceneDrawFrame;

/// One Can See node's distance, angle and eye height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::scene_editor) struct Sight {
    distance: f64,
    angle: f64,
    eye_height: f64,
}

/// The Play frame with what the selected agents see and the spots they last
/// looked at added as debug shapes, as `host.debug` draws; otherwise the
/// frame as it is.
pub(in crate::scene_editor::component_workspace) fn with_agents<'a>(
    draw: Cow<'a, SceneDrawFrame>,
    frame: Option<&Frame>,
    selection: &HashSet<String>,
    palette: &Palette,
) -> Cow<'a, SceneDrawFrame> {
    let mut added = Vec::new();
    if let Some((frame, scene, worlds)) =
        frame.filter(|_| !selection.is_empty()).and_then(|frame| {
            let scene = frame.component_scene.as_ref()?;
            Some((frame, scene, frame.component_world_matrices.as_ref()?))
        })
    {
        for (object, world) in scene.objects.iter().zip(worlds.iter()) {
            if !selection.contains(&object.id) {
                continue;
            }
            for component in object.components.iter().filter(|part| part.enabled) {
                let Component::BehaviorTree(tree) = &component.kind else {
                    continue;
                };
                sight_shapes(palette, tree, *world, &mut added);
                for (_, report) in frame
                    .behavior_tree_state(&component.id)
                    .map_or(&[][..], |state| state.spots.as_slice())
                {
                    spot_shapes(palette, report, &mut added);
                }
            }
        }
    }
    if added.is_empty() {
        return draw;
    }
    let mut owned = draw.into_owned();
    let mut shapes = owned
        .debug_shapes()
        .map(|shapes| (**shapes).clone())
        .unwrap_or_default();
    shapes.shapes.append(&mut added);
    owned.set_debug_shapes(Some(Arc::new(shapes)));
    Cow::Owned(owned)
}

fn shape(kind: DebugShapeKind, color: eframe::egui::Color32) -> DebugShape {
    DebugShape {
        kind,
        color: color.to_normalized_gamma_f32(),
        depth_test: false,
    }
}

fn sight_shapes(palette: &Palette, tree: &BehaviorTree, world: DMat4, out: &mut Vec<DebugShape>) {
    for outline in sights(tree) {
        let Outline::Sight(sight) = outline else {
            continue;
        };
        out.extend(sight.lines(world).into_iter().map(|(from, to)| {
            shape(
                DebugShapeKind::Line {
                    from: from.as_vec3().to_array(),
                    to: to.as_vec3().to_array(),
                },
                palette.accent,
            )
        }));
    }
}

/// A sphere at each place with its score over it; the stored one is larger,
/// and places that failed a rule are faint and have no score.
fn spot_shapes(palette: &Palette, report: &SpotReport, out: &mut Vec<DebugShape>) {
    for (index, candidate) in report.candidates.iter().enumerate() {
        let [x, y, z] = candidate.position.map(|axis| axis as f32);
        let best = report.best == Some(index);
        let color = match candidate.score {
            _ if best => palette.success,
            Some(_) => palette.text,
            None => palette.text.gamma_multiply(0.35),
        };
        out.push(shape(
            DebugShapeKind::Sphere {
                center: [x, y + 0.05, z],
                radius: if best { 0.3 } else { 0.08 },
            },
            color,
        ));
        if let Some(score) = candidate.score {
            out.push(shape(
                DebugShapeKind::Text {
                    position: [x, y + if best { 0.65 } else { 0.35 }, z],
                    text: format!("{score:.2}").into(),
                },
                color,
            ));
        }
    }
}

/// The tree's Can See nodes, one outline for each different setting.
pub(super) fn sights(tree: &BehaviorTree) -> impl Iterator<Item = Outline> {
    let mut sights: Vec<Sight> = Vec::new();
    tree.root.walk("root", 1, &mut |node, _, _| {
        if let BtNode::CanSee {
            distance,
            angle,
            eye_height,
            ..
        } = node
        {
            let sight = Sight {
                distance: *distance,
                angle: *angle,
                eye_height: *eye_height,
            };
            if !sights.contains(&sight) {
                sights.push(sight);
            }
        }
    });
    sights.into_iter().map(Outline::Sight)
}

impl Sight {
    /// The wedge on the ground plane at the eye, or a circle for all round,
    /// for an agent with this world matrix. Neither tilts nor scales with
    /// the agent, as Can See does not. Nothing for a cone with no forward
    /// on the ground.
    pub(super) fn lines(&self, world: DMat4) -> Vec<(DVec3, DVec3)> {
        const STEP_DEGREES: f64 = 7.5;
        let eye = world.w_axis.truncate() + DVec3::Y * self.eye_height;
        let axis = world.z_axis.truncate();
        let forward = DVec3::new(axis.x, 0.0, axis.z).normalize_or_zero();
        let round = self.angle >= FULL_ANGLE;
        if forward == DVec3::ZERO && !round {
            return Vec::new();
        }
        let forward = if forward == DVec3::ZERO {
            DVec3::Z
        } else {
            forward
        };
        let side = DVec3::Y.cross(forward);
        let toward = |degrees: f64| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            eye + (forward * cos + side * sin) * self.distance
        };
        let steps = (self.angle / STEP_DEGREES).ceil().max(1.0) as u32;
        let at = |step: u32| toward(self.angle * (f64::from(step) / f64::from(steps) - 0.5));
        let mut lines: Vec<_> = (0..steps).map(|step| (at(step), at(step + 1))).collect();
        if !round {
            lines.extend([(eye, at(0)), (eye, at(steps))]);
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(nodes: serde_json::Value) -> BehaviorTree {
        serde_json::from_value(serde_json::json!({
            "root": {"type": "selector", "children": nodes}
        }))
        .unwrap()
    }

    fn only(nodes: serde_json::Value) -> Sight {
        let outlines: Vec<_> = sights(&tree(nodes)).collect();
        match outlines.as_slice() {
            [Outline::Sight(sight)] => *sight,
            _ => panic!("expected one outline"),
        }
    }

    #[test]
    fn a_can_see_cone_is_drawn_from_the_eye_about_forward_whatever_the_scale() {
        let sight = only(serde_json::json!([
            {"type": "can_see", "tag": "a", "distance": 4.0, "angle": 90.0, "eye_height": 1.5},
            {"type": "can_see", "tag": "b", "distance": 4.0, "angle": 90.0, "eye_height": 1.5},
            {"type": "wait", "seconds": 1.0}
        ]));
        // Turned a quarter to the left, facing +X, and twice as large.
        let world = DMat4::from_translation(DVec3::new(1.0, 2.0, 3.0))
            * DMat4::from_rotation_y(std::f64::consts::FRAC_PI_2)
            * DMat4::from_scale(DVec3::splat(2.0));
        let eye = DVec3::new(1.0, 3.5, 3.0);
        let lines = sight.lines(world);
        let sides: Vec<_> = lines.iter().filter(|(from, _)| *from == eye).collect();
        assert_eq!(sides.len(), 2, "a line to each end of the arc");
        for (from, to) in &lines {
            for point in [from, to].into_iter().filter(|point| **point != eye) {
                let out = *point - eye;
                assert!((out.length() - 4.0).abs() < 1e-9, "{point}");
                assert!(out.y.abs() < 1e-9 && out.x >= 4.0 * 0.5_f64.sqrt() - 1e-9);
            }
        }
    }

    #[test]
    fn spots_are_drawn_with_their_scores_and_the_stored_one_larger() {
        let palette = &crate::ui_kit::palette::DARK;
        let candidate = |x, score| rot_behavior::SpotCandidate {
            position: [x, 0.0, 0.0],
            score,
        };
        let report = SpotReport {
            candidates: vec![
                candidate(0.0, Some(0.25)),
                candidate(1.0, None),
                candidate(2.0, Some(1.5)),
            ],
            best: Some(2),
        };
        let mut drawn = Vec::new();
        spot_shapes(palette, &report, &mut drawn);
        let described: Vec<_> = drawn
            .iter()
            .map(|shape| match &shape.kind {
                DebugShapeKind::Sphere { center, radius } => format!("{} {radius}", center[0]),
                DebugShapeKind::Text { position, text } => format!("{} {text}", position[0]),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(described, ["0 0.08", "0 0.25", "1 0.08", "2 0.3", "2 1.50"]);
        assert_eq!(drawn[3].color, palette.success.to_normalized_gamma_f32());
    }

    #[test]
    fn all_round_is_a_circle_and_a_different_setting_is_another_outline() {
        let sight = only(serde_json::json!([
            {"type": "can_see", "tag": "a", "distance": 2.0}
        ]));
        let lines = sight.lines(DMat4::IDENTITY);
        assert!(lines
            .iter()
            .all(|(from, to)| [from, to].iter().all(|p| (p.length() - 2.0).abs() < 1e-9)));
        assert!(lines[0].0.distance(lines.last().unwrap().1) < 1e-9);
        let both = tree(serde_json::json!([
            {"type": "can_see", "tag": "a", "distance": 2.0},
            {"type": "can_see", "tag": "a", "distance": 2.0, "angle": 60.0}
        ]));
        assert_eq!(sights(&both).count(), 2);
        assert_eq!(sights(&BehaviorTree::default()).count(), 0);
    }
}

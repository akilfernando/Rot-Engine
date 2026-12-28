//! What a Behavior Tree sees, for the Scene view: each Can See node's
//! reach about its agent.
use super::Outline;
use glam::{DMat4, DVec3};
use rot_scene::behavior_tree::{BehaviorTree, BtNode, FULL_ANGLE};

/// One Can See node's distance, angle and eye height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Sight {
    distance: f64,
    angle: f64,
    eye_height: f64,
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

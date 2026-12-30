//! Painting a rig's weights with a round brush.
use super::{thousandths, weights, Rig2d};
use serde::{Deserialize, Serialize};

/// What a brush does to the points under it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RigBrushMode {
    /// They follow the bone more.
    #[default]
    Add,
    /// They follow the bone less, and their other bones more.
    Subtract,
    /// They follow all bones as the points around them do.
    Smooth,
}

/// One press of a brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RigBrush {
    pub bone: usize,
    pub mode: RigBrushMode,
    /// In pixels of the rig's rectangle.
    pub center: [f32; 2],
    pub radius: f32,
    /// 0 to 1: how much of the way a point in the middle goes.
    pub strength: f32,
}

impl Rig2d {
    /// Press a brush once, fading from its middle to its edge. True when a
    /// weight changed.
    pub fn paint_weights(&mut self, brush: &RigBrush) -> bool {
        let sound = brush.radius > 0.0
            && brush.radius.is_finite()
            && brush.strength > 0.0
            && brush.center.iter().all(|side| side.is_finite());
        if !sound || brush.bone >= self.bones.len() {
            return false;
        }
        let count = self.bones.len();
        let row = |shares: &[(u32, f32)]| {
            let mut row = vec![0.0_f64; count];
            for &(bone, share) in shares {
                row[bone as usize] = f64::from(share);
            }
            row
        };
        let mut painted = Vec::new();
        for (index, &[x, y]) in self.points.iter().enumerate() {
            let (dx, dy) = (
                f64::from(x) - f64::from(brush.center[0]),
                f64::from(y) - f64::from(brush.center[1]),
            );
            let away = (dx * dx + dy * dy).sqrt() / f64::from(brush.radius);
            if away >= 1.0 {
                continue;
            }
            let pull = f64::from(brush.strength.min(1.0)) * (1.0 - away * away);
            let mut shares = row(&self.weights[index]);
            let held = shares[brush.bone];
            match brush.mode {
                RigBrushMode::Add => {
                    shares.iter_mut().for_each(|share| *share *= 1.0 - pull);
                    shares[brush.bone] += pull;
                }
                RigBrushMode::Subtract => {
                    let rest = 1.0 - held;
                    let less = held * (1.0 - pull);
                    if rest > 1e-6 {
                        let more = (1.0 - less) / rest;
                        shares.iter_mut().for_each(|share| *share *= more);
                    } else if let Some(other) = self.other_bone(index, brush.bone) {
                        shares[other] = held - less;
                    } else {
                        continue;
                    }
                    shares[brush.bone] = less;
                }
                RigBrushMode::Smooth => {
                    let mut around = vec![0.0_f64; count];
                    let mut sides = 0.0;
                    for corners in &self.triangles {
                        if !corners.contains(&(index as u32)) {
                            continue;
                        }
                        for &corner in corners.iter().filter(|&&corner| corner != index as u32) {
                            sides += 1.0;
                            for &(bone, share) in &self.weights[corner as usize] {
                                around[bone as usize] += f64::from(share);
                            }
                        }
                    }
                    if sides == 0.0 {
                        continue;
                    }
                    for (share, around) in shares.iter_mut().zip(around) {
                        *share += (around / sides - *share) * pull;
                    }
                }
            }
            let mut held: Vec<(u32, f64)> = (shares.into_iter().enumerate())
                .filter(|&(_, share)| share >= 0.0005)
                .map(|(bone, share)| (bone as u32, share))
                .collect();
            let new = thousandths(&mut held);
            if new != self.weights[index] {
                painted.push((index, new));
            }
        }
        let changed = !painted.is_empty();
        for (index, shares) in painted {
            self.weights[index] = shares;
        }
        changed
    }

    /// The bone a point goes to when it stops following its only one.
    fn other_bone(&self, index: usize, not: usize) -> Option<usize> {
        if let Some(parent) = self.parents()[not] {
            return Some(parent);
        }
        weights::nearest_bone(self, index, Some(not))
    }
}

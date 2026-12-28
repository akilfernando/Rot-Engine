//! Find Spot: score points on the ground about an agent and store the best.
//!
//! The points come from `host.nav.sample` in a fixed order. Each rule adds
//! its weight times a value from 0 to 1, sight rules before distances and
//! otherwise as listed, using only sums, products, quotients and square
//! roots; the highest score wins and the earlier point wins a tie, so every
//! machine picks the same.
use std::sync::Arc;

use glam::DVec3;
use rot_scene::behavior_tree::{SpotPrefer, SpotRule};

use super::{Running, Status, Value, Walk};
use crate::navigation::QuerySkipped;

/// What one ray counts as against the navigation budget, in cells.
const RAY_COST: usize = 64;

/// A Find Spot node's settings as Play uses them.
#[derive(Clone, Debug)]
pub(super) struct Finder {
    /// The vector key that receives the spot.
    pub(super) key: usize,
    pub(super) radius: f64,
    pub(super) count: usize,
    pub(super) interval: f64,
    pub(super) rules: Vec<Rule>,
    /// The node's place among the tree's Find Spot nodes.
    pub(super) slot: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Rule {
    /// Distance to the agent, or to the nearest object with a tag.
    Distance {
        tag: Option<usize>,
        far: bool,
        weight: f64,
    },
    /// Whether the nearest object with the tag has a clear line to the spot.
    Sight {
        tag: usize,
        visible: bool,
        weight: f64,
        required: bool,
    },
}

impl Rule {
    pub(super) fn new(rule: &SpotRule, mut tag: impl FnMut(&str) -> usize) -> Self {
        match rule {
            SpotRule::AgentDistance { prefer, weight } => Self::Distance {
                tag: None,
                far: *prefer == SpotPrefer::Far,
                weight: *weight,
            },
            SpotRule::TagDistance {
                tag: name,
                prefer,
                weight,
            } => Self::Distance {
                tag: Some(tag(name)),
                far: *prefer == SpotPrefer::Far,
                weight: *weight,
            },
            SpotRule::HiddenFrom {
                tag: name,
                weight,
                required,
            } => Self::Sight {
                tag: tag(name),
                visible: false,
                weight: *weight,
                required: *required,
            },
            SpotRule::VisibleTo {
                tag: name,
                weight,
                required,
            } => Self::Sight {
                tag: tag(name),
                visible: true,
                weight: *weight,
                required: *required,
            },
        }
    }
}

/// One point a Find Spot node looked at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpotCandidate {
    /// On the ground.
    pub position: [f64; 3],
    /// `None` when it failed a required rule.
    pub score: Option<f64>,
}

/// What a Find Spot node last found: its points, nearest the agent first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpotReport {
    pub candidates: Vec<SpotCandidate>,
    /// The candidate it stored, or `None` when none passed.
    pub best: Option<usize>,
}

/// A Find Spot node's last answer, kept for its Interval.
#[derive(Clone, Debug)]
pub(super) struct Spot {
    at: f64,
    pub(super) report: Arc<SpotReport>,
}

impl<E, P> Walk<'_, '_, E, P>
where
    E: Fn(usize) -> bool,
    P: Fn(usize) -> DVec3,
{
    pub(super) fn find_spot(&mut self, index: usize, finder: &Finder) -> Status {
        let time = self.tick.time;
        let last = self.memory.spots[finder.slot].as_ref();
        if last.is_none_or(|last| time - last.at >= finder.interval - 1e-9) {
            match self.score_spots(finder) {
                Ok(report) => {
                    self.memory.spots[finder.slot] = Some(Spot {
                        at: time,
                        report: Arc::new(report),
                    });
                    self.remembered = true;
                }
                // Nothing was looked at; ask again next tick.
                Err(QuerySkipped::Budget | QuerySkipped::NotReady) => {
                    self.next = Some(Running {
                        node: index,
                        since: time,
                        goal: None,
                    });
                    return Status::Running;
                }
                Err(skipped @ QuerySkipped::Sizes) => {
                    self.log(index, format!("Find Spot failed: {}.", skipped.reason()));
                    return Status::Failure;
                }
            }
        }
        let found = self.memory.spots[finder.slot].as_ref().and_then(|spot| {
            let report = &spot.report;
            report.best.map(|best| report.candidates[best].position)
        });
        match found {
            Some(position) => {
                self.set(finder.key, Some(Value::Vector(position.into())));
                Status::Success
            }
            None => Status::Failure,
        }
    }

    fn score_spots(&self, finder: &Finder) -> Result<SpotReport, QuerySkipped> {
        let sights = finder
            .rules
            .iter()
            .filter(|rule| matches!(rule, Rule::Sight { .. }))
            .count();
        let sample = self.tick.queries.sample(
            self.origin.to_array(),
            finder.radius,
            finder.count,
            sights * RAY_COST,
            &self.tree.nav_agent,
        )?;
        let points = sample.points;
        // The agent's position is as far above the ground at every point.
        let above = self.origin.y - sample.ground;
        // Each rule's value for each point; `None` for one it leaves out.
        let mut scores: Vec<Option<f64>> = vec![Some(0.0); points.len()];
        let at = |point: &[f64; 3]| DVec3::from_array(*point) + DVec3::Y * above;
        for rule in &finder.rules {
            let Rule::Sight {
                tag,
                visible,
                weight,
                required,
            } = *rule
            else {
                continue;
            };
            let target = self.nearest(tag);
            for (point, score) in points.iter().zip(&mut scores) {
                let Some(total) = score else {
                    continue;
                };
                let seen = target
                    .is_some_and(|(target, place, _)| self.visible(at(point), target, place, None));
                if seen == visible {
                    *total += weight;
                } else if required {
                    *score = None;
                }
            }
        }
        for rule in &finder.rules {
            let Rule::Distance { tag, far, weight } = *rule else {
                continue;
            };
            let from = match tag {
                None => Some(self.origin),
                Some(tag) => self.nearest(tag).map(|(_, place, _)| place),
            };
            // With no such object every point is as good.
            let Some(from) = from else {
                continue;
            };
            let distance = |point: &[f64; 3]| at(point).distance(from);
            let (mut least, mut most) = (f64::INFINITY, 0.0_f64);
            for (point, _) in points
                .iter()
                .zip(&scores)
                .filter(|(_, score)| score.is_some())
            {
                let distance = distance(point);
                least = least.min(distance);
                most = most.max(distance);
            }
            let span = most - least;
            if span.is_nan() || span <= 0.0 {
                continue;
            }
            for (point, score) in points.iter().zip(&mut scores) {
                if let Some(total) = score {
                    let share = (distance(point) - least) / span;
                    *total += weight * if far { share } else { 1.0 - share };
                }
            }
        }
        let mut best: Option<(usize, f64)> = None;
        for (index, score) in scores.iter().enumerate() {
            if let Some(score) = *score {
                if best.is_none_or(|(_, highest)| score > highest) {
                    best = Some((index, score));
                }
            }
        }
        Ok(SpotReport {
            candidates: points
                .into_iter()
                .zip(scores)
                .map(|(position, score)| SpotCandidate { position, score })
                .collect(),
            best: best.map(|(index, _)| index),
        })
    }
}

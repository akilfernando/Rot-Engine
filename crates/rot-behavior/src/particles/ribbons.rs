//! Line Renderers and Trail Renderers in Play: their script overrides and
//! the ribbons they add to each published particle frame.
use super::{Action, Command};
use glam::DMat4;
use rot_scene::{
    component_scene::ObjectNode,
    particles::ParticleFrame,
    ribbon::{push_ribbon_system, LineRenderer, RibbonPoint, MAX_RIBBONS},
};
use std::{collections::BTreeMap, sync::Arc};

/// What scripts read back: lines whose points a script replaced, by
/// component ID, with their point count.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RibbonStates {
    pub(crate) line_points: BTreeMap<String, usize>,
}

#[derive(Clone, Debug)]
struct Line {
    authored: LineRenderer,
    /// Points a script set, until the line is edited.
    points: Option<Vec<[f32; 3]>>,
}

#[derive(Clone, Debug)]
enum Kind {
    Line(Line),
}

#[derive(Clone, Debug)]
struct Ribbon {
    id: String,
    owner: usize,
    owner_id: Arc<str>,
    kind: Kind,
}

/// Every ribbon of the running scene, in object order.
#[derive(Clone, Debug, Default)]
pub(super) struct Ribbons {
    ribbons: Vec<Ribbon>,
    /// Ribbons left out beyond [`MAX_RIBBONS`] at the last sync.
    over: usize,
    warned: bool,
    states: Option<Arc<RibbonStates>>,
    points: Vec<RibbonPoint>,
}

/// Collects the ribbons of one sync, keeping what scripts set on retained ones.
pub(super) struct Sync {
    previous: BTreeMap<String, Ribbon>,
    next: Vec<Ribbon>,
    over: usize,
}

impl Ribbons {
    pub(super) fn is_empty(&self) -> bool {
        self.ribbons.is_empty()
    }

    pub(super) fn states(&self) -> Option<Arc<RibbonStates>> {
        self.states.clone()
    }

    pub(super) fn begin_sync(&mut self) -> Sync {
        Sync {
            previous: std::mem::take(&mut self.ribbons)
                .into_iter()
                .map(|ribbon| (ribbon.id.clone(), ribbon))
                .collect(),
            next: Vec::new(),
            over: 0,
        }
    }

    pub(super) fn finish_sync(&mut self, sync: Sync) {
        self.ribbons = sync.next;
        self.over = sync.over;
        self.refresh_states();
    }

    /// One Console warning the first time a scene has more ribbons than drawn.
    pub(super) fn take_warning(&mut self) -> Option<String> {
        (self.over > 0 && !self.warned).then(|| {
            self.warned = true;
            format!(
                "Only the first {MAX_RIBBONS} Line and Trail Renderers in object order are \
                 drawn; {} more are not.",
                self.over
            )
        })
    }

    /// Applies a script's command to a ribbon. Returns whether it was one.
    pub(super) fn apply(&mut self, command: &Command) -> Option<bool> {
        let ribbon = self
            .ribbons
            .iter_mut()
            .find(|ribbon| ribbon.id == command.id);
        let changed = match (&command.action, ribbon.map(|ribbon| &mut ribbon.kind)) {
            (Action::LinePoints(points), Some(Kind::Line(line))) => {
                line.points = Some(points.clone());
                true
            }
            (&Action::LinePoint(index, point), Some(Kind::Line(line))) => {
                let points = line
                    .points
                    .get_or_insert_with(|| line.authored.points.clone());
                points.get_mut(index).map(|slot| *slot = point).is_some()
            }
            (Action::LinePoints(_) | Action::LinePoint(..), None) => false,
            _ => return None,
        };
        if changed {
            self.refresh_states();
        }
        Some(changed)
    }

    fn refresh_states(&mut self) {
        let line_points: BTreeMap<_, _> = self
            .ribbons
            .iter()
            .filter_map(|ribbon| match &ribbon.kind {
                Kind::Line(Line {
                    points: Some(points),
                    ..
                }) => Some((ribbon.id.clone(), points.len())),
                _ => None,
            })
            .collect();
        let states = RibbonStates { line_points };
        if self
            .states
            .as_deref()
            .map_or(states != RibbonStates::default(), |current| {
                current != &states
            })
        {
            self.states = (states != RibbonStates::default()).then(|| Arc::new(states));
        }
    }

    /// Appends every ribbon to `frame`, placed with the owners' poses.
    pub(super) fn extract(&mut self, poses: &[DMat4], frame: &mut ParticleFrame) {
        for ribbon in &self.ribbons {
            let pose = poses[ribbon.owner].as_mat4();
            let blend = match &ribbon.kind {
                Kind::Line(line) => {
                    let points = line.points.as_deref().unwrap_or(&line.authored.points);
                    line.authored.ribbon(points, pose, &mut self.points);
                    line.authored.blend
                }
            };
            push_ribbon_system(
                frame,
                Some(Arc::clone(&ribbon.owner_id)),
                blend,
                &self.points,
            );
        }
    }
}

impl Sync {
    pub(super) fn line(
        &mut self,
        id: &str,
        owner: usize,
        object: &ObjectNode,
        line: &LineRenderer,
    ) {
        let Some(owner_id) = self.admit(owner, object) else {
            return;
        };
        let points = match self.previous.remove(id) {
            // An authored edit clears what a script set.
            Some(Ribbon {
                kind: Kind::Line(previous),
                ..
            }) if previous.authored == *line => previous.points,
            _ => None,
        };
        self.next.push(Ribbon {
            id: id.to_owned(),
            owner,
            owner_id,
            kind: Kind::Line(Line {
                authored: line.clone(),
                points,
            }),
        });
    }

    /// The owner's ID while there is room for another ribbon.
    fn admit(&mut self, owner: usize, object: &ObjectNode) -> Option<Arc<str>> {
        if self.next.len() == MAX_RIBBONS {
            self.over += 1;
            return None;
        }
        Some(
            self.previous
                .values()
                .chain(&self.next)
                .find(|ribbon| ribbon.owner == owner && *ribbon.owner_id == *object.id)
                .map_or_else(
                    || object.id.as_str().into(),
                    |ribbon| Arc::clone(&ribbon.owner_id),
                ),
        )
    }
}

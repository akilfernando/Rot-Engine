//! Line Renderers and Trail Renderers in Play: their script overrides and
//! the ribbons they add to each published particle frame.
use super::{Action, Command};
use glam::{DMat4, Vec3};
use rot_scene::{
    component_scene::ObjectNode,
    particles::ParticleFrame,
    ribbon::{push_ribbon_system, LineRenderer, RibbonPoint, TrailRenderer, MAX_RIBBONS},
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

/// What scripts read back: lines whose points a script replaced, by
/// component ID, with their point count, and trails a script started or
/// stopped, with whether they are emitting.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RibbonStates {
    pub(crate) line_points: BTreeMap<String, usize>,
    pub(crate) trail_emitting: BTreeMap<String, bool>,
}

#[derive(Clone, Debug)]
struct Line {
    authored: LineRenderer,
    /// Points a script set, until the line is edited.
    points: Option<Vec<[f32; 3]>>,
}

#[derive(Clone, Debug)]
struct Trail {
    authored: TrailRenderer,
    /// Whether the trail adds points; a script can change it for Play.
    emitting: bool,
    /// Seconds of Play this trail has seen, advanced by the scene's step.
    clock: f64,
    /// Where the object was, newest first, with the clock then. One point
    /// past the tail is kept so the tail can be placed at exactly Time.
    points: VecDeque<(Vec3, f64)>,
}

impl Trail {
    fn new(authored: &TrailRenderer) -> Self {
        Self {
            authored: authored.clone(),
            emitting: authored.emitting,
            clock: 0.0,
            points: VecDeque::with_capacity(TrailRenderer::POINTS),
        }
    }

    /// Advances the clock, forgets points the tail has passed, and remembers
    /// where the object is once the spacing has passed.
    fn advance(&mut self, dt: f64, position: Vec3) {
        if dt > 0.0 {
            self.clock += dt;
        }
        let time = f64::from(self.authored.time);
        while self.points.len() >= 2 && self.clock - self.points[self.points.len() - 2].1 >= time {
            self.points.pop_back();
        }
        if self.points.len() == 1 && self.clock - self.points[0].1 >= time {
            self.points.clear();
        }
        if !self.emitting || !position.is_finite() {
            return;
        }
        let spacing = self.authored.spacing();
        if self
            .points
            .front()
            .is_none_or(|&(_, at)| self.clock - at >= spacing)
        {
            // With the object as the head, 63 remembered points make 64.
            if self.points.len() == TrailRenderer::POINTS - 1 {
                self.points.pop_back();
            }
            self.points.push_front((position, self.clock));
        }
    }

    /// The ribbon from the object (while emitting) back to the tail.
    fn ribbon(&self, head: Vec3, out: &mut Vec<RibbonPoint>) {
        out.clear();
        let time = f64::from(self.authored.time);
        let widest = self.authored.start_width.max(self.authored.end_width);
        let near = (widest * 0.5e-3).max(1e-6);
        let authored = &self.authored;
        let keep = |out: &mut Vec<RibbonPoint>, position: Vec3, age: f64| {
            if out
                .last()
                .is_some_and(|last| last.position.distance(position) <= near)
            {
                return;
            }
            let (width, color) = authored.style_at(age);
            out.push(RibbonPoint {
                position,
                half_width: width * 0.5,
                fade: 1.0,
                color,
            });
        };
        let mut previous = None;
        if self.emitting && head.is_finite() {
            keep(out, head, 0.0);
            previous = Some((head, 0.0));
        }
        for &(position, at) in &self.points {
            let age = (self.clock - at).max(0.0);
            if age >= time {
                if let Some((before, before_age)) = previous {
                    let span = age - before_age;
                    let share = if span > 0.0 {
                        ((time - before_age) / span).clamp(0.0, 1.0) as f32
                    } else {
                        0.0
                    };
                    keep(out, Vec3::lerp(before, position, share), time);
                }
                break;
            }
            keep(out, position, age);
            previous = Some((position, age));
        }
        if out.len() < 2 {
            out.clear();
        }
    }
}

#[derive(Clone, Debug)]
enum Kind {
    Line(Line),
    Trail(Trail),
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
            (&Action::TrailEmitting(emitting), Some(Kind::Trail(trail))) => {
                let changed = trail.emitting != emitting;
                trail.emitting = emitting;
                changed
            }
            (Action::TrailClear, Some(Kind::Trail(trail))) => {
                let changed = !trail.points.is_empty();
                trail.points.clear();
                changed
            }
            (
                Action::LinePoints(_)
                | Action::LinePoint(..)
                | Action::TrailEmitting(_)
                | Action::TrailClear,
                _,
            ) => false,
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
        let trail_emitting = self
            .ribbons
            .iter()
            .filter_map(|ribbon| match &ribbon.kind {
                Kind::Trail(trail) if trail.emitting != trail.authored.emitting => {
                    Some((ribbon.id.clone(), trail.emitting))
                }
                _ => None,
            })
            .collect();
        let states = RibbonStates {
            line_points,
            trail_emitting,
        };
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

    /// Whether any trail is drawn or recording, so a frame is due each step.
    pub(super) fn trailing(&self) -> bool {
        self.ribbons.iter().any(|ribbon| match &ribbon.kind {
            Kind::Trail(trail) => trail.emitting || !trail.points.is_empty(),
            Kind::Line(_) => false,
        })
    }

    /// Records where each trail's object is, on a clock advanced by `dt`.
    pub(super) fn advance(&mut self, dt: f64, poses: &[DMat4]) {
        for ribbon in &mut self.ribbons {
            if let Kind::Trail(trail) = &mut ribbon.kind {
                trail.advance(dt, poses[ribbon.owner].w_axis.truncate().as_vec3());
            }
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
                Kind::Trail(trail) => {
                    trail.ribbon(pose.w_axis.truncate(), &mut self.points);
                    trail.authored.blend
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

    pub(super) fn trail(
        &mut self,
        id: &str,
        owner: usize,
        object: &ObjectNode,
        trail: &TrailRenderer,
    ) {
        let Some(owner_id) = self.admit(owner, object) else {
            return;
        };
        let state = match self.previous.remove(id) {
            Some(Ribbon {
                kind: Kind::Trail(mut previous),
                owner: previous_owner,
                ..
            }) if previous_owner == owner => {
                // An authored edit keeps the trail and resets what a script set.
                if previous.authored != *trail {
                    previous.emitting = trail.emitting;
                    previous.authored = trail.clone();
                }
                previous
            }
            _ => Trail::new(trail),
        };
        self.next.push(Ribbon {
            id: id.to_owned(),
            owner,
            owner_id,
            kind: Kind::Trail(state),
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

//! Line Renderers and Trail Renderers in Play: their script overrides and
//! the ribbons they add to each published particle frame.
use super::{Action, Command};
use glam::{DMat4, Vec3};
use rot_scene::{
    component_scene::ObjectNode,
    particles::ParticleFrame,
    ribbon::{
        push_ribbon_system, LineRenderer, RibbonChange, RibbonPicture, RibbonPoint, TrailPlace,
        TrailRenderer, MAX_RIBBONS,
    },
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

/// What scripts read back: lines whose points a script replaced, by
/// component ID, with their point count, and trails a script started or
/// stopped, with whether they are emitting; and how a script changed the look
/// of either.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RibbonStates {
    pub(crate) line_points: BTreeMap<String, usize>,
    pub(crate) trail_emitting: BTreeMap<String, bool>,
    pub(crate) changes: BTreeMap<String, RibbonChange>,
}

/// How far a ribbon's picture has moved, in its own lengths, 0 to 1. It adds
/// up, so a new speed carries on from here.
#[derive(Clone, Copy, Debug, Default)]
struct Scrolled(f64);

impl Scrolled {
    fn advance(&mut self, dt: f64, speed: f32) {
        if dt > 0.0 && speed != 0.0 {
            self.0 = (self.0 + dt * f64::from(speed)).rem_euclid(1.0);
        }
    }
}

/// Where a trail's object was, with the trail's clock then.
#[derive(Clone, Copy, Debug)]
struct Place {
    position: Vec3,
    at: f64,
}

#[derive(Clone, Debug)]
struct Line {
    authored: LineRenderer,
    /// [`LineRenderer::cuts`] of `authored`.
    cuts: Vec<f32>,
    picture: Option<RibbonPicture>,
    scrolled: Scrolled,
    /// Points a script set, until the line is edited.
    points: Option<Vec<[f32; 3]>>,
}

#[derive(Clone, Debug)]
struct Trail {
    authored: TrailRenderer,
    /// [`TrailRenderer::cuts`] of `authored`.
    cuts: Vec<f32>,
    picture: Option<RibbonPicture>,
    scrolled: Scrolled,
    /// Whether the trail adds points; a script can change it for Play.
    emitting: bool,
    /// Seconds of Play this trail has seen, advanced by the scene's step.
    clock: f64,
    /// Where the object was, newest first. One point past the
    /// tail is kept so the tail can be placed at exactly Time.
    points: VecDeque<Place>,
    /// How far the object had travelled at each of `points`. Only a texture
    /// lies by it, so a trail without one keeps none.
    travelled: VecDeque<f64>,
}

impl Trail {
    fn new(authored: &TrailRenderer) -> Self {
        Self {
            authored: authored.clone(),
            cuts: authored.cuts(),
            picture: authored.picture(),
            scrolled: Scrolled::default(),
            emitting: authored.emitting,
            clock: 0.0,
            points: VecDeque::with_capacity(TrailRenderer::POINTS),
            travelled: VecDeque::new(),
        }
    }

    /// Advances the clock, forgets points the tail has passed, and remembers
    /// where the object is once the spacing has passed.
    fn advance(&mut self, dt: f64, position: Vec3) {
        if dt > 0.0 {
            self.clock += dt;
        }
        self.scrolled.advance(dt, self.authored.scroll);
        let time = f64::from(self.authored.time);
        while self.points.len() >= 2 && self.clock - self.points[self.points.len() - 2].at >= time {
            self.points.pop_back();
        }
        if self.points.len() == 1 && self.clock - self.points[0].at >= time {
            self.points.clear();
        }
        self.travelled.truncate(self.points.len());
        if !self.emitting || !position.is_finite() {
            return;
        }
        let spacing = self.authored.spacing();
        if self
            .points
            .front()
            .is_none_or(|place| self.clock - place.at >= spacing)
        {
            if self.picture.is_some() {
                self.travelled.push_front(self.travelled_to(position));
            }
            // With the object as the head, 63 remembered points make 64.
            if self.points.len() == TrailRenderer::POINTS - 1 {
                self.points.pop_back();
            }
            self.points.push_front(Place {
                position,
                at: self.clock,
            });
            self.travelled.truncate(self.points.len());
        }
    }

    /// How far the object has travelled at `position`, since the trail began.
    /// Nothing for a trail that does not measure.
    fn travelled_to(&self, position: Vec3) -> f64 {
        let last = self.travelled.front().zip(self.points.front());
        let travelled = last.map_or(0.0, |(travelled, place)| {
            travelled + f64::from(place.position.distance(position))
        });
        // A jump too long to measure starts the count again.
        if travelled.is_finite() {
            travelled
        } else {
            0.0
        }
    }

    /// Takes the texture of `authored`, edited in Play. A first one needs the
    /// way along the places kept so far, and without one it is let go.
    fn show_picture(&mut self) {
        self.picture = self.authored.picture();
        if self.picture.is_none() {
            self.travelled = VecDeque::new();
        } else if self.travelled.is_empty() {
            let places = std::mem::take(&mut self.points);
            for place in places.into_iter().rev() {
                self.travelled.push_front(self.travelled_to(place.position));
                self.points.push_front(place);
            }
        }
    }

    /// The ribbon from the object (while emitting) back to the tail.
    fn ribbon(&self, head: Vec3, change: &RibbonChange, out: &mut Vec<RibbonPoint>) {
        let time = f64::from(self.authored.time);
        let head = (self.emitting && head.is_finite()).then(|| TrailPlace {
            position: head,
            age: 0.0,
            travelled: self.travelled_to(head),
        });
        let mut previous: Option<TrailPlace> = None;
        let mut ended = false;
        let places = head
            .into_iter()
            .chain(
                self.points
                    .iter()
                    .enumerate()
                    .map(|(index, place)| TrailPlace {
                        position: place.position,
                        age: (self.clock - place.at).max(0.0),
                        travelled: self.travelled.get(index).copied().unwrap_or(0.0),
                    }),
            )
            .map_while(|place| {
                if ended {
                    return None;
                }
                let before = previous.replace(place);
                if place.age < time {
                    return Some(place);
                }
                // Past the tail, which lies between this place and the last.
                ended = true;
                before.map(|before| {
                    let span = place.age - before.age;
                    let share = if span > 0.0 {
                        ((time - before.age) / span).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    TrailPlace {
                        position: before.position.lerp(place.position, share as f32),
                        age: time,
                        travelled: before.travelled + (place.travelled - before.travelled) * share,
                    }
                })
            });
        self.authored.ribbon_with(places, &self.cuts, change, out);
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
    /// What a script changed of its look, until it is edited.
    change: RibbonChange,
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

    /// Applies a script's command to a ribbon: whether it changed one, or None
    /// if it was not for one. [`Self::refresh_states`] follows the last.
    pub(super) fn apply(&mut self, command: &Command) -> Option<bool> {
        let mut ribbon = self
            .ribbons
            .iter_mut()
            .find(|ribbon| ribbon.id == command.id);
        let look = match command.action {
            Action::RibbonWidth(width_scale) => Some(RibbonChange {
                width_scale,
                ..ribbon.as_ref()?.change
            }),
            Action::RibbonColor(color) => Some(RibbonChange {
                color,
                ..ribbon.as_ref()?.change
            }),
            Action::RibbonOffset(texture_offset) => Some(RibbonChange {
                texture_offset,
                ..ribbon.as_ref()?.change
            }),
            _ => None,
        };
        if let (Some(look), Some(ribbon)) = (look, &mut ribbon) {
            let changed = ribbon.change != look;
            ribbon.change = look;
            return Some(changed);
        }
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
                trail.travelled.clear();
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
        Some(changed)
    }

    /// Lets scripts read what the commands before set.
    pub(super) fn refresh_states(&mut self) {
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
        let changes = self
            .ribbons
            .iter()
            .filter(|ribbon| ribbon.change != RibbonChange::default())
            .map(|ribbon| (ribbon.id.clone(), ribbon.change))
            .collect();
        let states = RibbonStates {
            line_points,
            trail_emitting,
            changes,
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

    /// Records where each trail's object is and scrolls the pictures, on a
    /// clock advanced by `dt`.
    pub(super) fn advance(&mut self, dt: f64, poses: &[DMat4]) {
        for ribbon in &mut self.ribbons {
            match &mut ribbon.kind {
                Kind::Line(line) => line.scrolled.advance(dt, line.authored.scroll),
                Kind::Trail(trail) => {
                    trail.advance(dt, poses[ribbon.owner].w_axis.truncate().as_vec3());
                }
            }
        }
    }

    /// Appends every ribbon to `frame`, placed with the owners' poses.
    pub(super) fn extract(&mut self, poses: &[DMat4], frame: &mut ParticleFrame) {
        for ribbon in &self.ribbons {
            let pose = poses[ribbon.owner].as_mat4();
            let (blend, picture, scrolled) = match &ribbon.kind {
                Kind::Line(line) => {
                    let points = line.points.as_deref().unwrap_or(&line.authored.points);
                    line.authored.ribbon_with(
                        points,
                        pose,
                        &line.cuts,
                        &ribbon.change,
                        &mut self.points,
                    );
                    (line.authored.blend, &line.picture, line.scrolled)
                }
                Kind::Trail(trail) => {
                    trail.ribbon(pose.w_axis.truncate(), &ribbon.change, &mut self.points);
                    (trail.authored.blend, &trail.picture, trail.scrolled)
                }
            };
            push_ribbon_system(
                frame,
                Some(Arc::clone(&ribbon.owner_id)),
                blend,
                picture
                    .as_ref()
                    .map(|picture| (picture, scrolled.0 + ribbon.change.texture_offset)),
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
        let (points, change, scrolled) = match self.previous.remove(id) {
            Some(Ribbon {
                kind: Kind::Line(previous),
                change,
                ..
            }) if previous.authored == *line => (previous.points, change, previous.scrolled),
            // An authored edit clears what a script set.
            Some(Ribbon {
                kind: Kind::Line(previous),
                ..
            }) => (None, RibbonChange::default(), previous.scrolled),
            _ => Default::default(),
        };
        self.next.push(Ribbon {
            id: id.to_owned(),
            owner,
            owner_id,
            change,
            kind: Kind::Line(Line {
                authored: line.clone(),
                cuts: line.cuts(),
                picture: line.picture(),
                scrolled,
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
        let (state, change) = match self.previous.remove(id) {
            Some(Ribbon {
                kind: Kind::Trail(mut previous),
                owner: previous_owner,
                mut change,
                ..
            }) if previous_owner == owner => {
                // An authored edit keeps the trail and resets what a script set.
                if previous.authored != *trail {
                    change = RibbonChange::default();
                    previous.emitting = trail.emitting;
                    previous.authored = trail.clone();
                    previous.cuts = trail.cuts();
                    previous.show_picture();
                }
                (previous, change)
            }
            _ => (Trail::new(trail), RibbonChange::default()),
        };
        self.next.push(Ribbon {
            id: id.to_owned(),
            owner,
            owner_id,
            change,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_textured_trail_keeps_how_far_it_went() {
        // As before ribbon textures: where, and when.
        assert_eq!(size_of::<Place>(), size_of::<(Vec3, f64)>());
        let mut trail = Trail::new(&TrailRenderer::default());
        let go = |trail: &mut Trail, ticks: usize| {
            for _ in 0..ticks {
                let on = Vec3::new(trail.clock as f32, 0.0, 0.0);
                trail.advance(0.1, on);
            }
        };
        go(&mut trail, 100);
        assert!(trail.points.len() > 5);
        assert_eq!(trail.travelled.capacity(), 0);
        trail.authored.texture = Some("rope".into());
        trail.show_picture();
        for ticks in [0, 1, 100] {
            go(&mut trail, ticks);
            assert_eq!(trail.travelled.len(), trail.points.len());
            let ways = trail.travelled.iter().zip(&trail.points);
            let began = trail.points[0].position.x as f64 - trail.travelled[0];
            for (travelled, place) in ways {
                assert!((f64::from(place.position.x) - travelled - began).abs() < 1e-4);
            }
        }
        trail.authored.texture = None;
        trail.show_picture();
        assert_eq!(trail.travelled.capacity(), 0);
    }
}

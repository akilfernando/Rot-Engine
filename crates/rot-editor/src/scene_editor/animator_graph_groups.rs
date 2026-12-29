//! What the Animator graph shows of a state machine with groups: the boxes
//! of one level, the top or an opened group, and the arrows between them.
//! A state or group deeper in stands behind the box that holds it, and one
//! outside an opened group behind the Up box.
use super::{grid_position, ANY_STATE, GRID, STATE_SIZE};
use crate::strings::Text;
use eframe::egui::{Pos2, Vec2};
use rot_scene::AnimatorStateMachine;
use std::collections::{BTreeSet, HashMap};

/// What one box of the graph stands for.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Place {
    /// A state or a group of the shown level.
    Member(String),
    /// Any State.
    Any,
    /// Any state of the opened group.
    AnyInGroup,
    /// Everything outside the opened group.
    Up,
}

/// An arrow: the transition, and the boxes it leaves and enters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Arrow {
    pub(super) transition: usize,
    pub(super) from: usize,
    pub(super) to: usize,
}

/// The boxes and arrows of one level.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Level {
    /// The opened group, or `None` at the top.
    pub(super) open: Option<String>,
    pub(super) places: Vec<Place>,
    /// Each box's corner, in graph units.
    pub(super) positions: Vec<Pos2>,
    pub(super) arrows: Vec<Arrow>,
}

/// Where `name`'s box starts: its own position, else a state's place on the
/// grid, or for a group its first member's place.
fn position(machine: &AnimatorStateMachine, name: &str) -> Pos2 {
    let mut name = name;
    for _ in 0..=rot_scene::MAX_ANIMATOR_GROUP_DEPTH {
        if let Some(group) = machine.group(name) {
            match (group.position, group.members.first()) {
                (Some([x, y]), _) => return Pos2::new(x, y),
                (None, Some(first)) => name = first,
                (None, None) => break,
            }
        } else if let Some(index) = machine.states.iter().position(|state| state.name == name) {
            let [x, y] = machine.states[index]
                .position
                .unwrap_or_else(|| grid_position(index, machine.states.len()));
            return Pos2::new(x, y);
        } else {
            break;
        }
    }
    Pos2::ZERO
}

impl Level {
    pub(super) fn new(machine: &AnimatorStateMachine, open: Option<&str>) -> Self {
        let parents: HashMap<&str, &str> = machine
            .groups
            .iter()
            .flat_map(|group| {
                group
                    .members
                    .iter()
                    .map(|member| (member.as_str(), group.name.as_str()))
            })
            .collect();
        let states = machine.states.iter().map(|state| &state.name);
        let groups = machine.groups.iter().map(|group| &group.name);
        let mut places: Vec<_> = states
            .chain(groups)
            .filter(|name| parents.get(name.as_str()).copied() == open)
            .map(|name| Place::Member(name.clone()))
            .collect();
        let members = places.len();
        let mut positions: Vec<_> = places
            .iter()
            .filter_map(|place| match place {
                Place::Member(name) => Some(position(machine, name)),
                Place::Any | Place::AnyInGroup | Place::Up => None,
            })
            .collect();
        places.push(Place::Any);
        // Left of the grid's first row; in a group, left of its members.
        let mut fixed = ANY_STATE;
        if open.is_some() {
            places.extend([Place::AnyInGroup, Place::Up]);
            if members > 0 {
                let least = |axis: fn(&Pos2) -> f32| {
                    positions.iter().map(axis).fold(f32::INFINITY, f32::min)
                };
                fixed = Pos2::new(least(|p| p.x) - GRID.x, least(|p| p.y));
            }
        }
        positions.extend(
            (0..places.len() - members)
                .map(|row| fixed + Vec2::new(0.0, row as f32 * (STATE_SIZE.y + 16.0))),
        );
        let boxes: HashMap<&str, usize> = places
            .iter()
            .enumerate()
            .filter_map(|(index, place)| match place {
                Place::Member(name) => Some((name.as_str(), index)),
                Place::Any | Place::AnyInGroup | Place::Up => None,
            })
            .collect();
        let up = members + 2;
        // The box that `name` is, is inside, or is outside of.
        let holding = |name: &str| {
            std::iter::successors(Some(name), |name| parents.get(name).copied())
                .take(rot_scene::MAX_ANIMATOR_GROUP_DEPTH + 1)
                .find_map(|name| boxes.get(name).copied())
                .or(open.map(|_| up))
        };
        let arrows = machine
            .transitions
            .iter()
            .enumerate()
            .filter_map(|(transition, t)| {
                let from = match t.from.as_deref() {
                    None => members,
                    from if from == open => members + 1,
                    Some(from) => holding(from)?,
                };
                let to = if Some(t.to.as_str()) == open {
                    holding(&machine.group(&t.to)?.entry)?
                } else {
                    holding(&t.to)?
                };
                // Inside one box, or nowhere on this level.
                let hidden = from == to || (from == members && open.is_some() && to == up);
                (!hidden).then_some(Arrow {
                    transition,
                    from,
                    to,
                })
            })
            .collect();
        Self {
            open: open.map(str::to_owned),
            places,
            positions,
            arrows,
        }
    }

    /// The box of state or group `name` when it is on this level.
    pub(super) fn index_of(&self, name: &str) -> Option<usize> {
        self.places
            .iter()
            .position(|place| matches!(place, Place::Member(member) if member == name))
    }

    /// The state or group box `index` is.
    pub(super) fn member(&self, index: usize) -> Option<&str> {
        match self.places.get(index)? {
            Place::Member(name) => Some(name),
            Place::Any | Place::AnyInGroup | Place::Up => None,
        }
    }

    /// The names of the boxes `selected`.
    pub(super) fn members(&self, selected: &BTreeSet<usize>) -> Vec<String> {
        selected
            .iter()
            .filter_map(|&index| self.member(index).map(str::to_owned))
            .collect()
    }

    /// The box `state` shows behind: its own, its group's or the Up box.
    pub(super) fn holding(&self, machine: &AnimatorStateMachine, state: &str) -> Option<usize> {
        std::iter::once(state)
            .chain(machine.groups_around(state))
            .find_map(|name| self.index_of(name))
            .or_else(|| self.places.iter().position(|place| *place == Place::Up))
    }

    /// The box's label.
    pub(super) fn label(&self, machine: &AnimatorStateMachine, index: usize) -> String {
        let open = self.open.as_deref().unwrap_or_default();
        match &self.places[index] {
            Place::Member(name) => name.clone(),
            Place::Any => Text::AnimatorAnyState.plain().to_owned(),
            Place::AnyInGroup => Text::AnimatorAnyInGroup.plain().replace("{group}", open),
            Place::Up => Text::AnimatorGroupUp.plain().replace(
                "{group}",
                machine
                    .group_of(open)
                    .unwrap_or(Text::AnimatorBaseLayer.plain()),
            ),
        }
    }

    /// The names a transition dragged from box `from` to box `to` gets, or
    /// `None` when there is no such transition. One dropped on the Up box
    /// goes to what the level around enters at, or its first other box; the
    /// fields beside the graph change it.
    pub(super) fn ends(
        &self,
        machine: &AnimatorStateMachine,
        from: usize,
        to: usize,
    ) -> Option<(Option<String>, String)> {
        let from = match self.places.get(from)? {
            Place::Member(name) => Some(name.clone()),
            Place::Any => None,
            Place::AnyInGroup => self.open.clone(),
            Place::Up => return None,
        };
        let to = match self.places.get(to)? {
            Place::Member(name) => name.clone(),
            Place::Any | Place::AnyInGroup => return None,
            Place::Up => {
                from.as_ref()?;
                let open = self.open.as_deref()?;
                let around = Self::new(machine, machine.group_of(open));
                let entry = match machine.group_of(open) {
                    Some(group) => machine.group(group)?.entry.as_str(),
                    None => machine.entry_state.as_str(),
                };
                let entry = around
                    .holding(machine, entry)
                    .and_then(|index| around.member(index))
                    .filter(|name| *name != open);
                let other = around.places.iter().find_map(|place| match place {
                    Place::Member(name) if name != open => Some(name.as_str()),
                    _ => None,
                });
                entry.or(other)?.to_owned()
            }
        };
        (from.as_deref() != Some(to.as_str())).then_some((from, to))
    }
}

/// The transition a cross-fade from `from` to `to` came by: the first that
/// Play would have tried, the state's own before its groups' and Any State's.
pub(super) fn transition_between(
    machine: &AnimatorStateMachine,
    from: &str,
    to: &str,
) -> Option<usize> {
    std::iter::once(from)
        .chain(machine.groups_around(from))
        .map(Some)
        .chain([None])
        .find_map(|source| {
            machine
                .transitions
                .iter()
                .position(|t| t.from.as_deref() == source && machine.entry_of(&t.to) == to)
        })
}

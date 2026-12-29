//! Groups of Animator states, as Unity's sub-state machines.
//!
//! A group is a named folder over the machine's flat list of states: it
//! lists its members, which are states or other groups, and names one of
//! them as its entry. States and groups share one set of names, so a
//! transition's `from` and `to` may name either:
//!
//! - `to` a group enters the group's entry. When the entry is itself a
//!   group, its entry is entered, and so on down to a state.
//! - `from` a group is a transition from any state inside it, at any depth.
//!
//! Play reads the same flat states as before. When an Animator loads, each
//! state gets the list of transitions that can leave it
//! ([`AnimatorStateMachine::outgoing_transitions`]): its own first, then
//! those of the group it is in, then of the group around that one, each in
//! list order. Any State transitions come after all of them. A transition
//! that would enter the state it leaves is left out, as Any State never
//! restarts the running state.
use crate::animation::{
    validate_animator_name, AnimatorStateMachine, AnimatorTransition, MAX_ANIMATOR_NAME_LEN,
};
use crate::SceneError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const MAX_ANIMATOR_GROUPS: usize = 256;
/// How deep groups may nest: a state may have this many groups around it.
pub const MAX_ANIMATOR_GROUP_DEPTH: usize = 8;

/// A named group of states and other groups in an [`AnimatorStateMachine`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnimatorGroup {
    /// Unique among the machine's states and groups.
    pub name: String,
    /// The member a transition into the group enters.
    pub entry: String,
    /// The states and groups directly inside.
    pub members: Vec<String>,
    /// Where the editor's graph draws the group's box, in graph units. Left
    /// out until the box is moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<[f32; 2]>,
}

fn invalid(message: String) -> SceneError {
    SceneError::Invalid(message)
}

/// Check the groups of `machine`, whose states have `state_names`, and
/// return every name a transition may use.
pub(crate) fn validate<'a>(
    machine: &'a AnimatorStateMachine,
    owner: &str,
    state_names: &BTreeSet<&'a str>,
) -> Result<BTreeSet<&'a str>, SceneError> {
    let mut names = state_names.clone();
    if machine.groups.len() > MAX_ANIMATOR_GROUPS {
        return Err(invalid(format!(
            "Animator state machine on {owner} exceeds {MAX_ANIMATOR_GROUPS} groups (MAX_ANIMATOR_GROUPS)"
        )));
    }
    for group in &machine.groups {
        validate_animator_name(&group.name, "group", owner)?;
        if !names.insert(&group.name) {
            return Err(invalid(format!(
                "Animator group {:?} on {owner} has the name of another state or group",
                group.name
            )));
        }
    }
    let mut parents: HashMap<&str, &str> = HashMap::new();
    for group in &machine.groups {
        for member in &group.members {
            if !names.contains(member.as_str()) {
                return Err(invalid(format!(
                    "Animator group {:?} on {owner} has member {member:?}, which is not a state or group",
                    group.name
                )));
            }
            if let Some(other) = parents.insert(member, &group.name) {
                return Err(invalid(format!(
                    "Animator {member:?} on {owner} is in group {other:?} and in {:?}; keep it in one",
                    group.name
                )));
            }
        }
        if !group.members.contains(&group.entry) {
            return Err(invalid(format!(
                "Animator group {:?} on {owner} has entry {:?}, which is not one of its members",
                group.name, group.entry
            )));
        }
        if group
            .position
            .is_some_and(|[x, y]| !(x.is_finite() && y.is_finite()))
        {
            return Err(invalid(format!(
                "Animator group {:?} on {owner} requires a finite position",
                group.name
            )));
        }
    }
    for group in &machine.groups {
        // A group inside itself never reaches the top.
        let depth =
            std::iter::successors(Some(group.name.as_str()), |name| parents.get(name).copied())
                .take(MAX_ANIMATOR_GROUP_DEPTH + 1)
                .count();
        if depth > MAX_ANIMATOR_GROUP_DEPTH {
            return Err(invalid(format!(
                "Animator group {:?} on {owner} is inside itself or more than {MAX_ANIMATOR_GROUP_DEPTH} groups deep (MAX_ANIMATOR_GROUP_DEPTH)",
                group.name
            )));
        }
    }
    Ok(names)
}

impl AnimatorStateMachine {
    pub fn group(&self, name: &str) -> Option<&AnimatorGroup> {
        self.groups.iter().find(|group| group.name == name)
    }

    /// The group that `name`, a state or a group, is directly in.
    pub fn group_of(&self, name: &str) -> Option<&str> {
        self.groups
            .iter()
            .find(|group| group.members.iter().any(|member| member == name))
            .map(|group| group.name.as_str())
    }

    /// The groups around `name`, the nearest first.
    pub fn groups_around(&self, name: &str) -> Vec<&str> {
        std::iter::successors(self.group_of(name), |group| self.group_of(group))
            .take(MAX_ANIMATOR_GROUP_DEPTH)
            .collect()
    }

    /// Whether `name` is in `group` at any depth.
    pub fn is_inside(&self, name: &str, group: &str) -> bool {
        self.groups_around(name).contains(&group)
    }

    /// The state entering `name` starts: the name itself for a state, and
    /// for a group its entry, followed down through nested groups.
    pub fn entry_of<'a>(&'a self, name: &'a str) -> &'a str {
        let mut at = name;
        for _ in 0..=MAX_ANIMATOR_GROUP_DEPTH {
            match self.group(at) {
                Some(group) => at = &group.entry,
                None => break,
            }
        }
        at
    }

    /// The name with the groups around it, outermost first, as the editor
    /// shows it: `Combat / Attack`.
    pub fn path_of(&self, name: &str) -> String {
        let mut path = self.groups_around(name);
        path.reverse();
        path.push(name);
        path.join(" / ")
    }

    /// For each state, in list order, the transitions that can leave it as
    /// indices into `transitions`: its own, then its groups' from the
    /// nearest out. Any State transitions are not listed. Transitions into
    /// the state itself are left out.
    pub fn outgoing_transitions(&self) -> Vec<Vec<usize>> {
        let mut by_source: HashMap<&str, Vec<usize>> = HashMap::new();
        for (index, transition) in self.transitions.iter().enumerate() {
            if let Some(from) = &transition.from {
                by_source.entry(from).or_default().push(index);
            }
        }
        let parents: HashMap<&str, &str> = self
            .groups
            .iter()
            .flat_map(|group| {
                group
                    .members
                    .iter()
                    .map(|member| (member.as_str(), group.name.as_str()))
            })
            .collect();
        let entries: Vec<&str> = self
            .transitions
            .iter()
            .map(|transition| self.entry_of(&transition.to))
            .collect();
        self.states
            .iter()
            .map(|state| {
                std::iter::successors(Some(state.name.as_str()), |name| parents.get(name).copied())
                    .take(MAX_ANIMATOR_GROUP_DEPTH + 1)
                    .filter_map(|name| by_source.get(name))
                    .flatten()
                    .copied()
                    .filter(|&index| entries[index] != state.name)
                    .collect()
            })
            .collect()
    }

    /// Whether a state or group has this name.
    pub fn has_name(&self, name: &str) -> bool {
        self.states.iter().any(|state| state.name == name) || self.group(name).is_some()
    }

    /// `base`, or `base_2` and so on when a state or group has it.
    pub fn unique_name(&self, base: &str) -> String {
        if !self.has_name(base) {
            return base.to_owned();
        }
        let mut stem = base;
        while stem.len() > MAX_ANIMATOR_NAME_LEN - 4 {
            let last = stem.char_indices().next_back().map_or(0, |(at, _)| at);
            stem = &stem[..last];
        }
        (2..)
            .map(|number| format!("{}_{number}", stem.trim_end()))
            .find(|name| !self.has_name(name))
            .expect("one of the numbers is free")
    }

    /// Give state or group `old` the name `new`, wherever the machine names
    /// it. Returns false, changing nothing, when `new` is taken.
    pub fn rename(&mut self, old: &str, new: &str) -> bool {
        if old == new {
            return true;
        }
        if self.has_name(new) || !self.has_name(old) {
            return false;
        }
        let swap = |name: &mut String| {
            if name == old {
                new.clone_into(name);
            }
        };
        for state in &mut self.states {
            swap(&mut state.name);
        }
        for group in &mut self.groups {
            swap(&mut group.name);
            swap(&mut group.entry);
            group.members.iter_mut().for_each(swap);
        }
        swap(&mut self.entry_state);
        for transition in &mut self.transitions {
            transition.from.iter_mut().for_each(swap);
            swap(&mut transition.to);
        }
        true
    }

    /// Put `members`, states and groups at one level, into a new group
    /// `name` in the same place. Its entry is the machine's or the group
    /// around's entry when that moves in, else the first member that a
    /// transition from outside goes to, else the first member.
    ///
    /// Transitions keep the states they name. Returns false, changing
    /// nothing, when the members are not at one level, the name is taken or
    /// the group would be too deep.
    pub fn group_members(
        &mut self,
        members: &[String],
        name: &str,
        position: Option<[f32; 2]>,
    ) -> bool {
        let chosen: BTreeSet<&str> = members.iter().map(String::as_str).collect();
        let Some(first) = members.first() else {
            return false;
        };
        let around = self.group_of(first).map(str::to_owned);
        if chosen.len() != members.len()
            || self.has_name(name)
            || self.groups.len() >= MAX_ANIMATOR_GROUPS
            || members
                .iter()
                .any(|member| !self.has_name(member) || self.group_of(member) != around.as_deref())
        {
            return false;
        }
        // The member of the new group that `inner` is, or is inside.
        let holds = |inner: &str| {
            std::iter::once(inner)
                .chain(self.groups_around(inner))
                .find(|name| chosen.contains(name))
                .map(str::to_owned)
        };
        let outer_entry = match &around {
            Some(group) => self.group(group).map(|group| group.entry.clone()),
            None => Some(self.entry_state.clone()),
        };
        let entry = outer_entry
            .as_deref()
            .and_then(holds)
            .or_else(|| {
                self.transitions.iter().find_map(|transition| {
                    let to = holds(&transition.to)?;
                    let outside = transition
                        .from
                        .as_deref()
                        .is_none_or(|from| holds(from).is_none());
                    outside.then_some(to)
                })
            })
            .unwrap_or_else(|| first.clone());
        let before = self.groups.clone();
        if let Some(around) = &around {
            let outer = self
                .groups
                .iter_mut()
                .find(|group| &group.name == around)
                .expect("the group around");
            let at = outer
                .members
                .iter()
                .position(|member| chosen.contains(member.as_str()))
                .expect("a member");
            outer
                .members
                .retain(|member| !chosen.contains(member.as_str()));
            outer
                .members
                .insert(at.min(outer.members.len()), name.to_owned());
            if chosen.contains(outer.entry.as_str()) {
                name.clone_into(&mut outer.entry);
            }
        }
        self.groups.push(AnimatorGroup {
            name: name.to_owned(),
            entry,
            members: members.to_vec(),
            position,
        });
        let deepest = self
            .states
            .iter()
            .map(|state| self.groups_around_unbounded(&state.name))
            .max()
            .unwrap_or(0);
        if deepest > MAX_ANIMATOR_GROUP_DEPTH {
            self.groups = before;
            return false;
        }
        true
    }

    fn groups_around_unbounded(&self, name: &str) -> usize {
        std::iter::successors(self.group_of(name), |group| self.group_of(group))
            .take(MAX_ANIMATOR_GROUP_DEPTH + 1)
            .count()
    }

    /// Take group `name` apart: its members move to the group around it, or
    /// to the top. What named the group keeps its meaning: a transition into
    /// it goes to its entry, and a transition from any state of it becomes
    /// one from each member. Returns false when there is no such group or
    /// the transitions would pass the limit.
    pub fn ungroup(&mut self, name: &str) -> bool {
        let Some(index) = self.groups.iter().position(|group| group.name == name) else {
            return false;
        };
        let leaving = self
            .transitions
            .iter()
            .filter(|transition| transition.from.as_deref() == Some(name))
            .count();
        let members = self.groups[index].members.len();
        if self.transitions.len() + leaving * members.saturating_sub(1)
            > crate::MAX_ANIMATOR_TRANSITIONS
        {
            return false;
        }
        let around = self.group_of(name).map(str::to_owned);
        let group = self.groups.remove(index);
        if let Some(outer) = around
            .as_deref()
            .and_then(|around| self.groups.iter_mut().find(|group| group.name == around))
        {
            let at = outer
                .members
                .iter()
                .position(|member| member == name)
                .expect("the group is a member");
            outer
                .members
                .splice(at..=at, group.members.iter().cloned())
                .for_each(drop);
            if outer.entry == name {
                outer.entry.clone_from(&group.entry);
            }
        }
        // A group's transitions rank after its members' own and in list
        // order, so the copies go to the end in that order.
        let mut spread: Vec<AnimatorTransition> = Vec::new();
        for transition in &mut self.transitions {
            if transition.to == name {
                transition.to.clone_from(&group.entry);
            }
            if transition.from.as_deref() == Some(name) {
                spread.extend(
                    group
                        .members
                        .iter()
                        .filter(|member| **member != transition.to)
                        .map(|member| AnimatorTransition {
                            from: Some(member.clone()),
                            ..transition.clone()
                        }),
                );
            }
        }
        self.transitions
            .retain(|transition| transition.from.as_deref() != Some(name));
        self.transitions.extend(spread);
        self.transitions
            .retain(|transition| transition.from.as_deref() != Some(transition.to.as_str()));
        true
    }

    /// Remove states and groups by name, with everything inside the groups
    /// and the transitions that name what went. The first state left takes
    /// over as the entry state, and the first member left as a group's
    /// entry. A group whose last member goes, goes with it. Returns false,
    /// changing nothing, when no state would be left.
    pub fn remove_named(&mut self, names: &[&str]) -> bool {
        let mut gone: BTreeSet<String> = names.iter().map(|name| (*name).to_owned()).collect();
        loop {
            let mut more: Vec<String> = Vec::new();
            for group in &self.groups {
                if gone.contains(&group.name) {
                    more.extend(group.members.iter().cloned());
                } else if group.members.iter().all(|member| gone.contains(member)) {
                    more.push(group.name.clone());
                }
            }
            let before = gone.len();
            gone.extend(more);
            if gone.len() == before {
                break;
            }
        }
        if self.states.iter().all(|state| gone.contains(&state.name)) {
            return false;
        }
        self.states.retain(|state| !gone.contains(&state.name));
        self.groups.retain(|group| !gone.contains(&group.name));
        for group in &mut self.groups {
            group.members.retain(|member| !gone.contains(member));
            if gone.contains(&group.entry) {
                group.entry.clone_from(&group.members[0]);
            }
        }
        if gone.contains(&self.entry_state) {
            self.entry_state.clone_from(&self.states[0].name);
        }
        self.transitions.retain(|transition| {
            !gone.contains(&transition.to)
                && transition
                    .from
                    .as_ref()
                    .is_none_or(|from| !gone.contains(from))
        });
        true
    }

    /// How many states each group holds, at any depth.
    pub fn group_sizes(&self) -> BTreeMap<&str, usize> {
        let mut sizes: BTreeMap<&str, usize> = self
            .groups
            .iter()
            .map(|group| (group.name.as_str(), 0))
            .collect();
        for state in &self.states {
            for group in self.groups_around(&state.name) {
                *sizes.entry(group).or_default() += 1;
            }
        }
        sizes
    }
}

#[cfg(test)]
#[path = "animator_groups_tests.rs"]
mod tests;

use super::*;
use crate::AnimatorState;
use serde_json::json;

fn state(name: &str) -> serde_json::Value {
    json!({ "name": name, "clip": "clip", "looping": true })
}

/// Idle and Run beside Combat, which holds Attack, Block and the nested
/// group Air with Leap and Slam.
fn combat() -> AnimatorStateMachine {
    let machine: AnimatorStateMachine = serde_json::from_value(json!({
        "entry_state": "Idle",
        "parameters": { "go": { "type": "bool", "default": false } },
        "states": (["Idle", "Run", "Attack", "Block", "Leap", "Slam"].map(state)),
        "transitions": [
            { "from": "Idle", "to": "Combat", "conditions": [{ "op": "is_true", "parameter": "go" }] },
            { "from": "Combat", "to": "Idle", "has_exit_time": true },
            { "from": "Attack", "to": "Block", "has_exit_time": true },
            { "from": "Air", "to": "Attack", "has_exit_time": true },
            { "from": "Block", "to": "Air", "has_exit_time": true },
            { "to": "Combat", "conditions": [{ "op": "is_false", "parameter": "go" }] }
        ],
        "groups": [
            { "name": "Air", "entry": "Leap", "members": ["Leap", "Slam"] },
            { "name": "Combat", "entry": "Air", "members": ["Air", "Attack", "Block"] }
        ]
    }))
    .unwrap();
    machine.validate("hero").unwrap();
    machine
}

fn names(machine: &AnimatorStateMachine) -> Vec<&str> {
    machine
        .states
        .iter()
        .map(|state: &AnimatorState| state.name.as_str())
        .collect()
}

#[test]
fn groups_round_trip_and_are_left_out_when_there_are_none() {
    let machine = combat();
    let saved = serde_json::to_value(&machine).unwrap();
    assert_eq!(
        saved["groups"][0],
        json!({ "name": "Air", "entry": "Leap", "members": ["Leap", "Slam"] }),
        "a box that was not moved writes no position"
    );
    let again: AnimatorStateMachine = serde_json::from_value(saved).unwrap();
    assert_eq!(again, machine);

    let flat = json!({ "entry_state": "Idle", "states": [state("Idle")] });
    let machine: AnimatorStateMachine = serde_json::from_value(flat.clone()).unwrap();
    assert_eq!(serde_json::to_value(&machine).unwrap(), flat);
}

#[test]
fn a_groups_transitions_rank_after_a_states_own_and_before_outer_groups() {
    let machine = combat();
    assert_eq!(
        machine.entry_of("Combat"),
        "Leap",
        "through the nested group"
    );
    assert_eq!(machine.entry_of("Attack"), "Attack");
    assert_eq!(machine.path_of("Leap"), "Combat / Air / Leap");
    assert!(machine.is_inside("Leap", "Combat") && !machine.is_inside("Idle", "Combat"));
    let outgoing = machine.outgoing_transitions();
    let of = |name: &str| {
        let index = names(&machine).iter().position(|n| *n == name).unwrap();
        outgoing[index].clone()
    };
    assert_eq!(of("Idle"), [0]);
    assert_eq!(of("Run"), [0_usize; 0]);
    assert_eq!(of("Attack"), [2, 1], "its own, then Combat's");
    assert_eq!(of("Block"), [4, 1]);
    assert_eq!(of("Leap"), [3, 1], "Air's, then Combat's");
    assert_eq!(of("Slam"), [3, 1]);
    assert_eq!(machine.group_sizes()["Combat"], 4);
}

#[test]
fn a_transition_into_the_running_state_is_left_out() {
    let mut machine = combat();
    // Any state of Air to Leap: from Slam only.
    machine.transitions[3].to = "Leap".into();
    machine.validate("hero").unwrap();
    let outgoing = machine.outgoing_transitions();
    assert_eq!(outgoing[4], [1]);
    assert_eq!(outgoing[5], [3, 1]);
}

#[test]
fn what_a_group_may_not_be_is_refused_by_name() {
    let refuse = |edit: &dyn Fn(&mut AnimatorStateMachine), wanted: &str| {
        let mut machine = combat();
        edit(&mut machine);
        let error = machine.validate("hero").unwrap_err().to_string();
        assert!(error.contains(wanted), "{wanted}: {error}");
    };
    refuse(
        &|m| m.groups[0].name = "Idle".into(),
        "has the name of another state or group",
    );
    refuse(
        &|m| m.groups[0].members.push("Gone".into()),
        "member \"Gone\", which is not a state or group",
    );
    refuse(
        &|m| m.groups[0].members.push("Attack".into()),
        "is in group \"Air\" and in \"Combat\"",
    );
    refuse(
        &|m| m.groups[0].entry = "Attack".into(),
        "which is not one of its members",
    );
    refuse(
        &|m| {
            m.groups[0].members.push("Combat".into());
        },
        "inside itself",
    );
    refuse(
        &|m| m.groups[0].name = " Air".into(),
        "malformed group name",
    );
    refuse(
        &|m| m.groups[0].position = Some([f32::NAN, 0.0]),
        "finite position",
    );
    refuse(
        &|m| m.transitions[1].to = "Combat".into(),
        "cannot transition from \"Combat\" to itself",
    );
    refuse(
        &|m| m.entry_state = "Combat".into(),
        "does not name an existing state",
    );
    refuse(
        &|m| {
            for index in 0..=MAX_ANIMATOR_GROUPS {
                m.groups.push(AnimatorGroup {
                    name: format!("g{index}"),
                    entry: "Idle".into(),
                    members: vec!["Idle".into()],
                    position: None,
                });
            }
        },
        "MAX_ANIMATOR_GROUPS",
    );
    // An unknown key is refused, as an older editor refuses `groups`.
    let mut saved = serde_json::to_value(combat()).unwrap();
    saved["groups"][0]["colour"] = json!("red");
    assert!(serde_json::from_value::<AnimatorStateMachine>(saved).is_err());
}

#[test]
fn nesting_stops_at_the_stated_depth() {
    let mut machine = combat();
    machine.groups.clear();
    machine.transitions.clear();
    for level in 0..MAX_ANIMATOR_GROUP_DEPTH {
        let inner = match level {
            0 => "Run".to_owned(),
            _ => format!("Level {level}"),
        };
        assert!(machine.group_members(&[inner], &format!("Level {}", level + 1), None));
        machine.validate("hero").unwrap();
    }
    assert_eq!(machine.entry_of("Level 8"), "Run");
    assert_eq!(machine.groups_around("Run").len(), MAX_ANIMATOR_GROUP_DEPTH);
    let before = machine.clone();
    assert!(!machine.group_members(&["Level 8".into()], "Level 9", None));
    assert_eq!(machine, before);
    machine.groups.push(AnimatorGroup {
        name: "Level 9".into(),
        entry: "Level 8".into(),
        members: vec!["Level 8".into()],
        position: None,
    });
    let error = machine.validate("hero").unwrap_err().to_string();
    assert!(error.contains("MAX_ANIMATOR_GROUP_DEPTH"), "{error}");
}

#[test]
fn grouping_keeps_transitions_and_picks_the_entry() {
    let mut machine = combat();
    machine.groups.clear();
    machine.transitions.retain(|t| {
        !["Combat", "Air"].contains(&t.to.as_str())
            && !matches!(t.from.as_deref(), Some("Combat" | "Air"))
    });
    machine.transitions.push(AnimatorTransition {
        from: Some("Run".into()),
        to: "Block".into(),
        ..machine.transitions[0].clone()
    });
    let transitions = machine.transitions.clone();
    let chosen = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
    // Run enters it at Block, so Block is the entry.
    assert!(machine.group_members(&chosen(&["Attack", "Block"]), "Combat", Some([1.0, 2.0])));
    assert_eq!(machine.group("Combat").unwrap().entry, "Block");
    assert_eq!(machine.transitions, transitions);
    machine.validate("hero").unwrap();
    // A group and a state at one level; the default state wins the entry.
    assert!(machine.group_members(&chosen(&["Combat", "Idle"]), "All", None));
    assert_eq!(machine.group("All").unwrap().entry, "Idle");
    machine.validate("hero").unwrap();
    // Grouping inside a group keeps the place and the entry.
    assert!(machine.group_members(&chosen(&["Block"]), "Guard", None));
    assert_eq!(
        machine.group("Combat").unwrap().members,
        ["Attack", "Guard"]
    );
    assert_eq!(machine.entry_of("Combat"), "Block");
    machine.validate("hero").unwrap();
    // Not at one level, a taken name, or nothing chosen.
    let before = machine.clone();
    assert!(!machine.group_members(&chosen(&["Attack", "Idle"]), "New", None));
    assert!(!machine.group_members(&chosen(&["Run"]), "Idle", None));
    assert!(!machine.group_members(&[], "New", None));
    assert_eq!(machine, before);
}

/// Which transitions leave each state, by what they do.
fn behaviour(machine: &AnimatorStateMachine) -> Vec<Vec<(String, Vec<crate::AnimatorCondition>)>> {
    machine
        .outgoing_transitions()
        .iter()
        .map(|outgoing| {
            outgoing
                .iter()
                .map(|&index| {
                    let transition = &machine.transitions[index];
                    (
                        machine.entry_of(&transition.to).to_owned(),
                        transition.conditions.clone(),
                    )
                })
                .collect()
        })
        .collect()
}

#[test]
fn ungroup_leaves_every_state_with_the_transitions_it_had() {
    let machine = combat();
    let wanted = behaviour(&machine);
    for order in [["Air", "Combat"], ["Combat", "Air"]] {
        let mut flat = machine.clone();
        for group in order {
            assert!(flat.ungroup(group));
            flat.validate("hero").unwrap();
            assert_eq!(behaviour(&flat), wanted, "{order:?} after {group}");
        }
        assert!(flat.groups.is_empty());
    }
    let mut machine = machine;
    assert!(!machine.ungroup("Idle"));
}

#[test]
fn rename_follows_the_name_everywhere() {
    let mut machine = combat();
    assert!(machine.rename("Combat", "Fight"));
    assert!(machine.rename("Leap", "Vault"));
    assert!(machine.rename("Idle", "Rest"));
    machine.validate("hero").unwrap();
    assert_eq!(machine.entry_state, "Rest");
    assert_eq!(machine.entry_of("Fight"), "Vault");
    assert_eq!(machine.transitions[1].from.as_deref(), Some("Fight"));
    assert!(!machine.rename("Run", "Air"), "a group has the name");
    assert!(!machine.rename("Gone", "New"));
    assert_eq!(machine.unique_name("Air"), "Air_2");
    assert_eq!(machine.unique_name("Free"), "Free");
}

#[test]
fn a_group_goes_with_its_last_state_and_its_entry_passes_on() {
    let mut machine = combat();
    assert!(machine.remove_named(&["Leap"]));
    assert_eq!(machine.entry_of("Combat"), "Slam", "the first member left");
    machine.validate("hero").unwrap();
    assert!(machine.remove_named(&["Slam"]));
    assert!(machine.group("Air").is_none());
    assert_eq!(machine.group("Combat").unwrap().entry, "Attack");
    machine.validate("hero").unwrap();
    assert!(machine
        .transitions
        .iter()
        .all(|t| t.to != "Air" && t.from.as_deref() != Some("Air")));
    // Deleting a group deletes what is in it.
    assert!(machine.remove_named(&["Combat"]));
    assert_eq!(names(&machine), ["Idle", "Run"]);
    assert!(machine.groups.is_empty() && machine.transitions.is_empty());
    machine.validate("hero").unwrap();
    assert!(!machine.remove_named(&["Idle", "Run"]), "one state stays");
    assert_eq!(names(&machine), ["Idle", "Run"]);
}

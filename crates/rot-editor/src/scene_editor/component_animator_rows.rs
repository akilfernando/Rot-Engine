//! One state and one transition of an Animator's state machine as the
//! Inspector's lists show them, and the edits both the lists and the
//! Animator graph make: rename and remove a state.
use super::component_field;
use super::component_inspector::sanitize_animator_name;
use crate::strings::Text;
use eframe::egui;
use rot_scene::{
    AnimatorCondition, AnimatorParam, AnimatorState, AnimatorStateMachine, AnimatorTransition,
    MAX_TRANSITION_CONDITIONS, MAX_TRANSITION_DURATION_SECS,
};
use std::collections::BTreeMap;

/// A clip the Animator's model offers: its name, ID and length in seconds.
pub(super) type Clip = (String, String, f32);

/// The clips of the Animator's model that its placement can play.
pub(super) fn compatible_clips(
    binding: &rot_scene::AnimationBinding,
    assets: Option<&rot_assets::AssetStore>,
) -> Vec<Clip> {
    let source = assets.and_then(|store| store.clip_owner(&binding.clip));
    let Some((model, _)) = source else {
        return Vec::new();
    };
    model
        .clips
        .iter()
        .filter(|(_, clip)| {
            clip.targets
                .iter()
                .all(|target| binding.targets.contains_key(&target.node))
        })
        .map(|(name, clip)| (name.clone(), clip.id.clone(), clip.duration))
        .collect()
}

/// The Float parameters a Blend Tree can use and their defaults.
pub(super) fn float_parameters(machine: &AnimatorStateMachine) -> (Vec<&str>, BTreeMap<&str, f32>) {
    let mut names = Vec::new();
    let mut defaults = BTreeMap::new();
    for (name, param) in &machine.parameters {
        if let AnimatorParam::Float { default } = param {
            names.push(name.as_str());
            defaults.insert(name.as_str(), *default);
        }
    }
    (names, defaults)
}

/// Rename state `index` to `name`, with the entry state and transitions
/// that name it. Returns false when another state has the name.
pub(super) fn rename_state(machine: &mut AnimatorStateMachine, index: usize, name: &str) -> bool {
    if machine
        .states
        .iter()
        .enumerate()
        .any(|(i, state)| i != index && state.name == name)
    {
        return false;
    }
    let old = std::mem::replace(&mut machine.states[index].name, name.to_owned());
    if machine.entry_state == old {
        machine.entry_state = name.to_owned();
    }
    for transition in &mut machine.transitions {
        if transition.from.as_deref() == Some(old.as_str()) {
            transition.from = Some(name.to_owned());
        }
        if transition.to == old {
            transition.to = name.to_owned();
        }
    }
    true
}

/// Remove state `index` and its transitions. The first state becomes the
/// entry state when the entry state goes.
pub(super) fn remove_state(machine: &mut AnimatorStateMachine, index: usize) {
    let removed = machine.states.remove(index);
    if machine.entry_state == removed.name {
        machine.entry_state = machine.states[0].name.clone();
    }
    machine
        .transitions
        .retain(|t| t.from.as_deref() != Some(removed.name.as_str()) && t.to != removed.name);
}

/// What a state row asks for.
#[derive(Default)]
pub(super) struct StateRow {
    /// A new name typed in its name field.
    pub(super) rename: Option<String>,
    /// Its × was pressed.
    pub(super) remove: bool,
    /// Its motion changed, so the clips it uses may have.
    pub(super) motion: bool,
}

/// One state: name, ×, motion, Loop and Playback Speed.
pub(super) fn state_row(
    ui: &mut egui::Ui,
    state: &mut AnimatorState,
    can_remove: bool,
    float_parameters: &[&str],
    float_defaults: &BTreeMap<&str, f32>,
    compatible_clips: &[Clip],
) -> StateRow {
    let mut row = StateRow::default();
    ui.group(|ui| {
        ui.horizontal(|ui| {
            let mut name = state.name.clone();
            component_field::text(ui, &mut name, |edit| edit.desired_width(88.0));
            let candidate = sanitize_animator_name(&name, &state.name);
            if candidate != state.name {
                row.rename = Some(candidate);
            }
            if ui.add_enabled(can_remove, egui::Button::new("×")).clicked() {
                row.remove = true;
            }
        });
        if super::component_animator_motion::fields(
            ui,
            state,
            float_parameters,
            float_defaults,
            compatible_clips,
        ) {
            row.motion = true;
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut state.looping, Text::Loop.plain());
            ui.label(Text::AnimatorPlaybackSpeed.plain());
            component_field::number_with_suffix(
                ui,
                &mut state.speed,
                Text::AnimatorPlaybackSpeed,
                0.05,
                0.01..=100.0,
                "×",
            );
        });
    });
    row
}

/// One transition: source and destination, ×, Cross-Fade, exit time and
/// conditions. `component_id` keeps its controls apart from another list's.
/// Returns whether × was pressed.
pub(super) fn transition_row(
    ui: &mut egui::Ui,
    component_id: &str,
    t_idx: usize,
    transition: &mut AnimatorTransition,
    states: &[AnimatorState],
    parameters: &BTreeMap<String, AnimatorParam>,
    param_list: &[(String, AnimatorParam)],
) -> bool {
    let mut remove = false;
    ui.group(|ui| {
        ui.horizontal(|ui| {
            let from_label = transition
                .from
                .as_deref()
                .unwrap_or(Text::AnimatorAnyState.plain());
            egui::ComboBox::from_id_salt((component_id, "tr_from", t_idx))
                .selected_text(from_label)
                .width(84.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(transition.from.is_none(), Text::AnimatorAnyState.plain())
                        .clicked()
                    {
                        transition.from = None;
                        ui.close();
                    }
                    for st in states {
                        if st.name != transition.to
                            && ui
                                .selectable_label(
                                    transition.from.as_deref() == Some(st.name.as_str()),
                                    &st.name,
                                )
                                .clicked()
                        {
                            transition.from = Some(st.name.clone());
                            ui.close();
                        }
                    }
                });
            ui.label("->");
            egui::ComboBox::from_id_salt((component_id, "tr_to", t_idx))
                .selected_text(&transition.to)
                .width(84.0)
                .show_ui(ui, |ui| {
                    for st in states {
                        if transition.from.as_deref() != Some(st.name.as_str())
                            && ui
                                .selectable_label(transition.to == st.name, &st.name)
                                .clicked()
                        {
                            transition.to.clone_from(&st.name);
                            ui.close();
                        }
                    }
                });
            if ui.small_button("×").clicked() {
                remove = true;
            }
        });
        ui.horizontal(|ui| {
            ui.label(Text::AnimatorTransitionDuration.plain());
            component_field::number_with_suffix(
                ui,
                &mut transition.duration,
                Text::AnimatorTransitionDuration,
                0.02,
                0.0..=MAX_TRANSITION_DURATION_SECS,
                " s",
            );
            let can_disable_exit = !transition.conditions.is_empty();
            ui.add_enabled(
                can_disable_exit || !transition.has_exit_time,
                egui::Checkbox::new(
                    &mut transition.has_exit_time,
                    Text::AnimatorHasExitTime.plain(),
                ),
            );
            if transition.has_exit_time {
                component_field::number(
                    ui,
                    &mut transition.exit_time,
                    Text::AnimatorHasExitTime,
                    0.02,
                    0.0..=1.0,
                );
            }
        });
        let mut remove_cond: Option<usize> = None;
        for (c_idx, cond) in transition.conditions.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let current_param = cond.parameter().to_owned();
                egui::ComboBox::from_id_salt((component_id, "tr_c_param", t_idx, c_idx))
                    .selected_text(&current_param)
                    .width(76.0)
                    .show_ui(ui, |ui| {
                        for (pname, pdef) in param_list {
                            if ui
                                .selectable_label(pname == &current_param, pname)
                                .clicked()
                            {
                                if pname != &current_param {
                                    *cond = default_condition_for(pname, pdef);
                                }
                                ui.close();
                            }
                        }
                    });
                let param_def = parameters.get(cond.parameter());
                egui::ComboBox::from_id_salt((component_id, "tr_c_op", t_idx, c_idx))
                    .selected_text(condition_op_label(cond))
                    .width(68.0)
                    .show_ui(ui, |ui| match param_def {
                        Some(AnimatorParam::Bool { .. }) => {
                            let p = cond.parameter().to_owned();
                            if ui
                                .selectable_label(
                                    matches!(cond, AnimatorCondition::IsTrue { .. }),
                                    "is true",
                                )
                                .clicked()
                            {
                                *cond = AnimatorCondition::IsTrue { parameter: p };
                                ui.close();
                            } else if ui
                                .selectable_label(
                                    matches!(cond, AnimatorCondition::IsFalse { .. }),
                                    "is false",
                                )
                                .clicked()
                            {
                                *cond = AnimatorCondition::IsFalse {
                                    parameter: cond.parameter().to_owned(),
                                };
                                ui.close();
                            }
                        }
                        Some(AnimatorParam::Float { .. }) => {
                            let p = cond.parameter().to_owned();
                            let current = match cond {
                                AnimatorCondition::FloatGreater { value, .. }
                                | AnimatorCondition::FloatLess { value, .. } => *value,
                                _ => 0.0,
                            };
                            if ui
                                .selectable_label(
                                    matches!(cond, AnimatorCondition::FloatGreater { .. }),
                                    ">",
                                )
                                .clicked()
                            {
                                *cond = AnimatorCondition::FloatGreater {
                                    parameter: p,
                                    value: current,
                                };
                                ui.close();
                            } else if ui
                                .selectable_label(
                                    matches!(cond, AnimatorCondition::FloatLess { .. }),
                                    "<",
                                )
                                .clicked()
                            {
                                *cond = AnimatorCondition::FloatLess {
                                    parameter: p,
                                    value: current,
                                };
                                ui.close();
                            }
                        }
                        Some(AnimatorParam::Int { .. }) => {
                            let p = cond.parameter().to_owned();
                            let current = match cond {
                                AnimatorCondition::IntEquals { value, .. }
                                | AnimatorCondition::IntNotEquals { value, .. }
                                | AnimatorCondition::IntGreater { value, .. }
                                | AnimatorCondition::IntLess { value, .. } => *value,
                                _ => 0,
                            };
                            for (label, candidate) in [
                                (
                                    "==",
                                    AnimatorCondition::IntEquals {
                                        parameter: p.clone(),
                                        value: current,
                                    },
                                ),
                                (
                                    "!=",
                                    AnimatorCondition::IntNotEquals {
                                        parameter: p.clone(),
                                        value: current,
                                    },
                                ),
                                (
                                    ">",
                                    AnimatorCondition::IntGreater {
                                        parameter: p.clone(),
                                        value: current,
                                    },
                                ),
                                (
                                    "<",
                                    AnimatorCondition::IntLess {
                                        parameter: p,
                                        value: current,
                                    },
                                ),
                            ] {
                                if ui.selectable_label(cond == &candidate, label).clicked() {
                                    *cond = candidate;
                                    ui.close();
                                }
                            }
                        }
                        Some(AnimatorParam::Trigger {}) | None => {}
                    });
                match cond {
                    AnimatorCondition::FloatGreater { value, .. }
                    | AnimatorCondition::FloatLess { value, .. } => {
                        component_field::number(
                            ui,
                            value,
                            Text::AnimatorConditions,
                            0.05,
                            f32::MIN..=f32::MAX,
                        );
                    }
                    AnimatorCondition::IntEquals { value, .. }
                    | AnimatorCondition::IntNotEquals { value, .. }
                    | AnimatorCondition::IntGreater { value, .. }
                    | AnimatorCondition::IntLess { value, .. } => {
                        component_field::number(
                            ui,
                            value,
                            Text::AnimatorConditions,
                            0.2,
                            i32::MIN..=i32::MAX,
                        );
                    }
                    AnimatorCondition::IsTrue { .. }
                    | AnimatorCondition::IsFalse { .. }
                    | AnimatorCondition::Triggered { .. } => {}
                }
                if ui.small_button("×").clicked() {
                    remove_cond = Some(c_idx);
                }
            });
        }
        if let Some(c_idx) = remove_cond {
            transition.conditions.remove(c_idx);
            if transition.conditions.is_empty() && !transition.has_exit_time {
                transition.has_exit_time = true;
            }
        }
        if ui
            .add_enabled(
                !param_list.is_empty() && transition.conditions.len() < MAX_TRANSITION_CONDITIONS,
                egui::Button::new(format!("+ {}", Text::AnimatorAddCondition.plain())),
            )
            .clicked()
        {
            if let Some((pname, pdef)) = param_list.first() {
                transition
                    .conditions
                    .push(default_condition_for(pname, pdef));
            }
        }
    });
    remove
}

pub(super) fn default_condition_for(param_name: &str, param: &AnimatorParam) -> AnimatorCondition {
    match param {
        AnimatorParam::Bool { .. } => AnimatorCondition::IsTrue {
            parameter: param_name.to_owned(),
        },
        AnimatorParam::Float { .. } => AnimatorCondition::FloatGreater {
            parameter: param_name.to_owned(),
            value: 0.5,
        },
        AnimatorParam::Int { .. } => AnimatorCondition::IntEquals {
            parameter: param_name.to_owned(),
            value: 0,
        },
        AnimatorParam::Trigger {} => AnimatorCondition::Triggered {
            parameter: param_name.to_owned(),
        },
    }
}

fn condition_op_label(cond: &AnimatorCondition) -> &'static str {
    match cond {
        AnimatorCondition::IsTrue { .. } => "is true",
        AnimatorCondition::IsFalse { .. } => "is false",
        AnimatorCondition::Triggered { .. } => "triggered",
        AnimatorCondition::FloatGreater { .. } | AnimatorCondition::IntGreater { .. } => ">",
        AnimatorCondition::FloatLess { .. } | AnimatorCondition::IntLess { .. } => "<",
        AnimatorCondition::IntEquals { .. } => "==",
        AnimatorCondition::IntNotEquals { .. } => "!=",
    }
}

/// Edit Graph… on the State Machine section opens the Animator pane on
/// this Animator at the next frame.
pub(super) fn edit_graph_button(ui: &mut egui::Ui, component_id: &str) {
    if ui
        .button(Text::AnimatorEditGraph.plain())
        .on_hover_text(Text::AnimatorEditGraphTip.plain())
        .clicked()
    {
        ui.ctx()
            .data_mut(|data| data.insert_temp(graph_request_id(), component_id.to_owned()));
    }
}

/// The Animator Edit Graph… was pressed on, once.
pub(super) fn take_graph_request(ctx: &egui::Context) -> Option<String> {
    ctx.data_mut(|data| data.remove_temp::<String>(graph_request_id()))
}

fn graph_request_id() -> egui::Id {
    egui::Id::unique("animator-edit-graph")
}

//! The Behavior Tree card: blackboard rows, then the tree as an indented
//! list. Each change is one Inspector edit and one Undo step.
use super::component_ai_controller::{
    list_actions, number, picker, tag_picker, visible_field_width, ListEdit, Tags,
};
use super::component_field;
use super::component_workspace::component_audio;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    behavior_tree::{
        BehaviorTree, BlackboardEntry, BlackboardType, BlackboardValue, BtNode, SpotPrefer,
        SpotRule, DEFAULT_MEMORY, FULL_ANGLE, MAX_DEPTH, MAX_HEIGHT_OFFSET, MAX_KEYS, MAX_NODES,
        MAX_SPOT_COUNT, MAX_SPOT_RADIUS, MAX_SPOT_RULES, MAX_SPOT_WEIGHT, MIN_SPOT_COUNT,
        MIN_SPOT_INTERVAL,
    },
    component_scene::ObjectNode,
    physics_settings::PhysicsSettings,
};

pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    tree: &mut BehaviorTree,
    objects: &[ObjectNode],
    owner: &str,
    layers: &PhysicsSettings,
) {
    let tags = Tags { objects, owner };
    blackboard(ui, tree);
    ui.separator();
    ui.strong(Text::BtTree.plain())
        .on_hover_text(Text::BtTreeHelp.plain());
    let mut count = 0;
    tree.root.walk("root", 1, &mut |_, _, _| count += 1);
    edit_graph_button(ui);
    let context = Context {
        tags: &tags,
        keys: &tree.blackboard,
        room: count < MAX_NODES,
        layers,
    };
    node(ui, &mut tree.root, "root", 1, &context);
}

/// Edit Graph… under Tree opens Window → Behavior Tree at the next frame.
fn edit_graph_button(ui: &mut egui::Ui) {
    let response = ui
        .button(Text::BtEditGraph.plain())
        .on_hover_text(Text::BtEditGraphTip.plain());
    crate::editor_theme::paint_focus_ring(ui, &response);
    if response.clicked() {
        ui.ctx()
            .data_mut(|data| data.insert_temp(graph_request_id(), true));
    }
}

/// Whether Edit Graph… was pressed, once.
pub(in crate::scene_editor) fn take_graph_request(ctx: &egui::Context) -> bool {
    ctx.data_mut(|data| data.remove_temp::<bool>(graph_request_id()))
        .unwrap_or(false)
}

fn graph_request_id() -> egui::Id {
    egui::Id::unique("behavior-tree-edit-graph")
}

/// What every node row needs to know about the rest of the card.
pub(in crate::scene_editor) struct Context<'a> {
    pub(in crate::scene_editor) tags: &'a Tags<'a>,
    pub(in crate::scene_editor) keys: &'a [BlackboardEntry],
    pub(in crate::scene_editor) room: bool,
    /// The project's collision layers, which Blocking Layers lists.
    pub(in crate::scene_editor) layers: &'a PhysicsSettings,
}

impl Context<'_> {
    fn keys_of(&self, kinds: &[BlackboardType]) -> Vec<&str> {
        self.keys
            .iter()
            .filter(|entry| kinds.is_empty() || kinds.contains(&entry.kind))
            .map(|entry| entry.name.as_str())
            .collect()
    }
}

fn type_label(kind: BlackboardType) -> Text {
    match kind {
        BlackboardType::Number => Text::BtNumber,
        BlackboardType::Boolean => Text::BtBoolean,
        BlackboardType::Text => Text::BtTextKey,
        BlackboardType::Vector => Text::BtVector,
        BlackboardType::Object => Text::BtObject,
    }
}

fn uses(node: &BtNode, key: &str) -> bool {
    let mut used = false;
    node.walk("root", 1, &mut |node, _, _| {
        used |= match node {
            BtNode::CanSee { store, .. } | BtNode::HeardNoise { store, .. } => {
                store.as_deref() == Some(key)
            }
            BtNode::BlackboardIsSet { key: name }
            | BtNode::MoveTo { key: name }
            | BtNode::FindSpot { store: name, .. }
            | BtNode::SetBlackboard { key: name, .. } => name == key,
            _ => false,
        };
    });
    used
}

fn rename(node: &mut BtNode, from: &str, to: &str) {
    match node {
        BtNode::CanSee {
            store: Some(name), ..
        }
        | BtNode::HeardNoise {
            store: Some(name), ..
        }
        | BtNode::BlackboardIsSet { key: name }
        | BtNode::MoveTo { key: name }
        | BtNode::FindSpot { store: name, .. }
        | BtNode::SetBlackboard { key: name, .. }
            if name == from =>
        {
            to.clone_into(name);
        }
        _ => {}
    }
    if let Some(children) = node.children_mut() {
        for child in children {
            rename(child, from, to);
        }
    }
}

fn blackboard(ui: &mut egui::Ui, tree: &mut BehaviorTree) {
    ui.strong(Text::BtBlackboard.plain())
        .on_hover_text(Text::BtBlackboardHelp.plain());
    let mut remove = None;
    let mut renamed = None;
    for (index, entry) in tree.blackboard.iter_mut().enumerate() {
        let used = uses(&tree.root, &entry.name);
        ui.push_id(("key", index), |ui| {
            ui_kit::property_row_with_label(ui, Text::BtKeyName.plain(), |ui, label| {
                let before = entry.name.clone();
                let width = visible_field_width(ui);
                let response =
                    component_field::text(ui, &mut entry.name, |edit| edit.desired_width(width))
                        .labelled_by(label)
                        .on_hover_text(Text::BtKeyNameHelp.plain());
                crate::editor_theme::paint_focus_ring(ui, &response);
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::BtKeyName, response.id);
                if entry.name != before {
                    renamed = Some((before, entry.name.clone()));
                    component_field::note(ui, Text::BtKeyName);
                }
            });
            let selected = type_label(entry.kind).plain();
            let response = ui
                .add_enabled_ui(!used, |ui| {
                    if let Some(kind) = picker(
                        ui,
                        Text::BtKeyType,
                        selected,
                        BlackboardType::ALL
                            .into_iter()
                            .map(|kind| (kind, type_label(kind).plain())),
                    ) {
                        entry.kind = kind;
                        entry.value = None;
                    }
                })
                .response;
            if used {
                response.on_hover_text(Text::BtKeyInUse.plain());
            }
            let response = ui
                .add_enabled(!used, egui::Button::new(Text::BtRemoveKey.plain()))
                .on_hover_text(Text::BtRemoveKey.plain())
                .on_disabled_hover_text(Text::BtKeyInUse.plain());
            crate::editor_theme::paint_focus_ring(ui, &response);
            if response.clicked() {
                remove = Some(index);
            }
        });
    }
    if let Some((from, to)) = renamed {
        rename(&mut tree.root, &from, &to);
    }
    if let Some(index) = remove {
        tree.blackboard.remove(index);
        component_field::note(ui, Text::BtRemoveKey);
    }
    if ui
        .add_enabled(
            tree.blackboard.len() < MAX_KEYS,
            egui::Button::new(Text::BtAddKey.plain()),
        )
        .on_hover_text(Text::BtAddKey.plain())
        .on_disabled_hover_text(Text::BtKeyLimit.plain())
        .clicked()
    {
        let name = (1..)
            .map(|index| format!("key-{index}"))
            .find(|name| tree.key(name).is_none())
            .expect("a free key name");
        tree.blackboard.push(BlackboardEntry {
            name,
            kind: BlackboardType::Number,
            value: None,
        });
        component_field::note(ui, Text::BtAddKey);
    }
}

pub(in crate::scene_editor) fn node_label(node: &BtNode) -> Text {
    match node {
        BtNode::Selector { .. } => Text::BtSelector,
        BtNode::Sequence { .. } => Text::BtSequence,
        BtNode::TargetWithin { .. } => Text::AiTargetWithin,
        BtNode::CanSee { .. } => Text::BtCanSee,
        BtNode::HeardNoise { .. } => Text::BtHeardNoise,
        BtNode::BlackboardIsSet { .. } => Text::BtBlackboardIsSet,
        BtNode::MoveToTag { .. } => Text::BtMoveToTag,
        BtNode::MoveTo { .. } => Text::AiMoveTo,
        BtNode::FindSpot { .. } => Text::BtFindSpot,
        BtNode::Wait { .. } => Text::AiWait,
        BtNode::SetBlackboard { .. } => Text::BtSetBlackboard,
        BtNode::ScriptTask { .. } => Text::BtScriptTask,
        BtNode::ScriptCheck { .. } => Text::BtScriptCheck,
    }
}

/// The kinds a node can be, as the Node picker offers them: those that need
/// a key only when the blackboard has one that fits.
pub(in crate::scene_editor) fn node_options(context: &Context<'_>) -> Vec<Text> {
    let mut options = vec![
        Text::BtSelector,
        Text::BtSequence,
        Text::AiTargetWithin,
        Text::BtCanSee,
        Text::BtHeardNoise,
    ];
    if !context.keys.is_empty() {
        options.push(Text::BtBlackboardIsSet);
    }
    options.push(Text::BtMoveToTag);
    if !context
        .keys_of(&[BlackboardType::Object, BlackboardType::Vector])
        .is_empty()
    {
        options.push(Text::AiMoveTo);
    }
    if !context.keys_of(&[BlackboardType::Vector]).is_empty() {
        options.push(Text::BtFindSpot);
    }
    options.push(Text::AiWait);
    if !context.keys.is_empty() {
        options.push(Text::BtSetBlackboard);
    }
    options.extend([Text::BtScriptCheck, Text::BtScriptTask]);
    options
}

/// A new node of kind `choice`, as Add Node and the picker make it.
pub(in crate::scene_editor) fn new_node(choice: Text, context: &Context<'_>) -> BtNode {
    replacement(choice, &mut BtNode::Wait { seconds: 1.0 }, context)
}

/// A new node of the chosen kind. Composites start with one Wait so the
/// tree stays valid; a composite keeps the children it had.
fn replacement(choice: Text, old: &mut BtNode, context: &Context<'_>) -> BtNode {
    let children = old
        .children_mut()
        .map(std::mem::take)
        .filter(|children| !children.is_empty())
        .unwrap_or_else(|| vec![BtNode::Wait { seconds: 1.0 }]);
    let tag = || context.tags.default_tag();
    let key = |kinds: &[BlackboardType]| context.keys_of(kinds)[0].to_owned();
    match choice {
        Text::BtSelector => BtNode::Selector { children },
        Text::BtSequence => BtNode::Sequence { children },
        Text::AiTargetWithin => BtNode::TargetWithin {
            tag: tag(),
            distance: 5.0,
        },
        Text::BtCanSee => BtNode::CanSee {
            tag: tag(),
            distance: 10.0,
            angle: FULL_ANGLE,
            eye_height: 0.0,
            target_height: 0.0,
            blocking_layers: u32::MAX,
            store: None,
        },
        Text::BtHeardNoise => BtNode::HeardNoise {
            tag: None,
            memory: DEFAULT_MEMORY,
            store: context
                .keys_of(&[BlackboardType::Vector])
                .first()
                .map(|key| (*key).to_owned()),
        },
        Text::BtBlackboardIsSet => BtNode::BlackboardIsSet { key: key(&[]) },
        Text::BtMoveToTag => BtNode::MoveToTag { tag: tag() },
        Text::AiMoveTo => BtNode::MoveTo {
            key: key(&[BlackboardType::Object, BlackboardType::Vector]),
        },
        Text::BtFindSpot => BtNode::FindSpot {
            store: key(&[BlackboardType::Vector]),
            radius: 10.0,
            count: 64,
            interval: 1.0,
            rules: vec![
                SpotRule::HiddenFrom {
                    tag: tag(),
                    weight: 1.0,
                    required: true,
                },
                nearest_to_agent(),
            ],
        },
        Text::BtSetBlackboard => {
            let key = context.keys[0].clone();
            BtNode::SetBlackboard {
                value: Some(key.kind.sample()),
                key: key.name,
            }
        }
        // A script node keeps the function the other kind named.
        Text::BtScriptTask => BtNode::ScriptTask {
            function: function_of(old).unwrap_or("task").to_owned(),
        },
        Text::BtScriptCheck => BtNode::ScriptCheck {
            function: function_of(old).unwrap_or("check").to_owned(),
        },
        _ => BtNode::Wait { seconds: 1.0 },
    }
}

fn node(
    ui: &mut egui::Ui,
    node_value: &mut BtNode,
    path: &str,
    depth: usize,
    context: &Context<'_>,
) {
    ui.push_id(path, |ui| {
        let selected = node_label(node_value);
        node_editor(ui, node_value, context);
        let child_depth = depth + 1;
        let Some(children) = node_value.children_mut() else {
            return;
        };
        let help = if selected == Text::BtSelector {
            Text::BtSelectorHelp
        } else {
            Text::BtSequenceHelp
        };
        ui.weak(help.plain());
        let mut operation = None;
        ui.indent("children", |ui| {
            let count = children.len();
            for (index, child) in children.iter_mut().enumerate() {
                let child_path = format!("{path}.children[{index}]");
                ui.separator();
                node(ui, child, &child_path, child_depth, context);
                if let Some(edit) = list_actions(ui, index, count, count > 1, Text::BtRemoveNode) {
                    operation = Some((index, edit));
                }
            }
            let room = context.room && child_depth <= MAX_DEPTH;
            if ui
                .add_enabled(room, egui::Button::new(Text::BtAddNode.plain()))
                .on_hover_text(Text::BtAddNode.plain())
                .on_disabled_hover_text(Text::BtNodeLimit.plain())
                .clicked()
            {
                children.push(BtNode::Wait { seconds: 1.0 });
                component_field::note(ui, Text::BtAddNode);
            }
        });
        if let Some((index, edit)) = operation {
            match edit {
                ListEdit::Move(to) => children.swap(index, to),
                ListEdit::Remove => {
                    children.remove(index);
                }
            }
            component_field::note(ui, Text::BtNode);
        }
    });
}

/// The Node picker and the fields of one node, without its children: the
/// list draws them here and the graph beside the canvas.
pub(in crate::scene_editor) fn node_editor(
    ui: &mut egui::Ui,
    node_value: &mut BtNode,
    context: &Context<'_>,
) {
    let selected = node_label(node_value);
    if let Some(choice) = picker(
        ui,
        Text::BtNode,
        selected.plain(),
        node_options(context)
            .into_iter()
            .map(|label| (label, label.plain())),
    ) {
        *node_value = replacement(choice, node_value, context);
    }
    node_fields(ui, node_value, context);
}

fn key_picker(ui: &mut egui::Ui, property: Text, key: &mut String, options: &[&str]) {
    if let Some(chosen) = picker(ui, property, key, options.iter().map(|name| (*name, *name))) {
        chosen.clone_into(key);
    }
}

/// A number row with its own tip and range.
fn setting<N: component_field::FieldNumber>(
    ui: &mut egui::Ui,
    property: Text,
    tip: Text,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
) {
    ui_kit::property_row_with_label(ui, property.plain(), |ui, label| {
        component_field::number(ui, value, property, 0.05, range)
            .labelled_by(label)
            .on_hover_text(tip.plain());
    });
}

fn nearest_to_agent() -> SpotRule {
    SpotRule::AgentDistance {
        prefer: SpotPrefer::Near,
        weight: 1.0,
    }
}

fn rule_label(rule: &SpotRule) -> Text {
    match rule {
        SpotRule::AgentDistance { .. } => Text::BtSpotAgentDistance,
        SpotRule::TagDistance { .. } => Text::BtSpotTagDistance,
        SpotRule::HiddenFrom { .. } => Text::BtSpotHiddenFrom,
        SpotRule::VisibleTo { .. } => Text::BtSpotVisibleTo,
    }
}

/// A Find Spot node's rules, each with its fields and its own buttons.
fn spot_rules(ui: &mut egui::Ui, rules: &mut Vec<SpotRule>, context: &Context<'_>) {
    ui.weak(Text::BtSpotRulesHelp.plain());
    let count = rules.len();
    let mut operation = None;
    for (index, rule) in rules.iter_mut().enumerate() {
        ui.push_id(("rule", index), |ui| {
            spot_rule(ui, rule, context);
            if let Some(edit) = list_actions(ui, index, count, count > 1, Text::BtRemoveRule) {
                operation = Some((index, edit));
            }
        });
    }
    if let Some((index, edit)) = operation {
        match edit {
            ListEdit::Move(to) => rules.swap(index, to),
            ListEdit::Remove => {
                rules.remove(index);
            }
        }
        component_field::note(ui, Text::BtRule);
    }
    let response = ui
        .add_enabled(
            count < MAX_SPOT_RULES,
            egui::Button::new(Text::BtAddRule.plain()),
        )
        .on_hover_text(Text::BtAddRuleTip.plain())
        .on_disabled_hover_text(Text::BtRuleLimit.plain());
    crate::editor_theme::paint_focus_ring(ui, &response);
    if response.clicked() {
        rules.push(nearest_to_agent());
        component_field::note(ui, Text::BtAddRule);
    }
}

fn spot_rule(ui: &mut egui::Ui, rule: &mut SpotRule, context: &Context<'_>) {
    let selected = rule_label(rule);
    if let Some(choice) = picker(
        ui,
        Text::BtRule,
        selected.plain(),
        [
            Text::BtSpotAgentDistance,
            Text::BtSpotTagDistance,
            Text::BtSpotHiddenFrom,
            Text::BtSpotVisibleTo,
        ]
        .into_iter()
        .map(|label| (label, label.plain())),
    ) {
        // The new kind keeps the weight, and the tag when it has one.
        let weight = rule.weight();
        let tag = rule
            .tag()
            .map_or_else(|| context.tags.default_tag(), str::to_owned);
        let prefer = SpotPrefer::Near;
        let required = true;
        *rule = match choice {
            Text::BtSpotTagDistance => SpotRule::TagDistance {
                tag,
                prefer,
                weight,
            },
            Text::BtSpotHiddenFrom => SpotRule::HiddenFrom {
                tag,
                weight,
                required,
            },
            Text::BtSpotVisibleTo => SpotRule::VisibleTo {
                tag,
                weight,
                required,
            },
            _ => SpotRule::AgentDistance { prefer, weight },
        };
    }
    match rule {
        SpotRule::AgentDistance { prefer, weight } => {
            prefer_picker(ui, prefer);
            weight_field(ui, weight);
        }
        SpotRule::TagDistance {
            tag,
            prefer,
            weight,
        } => {
            tag_picker(ui, tag, context.tags);
            prefer_picker(ui, prefer);
            weight_field(ui, weight);
        }
        SpotRule::HiddenFrom {
            tag,
            weight,
            required,
        }
        | SpotRule::VisibleTo {
            tag,
            weight,
            required,
        } => {
            tag_picker(ui, tag, context.tags);
            ui_kit::property_row_with_label(ui, Text::BtSpotRequired.plain(), |ui, label| {
                let response = ui
                    .checkbox(required, "")
                    .labelled_by(label)
                    .on_hover_text(Text::BtSpotRequiredTip.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::BtSpotRequired, response.id);
                if response.changed() {
                    component_field::note(ui, Text::BtSpotRequired);
                }
            });
            // Every point that passes a required rule scores the same by it.
            if !*required {
                weight_field(ui, weight);
            }
        }
    }
}

fn prefer_picker(ui: &mut egui::Ui, prefer: &mut SpotPrefer) {
    let label = |prefer| match prefer {
        SpotPrefer::Near => Text::BtSpotNear,
        SpotPrefer::Far => Text::BtSpotFar,
    };
    if let Some(chosen) = picker(
        ui,
        Text::BtSpotPrefer,
        label(*prefer).plain(),
        [SpotPrefer::Near, SpotPrefer::Far]
            .into_iter()
            .map(|option| (option, label(option).plain())),
    ) {
        *prefer = chosen;
    }
}

fn weight_field(ui: &mut egui::Ui, weight: &mut f64) {
    setting(
        ui,
        Text::BtSpotWeight,
        Text::BtSpotWeightTip,
        weight,
        0.0..=MAX_SPOT_WEIGHT,
    );
}

/// The key a condition puts what it found in, or None.
fn store_picker(ui: &mut egui::Ui, store: &mut Option<String>, keys: &[&str]) {
    let none = Text::BtNoStore.plain();
    let selected = store.as_deref().unwrap_or(none);
    if let Some(chosen) = picker(
        ui,
        Text::BtStoreIn,
        selected,
        std::iter::once((None, none)).chain(keys.iter().map(|name| (Some(*name), *name))),
    ) {
        *store = chosen.map(str::to_owned);
    }
}

/// The tag a noise must have; empty for any noise.
fn noise_tag(ui: &mut egui::Ui, tag: &mut Option<String>) {
    let property = Text::BtNoiseTag;
    ui_kit::property_row_with_label(ui, property.plain(), |ui, label| {
        let mut text = tag.clone().unwrap_or_default();
        let width = visible_field_width(ui);
        let response = component_field::text(ui, &mut text, |edit| edit.desired_width(width))
            .labelled_by(label)
            .on_hover_text(Text::BtNoiseTagTip.plain());
        crate::editor_theme::paint_focus_ring(ui, &response);
        #[cfg(test)]
        component_field::remember_test_field(ui, property, response.id);
        let typed = (!text.is_empty()).then_some(text);
        if typed != *tag {
            *tag = typed;
            component_field::note(ui, property);
        }
    });
}

fn node_fields(ui: &mut egui::Ui, node: &mut BtNode, context: &Context<'_>) {
    match node {
        BtNode::Selector { .. } | BtNode::Sequence { .. } => {}
        BtNode::TargetWithin { tag, distance } => {
            tag_picker(ui, tag, context.tags);
            number(ui, Text::AiDistance, distance);
        }
        BtNode::CanSee {
            tag,
            distance,
            angle,
            eye_height,
            target_height,
            blocking_layers,
            store,
        } => {
            tag_picker(ui, tag, context.tags);
            number(ui, Text::AiDistance, distance);
            setting(ui, Text::BtAngle, Text::BtAngleTip, angle, 1.0..=FULL_ANGLE);
            let heights = -MAX_HEIGHT_OFFSET..=MAX_HEIGHT_OFFSET;
            setting(
                ui,
                Text::BtEyeHeight,
                Text::BtEyeHeightTip,
                eye_height,
                heights.clone(),
            );
            setting(
                ui,
                Text::BtTargetHeight,
                Text::BtTargetHeightTip,
                target_height,
                heights,
            );
            component_audio::blocking_layers(
                ui,
                blocking_layers,
                context.layers,
                Text::BtBlockingLayersTip,
            );
            store_picker(ui, store, &context.keys_of(&[BlackboardType::Object]));
        }
        BtNode::HeardNoise { tag, memory, store } => {
            noise_tag(ui, tag);
            setting(
                ui,
                Text::BtMemory,
                Text::BtMemoryTip,
                memory,
                0.0..=f64::MAX,
            );
            store_picker(ui, store, &context.keys_of(&[BlackboardType::Vector]));
        }
        BtNode::BlackboardIsSet { key } => key_picker(ui, Text::BtKey, key, &context.keys_of(&[])),
        BtNode::MoveToTag { tag } => tag_picker(ui, tag, context.tags),
        BtNode::MoveTo { key } => key_picker(
            ui,
            Text::BtKey,
            key,
            &context.keys_of(&[BlackboardType::Object, BlackboardType::Vector]),
        ),
        BtNode::FindSpot {
            store,
            radius,
            count,
            interval,
            rules,
        } => {
            setting(
                ui,
                Text::BtSpotRadius,
                Text::BtSpotRadiusTip,
                radius,
                0.1..=MAX_SPOT_RADIUS,
            );
            setting(
                ui,
                Text::BtSpotCount,
                Text::BtSpotCountTip,
                count,
                MIN_SPOT_COUNT..=MAX_SPOT_COUNT,
            );
            setting(
                ui,
                Text::BtSpotInterval,
                Text::BtSpotIntervalTip,
                interval,
                MIN_SPOT_INTERVAL..=f64::MAX,
            );
            let keys = context.keys_of(&[BlackboardType::Vector]);
            if let Some(chosen) = picker(
                ui,
                Text::BtStoreIn,
                store,
                keys.iter().map(|name| (*name, *name)),
            ) {
                chosen.clone_into(store);
            }
            spot_rules(ui, rules, context);
        }
        BtNode::Wait { seconds } => number(ui, Text::AiSeconds, seconds),
        BtNode::SetBlackboard { key, value } => {
            let before = key.clone();
            key_picker(ui, Text::BtKey, key, &context.keys_of(&[]));
            let kind = context
                .keys
                .iter()
                .find(|entry| entry.name == *key)
                .map(|entry| entry.kind);
            if *key != before {
                *value = kind.map(BlackboardType::sample);
            }
            let mut clear = value.is_none();
            ui_kit::property_row_with_label(ui, Text::BtClearKey.plain(), |ui, label| {
                if ui
                    .checkbox(&mut clear, "")
                    .labelled_by(label)
                    .on_hover_text(Text::BtClearKey.plain())
                    .changed()
                {
                    *value = if clear {
                        None
                    } else {
                        kind.map(BlackboardType::sample)
                    };
                    component_field::note(ui, Text::BtClearKey);
                }
            });
            if let Some(value) = value {
                value_field(ui, value);
            }
        }
        BtNode::ScriptTask { function } => function_field(ui, function, Text::BtFunctionTaskTip),
        BtNode::ScriptCheck { function } => {
            function_field(ui, function, Text::BtFunctionCheckTip);
        }
    }
}

/// The function a Script Task or Script Check names.
fn function_of(node: &BtNode) -> Option<&str> {
    match node {
        BtNode::ScriptTask { function } | BtNode::ScriptCheck { function } => Some(function),
        _ => None,
    }
}

fn function_field(ui: &mut egui::Ui, function: &mut String, tip: Text) {
    let property = Text::BtFunction;
    ui_kit::property_row_with_label(ui, property.plain(), |ui, label| {
        let before = function.clone();
        let width = visible_field_width(ui);
        let response = component_field::text(ui, function, |edit| edit.desired_width(width))
            .labelled_by(label)
            .on_hover_text(tip.plain());
        crate::editor_theme::paint_focus_ring(ui, &response);
        #[cfg(test)]
        component_field::remember_test_field(ui, property, response.id);
        if *function != before {
            component_field::note(ui, property);
        }
    });
}

fn value_field(ui: &mut egui::Ui, value: &mut BlackboardValue) {
    let property = Text::BtValue;
    ui_kit::property_row_with_label(ui, property.plain(), |ui, label| match value {
        BlackboardValue::Boolean(on) => {
            if ui.checkbox(on, "").labelled_by(label).changed() {
                component_field::note(ui, property);
            }
        }
        BlackboardValue::Number(number) => {
            component_field::number(ui, number, property, 0.1, f64::MIN..=f64::MAX)
                .labelled_by(label);
        }
        BlackboardValue::Vector(vector) => {
            for axis in vector {
                component_field::number(ui, axis, property, 0.1, f64::MIN..=f64::MAX)
                    .labelled_by(label);
            }
        }
        BlackboardValue::Text(text) => {
            let before = text.clone();
            let width = visible_field_width(ui);
            component_field::text(ui, text, |edit| edit.desired_width(width)).labelled_by(label);
            if *text != before {
                component_field::note(ui, property);
            }
        }
    });
}

pub(in crate::scene_editor) fn play_values(
    ui: &mut egui::Ui,
    tree: &BehaviorTree,
    state: Option<&rot_behavior::BehaviorTreeSnapshot>,
) {
    let running = state.and_then(|state| state.running.as_deref());
    ui_kit::property_row(ui, Text::BtRunningNode.plain(), |ui| {
        let label = match running {
            Some(path) => {
                let kind = tree
                    .root
                    .at_path(path)
                    .map_or(Text::BtNode, node_label)
                    .plain();
                format!("{kind} ({path})")
            }
            None => Text::BtNothingRunning.plain().to_owned(),
        };
        ui.add(egui::Label::new(&label).truncate())
            .on_hover_text(label);
    });
    for (index, entry) in tree.blackboard.iter().enumerate() {
        let value = state
            .and_then(|state| state.blackboard.get(index))
            .filter(|(name, _, _)| *name == entry.name)
            .and_then(|(_, _, value)| value.as_ref());
        ui_kit::property_row(ui, &entry.name, |ui| {
            let text = value.map_or_else(|| Text::BtUnset.plain().to_owned(), show);
            ui.add(egui::Label::new(&text).truncate())
                .on_hover_text(text);
        });
    }
}

/// A blackboard value as Play Values shows it.
pub(in crate::scene_editor) fn show(value: &BlackboardValue) -> String {
    match value {
        BlackboardValue::Boolean(value) => value.to_string(),
        BlackboardValue::Number(value) => format!("{value:.3}"),
        BlackboardValue::Vector([x, y, z]) => format!("{x:.2}, {y:.2}, {z:.2}"),
        BlackboardValue::Text(text) => text.clone(),
    }
}

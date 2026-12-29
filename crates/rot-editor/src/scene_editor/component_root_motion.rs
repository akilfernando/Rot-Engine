//! Inspector rows for an Animator's Root Motion: the Apply Root Motion tick,
//! the root bone from the binding, and the object the travel moves.
use super::{combo_focus::ComboFocus, component_field};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::{AnimationBinding, RootMotion};

const NODE: &str = "animator-root-node";
const TARGET: &str = "animator-root-target";

/// The id of a picker item in the last frame, for keyboard tests.
#[cfg(test)]
pub(super) fn test_item(ctx: &egui::Context, label: &str) -> Option<egui::Id> {
    ctx.data(|data| data.get_temp(egui::Id::unique("root-motion-item").with(label)))
}

#[cfg(test)]
fn remember_item(ui: &egui::Ui, label: &str, id: egui::Id) {
    ui.data_mut(|data| data.insert_temp(egui::Id::unique("root-motion-item").with(label), id));
}

/// The bone a creator most likely means: one named Root or Hips, else the
/// highest bound node.
fn default_node(binding: &AnimationBinding) -> Option<String> {
    let named = |name: &str| {
        binding.targets.keys().find(|path| {
            path.rsplit('/')
                .next()
                .is_some_and(|last| last.eq_ignore_ascii_case(name))
        })
    };
    named("Root")
        .or_else(|| named("Hips"))
        .or_else(|| {
            binding
                .targets
                .keys()
                .min_by_key(|path| (path.matches('/').count(), path.len()))
        })
        .cloned()
}

/// The object Root Motion should move: the nearest of the Animator's object
/// and its parents with an enabled Character Controller, so walls stop it.
/// `None` is the Animator's own object.
fn default_target(chain: &[&ObjectNode]) -> Option<String> {
    let index = chain.iter().position(|object| {
        object.components.iter().any(|component| {
            component.enabled && matches!(component.kind, Component::CharacterController { .. })
        })
    })?;
    (index > 0).then(|| chain[index].id.clone())
}

/// The Root Motion the Apply Root Motion tick gives the Animator on object
/// `owner`: the likely root bone, moving the nearest object with a Character
/// Controller. `None` when the binding has no bone.
pub(super) fn turned_on(
    binding: &AnimationBinding,
    owner: &str,
    objects: &[ObjectNode],
) -> Option<RootMotion> {
    let chain = chain(owner, objects);
    default_node(binding).map(|node| RootMotion {
        node,
        target: default_target(&chain),
        include_height: false,
    })
}

/// The Animator's object, then each parent up to the scene root.
fn chain<'a>(owner: &str, objects: &'a [ObjectNode]) -> Vec<&'a ObjectNode> {
    let mut chain = Vec::new();
    let mut at = objects.iter().find(|object| object.id == owner);
    while let Some(object) = at {
        chain.push(object);
        at = object
            .parent
            .as_deref()
            .and_then(|parent| objects.iter().find(|object| object.id == parent));
    }
    chain
}

fn node_label(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Draw the rows. The draft changes in place; each pick is one edit.
pub(super) fn fields(
    ui: &mut egui::Ui,
    root_motion: &mut Option<RootMotion>,
    binding: &AnimationBinding,
    owner: &str,
    objects: &[ObjectNode],
) {
    let chain = chain(owner, objects);
    let mut on = root_motion.is_some();
    let tick = ui
        .checkbox(&mut on, Text::AnimatorRootMotion.plain())
        .on_hover_text(Text::AnimatorRootMotionTip.plain());
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::AnimatorRootMotion, tick.id);
    if tick.changed() {
        component_field::note(ui, Text::AnimatorRootMotion);
        *root_motion = if on {
            turned_on(binding, owner, objects)
        } else {
            None
        };
    }
    let Some(root) = root_motion.as_mut() else {
        return;
    };
    ui_kit::property_row_with_label(ui, Text::AnimatorRootNode.plain(), |ui, label| {
        let focus = ComboFocus::capture(ui, NODE);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(NODE)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(node_label(&root.node))
            .show_ui(ui, |ui| {
                for path in binding.targets.keys() {
                    let item = ui
                        .selectable_label(root.node == *path, node_label(path))
                        .on_hover_text(path);
                    #[cfg(test)]
                    remember_item(ui, node_label(path), item.id);
                    if item.clicked() {
                        if root.node != *path {
                            component_field::note(ui, Text::AnimatorRootNode);
                            root.node.clone_from(path);
                        }
                        picked = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(root.node.as_str());
        focus.restore(ui, &response, picked);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::AnimatorRootNode, response.id);
    });
    let name = |id: Option<&str>| match id {
        None => Text::AnimatorRootTargetSelf.plain().to_owned(),
        Some(id) => chain
            .iter()
            .find(|object| object.id == id)
            .map_or_else(|| id.to_owned(), |object| object.name.clone()),
    };
    ui_kit::property_row_with_label(ui, Text::AnimatorRootTarget.plain(), |ui, label| {
        let focus = ComboFocus::capture(ui, TARGET);
        let mut picked = false;
        let response = egui::ComboBox::from_id_salt(TARGET)
            .width(ui.available_width())
            .wrap_mode(egui::TextWrapMode::Truncate)
            .selected_text(name(root.target.as_deref()))
            .show_ui(ui, |ui| {
                let choices = std::iter::once(None)
                    .chain(chain.iter().skip(1).map(|object| Some(&object.id)));
                for choice in choices {
                    let selected = root.target.as_ref() == choice;
                    let shown = name(choice.map(String::as_str));
                    let item = ui.selectable_label(selected, &shown);
                    #[cfg(test)]
                    remember_item(ui, &shown, item.id);
                    if item.clicked() {
                        if !selected {
                            component_field::note(ui, Text::AnimatorRootTarget);
                            root.target = choice.cloned();
                        }
                        picked = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::AnimatorRootTargetTip.plain());
        focus.restore(ui, &response, picked);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::AnimatorRootTarget, response.id);
    });
    let height = ui
        .checkbox(&mut root.include_height, Text::AnimatorRootHeight.plain())
        .on_hover_text(Text::AnimatorRootHeightTip.plain());
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::AnimatorRootHeight, height.id);
    if height.changed() {
        component_field::note(ui, Text::AnimatorRootHeight);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn the_default_target_is_the_nearest_object_with_a_character_controller() {
        let node = |id: &str, controller: Option<bool>| ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            transform: Default::default(),
            components: controller
                .map(|enabled| rot_scene::component_scene::ComponentInstance {
                    id: format!("{id}-controller"),
                    enabled,
                    kind: serde_json::from_value(serde_json::json!({
                        "type": "character_controller", "radius": 0.3, "height": 1.8,
                        "offset": [0.0, 0.9, 0.0]
                    }))
                    .unwrap(),
                })
                .into_iter()
                .collect(),
        };
        let (rig, body, off, top) = (
            node("rig", None),
            node("body", Some(true)),
            node("off", Some(false)),
            node("top", Some(true)),
        );
        assert_eq!(
            default_target(&[&rig, &body, &top]).as_deref(),
            Some("body")
        );
        assert_eq!(default_target(&[&rig, &off, &top]).as_deref(), Some("top"));
        assert_eq!(default_target(&[&body, &top]), None);
        assert_eq!(default_target(&[&rig, &off]), None);
    }

    #[test]
    fn the_default_bone_is_root_or_hips_before_the_highest_node() {
        let binding = |paths: &[&str]| AnimationBinding {
            clip: "walk".into(),
            looping: true,
            targets: paths
                .iter()
                .map(|path| ((*path).to_owned(), "id".to_owned()))
                .collect::<BTreeMap<_, _>>(),
        };
        assert_eq!(
            default_node(&binding(&["Runner", "Runner/Root", "Runner/Root/Hips"])).as_deref(),
            Some("Runner/Root")
        );
        assert_eq!(
            default_node(&binding(&["Fig", "Fig/Pelvis/Hips", "Fig/Pelvis"])).as_deref(),
            Some("Fig/Pelvis/Hips")
        );
        assert_eq!(
            default_node(&binding(&["Fig/A/B", "Fig/A"])).as_deref(),
            Some("Fig/A")
        );
    }
}

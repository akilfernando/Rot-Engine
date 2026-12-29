//! The settings of the two nodes a project or a material decides: which
//! Shader Value a Shared Value reads, and a Switch's name and default.
use super::{option, picker};
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::shader_values::{ShaderValueKind, ShaderValues};
use rot_scene::{MaterialGraphError, MaterialNodeKind, MaterialValueType, OpaqueMaterial};

/// The graph type that reads a Shader Value, or `None` for the vectors a
/// graph has no wire for.
fn graph_type(kind: ShaderValueKind) -> Option<MaterialValueType> {
    match kind {
        ShaderValueKind::Number => Some(MaterialValueType::Float),
        ShaderValueKind::Color | ShaderValueKind::Vector3 => Some(MaterialValueType::Color),
        ShaderValueKind::Vector2 | ShaderValueKind::Vector4 => None,
    }
}

/// Refuse a graph that reads a Shader Value the project does not have, or
/// has as another type. A graph that reads none is not checked.
pub(in crate::scene_editor) fn check_shared(
    material: &OpaqueMaterial,
    shared: Option<&ShaderValues>,
) -> Result<(), MaterialGraphError> {
    let Some(graph) = material.material_graph.as_deref() else {
        return Ok(());
    };
    let declared = shared.map_or(&[][..], ShaderValues::declared);
    for node in &graph.authored().nodes {
        let MaterialNodeKind::SharedValue { name, value_type } = &node.kind else {
            continue;
        };
        let problem = match declared.iter().find(|value| value.name == *name) {
            None => format!(
                "shared.{name} is not a Shader Value of this project. Add it in Project Settings › Shader Values or pick another."
            ),
            Some(value) => match graph_type(value.kind) {
                Some(ty) if ty == *value_type => continue,
                Some(_) => format!(
                    "shared.{name} is a {} in Project Settings. Pick it again.",
                    value.kind.name()
                ),
                None => format!(
                    "shared.{name} is a {}, which a graph cannot read. Pick a Number, Vector 3 or Color.",
                    value.kind.name()
                ),
            },
        };
        return Err(MaterialGraphError {
            node: Some(node.id.clone()),
            port: None,
            input: None,
            message: problem,
        });
    }
    // A function's own nodes are only in the text.
    match material.surface_shader.as_ref() {
        Some(source) if source.contains("shared.") => rot_render::validate_surface_shader(
            &rot_render::resolve_surface_shader(source, &material.shader_switches, shared),
        )
        .map_err(|message| MaterialGraphError {
            node: None,
            port: None,
            input: None,
            message,
        }),
        _ => Ok(()),
    }
}

/// Which Shader Value the node reads; its type follows. Returns whether
/// the node changed.
pub(super) fn shared_fields(
    ui: &mut egui::Ui,
    name: &mut String,
    value_type: &mut MaterialValueType,
    shared: Option<&ShaderValues>,
) -> bool {
    let choices: Vec<_> = shared
        .map_or(&[][..], ShaderValues::declared)
        .iter()
        .filter_map(|value| Some((value.name.as_str(), graph_type(value.kind)?)))
        .collect();
    let mut changed = false;
    let current = if name.is_empty() {
        "—"
    } else {
        name.as_str()
    }
    .to_owned();
    picker(
        ui,
        "graph_shared_value",
        Text::MaterialGraphSharedValueName.plain(),
        &current,
        |ui| {
            for &(choice, ty) in &choices {
                if option(ui, name == choice, choice) {
                    changed = name != choice || *value_type != ty;
                    choice.clone_into(name);
                    *value_type = ty;
                    return true;
                }
            }
            false
        },
    );
    if choices.is_empty() {
        ui.add(
            egui::Label::new(egui::RichText::new(Text::MaterialGraphNoSharedValues.plain()).weak())
                .wrap(),
        );
    } else if !name.is_empty() && !choices.iter().any(|(choice, _)| name == choice) {
        let missing = Text::MaterialGraphSharedValueMissing.plain();
        ui_kit::status_warning(ui, missing).on_hover_text(missing);
    }
    changed
}

/// A Switch's name and what it is where a material does not set it.
pub(super) fn switch_fields(ui: &mut egui::Ui, name: &mut String, default: &mut bool) -> bool {
    let mut edited = name.clone();
    ui_kit::property_row_with_label(ui, Text::MaterialGraphSwitchName.plain(), |ui, label| {
        let width = ui.available_width();
        component_field::text(ui, &mut edited, |edit| {
            edit.desired_width(width).clip_text(true).char_limit(64)
        })
        .labelled_by(label)
        .on_hover_text(Text::MaterialGraphSwitchNameTip.plain());
    });
    let mut changed = edited.trim() != name;
    if changed {
        *name = edited.trim().to_owned();
    }
    ui_kit::property_row_with_label(ui, Text::MaterialGraphSwitchDefault.plain(), |ui, label| {
        changed |= ui
            .checkbox(default, "")
            .labelled_by(label)
            .on_hover_text(Text::MaterialGraphSwitchDefaultTip.plain())
            .changed();
    });
    changed
}

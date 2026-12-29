//! Material Functions in the graph canvas: Function cards in a material,
//! and a function file open in the same canvas, with its inputs and output
//! set beside the nodes.
use super::{kind_groups, kind_name, option, picker, type_name, Draft};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::{
    LoadedMaterialFunction, MaterialFunction, MaterialFunctionInput, MaterialFunctionOutput,
    MaterialGraph, MaterialNode, MaterialNodeKind, MaterialValueType, MAX_MATERIAL_FUNCTION_INPUTS,
    MAX_MATERIAL_FUNCTION_INPUT_NAME_BYTES,
};
use std::borrow::Cow;
use std::sync::Arc;

/// A function file Add Node offers and a Function card names.
#[derive(Clone, Debug)]
pub(in crate::scene_editor) struct FunctionFile {
    pub(in crate::scene_editor) id: String,
    /// The file name without its ending.
    pub(in crate::scene_editor) name: String,
    /// The file as read, or `None` when it does not read as a function.
    pub(in crate::scene_editor) loaded: Option<LoadedMaterialFunction>,
}

/// One Add Node group: its heading, then each entry's label and node.
pub(super) type AddGroup = (Option<Text>, Vec<(String, MaterialNodeKind)>);

/// A function file open in the canvas.
pub(in crate::scene_editor) struct FunctionMode {
    pub(in crate::scene_editor) asset: String,
    pub(in crate::scene_editor) name: String,
    /// The file's bytes when it was opened; Apply writes only over these.
    pub(in crate::scene_editor) before: Arc<[u8]>,
    pub(in crate::scene_editor) inputs: Vec<MaterialFunctionInput>,
    pub(in crate::scene_editor) output: MaterialFunctionOutput,
    /// The material graph to return to.
    pub(in crate::scene_editor) material: Draft,
}

/// The graph Node Preview reads: in a function, each Function Input reads
/// 0, since only a material connects it.
pub(super) fn preview_graph(graph: &MaterialGraph) -> Cow<'_, MaterialGraph> {
    if !graph
        .nodes
        .iter()
        .any(|node| matches!(node.kind, MaterialNodeKind::FunctionInput { .. }))
    {
        return Cow::Borrowed(graph);
    }
    let nodes = graph
        .nodes
        .iter()
        .map(|node| match &node.kind {
            MaterialNodeKind::FunctionInput { value_type, .. } => MaterialNode {
                kind: match value_type {
                    MaterialValueType::Float => MaterialNodeKind::Float {
                        value: 0.0,
                        parameter: None,
                    },
                    MaterialValueType::Color => MaterialNodeKind::Color {
                        value: [0.0; 3],
                        parameter: None,
                    },
                },
                ..node.clone()
            },
            _ => node.clone(),
        })
        .collect();
    Cow::Owned(MaterialGraph { nodes })
}

impl Draft {
    /// Open `function`, the file `file` read from `before`, in this canvas.
    /// Cancel or Apply returns to this material graph.
    pub(in crate::scene_editor) fn open_function(
        self,
        file: &FunctionFile,
        before: Arc<[u8]>,
        function: MaterialFunction,
    ) -> Self {
        let functions = self.functions.clone();
        let mut draft = Self::new(MaterialGraph {
            nodes: function.nodes,
        });
        draft.functions = functions;
        draft.opacity_applies = self.opacity_applies;
        draft.function = Some(Box::new(FunctionMode {
            asset: file.id.clone(),
            name: file.name.clone(),
            before,
            inputs: function.inputs,
            output: function.output,
            material: self,
        }));
        draft
    }

    /// The material graph this function was opened from, or this draft.
    pub(in crate::scene_editor) fn close_function(self) -> Self {
        match self.function {
            Some(function) => function.material,
            None => self,
        }
    }

    pub(in crate::scene_editor) fn function_mode(&self) -> Option<&FunctionMode> {
        self.function.as_deref()
    }

    #[cfg(test)]
    pub(in crate::scene_editor) fn function_mode_mut(&mut self) -> Option<&mut FunctionMode> {
        self.function.as_deref_mut()
    }

    /// The open function as it stands in the canvas.
    pub(in crate::scene_editor) fn function_body(&self) -> Option<MaterialFunction> {
        let function = self.function.as_deref()?;
        Some(MaterialFunction {
            inputs: function.inputs.clone(),
            nodes: self.graph.nodes.clone(),
            output: function.output.clone(),
        })
    }

    /// The material graph the material preview draws: with a function
    /// open, the material it was opened from using the function as edited.
    pub(in crate::scene_editor) fn material_graph(&self) -> MaterialGraph {
        let (Some(function), Some(body)) = (self.function.as_deref(), self.function_body()) else {
            return self.graph.clone();
        };
        let mut graph = function.material.graph.clone();
        graph.refresh_function(
            &function.asset,
            &LoadedMaterialFunction {
                digest: String::new(),
                body: Arc::new(body),
            },
        );
        graph
    }

    /// Give each Function node that places `asset` the file as written.
    pub(in crate::scene_editor) fn refresh_function(
        &mut self,
        asset: &str,
        loaded: &LoadedMaterialFunction,
    ) {
        self.graph.refresh_function(asset, loaded);
    }

    /// The Add Node menu: the usual groups and, in a material, the
    /// project's function files; in a function, its inputs instead.
    pub(super) fn add_groups(&self) -> Vec<AddGroup> {
        let mut groups: Vec<_> = kind_groups()
            .into_iter()
            .map(|(group, kinds)| {
                let kinds = kinds
                    .into_iter()
                    .map(|kind| (kind_name(&kind).to_owned(), kind))
                    .collect();
                (group, kinds)
            })
            .collect();
        // A function places other function files, never itself.
        let own = self
            .function
            .as_ref()
            .map(|function| function.asset.as_str());
        let files = (
            Text::MaterialGraphFunctions,
            self.functions
                .iter()
                .filter(|file| Some(file.id.as_str()) != own)
                .filter_map(|file| {
                    let loaded = file.loaded.as_ref()?;
                    Some((
                        file.name.clone(),
                        MaterialNodeKind::Function {
                            function: file.id.clone(),
                            inputs: Default::default(),
                            digest: loaded.digest.clone(),
                            body: Arc::clone(&loaded.body),
                        },
                    ))
                })
                .collect(),
        );
        let mut extra = vec![files];
        if let Some(function) = &self.function {
            extra.insert(
                0,
                (
                    Text::MaterialFunctionInputs,
                    function
                        .inputs
                        .iter()
                        .map(|input| {
                            (
                                format!(
                                    "{} · {}",
                                    Text::MaterialGraphFunctionInput.plain(),
                                    input.name
                                ),
                                MaterialNodeKind::FunctionInput {
                                    name: input.name.clone(),
                                    value_type: input.value_type,
                                },
                            )
                        })
                        .collect(),
                ),
            );
        }
        // Before the Output, which sits last under a separator.
        for (text, kinds) in extra {
            let at = groups.len() - 1;
            groups.insert(at, (Some(text), kinds));
        }
        groups
    }

    /// The card's title: a Function node's file name, a Function Input's
    /// input name, else the node type.
    pub(super) fn card_title(&self, kind: &MaterialNodeKind) -> String {
        match kind {
            MaterialNodeKind::Function { function, .. } => self.function_name(function),
            MaterialNodeKind::FunctionInput { name, .. } => {
                format!("{} · {name}", Text::MaterialGraphFunctionInput.plain())
            }
            MaterialNodeKind::SharedValue { name, .. } | MaterialNodeKind::Switch { name, .. }
                if !name.is_empty() =>
            {
                format!("{} · {name}", kind_name(kind))
            }
            _ => kind_name(kind).to_owned(),
        }
    }

    /// A node as pickers list it: its title and ID.
    pub(super) fn node_name(&self, node: &MaterialNode) -> String {
        format!("{} · {}", self.card_title(&node.kind), node.id)
    }

    fn function_name(&self, id: &str) -> String {
        self.functions
            .iter()
            .find(|file| file.id == id)
            .map_or_else(
                || Text::MaterialGraphFunction.plain().to_owned(),
                |file| file.name.clone(),
            )
    }

    /// A Function node's file, with Edit Function… or the warning that the
    /// file is missing; a Function Input's input. Returns whether the node
    /// changed.
    pub(super) fn function_node_fields(&mut self, ui: &mut egui::Ui, index: usize) -> bool {
        match &self.graph.nodes[index].kind {
            MaterialNodeKind::Function { function, .. } => {
                let file = self.functions.iter().find(|file| file.id == *function);
                let name = self.function_name(function);
                ui_kit::property_row(ui, Text::MaterialGraphFunctionFile.plain(), |ui| {
                    ui.add(egui::Label::new(&name).truncate());
                });
                if file.is_none_or(|file| file.loaded.is_none()) {
                    let missing = Text::MaterialGraphFunctionMissing.plain();
                    ui_kit::status_warning(ui, missing).on_hover_text(missing);
                } else if self.function.is_some() {
                    // Inside a function, a placed function is edited from
                    // a material that places it.
                } else if ui_kit::button(ui, Text::MaterialGraphEditFunction.plain())
                    .on_hover_text(Text::MaterialGraphEditFunctionTip.plain())
                    .clicked()
                {
                    self.edit_function = Some(index);
                }
                false
            }
            MaterialNodeKind::FunctionInput { name, .. } => {
                let Some(function) = self.function.as_deref() else {
                    return false;
                };
                let mut chosen = None;
                picker(
                    ui,
                    "graph_function_input",
                    Text::MaterialGraphFunctionInput.plain(),
                    name,
                    |ui| {
                        for input in &function.inputs {
                            if option(ui, input.name == *name, &input.name) {
                                chosen = Some(input.clone());
                                return true;
                            }
                        }
                        false
                    },
                );
                let Some(input) = chosen.filter(|input| input.name != *name) else {
                    return false;
                };
                self.graph.nodes[index].kind = MaterialNodeKind::FunctionInput {
                    name: input.name,
                    value_type: input.value_type,
                };
                // Its readers may now take another type.
                true
            }
            _ => false,
        }
    }

    /// The open function's inputs and output. Returns whether they changed.
    pub(super) fn function_inspector(&mut self, ui: &mut egui::Ui) -> bool {
        let Some(mut function) = self.function.take() else {
            return false;
        };
        let mut changed = false;
        ui_kit::section_title(ui, Text::MaterialFunctionInputs.plain());
        let mut removed = None;
        for (number, input) in function.inputs.iter_mut().enumerate() {
            ui.push_id(("function_input", number), |ui| {
                let before = input.clone();
                ui_kit::property_row_with_label(
                    ui,
                    Text::MaterialFunctionInputName.plain(),
                    |ui, label| {
                        let width = ui.available_width();
                        super::component_field::text(ui, &mut input.name, |edit| {
                            edit.desired_width(width)
                                .clip_text(true)
                                .char_limit(MAX_MATERIAL_FUNCTION_INPUT_NAME_BYTES)
                        })
                        .labelled_by(label);
                    },
                );
                type_picker(
                    ui,
                    "function_input_type",
                    Text::MaterialFunctionInputType,
                    &mut input.value_type,
                );
                if *input != before {
                    // The Function Input nodes follow their input.
                    for node in &mut self.graph.nodes {
                        if let MaterialNodeKind::FunctionInput { name, value_type } = &mut node.kind
                        {
                            if *name == before.name {
                                name.clone_from(&input.name);
                                *value_type = input.value_type;
                            }
                        }
                    }
                    changed = true;
                }
                if ui_kit::button(ui, Text::MaterialFunctionRemoveInput.plain()).clicked() {
                    removed = Some(number);
                }
            });
            ui.separator();
        }
        if let Some(number) = removed {
            let input = function.inputs.remove(number);
            let readers: Vec<String> = self
                .graph
                .nodes
                .iter()
                .filter(|node| {
                    matches!(&node.kind, MaterialNodeKind::FunctionInput { name, .. } if *name == input.name)
                })
                .map(|node| node.id.clone())
                .collect();
            self.graph.nodes.retain(|node| !readers.contains(&node.id));
            self.function = Some(function);
            for id in &readers {
                self.disconnect(id);
            }
            function = self.function.take().expect("put back above");
            let kept = self
                .canvas
                .selected
                .filter(|&index| index < self.graph.nodes.len());
            self.canvas.select_only(kept);
            changed = true;
        }
        if ui
            .add_enabled(
                function.inputs.len() < MAX_MATERIAL_FUNCTION_INPUTS,
                egui::Button::new(Text::MaterialFunctionAddInput.plain()),
            )
            .clicked()
        {
            let name = (1..)
                .map(|number| format!("Input {number}"))
                .find(|name| function.inputs.iter().all(|input| input.name != *name))
                .expect("inputs are bounded");
            function.inputs.push(MaterialFunctionInput {
                name,
                value_type: MaterialValueType::Float,
            });
            changed = true;
        }

        ui_kit::section_title(ui, Text::MaterialGraphOutput.plain());
        changed |= type_picker(
            ui,
            "function_output_type",
            Text::MaterialFunctionOutputType,
            &mut function.output.value_type,
        );
        let types = self.graph.output_types();
        let current = function.output.source.clone();
        let current_name = current
            .as_deref()
            .and_then(|id| self.graph.nodes.iter().find(|node| node.id == id))
            .map(|node| self.node_name(node));
        let mut selection = None;
        picker(
            ui,
            "function_output_source",
            Text::MaterialFunctionOutputSource.plain(),
            current_name
                .as_deref()
                .or(current.as_deref())
                .unwrap_or(Text::MaterialGraphNoSource.plain()),
            |ui| {
                if option(ui, current.is_none(), Text::MaterialGraphDisconnect.plain()) {
                    selection = Some(None);
                    return true;
                }
                for (index, node) in self.graph.nodes.iter().enumerate() {
                    if types[index] == Some(function.output.value_type)
                        && option(
                            ui,
                            current.as_deref() == Some(node.id.as_str()),
                            self.node_name(node),
                        )
                    {
                        selection = Some(Some(node.id.clone()));
                        return true;
                    }
                }
                false
            },
        );
        if let Some(source) = selection.filter(|source| *source != current) {
            function.output.source = source;
            changed = true;
        }
        ui.separator();
        self.function = Some(function);
        changed
    }
}

/// A Float or Color picker. Returns whether the choice changed.
fn type_picker(ui: &mut egui::Ui, salt: &str, label: Text, value: &mut MaterialValueType) -> bool {
    let mut changed = false;
    picker(ui, salt, label.plain(), type_name(*value), |ui| {
        for choice in [MaterialValueType::Float, MaterialValueType::Color] {
            if option(ui, *value == choice, type_name(choice)) {
                changed |= *value != choice;
                *value = choice;
                return true;
            }
        }
        false
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::MaterialPort;

    #[test]
    fn material_graph_add_node_offers_function_files_and_the_card_names_their_inputs() {
        let body: MaterialFunction = serde_json::from_value(serde_json::json!({
            "inputs": [{"name": "Speed", "type": "float"}],
            "nodes": [
                {"id":"in","position":[0,0],"kind":{"type":"function_input","name":"Speed","value_type":"float"}},
                {"id":"twice","position":[0,0],"kind":{"type":"add","a":"in","b":"in"}}
            ],
            "output": {"type": "float", "source": "twice"}
        }))
        .unwrap();
        let bytes: Arc<[u8]> = body.to_json().into_bytes().into();
        let file = FunctionFile {
            id: "matfn-scroll".into(),
            name: "Scroll".into(),
            loaded: Some(LoadedMaterialFunction::read(&bytes).unwrap()),
        };
        let mut draft = Draft::new(MaterialGraph::default());
        draft.functions = vec![file.clone()];
        let groups = draft.add_groups();
        let (_, functions) = groups
            .iter()
            .find(|(group, _)| matches!(group, Some(Text::MaterialGraphFunctions)))
            .unwrap();
        assert_eq!(functions.len(), 1);
        assert_eq!(functions[0].0, "Scroll");
        draft.add_node(functions[0].1.clone());
        let index = draft.graph.nodes.len() - 1;
        let kind = &draft.graph.nodes[index].kind;
        assert_eq!(draft.card_title(kind), "Scroll");
        let types = draft.graph.output_types();
        assert_eq!(
            draft.port_label(&types, index, MaterialPort::Input(0)),
            "Speed · Float"
        );

        // Edit Function… opens the file in the same canvas, with its inputs
        // offered as nodes and read as 0 by Node Preview.
        let opened = draft.open_function(&file, bytes, body.clone());
        assert_eq!(opened.function_body().unwrap(), body);
        // A function may place other function files, but not itself.
        let groups = opened.add_groups();
        assert!(groups
            .iter()
            .filter(|(group, _)| matches!(group, Some(Text::MaterialGraphFunctions)))
            .all(|(_, entries)| entries.iter().all(|(name, _)| name != "Scroll")));
        let (_, inputs) = groups
            .iter()
            .find(|(group, _)| matches!(group, Some(Text::MaterialFunctionInputs)))
            .unwrap();
        assert_eq!(inputs[0].0, "Function Input · Speed");
        let preview = preview_graph(&opened.graph);
        assert!(!preview.has_functions());
        assert!(preview.node_evaluator(1).is_ok());
        // The material preview reads the material with the function as edited.
        assert!(opened.material_graph().emit_wgsl().is_ok());
        let back = opened.close_function();
        assert!(back.function_mode().is_none());
        assert_eq!(back.graph.nodes.len(), 3);
    }
}

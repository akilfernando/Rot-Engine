//! Material Functions: a group of nodes saved in `Assets/<name>.matfn.json`
//! with named inputs and one output, placed in a material as one Function
//! node that carries a copy of the file. A graph is compiled with no
//! project at hand, so compiling and Node Preview first expand each Function
//! node into its own nodes; the result is the inline graph, node for node.
use super::{
    settings_error, Links, MaterialGraph, MaterialGraphError, MaterialNode, MaterialNodeKind,
    MaterialPort, MaterialValueType, NodeEvaluator, Visit, MAX_MATERIAL_GRAPH_NODES,
};
use crate::{validate_id, SceneError};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

pub const MATERIAL_FUNCTION_FORMAT: &str = "rot-material-function";
pub const MATERIAL_FUNCTION_VERSION: u32 = 1;
pub const MATERIAL_FUNCTION_EXTENSION: &str = rot_assets::MATERIAL_FUNCTION_EXTENSION;
pub const MAX_MATERIAL_FUNCTION_BYTES: usize = rot_assets::MAX_MATERIAL_FUNCTION_BYTES;
/// Named inputs one function may declare.
pub const MAX_MATERIAL_FUNCTION_INPUTS: usize = 16;
pub const MAX_MATERIAL_FUNCTION_INPUT_NAME_BYTES: usize = 64;
/// How deep Function nodes nest: a material's Function node is the first
/// level, a Function node inside its file the second, and so on.
pub const MAX_MATERIAL_FUNCTION_DEPTH: usize = 3;

/// One named input of a function and the type it takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialFunctionInput {
    pub name: String,
    #[serde(rename = "type")]
    pub value_type: MaterialValueType,
}

/// A function's one output: its type and the node that computes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialFunctionOutput {
    #[serde(rename = "type")]
    pub value_type: MaterialValueType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// A function file's content. Each Function node that uses the file keeps
/// a copy of it, so a material compiles without the project.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialFunction {
    #[serde(default)]
    pub inputs: Vec<MaterialFunctionInput>,
    #[serde(default)]
    pub nodes: Vec<MaterialNode>,
    pub output: MaterialFunctionOutput,
}

impl Default for MaterialFunction {
    fn default() -> Self {
        Self {
            inputs: Vec::new(),
            nodes: Vec::new(),
            output: MaterialFunctionOutput {
                value_type: MaterialValueType::Float,
                source: None,
            },
        }
    }
}

/// The file: the format, its version, then the function's own fields.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileIn {
    format: String,
    version: u32,
    #[serde(default)]
    inputs: Vec<MaterialFunctionInput>,
    #[serde(default)]
    nodes: Vec<MaterialNode>,
    output: MaterialFunctionOutput,
}

#[derive(Serialize)]
struct FileOut<'a> {
    format: &'static str,
    version: u32,
    inputs: &'a [MaterialFunctionInput],
    nodes: &'a [MaterialNode],
    output: &'a MaterialFunctionOutput,
}

/// A function file the editor has read: the SHA-256 of its bytes and its
/// content. Function nodes compare their digest with it to refresh.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedMaterialFunction {
    pub digest: String,
    pub body: Arc<MaterialFunction>,
}

impl LoadedMaterialFunction {
    /// Read a function file's bytes, keeping their digest.
    pub fn read(bytes: &[u8]) -> Result<Self, SceneError> {
        Ok(Self {
            digest: material_function_digest(bytes),
            body: Arc::new(MaterialFunction::read_json(bytes)?),
        })
    }
}

/// The SHA-256 of a function file's bytes, as lowercase hex.
pub fn material_function_digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// Function files by asset ID.
pub type MaterialFunctionLibrary = BTreeMap<String, LoadedMaterialFunction>;

fn valid_input_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_MATERIAL_FUNCTION_INPUT_NAME_BYTES
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

impl MaterialFunction {
    /// Read a `.matfn.json` file and check its shape. An unfinished
    /// function, such as a new empty one, reads; placing it checks the rest.
    pub fn read_json(bytes: &[u8]) -> Result<Self, SceneError> {
        if bytes.len() > MAX_MATERIAL_FUNCTION_BYTES {
            return Err(SceneError::Invalid(format!(
                "Material function file is larger than {MAX_MATERIAL_FUNCTION_BYTES} bytes"
            )));
        }
        let file: FileIn = serde_json::from_slice(bytes).map_err(SceneError::Format)?;
        if file.format != MATERIAL_FUNCTION_FORMAT || file.version != MATERIAL_FUNCTION_VERSION {
            return Err(SceneError::Invalid(format!(
                "Expected format {MATERIAL_FUNCTION_FORMAT:?} version {MATERIAL_FUNCTION_VERSION}."
            )));
        }
        let function = Self {
            inputs: file.inputs,
            nodes: file.nodes,
            output: file.output,
        };
        function.check_shape()?;
        Ok(function)
    }

    /// The file text: pretty JSON ending in a newline.
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(&FileOut {
            format: MATERIAL_FUNCTION_FORMAT,
            version: MATERIAL_FUNCTION_VERSION,
            inputs: &self.inputs,
            nodes: &self.nodes,
            output: &self.output,
        })
        .expect("a material function serializes");
        text.push('\n');
        text
    }

    /// The index of the input named `name`.
    pub fn input_index(&self, name: &str) -> Option<usize> {
        self.inputs.iter().position(|input| input.name == name)
    }

    /// Check the function on its own: its shape, then its nodes as a graph
    /// whose Function Input nodes give their inputs' types, and the output.
    pub fn validate(&self) -> Result<(), MaterialGraphError> {
        self.check_shape()?;
        if self
            .nodes
            .iter()
            .any(|node| matches!(node.kind, MaterialNodeKind::Function { .. }))
        {
            // Checked as the nodes it expands to, as a material compiles it.
            let flat = flattened_nodes(self, &mut Vec::new())?;
            return flat.validate();
        }
        let by_id = self.check_shape()?;
        let source =
            self.output.source.as_deref().ok_or_else(|| {
                MaterialGraphError::new(None, None, "Connect the function's output.")
            })?;
        let &output = by_id.get(source).ok_or_else(|| {
            MaterialGraphError::new(
                None,
                None,
                format!("The output's source node {source:?} is missing."),
            )
        })?;
        let graph = MaterialGraph {
            nodes: self.nodes.clone(),
        };
        let types = graph.resolve_types(&by_id);
        if types[output] != Some(self.output.value_type) {
            return Err(MaterialGraphError::new(
                None,
                None,
                format!(
                    "The output takes a {}; {source:?} has {}.",
                    self.output.value_type.label(),
                    types[output].map_or("no output", MaterialValueType::label)
                ),
            ));
        }
        let links = Links {
            by_id: &by_id,
            types: &types,
        };
        let mut marks = vec![Visit::New; graph.nodes.len()];
        let mut order = Vec::new();
        graph.visit(output, &links, &mut marks, Some(&mut order))?;
        for index in 0..graph.nodes.len() {
            if marks[index] == Visit::New {
                graph.visit(index, &links, &mut marks, None)?;
            }
        }
        Ok(())
    }

    /// Input names, node IDs and settings, the nodes a function may hold
    /// and the inputs its Function Input nodes read. Returns node indexes
    /// by ID.
    fn check_shape(&self) -> Result<BTreeMap<&str, usize>, MaterialGraphError> {
        let fail = |message: String| Err(MaterialGraphError::new(None, None, message));
        if self.inputs.len() > MAX_MATERIAL_FUNCTION_INPUTS {
            return fail(format!(
                "A function has at most {MAX_MATERIAL_FUNCTION_INPUTS} inputs."
            ));
        }
        let mut names = BTreeMap::new();
        for input in &self.inputs {
            if !valid_input_name(&input.name) {
                return fail(format!(
                    "Input {:?}: use a name of 1–{MAX_MATERIAL_FUNCTION_INPUT_NAME_BYTES} bytes without control characters or outer spaces.",
                    input.name
                ));
            }
            if names
                .insert(input.name.as_str(), input.value_type)
                .is_some()
            {
                return fail(format!("Input {:?} is named twice.", input.name));
            }
        }
        if self.nodes.len() > MAX_MATERIAL_GRAPH_NODES {
            return fail(format!(
                "A function supports at most {MAX_MATERIAL_GRAPH_NODES} nodes."
            ));
        }
        let mut by_id = BTreeMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let error = |message: String| MaterialGraphError::new(Some(&node.id), None, message);
            if validate_id(&node.id).is_err() {
                return Err(error(
                    "Choose an ID with 1–128 ASCII letters, digits, '-', '_' or '.'.".into(),
                ));
            }
            if by_id.insert(node.id.as_str(), index).is_some() {
                return Err(error("Node IDs must be unique.".into()));
            }
            if !node.position.iter().all(|value| value.is_finite()) {
                return Err(error("Canvas position must be finite.".into()));
            }
            if let Some(message) = settings_error(&node.kind) {
                return Err(error(message.into()));
            }
            match &node.kind {
                MaterialNodeKind::Output { .. } => {
                    return Err(error(
                        "A function cannot hold an Output. Connect its result to the function's output."
                            .into(),
                    ));
                }
                MaterialNodeKind::Float {
                    parameter: Some(_), ..
                }
                | MaterialNodeKind::Color {
                    parameter: Some(_), ..
                } => {
                    return Err(error(
                        "A function cannot expose a parameter. Add an input and connect the material's parameter to it."
                            .into(),
                    ));
                }
                MaterialNodeKind::FunctionInput { name, value_type } => {
                    match names.get(name.as_str()) {
                        None => {
                            return Err(error(format!("The function has no input named {name:?}.")))
                        }
                        Some(declared) if declared != value_type => {
                            return Err(error(format!(
                                "Input {name:?} takes a {}.",
                                declared.label()
                            )));
                        }
                        Some(_) => {}
                    }
                }
                _ => {}
            }
        }
        Ok(by_id)
    }
}

/// One named input of a placed Function node.
#[derive(Clone, Debug)]
struct Wire {
    /// The Function node, by authored index.
    function: usize,
    input: usize,
    name: String,
    value_type: MaterialValueType,
    /// The expanded node it reads, if connected.
    source: Option<String>,
}

/// A graph with each Function node replaced by its own nodes, under IDs
/// `<function node>.<inner node>`, wired to the outer sources, with what
/// is needed to name the authored node in an error.
#[derive(Clone, Debug)]
pub struct ExpandedGraph {
    pub graph: MaterialGraph,
    /// For each expanded node, the authored node it came from.
    origin: Vec<usize>,
    /// The authored IDs, and which authored nodes are Function nodes.
    authored: Vec<(String, bool)>,
    /// For each authored node, the expanded node holding its value, or the
    /// unconnected input a function passes straight to its output.
    shown: Vec<Result<String, usize>>,
    wires: Vec<Wire>,
    /// Expanded inputs whose source was a Function node's input: node,
    /// port and wire.
    rewired: Vec<(usize, MaterialPort, usize)>,
}

impl MaterialGraph {
    /// Whether the graph holds a Function or Function Input node.
    pub fn has_functions(&self) -> bool {
        self.nodes.iter().any(|node| {
            matches!(
                node.kind,
                MaterialNodeKind::Function { .. } | MaterialNodeKind::FunctionInput { .. }
            )
        })
    }

    /// The graph with each Function node replaced by its own nodes, wired to
    /// the outer sources. Expanding checks the authored IDs, each stored
    /// function and the node count after expansion.
    pub fn expanded(&self) -> Result<ExpandedGraph, MaterialGraphError> {
        // Each function's own Function nodes are expanded first, so the
        // copies placed here hold plain nodes only.
        let mut nested = None;
        for (index, node) in self.nodes.iter().enumerate() {
            let MaterialNodeKind::Function { function, body, .. } = &node.kind else {
                continue;
            };
            if !holds_functions(body) {
                continue;
            }
            let mut chain = vec![function.clone()];
            let flat = flattened_nodes(body, &mut chain).map_err(|error| MaterialGraphError {
                node: Some(node.id.clone()),
                port: None,
                input: None,
                message: format!("Its function cannot be used: {}", error.message),
            })?;
            let nodes = nested.get_or_insert_with(|| self.nodes.clone());
            if let MaterialNodeKind::Function { body, .. } = &mut nodes[index].kind {
                *body = Arc::new(flat);
            }
        }
        match nested {
            Some(nodes) => MaterialGraph { nodes }.expand(false),
            None => self.expand(false),
        }
    }

    /// [`Self::expanded`] for a graph whose functions hold no Function
    /// nodes. Inside a function file, Function Input nodes stay as they are.
    fn expand(&self, inside_function: bool) -> Result<ExpandedGraph, MaterialGraphError> {
        let mut ids = BTreeSet::new();
        let mut functions = BTreeMap::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let error = |message: String| MaterialGraphError::new(Some(&node.id), None, message);
            if validate_id(&node.id).is_err() {
                return Err(error(
                    "Choose an ID with 1–128 ASCII letters, digits, '-', '_' or '.'.".into(),
                ));
            }
            if !ids.insert(node.id.as_str()) {
                return Err(error("Node IDs must be unique.".into()));
            }
            if !node.position.iter().all(|value| value.is_finite()) {
                return Err(error("Canvas position must be finite.".into()));
            }
            match &node.kind {
                MaterialNodeKind::FunctionInput { .. } if !inside_function => {
                    return Err(error(
                        "A Function Input belongs inside a function. Edit the function to use it."
                            .into(),
                    ));
                }
                MaterialNodeKind::Function { inputs, body, .. } => {
                    body.validate()
                        .map_err(|inner| error(format!("Its function cannot be used: {inner}")))?;
                    if let Some(name) = inputs.keys().find(|name| body.input_index(name).is_none())
                    {
                        return Err(error(format!("Its function has no input named {name:?}.")));
                    }
                    functions.insert(node.id.as_str(), index);
                }
                _ => {}
            }
        }
        let inner_count = |node: &MaterialNode| match &node.kind {
            MaterialNodeKind::Function { body, .. } => body
                .nodes
                .iter()
                .filter(|inner| !matches!(inner.kind, MaterialNodeKind::FunctionInput { .. }))
                .count(),
            _ => 1,
        };
        let total: usize = self.nodes.iter().map(inner_count).sum();
        if total > MAX_MATERIAL_GRAPH_NODES {
            let largest = functions
                .values()
                .map(|&index| &self.nodes[index])
                .max_by_key(|node| inner_count(node));
            let named = largest
                .and_then(|node| match &node.kind {
                    MaterialNodeKind::Function { function, .. } => Some(function.as_str()),
                    _ => None,
                })
                .map_or_else(String::new, |file| {
                    format!(" Function {file:?} adds the most.")
                });
            return Err(MaterialGraphError::new(
                largest.map(|node| node.id.as_str()),
                None,
                format!(
                    "With its functions the graph has {total} nodes; a material graph supports at most {MAX_MATERIAL_GRAPH_NODES}.{named}"
                ),
            ));
        }

        let mut nodes = Vec::with_capacity(total);
        let mut origin = Vec::with_capacity(total);
        let mut wires = Vec::new();
        let mut rewired = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            let MaterialNodeKind::Function { inputs, body, .. } = &node.kind else {
                nodes.push(node.clone());
                origin.push(index);
                continue;
            };
            // Each Function Input node, by ID, to the input it reads.
            let reads: BTreeMap<&str, usize> = body
                .nodes
                .iter()
                .filter_map(|inner| match &inner.kind {
                    MaterialNodeKind::FunctionInput { name, .. } => {
                        Some((inner.id.as_str(), body.input_index(name)?))
                    }
                    _ => None,
                })
                .collect();
            let first_wire = wires.len();
            for (number, input) in body.inputs.iter().enumerate() {
                wires.push(Wire {
                    function: index,
                    input: number,
                    name: input.name.clone(),
                    value_type: input.value_type,
                    source: inputs.get(&input.name).cloned(),
                });
            }
            for inner in &body.nodes {
                if matches!(inner.kind, MaterialNodeKind::FunctionInput { .. }) {
                    continue;
                }
                let mut kind = inner.kind.clone();
                for (port, _) in inner.kind.ports().iter().copied() {
                    let Some(source) = inner.kind.input(port) else {
                        continue;
                    };
                    let next = match reads.get(source) {
                        Some(&number) => {
                            rewired.push((nodes.len(), port, first_wire + number));
                            inputs.get(&body.inputs[number].name).cloned()
                        }
                        None => Some(format!("{}.{source}", node.id)),
                    };
                    kind.set_input(port, next);
                }
                nodes.push(MaterialNode {
                    id: format!("{}.{}", node.id, inner.id),
                    position: node.position,
                    kind,
                });
                origin.push(index);
            }
        }

        // What each Function node's output reads: an inner node, or what
        // an input passing straight through is connected to.
        let mut targets: BTreeMap<&str, Result<String, usize>> = BTreeMap::new();
        for (&id, &start) in &functions {
            let mut at = start;
            let mut steps = 0;
            let target = loop {
                let MaterialNodeKind::Function { inputs, body, .. } = &self.nodes[at].kind else {
                    unreachable!("functions holds Function nodes");
                };
                let source = body.output.source.as_deref().expect("validated output");
                let Some(number) = body.nodes.iter().find_map(|inner| match &inner.kind {
                    MaterialNodeKind::FunctionInput { name, .. } if inner.id == source => {
                        body.input_index(name)
                    }
                    _ => None,
                }) else {
                    break Ok(format!("{}.{source}", self.nodes[at].id));
                };
                let wire = wires
                    .iter()
                    .position(|wire| wire.function == at && wire.input == number)
                    .expect("each input has a wire");
                match inputs.get(&body.inputs[number].name) {
                    None => break Err(wire),
                    Some(outer) => match functions.get(outer.as_str()) {
                        Some(&next) if steps < functions.len() => {
                            at = next;
                            steps += 1;
                        }
                        Some(_) => {
                            return Err(MaterialGraphError::new(
                                Some(id),
                                None,
                                "Its output passes through its inputs back to itself, which makes a cycle.",
                            ));
                        }
                        None => break Ok(outer.clone()),
                    },
                }
            };
            targets.insert(id, target);
        }
        for (number, node) in nodes.iter_mut().enumerate() {
            for (port, _) in node.kind.ports().into_owned() {
                let Some(target) = node.kind.input(port).and_then(|source| targets.get(source))
                else {
                    continue;
                };
                match target {
                    Ok(id) => {
                        node.kind.set_input(port, Some(id.clone()));
                    }
                    Err(wire) => {
                        node.kind.set_input(port, None);
                        rewired.push((number, port, *wire));
                    }
                }
            }
        }
        for wire in &mut wires {
            if let Some(target) = wire
                .source
                .as_deref()
                .and_then(|source| targets.get(source))
            {
                wire.source = target.clone().ok();
            }
        }
        let shown = self
            .nodes
            .iter()
            .map(|node| {
                targets
                    .get(node.id.as_str())
                    .cloned()
                    .unwrap_or_else(|| Ok(node.id.clone()))
            })
            .collect();
        Ok(ExpandedGraph {
            graph: MaterialGraph { nodes },
            origin,
            authored: self
                .nodes
                .iter()
                .map(|node| {
                    (
                        node.id.clone(),
                        matches!(node.kind, MaterialNodeKind::Function { .. }),
                    )
                })
                .collect(),
            shown,
            wires,
            rewired,
        })
    }

    /// Replace the stored copy in each Function node that uses `function`.
    /// Returns whether a copy changed.
    /// A function placed inside another function's copy is replaced there,
    /// so an edit to an inner file reaches every material that uses it.
    pub fn refresh_function(&mut self, function: &str, loaded: &LoadedMaterialFunction) -> bool {
        refresh_nodes(&mut self.nodes, function, loaded)
    }

    /// Whether a Function node places `function`, directly or inside the
    /// copy of another function.
    pub fn reaches_function(&self, function: &str) -> bool {
        nodes_reach(&self.nodes, function)
    }

    /// Refresh every Function node whose digest differs from its file in
    /// `library`. Returns whether a copy changed.
    pub fn refresh_functions(&mut self, library: &MaterialFunctionLibrary) -> bool {
        let used: BTreeSet<String> = self.function_ids().map(str::to_owned).collect();
        let mut changed = false;
        for id in used {
            if let Some(loaded) = library.get(&id) {
                changed |= self.refresh_function(&id, loaded);
            }
        }
        changed
    }

    /// Fill each Function node's stored copy from `library`, as the editor
    /// does for a graph an AI app sends. A node naming no loaded file keeps
    /// the copy it carries, and one with no copy is refused.
    pub fn fill_functions(
        &mut self,
        library: &MaterialFunctionLibrary,
    ) -> Result<(), MaterialGraphError> {
        for node in &mut self.nodes {
            let MaterialNodeKind::Function {
                function,
                digest,
                body,
                ..
            } = &mut node.kind
            else {
                continue;
            };
            match library.get(function.as_str()) {
                Some(loaded) => {
                    digest.clone_from(&loaded.digest);
                    *body = Arc::clone(&loaded.body);
                }
                None if body.output.source.is_none() => {
                    return Err(MaterialGraphError::new(
                        Some(&node.id),
                        None,
                        format!("No material function file has the ID {function:?}."),
                    ));
                }
                None => {}
            }
        }
        Ok(())
    }

    /// The function file IDs the graph's Function nodes use.
    pub fn function_ids(&self) -> impl Iterator<Item = &str> + '_ {
        self.nodes.iter().filter_map(|node| match &node.kind {
            MaterialNodeKind::Function { function, .. } => Some(function.as_str()),
            _ => None,
        })
    }
}

fn holds_functions(function: &MaterialFunction) -> bool {
    function
        .nodes
        .iter()
        .any(|node| matches!(node.kind, MaterialNodeKind::Function { .. }))
}

fn refresh_nodes(
    nodes: &mut [MaterialNode],
    function: &str,
    loaded: &LoadedMaterialFunction,
) -> bool {
    let mut changed = false;
    for node in nodes {
        if let MaterialNodeKind::Function {
            function: id,
            digest,
            body,
            ..
        } = &mut node.kind
        {
            if id == function {
                if *digest != loaded.digest || **body != *loaded.body {
                    digest.clone_from(&loaded.digest);
                    *body = Arc::clone(&loaded.body);
                    changed = true;
                }
            } else if nodes_reach(&body.nodes, function) {
                let mut inner = (**body).clone();
                if refresh_nodes(&mut inner.nodes, function, loaded) {
                    *body = Arc::new(inner);
                    changed = true;
                }
            }
        }
    }
    changed
}

fn nodes_reach(nodes: &[MaterialNode], function: &str) -> bool {
    nodes.iter().any(|node| match &node.kind {
        MaterialNodeKind::Function {
            function: id, body, ..
        } => id == function || nodes_reach(&body.nodes, function),
        _ => false,
    })
}

/// Step into `function` from the files in `chain`: refused when it is
/// already on the way, or nests deeper than [`MAX_MATERIAL_FUNCTION_DEPTH`].
fn enter(chain: &mut Vec<String>, function: &str) -> Result<(), MaterialGraphError> {
    let path = |chain: &[String]| {
        chain
            .iter()
            .map(|id| format!("{id:?}"))
            .chain([format!("{function:?}")])
            .collect::<Vec<_>>()
            .join(" → ")
    };
    if chain.iter().any(|id| id == function) {
        return Err(MaterialGraphError::new(
            None,
            None,
            format!("Function {function:?} uses itself: {}.", path(chain)),
        ));
    }
    if chain.len() >= MAX_MATERIAL_FUNCTION_DEPTH {
        return Err(MaterialGraphError::new(
            None,
            None,
            format!(
                "Functions nest at most {MAX_MATERIAL_FUNCTION_DEPTH} deep: {}.",
                path(chain)
            ),
        ));
    }
    chain.push(function.to_owned());
    Ok(())
}

/// `function` with each Function node it holds replaced by that function's
/// own nodes, at every level, under IDs `<node>.<inner node>`. `chain` names
/// the files already entered, for the depth and cycle checks.
fn flattened_nodes(
    function: &MaterialFunction,
    chain: &mut Vec<String>,
) -> Result<MaterialFunction, MaterialGraphError> {
    if !holds_functions(function) {
        return Ok(function.clone());
    }
    let mut nodes = function.nodes.clone();
    for node in &mut nodes {
        let MaterialNodeKind::Function {
            function: id, body, ..
        } = &mut node.kind
        else {
            continue;
        };
        enter(chain, id)?;
        if holds_functions(body) {
            *body = Arc::new(flattened_nodes(body, chain)?);
        }
        chain.pop();
    }
    let expanded = MaterialGraph { nodes }.expand(true)?;
    // The output reads what its source holds: an inner node, or nothing
    // when an inner function passes an unconnected input straight through.
    let source = function.output.source.as_deref().and_then(|source| {
        let index = function.nodes.iter().position(|node| node.id == source)?;
        expanded.shown[index].clone().ok()
    });
    Ok(MaterialFunction {
        inputs: function.inputs.clone(),
        nodes: expanded.graph.nodes,
        output: MaterialFunctionOutput {
            value_type: function.output.value_type,
            source,
        },
    })
}

impl MaterialFunction {
    /// Give each Function node this file holds, at every level, the current
    /// copy of its file in `library`; a file not in `library` keeps the copy
    /// it carries. `own` is this file's ID: a file that reaches it, or that
    /// nests deeper than [`MAX_MATERIAL_FUNCTION_DEPTH`] counting this file,
    /// is refused naming the files on the way.
    pub fn link(
        &mut self,
        library: &MaterialFunctionLibrary,
        own: Option<&str>,
    ) -> Result<(), MaterialGraphError> {
        let mut chain: Vec<String> = own.map(str::to_owned).into_iter().collect();
        for node in &mut self.nodes {
            let id = node.id.clone();
            link_node(node, library, &mut chain).map_err(|error| MaterialGraphError {
                node: Some(id),
                ..error
            })?;
        }
        Ok(())
    }
}

fn link_node(
    node: &mut MaterialNode,
    library: &MaterialFunctionLibrary,
    chain: &mut Vec<String>,
) -> Result<(), MaterialGraphError> {
    let MaterialNodeKind::Function {
        function,
        digest,
        body,
        ..
    } = &mut node.kind
    else {
        return Ok(());
    };
    enter(chain, function)?;
    let (mut inner, read) = match library.get(function.as_str()) {
        Some(loaded) => ((*loaded.body).clone(), Some(&loaded.digest)),
        None => ((**body).clone(), None),
    };
    for inner_node in &mut inner.nodes {
        link_node(inner_node, library, chain)?;
    }
    chain.pop();
    if let Some(read) = read {
        digest.clone_from(read);
    }
    if **body != inner {
        *body = Arc::new(inner);
    }
    Ok(())
}

/// Give each file in `library` the current copies of the files it places,
/// at every level. A file that uses itself or nests too deep keeps the
/// copies it was read with.
pub fn link_material_functions(library: &mut MaterialFunctionLibrary) {
    let snapshot = library.clone();
    for (id, loaded) in library.iter_mut() {
        if !holds_functions(&loaded.body) {
            continue;
        }
        let mut body = (*loaded.body).clone();
        if body.link(&snapshot, Some(id)).is_ok() && body != *loaded.body {
            loaded.body = Arc::new(body);
        }
    }
}

impl ExpandedGraph {
    /// Each Function node's connected inputs take the types the function
    /// declares, even an input no node reads. An unconnected input that a
    /// node reads is refused where that node is checked.
    pub(super) fn check_wires(&self) -> Result<(), MaterialGraphError> {
        self.check_wires_of(|_| true)
    }

    /// [`Self::check_wires`] for the Function nodes `checked` keeps, by
    /// authored index.
    fn check_wires_of(&self, checked: impl Fn(usize) -> bool) -> Result<(), MaterialGraphError> {
        let by_id: BTreeMap<&str, usize> = self
            .graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        let types = self.graph.resolve_types(&by_id);
        for (number, wire) in self.wires.iter().enumerate() {
            if !checked(wire.function) {
                continue;
            }
            let message = match &wire.source {
                None => continue,
                Some(source) => match by_id.get(source.as_str()) {
                    None => format!("Source node {source:?} is missing."),
                    Some(&index) if types[index] != Some(wire.value_type) => format!(
                        "This input needs a {}; {source:?} has {}.",
                        wire.value_type.label(),
                        types[index].map_or("no output", MaterialValueType::label),
                    ),
                    Some(_) => continue,
                },
            };
            return Err(self.wire_error(number, message));
        }
        Ok(())
    }

    /// The 8 KiB refusal of a graph with functions, naming the Function
    /// node whose nodes take up most of the expanded graph.
    pub(super) fn too_much_wgsl(&self) -> MaterialGraphError {
        let mut counts = vec![0_usize; self.authored.len()];
        for &origin in &self.origin {
            counts[origin] += 1;
        }
        let largest = (0..self.authored.len())
            .filter(|&index| self.authored[index].1)
            .max_by_key(|&index| counts[index]);
        let Some(index) = largest else {
            return MaterialGraphError::new(None, None, super::TOO_MUCH_WGSL);
        };
        let id = &self.authored[index].0;
        MaterialGraphError::new(
            Some(id),
            None,
            format!(
                "With this function the connected graph produces more than 8 KiB of WGSL; it adds {} of the {} nodes. Simplify the function or the connections feeding the Output.",
                counts[index],
                self.graph.nodes.len()
            ),
        )
    }

    fn wire_error(&self, number: usize, message: String) -> MaterialGraphError {
        let wire = &self.wires[number];
        MaterialGraphError {
            node: Some(self.authored[wire.function].0.clone()),
            port: Some(MaterialPort::Input(wire.input as u8)),
            input: Some(wire.name.clone()),
            message: self.authored_message(message),
        }
    }

    /// `message` with each expanded ID it quotes replaced by its Function
    /// node's ID.
    fn authored_message(&self, mut message: String) -> String {
        for (node, &origin) in self.graph.nodes.iter().zip(&self.origin) {
            let (id, function) = &self.authored[origin];
            if *function {
                let quoted = format!("{:?}", node.id);
                if message.contains(&quoted) {
                    message = message.replace(&quoted, &format!("{id:?}"));
                }
            }
        }
        message
    }

    /// An error found in the expanded graph, naming the authored node: a
    /// node from a function names its Function node, and an input fed by a
    /// Function node's input names that input.
    pub fn authored_error(&self, error: MaterialGraphError) -> MaterialGraphError {
        let message = self.authored_message(error.message);
        let Some(index) = error
            .node
            .as_deref()
            .and_then(|id| self.graph.nodes.iter().position(|node| node.id == id))
        else {
            return MaterialGraphError { message, ..error };
        };
        // The last entry wins: a pass-through input recorded after the input
        // that reads it.
        if let Some(&(_, _, wire)) = self
            .rewired
            .iter()
            .rev()
            .find(|&&(node, port, _)| node == index && error.port == Some(port))
        {
            // An unconnected input asks for the type the function declares.
            let unconnected = error
                .port
                .is_some_and(|port| self.graph.nodes[index].kind.input(port).is_none());
            let message = if unconnected {
                format!("Connect a {} input.", self.wires[wire].value_type.label())
            } else {
                message
            };
            return self.wire_error(wire, message);
        }
        let (id, function) = &self.authored[self.origin[index]];
        if *function {
            return MaterialGraphError::new(Some(id), None, message);
        }
        MaterialGraphError { message, ..error }
    }

    /// The expanded node that holds authored node `index`'s value: itself,
    /// or for a Function node the node its output reads.
    pub fn shown_index(&self, index: usize) -> Result<usize, MaterialGraphError> {
        match &self.shown[index] {
            Ok(id) => self
                .graph
                .nodes
                .iter()
                .position(|node| node.id == *id)
                .ok_or_else(|| {
                    self.authored_error(MaterialGraphError::new(
                        Some(&self.authored[index].0),
                        None,
                        format!("Source node {id:?} is missing."),
                    ))
                }),
            Err(wire) => {
                let kind = self.wires[*wire].value_type.label();
                Err(self.wire_error(*wire, format!("Connect a {kind} input.")))
            }
        }
    }

    /// Node Preview's chain for authored node `index`, checked as
    /// [`MaterialGraph::node_evaluator`] checks one, with each function it
    /// reads through checked as compiling checks it.
    pub fn node_evaluator(&self, index: usize) -> Result<NodeEvaluator<'_>, MaterialGraphError> {
        let shown = self.shown_index(index)?;
        let evaluator = self
            .graph
            .node_evaluator(shown)
            .map_err(|error| self.authored_error(error))?;
        // The functions upstream of the node: their inputs must be
        // connected and typed as declared.
        let by_id: BTreeMap<&str, usize> = self
            .graph
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        let mut seen = vec![false; self.graph.nodes.len()];
        let mut stack = vec![shown];
        let mut upstream = BTreeSet::new();
        while let Some(at) = stack.pop() {
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            if self.authored[self.origin[at]].1 {
                upstream.insert(self.origin[at]);
            }
            let kind = &self.graph.nodes[at].kind;
            stack.extend(
                kind.ports()
                    .iter()
                    .filter_map(|&(port, _)| by_id.get(kind.input(port)?).copied()),
            );
        }
        if !upstream.is_empty() {
            self.check_wires_of(|function| upstream.contains(&function))?;
        }
        Ok(evaluator)
    }
}

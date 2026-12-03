//! Typed authored graphs and deterministic compilation of the reachable surface.
use crate::{
    validate_id, OpaqueMaterial, SceneError, MAX_SHADER_PARAMETER_NAME_BYTES,
    MAX_SURFACE_SHADER_BYTES,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::ops::Deref;
use std::sync::Arc;

pub const MAX_MATERIAL_GRAPH_NODES: usize = 128;
pub const MAX_MATERIAL_GRAPH_PARAMETERS: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialGraph {
    pub nodes: Vec<MaterialNode>,
}

impl Default for MaterialGraph {
    fn default() -> Self {
        Self {
            nodes: vec![
                MaterialNode {
                    id: "base".into(),
                    position: [0.0, 0.0],
                    kind: MaterialNodeKind::BaseColor,
                },
                MaterialNode {
                    id: "output".into(),
                    position: [250.0, 0.0],
                    kind: MaterialNodeKind::Output {
                        color: Some("base".into()),
                        emission: None,
                        roughness: None,
                        metallic: None,
                        opacity: None,
                    },
                },
            ],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialNode {
    pub id: String,
    pub position: [f32; 2],
    pub kind: MaterialNodeKind,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MaterialNodeKind {
    #[serde(
        rename = "uv_u",
        deserialize_with = "crate::surface::deserialize_empty_variant"
    )]
    UvU,
    #[serde(
        rename = "uv_v",
        deserialize_with = "crate::surface::deserialize_empty_variant"
    )]
    UvV,
    #[serde(deserialize_with = "crate::surface::deserialize_empty_variant")]
    Time,
    Float {
        value: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parameter: Option<String>,
    },
    Color {
        value: [f32; 3],
    },
    #[serde(deserialize_with = "crate::surface::deserialize_empty_variant")]
    BaseColor,
    Add {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<String>,
    },
    Multiply {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<String>,
    },
    Fract {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Step {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edge: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Mix {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weight: Option<String>,
    },
    /// Reads one of the material's two shader textures. An unconnected
    /// `u` or `v` reads the mesh UV.
    SampleTexture {
        slot: MaterialTextureSlot,
        channel: MaterialTextureChannel,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        u: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        v: Option<String>,
    },
    /// The material's result. Base Color is required; each other input
    /// left unconnected keeps the material's own value.
    Output {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emission: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roughness: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        metallic: Option<String>,
        /// Blend materials only; other alpha modes ignore it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<String>,
    },
}

/// Which of the material's `shader_textures` a Sample Texture node reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialTextureSlot {
    #[default]
    A,
    B,
}

impl MaterialTextureSlot {
    pub const ALL: [Self; 2] = [Self::A, Self::B];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::A => "Texture A",
            Self::B => "Texture B",
        }
    }
}

/// What a Sample Texture node outputs: RGB as a Color, or one channel as a Float.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialTextureChannel {
    #[default]
    Color,
    R,
    G,
    B,
    A,
}

impl MaterialTextureChannel {
    pub const ALL: [Self; 5] = [Self::Color, Self::R, Self::G, Self::B, Self::A];

    pub fn label(self) -> &'static str {
        match self {
            Self::Color => "RGB",
            Self::R => "R",
            Self::G => "G",
            Self::B => "B",
            Self::A => "A",
        }
    }

    fn swizzle(self) -> &'static str {
        match self {
            Self::Color => "rgb",
            Self::R => "r",
            Self::G => "g",
            Self::B => "b",
            Self::A => "a",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialPort {
    A,
    B,
    Value,
    Edge,
    Weight,
    Color,
    U,
    V,
    Emission,
    Roughness,
    Metallic,
    Opacity,
}

impl MaterialPort {
    pub fn label(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
            Self::Value => "Value",
            Self::Edge => "Edge",
            Self::Weight => "Weight",
            Self::Color => "Color",
            Self::U => "U",
            Self::V => "V",
            Self::Emission => "Emission",
            Self::Roughness => "Roughness",
            Self::Metallic => "Metallic",
            Self::Opacity => "Opacity",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MaterialValueType {
    Float,
    Color,
}

impl MaterialValueType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Float => "Float",
            Self::Color => "Color",
        }
    }

    fn wgsl(self) -> &'static str {
        match self {
            Self::Float => "f32",
            Self::Color => "vec3<f32>",
        }
    }
}

impl MaterialNodeKind {
    pub fn ports(&self) -> &'static [(MaterialPort, MaterialValueType)] {
        use MaterialPort::{
            Color, Edge, Emission, Metallic, Opacity, Roughness, Value, Weight, A, B, U, V,
        };
        use MaterialValueType::{Color as Rgb, Float};
        match self {
            Self::Add { .. } | Self::Multiply { .. } => &[(A, Float), (B, Float)],
            Self::Fract { .. } => &[(Value, Float)],
            Self::Step { .. } => &[(Edge, Float), (Value, Float)],
            Self::Mix { .. } => &[(A, Rgb), (B, Rgb), (Weight, Float)],
            Self::Output { .. } => &[
                (Color, Rgb),
                (Emission, Rgb),
                (Roughness, Float),
                (Metallic, Float),
                (Opacity, Float),
            ],
            Self::SampleTexture { .. } => &[(U, Float), (V, Float)],
            Self::UvU
            | Self::UvV
            | Self::Time
            | Self::Float { .. }
            | Self::Color { .. }
            | Self::BaseColor => &[],
        }
    }

    pub fn output_type(&self) -> Option<MaterialValueType> {
        match self {
            Self::Color { .. }
            | Self::BaseColor
            | Self::Mix { .. }
            | Self::SampleTexture {
                channel: MaterialTextureChannel::Color,
                ..
            } => Some(MaterialValueType::Color),
            Self::Output { .. } => None,
            _ => Some(MaterialValueType::Float),
        }
    }

    pub fn input(&self, port: MaterialPort) -> Option<&str> {
        match (self, port) {
            (
                Self::Add { a, .. } | Self::Multiply { a, .. } | Self::Mix { a, .. },
                MaterialPort::A,
            ) => a,
            (
                Self::Add { b, .. } | Self::Multiply { b, .. } | Self::Mix { b, .. },
                MaterialPort::B,
            ) => b,
            (Self::Fract { value } | Self::Step { value, .. }, MaterialPort::Value) => value,
            (Self::Step { edge, .. }, MaterialPort::Edge) => edge,
            (Self::Mix { weight, .. }, MaterialPort::Weight) => weight,
            (Self::Output { color, .. }, MaterialPort::Color) => color,
            (Self::Output { emission, .. }, MaterialPort::Emission) => emission,
            (Self::Output { roughness, .. }, MaterialPort::Roughness) => roughness,
            (Self::Output { metallic, .. }, MaterialPort::Metallic) => metallic,
            (Self::Output { opacity, .. }, MaterialPort::Opacity) => opacity,
            (Self::SampleTexture { u, .. }, MaterialPort::U) => u,
            (Self::SampleTexture { v, .. }, MaterialPort::V) => v,
            _ => return None,
        }
        .as_deref()
    }

    pub fn set_input(&mut self, port: MaterialPort, source: Option<String>) -> bool {
        let input = match (self, port) {
            (
                Self::Add { a, .. } | Self::Multiply { a, .. } | Self::Mix { a, .. },
                MaterialPort::A,
            ) => a,
            (
                Self::Add { b, .. } | Self::Multiply { b, .. } | Self::Mix { b, .. },
                MaterialPort::B,
            ) => b,
            (Self::Fract { value } | Self::Step { value, .. }, MaterialPort::Value) => value,
            (Self::Step { edge, .. }, MaterialPort::Edge) => edge,
            (Self::Mix { weight, .. }, MaterialPort::Weight) => weight,
            (Self::Output { color, .. }, MaterialPort::Color) => color,
            (Self::Output { emission, .. }, MaterialPort::Emission) => emission,
            (Self::Output { roughness, .. }, MaterialPort::Roughness) => roughness,
            (Self::Output { metallic, .. }, MaterialPort::Metallic) => metallic,
            (Self::Output { opacity, .. }, MaterialPort::Opacity) => opacity,
            (Self::SampleTexture { u, .. }, MaterialPort::U) => u,
            (Self::SampleTexture { v, .. }, MaterialPort::V) => v,
            _ => return false,
        };
        *input = source;
        true
    }

    /// The type `port` takes. Panics for a port this kind does not have.
    fn input_type(&self, port: MaterialPort) -> MaterialValueType {
        self.ports()
            .iter()
            .find_map(|&(known, kind)| (known == port).then_some(kind))
            .expect("the node has this port")
    }

    /// Whether an unconnected `port` has a default instead of being an error:
    /// the mesh UV for Sample Texture, the material's own value for Output.
    pub fn input_is_optional(&self, port: MaterialPort) -> bool {
        matches!(
            (self, port),
            (
                Self::SampleTexture { .. },
                MaterialPort::U | MaterialPort::V
            ) | (
                Self::Output { .. },
                MaterialPort::Emission
                    | MaterialPort::Roughness
                    | MaterialPort::Metallic
                    | MaterialPort::Opacity
            )
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialGraphError {
    pub node: Option<String>,
    pub port: Option<MaterialPort>,
    pub message: String,
}

impl MaterialGraphError {
    fn new(node: Option<&str>, port: Option<MaterialPort>, message: impl Into<String>) -> Self {
        Self {
            node: node.map(str::to_owned),
            port,
            message: message.into(),
        }
    }
}

impl fmt::Display for MaterialGraphError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(node) = &self.node {
            write!(formatter, "Node {node:?}")?;
            if let Some(port) = self.port {
                write!(formatter, " / {}", port.label())?;
            }
            write!(formatter, ": ")?;
        }
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for MaterialGraphError {}

impl From<MaterialGraphError> for SceneError {
    fn from(error: MaterialGraphError) -> Self {
        Self::Invalid(error.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct PublishedMaterialGraph {
    graph: MaterialGraph,
    #[serde(skip)]
    source: Arc<str>,
    #[serde(skip)]
    defaults: BTreeMap<String, f32>,
    #[serde(skip)]
    textures: [bool; crate::MAX_SHADER_TEXTURES],
}

impl PublishedMaterialGraph {
    /// Which of `texture_a` and `texture_b` the connected graph samples.
    pub fn texture_uses(&self) -> [bool; crate::MAX_SHADER_TEXTURES] {
        self.textures
    }

    pub fn authored(&self) -> &MaterialGraph {
        &self.graph
    }

    pub fn source(&self) -> &Arc<str> {
        &self.source
    }

    /// Exposed Float names and defaults in the emitted shader's parameter order.
    pub fn scalar_parameters(&self) -> impl Iterator<Item = (&str, f32)> + '_ {
        self.defaults
            .iter()
            .map(|(name, &value)| (name.as_str(), value))
    }
}

impl Deref for PublishedMaterialGraph {
    type Target = MaterialGraph;

    fn deref(&self) -> &Self::Target {
        self.authored()
    }
}

struct CompiledGraph {
    source: String,
    defaults: BTreeMap<String, f32>,
    textures: [bool; crate::MAX_SHADER_TEXTURES],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Visit {
    New,
    Visiting,
    Finished,
}

impl MaterialGraph {
    /// Compile all reachable nodes and validate the whole canvas.
    pub fn emit_wgsl(&self) -> Result<String, MaterialGraphError> {
        self.compile().map(|compiled| compiled.source)
    }

    fn compile(&self) -> Result<CompiledGraph, MaterialGraphError> {
        if self.nodes.len() > MAX_MATERIAL_GRAPH_NODES {
            return Err(MaterialGraphError::new(
                None,
                None,
                format!("A material graph supports at most {MAX_MATERIAL_GRAPH_NODES} nodes."),
            ));
        }
        let mut by_id = BTreeMap::new();
        let mut output = None;
        for (index, node) in self.nodes.iter().enumerate() {
            let error = |message: &str| MaterialGraphError::new(Some(&node.id), None, message);
            if validate_id(&node.id).is_err() {
                return Err(error(
                    "Choose an ID with 1–128 ASCII letters, digits, '-', '_' or '.'.",
                ));
            }
            if by_id.insert(node.id.as_str(), index).is_some() {
                return Err(error("Node IDs must be unique."));
            }
            if !node.position.iter().all(|value| value.is_finite()) {
                return Err(error("Canvas position must be finite."));
            }
            match &node.kind {
                MaterialNodeKind::Float { value, parameter } => {
                    if !value.is_finite() {
                        return Err(error("Float value must be finite."));
                    }
                    if parameter
                        .as_deref()
                        .is_some_and(|name| !valid_parameter(name))
                    {
                        return Err(error(
                            "Choose a valid WGSL identifier for the Float parameter.",
                        ));
                    }
                }
                MaterialNodeKind::Color { value }
                    if !value.iter().all(|value| value.is_finite()) =>
                {
                    return Err(error("Color channels must be finite."));
                }
                MaterialNodeKind::Output { .. } if output.is_some() => {
                    return Err(error("Keep just one Output."));
                }
                MaterialNodeKind::Output { .. } => output = Some(index),
                _ => {}
            }
        }
        let output = output.ok_or_else(|| MaterialGraphError::new(None, None, "Add an Output."))?;

        // One chain per connected Output input, each in its own dependency
        // order, so a node two inputs share is emitted in both functions.
        let mut marks = vec![Visit::New; self.nodes.len()];
        let mut chains = Vec::with_capacity(OUTPUT_FUNCTIONS.len());
        for &(port, function) in &OUTPUT_FUNCTIONS {
            let kind = &self.nodes[output].kind;
            if kind.input(port).is_none() && kind.input_is_optional(port) {
                continue;
            }
            let mut chain_marks = vec![Visit::New; self.nodes.len()];
            let mut order = Vec::with_capacity(self.nodes.len());
            chain_marks[output] = Visit::Visiting;
            self.visit_input(output, port, &by_id, &mut chain_marks, Some(&mut order))?;
            order.push(output);
            for &index in &order {
                marks[index] = Visit::Finished;
            }
            chains.push(Chain {
                port,
                function,
                order,
            });
        }
        for index in 0..self.nodes.len() {
            if marks[index] == Visit::New {
                self.visit(index, &by_id, &mut marks, None)?;
            }
        }
        self.emit(&by_id, &chains)
    }

    fn visit(
        &self,
        index: usize,
        by_id: &BTreeMap<&str, usize>,
        marks: &mut [Visit],
        mut order: Option<&mut Vec<usize>>,
    ) -> Result<(), MaterialGraphError> {
        marks[index] = Visit::Visiting;
        for &(port, _) in self.nodes[index].kind.ports() {
            self.visit_input(index, port, by_id, marks, order.as_deref_mut())?;
        }
        marks[index] = Visit::Finished;
        if let Some(order) = order {
            order.push(index);
        }
        Ok(())
    }

    /// Check one input of node `index` and visit its source first.
    fn visit_input(
        &self,
        index: usize,
        port: MaterialPort,
        by_id: &BTreeMap<&str, usize>,
        marks: &mut [Visit],
        order: Option<&mut Vec<usize>>,
    ) -> Result<(), MaterialGraphError> {
        let node = &self.nodes[index];
        let required = node.kind.input_type(port);
        let error = |message| MaterialGraphError::new(Some(&node.id), Some(port), message);
        let Some(input) = node.kind.input(port) else {
            if order.is_some() && !node.kind.input_is_optional(port) {
                return Err(error(format!("Connect a {} input.", required.label())));
            }
            return Ok(());
        };
        let &source = by_id
            .get(input)
            .ok_or_else(|| error(format!("Source node {input:?} is missing.")))?;
        let actual = self.nodes[source].kind.output_type();
        if actual != Some(required) {
            return Err(error(format!(
                "This input needs a {}; {input:?} has {}.",
                required.label(),
                actual.map_or("no output", MaterialValueType::label),
            )));
        }
        match marks[source] {
            Visit::New => self.visit(source, by_id, marks, order),
            Visit::Visiting => Err(error(format!(
                "This connection to {input:?} makes a cycle."
            ))),
            Visit::Finished => Ok(()),
        }
    }

    fn emit(
        &self,
        by_id: &BTreeMap<&str, usize>,
        chains: &[Chain],
    ) -> Result<CompiledGraph, MaterialGraphError> {
        let mut defaults = BTreeMap::new();
        let mut textures = [false; crate::MAX_SHADER_TEXTURES];
        let mut seen = vec![false; self.nodes.len()];
        for &index in chains.iter().flat_map(|chain| &chain.order) {
            if std::mem::replace(&mut seen[index], true) {
                continue;
            }
            let node = &self.nodes[index];
            if let MaterialNodeKind::SampleTexture { slot, .. } = &node.kind {
                textures[slot.index()] = true;
            }
            if let MaterialNodeKind::Float {
                value,
                parameter: Some(name),
            } = &node.kind
            {
                let error = |message| MaterialGraphError::new(Some(&node.id), None, message);
                if defaults.insert(name.to_owned(), *value).is_some() {
                    return Err(error(format!("Parameter {name:?} is already exposed by another node. Use one Float with multiple connections.")));
                }
                if defaults.len() > MAX_MATERIAL_GRAPH_PARAMETERS {
                    return Err(error(format!(
                        "Expose at most {MAX_MATERIAL_GRAPH_PARAMETERS} Float parameters."
                    )));
                }
            }
        }

        // Every function takes the same parameters and `surface` comes
        // first, so the uniform lanes follow the parameters' sorted names.
        let mut source = String::new();
        let mut ordinal = vec![0; self.nodes.len()];
        for chain in chains {
            let output = *chain.order.last().expect("a chain ends at its Output");
            let result = self.nodes[output].kind.input_type(chain.port).wgsl();
            write!(
                source,
                "fn {}(base: {result}, uv: vec2<f32>, world: vec3<f32>, time: f32",
                chain.function
            )
            .expect("writing to String is infallible");
            for name in defaults.keys() {
                write!(source, ", {name}: f32").unwrap();
            }
            writeln!(source, ") -> {result} {{").unwrap();
            for (number, &index) in chain.order.iter().enumerate() {
                ordinal[index] = number;
            }
            for (number, &index) in chain.order.iter().enumerate() {
                self.emit_node(&mut source, by_id, &ordinal, number, index, chain.port);
            }
            writeln!(
                source,
                "    return graph_node_{};\n}}",
                chain.order.len() - 1
            )
            .unwrap();
        }
        if source.len() > MAX_SURFACE_SHADER_BYTES {
            return Err(MaterialGraphError::new(None, None, "The connected graph produces more than 8 KiB of WGSL. Simplify the connections feeding the Output."));
        }
        Ok(CompiledGraph {
            source,
            defaults,
            textures,
        })
    }

    /// One `let` for node `index`, numbered `number` in a function that
    /// returns the Output's `output` input.
    fn emit_node(
        &self,
        source: &mut String,
        by_id: &BTreeMap<&str, usize>,
        ordinal: &[usize],
        number: usize,
        index: usize,
        output: MaterialPort,
    ) {
        let node = &self.nodes[index];
        let input = |port| ordinal[by_id[node.kind.input(port).expect("validated required input")]];
        let coordinate = |port, mesh: &str| {
            node.kind.input(port).map_or_else(
                || mesh.to_owned(),
                |source| format!("graph_node_{}", ordinal[by_id[source]]),
            )
        };
        let kind = node
            .kind
            .output_type()
            .unwrap_or_else(|| node.kind.input_type(output));
        write!(source, "    let graph_node_{number}: {} = ", kind.wgsl()).unwrap();
        use MaterialPort::{Edge, Value, Weight, A, B, U, V};
        match &node.kind {
            MaterialNodeKind::UvU => source.push_str("uv.x"),
            MaterialNodeKind::UvV => source.push_str("uv.y"),
            MaterialNodeKind::SampleTexture {
                slot,
                channel,
                u,
                v,
            } => {
                let function = crate::SHADER_TEXTURE_NAMES[slot.index()];
                let at = if u.is_none() && v.is_none() {
                    "uv".to_owned()
                } else {
                    format!(
                        "vec2<f32>({}, {})",
                        coordinate(U, "uv.x"),
                        coordinate(V, "uv.y")
                    )
                };
                write!(source, "{function}({at}).{}", channel.swizzle()).unwrap();
            }
            MaterialNodeKind::Time => source.push_str("time"),
            // Each function's own base: the material's colour, emission,
            // roughness, metallic or coverage. Only Colour inputs reach it.
            MaterialNodeKind::BaseColor => source.push_str("base"),
            MaterialNodeKind::Float { value, parameter } => {
                if let Some(parameter) = parameter {
                    source.push_str(parameter);
                } else {
                    write!(source, "{value:?}").unwrap();
                }
            }
            MaterialNodeKind::Color { value: [r, g, b] } => {
                write!(source, "vec3<f32>({r:?}, {g:?}, {b:?})").unwrap();
            }
            MaterialNodeKind::Add { .. } => {
                write!(source, "graph_node_{} + graph_node_{}", input(A), input(B)).unwrap();
            }
            MaterialNodeKind::Multiply { .. } => {
                write!(source, "graph_node_{} * graph_node_{}", input(A), input(B)).unwrap();
            }
            MaterialNodeKind::Fract { .. } => {
                write!(source, "fract(graph_node_{})", input(Value)).unwrap();
            }
            MaterialNodeKind::Step { .. } => {
                write!(
                    source,
                    "step(graph_node_{}, graph_node_{})",
                    input(Edge),
                    input(Value)
                )
                .unwrap();
            }
            MaterialNodeKind::Mix { .. } => {
                write!(
                    source,
                    "mix(graph_node_{}, graph_node_{}, graph_node_{})",
                    input(A),
                    input(B),
                    input(Weight)
                )
                .unwrap();
            }
            MaterialNodeKind::Output { .. } => {
                write!(source, "graph_node_{}", input(output)).unwrap();
            }
        }
        source.push_str(";\n");
    }
}

/// The Output node's inputs and the material function each one emits.
const OUTPUT_FUNCTIONS: [(MaterialPort, &str); 5] = [
    (MaterialPort::Color, "surface"),
    (MaterialPort::Emission, "emission"),
    (MaterialPort::Roughness, "roughness"),
    (MaterialPort::Metallic, "metallic"),
    (MaterialPort::Opacity, "alpha"),
];

/// The nodes one connected Output input depends on, in emission order,
/// ending with the Output node.
struct Chain {
    port: MaterialPort,
    function: &'static str,
    order: Vec<usize>,
}

impl OpaqueMaterial {
    /// Publish a validated authored graph, keeping matching pipeline source shared.
    pub fn set_material_graph(&mut self, graph: MaterialGraph) -> Result<(), MaterialGraphError> {
        let CompiledGraph {
            source,
            defaults,
            textures,
        } = graph.compile()?;
        if !self.terrain_layers.is_empty() && textures.contains(&true) {
            return Err(MaterialGraphError::new(None, None, TEXTURE_BINDINGS_SHARED));
        }
        let values = with_parameter_defaults(&self.shader_parameters, &defaults)
            .map_err(|error| MaterialGraphError::new(None, None, error.to_string()))?;
        let source = if let Some(current) = self
            .surface_shader
            .as_ref()
            .filter(|current| current.as_ref() == source)
        {
            Arc::clone(current)
        } else {
            Arc::from(source)
        };
        self.material_graph = Some(Arc::new(PublishedMaterialGraph {
            graph,
            source: Arc::clone(&source),
            defaults,
            textures,
        }));
        self.surface_shader = Some(source);
        self.shader_parameters = values;
        Ok(())
    }

    /// Explicitly replace the material's authored Shader source or clear it.
    pub fn set_surface_shader(&mut self, source: Option<Arc<str>>) -> Result<(), SceneError> {
        if let Some(source) = &source {
            crate::validate_surface_shader_size(source)?;
        }
        self.material_graph = None;
        self.surface_shader = source;
        Ok(())
    }

    /// Restore missing uniform rows after modifying a material's parameter table.
    pub fn restore_graph_parameter_defaults(&mut self) -> Result<(), SceneError> {
        if let Some(graph) = &self.material_graph {
            self.shader_parameters =
                with_parameter_defaults(&self.shader_parameters, &graph.defaults)?;
        }
        Ok(())
    }

    pub(crate) fn validate_graph_cache(&self) -> Result<(), SceneError> {
        if let Some(graph) = &self.material_graph {
            if self.surface_shader.as_ref().is_none_or(|source| {
                !Arc::ptr_eq(source, graph.source()) && source != graph.source()
            }) {
                return Err(SceneError::Invalid("Material graph source was replaced. Use the graph or shader edit command to switch modes.".into()));
            }
            if graph
                .defaults
                .keys()
                .any(|name| !self.shader_parameters.contains_key(name))
            {
                return Err(SceneError::Invalid(
                    "A material graph is missing an exposed Float value.".into(),
                ));
            }
            if !self.terrain_layers.is_empty() && graph.textures.contains(&true) {
                return Err(SceneError::Invalid(TEXTURE_BINDINGS_SHARED.into()));
            }
        }
        Ok(())
    }
}

pub(crate) const TEXTURE_BINDINGS_SHARED: &str =
    "a material cannot have both terrain_layers and shader_textures; they share texture bindings";

fn with_parameter_defaults(
    values: &BTreeMap<String, [f32; 4]>,
    defaults: &BTreeMap<String, f32>,
) -> Result<BTreeMap<String, [f32; 4]>, SceneError> {
    let mut values = values.clone();
    for (name, &value) in defaults {
        values.entry(name.clone()).or_insert([value, 0.0, 0.0, 0.0]);
    }
    crate::material_asset::validate_shader_parameters(&values)?;
    Ok(values)
}

fn valid_parameter(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_SHADER_PARAMETER_NAME_BYTES
        && name
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && name != "_"
        && !name.starts_with("__")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !name.starts_with("graph_node_")
        && !name.starts_with("rot_")
        && !matches!(
            name,
            "base"
                | "uv"
                | "world"
                | "time"
                | "surface"
                | "emission"
                | "roughness"
                | "metallic"
                | "alpha"
                | "normal"
                | "fract"
                | "step"
                | "mix"
                | "base_texture"
                | "roughness_texture"
                | "metallic_texture"
                | "normal_texture"
                | "emissive_texture"
                | "occlusion_texture"
                | "texture_a"
                | "texture_b"
                | "f32"
                | "vec2"
                | "vec3"
        )
        && !WGSL_RESERVED
            .split_ascii_whitespace()
            .any(|reserved| reserved == name)
}

// Keyword inventory from WGSL § Keywords and Reserved Words.
const WGSL_RESERVED: &str = "
alias break case const const_assert continue continuing default diagnostic discard else
enable false fn for if let loop override requires return struct switch true var while NULL
Self abstract active alignas alignof as asm asm_fragment async attribute auto await become
cast catch class co_await co_return co_yield coherent column_major common compile
compile_fragment concept const_cast consteval constexpr constinit crate debugger decltype
delete demote demote_to_helper do dynamic_cast enum explicit export extends extern external
fallthrough filter final finally friend from fxgroup get goto groupshared highp impl
implements import inline instanceof interface layout lowp macro macro_rules match mediump
meta mod module move mut mutable namespace new nil noexcept noinline nointerpolation
non_coherent noncoherent noperspective null nullptr of operator package packoffset partition
pass patch pixelfragment precise precision premerge priv protected pub public readonly ref
regardless register reinterpret_cast require resource restrict self set shared sizeof smooth
snorm static static_assert static_cast std subroutine super target template this
thread_local throw trait try type typedef typeid typename typeof union unless unorm unsafe
unsized use using varying virtual volatile wgsl where with writeonly yield
";

#[cfg(test)]
#[path = "material_graph_tests.rs"]
mod tests;

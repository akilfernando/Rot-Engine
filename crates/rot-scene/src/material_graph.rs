//! Typed authored graphs and deterministic compilation of the reachable surface.
use crate::shader_values::is_shader_name;
use crate::{
    validate_id, OpaqueMaterial, SceneError, MAX_SHADER_PARAMETER_NAME_BYTES,
    MAX_SURFACE_SHADER_BYTES,
};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::ops::Deref;
use std::sync::Arc;

pub const MAX_MATERIAL_GRAPH_NODES: usize = 128;
pub const MAX_MATERIAL_GRAPH_PARAMETERS: usize = 4;
/// The Power a Fresnel node uses while its Power input is unconnected.
pub const DEFAULT_FRESNEL_POWER: f32 = 5.0;
/// The Scale a new Gradient Noise or Voronoi node starts with: features
/// about an eighth of the UV square across.
pub const DEFAULT_NOISE_SCALE: f32 = 8.0;

fn default_fresnel_power() -> f32 {
    DEFAULT_FRESNEL_POWER
}

fn default_noise_scale() -> f32 {
    DEFAULT_NOISE_SCALE
}

/// The Strength a Normal From Height node uses while its Strength input is
/// unconnected.
pub const DEFAULT_NORMAL_STRENGTH: f32 = 1.0;

fn default_normal_strength() -> f32 {
    DEFAULT_NORMAL_STRENGTH
}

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
                        vertex_offset: None,
                        coat: None,
                        normal: None,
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
    /// The fragment's world position along one axis, in metres.
    #[serde(
        rename = "world_x",
        deserialize_with = "crate::surface::deserialize_empty_variant"
    )]
    WorldX,
    #[serde(
        rename = "world_y",
        deserialize_with = "crate::surface::deserialize_empty_variant"
    )]
    WorldY,
    #[serde(
        rename = "world_z",
        deserialize_with = "crate::surface::deserialize_empty_variant"
    )]
    WorldZ,
    #[serde(deserialize_with = "crate::surface::deserialize_empty_variant")]
    Time,
    /// 0 where the surface faces the camera, rising to 1 edge-on, raised to
    /// the Power input, or to `default_power` while it is unconnected.
    Fresnel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        power: Option<String>,
        #[serde(default = "default_fresnel_power")]
        default_power: f32,
    },
    Float {
        value: f32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parameter: Option<String>,
    },
    /// A colour; with `parameter`, a named Color the material sets.
    Color {
        value: [f32; 3],
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parameter: Option<String>,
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
    Subtract {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<String>,
    },
    /// A divided by B; where B is 0 the result is 0.
    Divide {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<String>,
    },
    /// 1 minus the value.
    OneMinus {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    Fract {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    /// The sine of the value in turns: 1 is a full cycle, the result -1 to 1.
    Sine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    /// The value raised to `exponent`, with a negative value read as 0.
    Power {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        exponent: f32,
    },
    /// The value limited to `min`..=`max`.
    Clamp {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        min: f32,
        max: f32,
    },
    Step {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        edge: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    /// 0 at `edge0`, 1 at `edge1`, smooth between; reversed edges fade out.
    Smoothstep {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
        edge0: f32,
        edge1: f32,
    },
    Mix {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weight: Option<String>,
    },
    /// A project Shader Value by name, as `shared.name` reads it: a Float
    /// reads a Number, a Color a Color or a Vector 3.
    SharedValue {
        name: String,
        value_type: MaterialValueType,
    },
    /// `on` or `off` by one of the shader's switches, which each material
    /// sets. What only the other input reads is not compiled. Nodes with one
    /// name are one switch.
    Switch {
        name: String,
        /// What a material that does not set the switch uses.
        default: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        off: Option<String>,
    },
    /// Smooth noise from 0 to 1 at (U, V) times `scale`: the engine's
    /// `gradient_noise`. An unconnected `u` or `v` reads the mesh UV.
    GradientNoise {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        u: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        v: Option<String>,
        #[serde(default = "default_noise_scale")]
        scale: f32,
    },
    /// The distance from (U, V) times `scale` to the nearest of points
    /// scattered one to a unit cell, at most 1: the engine's `cell_noise`.
    /// An unconnected `u` or `v` reads the mesh UV.
    Voronoi {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        u: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        v: Option<String>,
        #[serde(default = "default_noise_scale")]
        scale: f32,
    },
    /// A tangent-space normal, 0 to 1 per axis as Output's Normal takes
    /// it, for the surface raised by Height: the Height chain is read again
    /// one small step along +U and +V, and the slopes times Strength (or
    /// `default_strength` while it is unconnected) tilt the normal.
    NormalFromHeight {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        strength: Option<String>,
        #[serde(default = "default_normal_strength")]
        default_strength: f32,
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
        /// Which way the surface seems to face: a Color in tangent space,
        /// 0 to 1 per axis as a normal map stores it, applied on top of the
        /// material's own normal. Its chain may not use Base Color.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        normal: Option<String>,
        /// Blend materials only; other alpha modes ignore it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        opacity: Option<String>,
        /// How far each vertex moves, X, Y and Z in metres in world space,
        /// each held within 1 m. Runs on vertices, so its chain may not use
        /// Base Color, Sample Texture or Fresnel.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vertex_offset: Option<String>,
        /// Strength of the clear coat, 0 to 1, in place of the material's
        /// Coat. Connecting it gives the material a coat.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        coat: Option<String>,
    },
    /// Inside a function file only: the value of the function's input
    /// `name`, which takes `value_type`.
    FunctionInput {
        name: String,
        value_type: MaterialValueType,
    },
    /// A function file's nodes placed as one node. `function` is the file's
    /// asset ID, `inputs` connects each named input to a source node, and
    /// `body` is a copy of the file as it was when `digest` (the SHA-256 of
    /// its bytes) was read, so the material compiles without the project.
    Function {
        function: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        inputs: BTreeMap<String, String>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        digest: String,
        #[serde(default)]
        body: Arc<MaterialFunction>,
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
    Power,
    VertexOffset,
    Coat,
    Normal,
    Height,
    Strength,
    On,
    Off,
    /// A Function node's named input, by its index in the function.
    Input(u8),
}

impl MaterialPort {
    /// The port's name; a Function node's input is named by
    /// [`MaterialNodeKind::port_label`].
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
            Self::Power => "Power",
            Self::VertexOffset => "Vertex Offset",
            Self::Coat => "Coat",
            Self::Normal => "Normal",
            Self::Height => "Height",
            Self::Strength => "Strength",
            Self::On => "On",
            Self::Off => "Off",
            Self::Input(_) => "Input",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// The field holding `$port`'s source, by shared or mutable reference as
/// `$kind` is; returns `$missing` for a port the kind does not have.
macro_rules! input_slot {
    ($kind:expr, $port:expr, $missing:expr) => {
        match ($kind, $port) {
            (
                Self::Add { a, .. }
                | Self::Subtract { a, .. }
                | Self::Multiply { a, .. }
                | Self::Divide { a, .. }
                | Self::Mix { a, .. },
                MaterialPort::A,
            ) => a,
            (
                Self::Add { b, .. }
                | Self::Subtract { b, .. }
                | Self::Multiply { b, .. }
                | Self::Divide { b, .. }
                | Self::Mix { b, .. },
                MaterialPort::B,
            ) => b,
            (
                Self::Fract { value }
                | Self::OneMinus { value }
                | Self::Sine { value }
                | Self::Power { value, .. }
                | Self::Clamp { value, .. }
                | Self::Smoothstep { value, .. }
                | Self::Step { value, .. },
                MaterialPort::Value,
            ) => value,
            (Self::Step { edge, .. }, MaterialPort::Edge) => edge,
            (Self::Mix { weight, .. }, MaterialPort::Weight) => weight,
            (Self::Output { color, .. }, MaterialPort::Color) => color,
            (Self::Output { emission, .. }, MaterialPort::Emission) => emission,
            (Self::Output { roughness, .. }, MaterialPort::Roughness) => roughness,
            (Self::Output { metallic, .. }, MaterialPort::Metallic) => metallic,
            (Self::Output { normal, .. }, MaterialPort::Normal) => normal,
            (Self::Output { opacity, .. }, MaterialPort::Opacity) => opacity,
            (Self::Output { vertex_offset, .. }, MaterialPort::VertexOffset) => vertex_offset,
            (Self::Output { coat, .. }, MaterialPort::Coat) => coat,
            (
                Self::SampleTexture { u, .. }
                | Self::GradientNoise { u, .. }
                | Self::Voronoi { u, .. },
                MaterialPort::U,
            ) => u,
            (
                Self::SampleTexture { v, .. }
                | Self::GradientNoise { v, .. }
                | Self::Voronoi { v, .. },
                MaterialPort::V,
            ) => v,
            (Self::Fresnel { power, .. }, MaterialPort::Power) => power,
            (Self::Switch { on, .. }, MaterialPort::On) => on,
            (Self::Switch { off, .. }, MaterialPort::Off) => off,
            (Self::NormalFromHeight { height, .. }, MaterialPort::Height) => height,
            (Self::NormalFromHeight { strength, .. }, MaterialPort::Strength) => strength,
            _ => return $missing,
        }
    };
}

impl MaterialNodeKind {
    /// The node's inputs in card order: a fixed list per node type, and for
    /// a Function node its function's named inputs.
    pub fn ports(&self) -> Cow<'static, [(MaterialPort, MaterialValueType)]> {
        if let Self::Function { body, .. } = self {
            return Cow::Owned(
                body.inputs
                    .iter()
                    .enumerate()
                    .map(|(index, input)| (MaterialPort::Input(index as u8), input.value_type))
                    .collect(),
            );
        }
        Cow::Borrowed(self.fixed_ports())
    }

    fn fixed_ports(&self) -> &'static [(MaterialPort, MaterialValueType)] {
        use MaterialPort::{
            Coat, Color, Edge, Emission, Height, Metallic, Normal, Off, On, Opacity, Power,
            Roughness, Strength, Value, VertexOffset, Weight, A, B, U, V,
        };
        use MaterialValueType::{Color as Rgb, Float};
        match self {
            Self::Add { .. }
            | Self::Subtract { .. }
            | Self::Multiply { .. }
            | Self::Divide { .. } => &[(A, Float), (B, Float)],
            Self::Fract { .. }
            | Self::OneMinus { .. }
            | Self::Sine { .. }
            | Self::Power { .. }
            | Self::Clamp { .. }
            | Self::Smoothstep { .. } => &[(Value, Float)],
            Self::Step { .. } => &[(Edge, Float), (Value, Float)],
            Self::Mix { .. } => &[(A, Rgb), (B, Rgb), (Weight, Float)],
            Self::Output { .. } => &[
                (Color, Rgb),
                (Emission, Rgb),
                (Roughness, Float),
                (Metallic, Float),
                (Normal, Rgb),
                (Opacity, Float),
                (VertexOffset, Rgb),
                (Coat, Float),
            ],
            Self::SampleTexture { .. } | Self::GradientNoise { .. } | Self::Voronoi { .. } => {
                &[(U, Float), (V, Float)]
            }
            Self::Switch { .. } => &[(On, Float), (Off, Float)],
            Self::Fresnel { .. } => &[(Power, Float)],
            Self::NormalFromHeight { .. } => &[(Height, Float), (Strength, Float)],
            Self::UvU
            | Self::UvV
            | Self::WorldX
            | Self::WorldY
            | Self::WorldZ
            | Self::Time
            | Self::Float { .. }
            | Self::Color { .. }
            | Self::BaseColor
            | Self::SharedValue { .. }
            | Self::FunctionInput { .. }
            | Self::Function { .. } => &[],
        }
    }

    /// A port's name on this node: a Function node's input by its name.
    pub fn port_label(&self, port: MaterialPort) -> &str {
        match (self, port) {
            (Self::Function { body, .. }, MaterialPort::Input(index)) => body
                .inputs
                .get(index as usize)
                .map_or(port.label(), |input| input.name.as_str()),
            _ => port.label(),
        }
    }

    /// The output's type; for a [generic](Self::is_generic) node, its type
    /// with no input connected. [`MaterialGraph::output_types`] resolves
    /// generic nodes.
    pub fn output_type(&self) -> Option<MaterialValueType> {
        match self {
            Self::Color { .. }
            | Self::BaseColor
            | Self::Mix { .. }
            | Self::NormalFromHeight { .. }
            | Self::SampleTexture {
                channel: MaterialTextureChannel::Color,
                ..
            } => Some(MaterialValueType::Color),
            Self::Output { .. } => None,
            Self::FunctionInput { value_type, .. } | Self::SharedValue { value_type, .. } => {
                Some(*value_type)
            }
            Self::Function { body, .. } => Some(body.output.value_type),
            _ => Some(MaterialValueType::Float),
        }
    }

    pub fn input(&self, port: MaterialPort) -> Option<&str> {
        if let Self::Function { inputs, body, .. } = self {
            let MaterialPort::Input(index) = port else {
                return None;
            };
            let input = body.inputs.get(index as usize)?;
            return inputs.get(&input.name).map(String::as_str);
        }
        input_slot!(self, port, None).as_deref()
    }

    pub fn set_input(&mut self, port: MaterialPort, source: Option<String>) -> bool {
        if let Self::Function { inputs, body, .. } = self {
            let MaterialPort::Input(index) = port else {
                return false;
            };
            let Some(input) = body.inputs.get(index as usize) else {
                return false;
            };
            match source {
                Some(source) => inputs.insert(input.name.clone(), source),
                None => inputs.remove(&input.name),
            };
            return true;
        }
        *input_slot!(self, port, false) = source;
        true
    }

    /// Whether the node works on a Float or a Color: its inputs and output
    /// all take the type of its first connected input, Float when none is.
    pub fn is_generic(&self) -> bool {
        matches!(
            self,
            Self::Add { .. }
                | Self::Subtract { .. }
                | Self::Multiply { .. }
                | Self::Divide { .. }
                | Self::OneMinus { .. }
                | Self::Clamp { .. }
                | Self::Switch { .. }
        )
    }

    /// The type `port` takes. Panics for a port this kind does not have.
    fn input_type(&self, port: MaterialPort) -> MaterialValueType {
        self.ports()
            .iter()
            .find_map(|&(known, kind)| (known == port).then_some(kind))
            .expect("the node has this port")
    }

    /// Whether an unconnected `port` has a default instead of being an error:
    /// the mesh UV for Sample Texture and the noise nodes, the material's own
    /// value for Output, the node's Default Power for Fresnel.
    pub fn input_is_optional(&self, port: MaterialPort) -> bool {
        matches!(
            (self, port),
            (
                Self::SampleTexture { .. } | Self::GradientNoise { .. } | Self::Voronoi { .. },
                MaterialPort::U | MaterialPort::V
            ) | (Self::Fresnel { .. }, MaterialPort::Power)
                | (Self::NormalFromHeight { .. }, MaterialPort::Strength)
                | (
                    Self::Output { .. },
                    MaterialPort::Emission
                        | MaterialPort::Roughness
                        | MaterialPort::Metallic
                        | MaterialPort::Normal
                        | MaterialPort::Opacity
                        | MaterialPort::VertexOffset
                        | MaterialPort::Coat
                )
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialGraphError {
    pub node: Option<String>,
    pub port: Option<MaterialPort>,
    /// The input's name when `port` is a Function node's named input.
    pub input: Option<String>,
    pub message: String,
}

impl MaterialGraphError {
    fn new(node: Option<&str>, port: Option<MaterialPort>, message: impl Into<String>) -> Self {
        Self {
            node: node.map(str::to_owned),
            port,
            input: None,
            message: message.into(),
        }
    }
}

impl fmt::Display for MaterialGraphError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(node) = &self.node {
            write!(formatter, "Node {node:?}")?;
            if let Some(input) = &self.input {
                write!(formatter, " / {input}")?;
            } else if let Some(port) = self.port {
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
    defaults: BTreeMap<String, GraphParameter>,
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

    /// Exposed names, types and defaults in the emitted shader's parameter
    /// order: one uniform slot each, by name.
    pub fn parameters(&self) -> impl Iterator<Item = (&str, GraphParameter)> + '_ {
        self.defaults
            .iter()
            .map(|(name, &parameter)| (name.as_str(), parameter))
    }
}

impl Deref for PublishedMaterialGraph {
    type Target = MaterialGraph;

    fn deref(&self) -> &Self::Target {
        self.authored()
    }
}

/// One exposed graph parameter: a Float or a Color, and the value its node
/// holds, used while the material sets none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GraphParameter {
    pub value_type: MaterialValueType,
    /// The node's value, zero-padded to the four numbers a material stores.
    pub default: [f32; 4],
}

impl GraphParameter {
    /// How many of the stored numbers the shader reads: 1 or 3.
    pub fn lanes(self) -> usize {
        match self.value_type {
            MaterialValueType::Float => 1,
            MaterialValueType::Color => 3,
        }
    }
}

struct CompiledGraph {
    source: String,
    defaults: BTreeMap<String, GraphParameter>,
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

    /// Compile the graph; a graph with Function nodes compiles as its
    /// [expansion](Self::expanded), with errors naming the authored nodes.
    fn compile(&self) -> Result<CompiledGraph, MaterialGraphError> {
        if !self.has_functions() {
            return self.compile_nodes();
        }
        let expanded = self.expanded()?;
        expanded.check_wires()?;
        expanded
            .graph
            .compile_nodes()
            .map_err(|error| match error.message.as_str() {
                TOO_MUCH_WGSL => expanded.too_much_wgsl(),
                _ => expanded.authored_error(error),
            })
    }

    fn compile_nodes(&self) -> Result<CompiledGraph, MaterialGraphError> {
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
            if let Some(message) = settings_error(&node.kind) {
                return Err(error(message));
            }
            match &node.kind {
                MaterialNodeKind::Output { .. } if output.is_some() => {
                    return Err(error("Keep just one Output."));
                }
                MaterialNodeKind::Output { .. } => output = Some(index),
                _ => {}
            }
        }
        let output = output.ok_or_else(|| MaterialGraphError::new(None, None, "Add an Output."))?;
        self.check_heights(&by_id, &vec![true; self.nodes.len()])?;
        let types = self.resolve_types(&by_id);
        let links = &Links {
            by_id: &by_id,
            types: &types,
        };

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
            self.visit_input(output, port, links, &mut chain_marks, Some(&mut order))?;
            if port == MaterialPort::VertexOffset {
                vertex_chain_allowed(&self.nodes, &order)?;
            }
            if port == MaterialPort::Normal {
                normal_chain_allowed(&self.nodes, &order)?;
            }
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
                self.visit(index, links, &mut marks, None)?;
            }
        }
        self.emit(links, &chains)
    }

    /// Each node's output type, with every generic node resolved.
    pub fn output_types(&self) -> Vec<Option<MaterialValueType>> {
        let by_id = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        self.resolve_types(&by_id)
    }

    /// The type node `index`'s `port` takes, given [`Self::output_types`].
    pub fn port_type(
        &self,
        types: &[Option<MaterialValueType>],
        index: usize,
        port: MaterialPort,
    ) -> MaterialValueType {
        let kind = &self.nodes[index].kind;
        if kind.is_generic() {
            types[index].unwrap_or(MaterialValueType::Float)
        } else {
            kind.input_type(port)
        }
    }

    /// Whether node `index`'s `port` may take a source of type `ty`, given
    /// [`Self::output_types`]. A generic node takes either type until another
    /// of its inputs is connected.
    pub fn accepts(
        &self,
        types: &[Option<MaterialValueType>],
        index: usize,
        port: MaterialPort,
        ty: MaterialValueType,
    ) -> bool {
        let kind = &self.nodes[index].kind;
        if !kind.is_generic() {
            return kind.input_type(port) == ty;
        }
        kind.ports()
            .iter()
            .filter(|&&(other, _)| other != port)
            .filter_map(|&(other, _)| kind.input(other))
            .filter_map(|id| self.nodes.iter().position(|node| node.id == id))
            .all(|source| types[source].is_none_or(|other| other == ty))
    }

    /// A generic node takes the type of its first connected input whose
    /// source exists and is not part of a cycle through it; Float otherwise.
    fn resolve_types(&self, by_id: &BTreeMap<&str, usize>) -> Vec<Option<MaterialValueType>> {
        fn resolve(
            graph: &MaterialGraph,
            by_id: &BTreeMap<&str, usize>,
            index: usize,
            marks: &mut [Visit],
            types: &mut [Option<MaterialValueType>],
        ) -> Option<MaterialValueType> {
            let kind = &graph.nodes[index].kind;
            match marks[index] {
                Visit::Finished => return types[index],
                Visit::Visiting => return None,
                Visit::New if !kind.is_generic() => {
                    marks[index] = Visit::Finished;
                    types[index] = kind.output_type();
                    return types[index];
                }
                Visit::New => marks[index] = Visit::Visiting,
            }
            let resolved = kind
                .ports()
                .iter()
                .filter_map(|&(port, _)| by_id.get(kind.input(port)?))
                .find_map(|&source| resolve(graph, by_id, source, marks, types))
                .unwrap_or(MaterialValueType::Float);
            marks[index] = Visit::Finished;
            types[index] = Some(resolved);
            types[index]
        }
        let mut marks = vec![Visit::New; self.nodes.len()];
        let mut types = vec![None; self.nodes.len()];
        for index in 0..self.nodes.len() {
            resolve(self, by_id, index, &mut marks, &mut types);
        }
        types
    }

    fn visit(
        &self,
        index: usize,
        links: &Links,
        marks: &mut [Visit],
        mut order: Option<&mut Vec<usize>>,
    ) -> Result<(), MaterialGraphError> {
        marks[index] = Visit::Visiting;
        for &(port, _) in self.nodes[index].kind.ports().iter() {
            self.visit_input(index, port, links, marks, order.as_deref_mut())?;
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
        links: &Links,
        marks: &mut [Visit],
        order: Option<&mut Vec<usize>>,
    ) -> Result<(), MaterialGraphError> {
        let node = &self.nodes[index];
        let required = self.port_type(links.types, index, port);
        let error = |message| MaterialGraphError::new(Some(&node.id), Some(port), message);
        let Some(input) = node.kind.input(port) else {
            if order.is_some() && !node.kind.input_is_optional(port) {
                let wanted = if node.kind.is_generic() {
                    "Float or Color"
                } else {
                    required.label()
                };
                return Err(error(format!("Connect a {wanted} input.")));
            }
            return Ok(());
        };
        let &source = links
            .by_id
            .get(input)
            .ok_or_else(|| error(format!("Source node {input:?} is missing.")))?;
        let actual = links.types[source];
        if actual != Some(required) {
            return Err(error(format!(
                "This input needs a {}; {input:?} has {}.",
                required.label(),
                actual.map_or("no output", MaterialValueType::label),
            )));
        }
        match marks[source] {
            Visit::New => self.visit(source, links, marks, order),
            Visit::Visiting => Err(error(format!(
                "This connection to {input:?} makes a cycle."
            ))),
            Visit::Finished => Ok(()),
        }
    }

    fn emit(&self, links: &Links, chains: &[Chain]) -> Result<CompiledGraph, MaterialGraphError> {
        let mut defaults = BTreeMap::new();
        let mut switches: BTreeMap<&str, bool> = BTreeMap::new();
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
            if let MaterialNodeKind::Switch { name, default, .. } = &node.kind {
                let error = |message| MaterialGraphError::new(Some(&node.id), None, message);
                if switches
                    .insert(name, *default)
                    .is_some_and(|other| other != *default)
                {
                    return Err(error(format!(
                        "Switch {name:?} is on by default in one node and off in another. Give both the same default."
                    )));
                }
                if switches.len() > crate::MAX_SHADER_SWITCHES {
                    return Err(error(format!(
                        "Use at most {} switches; {name:?} would be one more.",
                        crate::MAX_SHADER_SWITCHES
                    )));
                }
            }
            let exposed = match &node.kind {
                MaterialNodeKind::Float {
                    value,
                    parameter: Some(name),
                } => Some((name, MaterialValueType::Float, [*value, 0.0, 0.0, 0.0])),
                MaterialNodeKind::Color {
                    value: [r, g, b],
                    parameter: Some(name),
                } => Some((name, MaterialValueType::Color, [*r, *g, *b, 0.0])),
                _ => None,
            };
            if let Some((name, value_type, default)) = exposed {
                let error = |message| MaterialGraphError::new(Some(&node.id), None, message);
                let parameter = GraphParameter {
                    value_type,
                    default,
                };
                if defaults.insert(name.to_owned(), parameter).is_some() {
                    return Err(error(format!("Parameter {name:?} is already exposed by another node. Use one {} with multiple connections.", value_type.label())));
                }
                if defaults.len() > MAX_MATERIAL_GRAPH_PARAMETERS {
                    return Err(error(format!(
                        "Expose at most {MAX_MATERIAL_GRAPH_PARAMETERS} parameters; {name:?} would be one more."
                    )));
                }
            }
        }

        if let Some(node) = self.nodes.iter().find(|node| {
            matches!(&node.kind, MaterialNodeKind::Switch { name, .. }
                if switches.contains_key(name.as_str()) && defaults.contains_key(name))
        }) {
            return Err(MaterialGraphError::new(
                Some(&node.id),
                None,
                "A parameter already has this switch's name. Rename one of them.",
            ));
        }

        // Every function takes the same parameters and `surface` comes
        // first, so the uniform lanes follow the parameters' sorted names.
        let mut source = String::new();
        for (name, default) in &switches {
            writeln!(source, "override {name}: bool = {default};").unwrap();
        }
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
            for (name, parameter) in &defaults {
                write!(source, ", {name}: {}", parameter.value_type.wgsl()).unwrap();
            }
            writeln!(source, ") -> {result} {{").unwrap();
            for (number, &index) in chain.order.iter().enumerate() {
                ordinal[index] = number;
            }
            let naming = Naming {
                ordinal: &ordinal,
                order: &chain.order,
                suffix: "",
                moved: &[],
                uv: "uv",
                world: "world",
            };
            let blocks = self.blocks(links.by_id, &chain.order);
            self.emit_block(
                &mut source,
                links,
                &naming,
                &chain.order,
                (&blocks, &[]),
                chain.port,
            );
            writeln!(
                source,
                "    return graph_node_{};\n}}",
                chain.order.len() - 1
            )
            .unwrap();
        }
        if source.len() > MAX_SURFACE_SHADER_BYTES {
            return Err(MaterialGraphError::new(None, None, TOO_MUCH_WGSL));
        }
        Ok(CompiledGraph {
            source,
            defaults,
            textures,
        })
    }

    /// Which side of which Switch each node of `order` is written in, from
    /// the outermost: the innermost place every node that reads it can see.
    /// `order` lists sources first and ends with the node that is read.
    fn blocks(&self, by_id: &BTreeMap<&str, usize>, order: &[usize]) -> BTreeMap<usize, Block> {
        let mut blocks: BTreeMap<usize, Block> = BTreeMap::new();
        if !order
            .iter()
            .any(|&at| matches!(self.nodes[at].kind, MaterialNodeKind::Switch { .. }))
        {
            return blocks;
        }
        let place = |blocks: &mut BTreeMap<usize, Block>, source: usize, from: Block| {
            blocks
                .entry(source)
                .and_modify(|block| {
                    let shared = block.iter().zip(&from).take_while(|(a, b)| a == b);
                    block.truncate(shared.count());
                })
                .or_insert(from);
        };
        for &index in order.iter().rev() {
            // Every node that reads this one has placed it by now.
            let block = blocks.entry(index).or_default().clone();
            let kind = &self.nodes[index].kind;
            for &(port, _) in kind.ports().iter() {
                let Some(&source) = kind.input(port).and_then(|id| by_id.get(id)) else {
                    continue;
                };
                let mut from = block.clone();
                if matches!(kind, MaterialNodeKind::Switch { .. }) {
                    from.push((index, port == MaterialPort::On));
                }
                place(&mut blocks, source, from);
            }
            // The copies a Normal From Height makes read the nodes that do
            // not change with the point from outside any Switch among them.
            if matches!(kind, MaterialNodeKind::NormalFromHeight { .. }) {
                let reads = self.height_reads(by_id, index).unwrap_or_default();
                let stepped = match reads.is_empty() {
                    true => Vec::new(),
                    false => self.stepped_nodes(by_id, &reads, order),
                };
                for &moved in &stepped {
                    let kind = &self.nodes[moved].kind;
                    for &(port, _) in kind.ports().iter() {
                        let source = kind.input(port).and_then(|id| by_id.get(id));
                        if let Some(&source) = source.filter(|at| !stepped.contains(at)) {
                            place(&mut blocks, source, block.clone());
                        }
                    }
                }
            }
        }
        blocks
    }

    /// The nodes of `order` that belong in `block`, each Switch with the
    /// nodes of its two sides inside it.
    fn emit_block(
        &self,
        source: &mut String,
        links: &Links,
        naming: &Naming,
        order: &[usize],
        (blocks, block): (&BTreeMap<usize, Block>, &[(usize, bool)]),
        output: MaterialPort,
    ) {
        for &index in order {
            if blocks.get(&index).map_or(&[][..], Vec::as_slice) != block {
                continue;
            }
            let kind = &self.nodes[index].kind;
            let MaterialNodeKind::Switch { name, .. } = kind else {
                let number = naming.ordinal[index];
                self.emit_node(source, links, naming, number, index, output);
                continue;
            };
            let result = format!("graph_node_{}{}", naming.ordinal[index], naming.suffix);
            let ty = links.types[index].unwrap_or(MaterialValueType::Float);
            writeln!(source, "    var {result}: {};", ty.wgsl()).unwrap();
            for (on, open) in [
                (true, format!("    if {name} {{")),
                (false, "    } else {".into()),
            ] {
                writeln!(source, "{open}").unwrap();
                let mut inner = block.to_vec();
                inner.push((index, on));
                self.emit_block(source, links, naming, order, (blocks, &inner), output);
                let port = if on {
                    MaterialPort::On
                } else {
                    MaterialPort::Off
                };
                let id = kind.input(port).expect("validated required input");
                writeln!(source, "    {result} = {};", naming.of(links.by_id[id])).unwrap();
            }
            source.push_str("    }\n");
        }
    }

    /// One `let` for node `index`, numbered `number` in a function that
    /// returns the Output's `output` input, reading what `naming` names.
    fn emit_node(
        &self,
        source: &mut String,
        links: &Links,
        naming: &Naming,
        number: usize,
        index: usize,
        output: MaterialPort,
    ) {
        let node = &self.nodes[index];
        let by_id = links.by_id;
        if let MaterialNodeKind::NormalFromHeight {
            default_strength, ..
        } = &node.kind
        {
            self.emit_normal_from_height(source, links, naming, number, index, *default_strength);
            return;
        }
        let input =
            |port| naming.of(by_id[node.kind.input(port).expect("validated required input")]);
        let coordinate = |port, mesh: String| {
            node.kind
                .input(port)
                .map_or(mesh, |source| naming.of(by_id[source]))
        };
        let (uv, world) = (naming.uv, naming.world);
        let name = format!("graph_node_{number}{}", naming.suffix);
        let kind = links.types[index].unwrap_or_else(|| node.kind.input_type(output));
        // A Float literal, or for a Color node every channel set to it.
        let splat = |value: f32| match kind {
            MaterialValueType::Float => format!("{value:?}"),
            MaterialValueType::Color => format!("vec3<f32>({value:?})"),
        };
        if let MaterialNodeKind::Smoothstep { edge0, edge1, .. } = &node.kind {
            // Written out rather than the builtin, which is undefined for
            // reversed edges on some drivers.
            writeln!(
                source,
                "    let {name}_t: f32 = clamp(({} - ({edge0:?})) / ({:?}), 0.0, 1.0);",
                input(Value),
                edge1 - edge0
            )
            .unwrap();
        }
        write!(source, "    let {name}: {} = ", kind.wgsl()).unwrap();
        use MaterialPort::{Edge, Power, Value, Weight, A, B, U, V};
        // (U, V) for a node that reads the mesh UV where they are unconnected.
        let at = |u: &Option<String>, v: &Option<String>| {
            if u.is_none() && v.is_none() {
                uv.to_owned()
            } else {
                format!(
                    "vec2<f32>({}, {})",
                    coordinate(U, format!("{uv}.x")),
                    coordinate(V, format!("{uv}.y"))
                )
            }
        };
        match &node.kind {
            // The engine's fresnel(world, power); a power at or below 0
            // from a wire counts as 0.001 there.
            MaterialNodeKind::Fresnel { default_power, .. } => {
                let power = node
                    .kind
                    .input(Power)
                    .map_or_else(|| format!("{default_power:?}"), |_| input(Power));
                write!(source, "fresnel(world, {power})").unwrap();
            }
            MaterialNodeKind::UvU => write!(source, "{uv}.x").unwrap(),
            MaterialNodeKind::UvV => write!(source, "{uv}.y").unwrap(),
            MaterialNodeKind::WorldX => write!(source, "{world}.x").unwrap(),
            MaterialNodeKind::WorldY => write!(source, "{world}.y").unwrap(),
            MaterialNodeKind::WorldZ => write!(source, "{world}.z").unwrap(),
            MaterialNodeKind::Subtract { .. } => {
                write!(source, "{} - {}", input(A), input(B)).unwrap();
            }
            MaterialNodeKind::Divide { .. } => {
                // Never divides by 0, even when a compiler folds a constant B.
                let (zero, one) = (splat(0.0), splat(1.0));
                let (a, b) = (input(A), input(B));
                write!(
                    source,
                    "select({a} / select({b}, {one}, {b} == {zero}), {zero}, {b} == {zero})"
                )
                .unwrap();
            }
            MaterialNodeKind::OneMinus { .. } => {
                write!(source, "{} - {}", splat(1.0), input(Value)).unwrap();
            }
            MaterialNodeKind::Sine { .. } => {
                write!(source, "sin({} * 6.2831855)", input(Value)).unwrap();
            }
            MaterialNodeKind::Power { exponent, .. } => {
                write!(source, "pow(max({}, 0.0), {exponent:?})", input(Value)).unwrap();
            }
            MaterialNodeKind::Clamp { min, max, .. } => {
                write!(
                    source,
                    "clamp({}, {}, {})",
                    input(Value),
                    splat(*min),
                    splat(*max)
                )
                .unwrap();
            }
            MaterialNodeKind::Smoothstep { .. } => {
                write!(source, "{name}_t * {name}_t * (3.0 - 2.0 * {name}_t)").unwrap();
            }
            MaterialNodeKind::SampleTexture {
                slot,
                channel,
                u,
                v,
            } => {
                let function = crate::SHADER_TEXTURE_NAMES[slot.index()];
                write!(source, "{function}({}).{}", at(u, v), channel.swizzle()).unwrap();
            }
            // The engine's noise at (U, V) times Scale.
            MaterialNodeKind::GradientNoise { u, v, scale }
            | MaterialNodeKind::Voronoi { u, v, scale } => {
                let function = if matches!(node.kind, MaterialNodeKind::Voronoi { .. }) {
                    "cell_noise"
                } else {
                    "gradient_noise"
                };
                write!(source, "{function}({} * {scale:?})", at(u, v)).unwrap();
            }
            MaterialNodeKind::Time => source.push_str("time"),
            MaterialNodeKind::SharedValue { name, .. } => {
                write!(source, "shared.{name}").unwrap();
            }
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
            MaterialNodeKind::Color {
                parameter: Some(parameter),
                ..
            } => source.push_str(parameter),
            MaterialNodeKind::Color {
                value: [r, g, b], ..
            } => {
                write!(source, "vec3<f32>({r:?}, {g:?}, {b:?})").unwrap();
            }
            MaterialNodeKind::Add { .. } => {
                write!(source, "{} + {}", input(A), input(B)).unwrap();
            }
            MaterialNodeKind::Multiply { .. } => {
                write!(source, "{} * {}", input(A), input(B)).unwrap();
            }
            MaterialNodeKind::Fract { .. } => {
                write!(source, "fract({})", input(Value)).unwrap();
            }
            MaterialNodeKind::Step { .. } => {
                write!(source, "step({}, {})", input(Edge), input(Value)).unwrap();
            }
            MaterialNodeKind::Mix { .. } => {
                write!(source, "mix({}, {}, {})", input(A), input(B), input(Weight)).unwrap();
            }
            // A Normal is stored 0 to 1 per axis, as a normal map is; the
            // engine turns it into world space around the material's normal.
            MaterialNodeKind::Output { .. } if output == MaterialPort::Normal => {
                write!(
                    source,
                    "tangent_to_world(base, {} * 2.0 - vec3<f32>(1.0))",
                    input(output)
                )
                .unwrap();
            }
            MaterialNodeKind::Output { .. } => {
                write!(source, "{}", input(output)).unwrap();
            }
            MaterialNodeKind::NormalFromHeight { .. } => unreachable!("emitted above"),
            MaterialNodeKind::Switch { .. } => unreachable!("emitted by emit_block"),
            MaterialNodeKind::FunctionInput { .. } | MaterialNodeKind::Function { .. } => {
                unreachable!("functions are expanded before emission")
            }
        }
        source.push_str(";\n");
    }

    /// Normal From Height node `index`, numbered `number`: the nodes its
    /// Height reads that change with the point are emitted again one
    /// [`HEIGHT_STEP`] along +U and along +V, at the UV moved that far and
    /// the world point moved that many metres along the surface by
    /// `surface_point`, and the slopes between the three Heights give the
    /// tangent-space normal, 0 to 1 per axis. No screen derivatives are
    /// used, so it runs after a discard or an early return.
    fn emit_normal_from_height(
        &self,
        source: &mut String,
        links: &Links,
        naming: &Naming,
        number: usize,
        index: usize,
        default_strength: f32,
    ) {
        let node = &self.nodes[index];
        let by_id = links.by_id;
        let reads = self
            .height_reads(by_id, index)
            .expect("checked when the chain was built");
        let stepped = self.stepped_nodes(by_id, &reads, naming.order);
        let mut moved = vec![false; self.nodes.len()];
        for &at in &stepped {
            moved[at] = true;
        }
        let height = by_id[node
            .kind
            .input(MaterialPort::Height)
            .expect("validated required input")];
        let blocks = self.blocks(by_id, &stepped);
        let mut ends = Vec::with_capacity(2);
        for (axis, offset) in [
            ("u", format!("vec2<f32>({HEIGHT_STEP:?}, 0.0)")),
            ("v", format!("vec2<f32>(0.0, {HEIGHT_STEP:?})")),
        ] {
            let suffix = format!("_{axis}{number}");
            let uv = format!("graph_node_{number}_{axis}_uv");
            let world = format!("graph_node_{number}_{axis}_world");
            if stepped
                .iter()
                .any(|&at| reads_point_uv(&self.nodes[at].kind))
            {
                writeln!(source, "    let {uv}: vec2<f32> = uv + {offset};").unwrap();
            }
            if stepped
                .iter()
                .any(|&at| reads_point_world(&self.nodes[at].kind))
            {
                writeln!(
                    source,
                    "    let {world}: vec3<f32> = surface_point(world, {offset});"
                )
                .unwrap();
            }
            let copy = Naming {
                ordinal: naming.ordinal,
                order: naming.order,
                suffix: &suffix,
                moved: &moved,
                uv: &uv,
                world: &world,
            };
            self.emit_block(
                source,
                links,
                &copy,
                &stepped,
                (&blocks, &[]),
                MaterialPort::Height,
            );
            ends.push(copy.of(height));
        }
        let point = naming.of(height);
        let strength = node.kind.input(MaterialPort::Strength).map_or_else(
            || format!("{default_strength:?}"),
            |source| naming.of(by_id[source]),
        );
        let steps = 1.0 / HEIGHT_STEP;
        writeln!(
            source,
            "    let graph_node_{number}{}: vec3<f32> = normalize(vec3<f32>(({point} - {}) * {strength} * {steps:?}, ({} - {point}) * {strength} * {steps:?}, 1.0)) * 0.5 + vec3<f32>(0.5);",
            naming.suffix, ends[0], ends[1]
        )
        .unwrap();
    }

    /// The nodes `from` and every node they read, by graph index, without
    /// `skip`: found by following wires, whatever their types, so a cycle
    /// or a wrong type does not stop it.
    fn upstream(
        &self,
        by_id: &BTreeMap<&str, usize>,
        from: impl IntoIterator<Item = usize>,
        skip: Option<usize>,
    ) -> Vec<bool> {
        let mut reads = vec![false; self.nodes.len()];
        let mut pending: Vec<usize> = from.into_iter().collect();
        while let Some(at) = pending.pop() {
            if Some(at) == skip || std::mem::replace(&mut reads[at], true) {
                continue;
            }
            let kind = &self.nodes[at].kind;
            pending.extend(
                kind.ports()
                    .iter()
                    .filter_map(|&(port, _)| by_id.get(kind.input(port)?).copied()),
            );
        }
        reads
    }

    /// The nodes Normal From Height node `index` reads through its Height,
    /// by graph index; refused when one of them is another Normal From
    /// Height, whose stepped copies would need copies of their own.
    fn height_reads(
        &self,
        by_id: &BTreeMap<&str, usize>,
        index: usize,
    ) -> Result<Vec<bool>, MaterialGraphError> {
        let node = &self.nodes[index];
        let height = node
            .kind
            .input(MaterialPort::Height)
            .and_then(|id| by_id.get(id))
            .copied();
        let reads = self.upstream(by_id, height, Some(index));
        if let Some(inner) = (0..self.nodes.len()).find(|&at| {
            reads[at]
                && matches!(
                    self.nodes[at].kind,
                    MaterialNodeKind::NormalFromHeight { .. }
                )
        }) {
            return Err(MaterialGraphError::new(
                Some(&node.id),
                Some(MaterialPort::Height),
                format!(
                    "Height cannot use another Normal From Height ({:?}).",
                    self.nodes[inner].id
                ),
            ));
        }
        Ok(reads)
    }

    /// Refuse a Normal From Height among `reads` whose Height uses another,
    /// before types are checked: no wire makes that work.
    fn check_heights(
        &self,
        by_id: &BTreeMap<&str, usize>,
        reads: &[bool],
    ) -> Result<(), MaterialGraphError> {
        for (index, node) in self.nodes.iter().enumerate() {
            if reads[index] && matches!(node.kind, MaterialNodeKind::NormalFromHeight { .. }) {
                self.height_reads(by_id, index)?;
            }
        }
        Ok(())
    }

    /// Of the nodes in `reads`, those that change with the point, in
    /// `order`: each reads the mesh UV or World itself or reads one that
    /// does. Fresnel, Time and constants keep their value at the point.
    fn stepped_nodes(
        &self,
        by_id: &BTreeMap<&str, usize>,
        reads: &[bool],
        order: &[usize],
    ) -> Vec<usize> {
        let mut moves = vec![false; self.nodes.len()];
        let mut stepped = Vec::new();
        for &at in order {
            if !reads[at] {
                continue;
            }
            let kind = &self.nodes[at].kind;
            let wired = kind.ports().iter().any(|&(port, _)| {
                kind.input(port)
                    .and_then(|id| by_id.get(id))
                    .is_some_and(|&source| moves[source])
            });
            if wired || reads_point_uv(kind) || reads_point_world(kind) {
                moves[at] = true;
                stepped.push(at);
            }
        }
        stepped
    }
}

/// How far Normal From Height steps along U and V to read its Height again:
/// in UV units for what reads the UV, and in metres along the surface for
/// what reads World.
pub const HEIGHT_STEP: f32 = 1.0 / 1024.0;

/// Whether a node reads the mesh UV itself: a UV node, or one whose U or V
/// is unconnected.
fn reads_point_uv(kind: &MaterialNodeKind) -> bool {
    match kind {
        MaterialNodeKind::UvU | MaterialNodeKind::UvV => true,
        MaterialNodeKind::SampleTexture { u, v, .. }
        | MaterialNodeKind::GradientNoise { u, v, .. }
        | MaterialNodeKind::Voronoi { u, v, .. } => u.is_none() || v.is_none(),
        _ => false,
    }
}

fn reads_point_world(kind: &MaterialNodeKind) -> bool {
    matches!(
        kind,
        MaterialNodeKind::WorldX | MaterialNodeKind::WorldY | MaterialNodeKind::WorldZ
    )
}

/// How `emit_node` names what a node reads: the values at the point, or a
/// Normal From Height's copies read one step away.
struct Naming<'a> {
    /// Each node's number in the function being emitted.
    ordinal: &'a [usize],
    /// The function's nodes in emission order.
    order: &'a [usize],
    /// Added to the name of each node in `moved`: `_u7` for the copies read
    /// one step along +U for node 7. Empty at the point.
    suffix: &'a str,
    moved: &'a [bool],
    uv: &'a str,
    world: &'a str,
}

impl Naming<'_> {
    fn of(&self, index: usize) -> String {
        if self.moved.get(index).copied().unwrap_or(false) {
            format!("graph_node_{}{}", self.ordinal[index], self.suffix)
        } else {
            format!("graph_node_{}", self.ordinal[index])
        }
    }
}

pub(crate) const TOO_MUCH_WGSL: &str = "The connected graph produces more than 8 KiB of WGSL. Simplify the connections feeding the Output.";

/// The Output node's inputs and the material function each one emits.
const OUTPUT_FUNCTIONS: [(MaterialPort, &str); 8] = [
    (MaterialPort::Color, "surface"),
    (MaterialPort::Emission, "emission"),
    (MaterialPort::Roughness, "roughness"),
    (MaterialPort::Metallic, "metallic"),
    (MaterialPort::Normal, "normal"),
    (MaterialPort::Opacity, "alpha"),
    (MaterialPort::VertexOffset, "vertex_offset"),
    (MaterialPort::Coat, crate::surface_layers::COAT_FUNCTION),
];

/// What is wrong with a node's own settings, if anything.
fn settings_error(kind: &MaterialNodeKind) -> Option<&'static str> {
    Some(match kind {
        MaterialNodeKind::Float { value, .. } if !value.is_finite() => {
            "Float value must be finite."
        }
        MaterialNodeKind::Float {
            parameter: Some(name),
            ..
        } if !valid_parameter(name) => "Choose a valid WGSL identifier for the Float parameter.",
        MaterialNodeKind::Color {
            parameter: Some(name),
            ..
        } if !valid_parameter(name) => "Choose a valid WGSL identifier for the Color parameter.",
        MaterialNodeKind::SharedValue { name, .. } if name.is_empty() => {
            "Choose a Shader Value of the project."
        }
        MaterialNodeKind::SharedValue { name, .. } if !is_shader_name(name) => {
            "Choose a Shader Value's name: letters, digits and _."
        }
        MaterialNodeKind::Switch { name, .. } if !is_shader_name(name) => {
            "Name the switch with letters, digits and _, not a shader word."
        }
        MaterialNodeKind::Color { value, .. } if !value.iter().all(|value| value.is_finite()) => {
            "Color channels must be finite."
        }
        MaterialNodeKind::Power { exponent, .. } if !(exponent.is_finite() && *exponent > 0.0) => {
            "Exponent must be a finite number above 0."
        }
        MaterialNodeKind::Fresnel { default_power, .. }
            if !(default_power.is_finite() && *default_power > 0.0) =>
        {
            "Default Power must be a finite number above 0."
        }
        MaterialNodeKind::GradientNoise { scale, .. } | MaterialNodeKind::Voronoi { scale, .. }
            if !scale.is_finite() =>
        {
            "Scale must be finite."
        }
        MaterialNodeKind::NormalFromHeight {
            default_strength, ..
        } if !default_strength.is_finite() => "Default Strength must be finite.",
        MaterialNodeKind::Clamp { min, max, .. } if !(min.is_finite() && max.is_finite()) => {
            "Min and Max must be finite."
        }
        MaterialNodeKind::Clamp { min, max, .. } if min > max => "Min must not be above Max.",
        MaterialNodeKind::Smoothstep { edge0, edge1, .. } if !(edge1 - edge0).is_finite() => {
            "Edge 0 and Edge 1 must be finite."
        }
        MaterialNodeKind::Smoothstep { edge0, edge1, .. } if edge0 == edge1 => {
            "Edge 0 and Edge 1 must differ."
        }
        _ => return None,
    })
}

/// Refuse a node the Vertex Offset chain cannot run: it runs on vertices,
/// where the material's colour, its textures and the view are not there.
fn vertex_chain_allowed(nodes: &[MaterialNode], order: &[usize]) -> Result<(), MaterialGraphError> {
    for &index in order {
        let node = &nodes[index];
        let name = match node.kind {
            MaterialNodeKind::BaseColor => "Base Color",
            MaterialNodeKind::SampleTexture { .. } => "Sample Texture",
            MaterialNodeKind::Fresnel { .. } => "Fresnel",
            MaterialNodeKind::NormalFromHeight { .. } => "Normal From Height",
            _ => continue,
        };
        return Err(MaterialGraphError::new(
            Some(&node.id),
            None,
            format!(
                "Vertex Offset cannot use a {name} node: it runs on vertices. Use UV, World, Time, Float or Color nodes."
            ),
        ));
    }
    Ok(())
}

/// Refuse Base Color in the Normal chain: the `normal` function's `base` is
/// the surface's normal, not a colour.
fn normal_chain_allowed(nodes: &[MaterialNode], order: &[usize]) -> Result<(), MaterialGraphError> {
    match order
        .iter()
        .find(|&&index| matches!(nodes[index].kind, MaterialNodeKind::BaseColor))
    {
        Some(&index) => Err(MaterialGraphError::new(
            Some(&nodes[index].id),
            None,
            "Normal cannot use a Base Color node: there it reads the surface's normal.",
        )),
        None => Ok(()),
    }
}

/// How a validated graph's inputs connect: node indexes by ID and each
/// node's output type with generic nodes resolved.
struct Links<'a> {
    by_id: &'a BTreeMap<&'a str, usize>,
    types: &'a [Option<MaterialValueType>],
}

/// The Switch sides a node is written inside, from the outermost: each
/// Switch by graph index, and whether it is its On side.
type Block = Vec<(usize, bool)>;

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
        if !self.terrain_layers.is_empty() && source.contains(crate::surface_layers::COAT_FUNCTION)
        {
            return Err(MaterialGraphError::new(
                None,
                Some(MaterialPort::Coat),
                crate::surface_layers::LAYERS_SHARED_WITH_TERRAIN,
            ));
        }
        if self.has_coat_map() && textures.contains(&true) {
            return Err(MaterialGraphError::new(
                None,
                None,
                crate::surface_layers::COAT_MAPS_SHARED_WITH_SHADER,
            ));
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
                    "A material graph is missing an exposed parameter value.".into(),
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
    defaults: &BTreeMap<String, GraphParameter>,
) -> Result<BTreeMap<String, [f32; 4]>, SceneError> {
    let mut values = values.clone();
    for (name, parameter) in defaults {
        values.entry(name.clone()).or_insert(parameter.default);
    }
    crate::material_asset::validate_shader_parameters(&values)?;
    Ok(values)
}

pub(crate) fn valid_parameter(name: &str) -> bool {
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
                | "vertex_offset"
                | "fract"
                | "step"
                | "mix"
                | "sin"
                | "pow"
                | "max"
                | "clamp"
                | "select"
                | "base_texture"
                | "roughness_texture"
                | "metallic_texture"
                | "normal_texture"
                | "emissive_texture"
                | "occlusion_texture"
                | "texture_a"
                | "texture_b"
                | "view_direction"
                | "fresnel"
                | "gradient_noise"
                | "cell_noise"
                | "tangent_to_world"
                | "surface_point"
                | "normalize"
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

#[path = "material_graph_eval.rs"]
mod eval;
pub use eval::{MaterialInputs, MaterialPoint, MaterialValue, NodeEvaluator, NodeSwatch};

#[path = "material_function.rs"]
mod function;
pub use function::{
    link_material_functions, material_function_digest, ExpandedGraph, LoadedMaterialFunction,
    MaterialFunction, MaterialFunctionInput, MaterialFunctionLibrary, MaterialFunctionOutput,
    MATERIAL_FUNCTION_EXTENSION, MATERIAL_FUNCTION_FORMAT, MATERIAL_FUNCTION_VERSION,
    MAX_MATERIAL_FUNCTION_BYTES, MAX_MATERIAL_FUNCTION_DEPTH, MAX_MATERIAL_FUNCTION_INPUTS,
    MAX_MATERIAL_FUNCTION_INPUT_NAME_BYTES,
};

#[cfg(test)]
#[path = "material_graph_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "material_function_tests.rs"]
mod function_tests;

#[cfg(test)]
#[path = "material_graph_noise_tests.rs"]
mod noise_tests;

#[cfg(test)]
#[path = "material_graph_normal_tests.rs"]
mod normal_tests;

#[cfg(test)]
#[path = "material_graph_height_tests.rs"]
mod height_tests;

#[cfg(test)]
#[path = "material_graph_variant_tests.rs"]
mod variant_tests;

#[cfg(test)]
#[path = "material_graph_golden_tests.rs"]
mod golden_tests;

#[cfg(test)]
#[path = "material_graph_color_tests.rs"]
mod color_tests;

#[cfg(test)]
#[path = "material_function_nest_tests.rs"]
mod nest_tests;

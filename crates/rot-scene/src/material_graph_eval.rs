//! One graph node's value on the CPU, computed as its generated WGSL computes
//! it. Only the node's own upstream nodes are checked, so an unfinished or
//! broken part of the canvas elsewhere does not stop it.
use super::{
    settings_error, Links, MaterialGraph, MaterialGraphError, MaterialNodeKind,
    MaterialTextureChannel, MaterialTextureSlot, MaterialValueType, Visit, HEIGHT_STEP,
};
use std::collections::BTreeMap;

/// A node's value at one point: a Float, or a linear RGB Color.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MaterialValue {
    Float(f32),
    Color([f32; 3]),
}

impl MaterialValue {
    /// One number for a Float, three for a Color.
    pub fn channels(&self) -> &[f32] {
        match self {
            Self::Float(value) => std::slice::from_ref(value),
            Self::Color(color) => color,
        }
    }

    fn float(self) -> f32 {
        match self {
            Self::Float(value) => value,
            Self::Color([red, ..]) => red,
        }
    }

    fn rgb(self) -> [f32; 3] {
        match self {
            Self::Float(value) => [value; 3],
            Self::Color(color) => color,
        }
    }

    fn map(self, f: impl Fn(f32) -> f32) -> Self {
        match self {
            Self::Float(value) => Self::Float(f(value)),
            Self::Color(color) => Self::Color(color.map(f)),
        }
    }

    /// Channel by channel, as WGSL applies an operator to two vectors.
    fn zip(self, other: Self, f: impl Fn(f32, f32) -> f32) -> Self {
        match (self, other) {
            (Self::Float(a), Self::Float(b)) => Self::Float(f(a, b)),
            (a, b) => {
                let (a, b) = (a.rgb(), b.rgb());
                Self::Color(std::array::from_fn(|channel| f(a[channel], b[channel])))
            }
        }
    }
}

/// Where and when one fragment is shaded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MaterialPoint {
    /// The UV a graph sees: V 0 is a texture's top row, as `surface.wgsl`
    /// passes it after flipping the mesh's V.
    pub uv: [f32; 2],
    /// World position in metres.
    pub world: [f32; 3],
    /// Seconds of Play.
    pub time: f32,
    /// How directly the surface faces the camera, 0 edge-on to 1 head-on;
    /// Fresnel is `(1 - facing)` raised to its power.
    pub facing: f32,
}

impl MaterialPoint {
    /// Pixel `x`, `y` of the node preview, a `size` pixel square with row 0
    /// at the top. UV runs 0 to 1 left to right and top to bottom, so a
    /// texture reads upright as it does on the surface. World position
    /// covers a 1 metre square facing +Z: X -0.5 to 0.5 left to right, Y 0.5
    /// to -0.5 top to bottom, Z 0. Fresnel sees a sphere filling the square,
    /// edge-on outside it.
    pub fn swatch(x: usize, y: usize, size: usize, time: f32) -> Self {
        let size = size.max(1) as f32;
        let u = (x as f32 + 0.5) / size;
        let v = (y as f32 + 0.5) / size;
        let (across, up) = (2.0 * u - 1.0, 1.0 - 2.0 * v);
        Self {
            uv: [u, v],
            world: [u - 0.5, 0.5 - v, 0.0],
            time,
            facing: (1.0 - across * across - up * up).max(0.0).sqrt(),
        }
    }
}

/// What a node reads besides the point: the material's values.
pub struct MaterialInputs<'a> {
    /// What Base Color reads; the material's tint for the preview.
    pub base: [f32; 3],
    /// The material's `shader_parameters`; an exposed Float reads lane 0 of
    /// its name, or its own value without one.
    pub parameters: &'a BTreeMap<String, [f32; 4]>,
    /// The material's `shader_switches`; a Switch reads its own default
    /// without one.
    pub switches: &'a BTreeMap<String, bool>,
    /// The project's Shader Values; 0 for a name it does not have.
    pub shared: Option<&'a crate::shader_values::ShaderValues>,
    /// `texture_a` or `texture_b` at a UV, as linear RGBA.
    pub sample: &'a dyn Fn(MaterialTextureSlot, [f32; 2]) -> [f32; 4],
}

/// One node of the evaluated chain, its inputs given by position in it.
struct Step<'g> {
    kind: &'g MaterialNodeKind,
    ty: MaterialValueType,
    inputs: [Option<usize>; 3],
    /// For Normal From Height, the steps its Height reads that change with
    /// the point, in order: read again one step along +U and +V.
    stepped: Vec<usize>,
}

/// A checked chain of nodes ending at the one being previewed.
pub struct NodeEvaluator<'g> {
    steps: Vec<Step<'g>>,
    uses_time: bool,
    textures: [bool; crate::MAX_SHADER_TEXTURES],
}

/// A node's values over the preview square, with each channel's range.
#[derive(Clone, Debug, PartialEq)]
pub struct NodeSwatch {
    pub size: usize,
    pub value_type: MaterialValueType,
    /// Row by row from the top.
    pub values: Vec<MaterialValue>,
    pub min: MaterialValue,
    pub max: MaterialValue,
}

impl MaterialGraph {
    /// Run `read` with node `index`'s evaluator. A graph with Function nodes
    /// is [expanded](Self::expanded) first and `index` names the authored
    /// node, so a Function node shows its output.
    pub fn with_node_evaluator<R>(
        &self,
        index: usize,
        read: impl FnOnce(Result<NodeEvaluator<'_>, MaterialGraphError>) -> R,
    ) -> R {
        if !self.has_functions() {
            return read(self.node_evaluator(index));
        }
        match self.expanded() {
            Ok(expanded) => read(expanded.node_evaluator(index)),
            Err(error) => read(Err(error)),
        }
    }

    /// The chain that computes node `index`, checked as [`Self::emit_wgsl`]
    /// checks a chain that reaches Output: types, cycles, missing inputs and
    /// node settings, for that node and its upstream nodes only.
    /// A graph with Function nodes evaluates through
    /// [`ExpandedGraph::node_evaluator`](super::ExpandedGraph::node_evaluator).
    pub fn node_evaluator(&self, index: usize) -> Result<NodeEvaluator<'_>, MaterialGraphError> {
        if self.has_functions() {
            return Err(MaterialGraphError::new(
                None,
                None,
                "Expand the graph's functions before evaluating a node.",
            ));
        }
        let node = &self.nodes[index];
        if matches!(node.kind, MaterialNodeKind::Output { .. }) {
            return Err(MaterialGraphError::new(
                Some(&node.id),
                None,
                "Output has no value of its own.",
            ));
        }
        let by_id: BTreeMap<&str, usize> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id.as_str(), index))
            .collect();
        let types = self.resolve_types(&by_id);
        let links = Links {
            by_id: &by_id,
            types: &types,
        };
        self.check_heights(&by_id, &self.upstream(&by_id, [index], None))?;
        let mut marks = vec![Visit::New; self.nodes.len()];
        let mut order = Vec::with_capacity(self.nodes.len());
        self.visit(index, &links, &mut marks, Some(&mut order))?;
        let mut position = vec![0; self.nodes.len()];
        let mut uses_time = false;
        let mut textures = [false; crate::MAX_SHADER_TEXTURES];
        let mut steps = Vec::with_capacity(order.len());
        for (number, &index) in order.iter().enumerate() {
            let node = &self.nodes[index];
            if let Some(message) = settings_error(&node.kind) {
                return Err(MaterialGraphError::new(Some(&node.id), None, message));
            }
            position[index] = number;
            let mut inputs = [None; 3];
            for (input, &(port, _)) in inputs.iter_mut().zip(node.kind.ports().iter()) {
                *input = node.kind.input(port).map(|source| position[by_id[source]]);
            }
            match node.kind {
                MaterialNodeKind::Time => uses_time = true,
                MaterialNodeKind::SampleTexture { slot, .. } => textures[slot.index()] = true,
                _ => {}
            }
            steps.push(Step {
                kind: &node.kind,
                ty: types[index].unwrap_or(MaterialValueType::Float),
                inputs,
                stepped: Vec::new(),
            });
        }
        for (number, &index) in order.iter().enumerate() {
            if matches!(
                self.nodes[index].kind,
                MaterialNodeKind::NormalFromHeight { .. }
            ) {
                let reads = self.height_reads(&by_id, index)?;
                steps[number].stepped = self
                    .stepped_nodes(&by_id, &reads, &order)
                    .into_iter()
                    .map(|at| position[at])
                    .collect();
            }
        }
        Ok(NodeEvaluator {
            steps,
            uses_time,
            textures,
        })
    }
}

impl NodeEvaluator<'_> {
    pub fn value_type(&self) -> MaterialValueType {
        self.steps
            .last()
            .map_or(MaterialValueType::Float, |step| step.ty)
    }

    /// Whether the value changes with the seconds of Play.
    pub fn uses_time(&self) -> bool {
        self.uses_time
    }

    /// Which of `texture_a` and `texture_b` the chain reads.
    pub fn textures(&self) -> [bool; crate::MAX_SHADER_TEXTURES] {
        self.textures
    }

    /// The node's value at `at`. `scratch` holds the chain's values and
    /// may be reused between calls.
    pub fn evaluate(
        &self,
        at: &MaterialPoint,
        material: &MaterialInputs,
        scratch: &mut Vec<MaterialValue>,
    ) -> MaterialValue {
        scratch.clear();
        for number in 0..self.steps.len() {
            let next = self.step_value(number, at, material, scratch);
            scratch.push(next);
        }
        scratch.last().copied().unwrap_or(MaterialValue::Float(0.0))
    }

    /// Step `number`'s value at `at`, given the values of the steps before
    /// it.
    fn step_value(
        &self,
        number: usize,
        at: &MaterialPoint,
        material: &MaterialInputs,
        values: &[MaterialValue],
    ) -> MaterialValue {
        use MaterialNodeKind as K;
        use MaterialValue::{Color, Float};
        let step = &self.steps[number];
        let input = |slot: usize| step.inputs[slot].map(|source| values[source]);
        let value = |slot: usize| input(slot).expect("checked required input");
        let next = match step.kind {
            K::UvU => Float(at.uv[0]),
            K::UvV => Float(at.uv[1]),
            K::WorldX => Float(at.world[0]),
            K::WorldY => Float(at.world[1]),
            K::WorldZ => Float(at.world[2]),
            K::Time => Float(at.time),
            // The engine's fresnel: a wired power at or below 0.001
            // counts as 0.001.
            K::Fresnel { default_power, .. } => {
                let power = input(0).map_or(*default_power, MaterialValue::float);
                let power = if power > 0.001 { power } else { 0.001 };
                Float((1.0 - at.facing.clamp(0.0, 1.0)).powf(power))
            }
            K::Float { value, parameter } => Float(
                parameter
                    .as_ref()
                    .and_then(|name| material.parameters.get(name))
                    .map_or(*value, |lanes| lanes[0]),
            ),
            K::Color { value, parameter } => Color(
                parameter
                    .as_ref()
                    .and_then(|name| material.parameters.get(name))
                    .map_or(*value, |lanes| [lanes[0], lanes[1], lanes[2]]),
            ),
            K::BaseColor => Color(material.base),
            K::SharedValue { name, value_type } => {
                let row = material
                    .shared
                    .and_then(|shared| Some(shared.rows()[shared.index(name)?]))
                    .unwrap_or_default();
                match value_type {
                    MaterialValueType::Float => Float(row[0]),
                    MaterialValueType::Color => Color([row[0], row[1], row[2]]),
                }
            }
            K::Switch { name, default, .. } => {
                let on = material.switches.get(name).copied().unwrap_or(*default);
                value(usize::from(!on))
            }
            K::Add { .. } => value(0).zip(value(1), |a, b| a + b),
            K::Subtract { .. } => value(0).zip(value(1), |a, b| a - b),
            K::Multiply { .. } => value(0).zip(value(1), |a, b| a * b),
            K::Divide { .. } => value(0).zip(value(1), |a, b| if b == 0.0 { 0.0 } else { a / b }),
            K::OneMinus { .. } => value(0).map(|x| 1.0 - x),
            // WGSL's fract is x - floor(x), never negative.
            K::Fract { .. } => value(0).map(|x| x - x.floor()),
            K::Sine { .. } => value(0).map(|x| (x * 6.283_185_5).sin()),
            K::Power { exponent, .. } => value(0).map(|x| x.max(0.0).powf(*exponent)),
            K::Clamp { min, max, .. } => value(0).map(|x| x.max(*min).min(*max)),
            K::Step { .. } => Float(if value(1).float() >= value(0).float() {
                1.0
            } else {
                0.0
            }),
            K::Smoothstep { edge0, edge1, .. } => {
                let t = ((value(0).float() - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
                Float(t * t * (3.0 - 2.0 * t))
            }
            K::Mix { .. } => {
                let weight = value(2).float();
                value(0).zip(value(1), |a, b| a * (1.0 - weight) + b * weight)
            }
            K::SampleTexture { slot, channel, .. } => {
                let u = input(0).map_or(at.uv[0], MaterialValue::float);
                let v = input(1).map_or(at.uv[1], MaterialValue::float);
                let [red, green, blue, alpha] = (material.sample)(*slot, [u, v]);
                match channel {
                    MaterialTextureChannel::Color => Color([red, green, blue]),
                    MaterialTextureChannel::R => Float(red),
                    MaterialTextureChannel::G => Float(green),
                    MaterialTextureChannel::B => Float(blue),
                    MaterialTextureChannel::A => Float(alpha),
                }
            }
            // The engine's noise at (U, V) times Scale.
            K::GradientNoise { scale, .. } | K::Voronoi { scale, .. } => {
                let u = input(0).map_or(at.uv[0], MaterialValue::float);
                let v = input(1).map_or(at.uv[1], MaterialValue::float);
                let p = [u * scale, v * scale];
                Float(if matches!(step.kind, K::Voronoi { .. }) {
                    crate::material_noise::cell_noise(p)
                } else {
                    crate::material_noise::gradient_noise(p)
                })
            }
            // The Height chain read again one step along +U and +V, as
            // the shader does; on the preview square +U is world +X and
            // +V world -Y.
            K::NormalFromHeight {
                default_strength, ..
            } => {
                let height = step.inputs[0].expect("checked required input");
                let strength = input(1).map_or(*default_strength, MaterialValue::float);
                let point = values[height].float();
                let mut ends = [point; 2];
                for (end, (uv, world)) in ends.iter_mut().zip([
                    ([HEIGHT_STEP, 0.0], [HEIGHT_STEP, 0.0]),
                    ([0.0, HEIGHT_STEP], [0.0, -HEIGHT_STEP]),
                ]) {
                    let moved = MaterialPoint {
                        uv: [at.uv[0] + uv[0], at.uv[1] + uv[1]],
                        world: [at.world[0] + world[0], at.world[1] + world[1], at.world[2]],
                        ..*at
                    };
                    let mut copy = values.to_vec();
                    for &stepped in &step.stepped {
                        copy[stepped] = self.step_value(stepped, &moved, material, &copy);
                    }
                    *end = copy[height].float();
                }
                let steps = 1.0 / HEIGHT_STEP;
                let normal = [
                    (point - ends[0]) * strength * steps,
                    (ends[1] - point) * strength * steps,
                    1.0,
                ];
                let length = normal.iter().map(|axis| axis * axis).sum::<f32>().sqrt();
                Color(normal.map(|axis| axis / length * 0.5 + 0.5))
            }
            K::Output { .. } => unreachable!("an Output is never part of a chain"),
            K::FunctionInput { .. } | K::Function { .. } => {
                unreachable!("a chain is evaluated after functions are expanded")
            }
        };
        // A generic node working on Colours keeps a Colour.
        match (step.ty, next) {
            (MaterialValueType::Color, Float(value)) => Color([value; 3]),
            _ => next,
        }
    }

    /// The node's values over the `size` pixel preview square at `time`
    /// seconds; see [`MaterialPoint::swatch`].
    pub fn swatch(&self, size: usize, time: f32, material: &MaterialInputs) -> NodeSwatch {
        let mut scratch = Vec::with_capacity(self.steps.len());
        let values: Vec<_> = (0..size * size)
            .map(|pixel| {
                let at = MaterialPoint::swatch(pixel % size, pixel / size, size, time);
                self.evaluate(&at, material, &mut scratch)
            })
            .collect();
        let value_type = self.value_type();
        let start = |value: f32| match value_type {
            MaterialValueType::Float => MaterialValue::Float(value),
            MaterialValueType::Color => MaterialValue::Color([value; 3]),
        };
        let (mut min, mut max) = (start(f32::INFINITY), start(f32::NEG_INFINITY));
        for value in &values {
            min = min.zip(*value, f32::min);
            max = max.zip(*value, f32::max);
        }
        NodeSwatch {
            size,
            value_type,
            values,
            min,
            max,
        }
    }
}

#[cfg(test)]
#[path = "material_graph_eval_tests.rs"]
mod tests;

//! Node Preview: the selected graph node's value over a small square,
//! computed on the CPU only while the node is selected and its inputs change.
use super::super::asset_thumbnails::Pixels;
use crate::{strings::Text, ui_kit, ui_kit::tokens::*};
use eframe::egui;
use rot_scene::shader_values::ShaderValues;
use rot_scene::{
    MaterialGraph, MaterialGraphError, MaterialInputs, MaterialNode, MaterialNodeKind,
    MaterialTextureSlot, MaterialValue, NodeEvaluator, OpaqueMaterial, TextureAddress,
    TextureFilter, MAX_SHADER_TEXTURES,
};
use std::sync::{Arc, Mutex};

/// The square's edge in pixels, drawn one point per pixel.
pub(in crate::scene_editor) const SIZE: usize = 64;

/// What a shader texture slot holds for the preview.
#[derive(Clone)]
pub(in crate::scene_editor) enum Slot {
    Empty,
    /// Named but not in the loaded textures yet.
    NotLoaded,
    Ready(Arc<rot_assets::Texture>),
}

impl PartialEq for Slot {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Empty, Self::Empty) | (Self::NotLoaded, Self::NotLoaded) => true,
            (Self::Ready(a), Self::Ready(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// The material values the preview reads, gathered by the material form.
pub(in crate::scene_editor) struct Inputs<'a> {
    pub material: &'a OpaqueMaterial,
    pub textures: [Slot; MAX_SHADER_TEXTURES],
    /// Seconds since Animate Materials was turned on; `None` while it is off.
    pub time: Option<f32>,
    /// The project's Shader Values, for Shared Value nodes.
    pub shared: Option<Arc<ShaderValues>>,
}

impl<'a> Inputs<'a> {
    /// The draft `material`'s shader texture slots resolved in `loaded`.
    pub(in crate::scene_editor) fn new(
        material: &'a OpaqueMaterial,
        loaded: &rot_app::TextureMap,
        time: Option<f32>,
        shared: Option<Arc<ShaderValues>>,
    ) -> Self {
        Self {
            material,
            textures: std::array::from_fn(|index| {
                match material
                    .shader_textures
                    .get(index)
                    .and_then(|slot| slot.texture.as_ref())
                {
                    None => Slot::Empty,
                    Some(id) => loaded
                        .get(id)
                        .map_or(Slot::NotLoaded, |texture| Slot::Ready(Arc::clone(texture))),
                }
            }),
            time,
            shared,
        }
    }
}

/// Everything one preview reads, owned so a worker can compute it.
#[derive(Clone, PartialEq)]
struct Key {
    node: usize,
    /// The graph's nodes without their canvas positions.
    graph: MaterialGraph,
    base: [f32; 3],
    parameters: std::collections::BTreeMap<String, [f32; 4]>,
    switches: std::collections::BTreeMap<String, bool>,
    shared: Option<Arc<ShaderValues>>,
    textures: [Slot; MAX_SHADER_TEXTURES],
    address: TextureAddress,
    filter: TextureFilter,
    /// Seconds of Play, kept at 0 for a value that does not use them.
    time: f32,
    uses_time: bool,
}

impl Key {
    fn new(node: usize, graph: &MaterialGraph, inputs: &Inputs, time: f32) -> Self {
        let material = inputs.material;
        let uses_time = graph.with_node_evaluator(node, |evaluator| {
            evaluator.is_ok_and(|evaluator| evaluator.uses_time())
        });
        Self {
            node,
            graph: MaterialGraph {
                nodes: graph
                    .nodes
                    .iter()
                    .map(|node| MaterialNode {
                        position: [0.0; 2],
                        ..node.clone()
                    })
                    .collect(),
            },
            base: material.tint,
            parameters: material.shader_parameters.clone(),
            switches: material.shader_switches.clone(),
            shared: inputs.shared.clone(),
            textures: inputs.textures.clone(),
            address: material.address,
            filter: material.filter,
            time: if uses_time { time } else { 0.0 },
            uses_time,
        }
    }

    /// Whether this key still describes node `node` of `graph`; moving a
    /// card on the canvas changes nothing.
    fn matches(&self, node: usize, graph: &MaterialGraph, inputs: &Inputs, time: f32) -> bool {
        let material = inputs.material;
        self.node == node
            && (self.time == time || !self.uses_time)
            && self.base == material.tint
            && self.address == material.address
            && self.filter == material.filter
            && self.textures == inputs.textures
            && self.parameters == material.shader_parameters
            && self.switches == material.shader_switches
            && self.shared == inputs.shared
            && self.graph.nodes.len() == graph.nodes.len()
            && self
                .graph
                .nodes
                .iter()
                .zip(&graph.nodes)
                .all(|(known, node)| known.id == node.id && known.kind == node.kind)
    }
}

/// A computed preview: the image and range, or why there is none.
pub(in crate::scene_editor) struct Shown {
    pub image: Option<egui::ColorImage>,
    pub range: Option<(MaterialValue, MaterialValue)>,
    /// Plain-word states: the error, Output, or a texture slot's state.
    pub notes: Vec<String>,
    pub uses_time: bool,
}

type Pending = Arc<Mutex<Option<Shown>>>;

/// The selected node's preview. A 128-node chain takes about 3 ms in a
/// release build, so each computation runs on its own short-lived thread,
/// one at a time; the newest request waits for the running one.
#[derive(Default)]
pub(in crate::scene_editor) struct NodePreview {
    /// What the preview should show now.
    key: Option<Key>,
    /// Whether `key` has been handed to a worker.
    started: bool,
    running: Option<Pending>,
    shown: Option<Shown>,
    texture: Option<egui::TextureHandle>,
}

#[cfg(test)]
thread_local! {
    /// How many previews the UI on this thread has asked a worker for.
    pub(in crate::scene_editor) static REQUESTS: std::cell::Cell<u32> =
        const { std::cell::Cell::new(0) };
}

impl NodePreview {
    #[cfg(test)]
    pub(in crate::scene_editor) fn shown(&self) -> Option<&Shown> {
        self.shown.as_ref()
    }

    /// Whether the preview shows what it was last asked for.
    #[cfg(test)]
    pub(in crate::scene_editor) fn settled(&self) -> bool {
        self.running.is_none() && (self.key.is_none() || self.started)
    }

    /// Draw the preview of node `selected`, computing it again only when
    /// what it reads changed.
    pub(in crate::scene_editor) fn show(
        &mut self,
        ui: &mut egui::Ui,
        graph: &MaterialGraph,
        selected: Option<usize>,
        inputs: &Inputs,
    ) {
        let Some(node) = selected.filter(|&index| index < graph.nodes.len()) else {
            *self = Self {
                texture: self.texture.take(),
                ..Default::default()
            };
            return;
        };
        let time = inputs.time.unwrap_or(0.0);
        if !self
            .key
            .as_ref()
            .is_some_and(|key| key.matches(node, graph, inputs, time))
        {
            self.key = Some(Key::new(node, graph, inputs, time));
            self.started = false;
        }
        let finished = self
            .running
            .as_ref()
            .and_then(|slot| slot.lock().ok()?.take());
        if let Some(shown) = finished {
            self.running = None;
            if let Some(image) = &shown.image {
                let options = egui::TextureOptions::NEAREST;
                match &mut self.texture {
                    Some(texture) => texture.set(image.clone(), options),
                    None => {
                        self.texture = Some(ui.ctx().load_texture(
                            "material_graph_node_preview",
                            image.clone(),
                            options,
                        ));
                    }
                }
            }
            self.shown = Some(shown);
        }
        if let (None, false, Some(key)) = (&self.running, self.started, &self.key) {
            self.started = true;
            self.running = Some(start(key.clone(), ui.ctx().clone()));
            #[cfg(test)]
            REQUESTS.with(|count| count.set(count.get() + 1));
        }
        let Some(shown) = &self.shown else {
            return;
        };
        // A value that moves with time is computed again next frame, only
        // while Animate Materials runs the clock.
        if shown.uses_time && inputs.time.is_some() {
            ui.ctx().request_repaint();
        }
        ui.push_id("material_graph_node_preview", |ui| {
            ui.add_space(SPACE_S);
            ui_kit::section_title(ui, Text::MaterialGraphNodePreview.plain());
            if let (Some(_), Some(texture)) = (&shown.image, &self.texture) {
                let size = egui::Vec2::splat(SIZE as f32);
                ui.add(egui::Image::new((texture.id(), size)).fit_to_exact_size(size));
            }
            if let Some((min, max)) = shown.range {
                for (label, value) in [(Text::MaterialGraphMin, min), (Text::MaterialGraphMax, max)]
                {
                    ui_kit::property_row(ui, label.plain(), |ui| {
                        ui.add(egui::Label::new(range_text(value)).selectable(true));
                    });
                }
            }
            for note in &shown.notes {
                ui_kit::status_warning(ui, note).on_hover_text(note);
            }
        });
    }
}

/// Compute `key` on a worker thread that repaints `ctx` when it is done;
/// the result lands in the returned slot.
fn start(key: Key, ctx: egui::Context) -> Pending {
    let slot: Pending = Arc::new(Mutex::new(None));
    let key = Arc::new(key);
    let work = {
        let (key, slot) = (Arc::clone(&key), Arc::clone(&slot));
        move || {
            let shown = compute(&key);
            if let Ok(mut result) = slot.lock() {
                *result = Some(shown);
            }
            ctx.request_repaint();
        }
    };
    let spawned = std::thread::Builder::new()
        .name("material-node-preview".into())
        .spawn(work);
    if spawned.is_err() {
        // Without a thread, compute here rather than show nothing.
        let shown = compute(&key);
        if let Ok(mut result) = slot.lock() {
            *result = Some(shown);
        }
    }
    slot
}

/// Node `index`'s range over the preview square for `material_inspect`,
/// with the seconds of Play at 0: its type, each channel's min and max,
/// whether it uses time and any texture slot states; or why it has none.
pub(in crate::scene_editor) fn node_range_json(
    graph: &MaterialGraph,
    index: usize,
    material: &OpaqueMaterial,
    loaded: &rot_app::TextureMap,
    shared: Option<Arc<ShaderValues>>,
) -> serde_json::Value {
    let inputs = Inputs::new(material, loaded, None, shared);
    let shown = compute(&Key::new(index, graph, &inputs, 0.0));
    let id = &graph.nodes[index].id;
    match shown.range {
        Some((min, max)) => serde_json::json!({
            "node_id":id,
            "type":match min {
                MaterialValue::Float(_) => "float",
                MaterialValue::Color(_) => "color",
            },
            "min":min.channels(),
            "max":max.channels(),
            "uses_time":shown.uses_time,
            "notes":shown.notes,
        }),
        None => serde_json::json!({"node_id":id, "error":shown.notes.join(" ")}),
    }
}

/// One value's channels as numbers: `0.250` or `0.250, 0.500, 1.000`.
pub(in crate::scene_editor) fn range_text(value: MaterialValue) -> String {
    value
        .channels()
        .iter()
        .map(|channel| format!("{channel:.3}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Compute `key`; a Function node shows its output, computed through its
/// function's nodes.
fn compute(key: &Key) -> Shown {
    key.graph
        .with_node_evaluator(key.node, |evaluator| compute_with(key, evaluator))
}

fn compute_with(key: &Key, evaluator: Result<NodeEvaluator, MaterialGraphError>) -> Shown {
    let (graph, node) = (&key.graph, key.node);
    let evaluator = match evaluator {
        Ok(evaluator) => evaluator,
        Err(error) => {
            let note = if matches!(graph.nodes[node].kind, MaterialNodeKind::Output { .. }) {
                Text::MaterialGraphPreviewOutput.plain().to_owned()
            } else {
                error.to_string()
            };
            return Shown {
                image: None,
                range: None,
                notes: vec![note],
                uses_time: false,
            };
        }
    };
    let used = evaluator.textures();
    let mut notes = Vec::new();
    let pixels: Vec<Option<Pixels>> = key
        .textures
        .iter()
        .zip(MaterialTextureSlot::ALL)
        .map(|(slot, which)| {
            let text = match slot {
                Slot::Ready(texture) => match Pixels::from_texture(texture, SIZE as u32) {
                    Some(pixels) => return Some(pixels),
                    None => Text::MaterialGraphPreviewNotLoaded,
                },
                Slot::NotLoaded => Text::MaterialGraphPreviewNotLoaded,
                Slot::Empty => Text::MaterialGraphPreviewEmptySlot,
            };
            if used[which.index()] {
                notes.push(text.plain().replace("{slot}", which.label()));
            }
            None
        })
        .collect();
    // An empty slot reads white, as it does on the surface.
    let sample = |slot: MaterialTextureSlot, [u, v]: [f32; 2]| {
        pixels[slot.index()].as_ref().map_or([1.0; 4], |pixels| {
            pixels
                .sample_with(glam::Vec2::new(u, v), key.address, key.filter)
                .to_array()
        })
    };
    let swatch = evaluator.swatch(
        SIZE,
        key.time,
        &MaterialInputs {
            base: key.base,
            parameters: &key.parameters,
            switches: &key.switches,
            shared: key.shared.as_deref(),
            sample: &sample,
        },
    );
    let display = |channel: f32| egui::ecolor::gamma_u8_from_linear_f32(channel.clamp(0.0, 1.0));
    let colors = swatch
        .values
        .iter()
        .map(|value| match *value {
            MaterialValue::Float(grey) => {
                let grey = display(grey);
                egui::Color32::from_rgb(grey, grey, grey)
            }
            MaterialValue::Color([red, green, blue]) => {
                egui::Color32::from_rgb(display(red), display(green), display(blue))
            }
        })
        .collect();
    Shown {
        image: Some(egui::ColorImage::new([SIZE, SIZE], colors)),
        range: Some((swatch.min, swatch.max)),
        notes,
        uses_time: evaluator.uses_time(),
    }
}

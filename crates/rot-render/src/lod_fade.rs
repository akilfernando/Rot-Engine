//! The cross-fade between two levels of detail. While an object fades, a
//! view draws it twice: the level it arrives at and the one it leaves, each
//! keeping the pixels the other drops. A pixel's rank in an 8 by 8 ordered
//! dither pattern is compared once with the pair's cut, `<` for one row and
//! `>=` for the other, so every pixel has exactly one level: nothing is
//! blended or sorted, and with multisampling the whole pixel goes one way.
//!
//! The pattern stands still on the screen. With temporal anti-aliasing it
//! steps through eight offsets with the camera's own, so the eight draws a
//! still frame averages show each pixel in both levels by their shares.
//!
//! A row carries its share in the lane that holds a skinned row's first bone,
//! which a rigid row leaves unused. Fading rows have groups of their own and
//! pipelines with the test added to the shader; every other draw keeps the
//! pipelines it had. The pipelines compile on worker threads. A view whose
//! pipelines are not ready draws the level arrived at alone.
use crate::{
    mesh_lod::EffectiveGeometry,
    scene_pipeline::{scene_pipeline_lazy, MeshLayout, ScenePipelines, WarmKey},
    GpuWorkers, LocalVariant, COLOR, HDR_COLOR,
};
use rot_scene::component_scene::MeshLodLevel;
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, OnceLock,
    },
};

/// Game time a fade takes.
pub(crate) const SECONDS: f32 = 0.3;

/// Ranks in the dither pattern.
const RANKS: u32 = 64;

/// Marks a row that fades, above its cut and side.
const FADES: u32 = 1 << 8;
const UPPER: u32 = 1 << 7;

/// The pixels one row of a fading pair draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Share {
    /// 1 to 63: where the ranks are divided.
    cut: u32,
    /// Draws the ranks from the cut up, not those below it.
    upper: bool,
}

impl Share {
    /// The arriving level's share after `progress`, 0 to 1. A fade that
    /// turned back has its sides swapped, so the pixels that had already
    /// changed are the ones that change back.
    pub fn arriving(progress: f32, swapped: bool) -> Self {
        let ranks = ((progress * RANKS as f32).round() as u32).clamp(1, RANKS - 1);
        Self {
            cut: if swapped { RANKS - ranks } else { ranks },
            upper: swapped,
        }
    }

    /// The rest of the pixels.
    pub fn other(self) -> Self {
        Self {
            upper: !self.upper,
            ..self
        }
    }

    /// The value of the row's spare lane, read back as bits.
    pub fn lane(self) -> f32 {
        f32::from_bits(FADES | if self.upper { UPPER } else { 0 } | self.cut)
    }

    /// Whether a row with this share draws a pixel, as the shader decides.
    #[cfg(test)]
    pub fn draws(self, pixel: [u32; 2], phase: u32) -> bool {
        ((rank(pixel) + phase) % RANKS < self.cut) != self.upper
    }
}

/// A pixel's place in the pattern: an 8 by 8 Bayer matrix.
#[cfg(test)]
fn rank([x, y]: [u32; 2]) -> u32 {
    let x = x ^ y;
    (0..3).fold(0, |rank, bit| {
        rank | ((x >> bit) & 1) << (5 - 2 * bit) | ((y >> bit) & 1) << (4 - 2 * bit)
    })
}

/// Keeps the pattern where it is under temporal anti-aliasing, for the probe
/// that compares the two.
#[cfg(test)]
pub(crate) static STILL_PATTERN: AtomicBool = AtomicBool::new(false);

/// The pattern's offset for one of temporal anti-aliasing's eight draws:
/// eight ranks apart, in an order that spreads the first few.
pub(crate) fn phase(draw: u32) -> f32 {
    #[cfg(test)]
    if STILL_PATTERN.load(Ordering::Relaxed) {
        return 0.0;
    }
    (((draw & 1) << 2 | (draw & 2) | (draw & 4) >> 2) * 8) as f32
}

/// The test, added to a scene shader. `lane` is the bits of the row's
/// `normal0.w`; `wind.w` holds the pattern's offset.
const FUNCTION: &str = "
fn lod_fade_hides(position: vec4<f32>, lane: u32) -> bool {
    let y = vec2<u32>(position.xy).y;
    let x = vec2<u32>(position.xy).x ^ y;
    let rank = ((x & 1u) << 5u) | ((y & 1u) << 4u) | ((x & 2u) << 2u)
        | ((y & 2u) << 1u) | ((x & 4u) >> 1u) | ((y & 4u) >> 2u);
    let below = ((rank + u32(camera.wind.w)) & 63u) < (lane & 127u);
    return below == ((lane & 128u) != 0u);
}
";

fn replace(shader: &mut String, anchor: &str, text: &str) {
    assert_eq!(
        shader.matches(anchor).count(),
        1,
        "a scene shader has {anchor:?} once"
    );
    *shader = shader.replacen(anchor, text, 1);
}

/// A scene shader whose fragments drop the pixels of the other level. The
/// test comes after the shading, so the derivatives that choose texture
/// mips see whole triangles.
fn with_test(mut shader: String, lane: &str) -> String {
    for call in [
        "shade(v, v.normal)",
        "shade(v, select(-v.normal, v.normal, front))",
    ] {
        replace(
            &mut shader,
            &format!("    return {call};\n"),
            &format!(
                "    let shaded = {call};\n    if lod_fade_hides(v.position, {lane}) {{\n        discard;\n    }}\n    return shaded;\n"
            ),
        );
    }
    shader.push_str(FUNCTION);
    shader
}

/// The surface shader, with a material's functions or without, that fades.
fn surface_fade(shader: String) -> String {
    with_test(shader, "bitcast<u32>(instances[v.instance].normal0.w)")
}

/// The legacy scene shader that fades. Its fragments do not know their
/// instance, so the vertex stage passes the lane on.
fn legacy_fade() -> String {
    let mut shader = crate::default_shader().to_owned();
    replace(
        &mut shader,
        "    @location(8) @interpolate(flat) layer: u32,\n",
        "    @location(8) @interpolate(flat) layer: u32,\n    @location(5) @interpolate(flat) lod_fade: u32,\n",
    );
    replace(
        &mut shader,
        "    o.layer = object_layer(inst);\n",
        "    o.layer = object_layer(inst);\n    o.lod_fade = bitcast<u32>(inst.normal0.w);\n",
    );
    with_test(shader, "v.lod_fade")
}

/// Whether a draw group holds one side of a fade.
#[derive(Clone, Debug, Default)]
pub(crate) enum GroupFade {
    #[default]
    None,
    /// None, but a level here may fade to another: have the pipelines ready.
    Ready(Ready),
    /// The rows of levels being arrived at.
    Arriving(Refusal),
    /// The rows of the levels they replace.
    Leaving(Refusal),
}

/// What the renderers of a group may fade between.
#[derive(Clone, Debug, Default)]
pub(crate) struct Ready {
    /// The last renderer's base and levels, which the next one often shares.
    last: Option<(Option<MeshLayout>, Arc<[MeshLodLevel]>)>,
    /// The vertex attributes of their meshes; `None` is the cube.
    layouts: Vec<Option<MeshLayout>>,
}

impl GroupFade {
    /// Notes a renderer that may fade between `base` and `levels`.
    pub fn expect(
        &mut self,
        base: EffectiveGeometry<'_>,
        levels: &Arc<[MeshLodLevel]>,
        meshes: &BTreeMap<String, Arc<rot_assets::Mesh>>,
    ) {
        let layout = |geometry: EffectiveGeometry<'_>| geometry.mesh.map(|m| MeshLayout::of(m));
        let base = layout(base);
        if matches!(self, Self::None) {
            *self = Self::Ready(Ready::default());
        }
        let Self::Ready(ready) = self else { return };
        if ready
            .last
            .as_ref()
            .is_some_and(|(last_base, last)| *last_base == base && last == levels)
        {
            return;
        }
        let layouts = levels
            .iter()
            .map(|level| layout(EffectiveGeometry::from_level(&level.geometry, meshes)));
        for layout in std::iter::once(base).chain(layouts) {
            if !ready.layouts.contains(&layout) {
                ready.layouts.push(layout);
            }
        }
        ready.last = Some((base, Arc::clone(levels)));
    }

    fn refusal(&self) -> Option<&Refusal> {
        match self {
            Self::Arriving(refusal) | Self::Leaving(refusal) => Some(refusal),
            Self::None | Self::Ready(_) => None,
        }
    }

    /// Whether its rows draw only their share of the pixels.
    pub fn is_shared(&self) -> bool {
        self.refusal().is_some()
    }

    pub fn is_leaving(&self) -> bool {
        matches!(self, Self::Leaving(_))
    }
}

/// Set by a draw that could not fade, so the view's memory ends the fades it
/// holds and no fade appears halfway through.
#[derive(Clone, Debug, Default)]
pub(crate) struct Refusal(Arc<AtomicBool>);

impl Refusal {
    pub fn refuse(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_refused(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// The pass a fading pipeline draws in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Lane {
    /// Scenes without HDR.
    Legacy {
        samples: u32,
    },
    Surface {
        samples: u32,
        variant: LocalVariant,
    },
}

impl Lane {
    pub fn samples(self) -> u32 {
        match self {
            Self::Legacy { samples } | Self::Surface { samples, .. } => samples,
        }
    }

    /// The material function a group draws with here. Without HDR there is
    /// none.
    fn source(self, group: &crate::DrawGroup) -> &str {
        match self {
            Self::Legacy { .. } => "",
            Self::Surface { .. } => group.binding.surface.as_deref().unwrap_or_default(),
        }
    }
}

/// How many shaders the store keeps. Past that, levels with a material
/// function not among them change at once while the others are in use.
const MAX_BANKS: usize = 64;

struct Bank {
    /// Filled by the first worker; `None` for a shader that failed.
    pipelines: Arc<OnceLock<Option<ScenePipelines>>>,
    asked: Vec<WarmKey>,
    /// The frame that last asked for it.
    used: u64,
}

/// The pipelines that fade, by pass and material function, "" for a material
/// without one.
#[derive(Default)]
pub(crate) struct FadeBanks {
    banks: BTreeMap<Lane, BTreeMap<String, Bank>>,
    pub workers: GpuWorkers,
    /// The pass this frame's fading groups draw in, or none when they draw
    /// the level arrived at alone.
    pub lane: Option<Lane>,
    frame: u64,
}

impl FadeBanks {
    /// Whether a pipeline is ready to draw. The first call for it starts a
    /// worker that makes it.
    pub fn ready(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        lane: Lane,
        source: &str,
        key: WarmKey,
    ) -> bool {
        let banks = self.banks.entry(lane).or_default();
        if !banks.contains_key(source) {
            if banks.len() >= MAX_BANKS {
                let frame = self.frame;
                banks.retain(|_, bank| bank.used + 1 >= frame);
                if banks.len() >= MAX_BANKS {
                    return false;
                }
            }
            banks.insert(
                source.to_owned(),
                Bank {
                    pipelines: Arc::default(),
                    asked: Vec::new(),
                    used: 0,
                },
            );
        }
        let bank = banks.get_mut(source).expect("just inserted");
        bank.used = self.frame;
        if !bank.asked.contains(&key) {
            bank.asked.push(key);
            let pipelines = Arc::clone(&bank.pipelines);
            let (device, layout, source) = (device.clone(), layout.clone(), source.to_owned());
            // Without a thread to spare these levels keep changing at once.
            if let Ok(worker) = std::thread::Builder::new()
                .name("rot-lod-fade".into())
                .spawn(move || {
                    let bank = pipelines.get_or_init(|| compile(&device, &layout, lane, &source));
                    if let Some(bank) = bank {
                        bank.warm(key);
                    }
                })
            {
                self.workers.track(worker);
            }
        }
        matches!(bank.pipelines.get(), Some(Some(pipelines)) if pipelines.is_warm(key))
    }

    /// Wait for every pipeline asked for.
    #[cfg(test)]
    pub fn finish(&self) {
        for bank in self.banks.values().flat_map(BTreeMap::values) {
            while !bank
                .asked
                .iter()
                .all(|&key| matches!(bank.pipelines.get(), Some(Some(bank)) if bank.is_warm(key)))
            {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
    }

    /// The pipelines a group draws with this frame, when it fades.
    pub fn for_group(&self, group: &crate::DrawGroup) -> Option<&ScenePipelines> {
        let lane = self.lane.filter(|_| group.fade.is_shared())?;
        self.banks
            .get(&lane)?
            .get(lane.source(group))?
            .pipelines
            .get()?
            .as_ref()
    }
}

fn compile(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    lane: Lane,
    source: &str,
) -> Option<ScenePipelines> {
    let (shader, format) = match lane {
        Lane::Legacy { .. } => (legacy_fade(), COLOR),
        Lane::Surface { variant, .. } => {
            let surface = crate::surface_shader_variant(variant);
            let shader = if source.is_empty() {
                surface.to_owned()
            } else {
                // The material's own pipelines have said what is wrong.
                crate::material_shader::composed_with_surface(source, surface).ok()?
            };
            (surface_fade(shader), HDR_COLOR)
        }
    };
    Some(scene_pipeline_lazy(
        device,
        layout,
        &shader,
        lane.samples(),
        format,
        false,
        false,
    ))
}

/// Finds this frame's pass for fading rows, starting the pipelines its
/// levels may need. Fades that cannot draw are refused.
pub(crate) fn prepare(
    device: &wgpu::Device,
    r: &mut crate::SharedResources,
    groups: &[crate::DrawGroup],
    lane: Option<Lane>,
) {
    r.lod_fades.lane = lane;
    r.lod_fades.frame += 1;
    let mut ready = lane.is_some();
    for group in groups {
        if matches!(group.fade, GroupFade::None) {
            continue;
        }
        let Some(lane) = lane else { break };
        let mesh = r.builtins.group_mesh(group, &r.meshes);
        let own = [Some(MeshLayout::of_gpu(mesh))];
        let layouts = match &group.fade {
            GroupFade::Ready(ready) => &ready.layouts[..],
            _ => &own,
        };
        let cube = MeshLayout::of_gpu(&r.builtins.cube);
        let pipeline_layout = &r.pipeline_layouts[usize::from(lane.samples() > 1)];
        for layout in layouts {
            let key = ScenePipelines::warm_key_for(
                layout.unwrap_or(cube),
                group.double_sided,
                group.alpha_mode,
            );
            ready &= r
                .lod_fades
                .ready(device, pipeline_layout, lane, lane.source(group), key)
                || !group.fade.is_shared();
        }
    }
    if !ready {
        r.lod_fades.lane = None;
        for refusal in groups.iter().filter_map(|group| group.fade.refusal()) {
            refusal.refuse();
        }
    }
}

#[cfg(test)]
mod tests;

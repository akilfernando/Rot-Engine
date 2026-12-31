//! GPU time for each render pass of one view's frame.
//!
//! A [`PassTimer`] hands out timestamp writes keyed by [`GpuPass`]. The
//! passes of one group (shadow cascades and the local shadow atlas, bloom's
//! steps, depth of field's three passes, ambient occlusion and its blur, and
//! a scene split around its blended draws) are timed from the first pass's
//! start to the last one's end. [`pass_times`] turns resolved ticks into
//! durations. Each view keeps a small ring of query sets and readback
//! buffers, so a frame is skipped only while every slot is still in flight.

use crate::frame_debugger::Pass;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

/// A timed pass or group of passes, in the order a frame encodes them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuPass {
    Particles,
    Shadows,
    Cluster,
    Lights2d,
    Scene,
    Reflections,
    Selection,
    Velocity,
    Underwater,
    LightShafts,
    TemporalAa,
    Occlusion,
    DepthOfField,
    MotionBlur,
    Exposure,
    Flares,
    Bloom,
}

impl GpuPass {
    pub const ALL: [Self; 17] = [
        Self::Particles,
        Self::Shadows,
        Self::Cluster,
        Self::Lights2d,
        Self::Scene,
        Self::Reflections,
        Self::Selection,
        Self::Velocity,
        Self::Underwater,
        Self::LightShafts,
        Self::TemporalAa,
        Self::Occlusion,
        Self::DepthOfField,
        Self::MotionBlur,
        Self::Exposure,
        Self::Flares,
        Self::Bloom,
    ];

    /// The name the Profiler shows, matching the Frame Debugger's.
    pub fn label(self) -> &'static str {
        match self {
            Self::Particles => "Particles",
            Self::Shadows => "Shadows",
            Self::Cluster => "Light Clusters",
            Self::Lights2d => "2D Lights",
            Self::Scene => "Scene Color",
            Self::Reflections => "Screen Reflections",
            Self::Selection => "Selection Mask",
            Self::Velocity => "Velocity",
            Self::Underwater => "Underwater",
            Self::LightShafts => "Light Shafts",
            Self::TemporalAa => "Temporal AA",
            Self::Occlusion => "Ambient Occlusion",
            Self::DepthOfField => "Depth of Field",
            Self::MotionBlur => "Motion Blur",
            Self::Exposure => "Auto Exposure",
            Self::Flares => "Lens Flares",
            Self::Bloom => "Bloom",
        }
    }

    /// A stable name for saved captures and AI apps.
    pub fn key(self) -> &'static str {
        match self {
            Self::Particles => "particles",
            Self::Shadows => "shadows",
            Self::Cluster => "light_clusters",
            Self::Lights2d => "lights_2d",
            Self::Scene => "scene_color",
            Self::Reflections => "screen_reflections",
            Self::Selection => "selection_mask",
            Self::Velocity => "velocity",
            Self::Underwater => "underwater",
            Self::LightShafts => "light_shafts",
            Self::TemporalAa => "temporal_aa",
            Self::Occlusion => "ambient_occlusion",
            Self::DepthOfField => "depth_of_field",
            Self::MotionBlur => "motion_blur",
            Self::Exposure => "auto_exposure",
            Self::Flares => "lens_flares",
            Self::Bloom => "bloom",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|pass| pass.key() == key)
    }

    /// The timed group a Frame Debugger pass belongs to. Environment and
    /// BRDF bakes and the composite, which egui draws, are not timed.
    pub fn of(pass: Pass) -> Option<Self> {
        Some(match pass {
            Pass::Brdf | Pass::Environment { .. } | Pass::Composite => return None,
            Pass::Shadow | Pass::ShadowCascade(_) | Pass::LocalShadows => Self::Shadows,
            Pass::Cluster => Self::Cluster,
            Pass::Lights2d => Self::Lights2d,
            Pass::Color => Self::Scene,
            Pass::Reflections => Self::Reflections,
            Pass::Selection => Self::Selection,
            Pass::Velocity => Self::Velocity,
            Pass::Underwater => Self::Underwater,
            Pass::LightShafts => Self::LightShafts,
            Pass::TemporalAa => Self::TemporalAa,
            Pass::Occlusion | Pass::OcclusionBlur => Self::Occlusion,
            Pass::DofPrefilter | Pass::DofBlur | Pass::DofComposite => Self::DepthOfField,
            Pass::MotionBlur => Self::MotionBlur,
            Pass::Exposure => Self::Exposure,
            Pass::Flares => Self::Flares,
            Pass::BloomDown(_) | Pass::BloomUp(_) => Self::Bloom,
        })
    }
}

/// More groups than a frame has; a group seen twice apart takes a second row,
/// as the scene does around its mirrors.
pub const MAX_PASSES: usize = 19;
/// Queries in each slot's set: a group's first pass takes two, each later
/// pass of it one. A frame with every effect on uses 60.
const MAX_QUERIES: u32 = 64;
/// Readbacks a view may have in flight before a frame goes untimed.
const RING: usize = 3;

/// The time of each pass that ran in one frame, in the order it ran. A
/// pass that did not run is absent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassTimes {
    /// From the first timed pass's start to the last one's end.
    pub span_us: Option<f64>,
    len: u8,
    entries: [(GpuPass, f64); MAX_PASSES],
}

impl Default for PassTimes {
    fn default() -> Self {
        Self {
            span_us: None,
            len: 0,
            entries: [(GpuPass::Shadows, 0.0); MAX_PASSES],
        }
    }
}

impl PassTimes {
    pub fn iter(&self) -> impl Iterator<Item = (GpuPass, f64)> + '_ {
        self.entries[..usize::from(self.len)].iter().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The time of every group of `pass` together: Screen Reflections lie
    /// between two halves of the scene.
    pub fn get(&self, pass: GpuPass) -> Option<f64> {
        self.iter()
            .filter(|(seen, _)| *seen == pass)
            .map(|(_, us)| us)
            .reduce(|sum, us| sum + us)
    }

    /// Add a pass at the end; false when the list is full.
    pub fn push(&mut self, pass: GpuPass, us: f64) -> bool {
        let Some(slot) = self.entries.get_mut(usize::from(self.len)) else {
            return false;
        };
        *slot = (pass, us);
        self.len += 1;
        true
    }
}

/// Which queries each timed group wrote: its begin and its latest end.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PassLayout {
    len: u8,
    entries: [(GpuPass, u32, u32); MAX_PASSES],
    queries: u32,
}

/// The end index of a group whose later pass found no free query.
const INCOMPLETE: u32 = u32::MAX;

impl Default for PassLayout {
    fn default() -> Self {
        Self {
            len: 0,
            entries: [(GpuPass::Shadows, 0, 0); MAX_PASSES],
            queries: 0,
        }
    }
}

impl PassLayout {
    fn entries(&self) -> &[(GpuPass, u32, u32)] {
        &self.entries[..usize::from(self.len)]
    }

    /// The begin and end of each group of `pass`, in order.
    fn groups(&self, pass: GpuPass) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.entries()
            .iter()
            .filter(move |(seen, ..)| *seen == pass)
            .map(|&(_, begin, end)| (begin, end))
    }

    /// The begin and end indices for the next pass of `pass`, or None when
    /// the set is full. A pass that continues the last group writes its end only.
    fn next(&mut self, pass: GpuPass) -> Option<(Option<u32>, u32)> {
        let len = usize::from(self.len);
        if let Some(last) = self.entries[..len].last_mut().filter(|e| e.0 == pass) {
            if last.2 == INCOMPLETE {
                return None;
            }
            if self.queries == MAX_QUERIES {
                last.2 = INCOMPLETE;
                return None;
            }
            last.2 = self.queries;
            self.queries += 1;
            return Some((None, last.2));
        }
        if len == MAX_PASSES || self.queries + 2 > MAX_QUERIES {
            return None;
        }
        let begin = self.queries;
        self.entries[len] = (pass, begin, begin + 1);
        self.len += 1;
        self.queries += 2;
        Some((Some(begin), begin + 1))
    }
}

/// Hands out timestamp writes for one frame of one view. Off, it hands out none.
pub(crate) struct PassTimer<'a> {
    queries: Option<&'a wgpu::QuerySet>,
    layout: PassLayout,
}

impl<'a> PassTimer<'a> {
    pub fn off() -> Self {
        Self {
            queries: None,
            layout: PassLayout::default(),
        }
    }

    pub fn render(&mut self, pass: GpuPass) -> Option<wgpu::RenderPassTimestampWrites<'a>> {
        let query_set = self.queries?;
        let (begin, end) = self.layout.next(pass)?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: begin,
            end_of_pass_write_index: Some(end),
        })
    }

    pub fn compute(&mut self, pass: GpuPass) -> Option<wgpu::ComputePassTimestampWrites<'a>> {
        let query_set = self.queries?;
        let (begin, end) = self.layout.next(pass)?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: begin,
            end_of_pass_write_index: Some(end),
        })
    }
}

/// Every timed pass's duration from resolved ticks. A reversed pair gives
/// no value for its pass, and a pass that wrote nothing is absent.
pub(crate) fn pass_times(values: &[u64], layout: &PassLayout, period: f64) -> PassTimes {
    let mut times = PassTimes::default();
    if !period.is_finite() || period <= 0. {
        return times;
    }
    let us = |ticks: u64| ticks as f64 * period / 1000.;
    let mut span: Option<(u64, u64)> = None;
    for &(pass, begin, end) in layout.entries() {
        let (Some(&start), Some(&stop)) = (values.get(begin as usize), values.get(end as usize))
        else {
            continue;
        };
        if stop < start {
            continue;
        }
        times.push(pass, us(stop - start));
        span = Some(span.map_or((start, stop), |(first, last)| {
            (first.min(start), last.max(stop))
        }));
    }
    times.span_us = span.map(|(first, last)| us(last - first));
    times
}

/// GPU Scene: from the shadow passes' start through the end of the scene's
/// last pass, or the scene alone. Screen Reflections between the scene's
/// passes are inside. Returns the span, the scene's own time and the
/// shadows' time; none when a pass of either has no whole time.
pub(crate) fn scene_span(
    values: &[u64],
    layout: &PassLayout,
    period: f64,
) -> Option<(f64, f64, Option<f64>)> {
    if !period.is_finite() || period <= 0. {
        return None;
    }
    let us = |ticks: u64| ticks as f64 * period / 1000.;
    let at = |index: u32| values.get(index as usize).copied();
    let (mut scene, mut own) = (None, 0);
    for (begin, end) in layout.groups(GpuPass::Scene) {
        // An incomplete group's end is no query, and reads as none.
        let (begin, end) = (at(begin)?, at(end)?);
        let (first, last) = scene.unwrap_or((begin, begin));
        if begin < last || end < begin {
            return None;
        }
        own += end - begin;
        scene = Some((first, end));
    }
    let (begin, end) = scene?;
    let Some((shadow_begin, shadow_end)) = layout.groups(GpuPass::Shadows).next() else {
        return Some((us(end - begin), us(own), None));
    };
    let ticks = [at(shadow_begin)?, at(shadow_end)?, begin];
    if ticks.windows(2).any(|pair| pair[1] < pair[0]) {
        return None;
    }
    Some((us(end - ticks[0]), us(own), Some(us(ticks[1] - ticks[0]))))
}

struct Slot {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
    pending: Arc<AtomicBool>,
}

/// One view's ring of query sets and readback buffers.
pub(crate) struct Timestamps {
    slots: Vec<Slot>,
}

impl Timestamps {
    /// None on a device without timestamp queries.
    pub fn new(device: &wgpu::Device) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let bytes = u64::from(MAX_QUERIES) * 8;
        let slots = (0..RING)
            .map(|_| Slot {
                queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                    label: Some("GPU pass times"),
                    ty: wgpu::QueryType::Timestamp,
                    count: MAX_QUERIES,
                }),
                resolve: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("GPU pass time resolve"),
                    size: bytes,
                    usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                }),
                read: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("GPU pass time readback"),
                    size: bytes,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                pending: Arc::new(AtomicBool::new(false)),
            })
            .collect();
        Some(Self { slots })
    }

    /// A slot whose last readback has finished.
    pub fn free(&self) -> Option<usize> {
        self.slots
            .iter()
            .position(|slot| !slot.pending.load(Ordering::Acquire))
    }

    pub fn timer(&self, slot: usize) -> PassTimer<'_> {
        PassTimer {
            queries: Some(&self.slots[slot].queries),
            layout: PassLayout::default(),
        }
    }

    /// Resolve the queries `timer` handed out and read them back after
    /// submission. `read` receives the ticks, or None when mapping failed.
    /// False when no pass was timed, so nothing will be read.
    pub fn resolve(
        &self,
        slot: usize,
        timer: PassTimer<'_>,
        encoder: &mut wgpu::CommandEncoder,
        read: impl FnOnce(Option<(&[u64], &PassLayout)>) + Send + 'static,
    ) -> bool {
        let layout = timer.layout;
        let slot = &self.slots[slot];
        if layout.queries == 0 {
            return false;
        }
        slot.pending.store(true, Ordering::Release);
        encoder.resolve_query_set(&slot.queries, 0..layout.queries, &slot.resolve, 0);
        let bytes = u64::from(layout.queries) * 8;
        encoder.copy_buffer_to_buffer(&slot.resolve, 0, &slot.read, 0, bytes);
        let buffer = slot.read.clone();
        let pending = slot.pending.clone();
        encoder.map_buffer_on_submit(&slot.read, wgpu::MapMode::Read, ..bytes, move |result| {
            if result.is_ok() {
                let view = buffer
                    .slice(..bytes)
                    .get_mapped_range()
                    .expect("completed timestamp mapping");
                read(Some((bytemuck::cast_slice(&view), &layout)));
                drop(view);
                buffer.unmap();
            } else {
                eprintln!("Rot Engine GPU timestamp readback failed: {result:?}");
                read(None);
            }
            pending.store(false, Ordering::Release);
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A layout as a frame would hand it out, and ticks for it.
    fn layout(passes: &[GpuPass]) -> PassLayout {
        let mut layout = PassLayout::default();
        for pass in passes {
            layout.next(*pass).expect("room");
        }
        layout
    }

    #[test]
    fn pass_times_turn_ticks_into_times_that_nest_inside_the_span() {
        use GpuPass::*;
        // Three shadow cascades, the cluster dispatch, a split scene, SSAO
        // and its blur, then bloom's nine steps.
        let mut sequence = vec![Shadows, Shadows, Shadows, Cluster, Scene, Scene];
        sequence.extend([Occlusion, Occlusion]);
        sequence.extend([Bloom; 9]);
        let layout = layout(&sequence);
        assert_eq!(layout.len, 5, "consecutive passes of a group share a row");
        // Two queries for each group's first pass, one for each later pass.
        assert_eq!(layout.queries, 5 * 2 + 2 + 1 + 1 + 8);
        // Each query in order, 10 ticks apart, so every pass ends before
        // the next begins.
        let ticks: Vec<u64> = (0..u64::from(layout.queries))
            .map(|i| 100 + 10 * i)
            .collect();
        let times = pass_times(&ticks, &layout, 1000.0);
        let order: Vec<_> = times.iter().map(|(pass, _)| pass).collect();
        assert_eq!(order, [Shadows, Cluster, Scene, Occlusion, Bloom]);
        // A group runs from its begin (query b) to its last end.
        assert_eq!(times.get(Shadows), Some(30.0), "queries 0 to 3");
        assert_eq!(times.get(Cluster), Some(10.0));
        assert_eq!(times.get(Scene), Some(20.0));
        assert_eq!(times.get(Occlusion), Some(20.0));
        assert_eq!(times.get(Bloom), Some(90.0));
        let span = times.span_us.unwrap();
        assert_eq!(span, (u64::from(layout.queries) - 1) as f64 * 10.0);
        let sum: f64 = times.iter().map(|(_, us)| us).sum();
        assert!(sum <= span, "passes nest inside the span: {sum} > {span}");
        assert!(times.iter().all(|(_, us)| us <= span));
        // Passes not run are absent, not zero.
        for pass in [
            Selection,
            Velocity,
            TemporalAa,
            DepthOfField,
            MotionBlur,
            Exposure,
        ] {
            assert_eq!(times.get(pass), None, "{pass:?}");
        }
        // The period converts ticks: 2 ns per tick doubles every time.
        let slow = pass_times(&ticks, &layout, 2000.0);
        assert_eq!(slow.get(Bloom), Some(180.0));
    }

    #[test]
    fn a_reversed_pair_gives_no_time_and_the_rest_still_read() {
        use GpuPass::*;
        let layout = layout(&[Shadows, Scene, Bloom]);
        // Scene's end before its begin.
        let ticks = [10, 20, 40, 30, 50, 60];
        let times = pass_times(&ticks, &layout, 1000.0);
        assert_eq!(times.get(Scene), None);
        assert_eq!(times.get(Shadows), Some(10.0));
        assert_eq!(times.get(Bloom), Some(10.0));
        assert_eq!(times.span_us, Some(50.0));
        assert_eq!(scene_span(&ticks, &layout, 1000.0), None);
        // Missing values (a short readback) and a bad period give nothing.
        assert!(pass_times(&ticks[..2], &layout, 1000.0)
            .get(Scene)
            .is_none());
        for period in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(pass_times(&ticks, &layout, period).is_empty());
            assert_eq!(scene_span(&ticks, &layout, period), None);
        }
    }

    /// The cases GPU Scene was checked with before pass times, on the same
    /// shadow and scene queries.
    #[test]
    fn gpu_scene_keeps_its_span_from_shadows_through_the_scene() {
        use GpuPass::*;
        let shadowed = layout(&[Shadows, Scene]);
        let scene_only = layout(&[Scene]);
        assert_eq!(
            scene_span(&[10, 30, 40, 70], &shadowed, 1000.),
            Some((60., 30., Some(20.)))
        );
        assert_eq!(
            scene_span(&[40, 70], &scene_only, 1000.),
            Some((30., 30., None))
        );
        for values in [
            &[10, 9, 40, 70][..],
            &[10, 30, 29, 70],
            &[10, 30, 40, 39],
            &[10, 30, 40],
        ] {
            assert_eq!(scene_span(values, &shadowed, 1000.), None, "{values:?}");
        }
        assert_eq!(scene_span(&[40, 39], &scene_only, 1000.), None);
        assert_eq!(scene_span(&[], &scene_only, 1000.), None);
        for period in [0., -1., f64::NAN, f64::INFINITY] {
            assert_eq!(scene_span(&[10, 20], &scene_only, period), None);
        }
        // The cluster dispatch between them stays inside the span.
        let clustered = layout(&[Shadows, Cluster, Scene]);
        assert_eq!(
            scene_span(&[10, 30, 32, 35, 40, 70], &clustered, 1000.),
            Some((60., 30., Some(20.)))
        );
        // Screen Reflections split the scene: what is drawn after them is a
        // part of it too, and they lie inside the span.
        let split = layout(&[Shadows, Scene, Reflections, Scene, Bloom]);
        let ticks = [10, 30, 40, 70, 75, 80, 90, 100, 200, 300];
        assert_eq!(
            scene_span(&ticks, &split, 1000.),
            Some((90., 40., Some(20.)))
        );
        assert_eq!(
            scene_span(&ticks[2..], &layout(&[Scene, Reflections, Scene]), 1000.),
            Some((60., 40., None))
        );
        assert_eq!(pass_times(&ticks, &split, 1000.0).get(Scene), Some(40.0));
        // An end short of its begin leaves no span to trust.
        for bad in [[40, 70, 75, 80, 90, 89], [40, 70, 75, 80, 60, 100]] {
            let split = layout(&[Scene, Reflections, Scene]);
            assert_eq!(scene_span(&bad, &split, 1000.), None);
        }
        // No scene pass, no GPU Scene.
        assert_eq!(scene_span(&[1, 2], &layout(&[Bloom]), 1000.), None);
    }

    #[test]
    fn a_full_query_set_drops_a_group_rather_than_cut_it_short() {
        let mut layout = PassLayout::default();
        // Fill the set with single-pass groups of alternating kinds.
        let kinds = [GpuPass::Cluster, GpuPass::Exposure];
        let mut handed = 0;
        while layout.next(kinds[handed % 2]).is_some() {
            handed += 1;
        }
        assert_eq!(handed, MAX_PASSES, "rows run out first");
        // A group that cannot record its later pass is dropped.
        let mut layout = PassLayout::default();
        assert!(layout.next(GpuPass::Bloom).is_some());
        layout.queries = MAX_QUERIES;
        assert!(layout.next(GpuPass::Bloom).is_none());
        assert!(layout.next(GpuPass::Bloom).is_none());
        let ticks = vec![1; MAX_QUERIES as usize];
        assert!(pass_times(&ticks, &layout, 1.0)
            .get(GpuPass::Bloom)
            .is_none());
    }

    #[test]
    fn every_debugger_pass_maps_to_its_timed_group() {
        assert_eq!(GpuPass::of(Pass::ShadowCascade(2)), Some(GpuPass::Shadows));
        assert_eq!(GpuPass::of(Pass::LocalShadows), Some(GpuPass::Shadows));
        assert_eq!(GpuPass::of(Pass::BloomUp(0)), Some(GpuPass::Bloom));
        assert_eq!(GpuPass::of(Pass::DofBlur), Some(GpuPass::DepthOfField));
        assert_eq!(GpuPass::of(Pass::OcclusionBlur), Some(GpuPass::Occlusion));
        assert_eq!(GpuPass::of(Pass::Composite), None);
        assert_eq!(GpuPass::of(Pass::Environment { mip: 0, face: 0 }), None);
        for pass in GpuPass::ALL {
            assert_eq!(GpuPass::from_key(pass.key()), Some(pass));
        }
    }
}

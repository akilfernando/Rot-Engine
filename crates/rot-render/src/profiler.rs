//! Observations captured by a single Scene/Game paint callback, and the
//! frame recorder that collects them.

mod cpu;
pub mod memory;
mod passes;
mod recorder;
pub use cpu::{gpu_passes_ui, systems_ui, CpuFrame, MarkerRow, ScriptRow, Span, Tick, SCRIPTS};
pub(crate) use passes::{pass_times, scene_span, PassTimer, Timestamps};
pub use passes::{GpuPass, PassTimes, MAX_PASSES};
pub use recorder::{
    asset_breakdown, resident_bytes, Frame, Pending, Recorder, Resident, Track, BUILD_TRACKS,
    CAPACITY, EDITOR_TRACKS,
};

use crate::Metrics;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Gpu {
    #[default]
    NoScene,
    Unsupported,
    Pending,
    Busy,
    Failed,
    /// A frame the Frame Debugger captured; its replays share the frame's
    /// commands, so it is not timed.
    Captured,
    MeasuredUs(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub prepare_us: Option<f64>,
    /// GPU bytes of live and retiring imported meshes and textures.
    pub asset_bytes: Option<u64>,
    /// The parts of `asset_bytes`, plus admitted mesh source bytes.
    pub assets: Option<AssetBytes>,
    pub gpu: Gpu,
    /// Each pass's GPU time, filled in with `gpu` when the frame was timed.
    pub passes: PassTimes,
}

/// Tracked asset memory of one prepared frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AssetBytes {
    /// Admitted source payload of the live meshes (not GPU memory).
    pub mesh_source: u64,
    pub mesh_live: u64,
    pub mesh_retired: u64,
    pub texture_live: u64,
    pub texture_retired: u64,
}

impl AssetBytes {
    fn from_metrics(metrics: &Metrics) -> Self {
        Self {
            mesh_source: metrics.asset_source_mesh_bytes,
            mesh_live: metrics.asset_live_mesh_bytes,
            mesh_retired: metrics.asset_retired_mesh_bytes,
            texture_live: metrics.asset_live_texture_bytes,
            texture_retired: metrics.asset_retired_texture_bytes,
        }
    }

    /// GPU bytes only; mesh source bytes describe the same live meshes.
    pub fn gpu_total(&self) -> u64 {
        self.mesh_live + self.mesh_retired + self.texture_live + self.texture_retired
    }
}

#[derive(Clone, Debug, Default)]
pub struct Receipt(Arc<Mutex<Sample>>);

impl Receipt {
    pub fn sample(&self) -> Sample {
        *self.0.lock().expect("profiler receipt")
    }

    pub(crate) fn prepared(
        &self,
        prepare_us: f64,
        metrics: &Metrics,
        timing: bool,
        captured: bool,
    ) {
        let mut sample = self.0.lock().expect("profiler receipt");
        sample.prepare_us = Some(prepare_us);
        let assets = AssetBytes::from_metrics(metrics);
        sample.asset_bytes = Some(assets.gpu_total());
        sample.assets = Some(assets);
        // A map may already have completed while paint was still preparing.
        if sample.gpu == Gpu::NoScene {
            sample.gpu = if timing {
                Gpu::Pending
            } else if captured {
                Gpu::Captured
            } else if metrics.timestamp_enabled {
                Gpu::Busy
            } else {
                Gpu::Unsupported
            };
        }
    }

    pub(crate) fn complete(&self, total_us: Option<f64>, passes: PassTimes) {
        let mut sample = self.0.lock().expect("profiler receipt");
        sample.gpu = total_us.map_or(Gpu::Failed, Gpu::MeasuredUs);
        sample.passes = passes;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_receipts_keep_deferred_results_with_their_frame() {
        let timing = Metrics {
            timestamp_enabled: true,
            asset_source_mesh_bytes: 5,
            asset_live_mesh_bytes: 1,
            asset_retired_mesh_bytes: 2,
            asset_live_texture_bytes: 3,
            asset_retired_texture_bytes: 4,
            ..Default::default()
        };
        let first = Receipt::default();
        first.prepared(123.0, &timing, true, false);
        let next = Receipt::default();
        next.prepared(456.0, &timing, false, false);
        let unsupported = Receipt::default();
        unsupported.prepared(789.0, &Metrics::default(), false, false);
        let captured = Receipt::default();
        captured.prepared(1.0, &timing, false, true);
        assert_eq!(first.sample().gpu, Gpu::Pending);
        let mut passes = PassTimes::default();
        passes.push(GpuPass::Scene, 700.0);
        first.complete(Some(725.0), passes);
        assert_eq!(first.sample().gpu, Gpu::MeasuredUs(725.0));
        assert_eq!(first.sample().passes.get(GpuPass::Scene), Some(700.0));
        assert_eq!(captured.sample().gpu, Gpu::Captured);
        assert_eq!(first.sample().asset_bytes, Some(10));
        assert_eq!(
            first.sample().assets,
            Some(AssetBytes {
                mesh_source: 5,
                mesh_live: 1,
                mesh_retired: 2,
                texture_live: 3,
                texture_retired: 4,
            }),
            "source bytes are reported beside, never added to, GPU bytes"
        );
        assert_eq!(first.sample().prepare_us, Some(123.0));
        assert_eq!(next.sample().gpu, Gpu::Busy);
        assert_eq!(unsupported.sample().gpu, Gpu::Unsupported);
        assert_eq!(Receipt::default().sample().gpu, Gpu::NoScene);
    }
}

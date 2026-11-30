//! Observations captured by a single Scene/Game paint callback.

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
    MeasuredUs(f64),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub prepare_us: Option<f64>,
    pub asset_bytes: Option<u64>,
    pub gpu: Gpu,
}

#[derive(Clone, Debug, Default)]
pub struct Receipt(Arc<Mutex<Sample>>);

impl Receipt {
    pub fn sample(&self) -> Sample {
        *self.0.lock().expect("profiler receipt")
    }

    pub(crate) fn prepared(&self, prepare_us: f64, metrics: &Metrics, timing: bool) {
        let mut sample = self.0.lock().expect("profiler receipt");
        sample.prepare_us = Some(prepare_us);
        sample.asset_bytes = Some(
            metrics.asset_live_mesh_bytes
                + metrics.asset_retired_mesh_bytes
                + metrics.asset_live_texture_bytes
                + metrics.asset_retired_texture_bytes,
        );
        // A map may already have completed while paint was still preparing.
        if sample.gpu == Gpu::NoScene {
            sample.gpu = if timing {
                Gpu::Pending
            } else if metrics.timestamp_enabled {
                Gpu::Busy
            } else {
                Gpu::Unsupported
            };
        }
    }

    pub(crate) fn complete(&self, total_us: Option<f64>) {
        self.0.lock().expect("profiler receipt").gpu =
            total_us.map_or(Gpu::Failed, Gpu::MeasuredUs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_receipts_keep_deferred_results_with_their_frame() {
        let timing = Metrics {
            timestamp_enabled: true,
            asset_live_mesh_bytes: 1,
            asset_retired_mesh_bytes: 2,
            asset_live_texture_bytes: 3,
            asset_retired_texture_bytes: 4,
            ..Default::default()
        };
        let first = Receipt::default();
        first.prepared(123.0, &timing, true);
        let next = Receipt::default();
        next.prepared(456.0, &timing, false);
        let unsupported = Receipt::default();
        unsupported.prepared(789.0, &Metrics::default(), false);
        assert_eq!(first.sample().gpu, Gpu::Pending);
        first.complete(Some(725.0));
        assert_eq!(first.sample().gpu, Gpu::MeasuredUs(725.0));
        assert_eq!(first.sample().asset_bytes, Some(10));
        assert_eq!(first.sample().prepare_us, Some(123.0));
        assert_eq!(next.sample().gpu, Gpu::Busy);
        assert_eq!(unsupported.sample().gpu, Gpu::Unsupported);
        assert_eq!(Receipt::default().sample().gpu, Gpu::NoScene);
    }
}

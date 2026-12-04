//! Render scale: the 3D scene's target as a fraction of the output size.
//!
//! The scene, its depth and its post-processing render into the smaller
//! target, and the existing composite draw scales it up to the view with
//! the target's bilinear sampler. No pass or target is added at any scale.
use rot_scene::quality::RenderScale;

/// The scene target for an output of `size` physical pixels. Each edge is
/// rounded to the nearest pixel, halves away from zero, and is never below
/// one. At full scale the size is returned unchanged.
pub(super) fn scaled_target_size(size: [u32; 2], scale: RenderScale) -> [u32; 2] {
    if scale.is_full() {
        return size;
    }
    let scale = f64::from(scale.get());
    size.map(|edge| ((f64::from(edge) * scale).round() as u32).clamp(1, edge.max(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scale(value: f64) -> RenderScale {
        RenderScale::new(value).unwrap()
    }

    #[test]
    fn target_sizes_round_once_and_never_reach_zero() {
        // Full scale returns every size exactly, odd and tiny included.
        for size in [[1, 1], [1, 2], [3, 1], [193, 97], [1100, 760], [3841, 2161]] {
            assert_eq!(scaled_target_size(size, RenderScale::FULL), size);
        }
        assert_eq!(scaled_target_size([1100, 760], scale(0.5)), [550, 380]);
        assert_eq!(scaled_target_size([1920, 1080], scale(0.75)), [1440, 810]);
        // Odd edges round halves up: 193 * 0.5 = 96.5, 97 * 0.5 = 48.5.
        assert_eq!(scaled_target_size([193, 97], scale(0.5)), [97, 49]);
        assert_eq!(scaled_target_size([1001, 3], scale(0.5)), [501, 2]);
        assert_eq!(scaled_target_size([7, 5], scale(0.75)), [5, 4]);
        // A one-pixel edge stays one pixel; nothing becomes zero.
        assert_eq!(scaled_target_size([1, 1], scale(0.5)), [1, 1]);
        assert_eq!(scaled_target_size([2, 1], scale(0.5)), [1, 1]);
        assert_eq!(scaled_target_size([1, 3], scale(0.5)), [1, 2]);
        // A scale just under one never makes a target larger than the view.
        assert_eq!(scaled_target_size([3, 3], scale(0.999)), [3, 3]);
        assert_eq!(scaled_target_size([2000, 1], scale(0.999)), [1998, 1]);
    }
}

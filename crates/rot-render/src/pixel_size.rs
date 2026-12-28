//! A project's Pixel Size: the game is drawn at exactly that many pixels and
//! shown at the largest whole-number multiple that fits the view, centred,
//! with bars round it.
//!
//! Everything is measured in the view's physical pixels, so a display scale
//! such as 125% or 200% changes only how many physical pixels the view has.

use eframe::egui;

/// Where a Pixel Size picture lies inside a view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelSizeLayout {
    /// The picture's rectangle in points. Its corners are on physical pixels.
    pub rect: egui::Rect,
    /// Physical pixels per drawn pixel on each axis, or `None` when the view
    /// is smaller than the size and the picture is scaled down to fit.
    pub scale: Option<u32>,
}

/// The picture's place in physical pixels from the view's top left:
/// `[x, y, width, height]`, and the whole-number scale when there is one.
/// A view smaller than `size` on either axis shows the whole picture scaled
/// down at its own ratio, as a fixed resolution does, so nothing the game
/// draws is cut off. An odd spare pixel falls on the right or bottom edge.
pub fn pixel_size_pixels(view: [u32; 2], size: [u32; 2]) -> Option<([u32; 4], Option<u32>)> {
    if view.contains(&0) || size.contains(&0) {
        return None;
    }
    let scale = (view[0] / size[0]).min(view[1] / size[1]);
    if scale == 0 {
        let aspect = size[0] as f32 / size[1] as f32;
        return Some((super::camera_content_pixels(view, Some(aspect)), None));
    }
    let [width, height] = size.map(|edge| edge * scale);
    Some((
        [(view[0] - width) / 2, (view[1] - height) / 2, width, height],
        Some(scale),
    ))
}

/// [`pixel_size_pixels`] for a view `rect` in points at `dpi` physical
/// pixels per point.
pub fn pixel_size_layout(rect: egui::Rect, dpi: f32, size: [u32; 2]) -> Option<PixelSizeLayout> {
    let min = (rect.min.to_vec2() * dpi).round();
    let extent = (rect.max.to_vec2() * dpi).round() - min;
    if !(extent.x >= 1.0 && extent.y >= 1.0) {
        return None;
    }
    let ([x, y, width, height], scale) =
        pixel_size_pixels([extent.x as u32, extent.y as u32], size)?;
    let corner = |x: u32, y: u32| ((min + egui::vec2(x as f32, y as f32)) / dpi).to_pos2();
    Some(PixelSizeLayout {
        rect: egui::Rect::from_min_max(corner(x, y), corner(x + width, y + height)),
        scale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_whole_step_fits_and_the_bars_split_evenly() {
        let size = [320, 180];
        // 1280 x 720 is four times exactly: no bars.
        assert_eq!(
            pixel_size_pixels([1280, 720], size),
            Some(([0, 0, 1280, 720], Some(4)))
        );
        assert_eq!(
            pixel_size_pixels([1920, 1080], size),
            Some(([0, 0, 1920, 1080], Some(6)))
        );
        // 1000 x 700 holds three times, 960 x 540, with 20 and 80 pixel bars.
        assert_eq!(
            pixel_size_pixels([1000, 700], size),
            Some(([20, 80, 960, 540], Some(3)))
        );
        // An odd spare pixel goes to the right and bottom.
        assert_eq!(
            pixel_size_pixels([961, 541], size),
            Some(([0, 0, 960, 540], Some(3)))
        );
        assert_eq!(
            pixel_size_pixels([963, 543], size),
            Some(([1, 1, 960, 540], Some(3)))
        );
        // Exactly the size is one times; one pixel short scales down whole.
        assert_eq!(
            pixel_size_pixels([320, 180], size),
            Some(([0, 0, 320, 180], Some(1)))
        );
        assert_eq!(
            pixel_size_pixels([319, 400], size),
            Some(([0, 110, 319, 179], None))
        );
        assert_eq!(pixel_size_pixels([0, 400], size), None);
        assert_eq!(pixel_size_pixels([400, 400], [0, 180]), None);
    }

    #[test]
    fn a_scaled_display_counts_physical_pixels() {
        let size = [320, 180];
        // 800 x 450 points at 150% are 1200 x 675 physical pixels: three
        // times (960 x 540) with 120 and 67 pixel bars, at whole pixels.
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(800.0, 450.0));
        let layout = pixel_size_layout(rect, 1.5, size).unwrap();
        assert_eq!(layout.scale, Some(3));
        let min = layout.rect.min.to_vec2() * 1.5;
        let max = layout.rect.max.to_vec2() * 1.5;
        assert_eq!(min.round(), egui::vec2(15.0 + 120.0, 30.0 + 67.0));
        assert_eq!((max - min).round(), egui::vec2(960.0, 540.0));
        assert!((min - min.round()).length() < 1e-3, "{min:?}");
        // The same window in logical points at 100% holds only two times.
        assert_eq!(pixel_size_layout(rect, 1.0, size).unwrap().scale, Some(2));
        // At 125% a 1024 x 576 point window is 1280 x 720: four times.
        let wide = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1024.0, 576.0));
        let layout = pixel_size_layout(wide, 1.25, size).unwrap();
        assert_eq!(layout.scale, Some(4));
        assert_eq!(layout.rect, wide);
    }
}

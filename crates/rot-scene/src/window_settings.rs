//! The game window as a script sees it: its mode, size and vertical sync,
//! and the sizes worth offering in an options menu (`host.window`).
//!
//! Everything here is plain data and pure functions. The host that owns a
//! real window reports a [`WindowState`] each frame; a headless run, a Play
//! Check and a test keep [`WindowState::HEADLESS`].

/// How the game window fills the display. Exclusive fullscreen (a video
/// mode change) is not offered: winit ignores it on Wayland and egui's
/// fullscreen command only asks for borderless.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WindowMode {
    /// A normal window with the size the game chose.
    #[default]
    Windowed,
    /// A window without decorations that covers the whole display.
    Borderless,
}

impl WindowMode {
    pub const ALL: [Self; 2] = [Self::Windowed, Self::Borderless];

    /// The name scripts read and pass.
    pub fn name(self) -> &'static str {
        match self {
            Self::Windowed => "Windowed",
            Self::Borderless => "Borderless",
        }
    }

    /// A mode by name, in any case.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name().eq_ignore_ascii_case(name))
    }
}

/// The window as the host last reported it, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowState {
    pub mode: WindowMode,
    pub width: u32,
    pub height: u32,
    pub display_width: u32,
    pub display_height: u32,
    /// The display's refresh rate in hertz, when the platform reports it.
    pub refresh_rate: Option<f64>,
    pub vsync: bool,
}

impl WindowState {
    /// What a run without a window reports: a headless run, a Play Check,
    /// a replay and a test. It never changes, so window calls cannot make
    /// two such runs differ.
    pub const HEADLESS: Self = Self {
        mode: WindowMode::Windowed,
        width: 1280,
        height: 720,
        display_width: 1920,
        display_height: 1080,
        refresh_rate: None,
        vsync: true,
    };

    pub fn display(&self) -> [u32; 2] {
        [self.display_width, self.display_height]
    }
}

impl Default for WindowState {
    fn default() -> Self {
        Self::HEADLESS
    }
}

/// Common sizes an options menu offers, widest last. `resolutions` keeps
/// those that fit the display and adds the display's own.
pub const COMMON_RESOLUTIONS: [[u32; 2]; 16] = [
    [800, 600],
    [960, 540],
    [1024, 768],
    [1280, 720],
    [1280, 800],
    [1366, 768],
    [1440, 900],
    [1600, 900],
    [1680, 1050],
    [1920, 1080],
    [1920, 1200],
    [2560, 1080],
    [2560, 1440],
    [3440, 1440],
    [3840, 2160],
    [5120, 2880],
];

/// The sizes worth offering on a display: each common size no wider and no
/// taller than it, and the display's own, sorted by width then height,
/// without duplicates. The same display always gives the same list.
pub fn resolutions(display: [u32; 2]) -> Vec<[u32; 2]> {
    let mut sizes: Vec<[u32; 2]> = COMMON_RESOLUTIONS
        .into_iter()
        .filter(|size| size[0] <= display[0] && size[1] <= display[1])
        .collect();
    if display[0] > 0 && display[1] > 0 {
        sizes.push(display);
    }
    sizes.sort_unstable();
    sizes.dedup();
    sizes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_resolution_list_keeps_sizes_that_fit_and_adds_the_display() {
        assert_eq!(
            resolutions([1280, 720]),
            vec![[800, 600], [960, 540], [1280, 720]]
        );
        assert_eq!(
            resolutions([1920, 1080]),
            vec![
                [800, 600],
                [960, 540],
                [1024, 768],
                [1280, 720],
                [1280, 800],
                [1366, 768],
                [1440, 900],
                [1600, 900],
                [1680, 1050],
                [1920, 1080],
            ]
        );
        // A display with its own size between the common ones.
        assert_eq!(
            resolutions([1366, 1024]),
            vec![
                [800, 600],
                [960, 540],
                [1024, 768],
                [1280, 720],
                [1280, 800],
                [1366, 768],
                [1366, 1024],
            ]
        );
        assert_eq!(resolutions([3440, 1440]).last(), Some(&[3440, 1440]));
        assert!(!resolutions([3440, 1440]).contains(&[3840, 2160]));
        assert_eq!(resolutions([5120, 2880]).len(), COMMON_RESOLUTIONS.len());
        // Smaller than every common size: only the display.
        assert_eq!(resolutions([640, 480]), vec![[640, 480]]);
        // A portrait display keeps only sizes that fit both ways.
        assert_eq!(
            resolutions([1080, 1920]),
            vec![[800, 600], [960, 540], [1024, 768], [1080, 1920]]
        );
        assert!(resolutions([0, 0]).is_empty());
        // Deterministic: the same display gives the same list.
        assert_eq!(resolutions([2560, 1440]), resolutions([2560, 1440]));
    }

    #[test]
    fn modes_parse_in_any_case_and_exclusive_fullscreen_is_not_offered() {
        assert_eq!(WindowMode::parse("windowed"), Some(WindowMode::Windowed));
        assert_eq!(
            WindowMode::parse("BORDERLESS"),
            Some(WindowMode::Borderless)
        );
        assert_eq!(WindowMode::parse("Fullscreen"), None);
        assert_eq!(WindowMode::parse("Exclusive"), None);
    }
}

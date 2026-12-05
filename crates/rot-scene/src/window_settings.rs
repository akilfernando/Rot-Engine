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

/// The smallest window a script can ask for, as the player's own minimum.
pub const MIN_WINDOW_SIZE: [u32; 2] = [800, 540];
/// The largest width or height `host.window.set` accepts; larger is an error.
pub const MAX_SIZE_ARGUMENT: u32 = 16_384;

/// Keep a windowed size at least `MIN_WINDOW_SIZE` and no larger than the
/// display, axis by axis. A display smaller than the minimum wins.
pub fn clamp_size(size: [u32; 2], display: [u32; 2]) -> [u32; 2] {
    std::array::from_fn(|axis| {
        let size = size[axis].max(MIN_WINDOW_SIZE[axis]);
        if display[axis] > 0 {
            size.min(display[axis])
        } else {
            size
        }
    })
}

/// The fields one `host.window.set` call named. Fields it left out keep
/// their value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowChange {
    pub mode: Option<WindowMode>,
    /// The windowed size in pixels. Borderless always covers the display;
    /// a size given with it is kept for the next time the game is windowed.
    pub size: Option<[u32; 2]>,
    pub vsync: Option<bool>,
}

impl WindowChange {
    /// This change followed by `later`: later fields win.
    pub fn then(self, later: Self) -> Self {
        Self {
            mode: later.mode.or(self.mode),
            size: later.size.or(self.size),
            vsync: later.vsync.or(self.vsync),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What scripts asked for since the host last applied a request: an
/// optional return to the project's settings, then the named fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowRequest {
    pub reset: bool,
    pub change: WindowChange,
}

impl WindowRequest {
    /// Two requests in one frame become one: a later reset discards what
    /// came before it, later fields win.
    pub fn then(self, later: Self) -> Self {
        if later.reset {
            later
        } else {
            Self {
                reset: self.reset,
                change: self.change.then(later.change),
            }
        }
    }
}

/// The window a host aims for: its mode, the size it has when windowed,
/// and vertical sync.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowTarget {
    pub mode: WindowMode,
    pub windowed: [u32; 2],
    pub vsync: bool,
}

impl WindowTarget {
    pub fn with(self, change: WindowChange) -> Self {
        Self {
            mode: change.mode.unwrap_or(self.mode),
            windowed: change.size.unwrap_or(self.windowed),
            vsync: change.vsync.unwrap_or(self.vsync),
        }
    }

    /// Where a request leads from here: `project` is the starting window
    /// a reset returns to; the windowed size is clamped to the display.
    pub fn after(self, request: &WindowRequest, project: Self, display: [u32; 2]) -> Self {
        let base = if request.reset { project } else { self };
        let mut target = base.with(request.change);
        target.windowed = clamp_size(target.windowed, display);
        target
    }

    /// The window a game starts with on a display it can now measure. A
    /// windowed size larger than the display in either direction (a saved
    /// choice from a bigger display) falls back to the project's own size,
    /// clamped to the display. A size that fits is kept as it is.
    pub fn fit(self, project: Self, display: [u32; 2]) -> Self {
        let fits = (0..2).all(|axis| display[axis] == 0 || self.windowed[axis] <= display[axis]);
        if fits {
            return self;
        }
        Self {
            windowed: clamp_size(project.windowed, display),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_size_that_no_longer_fits_falls_back_to_the_project_size() {
        let project = WindowTarget {
            mode: WindowMode::Windowed,
            windowed: [1100, 760],
            vsync: true,
        };
        let saved = WindowTarget {
            mode: WindowMode::Windowed,
            windowed: [2560, 1440],
            vsync: false,
        };
        // Fits: kept.
        assert_eq!(saved.fit(project, [2560, 1440]), saved);
        // Too wide for 1920 x 1080: the project's size, mode and vsync kept.
        assert_eq!(
            saved.fit(project, [1920, 1080]),
            WindowTarget {
                windowed: [1100, 760],
                ..saved
            }
        );
        // The project's size does not fit either: clamped to the display.
        assert_eq!(saved.fit(project, [1024, 600]).windowed, [1024, 600]);
        // Borderless keeps its mode; only the windowed size it returns to
        // falls back.
        let borderless = WindowTarget {
            mode: WindowMode::Borderless,
            ..saved
        };
        assert_eq!(
            borderless.fit(project, [1280, 720]),
            WindowTarget {
                mode: WindowMode::Borderless,
                windowed: [1100, 720],
                vsync: false
            }
        );
        // An unknown display keeps the choice; fitting again changes nothing.
        assert_eq!(saved.fit(project, [0, 0]), saved);
        let once = saved.fit(project, [1280, 720]);
        assert_eq!(once.fit(project, [1280, 720]), once);
    }

    #[test]
    fn sizes_are_clamped_to_the_minimum_and_the_display() {
        assert_eq!(clamp_size([960, 540], [1280, 720]), [960, 540]);
        assert_eq!(clamp_size([1, 1], [1920, 1080]), [800, 540]);
        assert_eq!(clamp_size([16384, 16384], [1920, 1080]), [1920, 1080]);
        assert_eq!(clamp_size([2000, 600], [1920, 1080]), [1920, 600]);
        // A display smaller than the minimum wins.
        assert_eq!(clamp_size([1, 1], [640, 480]), [640, 480]);
        // An unknown display only applies the minimum.
        assert_eq!(clamp_size([5000, 100], [0, 0]), [5000, 540]);
    }

    #[test]
    fn requests_in_one_frame_merge_and_a_reset_starts_over() {
        let size = |w, h| WindowRequest {
            reset: false,
            change: WindowChange {
                size: Some([w, h]),
                ..Default::default()
            },
        };
        let vsync_off = WindowRequest {
            reset: false,
            change: WindowChange {
                vsync: Some(false),
                ..Default::default()
            },
        };
        let merged = size(960, 540).then(vsync_off).then(size(1280, 720));
        assert_eq!(merged.change.size, Some([1280, 720]));
        assert_eq!(merged.change.vsync, Some(false));
        let reset = WindowRequest {
            reset: true,
            ..Default::default()
        };
        assert_eq!(merged.then(reset), reset);
        assert!(reset.then(size(960, 540)).reset);

        let project = WindowTarget {
            mode: WindowMode::Windowed,
            windowed: [1100, 760],
            vsync: true,
        };
        let now = WindowTarget {
            mode: WindowMode::Borderless,
            windowed: [1600, 900],
            vsync: false,
        };
        let display = [1280, 720];
        assert_eq!(
            now.after(&merged, project, display),
            WindowTarget {
                mode: WindowMode::Borderless,
                windowed: [1280, 720],
                vsync: false
            }
        );
        assert_eq!(
            now.after(&reset.then(size(960, 540)), project, display),
            WindowTarget {
                mode: WindowMode::Windowed,
                windowed: [960, 540],
                vsync: true
            }
        );
    }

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

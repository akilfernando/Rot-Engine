//! `host.window` in a game host: the window reported to the game each
//! frame. The decisions are pure functions over egui's viewport report so
//! tests never need a real window.
use eframe::egui;
use rot_scene::window_settings::{WindowMode, WindowRequest, WindowState, WindowTarget};

/// What the host last told the game about its window.
#[derive(Default)]
pub(super) struct HostWindow {
    reported: Option<WindowState>,
    /// The window the game started with, until the display is known.
    start: Option<WindowTarget>,
}

impl HostWindow {
    pub(super) fn starting(start: Option<WindowTarget>) -> Self {
        Self {
            reported: None,
            start,
        }
    }

    /// The start window, once, on the first report that has a display of
    /// its own (a monitor size), not the window's size standing in for it.
    pub(super) fn take_start(&mut self, monitor_known: bool) -> Option<WindowTarget> {
        if monitor_known {
            self.start.take()
        } else {
            None
        }
    }

    /// The window to report when it differs from the last report.
    pub(super) fn changed(&mut self, state: Option<WindowState>) -> Option<WindowState> {
        let state = state?;
        (self.reported != Some(state)).then(|| {
            self.reported = Some(state);
            state
        })
    }

    /// The display the window was last reported on; `[0, 0]` before the
    /// first report, which only applies the minimum size.
    pub(super) fn display(&self) -> [u32; 2] {
        self.reported.map_or([0, 0], |state| state.display())
    }
}

/// The present mode a vertical sync choice asks for. Both are wgpu's
/// automatic modes: on uses FIFO relaxed, else FIFO; off uses immediate,
/// else mailbox, else FIFO. FIFO is the one mode every surface supports.
pub(super) fn present_mode(vsync: bool) -> wgpu::PresentMode {
    if vsync {
        wgpu::PresentMode::AutoVsync
    } else {
        wgpu::PresentMode::AutoNoVsync
    }
}

/// The window the project starts with: Project Settings → Player, with
/// vertical sync on.
pub(super) fn project_target(player: &crate::creation::PlayerWindow) -> WindowTarget {
    let size = player.effective_size();
    WindowTarget {
        mode: match player.effective_mode() {
            crate::creation::PlayerWindowMode::Windowed => WindowMode::Windowed,
            crate::creation::PlayerWindowMode::BorderlessFullscreen => WindowMode::Borderless,
        },
        windowed: [size.width, size.height],
        vsync: true,
    }
}

/// What F11 changed, as a choice to save: the mode only, so a saved size
/// and vertical sync are kept.
pub(super) fn chosen_change(fullscreen: bool) -> rot_scene::window_settings::WindowChange {
    rot_scene::window_settings::WindowChange {
        mode: Some(if fullscreen {
            WindowMode::Borderless
        } else {
            WindowMode::Windowed
        }),
        ..Default::default()
    }
}

/// The window a game starts with: the project's, with the saved choice
/// over it.
pub(super) fn start_target(
    player: &crate::creation::PlayerWindow,
    saved: Option<rot_scene::window_settings::WindowChange>,
) -> WindowTarget {
    project_target(player).with(saved.unwrap_or_default())
}

/// The project's player settings with the start window's mode and size,
/// the size kept within the player's accepted Initial Size range.
pub(super) fn start_player_window(
    player: &crate::creation::PlayerWindow,
    start: WindowTarget,
) -> crate::creation::PlayerWindow {
    use crate::creation::{PlayerWindowMode, PlayerWindowSize, MAX_WINDOW_SIZE, MIN_WINDOW_SIZE};
    crate::creation::PlayerWindow {
        mode: Some(match start.mode {
            WindowMode::Windowed => PlayerWindowMode::Windowed,
            WindowMode::Borderless => PlayerWindowMode::BorderlessFullscreen,
        }),
        initial_size: Some(PlayerWindowSize {
            width: start.windowed[0].clamp(MIN_WINDOW_SIZE.width, MAX_WINDOW_SIZE.width),
            height: start.windowed[1].clamp(MIN_WINDOW_SIZE.height, MAX_WINDOW_SIZE.height),
        }),
        ..player.clone()
    }
}

/// The window now, from the confirmed mode and the size it has or returns
/// to when windowed (points).
pub(super) fn current_target(
    fullscreen: Option<bool>,
    windowed: egui::Vec2,
    pixels_per_point: f32,
    vsync: bool,
) -> WindowTarget {
    WindowTarget {
        mode: if fullscreen == Some(true) {
            WindowMode::Borderless
        } else {
            WindowMode::Windowed
        },
        windowed: [
            pixels(windowed.x, pixels_per_point),
            pixels(windowed.y, pixels_per_point),
        ],
        vsync,
    }
}

/// What the host asks the window system for after a request.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WindowPlan {
    pub(super) fullscreen: bool,
    /// The windowed size in points.
    pub(super) windowed: egui::Vec2,
    /// A new vertical sync choice, when it changes.
    pub(super) vsync: Option<bool>,
    pub(super) target: WindowTarget,
}

/// Decide what to ask the window system for. The windowed size is clamped
/// to the minimum and to the display the window was last reported on.
pub(super) fn plan(
    current: WindowTarget,
    request: &WindowRequest,
    project: WindowTarget,
    display: [u32; 2],
    pixels_per_point: f32,
) -> WindowPlan {
    let target = current.after(request, project, display);
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    WindowPlan {
        fullscreen: target.mode == WindowMode::Borderless,
        windowed: egui::vec2(
            target.windowed[0] as f32 / ppp,
            target.windowed[1] as f32 / ppp,
        ),
        vsync: (target.vsync != current.vsync).then_some(target.vsync),
        target,
    }
}

/// Whether a present mode waits for the display.
pub(super) fn waits_for_display(mode: wgpu::PresentMode) -> bool {
    !matches!(
        mode,
        wgpu::PresentMode::AutoNoVsync | wgpu::PresentMode::Immediate | wgpu::PresentMode::Mailbox
    )
}

fn pixels(points: f32, pixels_per_point: f32) -> u32 {
    (points * pixels_per_point)
        .round()
        .clamp(0.0, u32::MAX as f32) as u32
}

/// The window in physical pixels from egui's viewport report. `None`
/// until the window has a size. `fullscreen` is the compositor's answer
/// when the host probes it, else egui's. A display the platform does not
/// report counts as the window's own size.
pub(super) fn reported_state(
    info: &egui::ViewportInfo,
    pixels_per_point: f32,
    fullscreen: Option<bool>,
    vsync: bool,
) -> Option<WindowState> {
    let size = info
        .inner_rect
        .map(|rect| rect.size())
        .filter(|size| size.is_finite() && size.x > 0.0 && size.y > 0.0)?;
    let ppp = if pixels_per_point.is_finite() && pixels_per_point > 0.0 {
        pixels_per_point
    } else {
        1.0
    };
    let (width, height) = (pixels(size.x, ppp), pixels(size.y, ppp));
    let display = info
        .monitor_size
        .filter(|size| size.is_finite() && size.x > 0.0 && size.y > 0.0)
        .map_or((width, height), |size| {
            (pixels(size.x, ppp), pixels(size.y, ppp))
        });
    Some(WindowState {
        mode: if fullscreen.or(info.fullscreen) == Some(true) {
            WindowMode::Borderless
        } else {
            WindowMode::Windowed
        },
        width,
        height,
        display_width: display.0,
        display_height: display.1,
        // egui's viewport report carries no refresh rate.
        refresh_rate: None,
        vsync,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(size: egui::Vec2, monitor: Option<egui::Vec2>, fullscreen: bool) -> egui::ViewportInfo {
        egui::ViewportInfo {
            inner_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
            monitor_size: monitor,
            fullscreen: Some(fullscreen),
            ..Default::default()
        }
    }

    #[test]
    fn the_report_is_in_pixels_and_only_sent_when_it_changes() {
        let windowed = info(
            egui::vec2(480.0, 270.0),
            Some(egui::vec2(960.0, 540.0)),
            false,
        );
        let state = reported_state(&windowed, 2.0, None, true).unwrap();
        assert_eq!(
            state,
            WindowState {
                mode: WindowMode::Windowed,
                width: 960,
                height: 540,
                display_width: 1920,
                display_height: 1080,
                refresh_rate: None,
                vsync: true,
            }
        );
        // The compositor's answer wins over egui's.
        let probed = reported_state(&windowed, 1.0, Some(true), false).unwrap();
        assert_eq!((probed.mode, probed.vsync), (WindowMode::Borderless, false));
        // No monitor report: the display is the window.
        let alone = reported_state(
            &info(egui::vec2(800.0, 600.0), None, false),
            1.0,
            None,
            true,
        );
        assert_eq!(alone.unwrap().display(), [800, 600]);
        assert!(reported_state(&egui::ViewportInfo::default(), 1.0, None, true).is_none());

        let mut host = HostWindow::default();
        assert_eq!(host.changed(Some(state)), Some(state));
        assert_eq!(host.changed(Some(state)), None);
        assert_eq!(host.changed(None), None);
        assert_eq!(host.changed(Some(probed)), Some(probed));
    }

    #[test]
    fn vertical_sync_is_any_present_mode_that_waits() {
        assert!(waits_for_display(wgpu::PresentMode::AutoVsync));
        assert!(waits_for_display(wgpu::PresentMode::Fifo));
        assert!(waits_for_display(wgpu::PresentMode::FifoRelaxed));
        assert!(!waits_for_display(wgpu::PresentMode::AutoNoVsync));
        assert!(!waits_for_display(wgpu::PresentMode::Immediate));
        assert!(!waits_for_display(wgpu::PresentMode::Mailbox));
    }

    #[test]
    fn a_saved_choice_opens_the_window_before_the_first_frame() {
        use crate::creation::{PlayerWindow, PlayerWindowMode, PlayerWindowSize};
        use rot_scene::window_settings::WindowChange;
        let project = PlayerWindow::default();
        // Nothing saved: exactly the project's window, vertical sync on.
        let start = start_target(&project, None);
        assert_eq!(start, project_target(&project));
        let window = start_player_window(&project, start);
        assert_eq!(window.effective_mode(), project.effective_mode());
        assert_eq!(window.effective_size(), project.effective_size());
        assert_eq!(present_mode(start.vsync), wgpu::PresentMode::AutoVsync);

        // Saved Windowed 960 x 540 with vertical sync off.
        let saved = WindowChange {
            mode: Some(WindowMode::Windowed),
            size: Some([960, 540]),
            vsync: Some(false),
        };
        let start = start_target(&project, Some(saved));
        let window = start_player_window(&project, start);
        assert_eq!(window.effective_mode(), PlayerWindowMode::Windowed);
        assert_eq!(
            window.effective_size(),
            PlayerWindowSize {
                width: 960,
                height: 540
            }
        );
        assert_eq!(present_mode(start.vsync), wgpu::PresentMode::AutoNoVsync);
        // The rest of the project's player settings are kept.
        assert_eq!(window.quality, project.quality);

        // Saved Borderless only: fullscreen at start, the project's size
        // kept for leaving it.
        let start = start_target(
            &project,
            Some(WindowChange {
                mode: Some(WindowMode::Borderless),
                ..Default::default()
            }),
        );
        let window = start_player_window(&project, start);
        assert_eq!(
            window.effective_mode(),
            PlayerWindowMode::BorderlessFullscreen
        );
        assert_eq!(window.effective_size(), project.effective_size());
        assert!(window.validate().is_ok());

        // A saved size beyond the accepted Initial Size range opens within
        // it; the display check on the first frame narrows it further.
        let start = start_target(
            &project,
            Some(WindowChange {
                size: Some([16_000, 9_000]),
                ..Default::default()
            }),
        );
        let window = start_player_window(&project, start);
        assert_eq!(
            window.effective_size(),
            PlayerWindowSize {
                width: 3840,
                height: 2160
            }
        );
        assert!(window.validate().is_ok());
    }

    #[test]
    fn the_start_window_is_checked_once_and_only_against_a_real_display() {
        let target = WindowTarget {
            mode: WindowMode::Windowed,
            windowed: [2560, 1440],
            vsync: true,
        };
        let mut window = HostWindow::starting(Some(target));
        // No monitor size yet: wait.
        assert_eq!(window.take_start(false), None);
        assert_eq!(window.take_start(true), Some(target));
        // Once only, so the fallback can never loop.
        assert_eq!(window.take_start(true), None);
        // A host without window controls never checks.
        assert_eq!(HostWindow::starting(None).take_start(true), None);
    }
}

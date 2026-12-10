//! How the window's frames are shown. With vsync (eframe's way) each frame
//! waits for the screen's refresh; but on Linux, while the window is shared
//! or recorded (a Discord stream, OBS), that wait can grow much longer and
//! RedForge alone stutters (seen with KWin on NVIDIA). So on Linux frames
//! go out without waiting by default, at twice the screen's rate at most,
//! and the Preferences can bring vsync back (for a screen that tears, say).
//!
//! The choice holds from the next start: eframe 0.36 doesn't pass a surface
//! changed while running on to its painter (`Frame::set_wgpu_surface_config`
//! changes a copy).

use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui_wgpu::SurfaceConfig;
use eframe::wgpu::PresentMode;

use crate::settings::Settings;

/// `true` or `false`; unset, the platform's default.
pub(crate) const VSYNC: &str = "Viewport.VerticalSync";

/// Vsync but on Linux.
const DEFAULT: bool = !cfg!(target_os = "linux");

/// Whether the settings want vsync.
pub(crate) fn wanted(settings: &Settings) -> bool {
    settings.get(VSYNC).map_or(DEFAULT, |v| v != "false")
}

/// The window's surface for it, a frame queued at most as in eframe's own.
/// Without vsync, the first mode the GPU has of immediate, mailbox and
/// (if neither) vsync.
pub(crate) fn surface(vsync: bool) -> SurfaceConfig {
    let present_mode = if vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync };
    SurfaceConfig { present_mode, ..SurfaceConfig::LOW_LATENCY }
}

/// The frames' pace.
pub(crate) struct Pacing {
    /// Whether the window's surface has vsync.
    vsync: bool,
    /// Without it: when the last frame started, the time between two, and
    /// when the screen's rate was last looked at (the window can go to
    /// another screen).
    last: Option<Instant>,
    period: Duration,
    looked: Option<Instant>,
}

impl Pacing {
    /// For a surface made with `surface(vsync)`.
    pub(crate) fn new(vsync: bool) -> Self {
        log::info!("vertical sync {}", if vsync { "on" } else { "off" });
        Self { vsync, last: None, period: period(None), looked: None }
    }

    pub(crate) fn vsync(&self) -> bool {
        self.vsync
    }

    /// At each frame's start, without vsync: a wait for the frame's turn
    /// (once a frame, when egui runs its ui twice).
    pub(crate) fn pace(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if self.vsync || ctx.current_pass_index() > 0 {
            return;
        }
        let now = Instant::now();
        if self.looked.is_none_or(|t| now - t >= Duration::from_secs(1)) {
            self.looked = Some(now);
            let rate = frame.winit_window().and_then(|w| w.current_monitor()).and_then(|m| m.refresh_rate_millihertz());
            if period(rate) != self.period {
                self.period = period(rate);
                log::debug!("the screen refreshes at {rate:?} mHz: frames {:?} apart at least", self.period);
            }
        }
        // A frame late (after a slow one, or after waiting for input) goes
        // at once, and the next ones count from it.
        let due = self.last.map(|t| t + self.period).filter(|&due| due > now);
        if let Some(due) = due {
            std::thread::sleep(due - now);
        }
        self.last = Some(due.unwrap_or(now));
    }
}

/// The time between two frames without vsync: half a refresh of the screen
/// (of 60 Hz if unknown). At the screen's own rate frames would drift
/// against its refreshes, now and then shown twice or not at all.
fn period(millihertz: Option<u32>) -> Duration {
    let hz = millihertz.filter(|&m| m >= 10_000).map_or(60.0, |m| f64::from(m) / 1000.0);
    Duration::from_secs_f64(1.0 / (2.0 * hz))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_go_at_twice_the_screen_rate() {
        assert_eq!(period(Some(100_000)), Duration::from_millis(5));
        assert_eq!(period(None), period(Some(60_000)));
        // A rate the screen can't have counts as unknown.
        assert_eq!(period(Some(0)), period(None));
    }
}

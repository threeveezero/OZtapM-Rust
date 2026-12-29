//! Frame pacing configuration and the hybrid frame timer.
//!
//! Game timing never derives from the render frequency: the song clock,
//! audio position, and input judgement all use wall-clock `Instant` time.
//! This module only decides how long to wait before asking the window for
//! another frame.

use std::time::{Duration, Instant};

#[cfg(windows)]
use std::sync::OnceLock;

/// How the presentation queue is configured for capped modes. `fps_cap == 0`
/// always requests an unlocked immediate present mode, regardless of this
/// value, so the explicit "unlimited" option cannot accidentally become
/// display-synchronised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacingMode {
    LowLatency,
    Vsync,
    Mailbox,
}

impl PacingMode {
    pub const ALL: [Self; 3] = [Self::LowLatency, Self::Vsync, Self::Mailbox];

    pub fn label(self) -> &'static str {
        match self {
            Self::LowLatency => "LOW LATENCY",
            Self::Vsync => "VSYNC",
            Self::Mailbox => "MAILBOX",
        }
    }

    pub fn config_name(self) -> &'static str {
        match self {
            Self::LowLatency => "low-latency",
            Self::Vsync => "vsync",
            Self::Mailbox => "mailbox",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "low-latency" | "low_latency" | "latency" | "immediate" | "immediate-low-latency" => {
                Some(Self::LowLatency)
            }
            "vsync" | "v-sync" | "fifo" => Some(Self::Vsync),
            "mailbox" | "mail-box" => Some(Self::Mailbox),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|mode| *mode == self)
            .unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }

    pub fn previous(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|mode| *mode == self)
            .unwrap_or(0);
        Self::ALL[(index + Self::ALL.len() - 1) % Self::ALL.len()]
    }
}

pub const DEFAULT_FPS_CAP: u32 = 240;
pub const DEFAULT_MENU_FPS_CAP: u32 = 60;

/// Runtime options. Zero means unlimited (no software cap).
pub const FPS_CAPS: [u32; 8] = [60, 120, 144, 240, 360, 480, 1000, 0];
/// Zero explicitly disables the separate idle/menu cap.
pub const MENU_FPS_CAPS: [u32; 4] = [30, 60, 120, 0];

/// Choose the cap that applies to the current screen. Menus, song select,
/// settings, pause, and results are idle screens; only active falling-note
/// gameplay uses the gameplay cap.
pub fn effective_fps_cap(fps_cap: u32, menu_fps_cap: u32, idle: bool) -> u32 {
    if idle && menu_fps_cap > 0 {
        menu_fps_cap
    } else {
        fps_cap
    }
}

/// Wait until one frame interval after `last_frame`. Most of the interval is
/// slept; the final 300 microseconds are a short spin so the frame lands on
/// time without pegging a core for the whole interval. An unlimited cap
/// (`cap == 0`) never waits here.
pub fn pace_frame(last_frame: Instant, cap: u32) {
    if cap == 0 {
        return;
    }

    let interval = Duration::from_secs_f64(1.0 / cap as f64);
    let deadline = last_frame + interval;
    let now = Instant::now();
    if now >= deadline {
        return;
    }

    // Keep the spin window small relative to the interval in case a very high
    // custom cap is ever configured from a saved file.
    let spin_window = Duration::from_micros(500).min(interval / 4);
    let sleep_until = deadline
        .checked_sub(spin_window)
        .unwrap_or(now)
        .max(now);
    if sleep_until > now {
        precise_sleep(sleep_until - now);
    }

    while Instant::now() < deadline {
        std::hint::spin_loop();
    }
}

/// Sleep for most of a frame interval. Windows' ordinary `Sleep` can be
/// several milliseconds coarse; a high-resolution waitable timer lets the
/// final spin window do the fine adjustment without busy-waiting the whole
/// interval. Falls back to the portable sleep when the timer is unavailable.
fn precise_sleep(duration: Duration) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::HANDLE;
        use windows_sys::Win32::System::Threading::{
            CreateWaitableTimerExW, SetWaitableTimer, WaitForSingleObject,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, TIMER_ALL_ACCESS,
        };

        static TIMER: OnceLock<usize> = OnceLock::new();
        let timer = *TIMER.get_or_init(|| unsafe {
            let handle = CreateWaitableTimerExW(
                std::ptr::null(),
                std::ptr::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            );
            if handle.is_null() {
                0
            } else {
                handle as usize
            }
        });
        if timer == 0 {
            std::thread::sleep(duration);
            return;
        }

        let due_time = -((duration.as_nanos().min(i64::MAX as u128) as i64 / 100).max(1));
        unsafe {
            let handle = timer as HANDLE;
            let armed = SetWaitableTimer(
                handle,
                &due_time,
                0,
                None,
                std::ptr::null(),
                0,
            );
            if armed == 0 {
                std::thread::sleep(duration);
            } else {
                WaitForSingleObject(handle, INFINITE);
            }
        }
    }

    #[cfg(not(windows))]
    {
        std::thread::sleep(duration);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pacing_names_round_trip_and_cycle() {
        for mode in PacingMode::ALL {
            assert_eq!(PacingMode::parse(mode.config_name()), Some(mode));
        }
        assert_eq!(PacingMode::LowLatency.next(), PacingMode::Vsync);
        assert_eq!(PacingMode::Vsync.next(), PacingMode::Mailbox);
        assert_eq!(PacingMode::Mailbox.next(), PacingMode::LowLatency);
        assert_eq!(PacingMode::LowLatency.previous(), PacingMode::Mailbox);
    }

    #[test]
    fn active_gameplay_uses_the_game_cap_and_idle_uses_the_menu_cap() {
        assert_eq!(effective_fps_cap(0, 60, false), 0);
        assert_eq!(effective_fps_cap(0, 60, true), 60);
        assert_eq!(effective_fps_cap(240, 60, false), 240);
        assert_eq!(effective_fps_cap(240, 60, true), 60);
        // 0 explicitly disables the separate menu cap, falling back to the
        // normal gameplay cap; 0 for both is truly uncapped.
        assert_eq!(effective_fps_cap(240, 0, true), 240);
        assert_eq!(effective_fps_cap(0, 0, true), 0);
    }
}

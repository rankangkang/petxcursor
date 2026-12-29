pub mod coords;
pub mod stub;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

use petxcursor_core::cursor_morph::{CursorKind, CursorShape};
use petxcursor_core::{InputSnapshot, Vec2};
use thiserror::Error;

/// Display geometry and DPI scaling for the monitor containing the cursor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenInfo {
    pub origin: Vec2,
    pub size: Vec2,
    pub dpi_scale: f32,
    pub is_primary: bool,
}

impl Default for ScreenInfo {
    fn default() -> Self {
        Self {
            origin: Vec2::ZERO,
            size: Vec2::new(1920.0, 1080.0),
            dpi_scale: 1.0,
            is_primary: true,
        }
    }
}

/// Control directive returned by the resident app tick callback to the native event loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TickControl {
    /// Desired delay until the next tick in milliseconds (e.g., 16 ms active, 50 ms idle).
    pub next_interval_ms: u32,
    /// When `true`, terminates the native OS event loop cleanly.
    pub should_exit: bool,
}

impl TickControl {
    pub const fn continue_after(next_interval_ms: u32) -> Self {
        Self {
            next_interval_ms,
            should_exit: false,
        }
    }

    pub const fn exit() -> Self {
        Self {
            next_interval_ms: 16,
            should_exit: true,
        }
    }
}

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("platform capability is unsupported on this target: {0}")]
    Unsupported(&'static str),
    #[error("invalid overlay frame buffer: expected {expected} bytes, got {actual}")]
    InvalidFrameBuffer { expected: usize, actual: usize },
    #[error("OS platform call failed: {0}")]
    OsFailure(String),
}

/// Thin native transparent, click-through, non-activating overlay surface.
/// Implemented in M1 by macOS `NSPanel` and Windows `UpdateLayeredWindow`, and by `StubOverlay` on headless CI.
pub trait PlatformOverlay {
    fn show(&mut self) -> Result<(), PlatformError>;
    fn hide(&mut self) -> Result<(), PlatformError>;
    fn is_visible(&self) -> bool;
    fn is_on_active_space(&self) -> bool;
    fn refresh_monitors(&mut self) {}
    fn refresh_active_space(&mut self) {}
    fn reassert_topmost(&mut self) {}

    /// Atomically moves, resizes, and uploads a premultiplied RGBA8 frame at `screen_origin`.
    fn present(
        &mut self,
        screen_origin: Vec2,
        logical_size: (u32, u32),
        dpi_scale: f32,
        premul_rgba: &[u8],
    ) -> Result<(), PlatformError>;
}

/// System lifecycle notifications emitted by macOS AppKit/NSWorkspace or Windows Win32 messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlatformLifecycleEvents {
    pub display_changed: bool,
    pub will_sleep: bool,
    pub did_wake: bool,
    pub session_resigned: bool,
    pub session_became_active: bool,
    pub active_space_changed: bool,
    pub foreground_app_changed: bool,
    pub terminating: bool,
}

impl PlatformLifecycleEvents {
    pub fn any(self) -> bool {
        self.display_changed
            || self.will_sleep
            || self.did_wake
            || self.session_resigned
            || self.session_became_active
            || self.active_space_changed
            || self.foreground_app_changed
            || self.terminating
    }
}

/// Samples the currently active foreground application and its fullscreen status.
pub trait ForegroundMonitor {
    fn poll_foreground(&mut self) -> ForegroundApp;

    fn poll_foreground_with_options(&mut self, _check_fullscreen: bool) -> ForegroundApp {
        self.poll_foreground()
    }

    fn refresh_monitors(&mut self) {}
}

/// Controls hiding/restoring the OS cursor and querying the active system cursor shape (M2).
pub trait CursorController {
    fn supports_hide(&self) -> bool;
    fn hide_system_cursor(&mut self) -> Result<(), PlatformError>;
    fn restore_system_cursor(&mut self) -> Result<(), PlatformError>;
    fn is_system_cursor_hidden(&self) -> bool;

    /// Returns whether the OS considers the pointer visible (e.g. Windows `GetCursorInfo`
    /// `CURSOR_SHOWING`). Returns `false` when a fullscreen game explicitly hides the pointer.
    fn is_native_cursor_showing(&self) -> bool {
        true
    }

    /// Periodic per-tick poll: samples `NSCursor.currentSystemCursor` (macOS) or `GetCursorInfo`
    /// and feeds the Windows recovery watchdog heartbeat.
    fn poll_cursor_state(&mut self) {}

    /// Verifies that the OS cursor remains hidden when replace mode is active (re-asserting
    /// `SetsCursorInBackground` on macOS if the system temporarily unhid it).
    fn ensure_hidden_state(&mut self) -> Result<(), PlatformError> {
        Ok(())
    }

    fn current_cursor_kind(&self) -> CursorKind;
    fn capture_current_cursor_shape(&self) -> Option<CursorShape>;
}

/// Samples global pointer coordinates, mouse buttons, scroll deltas, and current display DPI.
pub trait InputSampler {
    fn sample(&mut self) -> InputSnapshot;
    fn screen_at(&self, pos: Vec2) -> ScreenInfo;
    fn refresh_monitors(&mut self) {}

    /// Logical bounding rectangle `(min, max)` enclosing all connected displays,
    /// supporting negative origins on monitors placed left of or above the primary display.
    fn virtual_desktop_bounds(&self) -> (Vec2, Vec2) {
        let s = self.screen_at(Vec2::ZERO);
        (s.origin, s.origin + s.size)
    }

    /// Returns `true` when `pos` lies within any currently connected display's logical bounds.
    fn is_point_on_screen(&self, _pos: Vec2) -> bool {
        true
    }
}

/// Manages OS login autostart registration (macOS `SMAppService`/LaunchAgent / Windows `HKCU\...\Run`).
pub trait Autostart {
    fn is_enabled(&self) -> Result<bool, PlatformError>;
    fn set_enabled(&mut self, enabled: bool) -> Result<(), PlatformError>;
}

/// Platform-dispatched autostart controller usable uniformly across macOS, Windows, and headless stubs.
pub struct PlatformAutostart {
    #[cfg(target_os = "macos")]
    inner: macos::MacAutostart,
    #[cfg(target_os = "windows")]
    inner: windows::WindowsAutostart,
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    inner: StubAutostart,
}

impl PlatformAutostart {
    pub fn new() -> Result<Self, PlatformError> {
        #[cfg(target_os = "macos")]
        {
            Ok(Self {
                inner: macos::MacAutostart::new()?,
            })
        }
        #[cfg(target_os = "windows")]
        {
            Ok(Self {
                inner: windows::WindowsAutostart::new()?,
            })
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            Ok(Self {
                inner: StubAutostart::default(),
            })
        }
    }
}

impl Autostart for PlatformAutostart {
    fn is_enabled(&self) -> Result<bool, PlatformError> {
        self.inner.is_enabled()
    }

    fn set_enabled(&mut self, enabled: bool) -> Result<(), PlatformError> {
        self.inner.set_enabled(enabled)
    }
}

/// Detects whether the current host OS UI language prefers Chinese (`zh`).
pub fn detect_system_language_is_zh() -> bool {
    if let Some(env_lang) = petxcursor_core::config::detect_env_language() {
        return env_lang.is_zh();
    }
    #[cfg(target_os = "macos")]
    {
        macos::detect_macos_language_is_zh()
    }
    #[cfg(target_os = "windows")]
    {
        windows::detect_windows_language_is_zh()
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        false
    }
}

/// Applies a PNG image as the native OS application icon when supported by the host platform.
/// - On macOS: updates `NSApplication.applicationIconImage` (Dock / Cmd+Tab) and, when launched
///   from a `.app` bundle, sets the bundle's Finder/Launchpad icon via `NSWorkspace.setIcon`.
/// - On Windows/other: returns `Ok(())`; window/taskbar and tray icons are updated directly.
pub fn apply_app_icon_png(png_bytes: &[u8]) -> Result<(), PlatformError> {
    #[cfg(target_os = "macos")]
    {
        macos::set_macos_app_icon_png(png_bytes)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = png_bytes;
        Ok(())
    }
}

pub use petxcursor_core::blacklist::ForegroundApp;
pub use stub::{
    StubAutostart, StubCursorController, StubForegroundMonitor, StubInputSampler, StubOverlay,
};

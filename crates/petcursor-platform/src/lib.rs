pub mod coords;
pub mod stub;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(target_os = "windows")]
pub mod windows;

use petcursor_core::cursor_morph::{CursorKind, CursorShape};
use petcursor_core::{InputSnapshot, Vec2};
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

    /// Atomically moves, resizes, and uploads a premultiplied RGBA8 frame at `screen_origin`.
    fn present(
        &mut self,
        screen_origin: Vec2,
        logical_size: (u32, u32),
        dpi_scale: f32,
        premul_rgba: &[u8],
    ) -> Result<(), PlatformError>;
}

/// Controls hiding/restoring the OS cursor and querying the active system cursor shape (M2).
pub trait CursorController {
    fn supports_hide(&self) -> bool;
    fn hide_system_cursor(&mut self) -> Result<(), PlatformError>;
    fn restore_system_cursor(&mut self) -> Result<(), PlatformError>;
    fn is_system_cursor_hidden(&self) -> bool;
    fn current_cursor_kind(&self) -> CursorKind;
    fn capture_current_cursor_shape(&self) -> Option<CursorShape>;
}

/// Samples global pointer coordinates, mouse buttons, scroll deltas, and current display DPI.
pub trait InputSampler {
    fn sample(&mut self) -> InputSnapshot;
    fn screen_at(&self, pos: Vec2) -> ScreenInfo;
}

/// Manages OS login autostart registration (macOS `SMAppService` / Windows `HKCU\...\Run`).
pub trait Autostart {
    fn is_enabled(&self) -> Result<bool, PlatformError>;
    fn set_enabled(&mut self, enabled: bool) -> Result<(), PlatformError>;
}

pub use stub::{StubAutostart, StubCursorController, StubInputSampler, StubOverlay};

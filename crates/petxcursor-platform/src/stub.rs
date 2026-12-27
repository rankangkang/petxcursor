use crate::{
    Autostart, CursorController, ForegroundApp, ForegroundMonitor, InputSampler, PlatformError,
    PlatformOverlay, ScreenInfo,
};
use petxcursor_core::cursor_morph::{CursorKind, CursorShape};
use petxcursor_core::{InputSnapshot, Vec2};
use std::collections::VecDeque;

/// Headless overlay stub for Linux/CI integration tests and offline `--smoke-check`.
#[derive(Debug, Default)]
pub struct StubOverlay {
    visible: bool,
    on_active_space: bool,
    frames_presented: usize,
    last_origin: Vec2,
    last_logical_size: (u32, u32),
    last_dpi_scale: f32,
    last_frame_bytes: Vec<u8>,
}

impl StubOverlay {
    pub fn new() -> Self {
        Self {
            visible: false,
            on_active_space: true,
            frames_presented: 0,
            last_origin: Vec2::ZERO,
            last_logical_size: (0, 0),
            last_dpi_scale: 1.0,
            last_frame_bytes: Vec::new(),
        }
    }

    pub fn frames_presented(&self) -> usize {
        self.frames_presented
    }

    pub fn last_origin(&self) -> Vec2 {
        self.last_origin
    }

    pub fn last_logical_size(&self) -> (u32, u32) {
        self.last_logical_size
    }

    pub fn last_dpi_scale(&self) -> f32 {
        self.last_dpi_scale
    }

    pub fn last_frame_bytes(&self) -> &[u8] {
        &self.last_frame_bytes
    }

    pub fn set_on_active_space(&mut self, active: bool) {
        self.on_active_space = active;
    }
}

impl PlatformOverlay for StubOverlay {
    fn show(&mut self) -> Result<(), PlatformError> {
        self.visible = true;
        Ok(())
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        self.visible = false;
        Ok(())
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn is_on_active_space(&self) -> bool {
        self.on_active_space
    }

    fn present(
        &mut self,
        screen_origin: Vec2,
        logical_size: (u32, u32),
        dpi_scale: f32,
        premul_rgba: &[u8],
    ) -> Result<(), PlatformError> {
        let phys_w = ((logical_size.0 as f32) * dpi_scale).round().max(1.0) as usize;
        let phys_h = ((logical_size.1 as f32) * dpi_scale).round().max(1.0) as usize;
        let expected = phys_w.saturating_mul(phys_h).saturating_mul(4);
        if premul_rgba.len() != expected {
            return Err(PlatformError::InvalidFrameBuffer {
                expected,
                actual: premul_rgba.len(),
            });
        }

        self.last_origin = screen_origin;
        self.last_logical_size = logical_size;
        self.last_dpi_scale = dpi_scale;
        self.last_frame_bytes.clear();
        self.last_frame_bytes.extend_from_slice(premul_rgba);
        self.frames_presented += 1;
        Ok(())
    }
}

/// Headless cursor controller stub supporting deterministic testing of companion/replace recovery.
#[derive(Debug)]
pub struct StubCursorController {
    supports_hide: bool,
    hidden: bool,
    native_cursor_showing: bool,
    cursor_kind: CursorKind,
    custom_shape: Option<CursorShape>,
    hide_calls: usize,
    restore_calls: usize,
    heartbeat_calls: usize,
}

impl Default for StubCursorController {
    fn default() -> Self {
        Self::new(true)
    }
}

impl StubCursorController {
    pub fn new(supports_hide: bool) -> Self {
        Self {
            supports_hide,
            hidden: false,
            native_cursor_showing: true,
            cursor_kind: CursorKind::Arrow,
            custom_shape: None,
            hide_calls: 0,
            restore_calls: 0,
            heartbeat_calls: 0,
        }
    }

    pub fn set_cursor_kind(&mut self, kind: CursorKind) {
        self.cursor_kind = kind;
    }

    pub fn set_custom_shape(&mut self, shape: Option<CursorShape>) {
        self.custom_shape = shape;
    }

    pub fn set_native_cursor_showing(&mut self, showing: bool) {
        self.native_cursor_showing = showing;
    }

    pub fn hide_calls(&self) -> usize {
        self.hide_calls
    }

    pub fn restore_calls(&self) -> usize {
        self.restore_calls
    }

    pub fn heartbeat_calls(&self) -> usize {
        self.heartbeat_calls
    }
}

impl CursorController for StubCursorController {
    fn supports_hide(&self) -> bool {
        self.supports_hide
    }

    fn hide_system_cursor(&mut self) -> Result<(), PlatformError> {
        if !self.supports_hide {
            return Err(PlatformError::Unsupported(
                "cursor hiding disabled in stub configuration",
            ));
        }
        self.hidden = true;
        self.hide_calls += 1;
        Ok(())
    }

    fn restore_system_cursor(&mut self) -> Result<(), PlatformError> {
        self.hidden = false;
        self.restore_calls += 1;
        Ok(())
    }

    fn is_system_cursor_hidden(&self) -> bool {
        self.hidden
    }

    fn is_native_cursor_showing(&self) -> bool {
        self.native_cursor_showing
    }

    fn poll_cursor_state(&mut self) {
        if self.hidden {
            self.heartbeat_calls += 1;
        }
    }

    fn current_cursor_kind(&self) -> CursorKind {
        self.cursor_kind
    }

    fn capture_current_cursor_shape(&self) -> Option<CursorShape> {
        self.custom_shape
            .clone()
            .or_else(|| Some(CursorShape::for_kind(self.cursor_kind)))
    }
}

/// Scriptable headless input sampler for deterministic simulations and CI smoke tests.
#[derive(Debug)]
pub struct StubInputSampler {
    queue: VecDeque<InputSnapshot>,
    last: InputSnapshot,
    screen: ScreenInfo,
}

impl Default for StubInputSampler {
    fn default() -> Self {
        Self::new(ScreenInfo::default())
    }
}

impl StubInputSampler {
    pub fn new(screen: ScreenInfo) -> Self {
        Self {
            queue: VecDeque::new(),
            last: InputSnapshot::default(),
            screen,
        }
    }

    pub fn push(&mut self, snapshot: InputSnapshot) {
        self.queue.push_back(snapshot);
    }

    pub fn extend<I: IntoIterator<Item = InputSnapshot>>(&mut self, iter: I) {
        self.queue.extend(iter);
    }
}

impl InputSampler for StubInputSampler {
    fn sample(&mut self) -> InputSnapshot {
        if let Some(next) = self.queue.pop_front() {
            self.last = next;
        } else {
            self.last.just_pressed = Default::default();
            self.last.scroll_delta = 0.0;
        }
        self.last
    }

    fn screen_at(&self, _pos: Vec2) -> ScreenInfo {
        self.screen
    }
}

/// In-memory autostart toggle for headless tests.
#[derive(Debug, Default)]
pub struct StubAutostart {
    enabled: bool,
}

impl Autostart for StubAutostart {
    fn is_enabled(&self) -> Result<bool, PlatformError> {
        Ok(self.enabled)
    }

    fn set_enabled(&mut self, enabled: bool) -> Result<(), PlatformError> {
        self.enabled = enabled;
        Ok(())
    }
}

/// In-memory foreground app monitor for deterministic blacklist/fullscreen tests.
#[derive(Debug, Default)]
pub struct StubForegroundMonitor {
    current: ForegroundApp,
}

impl StubForegroundMonitor {
    pub fn new(current: ForegroundApp) -> Self {
        Self { current }
    }

    pub fn set_foreground(&mut self, app: ForegroundApp) {
        self.current = app;
    }
}

impl ForegroundMonitor for StubForegroundMonitor {
    fn poll_foreground(&mut self) -> ForegroundApp {
        self.current.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_platform_components_operate_headlessly() {
        let mut overlay = StubOverlay::new();
        overlay.show().expect("show");
        assert!(overlay.is_visible());
        assert!(overlay.is_on_active_space());

        let buf = vec![0u8; 64 * 64 * 4];
        overlay
            .present(Vec2::new(10.0, 20.0), (64, 64), 1.0, &buf)
            .expect("present valid buffer");
        assert_eq!(overlay.frames_presented(), 1);
        assert!(overlay
            .present(Vec2::ZERO, (64, 64), 1.0, &[0u8; 16])
            .is_err());

        let mut cursor = StubCursorController::new(true);
        cursor.hide_system_cursor().expect("hide");
        assert!(cursor.is_system_cursor_hidden());
        cursor.set_cursor_kind(CursorKind::PointingHand);
        assert!(cursor.capture_current_cursor_shape().is_some());
        cursor.restore_system_cursor().expect("restore");
        assert!(!cursor.is_system_cursor_hidden());

        let mut sampler = StubInputSampler::default();
        sampler.push(InputSnapshot {
            cursor_pos: Vec2::new(120.0, 80.0),
            ..Default::default()
        });
        assert_eq!(sampler.sample().cursor_pos, Vec2::new(120.0, 80.0));

        let mut auto = StubAutostart::default();
        assert!(!auto.is_enabled().expect("get"));
        auto.set_enabled(true).expect("set");
        assert!(auto.is_enabled().expect("get"));
    }
}

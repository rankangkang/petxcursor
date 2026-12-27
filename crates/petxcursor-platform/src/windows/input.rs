use crate::coords::{MonitorLayout, PhysicalMonitor};
use crate::{InputSampler, ScreenInfo};
use petxcursor_core::{InputSnapshot, MouseButtons, Vec2, VolumeEvent};
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForMonitor, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    MDT_EFFECTIVE_DPI,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON, VK_VOLUME_DOWN, VK_VOLUME_MUTE,
    VK_VOLUME_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY};

/// Enables Per-Monitor DPI Awareness V2 for accurate multi-monitor scaling on Windows 10/11.
pub fn enable_per_monitor_dpi_v2() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

unsafe extern "system" fn enum_monitor_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let out = unsafe { &mut *(lparam.0 as *mut Vec<PhysicalMonitor>) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetMonitorInfoW(hmonitor, &mut info) }.as_bool() {
        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let _ = unsafe { GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
        let scale = (dpi_x as f32 / 96.0).clamp(0.5, 4.0);
        let r = info.rcMonitor;
        out.push(PhysicalMonitor {
            phys_left: r.left,
            phys_top: r.top,
            phys_right: r.right,
            phys_bottom: r.bottom,
            dpi_scale: scale,
            is_primary: (info.dwFlags & MONITORINFOF_PRIMARY) != 0,
        });
    }
    BOOL(1)
}

/// Queries all active displays and their effective per-monitor DPI scales.
pub fn query_monitor_layout() -> MonitorLayout {
    let mut monitors: Vec<PhysicalMonitor> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor_proc),
            LPARAM((&mut monitors as *mut Vec<PhysicalMonitor>) as isize),
        );
    }
    MonitorLayout::from_physical(&monitors)
}

/// Low-overhead Windows input sampler using `GetCursorPos` + `GetAsyncKeyState` without installing
/// global low-level mouse hooks (`WH_MOUSE_LL`).
pub struct WindowsInputSampler {
    layout: MonitorLayout,
    prev_buttons: MouseButtons,
    prev_vol_keys: [bool; 3],
    last_pos: Vec2,
}

impl Default for WindowsInputSampler {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsInputSampler {
    pub fn new() -> Self {
        Self {
            layout: query_monitor_layout(),
            prev_buttons: MouseButtons::default(),
            prev_vol_keys: [false; 3],
            last_pos: Vec2::ZERO,
        }
    }

    pub fn refresh_monitors(&mut self) {
        self.layout = query_monitor_layout();
    }
}

impl InputSampler for WindowsInputSampler {
    fn sample(&mut self) -> InputSnapshot {
        let mut pt = POINT::default();
        let cursor_pos = if unsafe { GetCursorPos(&mut pt) }.is_ok() {
            let p = self.layout.phys_to_logical(pt.x, pt.y);
            self.last_pos = p;
            p
        } else {
            self.last_pos
        };

        let buttons = unsafe {
            MouseButtons {
                left: (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0,
                right: (GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0,
                middle: (GetAsyncKeyState(VK_MBUTTON.0 as i32) as u16 & 0x8000) != 0,
            }
        };

        let just_pressed = MouseButtons {
            left: buttons.left && !self.prev_buttons.left,
            right: buttons.right && !self.prev_buttons.right,
            middle: buttons.middle && !self.prev_buttons.middle,
        };
        self.prev_buttons = buttons;

        let vol_keys = unsafe {
            [
                (GetAsyncKeyState(VK_VOLUME_UP.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_VOLUME_DOWN.0 as i32) as u16 & 0x8000) != 0,
                (GetAsyncKeyState(VK_VOLUME_MUTE.0 as i32) as u16 & 0x8000) != 0,
            ]
        };
        let volume_event = if vol_keys[0] && !self.prev_vol_keys[0] {
            Some(VolumeEvent::Up)
        } else if vol_keys[1] && !self.prev_vol_keys[1] {
            Some(VolumeEvent::Down)
        } else if vol_keys[2] && !self.prev_vol_keys[2] {
            Some(VolumeEvent::Mute)
        } else {
            None
        };
        self.prev_vol_keys = vol_keys;

        InputSnapshot {
            cursor_pos,
            buttons,
            just_pressed,
            scroll_delta: 0.0,
            scroll_delta_x: 0.0,
            volume_event,
        }
    }

    fn screen_at(&self, pos: Vec2) -> ScreenInfo {
        self.layout.screen_at_logical(pos)
    }

    fn virtual_desktop_bounds(&self) -> (Vec2, Vec2) {
        self.layout.virtual_desktop_bounds()
    }
}

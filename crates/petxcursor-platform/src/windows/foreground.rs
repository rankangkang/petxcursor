use crate::ForegroundMonitor;
use petxcursor_core::blacklist::ForegroundApp;
use std::path::Path;
use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
use windows::Win32::Globalization::GetUserDefaultUILanguage;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible,
};

/// Queries the Windows foreground window (`GetForegroundWindow`), its executable name,
/// and whether its window rectangle covers the full monitor bounds (exclusive/borderless fullscreen).
#[derive(Debug, Default)]
pub struct WindowsForegroundMonitor;

impl WindowsForegroundMonitor {
    pub fn new() -> Self {
        Self
    }
}

impl ForegroundMonitor for WindowsForegroundMonitor {
    fn poll_foreground(&mut self) -> ForegroundApp {
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return ForegroundApp::default();
        }

        let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
        let iconic = unsafe { IsIconic(hwnd) }.as_bool();

        let mut pid: u32 = 0;
        unsafe {
            let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }

        let executable_name = if pid != 0 {
            query_process_exe_name(pid)
        } else {
            None
        };
        let app_name = executable_name.as_deref().map(|exe| {
            Path::new(exe)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(exe)
                .to_string()
        });

        let is_fullscreen = if visible && !iconic && !is_desktop_shell_window(hwnd) {
            is_window_fullscreen(hwnd)
        } else {
            false
        };

        ForegroundApp {
            bundle_id: None,
            app_name,
            executable_name,
            is_fullscreen,
            pid: (pid != 0).then_some(pid),
        }
    }
}

/// Detects whether Windows' active user UI language is Chinese (`LANG_CHINESE == 0x04`).
pub fn detect_windows_language_is_zh() -> bool {
    let lang_id = unsafe { GetUserDefaultUILanguage() };
    (lang_id & 0x03FF) == 0x04
}

fn query_process_exe_name(pid: u32) -> Option<String> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    if !ok || len == 0 {
        return None;
    }
    let full_path = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&full_path)
        .file_name()
        .and_then(|s| s.to_str())
        .map(ToString::to_string)
}

fn is_desktop_shell_window(hwnd: HWND) -> bool {
    let mut buf = [0u16; 128];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return false;
    }
    let class_name = String::from_utf16_lossy(&buf[..len as usize]);
    matches!(
        class_name.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

fn is_window_fullscreen(hwnd: HWND) -> bool {
    let mut win_rect = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut win_rect) }.is_err() {
        return false;
    }
    let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    if hmon.0.is_null() {
        return false;
    }
    let mut mon_info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(hmon, &mut mon_info) }.as_bool() {
        return false;
    }
    let mr = mon_info.rcMonitor;
    const TOL: i32 = 2;
    win_rect.left <= mr.left + TOL
        && win_rect.top <= mr.top + TOL
        && win_rect.right >= mr.right - TOL
        && win_rect.bottom >= mr.bottom - TOL
}

use crate::windows::watchdog::WatchdogClient;
use crate::{CursorController, PlatformError};
use petcursor_core::cursor_morph::{CursorKind, CursorShape};
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::Once;
use tracing::{info, warn};
use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateCursor, GetCursorInfo, LoadCursorW, SetSystemCursor, SystemParametersInfoW, CURSORINFO,
    CURSOR_SHOWING, HCURSOR, IDC_APPSTARTING, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_IBEAM, IDC_NO,
    IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IDC_WAIT, OCR_APPSTARTING,
    OCR_CROSS, OCR_HAND, OCR_IBEAM, OCR_NO, OCR_NORMAL, OCR_SIZEALL, OCR_SIZENESW, OCR_SIZENS,
    OCR_SIZENWSE, OCR_SIZEWE, OCR_UP, OCR_WAIT, SPI_SETCURSORS, SYSTEM_CURSOR_ID,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

static PANIC_HOOK_INSTALLED: Once = Once::new();

const STANDARD_OCR_IDS: [SYSTEM_CURSOR_ID; 13] = [
    OCR_NORMAL,
    OCR_IBEAM,
    OCR_WAIT,
    OCR_CROSS,
    OCR_UP,
    OCR_SIZENWSE,
    OCR_SIZENESW,
    OCR_SIZEWE,
    OCR_SIZENS,
    OCR_SIZEALL,
    OCR_NO,
    OCR_HAND,
    OCR_APPSTARTING,
];

/// Restores all Windows system cursors back to the user's configured defaults via
/// `SystemParametersInfoW(SPI_SETCURSORS, 0, NULL, 0)`.
pub fn restore_all_system_cursors() -> Result<(), PlatformError> {
    unsafe {
        SystemParametersInfoW(
            SPI_SETCURSORS,
            0,
            None,
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .map_err(|e| {
            PlatformError::OsFailure(format!(
                "SystemParametersInfoW(SPI_SETCURSORS) failed: {e}"
            ))
        })
    }
}

fn install_panic_restore_hook() {
    PANIC_HOOK_INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = restore_all_system_cursors();
            previous(info);
        }));
    });
}

fn create_blank_32x32_cursor() -> Result<HCURSOR, PlatformError> {
    // 32x32 monochrome cursor: AND mask = all 1s, XOR mask = all 0s -> completely transparent.
    let and_mask = [0xFFu8; 128];
    let xor_mask = [0x00u8; 128];
    unsafe {
        CreateCursor(
            None,
            0,
            0,
            32,
            32,
            and_mask.as_ptr().cast::<c_void>(),
            xor_mask.as_ptr().cast::<c_void>(),
        )
        .map_err(|e| PlatformError::OsFailure(format!("CreateCursor(32x32 blank) failed: {e}")))
    }
}

fn build_cursor_handle_map() -> HashMap<isize, CursorKind> {
    let entries: [(PCWSTR, CursorKind); 12] = [
        (IDC_ARROW, CursorKind::Arrow),
        (IDC_IBEAM, CursorKind::IBeam),
        (IDC_HAND, CursorKind::PointingHand),
        (IDC_CROSS, CursorKind::Crosshair),
        (IDC_SIZENS, CursorKind::ResizeNS),
        (IDC_SIZEWE, CursorKind::ResizeEW),
        (IDC_SIZENWSE, CursorKind::ResizeNWSE),
        (IDC_SIZENESW, CursorKind::ResizeNESW),
        (IDC_SIZEALL, CursorKind::Custom),
        (IDC_NO, CursorKind::NotAllowed),
        (IDC_WAIT, CursorKind::Wait),
        (IDC_APPSTARTING, CursorKind::Wait),
    ];

    let mut map = HashMap::with_capacity(entries.len());
    for (id, kind) in entries {
        if let Ok(hcur) = unsafe { LoadCursorW(None, id) } {
            if !hcur.0.is_null() {
                map.insert(hcur.0 as isize, kind);
            }
        }
    }
    map
}

/// Windows system cursor replacement controller backed by 32×32 transparent `SetSystemCursor`,
/// per-frame `GetCursorInfo` shape + `CURSOR_SHOWING` polling, and an isolated `--watchdog <pid>`
/// recovery daemon.
pub struct WindowsCursorController {
    hidden: bool,
    native_cursor_showing: bool,
    current_kind: CursorKind,
    handle_map: HashMap<isize, CursorKind>,
    watchdog: Option<WatchdogClient>,
}

impl WindowsCursorController {
    pub fn new() -> Self {
        install_panic_restore_hook();
        Self {
            hidden: false,
            native_cursor_showing: true,
            current_kind: CursorKind::Arrow,
            handle_map: build_cursor_handle_map(),
            watchdog: None,
        }
    }
}

impl Default for WindowsCursorController {
    fn default() -> Self {
        Self::new()
    }
}

impl CursorController for WindowsCursorController {
    fn supports_hide(&self) -> bool {
        true
    }

    fn hide_system_cursor(&mut self) -> Result<(), PlatformError> {
        if self.hidden {
            return Ok(());
        }

        // 1. Always start and verify the independent `--watchdog` daemon BEFORE blanking cursors.
        let watchdog = WatchdogClient::spawn_and_wait_ready()?;
        watchdog.set_active(true);
        watchdog.send_heartbeat();

        // 2. Replace all standard system cursors with 32x32 fully transparent blank cursors.
        for ocr_id in STANDARD_OCR_IDS {
            let blank = match create_blank_32x32_cursor() {
                Ok(h) => h,
                Err(err) => {
                    let _ = restore_all_system_cursors();
                    watchdog.shutdown_cleanly();
                    return Err(err);
                }
            };
            if let Err(e) = unsafe { SetSystemCursor(blank, ocr_id) } {
                let _ = restore_all_system_cursors();
                watchdog.shutdown_cleanly();
                return Err(PlatformError::OsFailure(format!(
                    "SetSystemCursor({}) failed: {e}",
                    ocr_id.0
                )));
            }
        }

        // Refresh shared HCURSOR table after system cursor swap.
        self.handle_map = build_cursor_handle_map();
        self.watchdog = Some(watchdog);
        self.hidden = true;
        info!("enabled Windows system cursor replacement with active --watchdog daemon");
        Ok(())
    }

    fn restore_system_cursor(&mut self) -> Result<(), PlatformError> {
        let restore_res = restore_all_system_cursors();
        if let Some(wd) = self.watchdog.take() {
            wd.shutdown_cleanly();
        }
        if self.hidden {
            info!("restored Windows native system cursors via SPI_SETCURSORS");
        }
        self.hidden = false;
        self.handle_map = build_cursor_handle_map();
        if let Err(err) = &restore_res {
            warn!(error = %err, "failed to restore Windows system cursors");
        }
        restore_res
    }

    fn is_system_cursor_hidden(&self) -> bool {
        self.hidden
    }

    fn is_native_cursor_showing(&self) -> bool {
        self.native_cursor_showing
    }

    fn poll_cursor_state(&mut self) {
        let mut ci = CURSORINFO {
            cbSize: std::mem::size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetCursorInfo(&mut ci) }.is_ok() {
            self.native_cursor_showing = (ci.flags.0 & CURSOR_SHOWING.0) != 0;
            if !ci.hCursor.0.is_null() {
                let key = ci.hCursor.0 as isize;
                self.current_kind = self
                    .handle_map
                    .get(&key)
                    .copied()
                    .unwrap_or(CursorKind::Arrow);
            }
        }

        if self.hidden {
            if let Some(wd) = &self.watchdog {
                wd.send_heartbeat();
            }
        }
    }

    fn ensure_hidden_state(&mut self) -> Result<(), PlatformError> {
        if self.hidden {
            if let Some(wd) = &self.watchdog {
                wd.send_heartbeat();
            }
        }
        Ok(())
    }

    fn current_cursor_kind(&self) -> CursorKind {
        self.current_kind
    }

    fn capture_current_cursor_shape(&self) -> Option<CursorShape> {
        Some(CursorShape::for_kind(self.current_kind))
    }
}

impl Drop for WindowsCursorController {
    fn drop(&mut self) {
        if self.hidden || self.watchdog.is_some() {
            let _ = self.restore_system_cursor();
        }
    }
}

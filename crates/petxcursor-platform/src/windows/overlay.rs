use crate::coords::MonitorLayout;
use crate::windows::cursor::restore_all_system_cursors;
use crate::windows::input::query_monitor_layout;
use crate::{PlatformError, PlatformLifecycleEvents, PlatformOverlay};
use petxcursor_core::Vec2;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Once;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, SetWindowPos, ShowWindow,
    UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, HTTRANSPARENT, HWND_TOPMOST, MA_NOACTIVATE,
    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_DISPLAYCHANGE, WM_ENDSESSION,
    WM_MOUSEACTIVATE, WM_NCHITTEST, WM_POWERBROADCAST, WM_QUERYENDSESSION, WNDCLASSEXW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const OVERLAY_CLASS_NAME: PCWSTR = w!("PetxcursorOverlayWindowClass");
static REGISTER_CLASS: Once = Once::new();

static DISPLAY_CHANGED: AtomicBool = AtomicBool::new(false);
static WILL_SLEEP: AtomicBool = AtomicBool::new(false);
static DID_WAKE: AtomicBool = AtomicBool::new(false);
static END_SESSION: AtomicBool = AtomicBool::new(false);

pub(crate) fn take_window_lifecycle_events() -> PlatformLifecycleEvents {
    PlatformLifecycleEvents {
        display_changed: DISPLAY_CHANGED.swap(false, Ordering::SeqCst),
        will_sleep: WILL_SLEEP.swap(false, Ordering::SeqCst),
        did_wake: DID_WAKE.swap(false, Ordering::SeqCst),
        session_resigned: false,
        session_became_active: false,
        active_space_changed: false,
        foreground_app_changed: false,
        terminating: END_SESSION.swap(false, Ordering::SeqCst),
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_DISPLAYCHANGE => {
            DISPLAY_CHANGED.store(true, Ordering::SeqCst);
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            let evt = wparam.0 as u32;
            if evt == PBT_APMSUSPEND {
                let _ = restore_all_system_cursors();
                WILL_SLEEP.store(true, Ordering::SeqCst);
            } else if evt == PBT_APMRESUMESUSPEND || evt == PBT_APMRESUMEAUTOMATIC {
                DID_WAKE.store(true, Ordering::SeqCst);
            }
            LRESULT(1)
        }
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                let _ = restore_all_system_cursors();
                END_SESSION.store(true, Ordering::SeqCst);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn ensure_window_class_registered() -> Result<(), PlatformError> {
    let mut reg_err: Option<String> = None;
    REGISTER_CLASS.call_once(|| unsafe {
        let hinstance = match GetModuleHandleW(None) {
            Ok(h) => h,
            Err(e) => {
                reg_err = Some(format!("GetModuleHandleW failed: {e}"));
                return;
            }
        };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: OVERLAY_CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassExW(&wc) == 0 {
            reg_err = Some("RegisterClassExW failed for petxcursor overlay".to_string());
        }
    });
    if let Some(err) = reg_err {
        return Err(PlatformError::OsFailure(err));
    }
    Ok(())
}

/// Transparent, click-through, non-activating Win32 layered overlay updated via `UpdateLayeredWindow`.
pub struct WindowsOverlay {
    hwnd: HWND,
    mem_dc: HDC,
    dib_bitmap: Option<HBITMAP>,
    old_bitmap: Option<HGDIOBJ>,
    dib_bits: *mut u8,
    dib_size: (u32, u32),
    visible: bool,
    keep_topmost: bool,
    layout: MonitorLayout,
}

impl WindowsOverlay {
    pub fn new() -> Result<Self, PlatformError> {
        ensure_window_class_registered()?;
        unsafe {
            let hinstance = GetModuleHandleW(None)
                .map_err(|e| PlatformError::OsFailure(format!("GetModuleHandleW failed: {e}")))?;

            let ex_style = WS_EX_LAYERED
                | WS_EX_TRANSPARENT
                | WS_EX_TOPMOST
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW;

            let hwnd = CreateWindowExW(
                ex_style,
                OVERLAY_CLASS_NAME,
                w!("petxcursor Overlay"),
                WS_POPUP,
                0,
                0,
                160,
                160,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .map_err(|e| PlatformError::OsFailure(format!("CreateWindowExW failed: {e}")))?;

            let screen_dc = GetDC(None);
            let mem_dc = CreateCompatibleDC(Some(screen_dc));
            ReleaseDC(None, screen_dc);
            if mem_dc.is_invalid() {
                let _ = DestroyWindow(hwnd);
                return Err(PlatformError::OsFailure(
                    "CreateCompatibleDC failed for layered overlay".into(),
                ));
            }

            Ok(Self {
                hwnd,
                mem_dc,
                dib_bitmap: None,
                old_bitmap: None,
                dib_bits: std::ptr::null_mut(),
                dib_size: (0, 0),
                visible: false,
                keep_topmost: false,
                layout: query_monitor_layout(),
            })
        }
    }

    pub fn new_cursor_overlay() -> Result<Self, PlatformError> {
        let mut overlay = Self::new()?;
        overlay.keep_topmost = true;
        Ok(overlay)
    }

    /// Refreshes the cached Per-Monitor DPI layout (e.g. after `WM_DISPLAYCHANGE`).
    pub fn refresh_monitors(&mut self) {
        self.layout = query_monitor_layout();
    }

    fn ensure_dib(&mut self, phys_w: u32, phys_h: u32) -> Result<(), PlatformError> {
        if self.dib_size == (phys_w, phys_h) && !self.dib_bits.is_null() {
            return Ok(());
        }

        self.release_dib();

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: phys_w as i32,
                // Negative height specifies a top-down DIB matching `tiny-skia` row order.
                biHeight: -(phys_h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbm = unsafe {
            CreateDIBSection(Some(self.mem_dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0)
        }
        .map_err(|e| PlatformError::OsFailure(format!("CreateDIBSection failed: {e}")))?;

        if bits.is_null() {
            unsafe {
                let _ = DeleteObject(hbm.into());
            }
            return Err(PlatformError::OsFailure(
                "CreateDIBSection returned null pixel buffer".into(),
            ));
        }

        let old = unsafe { SelectObject(self.mem_dc, hbm.into()) };
        self.dib_bitmap = Some(hbm);
        self.old_bitmap = Some(old);
        self.dib_bits = bits.cast::<u8>();
        self.dib_size = (phys_w, phys_h);
        Ok(())
    }

    fn release_dib(&mut self) {
        unsafe {
            if let Some(old) = self.old_bitmap.take() {
                let _ = SelectObject(self.mem_dc, old);
            }
            if let Some(hbm) = self.dib_bitmap.take() {
                let _ = DeleteObject(hbm.into());
            }
        }
        self.dib_bits = std::ptr::null_mut();
        self.dib_size = (0, 0);
    }
}

impl PlatformOverlay for WindowsOverlay {
    fn show(&mut self) -> Result<(), PlatformError> {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
        self.visible = true;
        Ok(())
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.visible = false;
        Ok(())
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn is_on_active_space(&self) -> bool {
        true
    }

    fn present(
        &mut self,
        screen_origin: Vec2,
        logical_size: (u32, u32),
        dpi_scale: f32,
        premul_rgba: &[u8],
    ) -> Result<(), PlatformError> {
        let safe_dpi = if dpi_scale.is_finite() && dpi_scale > 0.0 {
            dpi_scale
        } else {
            1.0
        };
        let phys_w = ((logical_size.0 as f32) * safe_dpi).round().max(1.0) as u32;
        let phys_h = ((logical_size.1 as f32) * safe_dpi).round().max(1.0) as u32;
        let expected = (phys_w as usize)
            .saturating_mul(phys_h as usize)
            .saturating_mul(4);
        if premul_rgba.len() != expected {
            return Err(PlatformError::InvalidFrameBuffer {
                expected,
                actual: premul_rgba.len(),
            });
        }

        self.ensure_dib(phys_w, phys_h)?;

        // Swizzle premultiplied RGBA8 -> premultiplied BGRA8 directly into the DIB section.
        let dst = unsafe { std::slice::from_raw_parts_mut(self.dib_bits, expected) };
        for (s, d) in premul_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst.as_chunks_mut::<4>().0.iter_mut())
        {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }

        let center = Vec2::new(
            screen_origin.x + logical_size.0 as f32 * 0.5,
            screen_origin.y + logical_size.1 as f32 * 0.5,
        );
        let (phys_x, phys_y) = self.layout.logical_to_phys(screen_origin, center);

        let pt_dst = POINT {
            x: phys_x,
            y: phys_y,
        };
        let pt_src = POINT { x: 0, y: 0 };
        let size = SIZE {
            cx: phys_w as i32,
            cy: phys_h as i32,
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pt_dst),
                Some(&size),
                Some(self.mem_dc),
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .map_err(|e| PlatformError::OsFailure(format!("UpdateLayeredWindow failed: {e}")))?;
            if self.keep_topmost && self.visible {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                );
            }
        }
        Ok(())
    }
}

impl Drop for WindowsOverlay {
    fn drop(&mut self) {
        self.release_dib();
        unsafe {
            if !self.mem_dc.is_invalid() {
                let _ = DeleteDC(self.mem_dc);
            }
            if !self.hwnd.is_invalid() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

use crate::ForegroundMonitor;
use objc2_app_kit::{NSScreen, NSWorkspace};
use objc2_core_foundation::{
    CFDictionary, CFNumber, CFNumberType, CFRetained, CFString, CGRect, ConcreteType,
};
use objc2_core_graphics::{
    kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowOwnerPID,
    CGWindowListCopyWindowInfo, CGWindowListOption,
};
use objc2_foundation::{MainThreadMarker, NSLocale};
use petxcursor_core::blacklist::ForegroundApp;
use std::ffi::c_void;

/// Queries the macOS frontmost application (`NSWorkspace.sharedWorkspace.frontmostApplication`)
/// and detects native/exclusive fullscreen windows without requiring Screen Recording permissions.
pub struct MacForegroundMonitor {
    mtm: MainThreadMarker,
}

impl MacForegroundMonitor {
    pub fn new(mtm: MainThreadMarker) -> Self {
        Self { mtm }
    }

    fn detect_fullscreen_for_pid(&self, pid: i32, bundle_id: Option<&str>) -> bool {
        // Desktop / system shell agents should never trigger fullscreen pause.
        if let Some(bid) = bundle_id {
            if matches!(
                bid,
                "com.apple.finder"
                    | "com.apple.dock"
                    | "com.apple.controlcenter"
                    | "com.apple.notificationcenterui"
                    | "com.apple.Spotlight"
            ) {
                return false;
            }
        }

        let screens = NSScreen::screens(self.mtm);
        if screens.is_empty() {
            return false;
        }

        let mut screen_sizes: Vec<(f64, f64)> = Vec::with_capacity(screens.count());
        for idx in 0..screens.count() {
            let frame = screens.objectAtIndex(idx).frame();
            screen_sizes.push((frame.size.width, frame.size.height));
        }

        let options =
            CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        let Some(window_list) = CGWindowListCopyWindowInfo(options, kCGNullWindowID) else {
            return false;
        };

        let count = window_list.count();
        for idx in 0..count {
            let raw_dict = unsafe { window_list.value_at_index(idx) };
            if raw_dict.is_null() {
                continue;
            }
            let dict: &CFDictionary = unsafe { &*(raw_dict.cast::<CFDictionary>()) };

            let Some(owner_pid) = cf_dict_get_i32(dict, unsafe { kCGWindowOwnerPID }) else {
                continue;
            };
            if owner_pid != pid {
                continue;
            }

            // Only consider normal application windows (layer 0); overlays/menu bars sit above 0.
            let layer = cf_dict_get_i32(dict, unsafe { kCGWindowLayer }).unwrap_or(0);
            if layer != 0 {
                continue;
            }

            let Some(bounds) = cf_dict_get_cgrect(dict, unsafe { kCGWindowBounds }) else {
                continue;
            };

            // Native macOS Fullscreen Spaces & exclusive fullscreen games span the full monitor
            // width and height (including the menu-bar band, whereas maximized non-fullscreen
            // windows remain strictly shorter than screen height by >= 24pt).
            for &(sw, sh) in &screen_sizes {
                if bounds.size.width >= sw - 2.0 && bounds.size.height >= sh - 2.0 {
                    return true;
                }
            }
        }

        false
    }
}

impl ForegroundMonitor for MacForegroundMonitor {
    fn poll_foreground(&mut self) -> ForegroundApp {
        let workspace = NSWorkspace::sharedWorkspace();
        let Some(app) = workspace.frontmostApplication() else {
            return ForegroundApp::default();
        };

        let raw_pid = app.processIdentifier();
        let pid = u32::try_from(raw_pid).ok();
        let bundle_id = app.bundleIdentifier().map(|s| s.to_string());
        let app_name = app.localizedName().map(|s| s.to_string());
        let executable_name = app
            .executableURL()
            .and_then(|url| url.lastPathComponent())
            .map(|s| s.to_string());

        let is_fullscreen = self.detect_fullscreen_for_pid(raw_pid, bundle_id.as_deref());

        ForegroundApp {
            bundle_id,
            app_name,
            executable_name,
            is_fullscreen,
            pid,
        }
    }
}

/// Detects whether macOS preferred UI languages start with Chinese (`zh`).
pub fn detect_macos_language_is_zh() -> bool {
    let langs = NSLocale::preferredLanguages();
    if langs.is_empty() {
        return false;
    }
    let first = langs.objectAtIndex(0).to_string().to_ascii_lowercase();
    first.starts_with("zh")
}

fn cf_dict_get_i32(dict: &CFDictionary, key: &CFString) -> Option<i32> {
    let key_ptr: *const c_void = (key as *const CFString).cast();
    let val_ptr = unsafe { dict.value(key_ptr) };
    if val_ptr.is_null() {
        return None;
    }
    let num: &CFNumber = unsafe { &*(val_ptr.cast::<CFNumber>()) };
    let mut out: i32 = 0;
    let ok = unsafe {
        num.value(
            CFNumberType::SInt32Type,
            (&mut out as *mut i32).cast::<c_void>(),
        )
    };
    ok.then_some(out)
}

fn cf_dict_get_cgrect(dict: &CFDictionary, key: &CFString) -> Option<CGRect> {
    let key_ptr: *const c_void = (key as *const CFString).cast();
    let val_ptr = unsafe { dict.value(key_ptr) };
    if val_ptr.is_null() {
        return None;
    }
    let bounds_dict: &CFDictionary = unsafe { &*(val_ptr.cast::<CFDictionary>()) };
    let x = cf_dict_get_f64(bounds_dict, "X")?;
    let y = cf_dict_get_f64(bounds_dict, "Y")?;
    let w = cf_dict_get_f64(bounds_dict, "Width")?;
    let h = cf_dict_get_f64(bounds_dict, "Height")?;
    Some(CGRect::new(
        objc2_core_foundation::CGPoint::new(x, y),
        objc2_core_foundation::CGSize::new(w, h),
    ))
}

fn cf_dict_get_f64(dict: &CFDictionary, key_name: &str) -> Option<f64> {
    let key: CFRetained<CFString> = CFString::from_str(key_name);
    let key_ptr: *const c_void = ((&*key) as *const CFString).cast();
    let val_ptr = unsafe { dict.value(key_ptr) };
    if val_ptr.is_null() {
        return None;
    }
    let num: &CFNumber = unsafe { &*(val_ptr.cast::<CFNumber>()) };
    let mut out: f64 = 0.0;
    let ok = unsafe {
        num.value(
            CFNumberType::Float64Type,
            (&mut out as *mut f64).cast::<c_void>(),
        )
    };
    ok.then_some(out)
}

// Keep `ConcreteType` imported cleanly if needed by CF type queries.
const _: fn() = || {
    let _ = CFNumber::type_id;
};

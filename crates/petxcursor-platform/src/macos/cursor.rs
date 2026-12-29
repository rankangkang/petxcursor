use crate::{CursorController, PlatformError};
use objc2::rc::Retained;
use objc2::{msg_send, ClassType};
use objc2_app_kit::NSCursor;
use objc2_core_foundation::{
    kCFBooleanTrue, CFBoolean, CFRetained, CFString, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapInfo, CGColorSpace, CGContext, CGDisplayHideCursor,
    CGDisplayShowCursor, CGError, CGImageAlphaInfo, CGImageByteOrderInfo, CGMainDisplayID,
};
use objc2_foundation::MainThreadMarker;
use petxcursor_core::cursor_morph::{CursorKind, CursorShape};
use petxcursor_core::Vec2;
use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Once;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

const COMPANION_CURSOR_SAMPLE_INTERVAL: Duration = Duration::from_millis(64);
const REPLACE_CURSOR_SAMPLE_INTERVAL: Duration = Duration::from_millis(32);
const REHIDE_SETTLE_WINDOW: Duration = Duration::from_millis(80);
const REHIDE_OVERRIDE_RETRY_INTERVAL: Duration = Duration::from_millis(250);
const MAX_CURSOR_DIM: usize = 64;
const ALPHA_THRESHOLD: u8 = 96;

static MAC_CURSOR_HIDE_COUNT: AtomicU32 = AtomicU32::new(0);
static PANIC_HOOK_INSTALLED: Once = Once::new();
static CGS_IS_VISIBLE_FN: AtomicBool = AtomicBool::new(false);

type CgsMainConnectionIdFn = unsafe extern "C" fn() -> u32;
type CgsSetConnectionPropertyFn =
    unsafe extern "C" fn(u32, u32, *const c_void, *const c_void) -> i32;
type CgCursorIsVisibleFn = unsafe extern "C" fn() -> u32;
type CgsCurrentCursorSeedFn = unsafe extern "C" fn() -> i32;

#[derive(Clone, Copy)]
struct PrivateCgsSymbols {
    main_connection_id: CgsMainConnectionIdFn,
    set_connection_property: CgsSetConnectionPropertyFn,
    cursor_is_visible: CgCursorIsVisibleFn,
    current_cursor_seed: Option<CgsCurrentCursorSeedFn>,
}

impl PrivateCgsSymbols {
    /// Dynamically resolves the private CoreGraphics/SkyLight symbols required for background
    /// cursor hiding without hard-linking private frameworks. Returns `None` if any symbol is
    /// missing on a future macOS release so the app can degrade cleanly to Companion mode.
    fn resolve() -> Option<Self> {
        unsafe {
            let handle = libc::dlopen(std::ptr::null(), libc::RTLD_NOW);
            let lookup = |name: &[u8]| -> *mut c_void {
                let cname = name.as_ptr().cast::<c_char>();
                if !handle.is_null() {
                    let sym = libc::dlsym(handle, cname);
                    if !sym.is_null() {
                        return sym;
                    }
                }
                libc::dlsym(libc::RTLD_DEFAULT, cname)
            };

            let p_conn = lookup(b"CGSMainConnectionID\0");
            let p_prop = lookup(b"CGSSetConnectionProperty\0");
            let p_vis = lookup(b"CGCursorIsVisible\0");
            let p_seed = lookup(b"CGSCurrentCursorSeed\0");

            if !handle.is_null() {
                libc::dlclose(handle);
            }

            if p_conn.is_null() || p_prop.is_null() || p_vis.is_null() {
                warn!(
                    has_main_connection_id = !p_conn.is_null(),
                    has_set_connection_property = !p_prop.is_null(),
                    has_cursor_is_visible = !p_vis.is_null(),
                    "macOS private CGS cursor symbols unavailable; cursor replacement will degrade to Companion mode"
                );
                return None;
            }

            CGS_IS_VISIBLE_FN.store(true, Ordering::SeqCst);
            Some(Self {
                main_connection_id: std::mem::transmute::<*mut c_void, CgsMainConnectionIdFn>(
                    p_conn,
                ),
                set_connection_property: std::mem::transmute::<
                    *mut c_void,
                    CgsSetConnectionPropertyFn,
                >(p_prop),
                cursor_is_visible: std::mem::transmute::<*mut c_void, CgCursorIsVisibleFn>(p_vis),
                current_cursor_seed: if p_seed.is_null() {
                    None
                } else {
                    Some(std::mem::transmute::<*mut c_void, CgsCurrentCursorSeedFn>(
                        p_seed,
                    ))
                },
            })
        }
    }

    fn set_sets_cursor_in_background(&self, enabled: bool) -> Result<(), PlatformError> {
        let key = CFString::from_static_str("SetsCursorInBackground");
        let val_opt = unsafe {
            if enabled {
                kCFBooleanTrue
            } else {
                objc2_core_foundation::kCFBooleanFalse
            }
        };
        let val = val_opt.ok_or_else(|| {
            PlatformError::OsFailure("CoreFoundation kCFBoolean constant is null".into())
        })?;

        let cid = unsafe { (self.main_connection_id)() };
        let key_ptr: *const c_void = (&*key as *const CFString).cast();
        let val_ptr: *const c_void = (val as *const CFBoolean).cast();
        let err = unsafe { (self.set_connection_property)(cid, cid, key_ptr, val_ptr) };
        if err != CGError::Success.0 {
            return Err(PlatformError::OsFailure(format!(
                "CGSSetConnectionProperty(SetsCursorInBackground={enabled}) failed with CGError({err})"
            )));
        }
        Ok(())
    }

    fn is_cursor_visible(&self) -> bool {
        unsafe { (self.cursor_is_visible)() != 0 }
    }

    fn current_cursor_seed(&self) -> Option<i32> {
        self.current_cursor_seed.map(|seed| unsafe { seed() })
    }
}

/// Emergency global cursor restore callable from lifecycle notifications, `Drop`, signal teardown,
/// or panic hooks. Always balances every `CGDisplayHideCursor` call made by this process.
pub fn emergency_restore_system_cursor() {
    let count = MAC_CURSOR_HIDE_COUNT.swap(0, Ordering::SeqCst);
    if count == 0 {
        return;
    }
    let display = CGMainDisplayID();
    for _ in 0..count {
        let _ = CGDisplayShowCursor(display);
    }
}

fn install_panic_restore_hook() {
    PANIC_HOOK_INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            emergency_restore_system_cursor();
            previous(info);
        }));
    });
}

/// macOS system cursor controller supporting optional background cursor hiding via dynamically
/// loaded `SetsCursorInBackground` + `CGDisplayHideCursor` and live `NSCursor.currentSystemCursor`
/// bitmap/hotspot silhouette extraction.
pub struct MacCursorController {
    symbols: Option<PrivateCgsSymbols>,
    hidden: bool,
    ever_confirmed_hidden: bool,
    external_cursor_override: bool,
    hidden_since: Option<Instant>,
    rehide_failures: u8,
    last_sample: Option<Instant>,
    last_cursor_seed: Option<i32>,
    last_bitmap_hash: u64,
    current_kind: CursorKind,
    current_shape: Option<CursorShape>,
    standard_hashes: HashMap<u64, CursorKind>,
    standard_cursors: Vec<(Retained<NSCursor>, CursorKind)>,
    last_cursor: Option<Retained<NSCursor>>,
    last_image_ptr: usize,
    last_hotspot: (f64, f64),
    last_size: (f64, f64),
    color_space: Option<CFRetained<CGColorSpace>>,
    rgba_scratch: Vec<u8>,
    alpha_scratch: Vec<u8>,
    core_scratch: Vec<u8>,
}

struct CursorBitmapSample {
    hash: u64,
    width: u32,
    height: u32,
    hotspot: Vec2,
    raw_hotspot: (f64, f64),
    size: (f64, f64),
    image_ptr: usize,
    use_dark_core: bool,
}

impl MacCursorController {
    pub fn new() -> Self {
        install_panic_restore_hook();
        let symbols = PrivateCgsSymbols::resolve();
        if symbols.is_some() {
            info!("resolved macOS CGS symbols for optional cursor replacement mode");
        }

        let mut ctrl = Self {
            symbols,
            hidden: false,
            ever_confirmed_hidden: false,
            external_cursor_override: false,
            hidden_since: None,
            rehide_failures: 0,
            last_sample: None,
            last_cursor_seed: None,
            last_bitmap_hash: 0,
            current_kind: CursorKind::Arrow,
            current_shape: None,
            standard_hashes: HashMap::new(),
            standard_cursors: Vec::new(),
            last_cursor: None,
            last_image_ptr: 0,
            last_hotspot: (0.0, 0.0),
            last_size: (0.0, 0.0),
            color_space: CGColorSpace::new_device_rgb(),
            rgba_scratch: Vec::with_capacity(MAX_CURSOR_DIM * MAX_CURSOR_DIM * 4),
            alpha_scratch: Vec::with_capacity(MAX_CURSOR_DIM * MAX_CURSOR_DIM),
            core_scratch: Vec::with_capacity(MAX_CURSOR_DIM * MAX_CURSOR_DIM),
        };
        ctrl.populate_standard_cursor_hashes();
        ctrl
    }

    fn populate_standard_cursor_hashes(&mut self) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let cls = NSCursor::class();
        let standards: [(Option<Retained<NSCursor>>, CursorKind); 14] = unsafe {
            [
                (msg_send![cls, arrowCursor], CursorKind::Arrow),
                (msg_send![cls, IBeamCursor], CursorKind::IBeam),
                (
                    msg_send![cls, IBeamCursorForVerticalLayout],
                    CursorKind::IBeam,
                ),
                (msg_send![cls, pointingHandCursor], CursorKind::PointingHand),
                (msg_send![cls, openHandCursor], CursorKind::PointingHand),
                (msg_send![cls, closedHandCursor], CursorKind::PointingHand),
                (msg_send![cls, crosshairCursor], CursorKind::Crosshair),
                (msg_send![cls, resizeUpDownCursor], CursorKind::ResizeNS),
                (msg_send![cls, resizeUpCursor], CursorKind::ResizeNS),
                (msg_send![cls, resizeDownCursor], CursorKind::ResizeNS),
                (msg_send![cls, resizeLeftRightCursor], CursorKind::ResizeEW),
                (msg_send![cls, resizeLeftCursor], CursorKind::ResizeEW),
                (msg_send![cls, resizeRightCursor], CursorKind::ResizeEW),
                (
                    msg_send![cls, operationNotAllowedCursor],
                    CursorKind::NotAllowed,
                ),
            ]
        };

        for (cursor_opt, kind) in standards {
            if let Some(cursor) = cursor_opt {
                if let Some(sample) = self.extract_cursor_bitmap(&cursor) {
                    self.standard_hashes.entry(sample.hash).or_insert(kind);
                }
                self.standard_cursors.push((cursor, kind));
            }
        }
        debug!(
            standard_cursor_hashes = self.standard_hashes.len(),
            standard_cursors = self.standard_cursors.len(),
            "indexed standard macOS NSCursor silhouettes"
        );
    }

    /// Samples `NSCursor.currentSystemCursor` immediately (bypassing the poll throttle).
    pub fn sample_now(&mut self) {
        self.last_sample = Some(Instant::now());
        if let Some(seed) = self
            .symbols
            .and_then(|symbols| symbols.current_cursor_seed())
        {
            if self.last_cursor_seed == Some(seed) {
                return;
            }
            self.last_cursor_seed = Some(seed);
        }
        let cls = NSCursor::class();
        let cursor: Option<Retained<NSCursor>> = unsafe {
            let sys: Option<Retained<NSCursor>> = msg_send![cls, currentSystemCursor];
            sys.or_else(|| msg_send![cls, currentCursor])
        };
        let Some(cursor) = cursor else {
            return;
        };

        if self
            .last_cursor
            .as_ref()
            .is_some_and(|last| std::ptr::eq(&*cursor, &**last) || PartialEq::eq(&*cursor, &**last))
        {
            return;
        }

        let matched_standard = self.standard_cursors.iter().find_map(|(standard, kind)| {
            (std::ptr::eq(&*cursor, &**standard) || PartialEq::eq(&*cursor, &**standard))
                .then_some(*kind)
        });
        if let Some(kind) = matched_standard {
            self.last_cursor = Some(cursor);
            self.current_kind = kind;
            self.current_shape = None;
            self.last_bitmap_hash = 0;
            self.last_image_ptr = 0;
            self.last_hotspot = (0.0, 0.0);
            self.last_size = (0.0, 0.0);
            return;
        }

        let image = cursor.image();
        let size = image.size();
        let hs = cursor.hotSpot();
        let image_ptr = Retained::as_ptr(&image) as usize;
        if self.last_image_ptr != 0
            && image_ptr == self.last_image_ptr
            && (hs.x, hs.y) == self.last_hotspot
            && (size.width, size.height) == self.last_size
        {
            self.last_cursor = Some(cursor);
            return;
        }

        let Some(sample) = self.extract_cursor_bitmap(&cursor) else {
            return;
        };
        if self.last_bitmap_hash != 0 && sample.hash == self.last_bitmap_hash {
            self.last_cursor = Some(cursor);
            self.last_image_ptr = sample.image_ptr;
            self.last_hotspot = sample.raw_hotspot;
            self.last_size = sample.size;
            return;
        }

        let kind = if let Some(&kind) = self.standard_hashes.get(&sample.hash) {
            self.current_shape = None;
            kind
        } else {
            let shape = self.build_cursor_shape(&sample);
            let kind = shape.classify_kind();
            self.current_shape = Some(shape);
            kind
        };

        self.last_bitmap_hash = sample.hash;
        self.current_kind = kind;
        self.last_cursor = Some(cursor);
        self.last_image_ptr = sample.image_ptr;
        self.last_hotspot = sample.raw_hotspot;
        self.last_size = sample.size;
    }

    fn extract_cursor_bitmap(&mut self, cursor: &NSCursor) -> Option<CursorBitmapSample> {
        let image = cursor.image();
        let size = image.size();
        if !size.width.is_finite()
            || !size.height.is_finite()
            || size.width < 1.0
            || size.height < 1.0
        {
            return None;
        }

        let logical_w = (size.width.round() as usize).clamp(1, MAX_CURSOR_DIM);
        let logical_h = (size.height.round() as usize).clamp(1, MAX_CURSOR_DIM);
        let image_ptr = Retained::as_ptr(&image) as usize;

        let cg_image = unsafe {
            image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None)
        }?;

        let byte_len = logical_w * logical_h * 4;
        self.rgba_scratch.clear();
        self.rgba_scratch.resize(byte_len, 0);

        let color_space = self.color_space.as_ref()?;
        let bitmap_info = CGBitmapInfo(
            CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0,
        );

        let ctx = unsafe {
            CGBitmapContextCreate(
                self.rgba_scratch.as_mut_ptr().cast::<c_void>(),
                logical_w,
                logical_h,
                8,
                logical_w * 4,
                Some(color_space),
                bitmap_info.0,
            )
        }?;

        let rect = CGRect::new(
            CGPoint::new(0.0, 0.0),
            CGSize::new(logical_w as f64, logical_h as f64),
        );
        CGContext::draw_image(Some(&ctx), rect, Some(&cg_image));

        self.alpha_scratch.clear();
        self.alpha_scratch.reserve(logical_w * logical_h);
        self.core_scratch.clear();
        self.core_scratch.reserve(logical_w * logical_h);
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        hash = fnv1a_step(hash, logical_w as u64);
        hash = fnv1a_step(hash, logical_h as u64);

        let hs = cursor.hotSpot();
        let hx = if hs.x.is_finite() {
            (hs.x as f32).clamp(0.0, logical_w as f32)
        } else {
            0.0
        };
        let hy = if hs.y.is_finite() {
            (hs.y as f32).clamp(0.0, logical_h as f32)
        } else {
            0.0
        };
        hash = fnv1a_step(hash, (hx * 10.0).round() as i64 as u64);
        hash = fnv1a_step(hash, (hy * 10.0).round() as i64 as u64);

        let mut dark_core_pixels = 0usize;
        for px in self.rgba_scratch.as_chunks::<4>().0 {
            let a = px[3];
            self.alpha_scratch.push(a);
            // Standard macOS NSCursor bitmaps include a baked-in white outline around the dark
            // inner silhouette. Extract the dark core so our renderer draws one clean white halo
            // instead of thickening the cursor by double-outlining it.
            let is_opaque = a >= ALPHA_THRESHOLD;
            let luma_prem = (px[0] as u32) * 299 + (px[1] as u32) * 587 + (px[2] as u32) * 114;
            let is_dark_core = is_opaque && (luma_prem * 255 < (a as u32) * 145_000);
            if is_dark_core {
                dark_core_pixels += 1;
                self.core_scratch.push(255);
            } else {
                self.core_scratch.push(0);
            }
            let bits = u64::from(is_opaque) | (u64::from(is_dark_core) << 1);
            hash = fnv1a_step(hash, bits);
        }

        Some(CursorBitmapSample {
            hash,
            width: logical_w as u32,
            height: logical_h as u32,
            hotspot: Vec2::new(hx, hy),
            raw_hotspot: (hs.x, hs.y),
            size: (size.width, size.height),
            image_ptr,
            use_dark_core: dark_core_pixels >= 6,
        })
    }

    fn build_cursor_shape(&self, sample: &CursorBitmapSample) -> CursorShape {
        let mask = if sample.use_dark_core {
            &self.core_scratch
        } else {
            &self.alpha_scratch
        };
        CursorShape::from_alpha_bitmap(
            sample.width,
            sample.height,
            sample.hotspot,
            mask,
            ALPHA_THRESHOLD,
        )
    }
}

impl Default for MacCursorController {
    fn default() -> Self {
        Self::new()
    }
}

impl CursorController for MacCursorController {
    fn supports_hide(&self) -> bool {
        self.symbols.is_some()
    }

    fn hide_system_cursor(&mut self) -> Result<(), PlatformError> {
        let syms = self.symbols.ok_or(PlatformError::Unsupported(
            "macOS private CGS cursor symbols are unavailable on this OS build",
        ))?;

        if self.hidden {
            return Ok(());
        }

        syms.set_sets_cursor_in_background(true)?;

        let display = CGMainDisplayID();
        let err = CGDisplayHideCursor(display);
        if err != CGError::Success {
            return Err(PlatformError::OsFailure(format!(
                "CGDisplayHideCursor failed with CGError({})",
                err.0
            )));
        }

        MAC_CURSOR_HIDE_COUNT.fetch_add(1, Ordering::SeqCst);
        self.hidden = true;
        self.external_cursor_override = false;
        self.hidden_since = Some(Instant::now());
        self.rehide_failures = 0;
        self.last_cursor_seed = None;
        self.sample_now();
        let visible_after_hide = syms.is_cursor_visible();
        if !visible_after_hide {
            self.ever_confirmed_hidden = true;
        }
        info!(
            cursor_visible_after_hide = visible_after_hide,
            "enabled macOS system cursor hiding (SetsCursorInBackground=true)"
        );
        Ok(())
    }

    fn restore_system_cursor(&mut self) -> Result<(), PlatformError> {
        let display = CGMainDisplayID();
        let tracked = MAC_CURSOR_HIDE_COUNT.swap(0, Ordering::SeqCst);
        for _ in 0..tracked {
            let _ = CGDisplayShowCursor(display);
        }

        // Guard against any hide-counter drift: verify with CGCursorIsVisible when available.
        if let Some(syms) = self.symbols {
            let mut extra = 0u8;
            while !syms.is_cursor_visible() && extra < 8 {
                let _ = CGDisplayShowCursor(display);
                extra += 1;
            }
            let _ = syms.set_sets_cursor_in_background(false);
        }

        if self.hidden || tracked > 0 {
            info!("restored macOS native system cursor");
        }
        self.hidden = false;
        self.external_cursor_override = false;
        self.hidden_since = None;
        self.rehide_failures = 0;
        self.last_cursor_seed = None;
        Ok(())
    }

    fn is_system_cursor_hidden(&self) -> bool {
        self.hidden
    }

    fn is_native_cursor_showing(&self) -> bool {
        !self.external_cursor_override
    }

    fn poll_cursor_state(&mut self) {
        if let Some(seed) = self
            .symbols
            .and_then(|symbols| symbols.current_cursor_seed())
        {
            if self.last_cursor_seed == Some(seed) {
                return;
            }
            self.sample_now();
            return;
        }
        let interval = if self.hidden {
            REPLACE_CURSOR_SAMPLE_INTERVAL
        } else {
            COMPANION_CURSOR_SAMPLE_INTERVAL
        };
        let should_sample = self.last_sample.is_none_or(|t| t.elapsed() >= interval);
        if should_sample {
            self.sample_now();
        }
    }

    fn ensure_hidden_state(&mut self) -> Result<(), PlatformError> {
        if !self.hidden {
            return Ok(());
        }
        let Some(syms) = self.symbols else {
            self.hidden = false;
            return Err(PlatformError::Unsupported(
                "macOS CGS symbols unavailable during replace mode",
            ));
        };

        // Allow a short settle window after hide (or slower retry while WindowServer is
        // temporarily overriding cursor visibility, e.g. menu bar / secure text field / Spaces).
        let retry_interval = if self.external_cursor_override {
            REHIDE_OVERRIDE_RETRY_INTERVAL
        } else {
            REHIDE_SETTLE_WINDOW
        };
        if self
            .hidden_since
            .is_some_and(|t| t.elapsed() < retry_interval)
        {
            return Ok(());
        }

        if syms.is_cursor_visible() {
            // Another app, menu bar dropdown, secure input, or Space transition may have
            // temporarily revealed the native cursor. Re-assert background hiding cleanly
            // without letting MAC_CURSOR_HIDE_COUNT grow unboundedly.
            if let Err(err) = syms.set_sets_cursor_in_background(true) {
                self.rehide_failures = self.rehide_failures.saturating_add(1);
                if self.rehide_failures >= 3 {
                    let _ = self.restore_system_cursor();
                    return Err(err);
                }
                return Ok(());
            }
            let display = CGMainDisplayID();
            let prev = MAC_CURSOR_HIDE_COUNT.swap(0, Ordering::SeqCst);
            for _ in 0..prev {
                let _ = CGDisplayShowCursor(display);
            }
            let err = CGDisplayHideCursor(display);
            if err == CGError::Success {
                MAC_CURSOR_HIDE_COUNT.fetch_add(1, Ordering::SeqCst);
                self.hidden_since = Some(Instant::now());
            }
            if syms.is_cursor_visible() {
                if self.ever_confirmed_hidden {
                    // Background hiding is proven supported on this host; WindowServer is merely
                    // holding the cursor visible transiently. Pause self-drawn cursor overlay
                    // instead of permanently degrading Replace mode and overwriting user config.
                    if !self.external_cursor_override {
                        debug!("macOS WindowServer temporarily forced native cursor visible; pausing custom pointer until it yields");
                    }
                    self.external_cursor_override = true;
                    self.rehide_failures = 0;
                } else {
                    self.rehide_failures = self.rehide_failures.saturating_add(1);
                    if self.rehide_failures >= 5 {
                        let _ = self.restore_system_cursor();
                        return Err(PlatformError::OsFailure(
                            "macOS WindowServer refused to keep system cursor hidden (CGCursorIsVisible remained true)".into(),
                        ));
                    }
                }
            } else {
                self.ever_confirmed_hidden = true;
                self.external_cursor_override = false;
                self.rehide_failures = 0;
            }
        } else {
            self.ever_confirmed_hidden = true;
            self.external_cursor_override = false;
            self.rehide_failures = 0;
        }

        Ok(())
    }

    fn current_cursor_kind(&self) -> CursorKind {
        self.current_kind
    }

    fn capture_current_cursor_shape(&self) -> Option<CursorShape> {
        self.current_shape.clone()
    }
}

impl Drop for MacCursorController {
    fn drop(&mut self) {
        let _ = self.restore_system_cursor();
    }
}

#[inline]
fn fnv1a_step(hash: u64, value: u64) -> u64 {
    (hash ^ value).wrapping_mul(0x0000_0100_0000_01b3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_cgs_symbols_resolve_and_controller_restores_safely() {
        let mut ctrl = MacCursorController::new();
        // Emergency restore must always be safe and idempotent even when not hidden.
        emergency_restore_system_cursor();
        ctrl.restore_system_cursor().expect("idempotent restore");
        assert!(!ctrl.is_system_cursor_hidden());
        assert_eq!(ctrl.current_cursor_kind(), CursorKind::Arrow);
    }
}

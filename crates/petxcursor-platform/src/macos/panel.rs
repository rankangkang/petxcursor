use crate::coords::logical_rect_to_cocoa;
use crate::{PlatformError, PlatformOverlay};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSResponder, NSScreen, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFData, CFDictionary, CFNumber, CFRetained, CFString};
use objc2_core_graphics::{
    kCGColorSpaceSRGB, CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage,
    CGImageAlphaInfo, CGImageByteOrderInfo, CGWindowLevelForKey, CGWindowLevelKey,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSPoint, NSRect, NSSize};
use objc2_io_surface::{
    kIOSurfaceAllocSize, kIOSurfaceBytesPerElement, kIOSurfaceBytesPerRow, kIOSurfaceHeight,
    kIOSurfacePixelFormat, kIOSurfaceWidth, IOSurfaceLockOptions, IOSurfaceRef,
};
use objc2_quartz_core::{CALayer, CATransaction};
use petxcursor_core::Vec2;

define_class!(
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PetxcursorOverlayPanel"]
    struct PetOverlayPanel;

    impl PetOverlayPanel {
        /// Allow the floating cat window to position freely over the menu bar, dock, and screen edges.
        #[unsafe(method(constrainFrameRect:toScreen:))]
        fn constrain_frame_rect_to_screen(
            &self,
            frame_rect: NSRect,
            _screen: Option<&NSScreen>,
        ) -> NSRect {
            frame_rect
        }

        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key_window(&self) -> bool {
            false
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main_window(&self) -> bool {
            false
        }
    }
);

/// Transparent, click-through, non-activating macOS `NSPanel` overlay backed by `IOSurface`
/// frames, with a `CGImage` fallback when surface allocation fails.
pub struct MacOverlay {
    mtm: MainThreadMarker,
    panel: Retained<PetOverlayPanel>,
    layer: Retained<CALayer>,
    color_space: CFRetained<CGColorSpace>,
    surfaces: Vec<CFRetained<IOSurfaceRef>>,
    surface_size: (usize, usize),
    surface_index: usize,
    bgra_scratch: Vec<u8>,
    visible: bool,
    last_frame_rect: Option<NSRect>,
    primary_height: f64,
    last_dpi_scale: f64,
    on_active_space: bool,
}

impl MacOverlay {
    pub fn new(mtm: MainThreadMarker) -> Result<Self, PlatformError> {
        Self::new_with_level_offset(mtm, 0)
    }

    pub fn new_cursor_overlay(mtm: MainThreadMarker) -> Result<Self, PlatformError> {
        Self::new_with_level_offset(mtm, 1)
    }

    fn new_with_level_offset(
        mtm: MainThreadMarker,
        level_offset: isize,
    ) -> Result<Self, PlatformError> {
        let initial_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(160.0, 160.0));
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;

        let panel: Retained<PetOverlayPanel> = unsafe {
            msg_send![
                mtm.alloc::<PetOverlayPanel>(),
                initWithContentRect: initial_rect,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };

        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setIgnoresMouseEvents(true);
        panel.setHidesOnDeactivate(false);
        panel.setMovable(false);
        panel.setCanHide(false);
        // SAFETY: `Retained<PetOverlayPanel>` manages retain/release under ARC; disabling
        // `releasedWhenClosed` prevents double-free when `close()` runs in `Drop`.
        unsafe { panel.setReleasedWhenClosed(false) };

        let overlay_level =
            CGWindowLevelForKey(CGWindowLevelKey::OverlayWindowLevelKey) as isize + level_offset;
        panel.setLevel(overlay_level);

        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle
                | NSWindowCollectionBehavior::Stationary,
        );

        let content_view = NSView::initWithFrame(mtm.alloc::<NSView>(), initial_rect);
        content_view.setWantsLayer(true);
        panel.setContentView(Some(&content_view));

        let layer = content_view.layer().ok_or_else(|| {
            PlatformError::OsFailure("failed to obtain CALayer for overlay view".into())
        })?;
        layer.setOpaque(false);

        let color_space =
            CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).ok_or_else(|| {
                PlatformError::OsFailure(
                    "CGColorSpaceCreateWithName(kCGColorSpaceSRGB) returned null".into(),
                )
            })?;
        let primary_height = Self::query_primary_screen_height(mtm);
        let on_active_space = panel.isOnActiveSpace();

        Ok(Self {
            mtm,
            panel,
            layer,
            color_space,
            surfaces: Vec::new(),
            surface_size: (0, 0),
            surface_index: 0,
            bgra_scratch: Vec::new(),
            visible: false,
            last_frame_rect: None,
            primary_height,
            last_dpi_scale: 0.0,
            on_active_space,
        })
    }

    fn query_primary_screen_height(mtm: MainThreadMarker) -> f64 {
        let screens = NSScreen::screens(mtm);
        if screens.is_empty() {
            return 1080.0;
        }
        screens.objectAtIndex(0).frame().size.height
    }

    /// Refreshes the cached primary display height after a screen-parameter change.
    pub fn refresh_monitors(&mut self) {
        self.primary_height = Self::query_primary_screen_height(self.mtm);
    }

    fn ensure_surfaces(&mut self, phys_w: usize, phys_h: usize) -> bool {
        if self.surface_size != (phys_w, phys_h) {
            self.surfaces.clear();
            self.surface_index = 0;
            self.surface_size = (phys_w, phys_h);
            for _ in 0..3 {
                let Some(surface) = create_bgra_surface(phys_w, phys_h) else {
                    self.surfaces.clear();
                    break;
                };
                self.surfaces.push(surface);
            }
        }
        self.surfaces.len() == 3
    }
}

impl PlatformOverlay for MacOverlay {
    fn show(&mut self) -> Result<(), PlatformError> {
        self.panel.orderFrontRegardless();
        self.visible = true;
        self.on_active_space = self.panel.isOnActiveSpace();
        Ok(())
    }

    fn hide(&mut self) -> Result<(), PlatformError> {
        self.panel.orderOut(None);
        self.visible = false;
        Ok(())
    }

    fn is_visible(&self) -> bool {
        self.visible
    }

    fn is_on_active_space(&self) -> bool {
        self.on_active_space
    }

    fn refresh_monitors(&mut self) {
        MacOverlay::refresh_monitors(self);
    }

    fn refresh_active_space(&mut self) {
        self.on_active_space = self.panel.isOnActiveSpace();
    }

    fn reassert_topmost(&mut self) {
        if self.visible {
            self.panel.orderFrontRegardless();
        }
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
        let phys_w = ((logical_size.0 as f32) * safe_dpi).round().max(1.0) as usize;
        let phys_h = ((logical_size.1 as f32) * safe_dpi).round().max(1.0) as usize;
        let expected = phys_w.saturating_mul(phys_h).saturating_mul(4);
        if premul_rgba.len() != expected {
            return Err(PlatformError::InvalidFrameBuffer {
                expected,
                actual: premul_rgba.len(),
            });
        }

        let (cx, cy, cw, ch) =
            logical_rect_to_cocoa(screen_origin, logical_size, self.primary_height);
        let next_rect = NSRect::new(NSPoint::new(cx, cy), NSSize::new(cw, ch));

        let mut surface_idx: Option<usize> = None;
        if self.ensure_surfaces(phys_w, phys_h) {
            let index = self.surface_index;
            self.surface_index = (index + 1) % self.surfaces.len();
            let surface = &self.surfaces[index];
            let lock_options = IOSurfaceLockOptions::empty();
            if unsafe { surface.lock(lock_options, std::ptr::null_mut()) } == 0 {
                let base = surface.base_address().as_ptr().cast::<u8>();
                let alloc_size = surface.alloc_size();
                // SAFETY: the locked surface owns `alloc_size` writable bytes until unlock.
                let dst = unsafe { std::slice::from_raw_parts_mut(base, alloc_size) };
                let copied =
                    swizzle_rgba_to_bgra(premul_rgba, dst, phys_w * 4, surface.bytes_per_row());
                let _ = unsafe { surface.unlock(lock_options, std::ptr::null_mut()) };
                if copied {
                    surface_idx = Some(index);
                }
            }
        }

        let fallback_image = if surface_idx.is_none() {
            self.bgra_scratch.resize(premul_rgba.len(), 0);
            let copied =
                swizzle_rgba_to_bgra(premul_rgba, &mut self.bgra_scratch, phys_w * 4, phys_w * 4);
            debug_assert!(copied);

            let cf_data = CFData::from_bytes(&self.bgra_scratch);
            let provider = CGDataProvider::with_cf_data(Some(&cf_data)).ok_or_else(|| {
                PlatformError::OsFailure("CGDataProviderCreateWithCFData failed".into())
            })?;
            let bitmap_info = CGBitmapInfo(
                CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
            );
            let cg_image = unsafe {
                CGImage::new(
                    phys_w,
                    phys_h,
                    8,
                    32,
                    phys_w * 4,
                    Some(&self.color_space),
                    bitmap_info,
                    Some(&provider),
                    std::ptr::null(),
                    false,
                    CGColorRenderingIntent::RenderingIntentDefault,
                )
            }
            .ok_or_else(|| PlatformError::OsFailure("CGImageCreate returned null".into()))?;
            Some(cg_image)
        } else {
            None
        };

        CATransaction::begin();
        CATransaction::setDisableActions(true);

        if self.last_frame_rect != Some(next_rect) {
            let same_size = self.last_frame_rect.is_some_and(|prev| {
                (prev.size.width - next_rect.size.width).abs() < 0.5
                    && (prev.size.height - next_rect.size.height).abs() < 0.5
            });
            if same_size {
                self.panel.setFrameOrigin(next_rect.origin);
            } else {
                self.panel.setFrame_display(next_rect, false);
            }
            self.last_frame_rect = Some(next_rect);
        }

        let scale = safe_dpi as f64;
        if (self.last_dpi_scale - scale).abs() > 1e-4 {
            self.layer.setContentsScale(scale);
            self.last_dpi_scale = scale;
        }

        if let Some(index) = surface_idx {
            let surface = &self.surfaces[index];
            unsafe {
                let contents_obj: &AnyObject =
                    &*(CFRetained::as_ptr(surface).as_ptr().cast::<AnyObject>());
                self.layer.setContents(Some(contents_obj));
            }
        } else if let Some(cg_image) = fallback_image {
            unsafe {
                let contents_obj: &AnyObject =
                    &*(CFRetained::as_ptr(&cg_image).as_ptr().cast::<AnyObject>());
                self.layer.setContents(Some(contents_obj));
            }
        }

        CATransaction::commit();
        Ok(())
    }
}

impl Drop for MacOverlay {
    fn drop(&mut self) {
        self.panel.orderOut(None);
        self.panel.close();
    }
}

fn create_bgra_surface(phys_w: usize, phys_h: usize) -> Option<CFRetained<IOSurfaceRef>> {
    let bytes_per_row = phys_w.checked_mul(4)?.checked_add(63)? & !63usize;
    let alloc_size = bytes_per_row.checked_mul(phys_h)?;
    let width = CFNumber::new_isize(isize::try_from(phys_w).ok()?);
    let height = CFNumber::new_isize(isize::try_from(phys_h).ok()?);
    let bytes_per_element = CFNumber::new_isize(4);
    let row_stride = CFNumber::new_isize(isize::try_from(bytes_per_row).ok()?);
    let allocation = CFNumber::new_isize(isize::try_from(alloc_size).ok()?);
    let pixel_format = CFNumber::new_i32(0x4247_5241);

    let keys: [&CFString; 6] = unsafe {
        [
            kIOSurfaceWidth,
            kIOSurfaceHeight,
            kIOSurfaceBytesPerElement,
            kIOSurfaceBytesPerRow,
            kIOSurfaceAllocSize,
            kIOSurfacePixelFormat,
        ]
    };
    let values: [&CFNumber; 6] = [
        &width,
        &height,
        &bytes_per_element,
        &row_stride,
        &allocation,
        &pixel_format,
    ];
    let properties = CFDictionary::<CFString, CFNumber>::from_slices(&keys, &values);
    unsafe { IOSurfaceRef::new(properties.as_opaque()) }
}

fn swizzle_rgba_to_bgra(src: &[u8], dst: &mut [u8], row_bytes: usize, stride: usize) -> bool {
    if row_bytes == 0
        || !row_bytes.is_multiple_of(4)
        || stride < row_bytes
        || !src.len().is_multiple_of(row_bytes)
    {
        return false;
    }
    let rows = src.len() / row_bytes;
    if dst.len() < rows.saturating_mul(stride) {
        return false;
    }
    for (src_row, dst_row) in src.chunks_exact(row_bytes).zip(dst.chunks_mut(stride)) {
        for (src_px, dst_px) in src_row
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_row[..row_bytes].as_chunks_mut::<4>().0.iter_mut())
        {
            *dst_px = [src_px[2], src_px[1], src_px[0], src_px[3]];
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::swizzle_rgba_to_bgra;

    #[test]
    fn swizzles_rgba_rows_into_padded_bgra_stride() {
        let src = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let mut dst = [0u8; 40];
        assert!(swizzle_rgba_to_bgra(&src, &mut dst, 8, 20));
        assert_eq!(&dst[..8], &[3, 2, 1, 4, 7, 6, 5, 8]);
        assert_eq!(&dst[8..20], &[0u8; 12]);
        assert_eq!(&dst[20..28], &[11, 10, 9, 12, 15, 14, 13, 16]);
        assert_eq!(&dst[28..40], &[0u8; 12]);
        assert!(!swizzle_rgba_to_bgra(&src, &mut dst, 8, 4));
    }
}

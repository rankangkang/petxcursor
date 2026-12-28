use crate::coords::logical_rect_to_cocoa;
use crate::{PlatformError, PlatformOverlay};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSColor, NSPanel, NSResponder, NSScreen, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFData, CFRetained};
use objc2_core_graphics::{
    CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo,
    CGImageByteOrderInfo, CGWindowLevelForKey, CGWindowLevelKey,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSPoint, NSRect, NSSize};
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

/// Transparent, click-through, non-activating macOS `NSPanel` overlay backed directly by `CALayer` + `CGImage`.
pub struct MacOverlay {
    mtm: MainThreadMarker,
    panel: Retained<PetOverlayPanel>,
    layer: Retained<CALayer>,
    color_space: CFRetained<CGColorSpace>,
    visible: bool,
    last_frame_rect: Option<NSRect>,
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

        let color_space = CGColorSpace::new_device_rgb().ok_or_else(|| {
            PlatformError::OsFailure("CGColorSpaceCreateDeviceRGB returned null".into())
        })?;

        Ok(Self {
            mtm,
            panel,
            layer,
            color_space,
            visible: false,
            last_frame_rect: None,
        })
    }

    fn primary_screen_height(&self) -> f64 {
        let screens = NSScreen::screens(self.mtm);
        if screens.is_empty() {
            return 1080.0;
        }
        screens.objectAtIndex(0).frame().size.height
    }
}

impl PlatformOverlay for MacOverlay {
    fn show(&mut self) -> Result<(), PlatformError> {
        self.panel.orderFrontRegardless();
        self.visible = true;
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
        self.panel.isOnActiveSpace()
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

        let cf_data = CFData::from_bytes(premul_rgba);
        let provider = CGDataProvider::with_cf_data(Some(&cf_data)).ok_or_else(|| {
            PlatformError::OsFailure("CGDataProviderCreateWithCFData failed".into())
        })?;

        // `tiny-skia` produces premultiplied RGBA8 ([R, G, B, A] byte order).
        let bitmap_info = CGBitmapInfo(
            CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0,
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

        let primary_height = self.primary_screen_height();
        let (cx, cy, cw, ch) = logical_rect_to_cocoa(screen_origin, logical_size, primary_height);
        let next_rect = NSRect::new(NSPoint::new(cx, cy), NSSize::new(cw, ch));

        CATransaction::begin();
        CATransaction::setDisableActions(true);

        if self.last_frame_rect != Some(next_rect) {
            self.panel.setFrame_display(next_rect, false);
            self.last_frame_rect = Some(next_rect);
        }

        self.layer.setContentsScale(safe_dpi as f64);
        unsafe {
            let contents_obj: &AnyObject =
                &*(CFRetained::as_ptr(&cg_image).as_ptr().cast::<AnyObject>());
            self.layer.setContents(Some(contents_obj));
        }

        CATransaction::commit();

        if self.visible {
            self.panel.orderFrontRegardless();
        }
        Ok(())
    }
}

impl Drop for MacOverlay {
    fn drop(&mut self) {
        self.panel.orderOut(None);
        self.panel.close();
    }
}

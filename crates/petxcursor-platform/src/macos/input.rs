use crate::coords::{cocoa_point_to_logical, cocoa_screen_to_info};
use crate::{InputSampler, ScreenInfo};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSEventType, NSScreen};
use objc2_foundation::MainThreadMarker;
use petxcursor_core::{InputSnapshot, MouseButtons, Vec2, VolumeEvent};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct PendingEvents {
    just_pressed: MouseButtons,
    scroll_delta: f32,
    scroll_delta_x: f32,
    volume_event: Option<VolumeEvent>,
}

/// Global macOS pointer & mouse-event sampler using AppKit polling plus passive global monitors.
/// Never blocks or intercepts the OS input chain and works without Accessibility prompts.
pub struct MacInputSampler {
    mtm: MainThreadMarker,
    pending: Arc<Mutex<PendingEvents>>,
    prev_buttons: MouseButtons,
    global_monitor: Option<Retained<AnyObject>>,
    local_monitor: Option<Retained<AnyObject>>,
}

impl MacInputSampler {
    pub fn new(mtm: MainThreadMarker) -> Self {
        let pending = Arc::new(Mutex::new(PendingEvents::default()));

        let mask = NSEventMask::LeftMouseDown
            | NSEventMask::RightMouseDown
            | NSEventMask::OtherMouseDown
            | NSEventMask::ScrollWheel
            | NSEventMask::SystemDefined;

        let global_pending = Arc::clone(&pending);
        let global_block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| {
            let event = unsafe { event_ptr.as_ref() };
            record_event(&global_pending, event);
        });
        let global_monitor =
            NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &global_block);

        let local_pending = Arc::clone(&pending);
        let local_block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| -> *mut NSEvent {
            let event = unsafe { event_ptr.as_ref() };
            record_event(&local_pending, event);
            event_ptr.as_ptr()
        });
        let local_monitor =
            unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &local_block) };

        Self {
            mtm,
            pending,
            prev_buttons: MouseButtons::default(),
            global_monitor,
            local_monitor,
        }
    }

    fn primary_screen_height(&self) -> f64 {
        let screens = NSScreen::screens(self.mtm);
        if screens.is_empty() {
            return 1080.0;
        }
        screens.objectAtIndex(0).frame().size.height
    }
}

fn record_event(pending: &Arc<Mutex<PendingEvents>>, event: &NSEvent) {
    let Ok(mut state) = pending.lock() else {
        return;
    };
    match event.r#type() {
        NSEventType::LeftMouseDown => state.just_pressed.left = true,
        NSEventType::RightMouseDown => state.just_pressed.right = true,
        NSEventType::OtherMouseDown => state.just_pressed.middle = true,
        NSEventType::ScrollWheel => {
            let dy = event.scrollingDeltaY() as f32;
            if dy.is_finite() {
                state.scroll_delta += dy;
            }
            let dx = event.scrollingDeltaX() as f32;
            if dx.is_finite() {
                state.scroll_delta_x += dx;
            }
        }
        NSEventType::SystemDefined if event.subtype().0 == 8 => {
            // macOS media key subtype == 8; key code in bits 16..24, state in bits 8..16 (0x0A = key down).
            let data1 = event.data1();
            let key_code = (data1 & 0xFFFF_0000) >> 16;
            let key_state = (data1 & 0xFF00) >> 8;
            if key_state == 0x0A {
                match key_code {
                    0 => state.volume_event = Some(VolumeEvent::Up),
                    1 => state.volume_event = Some(VolumeEvent::Down),
                    7 => state.volume_event = Some(VolumeEvent::Mute),
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

impl InputSampler for MacInputSampler {
    fn sample(&mut self) -> InputSnapshot {
        let primary_height = self.primary_screen_height();
        let loc = NSEvent::mouseLocation();
        let cursor_pos = cocoa_point_to_logical(loc.x, loc.y, primary_height);

        let pressed_mask = NSEvent::pressedMouseButtons();
        let buttons = MouseButtons {
            left: (pressed_mask & 1) != 0,
            right: (pressed_mask & 2) != 0,
            middle: (pressed_mask & 4) != 0,
        };

        let mut just_pressed = MouseButtons {
            left: buttons.left && !self.prev_buttons.left,
            right: buttons.right && !self.prev_buttons.right,
            middle: buttons.middle && !self.prev_buttons.middle,
        };
        self.prev_buttons = buttons;

        let mut scroll_delta = 0.0;
        let mut scroll_delta_x = 0.0;
        let mut volume_event = None;
        if let Ok(mut state) = self.pending.lock() {
            just_pressed.left |= state.just_pressed.left;
            just_pressed.right |= state.just_pressed.right;
            just_pressed.middle |= state.just_pressed.middle;
            scroll_delta = state.scroll_delta;
            scroll_delta_x = state.scroll_delta_x;
            volume_event = state.volume_event.take();
            state.just_pressed = MouseButtons::default();
            state.scroll_delta = 0.0;
            state.scroll_delta_x = 0.0;
        }

        InputSnapshot {
            cursor_pos,
            buttons,
            just_pressed,
            scroll_delta,
            scroll_delta_x,
            volume_event,
        }
    }

    fn screen_at(&self, pos: Vec2) -> ScreenInfo {
        let screens = NSScreen::screens(self.mtm);
        if screens.is_empty() {
            return ScreenInfo::default();
        }
        let primary_height = screens.objectAtIndex(0).frame().size.height;

        let mut fallback = ScreenInfo::default();
        let mut best_dist_sq = f32::INFINITY;

        for idx in 0..screens.count() {
            let screen = screens.objectAtIndex(idx);
            let frame = screen.frame();
            let scale = screen.backingScaleFactor() as f32;
            let info = cocoa_screen_to_info(
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
                scale,
                idx == 0,
                primary_height,
            );

            let inside = pos.x >= info.origin.x
                && pos.x <= info.origin.x + info.size.x
                && pos.y >= info.origin.y
                && pos.y <= info.origin.y + info.size.y;
            if inside {
                return info;
            }

            let cx = pos.x.clamp(info.origin.x, info.origin.x + info.size.x);
            let cy = pos.y.clamp(info.origin.y, info.origin.y + info.size.y);
            let dist_sq = (pos.x - cx).powi(2) + (pos.y - cy).powi(2);
            if dist_sq < best_dist_sq {
                best_dist_sq = dist_sq;
                fallback = info;
            }
        }

        fallback
    }

    fn virtual_desktop_bounds(&self) -> (Vec2, Vec2) {
        let screens = NSScreen::screens(self.mtm);
        if screens.is_empty() {
            let def = ScreenInfo::default();
            return (def.origin, def.origin + def.size);
        }
        let primary_height = screens.objectAtIndex(0).frame().size.height;
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for idx in 0..screens.count() {
            let screen = screens.objectAtIndex(idx);
            let frame = screen.frame();
            let info = cocoa_screen_to_info(
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
                screen.backingScaleFactor() as f32,
                idx == 0,
                primary_height,
            );
            min_x = min_x.min(info.origin.x);
            min_y = min_y.min(info.origin.y);
            max_x = max_x.max(info.origin.x + info.size.x);
            max_y = max_y.max(info.origin.y + info.size.y);
        }
        (Vec2::new(min_x, min_y), Vec2::new(max_x, max_y))
    }

    fn is_point_on_screen(&self, pos: Vec2) -> bool {
        let screens = NSScreen::screens(self.mtm);
        if screens.is_empty() {
            return false;
        }
        let primary_height = screens.objectAtIndex(0).frame().size.height;
        const EDGE_TOL: f32 = 4.0;
        for idx in 0..screens.count() {
            let screen = screens.objectAtIndex(idx);
            let frame = screen.frame();
            let info = cocoa_screen_to_info(
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
                screen.backingScaleFactor() as f32,
                idx == 0,
                primary_height,
            );
            if pos.x >= info.origin.x - EDGE_TOL
                && pos.x <= info.origin.x + info.size.x + EDGE_TOL
                && pos.y >= info.origin.y - EDGE_TOL
                && pos.y <= info.origin.y + info.size.y + EDGE_TOL
            {
                return true;
            }
        }
        false
    }
}

impl Drop for MacInputSampler {
    fn drop(&mut self) {
        if let Some(mon) = self.global_monitor.take() {
            unsafe { NSEvent::removeMonitor(&mon) };
        }
        if let Some(mon) = self.local_monitor.take() {
            unsafe { NSEvent::removeMonitor(&mon) };
        }
    }
}

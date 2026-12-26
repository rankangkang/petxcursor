pub mod input;
pub mod panel;

pub use input::MacInputSampler;
pub use panel::MacOverlay;

use crate::{PlatformError, TickControl};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::Message;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventModifierFlags, NSEventType,
};
use objc2_foundation::{MainThreadMarker, NSDate, NSPoint, NSRunLoop, NSRunLoopCommonModes, NSTimer};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_termination_signal(_sig: libc::c_int) {
    EXIT_REQUESTED.store(true, Ordering::SeqCst);
}

/// Initializes the shared `NSApplication` in `Accessory` activation policy (menu bar resident, no Dock icon).
pub fn init_accessory_app() -> Result<(MainThreadMarker, Retained<NSApplication>), PlatformError> {
    let mtm = MainThreadMarker::new().ok_or_else(|| {
        PlatformError::OsFailure("macOS desktop runtime must run on the main thread".into())
    })?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    Ok((mtm, app))
}

/// Runs the AppKit main event loop with an adaptive-interval timer in `NSRunLoopCommonModes`.
/// The callback drives input sampling, tray/hotkey polling, simulation, and overlay presentation.
pub fn run_event_loop<F>(
    app: &NSApplication,
    initial_interval_ms: u32,
    on_tick: F,
) -> Result<(), PlatformError>
where
    F: FnMut() -> TickControl + 'static,
{
    EXIT_REQUESTED.store(false, Ordering::SeqCst);
    unsafe {
        libc::signal(
            libc::SIGINT,
            handle_termination_signal as *const () as usize,
        );
        libc::signal(
            libc::SIGTERM,
            handle_termination_signal as *const () as usize,
        );
    }

    let callback: Rc<RefCell<Box<dyn FnMut() -> TickControl>>> =
        Rc::new(RefCell::new(Box::new(on_tick)));
    let app_retained = app.retain();

    let cb_clone = Rc::clone(&callback);
    let block = RcBlock::new(move |timer_ptr: NonNull<NSTimer>| {
        let timer = unsafe { timer_ptr.as_ref() };

        if EXIT_REQUESTED.load(Ordering::SeqCst) {
            timer.invalidate();
            stop_ns_app(&app_retained);
            return;
        }

        let control = {
            let Ok(mut f) = cb_clone.try_borrow_mut() else {
                return;
            };
            (f)()
        };

        if control.should_exit || EXIT_REQUESTED.load(Ordering::SeqCst) {
            timer.invalidate();
            stop_ns_app(&app_retained);
            return;
        }

        let delay_secs = (control.next_interval_ms.clamp(4, 1000) as f64) / 1000.0;
        let next_fire = NSDate::dateWithTimeIntervalSinceNow(delay_secs);
        timer.setFireDate(&next_fire);
    });

    let initial_secs = (initial_interval_ms.clamp(4, 1000) as f64) / 1000.0;
    // Use a long repeating period because each firing explicitly reschedules `fireDate` dynamically.
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(60.0, true, &block) };
    timer.setFireDate(&NSDate::dateWithTimeIntervalSinceNow(initial_secs));

    let run_loop = NSRunLoop::mainRunLoop();
    unsafe {
        run_loop.addTimer_forMode(&timer, NSRunLoopCommonModes);
    }

    app.run();
    timer.invalidate();
    Ok(())
}

fn stop_ns_app(app: &NSApplication) {
    app.stop(None);
    // Post a benign ApplicationDefined event so `NSApplication::run()` wakes immediately and returns.
    if let Some(wake_event) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::ApplicationDefined,
        NSPoint::new(0.0, 0.0),
        NSEventModifierFlags::empty(),
        0.0,
        0,
        None,
        0,
        0,
        0,
    ) {
        app.postEvent_atStart(&wake_event, true);
    }
}

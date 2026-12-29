pub mod autostart;
pub mod cursor;
pub mod foreground;
pub mod input;
pub mod panel;

pub use autostart::MacAutostart;
pub use cursor::{emergency_restore_system_cursor, MacCursorController};
pub use foreground::{detect_macos_language_is_zh, MacForegroundMonitor};
pub use input::MacInputSampler;
pub use panel::MacOverlay;

use crate::{PlatformError, PlatformLifecycleEvents, TickControl};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::AnyThread;
use objc2::Message;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy,
    NSApplicationDidChangeScreenParametersNotification, NSApplicationWillHideNotification,
    NSApplicationWillTerminateNotification, NSEvent, NSEventModifierFlags, NSEventType, NSImage,
    NSWorkspace, NSWorkspaceActiveSpaceDidChangeNotification,
    NSWorkspaceDidActivateApplicationNotification, NSWorkspaceDidWakeNotification,
    NSWorkspaceIconCreationOptions, NSWorkspaceScreensDidSleepNotification,
    NSWorkspaceScreensDidWakeNotification, NSWorkspaceSessionDidBecomeActiveNotification,
    NSWorkspaceSessionDidResignActiveNotification, NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{
    MainThreadMarker, NSActivityOptions, NSData, NSDate, NSNotification, NSNotificationCenter,
    NSNotificationName, NSPoint, NSProcessInfo, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer,
};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::info;

static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_termination_signal(_sig: libc::c_int) {
    EXIT_REQUESTED.store(true, Ordering::SeqCst);
}

/// Observes macOS sleep, display sleep, user session switches, active Space changes,
/// screen parameter changes, and app hide/termination notifications to guarantee immediate
/// system cursor restoration.
pub struct MacLifecycleMonitor {
    pending: Arc<Mutex<PlatformLifecycleEvents>>,
    workspace_observers: Vec<Retained<AnyObject>>,
    default_observers: Vec<Retained<AnyObject>>,
}

impl MacLifecycleMonitor {
    pub fn new() -> Self {
        let pending = Arc::new(Mutex::new(PlatformLifecycleEvents::default()));
        let mut workspace_observers = Vec::new();
        let mut default_observers = Vec::new();

        let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
        let def_center = NSNotificationCenter::defaultCenter();

        unsafe {
            workspace_observers.push(register_observer(
                &ws_center,
                NSWorkspaceWillSleepNotification,
                Arc::clone(&pending),
                |ev| {
                    emergency_restore_system_cursor();
                    ev.will_sleep = true;
                    info!("NSWorkspaceWillSleepNotification: restored system cursor immediately");
                },
            ));
            workspace_observers.push(register_observer(
                &ws_center,
                NSWorkspaceDidWakeNotification,
                Arc::clone(&pending),
                |ev| {
                    ev.did_wake = true;
                },
            ));
            workspace_observers.push(register_observer(
                &ws_center,
                NSWorkspaceScreensDidSleepNotification,
                Arc::clone(&pending),
                |ev| {
                    emergency_restore_system_cursor();
                    ev.will_sleep = true;
                    info!("NSWorkspaceScreensDidSleepNotification: restored system cursor immediately");
                },
            ));
            workspace_observers.push(register_observer(
                &ws_center,
                NSWorkspaceScreensDidWakeNotification,
                Arc::clone(&pending),
                |ev| {
                    ev.did_wake = true;
                },
            ));
            workspace_observers.push(register_observer(
                &ws_center,
                NSWorkspaceSessionDidResignActiveNotification,
                Arc::clone(&pending),
                |ev| {
                    emergency_restore_system_cursor();
                    ev.session_resigned = true;
                    info!("NSWorkspaceSessionDidResignActiveNotification: restored system cursor");
                },
            ));
            workspace_observers.push(register_observer(
                &ws_center,
                NSWorkspaceSessionDidBecomeActiveNotification,
                Arc::clone(&pending),
                |ev| {
                    ev.session_became_active = true;
                },
            ));
            workspace_observers.push(register_observer(
                &ws_center,
                NSWorkspaceActiveSpaceDidChangeNotification,
                Arc::clone(&pending),
                |ev| {
                    ev.active_space_changed = true;
                    ev.foreground_app_changed = true;
                },
            ));
            workspace_observers.push(register_observer(
                &ws_center,
                NSWorkspaceDidActivateApplicationNotification,
                Arc::clone(&pending),
                |ev| {
                    ev.foreground_app_changed = true;
                },
            ));

            default_observers.push(register_observer(
                &def_center,
                NSApplicationDidChangeScreenParametersNotification,
                Arc::clone(&pending),
                |ev| {
                    ev.display_changed = true;
                },
            ));
            default_observers.push(register_observer(
                &def_center,
                NSApplicationWillHideNotification,
                Arc::clone(&pending),
                |ev| {
                    emergency_restore_system_cursor();
                    ev.session_resigned = true;
                },
            ));
            default_observers.push(register_observer(
                &def_center,
                NSApplicationWillTerminateNotification,
                Arc::clone(&pending),
                |ev| {
                    emergency_restore_system_cursor();
                    ev.terminating = true;
                },
            ));
        }

        Self {
            pending,
            workspace_observers,
            default_observers,
        }
    }

    pub fn take_events(&self) -> PlatformLifecycleEvents {
        if let Ok(mut guard) = self.pending.lock() {
            let out = *guard;
            *guard = PlatformLifecycleEvents::default();
            out
        } else {
            PlatformLifecycleEvents::default()
        }
    }
}

impl Default for MacLifecycleMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for MacLifecycleMonitor {
    fn drop(&mut self) {
        let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
        for obs in self.workspace_observers.drain(..) {
            unsafe { ws_center.removeObserver(&obs) };
        }
        let def_center = NSNotificationCenter::defaultCenter();
        for obs in self.default_observers.drain(..) {
            unsafe { def_center.removeObserver(&obs) };
        }
    }
}

unsafe fn register_observer<F>(
    center: &NSNotificationCenter,
    name: &NSNotificationName,
    pending: Arc<Mutex<PlatformLifecycleEvents>>,
    handler: F,
) -> Retained<AnyObject>
where
    F: Fn(&mut PlatformLifecycleEvents) + 'static,
{
    let block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
        if let Ok(mut guard) = pending.lock() {
            handler(&mut guard);
        } else {
            emergency_restore_system_cursor();
        }
    });
    // `addObserverForName:object:queue:usingBlock:` returns an opaque observer token (`Retained<ProtocolObject<dyn NSObjectProtocol>>`),
    // which we keep alive as `Retained<AnyObject>` and unregister in `Drop`.
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
    };
    let raw: *mut AnyObject = Retained::into_raw(token).cast();
    unsafe { Retained::from_raw(raw).expect("non-null observer token") }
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

/// Applies a PNG image as the running macOS application icon (Dock / Cmd+Tab)
/// and, when executing inside a `*.app` bundle, sets the bundle's Finder/Launchpad
/// custom icon via `NSWorkspace.setIcon` without modifying signed bundle contents.
pub fn set_macos_app_icon_png(png_bytes: &[u8]) -> Result<(), PlatformError> {
    if png_bytes.is_empty() {
        return Err(PlatformError::OsFailure("empty PNG icon buffer".into()));
    }
    let mtm = MainThreadMarker::new().ok_or_else(|| {
        PlatformError::OsFailure("set_macos_app_icon_png must run on the main thread".into())
    })?;

    let data = NSData::with_bytes(png_bytes);
    let image = NSImage::initWithData(NSImage::alloc(), &data).ok_or_else(|| {
        PlatformError::OsFailure("failed to decode NSImage from PNG bytes".into())
    })?;

    let app = NSApplication::sharedApplication(mtm);
    unsafe {
        app.setApplicationIconImage(Some(&image));
    }

    if let Some(bundle_path) = current_macos_app_bundle_path() {
        let path_str = NSString::from_str(&bundle_path.to_string_lossy());
        let ok = NSWorkspace::sharedWorkspace().setIcon_forFile_options(
            Some(&image),
            &path_str,
            NSWorkspaceIconCreationOptions::empty(),
        );
        if !ok {
            tracing::warn!(bundle = %bundle_path.display(), "NSWorkspace setIcon returned false");
        }
    }

    Ok(())
}

fn current_macos_app_bundle_path() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let macos_dir = exe.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let bundle_dir = contents_dir.parent()?;
    if bundle_dir.extension()?.to_str()? == "app" {
        Some(bundle_dir.to_path_buf())
    } else {
        None
    }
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

    let initial_deadline = Instant::now() + tick_interval(initial_interval_ms);
    let callback = Rc::new(RefCell::new(TimerLoopState {
        on_tick,
        next_deadline: initial_deadline,
        last_interval_ms: initial_interval_ms,
    }));
    let app_retained = app.retain();

    let cb_clone = Rc::clone(&callback);
    let block = RcBlock::new(move |timer_ptr: NonNull<NSTimer>| {
        // Drain Objective-C autoreleased temporaries (NSDate, NSCursor, CATransaction, etc.)
        // on every timer tick; Accessory apps without active window NSEvents otherwise accumulate
        // them until the next AppKit event arrives.
        objc2::rc::autoreleasepool(|_| {
            let timer = unsafe { timer_ptr.as_ref() };

            if EXIT_REQUESTED.load(Ordering::SeqCst) {
                emergency_restore_system_cursor();
                timer.invalidate();
                stop_ns_app(&app_retained);
                return;
            }

            let next_remaining = {
                let Ok(mut f) = cb_clone.try_borrow_mut() else {
                    return;
                };
                let control = (f.on_tick)();
                if control.should_exit || EXIT_REQUESTED.load(Ordering::SeqCst) {
                    None
                } else {
                    let target = tick_interval(control.next_interval_ms);
                    let now = Instant::now();
                    if control.next_interval_ms != f.last_interval_ms {
                        f.next_deadline = now + target;
                    } else {
                        f.next_deadline += target;
                        if now.saturating_duration_since(f.next_deadline) > target * 2 {
                            f.next_deadline = now + target;
                        }
                    }
                    f.last_interval_ms = control.next_interval_ms;
                    Some(
                        f.next_deadline
                            .saturating_duration_since(Instant::now())
                            .max(Duration::from_millis(1)),
                    )
                }
            };

            let Some(remaining) = next_remaining else {
                emergency_restore_system_cursor();
                timer.invalidate();
                stop_ns_app(&app_retained);
                return;
            };

            let next_fire = NSDate::dateWithTimeIntervalSinceNow(remaining.as_secs_f64());
            timer.setFireDate(&next_fire);
        });
    });

    let initial_secs = initial_deadline
        .saturating_duration_since(Instant::now())
        .max(Duration::from_millis(1))
        .as_secs_f64();
    // Use a long repeating period because each firing explicitly reschedules `fireDate` dynamically.
    let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(60.0, true, &block) };
    timer.setTolerance(0.0);
    timer.setFireDate(&NSDate::dateWithTimeIntervalSinceNow(initial_secs));

    let run_loop = NSRunLoop::mainRunLoop();
    unsafe {
        run_loop.addTimer_forMode(&timer, NSRunLoopCommonModes);
    }

    let process_info = NSProcessInfo::processInfo();
    let activity_reason = NSString::from_str("petxcursor real-time cursor companion");
    let activity = process_info.beginActivityWithOptions_reason(
        NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
        &activity_reason,
    );
    app.run();
    unsafe { process_info.endActivity(&activity) };
    timer.invalidate();
    emergency_restore_system_cursor();
    Ok(())
}

struct TimerLoopState<F> {
    on_tick: F,
    next_deadline: Instant,
    last_interval_ms: u32,
}

fn tick_interval(interval_ms: u32) -> Duration {
    if interval_ms == 16 {
        Duration::from_micros(16_667)
    } else {
        Duration::from_millis(interval_ms.clamp(4, 1000) as u64)
    }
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

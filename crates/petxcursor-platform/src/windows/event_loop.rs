use crate::windows::cursor::restore_all_system_cursors;
use crate::windows::overlay::take_window_lifecycle_events;
use crate::{PlatformError, PlatformLifecycleEvents, TickControl};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::Threading::{
    CreateWaitableTimerExW, CreateWaitableTimerW, SetWaitableTimer,
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE, TIMER_ALL_ACCESS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MsgWaitForMultipleObjectsEx, PeekMessageW, TranslateMessage, MSG,
    MWMO_INPUTAVAILABLE, PM_REMOVE, QS_ALLINPUT, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_QUIT,
};

static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn console_ctrl_handler(_ctrl_type: u32) -> BOOL {
    let _ = restore_all_system_cursors();
    EXIT_REQUESTED.store(true, Ordering::SeqCst);
    BOOL(1)
}

/// Runs the Win32 message pump driven by a high-resolution waitable timer (`CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`).
pub fn run_event_loop<F>(initial_interval_ms: u32, mut on_tick: F) -> Result<(), PlatformError>
where
    F: FnMut(PlatformLifecycleEvents) -> TickControl,
{
    EXIT_REQUESTED.store(false, Ordering::SeqCst);
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(console_ctrl_handler), true);
    }

    let timer: HANDLE = unsafe {
        CreateWaitableTimerExW(
            None,
            None,
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS.0,
        )
        .or_else(|_| CreateWaitableTimerW(None, true, None))
        .map_err(|e| PlatformError::OsFailure(format!("CreateWaitableTimerExW failed: {e}")))?
    };

    let arm_timer = |deadline: Instant| -> Result<(), PlatformError> {
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(1));
        // Negative due time expresses a relative delay in 100-nanosecond units.
        let due_time = -(remaining.as_nanos() as i64 / 100).max(1);
        unsafe {
            SetWaitableTimer(timer, &due_time, 0, None, None, false)
                .map_err(|e| PlatformError::OsFailure(format!("SetWaitableTimer failed: {e}")))
        }
    };

    let result = (|| -> Result<(), PlatformError> {
        let mut last_interval_ms = initial_interval_ms;
        let mut next_deadline = Instant::now() + tick_interval(initial_interval_ms);
        arm_timer(next_deadline)?;
        let handles = [timer];
        let mut pending = PlatformLifecycleEvents::default();

        loop {
            if EXIT_REQUESTED.load(Ordering::SeqCst) {
                break;
            }

            let wait_res = unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&handles),
                    INFINITE,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            };

            let mut msg = MSG::default();
            let mut saw_quit = false;
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                if msg.message == WM_QUIT {
                    saw_quit = true;
                    break;
                }
                if msg.message == WM_DISPLAYCHANGE {
                    pending.display_changed = true;
                } else if msg.message == WM_ENDSESSION && msg.wParam.0 != 0 {
                    let _ = restore_all_system_cursors();
                    pending.terminating = true;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            let wnd_events = take_window_lifecycle_events();
            pending.display_changed |= wnd_events.display_changed;
            pending.will_sleep |= wnd_events.will_sleep;
            pending.did_wake |= wnd_events.did_wake;
            pending.terminating |= wnd_events.terminating;

            if saw_quit || pending.terminating || EXIT_REQUESTED.load(Ordering::SeqCst) {
                let _ = restore_all_system_cursors();
                break;
            }

            if wait_res == WAIT_OBJECT_0 || pending.any() {
                let ctrl = on_tick(pending);
                pending = PlatformLifecycleEvents::default();
                if ctrl.should_exit {
                    break;
                }
                let now_after_tick = Instant::now();
                let interval_changed = ctrl.next_interval_ms != last_interval_ms;
                if wait_res == WAIT_OBJECT_0 {
                    let target = tick_interval(ctrl.next_interval_ms);
                    if interval_changed {
                        next_deadline = now_after_tick + target;
                    } else {
                        next_deadline += target;
                        if now_after_tick.saturating_duration_since(next_deadline) > target * 2 {
                            next_deadline = now_after_tick + target;
                        }
                    }
                } else if interval_changed {
                    next_deadline = now_after_tick + tick_interval(ctrl.next_interval_ms);
                }
                last_interval_ms = ctrl.next_interval_ms;
                if wait_res == WAIT_OBJECT_0 || interval_changed {
                    arm_timer(next_deadline)?;
                }
            }
        }
        Ok(())
    })();

    let _ = restore_all_system_cursors();
    unsafe {
        let _ = CloseHandle(timer);
    }
    result
}

fn tick_interval(interval_ms: u32) -> Duration {
    if interval_ms == 16 {
        Duration::from_micros(16_667)
    } else {
        Duration::from_millis(interval_ms.clamp(4, 1000) as u64)
    }
}

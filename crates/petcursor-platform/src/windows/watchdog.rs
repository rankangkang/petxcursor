use crate::windows::cursor::restore_all_system_cursors;
use crate::PlatformError;
use petcursor_core::recovery::{
    WatchdogAction, WatchdogEvent, WatchdogEventNames, WatchdogPolicy,
    WATCHDOG_HEARTBEAT_TIMEOUT_MS, WATCHDOG_READY_TIMEOUT_MS,
};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WAIT_TIMEOUT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    CreateEventW, OpenEventW, OpenProcess, ResetEvent, SetEvent, WaitForSingleObject,
    EVENT_MODIFY_STATE, PROCESS_SYNCHRONIZE, SYNCHRONIZATION_ACCESS_RIGHTS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MsgWaitForMultipleObjectsEx,
    PeekMessageW, PostQuitMessage, RegisterClassExW, TranslateMessage, MSG, MWMO_INPUTAVAILABLE,
    PM_REMOVE, QS_ALLINPUT, WM_ENDSESSION, WM_QUERYENDSESSION, WM_QUIT, WNDCLASSEXW, WS_POPUP,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const WATCHDOG_WND_CLASS: PCWSTR = w!("PetCursorWatchdogHiddenWindow");

fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

struct OwnedHandle(HANDLE);

impl OwnedHandle {
    fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// Main-process side handle to the spawned `--watchdog <pid>` recovery daemon and its named events.
pub struct WatchdogClient {
    active_event: OwnedHandle,
    tick_event: OwnedHandle,
    _ready_event: OwnedHandle,
    stop_event: OwnedHandle,
    child: Option<Child>,
}

impl WatchdogClient {
    /// Creates named Win32 events for the current PID, spawns `<current_exe> --watchdog <pid>`,
    /// and waits up to 2 seconds for the watchdog to signal readiness.
    pub fn spawn_and_wait_ready() -> Result<Self, PlatformError> {
        let pid = std::process::id();
        let names = WatchdogEventNames::for_pid(pid);

        let active_w = to_wide_null(&names.active);
        let tick_w = to_wide_null(&names.tick);
        let ready_w = to_wide_null(&names.ready);
        let stop_w = to_wide_null(&names.stop);

        let active_event = OwnedHandle(unsafe {
            CreateEventW(None, true, false, PCWSTR(active_w.as_ptr())).map_err(|e| {
                PlatformError::OsFailure(format!("CreateEventW(Active) failed: {e}"))
            })?
        });
        let tick_event = OwnedHandle(unsafe {
            CreateEventW(None, false, false, PCWSTR(tick_w.as_ptr())).map_err(|e| {
                PlatformError::OsFailure(format!("CreateEventW(Tick) failed: {e}"))
            })?
        });
        let ready_event = OwnedHandle(unsafe {
            CreateEventW(None, true, false, PCWSTR(ready_w.as_ptr())).map_err(|e| {
                PlatformError::OsFailure(format!("CreateEventW(Ready) failed: {e}"))
            })?
        });
        let stop_event = OwnedHandle(unsafe {
            CreateEventW(None, true, false, PCWSTR(stop_w.as_ptr())).map_err(|e| {
                PlatformError::OsFailure(format!("CreateEventW(Stop) failed: {e}"))
            })?
        });

        let exe = std::env::current_exe().map_err(|e| {
            PlatformError::OsFailure(format!("failed to locate current_exe for watchdog: {e}"))
        })?;

        let mut child = Command::new(exe)
            .arg("--watchdog")
            .arg(pid.to_string())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| {
                PlatformError::OsFailure(format!("failed to spawn --watchdog subprocess: {e}"))
            })?;

        let wait_res =
            unsafe { WaitForSingleObject(ready_event.raw(), WATCHDOG_READY_TIMEOUT_MS) };
        if wait_res != WAIT_OBJECT_0 {
            let _ = child.kill();
            let _ = child.wait();
            return Err(PlatformError::OsFailure(
                "timed out waiting for Windows --watchdog daemon readiness".into(),
            ));
        }

        Ok(Self {
            active_event,
            tick_event,
            _ready_event: ready_event,
            stop_event,
            child: Some(child),
        })
    }

    pub fn set_active(&self, active: bool) {
        unsafe {
            if active {
                let _ = SetEvent(self.active_event.raw());
            } else {
                let _ = ResetEvent(self.active_event.raw());
            }
        }
    }

    pub fn send_heartbeat(&self) {
        unsafe {
            let _ = SetEvent(self.tick_event.raw());
        }
    }

    pub fn shutdown_cleanly(mut self) {
        self.set_active(false);
        unsafe {
            let _ = SetEvent(self.stop_event.raw());
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
    }
}

impl Drop for WatchdogClient {
    fn drop(&mut self) {
        self.set_active(false);
        unsafe {
            let _ = SetEvent(self.stop_event.raw());
        }
        if let Some(mut child) = self.child.take() {
            let _ = child.try_wait();
        }
    }
}

unsafe extern "system" fn watchdog_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_QUERYENDSESSION => LRESULT(1),
        WM_ENDSESSION => {
            if wparam.0 != 0 {
                let _ = restore_all_system_cursors();
                unsafe { PostQuitMessage(0) };
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn create_watchdog_hidden_window() -> Option<HWND> {
    unsafe {
        let hinstance = GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(watchdog_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: WATCHDOG_WND_CLASS,
            ..Default::default()
        };
        let _ = RegisterClassExW(&wc);
        CreateWindowExW(
            Default::default(),
            WATCHDOG_WND_CLASS,
            w!("PetCursor Watchdog"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
        .ok()
    }
}

/// Entry point for `petcursor-app --watchdog <parent_pid>`.
///
/// Runs with zero UI/rendering initialization (2–3 MB RSS). Watches the parent process handle,
/// the per-frame heartbeat event (3 s timeout), and `WM_ENDSESSION` shutdown/logoff messages.
/// Restores all system cursors immediately via `SystemParametersInfoW(SPI_SETCURSORS, 0, NULL, 0)`
/// whenever the parent terminates unexpectedly, hangs for 3 seconds, or the Windows session ends.
pub fn run_watchdog(parent_pid: u32) -> Result<(), PlatformError> {
    let names = WatchdogEventNames::for_pid(parent_pid);
    let active_w = to_wide_null(&names.active);
    let tick_w = to_wide_null(&names.tick);
    let ready_w = to_wide_null(&names.ready);
    let stop_w = to_wide_null(&names.stop);

    let parent_handle = OwnedHandle(unsafe {
        OpenProcess(PROCESS_SYNCHRONIZE, false, parent_pid).map_err(|e| {
            PlatformError::OsFailure(format!("OpenProcess({parent_pid}) failed: {e}"))
        })?
    });

    let sync_only = SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000); // SYNCHRONIZE
    let ready_rights = SYNCHRONIZATION_ACCESS_RIGHTS(EVENT_MODIFY_STATE.0 | sync_only.0);

    let active_event = OwnedHandle(unsafe {
        OpenEventW(sync_only, false, PCWSTR(active_w.as_ptr()))
            .map_err(|e| PlatformError::OsFailure(format!("OpenEventW(Active) failed: {e}")))?
    });
    let tick_event = OwnedHandle(unsafe {
        OpenEventW(sync_only, false, PCWSTR(tick_w.as_ptr()))
            .map_err(|e| PlatformError::OsFailure(format!("OpenEventW(Tick) failed: {e}")))?
    });
    let ready_event = OwnedHandle(unsafe {
        OpenEventW(ready_rights, false, PCWSTR(ready_w.as_ptr()))
            .map_err(|e| PlatformError::OsFailure(format!("OpenEventW(Ready) failed: {e}")))?
    });
    let stop_event = OwnedHandle(unsafe {
        OpenEventW(sync_only, false, PCWSTR(stop_w.as_ptr()))
            .map_err(|e| PlatformError::OsFailure(format!("OpenEventW(Stop) failed: {e}")))?
    });

    let hidden_hwnd = create_watchdog_hidden_window();

    // Signal readiness to parent so parent may safely proceed with SetSystemCursor.
    unsafe {
        let _ = SetEvent(ready_event.raw());
    }

    let handles = [parent_handle.raw(), stop_event.raw(), tick_event.raw()];
    let mut policy = WatchdogPolicy::new();

    loop {
        let wait_res = unsafe {
            MsgWaitForMultipleObjectsEx(
                Some(&handles),
                WATCHDOG_HEARTBEAT_TIMEOUT_MS,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            )
        };

        let replace_active =
            unsafe { WaitForSingleObject(active_event.raw(), 0) } == WAIT_OBJECT_0;

        let event = if wait_res == WAIT_OBJECT_0 {
            Some(WatchdogEvent::ParentExited)
        } else if wait_res.0 == WAIT_OBJECT_0.0 + 1 {
            Some(WatchdogEvent::StopRequested)
        } else if wait_res.0 == WAIT_OBJECT_0.0 + 2 {
            Some(WatchdogEvent::Heartbeat)
        } else if wait_res.0 == WAIT_OBJECT_0.0 + 3 {
            let mut msg = MSG::default();
            let mut saw_quit = false;
            while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                if msg.message == WM_QUIT {
                    saw_quit = true;
                    break;
                }
                unsafe {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if saw_quit {
                Some(WatchdogEvent::EndSession)
            } else {
                None
            }
        } else if wait_res == WAIT_TIMEOUT {
            Some(WatchdogEvent::TimeoutExpired)
        } else {
            // Unexpected wait error: fail safe by restoring system cursors.
            Some(WatchdogEvent::ParentExited)
        };

        if let Some(ev) = event {
            match policy.on_event(ev, replace_active) {
                WatchdogAction::ContinueWaiting => {}
                WatchdogAction::RestoreAndExit(_reason) => {
                    let _ = restore_all_system_cursors();
                    break;
                }
                WatchdogAction::ExitCleanly => break,
            }
        }
    }

    if let Some(hwnd) = hidden_hwnd {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
    Ok(())
}

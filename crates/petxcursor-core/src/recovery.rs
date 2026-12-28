use crate::config::CursorMode;
use serde::{Deserialize, Serialize};

/// Watchdog heartbeat timeout on Windows (ms). If the main process fails to send a tick
/// within this interval while cursor replacement is active, system cursors are restored.
pub const WATCHDOG_HEARTBEAT_TIMEOUT_MS: u32 = 3000;

/// Maximum time the main process waits for the `--watchdog` child to signal readiness before
/// aborting cursor replacement and falling back to companion mode.
pub const WATCHDOG_READY_TIMEOUT_MS: u32 = 2000;

/// Canonical named Win32 kernel event names scoped to a parent process ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchdogEventNames {
    pub active: String,
    pub tick: String,
    pub ready: String,
    pub stop: String,
}

impl WatchdogEventNames {
    pub fn for_pid(parent_pid: u32) -> Self {
        Self {
            active: format!("Local\\petxcursor-Active-{parent_pid}"),
            tick: format!("Local\\petxcursor-Tick-{parent_pid}"),
            ready: format!("Local\\petxcursor-Ready-{parent_pid}"),
            stop: format!("Local\\petxcursor-Stop-{parent_pid}"),
        }
    }
}

/// Platform-agnostic events processed by the watchdog state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogEvent {
    Heartbeat,
    ParentExited,
    TimeoutExpired,
    StopRequested,
    EndSession,
}

/// Directive produced by the watchdog state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchdogAction {
    ContinueWaiting,
    RestoreAndExit(&'static str),
    ExitCleanly,
}

/// Pure-Rust decision state machine governing Windows `--watchdog` recovery behavior.
#[derive(Debug, Clone, Copy, Default)]
pub struct WatchdogPolicy {
    heartbeats_received: u64,
}

impl WatchdogPolicy {
    pub const fn new() -> Self {
        Self {
            heartbeats_received: 0,
        }
    }

    pub const fn heartbeats_received(&self) -> u64 {
        self.heartbeats_received
    }

    pub fn on_event(&mut self, event: WatchdogEvent, replace_active: bool) -> WatchdogAction {
        match event {
            WatchdogEvent::Heartbeat => {
                self.heartbeats_received = self.heartbeats_received.saturating_add(1);
                WatchdogAction::ContinueWaiting
            }
            WatchdogEvent::StopRequested => WatchdogAction::ExitCleanly,
            WatchdogEvent::EndSession => WatchdogAction::RestoreAndExit("wm_endsession"),
            WatchdogEvent::ParentExited => {
                if replace_active {
                    WatchdogAction::RestoreAndExit("parent_exited_while_active")
                } else {
                    WatchdogAction::ExitCleanly
                }
            }
            WatchdogEvent::TimeoutExpired => {
                if replace_active {
                    WatchdogAction::RestoreAndExit("heartbeat_timeout_3s")
                } else {
                    WatchdogAction::ContinueWaiting
                }
            }
        }
    }
}

/// Output directive computed by `CursorRecoveryGuard::evaluate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryDirective {
    pub should_hide_system_cursor: bool,
    pub should_draw_self_cursor: bool,
    pub should_show_overlay: bool,
    pub needs_hide_call: bool,
    pub needs_restore_call: bool,
}

/// Platform-agnostic safety & fallback state machine for optional cursor replacement mode.
///
/// Guarantees that:
/// - Default mode is safe `Companion`.
/// - Any sleep, screen sleep, session resign, inactive Space, out-of-bounds pointer, pause,
///   or termination immediately requests restoring the native OS cursor.
/// - Unsupported or failing cursor-hide APIs gracefully degrade to `Companion` with a reason.
/// - When the OS reports the native cursor is hidden by another app (e.g. Windows game with
///   `CURSOR_SHOWING == false`), self-drawn cursor rendering pauses automatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CursorRecoveryGuard {
    desired_mode: CursorMode,
    effective_mode: CursorMode,
    system_cursor_hidden: bool,
    paused: bool,
    auto_paused: bool,
    system_sleeping: bool,
    session_inactive: bool,
    on_active_space: bool,
    cursor_in_bounds: bool,
    native_cursor_showing: bool,
    semantic_cursor_yield: bool,
    terminating: bool,
    degraded_reason: Option<String>,
}

impl CursorRecoveryGuard {
    pub fn new(desired_mode: CursorMode) -> Self {
        Self {
            desired_mode,
            effective_mode: desired_mode,
            system_cursor_hidden: false,
            paused: false,
            auto_paused: false,
            system_sleeping: false,
            session_inactive: false,
            on_active_space: true,
            cursor_in_bounds: true,
            native_cursor_showing: true,
            semantic_cursor_yield: false,
            terminating: false,
            degraded_reason: None,
        }
    }

    pub fn desired_mode(&self) -> CursorMode {
        self.desired_mode
    }

    pub fn effective_mode(&self) -> CursorMode {
        self.effective_mode
    }

    pub fn is_system_cursor_hidden(&self) -> bool {
        self.system_cursor_hidden
    }

    pub fn degraded_reason(&self) -> Option<&str> {
        self.degraded_reason.as_deref()
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    pub fn is_auto_paused(&self) -> bool {
        self.auto_paused
    }

    pub fn set_desired_mode(&mut self, mode: CursorMode) {
        self.desired_mode = mode;
        self.effective_mode = mode;
        self.degraded_reason = None;
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn set_auto_paused(&mut self, auto_paused: bool) {
        self.auto_paused = auto_paused;
    }

    pub fn set_system_sleeping(&mut self, sleeping: bool) {
        self.system_sleeping = sleeping;
    }

    pub fn set_session_inactive(&mut self, inactive: bool) {
        self.session_inactive = inactive;
    }

    pub fn set_on_active_space(&mut self, active: bool) {
        self.on_active_space = active;
    }

    pub fn set_cursor_in_bounds(&mut self, in_bounds: bool) {
        self.cursor_in_bounds = in_bounds;
    }

    pub fn set_native_cursor_showing(&mut self, showing: bool) {
        self.native_cursor_showing = showing;
    }

    pub fn set_semantic_cursor_yield(&mut self, yield_to_native: bool) {
        self.semantic_cursor_yield = yield_to_native;
    }

    pub fn is_semantic_cursor_yield(&self) -> bool {
        self.semantic_cursor_yield
    }

    pub fn mark_terminating(&mut self) {
        self.terminating = true;
    }

    pub fn on_hide_succeeded(&mut self) {
        self.system_cursor_hidden = true;
        self.degraded_reason = None;
    }

    /// Records a hide failure (e.g. missing macOS private CGS symbol or Windows watchdog failure)
    /// and safely degrades back to `Companion` mode.
    pub fn on_hide_failed(&mut self, reason: impl Into<String>) {
        self.system_cursor_hidden = false;
        self.desired_mode = CursorMode::Companion;
        self.effective_mode = CursorMode::Companion;
        self.degraded_reason = Some(reason.into());
    }

    pub fn on_restored(&mut self) {
        self.system_cursor_hidden = false;
    }

    /// Computes what the runtime should do on this tick.
    pub fn evaluate(&self) -> RecoveryDirective {
        let environment_safe = !self.paused
            && !self.auto_paused
            && !self.system_sleeping
            && !self.session_inactive
            && self.on_active_space
            && self.cursor_in_bounds
            && !self.terminating;

        let should_hide_system_cursor = self.effective_mode == CursorMode::Replace
            && environment_safe
            && !self.semantic_cursor_yield;
        let should_draw_self_cursor =
            should_hide_system_cursor && self.system_cursor_hidden && self.native_cursor_showing;

        RecoveryDirective {
            should_hide_system_cursor,
            should_draw_self_cursor,
            should_show_overlay: environment_safe,
            needs_hide_call: should_hide_system_cursor && !self.system_cursor_hidden,
            needs_restore_call: !should_hide_system_cursor && self.system_cursor_hidden,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_starts_in_companion_mode_without_hiding_cursor() {
        let guard = CursorRecoveryGuard::new(CursorMode::Companion);
        let dir = guard.evaluate();
        assert!(!dir.should_hide_system_cursor);
        assert!(!dir.should_draw_self_cursor);
        assert!(dir.should_show_overlay);
        assert!(!dir.needs_hide_call);
        assert!(!dir.needs_restore_call);
    }

    #[test]
    fn guard_toggles_replace_mode_and_restores_on_sleep_space_pause_and_exit() {
        let mut guard = CursorRecoveryGuard::new(CursorMode::Companion);

        // Enable replace mode -> requests hide.
        guard.set_desired_mode(CursorMode::Replace);
        let d = guard.evaluate();
        assert!(d.needs_hide_call);
        assert!(!d.should_draw_self_cursor);

        // Once hidden -> draws self cursor.
        guard.on_hide_succeeded();
        let d = guard.evaluate();
        assert!(!d.needs_hide_call);
        assert!(!d.needs_restore_call);
        assert!(d.should_draw_self_cursor);

        // System sleep -> immediately requests restore and hides overlay.
        guard.set_system_sleeping(true);
        let d = guard.evaluate();
        assert!(d.needs_restore_call);
        assert!(!d.should_draw_self_cursor);
        assert!(!d.should_show_overlay);
        guard.on_restored();

        // System wake -> requests re-hide in replace mode.
        guard.set_system_sleeping(false);
        let d = guard.evaluate();
        assert!(d.needs_hide_call);
        guard.on_hide_succeeded();

        // Inactive macOS Space -> requests restore.
        guard.set_on_active_space(false);
        assert!(guard.evaluate().needs_restore_call);
        guard.on_restored();
        guard.set_on_active_space(true);
        guard.on_hide_succeeded();

        // Cursor leaves valid screen bounds -> requests restore.
        guard.set_cursor_in_bounds(false);
        assert!(guard.evaluate().needs_restore_call);
        guard.on_restored();
        guard.set_cursor_in_bounds(true);
        guard.on_hide_succeeded();

        // Windows game hides native cursor (CURSOR_SHOWING == false) -> stops drawing self cursor
        // without degrading replace mode.
        guard.set_native_cursor_showing(false);
        let d = guard.evaluate();
        assert!(!d.should_draw_self_cursor);
        assert!(d.should_hide_system_cursor);
        guard.set_native_cursor_showing(true);
        assert!(guard.evaluate().should_draw_self_cursor);

        // Pause -> immediately restores system cursor.
        guard.set_paused(true);
        assert!(guard.evaluate().needs_restore_call);
        guard.on_restored();
        guard.set_paused(false);
        guard.on_hide_succeeded();

        // Auto-pause (blacklist/fullscreen) -> immediately restores system cursor & hides overlay,
        // without clobbering manual pause state, and smoothly resumes when focus leaves.
        guard.set_auto_paused(true);
        let d = guard.evaluate();
        assert!(d.needs_restore_call);
        assert!(!d.should_show_overlay);
        assert!(!guard.is_paused());
        assert!(guard.is_auto_paused());
        guard.on_restored();
        guard.set_auto_paused(false);
        let d = guard.evaluate();
        assert!(d.needs_hide_call);
        assert!(d.should_show_overlay);
        guard.on_hide_succeeded();

        // Termination -> restores system cursor and never re-hides.
        guard.mark_terminating();
        assert!(guard.evaluate().needs_restore_call);
        guard.on_restored();
        assert!(!guard.evaluate().needs_hide_call);
    }

    #[test]
    fn guard_gracefully_degrades_to_companion_on_hide_failure() {
        let mut guard = CursorRecoveryGuard::new(CursorMode::Replace);
        assert!(guard.evaluate().needs_hide_call);

        guard.on_hide_failed("CGS private symbols unavailable");
        assert_eq!(guard.effective_mode(), CursorMode::Companion);
        assert_eq!(guard.desired_mode(), CursorMode::Companion);
        assert_eq!(
            guard.degraded_reason(),
            Some("CGS private symbols unavailable")
        );

        let d = guard.evaluate();
        assert!(!d.should_hide_system_cursor);
        assert!(!d.should_draw_self_cursor);
        assert!(!d.needs_hide_call);
        assert!(d.should_show_overlay);
    }

    #[test]
    fn watchdog_policy_restores_on_crash_timeout_and_endsession() {
        let names = WatchdogEventNames::for_pid(4242);
        assert_eq!(names.active, "Local\\petxcursor-Active-4242");
        assert_eq!(names.tick, "Local\\petxcursor-Tick-4242");
        assert_eq!(names.ready, "Local\\petxcursor-Ready-4242");
        assert_eq!(names.stop, "Local\\petxcursor-Stop-4242");

        let mut policy = WatchdogPolicy::new();
        assert_eq!(
            policy.on_event(WatchdogEvent::Heartbeat, true),
            WatchdogAction::ContinueWaiting
        );
        assert_eq!(policy.heartbeats_received(), 1);

        assert_eq!(
            policy.on_event(WatchdogEvent::TimeoutExpired, false),
            WatchdogAction::ContinueWaiting
        );
        assert_eq!(
            policy.on_event(WatchdogEvent::TimeoutExpired, true),
            WatchdogAction::RestoreAndExit("heartbeat_timeout_3s")
        );
        assert_eq!(
            policy.on_event(WatchdogEvent::ParentExited, true),
            WatchdogAction::RestoreAndExit("parent_exited_while_active")
        );
        assert_eq!(
            policy.on_event(WatchdogEvent::ParentExited, false),
            WatchdogAction::ExitCleanly
        );
        assert_eq!(
            policy.on_event(WatchdogEvent::EndSession, true),
            WatchdogAction::RestoreAndExit("wm_endsession")
        );
        assert_eq!(
            policy.on_event(WatchdogEvent::StopRequested, true),
            WatchdogAction::ExitCleanly
        );
    }
}

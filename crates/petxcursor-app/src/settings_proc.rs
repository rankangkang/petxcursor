use petxcursor_core::config::{AppConfig, CursorMode};
use petxcursor_core::ipc::{read_message, write_message, MainToSettings, SettingsToMain};
use std::io::{BufReader, BufWriter};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};
use tracing::{debug, info, warn};

struct ActiveSettingsChild {
    pid: u32,
    child: Child,
    stdin: Option<BufWriter<ChildStdin>>,
    rx: Receiver<SettingsToMain>,
}

/// Manages the on-demand `--settings` GUI subprocess from the resident main process.
///
/// Guarantees single-instance behavior (focuses the existing window rather than spawning duplicates),
/// bidirectional JSON-Lines IPC for instant live config updates, and clean process reaping on close.
#[derive(Default)]
pub struct SettingsProcessManager {
    active: Option<ActiveSettingsChild>,
    closing_children: Vec<Child>,
}

impl SettingsProcessManager {
    pub fn new() -> Self {
        Self {
            active: None,
            closing_children: Vec::new(),
        }
    }

    /// Returns the active `--settings` subprocess PID if it is still running.
    #[cfg(all(test, unix))]
    pub fn active_pid(&mut self) -> Option<u32> {
        self.reap_if_exited();
        self.active.as_ref().map(|a| a.pid)
    }

    /// Opens the `--settings` subprocess or focuses it if already running.
    pub fn open_or_focus(
        &mut self,
        config: &AppConfig,
        active_pack_id: &str,
        cursor_mode: CursorMode,
        paused: bool,
        auto_paused_reason: Option<String>,
    ) -> Result<u32, String> {
        self.reap_if_exited();

        if let Some(active) = self.active.as_mut() {
            let pid = active.pid;
            info!(
                pid,
                "settings window already open; sending Focus IPC message"
            );
            Self::send_to(active, &MainToSettings::Focus);
            Self::send_to(
                active,
                &MainToSettings::ConfigSync {
                    config: config.clone(),
                },
            );
            Self::send_to(
                active,
                &MainToSettings::StatusUpdate {
                    active_pack_id: active_pack_id.to_string(),
                    pointer_style: config.pointer_style,
                    cursor_mode,
                    paused,
                    auto_paused_reason,
                },
            );
            return Ok(pid);
        }

        let exe = std::env::current_exe()
            .map_err(|e| format!("failed to locate current executable: {e}"))?;
        let mut child = Command::new(&exe)
            .arg("--settings")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| format!("failed to spawn --settings subprocess: {e}"))?;

        let pid = child.id();
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "failed to capture --settings stdin pipe".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "failed to capture --settings stdout pipe".to_string())?;

        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name(format!("petxcursor-settings-ipc-{pid}"))
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    match read_message::<_, SettingsToMain>(&mut reader) {
                        Ok(Some(msg)) => {
                            let closing = matches!(msg, SettingsToMain::Closing);
                            if tx.send(msg).is_err() || closing {
                                break;
                            }
                        }
                        Ok(None) => {
                            debug!(pid, "settings subprocess stdout closed (EOF)");
                            break;
                        }
                        Err(err) => {
                            warn!(pid, error = %err, "invalid IPC message from --settings subprocess");
                        }
                    }
                }
            })
            .map_err(|e| format!("failed to spawn settings IPC reader thread: {e}"))?;

        let mut active = ActiveSettingsChild {
            pid,
            child,
            stdin: Some(BufWriter::new(stdin)),
            rx,
        };

        Self::send_to(
            &mut active,
            &MainToSettings::ConfigSync {
                config: config.clone(),
            },
        );
        Self::send_to(
            &mut active,
            &MainToSettings::StatusUpdate {
                active_pack_id: active_pack_id.to_string(),
                pointer_style: config.pointer_style,
                cursor_mode,
                paused,
                auto_paused_reason,
            },
        );

        info!(pid, exe = %exe.display(), "spawned on-demand --settings subprocess");
        self.active = Some(active);
        Ok(pid)
    }

    /// Pushes updated resident config/status to an open `--settings` subprocess if one is running.
    pub fn send_sync(
        &mut self,
        config: &AppConfig,
        active_pack_id: &str,
        cursor_mode: CursorMode,
        paused: bool,
        auto_paused_reason: Option<String>,
    ) {
        self.reap_if_exited();
        if let Some(active) = self.active.as_mut() {
            Self::send_to(
                active,
                &MainToSettings::ConfigSync {
                    config: config.clone(),
                },
            );
            Self::send_to(
                active,
                &MainToSettings::StatusUpdate {
                    active_pack_id: active_pack_id.to_string(),
                    pointer_style: config.pointer_style,
                    cursor_mode,
                    paused,
                    auto_paused_reason,
                },
            );
        }
    }

    /// Drains all pending `SettingsToMain` IPC messages and reaps the subprocess if it has exited.
    pub fn poll_messages(&mut self) -> Vec<SettingsToMain> {
        let mut out = Vec::new();
        let mut saw_closing = false;

        if let Some(active) = self.active.as_mut() {
            while let Ok(msg) = active.rx.try_recv() {
                if matches!(msg, SettingsToMain::Closing) {
                    saw_closing = true;
                }
                out.push(msg);
            }
        }

        if saw_closing {
            self.finish_closing_child();
        }
        self.reap_if_exited();

        out
    }

    /// Gracefully terminates the `--settings` subprocess when the resident app exits.
    pub fn shutdown(&mut self) {
        let mut children = std::mem::take(&mut self.closing_children);
        if let Some(mut active) = self.active.take() {
            Self::send_to(&mut active, &MainToSettings::Shutdown);
            drop(active.stdin.take());
            children.push(active.child);
        }

        let deadline = Instant::now() + Duration::from_millis(1500);
        while !children.is_empty() {
            let mut still_running = Vec::with_capacity(children.len());
            for mut child in children {
                let pid = child.id();
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let _ = child.wait();
                        info!(pid, status = %status, "--settings subprocess exited cleanly");
                    }
                    Ok(None) => still_running.push(child),
                    Err(err) => {
                        warn!(pid, error = %err, "failed checking settings child status during shutdown");
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                }
            }
            children = still_running;
            if children.is_empty() {
                break;
            }
            if Instant::now() >= deadline {
                for mut child in children {
                    warn!(
                        pid = child.id(),
                        "terminating unresponsive --settings subprocess"
                    );
                    let _ = child.kill();
                    let _ = child.wait();
                }
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
    }

    fn finish_closing_child(&mut self) {
        let Some(mut active) = self.active.take() else {
            return;
        };
        drop(active.stdin.take());
        let pid = active.pid;
        match active.child.try_wait() {
            Ok(Some(status)) => {
                let _ = active.child.wait();
                info!(
                    pid,
                    status = %status,
                    "--settings subprocess exited cleanly after window close"
                );
            }
            Ok(None) => {
                self.closing_children.push(active.child);
            }
            Err(err) => {
                warn!(
                    pid,
                    error = %err,
                    "failed checking closing --settings subprocess; deferring reap"
                );
                self.closing_children.push(active.child);
            }
        }
    }

    fn reap_if_exited(&mut self) {
        let exited = if let Some(active) = self.active.as_mut() {
            match active.child.try_wait() {
                Ok(Some(status)) => {
                    let _ = active.child.wait();
                    info!(
                        pid = active.pid,
                        status = %status,
                        "reaped exited --settings subprocess"
                    );
                    true
                }
                Ok(None) => false,
                Err(err) => {
                    warn!(pid = active.pid, error = %err, "failed checking --settings child status");
                    true
                }
            }
        } else {
            false
        };
        if exited {
            self.active = None;
        }
        self.reap_closing_children();
    }

    fn reap_closing_children(&mut self) {
        let mut idx = 0;
        while idx < self.closing_children.len() {
            let pid = self.closing_children[idx].id();
            match self.closing_children[idx].try_wait() {
                Ok(Some(status)) => {
                    info!(
                        pid,
                        status = %status,
                        "reaped closing --settings subprocess"
                    );
                    let mut child = self.closing_children.swap_remove(idx);
                    let _ = child.wait();
                }
                Ok(None) => idx += 1,
                Err(err) => {
                    warn!(pid, error = %err, "failed checking closing --settings child status; dropping handle");
                    let mut child = self.closing_children.swap_remove(idx);
                    let _ = child.wait();
                }
            }
        }
    }

    fn send_to(active: &mut ActiveSettingsChild, msg: &MainToSettings) {
        if let Some(writer) = active.stdin.as_mut() {
            if let Err(err) = write_message(writer, msg) {
                warn!(pid = active.pid, error = %err, "failed writing IPC message to --settings stdin");
            }
        }
    }
}

impl Drop for SettingsProcessManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn manager_enforces_single_instance_receives_ipc_and_reaps_cleanly() {
        let mut mgr = SettingsProcessManager::new();
        assert!(mgr.active_pid().is_none());

        // Spawn a tiny POSIX shell helper that reads one line on stdin, emits ApplyConfig + Closing on stdout, and exits.
        let mut child = Command::new("/bin/sh")
            .arg("-c")
            .arg(
                "read line; \
                 printf '{\"type\":\"apply_config\",\"config\":{\"schema_version\":1,\"active_pack_id\":\"builtin-orange-cat\",\"pointer_style\":\"system\",\"pointer_scale\":1.0,\"pointer_semantic_morph\":true,\"scale\":1.5,\"offset\":[0.0,0.0],\"follow_distance\":1.0,\"follow_speed\":1.0,\"shadow_enabled\":true,\"effects_enabled\":true,\"low_power_idle\":true,\"sound_enabled\":true,\"sound_volume\":0.7,\"autostart\":false,\"pause_hotkey\":\"Ctrl+Alt+Shift+P\",\"pause_on_fullscreen\":true,\"blacklist_apps\":[],\"language\":\"auto\"}}\\n'; \
                 printf '{\"type\":\"closing\"}\\n'; \
                 read line2 || true",
            )
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("spawn test child");

        let pid = child.id();
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");

        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            while let Ok(Some(msg)) = read_message::<_, SettingsToMain>(&mut reader) {
                let closing = matches!(msg, SettingsToMain::Closing);
                if tx.send(msg).is_err() || closing {
                    break;
                }
            }
        });

        mgr.active = Some(ActiveSettingsChild {
            pid,
            child,
            stdin: Some(BufWriter::new(stdin)),
            rx,
        });

        // Calling open_or_focus while alive must NOT spawn a second child; it returns the exact same PID and sends Focus.
        let focused_pid = mgr
            .open_or_focus(
                &AppConfig::default(),
                "builtin-black-cat",
                CursorMode::Companion,
                false,
                None,
            )
            .expect("focus existing");
        assert_eq!(focused_pid, pid);

        // Give the shell helper a brief moment to emit ApplyConfig + Closing.
        let mut received = Vec::new();
        for _ in 0..40 {
            received.extend(mgr.poll_messages());
            if received
                .iter()
                .any(|m| matches!(m, SettingsToMain::Closing))
            {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }

        assert!(received.iter().any(|m| matches!(
            m,
            SettingsToMain::ApplyConfig { config, .. } if config.active_pack_id == "builtin-orange-cat" && (config.scale - 1.5).abs() < 1e-6
        )));
        assert!(received
            .iter()
            .any(|m| matches!(m, SettingsToMain::Closing)));

        // After Closing + stdin drop, the child exits and gets reaped cleanly.
        for _ in 0..20 {
            if mgr.active_pid().is_none() {
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert!(mgr.active_pid().is_none());
        let _ = writeln!(std::io::sink(), "ok");
    }
}

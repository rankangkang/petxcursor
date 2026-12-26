use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use tracing::{info, warn};

/// Platform-idiomatic default pause/resume shortcut label.
#[cfg(target_os = "macos")]
pub const DEFAULT_HOTKEY_LABEL: &str = "Cmd+Option+Ctrl+P";

#[cfg(not(target_os = "macos"))]
pub const DEFAULT_HOTKEY_LABEL: &str = "Ctrl+Alt+Shift+P";

/// Manages the global pause/show hotkey without blocking normal system input.
pub struct HotkeyController {
    _manager: Option<GlobalHotKeyManager>,
    hotkey_id: Option<u32>,
    label: String,
}

impl HotkeyController {
    pub fn register(configured: &str) -> Self {
        let effective = resolve_hotkey_spec(configured);
        let Some(hotkey) = parse_hotkey(&effective) else {
            warn!(
                hotkey = %effective,
                "could not parse pause hotkey; falling back to default"
            );
            return Self::register_fallback();
        };

        match GlobalHotKeyManager::new() {
            Ok(manager) => match manager.register(hotkey) {
                Ok(()) => {
                    info!(hotkey = %effective, "registered global pause/resume hotkey");
                    Self {
                        _manager: Some(manager),
                        hotkey_id: Some(hotkey.id()),
                        label: effective,
                    }
                }
                Err(err) => {
                    warn!(
                        hotkey = %effective,
                        error = %err,
                        "failed to register global hotkey (may already be claimed by another app)"
                    );
                    Self {
                        _manager: Some(manager),
                        hotkey_id: None,
                        label: effective,
                    }
                }
            },
            Err(err) => {
                warn!(error = %err, "failed to initialize global hotkey manager");
                Self {
                    _manager: None,
                    hotkey_id: None,
                    label: effective,
                }
            }
        }
    }

    fn register_fallback() -> Self {
        let fallback = parse_hotkey(DEFAULT_HOTKEY_LABEL);
        if let (Ok(manager), Some(hk)) = (GlobalHotKeyManager::new(), fallback) {
            if manager.register(hk).is_ok() {
                return Self {
                    _manager: Some(manager),
                    hotkey_id: Some(hk.id()),
                    label: DEFAULT_HOTKEY_LABEL.to_string(),
                };
            }
        }
        Self {
            _manager: None,
            hotkey_id: None,
            label: DEFAULT_HOTKEY_LABEL.to_string(),
        }
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// Returns `true` if the global pause/show hotkey was pressed since the last poll.
    pub fn poll_triggered(&self) -> bool {
        let Some(expected_id) = self.hotkey_id else {
            return false;
        };
        let mut triggered = false;
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if event.id == expected_id && event.state == HotKeyState::Pressed {
                triggered = true;
            }
        }
        triggered
    }
}

fn resolve_hotkey_spec(configured: &str) -> String {
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        return DEFAULT_HOTKEY_LABEL.to_string();
    }
    // Map the cross-platform config default onto macOS's ergonomic Cmd+Option+Ctrl+P shortcut.
    #[cfg(target_os = "macos")]
    if trimmed.eq_ignore_ascii_case("Ctrl+Alt+Shift+P") {
        return DEFAULT_HOTKEY_LABEL.to_string();
    }
    trimmed.to_string()
}

/// Parses human-readable shortcut strings such as `"Cmd+Option+Ctrl+P"` or `"Ctrl+Alt+Shift+P"`.
pub fn parse_hotkey(spec: &str) -> Option<HotKey> {
    let mut modifiers = Modifiers::empty();
    let mut key: Option<Code> = None;

    for raw in spec.split('+') {
        let token = raw.trim().to_ascii_lowercase();
        match token.as_str() {
            "ctrl" | "control" => modifiers |= Modifiers::CONTROL,
            "alt" | "option" | "opt" => modifiers |= Modifiers::ALT,
            "shift" => modifiers |= Modifiers::SHIFT,
            "cmd" | "command" | "super" | "meta" | "win" => modifiers |= Modifiers::META,
            other => {
                key = parse_key_code(other);
            }
        }
    }

    let code = key?;
    let mods = if modifiers.is_empty() {
        None
    } else {
        Some(modifiers)
    };
    Some(HotKey::new(mods, code))
}

fn parse_key_code(token: &str) -> Option<Code> {
    match token {
        "a" => Some(Code::KeyA),
        "b" => Some(Code::KeyB),
        "c" => Some(Code::KeyC),
        "d" => Some(Code::KeyD),
        "e" => Some(Code::KeyE),
        "f" => Some(Code::KeyF),
        "g" => Some(Code::KeyG),
        "h" => Some(Code::KeyH),
        "i" => Some(Code::KeyI),
        "j" => Some(Code::KeyJ),
        "k" => Some(Code::KeyK),
        "l" => Some(Code::KeyL),
        "m" => Some(Code::KeyM),
        "n" => Some(Code::KeyN),
        "o" => Some(Code::KeyO),
        "p" => Some(Code::KeyP),
        "q" => Some(Code::KeyQ),
        "r" => Some(Code::KeyR),
        "s" => Some(Code::KeyS),
        "t" => Some(Code::KeyT),
        "u" => Some(Code::KeyU),
        "v" => Some(Code::KeyV),
        "w" => Some(Code::KeyW),
        "x" => Some(Code::KeyX),
        "y" => Some(Code::KeyY),
        "z" => Some(Code::KeyZ),
        "0" => Some(Code::Digit0),
        "1" => Some(Code::Digit1),
        "2" => Some(Code::Digit2),
        "3" => Some(Code::Digit3),
        "4" => Some(Code::Digit4),
        "5" => Some(Code::Digit5),
        "6" => Some(Code::Digit6),
        "7" => Some(Code::Digit7),
        "8" => Some(Code::Digit8),
        "9" => Some(Code::Digit9),
        "space" => Some(Code::Space),
        "f1" => Some(Code::F1),
        "f2" => Some(Code::F2),
        "f3" => Some(Code::F3),
        "f4" => Some(Code::F4),
        "f5" => Some(Code::F5),
        "f6" => Some(Code::F6),
        "f7" => Some(Code::F7),
        "f8" => Some(Code::F8),
        "f9" => Some(Code::F9),
        "f10" => Some(Code::F10),
        "f11" => Some(Code::F11),
        "f12" => Some(Code::F12),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_macos_and_windows_default_hotkeys() {
        let mac = parse_hotkey("Cmd+Option+Ctrl+P").expect("parse mac hotkey");
        let win = parse_hotkey("Ctrl+Alt+Shift+P").expect("parse win hotkey");
        assert_ne!(mac.id(), win.id());
        assert!(parse_hotkey("InvalidKeyName").is_none());
    }
}

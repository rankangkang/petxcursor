use crate::config::{AppConfig, CursorMode, PointerStyle};
use crate::state_machine::PetAction;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Write};
use thiserror::Error;

/// Upper bound for a single IPC JSON line (256 KiB) to guard against malformed streams.
pub const MAX_IPC_LINE_BYTES: usize = 256 * 1024;

/// Messages sent from the resident main process to the on-demand `--settings` subprocess.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MainToSettings {
    Focus,
    ConfigSync {
        config: AppConfig,
    },
    StatusUpdate {
        active_pack_id: String,
        pointer_style: PointerStyle,
        cursor_mode: CursorMode,
        paused: bool,
        #[serde(default)]
        auto_paused_reason: Option<String>,
    },
    Shutdown,
}

/// Messages sent from the `--settings` subprocess back to the resident main process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SettingsToMain {
    ApplyConfig {
        config: AppConfig,
        #[serde(default = "default_true")]
        persist: bool,
    },
    ReloadPacks {
        select: Option<String>,
    },
    PreviewAction {
        action: PetAction,
    },
    TestSound {
        action: PetAction,
    },
    Closing,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("IPC message exceeds maximum line size ({0} bytes)")]
    LineTooLong(usize),
    #[error("failed to serialize or deserialize IPC JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("IPC stream IO error: {0}")]
    Io(#[from] std::io::Error),
}

/// Encodes a message as a single newline-terminated JSON line.
pub fn encode_json_line<T: Serialize>(msg: &T) -> Result<String, IpcError> {
    let mut line = serde_json::to_string(msg)?;
    if line.len() + 1 > MAX_IPC_LINE_BYTES {
        return Err(IpcError::LineTooLong(line.len() + 1));
    }
    line.push('\n');
    Ok(line)
}

/// Decodes a single JSON line (trailing newline optional).
pub fn decode_json_line<T: DeserializeOwned>(line: &str) -> Result<T, IpcError> {
    if line.len() > MAX_IPC_LINE_BYTES {
        return Err(IpcError::LineTooLong(line.len()));
    }
    Ok(serde_json::from_str(line.trim())?)
}

/// Writes one JSON-Line message and flushes immediately.
pub fn write_message<W: Write, T: Serialize>(writer: &mut W, msg: &T) -> Result<(), IpcError> {
    let line = encode_json_line(msg)?;
    writer.write_all(line.as_bytes())?;
    writer.flush()?;
    Ok(())
}

/// Reads the next non-empty JSON-Line message from `reader`. Returns `Ok(None)` on clean EOF.
pub fn read_message<R: BufRead, T: DeserializeOwned>(
    reader: &mut R,
) -> Result<Option<T>, IpcError> {
    let mut buf = String::new();
    loop {
        buf.clear();
        let n = reader.read_line(&mut buf)?;
        if n == 0 {
            return Ok(None);
        }
        if buf.len() > MAX_IPC_LINE_BYTES {
            return Err(IpcError::LineTooLong(buf.len()));
        }
        if !buf.trim().is_empty() {
            return Ok(Some(decode_json_line(&buf)?));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn json_lines_round_trip_both_directions() {
        let mut wire = Vec::new();
        let msgs = vec![
            MainToSettings::Focus,
            MainToSettings::ConfigSync {
                config: AppConfig::default(),
            },
            MainToSettings::StatusUpdate {
                active_pack_id: "builtin-black-cat".to_string(),
                pointer_style: PointerStyle::SoftDot,
                cursor_mode: CursorMode::Companion,
                paused: false,
                auto_paused_reason: Some("Blacklisted: TextEdit".to_string()),
            },
            MainToSettings::Shutdown,
        ];

        for msg in &msgs {
            write_message(&mut wire, msg).expect("write");
        }

        let mut reader = Cursor::new(wire);
        let mut decoded = Vec::new();
        while let Some(msg) = read_message::<_, MainToSettings>(&mut reader).expect("read") {
            decoded.push(msg);
        }
        assert_eq!(decoded, msgs);

        let reply = SettingsToMain::ReloadPacks {
            select: Some("custom-neko".to_string()),
        };
        let line = encode_json_line(&reply).expect("encode");
        assert!(line.ends_with('\n'));
        assert!(line.contains("\"type\":\"reload_packs\""));
        let parsed: SettingsToMain = decode_json_line(&line).expect("decode");
        assert_eq!(parsed, reply);
    }

    #[test]
    fn apply_config_persist_defaults_to_true_for_legacy_messages() {
        let msg = SettingsToMain::ApplyConfig {
            config: AppConfig::default(),
            persist: true,
        };
        let mut value = serde_json::to_value(&msg).expect("serialize");
        value.as_object_mut().expect("object").remove("persist");
        let decoded: SettingsToMain = serde_json::from_value(value).expect("decode legacy");
        assert_eq!(decoded, msg);

        let transient = SettingsToMain::ApplyConfig {
            config: AppConfig::default(),
            persist: false,
        };
        let line = encode_json_line(&transient).expect("encode transient");
        assert_eq!(
            decode_json_line::<SettingsToMain>(&line).expect("decode transient"),
            transient
        );
    }
}

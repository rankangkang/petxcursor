use crate::{Autostart, PlatformError};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use tracing::info;
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "petxcursor";

/// Windows per-user login autostart backed by `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
#[derive(Debug, Clone)]
pub struct WindowsAutostart {
    exe_path: PathBuf,
}

impl WindowsAutostart {
    pub fn new() -> Result<Self, PlatformError> {
        let exe_path = std::env::current_exe().map_err(|e| {
            PlatformError::OsFailure(format!("failed to resolve current executable path: {e}"))
        })?;
        Ok(Self { exe_path })
    }

    fn formatted_command(&self) -> String {
        format!("\"{}\"", self.exe_path.display())
    }
}

impl Autostart for WindowsAutostart {
    fn is_enabled(&self) -> Result<bool, PlatformError> {
        let subkey_w = to_wide_nul(RUN_SUBKEY);
        let value_w = to_wide_nul(VALUE_NAME);
        let mut hkey = HKEY::default();

        unsafe {
            let status = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                Some(0),
                KEY_READ,
                &mut hkey,
            );
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(false);
            }
            if status.is_err() {
                return Err(PlatformError::OsFailure(format!(
                    "RegOpenKeyExW failed for HKCU\\{RUN_SUBKEY}: {status:?}"
                )));
            }

            let mut data_len = 0u32;
            let q_status = RegQueryValueExW(
                hkey,
                PCWSTR(value_w.as_ptr()),
                None,
                None,
                None,
                Some(&mut data_len),
            );
            let _ = RegCloseKey(hkey);

            if q_status == ERROR_FILE_NOT_FOUND {
                return Ok(false);
            }
            if q_status.is_err() {
                return Err(PlatformError::OsFailure(format!(
                    "RegQueryValueExW failed for {VALUE_NAME}: {q_status:?}"
                )));
            }
            Ok(data_len > 2)
        }
    }

    fn set_enabled(&mut self, enabled: bool) -> Result<(), PlatformError> {
        let subkey_w = to_wide_nul(RUN_SUBKEY);
        let value_w = to_wide_nul(VALUE_NAME);

        unsafe {
            if enabled {
                let mut hkey = HKEY::default();
                let status = RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(subkey_w.as_ptr()),
                    Some(0),
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &mut hkey,
                    None,
                );
                if status.is_err() {
                    return Err(PlatformError::OsFailure(format!(
                        "RegCreateKeyExW failed for HKCU\\{RUN_SUBKEY}: {status:?}"
                    )));
                }

                let cmd_w = to_wide_nul(&self.formatted_command());
                let byte_slice = std::slice::from_raw_parts(
                    cmd_w.as_ptr().cast::<u8>(),
                    cmd_w.len() * std::mem::size_of::<u16>(),
                );
                let set_status = RegSetValueExW(
                    hkey,
                    PCWSTR(value_w.as_ptr()),
                    Some(0),
                    REG_SZ,
                    Some(byte_slice),
                );
                let _ = RegCloseKey(hkey);
                if set_status.is_err() {
                    return Err(PlatformError::OsFailure(format!(
                        "RegSetValueExW failed for {VALUE_NAME}: {set_status:?}"
                    )));
                }
                info!(exe = %self.exe_path.display(), "registered Windows HKCU Run autostart entry");
                Ok(())
            } else {
                let mut hkey = HKEY::default();
                let status = RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(subkey_w.as_ptr()),
                    Some(0),
                    KEY_SET_VALUE,
                    &mut hkey,
                );
                if status == ERROR_FILE_NOT_FOUND {
                    return Ok(());
                }
                if status.is_err() {
                    return Err(PlatformError::OsFailure(format!(
                        "RegOpenKeyExW failed for HKCU\\{RUN_SUBKEY}: {status:?}"
                    )));
                }

                let del_status = RegDeleteValueW(hkey, PCWSTR(value_w.as_ptr()));
                let _ = RegCloseKey(hkey);
                if del_status == ERROR_FILE_NOT_FOUND || del_status.is_ok() {
                    info!("removed Windows HKCU Run autostart entry");
                    Ok(())
                } else {
                    Err(PlatformError::OsFailure(format!(
                        "RegDeleteValueW failed for {VALUE_NAME}: {del_status:?}"
                    )))
                }
            }
        }
    }
}

fn to_wide_nul(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

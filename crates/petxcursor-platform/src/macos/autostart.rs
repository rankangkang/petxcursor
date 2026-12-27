use crate::{Autostart, PlatformError};
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject};
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

const LAUNCH_AGENT_LABEL: &str = "io.petxcursor.petxcursor";
const SERVICE_MANAGEMENT_FRAMEWORK: &str =
    "/System/Library/Frameworks/ServiceManagement.framework/ServiceManagement";

/// macOS login autostart manager.
///
/// When running from an `.app` bundle on macOS 13+, prefers Apple's `SMAppService.mainAppService`,
/// automatically falling back to a user LaunchAgent plist (`~/Library/LaunchAgents/io.petxcursor.petxcursor.plist`)
/// for unsigned development builds or standalone binaries.
#[derive(Debug, Clone)]
pub struct MacAutostart {
    plist_path: PathBuf,
    exe_path: PathBuf,
    use_sm_app_service: bool,
}

impl MacAutostart {
    pub fn new() -> Result<Self, PlatformError> {
        let exe_path = std::env::current_exe().map_err(|e| {
            PlatformError::OsFailure(format!("failed to resolve current executable path: {e}"))
        })?;
        let home = std::env::var_os("HOME").ok_or_else(|| {
            PlatformError::OsFailure("HOME environment variable is not set".into())
        })?;
        let plist_path = PathBuf::from(home)
            .join("Library")
            .join("LaunchAgents")
            .join(format!("{LAUNCH_AGENT_LABEL}.plist"));
        let use_sm_app_service = is_inside_app_bundle(&exe_path);

        Ok(Self {
            plist_path,
            exe_path,
            use_sm_app_service,
        })
    }

    /// Constructs a LaunchAgent-backed instance targeting explicit paths (used in unit tests).
    pub fn with_paths(plist_path: PathBuf, exe_path: PathBuf) -> Self {
        Self {
            plist_path,
            exe_path,
            use_sm_app_service: false,
        }
    }

    pub fn plist_path(&self) -> &Path {
        &self.plist_path
    }

    fn write_launch_agent(&self) -> Result<(), PlatformError> {
        if let Some(parent) = self.plist_path.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                PlatformError::OsFailure(format!(
                    "failed to create LaunchAgents directory {}: {e}",
                    parent.display()
                ))
            })?;
        }
        let xml = render_launch_agent_plist(&self.exe_path);
        let tmp_path = self
            .plist_path
            .with_extension(format!("plist.tmp.{}", std::process::id()));
        fs::write(&tmp_path, xml.as_bytes()).map_err(|e| {
            PlatformError::OsFailure(format!(
                "failed to write LaunchAgent temp file {}: {e}",
                tmp_path.display()
            ))
        })?;
        fs::rename(&tmp_path, &self.plist_path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            PlatformError::OsFailure(format!(
                "failed to install LaunchAgent plist {}: {e}",
                self.plist_path.display()
            ))
        })?;
        info!(path = %self.plist_path.display(), "installed macOS LaunchAgent autostart plist");
        Ok(())
    }

    fn remove_launch_agent(&self) -> Result<(), PlatformError> {
        if self.plist_path.exists() {
            fs::remove_file(&self.plist_path).map_err(|e| {
                PlatformError::OsFailure(format!(
                    "failed to remove LaunchAgent plist {}: {e}",
                    self.plist_path.display()
                ))
            })?;
            info!(path = %self.plist_path.display(), "removed macOS LaunchAgent autostart plist");
        }
        Ok(())
    }
}

impl Autostart for MacAutostart {
    fn is_enabled(&self) -> Result<bool, PlatformError> {
        if self.use_sm_app_service {
            if let Some(enabled) = try_sm_app_service_is_enabled() {
                if enabled {
                    return Ok(true);
                }
            }
        }
        Ok(self.plist_path.is_file())
    }

    fn set_enabled(&mut self, enabled: bool) -> Result<(), PlatformError> {
        if self.use_sm_app_service {
            match try_sm_app_service_set_enabled(enabled) {
                Ok(()) => {
                    // Clean up any legacy LaunchAgent plist when SMAppService succeeds.
                    let _ = self.remove_launch_agent();
                    return Ok(());
                }
                Err(reason) => {
                    debug!(
                        reason = %reason,
                        "SMAppService unavailable or declined; falling back to LaunchAgent plist"
                    );
                }
            }
        }

        if enabled {
            self.write_launch_agent()
        } else {
            self.remove_launch_agent()
        }
    }
}

fn is_inside_app_bundle(exe_path: &Path) -> bool {
    let mut comps = exe_path.components().rev();
    // Expect .../<Name>.app/Contents/MacOS/<binary>
    let _bin = comps.next();
    let macos = comps.next().and_then(|c| c.as_os_str().to_str());
    let contents = comps.next().and_then(|c| c.as_os_str().to_str());
    let bundle = comps.next().and_then(|c| c.as_os_str().to_str());
    matches!((macos, contents), (Some("MacOS"), Some("Contents")))
        && bundle.is_some_and(|name| name.ends_with(".app"))
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Renders a valid macOS LaunchAgent XML property list for `exe_path`.
pub fn render_launch_agent_plist(exe_path: &Path) -> String {
    let escaped = xml_escape(&exe_path.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LAUNCH_AGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{escaped}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <false/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#
    )
}

fn load_sm_app_service_class() -> Option<&'static AnyClass> {
    if let Some(cls) = AnyClass::get(c"SMAppService") {
        return Some(cls);
    }
    if let Ok(path) = CString::new(SERVICE_MANAGEMENT_FRAMEWORK) {
        unsafe {
            let handle = libc::dlopen(path.as_ptr(), libc::RTLD_LAZY);
            if handle.is_null() {
                return None;
            }
        }
    }
    AnyClass::get(c"SMAppService")
}

fn try_sm_app_service_is_enabled() -> Option<bool> {
    let cls = load_sm_app_service_class()?;
    unsafe {
        let service: *mut AnyObject = msg_send![cls, mainAppService];
        if service.is_null() {
            return None;
        }
        // SMAppServiceStatusEnabled == 1
        let status: isize = msg_send![service, status];
        Some(status == 1)
    }
}

fn try_sm_app_service_set_enabled(enabled: bool) -> Result<(), String> {
    let cls = load_sm_app_service_class()
        .ok_or_else(|| "SMAppService class unavailable on this macOS version".to_string())?;
    unsafe {
        let service: *mut AnyObject = msg_send![cls, mainAppService];
        if service.is_null() {
            return Err("SMAppService.mainAppService returned nil".to_string());
        }
        let mut err: *mut AnyObject = std::ptr::null_mut();
        let ok: bool = if enabled {
            msg_send![service, registerAndReturnError: &mut err]
        } else {
            msg_send![service, unregisterAndReturnError: &mut err]
        };
        if ok {
            info!(enabled, "updated macOS SMAppService login item");
            Ok(())
        } else {
            warn!(enabled, "SMAppService register/unregister returned false");
            Err("SMAppService operation returned false".to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_agent_plist_round_trip_and_xml_escaping() {
        let dir =
            std::env::temp_dir().join(format!("petxcursor-autostart-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let plist = dir
            .join("LaunchAgents")
            .join("io.petxcursor.petxcursor.plist");
        let exe = PathBuf::from("/Applications/Pet & Cursor.app/Contents/MacOS/petxcursor");

        assert!(is_inside_app_bundle(&exe));
        assert!(!is_inside_app_bundle(Path::new(
            "/usr/local/bin/petxcursor"
        )));

        let mut auto = MacAutostart::with_paths(plist.clone(), exe);
        assert!(!auto.is_enabled().expect("initial disabled"));

        auto.set_enabled(true).expect("enable autostart");
        assert!(auto.is_enabled().expect("enabled after write"));
        let contents = fs::read_to_string(&plist).expect("read plist");
        assert!(contents.contains("io.petxcursor.petxcursor"));
        assert!(contents.contains("Pet &amp; Cursor.app"));

        auto.set_enabled(false).expect("disable autostart");
        assert!(!auto.is_enabled().expect("disabled after remove"));

        let _ = fs::remove_dir_all(&dir);
    }
}

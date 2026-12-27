use std::env;
use std::process::ExitCode;

/// Intercepts `--watchdog <parent_pid>` at the very top of `main()` before any tracing,
/// UI, overlay, or sprite subsystems initialize, keeping Windows watchdog memory at 2–3 MB.
pub fn maybe_run_watchdog_early() -> Option<ExitCode> {
    let mut args = env::args().skip(1);
    let first = args.next()?;
    if first != "--watchdog" {
        return None;
    }

    let Some(pid_arg) = args.next() else {
        eprintln!("error: --watchdog requires <parent_pid>");
        return Some(ExitCode::FAILURE);
    };

    let Ok(parent_pid) = pid_arg.parse::<u32>() else {
        eprintln!("error: invalid parent_pid '{pid_arg}'");
        return Some(ExitCode::FAILURE);
    };
    if parent_pid == 0 {
        eprintln!("error: parent_pid must be > 0");
        return Some(ExitCode::FAILURE);
    }

    #[cfg(target_os = "windows")]
    {
        match petxcursor_platform::windows::run_watchdog(parent_pid) {
            Ok(()) => Some(ExitCode::SUCCESS),
            Err(err) => {
                eprintln!("petxcursor watchdog failed: {err}");
                Some(ExitCode::FAILURE)
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        println!(
            "petxcursor --watchdog (parent_pid={parent_pid}) is only active on Windows; macOS restores cursors via in-process CGS lifecycle guards."
        );
        Some(ExitCode::SUCCESS)
    }
}

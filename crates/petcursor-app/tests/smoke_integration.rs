use std::process::Command;
use tempfile::tempdir;

#[test]
fn cli_smoke_check_renders_all_expected_pngs_and_passes() {
    let dir = tempdir().expect("tempdir");
    let exe = env!("CARGO_BIN_EXE_petcursor-app");

    let output = Command::new(exe)
        .arg("--smoke-check")
        .arg(dir.path())
        .output()
        .expect("run petcursor-app --smoke-check");

    assert!(
        output.status.success(),
        "smoke-check failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("smoke-check PASSED"));
    assert!(stdout.contains("builtin-black-cat"));
    assert!(stdout.contains("builtin-orange-cat"));
    assert!(stdout.contains("builtin-tuxedo-cat"));
    assert!(stdout.contains("builtin-calico-cat"));

    for filename in [
        "cat-sprites-showcase.png",
        "black-cat-frames.png",
        "orange-cat-frames.png",
        "cursor-morph-strip.png",
    ] {
        let p = dir.path().join(filename);
        let meta = std::fs::metadata(&p).expect("generated png exists");
        assert!(meta.len() > 1000, "{filename} should be a non-trivial PNG");
    }
}

#[test]
fn cli_export_template_creates_valid_reloadable_pack() {
    let dir = tempdir().expect("tempdir");
    let exe = env!("CARGO_BIN_EXE_petcursor-app");

    let output = Command::new(exe)
        .args(["--export-template"])
        .arg(dir.path())
        .args(["--pack", "builtin-orange-cat"])
        .output()
        .expect("run petcursor-app --export-template");

    assert!(
        output.status.success(),
        "export-template failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(dir.path().join("pack.toml").exists());
    assert!(dir.path().join("icon.png").exists());
    assert!(dir.path().join("sprites/sheet.png").exists());
}

#[test]
fn cli_watchdog_validates_parent_pid_argument() {
    let exe = env!("CARGO_BIN_EXE_petcursor-app");

    let missing = Command::new(exe)
        .arg("--watchdog")
        .output()
        .expect("run --watchdog without pid");
    assert!(!missing.status.success());

    let invalid = Command::new(exe)
        .args(["--watchdog", "not-a-pid"])
        .output()
        .expect("run --watchdog with invalid pid");
    assert!(!invalid.status.success());

    #[cfg(not(target_os = "windows"))]
    {
        let ok = Command::new(exe)
            .args(["--watchdog", "12345"])
            .output()
            .expect("run --watchdog on non-windows");
        assert!(ok.status.success());
    }
}

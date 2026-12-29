use std::process::Command;
use tempfile::tempdir;

#[test]
fn cli_smoke_check_renders_all_expected_pngs_and_passes() {
    let dir = tempdir().expect("tempdir");
    let exe = env!("CARGO_BIN_EXE_petxcursor");

    let output = Command::new(exe)
        .arg("--smoke-check")
        .arg(dir.path())
        .output()
        .expect("run petxcursor --smoke-check");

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
    assert!(stdout.contains("builtin-shiba-yellow"));
    assert!(stdout.contains("builtin-shiba-black"));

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
    let exe = env!("CARGO_BIN_EXE_petxcursor");

    let output = Command::new(exe)
        .args(["--export-template"])
        .arg(dir.path())
        .args(["--pack", "builtin-orange-cat"])
        .output()
        .expect("run petxcursor --export-template");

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
    let exe = env!("CARGO_BIN_EXE_petxcursor");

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

#[test]
fn cli_export_icon_generates_valid_png_and_ico() {
    let dir = tempdir().expect("tempdir");
    let exe = env!("CARGO_BIN_EXE_petxcursor");

    let png_path = dir.path().join("petxcursor.png");
    let png_out = Command::new(exe)
        .arg("--export-icon")
        .arg(&png_path)
        .args(["--size", "256"])
        .output()
        .expect("run --export-icon png");
    assert!(
        png_out.status.success(),
        "export png failed: {}",
        String::from_utf8_lossy(&png_out.stderr)
    );
    let png_bytes = std::fs::read(&png_path).expect("read png");
    assert!(png_bytes.starts_with(&[0x89, b'P', b'N', b'G']));
    assert!(png_bytes.len() > 2000);

    let ico_path = dir.path().join("petxcursor.ico");
    let ico_out = Command::new(exe)
        .arg("--export-icon")
        .arg(&ico_path)
        .output()
        .expect("run --export-icon ico");
    assert!(
        ico_out.status.success(),
        "export ico failed: {}",
        String::from_utf8_lossy(&ico_out.stderr)
    );
    let ico_bytes = std::fs::read(&ico_path).expect("read ico");
    // Standard ICO header: reserved=0, type=1, count=4.
    assert_eq!(&ico_bytes[0..6], &[0, 0, 1, 0, 4, 0]);
}

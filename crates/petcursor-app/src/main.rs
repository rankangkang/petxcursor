mod companion;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod hotkey;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod resident;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod settings_proc;
mod smoke;
#[cfg(any(target_os = "macos", target_os = "windows"))]
mod tray;
mod watchdog_win;

use petcursor_pack::{
    export_pack_template, load_pack_from_dir, BUILTIN_BLACK_CAT_ID, BUILTIN_CALICO_CAT_ID,
    BUILTIN_ORANGE_CAT_ID, BUILTIN_TUXEDO_CAT_ID,
};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    // Intercept `--watchdog <pid>` BEFORE initializing tracing, UI, or rendering subsystems.
    if let Some(code) = watchdog_win::maybe_run_watchdog_early() {
        return code;
    }

    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || matches!(args[0].as_str(), "--pack" | "--scale" | "--mode") {
        return launch_resident(&args);
    }

    match args[0].as_str() {
        "--help" | "-h" => {
            print_usage();
            ExitCode::SUCCESS
        }
        "--smoke-check" => {
            let output_dir = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("smoke-output"));
            match smoke::run_smoke_check(&output_dir) {
                Ok(report) => {
                    println!("PetCursor M0 smoke-check PASSED");
                    println!("Loaded packs:");
                    for pack in &report.packs_loaded {
                        println!("  - {pack}");
                    }
                    println!(
                        "Simulation: {} steps, {} overlay frames presented, {} pixmap allocation(s)",
                        report.simulation_steps,
                        report.overlay_frames_presented,
                        report.compositor_reallocations
                    );
                    let states: Vec<&str> =
                        report.states_observed.iter().map(|s| s.as_str()).collect();
                    println!("Observed states: {}", states.join(", "));
                    println!("Artifacts written:");
                    println!("  - showcase:      {}", report.showcase_png.display());
                    println!(
                        "  - black-cat:     {}",
                        report.black_cat_strip_png.display()
                    );
                    println!(
                        "  - orange-cat:    {}",
                        report.orange_cat_strip_png.display()
                    );
                    println!("  - cursor-morph:  {}", report.morph_strip_png.display());
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("PetCursor smoke-check FAILED: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        "--export-template" => {
            let Some(dest) = args.get(1) else {
                eprintln!("error: --export-template requires <dir>");
                print_usage();
                return ExitCode::FAILURE;
            };
            let mut pack_id = BUILTIN_BLACK_CAT_ID;
            let mut i = 2;
            while i < args.len() {
                if args[i] == "--pack" {
                    if let Some(id) = args.get(i + 1) {
                        pack_id = id.as_str();
                        i += 2;
                        continue;
                    } else {
                        eprintln!(
                            "error: --pack requires an id ({BUILTIN_BLACK_CAT_ID} | {BUILTIN_ORANGE_CAT_ID} | {BUILTIN_TUXEDO_CAT_ID} | {BUILTIN_CALICO_CAT_ID})"
                        );
                        return ExitCode::FAILURE;
                    }
                }
                i += 1;
            }

            let dest_path = PathBuf::from(dest);
            match export_pack_template(pack_id, &dest_path) {
                Ok(exported) => match load_pack_from_dir(&exported.root_dir) {
                    Ok(reloaded) => {
                        println!(
                            "Exported pet pack template '{}' ({} animations) to {}",
                            reloaded.id(),
                            reloaded.clips.len(),
                            exported.root_dir.display()
                        );
                        println!("  - {}", exported.manifest_path.display());
                        println!("  - {}", exported.sheet_path.display());
                        println!("  - {}", exported.icon_path.display());
                        ExitCode::SUCCESS
                    }
                    Err(err) => {
                        eprintln!("Exported template failed round-trip validation: {err}");
                        ExitCode::FAILURE
                    }
                },
                Err(err) => {
                    eprintln!("Failed to export template '{pack_id}': {err}");
                    ExitCode::FAILURE
                }
            }
        }
        "--settings" => {
            let opts = petcursor_settings::SettingsLaunchOptions::default();
            match petcursor_settings::run_settings_window(opts) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("PetCursor settings UI failed: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        other => {
            eprintln!("Unknown argument: {other}");
            print_usage();
            ExitCode::FAILURE
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
fn launch_resident(args: &[String]) -> ExitCode {
    use petcursor_core::config::CursorMode;

    let mut opts = resident::ResidentOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--pack" => {
                let Some(id) = args.get(i + 1) else {
                    eprintln!(
                        "error: --pack requires an id ({BUILTIN_BLACK_CAT_ID} | {BUILTIN_ORANGE_CAT_ID} | {BUILTIN_TUXEDO_CAT_ID} | {BUILTIN_CALICO_CAT_ID})"
                    );
                    return ExitCode::FAILURE;
                };
                opts.initial_pack_override = Some(id.clone());
                i += 2;
            }
            "--mode" => {
                let Some(raw) = args.get(i + 1) else {
                    eprintln!("error: --mode requires 'companion' or 'replace'");
                    return ExitCode::FAILURE;
                };
                match raw.as_str() {
                    "companion" => opts.initial_mode_override = Some(CursorMode::Companion),
                    "replace" => opts.initial_mode_override = Some(CursorMode::Replace),
                    _ => {
                        eprintln!("error: invalid --mode value '{raw}' (expected 'companion' or 'replace')");
                        return ExitCode::FAILURE;
                    }
                }
                i += 2;
            }
            "--scale" => {
                let Some(raw) = args.get(i + 1) else {
                    eprintln!("error: --scale requires a number (e.g. 1.0)");
                    return ExitCode::FAILURE;
                };
                match raw.parse::<f32>() {
                    Ok(v) if v.is_finite() => opts.scale_override = Some(v),
                    _ => {
                        eprintln!("error: invalid --scale value '{raw}'");
                        return ExitCode::FAILURE;
                    }
                }
                i += 2;
            }
            other => {
                eprintln!("Unknown argument: {other}");
                print_usage();
                return ExitCode::FAILURE;
            }
        }
    }

    match resident::run_resident(opts) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("PetCursor resident runtime failed: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn launch_resident(_args: &[String]) -> ExitCode {
    println!(
        "PetCursor v{} native desktop overlay is supported on macOS and Windows.",
        env!("CARGO_PKG_VERSION")
    );
    println!("On headless/Linux environments, use --smoke-check or --export-template.");
    println!();
    print_usage();
    ExitCode::SUCCESS
}

fn print_usage() {
    println!("Usage: petcursor-app [COMMAND]");
    println!();
    println!("Default (no command): launch native desktop companion overlay + system tray");
    println!("  [--pack <id>] [--mode companion|replace] [--scale <f32>]  Optional startup overrides");
    println!();
    println!("Commands:");
    println!("  --smoke-check [output_dir]                 Load built-in black & orange cats, run simulation, render showcase PNGs");
    println!("  --export-template <dir> [--pack <id>]      Export editable PetPack v1 template (default: {BUILTIN_BLACK_CAT_ID})");
    println!("  --settings                                 Launch on-demand egui settings & live preview subprocess");
    println!("  --watchdog <pid>                           Launch Windows cursor recovery watchdog");
    println!("  --help, -h                                 Print this help message");
}

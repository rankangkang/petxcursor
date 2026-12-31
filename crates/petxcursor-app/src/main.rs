mod audio;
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

use petxcursor_core::config::AppConfig;
use petxcursor_core::{RigArchetype, WalkStance};
use petxcursor_pack::{
    builtin_pack, export_pack_template, load_pack, load_pack_from_dir, render_builtin_app_icon_ico,
    render_builtin_app_icon_png, BUILTIN_BLACK_CAT_ID,
};
use petxcursor_render::{
    render_pack_app_icon_ico, render_pack_app_icon_png, render_studio_app_icon_ico,
    render_studio_app_icon_png,
    rig3d::{MAX_ELLIPSOIDS, MAX_SPANS},
};
use std::env;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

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
                    println!("petxcursor M0 smoke-check PASSED");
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
                    println!(
                        "Procedural UX: {} gait switches (max_yaw_step={:.3} rad, min_abs_yaw={:.3} rad), 400px left-drag max_y_err={:.1} px, negative-monitor center=({:.1}, {:.1}) for target ({:.1}, {:.1})",
                        report.procedural_ux.gait_switches,
                        report.procedural_ux.max_yaw_step_rad,
                        report.procedural_ux.min_abs_yaw_rad,
                        report.procedural_ux.drag_400px_max_y_err_px,
                        report.procedural_ux.neg_monitor_overlay_center.x,
                        report.procedural_ux.neg_monitor_overlay_center.y,
                        report.procedural_ux.neg_monitor_target.x,
                        report.procedural_ux.neg_monitor_target.y,
                    );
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
                    eprintln!("petxcursor smoke-check FAILED: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        "--preview-rig" => {
            let mut pack_spec: Option<String> = None;
            let mut output_dir: Option<PathBuf> = None;
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--out" => {
                        if let Some(dir) = args.get(i + 1) {
                            output_dir = Some(PathBuf::from(dir));
                            i += 2;
                        } else {
                            eprintln!("error: --out requires <output-dir>");
                            return ExitCode::FAILURE;
                        }
                    }
                    "--preview-rig" => {
                        if let Some(spec) = args.get(i + 1) {
                            pack_spec = Some(spec.clone());
                            i += 2;
                        } else {
                            eprintln!("error: --preview-rig requires <pack-path-or-builtin-id>");
                            return ExitCode::FAILURE;
                        }
                    }
                    other => {
                        if pack_spec.is_none() {
                            pack_spec = Some(other.to_string());
                            i += 1;
                        } else {
                            eprintln!("Unknown argument for --preview-rig: {other}");
                            print_usage();
                            return ExitCode::FAILURE;
                        }
                    }
                }
            }
            let (Some(pack_spec), Some(output_dir)) = (pack_spec, output_dir) else {
                eprintln!("error: --preview-rig requires <pack-path-or-builtin-id> and --out <output-dir>");
                print_usage();
                return ExitCode::FAILURE;
            };
            match smoke::run_rig_preview(&pack_spec, &output_dir) {
                Ok(report) => {
                    let archetype = match report.archetype {
                        RigArchetype::Quadruped => "quadruped",
                        RigArchetype::Critter => "critter",
                        RigArchetype::Floater => "floater",
                    };
                    let stance = match report.walk_stance {
                        WalkStance::Scurry => "scurry",
                        WalkStance::Biped => "biped",
                        WalkStance::Float => "float",
                        WalkStance::Bounce => "bounce",
                    };
                    println!("petxcursor rig preview: {}", report.pack_id);
                    println!("  archetype: {archetype} | walk_stance: {stance}");
                    println!(
                        "  normal LOD:    {} ellipsoids / {} spans (limits {} / {})",
                        report.budget.normal_ellipsoids,
                        report.budget.normal_spans,
                        MAX_ELLIPSOIDS,
                        MAX_SPANS
                    );
                    println!(
                        "  hi-detail LOD: {} ellipsoids / {} spans (limits {} / {})",
                        report.budget.hi_detail_ellipsoids,
                        report.budget.hi_detail_spans,
                        MAX_ELLIPSOIDS,
                        MAX_SPANS
                    );
                    println!("Artifacts written:");
                    println!("  - {}", report.turntable_idle_png.display());
                    println!("  - {}", report.turntable_walk_png.display());
                    println!("  - {}", report.poses_sheet_png.display());
                    println!("  - {}", report.silhouette_compare_png.display());
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("petxcursor rig preview FAILED: {err}");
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
                            "error: --pack requires an id ({})",
                            petxcursor_pack::builtin_pack_ids().join(" | ")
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
                            if reloaded.manifest.rig.is_some() && reloaded.clips.is_empty() {
                                16
                            } else {
                                reloaded.clips.len()
                            },
                            exported.root_dir.display()
                        );
                        println!("  - {}", exported.manifest_path.display());
                        if !reloaded.clips.is_empty() {
                            println!("  - {}", exported.sheet_path.display());
                            println!("  - {}", exported.icon_path.display());
                        }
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
        "--export-icon" => {
            let Some(dest) = args.get(1) else {
                eprintln!("error: --export-icon requires <path.png|path.ico>");
                print_usage();
                return ExitCode::FAILURE;
            };
            let mut pack_id = BUILTIN_BLACK_CAT_ID;
            let mut size: u32 = 1024;
            let mut i = 2;
            while i < args.len() {
                match args[i].as_str() {
                    "--pack" => {
                        if let Some(id) = args.get(i + 1) {
                            pack_id = id.as_str();
                            i += 2;
                            continue;
                        } else {
                            eprintln!("error: --pack requires an id");
                            return ExitCode::FAILURE;
                        }
                    }
                    "--size" => {
                        if let Some(raw) = args.get(i + 1) {
                            match raw.parse::<u32>() {
                                Ok(v) if (16..=1024).contains(&v) => {
                                    size = v;
                                    i += 2;
                                    continue;
                                }
                                _ => {
                                    eprintln!("error: --size must be an integer in 16..=1024");
                                    return ExitCode::FAILURE;
                                }
                            }
                        } else {
                            eprintln!("error: --size requires a pixel dimension");
                            return ExitCode::FAILURE;
                        }
                    }
                    _ => i += 1,
                }
            }

            let dest_path = PathBuf::from(dest);
            let is_ico = dest_path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("ico"));

            let rendered = if is_ico {
                render_studio_app_icon_ico(pack_id)
                    .or_else(|| {
                        load_icon_pack_by_id(pack_id).and_then(|p| render_pack_app_icon_ico(&p))
                    })
                    .or_else(|| render_builtin_app_icon_ico(pack_id))
            } else {
                render_studio_app_icon_png(pack_id, size)
                    .or_else(|| {
                        load_icon_pack_by_id(pack_id)
                            .and_then(|p| render_pack_app_icon_png(&p, size))
                    })
                    .or_else(|| render_builtin_app_icon_png(pack_id, size))
            };
            let Some(bytes) = rendered else {
                eprintln!(
                    "Failed to render app icon for pet pack '{pack_id}' (not a built-in ID, installed pack ID, or valid pack path)"
                );
                return ExitCode::FAILURE;
            };

            if let Some(parent) = dest_path.parent() {
                if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
                    eprintln!("Failed to create parent directory {}", parent.display());
                    return ExitCode::FAILURE;
                }
            }
            match std::fs::write(&dest_path, &bytes) {
                Ok(()) => {
                    println!(
                        "Exported {} app icon ({} bytes) for '{}' to {}",
                        if is_ico { "ICO" } else { "PNG" },
                        bytes.len(),
                        pack_id,
                        dest_path.display()
                    );
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("Failed to write icon to {}: {err}", dest_path.display());
                    ExitCode::FAILURE
                }
            }
        }
        "--settings" => {
            let local_audio = Arc::new(Mutex::new(audio::AudioController::new(true, 0.7)));
            let opts = petxcursor_settings::SettingsLaunchOptions {
                on_test_sound: Some(Arc::new(move |action, volume, pack| {
                    if let Ok(mut ctrl) = local_audio.lock() {
                        ctrl.update_settings(true, volume);
                        ctrl.audition_action(action, Some(pack));
                    }
                })),
                ..Default::default()
            };
            match petxcursor_settings::run_settings_window(opts) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("petxcursor settings UI failed: {err}");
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
    use petxcursor_core::config::CursorMode;

    let mut opts = resident::ResidentOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--pack" => {
                let Some(id) = args.get(i + 1) else {
                    eprintln!(
                        "error: --pack requires an id ({})",
                        petxcursor_pack::builtin_pack_ids().join(" | ")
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
            eprintln!("petxcursor resident runtime failed: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn launch_resident(_args: &[String]) -> ExitCode {
    println!(
        "petxcursor v{} native desktop overlay is supported on macOS and Windows.",
        env!("CARGO_PKG_VERSION")
    );
    println!("On headless/Linux environments, use --smoke-check or --export-template.");
    println!();
    print_usage();
    ExitCode::SUCCESS
}

fn load_icon_pack_by_id(pack_id: &str) -> Option<petxcursor_pack::LoadedPetPack> {
    if let Some(p) = builtin_pack(pack_id) {
        return Some(p);
    }
    let direct = std::path::Path::new(pack_id);
    if direct.exists() {
        if let Ok(pack) = load_pack(direct) {
            return Some(pack);
        }
    }
    let dir = AppConfig::default_packs_dir()?;
    for candidate in [
        dir.join(pack_id),
        dir.join(format!("{pack_id}.petpack")),
        dir.join(format!("{pack_id}.zip")),
    ] {
        if candidate.exists() {
            if let Ok(pack) = load_pack(&candidate) {
                return Some(pack);
            }
        }
    }
    None
}

fn print_usage() {
    println!("Usage: petxcursor [COMMAND]");
    println!();
    println!("Default (no command): launch native desktop companion overlay + system tray");
    println!(
        "  [--pack <id>] [--mode companion|replace] [--scale <f32>]  Optional startup overrides"
    );
    println!();
    println!("Commands:");
    println!("  --smoke-check [output_dir]                 Load built-in black & orange cats, run simulation, render showcase PNGs");
    println!("  --preview-rig <pack|path> --out <dir>      Render turntable, pose-sheet, and golden silhouette PNGs");
    println!("  --export-template <dir> [--pack <id>]      Export editable PetPack v1 template (default: {BUILTIN_BLACK_CAT_ID})");
    println!("  --export-icon <path> [--pack <id|path>] [--size <px>]  Export high-res PNG or Windows ICO app icon");
    println!("  --settings                                 Launch on-demand egui settings & live preview subprocess");
    println!(
        "  --watchdog <pid>                           Launch Windows cursor recovery watchdog"
    );
    println!("  --help, -h                                 Print this help message");
}

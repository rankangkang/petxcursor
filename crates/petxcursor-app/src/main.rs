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

use petxcursor_pack::{
    export_pack_template, load_pack_from_dir, render_builtin_app_icon_ico,
    render_builtin_app_icon_png, BUILTIN_BLACK_CAT_ID, BUILTIN_CALICO_CAT_ID,
    BUILTIN_ORANGE_CAT_ID, BUILTIN_SHIBA_BLACK_ID, BUILTIN_SHIBA_YELLOW_ID, BUILTIN_TUXEDO_CAT_ID,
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
                            "error: --pack requires an id ({BUILTIN_BLACK_CAT_ID} | {BUILTIN_ORANGE_CAT_ID} | {BUILTIN_TUXEDO_CAT_ID} | {BUILTIN_CALICO_CAT_ID} | {BUILTIN_SHIBA_YELLOW_ID} | {BUILTIN_SHIBA_BLACK_ID})"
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
                render_studio_app_icon_ico(pack_id).or_else(|| render_builtin_app_icon_ico(pack_id))
            } else {
                render_studio_app_icon_png(pack_id, size)
                    .or_else(|| render_builtin_app_icon_png(pack_id, size))
            };
            let Some(bytes) = rendered else {
                eprintln!("Failed to render app icon for built-in pack '{pack_id}'");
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

fn render_studio_app_icon_png(pack_id: &str, size: u32) -> Option<Vec<u8>> {
    use petxcursor_core::clips::{eval_clip, ClipId};
    use petxcursor_render::{ProceduralCoat, Rig3dOptions, Rig3dRenderer};
    use tiny_skia::{
        Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point,
        SpreadMode, Transform,
    };

    let coat = ProceduralCoat::from_pack_id(pack_id)?;
    let size = size.clamp(16, 1024);
    let mut pm = Pixmap::new(size, size)?;
    let s = size as f32;

    // Warm minimalist studio squircle badge (`#F6F6F3` -> `#EAEAEA`).
    let pad = s * 0.08;
    let inner = s - pad * 2.0;
    let radius = inner * 0.225;
    let k = radius * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(pad + radius, pad);
    pb.line_to(pad + inner - radius, pad);
    pb.cubic_to(
        pad + inner - radius + k,
        pad,
        pad + inner,
        pad + radius - k,
        pad + inner,
        pad + radius,
    );
    pb.line_to(pad + inner, pad + inner - radius);
    pb.cubic_to(
        pad + inner,
        pad + inner - radius + k,
        pad + inner - radius + k,
        pad + inner,
        pad + inner - radius,
        pad + inner,
    );
    pb.line_to(pad + radius, pad + inner);
    pb.cubic_to(
        pad + radius - k,
        pad + inner,
        pad,
        pad + inner - radius + k,
        pad,
        pad + inner - radius,
    );
    pb.line_to(pad, pad + radius);
    pb.cubic_to(
        pad,
        pad + radius - k,
        pad + radius - k,
        pad,
        pad + radius,
        pad,
    );
    pb.close();
    if let Some(badge) = pb.finish() {
        let bg_paint = Paint {
            anti_alias: true,
            shader: LinearGradient::new(
                Point::from_xy(0.0, pad),
                Point::from_xy(s, s - pad),
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(0xF6, 0xF6, 0xF3, 255)),
                    GradientStop::new(1.0, Color::from_rgba8(0xE6, 0xE6, 0xE2, 255)),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            )?,
            ..Paint::default()
        };
        pm.fill_path(
            &badge,
            &bg_paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    // Soft 22° turntable floor disc (`#E0E0DD`) beneath the 3D procedural cat.
    if let Some(oval_rect) = tiny_skia::Rect::from_xywh(s * 0.20, s * 0.68, s * 0.60, s * 0.16) {
        if let Some(oval) = PathBuilder::from_oval(oval_rect) {
            let mut disc_paint = Paint {
                anti_alias: true,
                ..Paint::default()
            };
            disc_paint.set_color(Color::from_rgba8(0xDD, 0xDD, 0xD9, 255));
            pm.fill_path(
                &oval,
                &disc_paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    let mut pose = eval_clip(ClipId::Sit, 0.0, -0.55);
    pose.root.yaw = -0.55;
    let mut rig = Rig3dRenderer::new();
    let opts = Rig3dOptions {
        x: s * 0.51,
        y: s * 0.77,
        scale: s / 145.0,
        dpi_scale: 1.0,
        coat,
        outline: true,
        rim: true,
        shadow: true,
        fx: false,
        debug_bones: false,
        view_bounds: Some([0.0, 0.0, s, s]),
    };
    let _ = rig.draw(&mut pm, &pose, &opts);
    pm.encode_png().ok()
}

fn render_studio_app_icon_ico(pack_id: &str) -> Option<Vec<u8>> {
    const SIZES: [u32; 4] = [16, 32, 48, 256];
    let mut pngs = Vec::with_capacity(SIZES.len());
    for &sz in &SIZES {
        pngs.push((sz, render_studio_app_icon_png(pack_id, sz)?));
    }

    let count = pngs.len() as u16;
    let header_len = 6usize + (pngs.len() * 16);
    let total_payload: usize = pngs.iter().map(|(_, b)| b.len()).sum();
    let mut out = Vec::with_capacity(header_len + total_payload);

    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    let mut offset = header_len as u32;
    for &(sz, ref bytes) in &pngs {
        let dim_byte = if sz >= 256 { 0u8 } else { sz as u8 };
        out.push(dim_byte);
        out.push(dim_byte);
        out.push(0);
        out.push(0);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset = offset.checked_add(bytes.len() as u32)?;
    }
    for (_, bytes) in pngs {
        out.extend_from_slice(&bytes);
    }
    Some(out)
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
    println!("  --export-template <dir> [--pack <id>]      Export editable PetPack v1 template (default: {BUILTIN_BLACK_CAT_ID})");
    println!("  --export-icon <path> [--pack <id>] [--size <px>]  Export high-res PNG or Windows ICO app icon");
    println!("  --settings                                 Launch on-demand egui settings & live preview subprocess");
    println!(
        "  --watchdog <pid>                           Launch Windows cursor recovery watchdog"
    );
    println!("  --help, -h                                 Print this help message");
}

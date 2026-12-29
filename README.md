# petxcursor

Repository: <https://github.com/rankangkang/petxcursor>

Cross-platform, low-memory desktop pet cursor for **macOS** and **Windows**, built with a hybrid Rust architecture: pure-Rust behavioral & sprite-pack core, zero-GPU CPU local compositing (`tiny-skia`), ultra-thin native click-through transparent overlays, on-demand `egui` settings subprocess, and on-demand audio with automatic idle stream release.

## Key Architecture Highlights

- **Single binary, multi-mode architecture (`petxcursor`)**:
  - **Resident overlay mode (default)**: Launches only the lightweight native overlay (`NSPanel` + `CALayer` on macOS with `LSUIElement = true`; Win32 `UpdateLayeredWindow` + Per-Monitor DPI V2 on Windows), system tray (`tray-icon` + `muda`), global pause hotkey, foreground app monitor, and on-demand audio worker. Never initializes `eframe`, GPU contexts, or CJK fonts.
  - **On-demand Settings & Live Preview (`--settings`)**: Spawned as a separate single-instance `eframe + egui` subprocess communicating over bidirectional JSON-Lines stdio IPC. Closing the window terminates the subprocess so the OS immediately reclaims 100% of UI & font memory.
  - **Windows cursor recovery watchdog (`--watchdog <pid>`)**: Minimal early-intercept Win32 helper spawned only while Replace mode is active on Windows; automatically restores all system cursors via `SPI_SETCURSORS` within 3 seconds if the main process crashes or is force-terminated.
- **Zero-GPU CPU compositing (`petxcursor-render`)**: Reuses a compact local `tiny_skia::Pixmap` around the pet (and hotspot cursor in Replace mode), dynamically throttles idle FPS, and skips redundant frame uploads when nothing changes.
- **On-demand audio with 5-second idle release (`crates/petxcursor-app/src/audio.rs`)**: Plays interaction cues (paw tap, purr, meow, roll, fall), preferring custom sound files inside the active `PetPack` and falling back to zero-copyright pure-Rust synthesized soft cues. When idle for 5 seconds or muted, drops the `rodio::OutputStream` and exits the worker thread completely (zero background audio threads or device holds).
- **Focus protection (App Blacklist & Fullscreen Auto-Pause)**: Monitors the foreground application (macOS `NSWorkspace.frontmostApplication` + `CGWindowList` fullscreen check; Windows `GetForegroundWindow` + `QueryFullProcessImageNameW` + monitor rect fullscreen check). Matching a blacklisted app (case-insensitive across Bundle ID, app name, or executable filename) or entering fullscreen immediately hides the pet overlay **and restores the native system cursor**, then smoothly resumes when focus leaves.
- **Full Bilingual Localization (简体中文 / English)**: System tray menu, tooltips, status badges, validation errors, and `egui` settings UI synchronize in real time with `AppConfig.language` (`Auto` / `ZhCn` / `EnUs`).

## Companion vs. Replace Cursor Modes

| Mode | Behavior | Safety & Recovery |
| --- | --- | --- |
| **Companion Mode** *(default)* | Leaves the native OS cursor untouched while your pet smoothly follows alongside, reacts to clicks/scroll/shakes, sits, stretches, and naps. | Zero OS cursor hooks or private APIs. |
| **Replace System Cursor** *(opt-in)* | Hides the native cursor and renders an anti-aliased hotspot dot that smoothly morphs into text I-Beam, pointing hand, resize arrows, etc. | Immediate automatic cursor restoration on global hotkey, sleep/wake, session switch, macOS Space switch, blacklist/fullscreen auto-pause, graceful degradation if unsupported, and Windows `--watchdog` crash guard. |

## Default Hotkeys

| Platform | Default Pause / Show Shortcut | Behavior |
| --- | --- | --- |
| **macOS** | `Cmd+Option+Ctrl+P` | Immediately hides/shows the pet and restores the native system cursor. |
| **Windows** | `Ctrl+Alt+Shift+P` | Immediately hides/shows the pet and restores the native system cursor. |

You can customize the shortcut in **Settings -> System & Hotkey** (`config.toml` -> `pause_hotkey`).

## Custom PetPack v1 Format

petxcursor ships with 4 built-in SDF-baked cat packs (`builtin-black-cat`, `builtin-orange-cat`, `builtin-tuxedo-cat`, `builtin-calico-cat`) and loads custom packs from unpacked directories or `.petpack` / `.zip` archives (via drag-and-drop or file picker in **Settings -> Pet Library**).

```text
my-cat-pack/
├── pack.toml            # Required manifest (schema_version = 1)
├── icon.png             # Optional card/preview thumbnail
├── sprites/
│   └── sheet.png        # PNG or WebP sprite sheet(s)
└── sounds/              # Optional custom audio (WAV / OGG / MP3)
    ├── pat.ogg
    ├── purr.ogg
    ├── meow.ogg
    ├── roll.ogg
    └── fall.ogg
```

- Only `animations.idle` and `animations.walk` are mandatory; any omitted action (`run`, `sit`, `stretch`, `lie_down`, `sleep`, `wake`, `paw_left`, `paw_right`, `paw_both`, `drag`, `roll`, `purr`, `fall`, `meow`) automatically degrades along the canonical fallback chain while preserving procedural overlay effects (`Zzz`, hearts, dizzy stars, paw impact, meow bubble).
- Supported directional layouts: `"1_flip"` (1 row, auto horizontal flip), `"2_lr"`, `"4_dir"`, `"8_dir"`.
- Strict import validation blocks path traversal, symlink escapes, zip bombs (16 MiB/entry, 64 MiB/archive), oversized sheets (`4096×4096`), and excessive pixel budgets (`32M px`), with bilingual error diagnostics.

Export a ready-to-edit starter template at any time:

```bash
cargo run -p petxcursor-app -- --export-template ./my-cat-pack --pack builtin-orange-cat
```

## Workspace Layout

- `crates/petxcursor-core`: Following dynamics, 16-action behavioral state machine, scanline `CursorShape` & `CursorMorph`, cursor recovery guard, foreground blacklist/fullscreen policy, atomic TOML `AppConfig`, and JSON-Lines IPC protocol.
- `crates/petxcursor-pack`: `PetPack v1` manifest/archive loader with security guards, premultiplied-alpha sprite atlas cache, 4 built-in SDF-baked cats, high-resolution app icon renderer (`.png` & `.ico`), and creator template exporter.
- `crates/petxcursor-render`: Pure-CPU `tiny-skia` local canvas compositor with reusable `Pixmap`, soft ground shadow, anti-aliased morphed cursor, and procedural overlay effects.
- `crates/petxcursor-platform`: Cross-platform traits (`PlatformOverlay`, `CursorController`, `InputSampler`, `ForegroundMonitor`, `Autostart`) with native macOS (`objc2`), native Windows (`windows`), and headless `stub` implementations.
- `crates/petxcursor-settings`: On-demand `eframe + egui` settings & live preview UI (Pet Library & drag-and-drop import, Mode & Behavior, Audio & Focus blacklist/fullscreen management, System & Hotkey).
- `crates/petxcursor-app`: Single-binary CLI & runtime coordinator (`resident`, `companion`, `audio`, `tray`, `hotkey`, `settings_proc`, `smoke`, `watchdog_win`).

## Build, Test & Packaging Commands

```bash
# Format check
cargo fmt --all -- --check

# Run all unit and integration tests
cargo test --workspace

# Strict Clippy lints (macOS / Linux / Windows)
cargo clippy --workspace --all-targets -- -D warnings

# Cross-check Windows target from macOS or Linux
cargo check --workspace --target x86_64-pc-windows-gnu
cargo clippy --workspace --target x86_64-pc-windows-gnu -- -D warnings

# Run offline smoke check and generate showcase PNGs
cargo run -p petxcursor-app -- --smoke-check ./smoke-output

# Launch resident desktop pet overlay + system tray (macOS / Windows)
cargo run -p petxcursor-app

# Launch standalone settings & live preview window
cargo run -p petxcursor-app -- --settings
```

### Desktop Packaging

#### macOS (`.app` bundle with `LSUIElement = true`, `.icns`, ad-hoc codesign, and `.zip`)

```bash
bash scripts/package-macos.sh
# Outputs:
#   dist/macos/petxcursor.app
#   dist/macos/petxcursor-<version>-macos-<arch>.zip
#   dist/macos/petxcursor-<version>-macos-<arch>.zip.sha256
```

#### Windows (Portable `.zip` with Per-Monitor DPI V2 manifest, `.ico`, and README)

```powershell
pwsh -File scripts/package-windows.ps1
# Outputs:
#   dist\windows\petxcursor-<version>-windows-x64\
#   dist\windows\petxcursor-<version>-windows-x64.zip
#   dist\windows\petxcursor-<version>-windows-x64.zip.sha256
```

### Releasing

GitHub Actions builds and verifies the Windows x64 package on tag push. macOS packages are built locally to avoid depending on GitHub-hosted macOS runner capacity; the local publisher downloads the Windows artifact, verifies all checksums, and publishes the combined GitHub Release.

Update `Cargo.toml` to the release version, commit, tag, and push:

```bash
git tag v0.1.0
git push origin v0.1.0
```

Then run from the tagged commit on macOS:

```bash
bash scripts/publish-release.sh v0.1.0
```

For an alpha, beta, or release candidate, set both `Cargo.toml` and the tag to the same SemVer version, for example `0.2.0-beta.1` and `v0.2.0-beta.1`. The publisher builds Apple Silicon and Intel macOS archives and marks suffixed releases as GitHub prereleases without replacing the latest stable release.

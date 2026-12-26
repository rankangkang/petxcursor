# PetCursor

Cross-platform low-memory desktop pet cursor built with a hybrid Rust architecture:
pure-Rust core logic & 2D sprite packs, zero-GPU CPU local compositing via `tiny-skia`, thin native transparent click-through overlays (macOS & Windows), and an on-demand `egui` settings subprocess.

## Workspace Layout

- `crates/petcursor-core`: Following dynamics (leash steering, speed classification, shake detection), 16-action behavioral state machine with automatic fallback chains and idle low-FPS throttling, scanline `CursorShape` & dot-to-cursor `CursorMorph`, atomic TOML `AppConfig`, and JSON-Lines IPC protocol.
- `crates/petcursor-pack`: `PetPack v1` (`pack.toml`) schema and strict validation (directories and `.petpack`/`.zip` archives, path-traversal protection, zip-bomb byte caps, pixel-budget checks), premultiplied-alpha RGBA8 sprite atlas cache, clean-room 3D capsule SDF + `smin` + 4× RGSS AA built-in cat packs (`builtin-black-cat`, `builtin-orange-cat`, `builtin-tuxedo-cat`, `builtin-calico-cat`), and creator template export.
- `crates/petcursor-render`: Pure CPU `tiny-skia` local canvas compositor with reusable `Pixmap`, soft ground ellipse shadow, sprite scaling & horizontal flip, anti-aliased dot/morphed cursor rendering, and lightweight overlay effects (`Zzz`, hearts, dizzy stars, paw impact, meow bubble).
- `crates/petcursor-platform`: Cross-platform traits (`PlatformOverlay`, `CursorController`, `InputSampler`, `Autostart`), macOS native `objc2` `NSPanel`/`CALayer` overlay, input sampler & `SMAppService`/LaunchAgent autostart, Windows Win32 `UpdateLayeredWindow`/Per-Monitor DPI V2 overlay, high-resolution waitable timer loop & `HKCU\...\Run` autostart, and headless `stub` implementations for Linux/CI.
- `crates/petcursor-settings`: On-demand `eframe + egui` settings and real-time interactive preview subprocess (system CJK font loading, built-in & custom `PetPack v1` library with import validation and template export, 10-action / 8-direction frame player, companion/replace mode & behavior tuning, OS autostart toggle, and JSON-Lines IPC live sync).
- `crates/petcursor-app`: Single-binary entry launching the native companion/replace desktop overlay, system tray (`tray-icon` + `muda`), and global pause hotkey (`global-hotkey`) by default, plus `--settings` (on-demand GUI subprocess), `--watchdog <pid>` (Windows cursor recovery), `--smoke-check [output_dir]`, and `--export-template <dir>`.

## Development Commands

```bash
# Run all unit and integration tests
cargo test --workspace

# Run strict clippy lints
cargo clippy --workspace --all-targets -- -D warnings

# Cross-check Windows target from macOS/Linux
cargo check --workspace --target x86_64-pc-windows-gnu

# Launch native companion-mode desktop overlay + system tray (macOS / Windows)
cargo run -p petcursor-app

# Run offline smoke check and render showcase PNGs
cargo run -p petcursor-app -- --smoke-check ./smoke-output

# Export a built-in pet pack template for customization
cargo run -p petcursor-app -- --export-template ./my-cat-pack
```

<div align="center">
  <img src="docs/assets/icon-black-cat.png" alt="petxcursor logo" width="112" height="112" />

  <h1>petxcursor</h1>

  <p>
    <strong>A tiny, zero-GPU desktop pet &amp; cursor companion for macOS and Windows.</strong><br />
    An independent <strong>Rust + <code>egui</code></strong> edition inspired by <a href="https://play.catcursor.space/">Cat Cursor</a>, with native transparent overlays, on-demand settings memory, and 10 adorable 3D companions.
  </p>

  <p>
    <a href="https://github.com/rankangkang/petxcursor/actions/workflows/ci.yml">
      <img src="https://github.com/rankangkang/petxcursor/actions/workflows/ci.yml/badge.svg" alt="CI" />
    </a>
    <a href="https://github.com/rankangkang/petxcursor/releases">
      <img src="https://img.shields.io/github/v/release/rankangkang/petxcursor?label=release&color=2b2d31" alt="Release" />
    </a>
    <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Windows-2b2d31" alt="Platform: macOS | Windows" />
    <img src="https://img.shields.io/badge/built%20with-Rust-b7410e" alt="Built with Rust" />
    <img src="https://img.shields.io/badge/license-MIT-3b82f6" alt="License: MIT" />
  </p>

  <p>
    <strong>English</strong> &middot; <a href="README.zh-CN.md">简体中文</a>
  </p>

  <p>
    <a href="#meet-the-pets">Pets</a> &middot;
    <a href="#highlights">Highlights</a> &middot;
    <a href="#pointer-styles">Pointers</a> &middot;
    <a href="#quick-start">Quick Start</a> &middot;
    <a href="#custom-petpacks">PetPack v1/v2</a> &middot;
    <a href="#architecture">Architecture</a> &middot;
    <a href="#acknowledgements">Acknowledgements</a>
  </p>
</div>

<p align="center">
  <img src="docs/assets/pets-showcase.png" alt="petxcursor built-in 3D pets across 9 animations and procedural effects" width="100%" />
  <br />
  <sub>
    Rendered directly by <code>petxcursor --smoke-check</code> &mdash;
    Idle &middot; Walk &middot; Run &middot; Sit &middot; Stretch &middot; Sleep (Zzz) &middot; Paw &middot; Purr &middot; Spin &amp; Fall
  </sub>
</p>

---

## Meet the Pets

Ten 3D companions ship built in &mdash; six classic pets (four cats and two shiba inu) plus four PetPack v2 critters &amp; floaters (**Golden Hamster** `builtin-golden-hamster`, **Scarf Penguin** `builtin-scarf-penguin`, **Snow Ghost** `builtin-snow-ghost`, and **Mint Slime** `builtin-mint-slime`) &mdash; each with species-tuned synthesized vocal cues. You can also pick **any** pet as your Dock / Finder / window app icon independently from the one following your cursor.

<div align="center">
  <table>
    <tr>
      <td align="center" width="118">
        <img src="docs/assets/icon-black-cat.png" width="84" alt="Midnight Cat" /><br />
        <strong>Midnight Cat</strong><br />
        <sub><code>builtin-black-cat</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-orange-cat.png" width="84" alt="Marmalade Cat" /><br />
        <strong>Marmalade Cat</strong><br />
        <sub><code>builtin-orange-cat</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-tuxedo-cat.png" width="84" alt="Tuxedo Cat" /><br />
        <strong>Tuxedo Cat</strong><br />
        <sub><code>builtin-tuxedo-cat</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-calico-cat.png" width="84" alt="Calico Cat" /><br />
        <strong>Calico Cat</strong><br />
        <sub><code>builtin-calico-cat</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-shiba-yellow.png" width="84" alt="Shiba Inu" /><br />
        <strong>Shiba Inu</strong><br />
        <sub><code>builtin-shiba-yellow</code></sub>
      </td>
      <td align="center" width="118">
        <img src="docs/assets/icon-shiba-black.png" width="84" alt="Black Mameshiba" /><br />
        <strong>Black Mameshiba</strong><br />
        <sub><code>builtin-shiba-black</code></sub>
      </td>
    </tr>
  </table>
</div>

> Want your own character? Drop a custom `PetPack v1`/`v2` folder or `.petpack` / `.zip` archive straight into **Settings &rarr; Packs**.

---

## Highlights

| | Feature | What makes it great |
| :---: | :--- | :--- |
| &#x26A1; | **Native &amp; Featherlight** | Zero Electron, zero WebView, zero GPU context in resident mode. Pure-CPU `tiny-skia` compositing inside a reused local `Pixmap` with native click-through overlays (`NSPanel` + `CALayer` on macOS, `UpdateLayeredWindow` + Per-Monitor DPI V2 on Windows). |
| &#x1F9E0; | **On-Demand UI Memory** | The `eframe` + `egui` studio window (**Stage**, **Settings**, **Packs**) runs as a separate subprocess (`--settings`) over JSON-Lines stdio IPC. Close it and the OS reclaims **100%** of UI and font memory immediately. |
| &#x1F43E; | **Natural 3D Motion** | Smooth gait transitions, continuous yaw turning, fast-run follow, click/scroll/shake reactions, rolling yarn ball &amp; bone interactions, plus procedural effects (`Zzz`, hearts, dizzy stars, paw impact). |
| &#x1F441;&#xFE0F; | **Smart Occlusion** | Keeps your cursor legible with configurable **Dodge**, **Fade**, **Dodge &amp; Fade**, or **Spotlight** cutout modes, plus automatic shrinking near text cursors. |
| &#x1F6E1;&#xFE0F; | **Focus &amp; Safety First** | Auto-hides and restores the native cursor in fullscreen apps or blacklisted apps. Replace mode restores instantly on hotkey, sleep/wake, session/Space switch, and via a minimal Windows `--watchdog` process on crash. |
| &#x1F50A; | **5-Second Audio Release** | Coat-tuned synthesized cat &amp; dog cues (or custom pack audio). Drops the `rodio::OutputStream` and exits the worker thread completely after 5 seconds of silence or when muted. |
| &#x1F310; | **Bilingual Out of the Box** | Tray menu, tooltips, status badges, validation errors, and settings UI all switch live between **English** and **简体中文**. |
| &#x1F504; | **Automatic Update Checks** | After launch the app queries GitHub Releases. When a newer version exists, the tray menu or Settings page can download the matching platform archive and keep it only after the published SHA-256 digest matches. |

---

## Pointer Styles

Switch anytime from the paw menu bar / tray icon or **Settings &rarr; Stage**. All custom styles automatically morph back to semantic OS cursors (I-Beam, pointing hand, resize arrows, crosshair) when hovering interactive UI.

| Style | Mode | Description |
| :--- | :--- | :--- |
| **System** *(default)* | Companion | Keeps your native OS cursor completely untouched while your pet follows alongside. Zero OS cursor hooks. |
| **Soft dot** | Replace | Minimal anti-aliased dot that smoothly morphs into semantic OS cursors on demand. |
| **Laser** | Replace | Crisp laser-pointer dot for playful chasing across your desktop. |
| **Yarn ball** | Replace | Interactive rolling 3D yarn ball that reacts to movement and pet taps. |
| **Bone** | Replace | Playful bone pointer &mdash; a natural match for Shiba Inu &amp; Black Mameshiba. |

---

## Quick Start

### Download a Pre-built Release

Grab the latest archive from [**GitHub Releases**](https://github.com/rankangkang/petxcursor/releases):

- **macOS (Apple Silicon)**: `petxcursor-<version>-macos-arm64.zip` &rarr; unzip and move `petxcursor.app` to `/Applications`
- **macOS (Intel)**: `petxcursor-<version>-macos-x86_64.zip` &rarr; unzip and move `petxcursor.app` to `/Applications`
- **Windows (x64 portable)**: `petxcursor-<version>-windows-x64.zip` &rarr; unzip and run `petxcursor.exe`

> Verify checksums using the accompanying `.sha256` file alongside each archive.

About 15 seconds after launch, petxcursor reads the GitHub `releases.atom` feed, then checks again about once an hour and after wake. A newer version is offered rather than installed automatically: choose **Download Update** from the menu bar / tray, or open **Settings → About**. Download rechecks the feed first, keeps the archive only after SHA-256 verification, then reveals it in Finder / File Explorer. Quit the running app before replacing `petxcursor.app` or `petxcursor.exe`. Automatic checks can be turned off in Settings.

### Default Hotkeys

| Platform | Pause / Show Shortcut | Behavior |
| :--- | :--- | :--- |
| **macOS** | `Cmd+Option+Ctrl+P` | Instantly hides/shows the pet and restores the native system cursor. |
| **Windows** | `Ctrl+Alt+Shift+P` | Instantly hides/shows the pet and restores the native system cursor. |

Customize your shortcut in **Settings &rarr; Settings** (`config.toml` &rarr; `pause_hotkey`).

### CLI Flags

```bash
petxcursor                                          # Launch resident overlay + paw tray icon
petxcursor --pack builtin-shiba-yellow --scale 1.2  # Override initial pet pack and scale
petxcursor --mode replace                           # Start in replace-cursor mode
petxcursor --settings                               # Open the standalone egui studio window
petxcursor --smoke-check ./smoke-output             # Run offline verification & render showcase PNGs
petxcursor --export-template ./my-pet --pack builtin-orange-cat
petxcursor --export-icon ./icon.png --pack builtin-calico-cat --size 512
```

---

## Custom PetPacks

Export a ready-to-edit **PetPack v1/v2** template from any built-in pack (v2 built-ins export a clean `pack.toml`; classic pets also include sprites and an icon):

```bash
cargo run -p petxcursor-app -- --export-template ./my-cat-pack --pack builtin-orange-cat
```

**PetPack v1 &amp; v2** also support zero-art 3D procedural packs directly in `pack.toml`: `quadruped`, `critter`, and `floater` archetypes with composable parts, 3D markings, custom faces, and secondary motion. Before packaging, render and inspect all four offline verification sheets:

```bash
cargo run -p petxcursor-app -- --preview-rig .agents/skills/create-petpack/examples/scarf-penguin-v2 --out ./rig-preview
```

`--preview-rig` writes `turntable-idle.png`, `turntable-walk.png`, `poses-sheet.png`, and `silhouette-compare.png`.

> **Build with AI:** This repo includes the [`create-petpack`](.agents/skills/create-petpack/SKILL.md) agent skill (compatible with Antigravity, Codex, Claude Code, and other `SKILL.md`-based tools) plus a zero-dependency validator &amp; `.petpack` packager (`validate_and_package.py`).

Install it globally with one command via the [`skills.sh`](https://skills.sh) CLI, then ask your AI agent to create a custom pet pack:

```bash
# One-line global install (no prompts)
npx skills add rankangkang/petxcursor --skill create-petpack -g -y

# Interactive install (choose project/global scope and agents)
npx skills add rankangkang/petxcursor --skill create-petpack

# Install to specific agents only (e.g., claude-code, codex, cursor, antigravity)
npx skills add rankangkang/petxcursor --skill create-petpack -g -a claude-code cursor -y
```

Drag the resulting `.petpack` into **Settings &rarr; Packs**.

```text
my-cat-pack/
├── pack.toml            # Required manifest (schema_version = 1 or 2)
├── icon.png             # Optional card / app-icon thumbnail
├── sprites/
│   └── sheet.png        # PNG or WebP sprite sheet(s)
└── sounds/              # Optional custom WAV / OGG / MP3 cues
    ├── meow.ogg         # Supported keys: meow, purr, paw, tap, roll,
    ├── purr.ogg         #   alert, wake, rub, drop, sleep
    └── paw.ogg
```

<details>
<summary><strong>Manifest rules, fallback chain &amp; import security limits</strong></summary>

- **Minimal required animations**: Only `animations.idle` and `animations.walk` are mandatory. Any omitted action (`run`, `sit`, `stretch`, `lie_down`, `sleep`, `wake`, `paw_left`, `paw_right`, `paw_both`, `drag`, `roll`, `purr`, `fall`, `meow`) automatically degrades along the canonical fallback chain while preserving procedural effects.
- **3D rig schema**: `schema_version = 1` remains the original quadruped rig; `schema_version = 2` adds `quadruped`/`critter`/`floater` archetypes, `[[rig.parts]]`, `[[rig.markings]]`, `[rig.face]`, and secondary motion. Both LODs are capped at `224` ellipsoids and `48` spans.
- **Directional layouts**: `"1_flip"` (1 row with auto horizontal flip), `"2_lr"`, `"4_dir"`, `"8_dir"`.
- **Security guards**: Import validation blocks path traversal, symlink escapes, zip bombs (`16 MiB` per entry / `64 MiB` per archive), oversized sheets (`4096 × 4096` max), and excessive memory budgets (`32M px` total), with bilingual error diagnostics.

</details>

---

## Architecture

One binary (`petxcursor`), three focused runtime modes:

```mermaid
flowchart LR
    Resident["Resident Overlay (default)\nNSPanel / Win32 Layered + Tray"]
    Settings["Studio Window (--settings)\neframe + egui Subprocess"]
    Watchdog["Windows Watchdog (--watchdog)\nCrash Cursor Recovery"]
    Core["Core + Pack + Render\nPure-CPU tiny-skia"]

    Core --> Resident
    Resident <-->|"JSON-Lines stdio IPC"| Settings
    Resident -.->|"Only in Replace mode"| Watchdog
```

| Crate | Responsibility |
| :--- | :--- |
| `petxcursor-core` | Following physics, 16-action state machine, cursor morph &amp; recovery guard, blacklist/fullscreen policy, atomic TOML config, IPC protocol. |
| `petxcursor-pack` | `PetPack v1/v2` manifest/archive loader with security guards, atlas cache, 10 built-in pets (6 SDF-baked + 4 embedded v2 rigs), icon renderer, template exporter. |
| `petxcursor-render` | Pure-CPU `tiny-skia` local compositor, procedural 3D rig &amp; coat renderer, studio squircle app-icon generator, anti-aliased cursor &amp; VFX. |
| `petxcursor-platform` | Cross-platform traits (`PlatformOverlay`, `CursorController`, `InputSampler`, `ForegroundMonitor`, `Autostart`) with native macOS (`objc2`), Windows (`windows`), and `stub` backends. |
| `petxcursor-settings` | On-demand `eframe + egui` studio UI (**Stage**, **Settings**, **Packs**) with live preview and drag-and-drop import. |
| `petxcursor-app` | Single-binary CLI &amp; coordinator (`resident`, `companion`, `audio`, `tray`, `hotkey`, `settings_proc`, `smoke`, `watchdog_win`). |

<details>
<summary><strong>Build, test, packaging &amp; release commands</strong></summary>

### Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Cross-check Windows target from macOS or Linux
cargo check --workspace --target x86_64-pc-windows-gnu
cargo clippy --workspace --target x86_64-pc-windows-gnu -- -D warnings

# Run offline smoke check & launch locally
cargo run -p petxcursor-app -- --smoke-check ./smoke-output
cargo run -p petxcursor-app
```

### Packaging

```bash
# macOS (.app bundle with LSUIElement = true, .icns, ad-hoc codesign, .zip + .sha256)
bash scripts/package-macos.sh
```

```powershell
# Windows (portable .zip with PerMonitorV2 manifest, .ico, README + .sha256)
pwsh -File scripts/package-windows.ps1
```

### Releasing

Tag pushes trigger GitHub Actions to build and verify the Windows x64 portable package. macOS packages (`arm64` and `x86_64`) are built locally, combined with the CI Windows artifact after checksum verification, and published via GitHub Releases.

```bash
# 1. Bump version in Cargo.toml, commit, tag, and push
git tag v0.1.0
git push origin v0.1.0

# 2. On macOS, from the tagged commit:
bash scripts/publish-release.sh v0.1.0
```

Pre-release tags (e.g. `v0.2.0-beta.1`, matching `Cargo.toml`) are automatically marked as GitHub prereleases without replacing the latest stable release.

</details>

---

## Acknowledgements

This project is an independent **Rust + `egui`** implementation inspired by [**Cat Cursor**](https://play.catcursor.space/) by **Bitan Paul** ([`@bitan_builds`](https://x.com/bitan_builds)).

All respect and credit for the original concept, charm, and inspiration go to the original creator. If you enjoy the idea, please check out and support the official [Cat Cursor](https://play.catcursor.space/) project!

The built-in **Scarf Penguin** (`builtin-scarf-penguin`) is an independent, non-official homage inspired by classic penguin mascot design conventions (including Tencent's [QQ Design Image Specification](https://qq.design/brand/BrandDesign/ImageSpecification/)). All rights to original brand characters belong to their respective owners.

---

<div align="center">
  <sub>Released under the <strong>MIT License</strong> &middot; <a href="https://github.com/rankangkang/petxcursor">rankangkang/petxcursor</a></sub>
</div>

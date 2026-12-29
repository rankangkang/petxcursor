---
name: create-petpack
description: >-
  Creates, validates, and packages custom PetPack v1 desktop pet packs (.petpack / .zip or directory)
  for petxcursor. Use when a user asks to design, generate, convert, fix, validate, or package a custom
  pet, cat, dog, mascot, or sprite sheet to import into the petxcursor app.
---

# Create a petxcursor PetPack v1

Turn a user's character idea, existing sprite sheet, or exported template into a validated, ready-to-import **PetPack v1** directory or `.petpack` archive for **petxcursor**.

Read [petpack-v1-spec.md](./references/petpack-v1-spec.md) whenever you need exact field defaults, valid action names, directional row ordering (`1_flip`, `2_lr`, `4_dir`, `8_dir`), audio keys, fallback chains, or security limits.

## Workflow

### 1. Gather Character & Asset Plan

Clarify only what is missing (make sensible defaults when the user leaves choices open):

- **Pack ID (`meta.id`)**: Unique lowercase `[a-z0-9-_]{1,64}`. **Never** reuse any built-in ID (`builtin-black-cat`, `builtin-orange-cat`, `builtin-tuxedo-cat`, `builtin-calico-cat`, `builtin-shiba-yellow`, `builtin-shiba-black`) — petxcursor rejects collisions on import.
- **Display names**: `meta.name` (English/default) and optional `meta.name_zh` (Chinese).
- **Art source**:
  - **Option A — User provides images / sprite sheet(s)**: Inspect their image dimensions, alpha transparency, and facing direction, then slice/align frames onto a clean transparent grid.
  - **Option B — Start from a built-in template**: Export a working reference sheet to customize or recolor:
    ```bash
    petxcursor --export-template ./<pack-id> --pack builtin-orange-cat
    ```
    (From source repo: `cargo run -p petxcursor-app -- --export-template ./<pack-id> --pack builtin-orange-cat`.)
  - **Option C — Generate new character art**: If image-generation or drawing tools are available, generate consistent transparent-background character frames matching one visual style, uniform canvas size, and grounded feet aligned to `display.anchor`. Keep all frames facing **right (East)** when using `"1_flip"` so automatic horizontal flipping works naturally.
- **Animation scope**:
  - **Minimum viable pack**: Only `idle` and `walk` are required. Every other action automatically falls back along the canonical chain while keeping procedural effects (`Zzz`, hearts, dizzy stars, paw impact, meow bubble).
  - **Recommended expressive set**: `idle`, `walk`, `run`, `sit`, `stretch`, `sleep`, `paw_left`, `purr`, `fall` (matching the built-in pack layout).
- **Direction layout**: Default to `"1_flip"` (1 row per animation, auto horizontal flip) unless the user specifically provides multi-angle art (`"2_lr"`, `"4_dir"`, `"8_dir"`).
- **Sounds (optional)**: WAV, OGG, or MP3 files under `sounds/` mapped to semantic keys (`meow`, `purr`, `paw`, `tap`, `roll`, `alert`, `wake`, `rub`, `drop`, `sleep`). Omitted keys automatically fall back to petxcursor's synthesized soft cues.

### 2. Build the Pack Directory

Create this clean directory structure (no symlinks, no `..`, forward slashes `/` only in `pack.toml`):

```text
<pack-id>/
├── pack.toml
├── icon.png             # Optional square thumbnail (recommended 256x256 PNG with transparent bg)
├── sprites/
│   └── sheet.png        # PNG or WebP sprite sheet with straight RGBA transparency
└── sounds/              # Optional WAV / OGG / MP3 audio cues
    └── meow.ogg
```

Sprite sheet rules:
- Use **straight alpha RGBA** PNG or WebP (petxcursor premultiplies alpha automatically on load to avoid dark fringes).
- Place every frame in an exact uniform cell of `frame_width × frame_height`. Keep the pet's feet/ground contact consistently aligned with `display.anchor` (default `[0.5, 0.80]` for built-in cats/dogs or `[0.5, 0.78]` schema default).
- For `"1_flip"` mode, draw characters facing **right (East)** and put animation `row` index starting at `0`.
- Keep each sheet `<= 4096 × 4096` and total pixels across all sheets `<= 32,000,000`.
- Never forget to give a newly created pack its own unique `meta.id` if you started from `--export-template`.

### 3. Validate & Package

Run the bundled validator and packager script (uses Python 3.11+ stdlib only):

```bash
python3 .agents/skills/create-petpack/scripts/validate_and_package.py ./<pack-id> --package ./<pack-id>.petpack
```

- Fix every reported error until the script exits with code `0`.
- Visually inspect `sprites/sheet.png` and `icon.png` (if your toolset supports reading images) to confirm clean transparency, zero clipped ears/tails, consistent alignment across frames, and no stray grid borders or checkerboard artifacts.
- If the `petxcursor` Rust workspace is available, confirm strict loader compatibility as well (optional):
  - Remember `--export-template` already does a round-trip load; for custom packs, importing directly into the app gives instant bilingual diagnostics.

### 4. Hand Off Import Instructions

Provide the user with:
1. Path to the generated `.petpack` file (and unpacked folder if helpful).
2. A concise summary: `meta.id`, display name, frame size, direction mode, included animations, and any custom sounds.
3. Exact import steps:
   - Launch **petxcursor** &rarr; click the paw tray/menu bar icon &rarr; **Settings & Preview...** (or run `petxcursor --settings`).
   - Open the **Packs / 宠物包** view.
   - **Drag and drop** `<pack-id>.petpack` (or the `<pack-id>/` folder) into the window, or use the file picker button.
   - Select the new pet from **Packs** or the paw tray menu.
   - Remind the user they can also set this pack as their independent **App Icon** from the tray menu or settings!

## Guardrails

- Never reuse built-in IDs (`builtin-*` built-in list) — always pick a custom `meta.id`.
- Never pack `.DS_Store`, `__MACOSX`, symlinks, or absolute/traversal paths into the archive.
- Never claim a pack is valid without running `validate_and_package.py` and checking that it exits `0`.
- Respect original artwork copyrights when converting third-party assets; remind users to set an accurate `meta.author` and `meta.license`.

---
name: create-petpack
description: >-
  Creates, validates, and packages custom 3D procedural rig or 2D sprite-sheet PetPack v1 desktop pet
  packs (.petpack / .zip or directory) for petxcursor. Use when a user asks to design, generate,
  convert, fix, validate, or package a custom pet, cat, dog, mascot, or sprite sheet.
---

# Create a petxcursor PetPack v1

Turn a user's character idea, existing sprite sheet, or exported template into a validated, ready-to-import **PetPack v1** directory or `.petpack` archive for **petxcursor**.

Read [petpack-v1-spec.md](./references/petpack-v1-spec.md) whenever you need exact field defaults, valid action names, directional row ordering (`1_flip`, `2_lr`, `4_dir`, `8_dir`), resolution/capacity limits, audio keys, fallback chains, or security limits.

## Choose a Track First

PetPack v1 has two tracks. Choose the one that fits the character before gathering art assets.

### Track 1 — 3D Procedural Rig Pack (`[rig]`, zero art assets required)

- Runs on petxcursor's native 60 FPS 3D vector engine (`Rig3dRenderer` + `CatController`): 360° smooth turning, full 16+ animations (16 native clips plus drag alias), 2-bone leg IK, analytical shadow, live 3D avatar, crisp studio app icon, and built-in `cat`/`dog`/`squeak` synthesized voices (still overridable with `[sounds]`).
- **Anatomical scope (be honest with users)**: Track 1 shares one fixed **cat/dog quadruped skeleton and gait** (`pelvis → spine → chest → head`, 4 IK legs, ears, tail) parameterized by proportions, ear/tail shapes, coat patterns, and colors. It shines for **cats, dogs/shibas, foxes, red pandas, and similar 4-legged furry pets** (plus stylized cat/dog-proportioned chubby critters via the `hamster` preset). It **cannot** simulate fundamentally different body plans or locomotion (such as truly spherical/upright rodents, birds, fish, snakes, slimes, bipedal characters, mecha, or custom 3D meshes) — use Track 2 when the pet needs a different anatomy.
- Reference example: [examples/orange-cat-3d/pack.toml](./examples/orange-cat-3d/pack.toml) (~1 KB, ready to import directly!).
- Define the pet directly in `pack.toml`; no `sprites/`, `[sheets]`, `[animations]`, or `icon.png` are needed.

### Track 2 — 2D Sprite Sheet Pack (`[sheets]` + `[animations]`)

- For Track 2, PetPack v1 specifies the sprite-sheet contract only. Produce the art with whatever pipeline you prefer: Blender 3D render, Spine/Live2D, pixel art, hand-drawn frames, or AI image generation.
- Best for **any character whose anatomy, posture, or art style goes beyond the cat/dog quadruped rig**: authentic upright/round hamsters, birds, slimes, mecha, anime characters, and custom IP.
- Reference example: [examples/orange-cat/](./examples/orange-cat/) (`pack.toml`, `sprites/sheet.png`, `icon.png`), showing the standard 10-row layout, pacing, stripes/shading consistency, sticker-edge readability, and framing. **Always change `meta.id` before importing a copy** so it does not collide with `builtin-orange-cat`.
- `idle` + `walk` alone is strictly for format smoke tests. A real ship-ready 2D pack should provide distinct poses (10+ rows) instead of warping one static cutout.
- Honest runtime difference: even a multi-angle sprite pack is pre-baked, so it cannot match Track 1's continuous 360° vector turning, real-time IK, gaze tracking, live 3D avatar, or procedural studio icon. Use Track 2 when the character's shape or art style needs sprites, not as a substitute for a rig-friendly quadruped.

## Scope & Art-Source Policy

**First check whether the user's pet fits Track 1 (`[rig]`).** If it is a cat/dog-family quadruped (or a stylized chubby quadruped the user is happy to express on the shared 4-legged rig), build a crisp 3D Procedural PetPack directly in `pack.toml`; no image-generation tool or source art is needed.

If the user wants an authentic non-cat/dog anatomy (e.g., an upright round hamster, bird, slime, bipedal character, or custom 3D model), use Track 2 and be transparent about the rig's quadruped boundary. In Track 2, how the art is created (3D modeling and rendering, Spine/Live2D export, pixel art, hand-drawn frames, or AI) is up to the user.

## Workflow

### 1. Gather Character & Asset Plan

Clarify only what is missing (make sensible defaults when the user leaves choices open):

- **Pack ID (`meta.id`)**: Unique lowercase `[a-z0-9-_]{1,64}`. **Never** reuse any built-in ID (`builtin-black-cat`, `builtin-orange-cat`, `builtin-tuxedo-cat`, `builtin-calico-cat`, `builtin-shiba-yellow`, `builtin-shiba-black`) — petxcursor rejects collisions on import.
- **Display names**: `meta.name` (English/default) and optional `meta.name_zh` (Chinese).
- **Track / art source**:
  - **Track 1 — 3D Procedural Rig Pack**: Start from [examples/orange-cat-3d/pack.toml](./examples/orange-cat-3d/pack.toml), choose `preset = "cat" | "shiba" | "mameshiba" | "hamster"`, then tune proportions, ears/tail, coat pattern, palette, `has_muzzle`, `maro_dots`, and `cheek_blush`. This is the default path for cat/dog-family quadruped pets and needs no image generation.
  - **Track 2 — User provides images / sprite sheet(s)**: Inspect image dimensions, alpha transparency, and facing direction, then slice/align frames onto a clean transparent grid.
  - **Track 2 — Start from the bundled orange-cat reference or export a built-in template**: Inspect [examples/orange-cat/](./examples/orange-cat/) directly, or export a fresh copy via:
    ```bash
    petxcursor --export-template ./<pack-id> --pack builtin-orange-cat
    ```
    (From source repo: `cargo run -p petxcursor-app -- --export-template ./<pack-id> --pack builtin-orange-cat`.)
  - **Track 2 — Generate new character art**: Only when the user specifically wants an arbitrary-shape 2D pack, check whether a real image-generation or image-editing tool is available in your session.
    - **If available**: Generate consistent transparent-background character frames matching one visual style, uniform canvas size, and grounded feet aligned to `display.anchor`. Keep all frames facing **right (East)** when using `"1_flip"` so automatic horizontal flipping works naturally.
    - **If NOT available** (and the user did not supply usable sprite art or ask to customize an exported template): **stop and tell the user clearly.** Do **not** silently fall back to primitive Pillow/SVG shapes, and do **not** download/run ad-hoc local diffusion models (such as `sd-turbo` + `rembg`) or hit unverified API keys unless the user explicitly approves that trade-off. Instead, ask whether they want to: (1) provide sprite art/source tools (e.g., their own 3D render, animation tool, or artist), (2) customize the bundled orange-cat template, or (3) switch to a session/tool with image generation.
    - Never use watermarked stock photos as pixel sources.
- **3D rig design (Track 1)**:
  - `preset` supplies anatomically coherent defaults for `cat`, `shiba`, `mameshiba`, or `hamster`; omitted `[rig]` fields inherit those defaults.
  - Choose `voice = "cat" | "dog" | "squeak"` (preset defaults: cat → `cat`, shiba/mameshiba → `dog`, hamster → `squeak`). Optional `[sounds]` entries override semantic synthesized cues.
  - Use `pattern = "solid" | "tabby" | "tuxedo" | "calico" | "urajiro" | "shiba_black"` and valid `#RRGGBB`/`#RRGGBBAA` colors. Check [petpack-v1-spec.md](./references/petpack-v1-spec.md) Section 2B for every field, preset default, and numeric range.
- **Resolution, frame count & direction budget** *(three independent knobs)*:
  - **Frame resolution** (`frame_width × frame_height`) controls **Retina sharpness** — adding more frames does *not* make a blurry frame sharper.
  - **Frame count & `fps`** (`frames`, `fps`) controls **motion smoothness**.
  - **Direction count** (`directions`) controls **turning smoothness** (`1_flip` → `4_dir` → `8_dir`).

  | Track 2 Tier | Frame Size | Frames / Action | Directions | Layout |
  | :--- | :---: | :---: | :---: | :--- |
  | Standard (reference example) | `128×128` | 4–8 (`fps` 4–18) | `1_flip` | Single sheet (`1024×1280`) |
  | Retina-sharp *(recommended)* | `256×256` | 8–12 (`fps` 12–18) | `1_flip` | Single sheet (≤ 16 frames/row, ≤ 16 rows) |
  | Multi-angle high-craft | `256×256` | 8–12 (`fps` 12–18) | `4_dir` / `8_dir` | Split across multiple `[sheets.*]` (total ≤ `32M` px) |
- **Track 2 art direction & character consistency**:
  - At desktop-pet scale (`128×128`), clean **stylized 2D illustration / sticker art / pixel art** (set `filter = "nearest"` for pixel art) reads dramatically better than noisy photoreal cutouts with wispy fur or stray whiskers.
  - Keep **one consistent character** across every row and frame: same proportions, palette, angle, line weight, and species anatomy (e.g., don't accidentally add a long rat tail to a hamster or switch between lean and chubby silhouettes across poses).
- **Track 2 animation scope**:
  - **Minimum viable pack** (for quick format tests/prototypes only): `idle` and `walk`. Every other action automatically falls back along the canonical chain while keeping procedural effects (`Zzz`, hearts, dizzy stars, paw impact, meow bubble).
  - **Recommended ship-ready set (10 rows, matching built-in packs)**: `idle`, `walk`, `run`, `sit`, `stretch`, `sleep`, `paw_left`, `paw_right`, `purr`, `fall`.
  - **Do not fake distinct animations from one static cutout**: Avoid padding `walk`, `run`, `stretch`, `sleep`, `paw_left`/`paw_right`, or `fall` by only scaling, rotating, squashing, or translating a single image. Each action should read as a real pose (stepping legs for `walk`/`run`, curled/lying body for `sleep`, extended body for `stretch`, raised paw for `paw_left`/`paw_right`). Likewise, draw clean closed-eye frames instead of slicing/blurring a rectangle over open eyes.
  - If you can only produce a smaller set of genuine poses, ship those and let omitted actions fall back cleanly — be honest about what was omitted.
  - **Direction layout**: Default to `"1_flip"` (1 row per animation, auto horizontal flip) unless the user specifically provides multi-angle art (`"2_lr"`, `"4_dir"`, `"8_dir"`).
- **Sounds (optional, both tracks)**: WAV, OGG, or MP3 files under `sounds/` mapped to semantic keys (`meow`, `purr`, `paw`, `tap`, `roll`, `alert`, `wake`, `rub`, `drop`, `sleep`). Track 1 voices default to synthesized `cat`/`dog`/`squeak`; omitted keys on either track fall back to synthesized cues.

### 2. Build the Pack Directory

Create the clean directory structure for the chosen track (no symlinks, no `..`, forward slashes `/` only in `pack.toml`).

Track 1 — 3D procedural rig:

```text
<pack-id>/
├── pack.toml            # [meta] + [rig] (optional [sounds])
└── sounds/              # Optional WAV / OGG / MP3 overrides
    └── meow.ogg
```

Track 2 — 2D sprite sheet:

```text
<pack-id>/
├── pack.toml
├── icon.png             # Optional square thumbnail (recommended 256x256 PNG with transparent bg)
├── sprites/
│   └── sheet.png        # PNG or WebP sprite sheet with straight RGBA transparency
└── sounds/              # Optional WAV / OGG / MP3 audio cues
    └── meow.ogg
```

Track 1 rig rules:
- Copy [examples/orange-cat-3d/pack.toml](./examples/orange-cat-3d/pack.toml) as a clean starting point and customize `[meta]` and `[rig]`; no sprite or icon assets are required.
- Only `schema_version`, `[meta]`, and `[rig]` are required. `[sheets]` and `[animations]` are optional in a rig pack and are validated only when present and non-empty.
- Omitted `[rig]` fields inherit the selected preset; unknown keys trigger warnings, so run with `--strict` to catch typos.
- Never import the example unchanged as a different pet: change `meta.id` when creating a custom variation.

Track 2 sprite sheet rules:
- Use **straight alpha RGBA** PNG or WebP (petxcursor premultiplies alpha automatically on load to avoid dark fringes). When resizing/removing backgrounds, decontaminate/bleed RGB from nearby opaque pixels into transparent **and** semi-transparent edges so no dark, grey, or white halo shows on light or dark desktops.
- Keep `icon.png` tightly and cleanly framed on its square canvas (aim for the character to fill roughly 55%–85% of the square, without clipping ears/tails or leaving excessive empty margins).
- Place every frame in an exact uniform cell of `frame_width × frame_height`. Keep the pet's feet/ground contact consistently aligned with `display.anchor` (default `[0.5, 0.80]` for built-in cats/dogs or `[0.5, 0.78]` schema default).
- For `"1_flip"` mode, draw characters facing **right (East)** and put animation `row` index starting at `0`.
- Keep each sheet `<= 4096 × 4096` and total pixels across all sheets `<= 32,000,000`.
- Never forget to give a newly created pack its own unique `meta.id` if you started from `--export-template`.

### 3. Validate & Package

Run the bundled validator and packager script (uses Python 3.11+ stdlib only):

```bash
python3 .agents/skills/create-petpack/scripts/validate_and_package.py ./<pack-id> --package ./<pack-id>.petpack --strict
```

(Pass `--strict` to fail with exit code `1` on quality warnings as well as structural errors.)

- Fix every reported error until the script exits with code `0`. For Track 1, it prints a concise `rig: <preset> (pattern=..., voice=...)` summary and warns on unknown `[rig]` keys; for Track 2, review **every quality warning** (blank frames, low frame variety, static-silhouette reuse across distinct actions, clipped borders, under-filled `icon.png`).
- For Track 2, visually inspect `sprites/sheet.png` and `icon.png` (if your toolset supports reading images) on **both a dark background and a light background** to catch:
  - dark/grey/white cutout halos or jagged hair/whisker artifacts,
  - clipped ears/tails or grid/checkerboard bleed,
  - blurry/patched blink or closed-eye frames (inspect zoomed in),
  - cross-row identity, anatomy, scale, or angle drift,
  - `1_flip` facing direction (right-facing source, sensible when mirrored left),
  - whether `walk`/`run`/`sleep`/`stretch`/`fall` actually change pose rather than just bobbing/rotating.
- For Track 1, inspect the live 3D avatar and generated studio app icon in the app when available; structural validity alone does not guarantee the proportions feel natural.
- If the `petxcursor` Rust workspace is available, confirm strict loader compatibility as well (optional):
  - The bundled `orange-cat-3d` example is covered by the `petxcursor-pack` loader tests and passes the validator with `--strict` and zero warnings.
  - If checking the bundled reference example itself, run with `--allow-builtin-id`. Note that the baked `examples/orange-cat` sheet has a minor tail-tip border touch on `run` frames `0` and `5` — leave extra padding around tails/ears in your own packs so `--strict` passes cleanly.
  - Remember `--export-template` already does a round-trip load; for custom packs, importing directly into the app gives instant bilingual diagnostics.

### 4. Hand Off Import Instructions

Provide the user with:
1. Path to the generated `.petpack` file (and unpacked folder if helpful).
2. A concise summary: `meta.id`, display name, and track. For Track 1 include preset, pattern, voice, and custom sounds; for Track 2 include frame size, direction mode, included animations, and custom sounds.
3. Exact import steps:
   - Launch **petxcursor** &rarr; click the paw tray/menu bar icon &rarr; **Settings & Preview...** (or run `petxcursor --settings`).
   - Open the **Packs / 宠物包** view.
   - **Drag and drop** `<pack-id>.petpack` (or the `<pack-id>/` folder) into the window, or use the file picker button.
   - Select the new pet from **Packs** or the paw tray menu.
   - Remind the user they can also set this pack as their independent **App Icon** from the tray menu or settings!

## Guardrails

- Never reuse built-in IDs (`builtin-*` built-in list) — always pick a custom `meta.id`.
- Never pack `.DS_Store`, `__MACOSX`, symlinks, or absolute/traversal paths into the archive.
- Never claim a pack is valid without running `validate_and_package.py` and checking that it exits `0`, and never claim a pack is "ready to use" / ship-ready while masking primitive fallback art, static-image transforms, or unaddressed quality warnings.
- Check Track 1 (`[rig]`) first for animals/mascots it can represent; do not demand source art or image generation for a procedural rig pack.
- Only when the user specifically wants an arbitrary-shape 2D sprite pack and image-generation/editing tools are unavailable with no usable art/template supplied, stop and ask the user how to proceed instead of improvising low-quality substitutes.
- Respect original artwork copyrights when converting third-party assets; remind users to set an accurate `meta.author` and `meta.license`.

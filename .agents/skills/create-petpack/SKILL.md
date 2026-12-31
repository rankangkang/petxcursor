---
name: create-petpack
description: >-
  Creates, previews, validates, and packages custom PetPack v1/v2 desktop pet packs
  (.petpack / .zip or directory) for petxcursor, including 3D procedural quadruped, critter,
  and floater rigs with composable parts, markings, faces, and secondary motion, plus 2D sprite
  sheets. Use when a user asks to design, generate, convert, fix, preview, validate, or package
  a custom pet, cat, dog, critter, bird, slime, mascot, or sprite sheet.
---

# Create a petxcursor PetPack (v1 & v2)

Turn a user's character idea, existing sprite sheet, or exported template into a validated, ready-to-import **PetPack v1 or v2** directory or `.petpack` archive for **petxcursor**.

Read [petpack-v1-spec.md](./references/petpack-v1-spec.md) whenever you need exact field defaults, valid action names, directional row ordering (`1_flip`, `2_lr`, `4_dir`, `8_dir`), resolution/capacity limits, audio keys, fallback chains, or security limits.

## Choose a Track First

PetPack has two tracks. Choose the one that fits the character before gathering art assets.

### Track 1 — 3D Procedural Rig Pack (`[rig]`, zero art assets required)

- Runs on petxcursor's native 60 FPS 3D vector engine (`Rig3dRenderer` + `CatController`): 360° smooth turning, full 16+ animations (16 native clips plus drag alias), 2-bone leg IK, analytical shadow, live 3D avatar, crisp studio app icon, and built-in `cat`/`dog`/`squeak` synthesized voices (still overridable with `[sounds]`).
- **Anatomical scope (`schema_version = 2`)**: Track 1 supports three body archetypes:
  - `quadruped`: cats, dogs/shibas, foxes, corgis, rabbits, red pandas, and other 4-legged furry pets.
  - `critter`: `scurry` hamsters, pandas, bears, and squirrels; `biped` penguins, ducks, chicks, and chibi characters.
  - `floater`: `float` ghosts, jellyfish, clouds, hovering birds, and spirits; `bounce` slimes and mochi blobs.
- **Composable v2 sculpting**: add up to 16 `[[rig.parts]]` (`fused` or `solid`, ellipsoid or capsule chain, `mirror_x`, optional secondary `motion`), 16 3D `[[rig.markings]]`, `[rig.face]` (`default`/`cartoon` sclera eyes with `eye_aspect`, `default`/`none`/`button`/`beak` nose, eye/mouth placement, whiskers), `ear_shape = "none"`, and `hide_front_limbs`.
- `schema_version = 1` remains fully supported with the original quadruped behavior; any v2-only field requires `schema_version = 2`.
- Bundled 3D examples: [orange-cat-3d](./examples/orange-cat-3d/pack.toml) (v1 quadruped), [golden-hamster-v2](./examples/golden-hamster-v2/pack.toml) (`critter`/`scurry`), [scarf-penguin-v2](./examples/scarf-penguin-v2/pack.toml) (`critter`/`biped` with `torso_shape = "egg"`, cartoon oval eyes, red scarf, flippers, feet, markings), and [mint-slime-v2](./examples/mint-slime-v2/pack.toml) (`floater`/`bounce`, animated sprout, glossy marking).
- Define the pet directly in `pack.toml`; no `sprites/`, `[sheets]`, `[animations]`, or `icon.png` are needed.

### Track 2 — 2D Sprite Sheet Pack (`[sheets]` + `[animations]`)

- For Track 2, PetPack v1/v2 uses the same sprite-sheet contract. Produce the art with whatever pipeline you prefer: Blender 3D render, Spine/Live2D, pixel art, hand-drawn frames, or AI image generation.
- Best for **pixel art, hand-drawn 2D illustration, anime characters, mecha, custom IP, and exotic topologies** that the procedural rig cannot express cleanly - such as snakes, octopuses, or a specific non-procedural drawing style.
- Reference example: [examples/orange-cat/](./examples/orange-cat/) (`pack.toml`, `sprites/sheet.png`, `icon.png`), showing the standard 10-row layout, pacing, stripes/shading consistency, sticker-edge readability, and framing. **Change `meta.id` for every custom copy** so it remains unique.
- `idle` + `walk` alone is strictly for format smoke tests. A real ship-ready 2D pack should provide distinct poses (10+ rows) instead of warping one static cutout.
- Honest runtime difference: even a multi-angle sprite pack is pre-baked, so it cannot match Track 1's continuous 360° vector turning, real-time IK, gaze tracking, live 3D avatar, or procedural studio icon. Use Track 2 when the character's shape or art style needs sprites, not as a substitute for a rig-friendly pet.

## Scope & Art-Source Policy

**First check whether the user's pet fits Track 1 (`[rig]`).** If it fits `quadruped`, `critter`, or `floater` (with optional parts, markings, custom face, and motion), build a crisp 3D Procedural PetPack directly in `pack.toml`; no image-generation tool or source art is needed.

If the user wants pixel art, hand-drawn 2D illustration, anime/mecha styling, or an exotic topology such as a snake/octopus, use Track 2. In Track 2, how the art is created (3D modeling and rendering, Spine/Live2D export, pixel art, hand-drawn frames, or AI) is up to the user.

## Workflow

### 1. Gather Character & Asset Plan

Clarify only what is missing (make sensible defaults when the user leaves choices open):

- **Pack ID (`meta.id`)**: Unique lowercase `[a-z0-9-_]{1,64}`. **Never** reuse any built-in ID (`builtin-black-cat`, `builtin-orange-cat`, `builtin-tuxedo-cat`, `builtin-calico-cat`, `builtin-shiba-yellow`, `builtin-shiba-black`, `builtin-golden-hamster`, `builtin-scarf-penguin`, `builtin-snow-ghost`, `builtin-mint-slime`) — petxcursor rejects collisions on import.
- **Display names**: `meta.name` (English/default) and optional `meta.name_zh` (Chinese).
- **Track / art source**:
  - **Track 1 — 3D Procedural Rig Pack**: Start from the closest bundled 3D example - `orange-cat-3d` for v1 quadrupeds, `golden-hamster-v2` for scurrying critters, `scarf-penguin-v2` for egg-bodied biped critters with solid parts/cartoon eyes/markings, or `mint-slime-v2` for bouncing floaters with animated parts. Use `schema_version = 2` for any archetype, face, part, marking, or secondary motion field.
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
  - `preset` supplies palette and base proportions for `cat`, `shiba`, `mameshiba`, or `hamster`. `archetype` changes the body plan: `quadruped` (`scurry`), `critter` (`scurry` or `biped`), or `floater` (`float` or `bounce`).
  - Choose `voice = "cat" | "dog" | "squeak"` (preset defaults: cat → `cat`, shiba/mameshiba → `dog`, hamster → `squeak`). Optional `[sounds]` entries override semantic synthesized cues.
  - Use `pattern = "solid" | "tabby" | "tuxedo" | "calico" | "urajiro" | "shiba_black"` and valid `#RRGGBB`/`#RRGGBBAA` colors.
  - In v2, sculpt with `[[rig.parts]]` (`fused` blends into the body; `solid` keeps a crisp rim), `[[rig.markings]]` (ellipsoid or band in target-local 3D coordinates), `[rig.face]` (`eye_style = "cartoon" | "default"`, `eye_aspect`, `nose_style = "beak" | "button" | "none" | "default"`, whiskers, eye/mouth placement), `torso_shape = "egg" | "default"`, `cheek_puff`, `torso_pear`, `leg_scale`, `ear_shape = "none"`, and `hide_front_limbs`.
  - Check [petpack-v1-spec.md](./references/petpack-v1-spec.md) Section 2B for v1 fields and Section 2C for every v2 enum, default, local coordinate system, numeric range, and dual-LOD limit (`224` ellipsoids / `48` spans).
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
- Copy the closest example - `orange-cat-3d`, `golden-hamster-v2`, `scarf-penguin-v2`, or `mint-slime-v2` - as a clean starting point and customize `[meta]` and `[rig]`; no sprite or icon assets are required.
- Only `schema_version`, `[meta]`, and `[rig]` are required. `[sheets]` and `[animations]` are optional in a rig pack and are validated only when present and non-empty.
- Omitted `[rig]` fields inherit the selected preset and archetype defaults; unknown keys in `[rig]`, `[rig.face]`, `[[rig.parts]]`, `[rig.parts.motion]`, and `[[rig.markings]]` trigger warnings, so run with `--strict` to catch typos.
- A `schema_version = 1` pack cannot use any v2-only feature; upgrade to `schema_version = 2` when adding them.
- Never import the example unchanged as a different pet: change `meta.id` when creating a custom variation.

Track 2 sprite sheet rules:
- Use **straight alpha RGBA** PNG or WebP (petxcursor premultiplies alpha automatically on load to avoid dark fringes). When resizing/removing backgrounds, decontaminate/bleed RGB from nearby opaque pixels into transparent **and** semi-transparent edges so no dark, grey, or white halo shows on light or dark desktops.
- Keep `icon.png` tightly and cleanly framed on its square canvas (aim for the character to fill roughly 55%–85% of the square, without clipping ears/tails or leaving excessive empty margins).
- Place every frame in an exact uniform cell of `frame_width × frame_height`. Keep the pet's feet/ground contact consistently aligned with `display.anchor` (default `[0.5, 0.80]` for built-in cats/dogs or `[0.5, 0.78]` schema default).
- For `"1_flip"` mode, draw characters facing **right (East)** and put animation `row` index starting at `0`.
- Keep each sheet `<= 4096 × 4096` and total pixels across all sheets `<= 32,000,000`.
- Never forget to give a newly created pack its own unique `meta.id` if you started from `--export-template`.

### 3. Validate & Package

#### AI Visual Verification Loop (Track 1)

Before packaging a 3D rig, render and inspect its offline preview using the Rust workspace build:

```bash
cargo run -p petxcursor-app -- --preview-rig ./<pack-id> --out ./<preview-dir>
```

(Installed binary syntax: `petxcursor --preview-rig ./<pack-id> --out ./<preview-dir>`.)

The CLI prints the archetype, stance, and exact normal/hi-detail LOD budgets, then writes:
- `turntable-idle.png` - front, 3/4, side, and back views at idle
- `turntable-walk.png` - the same four views while walking/bouncing/floating
- `poses-sheet.png` - representative clips across light and dark backdrops
- `silhouette-compare.png` - pure shapes compared with the built-in cat/shiba silhouettes

**Always inspect all four PNGs, especially `silhouette-compare.png`, and iterate** before packaging the `.petpack`. Confirm the archetype reads clearly at pet scale: the body silhouette is recognizable, ears/tail/limbs/accessories attach cleanly, markings land on the intended surface, the face is readable from multiple angles, and `walk` is visibly distinct from `idle`. Adjust proportions, parts, markings, colors, or motion and rerun the preview until it looks right; structural validation alone is not visual approval.

#### Strict Validation

Run the bundled validator and packager script (uses Python 3.11+ stdlib only):

```bash
python3 .agents/skills/create-petpack/scripts/validate_and_package.py ./<pack-id> --package ./<pack-id>.petpack --strict
```

(Pass `--strict` to fail with exit code `1` on quality warnings as well as structural errors.)

- Fix every reported error until the script exits with code `0`. For Track 1, it prints the preset/archetype/stance/pattern/voice summary and dual-LOD budget, and warns on unknown keys inside `[rig]`, `[rig.face]`, `[[rig.parts]]`, `[rig.parts.motion]`, and `[[rig.markings]]`; for Track 2, review **every quality warning** (blank frames, low frame variety, static-silhouette reuse across distinct actions, clipped borders, under-filled `icon.png`).
- For Track 1, the validator also prints normal and hi-detail LOD ellipsoid/span counts against the `224 / 48` renderer limits and fails when either LOD exceeds them.
- For Track 2, visually inspect `sprites/sheet.png` and `icon.png` (if your toolset supports reading images) on **both a dark background and a light background** to catch:
  - dark/grey/white cutout halos or jagged hair/whisker artifacts,
  - clipped ears/tails or grid/checkerboard bleed,
  - blurry/patched blink or closed-eye frames (inspect zoomed in),
  - cross-row identity, anatomy, scale, or angle drift,
  - `1_flip` facing direction (right-facing source, sensible when mirrored left),
  - whether `walk`/`run`/`sleep`/`stretch`/`fall` actually change pose rather than just bobbing/rotating.
- If the `petxcursor` Rust workspace is available, confirm strict loader compatibility as well (optional):
  - All bundled rig examples (`orange-cat-3d`, `golden-hamster-v2`, `scarf-penguin-v2`, `mint-slime-v2`) are covered by integration tests that load them, validate their manifests, and check their rig budgets.
  - All five bundled examples pass `validate_and_package.py --strict` with zero warnings; the sprite example uses the non-built-in ID `orange-cat-example` so it can be inspected and imported directly.
  - Remember `--export-template` already does a round-trip load; for custom packs, importing directly into the app gives instant bilingual diagnostics.

### 4. Hand Off Import Instructions

Provide the user with:
1. Path to the generated `.petpack` file (and unpacked folder if helpful).
2. A concise summary: `meta.id`, display name, and track. For Track 1 include schema version, preset, archetype/stance, pattern, voice, key v2 parts/markings/motion, LOD counts, and custom sounds; for Track 2 include frame size, direction mode, included animations, and custom sounds.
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
- Never skip the four-image `--preview-rig` visual loop for a Track 1 pack before packaging it.
- Check Track 1 (`[rig]`) first for quadrupeds, critters, floaters, and composable mascot designs it can represent; do not demand source art or image generation for a procedural rig pack.
- Only when the user specifically wants an arbitrary-shape 2D sprite pack and image-generation/editing tools are unavailable with no usable art/template supplied, stop and ask the user how to proceed instead of improvising low-quality substitutes.
- Respect original artwork copyrights when converting third-party assets; remind users to set an accurate `meta.author` and `meta.license`.

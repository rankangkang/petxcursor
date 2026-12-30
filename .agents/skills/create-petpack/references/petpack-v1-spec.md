# PetPack v1 Specification Reference

Verified directly against `crates/petxcursor-pack/src/manifest.rs`, `loader.rs`, `atlas.rs`, `crates/petxcursor-render/src/rig3d.rs`, `skeleton3d.rs`, `app_icon.rs`, `crates/petxcursor-core/src/state_machine.rs`, and `crates/petxcursor-app/src/audio.rs`.

## 1. Directory & Archive Layout

A pack can be loaded from either:
- An **unpacked directory** containing `pack.toml` at its root, or
- A **`.petpack` / `.zip` archive** with `pack.toml` either at the archive root or inside one single top-level directory.

```text
my-rig-pet/                        # Track 1: 3D procedural rig
├── pack.toml                      # [meta] + [rig] (UTF-8 TOML, schema_version = 1)
└── sounds/                        # Optional WAV / OGG / MP3 overrides
    └── meow.ogg

my-sprite-pet/                     # Track 2: 2D sprite sheet
├── pack.toml                      # [meta] + [sheets] + [animations]
├── icon.png                       # Optional thumbnail / app-icon source
├── sprites/
│   └── sheet.png                  # One or more PNG / WebP sheets declared in [sheets.*]
└── sounds/                        # Optional WAV / OGG / MP3 cues declared in [sounds]
    └── meow.ogg
```

On import into **petxcursor**, validated packs are installed to `<data_local_dir>/packs/<meta.id>/` where `<data_local_dir>` comes from `ProjectDirs::from("io", "petxcursor", "petxcursor")` (e.g., `~/Library/Application Support/io.petxcursor.petxcursor/packs/<meta.id>/` on macOS).

## 2. Two-Track Architecture & Minimal Manifests

PetPack v1 has two runtime tracks:

| Track | Required content | Runtime | Best for |
| :--- | :--- | :--- | :--- |
| **Track 1 — 3D Procedural Rig Pack** | `[meta]` + `[rig]` | Native 60 FPS 3D vector engine (`Rig3dRenderer` + `CatController`) | Quadrupeds, soft round animals, and mascots |
| **Track 2 — 2D Sprite Sheet Pack** | `[meta]` + `[sheets.*]` + `idle` & `walk` animations | Pre-baked sprite compositor | Arbitrary non-quadrupeds, custom shapes, anime/mecha/pixel styles |

### 2A. Track 2 — 2D Sprite Sheet Pack (`[sheets]` + `[animations]`)

When `[rig]` is absent, at least one sprite sheet and the `idle` and `walk` animations are required:

```toml
schema_version = 1

[meta]
id = "my-custom-cat"          # Required: 1..=64 chars matching [a-z0-9-_]
name = "My Custom Cat"        # Required: non-empty display name
name_zh = "我的小猫"           # Optional: Chinese display name
author = "Your Name"          # Optional
version = "1.0.0"             # Optional (default: "1.0.0")
license = "MIT"               # Optional

[display]
scale = 1.0                   # (0.1, 8.0], default 1.0
filter = "bilinear"           # "bilinear" (default) | "nearest" (pixel art!)
anchor = [0.5, 0.80]          # [x, y] in [0.0, 1.0], schema default [0.5, 0.78]

[display.shadow]
enabled = true
radius_x = 26.0               # >= 0
radius_y = 8.0                # >= 0
offset_y = 4.0
alpha = 0.16                  # [0.0, 1.0]

[follow]
paw_reach = 24.0              # >= 0
walk_speed_threshold = 24.0   # >= 0
run_speed_threshold = 220.0   # >= walk_speed_threshold
sit_after_secs = 6.0          # > 0
sleep_after_secs = 40.0       # >= sit_after_secs

[cursor]
dot_radius = 5.0              # > 0
dot_rim = 2.5                 # >= 0

[sheets.main]
file = "sprites/sheet.png"    # Relative path with '/' only
frame_width = 128             # 1..=4096
frame_height = 128            # 1..=4096
directions = "1_flip"         # "1_flip" | "2_lr" | "4_dir" | "8_dir"

[animations.idle]
sheet = "main"
row = 0                       # Starting row index (0-based)
frames = 6                    # >= 1
fps = 8.0                     # (0.0, 120.0]
loop = true                   # Optional, default true

[animations.walk]
sheet = "main"
row = 1
frames = 8
fps = 14.0
loop = true
```

`idle` + `walk` alone is strictly for format smoke tests. A real ship-ready 2D pack should provide distinct poses (10+ rows) instead of warping one static cutout. Even with many frames and `4_dir`/`8_dir` rows, a pre-baked sprite pack cannot match Track 1's continuous 360° vector turning, live leg IK, gaze tracking, or live 3D avatar.

### 2B. 3D Procedural Rig Pack (`[rig]`)

A `[rig]` table opens the native 60 FPS 3D vector path (`Rig3dRenderer` + `CatController`): 360° smooth turning, full 16+ animations (16 native clips plus drag alias), 2-bone leg IK, analytical ground shadow, live 3D avatar, auto-generated crisp studio app icon, and built-in `cat`/`dog`/`squeak` synthesized voices. It requires **zero art assets**. No `[sheets]`, `[animations]`, or `icon.png` are needed; `[sheets]` and `[animations]` are optional and are validated only when present and non-empty.

**Anatomical boundary**: `[rig]` parameterizes one shared quadruped skeleton and gait (proportions, ear/tail silhouette, muzzle, coat pattern, palette, voice). It fits cats, dogs/shibas, foxes, red pandas, and similar 4-legged furry pets; fundamentally different body plans or locomotion (birds, fish, slimes, bipedal characters, authentic upright rodents, or arbitrary custom meshes) belong on Track 2 (`[sheets]`).

Minimal rig pack:

```toml
schema_version = 1

[meta]
id = "orange-cat-3d"
name = "Marmalade Cat (3D Example)"
name_zh = "小橘猫（3D 示例）"

[rig]
preset = "cat"      # Every other [rig] field is optional and inherits preset defaults.
pattern = "tabby"
fur = "#EE8E35"
stripe = "#C55F14"
```

All `[rig]` fields are optional. `preset` defaults to `"cat"`; omitted fields inherit the selected preset's defaults below. Enum values are exact `snake_case` strings, and numeric values must be finite TOML numbers (booleans are rejected).

#### Native Presets and Anatomy Fields

`preset` allowed values: `"cat"`, `"shiba"`, `"mameshiba"`, `"hamster"` (default `"cat"`).
`ear_shape` allowed values: `"pointed"`, `"shiba"`, `"round"`, `"long"`.
`tail_shape` allowed values: `"cat"`, `"shiba"`, `"pom"`, `"none"`.
`pattern` allowed values: `"solid"`, `"tabby"`, `"tuxedo"`, `"calico"`, `"urajiro"`, `"shiba_black"`.

| Field | Type / Valid range | `cat` default | `shiba` default | `mameshiba` default | `hamster` default |
| :--- | :--- | :---: | :---: | :---: | :---: |
| `skull_radii` | 3 finite numbers, each `[14.0, 36.0]` | `[26.0, 20.0, 21.5]` | `[25.2, 21.0, 21.2]` | `[25.6, 21.5, 21.6]` | `[28.0, 21.5, 22.0]` |
| `head_scale` | finite `[0.55, 1.25]` | `0.8` | `0.82` | `0.85` | `0.88` |
| `body_chub` | finite `[0.75, 1.40]` | `1.0` | `1.04` | `1.07` | `1.18` |
| `leg_plump` | finite `[0.0, 2.5]` | `0.0` | `0.7` | `1.0` | `1.1` |
| `ear_shape` | enum above | `"pointed"` | `"shiba"` | `"shiba"` | `"round"` |
| `ear_height` | finite `[5.0, 34.0]` | `25.0` | `12.6` | `12.0` | `10.5` |
| `tail_shape` | enum above | `"cat"` | `"shiba"` | `"shiba"` | `"pom"` |
| `tail_len` | finite `[0.0, 64.0]` | `52.0` | `48.5` | `47.5` | `12.0` |
| `tail_r0` | finite `[1.0, 10.0]` | `4.5` | `4.8` | `4.9` | `5.5` |
| `tail_r1` | finite `[0.5, 10.0]` | `1.7` | `2.5` | `2.6` | `4.5` |
| `has_muzzle` | boolean | `false` | `true` | `true` | `false` |
| `pattern` | enum above | `"solid"` | `"urajiro"` | `"shiba_black"` | `"urajiro"` |
| `eye_r` | finite `[2.5, 8.5]` | `5.6` | `5.7` | `5.8` | `5.5` |
| `eye_w` | finite `[0.8, 3.5]` | `1.5` | `2.0` | `2.0` | `1.9` |
| `maro_dots` | boolean | `false` | `false` | `true` | `false` |

#### Palette Fields, Hex Colors, and Pattern Accents

Every color field below is optional. When present it must be a string matching `^#(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$`: case-insensitive `#RRGGBB` or `#RRGGBBAA`. `#RRGGBB` implies alpha `FF`; `#RRGGBBAA` carries an explicit alpha byte. Omitting a color keeps the preset default. Because optional colors are nullable in Rust, omission is the only way to inherit the preset; there is no "unset" hex value.

| Field | Role | `cat` default | `shiba` default | `mameshiba` default | `hamster` default |
| :--- | :--- | :---: | :---: | :---: | :---: |
| `fur` | Main coat color; overriding it also recomputes the shaded fur tone | `#050505` | `#DD8A3B` | `#24201D` | `#D99242` |
| `rim` | Shaded contour / rim color | `#414141` | `#9A5B22` | `#38332F` | `#9A5B22` |
| `eye` | Sclera / base eye color | `#EAB73C` | `#F8F3E8` | `#F6F0E4` | `#FAF5EB` |
| `lid` | Eyelid / eye-outline color | `#EAB73C` | `#382212` | `#D9AC7A` | `#4A2A10` |
| `pupil` | Optional pupil color | omitted | `#1B130D` | `#151210` | `#1B130D` |
| `nose` | Optional nose color | omitted | `#1F1916` | `#12100E` | `#E9969D` |
| `inner_ear` | Optional inner-ear color | omitted | `#F0D7BE` | `#DFCEB8` | `#F0C4BE` |
| `stripe` | Tabby stripe accent | omitted | omitted | omitted | omitted |
| `secondary` | Primary marking color used by `urajiro`, `tuxedo`, `calico`, and `shiba_black` | omitted | `#F7EEDF` | `#F0E1C8` | `#FAF1E2` |
| `tertiary` | Third marking color used by `calico` and `shiba_black` | omitted | omitted | `#CE9960` | omitted |
| `mouth` | Mouth-line color | `#A32A38` | `#7E222C` | `#882832` | `#9B3D49` |
| `cheek_blush` | Optional cheek-blush color | omitted | omitted | omitted | `#F2A6A0` |

Set the matching accent when switching to a pattern whose accent is absent from the base preset: for example, `cat` normally omits `stripe` and `secondary`, so `pattern = "tabby"` needs `stripe`, while `pattern = "tuxedo"` or `"urajiro"` needs `secondary`. `calico` uses both `secondary` and `tertiary`; `shiba_black` uses `secondary` plus `tertiary` (falling back to a tan tone when `tertiary` is omitted).

#### Voice Behavior and Audio Overrides

`voice` allowed values: `"cat"`, `"dog"`, `"squeak"`. Defaults by preset: `cat` → `"cat"`, `shiba` → `"dog"`, `mameshiba` → `"dog"`, `hamster` → `"squeak"`.

The selected voice drives the synthesized cue bank (cat meow/purr, dog bark/pant, hamster squeak/chirp) and the matching expression/speech-bubble style (`MEOW`, `WOOF`, or `SQUEAK`). It does not require audio files. Optional `[sounds]` entries still override synthesized semantic cues for the specified keys; any omitted key falls back to the rig's selected synthesized voice.

#### Strict Validation Notes

- All numeric fields enforce the ranges above and reject booleans, NaN, and infinity.
- `skull_radii` must be an array of exactly 3 finite numbers.
- `has_muzzle` and `maro_dots` must be booleans when present.
- All 12 color fields must match the `#RRGGBB` / `#RRGGBBAA` rule when present.
- Unknown keys inside `[rig]` (for example `ear_shap`) are reported as warnings; `--strict` turns warnings into a non-zero exit so typos are caught.
- The bundled [orange-cat-3d example](../examples/orange-cat-3d/pack.toml) is a complete, ready-to-import rig-only pack.

## 3. Reserved Built-in Pack IDs (Do Not Reuse)

Importing a pack with any of these IDs is rejected:
- `builtin-black-cat`
- `builtin-orange-cat`
- `builtin-tuxedo-cat`
- `builtin-calico-cat`
- `builtin-shiba-yellow`
- `builtin-shiba-black`

## 4. Track 2 Direction Layouts (`sheets.<name>.directions`)

For sprite-sheet packs, each animation starts at `anim.row` and consumes `row_count` consecutive rows in the sheet. Track 1 (`[rig]`) handles 360° turning natively and does not use sprite rows.

| Value | Rows Consumed | Row Order & Mirroring |
| :--- | :---: | :--- |
| `"1_flip"` *(default)* | 1 | Row `0`: facing **right (East)**. Auto-flipped horizontally when facing left. |
| `"2_lr"` | 2 | Row `0`: facing right, Row `1`: facing left. |
| `"4_dir"` | 4 | Row `0`: South (down), Row `1`: East (right), Row `2`: North (up), Row `3`: West (left). |
| `"8_dir"` | 8 | `0`: S, `1`: SE, `2`: E, `3`: NE, `4`: N, `5`: NW, `6`: W, `7`: SW. |

Required sheet bounds for every animation:
- `sheet_width >= frames * frame_width`
- `sheet_height >= (row + row_count) * frame_height`

In `"1_flip"` mode, verify every pose (including `sit`, `sleep`, `paw_left`, and `fall`) faces **right** consistently before relying on automatic horizontal flipping.

## 5. Action Vocabulary & Fallback Chains

For Track 2, valid keys under `[animations.<action>]` (and valid values for `next`) are listed below. `idle` and `walk` are required for 2D packs only. Track 1 (`[rig]`) renders all 16 native procedural clips plus the drag alias automatically and does not require `[animations]`.

| Action | 2D Pack Requirement | Fallback Chain if Omitted | Built-in Procedural Effect |
| :--- | :---: | :--- | :--- |
| `idle` | **Yes** | `idle` | — |
| `walk` | **Yes** | `walk` | — |
| `run` | No | `run` &rarr; `walk` *(1.4× speed)* | — |
| `sit` | No | `sit` &rarr; `idle` | — |
| `loading` | No | `loading` &rarr; `sit` &rarr; `idle` | — |
| `stretch` | No | `stretch` &rarr; `sit` &rarr; `idle` | — |
| `lie_down` | No | `lie_down` &rarr; `sit` &rarr; `idle` | — |
| `sleep` | No | `sleep` &rarr; `sit` &rarr; `idle` | `SleepZzz` |
| `wake` | No | `wake` &rarr; `idle` | — |
| `paw_left` | No | `paw_left` &rarr; `idle` | `PawImpact` |
| `paw_right` | No | `paw_right` &rarr; `paw_left` &rarr; `idle` | `PawImpact` |
| `paw_both` | No | `paw_both` &rarr; `paw_left` &rarr; `idle` | `PawImpact` |
| `drag` | No | `drag` &rarr; `walk` | — |
| `roll` | No | `roll` &rarr; `walk` | — |
| `purr` | No | `purr` &rarr; `idle` | `PurrHearts` |
| `fall` | No | `fall` &rarr; `idle` | `DizzyStars` |
| `meow` | No | `meow` &rarr; `idle` | `MeowBubble` |

Note: Built-in sprite packs (see the bundled reference example in [examples/orange-cat/](../examples/orange-cat/)) ship 10 rows at `128×128` (`1024×1280` sheet):
`0: idle (6f, 8fps)` · `1: walk (8f, 14fps)` · `2: run (6f, 18fps)` · `3: sit (6f, 6fps)` · `4: stretch (6f, 8fps, next="sit")` · `5: sleep (4f, 4fps)` · `6: paw_left (4f, 16fps, next="idle")` · `7: paw_right (4f, 16fps, next="idle")` · `8: purr (6f, 10fps)` · `9: fall (6f, 12fps, next="idle")`.

### Resolution, Frame Count & Multi-Sheet Capacity

- **Three separate knobs**:
  - `frame_width × frame_height` sets **spatial sharpness** (use `256×256` for crisp Retina rendering; more frames never sharpen a low-res cell).
  - `frames` & `fps` set **motion smoothness** (8–12 frames at 12–18 fps is a practical sweet spot for desktop pets).
  - `directions` sets **turning smoothness** (`1_flip` → `4_dir` → `8_dir`).
- **Single-sheet grid capacity** (`MAX_SHEET_DIMENSION = 4096`):
  - `128×128`: up to **32 frames/row × 32 rows**
  - `256×256`: up to **16 frames/row × 16 rows**
- **Multiple sheets**: Declare additional tables under `[sheets.<name>]` (e.g. `[sheets.walk]`, `[sheets.sleep]`) and point each animation's `sheet = "<name>"` to it when combining `256×256` frames with `4_dir` or `8_dir`. Keep the sum of all sheet pixels ≤ `32,000,000` px (~128 MB decoded premultiplied RGBA).
- **Pre-baked sprite limit**: Sprite packs cannot match continuous 360° vector rotation, real-time IK, or gaze tracking regardless of frame count; crisp resolution, distinct poses, and `4_dir`/`8_dir` rows close most of the perceived gap.

Optional Track 2 animation fields:
- `loop = true|false` (default `true`)
- `next = "<action>"` (for one-shot animations such as `stretch`, `paw_left`, `fall`, `wake`)
- `sound = "<sound_key>"` (must exist in `[sounds]`)

## 6. Custom Audio (`[sounds]`)

Both tracks accept optional `[sounds]` entries declared as `key = "sounds/file.ogg"` (WAV, OGG, or MP3). Supported semantic sound keys automatically played by the audio worker:

`meow` · `purr` · `paw` · `tap` · `roll` · `alert` · `wake` · `rub` · `drop` · `sleep`

Any omitted key falls back to petxcursor's zero-copyright synthesized sound cue. Track 1 selects its synthesized voice bank with `[rig].voice` (`cat`, `dog`, or `squeak`; preset-derived by default). Track 2 uses its default synthesized cue bank (dog for built-in Shiba packs, cat otherwise). Both one-shot cues and continuous loops (`purr`, `roll`, `sleep`) load custom pack audio, and a Track 2 animation's optional `sound = "<key>"` binding overrides the default key for that action. Note: packs imported via **Settings &rarr; Packs** are extracted to disk under `<data_local_dir>/packs/<meta.id>/`, which is required for custom audio playback (unextracted `.petpack` zip handles fall back to synthesized cues).

## 7. Security & Resource Limits

| Guard | Limit |
| :--- | :--- |
| Max single file (uncompressed) | `16 MiB` (`16,777,216` bytes) |
| Max total archive (uncompressed) | `64 MiB` (`67,108,864` bytes) |
| Max sprite sheet width / height | `4096 × 4096` px |
| Max `frame_width` / `frame_height` | `4096` px |
| Max total pixels across all sheets | `32,000,000` px |
| Path rules | Relative only, `/` separators only, no `..`, no NUL, no drive prefix (`C:`) |
| Symlinks | Forbidden inside both directories and ZIP/`.petpack` archives |

For crisp **pixel art**, set `filter = "nearest"` under `[display]` so sprites scale sharply without bilinear blur.

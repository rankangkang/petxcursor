# PetPack v1 Specification Reference

Verified directly against `crates/petxcursor-pack/src/manifest.rs`, `loader.rs`, `atlas.rs`, `crates/petxcursor-core/src/state_machine.rs`, and `crates/petxcursor-app/src/audio.rs`.

## 1. Directory & Archive Layout

A pack can be loaded from either:
- An **unpacked directory** containing `pack.toml` at its root, or
- A **`.petpack` / `.zip` archive** with `pack.toml` either at the archive root or inside one single top-level directory.

```text
my-pet/
├── pack.toml            # Required (UTF-8 TOML, schema_version = 1)
├── icon.png             # Optional thumbnail / card / app-icon source
├── sprites/
│   └── sheet.png        # One or more PNG / WebP sheets declared in [sheets.*]
└── sounds/              # Optional WAV / OGG / MP3 cues declared in [sounds]
    └── meow.ogg
```

On import into **petxcursor**, validated packs are installed to `<data_local_dir>/petxcursor/packs/<meta.id>/` (`ProjectDirs::from("io", "petxcursor", "petxcursor")`).

## 2. Minimal Valid `pack.toml`

Only `idle` and `walk` animations are required:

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

## 3. Reserved Built-in Pack IDs (Do Not Reuse)

Importing a pack with any of these IDs is rejected:
- `builtin-black-cat`
- `builtin-orange-cat`
- `builtin-tuxedo-cat`
- `builtin-calico-cat`
- `builtin-shiba-yellow`
- `builtin-shiba-black`

## 4. Direction Layouts (`sheets.<name>.directions`)

Each animation starts at `anim.row` and consumes `row_count` consecutive rows in the sheet:

| Value | Rows Consumed | Row Order & Mirroring |
| :--- | :---: | :--- |
| `"1_flip"` *(default)* | 1 | Row `0`: facing **right (East)**. Auto-flipped horizontally when facing left. |
| `"2_lr"` | 2 | Row `0`: facing right, Row `1`: facing left. |
| `"4_dir"` | 4 | Row `0`: South (down), Row `1`: East (right), Row `2`: North (up), Row `3`: West (left). |
| `"8_dir"` | 8 | `0`: S, `1`: SE, `2`: E, `3`: NE, `4`: N, `5`: NW, `6`: W, `7`: SW. |

Required sheet bounds for every animation:
- `sheet_width >= frames * frame_width`
- `sheet_height >= (row + row_count) * frame_height`

## 5. Full Action Vocabulary & Fallback Chains

Valid keys under `[animations.<action>]` (and valid values for `next`):

| Action | Required? | Fallback Chain if Omitted | Built-in Procedural Effect |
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

Note: Built-in packs ship 10 rows at `128×128` (`1024×1280` sheet):
`0: idle (6f, 8fps)` · `1: walk (8f, 14fps)` · `2: run (6f, 18fps)` · `3: sit (6f, 6fps)` · `4: stretch (6f, 8fps, next="sit")` · `5: sleep (4f, 4fps)` · `6: paw_left (4f, 16fps, next="idle")` · `7: paw_right (4f, 16fps, next="idle")` · `8: purr (6f, 10fps)` · `9: fall (6f, 12fps, next="idle")`.

Optional animation fields:
- `loop = true|false` (default `true`)
- `next = "<action>"` (for one-shot animations such as `stretch`, `paw_left`, `fall`, `wake`)
- `sound = "<sound_key>"` (must exist in `[sounds]`)

## 6. Custom Audio (`[sounds]`)

Declare files as `key = "sounds/file.ogg"` (WAV, OGG, or MP3). Supported semantic sound keys automatically played by the audio worker:

`meow` · `purr` · `paw` · `tap` · `roll` · `alert` · `wake` · `rub` · `drop` · `sleep`

Any omitted key falls back to petxcursor's zero-copyright synthesized sound cue. Both one-shot cues and continuous loops (`purr`, `roll`, `sleep`) load custom pack audio, and an animation's optional `sound = "<key>"` binding overrides the default key for that action. Note: packs imported via **Settings &rarr; Packs** are extracted to disk under `<data_local_dir>/petxcursor/packs/<meta.id>/`, which is required for custom audio playback (unextracted `.petpack` zip handles fall back to synthesized cues).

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

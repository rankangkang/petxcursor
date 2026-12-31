# PetPack v1 & v2 Specification Reference

Verified directly against `crates/petxcursor-pack/src/manifest.rs`, `loader.rs`, `atlas.rs`, `crates/petxcursor-render/src/rig3d.rs`, `skeleton3d.rs`, `app_icon.rs`, `crates/petxcursor-core/src/state_machine.rs`, and `crates/petxcursor-app/src/audio.rs`.

## 1. Directory & Archive Layout

A pack can be loaded from either:
- An **unpacked directory** containing `pack.toml` at its root, or
- A **`.petpack` / `.zip` archive** with `pack.toml` either at the archive root or inside one single top-level directory.

```text
my-rig-pet/                        # Track 1: 3D procedural rig
├── pack.toml                      # [meta] + [rig] (UTF-8 TOML, schema_version = 1 or 2)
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

PetPack v1 and v2 have two runtime tracks:

| Track | Required content | Runtime | Best for |
| :--- | :--- | :--- | :--- |
| **Track 1 — 3D Procedural Rig Pack** | `[meta]` + `[rig]` | Native 60 FPS 3D vector engine (`Rig3dRenderer` + `CatController`) | `quadruped`, `critter`, and `floater` archetypes; soft animals, birds, floating spirits, slimes, and composable mascots |
| **Track 2 — 2D Sprite Sheet Pack** | `[meta]` + `[sheets.*]` + `idle` & `walk` animations | Pre-baked sprite compositor | Pixel art, hand-drawn 2D illustration, anime/mecha styles, and exotic topologies such as snakes or octopuses |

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

### 2B. PetPack v1 3D Rig (`[rig]`, `schema_version = 1`)

A `[rig]` table opens the native 60 FPS 3D vector path (`Rig3dRenderer` + `CatController`): 360° smooth turning, full 16+ animations (16 native clips plus drag alias), 2-bone leg IK, analytical ground shadow, live 3D avatar, auto-generated crisp studio app icon, and built-in `cat`/`dog`/`squeak` synthesized voices. It requires **zero art assets**. No `[sheets]`, `[animations]`, or `icon.png` are needed; `[sheets]` and `[animations]` are optional and are validated only when present and non-empty.

**v1 anatomical boundary**: `schema_version = 1` parameterizes one shared quadruped skeleton and gait (proportions, ear/tail silhouette, muzzle, coat pattern, palette, voice). It fits cats, dogs/shibas, foxes, red pandas, and similar 4-legged furry pets. Section 2C adds `critter`/`floater` archetypes, composable parts, markings, custom faces, and secondary motion under `schema_version = 2`.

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
`ear_shape` allowed values in v1: `"pointed"`, `"shiba"`, `"round"`, `"long"` (`"none"` is v2-only).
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

### 2C. PetPack v2 3D Rig Specification (`[rig]`, `schema_version = 2`)

`schema_version = 2` keeps every v1 field and adds three body archetypes, face overrides, composable 3D parts, surface markings, and secondary part motion.

The exact v1/v2 boundary: if `schema_version = 1` and any of `archetype`, `walk_stance`, `torso_shape`, `cheek_puff`, `torso_pear`, `leg_scale`, `hide_front_limbs`, `ear_shape = "none"`, `[rig.face]`, non-empty `[[rig.parts]]`, or non-empty `[[rig.markings]]` is present, validation fails with a message to upgrade to `schema_version = 2`. Any value other than `1` or `2` is rejected.

#### Archetypes, Stances, and Body Fields

| Field | Type / valid values | Default and behavior |
| :--- | :--- | :--- |
| `archetype` | `"quadruped"` \| `"critter"` \| `"floater"` | `"quadruped"`. `critter` uses an upright/round torso with two front leg chains and two hind leg chains; `floater` removes all leg chains. |
| `walk_stance` | `"scurry"` \| `"biped"` \| `"float"` \| `"bounce"` | `"scurry"` for `quadruped`/`critter`; `"float"` for `floater`. Intended pairings: quadruped → scurry; critter → scurry or biped; floater → float or bounce. An explicit value overrides the default. |
| `torso_shape` | `"default"` \| `"egg"` | `"default"`. When paired with `archetype = "critter"` and `walk_stance = "biped"`, `"egg"` enables a smooth vertical egg torso with zero spine arch and centered planted feet (ideal for penguins/birds/egg mascots). Default `biped` keeps original proportions. |
| `cheek_puff` | finite `[0.0, 1.5]` | `0.0` quadruped/floater; `0.9` critter. Values `> 0.01` add two cheek ellipsoids and one cheek span. |
| `torso_pear` | finite `[0.0, 1.5]` | `0.0` quadruped; `0.45` floater; `0.55` critter. |
| `leg_scale` | finite `[0.35, 1.4]` | `1.0` quadruped/floater; `0.58` critter. |
| `hide_front_limbs` | boolean | `false`. Hides the two front limb ellipsoid/spans while keeping the solved IK bones available for attached parts and paw effects. Ignored for legless `floater`. |
| `ear_shape = "none"` | v2-only enum addition | Removes ear geometry (and its `14` normal / `26` hi-detail ellipsoids and `4` spans). |

Archetype defaults apply before explicit `[rig]` overrides:

- `critter`: `walk_stance = "scurry"`, `cheek_puff = 0.9`, `torso_pear = 0.55`, `leg_scale = 0.58`, `skull_radii = [26.5, 21.5, 22.0]`, `ear_shape = "round"`, `ear_height = 8.8`, `tail_shape = "pom"`, `tail_len = 9.5`, `tail_r0 = 4.2`, `tail_r1 = 4.6`, `has_muzzle = false`.
- `floater`: `walk_stance = "float"`, `cheek_puff = 0.0`, `torso_pear = 0.45`, `skull_radii = [24.0, 20.5, 21.5]`, `head_scale = 0.94`, `ear_shape = "none"`, `tail_shape = "none"`, `has_muzzle = false`.

#### `[rig.face]`

All fields are optional. Unknown keys emit warnings and fail under `--strict`.

| Field | Type / valid range | Default |
| :--- | :--- | :---: |
| `eye_az` | finite `[0.15, 0.90]` | `0.485` |
| `eye_el` | finite `[-0.35, 0.55]` | `0.12` |
| `eye_style` | `"default"` \| `"cartoon"` | `"default"`. `"cartoon"` draws solid sclera ovals (`eye`) with gaze-tracking pupils (`pupil`, fallback `#0A0A0D`) and specular glints when open; `eye_w` is used only for closed/happy/dizzy strokes and default eyes. |
| `eye_aspect` | finite `[0.5, 2.0]` | `1.0`. Vertical height multiplier applied to both eye styles (`> 1.0` makes tall oval eyes). |
| `nose_style` | `"default"` \| `"none"` \| `"button"` \| `"beak"` | `"default"` |
| `nose_scale` | finite `[0.4, 2.2]` | `1.0` |
| `mouth_el` | finite `[-0.55, 0.15]` | `-0.34` |
| `whiskers` | boolean | `false` |

#### `[[rig.parts]]` — Composable 3D Parts

Limits: at most `16` entries; after `mirror_x` expansion at most `24` parts and at most `64` extra ellipsoids. A plain ellipsoid contributes `1`; a capsule chain contributes its `segments` count (`2..=6`, default `4`), and a mirrored part counts twice.

| Field | Type / valid range | Default / notes |
| :--- | :--- | :--- |
| `bone` | `"head"` \| `"chest"` \| `"pelvis"` \| `"tail"` \| `"leg_fl"` \| `"leg_fr"` \| `"leg_bl"` \| `"leg_br"` | Required. The part follows this solved bone frame, including pose, head tilt, and leg IK. |
| `mode` | `"fused"` \| `"solid"` | `"fused"`. Fused parts blend smoothly with attached anatomy; solid parts keep a distinct outline/rim and get their own part span. |
| `shape` | `"ellipsoid"` \| `"capsule_chain"` | `"ellipsoid"`. |
| `pos` | 3 finite numbers, each `[-45.0, 45.0]` | Required, bone-local center. |
| `radii` | 3 finite numbers, each `[0.5, 28.0]` | Required, local X/Y/Z radii. |
| `end` | 3 finite numbers, each `[-45.0, 45.0]` | Required for `capsule_chain`; optional for ellipsoid (motion/compiler defaults to `pos`). |
| `end_scale` | finite `[0.15, 2.0]` | `0.7`. Radius multiplier at the capsule end, linearly interpolated from `1.0`. |
| `segments` | integer `2..=6` | `4`. Capsule ellipsoid count; validated whenever present. |
| `melt` | finite `[0.0, 10.0]` | `2.5`. Smooth-union blend radius for fused parts. |
| `color` | `#RRGGBB` or `#RRGGBBAA` | Required for `solid`; optional for `fused`. Omitted fused color inherits the coat. |
| `rim` | `#RRGGBB` or `#RRGGBBAA` | Optional; solid parts default to a darkened copy of `color`. |
| `mirror_x` | boolean | `false`. Emits a second copy with X negated. |
| `motion` | `[rig.parts.motion]` table | Optional secondary motion, documented below. |

**Bone-local coordinate systems** (all use `[x, y, z]`):

- `head`: origin at skull center; `+X` lateral, `+Y` skull-up, `+Z` toward the face. Axes follow skull orientation and include `head_scale`.
- `chest`, `pelvis`: origin at the respective joint; orthonormal root-relative `+X` lateral, `+Y` up, `+Z` forward.
- `tail`: origin at tail base (`tail[0]`); `+Z` along the tail direction, `+X` root-lateral projected perpendicular to `+Z`, `+Y = Z × X`.
- `leg_fl`, `leg_fr`, `leg_bl`, `leg_br`: origin at that leg's hip; `+Z` points from hip toward paw, `+X` is root-lateral projected perpendicular to `+Z`, `+Y = Z × X`. Front limbs remain solvable when `hide_front_limbs = true`.

`mirror_x` negates `pos.x`, `end.x`, and the X components of `sway` and `flap` on the mirrored copy.

##### `[rig.parts.motion]`

Motion uses a continuous animation phase; `speed_gain` scales amplitude with movement speed. Unknown keys emit warnings and fail under `--strict`.

| Field | Type / valid range | Default | Effect |
| :--- | :--- | :---: | :--- |
| `freq` | finite `[0.25, 6.0]` | `1.0` | Oscillation frequency multiplier. |
| `phase_offset` | finite `[-6.2832, 6.2832]` | `0.0` | Phase offset in radians. |
| `sway` | 3 finite numbers, each `[-8.0, 8.0]` | `[0, 0, 0]` | Bone-local translation applied to the whole part. |
| `flap` | 3 finite numbers, each `[-12.0, 12.0]` | `[0, 0, 0]` | Extra tip motion on a capsule chain's `end`, or extra translation of an ellipsoid. |
| `speed_gain` | finite `[0.0, 3.0]` | `1.0` | Extra amplitude multiplier from normalized movement speed. |
| `anti_phase` | boolean | `false` | Inverts oscillation phase on the mirrored X copy (alternating wiggle instead of symmetric flap). |

#### `[[rig.markings]]` — 3D Surface Markings

Limits: at most `16` entries; after `mirror_x` expansion at most `24`. Markings add no geometry to the LOD budget. Unsupported keys emit warnings and fail under `--strict`.

| Field | Type / valid range | Default / notes |
| :--- | :--- | :--- |
| `target` | `"head"` \| `"body"` \| `"tail"` \| `"legs"` | Required. Selects the coordinate system and surface group. |
| `shape` | `"ellipsoid"` \| `"band"` | `"ellipsoid"`. |
| `color` | `#RRGGBB` or `#RRGGBBAA` | Required. Alpha multiplies marking strength. |
| `pos` | ellipsoid: 3 numbers, each `[-2.5, 2.5]` | Default `[0, 0, 0]`. Target-local center; ignored for bands. |
| `radii` | ellipsoid: 3 numbers, each `[0.05, 3.0]` | Default `[0, 0, 0]`, which fails validation: supply positive radii for ellipsoid markings. Ignored for bands. |
| `axis` | `"x"` \| `"y"` \| `"z"` | `"y"`. Band axis only. |
| `min` | finite `[-2.0, 2.0]` | Required for bands. |
| `max` | finite `[-2.0, 2.0]` | Required for bands; must satisfy `min < max`. |
| `softness` | finite `[0.02, 0.6]` | `0.1`. Smooth edge width in target-local units. |
| `mirror_x` | boolean | `false`. Mirrors ellipsoid `pos.x`; bands remain unchanged in the renderer, though both copies count toward the expanded limit. |

**Marking-local coordinate systems**:

- `head`: normalized skull coordinates `[x / skull_rx, y / skull_ry, z / skull_rz]` relative to skull center. `+X` lateral, `+Y` up, `+Z` toward the face; surfaces lie near the unit sphere (front center `[0, 0, 1]`, forehead `[0, 1, 0]`, belly of chin negative Y).
- `body`: `[lateral / local_body_radius, vertical / local_body_radius, spine_u]`. The first two axes are normalized sideways/up offsets from the closest spine point; `spine_u = 0` is pelvis/rump and `spine_u = 1` is chest/neck. A belly patch uses `y < 0`; a band on `z` follows the spine from rump to chest.
- `tail`: `[0.0, 0.0, tail_u]` only: `tail_u = 0` at base, `1` at tip. Use `pos = [0, 0, tail_u]` for ellipsoids or `axis = "z"` for bands such as tail tips.
- `legs`: `[lateral / (10 + leg_plump), leg_u, front_flag]`. `leg_u = 0` is the hip and `1` is the toe tip; `front_flag = +1` selects front legs and `-1` selects hind legs. A band on `axis = "y"` creates socks on both sides; an ellipsoid targeting only front or hind legs should set `z` near `+1` or `-1`.

#### Dual-LOD Budgets (`224` Ellipsoids / `48` Spans)

The renderer assembles two LODs and rejects either if it exceeds **224 ellipsoids** or **48 spans**. The validator and `--preview-rig` print both counts:

| Contribution | Normal LOD | Hi-detail LOD |
| :--- | :---: | :---: |
| Torso + neck + skull base | `spine 5 + 1 + neck 3 + skull 1 = 10` | `spine 10 + 1 + neck 8 + skull 1 = 20` |
| Each visible leg chain | `4 + 2 = 6` ellipsoids, `1` span | `8 + 2 = 10` ellipsoids, `1` span |
| Tail (unless `none`) | `12 + 1 = 13` ellipsoids, `1` span | `12 + 1 + 12 = 25` ellipsoids, `1` span |
| Muzzle (when `has_muzzle`) | `4` ellipsoids, `1` span | `6` ellipsoids, `1` span |
| Cheek puffs (when `cheek_puff > 0.01`) | `2` ellipsoids, `1` span | `2` ellipsoids, `1` span |
| Ears (unless `none`) | `2 × (6 + 1) = 14` ellipsoids, `4` spans | `2 × (12 + 1) = 26` ellipsoids, `4` spans |
| Each expanded part copy | `1` ellipsoid, or `segments` for capsule chain; `1` span | Same part geometry count; `1` span |
| Body + skull baseline spans | `2` | `2` |

`leg_chains` is `0` for `floater`, `2` when `hide_front_limbs = true`, otherwise `4`. Markings and face settings do not add ellipsoids or spans; only parts do.

#### Offline `--preview-rig` Verification CLI

```bash
petxcursor --preview-rig <pack-dir-or-builtin-id> --out <output-dir>
cargo run -p petxcursor-app -- --preview-rig <pack-dir> --out <output-dir>
```

- Accepts a pack directory, `.petpack`/`.zip`, `pack.toml`, or built-in ID.
- Prints `archetype`, `walk_stance`, and normal/hi-detail ellipsoid/span counts against `224 / 48`; exits non-zero if loading, rendering, or either budget fails.
- Writes four PNGs to `<output-dir>`: `turntable-idle.png`, `turntable-walk.png`, `poses-sheet.png`, and `silhouette-compare.png`.
- Before packaging a rig pack, inspect **all four PNGs**, especially `silhouette-compare.png`, and iterate on geometry/colors/motion until the silhouette and animation read clearly.

## 3. Reserved Built-in Pack IDs (Do Not Reuse)

Importing a pack with any of these IDs is rejected:
- `builtin-black-cat`
- `builtin-orange-cat`
- `builtin-tuxedo-cat`
- `builtin-calico-cat`
- `builtin-shiba-yellow`
- `builtin-shiba-black`
- `builtin-golden-hamster`
- `builtin-scarf-penguin`
- `builtin-snow-ghost`
- `builtin-mint-slime`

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

Note: Built-in sprite packs ship 10 rows at `128×128` (`1024×1280` sheet); [examples/orange-cat/](../examples/orange-cat/) mirrors that layout with the import-safe example ID `orange-cat-example`:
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

#!/usr/bin/env python3
"""Validate and optionally package a petxcursor PetPack v1 directory.

Uses Python 3.11+ standard library only (tomllib, zipfile, struct).
"""

from __future__ import annotations

import argparse
import math
import os
import re
import struct
import sys
import zipfile
import zlib
from pathlib import Path, PurePosixPath

if sys.version_info < (3, 11):
    sys.exit("error: Python 3.11+ is required (for stdlib tomllib)")

import tomllib  # noqa: E402

SCHEMA_VERSION = 1
MAX_SHEET_DIMENSION = 4096
MAX_PACK_PIXELS = 32_000_000
MAX_ENTRY_BYTES = 16 * 1024 * 1024
MAX_ARCHIVE_BYTES = 64 * 1024 * 1024

BUILTIN_IDS = {
    "builtin-black-cat",
    "builtin-orange-cat",
    "builtin-tuxedo-cat",
    "builtin-calico-cat",
    "builtin-shiba-yellow",
    "builtin-shiba-black",
}

VALID_ACTIONS = {
    "idle",
    "walk",
    "run",
    "sit",
    "loading",
    "stretch",
    "lie_down",
    "sleep",
    "wake",
    "paw_left",
    "paw_right",
    "paw_both",
    "drag",
    "roll",
    "purr",
    "fall",
    "meow",
}

VALID_RIG_PRESETS = {"cat", "shiba", "mameshiba", "hamster"}
VALID_RIG_VOICES = {"cat", "dog", "squeak"}
VALID_EAR_SHAPES = {"pointed", "shiba", "round", "long"}
VALID_TAIL_SHAPES = {"cat", "shiba", "pom", "none"}
VALID_COAT_PATTERNS = {"solid", "tabby", "tuxedo", "calico", "urajiro", "shiba_black"}

RIG_NUMERIC_BOUNDS = {
    "head_scale": (0.55, 1.25),
    "body_chub": (0.75, 1.40),
    "leg_plump": (0.0, 2.5),
    "ear_height": (5.0, 34.0),
    "tail_len": (0.0, 64.0),
    "tail_r0": (1.0, 10.0),
    "tail_r1": (0.5, 10.0),
    "eye_r": (2.5, 8.5),
    "eye_w": (0.8, 3.5),
}
RIG_COLOR_FIELDS = (
    "fur",
    "rim",
    "eye",
    "lid",
    "pupil",
    "nose",
    "inner_ear",
    "stripe",
    "secondary",
    "tertiary",
    "mouth",
    "cheek_blush",
)
RIG_BOOL_FIELDS = ("has_muzzle", "maro_dots")
RIG_KNOWN_FIELDS = {
    "preset",
    "voice",
    "skull_radii",
    "ear_shape",
    "tail_shape",
    "pattern",
    *RIG_NUMERIC_BOUNDS,
    *RIG_COLOR_FIELDS,
    *RIG_BOOL_FIELDS,
}
RIG_DEFAULT_PATTERNS = {
    "cat": "solid",
    "shiba": "urajiro",
    "mameshiba": "shiba_black",
    "hamster": "urajiro",
}
RIG_DEFAULT_VOICES = {
    "cat": "cat",
    "shiba": "dog",
    "mameshiba": "dog",
    "hamster": "squeak",
}

DIRECTION_ROWS = {
    "1_flip": 1,
    "2_lr": 2,
    "4_dir": 4,
    "8_dir": 8,
}

PACK_ID_RE = re.compile(r"^[a-z0-9_-]{1,64}$")
HEX_COLOR_RE = re.compile(r"^#(?:[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$")
IGNORED_FILES = {".DS_Store", "Thumbs.db", "desktop.ini"}
IGNORED_DIRS = {"__MACOSX"}


def is_finite(value: object) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def validate_rig_spec(
    rig: object, errors: list[str], warnings: list[str]
) -> dict[str, str] | None:
    if not isinstance(rig, dict):
        errors.append("[rig] must be a table")
        return None

    for key in sorted(set(rig) - RIG_KNOWN_FIELDS):
        warnings.append(f"[rig.{key}] unknown key in [rig]; check for a typo")

    preset = rig.get("preset", "cat")
    if not isinstance(preset, str) or preset not in VALID_RIG_PRESETS:
        errors.append(
            f"[rig.preset] invalid value {preset!r} (expected one of {sorted(VALID_RIG_PRESETS)})"
        )
        preset_key = "cat"
    else:
        preset_key = preset

    voice = rig.get("voice")
    if voice is None:
        voice_value = RIG_DEFAULT_VOICES[preset_key]
    elif not isinstance(voice, str) or voice not in VALID_RIG_VOICES:
        errors.append(
            f"[rig.voice] invalid value {voice!r} (expected one of {sorted(VALID_RIG_VOICES)})"
        )
        voice_value = RIG_DEFAULT_VOICES[preset_key]
    else:
        voice_value = voice

    for field, allowed in (
        ("ear_shape", VALID_EAR_SHAPES),
        ("tail_shape", VALID_TAIL_SHAPES),
        ("pattern", VALID_COAT_PATTERNS),
    ):
        if field in rig:
            value = rig[field]
            if not isinstance(value, str) or value not in allowed:
                errors.append(
                    f"[rig.{field}] invalid value {value!r} (expected one of {sorted(allowed)})"
                )

    pattern = rig.get("pattern")
    pattern_value = (
        RIG_DEFAULT_PATTERNS[preset_key]
        if pattern is None
        else str(pattern)
    )

    if "skull_radii" in rig:
        radii = rig["skull_radii"]
        if not isinstance(radii, list) or len(radii) != 3:
            errors.append("[rig.skull_radii] must be a list of 3 finite numbers")
        else:
            for idx, value in enumerate(radii):
                if not is_finite(value) or not (14.0 <= float(value) <= 36.0):
                    errors.append(
                        f"[rig.skull_radii[{idx}]] must be finite and within [14.0, 36.0]"
                    )

    for field, (lo, hi) in RIG_NUMERIC_BOUNDS.items():
        if field not in rig:
            continue
        value = rig[field]
        if not is_finite(value) or not (lo <= float(value) <= hi):
            errors.append(f"[rig.{field}] must be finite and within [{lo}, {hi}]")

    for field in RIG_BOOL_FIELDS:
        if field in rig and not isinstance(rig[field], bool):
            errors.append(f"[rig.{field}] must be a boolean")

    for field in RIG_COLOR_FIELDS:
        if field not in rig:
            continue
        value = rig[field]
        if not isinstance(value, str) or HEX_COLOR_RE.fullmatch(value) is None:
            errors.append(f"[rig.{field}] must be a #RRGGBB or #RRGGBBAA hex color")

    return {
        "preset": preset_key,
        "pattern": pattern_value,
        "voice": voice_value,
    }


def validate_rel_path(raw: object, field: str, errors: list[str]) -> str | None:
    if not isinstance(raw, str) or not raw.strip():
        errors.append(f"[{field}] asset path must be a non-empty string")
        return None
    if "\0" in raw:
        errors.append(f"[{field}] asset path contains NUL byte")
        return None
    if "\\" in raw:
        errors.append(f"[{field}] asset path '{raw}' must use '/' separators")
        return None
    if raw.startswith("/") or (len(raw) >= 2 and raw[1] == ":"):
        errors.append(f"[{field}] asset path '{raw}' must be relative")
        return None

    parts = PurePosixPath(raw).parts
    normal_count = 0
    for part in parts:
        if part == ".":
            continue
        if part in ("..", "/"):
            errors.append(f"[{field}] asset path '{raw}' escapes pack root")
            return None
        normal_count += 1
    if normal_count == 0:
        errors.append(f"[{field}] asset path '{raw}' does not reference a file")
        return None
    return raw


def read_image_dimensions(path: Path) -> tuple[int, int]:
    """Read (width, height) from PNG or WebP headers using stdlib only."""
    data = path.read_bytes()
    if len(data) >= 24 and data[:8] == b"\x89PNG\r\n\x1a\n" and data[12:16] == b"IHDR":
        width, height = struct.unpack(">II", data[16:24])
        return width, height

    if len(data) >= 30 and data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        chunk_type = data[12:16]
        if chunk_type == b"VP8X" and len(data) >= 30:
            width = 1 + int.from_bytes(data[24:27], "little")
            height = 1 + int.from_bytes(data[27:30], "little")
            return width, height
        if chunk_type == b"VP8L" and len(data) >= 25 and data[20] == 0x2F:
            bits = int.from_bytes(data[21:25], "little")
            width = (bits & 0x3FFF) + 1
            height = ((bits >> 14) & 0x3FFF) + 1
            return width, height
        if chunk_type == b"VP8 " and len(data) >= 30 and data[23:26] == b"\x9d\x01\x2a":
            width = struct.unpack("<H", data[26:28])[0] & 0x3FFF
            height = struct.unpack("<H", data[28:30])[0] & 0x3FFF
            return width, height

    raise ValueError("unsupported or corrupt image header (expected PNG or WebP)")


def resolve_safe_file(root: Path, rel: str, field: str, errors: list[str]) -> Path | None:
    target = root.joinpath(*PurePosixPath(rel).parts)
    if target.is_symlink():
        errors.append(f"[{field}] '{rel}' must not be a symbolic link")
        return None
    if not target.exists():
        errors.append(f"[{field}] missing file '{rel}'")
        return None
    try:
        resolved = target.resolve(strict=True)
        resolved.relative_to(root)
    except ValueError:
        errors.append(f"[{field}] '{rel}' escapes pack root")
        return None
    if not resolved.is_file():
        errors.append(f"[{field}] '{rel}' is not a regular file")
        return None
    size = resolved.stat().st_size
    if size > MAX_ENTRY_BYTES:
        errors.append(
            f"[{field}] '{rel}' is {size} bytes, exceeding {MAX_ENTRY_BYTES} byte limit"
        )
        return None
    return resolved


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa = abs(p - a)
    pb = abs(p - b)
    pc = abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    if pb <= pc:
        return b
    return c


def decode_png_alpha(path: Path) -> tuple[int, int, bytes] | None:
    """Decode a non-interlaced 8-bit PNG into (width, height, alpha_plane) using stdlib only.

    Returns None for WebP, interlaced PNGs, or unsupported bit depths so callers can skip
    pixel-level quality heuristics cleanly.
    """
    data = path.read_bytes()
    if len(data) < 33 or data[:8] != b"\x89PNG\r\n\x1a\n":
        return None

    pos = 8
    width = height = bit_depth = color_type = interlace = 0
    idat_chunks: list[bytes] = []
    trns: bytes | None = None
    while pos + 8 <= len(data):
        length = struct.unpack(">I", data[pos : pos + 4])[0]
        ctype = data[pos + 4 : pos + 8]
        chunk_start = pos + 8
        chunk_end = chunk_start + length
        if chunk_end + 4 > len(data):
            return None
        chunk = data[chunk_start:chunk_end]
        pos = chunk_end + 4
        if ctype == b"IHDR" and length == 13:
            width, height, bit_depth, color_type, compression, flt_method, interlace = struct.unpack(
                ">IIBBBBB", chunk
            )
            if compression != 0 or flt_method != 0 or interlace != 0 or bit_depth != 8:
                return None
            if color_type not in (0, 2, 3, 4, 6):
                return None
        elif ctype == b"tRNS":
            trns = chunk
        elif ctype == b"IDAT":
            idat_chunks.append(chunk)
        elif ctype == b"IEND":
            break

    if width <= 0 or height <= 0 or not idat_chunks:
        return None

    bpp_map = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
    bpp = bpp_map[color_type]
    stride = width * bpp
    try:
        raw = zlib.decompress(b"".join(idat_chunks))
    except zlib.error:
        return None
    if len(raw) < height * (stride + 1):
        return None

    alpha = bytearray(width * height)
    prev = bytearray(stride)
    cur = bytearray(stride)
    offset = 0
    for y in range(height):
        flt = raw[offset]
        offset += 1
        src = raw[offset : offset + stride]
        offset += stride
        if flt == 0:
            cur[:] = src
        elif flt == 1:
            for i in range(stride):
                left = cur[i - bpp] if i >= bpp else 0
                cur[i] = (src[i] + left) & 0xFF
        elif flt == 2:
            for i in range(stride):
                cur[i] = (src[i] + prev[i]) & 0xFF
        elif flt == 3:
            for i in range(stride):
                left = cur[i - bpp] if i >= bpp else 0
                cur[i] = (src[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif flt == 4:
            for i in range(stride):
                left = cur[i - bpp] if i >= bpp else 0
                up = prev[i]
                up_left = prev[i - bpp] if i >= bpp else 0
                cur[i] = (src[i] + _paeth(left, up, up_left)) & 0xFF
        else:
            return None

        row_base = y * width
        if color_type == 6:
            alpha[row_base : row_base + width] = cur[3::4]
        elif color_type == 4:
            alpha[row_base : row_base + width] = cur[1::2]
        elif color_type == 3 and trns is not None:
            tlen = len(trns)
            for x in range(width):
                idx = cur[x]
                alpha[row_base + x] = trns[idx] if idx < tlen else 255
        else:
            alpha[row_base : row_base + width] = b"\xff" * width

        prev, cur = cur, prev

    return width, height, bytes(alpha)


def _cell_alpha(
    sheet_alpha: bytes, sheet_w: int, col: int, row: int, fw: int, fh: int
) -> bytes:
    x0 = col * fw
    y0 = row * fh
    out = bytearray(fw * fh)
    for y in range(fh):
        s_start = (y0 + y) * sheet_w + x0
        d_start = y * fw
        out[d_start : d_start + fw] = sheet_alpha[s_start : s_start + fw]
    return bytes(out)


def _alpha_bbox(alpha: bytes, w: int, h: int, threshold: int = 32) -> tuple[int, int, int, int] | None:
    min_x, min_y = w, h
    max_x = max_y = -1
    for y in range(h):
        row_start = y * w
        for x in range(w):
            if alpha[row_start + x] > threshold:
                if x < min_x:
                    min_x = x
                if x > max_x:
                    max_x = x
                if y < min_y:
                    min_y = y
                if y > max_y:
                    max_y = y
    if max_x < 0:
        return None
    return min_x, min_y, max_x, max_y


def _normalized_silhouette(alpha: bytes, w: int, h: int, grid: int = 24) -> list[bool] | None:
    bbox = _alpha_bbox(alpha, w, h, threshold=128)
    if bbox is None:
        return None
    x0, y0, x1, y1 = bbox
    bw = x1 - x0 + 1
    bh = y1 - y0 + 1
    mask: list[bool] = []
    for gy in range(grid):
        sy = y0 + min(bh - 1, (gy * bh) // grid)
        row_base = sy * w
        for gx in range(grid):
            sx = x0 + min(bw - 1, (gx * bw) // grid)
            mask.append(alpha[row_base + sx] > 128)
    return mask


def _silhouette_iou(a: list[bool], b: list[bool]) -> float:
    inter = 0
    union = 0
    for ma, mb in zip(a, b):
        if ma and mb:
            inter += 1
            union += 1
        elif ma or mb:
            union += 1
    return inter / union if union else 0.0


def inspect_quality_warnings(
    root: Path,
    manifest: dict,
    sheet_paths: dict[str, Path],
    sheet_specs: dict[str, tuple[int, int, int]],
    icon_path: Path | None,
) -> list[str]:
    """Emit non-fatal visual/animation quality warnings using stdlib-only PNG inspection."""
    warnings: list[str] = []

    if icon_path is not None:
        decoded_icon = decode_png_alpha(icon_path)
        if decoded_icon is not None:
            iw, ih, ia = decoded_icon
            total = iw * ih
            opaque = sum(1 for v in ia if v > 32)
            bbox = _alpha_bbox(ia, iw, ih, threshold=32)
            if bbox is None:
                warnings.append("[quality:icon.png] icon is completely transparent")
            else:
                x0, y0, x1, y1 = bbox
                max_dim_frac = max((x1 - x0 + 1) / iw, (y1 - y0 + 1) / ih)
                opaque_frac = opaque / total
                if opaque_frac < 0.35 and max_dim_frac < 0.80:
                    warnings.append(
                        f"[quality:icon.png] icon looks under-filled "
                        f"(opaque={opaque_frac:.0%}, max bbox span={max_dim_frac:.0%}); "
                        "crop closer so the character fills ~55%-85% of the square"
                    )

    decoded_sheets: dict[str, tuple[int, int, bytes]] = {}
    for sname, spath in sheet_paths.items():
        decoded = decode_png_alpha(spath)
        if decoded is not None:
            decoded_sheets[sname] = decoded

    animations = manifest.get("animations", {})
    if not isinstance(animations, dict):
        return warnings

    first_frame_silhouettes: dict[str, list[bool]] = {}
    for aname, anim in animations.items():
        if not isinstance(anim, dict):
            continue
        sheet_ref = anim.get("sheet")
        row = anim.get("row")
        frames = anim.get("frames")
        if (
            sheet_ref not in decoded_sheets
            or sheet_ref not in sheet_specs
            or not isinstance(row, int)
            or isinstance(row, bool)
            or row < 0
            or not isinstance(frames, int)
            or isinstance(frames, bool)
            or frames < 1
        ):
            continue

        img_w, img_h, alpha = decoded_sheets[sheet_ref]
        fw, fh, dir_rows = sheet_specs[sheet_ref]
        if frames * fw > img_w or (row + dir_rows) * fh > img_h:
            continue

        for dir_offset in range(dir_rows):
            r_idx = row + dir_offset
            empty_cols: list[int] = []
            clipped_cols: list[int] = []
            uniq_hashes: set[bytes] = set()
            for col in range(frames):
                cell = _cell_alpha(alpha, img_w, col, r_idx, fw, fh)
                if not any(cell):
                    empty_cols.append(col)
                    continue
                uniq_hashes.add(cell)
                border_opaque = (
                    sum(1 for x in range(fw) if cell[x] > 128)
                    + sum(1 for x in range(fw) if cell[(fh - 1) * fw + x] > 128)
                    + sum(1 for y in range(fh) if cell[y * fw] > 128)
                    + sum(1 for y in range(fh) if cell[y * fw + (fw - 1)] > 128)
                )
                if border_opaque >= 8:
                    clipped_cols.append(col)
                if dir_offset == 0 and col == 0:
                    sil = _normalized_silhouette(cell, fw, fh)
                    if sil is not None:
                        first_frame_silhouettes[aname] = sil

            row_tag = f"{aname}" if dir_rows == 1 else f"{aname}[dir={dir_offset}]"
            if empty_cols:
                warnings.append(
                    f"[quality:animations.{row_tag}] empty transparent frame(s): {empty_cols}"
                )
            if clipped_cols:
                warnings.append(
                    f"[quality:animations.{row_tag}] opaque pixels clipped against cell border in frame(s): {clipped_cols}"
                )
            if frames >= 4 and len(uniq_hashes) * 2 <= frames:
                warnings.append(
                    f"[quality:animations.{row_tag}] low frame variety "
                    f"({len(uniq_hashes)}/{frames} unique alpha silhouettes)"
                )

    for a1, a2 in (
        ("idle", "walk"),
        ("idle", "run"),
        ("idle", "stretch"),
        ("sit", "sleep"),
        ("sit", "purr"),
    ):
        if a1 in first_frame_silhouettes and a2 in first_frame_silhouettes:
            iou = _silhouette_iou(first_frame_silhouettes[a1], first_frame_silhouettes[a2])
            if iou >= 0.95:
                warnings.append(
                    f"[quality:animations.{a1}/{a2}] frame 0 silhouettes are nearly identical "
                    f"(IoU={iou:.2f}); avoid reusing the same static cutout across distinct poses"
                )

    return warnings


def validate_pack_dir(pack_dir: Path, allow_builtin_id: bool) -> tuple[list[str], list[str], dict]:
    errors: list[str] = []
    warnings: list[str] = []
    summary: dict = {}

    if not pack_dir.exists() or not pack_dir.is_dir():
        return [f"[dir] '{pack_dir}' does not exist or is not a directory"], warnings, summary

    root = pack_dir.resolve()
    manifest_path = resolve_safe_file(root, "pack.toml", "pack.toml", errors)
    if manifest_path is None:
        return errors, warnings, summary

    try:
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    except Exception as exc:
        return [f"[pack.toml] failed to parse TOML: {exc}"], warnings, summary

    if manifest.get("schema_version") != SCHEMA_VERSION:
        errors.append(
            f"[schema_version] expected {SCHEMA_VERSION}, got {manifest.get('schema_version')!r}"
        )

    meta = manifest.get("meta")
    if not isinstance(meta, dict):
        errors.append("[meta] table is required")
        meta = {}

    pack_id = meta.get("id", "")
    if not isinstance(pack_id, str) or not PACK_ID_RE.match(pack_id):
        errors.append(
            f"[meta.id] invalid id {pack_id!r}: must be 1..=64 chars matching [a-z0-9-_]"
        )
    elif pack_id in BUILTIN_IDS and not allow_builtin_id:
        errors.append(
            f"[meta.id] '{pack_id}' conflicts with a built-in pack ID; choose a custom meta.id"
        )

    name = meta.get("name", "")
    if not isinstance(name, str) or not name.strip():
        errors.append("[meta.name] must be a non-empty string")

    # Display
    display = manifest.get("display", {})
    if not isinstance(display, dict):
        errors.append("[display] must be a table")
        display = {}
    scale = display.get("scale", 1.0)
    if not is_finite(scale) or not (0.1 < float(scale) <= 8.0):
        errors.append("[display.scale] must be within (0.1, 8.0]")
    flt = display.get("filter", "bilinear")
    if flt not in ("bilinear", "nearest"):
        errors.append(f"[display.filter] invalid value {flt!r} (expected 'bilinear' or 'nearest')")
    anchor = display.get("anchor", [0.5, 0.78])
    if (
        not isinstance(anchor, list)
        or len(anchor) != 2
        or not all(is_finite(v) and 0.0 <= float(v) <= 1.0 for v in anchor)
    ):
        errors.append("[display.anchor] must be [x, y] with both values in [0.0, 1.0]")
    shadow = display.get("shadow", {})
    if isinstance(shadow, dict):
        rx = shadow.get("radius_x", 26.0)
        ry = shadow.get("radius_y", 8.0)
        oy = shadow.get("offset_y", 4.0)
        alpha = shadow.get("alpha", 0.16)
        if (
            not is_finite(rx)
            or float(rx) < 0.0
            or not is_finite(ry)
            or float(ry) < 0.0
            or not is_finite(oy)
            or not is_finite(alpha)
            or not (0.0 <= float(alpha) <= 1.0)
        ):
            errors.append("[display.shadow] invalid shadow parameters")

    # Follow
    follow = manifest.get("follow", {})
    if isinstance(follow, dict):
        paw_reach = follow.get("paw_reach", 24.0)
        walk_t = follow.get("walk_speed_threshold", 24.0)
        run_t = follow.get("run_speed_threshold", 220.0)
        sit_s = follow.get("sit_after_secs", 6.0)
        sleep_s = follow.get("sleep_after_secs", 40.0)
        if not is_finite(paw_reach) or float(paw_reach) < 0.0:
            errors.append("[follow.paw_reach] must be >= 0")
        if (
            not is_finite(walk_t)
            or float(walk_t) < 0.0
            or not is_finite(run_t)
            or float(run_t) < float(walk_t)
        ):
            errors.append("[follow.speed_threshold] run_speed_threshold must be >= walk_speed_threshold >= 0")
        if (
            not is_finite(sit_s)
            or float(sit_s) <= 0.0
            or not is_finite(sleep_s)
            or float(sleep_s) < float(sit_s)
        ):
            errors.append("[follow.idle_timers] sleep_after_secs must be >= sit_after_secs > 0")

    # Cursor
    cursor = manifest.get("cursor", {})
    if isinstance(cursor, dict):
        dot_radius = cursor.get("dot_radius", 5.0)
        dot_rim = cursor.get("dot_rim", 2.5)
        if not is_finite(dot_radius) or float(dot_radius) <= 0.0:
            errors.append("[cursor.dot_radius] must be > 0")
        if not is_finite(dot_rim) or float(dot_rim) < 0.0:
            errors.append("[cursor.dot_rim] must be >= 0")

    # 3D procedural rig
    rig_declared = "rig" in manifest
    rig_summary = (
        validate_rig_spec(manifest["rig"], errors, warnings) if rig_declared else None
    )

    # Sheets
    sheets = manifest.get("sheets", {})
    sheet_dims: dict[str, tuple[int, int]] = {}
    sheet_specs: dict[str, tuple[int, int, int]] = {}
    sheet_paths: dict[str, Path] = {}
    total_pixels = 0
    if not isinstance(sheets, dict):
        errors.append("[sheets] must be a table")
        sheets = {}
    elif not sheets and not rig_declared:
        errors.append("[sheets] at least one sprite sheet must be declared")

    for sname, spec in sheets.items():
        if not isinstance(spec, dict):
            errors.append(f"[sheets.{sname}] must be a table")
            continue
        rel = validate_rel_path(spec.get("file"), f"sheets.{sname}.file", errors)
        fw = spec.get("frame_width")
        fh = spec.get("frame_height")
        direction = spec.get("directions", "1_flip")
        if not isinstance(fw, int) or isinstance(fw, bool) or not (1 <= fw <= MAX_SHEET_DIMENSION):
            errors.append(f"[sheets.{sname}.frame_width] must be integer in 1..={MAX_SHEET_DIMENSION}")
            fw = 0
        if not isinstance(fh, int) or isinstance(fh, bool) or not (1 <= fh <= MAX_SHEET_DIMENSION):
            errors.append(f"[sheets.{sname}.frame_height] must be integer in 1..={MAX_SHEET_DIMENSION}")
            fh = 0
        if direction not in DIRECTION_ROWS:
            errors.append(
                f"[sheets.{sname}.directions] invalid {direction!r} (expected one of {sorted(DIRECTION_ROWS)})"
            )
            dir_rows = 1
        else:
            dir_rows = DIRECTION_ROWS[direction]

        if rel is not None:
            resolved = resolve_safe_file(root, rel, f"sheets.{sname}.file", errors)
            if resolved is not None:
                try:
                    w, h = read_image_dimensions(resolved)
                except ValueError as exc:
                    errors.append(f"[sheets.{sname}.file] {exc}")
                else:
                    if not (1 <= w <= MAX_SHEET_DIMENSION and 1 <= h <= MAX_SHEET_DIMENSION):
                        errors.append(
                            f"[sheets.{sname}] image size {w}x{h} exceeds {MAX_SHEET_DIMENSION}x{MAX_SHEET_DIMENSION}"
                        )
                    sheet_dims[sname] = (w, h)
                    sheet_paths[sname] = resolved
                    total_pixels += w * h
        if fw and fh:
            sheet_specs[sname] = (fw, fh, dir_rows)

    if total_pixels > MAX_PACK_PIXELS:
        errors.append(f"[sheets] total pack pixels {total_pixels} exceeds {MAX_PACK_PIXELS}")

    # Sounds
    sounds = manifest.get("sounds", {})
    if not isinstance(sounds, dict):
        errors.append("[sounds] must be a table")
        sounds = {}
    for k, rel_raw in sounds.items():
        rel = validate_rel_path(rel_raw, f"sounds.{k}", errors)
        if rel is not None:
            resolve_safe_file(root, rel, f"sounds.{k}", errors)

    # Optional icon.png check
    icon_resolved: Path | None = None
    icon_candidate = root / "icon.png"
    if icon_candidate.exists() or icon_candidate.is_symlink():
        icon_resolved = resolve_safe_file(root, "icon.png", "icon.png", errors)
        if icon_resolved is not None:
            try:
                read_image_dimensions(icon_resolved)
            except ValueError as exc:
                errors.append(f"[icon.png] {exc}")
                icon_resolved = None

    # Animations
    animations = manifest.get("animations")
    if animations is None:
        animations = {}
        if not rig_declared:
            errors.append("[animations] table is required")
    elif not isinstance(animations, dict):
        errors.append("[animations] must be a table")
        animations = {}

    if not rig_declared:
        for required in ("idle", "walk"):
            if required not in animations:
                errors.append(f"[animations.{required}] required animation '{required}' is missing")

    for aname, anim in animations.items():
        if aname not in VALID_ACTIONS:
            errors.append(f"[animations.{aname}] unknown action '{aname}'")
        if not isinstance(anim, dict):
            errors.append(f"[animations.{aname}] must be a table")
            continue

        sheet_ref = anim.get("sheet")
        if sheet_ref not in sheets:
            errors.append(f"[animations.{aname}.sheet] references undeclared sheet {sheet_ref!r}")

        row = anim.get("row")
        frames = anim.get("frames")
        fps = anim.get("fps")
        next_action = anim.get("next")
        sound_ref = anim.get("sound")

        if not isinstance(row, int) or isinstance(row, bool) or row < 0:
            errors.append(f"[animations.{aname}.row] must be an integer >= 0")
            row = None
        if not isinstance(frames, int) or isinstance(frames, bool) or frames < 1:
            errors.append(f"[animations.{aname}.frames] must be an integer >= 1")
            frames = None
        if not is_finite(fps) or not (0.0 < float(fps) <= 120.0):
            errors.append(f"[animations.{aname}.fps] must be within (0, 120]")
        if next_action is not None and next_action not in VALID_ACTIONS:
            errors.append(f"[animations.{aname}.next] unknown next action {next_action!r}")
        if sound_ref is not None and sound_ref not in sounds:
            errors.append(f"[animations.{aname}.sound] references undeclared sound {sound_ref!r}")

        if (
            sheet_ref in sheet_dims
            and sheet_ref in sheet_specs
            and row is not None
            and frames is not None
        ):
            img_w, img_h = sheet_dims[sheet_ref]
            fw, fh, dir_rows = sheet_specs[sheet_ref]
            req_w = frames * fw
            req_h = (row + dir_rows) * fh
            if req_w > img_w:
                errors.append(
                    f"[animations.{aname}.frames] needs width {req_w}px ({frames} * {fw}px) > sheet width {img_w}px"
                )
            if req_h > img_h:
                errors.append(
                    f"[animations.{aname}.row] needs height {req_h}px (rows {row}..{row + dir_rows}) > sheet height {img_h}px"
                )

    # Check total uncompressed directory size and forbid symlinks anywhere inside pack.
    total_bytes = 0
    for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
        dirnames[:] = [d for d in dirnames if d not in IGNORED_DIRS]
        for d in dirnames:
            dp = Path(dirpath) / d
            if dp.is_symlink():
                errors.append(f"[security] forbidden symlink directory: {dp.relative_to(root)}")
        for fname in filenames:
            if fname in IGNORED_FILES:
                continue
            fp = Path(dirpath) / fname
            if fp.is_symlink():
                errors.append(f"[security] forbidden symlink file: {fp.relative_to(root)}")
                continue
            sz = fp.stat().st_size
            if sz > MAX_ENTRY_BYTES:
                errors.append(
                    f"[size] '{fp.relative_to(root).as_posix()}' exceeds single-file limit ({MAX_ENTRY_BYTES} bytes)"
                )
            total_bytes += sz

    if total_bytes > MAX_ARCHIVE_BYTES:
        errors.append(
            f"[size] total pack size {total_bytes} bytes exceeds archive limit ({MAX_ARCHIVE_BYTES} bytes)"
        )

    if not errors:
        warnings.extend(
            inspect_quality_warnings(root, manifest, sheet_paths, sheet_specs, icon_resolved)
        )

    summary = {
        "id": pack_id,
        "name": name,
        "name_zh": meta.get("name_zh"),
        "rig": rig_summary,
        "sheets": len(sheets),
        "animations": sorted(animations.keys()),
        "sounds": sorted(sounds.keys()),
        "total_pixels": total_pixels,
        "total_bytes": total_bytes,
    }
    return errors, warnings, summary


def package_pack(pack_dir: Path, output_path: Path) -> int:
    root = pack_dir.resolve()
    output_path.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(output_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
        for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
            dirnames[:] = sorted(d for d in dirnames if d not in IGNORED_DIRS)
            for fname in sorted(filenames):
                if fname in IGNORED_FILES:
                    continue
                fp = Path(dirpath) / fname
                arcname = fp.relative_to(root).as_posix()
                zf.write(fp, arcname=arcname)
    return output_path.stat().st_size


def main() -> int:
    parser = argparse.ArgumentParser(
        description="Validate and optionally package a petxcursor PetPack v1 directory."
    )
    parser.add_argument("pack_dir", type=Path, help="Path to the unpacked PetPack directory")
    parser.add_argument(
        "--package",
        type=Path,
        default=None,
        help="Output .petpack or .zip path to create if validation passes",
    )
    parser.add_argument(
        "--allow-builtin-id",
        action="store_true",
        help="Skip the built-in pack ID collision check (for inspecting exported templates)",
    )
    parser.add_argument(
        "--strict",
        action="store_true",
        help="Fail with exit code 1 if any validation or quality warnings are reported",
    )
    args = parser.parse_args()

    errors, warnings, summary = validate_pack_dir(
        args.pack_dir, allow_builtin_id=args.allow_builtin_id
    )
    if errors:
        print(f"INVALID PetPack ({len(errors)} issue(s)):", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(f"VALID PetPack: {summary['id']} ({summary['name']})")
    if summary.get("name_zh"):
        print(f"  name_zh:    {summary['name_zh']}")
    if summary.get("rig"):
        rig = summary["rig"]
        print(
            f"  rig:        {rig['preset']} "
            f"(pattern={rig['pattern']}, voice={rig['voice']})"
        )
    if summary["sheets"] or not summary.get("rig"):
        print(f"  sheets:     {summary['sheets']} ({summary['total_pixels']:,} px)")
        print(f"  animations: {', '.join(summary['animations'])}")
    print(f"  sounds:     {', '.join(summary['sounds']) if summary['sounds'] else '(fallback synthesized cues)'}")
    print(f"  size:       {summary['total_bytes']:,} bytes")

    if warnings:
        print(f"WARNINGS ({len(warnings)} issue(s)):", file=sys.stderr)
        for warn in warnings:
            print(f"  - {warn}", file=sys.stderr)
        if args.strict:
            return 1

    if args.package is not None:
        zip_size = package_pack(args.pack_dir, args.package)
        print(f"  packaged:   {args.package} ({zip_size:,} bytes)")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())

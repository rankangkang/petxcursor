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

DIRECTION_ROWS = {
    "1_flip": 1,
    "2_lr": 2,
    "4_dir": 4,
    "8_dir": 8,
}

PACK_ID_RE = re.compile(r"^[a-z0-9_-]{1,64}$")
IGNORED_FILES = {".DS_Store", "Thumbs.db", "desktop.ini"}
IGNORED_DIRS = {"__MACOSX"}


def is_finite(value: object) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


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


def validate_pack_dir(pack_dir: Path, allow_builtin_id: bool) -> tuple[list[str], dict]:
    errors: list[str] = []
    summary: dict = {}

    if not pack_dir.exists() or not pack_dir.is_dir():
        return [f"[dir] '{pack_dir}' does not exist or is not a directory"], summary

    root = pack_dir.resolve()
    manifest_path = resolve_safe_file(root, "pack.toml", "pack.toml", errors)
    if manifest_path is None:
        return errors, summary

    try:
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    except Exception as exc:
        return [f"[pack.toml] failed to parse TOML: {exc}"], summary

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

    # Sheets
    sheets = manifest.get("sheets")
    sheet_dims: dict[str, tuple[int, int]] = {}
    sheet_specs: dict[str, tuple[int, int, int]] = {}
    total_pixels = 0
    if not isinstance(sheets, dict) or not sheets:
        errors.append("[sheets] at least one sprite sheet must be declared")
        sheets = {}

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
    icon_candidate = root / "icon.png"
    if icon_candidate.exists() or icon_candidate.is_symlink():
        icon_resolved = resolve_safe_file(root, "icon.png", "icon.png", errors)
        if icon_resolved is not None:
            try:
                read_image_dimensions(icon_resolved)
            except ValueError as exc:
                errors.append(f"[icon.png] {exc}")

    # Animations
    animations = manifest.get("animations")
    if not isinstance(animations, dict):
        errors.append("[animations] table is required")
        animations = {}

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

    summary = {
        "id": pack_id,
        "name": name,
        "name_zh": meta.get("name_zh"),
        "sheets": len(sheets),
        "animations": sorted(animations.keys()),
        "sounds": sorted(sounds.keys()),
        "total_pixels": total_pixels,
        "total_bytes": total_bytes,
    }
    return errors, summary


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
    args = parser.parse_args()

    errors, summary = validate_pack_dir(args.pack_dir, allow_builtin_id=args.allow_builtin_id)
    if errors:
        print(f"INVALID PetPack ({len(errors)} issue(s)):", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(f"VALID PetPack: {summary['id']} ({summary['name']})")
    if summary.get("name_zh"):
        print(f"  name_zh:    {summary['name_zh']}")
    print(f"  sheets:     {summary['sheets']} ({summary['total_pixels']:,} px)")
    print(f"  animations: {', '.join(summary['animations'])}")
    print(f"  sounds:     {', '.join(summary['sounds']) if summary['sounds'] else '(fallback synthesized cues)'}")
    print(f"  size:       {summary['total_bytes']:,} bytes")

    if args.package is not None:
        zip_size = package_pack(args.pack_dir, args.package)
        print(f"  packaged:   {args.package} ({zip_size:,} bytes)")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())

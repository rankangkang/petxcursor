#!/usr/bin/env python3
"""Validate and optionally package a petxcursor PetPack v1/v2 directory.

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

SCHEMA_VERSIONS = {1, 2}
MAX_SHEET_DIMENSION = 4096
MAX_PACK_PIXELS = 32_000_000
MAX_ENTRY_BYTES = 16 * 1024 * 1024
MAX_ARCHIVE_BYTES = 64 * 1024 * 1024
MAX_ELLIPSOIDS = 224
MAX_SPANS = 48
MAX_PARTS = 16
MAX_EXPANDED_PARTS = 24
MAX_EXPANDED_PART_ELLIPSOIDS = 64
MAX_MARKINGS = 16
MAX_EXPANDED_MARKINGS = 24
PART_MOTION_PHASE_LIMIT = 6.2832
TAIL_SEGMENTS = 12

BUILTIN_IDS = {
    "builtin-black-cat",
    "builtin-orange-cat",
    "builtin-tuxedo-cat",
    "builtin-calico-cat",
    "builtin-shiba-yellow",
    "builtin-shiba-black",
    "builtin-golden-hamster",
    "builtin-scarf-penguin",
    "builtin-snow-ghost",
    "builtin-mint-slime",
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
VALID_RIG_ARCHETYPES = {"quadruped", "critter", "floater"}
VALID_WALK_STANCES = {"scurry", "biped", "float", "bounce"}
VALID_TORSO_SHAPES = {"default", "egg"}
VALID_EAR_SHAPES = {"pointed", "shiba", "round", "long", "none"}
VALID_TAIL_SHAPES = {"cat", "shiba", "pom", "none"}
VALID_COAT_PATTERNS = {"solid", "tabby", "tuxedo", "calico", "urajiro", "shiba_black"}
VALID_NOSE_STYLES = {"default", "none", "button", "beak"}
VALID_EYE_STYLES = {"default", "cartoon"}
VALID_RIG_BONES = {
    "head",
    "chest",
    "pelvis",
    "tail",
    "leg_fl",
    "leg_fr",
    "leg_bl",
    "leg_br",
}
VALID_PART_MODES = {"fused", "solid"}
VALID_PART_SHAPES = {"ellipsoid", "capsule_chain"}
VALID_MARKING_TARGETS = {"head", "body", "tail", "legs"}
VALID_MARKING_SHAPES = {"ellipsoid", "band"}
VALID_MARKING_AXES = {"x", "y", "z"}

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
RIG_BOOL_FIELDS = ("has_muzzle", "maro_dots", "hide_front_limbs")
RIG_V2_NUMERIC_BOUNDS = {
    "cheek_puff": (0.0, 1.5),
    "torso_pear": (0.0, 1.5),
    "leg_scale": (0.35, 1.4),
}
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
    "archetype",
    "walk_stance",
    "torso_shape",
    *RIG_V2_NUMERIC_BOUNDS,
    "face",
    "parts",
    "markings",
}
FACE_KNOWN_FIELDS = {
    "eye_az",
    "eye_el",
    "eye_style",
    "eye_aspect",
    "nose_style",
    "nose_scale",
    "mouth_el",
    "whiskers",
}
PART_KNOWN_FIELDS = {
    "bone",
    "mode",
    "shape",
    "pos",
    "radii",
    "end",
    "end_scale",
    "segments",
    "melt",
    "color",
    "rim",
    "motion",
    "mirror_x",
}
PART_MOTION_KNOWN_FIELDS = {
    "freq",
    "phase_offset",
    "sway",
    "flap",
    "speed_gain",
    "anti_phase",
}
MARKING_KNOWN_FIELDS = {
    "target",
    "shape",
    "color",
    "pos",
    "radii",
    "axis",
    "min",
    "max",
    "softness",
    "mirror_x",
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
RIG_DEFAULT_EAR_SHAPES = {
    "cat": "pointed",
    "shiba": "shiba",
    "mameshiba": "shiba",
    "hamster": "round",
}
RIG_DEFAULT_TAIL_SHAPES = {
    "cat": "cat",
    "shiba": "shiba",
    "mameshiba": "shiba",
    "hamster": "pom",
}
RIG_DEFAULT_MUZZLE = {
    "cat": False,
    "shiba": True,
    "mameshiba": True,
    "hamster": False,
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
    if not isinstance(value, (int, float)) or isinstance(value, bool):
        return False
    try:
        return math.isfinite(value)
    except OverflowError:
        return False


def _warn_unknown_keys(
    table: dict,
    known: set[str],
    prefix: str,
    label: str,
    warnings: list[str],
) -> None:
    for key in sorted(set(table) - known):
        warnings.append(f"[{prefix}.{key}] unknown key in {label}; check for a typo")


def _validate_number(
    value: object,
    field: str,
    lo: float,
    hi: float,
    errors: list[str],
    *,
    check_range: bool = True,
) -> bool:
    if not is_finite(value):
        errors.append(f"[{field}] must be a finite number")
        return False
    if check_range and not (lo <= float(value) <= hi):
        errors.append(f"[{field}] must be finite and within [{lo}, {hi}]")
        return False
    return True


def _validate_vec3(
    value: object,
    field: str,
    lo: float,
    hi: float,
    errors: list[str],
    *,
    check_range: bool = True,
) -> bool:
    if not isinstance(value, list) or len(value) != 3:
        errors.append(f"[{field}] must be a list of 3 finite numbers")
        return False
    valid = True
    for idx, item in enumerate(value):
        if not _validate_number(
            item,
            f"{field}[{idx}]",
            lo,
            hi,
            errors,
            check_range=check_range,
        ):
            valid = False
    return valid


def _validate_color(value: object, field: str, errors: list[str]) -> bool:
    if not isinstance(value, str) or HEX_COLOR_RE.fullmatch(value) is None:
        errors.append(f"[{field}] must be a #RRGGBB or #RRGGBBAA hex color")
        return False
    return True


def _require_v2(field: str, schema_version: object, errors: list[str]) -> None:
    if schema_version == 1:
        errors.append(
            f"[{field}] requires schema_version = 2; upgrade the pack to schema_version = 2"
        )


def estimate_rig_budget(rig: dict, preset: str) -> dict[str, object]:
    """Mirror RigProfile::from_rig_spec and rig3d::lod_assembly_counts."""
    archetype_value = rig.get("archetype")
    if not isinstance(archetype_value, str) or archetype_value not in VALID_RIG_ARCHETYPES:
        archetype_value = None
    stance_value = rig.get("walk_stance")
    if not isinstance(stance_value, str) or stance_value not in VALID_WALK_STANCES:
        stance_value = None
    ear_value = rig.get("ear_shape")
    if not isinstance(ear_value, str) or ear_value not in VALID_EAR_SHAPES:
        ear_value = None
    tail_value = rig.get("tail_shape")
    if not isinstance(tail_value, str) or tail_value not in VALID_TAIL_SHAPES:
        tail_value = None

    archetype = "quadruped"
    walk_stance = "scurry"
    ear_shape = RIG_DEFAULT_EAR_SHAPES[preset]
    tail_shape = RIG_DEFAULT_TAIL_SHAPES[preset]
    has_muzzle = RIG_DEFAULT_MUZZLE[preset]
    cheek_puff = 0.0
    hide_front_limbs = False

    if archetype_value == "critter":
        archetype = "critter"
        walk_stance = "scurry"
        cheek_puff = 0.9
        ear_shape = "round"
        tail_shape = "pom"
        has_muzzle = False
    elif archetype_value == "floater":
        archetype = "floater"
        walk_stance = stance_value or "float"
        ear_shape = ear_value or "none"
        tail_shape = tail_value or "none"
        has_muzzle = rig.get("has_muzzle") if isinstance(rig.get("has_muzzle"), bool) else False
        raw_cheek = rig.get("cheek_puff")
        cheek_puff = float(raw_cheek) if is_finite(raw_cheek) else 0.0

    # Explicit fields are applied once more after archetype defaults, matching from_rig_spec.
    if ear_value is not None:
        ear_shape = ear_value
    if tail_value is not None:
        tail_shape = tail_value
    if isinstance(rig.get("has_muzzle"), bool):
        has_muzzle = rig["has_muzzle"]
    if archetype_value is not None:
        archetype = archetype_value
    if stance_value is not None:
        walk_stance = stance_value
    if is_finite(rig.get("cheek_puff")):
        cheek_puff = float(rig["cheek_puff"])
    if isinstance(rig.get("hide_front_limbs"), bool):
        hide_front_limbs = rig["hide_front_limbs"]

    extra_ellipsoids = 0
    extra_spans = 0
    parts = rig.get("parts", [])
    if isinstance(parts, list):
        for part in parts:
            if not isinstance(part, dict):
                continue
            copies = 2 if part.get("mirror_x") is True else 1
            shape = part.get("shape", "ellipsoid")
            if shape == "capsule_chain":
                segments = part.get("segments", 4)
                if not isinstance(segments, int) or isinstance(segments, bool):
                    segments = 4
                segments = min(6, max(2, segments))
                extra_ellipsoids += copies * segments
            else:
                extra_ellipsoids += copies
            extra_spans += copies

    has_ears = ear_shape != "none"
    has_tail = tail_shape != "none"
    has_cheeks = cheek_puff > 0.01
    if archetype == "floater":
        leg_chains = 0
    elif hide_front_limbs:
        leg_chains = 2
    else:
        leg_chains = 4

    def lod_counts(hi_detail: bool) -> tuple[int, int]:
        spine_steps = 10 if hi_detail else 5
        neck_steps = 8 if hi_detail else 3
        leg_steps = 8 if hi_detail else 4
        ear_steps = 12 if hi_detail else 6
        tail_ellipsoids = (
            0
            if not has_tail
            else TAIL_SEGMENTS + 1 + (TAIL_SEGMENTS if hi_detail else 0)
        )
        muzzle_ellipsoids = (6 if hi_detail else 4) if has_muzzle else 0
        cheek_ellipsoids = 2 if has_cheeks else 0
        ellipsoids = (
            spine_steps
            + 1
            + neck_steps
            + leg_chains * (leg_steps + 2)
            + tail_ellipsoids
            + 1
            + muzzle_ellipsoids
            + cheek_ellipsoids
            + (2 * (ear_steps + 1) if has_ears else 0)
            + extra_ellipsoids
        )
        spans = (
            2
            + leg_chains
            + (4 if has_ears else 0)
            + (1 if has_tail else 0)
            + (1 if has_muzzle else 0)
            + (1 if has_cheeks else 0)
            + extra_spans
        )
        return ellipsoids, spans

    normal_ellipsoids, normal_spans = lod_counts(False)
    hi_detail_ellipsoids, hi_detail_spans = lod_counts(True)
    return {
        "archetype": archetype,
        "walk_stance": walk_stance,
        "normal_ellipsoids": normal_ellipsoids,
        "hi_detail_ellipsoids": hi_detail_ellipsoids,
        "normal_spans": normal_spans,
        "hi_detail_spans": hi_detail_spans,
    }


def _validate_rig_face(
    face: object,
    schema_version: object,
    errors: list[str],
    warnings: list[str],
) -> None:
    if not isinstance(face, dict):
        errors.append("[rig.face] must be a table")
        return
    _warn_unknown_keys(face, FACE_KNOWN_FIELDS, "rig.face", "[rig.face]", warnings)
    if "eye_style" in face:
        value = face["eye_style"]
        if not isinstance(value, str) or value not in VALID_EYE_STYLES:
            errors.append(
                f"[rig.face.eye_style] invalid value {value!r} "
                f"(expected one of {sorted(VALID_EYE_STYLES)})"
            )
    if "nose_style" in face:
        value = face["nose_style"]
        if not isinstance(value, str) or value not in VALID_NOSE_STYLES:
            errors.append(
                f"[rig.face.nose_style] invalid value {value!r} "
                f"(expected one of {sorted(VALID_NOSE_STYLES)})"
            )
    if "whiskers" in face and not isinstance(face["whiskers"], bool):
        errors.append("[rig.face.whiskers] must be a boolean")
    for field, (lo, hi) in {
        "eye_az": (0.15, 0.90),
        "eye_el": (-0.35, 0.55),
        "eye_aspect": (0.5, 2.0),
        "nose_scale": (0.4, 2.2),
        "mouth_el": (-0.55, 0.15),
    }.items():
        if field in face:
            _validate_number(
                face[field],
                f"rig.face.{field}",
                lo,
                hi,
                errors,
                check_range=schema_version == 2,
            )


def _validate_rig_parts(
    parts: object,
    schema_version: object,
    errors: list[str],
    warnings: list[str],
) -> None:
    if not isinstance(parts, list):
        errors.append("[rig.parts] must be an array of tables")
        return

    expanded_parts = 0
    expanded_ellipsoids = 0
    if schema_version == 2 and len(parts) > MAX_PARTS:
        errors.append(
            f"[rig.parts] supports at most {MAX_PARTS} entries (got {len(parts)})"
        )

    for idx, part in enumerate(parts):
        prefix = f"rig.parts[{idx}]"
        if not isinstance(part, dict):
            errors.append(f"[{prefix}] must be a table")
            continue
        _warn_unknown_keys(part, PART_KNOWN_FIELDS, prefix, "[[rig.parts]]", warnings)

        bone = part.get("bone")
        if not isinstance(bone, str) or bone not in VALID_RIG_BONES:
            errors.append(
                f"[{prefix}.bone] invalid value {bone!r} "
                f"(expected one of {sorted(VALID_RIG_BONES)})"
            )
        mode = part.get("mode", "fused")
        if not isinstance(mode, str) or mode not in VALID_PART_MODES:
            errors.append(
                f"[{prefix}.mode] invalid value {mode!r} "
                f"(expected one of {sorted(VALID_PART_MODES)})"
            )
            mode = "fused"
        shape = part.get("shape", "ellipsoid")
        if not isinstance(shape, str) or shape not in VALID_PART_SHAPES:
            errors.append(
                f"[{prefix}.shape] invalid value {shape!r} "
                f"(expected one of {sorted(VALID_PART_SHAPES)})"
            )
            shape = "ellipsoid"
        if "mirror_x" in part and not isinstance(part["mirror_x"], bool):
            errors.append(f"[{prefix}.mirror_x] must be a boolean")

        if "pos" not in part:
            errors.append(f"[{prefix}.pos] required list of 3 finite numbers")
        else:
            _validate_vec3(
                part["pos"],
                f"{prefix}.pos",
                -45.0,
                45.0,
                errors,
                check_range=schema_version == 2,
            )
        if "radii" not in part:
            errors.append(f"[{prefix}.radii] required list of 3 finite numbers")
        else:
            _validate_vec3(
                part["radii"],
                f"{prefix}.radii",
                0.5,
                28.0,
                errors,
                check_range=schema_version == 2,
            )
        if "end" in part:
            _validate_vec3(
                part["end"],
                f"{prefix}.end",
                -45.0,
                45.0,
                errors,
                check_range=schema_version == 2,
            )
        elif shape == "capsule_chain" and schema_version == 2:
            errors.append(f"[{prefix}.end] CapsuleChain parts require end coordinates")

        if "segments" in part:
            segments = part["segments"]
            if (
                not isinstance(segments, int)
                or isinstance(segments, bool)
                or not (2 <= segments <= 6)
            ):
                errors.append(f"[{prefix}.segments] must be an integer within [2, 6]")
        if "end_scale" in part:
            _validate_number(
                part["end_scale"],
                f"{prefix}.end_scale",
                0.15,
                2.0,
                errors,
                check_range=schema_version == 2,
            )
        if "melt" in part:
            _validate_number(
                part["melt"],
                f"{prefix}.melt",
                0.0,
                10.0,
                errors,
                check_range=schema_version == 2,
            )

        color = part.get("color")
        if mode == "solid" and color is None and schema_version == 2:
            errors.append(
                f"[{prefix}.color] Solid parts require a #RRGGBB or #RRGGBBAA color"
            )
        elif color is not None:
            _validate_color(color, f"{prefix}.color", errors)
        if part.get("rim") is not None:
            _validate_color(part["rim"], f"{prefix}.rim", errors)

        motion = part.get("motion")
        if motion is not None:
            _require_v2(f"{prefix}.motion", schema_version, errors)
            if not isinstance(motion, dict):
                errors.append(f"[{prefix}.motion] must be a table")
            else:
                motion_prefix = f"{prefix}.motion"
                _warn_unknown_keys(
                    motion,
                    PART_MOTION_KNOWN_FIELDS,
                    motion_prefix,
                    "[[rig.parts.motion]]",
                    warnings,
                )
                for field, (lo, hi) in {
                    "freq": (0.25, 6.0),
                    "phase_offset": (-PART_MOTION_PHASE_LIMIT, PART_MOTION_PHASE_LIMIT),
                    "speed_gain": (0.0, 3.0),
                }.items():
                    if field in motion:
                        _validate_number(
                            motion[field],
                            f"{motion_prefix}.{field}",
                            lo,
                            hi,
                            errors,
                            check_range=schema_version == 2,
                        )
                if "sway" in motion:
                    _validate_vec3(
                        motion["sway"],
                        f"{motion_prefix}.sway",
                        -8.0,
                        8.0,
                        errors,
                        check_range=schema_version == 2,
                    )
                if "flap" in motion:
                    _validate_vec3(
                        motion["flap"],
                        f"{motion_prefix}.flap",
                        -12.0,
                        12.0,
                        errors,
                        check_range=schema_version == 2,
                    )
                if "anti_phase" in motion and not isinstance(motion["anti_phase"], bool):
                    errors.append(f"[{motion_prefix}.anti_phase] must be a boolean")

        copies = 2 if part.get("mirror_x") is True else 1
        expanded_parts += copies
        if shape == "capsule_chain":
            segments = part.get("segments", 4)
            if not isinstance(segments, int) or isinstance(segments, bool):
                segments = 4
            expanded_ellipsoids += copies * max(0, segments)
        else:
            expanded_ellipsoids += copies

    if schema_version == 2:
        if expanded_parts > MAX_EXPANDED_PARTS:
            errors.append(
                f"[rig.parts] expanded part count {expanded_parts} "
                f"exceeds limit {MAX_EXPANDED_PARTS}"
            )
        if expanded_ellipsoids > MAX_EXPANDED_PART_ELLIPSOIDS:
            errors.append(
                f"[rig.parts] expanded extra ellipsoid count {expanded_ellipsoids} "
                f"exceeds limit {MAX_EXPANDED_PART_ELLIPSOIDS}"
            )


def _validate_rig_markings(
    markings: object,
    schema_version: object,
    errors: list[str],
    warnings: list[str],
) -> None:
    if not isinstance(markings, list):
        errors.append("[rig.markings] must be an array of tables")
        return

    if schema_version == 2 and len(markings) > MAX_MARKINGS:
        errors.append(
            f"[rig.markings] supports at most {MAX_MARKINGS} entries (got {len(markings)})"
        )
    expanded = sum(
        2 if isinstance(marking, dict) and marking.get("mirror_x") is True else 1
        for marking in markings
    )
    if schema_version == 2 and expanded > MAX_EXPANDED_MARKINGS:
        errors.append(
            f"[rig.markings] expanded marking count {expanded} "
            f"exceeds limit {MAX_EXPANDED_MARKINGS}"
        )

    for idx, marking in enumerate(markings):
        prefix = f"rig.markings[{idx}]"
        if not isinstance(marking, dict):
            errors.append(f"[{prefix}] must be a table")
            continue
        _warn_unknown_keys(marking, MARKING_KNOWN_FIELDS, prefix, "[[rig.markings]]", warnings)

        target = marking.get("target")
        if not isinstance(target, str) or target not in VALID_MARKING_TARGETS:
            errors.append(
                f"[{prefix}.target] invalid value {target!r} "
                f"(expected one of {sorted(VALID_MARKING_TARGETS)})"
            )
        shape = marking.get("shape", "ellipsoid")
        if not isinstance(shape, str) or shape not in VALID_MARKING_SHAPES:
            errors.append(
                f"[{prefix}.shape] invalid value {shape!r} "
                f"(expected one of {sorted(VALID_MARKING_SHAPES)})"
            )
            shape = "ellipsoid"
        if "color" not in marking:
            errors.append(f"[{prefix}.color] required #RRGGBB or #RRGGBBAA color")
        else:
            _validate_color(marking["color"], f"{prefix}.color", errors)
        if "axis" in marking:
            axis = marking["axis"]
            if not isinstance(axis, str) or axis not in VALID_MARKING_AXES:
                errors.append(
                    f"[{prefix}.axis] invalid value {axis!r} "
                    f"(expected one of {sorted(VALID_MARKING_AXES)})"
                )
        if "mirror_x" in marking and not isinstance(marking["mirror_x"], bool):
            errors.append(f"[{prefix}.mirror_x] must be a boolean")
        if "softness" in marking:
            _validate_number(
                marking["softness"],
                f"{prefix}.softness",
                0.02,
                0.6,
                errors,
                check_range=schema_version == 2,
            )

        if shape == "ellipsoid":
            pos = marking.get("pos", [0.0, 0.0, 0.0])
            radii = marking.get("radii", [0.0, 0.0, 0.0])
            if schema_version == 2 or "pos" in marking:
                _validate_vec3(
                    pos,
                    f"{prefix}.pos",
                    -2.5,
                    2.5,
                    errors,
                    check_range=schema_version == 2,
                )
            if schema_version == 2 or "radii" in marking:
                _validate_vec3(
                    radii,
                    f"{prefix}.radii",
                    0.05,
                    3.0,
                    errors,
                    check_range=schema_version == 2,
                )
        else:
            for field in ("pos", "radii"):
                if field in marking:
                    _validate_vec3(
                        marking[field],
                        f"{prefix}.{field}",
                        -2.5,
                        2.5,
                        errors,
                        check_range=False,
                    )
            if schema_version == 2:
                if "min" not in marking:
                    errors.append(f"[{prefix}.min] Band markings require min")
                if "max" not in marking:
                    errors.append(f"[{prefix}.max] Band markings require max")
            for field in ("min", "max"):
                if field in marking:
                    _validate_number(
                        marking[field],
                        f"{prefix}.{field}",
                        -2.0,
                        2.0,
                        errors,
                        check_range=schema_version == 2,
                    )
            if (
                schema_version == 2
                and "min" in marking
                and "max" in marking
                and is_finite(marking["min"])
                and is_finite(marking["max"])
                and float(marking["min"]) >= float(marking["max"])
            ):
                errors.append(f"[{prefix}.min] Band markings require min < max")


def validate_rig_spec(
    rig: object, schema_version: object, errors: list[str], warnings: list[str]
) -> dict[str, object] | None:
    if not isinstance(rig, dict):
        errors.append("[rig] must be a table")
        return None

    _warn_unknown_keys(rig, RIG_KNOWN_FIELDS, "rig", "[rig]", warnings)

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
        ("archetype", VALID_RIG_ARCHETYPES),
        ("walk_stance", VALID_WALK_STANCES),
        ("torso_shape", VALID_TORSO_SHAPES),
    ):
        if field in rig:
            value = rig[field]
            if not isinstance(value, str) or value not in allowed:
                errors.append(
                    f"[rig.{field}] invalid value {value!r} (expected one of {sorted(allowed)})"
                )

    if schema_version == 1:
        for field in (
            "archetype",
            "walk_stance",
            "cheek_puff",
            "torso_pear",
            "torso_shape",
            "leg_scale",
            "hide_front_limbs",
            "face",
        ):
            if field in rig:
                _require_v2(f"rig.{field}", schema_version, errors)
        if rig.get("ear_shape") == "none":
            _require_v2("rig.ear_shape", schema_version, errors)
        for field in ("parts", "markings"):
            value = rig.get(field)
            if isinstance(value, list) and value:
                _require_v2(f"rig.{field}", schema_version, errors)

    pattern = rig.get("pattern")
    pattern_value = (
        RIG_DEFAULT_PATTERNS[preset_key]
        if not isinstance(pattern, str) or pattern not in VALID_COAT_PATTERNS
        else pattern
    )

    if "skull_radii" in rig:
        radii = rig["skull_radii"]
        if not isinstance(radii, list) or len(radii) != 3:
            errors.append("[rig.skull_radii] must be a list of 3 finite numbers")
        else:
            for idx, value in enumerate(radii):
                _validate_number(
                    value,
                    f"rig.skull_radii[{idx}]",
                    14.0,
                    36.0,
                    errors,
                )

    for field, (lo, hi) in RIG_NUMERIC_BOUNDS.items():
        if field not in rig:
            continue
        _validate_number(rig[field], f"rig.{field}", lo, hi, errors)

    for field, (lo, hi) in RIG_V2_NUMERIC_BOUNDS.items():
        if field in rig:
            _validate_number(
                rig[field],
                f"rig.{field}",
                lo,
                hi,
                errors,
                check_range=schema_version == 2,
            )

    for field in RIG_BOOL_FIELDS:
        if field in rig and not isinstance(rig[field], bool):
            errors.append(f"[rig.{field}] must be a boolean")

    for field in RIG_COLOR_FIELDS:
        if field not in rig:
            continue
        _validate_color(rig[field], f"rig.{field}", errors)

    if "face" in rig:
        _validate_rig_face(rig["face"], schema_version, errors, warnings)
    if "parts" in rig:
        _validate_rig_parts(rig["parts"], schema_version, errors, warnings)
    if "markings" in rig:
        _validate_rig_markings(rig["markings"], schema_version, errors, warnings)

    budget = estimate_rig_budget(rig, preset_key)
    for lod, ellipsoids, spans in (
        ("normal", budget["normal_ellipsoids"], budget["normal_spans"]),
        ("hi-detail", budget["hi_detail_ellipsoids"], budget["hi_detail_spans"]),
    ):
        if ellipsoids > MAX_ELLIPSOIDS:
            errors.append(
                f"[rig.budget] {lod} LOD uses {ellipsoids} ellipsoids (max {MAX_ELLIPSOIDS})"
            )
        if spans > MAX_SPANS:
            errors.append(
                f"[rig.budget] {lod} LOD uses {spans} spans (max {MAX_SPANS})"
            )

    return {
        "preset": preset_key,
        "pattern": pattern_value,
        "voice": voice_value,
        "archetype": budget["archetype"],
        "walk_stance": budget["walk_stance"],
        "budget": budget,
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

    schema_version = manifest.get("schema_version")
    valid_schema_version = (
        schema_version
        if isinstance(schema_version, int)
        and not isinstance(schema_version, bool)
        and schema_version in SCHEMA_VERSIONS
        else None
    )
    if valid_schema_version is None:
        errors.append(
            f"[schema_version] unsupported value {schema_version!r} (expected 1 or 2)"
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
        validate_rig_spec(manifest["rig"], valid_schema_version, errors, warnings)
        if rig_declared
        else None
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
        description="Validate and optionally package a petxcursor PetPack v1/v2 directory."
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
            f"(archetype={rig['archetype']}, stance={rig['walk_stance']}, "
            f"pattern={rig['pattern']}, voice={rig['voice']})"
        )
        budget = rig["budget"]
        print(
            f"  normal LOD:    {budget['normal_ellipsoids']} ellipsoids / "
            f"{budget['normal_spans']} spans "
            f"(limits {MAX_ELLIPSOIDS} / {MAX_SPANS})"
        )
        print(
            f"  hi-detail LOD: {budget['hi_detail_ellipsoids']} ellipsoids / "
            f"{budget['hi_detail_spans']} spans "
            f"(limits {MAX_ELLIPSOIDS} / {MAX_SPANS})"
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

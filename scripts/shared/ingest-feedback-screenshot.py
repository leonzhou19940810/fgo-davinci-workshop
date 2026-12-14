#!/usr/bin/env python3
"""Sanitize and ingest a real user/emulator bug screenshot into the CV regression library.

Usage example:
  sidecar/cv-runtime/.venv/bin/python scripts/shared/ingest-feedback-screenshot.py \
    --input /path/to/raw.png \
    --id cn_new_bug_case_real \
    --issue "v0.37.x 社区反馈：简述问题现象" \
    --kind safety_dialog_ocr \
    --mask 0.0,0.68,0.48,1.0 \
    --register

Every ingested image is:
- Validated upfront (strict case ID, supported kind, non-conflicting paths, inside `images/`,
  and never overwriting another case ID's image)
- Optionally cropped to the pure FGO game viewport (`--crop x0,y0,x1,y1`, pixel or normalized 0..1)
- Automatically inherits existing `sanitizedMasks` when re-ingesting an existing case ID
  (and rejects `--crop` without explicit `--replace-masks` so shifted crops never expose PII)
- Stripped of all EXIF / ancillary metadata and committed transactionally with `cases.json`
  (rolling back the image if updating `cases.json` fails).
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import shutil
import sys
import tempfile
from typing import Iterable, Optional

import cv2
import numpy as np
from PIL import Image


REPO_ROOT = Path(__file__).resolve().parents[2]
REAL_FEEDBACK_DIR = REPO_ROOT / "sidecar" / "cv-code" / "tests" / "test_data" / "real_feedback"
IMAGES_DIR = REAL_FEEDBACK_DIR / "images"
CASES_PATH = REAL_FEEDBACK_DIR / "cases.json"

CASE_ID_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{1,80}$")
SUPPORTED_KINDS = frozenset({
    "ooku_no_skip_dialogue",
    "safety_dialog_ocr",
    "cn_story_and_free_quest",
    "cn_free_quest_only",
    "cn_story_list_empty",
    "cn_story_list_rows",
    "cn_map_badges",
    "cn_map_next_and_badges",
    "cn_activity_cost_dialog",
    "cn_activity_list",
})

DEFAULT_KIND_FIELDS: dict[str, dict] = {
    "ooku_no_skip_dialogue": {},
    "safety_dialog_ocr": {
        "region": {"x": 0.12, "y": 0.10, "w": 0.76, "h": 0.80},
    },
    "cn_story_and_free_quest": {
        "titleMatch": "",
    },
    "cn_free_quest_only": {
        "titleMatch": "",
        "titleSearchRegion": {"x": 0.45, "y": 0.14, "w": 0.52, "h": 0.65},
    },
    "cn_story_list_empty": {
        "lockNoticeRegion": {"x": 0.48, "y": 0.14, "w": 0.48, "h": 0.25},
    },
    "cn_story_list_rows": {},
    "cn_map_badges": {
        "headerRegion": {"x": 0.45, "y": 0.0, "w": 0.55, "h": 0.14},
    },
    "cn_map_next_and_badges": {
        "headerRegion": {"x": 0.45, "y": 0.0, "w": 0.55, "h": 0.14},
    },
    "cn_activity_cost_dialog": {
        "region": {"x": 0.14, "y": 0.0, "w": 0.86, "h": 0.88},
        "ocrScale": 2.0,
    },
    "cn_activity_list": {
        "region": {"x": 0.46, "y": 0.12, "w": 0.52, "h": 0.84},
    },
}


def validate_case_id(case_id: str) -> str:
    if not CASE_ID_RE.fullmatch(case_id):
        raise ValueError(
            f"Invalid case id {case_id!r}: must match {CASE_ID_RE.pattern} "
            "(lowercase ASCII letters, digits, '_' or '-', no path separators)"
        )
    return case_id


def validate_kind(kind: str) -> str:
    if kind not in SUPPORTED_KINDS:
        allowed = ", ".join(sorted(SUPPORTED_KINDS))
        raise ValueError(f"Unsupported regression kind {kind!r}; supported kinds: {allowed}")
    return kind


def _paths_alias(a: Path, b: Path) -> bool:
    if a == b:
        return True
    try:
        if a.exists() and b.exists() and a.samefile(b):
            return True
    except OSError:
        pass
    if a.name.casefold() == b.name.casefold():
        if a.parent == b.parent:
            return True
        try:
            if a.parent.exists() and b.parent.exists() and a.parent.samefile(b.parent):
                return True
        except OSError:
            pass
    return False


def _parse_box(spec: str, width: int, height: int) -> tuple[int, int, int, int]:
    parts = [float(p.strip()) for p in spec.split(",")]
    if len(parts) != 4:
        raise ValueError(f"Expected 4 comma-separated numbers x0,y0,x1,y1, got: {spec!r}")
    x0, y0, x1, y1 = parts
    if max(abs(x0), abs(y0), abs(x1), abs(y1)) <= 1.0:
        ix0 = int(round(x0 * width))
        iy0 = int(round(y0 * height))
        ix1 = int(round(x1 * width))
        iy1 = int(round(y1 * height))
    else:
        ix0, iy0, ix1, iy1 = int(round(x0)), int(round(y0)), int(round(x1)), int(round(y1))
    ix0 = max(0, min(width, ix0))
    iy0 = max(0, min(height, iy0))
    ix1 = max(ix0, min(width, ix1))
    iy1 = max(iy0, min(height, iy1))
    if ix1 <= ix0 or iy1 <= iy0:
        raise ValueError(f"Degenerate box {spec!r} for image {width}x{height}")
    return ix0, iy0, ix1, iy1


def _read_bgr_unicode_safe(path: Path) -> Optional[np.ndarray]:
    if not path.is_file():
        return None
    buf = np.fromfile(str(path), dtype=np.uint8)
    if buf.size == 0:
        return None
    return cv2.imdecode(buf, cv2.IMREAD_COLOR)


def _atomic_write_text(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, tmp_name = tempfile.mkstemp(dir=str(path.parent), prefix=f".{path.name}.", suffix=".tmp")
    os.close(fd)
    tmp_path = Path(tmp_name)
    try:
        with tmp_path.open("w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, path)
    except Exception:
        if tmp_path.exists():
            tmp_path.unlink()
        raise


def _load_cases_data(cases_path: Path) -> dict:
    if cases_path.is_file():
        return json.loads(cases_path.read_text(encoding="utf-8"))
    return {"version": 1, "cases": []}


def _stage_sanitized_screenshot(
    input_path: Path,
    output_path: Path,
    *,
    crop: Optional[str] = None,
    masks: Iterable[str] = (),
    max_width: int = 1280,
    jpeg_quality: int = 90,
) -> tuple[Path, dict]:
    """Produce a sanitized temp image adjacent to `output_path` without overwriting `output_path`."""
    if _paths_alias(input_path.resolve(), output_path.resolve()):
        raise ValueError(f"Output path must differ from input path: {output_path}")

    suffix = output_path.suffix.lower()
    if suffix not in (".jpg", ".jpeg", ".png"):
        raise ValueError(f"Unsupported output format: {output_path.suffix}")

    bgr = _read_bgr_unicode_safe(input_path)
    if bgr is None:
        raise FileNotFoundError(f"Unable to read image: {input_path}")

    orig_h, orig_w = bgr.shape[:2]
    if crop:
        x0, y0, x1, y1 = _parse_box(crop, orig_w, orig_h)
        bgr = bgr[y0:y1, x0:x1].copy()

    h, w = bgr.shape[:2]
    applied_masks: list[list[float]] = []
    seen_boxes: set[tuple[int, int, int, int]] = set()
    for mask_spec in masks:
        box = _parse_box(mask_spec, w, h)
        if box in seen_boxes:
            continue
        seen_boxes.add(box)
        mx0, my0, mx1, my1 = box
        bgr[my0:my1, mx0:mx1] = (28, 28, 32)
        applied_masks.append([
            round(mx0 / w, 4),
            round(my0 / h, 4),
            round(mx1 / w, 4),
            round(my1 / h, 4),
        ])

    if max_width > 0 and w > max_width:
        new_h = max(1, int(round(h * max_width / w)))
        bgr = cv2.resize(bgr, (max_width, new_h), interpolation=cv2.INTER_AREA)

    out_h, out_w = bgr.shape[:2]
    output_path.parent.mkdir(parents=True, exist_ok=True)
    rgb = cv2.cvtColor(bgr, cv2.COLOR_BGR2RGB)
    pil_im = Image.fromarray(rgb, mode="RGB")

    fd, tmp_name = tempfile.mkstemp(
        dir=str(output_path.parent),
        prefix=f".{output_path.name}.",
        suffix=suffix,
    )
    os.close(fd)
    tmp_path = Path(tmp_name)
    try:
        if suffix in (".jpg", ".jpeg"):
            pil_im.save(
                tmp_path,
                format="JPEG",
                quality=jpeg_quality,
                optimize=True,
                subsampling=0,
            )
        else:
            pil_im.save(tmp_path, format="PNG", optimize=True)
        os.chmod(tmp_path, 0o644)
    except Exception:
        if tmp_path.exists():
            tmp_path.unlink()
        raise

    meta = {
        "inputSize": [orig_w, orig_h],
        "outputSize": [out_w, out_h],
        "outputPath": str(output_path),
        "outputBytes": tmp_path.stat().st_size,
        "masks": applied_masks,
    }
    return tmp_path, meta


def sanitize_screenshot(
    input_path: Path,
    output_path: Path,
    *,
    crop: Optional[str] = None,
    masks: Iterable[str] = (),
    max_width: int = 1280,
    jpeg_quality: int = 90,
) -> dict:
    """Crop, redact sensitive HUD bands, strip EXIF, and atomically write compact fixture."""
    tmp_path, meta = _stage_sanitized_screenshot(
        input_path,
        output_path,
        crop=crop,
        masks=masks,
        max_width=max_width,
        jpeg_quality=jpeg_quality,
    )
    try:
        os.replace(tmp_path, output_path)
    except Exception:
        if tmp_path.exists():
            tmp_path.unlink()
        raise
    return meta


def upsert_case(
    cases_path: Path,
    entry: dict,
    *,
    preserve_existing_fields: bool = True,
) -> list[dict]:
    """Atomically insert or update a case in `cases.json`.

    When updating an existing case ID with `preserve_existing_fields=True`,
    existing `expected` assertions and kind-specific parameters are preserved
    unless explicitly provided as non-empty overrides in `entry`.
    """
    validate_case_id(str(entry["id"]))
    kind = validate_kind(str(entry["kind"]))

    data = _load_cases_data(cases_path)
    cases = list(data.get("cases", []))

    full_entry = dict(DEFAULT_KIND_FIELDS.get(kind, {}))
    full_entry["usesRealOcr"] = True
    full_entry.update(entry)

    replaced = False
    for idx, existing in enumerate(cases):
        if existing.get("id") == full_entry["id"]:
            if preserve_existing_fields:
                merged = dict(existing)
                for key, value in full_entry.items():
                    if key == "expected" and not value and existing.get("expected"):
                        continue
                    if key in DEFAULT_KIND_FIELDS.get(kind, {}) and key in existing and existing.get("kind") == kind:
                        continue
                    merged[key] = value
                cases[idx] = merged
            else:
                cases[idx] = dict(full_entry)
            replaced = True
            break
    if not replaced:
        cases.append(dict(full_entry))

    data["cases"] = cases
    _atomic_write_text(cases_path, json.dumps(data, indent=2, ensure_ascii=False) + "\n")
    return cases


def _validate_register_paths(
    input_path: Path,
    output_path: Path,
    cases_path: Path,
    images_dir: Path,
    *,
    case_id: Optional[str] = None,
) -> str:
    resolved_in = input_path.resolve()
    resolved_out = output_path.resolve()
    resolved_cases = cases_path.resolve()
    resolved_images = images_dir.resolve()
    if (
        _paths_alias(resolved_in, resolved_out)
        or _paths_alias(resolved_out, resolved_cases)
        or _paths_alias(resolved_in, resolved_cases)
    ):
        raise ValueError("Path conflict between input image, output image, and cases.json")
    try:
        resolved_out.relative_to(resolved_images)
    except ValueError as exc:
        raise ValueError(
            f"Registered output path must reside under {resolved_images}, got: {resolved_out}"
        ) from exc

    # Reject overwriting an image owned by a different case ID in cases.json.
    if case_id is not None and cases_path.is_file():
        data = _load_cases_data(cases_path)
        base_dir = resolved_images.parent
        for existing in data.get("cases", []):
            other_id = existing.get("id")
            other_img = existing.get("image")
            if other_id and other_id != case_id and other_img:
                other_path = (base_dir / other_img).resolve()
                if _paths_alias(other_path, resolved_out):
                    raise ValueError(
                        f"Output image {resolved_out} is already owned by case {other_id!r}; "
                        "refusing cross-case overwrite"
                    )

    return str(resolved_out.relative_to(resolved_images.parent)).replace("\\", "/")


def _is_within_dir(candidate: Path, directory: Path) -> bool:
    """Return True if `candidate` resides inside `directory` (handling symlinks & case aliases)."""
    resolved_dir = directory.resolve()
    resolved_cand = candidate.resolve()
    try:
        resolved_cand.relative_to(resolved_dir)
        return True
    except ValueError:
        pass
    # Handle macOS case-insensitive parent alias (e.g. `IMAGES/foo.jpg` vs `images/foo.jpg`).
    dir_parts = resolved_dir.parts
    cand_parts = resolved_cand.parts
    if len(cand_parts) > len(dir_parts):
        prefix = Path(*cand_parts[: len(dir_parts)])
        if _paths_alias(prefix, resolved_dir):
            return True
    return False


def ingest_and_register(
    *,
    input_path: Path,
    case_id: str,
    issue: str,
    kind: str,
    output_path: Optional[Path] = None,
    cases_path: Path = CASES_PATH,
    images_dir: Path = IMAGES_DIR,
    crop: Optional[str] = None,
    masks: Iterable[str] = (),
    max_width: int = 1280,
    ext: Optional[str] = None,
    register: bool = False,
    reset_expected: bool = False,
    replace_masks: bool = False,
) -> dict:
    """Validate, inherit existing redaction masks, stage, and transactionally commit."""
    case_id = validate_case_id(case_id)
    kind = validate_kind(kind)
    resolved_images = images_dir.resolve()

    existing: Optional[dict] = None
    prior_img_path: Optional[Path] = None
    if cases_path.is_file():
        existing = next(
            (c for c in _load_cases_data(cases_path).get("cases", []) if c.get("id") == case_id),
            None,
        )
        if existing is not None and existing.get("image"):
            prior_img_path = (resolved_images.parent / str(existing["image"])).resolve()

    if not register:
        preview_ext = ext or "jpg"
        out_path = output_path or (
            Path(tempfile.gettempdir()) / f"davinci-feedback-preview-{case_id}.{preview_ext}"
        )
        library_root = cases_path.resolve().parent
        if (
            _is_within_dir(out_path, library_root)
            or _is_within_dir(out_path, resolved_images)
            or _paths_alias(out_path.resolve(), cases_path.resolve())
        ):
            raise ValueError(
                f"Refusing to write inside regression library {library_root} without --register; "
                "omit --output for an outside preview or pass --register for full mask/ownership guards"
            )
        if _paths_alias(input_path.resolve(), out_path.resolve()):
            raise ValueError(f"Output path must differ from input path: {out_path}")
        staged_img, meta = _stage_sanitized_screenshot(
            input_path,
            out_path,
            crop=crop,
            masks=list(masks),
            max_width=max_width,
        )
        try:
            os.replace(staged_img, out_path)
        except Exception:
            if staged_img.exists():
                staged_img.unlink()
            raise
        return meta

    # Registered write into the formal regression library:
    # Default to the existing registered image path when updating an existing ID
    # unless `--output` or an explicit `--ext` migration was requested.
    if output_path is not None:
        out_path = output_path
    elif prior_img_path is not None and ext is None:
        out_path = prior_img_path
    else:
        out_path = images_dir / f"{case_id}.{ext or 'jpg'}"

    rel_img = _validate_register_paths(
        input_path, out_path, cases_path, images_dir, case_id=case_id
    )

    effective_masks = list(masks)
    if existing is not None:
        prior_masks = existing.get("sanitizedMasks") or []
        if prior_masks and not replace_masks:
            if crop:
                raise ValueError(
                    f"Case {case_id!r} already has sanitizedMasks {prior_masks}; "
                    "changing --crop shifts mask coordinates — re-verify masks and pass --replace-masks"
                )
            inherited = [
                ",".join(str(v) for v in box)
                for box in prior_masks
                if isinstance(box, list) and len(box) == 4
            ]
            effective_masks = inherited + effective_masks

    staged_img, meta = _stage_sanitized_screenshot(
        input_path,
        out_path,
        crop=crop,
        masks=effective_masks,
        max_width=max_width,
    )

    # Detect whether this registered update migrates an existing case to a new image path.
    resolved_out = out_path.resolve()
    migrated_old_img: Optional[Path] = None
    if (
        prior_img_path is not None
        and prior_img_path.is_file()
        and not _paths_alias(prior_img_path, resolved_out)
        and _is_within_dir(prior_img_path, resolved_images)
    ):
        migrated_old_img = prior_img_path

    # Transactional commit: back up target image and cases.json so any failure rolls back cleanly.
    backup_img: Optional[Path] = None
    if out_path.exists():
        fd, bk_name = tempfile.mkstemp(
            dir=str(out_path.parent),
            prefix=f".{out_path.name}.backup.",
            suffix=out_path.suffix,
        )
        os.close(fd)
        backup_img = Path(bk_name)
        shutil.copy2(out_path, backup_img)

    prior_cases_bytes: Optional[bytes] = cases_path.read_bytes() if cases_path.is_file() else None
    replaced_image = False
    updated_cases = False
    try:
        os.replace(staged_img, out_path)
        replaced_image = True
        upsert_case(
            cases_path,
            {
                "id": case_id,
                "issue": issue,
                "image": rel_img,
                "kind": kind,
                "usesRealOcr": True,
                "sanitizedMasks": meta["masks"],
                "expected": {},
            },
            preserve_existing_fields=not reset_expected,
        )
        updated_cases = True
        if migrated_old_img is not None and migrated_old_img.exists():
            migrated_old_img.unlink()
    except Exception:
        if staged_img.exists():
            staged_img.unlink()
        if updated_cases:
            if prior_cases_bytes is not None:
                _atomic_write_text(cases_path, prior_cases_bytes.decode("utf-8"))
            elif cases_path.exists():
                cases_path.unlink()
        if replaced_image:
            if backup_img is not None and backup_img.exists():
                os.replace(backup_img, out_path)
                backup_img = None
            elif out_path.exists():
                out_path.unlink()
        raise
    finally:
        if backup_img is not None and backup_img.exists():
            backup_img.unlink()

    return meta


def main(argv: Optional[list[str]] = None) -> int:
    if hasattr(sys.stdout, "reconfigure"):
        sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    parser = argparse.ArgumentParser(
        description="Sanitize and ingest a real bug screenshot into real_feedback regression fixtures.",
    )
    parser.add_argument("--input", type=Path, required=True, help="Raw screenshot path")
    parser.add_argument("--id", required=True, help="Unique regression case ID ([a-z0-9_-])")
    parser.add_argument("--issue", required=True, help="Anonymous bug/feedback provenance summary")
    parser.add_argument("--kind", required=True, help="Supported regression test kind")
    parser.add_argument("--crop", default=None, help="Optional crop box x0,y0,x1,y1 (pixels or 0..1)")
    parser.add_argument("--mask", action="append", default=[], help="Repeatable redaction mask x0,y0,x1,y1")
    parser.add_argument("--max-width", type=int, default=1280, help="Downscale width cap (0 disables)")
    parser.add_argument(
        "--ext",
        choices=("jpg", "png"),
        default=None,
        help="Output image format (defaults to existing registered format on update, or jpg for new cases)",
    )
    parser.add_argument("--output", type=Path, default=None, help="Override output file path")
    parser.add_argument("--register", action="store_true", help="Upsert entry into cases.json (inheriting existing masks and assertions)")
    parser.add_argument("--reset-expected", action="store_true", help="Reset existing case fields when used with --register")
    parser.add_argument("--replace-masks", action="store_true", help="Replace existing sanitizedMasks instead of inheriting them")
    args = parser.parse_args(argv)

    meta = ingest_and_register(
        input_path=args.input,
        case_id=args.id,
        issue=args.issue,
        kind=args.kind,
        output_path=args.output,
        crop=args.crop,
        masks=args.mask,
        max_width=args.max_width,
        ext=args.ext,
        register=args.register,
        reset_expected=args.reset_expected,
        replace_masks=args.replace_masks,
    )
    print(json.dumps(meta, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

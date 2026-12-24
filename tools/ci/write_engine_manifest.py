#!/usr/bin/env python3
"""Write a versioned engine-artifact manifest and SHA256SUMS file.

Artifact roots are self-describing: binary/license/source payload files plus
artifact.json and a root SHA256SUMS covering every payload file. The root
SHA256SUMS name is reserved for the artifact itself; producer-specific checksum
files must use a distinct root filename or live in a subdirectory.
"""
import argparse
import hashlib
import json
import os
import sys
from datetime import datetime, timezone
from pathlib import Path


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def stable_hash_json(value) -> str:
    encoded = json.dumps(value, sort_keys=True, separators=(",", ":")).encode("utf-8")
    return hashlib.sha256(encoded).hexdigest()


def display_input_base(source: Path) -> str:
    try:
        return source.relative_to(Path.cwd().resolve()).as_posix()
    except ValueError:
        return source.name


def input_entries(paths: list[Path], notes: list[str]) -> tuple[str, list[dict]]:
    rows = []
    for source in paths:
        source = source.resolve()
        if not source.exists():
            raise SystemExit(f"input path does not exist: {source}")
        base = display_input_base(source)
        if source.is_file():
            candidates = [(source, base)]
        else:
            candidates = []
            for path in sorted(source.rglob("*")):
                if path.is_file():
                    candidates.append((path, base + "/" + path.relative_to(source).as_posix()))
        for path, display in candidates:
            rows.append({
                "path": display.replace(os.sep, "/"),
                "sha256": sha256_file(path),
                "size": path.stat().st_size,
            })
    for note in notes:
        rows.append({
            "path": "note:" + note,
            "sha256": hashlib.sha256(note.encode("utf-8")).hexdigest(),
            "size": len(note.encode("utf-8")),
        })
    rows.sort(key=lambda row: row["path"])
    return stable_hash_json(rows), rows


def scan_patch_dir(path: Path) -> list[dict]:
    path = path.resolve()
    if not path.is_dir():
        raise SystemExit(f"patch directory does not exist: {path}")
    rows = []
    for patch in sorted(path.glob("*.patch")):
        rows.append({
            "file": patch.name,
            "sha256": sha256_file(patch),
            "size": patch.stat().st_size,
        })
    return rows


def scan_outputs(root: Path) -> list[dict]:
    rows = []
    for path in sorted(root.rglob("*")):
        rel = path.relative_to(root).as_posix()
        if not path.is_file() or rel in {"artifact.json", "SHA256SUMS"}:
            continue
        rows.append({
            "path": path.relative_to(root).as_posix(),
            "sha256": sha256_file(path),
            "size": path.stat().st_size,
        })
    return rows


def write_sha256sums(root: Path, outputs: list[dict]) -> None:
    lines = [row["sha256"] + "  " + row["path"] for row in outputs]
    (root / "SHA256SUMS").write_text("\n".join(lines) + "\n", encoding="utf-8")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, required=True)
    parser.add_argument("--engine", required=True)
    parser.add_argument("--platform", required=True)
    parser.add_argument("--variant", default="debug")
    parser.add_argument("--abis", default="")
    parser.add_argument("--input-path", type=Path, action="append", default=[])
    parser.add_argument("--input-note", action="append", default=[])
    parser.add_argument("--patch-dir", type=Path, action="append", default=[])
    parser.add_argument("--upstream", action="append", default=[],
                        help="name|url|pinned-revision|license; license is optional")
    args = parser.parse_args(argv)

    root = args.root.resolve()
    if not root.is_dir():
        raise SystemExit(f"artifact root does not exist: {root}")

    _, inputs = input_entries(args.input_path, args.input_note)
    patches = []
    for patch_dir in args.patch_dir:
        patches.extend(scan_patch_dir(patch_dir))

    upstreams = []
    for raw in args.upstream:
        parts = raw.split("|")
        if len(parts) not in (3, 4) or not all(parts[:3]):
            raise SystemExit("--upstream must be name|url|pinned-revision|license")
        upstreams.append({
            "name": parts[0],
            "url": parts[1],
            "revision": parts[2],
            **({"license": parts[3]} if len(parts) == 4 else {}),
        })

    digest = stable_hash_json({
        "inputs": inputs,
        "patches": patches,
        "upstreams": upstreams,
    })

    outputs = scan_outputs(root)
    if not outputs:
        raise SystemExit(f"artifact root has no output files: {root}")
    write_sha256sums(root, outputs)

    abis = [part for part in args.abis.replace(" ", ",").split(",") if part]
    manifest = {
        "format": "kotohako-engine-artifact",
        "format_version": 1,
        "engine": args.engine,
        "platform": args.platform,
        "variant": args.variant,
        "abis": abis,
        "input_digest": digest,
        "inputs": inputs,
        "patches": patches,
        "upstreams": upstreams,
        "outputs": outputs,
        "suite_commit": os.environ.get("GITHUB_SHA", ""),
        "workflow": {
            "run_id": os.environ.get("GITHUB_RUN_ID", ""),
            "run_attempt": os.environ.get("GITHUB_RUN_ATTEMPT", ""),
            "job": os.environ.get("GITHUB_JOB", ""),
        },
        "created_at": datetime.now(timezone.utc).isoformat().replace("+00:00", "Z"),
    }
    (root / "artifact.json").write_text(
        json.dumps(manifest, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(f"wrote {root / 'artifact.json'} with {len(outputs)} outputs; input_digest={digest}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))

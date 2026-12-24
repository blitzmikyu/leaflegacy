#!/usr/bin/env python3
"""Portable visual-novel translation workflow.

This tool intentionally separates four things:

* source-ja.jsonl       extracted source text (generated locally; not committed)
* draft-en.jsonl        machine draft (generated locally; not committed)
* professional-en.jsonl human override file, safe to edit/copy/share independently
* translation.csv       spreadsheet view used by translators/reviewers

The build merge order is: professional target > machine draft > empty target.
Engine-specific builders consume merged-en.jsonl. The JSONL rows contain stable
IDs and locators, so a translator does not need the game or these engine tools.
"""
from __future__ import annotations

import argparse
import csv
import hashlib
import json
import re
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

# EXTRACTION-DIVERGENCE NOTE (leaflegacy standalone repo):
# This file is a copy of kotohako's tools/translation_portable.py with the
# nscripter/bgi hard imports made lazy. The leaflegacy tooling consumes only
# the pure JSONL/CSV/merge helpers (write_jsonl/read_jsonl/merge_rows/
# save_merged/export_csv_file/CSV_FIELDS), which have no engine dependency.
# The nscripter/bgi extraction CLI paths below import their engine modules
# inside the functions that need them, so importing this module never requires
# the sibling-engine tooling to exist. Keep behavioral edits mirrored with the
# kotohako original; the lazy-import structure is the deliberate divergence.

JP_RE = re.compile(r"[぀-ヿ㐀-䶿一-鿿＀-￯]")

FIELDS = [
    "id", "game", "script", "locator", "source", "machine", "professional",
    "target", "status", "notes", "max_bytes", "line_start", "line_end", "byte_offset", "speaker",
]
CSV_FIELDS = ["id", "script", "locator", "speaker", "source", "machine", "professional", "status", "notes"]


def write_jsonl(path: Path, rows: list[dict]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8", newline="\n") as fp:
        for row in rows:
            clean = {key: row.get(key, "") for key in FIELDS if row.get(key, "") != ""}
            fp.write(json.dumps(clean, ensure_ascii=False) + "\n")


def read_jsonl(path: Path) -> list[dict]:
    if not path.exists():
        return []
    rows = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.strip():
            rows.append(json.loads(line))
    return rows


def normalize_row(row: dict) -> dict:
    out = {key: row.get(key, "") for key in FIELDS}
    for key in ("line_start", "line_end", "byte_offset", "max_bytes"):
        if out[key] in ("", None):
            out[key] = ""
        else:
            out[key] = int(out[key])
    if not out["status"]:
        if out["professional"]:
            out["status"] = "professional"
        elif out["machine"]:
            out["status"] = "machine-draft"
        else:
            out["status"] = "untranslated"
    out["target"] = out["professional"] or out["machine"] or ""
    return out


def merge_rows(source_rows: list[dict], draft_rows: list[dict], professional_rows: list[dict]) -> list[dict]:
    drafts = {row["id"]: row for row in draft_rows}
    professional = {row["id"]: row for row in professional_rows}
    merged = []
    for source in source_rows:
        row = dict(source)
        rid = row["id"]
        if rid in drafts:
            row["machine"] = drafts[rid].get("machine") or drafts[rid].get("target") or ""
        if rid in professional:
            row["professional"] = professional[rid].get("professional") or professional[rid].get("target") or ""
            row["notes"] = professional[rid].get("notes", row.get("notes", ""))
        merged.append(normalize_row(row))
    return merged


def save_merged(translation_dir: Path) -> list[dict]:
    source = read_jsonl(translation_dir / "source-ja.jsonl")
    draft = read_jsonl(translation_dir / "draft-en.jsonl")
    professional = read_jsonl(translation_dir / "professional-en.jsonl")
    rows = merge_rows(source, draft, professional)
    write_jsonl(translation_dir / "merged-en.jsonl", rows)
    return rows


def nscripter_blocks(script_path: Path, game: str) -> list[dict]:
    from nscripter_tools import load_script, is_probably_text_line, strip_inline_comment
    lines = load_script(script_path).splitlines()
    text_lines = []
    for number, line in enumerate(lines, 1):
        if is_probably_text_line(line):
            raw = strip_inline_comment(line).strip()
            # Remove the display continuation marker but retain the text exactly
            # otherwise. Consecutive physical lines are presentation fragments.
            continued = raw.endswith("\\")
            if continued:
                raw = raw[:-1]
            text_lines.append((number, raw, continued))
    rows = []
    index = 0
    while index < len(text_lines):
        start, first, terminated = text_lines[index]
        parts = [first]
        end = start
        index += 1
        # In NScripter a trailing backslash terminates a displayed message
        # (normally with a click wait). Physical lines before it are manual
        # wrapping fragments, while text after it is the next message even
        # when no command intervenes.
        while not terminated and index < len(text_lines) and text_lines[index][0] == end + 1:
            end, part, terminated = text_lines[index]
            parts.append(part)
            index += 1
        source = "".join(parts).strip()
        if not source or not JP_RE.search(source):
            continue
        digest = hashlib.sha256(source.encode("utf-8")).hexdigest()[:12]
        rows.append({
            "id": f"{game}:L{start}-{end}:{digest}",
            "game": game,
            "script": "nscript.dat",
            "locator": f"lines:{start}-{end}",
            "source": source,
            "line_start": start,
            "line_end": end,
            "machine": "",
            "professional": "",
            "notes": "",
        })
    return rows


def cp932_cstrings(data: bytes):
    start = None
    for pos, byte in enumerate(data + b"\0"):
        if byte:
            if start is None:
                start = pos
        elif start is not None:
            raw = data[start:pos]
            start = None
            if not raw:
                continue
            try:
                text = raw.decode("cp932")
            except UnicodeDecodeError:
                continue
            yield pos - len(raw), raw, text


def scan_headerless_bp_strings(data: bytes) -> list[tuple[int, bytes, str]]:
    candidates = []
    for offset, raw, text in cp932_cstrings(data):
        if JP_RE.search(text):
            candidates.append((offset, raw, text))
    # Bytecode can accidentally decode as one or two kanji. The real literal
    # pool starts at the first Japanese string with at least three Japanese
    # characters; after that, even one/two-character speaker names are real.
    pool_start = None
    for offset, raw, text in candidates:
        count = sum(1 for ch in text if JP_RE.match(ch))
        if count >= 3:
            pool_start = offset
            break
    if pool_start is None:
        return []
    return [row for row in candidates if row[0] >= pool_start]


def bgi_rows(archive_path: Path, game: str) -> list[dict]:
    from bgi_archive import parse_archive
    from bgi_script import decode_script
    blob = archive_path.read_bytes()
    rows = []
    for name, offset, size in parse_archive(blob):
        packed = blob[offset:offset + size]
        try:
            decoded = decode_script(packed)
        except Exception:
            continue
        for string_offset, raw, text in scan_headerless_bp_strings(decoded):
            digest = hashlib.sha256((name + text).encode("utf-8")).hexdigest()[:10]
            rows.append({
                "id": f"{game}:{name}:S{string_offset:x}:{digest}",
                "game": game,
                "script": name,
                "locator": f"byte:{string_offset}",
                "source": text,
                "byte_offset": string_offset,
                "max_bytes": len(raw),
                "machine": "",
                "professional": "",
                "notes": "",
            })
    return rows


def command_extract(args) -> int:
    outdir = args.output
    if args.engine == "nscripter":
        rows = nscripter_blocks(args.input, args.game)
    else:
        rows = bgi_rows(args.input, args.game)
    write_jsonl(outdir / "source-ja.jsonl", rows)
    # Create a human override template only if absent; never clobber translator work.
    professional_path = outdir / "professional-en.jsonl"
    if not professional_path.exists():
        template = []
        for row in rows:
            template.append({"id": row["id"], "professional": "", "notes": ""})
        write_jsonl(professional_path, template)
    chars = sum(len(row["source"]) for row in rows)
    print(f"extracted {len(rows)} rows / {chars} Japanese chars into {outdir}")
    save_merged(outdir)
    export_csv_file(outdir)
    return 0


def export_csv_file(translation_dir: Path) -> Path:
    rows = save_merged(translation_dir)
    path = translation_dir / "translation.csv"
    with path.open("w", encoding="utf-8-sig", newline="") as fp:
        writer = csv.DictWriter(fp, fieldnames=CSV_FIELDS)
        writer.writeheader()
        for row in rows:
            writer.writerow({key: row.get(key, "") for key in CSV_FIELDS})
    return path


def command_export_csv(args) -> int:
    path = export_csv_file(args.translation_dir)
    print(f"wrote {path}")
    return 0


def command_import_csv(args) -> int:
    path = args.csv or args.translation_dir / "translation.csv"
    with path.open("r", encoding="utf-8-sig", newline="") as fp:
        csv_rows = list(csv.DictReader(fp))
    rows = []
    changed = 0
    for row in csv_rows:
        professional = (row.get("professional") or "").strip()
        rows.append({
            "id": row["id"],
            "professional": professional,
            "notes": row.get("notes", ""),
        })
        if professional:
            changed += 1
    write_jsonl(args.translation_dir / "professional-en.jsonl", rows)
    merged = save_merged(args.translation_dir)
    export_csv_file(args.translation_dir)
    print(f"imported {changed} professional translations; merged {len(merged)} rows")
    return 0


def command_merge(args) -> int:
    rows = save_merged(args.translation_dir)
    count = sum(1 for row in rows if row["target"])
    print(f"merged {len(rows)} rows; {count} have an English target")
    return 0


def validate_rows(rows: list[dict]) -> list[str]:
    problems = []
    seen = set()
    for row in rows:
        rid = row.get("id")
        if not rid:
            problems.append("row without id")
            continue
        if rid in seen:
            problems.append(f"duplicate id {rid}")
        seen.add(rid)
        target = row.get("target", "")
        max_bytes = row.get("max_bytes") or 0
        if target and max_bytes:
            size = len(target.encode("cp932", errors="replace"))
            if size > int(max_bytes):
                problems.append(f"{rid}: target is {size} bytes, max {max_bytes}")
        if "\x00" in target:
            problems.append(f"{rid}: NUL in target")
    return problems


def command_validate(args) -> int:
    rows = save_merged(args.translation_dir)
    problems = validate_rows(rows)
    for problem in problems[:200]:
        print("warning:", problem)
    print(f"validated {len(rows)} rows; {len(problems)} warnings")
    return 1 if problems and args.strict else 0


def argos_translate(rows: list[dict], overwrite=False, limit=None) -> int:
    try:
        import argostranslate.translate
    except ImportError as exc:
        raise RuntimeError("argostranslate is not installed") from exc
    count = 0
    cache = {}
    for row in rows:
        if limit is not None and count >= limit:
            break
        if row.get("machine") and not overwrite:
            cache.setdefault(row["source"], row["machine"])
            continue
        source = row["source"]
        if source not in cache:
            cache[source] = argostranslate.translate.translate(source, "ja", "en")
            count += 1
        row["machine"] = cache[source]
    return count


def google_translate(rows: list[dict], overwrite=False, limit=None, sleep=0.05) -> int:
    try:
        from deep_translator import GoogleTranslator
    except ImportError as exc:
        raise RuntimeError("deep-translator is not installed") from exc
    translator = GoogleTranslator(source="ja", target="en")
    count = 0
    cache = {}
    for row in rows:
        if limit is not None and count >= limit:
            break
        if row.get("machine") and not overwrite:
            cache.setdefault(row["source"], row["machine"])
            continue
        text = row["source"]
        if text in cache:
            row["machine"] = cache[text]
            continue
        if len(text) > 4500:
            parts = [text[i:i+4500] for i in range(0, len(text), 4500)]
            row["machine"] = "".join(translator.translate(part) for part in parts)
        else:
            row["machine"] = translator.translate(text)
        cache[text] = row["machine"]
        count += 1
        if sleep:
            time.sleep(sleep)
    return count


def command_translate(args) -> int:
    source_path = args.translation_dir / "source-ja.jsonl"
    rows = read_jsonl(source_path)
    existing = {row["id"]: row for row in read_jsonl(args.translation_dir / "draft-en.jsonl")}
    for row in rows:
        if row["id"] in existing:
            row["machine"] = existing[row["id"]].get("machine") or existing[row["id"]].get("target") or ""
    count = 0
    try:
        if args.provider == "argos":
            count = argos_translate(rows, args.overwrite, args.limit)
        else:
            count = google_translate(rows, args.overwrite, args.limit, args.sleep)
    finally:
        # Machine translation can be long-running or rate-limited. Preserve all
        # completed rows even when the provider aborts halfway through.
        write_jsonl(args.translation_dir / "draft-en.jsonl", rows)
        save_merged(args.translation_dir)
        export_csv_file(args.translation_dir)
    print(f"machine-translated {count} rows using {args.provider}")
    return 0


def command_download_argos(args) -> int:
    import argostranslate.package
    argostranslate.package.update_package_index()
    packages = argostranslate.package.get_available_packages()
    package = next((p for p in packages if p.from_code == "ja" and p.to_code == "en"), None)
    if package is None:
        raise RuntimeError("no ja->en Argos package advertised")
    path = package.download()
    argostranslate.package.install_from_path(path)
    print(f"installed Argos ja->en package from {path}")
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(required=True)

    p = sub.add_parser("extract")
    p.add_argument("input", type=Path, help="nscript.dat or data01000.arc")
    p.add_argument("--engine", choices=["nscripter", "bgi"], required=True)
    p.add_argument("--game", required=True)
    p.add_argument("--output", type=Path, required=True)
    p.set_defaults(func=command_extract)

    p = sub.add_parser("export-csv")
    p.add_argument("translation_dir", type=Path)
    p.set_defaults(func=command_export_csv)

    p = sub.add_parser("import-csv")
    p.add_argument("translation_dir", type=Path)
    p.add_argument("--csv", type=Path)
    p.set_defaults(func=command_import_csv)

    p = sub.add_parser("merge")
    p.add_argument("translation_dir", type=Path)
    p.set_defaults(func=command_merge)

    p = sub.add_parser("validate")
    p.add_argument("translation_dir", type=Path)
    p.add_argument("--strict", action="store_true")
    p.set_defaults(func=command_validate)

    p = sub.add_parser("translate")
    p.add_argument("translation_dir", type=Path)
    p.add_argument("--provider", choices=["argos", "google"], default="argos")
    p.add_argument("--overwrite", action="store_true")
    p.add_argument("--limit", type=int)
    p.add_argument("--sleep", type=float, default=0.05)
    p.set_defaults(func=command_translate)

    p = sub.add_parser("download-argos-model")
    p.set_defaults(func=command_download_argos)

    args = parser.parse_args(argv)
    return args.func(args)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))

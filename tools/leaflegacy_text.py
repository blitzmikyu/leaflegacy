#!/usr/bin/env python3
"""Legacy-Leaf translation extraction and workspace initialization.

This module sits above ``leaflegacy.py``.  The lower-level module proves and
round-trips binary containers; this module turns their display strings into the
suite's stable translation tables.  It deliberately does not implement a game
runtime and does not modify owner-local game data.

Production rows use a conservative normalized markup vocabulary:

* ``{br}`` explicit line break
* ``{keywait}`` click/key wait
* ``{page}`` page wait/clear
* ``{wait:N}`` engine-unit timed wait
* ``{size:large|normal|small}`` Comic Party text-mode changes
* ``{var:f0}`` … ``{var:f7}`` Comic Party substitutions
* ``{glyph:longdash|note|heart|wavedash|sweat}`` Comic Party private glyphs
* ``{ruby:base|reading}`` Routes ruby text
* ``{tag:NAME}`` … ``{/tag}`` Routes inline display/style scopes
* ``{name:family|given|nickname|given-hira|given-kana}`` To Heart name forms
* ``{namepart:form:N}`` / ``{namepart:form:N-M}`` partial To Heart name forms
* ``{ctrl:*}`` imperfectly understood inline controls that translators should
  normally preserve rather than interpret

Exact engine bytes and structural metadata are retained in ``engine-rows.jsonl``
so a later runtime/reinsertion layer does not have to reconstruct meaning from
the translator-facing normalized source alone.
"""
from __future__ import annotations

import argparse
import collections
import csv
import hashlib
import json
import re
import shutil
import struct
import sys
from datetime import datetime, timezone
from pathlib import Path
from typing import Iterable, Sequence

sys.path.insert(0, str(Path(__file__).resolve().parent))

import leaflegacy as ll  # noqa: E402
from translation_portable import CSV_FIELDS, export_csv_file, merge_rows, read_jsonl, save_merged, write_jsonl  # noqa: E402


# ---------------------------------------------------------------------------
# Generic helpers


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open('rb') as fp:
        for chunk in iter(lambda: fp.read(1024 * 1024), b''):
            digest.update(chunk)
    return digest.hexdigest()


def utc_now() -> str:
    return datetime.now(timezone.utc).replace(microsecond=0).isoformat().replace('+00:00', 'Z')


def json_dump(path: Path, value: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + '\n', encoding='utf-8', newline='\n')


def write_jsonl_dicts(path: Path, rows: Iterable[dict]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('w', encoding='utf-8', newline='\n') as fp:
        for row in rows:
            fp.write(json.dumps(row, ensure_ascii=False, separators=(',', ':')) + '\n')


def safe_token(text: str) -> str:
    out = re.sub(r'[^A-Za-z0-9_.-]+', '-', text).strip('-')
    return out or 'row'


def stable_row_id(game: str, script: str, locator: str, raw: bytes) -> str:
    key = (game + '\0' + script + '\0' + locator + '\0').encode('utf-8') + raw
    digest = hashlib.sha256(key).hexdigest()[:10]
    return f'{game}:{safe_token(script.lower())}:{safe_token(locator)}:{digest}'


def make_standard_row(game: str, script: str, locator: str, source: str,
                      raw: bytes, *, line: int, byte_offset: int | str = '',
                      speaker: str = '', notes: str = '') -> dict:
    return {
        'id': stable_row_id(game, script, locator, raw),
        'game': game,
        'script': script,
        'locator': locator,
        'source': source,
        'speaker': speaker,
        'notes': notes,
        'line_start': line,
        'line_end': line,
        'byte_offset': byte_offset,
    }


def counter_json(counter: collections.Counter) -> dict[str, int]:
    return {str(key): counter[key] for key in sorted(counter, key=str)}


def text_stats(rows: Sequence[dict]) -> dict:
    return {
        'rows': len(rows),
        'characters': sum(len(row['source']) for row in rows),
        'scripts': len({row['script'] for row in rows}),
    }


# ---------------------------------------------------------------------------
# Comic Party shared display-string markup (1999 and DCE)

COMIC_GLYPHS = {
    '\ue000': 'longdash',
    '\ue001': 'note',
    '\ue002': 'heart',
    '\ue003': 'wavedash',
    '\ue004': 'sweat',
}


def normalize_comic_markup(text: str) -> tuple[str, collections.Counter]:
    """Normalize the verified DCE markup channel and the matching 1999 subset.

    The engine consumes ordinary display text as CP932 double-byte units.  In
    retail data printable ASCII is therefore a markup channel rather than
    literal Latin text.  Uppercase command letters behave like lowercase in the
    verified DCE paths.
    """
    out: list[str] = []
    stats: collections.Counter = collections.Counter()
    i = 0
    while i < len(text):
        ch = text[i]
        if ch in COMIC_GLYPHS:
            token = '{glyph:' + COMIC_GLYPHS[ch] + '}'
            out.append(token)
            stats[token] += 1
            i += 1
            continue
        if ch == '%' and i + 2 < len(text) and text[i + 1] in 'fF' and text[i + 2].isdigit():
            token = '{var:f' + text[i + 2] + '}'
            out.append(token)
            stats[token] += 1
            i += 3
            continue
        lower = ch.lower()
        if lower in ('r', 'l', 'n', 's', 'k', 'q') and ord(ch) < 128:
            token = {
                'r': '{br}',
                'l': '{size:large}',
                'n': '{size:normal}',
                's': '{size:small}',
                'k': '{ctrl:k}',
                'q': '{ctrl:q}',
            }[lower]
            out.append(token)
            stats[token] += 1
            i += 1
            continue
        if lower == 'w' and ord(ch) < 128:
            end = i + 1
            while end < len(text) and text[end].isdigit() and ord(text[end]) < 128:
                end += 1
            if end > i + 1:
                digits = text[i + 1:end]
                token = '{wait:' + digits + '}'
                out.append(token)
                stats[token] += 1
                i = end
                continue
            out.append('{ctrl:w}')
            stats['{ctrl:w}'] += 1
            i += 1
            continue
        if lower in ('b', 'c') and ord(ch) < 128:
            end = i + 1
            while end < len(text) and text[end].isdigit() and ord(text[end]) < 128:
                end += 1
            suffix = text[i + 1:end]
            token = '{ctrl:' + lower + suffix + '}'
            out.append(token)
            stats[token] += 1
            i = end
            continue
        if ch == '"':
            out.append('{ctrl:22}')
            stats['{ctrl:22}'] += 1
            i += 1
            continue
        if ord(ch) < 128 and ch not in '\t\n\r':
            stats['literal-ascii'] += 1
        out.append(ch)
        i += 1
    return ''.join(out), stats


# ---------------------------------------------------------------------------
# Routes SDT inline markup

ROUTES_ESCAPED_CHARS = set('^~<>|\\')


def _routes_plain(text: str) -> str:
    # Retail Routes uses caret as an explicit spacing glyph and tilde as an
    # ASCII-comma substitute in Latin text.  Render those substitutions for
    # translators; exact bytes remain available in engine-rows.jsonl.
    return text.replace('^', ' ').replace('~', ',')


def _routes_find_unescaped(text: str, target: str, start: int = 0) -> int:
    position = start
    while position < len(text):
        if text[position] == '\\':
            position += 2
            continue
        if text[position] == target:
            return position
        position += 1
    return -1


def _routes_unescape_plain(text: str) -> str:
    out: list[str] = []
    position = 0
    while position < len(text):
        if (text[position] == '\\' and position + 1 < len(text)
                and text[position + 1] in ROUTES_ESCAPED_CHARS):
            out.append(text[position + 1])
            position += 2
            continue
        out.append(_routes_plain(text[position]))
        position += 1
    return ''.join(out)


def _routes_tag_start(text: str, position: int) -> tuple[str, str, int] | None:
    """Return (kind, label, body_start) for a Routes angle markup opening."""
    if position >= len(text) or text[position] != '<':
        return None
    if text.startswith('<R', position):
        end = _routes_find_unescaped(text, '>', position + 2)
        if end >= 0:
            content = text[position + 2:end]
            if _routes_find_unescaped(content, '|') >= 0:
                return ('ruby', content, end + 1)
    match = re.match(r'<([A-Za-z]+[0-9]*)', text[position:])
    if match:
        label = match.group(1)
        return ('tag', label, position + 1 + len(label))
    return None


def _routes_find_tag_close(text: str, body_start: int) -> int:
    """Find the closing angle for a Routes display tag, honoring nested tags.

    Routes does not use XML-style named closing tags.  A display tag is opened
    as ``<S3`` or similar and closed by the next matching ``>``; wait/ruby tags
    can occur inside its content.  Counting nested openings is therefore
    necessary even though most story rows only nest waits.  Backslash-escaped
    angles are literal text and never close a tag.
    """
    depth = 1
    position = body_start
    while position < len(text):
        if text[position] == '\\':
            position += 2
            continue
        if text[position] == '<' and _routes_tag_start(text, position) is not None:
            depth += 1
            position += 1
            continue
        if text[position] == '>':
            depth -= 1
            if depth == 0:
                return position
        position += 1
    return -1


def routes_raw_control_counts(text: str) -> collections.Counter:
    """Count unescaped Routes \\k/\\n controls in raw decoded text."""
    counts: collections.Counter = collections.Counter()
    position = 0
    while position < len(text):
        if text[position] != '\\':
            position += 1
            continue
        if position + 1 >= len(text):
            break
        following = text[position + 1]
        if following in ROUTES_ESCAPED_CHARS:
            position += 2
            continue
        if following == 'k':
            counts['{keywait}'] += 1
        elif following == 'n':
            counts['{br}'] += 1
        position += 2
    return counts


def normalize_routes_markup(text: str, _depth: int = 0) -> tuple[str, collections.Counter]:
    stats: collections.Counter = collections.Counter()
    if _depth > 12:
        stats['nested-markup-overflow'] += 1
        return _routes_plain(text), stats
    out: list[str] = []
    plain_start = 0
    position = 0

    def flush_plain(end: int) -> None:
        if end > plain_start:
            out.append(_routes_plain(text[plain_start:end]))

    while position < len(text):
        if text.startswith('\\k', position):
            flush_plain(position)
            out.append('{keywait}')
            stats['{keywait}'] += 1
            position += 2
            plain_start = position
            continue
        if text.startswith('\\n', position):
            flush_plain(position)
            out.append('{br}')
            stats['{br}'] += 1
            position += 2
            plain_start = position
            continue
        if (text[position] == '\\' and position + 1 < len(text)
                and text[position + 1] in ROUTES_ESCAPED_CHARS):
            flush_plain(position)
            out.append(text[position + 1])
            stats['{escape}'] += 1
            position += 2
            plain_start = position
            continue

        opening = _routes_tag_start(text, position)
        if opening is None:
            position += 1
            continue
        kind, label, content_start = opening
        if kind == 'ruby':
            # _routes_tag_start already validated the unescaped bar and closing
            # bracket.  Escape processing matters in dev/system strings that
            # intentionally print literal angle brackets or backslashes.
            raw_end = content_start - 1
            content = text[position + 2:raw_end]
            split_at = _routes_find_unescaped(content, '|')
            base = content[:split_at]
            reading = content[split_at + 1:]
            flush_plain(position)
            out.append('{ruby:' + _routes_unescape_plain(base) + '|' + _routes_unescape_plain(reading) + '}')
            stats['{ruby}'] += 1
            position = content_start
            plain_start = position
            continue

        close = _routes_find_tag_close(text, content_start)
        if close < 0:
            position += 1
            continue
        flush_plain(position)
        body = text[content_start:close]
        wait_match = re.fullmatch(r'[Ww]([0-9]+)', label)
        if wait_match and not body:
            out.append('{wait:' + wait_match.group(1) + '}')
            stats['{wait}'] += 1
        else:
            normalized_label = label.upper()
            out.append('{tag:' + normalized_label + '}')
            stats['{tag:' + normalized_label + '}'] += 1
            if body:
                inner, inner_stats = normalize_routes_markup(body, _depth + 1)
                out.append(inner)
                stats.update(inner_stats)
            out.append('{/tag}')
            stats['{/tag}'] += 1
        position = close + 1
        plain_start = position

    flush_plain(len(text))
    return ''.join(out), stats


# ---------------------------------------------------------------------------
# To Heart renewal LVNS message decoding

# Empirically validated argument-count table used by the original extraction
# proof.  It covers the complete byte domain so embedded scene commands can be
# stepped over accurately while visible glyph pairs are decoded.
TOHEART_ARGS = (
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 0, 1,
    1, 1, 1, 3, 2, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 1, 1, 0, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 0,
    1, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    1, 0, 2, 0, 1, 1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 1, 1, 1, 1, 0, 1, 2, 0, 1, 3, 3, 3,
    3, 3, 3, 3, 6, 9, 9, 0, 2, 0, 0, 0, 2, 0, 2, 1,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 1, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0,
)
if len(TOHEART_ARGS) != 256:  # pragma: no cover - import-time invariant
    raise RuntimeError('To Heart control argument table must contain 256 entries')

TOHEART_NAME_FORMS = ('family', 'given', 'nickname', 'given-hira', 'given-kana')
TOHEART_NAME_DEFAULTS = {
    'family': '藤田',
    'given': '浩之',
    'nickname': 'ヒロ',
    'given-hira': 'ひろゆき',
    'given-kana': 'ヒロユキ',
}
TOHEART_NAME_CODES: dict[int, tuple[int, int]] = {}
for _slot in range(5):
    for _position in range(6):
        TOHEART_NAME_CODES[0xD1 + _slot * 7 + _position] = (_slot, _position)


def load_toheart_font_table(path: Path | None = None) -> tuple[str, ...]:
    if path is None:
        path = Path(__file__).resolve().parent / 'data' / 'toheart-thfont.tbl'
    raw = path.read_bytes().rstrip(b'\r\n')
    if len(raw) % 2:
        raw = raw[:-1]
    glyphs: list[str] = []
    for offset in range(0, len(raw), 2):
        try:
            glyphs.append(raw[offset:offset + 2].decode('euc_jp'))
        except UnicodeDecodeError:
            glyphs.append('�')
    return tuple(glyphs)


def toheart_glyph(code: int, font_table: Sequence[str]) -> str:
    if code == 0x1FFF:
        return ''
    if 0 <= code < len(font_table):
        return font_table[code]
    return '{glyph:missing-' + format(code, '04x') + '}'


def _toheart_name_tokens(run: Sequence[int]) -> tuple[list[str], list[dict]]:
    pieces: list[str] = []
    metadata: list[dict] = []
    index = 0
    while index < len(run):
        slot, position = TOHEART_NAME_CODES[run[index]]
        end = index + 1
        positions = [position]
        while end < len(run) and TOHEART_NAME_CODES[run[end]][0] == slot:
            positions.append(TOHEART_NAME_CODES[run[end]][1])
            end += 1
        form = TOHEART_NAME_FORMS[slot]
        if positions == list(range(6)):
            pieces.append('{name:' + form + '}')
            kind = 'name'
        elif positions == list(range(positions[0], positions[0] + len(positions))):
            if len(positions) == 1:
                pieces.append('{namepart:' + form + ':' + str(positions[0]) + '}')
            else:
                pieces.append('{namepart:' + form + ':' + str(positions[0]) + '-' + str(positions[-1]) + '}')
            kind = 'namepart'
        else:
            for single in positions:
                pieces.append('{namepart:' + form + ':' + str(single) + '}')
            kind = 'namepart-split'
        metadata.append({'form': form, 'slot': slot, 'positions': positions, 'kind': kind,
                         'codes': [format(value, '02x') for value in run[index:end]]})
        index = end
    return pieces, metadata


def decode_toheart_message(message: bytes, font_table: Sequence[str]) -> dict:
    """Decode one LVNS message entry into clean translator-facing text.

    Non-text scene commands (music, backgrounds, portraits, effects, branches)
    are deliberately omitted from ``source`` because they are not language
    content.  They remain in exact order in the ``controls`` metadata.
    """
    position = 0
    output: list[str] = []
    visible: list[str] = []
    controls: list[dict] = []
    names: list[dict] = []
    stats: collections.Counter = collections.Counter()
    end_clean = False
    truncated = False

    while position < len(message):
        control_offset = position
        value = message[position]
        position += 1
        if value == 0xAF:
            end_clean = True
            break
        if value < 0x20:
            if position >= len(message):
                truncated = True
                break
            code = (value << 8) | message[position]
            position += 1
            glyph = toheart_glyph(code, font_table)
            if glyph:
                output.append(glyph)
                visible.append(glyph)
                if glyph.startswith('{glyph:missing-'):
                    stats['missing-glyph'] += 1
            continue
        if value in TOHEART_NAME_CODES:
            run = [value]
            while position < len(message) and message[position] in TOHEART_NAME_CODES:
                run.append(message[position])
                position += 1
            pieces, metadata = _toheart_name_tokens(run)
            output.extend(pieces)
            visible.extend(pieces)
            names.extend(metadata)
            stats['name-sequence'] += 1
            continue

        argument_count = TOHEART_ARGS[value]
        arguments = message[position:position + argument_count]
        if len(arguments) < argument_count:
            truncated = True
            break
        position += argument_count
        controls.append({
            'offset': control_offset,
            'opcode': format(value, '02x'),
            'args_hex': arguments.hex(),
        })

        if value == 0xB0:
            output.append('{br}')
            stats['{br}'] += 1
        elif value == 0xB2:
            output.append('{keywait}')
            stats['{keywait}'] += 1
        elif value == 0xB3:
            output.append('{page}')
            stats['{page}'] += 1
        elif value == 0xB7 and arguments:
            output.append('{wait:' + str(arguments[0]) + '}')
            stats['{wait}'] += 1
        elif value == 0xB6 and arguments:
            output.append('{speed:' + str(arguments[0]) + '}')
            stats['{speed}'] += 1
        elif value == 0xB9 and arguments:
            output.append('{xoffset:' + str(arguments[0]) + '}')
            stats['{xoffset}'] += 1
        elif value in (0xB1, 0xB4, 0xB5, 0xB8, 0xBA):
            # Inline text-region controls whose exact semantics are not all
            # proven.  Keep them visible but clearly marked as controls.
            token = '{ctrl:' + format(value, '02x')
            if arguments:
                token += ':' + arguments.hex()
            token += '}'
            output.append(token)
            stats['{ctrl:' + format(value, '02x') + '}'] += 1
        # All other controls are scene/script operations, not language content.

    if end_clean and position < len(message) and any(byte not in (0, 0xFE) for byte in message[position:]):
        truncated = True
    return {
        'source': ''.join(output),
        'visible': ''.join(visible),
        'controls': controls,
        'names': names,
        'stats': stats,
        'end_clean': end_clean,
        'truncated': truncated,
        'consumed': position,
    }


# ---------------------------------------------------------------------------
# Game extractors


def extract_comic99(archive_path: Path) -> tuple[list[dict], list[dict], dict]:
    game = 'comic-party-1999'
    archive_bytes = archive_path.read_bytes()
    archive = ll.parse_pak1v2(archive_bytes)
    rows: list[dict] = []
    engine_rows: list[dict] = []
    token_stats: collections.Counter = collections.Counter()
    script_inventory: dict[str, dict] = {}
    skipped_empty = 0

    for entry in archive.entries:
        if not entry.name.lower().endswith('.mes'):
            continue
        payload = ll.extract_pak1v2_member(archive_bytes, entry)
        document = ll.parse_mes(payload)
        script = Path(entry.name).stem.lower()
        script_count = 0
        for row_index, raw_row in enumerate(document.rows):
            raw_text = ll.mes_row_text(raw_row)
            if not raw_text.strip():
                skipped_empty += 1
                continue
            normalized, stats = normalize_comic_markup(raw_text)
            token_stats.update(stats)
            locator = f'row:{row_index}'
            row = make_standard_row(game, script, locator, normalized, raw_row,
                                    line=script_count + 1, byte_offset=document.offsets[row_index],
                                    notes='kind:message')
            rows.append(row)
            script_count += 1
            first_nul = raw_row.find(b'\0')
            tail = raw_row[first_nul + 1:] if first_nul >= 0 else b''
            voice_match = re.search(rb'[A-Za-z0-9_-]+\.wav', tail, re.IGNORECASE)
            metadata = document.metadata[row_index * 8:(row_index + 1) * 8]
            engine_rows.append({
                'id': row['id'], 'game': game, 'script': script, 'kind': 'message',
                'locator': locator, 'raw_text': raw_text, 'source': normalized,
                'raw_hex': raw_row.hex(),
                'engine': {
                    'archive': 'event.pak', 'member': entry.name, 'container': 'mes',
                    'row_index': row_index, 'row_offset': document.offsets[row_index],
                    'metadata_hex': metadata.hex(),
                    'voice_file': voice_match.group(0).decode('ascii') if voice_match else '',
                    'tail_hex': tail.hex(),
                },
            })
        script_inventory[script] = {
            'member': entry.name, 'mes_rows': document.count,
            'production_rows': script_count, 'sha256': sha256_bytes(payload),
        }

    report = {
        'format': 'leaflegacy-extraction-report-v1',
        'game': game, 'archive_format': 'PAK1-v2', 'container_format': 'MES',
        'source_archive_sha256': sha256_bytes(archive_bytes),
        'scripts_total': len(script_inventory), 'rows': len(rows),
        'characters': sum(len(row['source']) for row in rows),
        'skipped_empty_rows': skipped_empty,
        'token_counts': counter_json(token_stats),
        'script_inventory': script_inventory,
    }
    return rows, engine_rows, report


def extract_comicdce(script_archive_path: Path) -> tuple[list[dict], list[dict], dict]:
    game = 'comic-party-dce'
    archive_bytes = script_archive_path.read_bytes()
    archive = ll.parse_ar10(archive_bytes)
    rows: list[dict] = []
    engine_rows: list[dict] = []
    token_stats: collections.Counter = collections.Counter()
    script_inventory: dict[str, dict] = {}
    errors: list[dict] = []

    for entry in archive.entries:
        script = Path(entry.name).stem.lower()
        try:
            payload = ll.extract_ar10_member(archive_bytes, archive.archive_key, entry)
            document = ll.parse_spt(payload)
        except Exception as exc:
            errors.append({'member': entry.name, 'error': repr(exc)})
            continue
        script_count = 0
        text_records = 0
        choice_records = 0
        for segment_index, segment in enumerate(document.segments):
            for record_index, record in enumerate(segment.records):
                if record.opcode in ll.SPT_TEXT_OPS and record.strings:
                    text_records += 1
                    string = record.strings[0]
                    raw_text = string.data.decode('cp932', 'replace')
                    normalized, stats = normalize_comic_markup(raw_text)
                    token_stats.update(stats)
                    locator = f'segment:{segment_index}/record:{record_index}/word:{record.start_word}'
                    row = make_standard_row(game, script, locator, normalized, string.data,
                                            line=script_count + 1, byte_offset=record.start_word * 4,
                                            notes='kind:message')
                    rows.append(row)
                    script_count += 1
                    engine_rows.append({
                        'id': row['id'], 'game': game, 'script': script, 'kind': 'message',
                        'locator': locator, 'raw_text': raw_text, 'source': normalized,
                        'raw_hex': string.data.hex(),
                        'engine': {
                            'archive': 'SCRIPT.AR1', 'member': entry.name, 'container': 'spt',
                            'segment': segment_index, 'record': record_index,
                            'opcode': record.opcode, 'start_word': record.start_word,
                            'end_word': record.end_word, 'trailing_words': list(record.args),
                            'padding_hex': string.padding.hex(),
                        },
                    })
                elif record.opcode == ll.SPT_CHOICE_OP:
                    choice_records += 1
                    for choice_index, string in enumerate(record.strings):
                        raw_text = string.data.decode('cp932', 'replace')
                        normalized, stats = normalize_comic_markup(raw_text)
                        token_stats.update(stats)
                        locator = f'segment:{segment_index}/record:{record_index}/choice:{choice_index}'
                        row = make_standard_row(game, script, locator, normalized, string.data,
                                                line=script_count + 1, byte_offset=record.start_word * 4,
                                                notes='kind:choice')
                        rows.append(row)
                        script_count += 1
                        engine_rows.append({
                            'id': row['id'], 'game': game, 'script': script, 'kind': 'choice',
                            'locator': locator, 'raw_text': raw_text, 'source': normalized,
                            'raw_hex': string.data.hex(),
                            'engine': {
                                'archive': 'SCRIPT.AR1', 'member': entry.name, 'container': 'spt',
                                'segment': segment_index, 'record': record_index,
                                'opcode': record.opcode, 'choice_index': choice_index,
                                'choice_count': record.choice_count,
                                'start_word': record.start_word, 'end_word': record.end_word,
                                'padding_hex': string.padding.hex(),
                            },
                        })
        script_inventory[script] = {
            'member': entry.name, 'segments': len(document.segments),
            'entries': len(document.entries), 'text_records': text_records,
            'choice_records': choice_records, 'production_rows': script_count,
            'sha256': sha256_bytes(payload),
        }

    report = {
        'format': 'leaflegacy-extraction-report-v1',
        'game': game, 'archive_format': 'AR10', 'container_format': 'SPT',
        'source_archive_sha256': sha256_bytes(archive_bytes),
        'archive_key': archive.archive_key,
        'scripts_total': len(archive.entries), 'scripts_parsed': len(script_inventory),
        'rows': len(rows), 'characters': sum(len(row['source']) for row in rows),
        'token_counts': counter_json(token_stats), 'errors': errors,
        'script_inventory': script_inventory,
    }
    return rows, engine_rows, report


def normalize_kusari_markup(text: str, _depth: int = 0) -> tuple[str, collections.Counter]:
    """Normalize Kusari-generation SDT inline markup for translators.

    Kusari shares the Routes engine family's backslash controls (\\k keywait,
    \\n line break), ruby `<Rbase|reading>`, and scoped display tags, but adds
    one generation-defining construct retail Routes never uses: the `<Nname>`
    speaker plate. Per the GPL Kusari msgWnd.cpp evidence the tag consumes
    the enclosed name into a separate name plate — it is NOT inline prose —
    so the normalizer lifts it into a structured `{name:...}` token at the
    head of the row instead of treating it as scoped text. A message can carry
    at most one leading speaker plate in practice.
    """
    stats: collections.Counter = collections.Counter()
    speaker = ''

    def strip_speaker(segment: str) -> str:
        nonlocal speaker
        pos = 0
        out: list[str] = []
        while pos < len(segment):
            if segment.startswith('<N', pos) or segment.startswith('<n', pos):
                end = _routes_find_unescaped(segment, '>', pos + 2)
                if end >= 0:
                    speaker = segment[pos + 2:end]
                    stats['{name}'] += 1
                    pos = end + 1
                    continue
            out.append(segment[pos])
            pos += 1
        return ''.join(out)

    lifted = strip_speaker(text) if ('<N' in text or '<n' in text) else text
    normalized, inner_stats = normalize_routes_markup(lifted, _depth)
    stats.update(inner_stats)
    if speaker:
        normalized = '{speaker:' + speaker + '}' + normalized
    return normalized, stats


def extract_kusari(archive_path: Path) -> tuple[list[dict], list[dict], dict]:
    game = 'kusari'
    archive_bytes = archive_path.read_bytes()
    archive = ll.parse_lac_inner(archive_bytes)
    rows: list[dict] = []
    engine_rows: list[dict] = []
    token_stats: collections.Counter = collections.Counter()
    opcode_counts: collections.Counter = collections.Counter()
    script_inventory: dict[str, dict] = {}
    errors: list[dict] = []

    for entry in archive.entries:
        if '.sdt' not in entry.name.lower():
            continue
        member_clean = entry.name[:entry.name.lower().index('.sdt') + 4]
        script = Path(member_clean).stem.lower()
        try:
            payload = ll.extract_lac_member(archive_bytes, entry)
            document = ll.parse_sdt(payload, 'kusari')
        except Exception as exc:
            errors.append({'member': member_clean, 'error': repr(exc)})
            continue
        script_count = 0
        text_rows = ll.sdt_text_rows(document, 'kusari')
        continuation_state = 'initial'
        for text_index, text_row in enumerate(text_rows):
            name = str(text_row['name'])
            opcode_counts[name] += 1
            if name.startswith('ESC_SETMESSAGE'):
                kind = 'message'
                continuation_state = f'group:{text_row["offset"]:x}'
            elif name.startswith('ESC_ADDMESSAGE'):
                kind = 'message-continuation'
            elif name == 'ESC_SETSELECTMES':
                kind = 'choice'
                continuation_state = 'initial'
            else:
                kind = 'system-text'
                continuation_state = 'initial'
            for string_index, raw_text in enumerate(text_row['strings']):
                normalized, stats = normalize_kusari_markup(str(raw_text))
                token_stats.update(stats)
                locator = f'instruction:{text_row["offset"]}'
                if len(text_row['strings']) > 1:
                    locator += f'/string:{string_index}'
                raw_hexes = text_row.get('string_raw_hex', [])
                raw_hex = raw_hexes[string_index] if string_index < len(raw_hexes) else ''
                raw_bytes = bytes.fromhex(raw_hex) if raw_hex else str(raw_text).encode('cp932', 'replace')
                row = make_standard_row(game, script, locator, normalized, raw_bytes,
                                        line=script_count + 1, byte_offset=text_row['offset'],
                                        notes='kind:' + kind)
                rows.append(row)
                script_count += 1
                engine_rows.append({
                    'id': row['id'], 'game': game, 'script': script, 'kind': kind,
                    'locator': locator, 'raw_text': raw_text, 'source': normalized,
                    'raw_hex': raw_bytes.hex(),
                    'engine': {
                        'archive': 'SCRIPT.PAK', 'member': member_clean, 'container': 'sdt',
                        'instruction_offset': text_row['offset'], 'opcode': text_row['opcode'],
                        'opcode_name': name, 'string_index': string_index,
                        'continuation_group': continuation_state if kind == 'message-continuation' else '',
                        'params': text_row['params'],
                    },
                })
        script_inventory[script] = {
            'member': member_clean, 'instructions': len(document.instructions),
            'text_instructions': len(text_rows), 'production_rows': script_count,
            'sha256': sha256_bytes(payload),
        }

    report = {
        'format': 'leaflegacy-extraction-report-v1',
        'game': game, 'archive_format': 'LAC-inner', 'container_format': 'SDT/Escript',
        'sdt_profile': 'kusari',
        'source_archive_sha256': sha256_bytes(archive_bytes),
        'scripts_total': len(archive.entries), 'scripts_parsed': sum(1 for value in script_inventory.values() if 'sha256' in value),
        'zero_length_sentinels': sum(1 for value in script_inventory.values() if value.get('sentinel_zero_length')),
        'rows': len(rows), 'characters': sum(len(row['source']) for row in rows),
        'opcode_counts': counter_json(opcode_counts),
        'token_counts': counter_json(token_stats), 'errors': errors,
        'script_inventory': script_inventory,
    }
    return rows, engine_rows, report


def extract_routes(archive_path: Path) -> tuple[list[dict], list[dict], dict]:
    game = 'routes'
    archive_bytes = archive_path.read_bytes()
    archive = ll.parse_kcapv2(archive_bytes)
    rows: list[dict] = []
    engine_rows: list[dict] = []
    token_stats: collections.Counter = collections.Counter()
    opcode_counts: collections.Counter = collections.Counter()
    script_inventory: dict[str, dict] = {}
    errors: list[dict] = []

    for entry in archive.entries:
        if not entry.name.lower().endswith('.sdt'):
            continue
        script = Path(entry.name).stem.lower()
        if not entry.size:
            script_inventory[script] = {
                'member': entry.name, 'sentinel_zero_length': True,
                'production_rows': 0,
            }
            continue
        try:
            payload = ll.extract_kcapv2_member(archive_bytes, entry)
            document = ll.parse_sdt(payload)
        except Exception as exc:
            errors.append({'member': entry.name, 'error': repr(exc)})
            continue
        script_count = 0
        text_rows = ll.sdt_text_rows(document)
        continuation_state = 'initial'
        for text_index, text_row in enumerate(text_rows):
            name = str(text_row['name'])
            opcode_counts[name] += 1
            if name.startswith('ESC_SETMESSAGE'):
                kind = 'message'
                continuation_state = f'group:{text_row["offset"]:x}'
            elif name.startswith('ESC_ADDMESSAGE'):
                kind = 'message-continuation'
            elif name == 'ESC_SETSELECTMES':
                kind = 'choice'
                continuation_state = 'initial'
            else:
                kind = 'system-text'
                continuation_state = 'initial'
            for string_index, raw_text in enumerate(text_row['strings']):
                normalized, stats = normalize_routes_markup(str(raw_text))
                token_stats.update(stats)
                locator = f'instruction:{text_row["offset"]}'
                if len(text_row['strings']) > 1:
                    locator += f'/string:{string_index}'
                raw_hexes = text_row.get('string_raw_hex', [])
                raw_hex = raw_hexes[string_index] if string_index < len(raw_hexes) else ''
                raw_bytes = bytes.fromhex(raw_hex) if raw_hex else str(raw_text).encode('cp932', 'replace')
                row = make_standard_row(game, script, locator, normalized, raw_bytes,
                                        line=script_count + 1, byte_offset=text_row['offset'],
                                        notes='kind:' + kind)
                rows.append(row)
                script_count += 1
                engine_rows.append({
                    'id': row['id'], 'game': game, 'script': script, 'kind': kind,
                    'locator': locator, 'raw_text': raw_text, 'source': normalized,
                    'raw_hex': raw_bytes.hex(),
                    'engine': {
                        'archive': 'SDT.PAK', 'member': entry.name, 'container': 'sdt',
                        'instruction_offset': text_row['offset'], 'opcode': text_row['opcode'],
                        'opcode_name': name, 'string_index': string_index,
                        'continuation_group': continuation_state if kind == 'message-continuation' else '',
                        'params': text_row['params'],
                    },
                })
        script_inventory[script] = {
            'member': entry.name, 'instructions': len(document.instructions),
            'text_instructions': len(text_rows), 'production_rows': script_count,
            'sha256': sha256_bytes(payload),
        }

    report = {
        'format': 'leaflegacy-extraction-report-v1',
        'game': game, 'archive_format': 'KCAPv2', 'container_format': 'SDT/Escript',
        'source_archive_sha256': sha256_bytes(archive_bytes),
        'scripts_total': len(archive.entries), 'scripts_parsed': sum(1 for value in script_inventory.values() if 'sha256' in value),
        'zero_length_sentinels': sum(1 for value in script_inventory.values() if value.get('sentinel_zero_length')),
        'rows': len(rows), 'characters': sum(len(row['source']) for row in rows),
        'opcode_counts': counter_json(opcode_counts),
        'token_counts': counter_json(token_stats), 'errors': errors,
        'script_inventory': script_inventory,
    }
    return rows, engine_rows, report


def extract_toheart(archive_path: Path) -> tuple[list[dict], list[dict], dict]:
    game = 'toheart-renewal'
    archive_bytes = archive_path.read_bytes()
    archive = ll.parse_leafpack(archive_bytes)
    font_table = load_toheart_font_table()
    rows: list[dict] = []
    engine_rows: list[dict] = []
    token_stats: collections.Counter = collections.Counter()
    control_counts: collections.Counter = collections.Counter()
    script_inventory: dict[str, dict] = {}
    skipped_empty = 0
    skipped_placeholders = 0

    for entry in archive.entries:
        if not entry.name.lower().endswith('.scn'):
            continue
        script = Path(entry.name).stem.lower()
        payload = ll.extract_leafpack_member(archive_bytes, entry)
        try:
            blocks = ll.parse_scn_container(payload)
        except Exception as exc:
            script_inventory[script] = {'member': entry.name, 'error': repr(exc), 'production_rows': 0}
            continue
        if len(blocks) < 2:
            skipped_placeholders += 1
            script_inventory[script] = {
                'member': entry.name, 'placeholder_or_system': True,
                'blocks': len(blocks), 'production_rows': 0,
                'sha256': sha256_bytes(payload),
            }
            continue
        event_entries = ll.split_indexed_block(blocks[0].plaintext)
        message_entries = ll.split_indexed_block(blocks[1].plaintext)
        script_count = 0
        truncated = 0
        for message_index, message in enumerate(message_entries):
            decoded = decode_toheart_message(message, font_table)
            token_stats.update(decoded['stats'])
            truncated += bool(decoded['truncated'])
            for control in decoded['controls']:
                control_counts[control['opcode']] += 1
            if not decoded['visible'].strip():
                skipped_empty += 1
                continue
            locator = f'message:{message_index}'
            row = make_standard_row(game, script, locator, decoded['source'], message,
                                    line=script_count + 1, byte_offset='',
                                    notes='kind:message')
            rows.append(row)
            script_count += 1
            engine_rows.append({
                'id': row['id'], 'game': game, 'script': script, 'kind': 'message',
                'locator': locator, 'raw_text': decoded['visible'], 'source': decoded['source'],
                'raw_hex': message.hex(),
                'engine': {
                    'archive': 'LVNS3SCN.PAK', 'member': entry.name, 'container': 'scn',
                    'message_index': message_index, 'event_entries': len(event_entries),
                    'message_entries': len(message_entries), 'end_clean': decoded['end_clean'],
                    'truncated': decoded['truncated'], 'consumed': decoded['consumed'],
                    'controls': decoded['controls'], 'names': decoded['names'],
                },
            })
        script_inventory[script] = {
            'member': entry.name, 'blocks': len(blocks),
            'event_entries': len(event_entries), 'message_entries': len(message_entries),
            'production_rows': script_count, 'truncated_messages': truncated,
            'sha256': sha256_bytes(payload),
        }

    report = {
        'format': 'leaflegacy-extraction-report-v1',
        'game': game, 'archive_format': 'keyed LEAFPACK', 'container_format': 'SCN/LVNS3',
        'source_archive_sha256': sha256_bytes(archive_bytes),
        'font_table_sha256': sha256_file(Path(__file__).resolve().parent / 'data' / 'toheart-thfont.tbl'),
        'name_defaults': TOHEART_NAME_DEFAULTS,
        'scripts_total': sum(1 for entry in archive.entries if entry.name.lower().endswith('.scn')),
        'scripts_parsed': sum(1 for value in script_inventory.values() if 'sha256' in value and not value.get('placeholder_or_system')),
        'placeholder_scripts': skipped_placeholders,
        'rows': len(rows), 'characters': sum(len(row['source']) for row in rows),
        'skipped_empty_messages': skipped_empty,
        'token_counts': counter_json(token_stats),
        'control_counts': counter_json(control_counts),
        'script_inventory': script_inventory,
    }
    return rows, engine_rows, report


# ---------------------------------------------------------------------------
# Workspace initialization

GAME_CONFIGS = {
    'comic-party-1999': {
        'title': 'Comic Party (1999)',
        'archive': Path('Comic Party/installed-voice/Group1/event.pak'),
        'copy': [('event.pak', Path('Comic Party/installed-voice/Group1/event.pak'))],
        'extractor': extract_comic99,
        'archive_arg': 'archive',
        'engine_family': 'PAK1-v2/MES',
        'runtime_status': 'event/simulation VM unmapped; extraction-only',
        'scope': ('Primary story/message text from all ten .mes files. The paired eve.dat event-control '
                  'files show no plaintext string evidence, but their VM is unmapped. Small system/data '
                  'archives, executable text, and image text are not yet extraction scope.'),
    },
    'comic-party-dce': {
        'title': 'Comic Party DCE',
        'archive': Path('Comic Party Renewal/disc1/BIN/SCRIPT.AR1'),
        'copy': [
            ('SCRIPT.AR1', Path('Comic Party Renewal/disc1/BIN/SCRIPT.AR1')),
            ('EVENTF~1.TBL', Path('Comic Party Renewal/disc1/BIN/EVENTF~1.TBL')),
            ('EVENTL~1.TBL', Path('Comic Party Renewal/disc1/BIN/EVENTL~1.TBL')),
            ('ALWAYS.EVS', Path('Comic Party Renewal/disc1/BIN/ALWAYS.EVS')),
            ('COMIPA.EVS', Path('Comic Party Renewal/disc1/BIN/COMIPA.EVS')),
            ('C_MOVE.EVS', Path('Comic Party Renewal/disc1/BIN/C_MOVE.EVS')),
            ('H_MOVE.EVS', Path('Comic Party Renewal/disc1/BIN/H_MOVE.EVS')),
            ('H_TEL.EVS', Path('Comic Party Renewal/disc1/BIN/H_TEL.EVS')),
            ('TYPING.TXT', Path('Comic Party Renewal/disc1/BIN/TYPING.TXT')),
        ],
        'extractor': extract_comicdce,
        'archive_arg': 'archive',
        'engine_family': 'AR10/SPT + EVS',
        'runtime_status': 'SPT text extraction strong; EVS and opcode semantics unmapped',
        'scope': ('Main story/display strings from SCRIPT.AR1, including individual choice strings. '
                  'TYPING.TXT is copied as reference but intentionally excluded from production rows because '
                  'the typing minigame needs an adaptation/design decision rather than literal translation. '
                  'EVS event files, executable text, and image text are not yet extraction scope.'),
    },
    'kusari': {
        'title': 'Kusari',
        # Kusari ships its scripts inside disc1Data.LAC in the retail ISO; the
        # owner-local extracted inner SCRIPT.PAK (LAC format) lives in the
        # repo workspace tree rather than under game-sources, so this config
        # uses a repo-relative archive path resolved in extract_game.
        'archive': Path('workspace/disc-images/kusari/extracted/SCRIPT.PAK'),
        'archive_relative_to': 'repo',
        'copy': [],
        'extractor': extract_kusari,
        'archive_arg': 'archive',
        'engine_family': 'LAC-inner/SDT Escript (kusari opcode profile)',
        'runtime_status': 'opcode table recovered and parse-exact; runtime execution not implemented',
        'scope': ('All text-bearing SDT instructions in the retail script archive, including story, choices, '
                  'and system text. Speaker plates (`<N` markup) are lifted to structured {name:...} tokens. '
                  'Image text, item-system text, and executable/system text are not yet extraction scope.'),
    },
    'routes': {
        'title': 'Routes DVD',
        'archive': Path('Routes DVD/disc1/INSTALL/SDT.PAK'),
        'copy': [('SDT.PAK', Path('Routes DVD/disc1/INSTALL/SDT.PAK'))],
        'extractor': extract_routes,
        'archive_arg': 'archive',
        'engine_family': 'retail KCAPv2/SDT Escript',
        'runtime_status': 'strongest script semantics; runtime not implemented',
        'scope': ('All text-bearing SDT instructions in the retail script archive, including story, choices, '
                  'system text, and developer/debug documentation scripts. Image text and executable/system '
                  'text are not yet extraction scope.'),
    },
    'toheart-renewal': {
        'title': 'To Heart renewal',
        'archive': Path('ToHeart Renewal/disc1/INSTALL/LVNS3SCN.PAK'),
        'copy': [('LVNS3SCN.PAK', Path('ToHeart Renewal/disc1/INSTALL/LVNS3SCN.PAK'))],
        'extractor': extract_toheart,
        'archive_arg': 'archive',
        'engine_family': 'keyed LEAFPACK/SCN LVNS3',
        'runtime_status': 'external-runtime proof exists; suite runtime not implemented',
        'scope': ('All nonempty indexed LVNS message entries. Four two-byte placeholder/system scripts contain '
                  'no translatable text. Scene/event controls are retained in engine metadata but omitted from '
                  'translator-facing prose unless they affect text layout or pacing. Image text and '
                  'executable/system text are not yet extraction scope.'),
    },
}


def source_duplication_stats(rows: Sequence[dict]) -> dict:
    counts = collections.Counter(row['source'] for row in rows)
    groups = sum(1 for count in counts.values() if count > 1)
    rows_in_groups = sum(count for count in counts.values() if count > 1)
    return {
        'unique_source_rows': len(counts),
        'duplicate_source_groups': groups,
        'rows_in_duplicate_source_groups': rows_in_groups,
        'duplicate_extra_rows': sum(count - 1 for count in counts.values() if count > 1),
    }


# ---------------------------------------------------------------------------
# Logical translation rows
#
# Overlay/reinsertion must remain keyed to physical engine rows.  Routes,
# however, uses ESC_SETMESSAGE2 followed by ESC_ADDMESSAGE2 as one appended
# message-passage compiler unit.  Presenting those physical rows as unrelated
# translation units splits sentences and dialogue exchanges at meaningless
# boundaries.  The logical row layer below is therefore a production/view
# layer only: it coalesces contiguous compiler append chains for context and
# batching while preserving every physical row ID for ingestion and runtime
# overlay lookup.


def build_logical_rows(game: str, rows: Sequence[dict], engine_rows: Sequence[dict]) -> list[dict]:
    """Build deterministic logical translation rows from physical source rows.

    The returned order is exactly the physical production order.  Each logical
    row is anchored at its first physical row, and its ID is that physical
    row's stable ID.  This intentionally avoids a second parallel identity
    scheme: re-extraction changes logical IDs exactly when the anchor source
    row changes, while runtime overlays can still address every physical
    segment independently.
    """
    if len(rows) != len(engine_rows):
        raise ValueError(f'source/engine row count mismatch while building logical rows: {len(rows)} != {len(engine_rows)}')

    logical_rows: list[dict] = []
    current: dict | None = None

    def close_current() -> None:
        nonlocal current
        if current is None:
            return
        segments = current['segments']
        row_count = len(segments)
        for index, segment in enumerate(segments, 1):
            segment['logical_index'] = index
            segment['logical_size'] = row_count
            if row_count == 1:
                segment['logical_role'] = 'single'
            elif index == 1:
                segment['logical_role'] = 'anchor'
            else:
                segment['logical_role'] = 'continuation'
        first = segments[0]
        current.update({
            'logical_id': first['id'],
            'anchor_row_id': first['id'],
            'row_ids': [segment['id'] for segment in segments],
            'locators': [segment['locator'] for segment in segments],
            'rows': [segment['row'] for segment in segments],
            'row_count': row_count,
            'source_characters': sum(len(segment['source']) for segment in segments),
            'source': '\n'.join(segment['source'] for segment in segments),
        })
        logical_rows.append(current)
        current = None

    for row_index, (row, engine_row) in enumerate(zip(rows, engine_rows), 1):
        if row['id'] != engine_row.get('id'):
            raise ValueError(f'source/engine row order mismatch at production row {row_index}')
        kind = str(engine_row.get('kind') or '')
        if not kind and str(row.get('notes', '')).startswith('kind:'):
            kind = str(row.get('notes', ''))[5:]
        # Both Routes and Kusari compile multi-part messages as a SETMESSAGE
        # anchor followed by ADDMESSAGE continuations; coalesce identically.
        sdt_append_game = game in ('routes', 'kusari')
        is_routes_anchor = sdt_append_game and kind == 'message'
        is_routes_continuation = (
            sdt_append_game
            and kind == 'message-continuation'
            and current is not None
            and current['game'] == game
            and current['script'] == row['script']
            and current['kind'] == 'message'
        )

        if is_routes_anchor or not is_routes_continuation:
            close_current()
            current = {
                'format': 'leaflegacy-logical-row-v1',
                'game': game,
                'script': row['script'],
                'kind': kind or 'message',
                'segments': [],
            }
        elif current is None:
            # Defensive fallback for malformed hand-authored input.  Real
            # extraction never produces this because SETMESSAGE precedes every
            # ADDMESSAGE chain; keep the row addressable rather than dropping
            # it silently.
            current = {
                'format': 'leaflegacy-logical-row-v1',
                'game': game,
                'script': row['script'],
                'kind': kind or 'message',
                'segments': [],
            }

        current['segments'].append({
            'row': row_index,
            'id': row['id'],
            'locator': row.get('locator', ''),
            'kind': kind or 'message',
            'source': row['source'],
        })

    close_current()

    flattened = [row_id for logical in logical_rows for row_id in logical['row_ids']]
    expected = [row['id'] for row in rows]
    if flattened != expected:
        raise ValueError('logical rows do not reproduce physical production order exactly')
    return logical_rows


def logical_summary(logical_rows: Sequence[dict], game: str = '') -> dict:
    physical_rows = sum(int(row.get('row_count', 0)) for row in logical_rows)
    multi = [row for row in logical_rows if int(row.get('row_count', 0)) > 1]
    return {
        'format': 'leaflegacy-logical-index-v1',
        'game': game,
        'logical_rows': len(logical_rows),
        'physical_rows': physical_rows,
        'multi_row_logical_rows': len(multi),
        'physical_rows_in_multi_row_logical_rows': sum(int(row.get('row_count', 0)) for row in multi),
        'max_rows_per_logical_row': max((int(row.get('row_count', 0)) for row in logical_rows), default=0),
        'max_source_characters_per_logical_row': max((int(row.get('source_characters', 0)) for row in logical_rows), default=0),
    }


def logical_segment_lookup(logical_rows: Sequence[dict] | None) -> dict[str, tuple[dict, dict]]:
    lookup: dict[str, tuple[dict, dict]] = {}
    for logical in logical_rows or []:
        for segment in logical.get('segments', []):
            lookup[str(segment['id'])] = (logical, segment)
    return lookup


def serialize_logical_rows(game: str, logical_rows: Sequence[dict]) -> list[dict]:
    """Serialize the non-identity logical-row view compactly.

    Physical-row-exact files already describe every row.  Writing another
    complete copy of all 150k+ legacy Leaf rows would duplicate tens of
    megabytes without adding information, especially for the three games whose
    logical rows are all one-to-one.  The persisted file therefore contains a
    schema/header row plus only multi-segment logical rows.  Validation
    reconstructs the complete logical mapping deterministically from
    ``source-ja.jsonl`` and ``engine-rows.jsonl`` and compares these entries
    exactly, so identity rows remain covered without being duplicated.
    """
    summary = logical_summary(logical_rows, game)
    multi_rows = [row for row in logical_rows if int(row.get('row_count', 0)) > 1]
    header = {
        'format': 'leaflegacy-logical-rows-v1',
        'game': game,
        'logical_rows': summary['logical_rows'],
        'physical_rows': summary['physical_rows'],
        'multi_row_logical_rows': summary['multi_row_logical_rows'],
        'entries': len(multi_rows),
    }
    return [header] + multi_rows


def write_batch_inputs(
    work: Path,
    rows: Sequence[dict],
    max_rows: int = 250,
    max_source_characters: int = 8000,
    logical_rows: Sequence[dict] | None = None,
) -> dict:
    """Write adaptive production batches.

    Row count alone is a poor batching unit for these engines: Comic Party rows
    are usually one visual-novel line, while To Heart/Routes rows often contain
    several keywait-separated lines.  Keep the established 250-row ceiling, but
    also cap normalized source characters so a batch remains a practical Gemini
    input/output unit.
    """
    batch_dir = work / 'batch-input'
    batch_dir.mkdir(parents=True, exist_ok=True)
    for stale in batch_dir.glob('batch-*.input.json'):
        stale.unlink()

    batches = []
    source_counts = collections.Counter(row['source'] for row in rows)
    source_occurrences: collections.Counter = collections.Counter()
    logical_lookup = logical_segment_lookup(logical_rows)
    if logical_rows is not None:
        flattened_logical = [row_id for logical in logical_rows for row_id in logical.get('row_ids', [])]
        if flattened_logical != [row['id'] for row in rows]:
            raise ValueError('logical rows do not cover physical rows in production order')

    # Logical rows are indivisible batching units.  This keeps Routes
    # SETMESSAGE/ADDMESSAGE append chains in one Gemini input even when the
    # ordinary row/character cap would otherwise split them.  Physical rows
    # remain separate output items so ingestion and overlay keys do not change.
    units: list[list[tuple[int, dict]]] = []
    current_unit_key = None
    for global_row, row in enumerate(rows, 1):
        logical_pair = logical_lookup.get(row['id'])
        unit_key = logical_pair[0]['logical_id'] if logical_pair else row['id']
        if unit_key != current_unit_key:
            units.append([])
            current_unit_key = unit_key
        units[-1].append((global_row, row))

    grouped_rows: list[list[tuple[int, dict]]] = []
    current: list[tuple[int, dict]] = []
    current_characters = 0
    for unit in units:
        unit_characters = sum(len(row['source']) for _, row in unit)
        if current and (
            len(current) + len(unit) > max_rows
            or current_characters + unit_characters > max_source_characters
        ):
            grouped_rows.append(current)
            current = []
            current_characters = 0
        current.extend(unit)
        current_characters += unit_characters
    if current:
        grouped_rows.append(current)

    for batch_index, indexed_subset in enumerate(grouped_rows, 1):
        payload = []
        batch_characters = 0
        for global_row, row in indexed_subset:
            batch_characters += len(row['source'])
            source_occurrences[row['source']] += 1
            source_key = sha256_bytes(row['source'].encode('utf-8'))[:12]
            payload_row = {
                'row': global_row,
                'id': row['id'],
                'script': row['script'],
                'locator': row.get('locator', ''),
                'line': row.get('line_start', ''),
                'speaker': row.get('speaker', ''),
                'notes': row.get('notes', ''),
                'source': row['source'],
                'source_key': source_key,
                'duplicate_count': source_counts[row['source']],
                'duplicate_ordinal': source_occurrences[row['source']],
                'en': '',
            }
            logical_pair = logical_lookup.get(row['id'])
            if logical_pair and int(logical_pair[0].get('row_count', 0)) > 1:
                logical, segment = logical_pair
                payload_row.update({
                    'logical_id': logical['logical_id'],
                    'logical_role': segment['logical_role'],
                    'logical_index': segment['logical_index'],
                    'logical_size': segment['logical_size'],
                })
                if segment['logical_index'] == 1:
                    payload_row['logical_source'] = logical['source']
            payload.append(payload_row)
        name = f'batch-{batch_index:03d}.input.json'
        (batch_dir / name).write_text(json.dumps(payload, ensure_ascii=False, indent=2) + '\n',
                                     encoding='utf-8', newline='\n')
        batch_logical_ids = []
        for _, row in indexed_subset:
            logical_pair = logical_lookup.get(row['id'])
            logical_id = logical_pair[0]['logical_id'] if logical_pair else row['id']
            if logical_id not in batch_logical_ids:
                batch_logical_ids.append(logical_id)
        batches.append({
            'batch': batch_index, 'file': 'batch-input/' + name,
            'row_start': indexed_subset[0][0], 'row_end': indexed_subset[-1][0],
            'row_count': len(indexed_subset), 'source_characters': batch_characters,
            'logical_row_count': len(batch_logical_ids),
        })
    duplication = source_duplication_stats(rows)
    logical_stats = logical_summary(logical_rows or [], '') if logical_rows is not None else {
        'logical_rows': len(rows),
        'physical_rows': len(rows),
        'multi_row_logical_rows': 0,
        'physical_rows_in_multi_row_logical_rows': 0,
        'max_rows_per_logical_row': 1 if rows else 0,
        'max_source_characters_per_logical_row': max((len(row['source']) for row in rows), default=0),
    }
    plan = {
        'format': 'leaflegacy-batch-plan-v1',
        'logical_row_model': 'leaflegacy-logical-row-v1',
        'max_rows_per_batch': max_rows,
        'max_source_characters_per_batch': max_source_characters,
        'row_count': len(rows),
        'batch_count': len(batches),
        'logical_row_count': logical_stats['logical_rows'],
        'multi_row_logical_rows': logical_stats['multi_row_logical_rows'],
        'physical_rows_in_multi_row_logical_rows': logical_stats['physical_rows_in_multi_row_logical_rows'],
        'split_logical_rows': 0,
        **duplication,
        'batches': batches,
    }
    json_dump(work / 'batch-plan.json', plan)
    return plan


def write_csv(path: Path, rows: Sequence[dict]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open('w', encoding='utf-8-sig', newline='') as fp:
        writer = csv.DictWriter(fp, fieldnames=CSV_FIELDS, extrasaction='ignore')
        writer.writeheader()
        writer.writerows(rows)


def write_script_context(game: str, work: Path, rows: Sequence[dict],
                         logical_rows: Sequence[dict] | None = None) -> dict:
    """Write readable per-script source context for model/handoff use.

    These files intentionally duplicate normalized source text in a simpler
    layout than engine-rows.jsonl.  They are local-only derived game text and
    are covered by the same gitignore rules as the rest of the workspace.
    """
    context_dir = work / 'script-context'
    context_dir.mkdir(parents=True, exist_ok=True)
    for stale in context_dir.glob('*.txt'):
        stale.unlink()
    grouped: dict[str, list[tuple[int, dict]]] = {}
    for global_row, row in enumerate(rows, 1):
        grouped.setdefault(row['script'], []).append((global_row, row))

    used_names: set[str] = set()
    files = []
    for script, script_rows in grouped.items():
        filename = safe_token(script) + '.txt'
        if filename in used_names:
            raise ValueError(f'script-context filename collision for {script!r}')
        used_names.add(filename)
        lines = [
            '# Leaf legacy script context',
            f'game: {game}',
            f'script: {script}',
            f'rows: {len(script_rows)}',
            '',
        ]
        logical_lookup = logical_segment_lookup(logical_rows)
        for global_row, row in script_rows:
            speaker = row.get('speaker', '') or '-'
            notes = row.get('notes', '') or '-'
            logical_note = ''
            logical_pair = logical_lookup.get(row['id'])
            if logical_pair:
                logical, segment = logical_pair
                if int(segment.get('logical_size', 1)) > 1:
                    logical_note = f' | logical {segment["logical_index"]}/{segment["logical_size"]} {logical["logical_id"]}'
                    if segment['logical_index'] == 1:
                        lines.append(f'[logical-row {logical["logical_id"]} | physical rows {segment["logical_size"]}]')
            lines.append(f'[row {global_row} | {row.get("locator", "")} | speaker {speaker} | {notes}{logical_note}]')
            lines.append(row['source'])
            lines.append('')
        path = context_dir / filename
        path.write_text('\n'.join(lines), encoding='utf-8', newline='\n')
        files.append({'script': script, 'file': 'script-context/' + filename, 'rows': len(script_rows)})
    return {'directory': 'script-context', 'files': files, 'file_count': len(files)}


def _project_readme(game: str, config: dict, report: dict) -> str:
    return f"""# {config['title']} translation workspace

Status: extraction-ready, translation not started.  This is a local-only Leaf
legacy translation workspace; original game scripts and extracted source text
must not be committed or published.

- Engine/container family: {config['engine_family']}
- Runtime status: {config['runtime_status']}
- Production rows: {report['rows']}
- Unique normalized source rows: {report.get('unique_source_rows', report['rows'])}
- Extra exact-duplicate row copies: {report.get('duplicate_extra_rows', 0)}
- Source archive SHA-256: `{report['source_archive_sha256']}`

## Extraction scope

{config['scope']}

Readable per-script context is in `translation/work/script-context/`; exact
raw bytes, offsets, voice references, and opcode metadata are in
`translation/work/engine-rows.jsonl`.  `translation/work/logical-rows.jsonl`
is the compact coalesced-passage view: one header plus every multi-physical-row
logical passage.  Logical passages are translation context/batching units only;
ingestion and runtime overlays still use the stable physical row IDs.

The primary working directory is `translation/work/`.  Use Gemini 4 Neon for
all language production and QA unless the user explicitly chooses another
provider.  Treat any output produced before 2026-12-18 as an unreviewed legacy
machine draft.
"""


def _translator_brief(game: str, config: dict, report: dict) -> str:
    del report
    return f"""# Translator brief — {config['title']}

Translate `batch-input/batch-NNN.input.json` in order unless `PROJECT-STATE.md`
specifies a checkpoint.  Return JSON objects with the same row/id keys and an
`en` field.  Do not add commentary, pronunciation notes, or alternative
translations inside `en`.  Batches are adaptively capped by both row count and
normalized source size; do not combine or split batch files yourself.

Each input row also carries `locator`, `notes`, `source_key`,
`duplicate_count`, and `duplicate_ordinal`.  Routes append continuations are
never split across batch boundaries.  Rows belonging to a multi-row logical
passage carry `logical_id`, `logical_role`, `logical_index`, and
`logical_size`; the anchor also carries `logical_source`, the coalesced source
passage.  Translate every physical row separately and preserve its row/id key
because runtime overlays are physical-row-keyed, but use the whole logical
passage to keep sentences, speaker turns, and comic timing coherent.  Rows
without `logical_*` fields are standalone single-row passages.  The multi-row
passages are recorded in `logical-rows.jsonl`, while `script-context/` marks
their physical rows in scene order for review.

Exact duplicates are contextual
candidates for a shared rendering, not proof that one rendering is always
correct: short responses such as "yes", "ah", or silence often depend on the
scene.  Prefer returning every row, including duplicates, when context changes
the rendering.  When duplicates are omitted, ingestion defaults to the suite's
exact-source autofill rule: the first explicit donor translation fills matching
omitted rows.  A later explicit row may override the autofill for that row
itself, but the first explicit row remains the donor for other omitted rows.
Duplicate-source collision review is still required before release.  Completed
batch JSON can be ingested locally with:

```sh
python3 tools/leaflegacy_text.py ingest {game} BATCH_JSON
```

Use `--strict-markup` for a mechanical control-token gate, or `--no-autofill`
to disable duplicate propagation for a special ingestion pass.  The ingester
updates `draft-en.jsonl`, `merged-en.jsonl`, `translation.csv`, and
`production-summary.json`; it never overwrites `professional-en.jsonl`.

## Markup contract

Preserve control tokens where they correspond to the same beat or layout in the
English line.  You may move a token slightly for natural English, but do not
invent or delete waits, page breaks, substitutions, name forms, or glyphs.

- `{{br}}`: explicit line break
- `{{keywait}}`: click/key wait
- `{{page}}`: page wait/clear
- `{{wait:N}}`: timed pause in engine units; keep N unchanged
- `{{speed:N}}`: To Heart text-speed control; keep N unchanged
- `{{xoffset:N}}`: To Heart horizontal text-position control; keep N unchanged
- `{{size:large}}`, `{{size:normal}}`, `{{size:small}}`: Comic Party text mode
- `{{var:f0}}` … `{{var:f7}}`: Comic Party runtime substitutions
- `{{glyph:longdash}}`, `{{glyph:note}}`, `{{glyph:heart}}`,
  `{{glyph:wavedash}}`, `{{glyph:sweat}}`: custom glyphs, not literal mojibake
- `{{ruby:base|reading}}`: translate the meaning of the base naturally.  Do
  not attempt a mechanical English ruby annotation unless the line depends on
  the reading joke.
- `{{tag:NAME}}` and `{{/tag}}`: Routes scoped display control.  `S`/lowercase
  `s` values are text-speed controls, `F`/`f` values are font-size controls,
  and `C`/`c` values are color/emphasis controls in the sibling Leaf engine
  implementation.  Keep each opening scope paired with the same number of
  closing tokens even when the exact visual effect is unimportant in English.
- `{{name:family}}`, `{{name:given}}`, `{{name:nickname}}`,
  `{{name:given-hira}}`, `{{name:given-kana}}`: To Heart customizable names
- `{{namepart:form:N}}` / `{{namepart:form:N-M}}`: deliberate partial name,
  often a stammer or truncation.  Preserve the partialness in English.
- `{{ctrl:...}}`: engine control whose exact rendering semantics are not fully
  proven; preserve it unless the project state says otherwise.

`engine-rows.jsonl` is implementation evidence, not the file translators should
edit.  Translate the normalized `source` text only.  Use the readable
`script-context/<script>.txt` files when a batch boundary or continuation row
requires surrounding scene context; use `logical-rows.jsonl` for the compact
coalesced-passage view; use `engine-rows.jsonl` only when exact opcode, voice,
offset, or raw-byte provenance is needed.
"""


def _style_guide(game: str, config: dict) -> str:
    extra = ''
    if game == 'toheart-renewal':
        extra = """
## Customizable protagonist names

Retail defaults: family `藤田`, given `浩之`, nickname `ヒロ`, hiragana
`ひろゆき`, katakana `ヒロユキ`.  Preserve the distinction between family,
given, nickname, hiragana, and katakana forms.  In English prefer the natural
address form implied by context rather than mechanically expanding every token
to the full name.
"""
    elif game in ('comic-party-1999', 'comic-party-dce'):
        extra = """
## Runtime substitutions

`%f` substitutions are normalized as `{var:fN}`.  Confirmed DCE meanings:
f0 protagonist family name, f1 pen name, f2 protagonist given name, f3 circle
name, and f5 current-speaker vocative.  The 1999 game shares the visible markup
vocabulary, but exact non-displayed forms still need runtime confirmation.
Preserve substitution tokens rather than hard-coding a default name.
"""
    elif game == 'routes':
        extra = """
## Routes-specific text

Routes uses ruby markup heavily for terminology and wordplay.  Translate for
meaning first; preserve a ruby token only when the reading itself is part of
the joke or scene.  Caret spacing in Latin phrases has already been normalized
to ordinary spaces, and the engine's ASCII-tilde comma substitution has already
been rendered as a comma in translator-facing rows.
"""
    return f"""# Style guide — {config['title']}

Initial extraction-stage guide.  Expand it during Gemini production/QA as
character voice, terminology, and romanization decisions are made.

- Use natural modern English; do not mirror Japanese syntax mechanically.
- Preserve speaker relationships and register shifts.
- Keep engine control tokens valid and positioned at the equivalent narrative
  beat.
- Do not censor or summarize source content.
- Do not translate file names, voice references, variable names, or script
  locators.
{extra}
"""


def _project_state(game: str, config: dict, report: dict, plan: dict) -> str:
    return f"""# Project state — {config['title']}

Updated: {utc_now()}

## Current phase

Extraction initialized.  No Gemini production or QA has been performed for this
workspace.  Runtime/engine implementation is intentionally deferred.

## Extraction

- Engine/container: {config['engine_family']}
- Rows: {report['rows']}
- Unique normalized source rows: {report.get('unique_source_rows', report['rows'])}
- Extra exact-duplicate row copies: {report.get('duplicate_extra_rows', 0)} across {report.get('duplicate_source_groups', 0)} duplicate groups
- Characters in normalized source rows: {report['characters']}
- Batch count: {plan['batch_count']} at up to {plan['max_rows_per_batch']} rows or {plan['max_source_characters_per_batch']} source characters per batch
- Logical rows: {plan.get('logical_row_count', plan['row_count'])} total; {plan.get('multi_row_logical_rows', 0)} coalesced multi-row passages; batch splitting of logical rows: {plan.get('split_logical_rows', 0)}
- Source archive SHA-256: `{report['source_archive_sha256']}`

## Extraction scope

{config['scope']}

## Next translation step

Use Gemini 4 Neon.  Start with `batch-input/batch-001.input.json` unless the
user chooses a sample/QA slice first.  Review `TRANSLATOR-BRIEF.md` and
`STYLE-GUIDE.md` before production.  Ingest completed row/id/en batch JSON with
`python3 tools/leaflegacy_text.py ingest {game} PATH`; add `--strict-markup`
when a batch is expected to preserve every control token mechanically.

## Validation requirements before release

- Every source row accounted for exactly once.
- Control-token counts/types preserved or deliberately documented.
- Exact-source autofill collisions reviewed, especially short responses whose
  rendering depends on scene context.
- Name/ruby/glyph/variable substitutions render through the intended runtime
  overlay path.
- Gemini 4 Neon language QA completed; pre-2026-12-18 machine output is not
  release-quality evidence.
- Runtime boot/playthrough QA remains separate and is not yet available for
  this Leaf legacy title.
"""


def initialize_workspace(game: str, rows: Sequence[dict], engine_rows: Sequence[dict],
                         report: dict, repo_root: Path, batch_size: int = 250) -> Path:
    config = GAME_CONFIGS[game]
    game_dir = repo_root / 'games' / game
    work = game_dir / 'translation' / 'work'
    work.mkdir(parents=True, exist_ok=True)

    prior_draft = read_jsonl(work / 'draft-en.jsonl') if (work / 'draft-en.jsonl').exists() else []
    prior_professional = read_jsonl(work / 'professional-en.jsonl') if (work / 'professional-en.jsonl').exists() else []
    prior_summary = {}
    if (work / 'production-summary.json').exists():
        try:
            prior_summary = json.loads((work / 'production-summary.json').read_text(encoding='utf-8'))
        except json.JSONDecodeError:
            prior_summary = {}
    production_started = bool(
        prior_draft or prior_professional or prior_summary.get('machine_rows')
        or prior_summary.get('translation_status') not in ('', None, 'not-started')
        or prior_summary.get('qa_status') not in ('', None, 'not-started')
    )

    logical_rows = build_logical_rows(game, rows, engine_rows)
    write_jsonl(work / 'source-ja.jsonl', list(rows))
    write_jsonl_dicts(work / 'engine-rows.jsonl', engine_rows)
    write_jsonl_dicts(work / 'logical-rows.jsonl', serialize_logical_rows(game, logical_rows))
    logical_index = logical_summary(logical_rows, game)
    json_dump(work / 'logical-index.json', logical_index)
    # Translation output is never owned by extraction.  In particular a
    # re-extraction after a markup/parser fix must not destroy professional
    # overrides or already-ingested Gemini drafts.
    if not (work / 'draft-en.jsonl').exists():
        write_jsonl(work / 'draft-en.jsonl', [])
    if not (work / 'professional-en.jsonl').exists():
        write_jsonl(work / 'professional-en.jsonl', [])
    merged = save_merged(work)
    write_csv(work / 'translation.csv', merged)
    plan = write_batch_inputs(work, rows, batch_size, logical_rows=logical_rows)
    context_index = write_script_context(game, work, rows, logical_rows=logical_rows)
    json_dump(work / 'script-context-index.json', context_index)
    json_dump(work / 'extraction-report.json', report)
    json_dump(work / 'script-inventory.json', report.get('script_inventory', {}))
    production_summary = {
        'format': 'leaflegacy-production-summary-v1',
        'game': game,
        'generated_utc': utc_now(),
        'rows': len(rows),
        'characters': sum(len(row['source']) for row in rows),
        'batch_count': plan['batch_count'],
        'max_rows_per_batch': plan['max_rows_per_batch'],
        'max_source_characters_per_batch': plan['max_source_characters_per_batch'],
        'unique_source_rows': plan.get('unique_source_rows', len(rows)),
        'duplicate_extra_rows': plan.get('duplicate_extra_rows', 0),
        'logical_rows': logical_index['logical_rows'],
        'multi_row_logical_rows': logical_index['multi_row_logical_rows'],
        'physical_rows_in_multi_row_logical_rows': logical_index['physical_rows_in_multi_row_logical_rows'],
        'split_logical_rows': plan['split_logical_rows'],
        'translation_status': 'not-started',
        'qa_status': 'not-started',
    }
    generated_keys = set(production_summary)
    for key, value in prior_summary.items():
        if key not in generated_keys:
            production_summary[key] = value
    if production_started:
        for key in ('machine_rows', 'translation_status', 'qa_status', 'last_batch_output', 'last_ingest_utc'):
            if key in prior_summary:
                production_summary[key] = prior_summary[key]
    json_dump(work / 'production-summary.json', production_summary)

    (game_dir / 'README.md').write_text(_project_readme(game, config, report), encoding='utf-8', newline='\n')
    # PROJECT-STATE and STYLE-GUIDE become production documents once language
    # work starts.  Refresh them only for an untouched extraction workspace.
    if not production_started or not (work / 'PROJECT-STATE.md').exists():
        (work / 'PROJECT-STATE.md').write_text(_project_state(game, config, report, plan), encoding='utf-8', newline='\n')
    (work / 'TRANSLATOR-BRIEF.md').write_text(_translator_brief(game, config, report), encoding='utf-8', newline='\n')
    if not production_started or not (work / 'STYLE-GUIDE.md').exists():
        (work / 'STYLE-GUIDE.md').write_text(_style_guide(game, config), encoding='utf-8', newline='\n')

    game_json = {
        'slug': game,
        'title': config['title'],
        'status': 'translation-in-progress' if production_started else 'extraction-ready-translation-not-started',
        'engine_family': config['engine_family'],
        'runtime_status': config['runtime_status'],
        'translation': {
            'rows': len(rows),
            'characters': production_summary['characters'],
            'batch_count': plan['batch_count'],
            'machine_rows': production_summary.get('machine_rows', 0),
            'language_model_required': 'Gemini 4 Neon',
        },
        'source_archive_sha256': report['source_archive_sha256'],
    }
    json_dump(game_dir / 'game.json', game_json)
    return game_dir


def copy_game_inputs(game: str, repo_root: Path, source_root: Path) -> list[dict]:
    config = GAME_CONFIGS[game]
    copied = []
    game_dir = repo_root / 'games' / game
    data_dir = game_dir / 'game-data'
    data_dir.mkdir(parents=True, exist_ok=True)
    for target_name, relative in config['copy']:
        source = source_root / relative
        target = data_dir / target_name
        if not source.exists():
            raise FileNotFoundError(f'required owner-local source missing: {source}')
        if not target.exists() or sha256_file(target) != sha256_file(source):
            shutil.copy2(source, target)
        copied.append({
            'path': str(target.relative_to(game_dir)),
            'source_relative': str(relative),
            'size': target.stat().st_size,
            'sha256': sha256_file(target),
        })
    return copied


def extract_game(game: str, repo_root: Path, source_root: Path,
                 batch_size: int = 250, copy_inputs: bool = True) -> dict:
    if game not in GAME_CONFIGS:
        raise ValueError(f'unknown Leaf legacy game {game!r}')
    config = GAME_CONFIGS[game]
    if config.get('archive_relative_to') == 'repo':
        archive_path = repo_root / config['archive']
    else:
        archive_path = source_root / config['archive']
    if not archive_path.exists():
        raise FileNotFoundError(f'required owner-local archive missing: {archive_path}')
    rows, engine_rows, report = config['extractor'](archive_path)
    report.update(source_duplication_stats(rows))
    report['generated_utc'] = utc_now()
    report['batch_size'] = batch_size
    game_dir = initialize_workspace(game, rows, engine_rows, report, repo_root, batch_size)
    copied = copy_game_inputs(game, repo_root, source_root) if copy_inputs else []
    manifest = {
        'format': 'leaflegacy-extraction-manifest-v1',
        'game': game,
        'generated_utc': utc_now(),
        'source_root': str(source_root),
        'input_archive': str(config['archive']),
        'input_sha256': report['source_archive_sha256'],
        'copied_inputs': copied,
        'rows': len(rows),
        'engine_rows': len(engine_rows),
    }
    json_dump(game_dir / 'translation' / 'work' / 'extraction-manifest.json', manifest)
    return {
        'game': game,
        'game_dir': str(game_dir),
        'rows': len(rows),
        'characters': sum(len(row['source']) for row in rows),
        'scripts': len({row['script'] for row in rows}),
        'report': report,
    }


TOKEN_SHAPE_RE = re.compile(
    r'^(br|keywait|page|wait:[0-9]+|size:(?:large|normal|small)|var:f[0-9]+|'
    r'glyph:[A-Za-z0-9-]+|ruby:[^|{}]+\|[^{}]+|tag:[A-Z0-9]+|/tag|'
    r'name:[a-z-]+|namepart:[a-z-]+:[0-9]+(?:-[0-9]+)?|ctrl:[^{}]+|'
    r'speaker:[^{}]+|'
    r'speed:[0-9]+|xoffset:[0-9]+)$'
)
INLINE_TOKEN_RE = re.compile(r'\{[^{}]*\}')


def _strip_inline_tokens(text: str) -> str:
    return INLINE_TOKEN_RE.sub('', text)


def validate_workspace(game: str, repo_root: Path, source_root: Path | None = None,
                       reextract: bool = False) -> dict:
    """Validate a generated Leaf translation workspace.

    Structural/count mismatches are errors.  Residual text irregularities that
    may reflect imperfectly understood engine markup are warnings so they can
    be triaged without blocking translation extraction wholesale.
    """
    if game not in GAME_CONFIGS:
        raise ValueError(f'unknown Leaf legacy game {game!r}')
    config = GAME_CONFIGS[game]
    game_dir = repo_root / 'games' / game
    work = game_dir / 'translation' / 'work'
    errors: list[str] = []
    warnings: list[str] = []

    required = [
        'source-ja.jsonl', 'draft-en.jsonl', 'professional-en.jsonl',
        'merged-en.jsonl', 'translation.csv', 'engine-rows.jsonl',
        'extraction-report.json', 'extraction-manifest.json', 'script-inventory.json',
        'script-context-index.json', 'production-summary.json', 'batch-plan.json',
        'logical-rows.jsonl', 'logical-index.json', 'PROJECT-STATE.md',
        'TRANSLATOR-BRIEF.md', 'STYLE-GUIDE.md',
    ]
    for relative in required:
        if not (work / relative).exists():
            errors.append(f'missing {relative}')
    for relative in ('README.md', 'game.json'):
        if not (game_dir / relative).exists():
            errors.append(f'missing {relative}')
    if errors:
        return {'game': game, 'ok': False, 'errors': errors, 'warnings': warnings}

    source_rows = read_jsonl(work / 'source-ja.jsonl')
    draft_rows = read_jsonl(work / 'draft-en.jsonl')
    professional_rows = read_jsonl(work / 'professional-en.jsonl')
    merged_rows = read_jsonl(work / 'merged-en.jsonl')
    engine_rows = [json.loads(line) for line in (work / 'engine-rows.jsonl').read_text(encoding='utf-8').splitlines() if line.strip()]
    report = json.loads((work / 'extraction-report.json').read_text(encoding='utf-8'))
    manifest = json.loads((work / 'extraction-manifest.json').read_text(encoding='utf-8'))
    summary = json.loads((work / 'production-summary.json').read_text(encoding='utf-8'))
    plan = json.loads((work / 'batch-plan.json').read_text(encoding='utf-8'))
    context_index = json.loads((work / 'script-context-index.json').read_text(encoding='utf-8'))
    serialized_logical_rows = [json.loads(line) for line in (work / 'logical-rows.jsonl').read_text(encoding='utf-8').splitlines() if line.strip()]
    logical_index = json.loads((work / 'logical-index.json').read_text(encoding='utf-8'))

    if len(source_rows) != len(engine_rows):
        errors.append(f'source/engine row count mismatch: {len(source_rows)} != {len(engine_rows)}')
    if len(merged_rows) != len(source_rows):
        errors.append(f'merged/source row count mismatch: {len(merged_rows)} != {len(source_rows)}')
    if report.get('rows') != len(source_rows):
        errors.append(f'extraction report row count mismatch: {report.get("rows")} != {len(source_rows)}')
    if summary.get('rows') != len(source_rows):
        errors.append(f'production summary row count mismatch: {summary.get("rows")} != {len(source_rows)}')
    if plan.get('row_count') != len(source_rows):
        errors.append(f'batch plan row count mismatch: {plan.get("row_count")} != {len(source_rows)}')

    ids = [row['id'] for row in source_rows]
    if len(ids) != len(set(ids)):
        errors.append(f'duplicate source ids: {len(ids) - len(set(ids))}')
    source_id_set = set(ids)
    for label, translation_rows in (('draft', draft_rows), ('professional', professional_rows)):
        translation_ids = [row.get('id') for row in translation_rows]
        duplicate_count = len(translation_ids) - len(set(translation_ids))
        if duplicate_count:
            errors.append(f'duplicate {label} ids: {duplicate_count}')
        unknown_count = sum(1 for row_id in translation_ids if row_id not in source_id_set)
        if unknown_count:
            errors.append(f'{label} rows with unknown source ids: {unknown_count}')
    if [row.get('id') for row in engine_rows] != ids:
        errors.append('engine row ids do not match source row order')
    if [row.get('id') for row in merged_rows] != ids:
        errors.append('merged row ids do not match source row order')
    expected_merged = [
        {key: value for key, value in row.items() if value != ''}
        for row in merge_rows(source_rows, draft_rows, professional_rows)
    ]
    if merged_rows != expected_merged:
        errors.append('merged-en.jsonl is stale or inconsistent with source/draft/professional rows')

    try:
        logical_rows = build_logical_rows(game, source_rows, engine_rows)
    except ValueError as exc:
        logical_rows = []
        errors.append(f'cannot reconstruct logical rows: {exc}')
    expected_logical_entries = [row for row in logical_rows if int(row.get('row_count', 0)) > 1]
    if not serialized_logical_rows:
        errors.append('logical-rows.jsonl is empty')
    elif serialized_logical_rows[0].get('format') != 'leaflegacy-logical-rows-v1':
        errors.append('logical-rows.jsonl header format is unsupported')
    else:
        header = serialized_logical_rows[0]
        if header.get('game') != game:
            errors.append('logical-rows.jsonl header game mismatch')
        if header.get('logical_rows') != len(logical_rows):
            errors.append(f'logical-rows header logical_rows mismatch: {header.get("logical_rows")} != {len(logical_rows)}')
        if header.get('physical_rows') != len(source_rows):
            errors.append(f'logical-rows header physical_rows mismatch: {header.get("physical_rows")} != {len(source_rows)}')
        if header.get('entries') != len(expected_logical_entries):
            errors.append(f'logical-rows header entry count mismatch: {header.get("entries")} != {len(expected_logical_entries)}')
    serialized_entries = serialized_logical_rows[1:] if serialized_logical_rows else []
    if serialized_entries != expected_logical_entries:
        errors.append(f'logical-rows entries do not match reconstructed multi-row logical rows: {len(serialized_entries)} != {len(expected_logical_entries)}')

    flattened_logical = [row_id for logical in logical_rows for row_id in logical.get('row_ids', [])]
    if flattened_logical != ids:
        errors.append('logical rows do not reproduce source row order exactly')
    logical_ids = [logical.get('logical_id') for logical in logical_rows]
    if len(logical_ids) != len(set(logical_ids)):
        errors.append(f'duplicate logical row ids: {len(logical_ids) - len(set(logical_ids))}')
    row_by_id = {row['id']: row for row in source_rows}
    logical_lookup = logical_segment_lookup(logical_rows)
    if sorted(logical_lookup) != sorted(ids):
        errors.append('logical segment lookup does not cover each source row exactly once')
    for logical in logical_rows:
        segments = logical.get('segments', [])
        if len(segments) != int(logical.get('row_count', -1)):
            errors.append(f'logical row {logical.get("logical_id")} segment/row_count mismatch')
            continue
        for index, segment in enumerate(segments, 1):
            source_row = row_by_id.get(str(segment.get('id', '')))
            if source_row is None:
                errors.append(f'logical row {logical.get("logical_id")} references unknown source row')
                break
            if segment.get('source') != source_row.get('source'):
                errors.append(f'logical row {logical.get("logical_id")} segment source mismatch')
                break
            if int(segment.get('logical_index', -1)) != index or int(segment.get('logical_size', -1)) != len(segments):
                errors.append(f'logical row {logical.get("logical_id")} segment position metadata mismatch')
                break
        if segments and logical.get('source') != '\n'.join(str(segment.get('source', '')) for segment in segments):
            errors.append(f'logical row {logical.get("logical_id")} coalesced source mismatch')
    actual_logical_summary = logical_summary(logical_rows, game)
    for key, expected in actual_logical_summary.items():
        if key in ('format', 'game'):
            continue
        if logical_index.get(key) != expected:
            errors.append(f'logical index {key} mismatch: {logical_index.get(key)} != {expected}')
    if plan.get('logical_row_count') != len(logical_rows):
        errors.append(f'batch plan logical row count mismatch: {plan.get("logical_row_count")} != {len(logical_rows)}')
    if plan.get('split_logical_rows') != 0:
        errors.append(f'batch plan reports split logical rows: {plan.get("split_logical_rows")}')

    empty_sources = sum(not row.get('source') for row in source_rows)
    if empty_sources:
        errors.append(f'empty normalized source rows: {empty_sources}')

    inventory = report.get('script_inventory', {})
    inventory_rows = sum(value.get('production_rows', 0) for value in inventory.values() if isinstance(value, dict))
    if inventory and inventory_rows != len(source_rows):
        errors.append(f'script inventory production row sum mismatch: {inventory_rows} != {len(source_rows)}')
    if report.get('errors'):
        errors.append(f'extraction report contains {len(report["errors"])} parse/extraction errors')
    inventory_errors = sum(1 for value in inventory.values() if isinstance(value, dict) and value.get('error'))
    if inventory_errors:
        errors.append(f'script inventory contains {inventory_errors} parse/extraction errors')
    truncated_messages = sum(value.get('truncated_messages', 0) for value in inventory.values() if isinstance(value, dict))
    if truncated_messages:
        errors.append(f'truncated script messages present: {truncated_messages}')

    duplication = source_duplication_stats(source_rows)
    for key, actual in duplication.items():
        if key in report and report[key] != actual:
            errors.append(f'extraction report {key} mismatch: {report[key]} != {actual}')
        if key in plan and plan[key] != actual:
            errors.append(f'batch plan {key} mismatch: {plan[key]} != {actual}')

    # Batch files must cover the production order exactly once.
    batch_files = sorted((work / 'batch-input').glob('batch-*.input.json'))
    if len(batch_files) != plan.get('batch_count'):
        errors.append(f'batch file count mismatch: {len(batch_files)} != {plan.get("batch_count")}')
    flattened: list[tuple[object, object, object]] = []
    logical_batch_locations: dict[object, int] = {}
    split_logical_count = 0
    for batch_number, batch_file in enumerate(batch_files, 1):
        batch = json.loads(batch_file.read_text(encoding='utf-8'))
        flattened.extend((row.get('row'), row.get('id'), row.get('source')) for row in batch)
        for batch_row in batch:
            row_id = str(batch_row.get('id', ''))
            logical_pair = logical_lookup.get(row_id)
            expected_logical_id = logical_pair[0]['logical_id'] if logical_pair else row_id
            actual_logical_id = str(batch_row.get('logical_id', expected_logical_id))
            if actual_logical_id != expected_logical_id:
                errors.append(f'batch {batch_number} row {row_id} logical id mismatch')
            if logical_pair and int(logical_pair[0].get('row_count', 0)) > 1:
                _, segment = logical_pair
                for key in ('logical_role', 'logical_index', 'logical_size'):
                    if batch_row.get(key) != segment.get(key):
                        errors.append(f'batch {batch_number} row {row_id} {key} mismatch')
                        break
            if expected_logical_id in logical_batch_locations and logical_batch_locations[expected_logical_id] != batch_number:
                split_logical_count += 1
            else:
                logical_batch_locations[expected_logical_id] = batch_number
    if split_logical_count:
        errors.append(f'batch inputs split logical rows across batch boundaries: {split_logical_count}')
    expected_flattened = [(index, row['id'], row['source']) for index, row in enumerate(source_rows, 1)]
    if flattened != expected_flattened:
        errors.append('batch inputs do not reproduce source row order/content exactly')
    for entry in plan.get('batches', []):
        if entry.get('row_count', 0) > plan.get('max_rows_per_batch', 0):
            errors.append(f'batch {entry.get("batch")} exceeds row cap')
        if entry.get('row_count', 0) > 1 and entry.get('source_characters', 0) > plan.get('max_source_characters_per_batch', 0):
            errors.append(f'batch {entry.get("batch")} exceeds source-character cap')

    context_entries = context_index.get('files', [])
    if sum(entry.get('rows', 0) for entry in context_entries) != len(source_rows):
        errors.append('script-context index row sum does not match source rows')
    if len({entry.get('script') for entry in context_entries}) != len({row['script'] for row in source_rows}):
        errors.append('script-context script count does not match source rows')
    for entry in context_entries:
        if not (work / entry.get('file', '')).exists():
            errors.append(f'missing script context {entry.get("file")}')
            break

    with (work / 'translation.csv').open('r', encoding='utf-8-sig', newline='') as fp:
        csv_rows = list(csv.DictReader(fp))
    if len(csv_rows) != len(source_rows):
        errors.append(f'translation.csv row count mismatch: {len(csv_rows)} != {len(source_rows)}')
    elif [row.get('id') for row in csv_rows] != ids:
        errors.append('translation.csv ids do not match source row order')

    # Copied owner-local script inputs must be byte-exact.  These files are
    # local-only by design; validation never copies additional game data.
    for copied in manifest.get('copied_inputs', []):
        target = game_dir / copied.get('path', '')
        if not target.exists():
            errors.append(f'missing copied input {copied.get("path")}')
        elif sha256_file(target) != copied.get('sha256'):
            errors.append(f'copied input hash mismatch {copied.get("path")}')

    if game in ('comic-party-1999', 'comic-party-dce', 'routes'):
        roundtrip_mismatches = 0
        for engine_row in engine_rows:
            raw_hex = engine_row.get('raw_hex', '')
            try:
                raw_bytes = bytes.fromhex(raw_hex)
                encoded = str(engine_row.get('raw_text', '')).encode('cp932')
            except (ValueError, UnicodeEncodeError):
                roundtrip_mismatches += 1
                continue
            if game == 'comic-party-1999':
                raw_bytes = raw_bytes.split(b'\0', 1)[0]
            if encoded != raw_bytes:
                roundtrip_mismatches += 1
        if roundtrip_mismatches:
            errors.append(f'raw CP932 text round-trip mismatches: {roundtrip_mismatches}')

    if game == 'routes':
        expected_controls: collections.Counter = collections.Counter()
        actual_controls: collections.Counter = collections.Counter()
        for engine_row in engine_rows:
            expected_controls.update(routes_raw_control_counts(str(engine_row.get('raw_text', ''))))
        for row in source_rows:
            actual_controls.update(INLINE_TOKEN_RE.findall(row['source']))
        for token in ('{keywait}', '{br}'):
            if expected_controls[token] != actual_controls[token]:
                errors.append(
                    f'Routes {token} normalization count mismatch: raw {expected_controls[token]} != normalized {actual_controls[token]}'
                )

    replacement_char_rows = sum(
        1 for row in engine_rows
        if '\ufffd' in str(row.get('raw_text', '')) or '\ufffd' in str(row.get('source', ''))
    )
    if replacement_char_rows:
        errors.append(f'U+FFFD replacement characters indicate lossy CP932 decode in {replacement_char_rows} rows')

    malformed_braces = []
    unexpected_tokens: collections.Counter = collections.Counter()
    residual: collections.Counter = collections.Counter()
    routes_tag_opens = 0
    routes_tag_closes = 0
    for row in source_rows:
        text = row['source']
        if text.count('{') != text.count('}'):
            malformed_braces.append(row['id'])
        for token in INLINE_TOKEN_RE.findall(text):
            if not TOKEN_SHAPE_RE.match(token[1:-1]):
                unexpected_tokens[token] += 1
            if game in ('routes', 'kusari'):
                if token.startswith('{tag:'):
                    routes_tag_opens += 1
                elif token == '{/tag}':
                    routes_tag_closes += 1
        plain = _strip_inline_tokens(text)
        if game in ('comic-party-1999', 'comic-party-dce'):
            if re.search(r'%[fF][0-9]', plain):
                residual['raw-percent-substitution'] += 1
            if re.search(r'[\ue000-\ue004]', plain):
                residual['raw-private-glyph'] += 1
            if re.search(r'[A-Za-z]', plain):
                residual['unmarked-ascii-letter'] += 1
        elif game in ('routes', 'kusari'):
            if re.search(r'<R[^<>]*\|', plain):
                residual['raw-ruby-markup'] += 1
            if re.search(r'<[Ww][0-9]+>', plain):
                residual['raw-wait-markup'] += 1
            if re.search(r'<[Nn][^<>]*>', plain):
                residual['raw-speaker-markup'] += 1
        elif game == 'toheart-renewal' and '{glyph:missing-' in text:
            residual['missing-font-glyph'] += 1
    if game in ('routes', 'kusari') and routes_tag_opens != routes_tag_closes:
        errors.append(f'{game} tag open/close mismatch: {routes_tag_opens} opens != {routes_tag_closes} closes')
    if malformed_braces:
        errors.append(f'malformed brace tokens in {len(malformed_braces)} rows')
    literal_ascii = report.get('token_counts', {}).get('literal-ascii', 0)
    if literal_ascii:
        warnings.append(f'literal ASCII bytes remain in normalized Comic Party text: {literal_ascii}')
    if unexpected_tokens:
        warnings.append('unexpected token shapes: ' + ', '.join(f'{token}x{count}' for token, count in unexpected_tokens.most_common(8)))
    if residual:
        warnings.append('residual unnormalized markup: ' + ', '.join(f'{key}x{count}' for key, count in residual.most_common()))

    reextracted = None
    if reextract:
        if source_root is None:
            errors.append('--reextract requires a source root')
        else:
            if config.get('archive_relative_to') == 'repo':
                archive_path = repo_root / config['archive']
            else:
                archive_path = source_root / config['archive']
            if not archive_path.exists():
                errors.append(f'missing owner-local archive for re-extraction: {archive_path}')
            else:
                new_rows, _, new_report = config['extractor'](archive_path)
                # write_jsonl deliberately omits blank optional fields.  Compare
                # the same canonical nonempty representation that is persisted
                # rather than in-memory incidental empty-string keys.
                canonical_new = [{key: value for key, value in row.items() if value != ''}
                                 for row in new_rows]
                if canonical_new != source_rows:
                    errors.append('re-extraction does not reproduce source-ja.jsonl exactly')
                else:
                    reextracted = {
                        'rows': len(new_rows),
                        'archive_sha256': new_report['source_archive_sha256'],
                    }
                if new_report['source_archive_sha256'] != report.get('source_archive_sha256'):
                    errors.append('current owner-local archive hash differs from extraction report')

    return {
        'game': game,
        'ok': not errors,
        'rows': len(source_rows),
        'scripts': len({row['script'] for row in source_rows}),
        'batches': plan.get('batch_count'),
        'errors': errors,
        'warnings': warnings,
        'reextracted': reextracted,
    }


def _canonical_markup_token(token: str) -> str:
    # Ruby annotations may be rewritten for English while remaining the same
    # logical annotation site.  Other control tokens must match exactly.
    if token.startswith('{ruby:'):
        return '{ruby}'
    return token


def markup_token_counts(text: str) -> collections.Counter:
    return collections.Counter(_canonical_markup_token(token) for token in INLINE_TOKEN_RE.findall(text))


def markup_differences(source: str, target: str) -> tuple[collections.Counter, collections.Counter]:
    source_counts = markup_token_counts(source)
    target_counts = markup_token_counts(target)
    return source_counts - target_counts, target_counts - source_counts


def _format_token_counter(counter: collections.Counter, limit: int = 6) -> str:
    parts = []
    for token, count in counter.most_common(limit):
        parts.append(f'{token}x{count}' if count > 1 else token)
    if sum(counter.values()) > sum(counter[token] for token, _ in counter.most_common(limit)):
        parts.append('...')
    return ','.join(parts) or 'none'


def ingest_batch(game: str, repo_root: Path, batch_path: Path,
                 overwrite: bool = False, strict_markup: bool = False,
                 autofill: bool = True) -> dict:
    """Ingest one Gemini batch output into ``draft-en.jsonl``.

    The required input shape is the same row/id/en JSON array emitted in
    ``batch-input``.  Rows are validated against the canonical source order by
    global row number and stable ID.  Exact-source duplicates are autofilled
    from the first explicit donor row by default, matching the established
    Fortune Arterial workflow; divergent short-response duplicates still need
    the planned collision review.  The ingester never edits professional
    overrides; portable merge order continues to prefer them over machine rows.
    """
    if game not in GAME_CONFIGS:
        raise ValueError(f'unknown Leaf legacy game {game!r}')
    work = repo_root / 'games' / game / 'translation' / 'work'
    source_rows = read_jsonl(work / 'source-ja.jsonl')
    if not source_rows:
        raise ValueError(f'no extracted source rows found at {work / "source-ja.jsonl"}')
    payload = json.loads(batch_path.read_text(encoding='utf-8'))
    if isinstance(payload, dict) and isinstance(payload.get('rows'), list):
        payload = payload['rows']
    if not isinstance(payload, list):
        raise ValueError('batch output must be a JSON array of row objects')

    errors: list[str] = []
    markup_warnings: list[str] = []
    entries: list[dict] = []
    seen_rows: set[int] = set()
    seen_ids: set[str] = set()
    for index, item in enumerate(payload, 1):
        if not isinstance(item, dict):
            errors.append(f'entry {index}: not an object')
            continue
        try:
            row_number = int(item.get('row'))
        except (TypeError, ValueError):
            errors.append(f'entry {index}: missing or invalid global row number')
            continue
        row_id = str(item.get('id', ''))
        english = item.get('en', item.get('target', ''))
        if not isinstance(english, str) or not english.strip():
            errors.append(f'entry {index}/row {row_number}: missing nonempty en field')
            continue
        if not 1 <= row_number <= len(source_rows):
            errors.append(f'entry {index}/row {row_number}: outside source row range 1-{len(source_rows)}')
            continue
        source = source_rows[row_number - 1]
        if row_id != source['id']:
            errors.append(f'entry {index}/row {row_number}: id does not match canonical source row')
            continue
        if row_number in seen_rows or row_id in seen_ids:
            errors.append(f'entry {index}/row {row_number}: duplicate row/id in batch output')
            continue
        seen_rows.add(row_number)
        seen_ids.add(row_id)
        missing, extra = markup_differences(source['source'], english)
        if missing or extra:
            markup_warnings.append(
                f'row {row_number}: missing {_format_token_counter(missing)}; extra {_format_token_counter(extra)}'
            )
        entries.append({'row': row_number, 'id': row_id, 'en': english, 'source': source})

    if strict_markup and markup_warnings:
        errors.extend('strict markup: ' + warning for warning in markup_warnings)
    if errors:
        raise ValueError('batch output validation failed:\n' + '\n'.join(errors[:80]))

    draft_path = work / 'draft-en.jsonl'
    existing_rows = read_jsonl(draft_path)
    source_ids = {row['id'] for row in source_rows}
    unknown_existing = [row.get('id') for row in existing_rows if row.get('id') not in source_ids]
    if unknown_existing:
        raise ValueError(f'draft-en.jsonl contains {len(unknown_existing)} rows with unknown source ids')
    draft_by_id = {row['id']: dict(row) for row in existing_rows}

    conflicts = []
    for entry in entries:
        existing = draft_by_id.get(entry['id'], {})
        existing_text = existing.get('machine') or existing.get('target') or ''
        if existing_text and existing_text != entry['en'] and not overwrite and not existing.get('autofill'):
            conflicts.append(entry['id'])
    if conflicts:
        raise ValueError(
            f'{len(conflicts)} batch rows conflict with existing draft rows; pass --overwrite to replace them'
        )

    for entry in entries:
        source = entry['source']
        record = dict(draft_by_id.get(entry['id'], {}))
        for key in ('id', 'game', 'script', 'locator', 'source', 'speaker',
                    'line_start', 'line_end', 'byte_offset'):
            if key in source:
                record[key] = source[key]
        record['machine'] = entry['en']
        record['batch_row'] = entry['row']
        record.pop('autofill', None)
        record.pop('autofill_donor_row', None)
        draft_by_id[entry['id']] = record

    explicit_count = 0
    autofill_count = 0
    if autofill:
        def is_explicit(record: dict) -> bool:
            return bool((record.get('machine') or record.get('target')) and not record.get('autofill'))

        donors: dict[str, tuple[int, str]] = {}
        explicit_ids: set[str] = set()
        for row_index, source in enumerate(source_rows, 1):
            record = draft_by_id.get(source['id'])
            if record is None or not is_explicit(record):
                continue
            explicit_ids.add(source['id'])
            if source['source'] not in donors:
                donors[source['source']] = (row_index, record.get('machine') or record.get('target'))

        for row_index, source in enumerate(source_rows, 1):
            row_id = source['id']
            if row_id in explicit_ids:
                continue
            donor = donors.get(source['source'])
            if donor is None:
                if draft_by_id.get(row_id, {}).get('autofill'):
                    draft_by_id.pop(row_id)
                continue
            donor_row, donor_text = donor
            record = dict(draft_by_id.get(row_id, {}))
            for key in ('id', 'game', 'script', 'locator', 'source', 'speaker',
                        'line_start', 'line_end', 'byte_offset'):
                if key in source:
                    record[key] = source[key]
            record['machine'] = donor_text
            record['autofill'] = True
            record['autofill_donor_row'] = donor_row
            record.pop('batch_row', None)
            draft_by_id[row_id] = record

    ordered_drafts = [draft_by_id[row['id']] for row in source_rows if row['id'] in draft_by_id]
    explicit_count = sum(1 for row in ordered_drafts if (row.get('machine') or row.get('target')) and not row.get('autofill'))
    autofill_count = sum(1 for row in ordered_drafts if row.get('autofill') and (row.get('machine') or row.get('target')))
    write_jsonl_dicts(draft_path, ordered_drafts)
    merged = save_merged(work)
    write_csv(work / 'translation.csv', merged)

    output_dir = work / 'batch-output'
    output_dir.mkdir(parents=True, exist_ok=True)
    output_copy = output_dir / batch_path.name
    if batch_path.resolve() != output_copy.resolve():
        shutil.copy2(batch_path, output_copy)

    summary_path = work / 'production-summary.json'
    summary = json.loads(summary_path.read_text(encoding='utf-8')) if summary_path.exists() else {}
    translated = sum(1 for row in ordered_drafts if row.get('machine') or row.get('target'))
    summary.update({
        'format': summary.get('format', 'leaflegacy-production-summary-v1'),
        'game': game,
        'rows': len(source_rows),
        'machine_rows': translated,
        'explicit_machine_rows': explicit_count,
        'autofill_rows': autofill_count,
        'duplicate_autofill_enabled': autofill,
        'translation_status': 'machine-draft-complete' if translated == len(source_rows) else 'machine-draft-in-progress',
        'last_batch_output': 'batch-output/' + batch_path.name,
        'last_ingest_utc': utc_now(),
    })
    json_dump(summary_path, summary)

    return {
        'game': game,
        'ingested': len(entries),
        'machine_rows': translated,
        'explicit_machine_rows': explicit_count,
        'autofill_rows': autofill_count,
        'rows': len(source_rows),
        'output_copy': str(output_copy),
        'markup_warnings': markup_warnings,
    }


def repo_root_from_tools() -> Path:
    return Path(__file__).resolve().parents[1]


def default_source_root() -> Path:
    return repo_root_from_tools().parent / 'game-sources'


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description='legacy Leaf translation extraction/workspace initialization')
    parser.add_argument('--repo-root', type=Path, default=repo_root_from_tools())
    parser.add_argument('--source-root', type=Path, default=default_source_root())
    parser.add_argument('--batch-size', type=int, default=250)
    parser.add_argument('--no-copy-inputs', action='store_true')
    sub = parser.add_subparsers(dest='command', required=True)
    one = sub.add_parser('extract', help='extract one configured game')
    one.add_argument('game', choices=sorted(GAME_CONFIGS))
    all_parser = sub.add_parser('extract-all', help='extract all configured games')
    all_parser.add_argument('games', nargs='*', choices=sorted(GAME_CONFIGS))
    validate_parser = sub.add_parser('validate', help='validate generated translation workspaces')
    validate_parser.add_argument('games', nargs='*', choices=sorted(GAME_CONFIGS))
    validate_parser.add_argument('--reextract', action='store_true',
                                 help='re-read owner-local archives and require exact source-row reproduction')
    ingest_parser = sub.add_parser('ingest', help='ingest one Gemini row/id/en batch output')
    ingest_parser.add_argument('game', choices=sorted(GAME_CONFIGS))
    ingest_parser.add_argument('batch_json', type=Path)
    ingest_parser.add_argument('--overwrite', action='store_true',
                               help='replace conflicting existing machine-draft rows')
    ingest_parser.add_argument('--strict-markup', action='store_true',
                               help='reject output when normalized control-token multisets differ')
    ingest_parser.add_argument('--no-autofill', action='store_true',
                               help='do not propagate exact-source donor translations to duplicate rows')
    args = parser.parse_args(argv)

    if args.command == 'ingest':
        try:
            result = ingest_batch(args.game, args.repo_root, args.batch_json,
                                  args.overwrite, args.strict_markup, not args.no_autofill)
        except (OSError, json.JSONDecodeError, ValueError) as exc:
            print(f'ingest failed: {exc}', file=sys.stderr)
            return 1
        print(f'{result["game"]}: ingested={result["ingested"]} '
              f'machine_rows={result["machine_rows"]}/{result["rows"]} '
              f'explicit={result["explicit_machine_rows"]} autofill={result["autofill_rows"]} '
              f'copy={result["output_copy"]}')
        for warning in result['markup_warnings'][:20]:
            print(f'  markup warning: {warning}')
        if len(result['markup_warnings']) > 20:
            print(f'  markup warnings: {len(result["markup_warnings"]) - 20} more')
        return 0

    if args.command == 'validate':
        games = args.games or sorted(GAME_CONFIGS)
        failed = False
        for game in games:
            result = validate_workspace(game, args.repo_root, args.source_root, args.reextract)
            status = 'ok' if result['ok'] else 'fail'
            print(f'{game}: {status} rows={result.get("rows", 0)} scripts={result.get("scripts", 0)} '
                  f'batches={result.get("batches", 0)}')
            for warning in result['warnings']:
                print(f'  warning: {warning}')
            for error in result['errors']:
                print(f'  error: {error}')
            if result.get('reextracted'):
                print(f'  reextract: rows={result["reextracted"]["rows"]} '
                      f'archive_sha256={result["reextracted"]["archive_sha256"]}')
            failed = failed or not result['ok']
        return 1 if failed else 0

    games = [args.game] if args.command == 'extract' else (args.games or sorted(GAME_CONFIGS))
    summaries = []
    for game in games:
        summary = extract_game(game, args.repo_root, args.source_root,
                               args.batch_size, not args.no_copy_inputs)
        summaries.append(summary)
        print(f'{game}: rows={summary["rows"]} scripts={summary["scripts"]} '
              f'characters={summary["characters"]} dir={summary["game_dir"]}')
    return 0


if __name__ == '__main__':
    raise SystemExit(main())

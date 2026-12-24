"""Build a patched SDT.PAK for tagged-cadence measurement.

Two patches:
1. 00000.SDT: overwrite the first instruction-stream bytes with a LOADSCRIPT
   "00010" instruction so the game jumps directly into the classroom scene,
   skipping the ~6-minute montage.
2. 00010.SDT: replace the first chime-line string (instruction index 3) with
   a same-byte-length test string containing an <s2 tagged span followed by
   untagged control glyphs.

Output: D:/tmp/tagprobe/SDT.PAK (full archive, all members type-0 stored).
"""
import sys
sys.path.insert(0, str(Path(__file__).resolve().parent))
import leaflegacy as ll
from pathlib import Path

SRC = Path('/mnt/d/Devin/game-sources/Routes DVD/disc1/INSTALL/SDT.PAK')
OUTDIR = Path('/mnt/d/tmp/tagprobe')
OUTDIR.mkdir(parents=True, exist_ok=True)

archive_bytes = SRC.read_bytes()
archive = ll.parse_kcapv2(archive_bytes)

# ---- patch 00000.SDT: jump straight to 00010 ----
rows = []
patched_stats = {}
for entry in archive.entries:
    payload = ll.extract_kcapv2_member(archive_bytes, entry)
    if entry.name == '00000.SDT':
        data = bytearray(payload)
        # LOADSCRIPT encoding: opcode 0x78 0x00, strlen 0x05, ascii "00010"
        jump = bytes([0x78, 0x00, 0x05]) + b'00010'
        base = ll.SDT_HEADER_SIZE
        # sanity: original first instruction is SYS RUN (0x27 0x00)
        assert data[base] == 0x27 and data[base + 1] == 0x00, 'unexpected first opcode %02x%02x' % (data[base], data[base+1])
        data[base:base + len(jump)] = jump
        payload = bytes(data)
        patched_stats['00000'] = 'LOADSCRIPT 00010 at stream base'
    elif entry.name == '00010.SDT':
        data = bytearray(payload)
        doc = ll.parse_sdt(payload)
        inst = doc.instructions[3]
        assert inst.name == 'ESC_SETMESSAGE2', inst.name
        base = inst.offset + ll.SDT_HEADER_SIZE
        # layout: opcode(2) u16len(2, little-endian) string(len) tail...
        assert data[base] == 0xB8 and data[base + 1] == 0x00
        strlen = data[base + 2] | (data[base + 3] << 8)
        orig = bytes(data[base + 4:base + 4 + strlen])
        print('00010 inst[3] strlen:', strlen)
        print('original bytes hex:', orig.hex())
        test = '　<s2だ・ま・っ・て・い・れ・ば・だ>' + 'あ' * 14
        enc = test.encode('cp932')
        print('test string bytes:', len(enc), 'budget:', strlen)
        if len(enc) < strlen:
            # pad with trailing visible-control glyphs (they print at default speed,
            # extending the control section harmlessly)
            while len(enc) < strlen:
                enc += 'あ'.encode('cp932')
            if len(enc) > strlen:
                enc = enc[:strlen]
        assert len(enc) == strlen, 'length mismatch %d vs %d' % (len(enc), strlen)
        data[base + 4:base + 4 + strlen] = enc
        payload = bytes(data)
        patched_stats['00010'] = 'inst[3] string replaced: ' + test
        # verify reparse
        doc2 = ll.parse_sdt(payload)
        val = doc2.instructions[3].params[0]['value']
        print('reparsed value:', val[:80])
    rows.append((entry.entry_type, entry.name, payload))

out = ll.write_kcapv2_uncompressed(rows)
(OUTDIR / 'SDT.PAK').write_bytes(out)
print('written', OUTDIR / 'SDT.PAK', len(out), 'bytes (orig', len(archive_bytes), ')')
print('patches:', patched_stats)

# verify the patched archive: the 00000 stream starts with the jump (the
# bytes after it are dead — execution transfers to 00010 immediately, so a
# full linear parse of 00000 is meaningless by design)
chk = ll.parse_kcapv2(out)
e0 = next(e for e in chk.entries if e.name == '00000.SDT')
p0 = ll.extract_kcapv2_member(out, e0)
base = ll.SDT_HEADER_SIZE
jump = p0[base:base + 8]
assert jump == bytes([0x78, 0x00, 0x05]) + b'00010', jump.hex()
print('patched 00000 jump verified: LOADSCRIPT 00010 at stream base')
e1 = next(e for e in chk.entries if e.name == '00010.SDT')
p1 = ll.extract_kcapv2_member(out, e1)
d1 = ll.parse_sdt(p1)
print('patched 00010 inst[3] text:', d1.instructions[3].params[0]['value'][:70])
print('total members:', len(chk.entries))

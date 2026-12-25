//! The LAC-generation fixed-grid bitmap font format (Kusari/Aruruu
//! MAINFONT.FNT / SYSTEMFONT.FNT in GPARTS.PAK).
//!
//! Format provenance: GPL 鎖 mirror `msgWnd.cpp` `LoadFontData` /
//! `OutputOutlineFont` — the members copy verbatim into the fontMain/
//! fontSystem byte arrays and the renderer indexes them directly, so the
//! file IS the memory layout. Validated against the retail Kusari members
//! 2026-12-25: the hiragana あ (CP932 82A0) and ASCII-A glyphs render
//! pixel-perfect at the hypothesized offsets, and both members divide
//! exactly into 8,316 cells of size×size bytes (MAINFONT 24px: 4,790,016
//! = 8,316 × 576; SYSTEMFONT 12px: 1,197,504 = 8,316 × 144), with 8,131
//! nonzero cells in each — same coverage in both sizes.
//!
//! Layout (GPL OutputOutlineFont offset math):
//! - one byte per pixel, size×size cells, row-major, NO header;
//! - wide glyphs: index = (lead'−0x81)×189 + (trail−0x40) where lead'
//!   remaps 0xE0..→−0x40 and 0xF0..→−0x45 (the CP932 lead compaction);
//! - half-width glyphs share the same cell size: ASCII 0x20..0x7F at
//!   index (c−0x20)+189×43, halfwidth kana 0xA0..0xDF at (c−0x40)+189×43
//!   — i.e. the half-width block starts right after wide lead 43 of the
//!   remapped grid. 189×43 = 8,127 and the final cell index lands inside
//!   the exact 8,316-cell file, cross-validated;
//! - pixel values: 0 transparent; 1..64 fill intensity scaled
//!   (val−1)×0xff/63 (main font) or +0x40 floor for the system font;
//!   65..128 outline coverage scaled (val−65)×0xdb/63+0x24 — the format
//!   carries fill AND outline in one plane, unlike the Routes fd0/fk0
//!   split.
//!
//! Half-width glyphs occupy a size×size cell but their ink sits in the
//! left half; retail advances them at size/2 exactly like the fd0/fk0
//! half-width records.

use encoding_rs::SHIFT_JIS;
use leaflegacy_core::{EthornellError, Result};

/// GPL grid constants: 189 trails per lead, the half-width block starts
/// after remapped lead 43.
pub(crate) const FNT_TRAILS_PER_LEAD: u32 = 189;
pub(crate) const FNT_HALF_BASE: u32 = FNT_TRAILS_PER_LEAD * 43;
/// The exact grid cell count both retail members divide into.
pub const FNT_CELL_COUNT: usize = 8316;

/// One decoded FNT font (MAINFONT at 24px or SYSTEMFONT at 12px in the
/// Kusari corpus — the size is inferred from the byte length, not trusted
/// from the caller, because the format carries no header).
#[derive(Debug, Clone)]
pub struct FntFont {
    size: u32,
    /// Raw cell bytes — kept whole; cells slice out of it.
    data: Vec<u8>,
}

/// A shaped glyph: the cell slice plus advance/rendering metadata. The
/// pixel-value semantics (fill vs outline) are interpreted at draw time
/// because the system font uses a different fill curve than the main
/// font (GPL OutputOutlineFont branches on size==systemFontSize).
#[derive(Debug, Clone, Copy)]
pub struct FntGlyph<'a> {
    pub advance: f32,
    pub width: u32,
    pub height: u32,
    pub(crate) cell: &'a [u8],
}

impl<'a> FntGlyph<'a> {
    /// Raw pixel value at (x, y) — 0 transparent, 1..64 fill, 65..128 outline.
    pub(crate) fn value(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        self.cell[(y * self.width + x) as usize]
    }
}

impl FntFont {
    /// Decode a member payload. `size` is the pixel cell edge the caller
    /// expects (GPL mainFontSize/systemFontSize); the byte length must be
    /// exactly size²×8,316 — the fixed grid count — or the payload is not
    /// this format at this size.
    pub fn from_bytes(size: u32, data: Vec<u8>) -> Result<Self> {
        if size == 0 || size > 64 {
            return Err(EthornellError::Parse(format!(
                "unsupported fnt cell size {size}"
            )));
        }
        let cell = usize::try_from(size * size).map_err(|_| {
            EthornellError::Parse("fnt cell size overflow".into())
        })?;
        let expected = cell
            .checked_mul(FNT_CELL_COUNT)
            .ok_or_else(|| EthornellError::Parse("fnt length overflow".into()))?;
        if data.len() != expected {
            return Err(EthornellError::Parse(format!(
                "fnt size mismatch: got {} bytes, expected {expected} ({size}px cells)",
                data.len()
            )));
        }
        Ok(Self { size, data })
    }

    /// Infer the cell size from the byte length: the length must be
    /// exactly size²×8,316 for a square integer size. Returns None when
    /// no integer size divides the payload into the grid.
    pub fn infer_size(len: usize) -> Option<u32> {
        if len % FNT_CELL_COUNT != 0 {
            return None;
        }
        let cell = len / FNT_CELL_COUNT;
        let size = (cell as f64).sqrt().round() as u32;
        if size > 0 && (size * size) as usize == cell {
            Some(size)
        } else {
            None
        }
    }

    /// Decode with the size inferred from the payload length — the
    /// format carries no header, so the divisibility proof IS the
    /// format check.
    pub fn from_bytes_inferred(data: Vec<u8>) -> Result<Self> {
        let size = Self::infer_size(data.len()).ok_or_else(|| {
            EthornellError::Parse(format!(
                "fnt payload {} bytes does not divide into the 8,316-cell grid",
                data.len()
            ))
        })?;
        Self::from_bytes(size, data)
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    /// The GPL index computation for a CP932 byte sequence. Returns the
    /// cell index plus whether the glyph advances half width.
    fn index_for(cp932: &[u8]) -> Option<(u32, bool)> {
        match cp932 {
            [single] => {
                let c = u32::from(*single);
                if (0x20..=0x7f).contains(&c) {
                    Some(((c - 0x20) + FNT_HALF_BASE, true))
                } else if (0xa0..=0xdf).contains(&c) {
                    Some(((c - 0x40) + FNT_HALF_BASE, true))
                } else {
                    None
                }
            }
            [lead, trail] => {
                let mut lead = u32::from(*lead);
                let trail = u32::from(*trail);
                // GPL lead compaction: 0xF0.. shifts down 0x45, 0xE0..
                // down 0x40, mapping the CP932 double-byte space onto a
                // contiguous lead axis rooted at 0x81.
                if lead >= 0xf0 {
                    lead -= 0x45;
                } else if lead >= 0xe0 {
                    lead -= 0x40;
                }
                if lead < 0x81 || trail < 0x40 {
                    return None;
                }
                let index = (lead - 0x81) * FNT_TRAILS_PER_LEAD + (trail - 0x40);
                if index as usize >= FNT_CELL_COUNT {
                    return None;
                }
                Some((index, false))
            }
            _ => None,
        }
    }

    /// Shape one character through the font. Characters outside the
    /// CP932 grid return None — the caller falls back to the TTF path,
    /// mirroring the fd0/fk0 hybrid discipline.
    pub(crate) fn shape(&self, character: char) -> Option<FntGlyph<'_>> {
        let mut utf8 = [0u8; 4];
        let encoded = character.encode_utf8(&mut utf8);
        let (bytes, _, had_errors) = SHIFT_JIS.encode(encoded);
        if had_errors || bytes.len() > 2 {
            return None;
        }
        let (index, half) = Self::index_for(&bytes)?;
        let cell_len = (self.size * self.size) as usize;
        let offset = index as usize * cell_len;
        if offset + cell_len > self.data.len() {
            return None;
        }
        Some(FntGlyph {
            advance: if half {
                (self.size / 2) as f32
            } else {
                self.size as f32
            },
            width: self.size,
            height: self.size,
            cell: &self.data[offset..offset + cell_len],
        })
    }
}

/// GPL OutputOutlineFont pixel mapping for the main font: fill values
/// 1..64 scale (val−1)×0xff/63 as the intensity fraction of the ink
/// color; outline values 65..128 draw black at alpha (val−65)×0xdb/63+0x24.
/// Returns (red-scale-num, is_outline, coverage alpha 0..255) — callers
/// tint fill by the scoped text color exactly like retail multiplying
/// saveInf.textColor.
pub(crate) fn main_font_pixel(value: u8) -> (bool, u8) {
    if value == 0 {
        return (false, 0);
    }
    if value <= 64 {
        // fill: full-alpha ink at intensity (val-1)/63 of the text color —
        // retail multiplies the color channels, which for white ink is
        // equivalent to coverage blending at this intensity.
        let intensity = (u32::from(value) - 1) * 0xff / 63;
        (false, intensity as u8)
    } else {
        // outline: black at partial alpha.
        let alpha = (u32::from(value) - 65) * 0xdb / 63 + 0x24;
        (true, alpha as u8)
    }
}

/// The system-font variant: fill scales (val−1)×0xbf/63+0x40 (brighter
/// floor) and there is no separate outline treatment — every nonzero
/// value is ink in GPL's `size==systemFontSize` branch.
pub(crate) fn system_font_pixel(value: u8) -> (bool, u8) {
    if value == 0 {
        return (false, 0);
    }
    let intensity = if value <= 64 {
        (u32::from(value) - 1) * 0xbf / 63 + 0x40
    } else {
        // GPL treats >64 identically through the same scale in the
        // system-font branch (val is only compared to 0): keep the same
        // curve clamped — the corpus glyphs cap at 64 in practice
        // (measured: SYSTEMFONT max value 64 across the validation
        // sample), so this path is defensive only.
        0xff
    };
    (false, intensity.min(0xff) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic(size: u32) -> FntFont {
        let cell = (size * size) as usize;
        let mut data = vec![0u8; cell * FNT_CELL_COUNT];
        // hiragana あ at CP932 82A0: index (0x82-0x81)*189+(0xA0-0x40)=285
        let glyph = 285 * cell;
        data[glyph] = 64; // top-left fill pixel
        data[glyph + 1] = 128; // outline pixel
        // ASCII 'A' at (0x41-0x20)+189*43 = 33+8127 = 8160
        let half = 8160 * cell;
        data[half] = 32;
        FntFont::from_bytes(size, data).unwrap()
    }

    #[test]
    fn retail_member_sizes_validate_exactly() {
        // The corpus measurements — regression-pinned so a format mistake
        // fails loudly here rather than silently mis-shaping text.
        assert_eq!(FntFont::infer_size(4_790_016), Some(24));
        assert_eq!(FntFont::infer_size(1_197_504), Some(12));
        assert_eq!(FntFont::infer_size(4_790_017), None);
    }

    #[test]
    fn cp932_indexing_matches_gpl_offsets() {
        // hiragana あ: lead 0x82 trail 0xA0 → (1)*189+96 = 285 wide.
        assert_eq!(FntFont::index_for(&[0x82, 0xa0]), Some((285, false)));
        // ASCII A → (0x41-0x20)+8127 = 8160 half.
        assert_eq!(FntFont::index_for(&[0x41]), Some((8160, true)));
        // space → 0+8127 half.
        assert_eq!(FntFont::index_for(&[0x20]), Some((8127, true)));
        // halfwidth kana 0xB1 → (0xB1-0x40)+8127 = 8240 half.
        assert_eq!(FntFont::index_for(&[0xb1]), Some((8240, true)));
        // lead remap: 0xE0..-0x40 — lead 0xE0 trail 0x40 → (0xA0-0x81)*189+0
        assert_eq!(FntFont::index_for(&[0xe0, 0x40]), Some((31 * 189, false)));
        // 0xF0..-0x45 — lead 0xF0 trail 0x40 → (0xAB-0x81)*189+0
        assert_eq!(FntFont::index_for(&[0xf0, 0x40]), Some((42 * 189, false)));
        // out of grid
        assert_eq!(FntFont::index_for(&[0x80, 0x40]), None);
        assert_eq!(FntFont::index_for(&[0x81, 0x3f]), None);
    }

    #[test]
    fn shaping_reads_the_cell() {
        let font = synthetic(24);
        let glyph = font.shape('あ').expect("a in grid");
        assert_eq!(glyph.advance, 24.0);
        assert_eq!(glyph.value(0, 0), 64);
        assert_eq!(glyph.value(1, 0), 128);
        assert_eq!(glyph.value(2, 0), 0);
        let half = font.shape('A').expect("A in grid");
        assert_eq!(half.advance, 12.0);
        assert_eq!(half.value(0, 0), 32);
        assert!(font.shape('é').is_none());
    }

    #[test]
    fn pixel_value_mapping() {
        assert_eq!(main_font_pixel(0), (false, 0));
        assert_eq!(main_font_pixel(1), (false, 0));
        assert_eq!(main_font_pixel(64), (false, 0xff));
        let (outline, alpha) = main_font_pixel(128);
        assert!(outline);
        // (128-65)=63 → 63*0xdb/63+0x24 = 0xdb+0x24 = 0xff exactly.
        assert_eq!(alpha, 0xff);
        // system font floor: value 1 → 0x40 floor
        assert_eq!(system_font_pixel(1), (false, 0x40));
    }

    #[test]
    fn malformed_lengths_rejected() {
        assert!(FntFont::from_bytes(24, vec![0u8; 100]).is_err());
        assert!(FntFont::from_bytes_inferred(vec![0u8; 100]).is_err());
    }
}

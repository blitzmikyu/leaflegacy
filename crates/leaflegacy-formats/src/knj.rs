// LVNS3 KNJ bitmap font — the To Heart glyph plane. Format evidence
// (2026-12-24 lane, verified against the retail KNJ_ALL.KNJ member):
// fixed-size records of 72 bytes per glyph, indexed exactly like the
// thfont.tbl glyph table — 24x24 pixels at 1 bit per pixel, row-major,
// 3 bytes per row MSB-first, zero bits are ink. The retail text advance
// constants corroborate the geometry: glyph advance 0x18 (24 px), line
// advance 0x1e (30 px leading).
//
// The format carries no header: byte count / 72 = glyph count, and the
// retail KNJ_ALL.KNJ is exactly 199,368 bytes = 2,769 glyphs — two short
// of the 2,771-entry renewal glyph table (the final two table rows are
// the empty glyph and a padding row, consistent with the table shape).

use leaflegacy_core::{EthornellError, Result};

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

pub const KNJ_GLYPH_WIDTH: usize = 24;
pub const KNJ_GLYPH_HEIGHT: usize = 24;
pub const KNJ_GLYPH_BYTES: usize = 72;

#[derive(Debug, Clone)]
pub struct KnjFont {
    pub glyph_count: usize,
    data: Vec<u8>,
}

impl KnjFont {
    pub fn glyph_count(&self) -> usize {
        self.glyph_count
    }

    /// Test whether pixel (x, y) of glyph `code` is ink. Out-of-range
    /// coordinates or glyph indices return false rather than failing —
    /// the compositor treats missing glyphs as blank.
    pub fn pixel(&self, code: u16, x: usize, y: usize) -> bool {
        if x >= KNJ_GLYPH_WIDTH || y >= KNJ_GLYPH_HEIGHT {
            return false;
        }
        let base = code as usize * KNJ_GLYPH_BYTES;
        if base + KNJ_GLYPH_BYTES > self.data.len() {
            return false;
        }
        let byte = self.data[base + y * 3 + x / 8];
        let bit = (byte >> (7 - (x % 8))) & 1;
        bit == 0
    }

    /// Extract one glyph as a 24x24 boolean bitmap (row-major, true = ink).
    pub fn glyph_bitmap(&self, code: u16) -> Vec<bool> {
        let mut out = vec![false; KNJ_GLYPH_WIDTH * KNJ_GLYPH_HEIGHT];
        for y in 0..KNJ_GLYPH_HEIGHT {
            for x in 0..KNJ_GLYPH_WIDTH {
                out[y * KNJ_GLYPH_WIDTH + x] = self.pixel(code, x, y);
            }
        }
        out
    }
}

pub fn parse_knj(data: &[u8]) -> Result<KnjFont> {
    if data.len() % KNJ_GLYPH_BYTES != 0 {
        return parse_error(format!(
            "KNJ size {} is not a multiple of the 72-byte glyph record",
            data.len()
        ));
    }
    Ok(KnjFont {
        glyph_count: data.len() / KNJ_GLYPH_BYTES,
        data: data.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_multiple_size() {
        assert!(parse_knj(&[0u8; 100]).is_err());
    }

    #[test]
    fn zero_bits_are_ink_msb_first() {
        // one glyph: first byte 0x7f = 0111 1111 — pixel x=0 is ink (bit7=0),
        // x=1 is background (bit6=1).
        let mut data = vec![0xffu8; 72];
        data[0] = 0x7f;
        let font = parse_knj(&data).unwrap();
        assert_eq!(font.glyph_count, 1);
        assert!(font.pixel(0, 0, 0));
        assert!(!font.pixel(0, 1, 0));
        assert!(!font.pixel(0, 8, 0));
    }

    #[test]
    fn out_of_range_is_blank() {
        let font = parse_knj(&[0xffu8; 72]).unwrap();
        assert!(!font.pixel(1, 0, 0));
        assert!(!font.pixel(0, 24, 0));
        assert!(!font.pixel(0, 0, 24));
    }
}

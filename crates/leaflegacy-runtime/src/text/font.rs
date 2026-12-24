use encoding_rs::SHIFT_JIS;
use leaflegacy_core::{EthornellError, Result};

pub(crate) const WIDE_GLYPH_COUNT: usize = 7023;
pub(crate) const HALF_GLYPH_COUNT: usize = 157;

const DOUBLE_BYTE_RANGES: [(u32, u16, u16); 53] = [
    (0, 0x8141, 0x81ac),
    (108, 0x81b8, 0x81bf),
    (116, 0x81c8, 0x81ce),
    (123, 0x81da, 0x81fc),
    (158, 0x824f, 0x8258),
    (168, 0x8260, 0x8279),
    (194, 0x8281, 0x829a),
    (220, 0x829f, 0x82f1),
    (303, 0x8340, 0x8396),
    (390, 0x839f, 0x83b6),
    (414, 0x83bf, 0x83d6),
    (438, 0x8440, 0x8460),
    (471, 0x8470, 0x8491),
    (505, 0x849f, 0x84be),
    (537, 0x8740, 0x8799),
    (627, 0x889f, 0x88fc),
    (721, 0x8940, 0x89fc),
    (910, 0x8a40, 0x8afc),
    (1099, 0x8b40, 0x8bfc),
    (1288, 0x8c40, 0x8cfc),
    (1477, 0x8d40, 0x8dfc),
    (1666, 0x8e40, 0x8efc),
    (1855, 0x8f40, 0x8ffc),
    (2044, 0x9040, 0x90fc),
    (2233, 0x9140, 0x91fc),
    (2422, 0x9240, 0x92fc),
    (2611, 0x9340, 0x93fc),
    (2800, 0x9440, 0x94fc),
    (2989, 0x9540, 0x95fc),
    (3178, 0x9640, 0x96fc),
    (3367, 0x9740, 0x97fc),
    (3556, 0x9840, 0x9872),
    (3607, 0x989f, 0x98fc),
    (3701, 0x9940, 0x99fc),
    (3890, 0x9a40, 0x9afc),
    (4079, 0x9b40, 0x9bfc),
    (4268, 0x9c40, 0x9cfc),
    (4457, 0x9d40, 0x9dfc),
    (4646, 0x9e40, 0x9efc),
    (4835, 0x9f40, 0x9ffc),
    (5024, 0xe040, 0xe0fc),
    (5213, 0xe140, 0xe1fc),
    (5402, 0xe240, 0xe2fc),
    (5591, 0xe340, 0xe3fc),
    (5780, 0xe440, 0xe4fc),
    (5969, 0xe540, 0xe5fc),
    (6158, 0xe640, 0xe6fc),
    (6347, 0xe740, 0xe7fc),
    (6536, 0xe840, 0xe8fc),
    (6725, 0xe940, 0xe9fc),
    (6914, 0xea40, 0xeaa4),
    (7015, 0xf040, 0xf047),
    (7023, 0x8140, 0x8140),
];

const SINGLE_BYTE_RANGES: [(u32, u8, u8); 3] =
    [(0, 0x21, 0x7e), (94, 0xa1, 0xdf), (157, 0x20, 0x20)];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GlyphAddress {
    Wide(u32),
    Half(u32),
    BlankWide,
    BlankHalf,
}

fn lookup_address(cp932: &[u8]) -> Option<GlyphAddress> {
    match cp932 {
        [single] => {
            for (base, start, end) in SINGLE_BYTE_RANGES {
                if *single >= start && *single <= end {
                    let index = base + u32::from(*single - start);
                    if index == 157 {
                        return Some(GlyphAddress::BlankHalf);
                    }
                    return Some(GlyphAddress::Half(index));
                }
            }
            None
        }
        [lead, trail] => {
            let code = (u32::from(*lead) << 8) | u32::from(*trail);
            for (base, start, end) in DOUBLE_BYTE_RANGES {
                if code >= u32::from(start) && code <= u32::from(end) {
                    let index = base + code - u32::from(start);
                    if index == WIDE_GLYPH_COUNT as u32 {
                        return Some(GlyphAddress::BlankWide);
                    }
                    return Some(GlyphAddress::Wide(index));
                }
            }
            None
        }
        _ => None,
    }
}

fn encode_cp932(character: char) -> Option<Vec<u8>> {
    let mut utf8 = [0u8; 4];
    let encoded = character.encode_utf8(&mut utf8);
    let (bytes, _, had_errors) = SHIFT_JIS.encode(encoded);
    if had_errors || bytes.len() > 2 {
        None
    } else {
        Some(bytes.into_owned())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Layout {
    fill_wide_len: usize,
    fill_half_len: usize,
    fill_half_width: u32,
    outline_wide_len: usize,
    outline_half_len: usize,
    outline_width: u32,
    outline_half_width: u32,
}

fn packed_len(width: u32, height: u32) -> Result<usize> {
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or_else(|| EthornellError::Parse("retail font glyph dimensions overflow".into()))?;
    if pixels % 2 != 0 {
        return Err(EthornellError::Parse(
            "retail font glyph has an odd unpacked pixel count".into(),
        ));
    }
    usize::try_from(pixels / 2).map_err(|_| {
        EthornellError::Parse("retail font glyph size does not fit host memory".into())
    })
}

fn row_aligned_packed_len(width: u32, height: u32) -> Result<usize> {
    let row_bytes = u64::from(width + 1) / 2;
    let bytes = row_bytes
        .checked_mul(u64::from(height))
        .ok_or_else(|| EthornellError::Parse("retail font glyph dimensions overflow".into()))?;
    usize::try_from(bytes).map_err(|_| {
        EthornellError::Parse("retail font glyph size does not fit host memory".into())
    })
}

fn layout(size: u32, padding: u32) -> Result<Layout> {
    if size == 0 || size % 2 != 0 || size > 256 || padding > 16 {
        return Err(EthornellError::Parse(format!(
            "unsupported retail font size {size} or padding {padding}"
        )));
    }
    let fill_half_width = size / 2;
    let outline_width = size
        .checked_add(
            padding.checked_mul(2).ok_or_else(|| {
                EthornellError::Parse("retail font outline padding overflow".into())
            })?,
        )
        .ok_or_else(|| EthornellError::Parse("retail font outline width overflow".into()))?;
    let outline_half_width =
        fill_half_width
            .checked_add(padding.checked_mul(2).ok_or_else(|| {
                EthornellError::Parse("retail font outline padding overflow".into())
            })?)
            .ok_or_else(|| EthornellError::Parse("retail font outline width overflow".into()))?;
    Ok(Layout {
        fill_wide_len: packed_len(size, size)?,
        fill_half_len: packed_len(fill_half_width, size)?,
        fill_half_width,
        outline_wide_len: row_aligned_packed_len(outline_width, outline_width)?,
        outline_half_len: row_aligned_packed_len(outline_half_width, outline_width)?,
        outline_width,
        outline_half_width,
    })
}

fn expected_fill_len(layout: Layout) -> Result<usize> {
    layout
        .fill_wide_len
        .checked_mul(WIDE_GLYPH_COUNT)
        .and_then(|wide| {
            layout
                .fill_half_len
                .checked_mul(HALF_GLYPH_COUNT)
                .and_then(|half| wide.checked_add(half))
        })
        .ok_or_else(|| EthornellError::Parse("retail fill font length overflow".into()))
}

fn expected_outline_len(layout: Layout) -> Result<usize> {
    layout
        .outline_wide_len
        .checked_mul(WIDE_GLYPH_COUNT)
        .and_then(|wide| {
            layout
                .outline_half_len
                .checked_mul(HALF_GLYPH_COUNT)
                .and_then(|half| wide.checked_add(half))
        })
        .and_then(|glyphs| glyphs.checked_add(4))
        .ok_or_else(|| EthornellError::Parse("retail outline font length overflow".into()))
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct BitmapSlice<'a> {
    data: &'a [u8],
    pub(crate) width: u32,
    pub(crate) height: u32,
    row_bytes: Option<usize>,
}

impl<'a> BitmapSlice<'a> {
    pub(crate) fn value(&self, x: u32, y: u32) -> u8 {
        if x >= self.width || y >= self.height {
            return 0;
        }
        let (byte_index, low) = if let Some(row_bytes) = self.row_bytes {
            (y as usize * row_bytes + x as usize / 2, x % 2 == 0)
        } else {
            let pixel = y as usize * self.width as usize + x as usize;
            (pixel / 2, pixel % 2 == 0)
        };
        let byte = self.data[byte_index];
        if low { byte & 0x0f } else { byte >> 4 }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RetailGlyph<'a> {
    pub(crate) advance: f32,
    pub(crate) padding: u32,
    pub(crate) fill: Option<BitmapSlice<'a>>,
    pub(crate) outline: Option<BitmapSlice<'a>>,
}

#[derive(Debug, Clone)]
pub struct RetailFont {
    size: u32,
    padding: u32,
    layout: Layout,
    fill: Vec<u8>,
    outline: Option<Vec<u8>>,
}

impl RetailFont {
    pub fn from_parts(size: u32, fill: Vec<u8>, outline: Option<Vec<u8>>) -> Result<Self> {
        let padding = match &outline {
            Some(bytes) => {
                if bytes.len() < 4 {
                    return Err(EthornellError::Parse(
                        "retail outline font is shorter than its padding header".into(),
                    ));
                }
                u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
            }
            None => 0,
        };
        let layout = layout(size, padding)?;
        let expected_fill = expected_fill_len(layout)?;
        if fill.len() != expected_fill {
            return Err(EthornellError::Parse(format!(
                "retail fill font size mismatch: got {} bytes, expected {expected_fill}",
                fill.len()
            )));
        }
        if let Some(bytes) = &outline {
            let expected_outline = expected_outline_len(layout)?;
            if bytes.len() != expected_outline {
                return Err(EthornellError::Parse(format!(
                    "retail outline font size mismatch: got {} bytes, expected {expected_outline}",
                    bytes.len()
                )));
            }
        }
        Ok(Self {
            size,
            padding,
            layout,
            fill,
            outline,
        })
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn padding(&self) -> u32 {
        self.padding
    }

    fn fill_slice(&self, address: GlyphAddress) -> Option<BitmapSlice<'_>> {
        let (offset, width, height, len) = match address {
            GlyphAddress::Wide(index) => (
                index as usize * self.layout.fill_wide_len,
                self.size,
                self.size,
                self.layout.fill_wide_len,
            ),
            GlyphAddress::Half(index) => (
                WIDE_GLYPH_COUNT * self.layout.fill_wide_len
                    + index as usize * self.layout.fill_half_len,
                self.layout.fill_half_width,
                self.size,
                self.layout.fill_half_len,
            ),
            GlyphAddress::BlankWide | GlyphAddress::BlankHalf => return None,
        };
        Some(BitmapSlice {
            data: &self.fill[offset..offset + len],
            width,
            height,
            row_bytes: None,
        })
    }

    fn outline_slice(&self, address: GlyphAddress) -> Option<BitmapSlice<'_>> {
        let outline = self.outline.as_ref()?;
        let wide_section = WIDE_GLYPH_COUNT * self.layout.outline_wide_len;
        let (offset, width, height, len) = match address {
            GlyphAddress::Wide(index) => (
                4 + index as usize * self.layout.outline_wide_len,
                self.layout.outline_width,
                self.layout.outline_width,
                self.layout.outline_wide_len,
            ),
            GlyphAddress::Half(index) => (
                4 + wide_section + index as usize * self.layout.outline_half_len,
                self.layout.outline_half_width,
                self.layout.outline_width,
                self.layout.outline_half_len,
            ),
            GlyphAddress::BlankWide | GlyphAddress::BlankHalf => return None,
        };
        Some(BitmapSlice {
            data: &outline[offset..offset + len],
            width,
            height,
            row_bytes: Some((width as usize + 1) / 2),
        })
    }

    pub(crate) fn shape(&self, character: char) -> Option<RetailGlyph<'_>> {
        let encoded = encode_cp932(character)?;
        let address = lookup_address(&encoded)?;
        let wide = matches!(address, GlyphAddress::Wide(_) | GlyphAddress::BlankWide);
        let advance = if wide {
            self.size as f32
        } else {
            (self.size / 2) as f32
        };
        Some(RetailGlyph {
            advance,
            padding: self.padding,
            fill: self.fill_slice(address),
            outline: self.outline_slice(address),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_font(size: u32, padding: u32) -> (RetailFont, Layout) {
        let probe_layout = layout(size, padding).unwrap();
        let fill_len = expected_fill_len(probe_layout).unwrap();
        let outline_len = expected_outline_len(probe_layout).unwrap();
        let fill = vec![0u8; fill_len];
        let mut outline = vec![0u8; outline_len];
        outline[..4].copy_from_slice(&padding.to_le_bytes());
        (
            RetailFont::from_parts(size, fill, Some(outline)).unwrap(),
            probe_layout,
        )
    }

    #[test]
    fn retail_file_sizes_match_nibble_layout() {
        for (size, expected) in [(14, 695_947), (20, 1_420_300), (28, 2_783_788)] {
            let fill_layout = layout(size, 0).unwrap();
            assert_eq!(expected_fill_len(fill_layout).unwrap(), expected);
        }
        assert_eq!(
            expected_outline_len(layout(14, 1).unwrap()).unwrap(),
            911_508
        );
        assert_eq!(
            expected_outline_len(layout(28, 2).unwrap()).unwrap(),
            3_640_996
        );
    }

    #[test]
    fn cp932_coverage_uses_compact_glyph_indices() {
        assert_eq!(lookup_address(&[0x83, 0x4c]), Some(GlyphAddress::Wide(315)));
        assert_eq!(lookup_address(&[0x81, 0x5b]), Some(GlyphAddress::Wide(26)));
        assert_eq!(lookup_address(&[0x81, 0x63]), Some(GlyphAddress::Wide(34)));
        assert_eq!(lookup_address(&[0x41]), Some(GlyphAddress::Half(32)));
        assert_eq!(lookup_address(&[0xb1]), Some(GlyphAddress::Half(110)));
        assert_eq!(lookup_address(&[0x20]), Some(GlyphAddress::BlankHalf));
        assert_eq!(lookup_address(&[0x81, 0x40]), Some(GlyphAddress::BlankWide));
        assert_eq!(lookup_address(&[0x81, 0xad]), None);
    }

    #[test]
    fn unicode_shapes_reuse_cp932_mapping() {
        let (font, _) = synthetic_font(14, 1);
        assert_eq!(font.shape('キ').unwrap().advance, 14.0);
        assert_eq!(font.shape('!').unwrap().advance, 7.0);
        assert!(font.shape('　').unwrap().fill.is_none());
        assert!(font.shape('é').is_none());
    }

    #[test]
    fn nibble_stream_is_low_pixel_first_and_continuous_across_rows() {
        let size = 14;
        let padding = 1;
        let probe_layout = layout(size, padding).unwrap();
        let fill_len = expected_fill_len(probe_layout).unwrap();
        let mut fill = vec![0u8; fill_len];
        let half_base = WIDE_GLYPH_COUNT * probe_layout.fill_wide_len;
        fill[half_base] = 0x12;
        fill[half_base + 3] = 0x34;
        let mut outline = vec![0u8; expected_outline_len(probe_layout).unwrap()];
        outline[..4].copy_from_slice(&padding.to_le_bytes());
        let font = RetailFont::from_parts(size, fill, Some(outline)).unwrap();
        let glyph = font.shape('!').unwrap();
        let slice = glyph.fill.unwrap();
        assert_eq!((slice.width, slice.height), (7, 14));
        assert_eq!(slice.value(0, 0), 2);
        assert_eq!(slice.value(1, 0), 1);
        assert_eq!(slice.value(6, 0), 4);
        assert_eq!(slice.value(0, 1), 3);
    }

    #[test]
    fn outline_padding_selects_expanded_records() {
        let (font, probe_layout) = synthetic_font(28, 2);
        assert_eq!(font.padding(), 2);
        let glyph = font.shape('キ').unwrap();
        assert_eq!(
            (glyph.fill.unwrap().width, glyph.fill.unwrap().height),
            (28, 28)
        );
        assert_eq!(
            (glyph.outline.unwrap().width, glyph.outline.unwrap().height),
            (32, 32)
        );
        assert_eq!(probe_layout.outline_wide_len, 512);
    }

    #[test]
    fn outline_halfwidth_rows_are_byte_aligned() {
        let size = 14;
        let padding = 1;
        let probe_layout = layout(size, padding).unwrap();
        let fill = vec![0u8; expected_fill_len(probe_layout).unwrap()];
        let mut outline = vec![0u8; expected_outline_len(probe_layout).unwrap()];
        outline[..4].copy_from_slice(&padding.to_le_bytes());
        let half_base = 4 + WIDE_GLYPH_COUNT * probe_layout.outline_wide_len;
        let glyph_base = half_base + 32 * probe_layout.outline_half_len;
        outline[glyph_base + 5] = 0x34;
        let font = RetailFont::from_parts(size, fill, Some(outline)).unwrap();
        let glyph = font.shape('A').unwrap().outline.unwrap();
        assert_eq!((glyph.width, glyph.height), (9, 16));
        assert_eq!(glyph.value(0, 0), 0);
        assert_eq!(glyph.value(0, 1), 4);
        assert_eq!(glyph.value(1, 1), 3);
    }

    #[test]
    fn malformed_lengths_are_rejected() {
        let probe_layout = layout(14, 1).unwrap();
        let fill_len = expected_fill_len(probe_layout).unwrap();
        assert!(RetailFont::from_parts(14, vec![0u8; fill_len + 1], None).is_err());
        let mut outline = vec![0u8; expected_outline_len(probe_layout).unwrap() - 1];
        outline[..4].copy_from_slice(&1u32.to_le_bytes());
        assert!(RetailFont::from_parts(14, vec![0u8; fill_len], Some(outline)).is_err());
    }
}

// LGF image decode for the Kusari/Aruruu generation. Format ground truth is
// the GPL Kusari mirror graphic.cpp ColorBuf::loadLGF plus byte-exact size
// validation against the retail corpus (e.g. B000000.LGF 800x600x24 ->
// exactly 12 + 800*600*3 bytes). Layout: 3-byte 'lgf' magic, u8 bpp,
// u16 width/height/offsetX/offsetY (all little-endian), then for 8/9bpp a
// 256-entry BGRA palette, then top-down rows padded to a 4-byte pitch.
// bpp 24 is BGR triplets; bpp 32 is BGRA quads; bpp 8 is palette indices with
// palette-carried alpha (copy9 semantics: the engine treats palette alpha as
// the pixel alpha for bpp 9, and forces opaque when every palette alpha is
// zero — mirroring the BMP loader lineage this generation descends from).

use byteorder::{ByteOrder, LittleEndian};
use leaflegacy_core::{EthornellError, Result};

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LgfImage {
    pub width: u32,
    pub height: u32,
    pub offset_x: u32,
    pub offset_y: u32,
    pub bpp: u8,
    /// Row-major RGBA8 output, unpadded, top-down.
    pub rgba: Vec<u8>,
}

pub fn decode_lgf(data: &[u8]) -> Result<LgfImage> {
    if data.len() < 12 || &data[..3] != b"lgf" {
        return parse_error("not an LGF image");
    }
    let bpp = data[3];
    let width = u32::from(LittleEndian::read_u16(&data[4..6]));
    let height = u32::from(LittleEndian::read_u16(&data[6..8]));
    let offset_x = u32::from(LittleEndian::read_u16(&data[8..10]));
    let offset_y = u32::from(LittleEndian::read_u16(&data[10..12]));
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        return parse_error(format!("implausible LGF dimensions {width}x{height}"));
    }
    if width as u64 * height as u64 > 64 * 1024 * 1024 {
        return parse_error("LGF pixel count is too large");
    }
    let bytes_per_pixel = match bpp {
        8 | 9 => 1usize,
        24 => 3,
        32 => 4,
        other => return parse_error(format!("unsupported LGF bpp {other}")),
    };
    let paletted = matches!(bpp, 8 | 9);
    let mut position = 12usize;
    let mut palette: Vec<[u8; 4]> = Vec::new();
    let mut palette_opaque = false;
    if paletted {
        if position + 1024 > data.len() {
            return parse_error("truncated LGF palette");
        }
        palette = (0..256)
            .map(|index| {
                let base = position + index * 4;
                [data[base + 2], data[base + 1], data[base], data[base + 3]]
            })
            .collect();
        position += 1024;
        // GPL lineage: when every palette alpha is zero the image is opaque.
        palette_opaque = palette.iter().all(|entry| entry[3] == 0);
    }
    let mut pitch = width as usize * bytes_per_pixel;
    if pitch & 3 != 0 {
        pitch = ((pitch >> 2) + 1) << 2;
    }
    let pixel_bytes = pitch
        .checked_mul(height as usize)
        .ok_or_else(|| EthornellError::Parse("LGF pixel size overflow".into()))?;
    if position + pixel_bytes > data.len() {
        return parse_error(format!(
            "truncated LGF pixels: need {pixel_bytes} at {position}, have {}",
            data.len()
        ));
    }
    let pixels = &data[position..position + pixel_bytes];
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for y in 0..height as usize {
        let row = &pixels[y * pitch..y * pitch + width as usize * bytes_per_pixel];
        for x in 0..width as usize {
            let out = (y * width as usize + x) * 4;
            match bpp {
                24 => {
                    rgba[out] = row[x * 3 + 2];
                    rgba[out + 1] = row[x * 3 + 1];
                    rgba[out + 2] = row[x * 3];
                    rgba[out + 3] = 0xff;
                }
                32 => {
                    rgba[out] = row[x * 4 + 2];
                    rgba[out + 1] = row[x * 4 + 1];
                    rgba[out + 2] = row[x * 4];
                    rgba[out + 3] = row[x * 4 + 3];
                }
                8 | 9 => {
                    let index = usize::from(row[x]);
                    let entry = palette[index];
                    rgba[out] = entry[0];
                    rgba[out + 1] = entry[1];
                    rgba[out + 2] = entry[2];
                    rgba[out + 3] = if bpp == 9 {
                        if palette_opaque { 0xff } else { entry[3] }
                    } else {
                        0xff
                    };
                }
                _ => unreachable!(),
            }
        }
    }
    Ok(LgfImage {
        width,
        height,
        offset_x,
        offset_y,
        bpp,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_24bpp_top_down_rows() {
        let mut data = Vec::new();
        data.extend_from_slice(b"lgf");
        data.push(24);
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&5u16.to_le_bytes());
        data.extend_from_slice(&7u16.to_le_bytes());
        // pitch: width 2 * 3 = 6 -> padded to 8
        for row in 0..2u8 {
            for px in 0..2u8 {
                data.extend_from_slice(&[px, row, 9]);
            }
            data.extend_from_slice(&[0, 0]); // padding
        }
        let image = decode_lgf(&data).unwrap();
        assert_eq!(image.width, 2);
        assert_eq!(image.height, 2);
        assert_eq!(image.offset_x, 5);
        assert_eq!(image.offset_y, 7);
        // first pixel: BGR (0,0,9) -> RGBA (9,0,0,255)
        assert_eq!(&image.rgba[..4], &[9, 0, 0, 255]);
        // second row first pixel: BGR (0,1,9) -> RGBA (9,1,0,255)
        assert_eq!(&image.rgba[8..12], &[9, 1, 0, 255]);
    }

    #[test]
    fn decodes_8bpp_with_opaque_fallback() {
        let mut data = Vec::new();
        data.extend_from_slice(b"lgf");
        data.push(8);
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        let mut palette = vec![0u8; 1024];
        palette[0] = 30; // blue
        palette[1] = 20; // green
        palette[2] = 10; // red
        // alpha all zero -> opaque
        data.extend_from_slice(&palette);
        data.extend_from_slice(&[0u8, 0, 0, 0]); // one index + padding
        let image = decode_lgf(&data).unwrap();
        assert_eq!(&image.rgba[..4], &[10, 20, 30, 255]);
    }
}

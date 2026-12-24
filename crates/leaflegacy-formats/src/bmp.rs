use byteorder::{ByteOrder, LittleEndian};
use encoding_rs::SHIFT_JIS;
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

/// Decoded top-down RGBA image plus the Routes-specific placement metadata
/// carried in otherwise-reserved BMP fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeafBmpImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub bits_per_pixel: u16,
    pub bottom_up: bool,
    /// LOWORD(biXPelsPerMeter), LOWORD(biYPelsPerMeter), meaningful when
    /// bfReserved1 is nonzero.
    pub position: Option<(u32, u32)>,
    /// HIWORD(biXPelsPerMeter), HIWORD(biYPelsPerMeter), meaningful when
    /// bfReserved1 is nonzero.
    pub backing_size: Option<(u32, u32)>,
    /// Whether the 8-bit image carried its second per-pixel alpha plane.
    pub alpha_plane: bool,
}

impl LeafBmpImage {
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        Some([
            self.rgba[index],
            self.rgba[index + 1],
            self.rgba[index + 2],
            self.rgba[index + 3],
        ])
    }
}

fn checked_area(width: u32, height: u32) -> Result<usize> {
    (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4))
        .ok_or_else(|| EthornellError::Parse("BMP dimensions overflow".into()))
}

/// Decode the uncompressed BMP subset used by retail Routes.
///
/// Positive heights are bottom-up and negative heights are top-down. 8-bit
/// index zero is transparent in the behavioral compositor. When bfReserved1 is
/// nonzero, 8-bit payloads have a second plane of per-pixel alpha and the
/// pixels-per-meter fields carry position/backing-canvas metadata instead of
/// physical resolution.
pub fn decode_leaf_bmp(data: &[u8]) -> Result<LeafBmpImage> {
    if data.len() < 54 || &data[..2] != b"BM" {
        return parse_error("not a BMP file");
    }
    let file_size = LittleEndian::read_u32(&data[2..6]) as usize;
    if file_size > data.len() {
        return parse_error("truncated BMP file");
    }
    let reserved1 = LittleEndian::read_u16(&data[6..8]);
    let pixel_offset = LittleEndian::read_u32(&data[10..14]) as usize;
    let dib_size = LittleEndian::read_u32(&data[14..18]) as usize;
    if dib_size < 40 {
        return parse_error(format!("unsupported BMP DIB size {dib_size}"));
    }
    if data.len() < 14 + dib_size || pixel_offset < 14 + dib_size || pixel_offset > data.len() {
        return parse_error("truncated BMP header/palette");
    }
    let width_raw = LittleEndian::read_i32(&data[18..22]);
    let height_raw = LittleEndian::read_i32(&data[22..26]);
    if width_raw <= 0 || height_raw == 0 {
        return parse_error(format!(
            "unsupported BMP dimensions {width_raw}x{height_raw}"
        ));
    }
    let width = width_raw as u32;
    let height = height_raw.unsigned_abs();
    let planes = LittleEndian::read_u16(&data[26..28]);
    let bits_per_pixel = LittleEndian::read_u16(&data[28..30]);
    let compression = LittleEndian::read_u32(&data[30..34]);
    if planes != 1 {
        return parse_error(format!("unsupported BMP plane count {planes}"));
    }
    if compression != 0 {
        return parse_error(format!("unsupported BMP compression {compression}"));
    }
    if !matches!(bits_per_pixel, 8 | 24 | 32) {
        return parse_error(format!("unsupported BMP bit depth {bits_per_pixel}"));
    }

    let x_pels = LittleEndian::read_u32(&data[38..42]);
    let y_pels = LittleEndian::read_u32(&data[42..46]);
    let colors_used = LittleEndian::read_u32(&data[46..50]);
    let bytes_per_pixel = usize::from(bits_per_pixel / 8);
    let row_stride = (width as usize)
        .checked_mul(bytes_per_pixel)
        .and_then(|row| row.checked_add(3))
        .map(|row| row & !3)
        .ok_or_else(|| EthornellError::Parse("BMP row stride overflow".into()))?;
    let plane_bytes = row_stride
        .checked_mul(height as usize)
        .ok_or_else(|| EthornellError::Parse("BMP plane size overflow".into()))?;
    checked_area(width, height)?;

    let has_alpha_plane = bits_per_pixel == 8 && reserved1 != 0;
    let required_planes = if has_alpha_plane { 2 } else { 1 };
    let required_bytes = plane_bytes
        .checked_mul(required_planes)
        .ok_or_else(|| EthornellError::Parse("BMP payload size overflow".into()))?;
    if data.len() - pixel_offset < required_bytes {
        return parse_error(format!(
            "truncated BMP payload: need {required_bytes} bytes at offset {pixel_offset}, have {}",
            data.len() - pixel_offset
        ));
    }

    let mut palette = Vec::new();
    if bits_per_pixel == 8 {
        let palette_start = 14 + dib_size;
        let available_entries = (pixel_offset - palette_start) / 4;
        let declared_entries = if colors_used == 0 {
            256usize
        } else {
            colors_used as usize
        };
        let entries = available_entries.min(declared_entries).min(256);
        if entries == 0 {
            return parse_error("8-bit BMP has no palette entries");
        }
        for index in 0..entries {
            let pos = palette_start + index * 4;
            palette.push([data[pos + 2], data[pos + 1], data[pos]]);
        }
    }

    let bottom_up = height_raw > 0;
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    for y in 0..height as usize {
        let source_y = if bottom_up {
            height as usize - 1 - y
        } else {
            y
        };
        let row_start = pixel_offset + source_y * row_stride;
        let alpha_row_start = pixel_offset + plane_bytes + y * row_stride;
        for x in 0..width as usize {
            let out = (y * width as usize + x) * 4;
            match bits_per_pixel {
                8 => {
                    let color_index = usize::from(data[row_start + x]);
                    let Some(color) = palette.get(color_index) else {
                        return parse_error(format!(
                            "8-bit BMP palette index {color_index} has no palette entry"
                        ));
                    };
                    rgba[out] = color[0];
                    rgba[out + 1] = color[1];
                    rgba[out + 2] = color[2];
                    rgba[out + 3] = if color_index == 0 {
                        0
                    } else if has_alpha_plane {
                        data[alpha_row_start + x]
                    } else {
                        255
                    };
                }
                24 => {
                    let pos = row_start + x * 3;
                    rgba[out] = data[pos + 2];
                    rgba[out + 1] = data[pos + 1];
                    rgba[out + 2] = data[pos];
                    rgba[out + 3] = 255;
                }
                32 => {
                    let pos = row_start + x * 4;
                    rgba[out] = data[pos + 2];
                    rgba[out + 1] = data[pos + 1];
                    rgba[out + 2] = data[pos];
                    rgba[out + 3] = data[pos + 3];
                }
                _ => unreachable!(),
            }
        }
    }

    let semantic_metadata = reserved1 != 0;
    Ok(LeafBmpImage {
        width,
        height,
        rgba,
        bits_per_pixel,
        bottom_up,
        position: semantic_metadata.then(|| (x_pels & 0xffff, y_pels & 0xffff)),
        backing_size: semantic_metadata.then(|| (x_pels >> 16, y_pels >> 16)),
        alpha_plane: has_alpha_plane,
    })
}

fn bmp_metrics(data: &[u8]) -> Result<(usize, usize, usize, usize)> {
    if data.len() < 54 || &data[..2] != b"BM" {
        return parse_error("not a BJR/BMP file");
    }
    let pixel_offset = LittleEndian::read_u32(&data[10..14]) as usize;
    let width_raw = LittleEndian::read_i32(&data[18..22]);
    let height_raw = LittleEndian::read_i32(&data[22..26]);
    let bits_per_pixel = LittleEndian::read_u16(&data[28..30]);
    let compression = LittleEndian::read_u32(&data[30..34]);
    if width_raw <= 0 || height_raw == 0 || bits_per_pixel != 24 || compression != 0 {
        return parse_error(format!(
            "unsupported BJR geometry {width_raw}x{height_raw} bpp={bits_per_pixel} compression={compression}"
        ));
    }
    let width = width_raw as usize;
    let height = height_raw.unsigned_abs() as usize;
    // 24-bit BMP row padding is (4 - (width*3)%4)%4, which is width%4.
    let row_stride = width
        .checked_mul(3)
        .and_then(|row| row.checked_add(width % 4))
        .ok_or_else(|| EthornellError::Parse("BJR row stride overflow".into()))?;
    let required = pixel_offset
        .checked_add(
            row_stride
                .checked_mul(height)
                .ok_or_else(|| EthornellError::Parse("BJR payload size overflow".into()))?,
        )
        .ok_or_else(|| EthornellError::Parse("BJR payload size overflow".into()))?;
    if required > data.len() {
        return parse_error(format!(
            "truncated BJR payload: need {required} bytes, have {}",
            data.len()
        ));
    }
    Ok((width, height, row_stride, pixel_offset))
}

/// Decrypt a retail Routes BJR payload and return BMP bytes. The visited
/// source rows are emitted sequentially; they are not decrypted in place.
/// Retail uses XOR-derived key3, while the GPL ToHeart2 source's visible OR
/// derivation is a known behavioral divergence.
pub fn decrypt_leaf_bjr(data: &[u8], member_name: &str) -> Result<Vec<u8>> {
    let (width, height, row_stride, pixel_offset) = bmp_metrics(data)?;
    let (encoded, _, had_errors) = SHIFT_JIS.encode(member_name);
    if had_errors || encoded.is_empty() {
        return parse_error(format!(
            "BJR member name {member_name:?} is not representable in CP932"
        ));
    }
    let mut key1 = 0x10000i32;
    let mut key2 = 0i32;
    let mut key3 = 0i32;
    for byte in encoded.iter() {
        key1 -= i32::from(*byte);
        key2 += i32::from(*byte);
        key3 ^= i32::from(*byte);
    }

    let mut output = data.to_vec();
    let mut y = (key3.rem_euclid(height as i32)) as usize;
    for output_row in 0..height {
        y = (y + 7) % height;
        let source_row_start = pixel_offset + y * row_stride;
        let output_row_start = pixel_offset + output_row * row_stride;
        for x in 0..width * 3 {
            let source_position = source_row_start + x;
            let output_position = output_row_start + x;
            let source = i32::from(data[source_position]);
            let plain = if x % 2 == 0 {
                (0x100ff - source - key1).rem_euclid(256)
            } else {
                (source - key2 + 0x10000).rem_euclid(256)
            };
            output[output_position] = plain as u8;
        }
    }
    Ok(output)
}

/// Decrypt and decode a retail Routes BJR event image to top-down RGBA.
pub fn decode_leaf_bjr(data: &[u8], member_name: &str) -> Result<LeafBmpImage> {
    let decrypted = decrypt_leaf_bjr(data, member_name)?;
    decode_leaf_bmp(&decrypted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bmp_header(width: i32, height: i32, bpp: u16, pixel_offset: u32, file_size: u32) -> Vec<u8> {
        let mut data = vec![0u8; 54];
        data[..2].copy_from_slice(b"BM");
        data[2..6].copy_from_slice(&file_size.to_le_bytes());
        data[10..14].copy_from_slice(&pixel_offset.to_le_bytes());
        data[14..18].copy_from_slice(&40u32.to_le_bytes());
        data[18..22].copy_from_slice(&width.to_le_bytes());
        data[22..26].copy_from_slice(&height.to_le_bytes());
        data[26..28].copy_from_slice(&1u16.to_le_bytes());
        data[28..30].copy_from_slice(&bpp.to_le_bytes());
        data
    }

    #[test]
    fn decodes_bottom_up_24bit_rows() {
        let mut data = bmp_header(2, 2, 24, 54, 70);
        data.resize(54, 0);
        data.extend_from_slice(&[0, 0, 255, 0, 255, 0, 0, 0]);
        data.extend_from_slice(&[255, 0, 0, 255, 255, 255, 0, 0]);
        let image = decode_leaf_bmp(&data).unwrap();
        assert_eq!(image.pixel(0, 0), Some([0, 0, 255, 255]));
        assert_eq!(image.pixel(1, 0), Some([255, 255, 255, 255]));
        assert_eq!(image.pixel(0, 1), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(1, 1), Some([0, 255, 0, 255]));
        assert!(image.bottom_up);
    }

    #[test]
    fn decodes_top_down_negative_height() {
        let mut data = bmp_header(1, -2, 24, 54, 62);
        data.resize(54, 0);
        data.extend_from_slice(&[30, 20, 10, 0]);
        data.extend_from_slice(&[90, 80, 70, 0]);
        let image = decode_leaf_bmp(&data).unwrap();
        assert!(!image.bottom_up);
        assert_eq!(image.pixel(0, 0), Some([10, 20, 30, 255]));
        assert_eq!(image.pixel(0, 1), Some([70, 80, 90, 255]));
    }

    #[test]
    fn decodes_8bit_metadata_alpha_plane_and_zero_transparency() {
        let pixel_offset = 54 + 3 * 4;
        let file_size = pixel_offset + 16;
        let mut data = bmp_header(2, 2, 8, pixel_offset as u32, file_size as u32);
        data[6..8].copy_from_slice(&1u16.to_le_bytes());
        data[38..42].copy_from_slice(&((32u32 << 16) | 3).to_le_bytes());
        data[42..46].copy_from_slice(&((600u32 << 16) | 40).to_le_bytes());
        data[46..50].copy_from_slice(&3u32.to_le_bytes());
        data.resize(54, 0);
        data.extend_from_slice(&[0, 0, 0, 0]);
        data.extend_from_slice(&[20, 10, 5, 0]);
        data.extend_from_slice(&[200, 100, 50, 0]);
        data.extend_from_slice(&[0, 1, 0, 0]);
        data.extend_from_slice(&[1, 2, 0, 0]);
        data.extend_from_slice(&[77, 64, 0, 0]);
        data.extend_from_slice(&[128, 255, 0, 0]);
        let image = decode_leaf_bmp(&data).unwrap();
        assert_eq!(image.position, Some((3, 40)));
        assert_eq!(image.backing_size, Some((32, 600)));
        assert!(image.alpha_plane);
        assert_eq!(image.pixel(0, 0), Some([5, 10, 20, 77]));
        assert_eq!(image.pixel(1, 0), Some([50, 100, 200, 64]));
        assert_eq!(image.pixel(0, 1), Some([0, 0, 0, 0]));
        assert_eq!(image.pixel(1, 1), Some([5, 10, 20, 255]));
    }

    #[test]
    fn decodes_32bit_alpha() {
        let mut data = bmp_header(1, 1, 32, 54, 58);
        data.resize(54, 0);
        data.extend_from_slice(&[4, 3, 2, 77]);
        let image = decode_leaf_bmp(&data).unwrap();
        assert_eq!(image.pixel(0, 0), Some([2, 3, 4, 77]));
    }

    #[test]
    fn bjr_retail_xor_roundtrip_uses_member_name_key() {
        let name = "h00001.BJR";
        let width = 2usize;
        let height = 2usize;
        let stride = width * 3 + width % 4;
        let pixel_offset = 54usize;
        let file_size = pixel_offset + stride * height;
        let mut plain = bmp_header(2, -2, 24, pixel_offset as u32, file_size as u32);
        plain.resize(pixel_offset, 0);
        plain.extend_from_slice(&[1, 2, 3, 4, 5, 6, 0, 0]);
        plain.extend_from_slice(&[7, 8, 9, 10, 11, 12, 0, 0]);

        let mut encrypted = plain.clone();
        let encoded = name.as_bytes();
        let key1 = 0x10000i32 - encoded.iter().map(|byte| i32::from(*byte)).sum::<i32>();
        let key2: i32 = encoded.iter().map(|byte| i32::from(*byte)).sum();
        let key3 = encoded.iter().fold(0i32, |acc, byte| acc ^ i32::from(*byte));
        assert_eq!((key1, key2, key3), (64923, 613, 45));
        let mut y = key3 as usize % height;
        for output_row in 0..height {
            y = (y + 7) % height;
            let source_row_start = pixel_offset + y * stride;
            let output_row_start = pixel_offset + output_row * stride;
            for x in 0..width * 3 {
                let source_position = source_row_start + x;
                let output_position = output_row_start + x;
                let value = i32::from(plain[output_position]);
                encrypted[source_position] = if x % 2 == 0 {
                    (0xff - value - key1).rem_euclid(256) as u8
                } else {
                    (value + key2).rem_euclid(256) as u8
                };
            }
        }

        assert_eq!(decrypt_leaf_bjr(&encrypted, name).unwrap(), plain);
        let image = decode_leaf_bjr(&encrypted, name).unwrap();
        assert_eq!(image.pixel(0, 0), Some([3, 2, 1, 255]));
        assert_eq!(image.pixel(1, 1), Some([12, 11, 10, 255]));
        assert_ne!(decrypt_leaf_bjr(&encrypted, "H00001.BJR").unwrap(), plain);
    }
}

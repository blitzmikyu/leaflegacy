// Comic Party DCE CZ10 image format. CZ10 is the console-generation RGBA
// image container: 'cz10' magic, u32 frame count, a 16-byte-per-frame table
// (u16 width, u16 height, u32 unknown, u32 compressed size, u32 channels),
// then concatenated row-compressed payloads. Rows are planar (one plane per
// channel, planes ordered B,G,R[,A] within each row band). Each row opens
// with a control byte: 0 = raw, 1 = zlib literal, 2 = zlib + horizontal
// reverse-delta, 3 = zlib + vertical reverse-delta against the previous row.
// Format ground truth: tools/leaflegacy_images.py decode_cz10, validated
// extraction-side against the retail DCE inventory (1,077 members / 3,021
// frames decode with exact pixel accounting).

use byteorder::{ByteOrder, BigEndian, LittleEndian};
use leaflegacy_core::{EthornellError, Result};
use flate2::read::ZlibDecoder;
use serde::Serialize;
use std::io::Read;

pub const CZ10_MAGIC: &[u8; 4] = b"cz10";

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cz10Image {
    pub width: u16,
    pub height: u16,
    pub channels: u32,
    /// Interleaved RGBA pixels, row-major, alpha=255 for 3/1-channel frames.
    pub rgba: Vec<u8>,
}

fn decode_cz10_frame(
    planar_width: usize,
    height: usize,
    channels: usize,
    payload: &[u8],
) -> Result<Vec<u8>> {
    let stride = planar_width * channels;
    let mut rows: Vec<u8> = Vec::with_capacity(stride * height);
    let mut position = 0usize;
    let mut last_line = vec![0u8; stride];
    for y in 0..height {
        if position >= payload.len() {
            return parse_error(format!("CZ10 row {y} is missing"));
        }
        let control = payload[position];
        position += 1;
        let mut line: Vec<u8>;
        match control {
            0 => {
                if position + stride > payload.len() {
                    return parse_error(format!("CZ10 raw row {y} is truncated"));
                }
                line = payload[position..position + stride].to_vec();
                position += stride;
            }
            1..=3 => {
                if position + 2 > payload.len() {
                    return parse_error(format!("CZ10 row {y} is missing its zlib size"));
                }
                let compressed_size = BigEndian::read_u16(&payload[position..position + 2]) as usize;
                position += 2;
                if position + compressed_size > payload.len() {
                    return parse_error(format!("CZ10 row {y} zlib chunk is truncated"));
                }
                let mut decoder = ZlibDecoder::new(&payload[position..position + compressed_size]);
                line = Vec::with_capacity(stride);
                decoder
                    .read_to_end(&mut line)
                    .map_err(|_| EthornellError::Parse(format!("CZ10 row {y} zlib decode failed")))?;
                position += compressed_size;
            }
            other => {
                return parse_error(format!("CZ10 row {y} has unknown control {other}"));
            }
        }
        if line.len() != stride {
            return parse_error(format!(
                "CZ10 row {y} decoded to {} bytes, expected {stride}",
                line.len()
            ));
        }
        if control == 2 {
            for index in 1..stride {
                line[index] = line[index - 1].wrapping_sub(line[index]);
            }
        } else if control == 3 {
            for index in 0..stride {
                line[index] = last_line[index].wrapping_sub(line[index]);
            }
        }
        rows.extend_from_slice(&line);
        last_line = line;
    }
    if position != payload.len() {
        return parse_error(format!(
            "CZ10 frame has {} trailing byte(s)",
            payload.len() - position
        ));
    }
    Ok(rows)
}

/// Decode one frame of a CZ10 member into interleaved RGBA. `frame_index`
/// selects the frame; multi-frame members default to frame 0.
pub fn decode_cz10(data: &[u8], frame_index: Option<usize>) -> Result<Cz10Image> {
    if data.len() < 8 || &data[..4] != CZ10_MAGIC {
        return parse_error("not a CZ10 image");
    }
    let frame_count = LittleEndian::read_u32(&data[4..8]) as usize;
    let table_end = 8 + frame_count * 16;
    if frame_count == 0 || table_end > data.len() {
        return parse_error("truncated or empty CZ10 frame table");
    }
    let index = frame_index.unwrap_or(0);
    if index >= frame_count {
        return parse_error(format!("CZ10 frame {index} outside {frame_count} frames"));
    }
    let table_position = 8 + index * 16;
    let width = LittleEndian::read_u16(&data[table_position..table_position + 2]);
    let height = LittleEndian::read_u16(&data[table_position + 2..table_position + 4]);
    let compressed_size = LittleEndian::read_u32(&data[table_position + 8..table_position + 12]) as usize;
    let channels = LittleEndian::read_u32(&data[table_position + 12..table_position + 16]);
    if width == 0 || height == 0 || channels == 0 {
        return parse_error(format!(
            "unsupported CZ10 frame {index} geometry {width}x{height}x{channels}"
        ));
    }
    // Payload offsets are cumulative across the table order.
    let mut payload_position = table_end;
    for prior in 0..index {
        let prior_size = LittleEndian::read_u32(&data[8 + prior * 16 + 8..8 + prior * 16 + 12]) as usize;
        payload_position += prior_size;
    }
    if payload_position + compressed_size > data.len() {
        return parse_error(format!("truncated CZ10 frame {index} payload"));
    }
    let payload = &data[payload_position..payload_position + compressed_size];
    let planar = decode_cz10_frame(width as usize, height as usize, channels as usize, payload)?;
    let width = width as usize;
    let height = height as usize;
    let pixels = width * height;
    let mut rgba = vec![0u8; pixels * 4];
    match channels {
        4 | 3 => {
            for y in 0..height {
                let base = y * channels as usize * width;
                for x in 0..width {
                    let blue = planar[base + x];
                    let green = planar[base + width + x];
                    let red = planar[base + width * 2 + x];
                    let alpha = if channels == 4 {
                        planar[base + width * 3 + x]
                    } else {
                        255
                    };
                    let out = (y * width + x) * 4;
                    rgba[out] = red;
                    rgba[out + 1] = green;
                    rgba[out + 2] = blue;
                    rgba[out + 3] = alpha;
                }
            }
        }
        1 => {
            for y in 0..height {
                for x in 0..width {
                    let value = planar[y * width + x];
                    let out = (y * width + x) * 4;
                    rgba[out] = value;
                    rgba[out + 1] = value;
                    rgba[out + 2] = value;
                    rgba[out + 3] = 255;
                }
            }
        }
        other => {
            return parse_error(format!("unsupported CZ10 channel count {other}"));
        }
    }
    Ok(Cz10Image {
        width: width as u16,
        height: height as u16,
        channels,
        rgba,
    })
}

/// Return the frame table metadata without decoding pixels.
pub fn cz10_frame_count(data: &[u8]) -> Result<u32> {
    if data.len() < 8 || &data[..4] != CZ10_MAGIC {
        return parse_error("not a CZ10 image");
    }
    Ok(LittleEndian::read_u32(&data[4..8]))
}

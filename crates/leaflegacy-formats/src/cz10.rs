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

// ---------------------------------------------------------------------------
// Forward encoder — the inverse of the validated decoder. Written for the
// Comic Party merge program (1999 adult cels -> DCE cz10 injection); the
// python reference implementation in kotohako tools/comicparty_port.py is the
// cross-validation oracle: encode/decode roundtrips must be pixel-exact
// through BOTH implementations.

use flate2::Compression;
use flate2::write::ZlibEncoder;

/// One frame to encode: interleaved RGBA pixels plus the screen-space
/// position pair packed into the frame-table unknown field.
pub struct Cz10EncodeFrame<'a> {
    pub width: u16,
    pub height: u16,
    pub channels: u32,
    /// Interleaved RGBA, row-major. For 3-channel frames alpha is dropped;
    /// for 1-channel frames only red is used.
    pub rgba: &'a [u8],
    /// Screen position (x, y) packed into the frame table as two u16s.
    pub position: (u16, u16),
}

fn interleaved_to_planar(frame: &Cz10EncodeFrame) -> Vec<u8> {
    let width = frame.width as usize;
    let height = frame.height as usize;
    let channels = frame.channels as usize;
    let mut planar = vec![0u8; width * channels * height];
    for y in 0..height {
        let row_base = y * width * channels;
        for x in 0..width {
            let src = (y * width + x) * 4;
            let red = frame.rgba[src];
            let green = frame.rgba[src + 1];
            let blue = frame.rgba[src + 2];
            let alpha = frame.rgba[src + 3];
            planar[row_base + x] = blue;
            if channels >= 2 {
                planar[row_base + width + x] = green;
            }
            if channels >= 3 {
                planar[row_base + width * 2 + x] = red;
            }
            if channels == 4 {
                planar[row_base + width * 3 + x] = alpha;
            }
        }
    }
    planar
}

fn zlib_compress(data: &[u8]) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    use std::io::Write;
    encoder.write_all(data).expect("zlib write");
    encoder.finish().expect("zlib finish")
}

fn encode_frame_payload(width: usize, height: usize, channels: usize, planar: &[u8]) -> Vec<u8> {
    let stride = width * channels;
    let mut out = Vec::new();
    let mut last_line = vec![0u8; stride];
    for y in 0..height {
        let line = &planar[y * stride..(y + 1) * stride];
        let literal = zlib_compress(line);
        let mut hdelta = vec![0u8; stride];
        hdelta[0] = line[0];
        for i in 1..stride {
            hdelta[i] = line[i - 1].wrapping_sub(line[i]);
        }
        let hcompressed = zlib_compress(&hdelta);
        let vdelta: Vec<u8> = (0..stride)
            .map(|i| last_line[i].wrapping_sub(line[i]))
            .collect();
        let vcompressed = zlib_compress(&vdelta);
        // Pick the smallest encoding; raw is control 0 (no size field).
        let mut best_control = 0u8;
        let mut best: &[u8] = line;
        let mut best_cost = stride + 1;
        for (control, compressed) in [(1u8, &literal), (2, &hcompressed), (3, &vcompressed)] {
            if compressed.len() + 3 < best_cost {
                best_control = control;
                best = compressed;
                best_cost = compressed.len() + 3;
            }
        }
        out.push(best_control);
        if best_control == 0 {
            out.extend_from_slice(best);
        } else {
            out.extend_from_slice(&(best.len() as u16).to_be_bytes());
            out.extend_from_slice(best);
        }
        last_line = line.to_vec();
    }
    out
}

/// Encode frames into a CZ10 member. Frame table shape matches retail:
/// 16-byte entries (u16 width, u16 height, u32 position-pair, u32 compressed
/// size, u32 channels) followed by concatenated payloads in table order.
pub fn encode_cz10(frames: &[Cz10EncodeFrame]) -> Result<Vec<u8>> {
    if frames.is_empty() {
        return parse_error("cannot encode an empty cz10 member");
    }
    let mut table = Vec::with_capacity(frames.len() * 16);
    let mut payloads = Vec::new();
    for frame in frames {
        let width = frame.width as usize;
        let height = frame.height as usize;
        let channels = frame.channels as usize;
        let expected = width * height * 4;
        if frame.rgba.len() != expected {
            return parse_error(format!(
                "frame rgba length {} != {expected} for {}x{}",
                frame.rgba.len(),
                frame.width,
                frame.height
            ));
        }
        if !(1..=4).contains(&channels) {
            return parse_error(format!("unsupported encode channel count {channels}"));
        }
        let planar = interleaved_to_planar(frame);
        let payload = encode_frame_payload(width, height, channels, &planar);
        table.extend_from_slice(&frame.width.to_le_bytes());
        table.extend_from_slice(&frame.height.to_le_bytes());
        let position_pair = u32::from(frame.position.0) | (u32::from(frame.position.1) << 16);
        table.extend_from_slice(&position_pair.to_le_bytes());
        table.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        table.extend_from_slice(&frame.channels.to_le_bytes());
        payloads.push(payload);
    }
    let mut out = Vec::with_capacity(8 + table.len() + payloads.iter().map(Vec::len).sum::<usize>());
    out.extend_from_slice(CZ10_MAGIC);
    out.extend_from_slice(&(frames.len() as u32).to_le_bytes());
    out.extend_from_slice(&table);
    for payload in payloads {
        out.extend_from_slice(&payload);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient_frame(width: u16, height: u16) -> Vec<u8> {
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height as usize {
            for x in 0..width as usize {
                rgba.push((x * 255 / width.max(1) as usize) as u8);
                rgba.push((y * 255 / height.max(1) as usize) as u8);
                rgba.push(((x + y) % 256) as u8);
                rgba.push(255);
            }
        }
        rgba
    }

    #[test]
    fn encode_roundtrip_pixel_exact() {
        let rgba = gradient_frame(64, 48);
        let frame = Cz10EncodeFrame {
            width: 64,
            height: 48,
            channels: 4,
            rgba: &rgba,
            position: (0, 0),
        };
        let encoded = encode_cz10(&[frame]).expect("encode");
        assert_eq!(&encoded[..4], b"cz10");
        let decoded = decode_cz10(&encoded, None).expect("decode");
        assert_eq!(decoded.width, 64);
        assert_eq!(decoded.height, 48);
        assert_eq!(decoded.channels, 4);
        assert_eq!(decoded.rgba, rgba);
    }

    #[test]
    fn encode_roundtrip_fullscreen_adult_cel_shape() {
        // the adult-cel shape: 640x480 x 4 channels, opaque alpha
        let mut rgba = vec![0u8; 640 * 480 * 4];
        for i in 0..640 * 480 {
            rgba[i * 4] = (i % 251) as u8;
            rgba[i * 4 + 1] = (i % 241) as u8;
            rgba[i * 4 + 2] = (i % 233) as u8;
            rgba[i * 4 + 3] = 255;
        }
        let frame = Cz10EncodeFrame {
            width: 640,
            height: 480,
            channels: 4,
            rgba: &rgba,
            position: (0, 0),
        };
        let encoded = encode_cz10(&[frame]).expect("encode");
        let decoded = decode_cz10(&encoded, None).expect("decode");
        assert_eq!(decoded.rgba, rgba);
    }

    #[test]
    fn encode_roundtrip_three_channel_drops_alpha() {
        let rgba = gradient_frame(32, 32);
        let frame = Cz10EncodeFrame {
            width: 32,
            height: 32,
            channels: 3,
            rgba: &rgba,
            position: (0, 0),
        };
        let encoded = encode_cz10(&[frame]).expect("encode");
        let decoded = decode_cz10(&encoded, None).expect("decode");
        assert_eq!(decoded.channels, 3);
        for i in 0..32 * 32 {
            assert_eq!(decoded.rgba[i * 4], rgba[i * 4]);
            assert_eq!(decoded.rgba[i * 4 + 1], rgba[i * 4 + 1]);
            assert_eq!(decoded.rgba[i * 4 + 2], rgba[i * 4 + 2]);
            assert_eq!(decoded.rgba[i * 4 + 3], 255);
        }
    }

    #[test]
    fn encode_empty_rejected() {
        assert!(encode_cz10(&[]).is_err());
    }
}

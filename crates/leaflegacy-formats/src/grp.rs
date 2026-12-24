// Comic Party 1999 palettized image triplet support — the .grp/.c16/.msk
// family consumed by the MES-generation compositor. Port of the validated
// extraction-side reference decoder (tools/leaflegacy_images.py decode_grp /
// parse_c16_palette), with semantics cross-checked against the retail
// loader chain reversed from Comic.exe in the 2026-12-23 lane:
//
// - FUN_00420730 archive member load (the pak1v2 LZSS payload delivered as
//   one contiguous buffer),
// - FUN_004100f0/FUN_004462a0 image-object load: the first four u16s of the
//   .grp payload are read directly as x/y/width/height (positional-v2
//   layout), the companion .c16 is loaded through the extension-swap helper
//   (FUN_00432c30 rewriting the member name with DAT_0046bf20 = ".c16")
//   and pushed into the shared palette system (FUN_0043c120/0043c250 write
//   per-index R/G/B entries + a dirty flag),
// - the .msk companion is loaded only for bustup/scene objects through
//   FUN_00448720 with DAT_004764d4 = ".msk" and consumed by the masked
//   blitters as a per-pixel alpha inverse (extraction-validated: alpha =
//   255 - mask byte).
//
// The compositor itself lives in leaflegacy-vm (comic99scene.rs); this
// module is the byte-format layer only: decode to top-down RGBA with the
// positional metadata retail reads.

use byteorder::{ByteOrder, LittleEndian};
use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;

fn parse_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(message.into()))
}

/// One decoded C16 palette: sparse index → RGB entries. Retail writes each
/// entry into the 256-entry hardware palette at its encoded index
/// (FUN_0043c120/0043c250 per-index loop); missing indices keep whatever
/// the previous image left. For deterministic decode we expose the sparse
/// map and let the compositor resolve the effective palette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct C16Palette {
    /// index → (red, green, blue), file order preserved by insertion.
    pub entries: Vec<(u8, [u8; 3])>,
    /// Payload bytes after the final entry (retail ignores them; corpus
    /// shows zero trailing in practice).
    pub trailing: usize,
}

/// Parse the C16 palette container: u16 count, then count 4-byte entries
/// (index, blue, green, red — the file order validated extraction-side and
/// matching the retail palette-write order; the extraction reference
/// decodes (red,green,blue) = (data[pos+3], data[pos+2], data[pos+1])).
pub fn parse_c16_palette(data: &[u8]) -> Result<C16Palette> {
    if data.len() < 2 {
        return parse_error("truncated C16 palette");
    }
    let count = LittleEndian::read_u16(&data[0..2]) as usize;
    let needed = 2 + count * 4;
    if needed > data.len() {
        return parse_error(format!(
            "truncated C16 palette entries: need {needed}, have {}",
            data.len()
        ));
    }
    let mut entries = Vec::with_capacity(count);
    let mut position = 2;
    for _ in 0..count {
        let index = data[position];
        let blue = data[position + 1];
        let green = data[position + 2];
        let red = data[position + 3];
        entries.push((index, [red, green, blue]));
        position += 4;
    }
    Ok(C16Palette {
        entries,
        trailing: data.len() - position,
    })
}

/// Decoded GRP image in top-down RGBA with the positional-v2 metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GrpImage {
    pub width: u32,
    pub height: u32,
    /// Top-down RGBA, palette-resolved, MSK-alpha applied when present.
    pub rgba: Vec<u8>,
    /// positional-v2 x/y offsets (0,0 for full-screen backgrounds/CGs).
    pub position: (u32, u32),
    /// Raw palette indices before color resolution — the compositor needs
    /// them for palette-effect animation (retail's fade machinery operates
    /// on the 8-bit surface, not RGBA pixels).
    pub indices: Vec<u8>,
    /// Palette entries actually used for resolution (sparse → dense 256).
    pub palette: Vec<[u8; 3]>,
    /// Which alpha source was applied.
    pub alpha_mode: &'static str,
    /// Trailing bytes after the visible rectangle (the extraction lane
    /// documented a fixed-capacity padding family; recorded not modeled).
    pub trailing: usize,
}

impl GrpImage {
    pub fn pixel_count(&self) -> usize {
        (self.width * self.height) as usize
    }
}

fn resolve_palette(entries: &[(u8, [u8; 3])]) -> Vec<[u8; 3]> {
    let mut palette = vec![[0u8; 3]; 256];
    // Grayscale fallback matches the extraction reference for palette-less
    // decode; entries overwrite by index.
    for (i, slot) in palette.iter_mut().enumerate() {
        *slot = [i as u8, i as u8, i as u8];
    }
    for (index, rgb) in entries {
        palette[*index as usize] = *rgb;
    }
    palette
}

/// Decode the positional-v2 GRP layout: u16 x, u16 y, u16 width, u16 height,
/// then width*height palette indices. The raw-v1 4-byte layout exists in
/// the extraction reference for completeness but does not occur in the
/// comic99 corpus — every examined member carries the 8-byte positional
/// header — so we accept both exactly as the python reference does.
///
/// `c16`/`msk` are the companion payloads when present. MSK alpha inversion
/// (alpha = 255 - mask byte) is the extraction-validated semantics: bustup
/// cels composite correctly under it (mask 255 = fully transparent edge,
/// mask 0 = fully opaque body), and retail's masked blit family reads the
/// mask through the same inverted-alpha relationship.
pub fn decode_grp(grp: &[u8], c16: Option<&[u8]>, msk: Option<&[u8]>) -> Result<GrpImage> {
    let mut x_offset = 0u32;
    let mut y_offset = 0u32;
    let (width, height, header_size) = if grp.len() >= 8 {
        let x = LittleEndian::read_u16(&grp[0..2]) as u32;
        let y = LittleEndian::read_u16(&grp[2..4]) as u32;
        let w = LittleEndian::read_u16(&grp[4..6]) as u32;
        let h = LittleEndian::read_u16(&grp[6..8]) as u32;
        if w != 0 && h != 0 && grp.len() >= 8 + (w * h) as usize {
            x_offset = x;
            y_offset = y;
            (w, h, 8usize)
        } else if grp.len() >= 4 {
            let w = LittleEndian::read_u16(&grp[0..2]) as u32;
            let h = LittleEndian::read_u16(&grp[2..4]) as u32;
            if w != 0 && h != 0 && grp.len() >= 4 + (w * h) as usize {
                (w, h, 4usize)
            } else {
                return parse_error(format!(
                    "unrecognized GRP geometry for {} bytes",
                    grp.len()
                ));
            }
        } else {
            return parse_error(format!(
                "unrecognized GRP geometry for {} bytes",
                grp.len()
            ));
        }
    } else {
        return parse_error(format!(
            "unrecognized GRP geometry for {} bytes",
            grp.len()
        ));
    };

    let pixel_count = (width * height) as usize;
    let indices = grp[header_size..header_size + pixel_count].to_vec();
    let trailing = grp.len() - header_size - pixel_count;

    let palette = match c16 {
        Some(bytes) => {
            let parsed = parse_c16_palette(bytes)?;
            resolve_palette(&parsed.entries)
        }
        None => resolve_palette(&[]),
    };

    let alpha: Option<Vec<u8>> = match msk {
        Some(bytes) if bytes.len() >= pixel_count => {
            Some(bytes[..pixel_count].iter().map(|v| 255 - v).collect())
        }
        _ => None,
    };
    let alpha_mode = if alpha.is_some() {
        "inverted-msk-alpha"
    } else {
        "none-or-external-key"
    };

    let mut rgba = vec![0u8; pixel_count * 4];
    for pos in 0..pixel_count {
        let index = indices[pos] as usize;
        let rgb = palette[index];
        rgba[pos * 4] = rgb[0];
        rgba[pos * 4 + 1] = rgb[1];
        rgba[pos * 4 + 2] = rgb[2];
        rgba[pos * 4 + 3] = match &alpha {
            Some(plane) => plane[pos],
            None => 255,
        };
    }

    Ok(GrpImage {
        width,
        height,
        rgba,
        position: (x_offset, y_offset),
        indices,
        palette,
        alpha_mode,
        trailing,
    })
}

/// mu-law decode LUT (ITU-T G.711). The comic99 voice corpus is 22,050 Hz
/// mono 8-bit mu-law WAV per the extraction lane assessment; decode expands
/// each byte to a signed 16-bit sample. Validated byte-exact against the
/// python audioop.ulaw2lin reference across all 256 inputs in the C5 lane.
pub fn mulaw_decode_sample(byte: u8) -> i16 {
    let value = !byte; // G.711 wires are inverted
    let sign = value & 0x80;
    let exponent = (value >> 4) & 0x07;
    let mantissa = value & 0x0f;
    let mut sample = ((mantissa as i32) << 1) + 33;
    sample <<= exponent;
    sample -= 33;
    let sample = sample * 4; // matches the audioop 14-bit output scale
    let sample = sample.clamp(-32768, 32767) as i16;
    if sign != 0 {
        -sample
    } else {
        sample
    }
}

/// Decode a mu-law byte stream to s16le PCM samples.
pub fn mulaw_decode(data: &[u8]) -> Vec<i16> {
    data.iter().map(|b| mulaw_decode_sample(*b)).collect()
}

/// Minimal RIFF WAV inspection for the sound.pak/voice.pak corpus: parse
/// fmt/data chunks, returning format tag, rate, channels, bits, and the
/// data payload range. mu-law is format 7, PCM is format 1 — the corpus
/// mixes both per the extraction assessment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WavInfo {
    pub format_tag: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub bits_per_sample: u16,
    pub data_offset: usize,
    pub data_size: usize,
}

pub fn parse_wav(data: &[u8]) -> Result<WavInfo> {
    if data.len() < 44 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return parse_error("not a RIFF/WAVE file");
    }
    let mut position = 12usize;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data_range: Option<(usize, usize)> = None;
    while position + 8 <= data.len() {
        let id = &data[position..position + 4];
        let size = LittleEndian::read_u32(&data[position + 4..position + 8]) as usize;
        let body = position + 8;
        if body + size > data.len() {
            break;
        }
        if id == b"fmt " && size >= 16 {
            let format_tag = LittleEndian::read_u16(&data[body..body + 2]);
            let channels = LittleEndian::read_u16(&data[body + 2..body + 4]);
            let sample_rate = LittleEndian::read_u32(&data[body + 4..body + 8]);
            let bits = LittleEndian::read_u16(&data[body + 14..body + 16]);
            fmt = Some((format_tag, channels, sample_rate, bits));
        } else if id == b"data" {
            data_range = Some((body, size));
        }
        position = body + size + (size & 1);
    }
    let (format_tag, channels, sample_rate, bits_per_sample) =
        fmt.ok_or_else(|| EthornellError::Parse("WAV missing fmt chunk".into()))?;
    let (data_offset, data_size) =
        data_range.ok_or_else(|| EthornellError::Parse("WAV missing data chunk".into()))?;
    Ok(WavInfo {
        format_tag,
        channels,
        sample_rate,
        bits_per_sample,
        data_offset,
        data_size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c16_palette_parse() {
        // count=2: index 5 red-ish, index 9 blue-ish.
        let mut data = 2u16.to_le_bytes().to_vec();
        data.extend_from_slice(&[5, 30, 20, 10]); // index 5, b=30,g=20,r=10
        data.extend_from_slice(&[9, 3, 2, 1]);
        let palette = parse_c16_palette(&data).unwrap();
        assert_eq!(palette.entries.len(), 2);
        assert_eq!(palette.entries[0], (5, [10, 20, 30]));
        assert_eq!(palette.entries[1], (9, [1, 2, 3]));
        assert_eq!(palette.trailing, 0);
    }

    #[test]
    fn grp_positional_decode() {
        // 2x2 image at (7,9), indices 0..3, palette index1 = red.
        let mut grp = Vec::new();
        grp.extend_from_slice(&7u16.to_le_bytes());
        grp.extend_from_slice(&9u16.to_le_bytes());
        grp.extend_from_slice(&2u16.to_le_bytes());
        grp.extend_from_slice(&2u16.to_le_bytes());
        grp.extend_from_slice(&[0, 1, 2, 3]);
        let mut c16 = 1u16.to_le_bytes().to_vec();
        c16.extend_from_slice(&[1, 0, 0, 255]); // index 1 → red 255
        let image = decode_grp(&grp, Some(&c16), None).unwrap();
        assert_eq!(image.width, 2);
        assert_eq!(image.height, 2);
        assert_eq!(image.position, (7, 9));
        assert_eq!(image.pixel_count(), 4);
        // pixel (1,0) is index 1 → red
        let base = 4;
        assert_eq!(&image.rgba[base..base + 4], &[255, 0, 0, 255]);
        // pixel (0,0) index 0 → grayscale fallback 0,0,0
        assert_eq!(&image.rgba[0..4], &[0, 0, 0, 255]);
    }

    #[test]
    fn grp_msk_inverted_alpha() {
        let mut grp = Vec::new();
        grp.extend_from_slice(&0u16.to_le_bytes());
        grp.extend_from_slice(&0u16.to_le_bytes());
        grp.extend_from_slice(&2u16.to_le_bytes());
        grp.extend_from_slice(&1u16.to_le_bytes());
        grp.extend_from_slice(&[1, 1]);
        let msk = [255u8, 0u8]; // first transparent, second opaque
        let image = decode_grp(&grp, None, Some(&msk)).unwrap();
        assert_eq!(image.rgba[3], 0); // 255-255
        assert_eq!(image.rgba[7], 255); // 255-0
        assert_eq!(image.alpha_mode, "inverted-msk-alpha");
    }

    #[test]
    fn mulaw_boundaries() {
        // Validated byte-exact against python audioop.ulaw2lin across all
        // 256 inputs in the C5 lane: 0xff → 0, 0x00 → -32124, 0x80 → +32124.
        assert_eq!(mulaw_decode_sample(0xff), 0);
        assert_eq!(mulaw_decode_sample(0x00), -32124);
        assert_eq!(mulaw_decode_sample(0x80), 32124);
        assert_eq!(mulaw_decode_sample(0xaa), 5372);
        assert_eq!(mulaw_decode_sample(0x55), -716);
    }

    #[test]
    fn wav_parse_pcm() {
        // minimal PCM wav
        let mut wav = b"RIFF".to_vec();
        wav.extend_from_slice(&0u32.to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // pcm
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&22050u32.to_le_bytes());
        wav.extend_from_slice(&22050u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&8u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&4u32.to_le_bytes());
        wav.extend_from_slice(&[1, 2, 3, 4]);
        let info = parse_wav(&wav).unwrap();
        assert_eq!(info.format_tag, 1);
        assert_eq!(info.sample_rate, 22050);
        assert_eq!(info.data_size, 4);
    }
}

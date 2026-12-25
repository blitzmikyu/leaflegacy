use leaflegacy_core::{EthornellError, Result};
use leaflegacy_formats::{LeafBmpImage, SdtProfile, decode_leaf_bjr, decode_leaf_bmp, decode_lgf};

use crate::resources::LeafResources;

#[derive(Debug, Clone)]
pub struct RoutedImage {
    pub archive_name: String,
    pub member_name: String,
    pub image: LeafBmpImage,
}

fn image_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(format!(
        "leaf-legacy image: {}",
        message.into()
    )))
}

/// Generation-aware archive routing. Routes sessions open BAK.PAK/GRP.PAK
/// and every caller passes those names literally. Kusari sessions open the
/// LAC-generation family (EVENTCG/GPARTS/...): script-facing image opcodes
/// still route through the same logical call sites, so the lookup remaps
/// GRP.PAK/BAK.PAK to the generation archives. The split mirrors the GPL
/// loaders: backgrounds/event CG come from EVENTCG.PAK, system parts and
/// pattern masks from GPARTS.PAK. Character parts (c#### images) live in
/// EVENTCG in this generation per GPL loadLGF(pack_eventcg) calls.
fn route_archive<'a>(resources: &LeafResources, archive_name: &'a str) -> &'a str {
    let _ = resources;
    match archive_name {
        "GRP.PAK" => "EVENTCG.PAK",
        "BAK.PAK" => "EVENTCG.PAK",
        other => other,
    }
}

/// True when the open archive family is the Kusari/Aruruu LAC generation:
/// EVENTCG.PAK open means GRP/BAK lookups must remap.
fn lac_generation(resources: &LeafResources) -> bool {
    resources.archive("EVENTCG.PAK").is_some()
}

fn resolve_archive_name(resources: &LeafResources, archive_name: &str) -> String {
    if lac_generation(resources) {
        route_archive(resources, archive_name).to_string()
    } else {
        archive_name.to_string()
    }
}

/// Probe-aware image lookup for the LAC generation: members of the logical
/// GRP/BAK families can live in EVENTCG.PAK (backgrounds, event bitmaps,
/// character parts) or GPARTS.PAK (system masks/parts) — the GPL loaders
/// key the choice on the call site, but probing is equivalent wherever the
/// member exists in exactly one archive, and retail member naming never
/// collides across the two families.
fn read_image_probed(
    resources: &mut LeafResources,
    archive_name: &str,
    member_name: &str,
) -> Result<RoutedImage> {
    if lac_generation(resources) && matches!(archive_name, "GRP.PAK" | "BAK.PAK") {
        // Exact-member probe first, then the extension candidates in
        // EVENTCG before GPARTS (the dominant family).
        for candidate_archive in ["EVENTCG.PAK", "GPARTS.PAK"] {
            let hit = resources
                .archive(candidate_archive)
                .and_then(|archive| archive.entry(member_name))
                .is_some();
            if hit {
                return read_image(resources, candidate_archive, member_name);
            }
        }
        // Fall through to the primary so the error message names the
        // member coherently.
        return read_image(resources, "EVENTCG.PAK", member_name);
    }
    read_image(resources, archive_name, member_name)
}

pub fn read_image(
    resources: &mut LeafResources,
    archive_name: &str,
    member_name: &str,
) -> Result<RoutedImage> {
    let routed = resolve_archive_name(resources, archive_name);
    let archive_name = routed.as_str();
    let entry = {
        let Some(archive) = resources.archive(archive_name) else {
            return image_error(format!("archive {archive_name} is not open"));
        };
        archive.entry(member_name).cloned().ok_or_else(|| {
            EthornellError::Parse(format!(
                "leaf-legacy image: member {member_name:?} is not present in {archive_name}"
            ))
        })?
    };
    let bytes = {
        let Some(archive) = resources.archive_mut(archive_name) else {
            return image_error(format!("archive {archive_name} is not open"));
        };
        archive.read_entry(&entry)?
    };
    let lower = entry.name.to_ascii_lowercase();
    let image = if lower.ends_with(".bjr") {
        decode_leaf_bjr(&bytes, &entry.name)?
    } else if lower.ends_with(".lgf") {
        let lgf = decode_lgf(&bytes)?;
        // LGF carries the same backing-composition model as the BMP
        // lineage this generation descends from: offsetX/Y position the
        // image in the game canvas. Map into the shared image shape so
        // compositing is generation-neutral.
        LeafBmpImage {
            width: lgf.width,
            height: lgf.height,
            rgba: lgf.rgba,
            bits_per_pixel: u16::from(lgf.bpp),
            bottom_up: false,
            position: Some((lgf.offset_x, lgf.offset_y)),
            backing_size: None,
            alpha_plane: matches!(lgf.bpp, 9 | 32),
        }
    } else {
        decode_leaf_bmp(&bytes)?
    };
    Ok(RoutedImage {
        archive_name: archive_name.to_string(),
        member_name: entry.name,
        image,
    })
}

pub fn read_image_with_extensions(
    resources: &mut LeafResources,
    archive_name: &str,
    stem_or_name: &str,
) -> Result<RoutedImage> {
    let lower = stem_or_name.to_ascii_lowercase();
    if lower.ends_with(".bmp") || lower.ends_with(".bjr") || lower.ends_with(".lgf") {
        return read_image(resources, archive_name, stem_or_name);
    }
    // Generation-neutral probing: Kusari archives carry only .LGF members
    // (uppercase in the retail index), Routes archives only .bmp/.BJR —
    // the two probe sets can never both hit in one archive family.
    let probe_archives: Vec<String> = if lac_generation(resources)
        && matches!(archive_name, "GRP.PAK" | "BAK.PAK")
    {
        vec!["EVENTCG.PAK".to_string(), "GPARTS.PAK".to_string()]
    } else {
        vec![archive_name.to_string()]
    };
    for extension in [".bmp", ".BJR", ".BMP", ".bjr", ".LGF", ".lgf"] {
        let candidate = format!("{stem_or_name}{extension}");
        for probe in &probe_archives {
            let exists = resources
                .archive(probe)
                .and_then(|archive| archive.entry(&candidate))
                .is_some();
            if exists {
                return read_image(resources, probe, &candidate);
            }
        }
    }
    image_error(format!(
        "no BMP/BJR member named {stem_or_name:?} is present in {archive_name}"
    ))
}

pub fn background_member_stem(cg_type: i32, bak_no: i32, main_tone: i32) -> Option<String> {
    if bak_no < 0 {
        return None;
    }
    match cg_type {
        0 => Some(format!("s{:03}{}{}", bak_no / 10, main_tone.max(0), bak_no % 10)),
        1 => Some(format!("v{bak_no:05}")),
        2 => Some(format!("h{bak_no:05}")),
        _ => None,
    }
}

pub fn background_archive(cg_type: i32) -> &'static str {
    if cg_type == 0 { "BAK.PAK" } else { "GRP.PAK" }
}

/// Whether the Kusari `B%03d` background family is present in the open
/// archives. Corpus-measured generation evidence: Kusari EVENTCG.PAK
/// carries B-stems; the Aruruu fan-disc generation (both pieces) ships
/// the retail Routes `s%05d`/`v%05d`/`h%05d` stems inside EVENTCG.PAK
/// instead (S00000/S03820/V00000 measured in both trees). The families
/// are letter-disjoint, so presence-probing the B family is exact — no
/// corpus mixes them.
fn kusari_b_family(resources: &LeafResources) -> bool {
    resources
        .archive("EVENTCG.PAK")
        .map(|archive| {
            archive
                .archive()
                .entries
                .iter()
                .any(|entry| entry.name.to_ascii_uppercase().starts_with('B'))
        })
        .unwrap_or(false)
}

pub fn read_background(
    resources: &mut LeafResources,
    cg_type: i32,
    bak_no: i32,
    main_tone: i32,
) -> Result<Option<RoutedImage>> {
    if lac_generation(resources) {
        if bak_no < 0 {
            return Ok(None);
        }
        if kusari_b_family(resources) {
            // GPL Kusari graphic.cpp g_disp: type 0 backgrounds are
            // B%03d%d%02d (hundreds digit group, tone digit, low pair) in
            // EVENTCG.PAK with a tone-0 fallback when the toned variant is
            // absent; types 1/2 are v%04d%02d / h%04d%02d event CG.
            let stem = match cg_type {
                0 => {
                    let toned = format!("B{:03}{}{:02}", bak_no / 100, main_tone.max(0), bak_no % 100);
                    if main_tone > 0 {
                        let candidate = format!("{toned}.LGF");
                        let present = resources
                            .archive("EVENTCG.PAK")
                            .and_then(|archive| archive.entry(&candidate))
                            .is_some();
                        if present {
                            toned
                        } else {
                            format!("B{:03}0{:02}", bak_no / 100, bak_no % 100)
                        }
                    } else {
                        toned
                    }
                }
                1 => format!("v{:04}{:02}", bak_no / 100, bak_no % 100),
                2 => format!("h{:04}{:02}", bak_no / 100, bak_no % 100),
                _ => return Ok(None),
            };
            return read_image_with_extensions(resources, "EVENTCG.PAK", &stem).map(Some);
        }
        // Aruruu-generation LAC corpus: retail Routes stem shapes inside
        // EVENTCG.PAK. The archive routing still remaps BAK/GRP lookups
        // to the LAC archives (route_archive), so the Routes-generation
        // stem formatting below resolves unchanged.
        let Some(stem) = background_member_stem(cg_type, bak_no, main_tone) else {
            return Ok(None);
        };
        return read_image_with_extensions(resources, background_archive(cg_type), &stem).map(Some);
    }
    let Some(stem) = background_member_stem(cg_type, bak_no, main_tone) else {
        return Ok(None);
    };
    read_image_with_extensions(resources, background_archive(cg_type), &stem).map(Some)
}

pub fn read_event_bitmap(resources: &mut LeafResources, script_name: &str) -> Result<RoutedImage> {
    let trimmed = script_name
        .trim_matches(char::from(0))
        .trim()
        .replace('\\', "/");
    let file_name = trimmed.rsplit('/').next().unwrap_or(trimmed.as_str());
    read_image_with_extensions(resources, "GRP.PAK", file_name)
}

#[cfg(test)]
mod tests {
    use super::background_member_stem;

    #[test]
    fn background_names_follow_routes_retail_convention() {
        assert_eq!(background_member_stem(0, 0, 0).as_deref(), Some("s00000"));
        assert_eq!(background_member_stem(0, 137, 2,).as_deref(), Some("s01327"));
        assert_eq!(background_member_stem(1, 1000, 0).as_deref(), Some("v01000"));
        assert_eq!(background_member_stem(2, 1000, 0).as_deref(), Some("h01000"));
        assert_eq!(background_member_stem(0, -1, 0), None);
    }
}

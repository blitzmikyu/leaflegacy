use leaflegacy_core::{EthornellError, Result};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

use crate::overlay::TextOverlay;

pub const PACK_FORMAT: &str = "kotohako-language-pack";
pub const PACK_FORMAT_VERSION: &str = "1";
pub const PACK_ENGINE: &str = "leaf-legacy";
pub const TEXT_FORMAT: &str = "leaflegacy-text-overlay-v1";
pub const TOKEN_FORMAT: &str = "leaflegacy-normalized-markup-v1";
const MAX_ZIP_BYTES: u64 = 512 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FILES: usize = 4096;
const MAX_MANIFEST_BYTES: u64 = 256 * 1024;

fn pack_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(format!(
        "leaf-legacy pack: {}",
        message.into()
    )))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn require_value<'a>(value: &'a Value, key: &str, context: &str) -> Result<&'a Value> {
    value
        .get(key)
        .ok_or_else(|| EthornellError::Parse(format!("leaf-legacy pack: {context}.{key} missing")))
}

fn require_string<'a>(value: &'a Value, key: &str, context: &str) -> Result<&'a str> {
    require_value(value, key, context)?.as_str().ok_or_else(|| {
        EthornellError::Parse(format!("leaf-legacy pack: {context}.{key} is not a string"))
    })
}

fn require_u64(value: &Value, key: &str, context: &str) -> Result<u64> {
    require_value(value, key, context)?.as_u64().ok_or_else(|| {
        EthornellError::Parse(format!(
            "leaf-legacy pack: {context}.{key} is not an unsigned integer"
        ))
    })
}

fn require_format_version(value: &Value, key: &str, context: &str) -> Result<String> {
    let value = require_value(value, key, context)?;
    if let Some(version) = value.as_str() {
        return Ok(version.to_string());
    }
    if let Some(version) = value.as_u64() {
        return Ok(version.to_string());
    }
    pack_error(format!("{context}.{key} is not a format version"))
}

fn require_array<'a>(value: &'a Value, key: &str, context: &str) -> Result<&'a [Value]> {
    require_value(value, key, context)?
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| {
            EthornellError::Parse(format!("leaf-legacy pack: {context}.{key} is not an array"))
        })
}

fn expect_string(actual: &str, expected: &str, context: &str) -> Result<()> {
    if actual != expected {
        return pack_error(format!("{context} is {actual:?}, expected {expected:?}"));
    }
    Ok(())
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn validate_zip_member_name(name: &str) -> Result<()> {
    if name.is_empty()
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.ends_with('/')
        || name.contains('\\')
    {
        return pack_error(format!("unsafe zip member name {name:?}"));
    }
    for component in name.split('/') {
        if component.is_empty() || component == "." || component == ".." {
            return pack_error(format!("unsafe zip member name {name:?}"));
        }
    }
    if let Some(first) = name.split('/').next() {
        let bytes = first.as_bytes();
        if bytes.len() == 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            return pack_error(format!("absolute drive zip member name {name:?}"));
        }
    }
    Ok(())
}

fn read_zip_files(path: &Path) -> Result<(BTreeMap<String, Vec<u8>>, String)> {
    let metadata = std::fs::metadata(path)?;
    if metadata.len() > MAX_ZIP_BYTES {
        return pack_error(format!("zip exceeds {MAX_ZIP_BYTES} bytes"));
    }
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|error| {
        EthornellError::Parse(format!("leaf-legacy pack: cannot open zip: {error}"))
    })?;
    let mut files = BTreeMap::new();
    let mut total_size = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| {
            EthornellError::Parse(format!("leaf-legacy pack: bad zip entry {index}: {error}"))
        })?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        validate_zip_member_name(&name)?;
        if files.len() >= MAX_FILES {
            return pack_error(format!("contains more than {MAX_FILES} payload files"));
        }
        if entry.size() > MAX_FILE_BYTES {
            return pack_error(format!("member {name} exceeds {MAX_FILE_BYTES} bytes"));
        }
        total_size = total_size
            .checked_add(entry.size())
            .ok_or_else(|| EthornellError::Parse("leaf-legacy pack: size overflow".to_string()))?;
        if total_size > MAX_TOTAL_BYTES {
            return pack_error(format!(
                "uncompressed payload exceeds {MAX_TOTAL_BYTES} bytes"
            ));
        }
        let mut data = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut data)?;
        if data.len() as u64 != entry.size() {
            return pack_error(format!("member {name} decompressed size mismatch"));
        }
        if files.insert(name.clone(), data).is_some() {
            return pack_error(format!("duplicate zip member {name}"));
        }
    }
    let pack_sha256 = sha256_hex(&std::fs::read(path)?);
    Ok((files, pack_sha256))
}

#[derive(Debug, Clone)]
pub struct PackExpectation {
    pub profile: String,
    pub game: String,
    pub required_file_name: String,
    pub required_size: u64,
    pub required_sha256: String,
}

#[derive(Debug, Clone)]
pub struct PackFont {
    pub path: String,
    pub sha256: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct LeafLegacyPack {
    pub path: String,
    pub sha256: String,
    pub format: String,
    pub format_version: String,
    pub engine: String,
    pub profile: String,
    pub game: String,
    pub title: String,
    pub language: String,
    pub version: String,
    pub overlay: TextOverlay,
    pub fonts: Vec<PackFont>,
    pub payload_files: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PackLoadReport {
    pub pack_sha256: String,
    pub profile: String,
    pub game: String,
    pub language: String,
    pub version: String,
    pub text_rows: usize,
    pub payload_files: usize,
    pub font_files: usize,
}

impl LeafLegacyPack {
    pub fn report(&self) -> PackLoadReport {
        PackLoadReport {
            pack_sha256: self.sha256.clone(),
            profile: self.profile.clone(),
            game: self.game.clone(),
            language: self.language.clone(),
            version: self.version.clone(),
            text_rows: self.overlay.len(),
            payload_files: self.payload_files,
            font_files: self.fonts.len(),
        }
    }

    /// Select a deterministic glyph font for the software renderer. WOFF,
    /// WOFF2, and collections remain valid pack inputs but are not consumed by
    /// ab_glyph's FontRef in this first proof.
    pub fn software_font(&self) -> Option<&PackFont> {
        self.fonts.iter().find(|font| {
            let lower = font.path.to_ascii_lowercase();
            lower.ends_with(".ttf") || lower.ends_with(".otf")
        })
    }
}

fn validate_inventory(manifest: &Value, files: &BTreeMap<String, Vec<u8>>) -> Result<usize> {
    let inventory = require_array(manifest, "files", "pack.json")?;
    if inventory.is_empty() {
        return pack_error("files inventory is empty");
    }
    let mut listed = BTreeSet::new();
    for (index, entry) in inventory.iter().enumerate() {
        let context = format!("pack.json.files[{index}]");
        let path = require_string(entry, "path", &context)?;
        validate_zip_member_name(path)?;
        if path == "pack.json" {
            return pack_error("files inventory must not contain pack.json");
        }
        if !listed.insert(path.to_string()) {
            return pack_error(format!("duplicate files inventory path {path}"));
        }
        let expected_size = require_u64(entry, "size", &context)?;
        let expected_sha256 = require_string(entry, "sha256", &context)?;
        if !valid_sha256(expected_sha256) {
            return pack_error(format!("{context}.sha256 is invalid"));
        }
        let Some(bytes) = files.get(path) else {
            return pack_error(format!("inventory member {path} missing from zip"));
        };
        if bytes.len() as u64 != expected_size {
            return pack_error(format!("member {path} size mismatch"));
        }
        if sha256_hex(bytes) != expected_sha256.to_ascii_lowercase() {
            return pack_error(format!("member {path} sha256 mismatch"));
        }
    }
    let actual: BTreeSet<String> = files
        .keys()
        .filter(|name| name.as_str() != "pack.json")
        .cloned()
        .collect();
    if listed != actual {
        let listed_only: Vec<_> = listed.difference(&actual).collect();
        let actual_only: Vec<_> = actual.difference(&listed).collect();
        return pack_error(format!(
            "files inventory differs from zip payload (listed-only {listed_only:?}, actual-only {actual_only:?})"
        ));
    }
    Ok(listed.len())
}

fn validate_source(manifest: &Value, expectation: &PackExpectation) -> Result<()> {
    let source = require_value(manifest, "source", "pack.json")?;
    let required_files = require_array(source, "required_files", "pack.json.source")?;
    if required_files.len() != 1 {
        return pack_error("source.required_files must contain exactly one archive");
    }
    let required = &required_files[0];
    let context = "pack.json.source.required_files[0]";
    let required_path = require_string(required, "path", context)?;
    if required_path.contains('/')
        || required_path.contains('\\')
        || required_path == "."
        || required_path == ".."
    {
        return pack_error(format!("unsafe source path {required_path:?}"));
    }
    if !required_path.eq_ignore_ascii_case(&expectation.required_file_name) {
        return pack_error(format!(
            "source path {required_path:?} does not match {:?}",
            expectation.required_file_name
        ));
    }
    let required_size = require_u64(required, "size", context)?;
    if required_size != expectation.required_size {
        return pack_error(format!(
            "source size {required_size} does not match runtime archive {}",
            expectation.required_size
        ));
    }
    let required_sha256 = require_string(required, "sha256", context)?;
    if !valid_sha256(required_sha256) {
        return pack_error("source sha256 is invalid");
    }
    if !required_sha256.eq_ignore_ascii_case(&expectation.required_sha256) {
        return pack_error("source required_files sha256 does not match runtime archive");
    }
    let leaf = require_value(manifest, "leaf_legacy", "pack.json")?;
    expect_string(
        require_string(leaf, "source_archive_sha256", "pack.json.leaf_legacy")?,
        required_sha256,
        "pack.json.leaf_legacy.source_archive_sha256",
    )?;
    Ok(())
}

fn validate_text_header(
    text: &str,
    expected_profile: &str,
    expected_language: &str,
    expected_rows: usize,
) -> Result<()> {
    let first_line = text
        .lines()
        .next()
        .ok_or_else(|| EthornellError::Parse("leaf-legacy pack: empty text payload".to_string()))?;
    let header: Value = serde_json::from_str(first_line).map_err(|error| {
        EthornellError::Parse(format!("leaf-legacy pack: bad text header: {error}"))
    })?;
    expect_string(
        require_string(&header, "format", "text header")?,
        TEXT_FORMAT,
        "text header format",
    )?;
    expect_string(
        require_string(&header, "profile", "text header")?,
        expected_profile,
        "text header profile",
    )?;
    expect_string(
        require_string(&header, "language", "text header")?,
        expected_language,
        "text header language",
    )?;
    let rows = require_u64(&header, "rows", "text header")?;
    if rows != expected_rows as u64 {
        return pack_error(format!(
            "text header rows {rows} does not match parsed overlay rows {expected_rows}"
        ));
    }
    Ok(())
}

fn collect_fonts(files: &BTreeMap<String, Vec<u8>>) -> Vec<PackFont> {
    files
        .iter()
        .filter(|(path, _)| {
            let lower = path.to_ascii_lowercase();
            lower.starts_with("fonts/")
                && (lower.ends_with(".ttf")
                    || lower.ends_with(".otf")
                    || lower.ends_with(".ttc")
                    || lower.ends_with(".woff")
                    || lower.ends_with(".woff2"))
        })
        .map(|(path, data)| PackFont {
            path: path.clone(),
            sha256: sha256_hex(data),
            data: data.clone(),
        })
        .collect()
}

/// Mount and validate a leaf-legacy overlay pack for the currently loaded
/// runtime archive. This validates the unified manifest, source identity,
/// payload inventory hashes, normalized text header, and text rows before
/// exposing the overlay to the VM.
pub fn read_pack(path: &Path, expectation: &PackExpectation) -> Result<LeafLegacyPack> {
    let (files, pack_sha256) = read_zip_files(path)?;
    let manifest_bytes = files
        .get("pack.json")
        .ok_or_else(|| EthornellError::Parse("leaf-legacy pack: pack.json missing".to_string()))?;
    if manifest_bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return pack_error(format!("pack.json exceeds {MAX_MANIFEST_BYTES} bytes"));
    }
    let manifest: Value = serde_json::from_slice(manifest_bytes).map_err(|error| {
        EthornellError::Parse(format!("leaf-legacy pack: bad pack.json: {error}"))
    })?;

    let format = require_string(&manifest, "format", "pack.json")?.to_string();
    expect_string(&format, PACK_FORMAT, "pack.json.format")?;
    let format_version = require_format_version(&manifest, "format_version", "pack.json")?;
    expect_string(
        &format_version,
        PACK_FORMAT_VERSION,
        "pack.json.format_version",
    )?;
    let engine = require_string(&manifest, "engine", "pack.json")?.to_string();
    expect_string(&engine, PACK_ENGINE, "pack.json.engine")?;
    let profile = require_string(&manifest, "profile", "pack.json")?.to_string();
    expect_string(&profile, &expectation.profile, "pack.json.profile")?;
    let game = require_string(&manifest, "game", "pack.json")?.to_string();
    expect_string(&game, &expectation.game, "pack.json.game")?;
    let language = require_string(&manifest, "language", "pack.json")?.to_string();
    let version = require_string(&manifest, "version", "pack.json")?.to_string();
    let title = require_string(&manifest, "title", "pack.json")?.to_string();
    validate_source(&manifest, expectation)?;

    let leaf = require_value(&manifest, "leaf_legacy", "pack.json")?;
    expect_string(
        require_string(leaf, "text_format", "pack.json.leaf_legacy")?,
        TEXT_FORMAT,
        "pack.json.leaf_legacy.text_format",
    )?;
    expect_string(
        require_string(leaf, "token_format", "pack.json.leaf_legacy")?,
        TOKEN_FORMAT,
        "pack.json.leaf_legacy.token_format",
    )?;

    let payload_files = validate_inventory(&manifest, &files)?;
    let payload = require_value(&manifest, "payload", "pack.json")?;
    let text_path = require_string(payload, "text", "pack.json.payload")?;
    let expected_text_path = format!("text/{language}.jsonl");
    if text_path != expected_text_path {
        return pack_error(format!(
            "payload.text {text_path:?} does not match {expected_text_path:?}"
        ));
    }
    let text_bytes = files
        .get(text_path)
        .ok_or_else(|| EthornellError::Parse(format!("leaf-legacy pack: {text_path} missing")))?;
    let text = std::str::from_utf8(text_bytes).map_err(|error| {
        EthornellError::Parse(format!(
            "leaf-legacy pack: text payload is not UTF-8: {error}"
        ))
    })?;
    let overlay = TextOverlay::parse_jsonl(text, &format!("{}:{text_path}", path.display()))?;
    validate_text_header(text, &profile, &language, overlay.len())?;

    Ok(LeafLegacyPack {
        path: path.display().to_string(),
        sha256: pack_sha256,
        format,
        format_version,
        engine,
        profile,
        game,
        title,
        language,
        version,
        overlay,
        fonts: collect_fonts(&files),
        payload_files,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    fn synthetic_pack(path: &Path, source_sha256: &str) {
        let text = concat!(
            "{\"format\":\"leaflegacy-text-overlay-v1\",\"profile\":\"kcap-routes\",\"language\":\"en\",\"rows\":1}\n",
            "{\"id\":\"synthetic\",\"key\":{\"member\":\"00010.SDT\",\"instruction_offset\":46,\"string_index\":0},\"target\":\"Overlay integration probe.{br}\"}\n"
        );
        let manifest = serde_json::json!({
            "format": PACK_FORMAT,
            "format_version": 1,
            "engine": PACK_ENGINE,
            "profile": "kcap-routes",
            "game": "routes-dvd-jp",
            "title": "Routes",
            "language": "en",
            "version": "test",
            "source": {"required_files": [{"path": "SDT.PAK", "size": 7, "sha256": source_sha256}]},
            "payload": {"text": "text/en.jsonl"},
            "leaf_legacy": {
                "text_format": TEXT_FORMAT,
                "token_format": TOKEN_FORMAT,
                "source_archive_sha256": source_sha256
            },
            "files": [{"path": "text/en.jsonl", "size": text.len(), "sha256": sha256_hex(text.as_bytes())}]
        });
        let file = File::create(path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer.start_file("pack.json", options).unwrap();
        writer
            .write_all(serde_json::to_string(&manifest).unwrap().as_bytes())
            .unwrap();
        writer.start_file("text/en.jsonl", options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
        writer.finish().unwrap();
    }

    #[test]
    fn loads_valid_pack_and_rejects_source_mismatch() {
        let source_sha256 = sha256_hex(b"archive");
        let path = std::env::temp_dir().join(format!(
            "leaflegacy-pack-test-{}-{}.zip",
            std::process::id(),
            1
        ));
        synthetic_pack(&path, &source_sha256);
        let expectation = PackExpectation {
            profile: "kcap-routes".to_string(),
            game: "routes-dvd-jp".to_string(),
            required_file_name: "SDT.PAK".to_string(),
            required_size: 7,
            required_sha256: source_sha256.clone(),
        };
        let pack = read_pack(&path, &expectation).unwrap();
        assert_eq!(pack.overlay.len(), 1);
        let mut bad = expectation.clone();
        bad.required_sha256 = sha256_hex(b"different");
        assert!(read_pack(&path, &bad).is_err());
        let _ = std::fs::remove_file(path);
    }
}

use leaflegacy_core::{EthornellError, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

fn normalize_member(name: &str) -> String {
    name.replace(char::from(92u8), "/").to_ascii_uppercase()
}

/// Structured text replacements keyed the same way as kotohako leaf-legacy
/// overlay packs: archive member plus zero-based SDT instruction offset.
#[derive(Debug, Clone, Default)]
pub struct TextOverlay {
    replacements: HashMap<(String, u32, u32), String>,
}

impl TextOverlay {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.replacements.len()
    }

    pub fn is_empty(&self) -> bool {
        self.replacements.is_empty()
    }

    pub fn insert(
        &mut self,
        member: &str,
        instruction_offset: u32,
        string_index: u32,
        target: String,
    ) -> Result<()> {
        let key = (normalize_member(member), instruction_offset, string_index);
        if self.replacements.insert(key.clone(), target).is_some() {
            return Err(EthornellError::Parse(format!(
                "duplicate overlay key {:?} at instruction {}",
                key.0, key.1
            )));
        }
        Ok(())
    }

    pub fn replacement(
        &self,
        member: &str,
        instruction_offset: usize,
        string_index: usize,
    ) -> Option<&str> {
        self.replacements
            .get(&(
                normalize_member(member),
                instruction_offset as u32,
                string_index as u32,
            ))
            .map(String::as_str)
    }

    /// Read an extracted pack text JSONL payload. Rows without a target/key,
    /// including the format header row, are ignored.
    pub fn read_jsonl(path: &Path) -> Result<Self> {
        let input = fs::read_to_string(path)?;
        Self::parse_jsonl(&input, &path.display().to_string())
    }

    /// Parse overlay JSONL already mounted from a language pack.
    pub fn parse_jsonl(input: &str, label: &str) -> Result<Self> {
        let mut overlay = Self::empty();
        for (line_index, line) in input.lines().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let row: Value = serde_json::from_str(line).map_err(|error| {
                EthornellError::Parse(format!(
                    "overlay JSONL {label} line {} is invalid JSON: {error}",
                    line_index + 1
                ))
            })?;
            let Some(target) = row.get("target").and_then(Value::as_str) else {
                continue;
            };
            if target.is_empty() {
                continue;
            }
            let key = row.get("key").ok_or_else(|| {
                EthornellError::Parse(format!(
                    "overlay JSONL {label} line {} has a target without key",
                    line_index + 1
                ))
            })?;
            let member = key.get("member").and_then(Value::as_str).ok_or_else(|| {
                EthornellError::Parse(format!(
                    "overlay JSONL {label} line {} key lacks member",
                    line_index + 1
                ))
            })?;
            let instruction_offset = key
                .get("instruction_offset")
                .and_then(Value::as_u64)
                .ok_or_else(|| {
                    EthornellError::Parse(format!(
                        "overlay JSONL {label} line {} key lacks instruction_offset",
                        line_index + 1
                    ))
                })?;
            let instruction_offset = u32::try_from(instruction_offset).map_err(|_| {
                EthornellError::Parse(format!(
                    "overlay JSONL {label} line {} instruction_offset exceeds u32",
                    line_index + 1
                ))
            })?;
            let string_index = key.get("string_index").and_then(Value::as_u64).unwrap_or(0);
            let string_index = u32::try_from(string_index).map_err(|_| {
                EthornellError::Parse(format!(
                    "overlay JSONL {label} line {} string_index exceeds u32",
                    line_index + 1
                ))
            })?;
            overlay.insert(member, instruction_offset, string_index, target.to_string())?;
        }
        Ok(overlay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_lookup_is_case_insensitive() {
        let mut overlay = TextOverlay::empty();
        overlay
            .insert("00010.SDT", 46, 0, "English".into())
            .unwrap();
        assert_eq!(overlay.replacement("00010.sdt", 46, 0), Some("English"));
        assert_eq!(overlay.replacement("00010.sdt", 46, 1), None);
    }
}

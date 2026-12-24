use byteorder::{ByteOrder, LittleEndian};
use leaflegacy_core::{EthornellError, Result};
use leaflegacy_formats::{
    KCAPV2_ENTRY_SIZE, KcapArchive, KcapEntry, LacArchive, LacEntry, decompress_kcap_lzss,
    decompress_lac_lzss, parse_kcapv2_index, parse_lac_index,
};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

fn resource_error<T>(message: impl Into<String>) -> Result<T> {
    Err(EthornellError::Parse(format!(
        "leaf-legacy resource: {}",
        message.into()
    )))
}

/// File-backed KCAPv2/LAC-inner archive. Only the fixed-size index is
/// resident; member payloads are seek/read/decompressed on demand so
/// GRP.PAK/BAK.PAK do not require hundreds of MiB of host memory. The
/// container generation is auto-detected from the magic bytes: LAC-inner
/// archives (the Kusari/Aruruu generation) normalize their 40-byte entries
/// into the KcapEntry shape with entry_type 2 marking the zero-ring LAC
/// LZSS variant, so consumers keep one lookup API across both generations.
pub struct KcapFile {
    pub path: PathBuf,
    file: File,
    archive: KcapArchive,
    file_len: u64,
}

impl KcapFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let mut file = File::open(&path)?;
        let file_len = file.metadata()?.len();
        let mut header = [0u8; 8];
        file.read_exact(&mut header)?;
        if &header[..4] == b"LAC\0" {
            let count = LittleEndian::read_u32(&header[4..8]) as usize;
            let table_size = 8usize
                .checked_add(
                    count
                        .checked_mul(leaflegacy_formats::lac::LAC_ENTRY_SIZE)
                        .ok_or_else(|| {
                            EthornellError::Parse("LAC index size overflow".into())
                        })?,
                )
                .ok_or_else(|| EthornellError::Parse("LAC index size overflow".into()))?;
            if count > 1_000_000 || table_size as u64 > file_len {
                return resource_error(format!(
                    "{} has a truncated or implausible LAC index",
                    path.display()
                ));
            }
            let mut table = vec![0u8; table_size];
            file.seek(SeekFrom::Start(0))?;
            file.read_exact(&mut table)?;
            let lac = parse_lac_index(&table)?;
            let mut entries = Vec::with_capacity(lac.entries.len());
            for entry in &lac.entries {
                let end = u64::from(entry.offset) + u64::from(entry.pack_size);
                if end > file_len {
                    return resource_error(format!(
                        "{} member {:?} is outside the archive",
                        path.display(),
                        entry.name
                    ));
                }
                entries.push(KcapEntry {
                    index: entry.index,
                    entry_type: if entry.compressed { 2 } else { 0 },
                    name: entry.name.clone(),
                    offset: entry.offset,
                    size: entry.pack_size,
                });
            }
            return Ok(Self {
                path,
                file,
                archive: KcapArchive {
                    entries,
                    table_size,
                },
                file_len,
            });
        }
        if &header[..4] != b"KCAP" {
            return resource_error(format!(
                "{} is not a KCAP or LAC archive",
                path.display()
            ));
        }
        let count = LittleEndian::read_u32(&header[4..8]) as usize;
        let table_size = 8usize
            .checked_add(
                count
                    .checked_mul(KCAPV2_ENTRY_SIZE)
                    .ok_or_else(|| EthornellError::Parse("KCAP index size overflow".into()))?,
            )
            .ok_or_else(|| EthornellError::Parse("KCAP index size overflow".into()))?;
        if count > 1_000_000 || table_size as u64 > file_len {
            return resource_error(format!(
                "{} has a truncated or implausible KCAP index",
                path.display()
            ));
        }
        let mut table = vec![0u8; table_size];
        file.seek(SeekFrom::Start(0))?;
        file.read_exact(&mut table)?;
        let archive = parse_kcapv2_index(&table)?;
        for entry in &archive.entries {
            let end = u64::from(entry.offset) + u64::from(entry.size);
            if end > file_len {
                return resource_error(format!(
                    "{} member {:?} is outside the archive",
                    path.display(),
                    entry.name
                ));
            }
        }
        Ok(Self {
            path,
            file,
            archive,
            file_len,
        })
    }

    pub fn archive(&self) -> &KcapArchive {
        &self.archive
    }

    pub fn file_len(&self) -> u64 {
        self.file_len
    }

    pub fn entry(&self, name: &str) -> Option<&KcapEntry> {
        self.archive.find_entry(name)
    }

    pub fn read_entry(&mut self, entry: &KcapEntry) -> Result<Vec<u8>> {
        if entry.size == 0 {
            return Ok(Vec::new());
        }
        let end = u64::from(entry.offset) + u64::from(entry.size);
        if end > self.file_len {
            return resource_error(format!(
                "{} member {:?} is outside the archive",
                self.path.display(),
                entry.name
            ));
        }
        let mut stored = vec![0u8; entry.size as usize];
        self.file.seek(SeekFrom::Start(u64::from(entry.offset)))?;
        self.file.read_exact(&mut stored)?;
        match entry.entry_type {
            0 => Ok(stored),
            1 => {
                if stored.len() < 8 {
                    return resource_error(format!(
                        "truncated compressed KCAP member {:?}",
                        entry.name
                    ));
                }
                let compressed_size = LittleEndian::read_u32(&stored[..4]) as usize;
                let original_size = LittleEndian::read_u32(&stored[4..8]) as usize;
                if compressed_size != stored.len() {
                    return resource_error(format!(
                        "KCAP compressed-size mismatch for {:?}",
                        entry.name
                    ));
                }
                decompress_kcap_lzss(&stored[8..], original_size)
            }
            2 => decompress_lac_lzss(&stored),
            value => resource_error(format!(
                "unsupported KCAP entry type {value} for {:?}",
                entry.name
            )),
        }
    }

    pub fn read_member(&mut self, name: &str) -> Result<Vec<u8>> {
        let entry = self.entry(name).cloned().ok_or_else(|| {
            EthornellError::Parse(format!(
                "member {name:?} is not present in {}",
                self.path.display()
            ))
        })?;
        self.read_entry(&entry)
    }
}

/// Named collection of file-backed archives discovered in one game-data
/// directory. Lookup of both archive filenames and member names is
/// case-insensitive; archive spelling remains available through entries.
pub struct LeafResources {
    archives: BTreeMap<String, KcapFile>,
}

impl LeafResources {
    /// Archive-less instance for tests and degrading hosts: every member
    /// lookup misses, which the application layers treat as retail's
    /// not-found early returns.
    pub fn empty() -> Self {
        Self {
            archives: BTreeMap::new(),
        }
    }

    pub fn open_selected(directory: impl AsRef<Path>, names: &[&str]) -> Result<Self> {
        let directory = directory.as_ref();
        let mut found: BTreeMap<String, PathBuf> = BTreeMap::new();
        for item in std::fs::read_dir(directory)? {
            let item = item?;
            if !item.file_type()?.is_file() {
                continue;
            }
            let file_name_os = item.file_name();
            let Some(file_name) = file_name_os.to_str() else {
                continue;
            };
            let upper = file_name.to_ascii_uppercase();
            if names.iter().any(|name| name.eq_ignore_ascii_case(file_name)) {
                if found.insert(upper.clone(), item.path()).is_some() {
                    return resource_error(format!(
                        "duplicate case-variant archive {file_name:?} in {}",
                        directory.display()
                    ));
                }
            }
        }
        let mut archives = BTreeMap::new();
        for name in names {
            let upper = name.to_ascii_uppercase();
            let Some(path) = found.get(&upper) else {
                return resource_error(format!(
                    "required archive {name} is missing from {}",
                    directory.display()
                ));
            };
            archives.insert(upper.clone(), KcapFile::open(path)?);
        }
        Ok(Self { archives })
    }

    /// Like open_selected, but missing archives are skipped instead of
    /// failing. Used for optional families (audio archives) whose absence
    /// must not kill the session — scripts referencing missing members
    /// degrade to no-ops, matching retail's not-found early returns.
    pub fn open_selected_optional(
        directory: impl AsRef<Path>,
        required: &[&str],
        optional: &[&str],
    ) -> Result<Self> {
        let directory = directory.as_ref();
        let mut resources = Self::open_selected(directory, required)?;
        for item in std::fs::read_dir(directory)? {
            let item = item?;
            if !item.file_type()?.is_file() {
                continue;
            }
            let Some(file_name) = item.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if optional.iter().any(|name| name.eq_ignore_ascii_case(&file_name)) {
                let upper = file_name.to_ascii_uppercase();
                if !resources.archives.contains_key(&upper) {
                    resources
                        .archives
                        .insert(upper, KcapFile::open(item.path())?);
                }
            }
        }
        Ok(resources)
    }

    pub fn archive(&self, name: &str) -> Option<&KcapFile> {
        self.archives.get(&name.to_ascii_uppercase())
    }

    pub fn archive_mut(&mut self, name: &str) -> Option<&mut KcapFile> {
        self.archives.get_mut(&name.to_ascii_uppercase())
    }

    pub fn read_member(&mut self, archive_name: &str, member_name: &str) -> Result<Vec<u8>> {
        let Some(archive) = self.archive_mut(archive_name) else {
            return resource_error(format!("archive {archive_name} is not open"));
        };
        archive.read_member(member_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use leaflegacy_formats::write_kcapv2_uncompressed;

    #[test]
    fn file_backed_archive_reads_member_without_archive_image() {
        let blob = write_kcapv2_uncompressed(&[(1, "test.bin".into(), b"payload".to_vec())]).unwrap();
        let path = std::env::temp_dir().join(format!(
            "leaflegacy-streaming-test-{}.pak",
            std::process::id()
        ));
        std::fs::write(&path, &blob).unwrap();
        let mut archive = KcapFile::open(&path).unwrap();
        assert_eq!(archive.archive().entries.len(), 1);
        assert_eq!(archive.read_member("TEST.BIN").unwrap(), b"payload");
        assert!(archive.read_member("missing.bin").is_err());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn selected_archives_use_case_insensitive_filenames() {
        let root = std::env::temp_dir().join(format!(
            "leaflegacy-resource-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let blob = write_kcapv2_uncompressed(&[(1, "x".into(), b"y".to_vec())]).unwrap();
        std::fs::write(root.join("grp.pak"), blob).unwrap();
        let mut resources = LeafResources::open_selected(&root, &["GRP.PAK"]).unwrap();
        assert_eq!(resources.read_member("GRP.pak", "X").unwrap(), b"y");
        let _ = std::fs::remove_file(root.join("grp.pak"));
        let _ = std::fs::remove_dir(root);
    }
}

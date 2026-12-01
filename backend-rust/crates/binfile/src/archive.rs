//! Minimal ZIP reader for binfile import.
//!
//! The JVM exporter writes the v3 archive with `java.util.zip.ZipOutputStream`
//! and deflates every entry. The writer in `crates/rpc/src/commands/zipfile.rs`
//! only emits stored entries, so import needs a reader that accepts both
//! methods. This module walks the end-of-central-directory record, the central
//! directory and the local headers directly. It checks CRCs, rejects directory
//! traversal and duplicate names, and enforces the same decompressed-size
//! limits as `app.binfile.v3`.

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::DeflateDecoder;
use flate2::Crc;

const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
const EOCD_MIN_SIZE: usize = 22;
const CENTRAL_HEADER_SIZE: usize = 46;
const LOCAL_HEADER_SIZE: usize = 30;
const MAX_COMMENT_SIZE: usize = 65_535;
const ZIP64_MARKER_U16: u16 = u16::MAX;
const ZIP64_MARKER_U32: u32 = u32::MAX;
const METHOD_STORED: u16 = 0;
const METHOD_DEFLATE: u16 = 8;
const FLAG_ENCRYPTED: u16 = 0x0001;

/// Maximum decompressed size of one storage blob (`objects/` entries).
pub const DEFAULT_MAX_BINARY_ENTRY_SIZE: u64 = 100 * 1024 * 1024;
/// Maximum decompressed size of one JSON entry.
pub const DEFAULT_MAX_TEXT_ENTRY_SIZE: u64 = 20 * 1024 * 1024;
/// Maximum combined decompressed size of all JSON entries.
pub const DEFAULT_MAX_TEXT_TOTAL_SIZE: u64 = 200 * 1024 * 1024;
/// Maximum number of entries in one archive.
pub const DEFAULT_MAX_ZIP_ENTRIES: usize = 500_000;

/// Import limits, defaulting to the `app.binfile.common` constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArchiveLimits {
    pub max_binary_entry_size: u64,
    pub max_text_entry_size: u64,
    pub max_text_total_size: u64,
    pub max_zip_entries: usize,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_binary_entry_size: DEFAULT_MAX_BINARY_ENTRY_SIZE,
            max_text_entry_size: DEFAULT_MAX_TEXT_ENTRY_SIZE,
            max_text_total_size: DEFAULT_MAX_TEXT_TOTAL_SIZE,
            max_zip_entries: DEFAULT_MAX_ZIP_ENTRIES,
        }
    }
}

/// A malformed or unsupported archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArchiveError {
    /// The buffer does not end with an end-of-central-directory record.
    NotAZip,
    /// A header or directory range runs past the end of the buffer.
    Truncated(&'static str),
    /// The archive needs a feature this reader does not implement.
    Unsupported(&'static str),
    /// A header carries an impossible value.
    Invalid(&'static str),
    /// One entry sets the encryption flag.
    Encrypted(String),
    /// The compression method is neither stored nor deflate.
    UnsupportedCompression { name: String, method: u16 },
    /// The decompressed bytes do not match the recorded CRC.
    CrcMismatch {
        name: String,
        expected: u32,
        actual: u32,
    },
    /// The decompressed bytes do not match the recorded size.
    SizeMismatch {
        name: String,
        expected: u64,
        actual: u64,
    },
    /// The entry name is empty, not UTF-8, or escapes the archive root.
    InvalidName(String),
    /// The same entry name appears twice.
    DuplicateEntry(String),
    /// The archive has more entries than the import limit allows.
    TooManyEntries { max: usize, found: usize },
    /// One entry exceeds its decompressed-size limit.
    EntryTooLarge { name: String, max: u64, found: u64 },
    /// The JSON entries together exceed the job-wide limit.
    TotalTextTooLarge { max: u64, found: u64 },
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAZip => write!(formatter, "not a zip archive"),
            Self::Truncated(what) => write!(formatter, "truncated zip {what}"),
            Self::Unsupported(feature) => write!(formatter, "unsupported zip feature: {feature}"),
            Self::Invalid(what) => write!(formatter, "invalid zip {what}"),
            Self::Encrypted(name) => write!(formatter, "encrypted zip entry: {name}"),
            Self::UnsupportedCompression { name, method } => {
                write!(formatter, "unsupported compression {method} for {name}")
            }
            Self::CrcMismatch {
                name,
                expected,
                actual,
            } => write!(
                formatter,
                "crc mismatch for {name}: expected {expected:08x}, got {actual:08x}"
            ),
            Self::SizeMismatch {
                name,
                expected,
                actual,
            } => write!(
                formatter,
                "size mismatch for {name}: expected {expected}, got {actual}"
            ),
            Self::InvalidName(name) => write!(formatter, "invalid zip entry name: {name}"),
            Self::DuplicateEntry(name) => write!(formatter, "duplicate zip entry: {name}"),
            Self::TooManyEntries { max, found } => {
                write!(formatter, "zip has {found} entries, limit is {max}")
            }
            Self::EntryTooLarge { name, max, found } => {
                write!(
                    formatter,
                    "zip entry {name} is {found} bytes, limit is {max}"
                )
            }
            Self::TotalTextTooLarge { max, found } => write!(
                formatter,
                "json entries total {found} bytes, limit is {max}"
            ),
        }
    }
}

impl std::error::Error for ArchiveError {}

struct CentralEntry {
    name: String,
    flags: u16,
    method: u16,
    crc: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    local_offset: usize,
}

/// Read every entry of a ZIP archive into memory.
///
/// Names keep their archive form (`/` separators). The map is ordered so the
/// importer walks entries deterministically.
///
/// # Errors
///
/// Returns [`ArchiveError`] when the archive is malformed, uses ZIP64 or
/// encryption, repeats a name, escapes the archive root, fails its CRC, or
/// exceeds one of `limits`.
pub fn read_archive(
    bytes: &[u8],
    limits: &ArchiveLimits,
) -> Result<BTreeMap<String, Vec<u8>>, ArchiveError> {
    let central = read_central_directory(bytes, limits)?;
    let mut entries = BTreeMap::new();
    let mut text_total = 0_u64;

    for entry in central {
        if entries.contains_key(&entry.name) {
            return Err(ArchiveError::DuplicateEntry(entry.name));
        }
        if entry.flags & FLAG_ENCRYPTED != 0 {
            return Err(ArchiveError::Encrypted(entry.name));
        }
        if entry.method != METHOD_STORED && entry.method != METHOD_DEFLATE {
            return Err(ArchiveError::UnsupportedCompression {
                name: entry.name,
                method: entry.method,
            });
        }

        let is_text = std::path::Path::new(&entry.name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"));
        let limit = if is_text {
            limits.max_text_entry_size
        } else {
            limits.max_binary_entry_size
        };
        let data = read_local_entry(bytes, &entry)?;
        let content = decompress(&entry, &data, limit)?;
        verify(&entry, &content)?;

        if is_text {
            text_total = text_total.saturating_add(byte_len(&content));
            if text_total > limits.max_text_total_size {
                return Err(ArchiveError::TotalTextTooLarge {
                    max: limits.max_text_total_size,
                    found: text_total,
                });
            }
        }

        entries.insert(entry.name, content);
    }

    Ok(entries)
}

fn read_central_directory(
    bytes: &[u8],
    limits: &ArchiveLimits,
) -> Result<Vec<CentralEntry>, ArchiveError> {
    let eocd = find_eocd(bytes)?;
    let entry_count = read_u16(bytes, eocd + 10)?;
    let directory_size = read_u32(bytes, eocd + 12)?;
    let directory_offset = read_u32(bytes, eocd + 16)?;

    if entry_count == ZIP64_MARKER_U16
        || directory_size == ZIP64_MARKER_U32
        || directory_offset == ZIP64_MARKER_U32
    {
        return Err(ArchiveError::Unsupported("zip64"));
    }

    let entry_count = usize::from(entry_count);
    if entry_count > limits.max_zip_entries {
        return Err(ArchiveError::TooManyEntries {
            max: limits.max_zip_entries,
            found: entry_count,
        });
    }

    let start = usize::try_from(directory_offset)
        .map_err(|_| ArchiveError::Truncated("central directory"))?;
    let size = usize::try_from(directory_size)
        .map_err(|_| ArchiveError::Truncated("central directory"))?;
    let end = start
        .checked_add(size)
        .ok_or(ArchiveError::Truncated("central directory"))?;
    if end > bytes.len() {
        return Err(ArchiveError::Truncated("central directory"));
    }

    let mut cursor = start;
    let mut entries = Vec::with_capacity(entry_count);
    for _ in 0..entry_count {
        let header_end = cursor
            .checked_add(CENTRAL_HEADER_SIZE)
            .ok_or(ArchiveError::Truncated("central header"))?;
        if header_end > end {
            return Err(ArchiveError::Truncated("central header"));
        }
        if read_u32(bytes, cursor)? != CENTRAL_SIGNATURE {
            return Err(ArchiveError::Invalid("central directory signature"));
        }

        let flags = read_u16(bytes, cursor + 8)?;
        let method = read_u16(bytes, cursor + 10)?;
        let crc = read_u32(bytes, cursor + 16)?;
        let compressed_size = u64::from(read_u32(bytes, cursor + 20)?);
        let uncompressed_size = u64::from(read_u32(bytes, cursor + 24)?);
        let name_len = usize::from(read_u16(bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16(bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16(bytes, cursor + 32)?);
        let local_offset = read_u32(bytes, cursor + 42)?;

        if compressed_size == u64::from(ZIP64_MARKER_U32)
            || uncompressed_size == u64::from(ZIP64_MARKER_U32)
            || local_offset == ZIP64_MARKER_U32
        {
            return Err(ArchiveError::Unsupported("zip64"));
        }

        let name_start = header_end;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or(ArchiveError::Truncated("central header"))?;
        let name_bytes = bytes
            .get(name_start..name_end)
            .ok_or(ArchiveError::Truncated("central header"))?;
        let name = std::str::from_utf8(name_bytes)
            .map_err(|_| ArchiveError::InvalidName(String::from("<non utf-8>")))?
            .to_owned();
        validate_name(&name)?;

        let next = name_end
            .checked_add(extra_len)
            .and_then(|value| value.checked_add(comment_len))
            .ok_or(ArchiveError::Truncated("central header"))?;
        if next > end {
            return Err(ArchiveError::Truncated("central header"));
        }
        cursor = next;

        entries.push(CentralEntry {
            name,
            flags,
            method,
            crc,
            compressed_size,
            uncompressed_size,
            local_offset: usize::try_from(local_offset)
                .map_err(|_| ArchiveError::Truncated("local header"))?,
        });
    }

    if cursor != end {
        return Err(ArchiveError::Invalid("central directory size"));
    }

    Ok(entries)
}

fn read_local_entry(bytes: &[u8], entry: &CentralEntry) -> Result<Vec<u8>, ArchiveError> {
    let offset = entry.local_offset;
    let header_end = offset
        .checked_add(LOCAL_HEADER_SIZE)
        .ok_or(ArchiveError::Truncated("local header"))?;
    if header_end > bytes.len() {
        return Err(ArchiveError::Truncated("local header"));
    }
    if read_u32(bytes, offset)? != LOCAL_SIGNATURE {
        return Err(ArchiveError::Invalid("local header signature"));
    }

    let name_len = usize::from(read_u16(bytes, offset + 26)?);
    let extra_len = usize::from(read_u16(bytes, offset + 28)?);
    let name_start = header_end;
    let name_end = name_start
        .checked_add(name_len)
        .ok_or(ArchiveError::Truncated("local header"))?;
    let local_name = bytes
        .get(name_start..name_end)
        .ok_or(ArchiveError::Truncated("local header"))?;
    if local_name != entry.name.as_bytes() {
        return Err(ArchiveError::Invalid("local header name"));
    }

    let data_start = name_end
        .checked_add(extra_len)
        .ok_or(ArchiveError::Truncated("local header"))?;
    let compressed_size = usize::try_from(entry.compressed_size)
        .map_err(|_| ArchiveError::Truncated("local header"))?;
    let data_end = data_start
        .checked_add(compressed_size)
        .ok_or(ArchiveError::Truncated("entry data"))?;
    let data = bytes
        .get(data_start..data_end)
        .ok_or(ArchiveError::Truncated("entry data"))?;
    Ok(data.to_vec())
}

fn decompress(entry: &CentralEntry, data: &[u8], limit: u64) -> Result<Vec<u8>, ArchiveError> {
    let too_large = |found: u64| ArchiveError::EntryTooLarge {
        name: entry.name.clone(),
        max: limit,
        found,
    };

    match entry.method {
        METHOD_STORED => {
            let found = byte_len(data);
            if found > limit {
                return Err(too_large(found));
            }
            Ok(data.to_vec())
        }
        METHOD_DEFLATE => {
            let mut decoder = DeflateDecoder::new(data).take(limit.saturating_add(1));
            let mut content = Vec::new();
            decoder
                .read_to_end(&mut content)
                .map_err(|_| ArchiveError::Invalid("deflate stream"))?;
            let found = byte_len(&content);
            if found > limit {
                return Err(too_large(found));
            }
            Ok(content)
        }
        other => Err(ArchiveError::UnsupportedCompression {
            name: entry.name.clone(),
            method: other,
        }),
    }
}

fn verify(entry: &CentralEntry, content: &[u8]) -> Result<(), ArchiveError> {
    let mut crc = Crc::new();
    crc.update(content);
    let actual_crc = crc.sum();
    if actual_crc != entry.crc {
        return Err(ArchiveError::CrcMismatch {
            name: entry.name.clone(),
            expected: entry.crc,
            actual: actual_crc,
        });
    }

    let actual_size = byte_len(content);
    if entry.uncompressed_size != u64::from(ZIP64_MARKER_U32)
        && actual_size != entry.uncompressed_size
    {
        return Err(ArchiveError::SizeMismatch {
            name: entry.name.clone(),
            expected: entry.uncompressed_size,
            actual: actual_size,
        });
    }

    Ok(())
}

fn validate_name(name: &str) -> Result<(), ArchiveError> {
    let invalid = || ArchiveError::InvalidName(name.to_owned());
    if name.is_empty() || name.contains('\\') || name.contains('\0') {
        return Err(invalid());
    }
    if name.starts_with('/') {
        return Err(invalid());
    }
    if name
        .as_bytes()
        .get(1)
        .is_some_and(|separator| *separator == b':')
    {
        return Err(invalid());
    }
    for segment in name.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(invalid());
        }
    }
    Ok(())
}

fn find_eocd(bytes: &[u8]) -> Result<usize, ArchiveError> {
    if bytes.len() < EOCD_MIN_SIZE {
        return Err(ArchiveError::NotAZip);
    }

    let last = bytes.len() - EOCD_MIN_SIZE;
    let first = last.saturating_sub(MAX_COMMENT_SIZE);
    for offset in (first..=last).rev() {
        if read_u32(bytes, offset)? != EOCD_SIGNATURE {
            continue;
        }
        let comment_len = usize::from(read_u16(bytes, offset + 20)?);
        if offset + EOCD_MIN_SIZE + comment_len == bytes.len() {
            return Ok(offset);
        }
    }

    Err(ArchiveError::NotAZip)
}

fn read_u16(bytes: &[u8], offset: usize) -> Result<u16, ArchiveError> {
    let chunk = bytes
        .get(offset..offset + 2)
        .ok_or(ArchiveError::Truncated("header"))?;
    Ok(u16::from_le_bytes([chunk[0], chunk[1]]))
}

fn read_u32(bytes: &[u8], offset: usize) -> Result<u32, ArchiveError> {
    let chunk = bytes
        .get(offset..offset + 4)
        .ok_or(ArchiveError::Truncated("header"))?;
    Ok(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
}

fn byte_len(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::cast_possible_truncation)]

    use std::io::Write;

    use flate2::write::DeflateEncoder;
    use flate2::Compression;

    use super::*;

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = Crc::new();
        crc.update(data);
        crc.sum()
    }

    fn deflate(data: &[u8]) -> Vec<u8> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).expect("write deflate input");
        encoder.finish().expect("finish deflate")
    }

    #[allow(clippy::too_many_lines)]
    fn build(entries: &[(&[u8], &[u8])], method: u16) -> Vec<u8> {
        let mut local = Vec::new();
        let mut central = Vec::new();

        for (name, data) in entries {
            let payload = if method == METHOD_DEFLATE {
                deflate(data)
            } else {
                (*data).to_vec()
            };
            let crc = crc32(data);
            let offset = local.len() as u32;

            local.extend_from_slice(&LOCAL_SIGNATURE.to_le_bytes());
            local.extend_from_slice(&20_u16.to_le_bytes());
            local.extend_from_slice(&0_u16.to_le_bytes());
            local.extend_from_slice(&method.to_le_bytes());
            local.extend_from_slice(&0_u16.to_le_bytes());
            local.extend_from_slice(&0_u16.to_le_bytes());
            local.extend_from_slice(&crc.to_le_bytes());
            local.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            local.extend_from_slice(&(data.len() as u32).to_le_bytes());
            local.extend_from_slice(&(name.len() as u16).to_le_bytes());
            local.extend_from_slice(&0_u16.to_le_bytes());
            local.extend_from_slice(name);
            local.extend_from_slice(&payload);

            central.extend_from_slice(&CENTRAL_SIGNATURE.to_le_bytes());
            central.extend_from_slice(&20_u16.to_le_bytes());
            central.extend_from_slice(&20_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u16.to_le_bytes());
            central.extend_from_slice(&0_u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name);
        }

        let directory_offset = local.len() as u32;
        let directory_size = central.len() as u32;
        local.extend_from_slice(&central);

        local.extend_from_slice(&EOCD_SIGNATURE.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        local.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        local.extend_from_slice(&directory_size.to_le_bytes());
        local.extend_from_slice(&directory_offset.to_le_bytes());
        local.extend_from_slice(&0_u16.to_le_bytes());
        local
    }

    fn names<'a>(entries: &[(&'a str, &'a [u8])]) -> Vec<(&'a [u8], &'a [u8])> {
        entries
            .iter()
            .map(|(name, data)| (name.as_bytes(), *data))
            .collect()
    }

    #[test]
    fn reads_stored_entries() {
        let archive = build(
            &names(&[("files/a.json", b"{\"a\":1}"), ("manifest.json", b"{}")]),
            METHOD_STORED,
        );
        let entries = read_archive(&archive, &ArchiveLimits::default()).expect("read archive");

        assert_eq!(entries.len(), 2);
        assert_eq!(entries["manifest.json"], b"{}");
        assert_eq!(entries["files/a.json"], b"{\"a\":1}");
    }

    #[test]
    fn reads_deflated_entries() {
        let content = b"{\"shape\":\"rect\",\"width\":170}";
        let archive = build(&names(&[("files/a.json", content)]), METHOD_DEFLATE);
        let entries = read_archive(&archive, &ArchiveLimits::default()).expect("read archive");

        assert_eq!(entries["files/a.json"], content);
    }

    #[test]
    fn rejects_crc_mismatch() {
        let mut archive = build(&names(&[("files/a.json", b"hello")]), METHOD_STORED);
        let index = archive
            .windows(5)
            .position(|window| window == b"hello")
            .expect("payload");
        archive[index] = b'H';

        let error = read_archive(&archive, &ArchiveLimits::default()).expect_err("crc");
        assert!(matches!(error, ArchiveError::CrcMismatch { .. }));
    }

    #[test]
    fn rejects_duplicate_names() {
        let archive = build(
            &names(&[("files/a.json", b"1"), ("files/a.json", b"2")]),
            METHOD_STORED,
        );
        let error = read_archive(&archive, &ArchiveLimits::default()).expect_err("duplicate");
        assert_eq!(
            error,
            ArchiveError::DuplicateEntry(String::from("files/a.json"))
        );
    }

    #[test]
    fn rejects_path_traversal() {
        for name in [
            "../evil.json",
            "/etc/passwd",
            "files/../../evil.json",
            "a\\b.json",
        ] {
            let archive = build(&names(&[(name, b"x")]), METHOD_STORED);
            let error = read_archive(&archive, &ArchiveLimits::default()).expect_err("traversal");
            assert!(
                matches!(error, ArchiveError::InvalidName(_)),
                "name {name} gave {error:?}"
            );
        }
    }

    #[test]
    fn rejects_non_utf8_names() {
        let archive = build(&[(&[0xff, 0xfe], b"x")], METHOD_STORED);
        let error = read_archive(&archive, &ArchiveLimits::default()).expect_err("utf-8");
        assert!(matches!(error, ArchiveError::InvalidName(_)));
    }

    #[test]
    fn enforces_entry_count() {
        let archive = build(&names(&[("a.json", b"1"), ("b.json", b"2")]), METHOD_STORED);
        let limits = ArchiveLimits {
            max_zip_entries: 1,
            ..ArchiveLimits::default()
        };

        let error = read_archive(&archive, &limits).expect_err("count");
        assert_eq!(error, ArchiveError::TooManyEntries { max: 1, found: 2 });
    }

    #[test]
    fn enforces_per_entry_limits() {
        let text = build(&names(&[("files/a.json", b"12345")]), METHOD_DEFLATE);
        let limits = ArchiveLimits {
            max_text_entry_size: 4,
            ..ArchiveLimits::default()
        };
        let error = read_archive(&text, &limits).expect_err("text limit");
        assert!(matches!(error, ArchiveError::EntryTooLarge { .. }));

        let binary = build(&names(&[("objects/a.png", b"12345")]), METHOD_STORED);
        let limits = ArchiveLimits {
            max_binary_entry_size: 4,
            ..ArchiveLimits::default()
        };
        let error = read_archive(&binary, &limits).expect_err("binary limit");
        assert!(matches!(error, ArchiveError::EntryTooLarge { .. }));
    }

    #[test]
    fn enforces_total_text_limit() {
        let archive = build(
            &names(&[("a.json", b"123"), ("b.json", b"456")]),
            METHOD_STORED,
        );
        let limits = ArchiveLimits {
            max_text_total_size: 5,
            ..ArchiveLimits::default()
        };

        let error = read_archive(&archive, &limits).expect_err("total");
        assert_eq!(error, ArchiveError::TotalTextTooLarge { max: 5, found: 6 });
    }

    #[test]
    fn rejects_unknown_compression() {
        let archive = build(&names(&[("a.json", b"1")]), 12);
        let error = read_archive(&archive, &ArchiveLimits::default()).expect_err("method");
        assert_eq!(
            error,
            ArchiveError::UnsupportedCompression {
                name: String::from("a.json"),
                method: 12,
            }
        );
    }

    #[test]
    fn rejects_corrupt_central_directory() {
        let mut archive = build(&names(&[("a.json", b"1")]), METHOD_STORED);
        let offset = find_eocd(&archive).expect("eocd");
        let central_offset = read_u32(&archive, offset + 16).expect("central offset");
        archive[central_offset as usize] = 0;

        let error = read_archive(&archive, &ArchiveLimits::default()).expect_err("central");
        assert_eq!(error, ArchiveError::Invalid("central directory signature"));
    }

    #[test]
    fn rejects_truncated_archive() {
        let archive = build(&names(&[("a.json", b"1")]), METHOD_STORED);
        let truncated = &archive[..archive.len() - 1];

        let error = read_archive(truncated, &ArchiveLimits::default()).expect_err("truncated");
        assert_eq!(error, ArchiveError::NotAZip);
    }
}

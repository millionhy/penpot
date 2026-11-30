//! Minimal ZIP writer for `download-font-family`.
//!
//! Every entry uses the stored method (no compression), so a reader only
//! needs the local header and the central directory. Sizes are 32-bit, which
//! is enough for font families; entries beyond 4 GiB are rejected instead of
//! emitting a ZIP64 archive.
//!
//! Names always set the language-encoding flag (bit 11) so non-ASCII family
//! names decode as UTF-8.

const LOCAL_SIGNATURE: u32 = 0x0403_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const END_SIGNATURE: u32 = 0x0605_4b50;
const UTF8_FLAG: u16 = 0x0800;
const STORED: u16 = 0;
const VERSION: u16 = 20;

/// CRC-32 (IEEE 802.3), the checksum ZIP entries carry.
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Build a stored-method ZIP archive from `(name, bytes)` pairs.
///
/// # Errors
///
/// Returns a message when an entry, its name, the archive offset or the entry
/// count overflows the 32/16-bit fields of the base format.
pub fn store_zip(entries: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in entries {
        let offset = u32::try_from(out.len()).map_err(|_| "zip is too large")?;
        let size = u32::try_from(data.len()).map_err(|_| "zip entry is too large")?;
        let name_bytes = name.as_bytes();
        let name_len = u16::try_from(name_bytes.len()).map_err(|_| "zip entry name is too long")?;
        let crc = crc32(data);

        put_u32(&mut out, LOCAL_SIGNATURE);
        put_u16(&mut out, VERSION);
        put_u16(&mut out, UTF8_FLAG);
        put_u16(&mut out, STORED);
        put_u16(&mut out, 0); // modification time
        put_u16(&mut out, 0); // modification date
        put_u32(&mut out, crc);
        put_u32(&mut out, size);
        put_u32(&mut out, size);
        put_u16(&mut out, name_len);
        put_u16(&mut out, 0); // extra field length
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);

        central.push((offset, name_bytes.to_vec(), size, crc));
    }

    let directory_offset = u32::try_from(out.len()).map_err(|_| "zip is too large")?;
    for (offset, name_bytes, size, crc) in &central {
        let name_len = u16::try_from(name_bytes.len()).map_err(|_| "zip entry name is too long")?;
        put_u32(&mut out, CENTRAL_SIGNATURE);
        put_u16(&mut out, VERSION); // version made by
        put_u16(&mut out, VERSION);
        put_u16(&mut out, UTF8_FLAG);
        put_u16(&mut out, STORED);
        put_u16(&mut out, 0);
        put_u16(&mut out, 0);
        put_u32(&mut out, *crc);
        put_u32(&mut out, *size);
        put_u32(&mut out, *size);
        put_u16(&mut out, name_len);
        put_u16(&mut out, 0); // extra field length
        put_u16(&mut out, 0); // comment length
        put_u16(&mut out, 0); // disk number start
        put_u16(&mut out, 0); // internal attributes
        put_u32(&mut out, 0); // external attributes
        put_u32(&mut out, *offset);
        out.extend_from_slice(name_bytes);
    }

    let directory_size =
        u32::try_from(out.len()).map_err(|_| "zip is too large")? - directory_offset;
    let count = u16::try_from(entries.len()).map_err(|_| "too many zip entries")?;
    put_u32(&mut out, END_SIGNATURE);
    put_u16(&mut out, 0); // this disk
    put_u16(&mut out, 0); // disk with the central directory
    put_u16(&mut out, count);
    put_u16(&mut out, count);
    put_u32(&mut out, directory_size);
    put_u32(&mut out, directory_offset);
    put_u16(&mut out, 0); // comment length
    Ok(out)
}

fn put_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::{crc32, store_zip};

    #[test]
    fn crc32_matches_the_check_vector() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    #[test]
    fn stored_archive_round_trips_names_sizes_and_payloads() {
        let entries = vec![
            ("Source Sans 3-400.ttf".to_owned(), b"first".to_vec()),
            ("Café-700-italic.otf".to_owned(), b"second entry".to_vec()),
        ];
        let archive = store_zip(&entries).expect("zip");
        let parsed = parse(&archive);
        assert_eq!(parsed.len(), 2);
        for ((name, data), (entry_name, entry_data)) in entries.iter().zip(parsed.iter()) {
            assert_eq!(name, entry_name);
            assert_eq!(data, entry_data);
        }
    }

    /// Walk the central directory and cut each entry's payload out.
    fn parse(archive: &[u8]) -> Vec<(String, Vec<u8>)> {
        let end = archive.len() - 22;
        assert_eq!(
            u32::from_le_bytes(archive[end..end + 4].try_into().unwrap()),
            0x0605_4b50
        );
        let count = u16::from_le_bytes(archive[end + 10..end + 12].try_into().unwrap());
        let mut cursor =
            u32::from_le_bytes(archive[end + 16..end + 20].try_into().unwrap()) as usize;
        let mut entries = Vec::new();
        for _ in 0..count {
            assert_eq!(
                u32::from_le_bytes(archive[cursor..cursor + 4].try_into().unwrap()),
                0x0201_4b50
            );
            let size = u32::from_le_bytes(archive[cursor + 24..cursor + 28].try_into().unwrap());
            let name_len =
                u16::from_le_bytes(archive[cursor + 28..cursor + 30].try_into().unwrap()) as usize;
            let extra_len =
                u16::from_le_bytes(archive[cursor + 30..cursor + 32].try_into().unwrap()) as usize;
            let comment_len =
                u16::from_le_bytes(archive[cursor + 32..cursor + 34].try_into().unwrap()) as usize;
            let offset =
                u32::from_le_bytes(archive[cursor + 42..cursor + 46].try_into().unwrap()) as usize;
            let name = String::from_utf8(archive[cursor + 46..cursor + 46 + name_len].to_vec())
                .expect("name");
            let local_name_len =
                u16::from_le_bytes(archive[offset + 26..offset + 28].try_into().unwrap()) as usize;
            let local_extra_len =
                u16::from_le_bytes(archive[offset + 28..offset + 30].try_into().unwrap()) as usize;
            let start = offset + 30 + local_name_len + local_extra_len;
            entries.push((name, archive[start..start + size as usize].to_vec()));
            cursor += 46 + name_len + extra_len + comment_len;
        }
        entries
    }
}

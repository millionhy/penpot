//! LZ4 block and frame decoders.
//!
//! The offline Cargo cache has no LZ4 crate, so this module carries the two
//! formats Penpot writes: the bare block of blob v1 and the frame of blob v5
//! (`net.jpountz.lz4.LZ4FrameOutputStream`). Only decoding is implemented.

/// Errors raised while expanding LZ4 data.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The input ends in the middle of a token, length or match.
    #[error("truncated lz4 input")]
    Truncated,
    /// A match points before the start of the produced output.
    #[error("invalid lz4 match offset {offset} at output position {position}")]
    Offset {
        /// The offset read from the stream.
        offset: usize,
        /// How many bytes were already produced.
        position: usize,
    },
    /// Expanding the data would pass the caller's cap.
    #[error("lz4 output exceeds limit {limit}")]
    Limit {
        /// The configured cap.
        limit: usize,
    },
    /// The frame header or block layout is not valid.
    #[error("invalid lz4 frame: {0}")]
    Frame(&'static str),
    /// Frames that depend on a preset dictionary cannot be decoded here.
    #[error("lz4 dictionary frames are not supported")]
    Dictionary,
}

const FRAME_MAGIC: u32 = 0x184D_2204;

/// Decode one bare LZ4 block whose decompressed size is `expected`.
///
/// # Errors
///
/// Fails on truncated input, an invalid match offset, or output past `limit`.
pub fn decompress_block(input: &[u8], expected: usize, limit: usize) -> Result<Vec<u8>, Error> {
    let mut out = Vec::with_capacity(expected);
    decompress_into(input, &mut out, limit)?;
    if out.len() != expected {
        return Err(Error::Frame("block length does not match the header"));
    }
    Ok(out)
}

/// Decode an LZ4 frame (magic `0x184D2204`).
///
/// Block checksums and content checksums are skipped rather than verified; the
/// checksum bytes are consumed so the block stream stays aligned.
///
/// # Errors
///
/// Fails on a bad magic, a version other than 1, a dictionary frame, a
/// truncated block, an invalid match offset, or output past `limit`.
pub fn decompress_frame(input: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let mut pos = 0usize;
    if read_u32(input, &mut pos)? != FRAME_MAGIC {
        return Err(Error::Frame("bad magic"));
    }
    let flags = read_u8(input, &mut pos)?;
    let _block_descriptor = read_u8(input, &mut pos)?;
    if flags >> 6 != 1 {
        return Err(Error::Frame("unsupported version"));
    }
    let block_checksum = flags & 0x10 != 0;
    let content_size = flags & 0x08 != 0;
    let content_checksum = flags & 0x04 != 0;
    let has_dictionary = flags & 0x01 != 0;
    if content_size {
        skip(input, &mut pos, 8)?;
    }
    if has_dictionary {
        return Err(Error::Dictionary);
    }
    skip(input, &mut pos, 1)?; // header checksum

    let mut out = Vec::new();
    loop {
        let header = read_u32(input, &mut pos)?;
        if header == 0 {
            break;
        }
        let uncompressed = header & 0x8000_0000 != 0;
        let length = usize::try_from(header & 0x7FFF_FFFF)
            .map_err(|_| Error::Frame("block length overflow"))?;
        let end = pos
            .checked_add(length)
            .filter(|end| *end <= input.len())
            .ok_or(Error::Truncated)?;
        if uncompressed {
            if out.len() + length > limit {
                return Err(Error::Limit { limit });
            }
            out.extend_from_slice(&input[pos..end]);
        } else {
            decompress_into(&input[pos..end], &mut out, limit)?;
        }
        pos = end;
        if block_checksum {
            skip(input, &mut pos, 4)?;
        }
    }
    if content_checksum {
        skip(input, &mut pos, 4)?;
    }
    Ok(out)
}

fn decompress_into(input: &[u8], out: &mut Vec<u8>, limit: usize) -> Result<(), Error> {
    let mut pos = 0usize;
    while pos < input.len() {
        let token = read_u8(input, &mut pos)?;
        let mut literals = usize::from(token >> 4);
        if literals == 15 {
            literals = literals.saturating_add(read_length(input, &mut pos)?);
        }
        let end = pos
            .checked_add(literals)
            .filter(|end| *end <= input.len())
            .ok_or(Error::Truncated)?;
        if out.len() + literals > limit {
            return Err(Error::Limit { limit });
        }
        out.extend_from_slice(&input[pos..end]);
        pos = end;
        if pos == input.len() {
            break;
        }
        if pos + 2 > input.len() {
            return Err(Error::Truncated);
        }
        let offset = usize::from(u16::from_le_bytes([input[pos], input[pos + 1]]));
        pos += 2;
        if offset == 0 || offset > out.len() {
            return Err(Error::Offset {
                offset,
                position: out.len(),
            });
        }
        let mut matches = usize::from(token & 0x0F);
        if matches == 15 {
            matches = matches.saturating_add(read_length(input, &mut pos)?);
        }
        let matches = matches.saturating_add(4);
        if out.len() + matches > limit {
            return Err(Error::Limit { limit });
        }
        let start = out.len() - offset;
        for index in 0..matches {
            let byte = out[start + index];
            out.push(byte);
        }
    }
    Ok(())
}

/// Read the extra length bytes of a 15 marker, stopping at the first byte
/// below 255.
fn read_length(input: &[u8], pos: &mut usize) -> Result<usize, Error> {
    let mut total = 0usize;
    loop {
        let byte = read_u8(input, pos)?;
        total = total.saturating_add(usize::from(byte));
        if byte != 255 {
            return Ok(total);
        }
    }
}

fn read_u8(input: &[u8], pos: &mut usize) -> Result<u8, Error> {
    let byte = *input.get(*pos).ok_or(Error::Truncated)?;
    *pos += 1;
    Ok(byte)
}

fn read_u32(input: &[u8], pos: &mut usize) -> Result<u32, Error> {
    let end = pos.checked_add(4).filter(|end| *end <= input.len());
    let bytes = input
        .get(*pos..end.ok_or(Error::Truncated)?)
        .ok_or(Error::Truncated)?;
    *pos += 4;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn skip(input: &[u8], pos: &mut usize, count: usize) -> Result<(), Error> {
    let end = pos
        .checked_add(count)
        .filter(|end| *end <= input.len())
        .ok_or(Error::Truncated)?;
    *pos = end;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A valid LZ4 block that emits `data` as literals only.
    fn literal_block(data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        if data.len() < 15 {
            out.push(u8::try_from(data.len()).expect("small") << 4);
        } else {
            out.push(0xF0);
            let mut rest = data.len() - 15;
            while rest >= 255 {
                out.push(255);
                rest -= 255;
            }
            out.push(u8::try_from(rest).expect("small"));
        }
        out.extend_from_slice(data);
        out
    }

    #[test]
    fn block_reads_literals_and_matches() {
        // token 0x22: two literals "ab", match length 2 + 4 at offset 2.
        let block = [0x22, b'a', b'b', 0x02, 0x00];
        let out = decompress_block(&block, 8, 1024).expect("decode");
        assert_eq!(out, b"abababab");
    }

    #[test]
    fn block_rejects_match_before_output() {
        let block = [0x00, 0x05, 0x00];
        let error = decompress_block(&block, 4, 1024).expect_err("offset");
        assert!(matches!(error, Error::Offset { offset: 5, .. }));
    }

    #[test]
    fn block_rejects_wrong_length() {
        let block = literal_block(b"abc");
        let error = decompress_block(&block, 4, 1024).expect_err("length");
        assert!(matches!(error, Error::Frame(_)));
    }

    #[test]
    fn frame_reads_raw_and_compressed_blocks() {
        let mut frame = FRAME_MAGIC.to_le_bytes().to_vec();
        frame.extend_from_slice(&[0x60, 0x40, 0x00]);
        let raw = b"hello ";
        frame.extend_from_slice(&(0x8000_0000u32 | 6).to_le_bytes());
        frame.extend_from_slice(raw);
        let compressed = literal_block(b"world");
        frame.extend_from_slice(&u32::try_from(compressed.len()).expect("len").to_le_bytes());
        frame.extend_from_slice(&compressed);
        frame.extend_from_slice(&0u32.to_le_bytes());

        let out = decompress_frame(&frame, 1024).expect("decode");
        assert_eq!(out, b"hello world");
    }

    #[test]
    fn frame_rejects_dictionary() {
        let mut frame = FRAME_MAGIC.to_le_bytes().to_vec();
        frame.extend_from_slice(&[0x61, 0x40, 0x00, 0x00, 0x00, 0x00, 0x01]);
        let error = decompress_frame(&frame, 1024).expect_err("dictionary");
        assert!(matches!(error, Error::Dictionary));
    }
}

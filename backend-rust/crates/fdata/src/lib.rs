//! File-data blob decoding for backend-rust.
//!
//! `app.util.blob` wraps four encodings behind a six-byte header (big-endian
//! version and uncompressed length):
//!
//! * v1: Transit+JSON through an LZ4 block
//! * v3: Transit+JSON through zstd
//! * v4: Fressian through zstd
//! * v5: Fressian through an LZ4 frame
//!
//! Decoding covers all four versions. Encoding writes v4, the zstd form
//! Clojure reads without an LZ4 frame.

mod fressian;
mod lz4;

use transit::Value;

pub use fressian::{
    decode as decode_fressian, encode as encode_fressian, Error as FressianError,
    Reader as FressianReader, MAX_COLLECTION_ITEMS, MAX_READ_DEPTH,
};

/// Caps applied while decoding untrusted blobs.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Maximum bytes the decompressor may produce.
    pub max_uncompressed_bytes: usize,
    /// Maximum nesting of the Fressian reader.
    pub max_depth: usize,
    /// Maximum length of one Fressian collection.
    pub max_items: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_uncompressed_bytes: 256 * 1024 * 1024,
            max_depth: MAX_READ_DEPTH,
            max_items: MAX_COLLECTION_ITEMS,
        }
    }
}

/// Errors raised while decoding a file-data blob.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The buffer is shorter than the six-byte header.
    #[error("blob is shorter than its 6-byte header")]
    Header,
    /// The header declares a version this reader does not know.
    #[error("unsupported blob version {0}")]
    UnsupportedVersion(i16),
    /// The declared uncompressed size passes the caller's cap.
    #[error("blob uncompressed size {size} exceeds limit {limit}")]
    TooLarge {
        /// The size from the header.
        size: u64,
        /// The configured cap.
        limit: usize,
    },
    /// The LZ4 layer failed.
    #[error("lz4: {0}")]
    Lz4(#[from] lz4::Error),
    /// The zstd layer failed.
    #[error("zstd: {0}")]
    Zstd(#[from] std::io::Error),
    /// The Transit payload is not valid UTF-8.
    #[error("blob text is not valid UTF-8")]
    Utf8(#[from] std::str::Utf8Error),
    /// The Transit JSON layer failed.
    #[error("transit: {0}")]
    Transit(#[from] transit::Error),
    /// The Fressian layer failed.
    #[error("fressian: {0}")]
    Fressian(#[from] fressian::Error),
    /// The value cannot be turned into one blob.
    #[error("cannot encode blob: {0}")]
    Encode(&'static str),
}

/// Decode one blob into the Transit value model.
///
/// # Errors
///
/// Fails on a short header, an unknown version, a decompression failure, or an
/// encoded payload above `limits`.
pub fn decode(blob: &[u8], limits: &Limits) -> Result<Value, Error> {
    if blob.len() < 6 {
        return Err(Error::Header);
    }
    let version = i16::from_be_bytes([blob[0], blob[1]]);
    let declared = u32::from_be_bytes([blob[2], blob[3], blob[4], blob[5]]);
    let body = &blob[6..];
    match version {
        1 => {
            let size = checked_size(declared, limits)?;
            let data = lz4::decompress_block(body, size, limits.max_uncompressed_bytes)?;
            Ok(transit::decode(std::str::from_utf8(&data)?)?)
        }
        3 => {
            let size = checked_size(declared, limits)?;
            let data = zstd_decompress(body, size, limits)?;
            Ok(transit::decode(std::str::from_utf8(&data)?)?)
        }
        4 => {
            let size = checked_size(declared, limits)?;
            let data = zstd_decompress(body, size, limits)?;
            Ok(decode_fressian_with_limits(&data, limits)?)
        }
        5 => {
            let data = lz4::decompress_frame(body, limits.max_uncompressed_bytes)?;
            Ok(decode_fressian_with_limits(&data, limits)?)
        }
        other => Err(Error::UnsupportedVersion(other)),
    }
}

/// Encode one value as a v4 blob: Fressian through zstd.
///
/// v4 carries the uncompressed length in its six-byte header, so the
/// `max_uncompressed_bytes` cap applies to the Fressian payload before the
/// compressor runs.
///
/// # Errors
///
/// Fails on values that have no Fressian representation, a payload above
/// `limits.max_uncompressed_bytes`, or a compressor error.
pub fn encode(value: &Value, limits: &Limits) -> Result<Vec<u8>, Error> {
    const ZSTD_LEVEL: i32 = 3;
    let fressian = fressian::encode(value)?;
    if fressian.len() > limits.max_uncompressed_bytes {
        return Err(Error::TooLarge {
            size: u64::try_from(fressian.len()).unwrap_or(u64::MAX),
            limit: limits.max_uncompressed_bytes,
        });
    }
    let length =
        u32::try_from(fressian.len()).map_err(|_| Error::Encode("payload is longer than u32"))?;
    let compressed = zstd::bulk::compress(&fressian, ZSTD_LEVEL)?;
    let mut out = Vec::with_capacity(6 + compressed.len());
    out.extend_from_slice(&4i16.to_be_bytes());
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(&compressed);
    Ok(out)
}

fn checked_size(declared: u32, limits: &Limits) -> Result<usize, Error> {
    let size = u64::from(declared);
    if size > limits.max_uncompressed_bytes as u64 {
        return Err(Error::TooLarge {
            size,
            limit: limits.max_uncompressed_bytes,
        });
    }
    usize::try_from(declared).map_err(|_| Error::TooLarge {
        size,
        limit: limits.max_uncompressed_bytes,
    })
}

fn zstd_decompress(body: &[u8], size: usize, limits: &Limits) -> Result<Vec<u8>, Error> {
    let data = zstd::bulk::decompress(body, limits.max_uncompressed_bytes)?;
    if data.len() != size {
        return Err(Error::TooLarge {
            size: data.len() as u64,
            limit: size,
        });
    }
    Ok(data)
}

fn decode_fressian_with_limits(data: &[u8], limits: &Limits) -> Result<Value, FressianError> {
    fressian::Reader::with_limits(data, limits.max_depth, limits.max_items).read()
}

#[cfg(test)]
mod tests {
    use super::*;
    use transit::Value;

    fn header(version: i16, length: i32) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&version.to_be_bytes());
        out.extend_from_slice(&length.to_be_bytes());
        out
    }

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

    /// A one-block LZ4 frame carrying `data` as an uncompressed block.
    fn raw_frame(data: &[u8]) -> Vec<u8> {
        let mut out = 0x184D_2204u32.to_le_bytes().to_vec();
        out.extend_from_slice(&[0x60, 0x40, 0x00]);
        let size = u32::try_from(data.len()).expect("len") | 0x8000_0000;
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(data);
        out.extend_from_slice(&0u32.to_le_bytes());
        out
    }

    /// A minimal Fressian map: STRUCTTYPE "clj/map", one field, a closed list
    /// of cached keyword keys and plain values.
    fn fressian_map(entries: &[(&str, i64)]) -> Vec<u8> {
        let mut out = vec![0xEF];
        push_string(&mut out, "clj/map");
        out.push(0x01); // one field
        out.push(0xED); // begin closed list
        for (index, (key, value)) in entries.iter().enumerate() {
            if index == 0 {
                out.push(0xCD); // cached key
                out.extend_from_slice(&fressian_keyword(key));
            } else {
                out.push(0x80 + u8::try_from(index - 1).expect("cache"));
            }
            out.push(u8::try_from(*value).expect("small"));
        }
        out.push(0xFD);
        out
    }

    /// A `clj/keyword` struct with no namespace and a cached name.
    fn fressian_keyword(name: &str) -> Vec<u8> {
        let mut out = vec![0xEF];
        push_string(&mut out, "clj/keyword");
        out.push(0x02);
        out.push(0xF7); // nil namespace, never cached
        out.push(0xCD);
        push_string(&mut out, name);
        out
    }

    fn push_string(out: &mut Vec<u8>, value: &str) {
        if value.len() < 8 {
            out.push(0xDA + u8::try_from(value.len()).expect("short"));
        } else {
            out.push(0xE3);
            out.push(u8::try_from(value.len()).expect("short"));
        }
        out.extend_from_slice(value.as_bytes());
    }

    #[test]
    fn rejects_short_header() {
        let error = decode(b"\x00\x05", &Limits::default()).expect_err("header");
        assert!(matches!(error, Error::Header));
    }

    #[test]
    fn rejects_unknown_version() {
        let mut blob = header(9, 0);
        blob.push(0);
        let error = decode(&blob, &Limits::default()).expect_err("version");
        assert!(matches!(error, Error::UnsupportedVersion(9)));
    }

    #[test]
    fn decodes_v1_transit_json_through_lz4_block() {
        let json = br#"["^ ","~:a",1]"#;
        let mut blob = header(1, i32::try_from(json.len()).expect("len"));
        blob.extend_from_slice(&literal_block(json));
        let value = decode(&blob, &Limits::default()).expect("v1");
        let map = value.as_map().expect("map");
        assert_eq!(map.get_kw("a"), Some(&Value::Integer(1)));
    }

    #[test]
    fn decodes_v3_transit_json_through_zstd() {
        let json = br#"["^ ","~:b",2]"#;
        let compressed = zstd::bulk::compress(json, 3).expect("compress");
        let mut blob = header(3, i32::try_from(json.len()).expect("len"));
        blob.extend_from_slice(&compressed);
        let value = decode(&blob, &Limits::default()).expect("v3");
        assert_eq!(
            value.as_map().and_then(|map| map.get_kw("b")),
            Some(&Value::Integer(2))
        );
    }

    #[test]
    fn decodes_v4_fressian_through_zstd() {
        let fressian = fressian_map(&[("name", 42)]);
        let compressed = zstd::bulk::compress(&fressian, 3).expect("compress");
        let mut blob = header(4, i32::try_from(fressian.len()).expect("len"));
        blob.extend_from_slice(&compressed);
        let value = decode(&blob, &Limits::default()).expect("v4");
        assert_eq!(
            value.as_map().and_then(|map| map.get_kw("name")),
            Some(&Value::Integer(42))
        );
    }

    #[test]
    fn decodes_v5_fressian_through_lz4_frame() {
        let fressian = fressian_map(&[("revn", 7)]);
        let mut blob = header(5, -1);
        blob.extend_from_slice(&raw_frame(&fressian));
        let value = decode(&blob, &Limits::default()).expect("v5");
        assert_eq!(
            value.as_map().and_then(|map| map.get_kw("revn")),
            Some(&Value::Integer(7))
        );
    }

    #[test]
    fn decodes_a_namespaced_keyword() {
        let mut bytes = vec![0xEF];
        push_string(&mut bytes, "clj/keyword");
        bytes.push(0x02);
        bytes.push(0xCD);
        push_string(&mut bytes, "app.common");
        bytes.push(0xCD);
        push_string(&mut bytes, "shape");
        let value = decode_fressian(&bytes).expect("keyword");
        assert_eq!(value, Value::Keyword("app.common/shape".to_owned()));
    }

    #[test]
    fn decodes_a_uuid_and_an_instant() {
        let id = uuid::Uuid::from_u128(0x550e_8400_e29b_41d4_a716_4466_5544_0000);
        let (high, low) = id.as_u64_pair();
        let mut bytes = vec![0xC3, 0xF8];
        bytes.extend_from_slice(&high.cast_signed().to_be_bytes());
        bytes.push(0xF8);
        bytes.extend_from_slice(&low.cast_signed().to_be_bytes());
        assert_eq!(decode_fressian(&bytes).expect("uuid"), Value::Uuid(id));

        let mut instant = vec![0xEF];
        push_string(&mut instant, "java/instant");
        instant.push(0x01);
        instant.push(0xCD);
        instant.push(0x0A); // 10
        assert_eq!(
            decode_fressian(&instant).expect("instant"),
            Value::Instant(10)
        );
    }

    #[test]
    fn decodes_a_pointer_map() {
        let id = uuid::Uuid::from_u128(9);
        let (high, low) = id.as_u64_pair();
        let mut bytes = vec![0xEF];
        push_string(&mut bytes, "penpot/pointer-map/v1");
        bytes.push(0x03);
        bytes.push(0xF8);
        bytes.extend_from_slice(&high.cast_signed().to_be_bytes());
        bytes.push(0xF8);
        bytes.extend_from_slice(&low.cast_signed().to_be_bytes());
        bytes.extend_from_slice(&[0xED, 0xFD]); // empty meta
        assert_eq!(
            decode_fressian(&bytes).expect("pointer"),
            Value::Pointer {
                id: Box::new(Value::Uuid(id)),
                meta: None,
            }
        );
    }

    #[test]
    fn decodes_an_objects_map() {
        let mut bytes = vec![0xEF];
        push_string(&mut bytes, "penpot/objects-map/v2");
        bytes.push(0x01);
        bytes.extend_from_slice(&fressian_map(&[("shape", 1)]));
        let value = decode_fressian(&bytes).expect("objects map");
        let Value::ObjectsMap(map) = value else {
            panic!("expected an objects map");
        };
        assert_eq!(map.get_kw("shape"), Some(&Value::Integer(1)));
    }

    #[test]
    fn rejects_nesting_past_the_depth_limit() {
        let depth = MAX_READ_DEPTH + 1;
        let mut bytes = vec![0xED; depth];
        bytes.push(0xF7);
        bytes.extend(std::iter::repeat_n(0xFD, depth));
        let error = decode_fressian(&bytes).expect_err("depth");
        assert!(matches!(error, FressianError::Depth { .. }));
    }

    #[test]
    fn rejects_declared_size_above_limit() {
        let mut blob = header(1, 1024);
        blob.extend_from_slice(&literal_block(b"x"));
        let limits = Limits {
            max_uncompressed_bytes: 16,
            ..Limits::default()
        };
        let error = decode(&blob, &limits).expect_err("too large");
        assert!(matches!(error, Error::TooLarge { size: 1024, .. }));
    }

    #[test]
    fn the_fressian_writer_round_trips_a_file_shaped_value() {
        let page_id = uuid::Uuid::from_u128(7);
        let shape_id = uuid::Uuid::from_u128(8);
        let value = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(page_id),
                    Value::map([
                        (Value::kw("name"), Value::str("Page 1")),
                        (
                            Value::kw("objects"),
                            Value::map([(
                                Value::Uuid(shape_id),
                                Value::map([
                                    (Value::kw("type"), Value::kw("rect")),
                                    (Value::kw("x"), Value::Integer(-12)),
                                    (Value::kw("opacity"), Value::Double(0.5)),
                                    (Value::kw("selrect"), Value::Nil),
                                    (Value::kw("hidden"), Value::Bool(false)),
                                    (Value::kw("touched-at"), Value::Instant(1_800_000_000_000)),
                                ]),
                            )]),
                        ),
                    ]),
                )]),
            ),
            (Value::kw("revn"), Value::Integer(12)),
            (
                Value::kw("features"),
                Value::Array(vec![Value::str("components/v2")]),
            ),
        ]);
        let encoded = encode_fressian(&value).expect("encode");
        let decoded = decode_fressian(&encoded).expect("decode");
        // Fressian has no array code: vectors come back as lists.
        let expected = match &value {
            Value::Map(map) => {
                let mut map = map.clone();
                map.insert(
                    Value::kw("features"),
                    Value::List(vec![Value::str("components/v2")]),
                );
                Value::Map(map)
            }
            other => other.clone(),
        };
        assert_eq!(decoded, expected);
    }

    #[test]
    fn the_fressian_writer_round_trips_pointers_and_objects_maps() {
        let pointer_id = uuid::Uuid::from_u128(21);
        let value = Value::map([
            (
                Value::kw("pages-index"),
                Value::map([(
                    Value::Uuid(uuid::Uuid::from_u128(22)),
                    Value::Pointer {
                        id: Box::new(Value::Uuid(pointer_id)),
                        meta: None,
                    },
                )]),
            ),
            (
                Value::kw("components"),
                Value::ObjectsMap(transit::Map::new()),
            ),
        ]);
        let encoded = encode_fressian(&value).expect("encode");
        let decoded = decode_fressian(&encoded).expect("decode");
        assert_eq!(decoded, value);
    }

    #[test]
    fn namespaced_keywords_keep_every_slash_before_the_last() {
        let value = Value::kw("a/b/c");
        let encoded = encode_fressian(&value).expect("encode");
        assert_eq!(decode_fressian(&encoded).expect("decode"), value);
    }

    #[test]
    fn values_outside_file_data_are_not_encoded() {
        let error = encode_fressian(&Value::BigDecimal("1.5".to_owned())).expect_err("unsupported");
        assert!(matches!(error, FressianError::Unsupported("bigdec")));
    }

    #[test]
    fn encodes_v4_blobs_that_decode_back() {
        let value = Value::map([
            (Value::kw("name"), Value::str("Board")),
            (Value::kw("revn"), Value::Integer(3)),
            (
                Value::kw("pages"),
                Value::Array(vec![Value::kw("one"), Value::kw("two")]),
            ),
        ]);
        let blob = encode(&value, &Limits::default()).expect("encode");
        assert_eq!(i16::from_be_bytes([blob[0], blob[1]]), 4);
        let mut expected = value.clone();
        if let Value::Map(map) = &value {
            let mut map = map.clone();
            map.insert(
                Value::kw("pages"),
                Value::List(vec![Value::kw("one"), Value::kw("two")]),
            );
            expected = Value::Map(map);
        }
        assert_eq!(decode(&blob, &Limits::default()).expect("decode"), expected);
    }

    #[test]
    fn refuses_to_encode_past_the_limit() {
        let limits = Limits {
            max_uncompressed_bytes: 4,
            ..Limits::default()
        };
        let error = encode(&Value::str("0123456789abcdef"), &limits).expect_err("limit");
        assert!(matches!(error, Error::TooLarge { .. }));
    }
}

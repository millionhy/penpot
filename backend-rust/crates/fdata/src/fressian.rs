//! A reader for the Fressian subset Penpot writes into file-data blobs.
//!
//! The byte codes come from `org.fressian.impl.Codes` (Datomic/fressian) and
//! the handlers mirror `app.common.fressian` plus the two Penpot structs the
//! file format adds (`penpot/pointer-map/v1` and `penpot/objects-map/v2`).
//! Only reading is implemented; writing file data belongs to a later slice.

use transit::{Map, Set, Value};
use uuid::Uuid;

/// The depth limit of `app.common.fressian/max-read-depth`.
pub const MAX_READ_DEPTH: usize = 128;
/// A safety cap on collection lengths; Fressian itself has no limit.
pub const MAX_COLLECTION_ITEMS: usize = 1_000_000;

/// Errors raised while reading Fressian data.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The input ends in the middle of a value.
    #[error("unexpected end of Fressian input")]
    Eof,
    /// A code that the reader does not implement.
    #[error("unsupported Fressian code 0x{0:02x}")]
    Code(u8),
    /// Nested values passed the configured depth.
    #[error("Fressian read depth exceeds {max}")]
    Depth {
        /// The configured limit.
        max: usize,
    },
    /// A string is not valid UTF-8.
    #[error("invalid UTF-8 in a Fressian string")]
    Utf8(#[from] std::str::Utf8Error),
    /// A priority-cache index was never written.
    #[error("priority cache index {index} is out of range")]
    PriorityCache {
        /// The requested index.
        index: usize,
    },
    /// A struct-cache index was never written.
    #[error("struct cache index {index} is out of range")]
    StructCache {
        /// The requested index.
        index: usize,
    },
    /// A negative or oversized collection length.
    #[error("invalid collection length {length}")]
    Length {
        /// The decoded length.
        length: i64,
    },
    /// A collection passed the configured item cap.
    #[error("collection length {length} exceeds limit {max}")]
    TooManyItems {
        /// The decoded length.
        length: usize,
        /// The configured cap.
        max: usize,
    },
    /// A struct field has an unexpected shape.
    #[error("malformed value for tag {tag}: expected {expected}")]
    Shape {
        /// The struct tag.
        tag: String,
        /// What the handler required.
        expected: &'static str,
    },
    /// A built-in struct tag arrived with the wrong field count.
    #[error("struct {tag} declared {fields} field(s), expected {expected}")]
    Fields {
        /// The struct tag.
        tag: String,
        /// The declared count.
        fields: usize,
        /// The required count.
        expected: usize,
    },
    /// A value that has no Fressian representation in file data.
    #[error("value kind {0} cannot be encoded as Fressian")]
    Unsupported(&'static str),
}

/// Read one Fressian value from `input`.
///
/// # Errors
///
/// Fails on truncated input, an unknown code, an invalid cache reference, a
/// malformed struct, or a collection above the default caps.
pub fn decode(input: &[u8]) -> Result<Value, Error> {
    Reader::new(input).read()
}

/// A stateful Fressian reader; the caches live for the whole document.
pub struct Reader<'a> {
    input: &'a [u8],
    pos: usize,
    depth: usize,
    max_depth: usize,
    max_items: usize,
    priority: Vec<Value>,
    structs: Vec<(String, usize)>,
}

impl<'a> Reader<'a> {
    /// A reader with the default depth and item caps.
    #[must_use]
    pub fn new(input: &'a [u8]) -> Self {
        Self::with_limits(input, MAX_READ_DEPTH, MAX_COLLECTION_ITEMS)
    }

    /// A reader with explicit caps.
    #[must_use]
    pub fn with_limits(input: &'a [u8], max_depth: usize, max_items: usize) -> Self {
        Self {
            input,
            pos: 0,
            depth: 0,
            max_depth,
            max_items,
            priority: Vec::new(),
            structs: Vec::new(),
        }
    }

    /// Read the top-level value.
    ///
    /// # Errors
    ///
    /// Same as [`decode`].
    pub fn read(&mut self) -> Result<Value, Error> {
        self.read_value()
    }

    fn read_value(&mut self) -> Result<Value, Error> {
        let code = self.read_u8()?;
        self.read_coded(code)
    }

    /// Read a value whose first byte was already consumed. Shared with the
    /// list loops so nested collections count against the depth limit.
    fn read_coded(&mut self, code: u8) -> Result<Value, Error> {
        if self.depth >= self.max_depth {
            return Err(Error::Depth {
                max: self.max_depth,
            });
        }
        self.depth += 1;
        let result = self.read_code(code);
        self.depth -= 1;
        result
    }

    fn read_code(&mut self, code: u8) -> Result<Value, Error> {
        match code {
            0x00..=0x3F => Ok(Value::Integer(i64::from(code))),
            0x40..=0x5F => self.read_packed_2(code),
            0x60..=0x6F => self.read_packed_3(code),
            0x70..=0x73 => self.read_packed_4(code),
            0x74..=0x77 => self.read_packed_5(code),
            0x78..=0x7B => self.read_packed_6(code),
            0x7C..=0x7F => self.read_packed_7(code),
            0x80..=0x9F => self.priority_value(usize::from(code - 0x80)),
            0xA0..=0xAF => self.struct_from_cache(usize::from(code - 0xA0)),
            0xB0..=0xB5 => {
                let tag = array_tag(code);
                self.read_tagged(tag, 2)
            }
            0xC0 => self.read_tagged("map", 1),
            0xC1 => self.read_tagged("set", 1),
            0xC3 => self.read_tagged("uuid", 2),
            0xC4 => self.read_tagged("regex", 1),
            0xC5 => self.read_tagged("uri", 1),
            0xC6 => self.read_tagged("bigint", 1),
            0xC7 => self.read_tagged("bigdec", 2),
            0xC8 => self.read_tagged("inst", 1),
            0xC9 => self.read_tagged("sym", 2),
            0xCA => self.read_tagged("key", 2),
            0xCC => {
                let index = self.read_count()?;
                self.priority_value(index)
            }
            0xCD => {
                let value = self.read_value()?;
                self.priority.push(value.clone());
                Ok(value)
            }
            0xCF => {
                self.read_footer()?;
                self.read_value()
            }
            0xD0..=0xD7 => {
                let length = usize::from(code - 0xD0);
                Ok(Value::Binary(self.read_bytes(length)?))
            }
            0xD8 => self.read_chunked_bytes(),
            0xD9 => {
                let length = self.read_count()?;
                Ok(Value::Binary(self.read_bytes(length)?))
            }
            0xDA..=0xE1 => {
                let length = usize::from(code - 0xDA);
                Ok(Value::Str(self.read_string(length)?))
            }
            0xE2 => self.read_chunked_string(),
            0xE3 => {
                let length = self.read_count()?;
                Ok(Value::Str(self.read_string(length)?))
            }
            0xE4..=0xEB => {
                let length = usize::from(code - 0xE4);
                self.read_list(length)
            }
            0xEC => {
                let length = self.read_count()?;
                self.read_list(length)
            }
            0xED => self.read_closed_list(),
            0xEE => self.read_open_list(),
            0xEF => self.read_struct_type(),
            0xF0 => {
                let index = self.read_count()?;
                self.struct_from_cache(index)
            }
            0xF5 => Ok(Value::Bool(true)),
            0xF6 => Ok(Value::Bool(false)),
            0xF7 => Ok(Value::Nil),
            0xF8 => Ok(Value::Integer(self.read_i64()?)),
            0xF9 => {
                let bits = self.read_u32()?;
                Ok(Value::Double(f64::from(f32::from_bits(bits))))
            }
            0xFA => Ok(Value::Double(f64::from_bits(self.read_u64()?))),
            0xFB => Ok(Value::Double(0.0)),
            0xFC => Ok(Value::Double(1.0)),
            0xFE => {
                self.priority.clear();
                self.structs.clear();
                self.read_value()
            }
            other => Err(Error::Code(other)),
        }
    }

    fn read_packed_2(&mut self, code: u8) -> Result<Value, Error> {
        let low = i64::from(self.read_u8()?.cast_signed());
        Ok(Value::Integer(((i64::from(code) - 0x50) << 8) | low))
    }

    fn read_packed_3(&mut self, code: u8) -> Result<Value, Error> {
        let low = i64::from(self.read_i16()?);
        Ok(Value::Integer(((i64::from(code) - 0x68) << 16) | low))
    }

    fn read_packed_4(&mut self, code: u8) -> Result<Value, Error> {
        let low = i64::from(self.read_i24()?);
        Ok(Value::Integer(((i64::from(code) - 0x72) << 24) | low))
    }

    fn read_packed_5(&mut self, code: u8) -> Result<Value, Error> {
        let low = i64::from(self.read_i32()?);
        Ok(Value::Integer(((i64::from(code) - 0x76) << 32) | low))
    }

    fn read_packed_6(&mut self, code: u8) -> Result<Value, Error> {
        let low = self.read_i40()?;
        Ok(Value::Integer(((i64::from(code) - 0x7A) << 40) | low))
    }

    fn read_packed_7(&mut self, code: u8) -> Result<Value, Error> {
        let low = self.read_i48()?;
        Ok(Value::Integer(((i64::from(code) - 0x7E) << 48) | low))
    }

    fn priority_value(&self, index: usize) -> Result<Value, Error> {
        self.priority
            .get(index)
            .cloned()
            .ok_or(Error::PriorityCache { index })
    }

    fn struct_from_cache(&mut self, index: usize) -> Result<Value, Error> {
        let (tag, fields) = self
            .structs
            .get(index)
            .cloned()
            .ok_or(Error::StructCache { index })?;
        self.read_tagged(&tag, fields)
    }

    fn read_struct_type(&mut self) -> Result<Value, Error> {
        let tag = match self.read_value()? {
            Value::Str(tag) => tag,
            other => Value::tagged("structtype", other).to_string(),
        };
        let fields = self.read_count()?;
        self.structs.push((tag.clone(), fields));
        self.read_tagged(&tag, fields)
    }

    fn read_tagged(&mut self, tag: &str, fields: usize) -> Result<Value, Error> {
        let items = self.read_fields(fields)?;
        handle_tag(tag, items)
    }

    fn read_fields(&mut self, fields: usize) -> Result<Vec<Value>, Error> {
        if fields > self.max_items {
            return Err(Error::TooManyItems {
                length: fields,
                max: self.max_items,
            });
        }
        let mut items = Vec::with_capacity(fields.min(64));
        for _ in 0..fields {
            items.push(self.read_value()?);
        }
        Ok(items)
    }

    fn read_list(&mut self, length: usize) -> Result<Value, Error> {
        Ok(Value::List(self.read_items(length)?))
    }

    fn read_items(&mut self, length: usize) -> Result<Vec<Value>, Error> {
        if length > self.max_items {
            return Err(Error::TooManyItems {
                length,
                max: self.max_items,
            });
        }
        let mut items = Vec::with_capacity(length.min(4096));
        for _ in 0..length {
            items.push(self.read_value()?);
        }
        Ok(items)
    }

    fn read_closed_list(&mut self) -> Result<Value, Error> {
        let mut items = Vec::new();
        loop {
            let code = self.read_u8()?;
            if code == 0xFD {
                return Ok(Value::List(items));
            }
            let value = self.read_coded(code)?;
            items.push(value);
            if items.len() > self.max_items {
                return Err(Error::TooManyItems {
                    length: items.len(),
                    max: self.max_items,
                });
            }
        }
    }

    fn read_open_list(&mut self) -> Result<Value, Error> {
        let mut items = Vec::new();
        loop {
            if self.pos >= self.input.len() {
                return Ok(Value::List(items));
            }
            let code = self.read_u8()?;
            if code == 0xFD {
                return Ok(Value::List(items));
            }
            items.push(self.read_coded(code)?);
            if items.len() > self.max_items {
                return Err(Error::TooManyItems {
                    length: items.len(),
                    max: self.max_items,
                });
            }
        }
    }

    fn read_chunked_bytes(&mut self) -> Result<Value, Error> {
        let mut out = Vec::new();
        loop {
            let code = self.read_u8()?;
            match code {
                0xD8 => {
                    let length = self.read_count()?;
                    out.extend_from_slice(&self.read_bytes(length)?);
                }
                0xD9 => {
                    let length = self.read_count()?;
                    out.extend_from_slice(&self.read_bytes(length)?);
                    return Ok(Value::Binary(out));
                }
                other => return Err(Error::Code(other)),
            }
        }
    }

    fn read_chunked_string(&mut self) -> Result<Value, Error> {
        let length = self.read_count()?;
        let mut out = self.read_string(length)?;
        loop {
            let code = self.read_u8()?;
            match code {
                0xE2 => {
                    let length = self.read_count()?;
                    out.push_str(&self.read_string(length)?);
                }
                0xE3 => {
                    let length = self.read_count()?;
                    out.push_str(&self.read_string(length)?);
                    return Ok(Value::Str(out));
                }
                other => return Err(Error::Code(other)),
            }
        }
    }

    fn read_footer(&mut self) -> Result<(), Error> {
        // The low three bytes of the magic followed by the length and checksum.
        if self.read_bytes(3)? != [0xCF, 0xCF, 0xCF] {
            return Err(Error::Code(0xCF));
        }
        let _length = self.read_u32()?;
        let _checksum = self.read_u32()?;
        self.priority.clear();
        self.structs.clear();
        Ok(())
    }

    fn read_count(&mut self) -> Result<usize, Error> {
        let Value::Integer(length) = self.read_value()? else {
            return Err(Error::Length { length: -1 });
        };
        let length = usize::try_from(length).map_err(|_| Error::Length { length })?;
        if length > self.max_items {
            return Err(Error::TooManyItems {
                length,
                max: self.max_items,
            });
        }
        Ok(length)
    }

    fn read_string(&mut self, length: usize) -> Result<String, Error> {
        let bytes = self.read_bytes(length)?;
        Ok(std::str::from_utf8(&bytes)?.to_owned())
    }

    fn read_bytes(&mut self, length: usize) -> Result<Vec<u8>, Error> {
        let end = self
            .pos
            .checked_add(length)
            .filter(|end| *end <= self.input.len())
            .ok_or(Error::Eof)?;
        let bytes = self.input[self.pos..end].to_vec();
        self.pos = end;
        Ok(bytes)
    }

    fn read_u8(&mut self) -> Result<u8, Error> {
        let byte = *self.input.get(self.pos).ok_or(Error::Eof)?;
        self.pos += 1;
        Ok(byte)
    }

    fn read_u32(&mut self) -> Result<u32, Error> {
        let bytes = self.read_bytes(4)?;
        Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_u64(&mut self) -> Result<u64, Error> {
        let bytes = self.read_bytes(8)?;
        let mut array = [0u8; 8];
        array.copy_from_slice(&bytes);
        Ok(u64::from_be_bytes(array))
    }

    fn read_i16(&mut self) -> Result<i16, Error> {
        let bytes = self.read_bytes(2)?;
        Ok(i16::from_be_bytes([bytes[0], bytes[1]]))
    }

    fn read_i24(&mut self) -> Result<i32, Error> {
        let bytes = self.read_bytes(3)?;
        let value = (i32::from(bytes[0]) << 16) | (i32::from(bytes[1]) << 8) | i32::from(bytes[2]);
        Ok((value << 8) >> 8)
    }

    fn read_i32(&mut self) -> Result<i32, Error> {
        let bytes = self.read_bytes(4)?;
        Ok(i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
    }

    fn read_i40(&mut self) -> Result<i64, Error> {
        let bytes = self.read_bytes(5)?;
        let mut value = 0i64;
        for byte in bytes {
            value = (value << 8) | i64::from(byte);
        }
        Ok((value << 24) >> 24)
    }

    fn read_i48(&mut self) -> Result<i64, Error> {
        let bytes = self.read_bytes(6)?;
        let mut value = 0i64;
        for byte in bytes {
            value = (value << 8) | i64::from(byte);
        }
        Ok((value << 16) >> 16)
    }

    fn read_i64(&mut self) -> Result<i64, Error> {
        let bytes = self.read_bytes(8)?;
        let mut array = [0u8; 8];
        array.copy_from_slice(&bytes);
        Ok(i64::from_be_bytes(array))
    }
}

fn array_tag(code: u8) -> &'static str {
    match code {
        0xB0 => "long[]",
        0xB1 => "double[]",
        0xB2 => "boolean[]",
        0xB3 => "int[]",
        0xB4 => "float[]",
        _ => "Object[]",
    }
}

fn handle_tag(tag: &str, items: Vec<Value>) -> Result<Value, Error> {
    match tag {
        "map" | "clj/map" => Ok(Value::Map(map_from_items(tag, items)?)),
        "linked/map" => Ok(Value::OrderedMap(map_from_items(tag, items)?)),
        "set" | "clj/set" => Ok(Value::Set(set_from_items(tag, items)?)),
        "linked/set" => Ok(Value::OrderedSet(set_from_items(tag, items)?)),
        "clj/vector" | "clj/list" | "clj/seq" => Ok(Value::List(list_from_items(tag, items)?)),
        "key" | "clj/keyword" => Ok(Value::Keyword(named(tag, &items)?)),
        "sym" | "clj/symbol" => Ok(Value::Symbol(named(tag, &items)?)),
        "uuid" => Ok(Value::Uuid(uuid_from(&items)?)),
        "inst" | "java/instant" => Ok(Value::Instant(integer(tag, &items, 0)?)),
        "char" => {
            let code = integer(tag, &items, 0)?;
            let code = u32::try_from(code).map_err(|_| Error::Shape {
                tag: tag.to_owned(),
                expected: "a character code",
            })?;
            char::from_u32(code)
                .map(Value::Char)
                .ok_or_else(|| Error::Shape {
                    tag: tag.to_owned(),
                    expected: "a Unicode scalar",
                })
        }
        "bigint" | "clj/bigint" => Ok(Value::BigInteger(bigint_from(&items)?)),
        "uri" => Ok(Value::Uri(string(tag, &items, 0)?)),
        "regex" => Ok(Value::tagged("regex", items[0].clone())),
        "penpot/pointer-map/v1" => pointer_from(tag, items),
        "penpot/objects-map/v2" => match items.into_iter().next() {
            Some(Value::Map(map)) => Ok(Value::ObjectsMap(map)),
            _ => Err(Error::Shape {
                tag: tag.to_owned(),
                expected: "one map field",
            }),
        },
        _ => Ok(Value::tagged(tag, Value::List(items))),
    }
}

fn map_from_items(tag: &str, items: Vec<Value>) -> Result<Map, Error> {
    let [rep] = <[Value; 1]>::try_from(items).map_err(|_| Error::Fields {
        tag: tag.to_owned(),
        fields: 1,
        expected: 1,
    })?;
    let (Value::List(pairs) | Value::Array(pairs)) = rep else {
        return Err(Error::Shape {
            tag: tag.to_owned(),
            expected: "a list of key/value pairs",
        });
    };
    if pairs.len() % 2 != 0 {
        return Err(Error::Shape {
            tag: tag.to_owned(),
            expected: "an even number of key/value entries",
        });
    }
    let mut map = Map::new();
    let mut pairs = pairs.into_iter();
    while let (Some(key), Some(value)) = (pairs.next(), pairs.next()) {
        map.push(key, value);
    }
    Ok(map)
}

fn set_from_items(tag: &str, items: Vec<Value>) -> Result<Set, Error> {
    let [rep] = <[Value; 1]>::try_from(items).map_err(|_| Error::Fields {
        tag: tag.to_owned(),
        fields: 1,
        expected: 1,
    })?;
    let values = list_from_rep(tag, rep)?;
    let mut set = Set::new();
    for value in values {
        set.insert(value);
    }
    Ok(set)
}

fn list_from_items(tag: &str, items: Vec<Value>) -> Result<Vec<Value>, Error> {
    let [rep] = <[Value; 1]>::try_from(items).map_err(|_| Error::Fields {
        tag: tag.to_owned(),
        fields: 1,
        expected: 1,
    })?;
    list_from_rep(tag, rep)
}

fn list_from_rep(tag: &str, rep: Value) -> Result<Vec<Value>, Error> {
    match rep {
        Value::List(items) | Value::Array(items) => Ok(items),
        _ => Err(Error::Shape {
            tag: tag.to_owned(),
            expected: "a list",
        }),
    }
}

fn named(tag: &str, items: &[Value]) -> Result<String, Error> {
    let [namespace, name] = items else {
        return Err(Error::Fields {
            tag: tag.to_owned(),
            fields: items.len(),
            expected: 2,
        });
    };
    let name = match name {
        Value::Str(name) => name.clone(),
        _ => {
            return Err(Error::Shape {
                tag: tag.to_owned(),
                expected: "a string name",
            })
        }
    };
    Ok(match namespace {
        Value::Str(namespace) if !namespace.is_empty() => format!("{namespace}/{name}"),
        _ => name,
    })
}

fn uuid_from(items: &[Value]) -> Result<Uuid, Error> {
    let [high, low] = items else {
        return Err(Error::Fields {
            tag: "uuid".to_owned(),
            fields: items.len(),
            expected: 2,
        });
    };
    let high = match high {
        Value::Integer(value) => u64::from_ne_bytes(value.to_ne_bytes()),
        _ => {
            return Err(Error::Shape {
                tag: "uuid".to_owned(),
                expected: "an integer high word",
            })
        }
    };
    let low = match low {
        Value::Integer(value) => u64::from_ne_bytes(value.to_ne_bytes()),
        _ => {
            return Err(Error::Shape {
                tag: "uuid".to_owned(),
                expected: "an integer low word",
            })
        }
    };
    Ok(Uuid::from_u64_pair(high, low))
}

fn pointer_from(tag: &str, items: Vec<Value>) -> Result<Value, Error> {
    let [high, low, meta] = <[Value; 3]>::try_from(items).map_err(|_| Error::Fields {
        tag: tag.to_owned(),
        fields: 3,
        expected: 3,
    })?;
    let id = Value::Uuid(uuid_from(&[high, low])?);
    let meta = match meta {
        Value::List(pairs) | Value::Array(pairs) if pairs.is_empty() => None,
        Value::List(pairs) | Value::Array(pairs) => {
            let rep = Value::List(pairs);
            let map = map_from_items(tag, vec![rep])?;
            Some(Box::new(Value::Map(map)))
        }
        _ => {
            return Err(Error::Shape {
                tag: tag.to_owned(),
                expected: "a meta list",
            })
        }
    };
    Ok(Value::Pointer {
        id: Box::new(id),
        meta,
    })
}

fn integer(tag: &str, items: &[Value], index: usize) -> Result<i64, Error> {
    match items.get(index) {
        Some(Value::Integer(value)) => Ok(*value),
        _ => Err(Error::Shape {
            tag: tag.to_owned(),
            expected: "an integer",
        }),
    }
}

fn string(tag: &str, items: &[Value], index: usize) -> Result<String, Error> {
    match items.get(index) {
        Some(Value::Str(value)) => Ok(value.clone()),
        _ => Err(Error::Shape {
            tag: tag.to_owned(),
            expected: "a string",
        }),
    }
}

fn bigint_from(items: &[Value]) -> Result<String, Error> {
    let Some(Value::Binary(bytes)) = items.first() else {
        return Err(Error::Shape {
            tag: "bigint".to_owned(),
            expected: "two's complement bytes",
        });
    };
    if bytes.is_empty() {
        return Ok("0".to_owned());
    }
    Ok(decimal_from_twos_complement(bytes))
}

/// Encode one value the way `app.common.fressian` writes file data.
///
/// The writer emits plain codes without the priority or struct caches: both
/// are optional in Fressian, and the reader fills each struct tag on its own.
///
/// # Errors
///
/// Fails on values that never appear in file data (decimals, cmaps, quoted
/// wrappers) and on nesting deeper than [`MAX_READ_DEPTH`].
pub fn encode(value: &Value) -> Result<Vec<u8>, Error> {
    let mut writer = Writer::default();
    writer.write_value(value)?;
    Ok(writer.out)
}

/// Fressian codes used by the writer.
const CODE_UUID: u8 = 0xC3;
const CODE_URI: u8 = 0xC5;
const CODE_BYTES: u8 = 0xD9;
const CODE_STRING: u8 = 0xE3;
const CODE_LIST: u8 = 0xEC;
const CODE_STRUCT: u8 = 0xEF;
const CODE_TRUE: u8 = 0xF5;
const CODE_FALSE: u8 = 0xF6;
const CODE_NIL: u8 = 0xF7;
const CODE_INT: u8 = 0xF8;
const CODE_DOUBLE: u8 = 0xFA;

#[derive(Default)]
struct Writer {
    out: Vec<u8>,
    depth: usize,
}

impl Writer {
    fn write_value(&mut self, value: &Value) -> Result<(), Error> {
        if self.depth >= MAX_READ_DEPTH {
            return Err(Error::Depth {
                max: MAX_READ_DEPTH,
            });
        }
        self.depth += 1;
        let result = self.write_uncounted(value);
        self.depth -= 1;
        result
    }

    fn write_uncounted(&mut self, value: &Value) -> Result<(), Error> {
        match value {
            Value::Nil => self.out.push(CODE_NIL),
            Value::Bool(true) => self.out.push(CODE_TRUE),
            Value::Bool(false) => self.out.push(CODE_FALSE),
            Value::Integer(value) => {
                self.out.push(CODE_INT);
                self.out.extend_from_slice(&value.to_be_bytes());
            }
            Value::Double(value) => {
                self.out.push(CODE_DOUBLE);
                self.out.extend_from_slice(&value.to_bits().to_be_bytes());
            }
            Value::Str(value) => self.write_string(value),
            Value::Keyword(name) => self.write_named("clj/keyword", name),
            Value::Symbol(name) => self.write_named("clj/symbol", name),
            Value::Uuid(uuid) => {
                let (high, low) = uuid.as_u64_pair();
                self.out.push(CODE_UUID);
                self.write_int(high.cast_signed());
                self.write_int(low.cast_signed());
            }
            Value::Instant(millis) => {
                self.write_tag("java/instant", 1);
                self.write_int(*millis);
            }
            Value::Char(value) => {
                self.write_tag("char", 1);
                self.write_int(i64::from(u32::from(*value)));
            }
            Value::Uri(value) => {
                self.out.push(CODE_URI);
                self.write_string(value);
            }
            Value::Binary(bytes) => {
                self.out.push(CODE_BYTES);
                self.write_int(
                    i64::try_from(bytes.len())
                        .map_err(|_| Error::Unsupported("binary longer than i64"))?,
                );
                self.out.extend_from_slice(bytes);
            }
            Value::Map(map) => self.write_map("clj/map", map)?,
            Value::OrderedMap(map) => self.write_map("linked/map", map)?,
            Value::Set(set) => self.write_list_like("clj/set", set.iter())?,
            Value::OrderedSet(set) => self.write_list_like("linked/set", set.iter())?,
            // The reader folds `clj/vector`, `clj/list` and `clj/seq` into
            // `Value::List`, so the original kind is gone. File data treats
            // these as vectors (shapes, pages, fills), and a vector stays
            // usable where code expected a list while the reverse is not.
            Value::Array(items) | Value::List(items) => {
                self.write_list_like("clj/vector", items.iter())?;
            }
            Value::ObjectsMap(map) => {
                self.write_tag("penpot/objects-map/v2", 1);
                self.write_map("clj/map", map)?;
            }
            Value::Pointer { id, meta } => self.write_pointer(id, meta.as_deref())?,
            Value::Tagged { tag, rep } => self.write_tagged(tag, rep)?,
            Value::Special(_)
            | Value::BigInteger(_)
            | Value::BigDecimal(_)
            | Value::VerboseInstant(_)
            | Value::Duration(_)
            | Value::Cmap(_)
            | Value::Quoted(_)
            | Value::WithMeta { .. }
            | Value::PathData(_) => {
                return Err(Error::Unsupported(value_kind(value)));
            }
        }
        Ok(())
    }

    fn write_tag(&mut self, tag: &str, fields: usize) {
        self.out.push(CODE_STRUCT);
        self.write_string(tag);
        self.write_int(i64::try_from(fields).unwrap_or(i64::MAX));
    }

    fn write_string(&mut self, value: &str) {
        self.out.push(CODE_STRING);
        self.write_int(i64::try_from(value.len()).unwrap_or(i64::MAX));
        self.out.extend_from_slice(value.as_bytes());
    }

    fn write_int(&mut self, value: i64) {
        self.out.push(CODE_INT);
        self.out.extend_from_slice(&value.to_be_bytes());
    }

    fn write_named(&mut self, tag: &str, name: &str) {
        let (namespace, name) = match name.rsplit_once('/') {
            Some((namespace, name)) => (namespace, name),
            None => ("", name),
        };
        self.write_tag(tag, 2);
        self.write_string(namespace);
        self.write_string(name);
    }

    fn write_map(&mut self, tag: &str, map: &Map) -> Result<(), Error> {
        self.write_tag(tag, 1);
        self.out.push(CODE_LIST);
        self.write_int(i64::try_from(map.len().saturating_mul(2)).unwrap_or(i64::MAX));
        for (key, value) in map.iter() {
            self.write_value(key)?;
            self.write_value(value)?;
        }
        Ok(())
    }

    fn write_list_like<'a>(
        &mut self,
        tag: &str,
        items: impl Iterator<Item = &'a Value>,
    ) -> Result<(), Error> {
        let items: Vec<&Value> = items.collect();
        self.write_tag(tag, 1);
        self.out.push(CODE_LIST);
        self.write_int(i64::try_from(items.len()).unwrap_or(i64::MAX));
        for item in items {
            self.write_value(item)?;
        }
        Ok(())
    }

    fn write_pointer(&mut self, id: &Value, meta: Option<&Value>) -> Result<(), Error> {
        let Some(id) = id.as_uuid() else {
            return Err(Error::Unsupported("pointer id"));
        };
        let (high, low) = id.as_u64_pair();
        self.write_tag("penpot/pointer-map/v1", 3);
        self.write_int(high.cast_signed());
        self.write_int(low.cast_signed());
        let pairs: Vec<(&Value, &Value)> = match meta {
            None => Vec::new(),
            Some(meta) => match meta.as_map() {
                Some(map) => map.iter().collect(),
                None => return Err(Error::Unsupported("pointer meta")),
            },
        };
        self.out.push(CODE_LIST);
        self.write_int(i64::try_from(pairs.len().saturating_mul(2)).unwrap_or(i64::MAX));
        for (key, value) in pairs {
            self.write_value(key)?;
            self.write_value(value)?;
        }
        Ok(())
    }

    fn write_tagged(&mut self, tag: &str, rep: &Value) -> Result<(), Error> {
        match rep {
            Value::List(items) | Value::Array(items) => {
                self.write_tag(tag, items.len());
                for item in items {
                    self.write_value(item)?;
                }
            }
            other => {
                self.write_tag(tag, 1);
                self.write_value(other)?;
            }
        }
        Ok(())
    }
}

fn value_kind(value: &Value) -> &'static str {
    match value {
        Value::Special(_) => "special-double",
        Value::BigInteger(_) => "bigint",
        Value::BigDecimal(_) => "bigdec",
        Value::VerboseInstant(_) => "verbose-instant",
        Value::Duration(_) => "duration",
        Value::Cmap(_) => "cmap",
        Value::Quoted(_) => "quoted",
        Value::WithMeta { .. } => "with-meta",
        Value::PathData(_) => "path-data",
        _ => "unknown",
    }
}

/// Convert big-endian two's complement bytes to a decimal string.
fn decimal_from_twos_complement(bytes: &[u8]) -> String {
    let negative = bytes[0] & 0x80 != 0;
    let mut magnitude = bytes.to_vec();
    if negative {
        for byte in &mut magnitude {
            *byte = !*byte;
        }
        for byte in magnitude.iter_mut().rev() {
            let (value, overflow) = byte.overflowing_add(1);
            *byte = value;
            if !overflow {
                break;
            }
        }
    }
    let mut digits = Vec::new();
    while magnitude.iter().any(|byte| *byte != 0) {
        let mut remainder = 0u32;
        for byte in &mut magnitude {
            let current = (remainder << 8) | u32::from(*byte);
            *byte = u8::try_from(current / 10).unwrap_or(0);
            remainder = current % 10;
        }
        digits.push(b'0' + u8::try_from(remainder).unwrap_or(0));
    }
    if digits.is_empty() {
        digits.push(b'0');
    }
    digits.reverse();
    let digits = String::from_utf8(digits).unwrap_or_else(|_| "0".to_owned());
    if negative && digits != "0" {
        format!("-{digits}")
    } else {
        digits
    }
}

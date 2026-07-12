//! Generic reader/writer for Valve's binary "VDF" KeyValues format, as
//! used by `shortcuts.vdf`. See Ticket 3 on the map for the type-byte
//! layout this was scoped against.
//!
//! This stays generic (an untyped, order-preserving tree of fields)
//! rather than a `Shortcut` struct with named fields, so unknown/unowned
//! fields round-trip byte-for-byte instead of being silently dropped —
//! that's the "preserve fields we don't own" requirement from the
//! ticket. `src/shortcuts.rs` layers the shortcuts-specific meaning
//! (upsert/remove by appid) on top of this.

use std::fmt;

const TYPE_OBJECT: u8 = 0x00;
const TYPE_STRING: u8 = 0x01;
const TYPE_INT32: u8 = 0x02;
const TYPE_END: u8 = 0x08;

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Order-preserving key-value list; VDF has no notion of map ordering
    /// guarantees, but Steam is more likely to accept files that look
    /// like the ones it wrote, so we don't reorder anything.
    Object(Vec<(String, Value)>),
    Str(String),
    /// Stored as `i32` for the LE byte round-trip; some fields (like
    /// `appid`) are semantically `u32` — callers bit-cast at the edge.
    Int32(i32),
}

#[derive(Debug)]
pub struct ParseError(String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "VDF parse error: {}", self.0)
    }
}

impl std::error::Error for ParseError {}

/// Parse a buffer as an implicit top-level object: fields are read until
/// either a `TYPE_END` byte or end-of-buffer, whichever comes first.
/// This mirrors how real `shortcuts.vdf` files are structured (no
/// leading type byte or key for the root) and matches the same
/// EOF-as-implicit-close leniency other VDF tooling uses.
pub fn parse(bytes: &[u8]) -> Result<Value, ParseError> {
    let mut pos = 0;
    let fields = parse_fields(bytes, &mut pos)?;
    Ok(Value::Object(fields))
}

pub fn to_bytes(value: &Value) -> Vec<u8> {
    let mut out = Vec::new();
    if let Value::Object(fields) = value {
        write_fields(&mut out, fields);
    }
    out
}

fn parse_fields(bytes: &[u8], pos: &mut usize) -> Result<Vec<(String, Value)>, ParseError> {
    let mut fields = Vec::new();
    loop {
        if *pos >= bytes.len() {
            break;
        }
        let type_byte = bytes[*pos];
        *pos += 1;
        if type_byte == TYPE_END {
            break;
        }

        let key = read_cstring(bytes, pos)?;
        let value = match type_byte {
            TYPE_OBJECT => Value::Object(parse_fields(bytes, pos)?),
            TYPE_STRING => Value::Str(read_cstring(bytes, pos)?),
            TYPE_INT32 => Value::Int32(read_i32(bytes, pos)?),
            other => {
                return Err(ParseError(format!(
                    "unknown type byte 0x{other:02x} at offset {}",
                    *pos - 1
                )));
            }
        };
        fields.push((key, value));
    }
    Ok(fields)
}

fn read_cstring(bytes: &[u8], pos: &mut usize) -> Result<String, ParseError> {
    let start = *pos;
    let end = bytes[start..]
        .iter()
        .position(|&b| b == 0)
        .map(|i| start + i)
        .ok_or_else(|| ParseError("unterminated string (missing NUL)".into()))?;
    *pos = end + 1;
    Ok(String::from_utf8_lossy(&bytes[start..end]).into_owned())
}

fn read_i32(bytes: &[u8], pos: &mut usize) -> Result<i32, ParseError> {
    let end = *pos + 4;
    let slice = bytes
        .get(*pos..end)
        .ok_or_else(|| ParseError("truncated int32".into()))?;
    *pos = end;
    Ok(i32::from_le_bytes(slice.try_into().unwrap()))
}

fn write_fields(out: &mut Vec<u8>, fields: &[(String, Value)]) {
    for (key, value) in fields {
        match value {
            Value::Object(nested) => {
                out.push(TYPE_OBJECT);
                write_cstring(out, key);
                write_fields(out, nested);
                out.push(TYPE_END);
            }
            Value::Str(s) => {
                out.push(TYPE_STRING);
                write_cstring(out, key);
                write_cstring(out, s);
            }
            Value::Int32(i) => {
                out.push(TYPE_INT32);
                write_cstring(out, key);
                out.extend_from_slice(&i.to_le_bytes());
            }
        }
    }
    out.push(TYPE_END);
}

fn write_cstring(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_nested_object_with_all_types() {
        let value = Value::Object(vec![(
            "shortcuts".into(),
            Value::Object(vec![(
                "0".into(),
                Value::Object(vec![
                    ("appid".into(), Value::Int32(-123456)),
                    ("appname".into(), Value::Str("My Game".into())),
                    ("tags".into(), Value::Object(vec![])),
                ]),
            )]),
        )]);

        let bytes = to_bytes(&value);
        let parsed = parse(&bytes).unwrap();

        assert_eq!(parsed, value);
    }

    #[test]
    fn empty_buffer_parses_as_empty_object() {
        assert_eq!(parse(&[]).unwrap(), Value::Object(vec![]));
    }

    #[test]
    fn unknown_type_byte_is_a_parse_error() {
        let bytes = [0xffu8, b'k', 0x00];
        let err = parse(&bytes).unwrap_err();
        assert!(err.to_string().contains("0xff"));
    }

    #[test]
    fn truncated_int32_is_a_parse_error() {
        let mut bytes = vec![TYPE_INT32];
        bytes.extend_from_slice(b"k\0");
        bytes.extend_from_slice(&[1, 2]); // only 2 of 4 bytes
        assert!(parse(&bytes).is_err());
    }

    #[test]
    fn root_level_trailing_end_marker_is_tolerated() {
        // Real Steam-written files end the root with an extra 0x08;
        // our own writer emits one too (see write_fields), so parsing
        // it back must not choke on the "extra" terminator.
        let value = Value::Object(vec![("k".into(), Value::Int32(1))]);
        let mut bytes = to_bytes(&value);
        assert_eq!(bytes.last(), Some(&TYPE_END));
        bytes.push(TYPE_END); // simulate a second trailing marker
        assert_eq!(parse(&bytes).unwrap(), value);
    }
}

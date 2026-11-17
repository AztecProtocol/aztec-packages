//! A minimal msgpack value reader and writer.
//!
//! Hand-written instead of using `rmpv`, whose `rmp` dependency enables `num-traits/std`;
//! `num-traits` is also a dependency of the core's arkworks backend, and the workspace keeps `std`
//! features off the core's dependencies (see `scripts/check_embedded.sh`).

use std::fmt;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Nil,
    Boolean(bool),
    /// Any non-negative integer.
    UInt(u64),
    /// A negative integer.
    Int(i64),
    Float(f64),
    String(String),
    Binary(Vec<u8>),
    Array(Vec<Value>),
    Map(Vec<(Value, Value)>),
    /// An extension type: the type tag and its data.
    Ext(i8, Vec<u8>),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::String(s.to_string())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::String(s)
    }
}

impl From<u64> for Value {
    fn from(v: u64) -> Value {
        Value::UInt(v)
    }
}

impl From<u32> for Value {
    fn from(v: u32) -> Value {
        Value::UInt(u64::from(v))
    }
}

impl From<u8> for Value {
    fn from(v: u8) -> Value {
        Value::UInt(u64::from(v))
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Nil => write!(f, "nil"),
            Value::Boolean(b) => write!(f, "bool {b}"),
            Value::UInt(v) => write!(f, "integer {v}"),
            Value::Int(v) => write!(f, "integer {v}"),
            Value::Float(v) => write!(f, "float {v}"),
            Value::String(s) => write!(f, "str {s:?}"),
            Value::Binary(b) => write!(f, "bin of {} bytes", b.len()),
            Value::Array(a) => write!(f, "array of {} elements", a.len()),
            Value::Map(m) => write!(f, "map of {} entries", m.len()),
            Value::Ext(t, d) => write!(f, "ext type {t} of {} bytes", d.len()),
        }
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
}

const MAX_DEPTH: u32 = 128;

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.bytes.len() < n {
            return Err("unexpected end of input".to_string());
        }
        let (head, tail) = self.bytes.split_at(n);
        self.bytes = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], String> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.array::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    fn u32_len(&mut self) -> Result<usize, String> {
        usize::try_from(self.u32()?).map_err(|_| "length does not fit usize".to_string())
    }

    fn string(&mut self, len: usize) -> Result<Value, String> {
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec())
            .map(Value::String)
            .map_err(|_| "invalid utf-8 in str".to_string())
    }

    fn values(&mut self, len: usize, depth: u32) -> Result<Vec<Value>, String> {
        // Every element takes at least one byte, which bounds the allocation by the input size.
        let mut out = Vec::with_capacity(len.min(self.bytes.len()));
        for _ in 0..len {
            out.push(self.value(depth + 1)?);
        }
        Ok(out)
    }

    fn map(&mut self, len: usize, depth: u32) -> Result<Value, String> {
        let mut out = Vec::with_capacity(len.min(self.bytes.len()));
        for _ in 0..len {
            let k = self.value(depth + 1)?;
            let v = self.value(depth + 1)?;
            out.push((k, v));
        }
        Ok(Value::Map(out))
    }

    fn ext(&mut self, len: usize) -> Result<Value, String> {
        let tag = self.u8()? as i8;
        Ok(Value::Ext(tag, self.take(len)?.to_vec()))
    }

    fn value(&mut self, depth: u32) -> Result<Value, String> {
        if depth > MAX_DEPTH {
            return Err("msgpack nesting too deep".to_string());
        }
        let marker = self.u8()?;
        Ok(match marker {
            0x00..=0x7f => Value::UInt(u64::from(marker)),
            0x80..=0x8f => self.map(usize::from(marker & 0x0f), depth)?,
            0x90..=0x9f => Value::Array(self.values(usize::from(marker & 0x0f), depth)?),
            0xa0..=0xbf => self.string(usize::from(marker & 0x1f))?,
            0xc0 => Value::Nil,
            0xc2 => Value::Boolean(false),
            0xc3 => Value::Boolean(true),
            0xc4 => {
                let n = usize::from(self.u8()?);
                Value::Binary(self.take(n)?.to_vec())
            }
            0xc5 => {
                let n = usize::from(self.u16()?);
                Value::Binary(self.take(n)?.to_vec())
            }
            0xc6 => {
                let n = self.u32_len()?;
                Value::Binary(self.take(n)?.to_vec())
            }
            0xc7 => {
                let n = usize::from(self.u8()?);
                self.ext(n)?
            }
            0xc8 => {
                let n = usize::from(self.u16()?);
                self.ext(n)?
            }
            0xc9 => {
                let n = self.u32_len()?;
                self.ext(n)?
            }
            0xca => Value::Float(f64::from(f32::from_be_bytes(self.array()?))),
            0xcb => Value::Float(f64::from_be_bytes(self.array()?)),
            0xcc => Value::UInt(u64::from(self.u8()?)),
            0xcd => Value::UInt(u64::from(self.u16()?)),
            0xce => Value::UInt(u64::from(self.u32()?)),
            0xcf => Value::UInt(self.u64()?),
            0xd0 => signed(i64::from(i8::from_be_bytes(self.array()?))),
            0xd1 => signed(i64::from(i16::from_be_bytes(self.array()?))),
            0xd2 => signed(i64::from(i32::from_be_bytes(self.array()?))),
            0xd3 => signed(i64::from_be_bytes(self.array()?)),
            0xd4 => self.ext(1)?,
            0xd5 => self.ext(2)?,
            0xd6 => self.ext(4)?,
            0xd7 => self.ext(8)?,
            0xd8 => self.ext(16)?,
            0xd9 => {
                let n = usize::from(self.u8()?);
                self.string(n)?
            }
            0xda => {
                let n = usize::from(self.u16()?);
                self.string(n)?
            }
            0xdb => {
                let n = self.u32_len()?;
                self.string(n)?
            }
            0xdc => {
                let n = usize::from(self.u16()?);
                Value::Array(self.values(n, depth)?)
            }
            0xdd => {
                let n = self.u32_len()?;
                Value::Array(self.values(n, depth)?)
            }
            0xde => {
                let n = usize::from(self.u16()?);
                self.map(n, depth)?
            }
            0xdf => {
                let n = self.u32_len()?;
                self.map(n, depth)?
            }
            0xe0..=0xff => Value::Int(i64::from(marker as i8)),
            0xc1 => return Err("reserved msgpack marker 0xc1".to_string()),
        })
    }
}

fn signed(v: i64) -> Value {
    match u64::try_from(v) {
        Ok(u) => Value::UInt(u),
        Err(_) => Value::Int(v),
    }
}

/// Reads exactly one value from `bytes`.
pub fn read(bytes: &[u8]) -> Result<Value, String> {
    let mut reader = Reader { bytes };
    let value = reader.value(0)?;
    if !reader.bytes.is_empty() {
        return Err(format!("{} trailing bytes after the msgpack value", reader.bytes.len()));
    }
    Ok(value)
}

fn write_len(out: &mut Vec<u8>, len: usize, fix: Option<(u8, usize)>, markers: [u8; 3]) {
    match fix {
        Some((base, max)) if len <= max => out.push(base | len as u8),
        _ if markers[0] != 0 && len <= 0xff => {
            out.push(markers[0]);
            out.push(len as u8);
        }
        _ if len <= 0xffff => {
            out.push(markers[1]);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        }
        _ => {
            out.push(markers[2]);
            out.extend_from_slice(&(len as u32).to_be_bytes());
        }
    }
}

/// Writes `value` with the most compact encoding of each element.
pub fn write(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Nil => out.push(0xc0),
        Value::Boolean(b) => out.push(if *b { 0xc3 } else { 0xc2 }),
        Value::UInt(v) => match *v {
            0..=0x7f => out.push(*v as u8),
            0x80..=0xff => out.extend_from_slice(&[0xcc, *v as u8]),
            0x100..=0xffff => {
                out.push(0xcd);
                out.extend_from_slice(&(*v as u16).to_be_bytes());
            }
            0x1_0000..=0xffff_ffff => {
                out.push(0xce);
                out.extend_from_slice(&(*v as u32).to_be_bytes());
            }
            _ => {
                out.push(0xcf);
                out.extend_from_slice(&v.to_be_bytes());
            }
        },
        Value::Int(v) => {
            out.push(0xd3);
            out.extend_from_slice(&v.to_be_bytes());
        }
        Value::Float(v) => {
            out.push(0xcb);
            out.extend_from_slice(&v.to_be_bytes());
        }
        Value::String(s) => {
            write_len(out, s.len(), Some((0xa0, 31)), [0xd9, 0xda, 0xdb]);
            out.extend_from_slice(s.as_bytes());
        }
        Value::Binary(b) => {
            write_len(out, b.len(), None, [0xc4, 0xc5, 0xc6]);
            out.extend_from_slice(b);
        }
        Value::Array(items) => {
            write_len(out, items.len(), Some((0x90, 15)), [0, 0xdc, 0xdd]);
            for item in items {
                write(out, item);
            }
        }
        Value::Map(entries) => {
            write_len(out, entries.len(), Some((0x80, 15)), [0, 0xde, 0xdf]);
            for (k, v) in entries {
                write(out, k);
                write(out, v);
            }
        }
        Value::Ext(tag, data) => {
            write_len(out, data.len(), None, [0xc7, 0xc8, 0xc9]);
            out.push(*tag as u8);
            out.extend_from_slice(data);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(v: Value) {
        let mut out = Vec::new();
        write(&mut out, &v);
        assert_eq!(read(&out), Ok(v));
    }

    #[test]
    fn scalars_round_trip() {
        for v in [
            0u64,
            1,
            0x7f,
            0x80,
            0xff,
            0x100,
            0xffff,
            0x1_0000,
            0xffff_ffff,
            0x1_0000_0000,
            u64::MAX,
        ] {
            round_trip(Value::UInt(v));
        }
        for v in [-1i64, -32, -33, -128, -129, i64::MIN] {
            round_trip(Value::Int(v));
        }
        round_trip(Value::Nil);
        round_trip(Value::Boolean(true));
        round_trip(Value::Float(1.5));
    }

    #[test]
    fn containers_round_trip() {
        for len in [0usize, 15, 16, 31, 32, 255, 256, 65535, 65536] {
            round_trip(Value::String("x".repeat(len)));
            round_trip(Value::Binary(vec![7; len]));
        }
        for len in [0usize, 15, 16, 65536] {
            round_trip(Value::Array(vec![Value::UInt(1); len]));
            round_trip(Value::Map((0..len as u64).map(|i| (Value::UInt(i), Value::Nil)).collect()));
        }
        round_trip(Value::Ext(5, vec![1, 2, 3]));
    }

    #[test]
    fn rejects_truncated_input_and_trailing_bytes() {
        assert!(read(&[0xc4, 0x02, 0x01]).is_err());
        assert!(read(&[0x01, 0x02]).is_err());
        assert!(read(&[0xc1]).is_err());
    }

    #[test]
    fn decodes_signed_encodings_of_non_negative_integers() {
        assert_eq!(read(&[0xd0, 0x05]), Ok(Value::UInt(5)));
        assert_eq!(read(&[0xd0, 0xff]), Ok(Value::Int(-1)));
    }
}

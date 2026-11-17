//! Conversions between `$crate::msgpack::Value` and core types, following barretenberg's msgpack conventions.

use std::fmt;

use crate::msgpack::Value;
use avm_sim_core::fixed_vec::FixedVec;
use avm_sim_core::types::{EncodedFields, MerkleTreeId, RevertCode};
use avm_sim_core::{Fr, Point};

/// A decoding failure, with the path of map keys and array indices where it happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError {
    path: Vec<String>,
    message: String,
}

impl DecodeError {
    pub fn new(message: impl Into<String>) -> DecodeError {
        DecodeError { path: Vec::new(), message: message.into() }
    }

    pub(crate) fn at(mut self, segment: impl Into<String>) -> DecodeError {
        self.path.push(segment.into());
        self
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path: Vec<&str> = self.path.iter().rev().map(String::as_str).collect();
        write!(
            f,
            "{}: {}",
            if path.is_empty() { "<root>".to_string() } else { path.join(".") },
            self.message
        )
    }
}

impl std::error::Error for DecodeError {}

pub type Result<T> = std::result::Result<T, DecodeError>;

pub trait Decode: Sized {
    fn decode(value: &Value) -> Result<Self>;
}

pub trait Encode {
    fn encode(&self) -> Value;
}

fn type_error<T>(expected: &str, value: &Value) -> Result<T> {
    Err(DecodeError::new(format!("expected {expected}, found {value}")))
}

pub(crate) fn as_map(value: &Value) -> Result<&[(Value, Value)]> {
    match value {
        Value::Map(entries) => Ok(entries),
        other => type_error("map", other),
    }
}

/// Looks up a string key in a msgpack map. Unknown keys are ignored, as in barretenberg; missing
/// keys are an error (barretenberg leaves them at their default, but every producer writes all of
/// them, so a missing key indicates a schema mismatch).
pub(crate) fn field<T: Decode>(map: &[(Value, Value)], key: &str) -> Result<T> {
    let value = map
        .iter()
        .find(|(k, _)| k.as_str() == Some(key))
        .map(|(_, v)| v)
        .ok_or_else(|| DecodeError::new(format!("missing key '{key}'")))?;
    T::decode(value).map_err(|e| e.at(key))
}

pub(crate) fn optional_field<T: Decode>(map: &[(Value, Value)], key: &str) -> Result<Option<T>> {
    match map.iter().find(|(k, _)| k.as_str() == Some(key)) {
        Some((_, v)) => Option::<T>::decode(v).map_err(|e| e.at(key)),
        None => Ok(None),
    }
}

pub(crate) fn entry(key: &str, value: Value) -> (Value, Value) {
    (Value::from(key), value)
}

/// Implements `Decode` and `Encode` for a struct encoded as a map with the given keys.
macro_rules! msgpack_map {
    ($ty:ident $(<$g:ident>)? { $($field:ident : $key:literal),* $(,)? }) => {
        impl$(<$g: $crate::codec::Decode>)? $crate::codec::Decode for $ty$(<$g>)? {
            fn decode(value: &$crate::msgpack::Value) -> $crate::codec::Result<Self> {
                let map = $crate::codec::as_map(value)?;
                Ok($ty { $($field: $crate::codec::field(map, $key)?,)* })
            }
        }

        impl$(<$g: $crate::codec::Encode>)? $crate::codec::Encode for $ty$(<$g>)? {
            fn encode(&self) -> $crate::msgpack::Value {
                $crate::msgpack::Value::Map(vec![$($crate::codec::entry($key, self.$field.encode()),)*])
            }
        }
    };
}
pub(crate) use msgpack_map;

impl Decode for Fr {
    fn decode(value: &Value) -> Result<Fr> {
        let bytes = bytes32(value)?;
        Fr::from_be_bytes_canonical(&bytes)
            .ok_or_else(|| DecodeError::new("field element is not canonical"))
    }
}

impl Encode for Fr {
    fn encode(&self) -> Value {
        Value::Binary(self.to_be_bytes().to_vec())
    }
}

fn bytes32(value: &Value) -> Result<[u8; 32]> {
    match value {
        Value::Binary(bytes) => bytes
            .as_slice()
            .try_into()
            .map_err(|_| DecodeError::new(format!("expected 32 bytes, found {}", bytes.len()))),
        other => type_error("bin", other),
    }
}

/// Grumpkin points are `{ x, y }`; the point at infinity has every bit of both coordinates set.
impl Decode for Point {
    fn decode(value: &Value) -> Result<Point> {
        let map = as_map(value)?;
        let raw = |key: &str| -> Result<[u8; 32]> {
            let v = map
                .iter()
                .find(|(k, _)| k.as_str() == Some(key))
                .map(|(_, v)| v)
                .ok_or_else(|| DecodeError::new(format!("missing key '{key}'")))?;
            bytes32(v).map_err(|e| e.at(key))
        };
        let (x, y) = (raw("x")?, raw("y")?);
        if x == [0xff; 32] && y == [0xff; 32] {
            return Ok(Point::INFINITY);
        }
        let coordinate = |bytes: &[u8; 32], key: &str| {
            Fr::from_be_bytes_canonical(bytes).ok_or_else(|| {
                DecodeError::new("field element is not canonical").at(key.to_string())
            })
        };
        Ok(Point::new(coordinate(&x, "x")?, coordinate(&y, "y")?))
    }
}

impl Encode for Point {
    fn encode(&self) -> Value {
        let (x, y) = if self.is_infinity() {
            (Value::Binary(vec![0xff; 32]), Value::Binary(vec![0xff; 32]))
        } else {
            (self.x.encode(), self.y.encode())
        };
        Value::Map(vec![entry("x", x), entry("y", y)])
    }
}

fn unsigned(value: &Value) -> Result<u64> {
    match value {
        Value::UInt(v) => Ok(*v),
        other => type_error("unsigned integer", other),
    }
}

macro_rules! unsigned_int {
    ($($t:ty),*) => {$(
        impl Decode for $t {
            fn decode(value: &Value) -> Result<$t> {
                let v = unsigned(value)?;
                <$t>::try_from(v).map_err(|_| DecodeError::new(format!("{v} does not fit {}", stringify!($t))))
            }
        }

        impl Encode for $t {
            fn encode(&self) -> Value {
                Value::from(*self)
            }
        }
    )*};
}
unsigned_int!(u8, u32, u64);

/// A positive integer when it fits 64 bits, otherwise a decimal string.
impl Decode for u128 {
    fn decode(value: &Value) -> Result<u128> {
        match value {
            Value::UInt(v) => Ok(u128::from(*v)),
            Value::String(s) => {
                if s.is_empty() || s.len() > 39 || !s.bytes().all(|c| c.is_ascii_digit()) {
                    return Err(DecodeError::new(format!("invalid uint128 string '{s}'")));
                }
                s.parse().map_err(|_| DecodeError::new(format!("uint128 out of range '{s}'")))
            }
            other => type_error("integer or decimal string", other),
        }
    }
}

impl Encode for u128 {
    fn encode(&self) -> Value {
        match u64::try_from(*self) {
            Ok(v) => Value::from(v),
            Err(_) => Value::from(self.to_string()),
        }
    }
}

impl Decode for bool {
    fn decode(value: &Value) -> Result<bool> {
        match value {
            Value::Boolean(b) => Ok(*b),
            other => type_error("bool", other),
        }
    }
}

impl Encode for bool {
    fn encode(&self) -> Value {
        Value::Boolean(*self)
    }
}

impl Decode for String {
    fn decode(value: &Value) -> Result<String> {
        match value {
            Value::String(s) => Ok(s.clone()),
            other => type_error("str", other),
        }
    }
}

impl Encode for String {
    fn encode(&self) -> Value {
        Value::from(self.as_str())
    }
}

/// Byte vectors (bytecode) are `bin`.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct Bytes(pub Vec<u8>);

impl Decode for Bytes {
    fn decode(value: &Value) -> Result<Bytes> {
        match value {
            Value::Binary(b) => Ok(Bytes(b.clone())),
            other => type_error("bin", other),
        }
    }
}

impl Encode for Bytes {
    fn encode(&self) -> Value {
        Value::Binary(self.0.clone())
    }
}

/// The array of the field elements.
impl Decode for EncodedFields {
    fn decode(value: &Value) -> Result<EncodedFields> {
        Vec::<Fr>::decode(value).map(|fields| EncodedFields::from_fields(&fields))
    }
}

/// Writes each element's bytes as they are, without checking them.
impl Encode for EncodedFields {
    fn encode(&self) -> Value {
        let element = |le: &[u8]| Value::Binary(le.iter().rev().copied().collect());
        Value::Array(self.encoded().chunks_exact(32).map(element).collect())
    }
}

impl<T: Decode> Decode for Vec<T> {
    fn decode(value: &Value) -> Result<Vec<T>> {
        match value {
            Value::Array(items) => items
                .iter()
                .enumerate()
                .map(|(i, item)| T::decode(item).map_err(|e| e.at(format!("[{i}]"))))
                .collect(),
            other => type_error("array", other),
        }
    }
}

impl<T: Encode> Encode for Vec<T> {
    fn encode(&self) -> Value {
        Value::Array(self.iter().map(Encode::encode).collect())
    }
}

impl<T: Decode, const N: usize> Decode for FixedVec<T, N> {
    fn decode(value: &Value) -> Result<FixedVec<T, N>> {
        let items = Vec::<T>::decode(value)?;
        let len = items.len();
        FixedVec::from_vec(items)
            .ok_or_else(|| DecodeError::new(format!("expected {N} elements, found {len}")))
    }
}

impl<T: Encode, const N: usize> Encode for FixedVec<T, N> {
    fn encode(&self) -> Value {
        Value::Array(self.iter().map(Encode::encode).collect())
    }
}

impl<T: Decode> Decode for Option<T> {
    fn decode(value: &Value) -> Result<Option<T>> {
        match value {
            Value::Nil => Ok(None),
            other => T::decode(other).map(Some),
        }
    }
}

impl<T: Encode> Encode for Option<T> {
    fn encode(&self) -> Value {
        self.as_ref().map_or(Value::Nil, Encode::encode)
    }
}

impl Decode for MerkleTreeId {
    fn decode(value: &Value) -> Result<MerkleTreeId> {
        let v = u8::decode(value)?;
        MerkleTreeId::from_u8(v).ok_or_else(|| DecodeError::new(format!("invalid tree id {v}")))
    }
}

impl Encode for MerkleTreeId {
    fn encode(&self) -> Value {
        Value::from(*self as u8)
    }
}

impl Decode for RevertCode {
    fn decode(value: &Value) -> Result<RevertCode> {
        let v = u8::decode(value)?;
        RevertCode::from_u8(v).ok_or_else(|| DecodeError::new(format!("invalid revert code {v}")))
    }
}

impl Encode for RevertCode {
    fn encode(&self) -> Value {
        Value::from(*self as u8)
    }
}

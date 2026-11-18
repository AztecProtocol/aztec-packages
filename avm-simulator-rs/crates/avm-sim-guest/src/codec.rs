//! The guest's binary encoding, for any type that implements serde's traits.
//!
//! Values are written in order with no field names or type markers:
//! - `bool`: one byte, 0 or 1;
//! - integers: fixed width, little-endian;
//! - field elements: their canonical integer as four little-endian 64-bit limbs (32 bytes), so that
//!   decoding one is a copy and a comparison with the modulus;
//! - sequences, strings and byte strings: the length as a `u32`, then the items (UTF-8 for strings,
//!   raw bytes for byte strings);
//! - `Option`: a byte, 0 for `None` or 1 followed by the value;
//! - enums: the variant's index as a `u32`, then its fields;
//! - structs and tuples: their fields, with nothing around them.
//!
//! Decoding is the cost that matters: it runs inside the zkVM on every input byte, where a
//! fixed-width read takes a few instructions and a variable-length integer a loop.

use alloc::vec::Vec;
use core::fmt;

use serde::de::{self, DeserializeSeed, IntoDeserializer, Visitor};
use serde::ser::{self, Serialize};

/// Why a value could not be encoded or decoded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The input ends inside a value.
    UnexpectedEnd,
    /// Bytes are left after the value.
    TrailingBytes,
    /// A value is out of range: a `bool` other than 0 or 1, an `Option` tag other than 0 or 1, a
    /// string that is not UTF-8, a length over `u32::MAX`, or a value its type rejects.
    Invalid,
    /// The type uses something the encoding does not have: floats, chars, maps, or
    /// self-describing deserialization.
    Unsupported,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

impl core::error::Error for Error {}

impl de::Error for Error {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        Error::Invalid
    }
}

impl ser::Error for Error {
    fn custom<T: fmt::Display>(_msg: T) -> Self {
        Error::Invalid
    }
}

/// Encodes `value`.
pub fn encode<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    encode_into(&mut out, value)?;
    Ok(out)
}

/// Appends the encoding of `value` to `out`. On error, `out` may hold part of it.
pub fn encode_into<T: Serialize + ?Sized>(out: &mut Vec<u8>, value: &T) -> Result<(), Error> {
    let mut encoder = Encoder { out: core::mem::take(out) };
    let result = value.serialize(&mut encoder);
    *out = encoder.out;
    result
}

/// Decodes a value that takes up all of `bytes`.
pub fn decode<'de, T: de::Deserialize<'de>>(bytes: &'de [u8]) -> Result<T, Error> {
    match decode_prefix(bytes)? {
        (value, []) => Ok(value),
        _ => Err(Error::TrailingBytes),
    }
}

/// Decodes a value from the start of `bytes`, and returns it with the bytes after it.
pub fn decode_prefix<'de, T: de::Deserialize<'de>>(
    bytes: &'de [u8],
) -> Result<(T, &'de [u8]), Error> {
    let mut decoder = Decoder { input: bytes };
    let value = T::deserialize(&mut decoder)?;
    Ok((value, decoder.input))
}

struct Encoder {
    out: Vec<u8>,
}

impl Encoder {
    fn length(&mut self, len: usize) -> Result<(), Error> {
        let len = u32::try_from(len).map_err(|_| Error::Invalid)?;
        self.out.extend_from_slice(&len.to_le_bytes());
        Ok(())
    }

    fn variant(&mut self, index: u32) {
        self.out.extend_from_slice(&index.to_le_bytes());
    }
}

macro_rules! encode_int {
    ($($method:ident: $ty:ty),*) => {
        $(fn $method(self, v: $ty) -> Result<(), Error> {
            self.out.extend_from_slice(&v.to_le_bytes());
            Ok(())
        })*
    };
}

macro_rules! unsupported {
    ($($method:ident($($arg:ty),*) -> $ret:ty),*) => {
        $(fn $method(self, $(_: $arg),*) -> Result<$ret, Error> {
            Err(Error::Unsupported)
        })*
    };
}

impl ser::Serializer for &mut Encoder {
    type Ok = ();
    type Error = Error;
    type SerializeSeq = Self;
    type SerializeTuple = Self;
    type SerializeTupleStruct = Self;
    type SerializeTupleVariant = Self;
    type SerializeMap = ser::Impossible<(), Error>;
    type SerializeStruct = Self;
    type SerializeStructVariant = Self;

    fn serialize_bool(self, v: bool) -> Result<(), Error> {
        self.out.push(u8::from(v));
        Ok(())
    }

    encode_int!(serialize_u8: u8, serialize_u16: u16, serialize_u32: u32, serialize_u64: u64,
                serialize_u128: u128, serialize_i8: i8, serialize_i16: i16, serialize_i32: i32,
                serialize_i64: i64, serialize_i128: i128);

    unsupported!(serialize_f32(f32) -> (), serialize_f64(f64) -> (), serialize_char(char) -> (),
                 serialize_map(Option<usize>) -> Self::SerializeMap);

    fn serialize_str(self, v: &str) -> Result<(), Error> {
        self.serialize_bytes(v.as_bytes())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<(), Error> {
        self.length(v.len())?;
        self.out.extend_from_slice(v);
        Ok(())
    }

    fn serialize_none(self) -> Result<(), Error> {
        self.out.push(0);
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        self.out.push(1);
        value.serialize(self)
    }

    fn serialize_unit(self) -> Result<(), Error> {
        Ok(())
    }

    fn serialize_unit_struct(self, _name: &'static str) -> Result<(), Error> {
        Ok(())
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
    ) -> Result<(), Error> {
        self.variant(index);
        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _name: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        self.variant(index);
        value.serialize(self)
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self, Error> {
        self.length(len.ok_or(Error::Unsupported)?)?;
        Ok(self)
    }

    fn serialize_tuple(self, _len: usize) -> Result<Self, Error> {
        Ok(self)
    }

    fn serialize_tuple_struct(self, _name: &'static str, _len: usize) -> Result<Self, Error> {
        Ok(self)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        _len: usize,
    ) -> Result<Self, Error> {
        self.variant(index);
        Ok(self)
    }

    fn serialize_struct(self, _name: &'static str, _len: usize) -> Result<Self, Error> {
        Ok(self)
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        index: u32,
        _: &'static str,
        _len: usize,
    ) -> Result<Self, Error> {
        self.variant(index);
        Ok(self)
    }

    fn is_human_readable(&self) -> bool {
        false
    }
}

/// Every compound value is its elements or fields in order.
macro_rules! encode_compound {
    ($($trait:ident :: $method:ident),*) => {
        $(impl ser::$trait for &mut Encoder {
            type Ok = ();
            type Error = Error;
            fn $method<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), Error> {
                value.serialize(&mut **self)
            }
            fn end(self) -> Result<(), Error> {
                Ok(())
            }
        })*
    };
}

encode_compound!(
    SerializeSeq::serialize_element,
    SerializeTuple::serialize_element,
    SerializeTupleStruct::serialize_field,
    SerializeTupleVariant::serialize_field
);

impl ser::SerializeStruct for &mut Encoder {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(&mut **self)
    }
    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

impl ser::SerializeStructVariant for &mut Encoder {
    type Ok = ();
    type Error = Error;
    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        _: &'static str,
        value: &T,
    ) -> Result<(), Error> {
        value.serialize(&mut **self)
    }
    fn end(self) -> Result<(), Error> {
        Ok(())
    }
}

struct Decoder<'de> {
    input: &'de [u8],
}

impl<'de> Decoder<'de> {
    fn take(&mut self, n: usize) -> Result<&'de [u8], Error> {
        let (head, rest) = self.input.split_at_checked(n).ok_or(Error::UnexpectedEnd)?;
        self.input = rest;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let (head, rest) = self.input.split_first_chunk::<N>().ok_or(Error::UnexpectedEnd)?;
        self.input = rest;
        Ok(*head)
    }

    fn length(&mut self) -> Result<usize, Error> {
        usize::try_from(u32::from_le_bytes(self.array()?)).map_err(|_| Error::Invalid)
    }

    fn flag(&mut self) -> Result<bool, Error> {
        match self.array::<1>()? {
            [0] => Ok(false),
            [1] => Ok(true),
            _ => Err(Error::Invalid),
        }
    }
}

macro_rules! decode_int {
    ($($method:ident: $ty:ty => $visit:ident),*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.$visit(<$ty>::from_le_bytes(self.array()?))
        })*
    };
}

macro_rules! decode_unsupported {
    ($($method:ident),*) => {
        $(fn $method<V: Visitor<'de>>(self, _visitor: V) -> Result<V::Value, Error> {
            Err(Error::Unsupported)
        })*
    };
}

impl<'de> de::Deserializer<'de> for &mut Decoder<'de> {
    type Error = Error;

    decode_unsupported!(
        deserialize_any,
        deserialize_f32,
        deserialize_f64,
        deserialize_char,
        deserialize_map,
        deserialize_identifier,
        deserialize_ignored_any
    );

    decode_int!(deserialize_u8: u8 => visit_u8, deserialize_u16: u16 => visit_u16,
                deserialize_u32: u32 => visit_u32, deserialize_u64: u64 => visit_u64,
                deserialize_u128: u128 => visit_u128, deserialize_i8: i8 => visit_i8,
                deserialize_i16: i16 => visit_i16, deserialize_i32: i32 => visit_i32,
                deserialize_i64: i64 => visit_i64, deserialize_i128: i128 => visit_i128);

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bool(self.flag()?)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let len = self.length()?;
        let s = core::str::from_utf8(self.take(len)?).map_err(|_| Error::Invalid)?;
        visitor.visit_borrowed_str(s)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_str(visitor)
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let len = self.length()?;
        visitor.visit_borrowed_bytes(self.take(len)?)
    }

    fn deserialize_byte_buf<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_bytes(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        if self.flag()? { visitor.visit_some(self) } else { visitor.visit_none() }
    }

    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_unit_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_unit()
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let remaining = self.length()?;
        visitor.visit_seq(Items { decoder: self, remaining })
    }

    fn deserialize_tuple<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_seq(Items { decoder: self, remaining: len })
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_tuple(len, visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        _name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        self.deserialize_tuple(fields.len(), visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        visitor.visit_enum(self)
    }

    fn is_human_readable(&self) -> bool {
        false
    }
}

/// The elements of a sequence or tuple, or the fields of a struct.
struct Items<'a, 'de> {
    decoder: &'a mut Decoder<'de>,
    remaining: usize,
}

impl<'de> de::SeqAccess<'de> for Items<'_, 'de> {
    type Error = Error;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Error> {
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        seed.deserialize(&mut *self.decoder).map(Some)
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.remaining)
    }
}

impl<'de> de::EnumAccess<'de> for &mut Decoder<'de> {
    type Error = Error;
    type Variant = Self;

    fn variant_seed<V: DeserializeSeed<'de>>(self, seed: V) -> Result<(V::Value, Self), Error> {
        let index = u32::from_le_bytes(self.array()?);
        let variant = seed.deserialize(IntoDeserializer::<Error>::into_deserializer(index))?;
        Ok((variant, self))
    }
}

impl<'de> de::VariantAccess<'de> for &mut Decoder<'de> {
    type Error = Error;

    fn unit_variant(self) -> Result<(), Error> {
        Ok(())
    }

    fn newtype_variant_seed<T: DeserializeSeed<'de>>(self, seed: T) -> Result<T::Value, Error> {
        seed.deserialize(self)
    }

    fn tuple_variant<V: Visitor<'de>>(self, len: usize, visitor: V) -> Result<V::Value, Error> {
        de::Deserializer::deserialize_tuple(self, len, visitor)
    }

    fn struct_variant<V: Visitor<'de>>(
        self,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Error> {
        de::Deserializer::deserialize_tuple(self, fields.len(), visitor)
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;
    use alloc::vec;

    use avm_sim_core::Fr;
    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
    enum Shape {
        Empty,
        Point(u8),
        Pair(u16, bool),
        Named { label: String },
    }

    #[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
    struct Sample {
        flag: bool,
        small: u8,
        wide: u128,
        signed: i32,
        field: Fr,
        items: Vec<u64>,
        maybe: Option<u32>,
        nothing: Option<u32>,
        shapes: Vec<Shape>,
        pair: (u16, u8),
        text: String,
    }

    fn sample() -> Sample {
        Sample {
            flag: true,
            small: 7,
            wide: u128::MAX - 5,
            signed: -3,
            field: -Fr::ONE,
            items: vec![1, 2, 3],
            maybe: Some(9),
            nothing: None,
            shapes: vec![
                Shape::Empty,
                Shape::Point(4),
                Shape::Pair(5, false),
                Shape::Named { label: "x".into() },
            ],
            pair: (300, 1),
            text: "héllo".into(),
        }
    }

    #[test]
    fn values_round_trip() {
        let value = sample();
        let bytes = encode(&value).unwrap_or_default();
        assert_eq!(decode::<Sample>(&bytes), Ok(value));
    }

    #[test]
    fn the_layout_is_fixed_width_little_endian() {
        let bytes =
            encode(&(true, 0x0102u16, Some(3u8), vec![0xaau8], -Fr::ONE)).unwrap_or_default();
        let mut expected = vec![1, 0x02, 0x01, 1, 3, 1, 0, 0, 0, 0xaa];
        for limb in (-Fr::ONE).to_canonical_limbs() {
            expected.extend_from_slice(&limb.to_le_bytes());
        }
        assert_eq!(bytes, expected);
        assert_eq!(encode(&Shape::Pair(1, true)), Ok(vec![2, 0, 0, 0, 1, 0, 1]));
    }

    #[test]
    fn malformed_input_is_rejected() {
        let bytes = encode(&sample()).unwrap_or_default();
        for len in [0, 1, bytes.len() / 2, bytes.len() - 1] {
            assert_eq!(
                decode::<Sample>(bytes.get(..len).unwrap_or_default()),
                Err(Error::UnexpectedEnd)
            );
        }
        let mut longer = bytes.clone();
        longer.push(0);
        assert_eq!(decode::<Sample>(&longer), Err(Error::TrailingBytes));
        assert_eq!(decode::<bool>(&[2]), Err(Error::Invalid));
        assert_eq!(decode::<Option<u8>>(&[2, 0]), Err(Error::Invalid));
        assert_eq!(decode::<Shape>(&[4, 0, 0, 0]), Err(Error::Invalid));
        let modulus: Vec<u8> = Fr::MODULUS_LIMBS.iter().flat_map(|l| l.to_le_bytes()).collect();
        assert_eq!(decode::<Fr>(&modulus), Err(Error::Invalid));
        assert_eq!(encode(&1.5f64), Err(Error::Unsupported));
    }
}

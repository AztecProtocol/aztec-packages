//! The guest's binary encoding, for any type that implements serde's traits.
//!
//! A value is a sequence of 64-bit words, written in order with no field names or type markers:
//! - `bool`, integers up to 64 bits, `Option` tags, enum variant indexes and lengths: one word each
//!   (signed integers sign-extended);
//! - 128-bit integers: two words, the low one first;
//! - field elements: their canonical integer as four limbs, the low one first;
//! - sequences: the length, then the items;
//! - strings and byte strings: the length in bytes, then the bytes in words, eight to a word in
//!   little-endian order, the last word padded with zero bytes;
//! - `Option`: 0 for `None`, or 1 followed by the value;
//! - enums: the variant's index, then its fields;
//! - structs and tuples: their fields, with nothing around them.
//!
//! Decoding is the cost that matters: it runs inside the zkVM. A zkVM program that reads its input
//! into memory aligned for 64-bit words decodes it with one load a word, where reading a word at
//! any byte offset takes a load per byte on targets without unaligned loads. As bytes (for files
//! and byte streams), each word is its eight little-endian bytes.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use serde::de::{self, DeserializeSeed, IntoDeserializer, Visitor};
use serde::ser::{self, Serialize};

/// Why a value could not be encoded or decoded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Error {
    /// The input ends inside a value.
    UnexpectedEnd,
    /// Words are left after the value.
    TrailingWords,
    /// A value is out of range: a `bool` or an `Option` tag other than 0 or 1, an integer too
    /// large for its type, a string that is not UTF-8, nonzero padding, or a value its type
    /// rejects; or bytes that are not whole words.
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
pub fn encode<T: Serialize + ?Sized>(value: &T) -> Result<Vec<u64>, Error> {
    let mut out = Vec::new();
    encode_into(&mut out, value)?;
    Ok(out)
}

/// Appends the encoding of `value` to `out`. On error, `out` may hold part of it.
pub fn encode_into<T: Serialize + ?Sized>(out: &mut Vec<u64>, value: &T) -> Result<(), Error> {
    let mut encoder = Encoder { out: core::mem::take(out) };
    let result = value.serialize(&mut encoder);
    *out = encoder.out;
    result
}

/// Decodes a value that takes up all of `words`.
pub fn decode<'de, T: de::Deserialize<'de>>(words: &'de [u64]) -> Result<T, Error> {
    match decode_prefix(words)? {
        (value, []) => Ok(value),
        _ => Err(Error::TrailingWords),
    }
}

/// Decodes a value from the start of `words`, and returns it with the words after it.
pub fn decode_prefix<'de, T: de::Deserialize<'de>>(
    words: &'de [u64],
) -> Result<(T, &'de [u64]), Error> {
    let mut decoder = Decoder { input: words };
    let value = T::deserialize(&mut decoder)?;
    Ok((value, decoder.input))
}

/// Appends `list` to `out` as its length and its words.
pub fn encode_words(out: &mut Vec<u64>, list: &[u64]) {
    out.push(list.len() as u64);
    out.extend_from_slice(list);
}

/// Splits a list written by [`encode_words`] from the start of `words`, without copying it, and
/// returns it with the words after it.
pub fn decode_words(words: &[u64]) -> Result<(&[u64], &[u64]), Error> {
    let mut decoder = Decoder { input: words };
    let len = decoder.length()?;
    let list = decoder.take(len)?;
    Ok((list, decoder.input))
}

/// `words` as bytes, each word as its eight little-endian bytes.
pub fn to_bytes(words: &[u64]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The words of `bytes`, eight little-endian bytes to a word.
pub fn from_bytes(bytes: &[u8]) -> Result<Vec<u64>, Error> {
    let (words, []) = bytes.as_chunks::<8>() else {
        return Err(Error::Invalid);
    };
    Ok(words.iter().map(|w| u64::from_le_bytes(*w)).collect())
}

struct Encoder {
    out: Vec<u64>,
}

impl Encoder {
    fn word(&mut self, word: u64) {
        self.out.push(word);
    }

    fn length(&mut self, len: usize) -> Result<(), Error> {
        self.word(u64::try_from(len).map_err(|_| Error::Invalid)?);
        Ok(())
    }
}

macro_rules! encode_unsigned {
    ($($method:ident: $ty:ty),*) => {
        $(fn $method(self, v: $ty) -> Result<(), Error> {
            self.word(u64::from(v));
            Ok(())
        })*
    };
}

macro_rules! encode_signed {
    ($($method:ident: $ty:ty),*) => {
        $(fn $method(self, v: $ty) -> Result<(), Error> {
            self.word(i64::from(v) as u64);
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
        self.word(u64::from(v));
        Ok(())
    }

    encode_unsigned!(serialize_u8: u8, serialize_u16: u16, serialize_u32: u32, serialize_u64: u64);
    encode_signed!(serialize_i8: i8, serialize_i16: i16, serialize_i32: i32, serialize_i64: i64);

    fn serialize_u128(self, v: u128) -> Result<(), Error> {
        self.word(v as u64);
        self.word((v >> 64) as u64);
        Ok(())
    }

    fn serialize_i128(self, v: i128) -> Result<(), Error> {
        self.serialize_u128(v as u128)
    }

    unsupported!(serialize_f32(f32) -> (), serialize_f64(f64) -> (), serialize_char(char) -> (),
                 serialize_map(Option<usize>) -> Self::SerializeMap);

    fn serialize_str(self, v: &str) -> Result<(), Error> {
        self.serialize_bytes(v.as_bytes())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<(), Error> {
        self.length(v.len())?;
        for chunk in v.chunks(8) {
            let mut word = [0u8; 8];
            for (to, from) in word.iter_mut().zip(chunk) {
                *to = *from;
            }
            self.word(u64::from_le_bytes(word));
        }
        Ok(())
    }

    fn serialize_none(self) -> Result<(), Error> {
        self.word(0);
        Ok(())
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), Error> {
        self.word(1);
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
        self.word(u64::from(index));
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
        self.word(u64::from(index));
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
        self.word(u64::from(index));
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
        self.word(u64::from(index));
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
    input: &'de [u64],
}

impl<'de> Decoder<'de> {
    fn word(&mut self) -> Result<u64, Error> {
        let (first, rest) = self.input.split_first().ok_or(Error::UnexpectedEnd)?;
        self.input = rest;
        Ok(*first)
    }

    fn take(&mut self, n: usize) -> Result<&'de [u64], Error> {
        let (head, rest) = self.input.split_at_checked(n).ok_or(Error::UnexpectedEnd)?;
        self.input = rest;
        Ok(head)
    }

    fn length(&mut self) -> Result<usize, Error> {
        usize::try_from(self.word()?).map_err(|_| Error::Invalid)
    }

    fn flag(&mut self) -> Result<bool, Error> {
        match self.word()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(Error::Invalid),
        }
    }

    fn bytes(&mut self) -> Result<Vec<u8>, Error> {
        let len = self.length()?;
        let words = self.take(len.div_ceil(8))?;
        let mut bytes = to_bytes(words);
        if bytes.get(len..).is_some_and(|padding| padding.iter().any(|b| *b != 0)) {
            return Err(Error::Invalid);
        }
        bytes.truncate(len);
        Ok(bytes)
    }
}

macro_rules! decode_unsigned {
    ($($method:ident: $ty:ty => $visit:ident),*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.$visit(<$ty>::try_from(self.word()?).map_err(|_| Error::Invalid)?)
        })*
    };
}

macro_rules! decode_signed {
    ($($method:ident: $ty:ty => $visit:ident),*) => {
        $(fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
            visitor.$visit(<$ty>::try_from(self.word()? as i64).map_err(|_| Error::Invalid)?)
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

    decode_unsigned!(deserialize_u8: u8 => visit_u8, deserialize_u16: u16 => visit_u16,
                     deserialize_u32: u32 => visit_u32);
    decode_signed!(deserialize_i8: i8 => visit_i8, deserialize_i16: i16 => visit_i16,
                   deserialize_i32: i32 => visit_i32);

    fn deserialize_u64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_u64(self.word()?)
    }

    fn deserialize_i64<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_i64(self.word()? as i64)
    }

    fn deserialize_u128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let low = self.word()?;
        let high = self.word()?;
        visitor.visit_u128(u128::from(low) | (u128::from(high) << 64))
    }

    fn deserialize_i128<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let low = self.word()?;
        let high = self.word()?;
        visitor.visit_i128((u128::from(low) | (u128::from(high) << 64)) as i128)
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_bool(self.flag()?)
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        let s = String::from_utf8(self.bytes()?).map_err(|_| Error::Invalid)?;
        visitor.visit_string(s)
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        self.deserialize_str(visitor)
    }

    fn deserialize_bytes<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Error> {
        visitor.visit_byte_buf(self.bytes()?)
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
        let index = u32::try_from(self.word()?).map_err(|_| Error::Invalid)?;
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
            text: "héllo, world".into(),
        }
    }

    #[test]
    fn values_round_trip() {
        let value = sample();
        let words = encode(&value).unwrap_or_default();
        assert_eq!(decode::<Sample>(&words), Ok(value));
        assert_eq!(from_bytes(&to_bytes(&words)), Ok(words));
    }

    #[test]
    fn the_layout_is_whole_little_endian_words() {
        let words = encode(&(true, 0x0102u16, Some(-2i8), vec![0xaau8], -Fr::ONE, 1u128 << 64))
            .unwrap_or_default();
        let mut expected = vec![1, 0x0102, 1, (-2i64) as u64, 1, 0xaa];
        expected.extend((-Fr::ONE).to_canonical_limbs());
        expected.extend([0, 1]);
        assert_eq!(words, expected);
        assert_eq!(encode(&Shape::Pair(1, true)), Ok(vec![2, 1, 1]));
        assert_eq!(
            encode(&serde_bytes_like(b"abcdefghi")),
            Ok(vec![9, u64::from_le_bytes(*b"abcdefgh"), u64::from(b'i')])
        );
        assert_eq!(to_bytes(&[0x0102]), vec![2, 1, 0, 0, 0, 0, 0, 0]);
    }

    struct Bytes<'a>(&'a [u8]);

    impl Serialize for Bytes<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            serializer.serialize_bytes(self.0)
        }
    }

    fn serde_bytes_like(bytes: &[u8]) -> Bytes<'_> {
        Bytes(bytes)
    }

    #[test]
    fn word_lists_are_split_where_they_are() {
        let mut words = vec![7];
        encode_words(&mut words, &[1, 2, 3]);
        words.push(9);
        let (list, rest) = decode_words(words.get(1..).unwrap_or_default()).unwrap();
        assert_eq!((list, rest), (&[1, 2, 3][..], &[9][..]));
        assert_eq!(decode_words(&[4, 1, 2]), Err(Error::UnexpectedEnd));
    }

    #[test]
    fn malformed_input_is_rejected() {
        let words = encode(&sample()).unwrap_or_default();
        for len in [0, 1, words.len() / 2, words.len() - 1] {
            assert_eq!(
                decode::<Sample>(words.get(..len).unwrap_or_default()),
                Err(Error::UnexpectedEnd)
            );
        }
        let mut longer = words.clone();
        longer.push(0);
        assert_eq!(decode::<Sample>(&longer), Err(Error::TrailingWords));
        assert_eq!(decode::<bool>(&[2]), Err(Error::Invalid));
        assert_eq!(decode::<Option<u8>>(&[2, 0]), Err(Error::Invalid));
        assert_eq!(decode::<u8>(&[256]), Err(Error::Invalid));
        assert_eq!(decode::<i8>(&[(-129i64) as u64]), Err(Error::Invalid));
        assert_eq!(decode::<Shape>(&[4]), Err(Error::Invalid));
        assert_eq!(decode::<String>(&[1, 0x100 | u64::from(b'a')]), Err(Error::Invalid));
        assert_eq!(decode::<String>(&[1, 0xff]), Err(Error::Invalid));
        assert_eq!(decode::<Fr>(&Fr::MODULUS_LIMBS), Err(Error::Invalid));
        assert_eq!(from_bytes(&[0; 9]), Err(Error::Invalid));
        assert_eq!(encode(&1.5f64), Err(Error::Unsupported));
    }
}

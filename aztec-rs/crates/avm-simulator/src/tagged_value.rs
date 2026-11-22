//! Memory values: a field element or an unsigned integer, with its type tag.

use core::fmt;

use aztec_crypto::Fr;

use aztec_core::constants::{
    MEM_TAG_FF, MEM_TAG_U1, MEM_TAG_U8, MEM_TAG_U16, MEM_TAG_U32, MEM_TAG_U64, MEM_TAG_U128,
};

#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, serde::Serialize, serde::Deserialize,
)]
pub enum Tag {
    FF,
    U1,
    U8,
    U16,
    U32,
    U64,
    U128,
}

impl Tag {
    pub const ALL: [Tag; 7] = [Tag::FF, Tag::U1, Tag::U8, Tag::U16, Tag::U32, Tag::U64, Tag::U128];

    /// The tag with the given numeric value; `None` if it is out of range.
    pub fn from_u8(v: u8) -> Option<Tag> {
        Tag::ALL.into_iter().find(|t| t.to_u8() == v)
    }

    pub fn to_u8(self) -> u8 {
        match self {
            Tag::FF => MEM_TAG_FF,
            Tag::U1 => MEM_TAG_U1,
            Tag::U8 => MEM_TAG_U8,
            Tag::U16 => MEM_TAG_U16,
            Tag::U32 => MEM_TAG_U32,
            Tag::U64 => MEM_TAG_U64,
            Tag::U128 => MEM_TAG_U128,
        }
    }

    /// Bit width of the integer tags; `None` for FF.
    pub fn bits(self) -> Option<u32> {
        match self {
            Tag::FF => None,
            Tag::U1 => Some(1),
            Tag::U8 => Some(8),
            Tag::U16 => Some(16),
            Tag::U32 => Some(32),
            Tag::U64 => Some(64),
            Tag::U128 => Some(128),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaggedValueError {
    /// The operands have different tags.
    TagMismatch,
    /// The operation is not defined for the tag (bitwise operations on FF).
    InvalidOperationTag,
    DivisionByZero,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
pub enum TaggedValue {
    FF(Fr),
    U1(bool),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    U128(u128),
}

impl Default for TaggedValue {
    fn default() -> Self {
        TaggedValue::FF(Fr::ZERO)
    }
}

type BinResult = Result<TaggedValue, TaggedValueError>;

/// Applies an operation to two values of the same tag. Integer operations get the operands widened
/// to `u128` and must return a value that the caller truncates back to the tag.
macro_rules! same_tag {
    ($a:expr, $b:expr, |$x:ident, $y:ident| ff: $ff:expr, int: $int:expr, u1: $u1:expr) => {
        match ($a, $b) {
            (TaggedValue::FF($x), TaggedValue::FF($y)) => $ff,
            (TaggedValue::U1($x), TaggedValue::U1($y)) => $u1,
            (TaggedValue::U8($x), TaggedValue::U8($y)) => {
                let ($x, $y) = (u128::from($x), u128::from($y));
                $int.map(|v: u128| TaggedValue::U8(v as u8))
            }
            (TaggedValue::U16($x), TaggedValue::U16($y)) => {
                let ($x, $y) = (u128::from($x), u128::from($y));
                $int.map(|v: u128| TaggedValue::U16(v as u16))
            }
            (TaggedValue::U32($x), TaggedValue::U32($y)) => {
                let ($x, $y) = (u128::from($x), u128::from($y));
                $int.map(|v: u128| TaggedValue::U32(v as u32))
            }
            (TaggedValue::U64($x), TaggedValue::U64($y)) => {
                let ($x, $y) = (u128::from($x), u128::from($y));
                $int.map(|v: u128| TaggedValue::U64(v as u64))
            }
            (TaggedValue::U128($x), TaggedValue::U128($y)) => $int.map(TaggedValue::U128),
            _ => Err(TaggedValueError::TagMismatch),
        }
    };
}

// `tag`, `to_fr` and `from_tag_truncating` are inlined into memory accesses, which run on every
// instruction.
impl TaggedValue {
    #[inline(always)]
    pub fn tag(&self) -> Tag {
        match self {
            TaggedValue::FF(_) => Tag::FF,
            TaggedValue::U1(_) => Tag::U1,
            TaggedValue::U8(_) => Tag::U8,
            TaggedValue::U16(_) => Tag::U16,
            TaggedValue::U32(_) => Tag::U32,
            TaggedValue::U64(_) => Tag::U64,
            TaggedValue::U128(_) => Tag::U128,
        }
    }

    /// The value as a field element.
    #[inline(always)]
    pub fn to_fr(&self) -> Fr {
        match *self {
            TaggedValue::FF(v) => v,
            TaggedValue::U1(v) => Fr::from_bool(v),
            TaggedValue::U8(v) => Fr::from_u64(u64::from(v)),
            TaggedValue::U16(v) => Fr::from_u64(u64::from(v)),
            TaggedValue::U32(v) => Fr::from_u64(u64::from(v)),
            TaggedValue::U64(v) => Fr::from_u64(v),
            TaggedValue::U128(v) => Fr::from_u128(v),
        }
    }

    /// The low 128 bits of the value's integer.
    pub fn low_u128(&self) -> u128 {
        match *self {
            TaggedValue::FF(v) => v.low_u128(),
            TaggedValue::U1(v) => u128::from(v),
            TaggedValue::U8(v) => u128::from(v),
            TaggedValue::U16(v) => u128::from(v),
            TaggedValue::U32(v) => u128::from(v),
            TaggedValue::U64(v) => u128::from(v),
            TaggedValue::U128(v) => v,
        }
    }

    /// The low 32 bits of the value's integer.
    pub fn low_u32(&self) -> u32 {
        self.low_u128() as u32
    }

    /// The value as an integer of `tag`, keeping its low bits (`U1` keeps the lowest bit).
    #[inline(always)]
    pub fn from_tag_truncating(tag: Tag, value: Fr) -> TaggedValue {
        match tag {
            Tag::FF => TaggedValue::FF(value),
            Tag::U1 => TaggedValue::U1(value.low_bit()),
            Tag::U8 => TaggedValue::U8(value.low_u8()),
            Tag::U16 => TaggedValue::U16(value.low_u16()),
            Tag::U32 => TaggedValue::U32(value.low_u32()),
            Tag::U64 => TaggedValue::U64(value.low_u64()),
            Tag::U128 => TaggedValue::U128(value.low_u128()),
        }
    }

    /// The value as an integer of `tag`; `None` if it does not fit.
    pub fn from_tag(tag: Tag, value: Fr) -> Option<TaggedValue> {
        match tag.bits() {
            Some(bits) if value.num_bits() > bits => None,
            _ => Some(TaggedValue::from_tag_truncating(tag, value)),
        }
    }

    pub fn try_add(self, other: TaggedValue) -> BinResult {
        same_tag!(self, other, |a, b|
            ff: Ok(TaggedValue::FF(a + b)),
            int: Ok::<u128, TaggedValueError>(a.wrapping_add(b)),
            u1: Ok(TaggedValue::U1(a ^ b)))
    }

    pub fn try_sub(self, other: TaggedValue) -> BinResult {
        same_tag!(self, other, |a, b|
            ff: Ok(TaggedValue::FF(a - b)),
            int: Ok::<u128, TaggedValueError>(a.wrapping_sub(b)),
            u1: Ok(TaggedValue::U1(a ^ b)))
    }

    pub fn try_mul(self, other: TaggedValue) -> BinResult {
        same_tag!(self, other, |a, b|
            ff: Ok(TaggedValue::FF(a * b)),
            int: Ok::<u128, TaggedValueError>(a.wrapping_mul(b)),
            u1: Ok(TaggedValue::U1(a & b)))
    }

    /// Integer division, or field division for FF.
    pub fn try_div(self, other: TaggedValue) -> BinResult {
        same_tag!(self, other, |a, b|
            ff: b.inverse().map(|inv| TaggedValue::FF(a * inv)).ok_or(TaggedValueError::DivisionByZero),
            int: a.checked_div(b).ok_or(TaggedValueError::DivisionByZero),
            u1: if b { Ok(TaggedValue::U1(a)) } else { Err(TaggedValueError::DivisionByZero) })
    }

    pub fn try_and(self, other: TaggedValue) -> BinResult {
        same_tag!(self, other, |a, b|
            ff: { let _ = (a, b); Err(TaggedValueError::InvalidOperationTag) },
            int: Ok::<u128, TaggedValueError>(a & b),
            u1: Ok(TaggedValue::U1(a & b)))
    }

    pub fn try_or(self, other: TaggedValue) -> BinResult {
        same_tag!(self, other, |a, b|
            ff: { let _ = (a, b); Err(TaggedValueError::InvalidOperationTag) },
            int: Ok::<u128, TaggedValueError>(a | b),
            u1: Ok(TaggedValue::U1(a | b)))
    }

    pub fn try_xor(self, other: TaggedValue) -> BinResult {
        same_tag!(self, other, |a, b|
            ff: { let _ = (a, b); Err(TaggedValueError::InvalidOperationTag) },
            int: Ok::<u128, TaggedValueError>(a ^ b),
            u1: Ok(TaggedValue::U1(a ^ b)))
    }

    /// Shifts by `b` bits; shifting by the bit width or more gives 0.
    pub fn try_shl(self, other: TaggedValue) -> BinResult {
        let bits = self.tag().bits().unwrap_or(0);
        same_tag!(self, other, |a, b|
            ff: { let _ = (a, b); Err(TaggedValueError::InvalidOperationTag) },
            int: Ok::<u128, TaggedValueError>(if b >= u128::from(bits) { 0 } else { a << b }),
            u1: Ok(TaggedValue::U1(a && !b)))
    }

    /// Shifts by `b` bits; shifting by the bit width or more gives 0.
    pub fn try_shr(self, other: TaggedValue) -> BinResult {
        let bits = self.tag().bits().unwrap_or(0);
        same_tag!(self, other, |a, b|
            ff: { let _ = (a, b); Err(TaggedValueError::InvalidOperationTag) },
            int: Ok::<u128, TaggedValueError>(if b >= u128::from(bits) { 0 } else { a >> b }),
            u1: Ok(TaggedValue::U1(a && !b)))
    }

    pub fn try_not(self) -> BinResult {
        Ok(match self {
            TaggedValue::FF(_) => return Err(TaggedValueError::InvalidOperationTag),
            TaggedValue::U1(v) => TaggedValue::U1(!v),
            TaggedValue::U8(v) => TaggedValue::U8(!v),
            TaggedValue::U16(v) => TaggedValue::U16(!v),
            TaggedValue::U32(v) => TaggedValue::U32(!v),
            TaggedValue::U64(v) => TaggedValue::U64(!v),
            TaggedValue::U128(v) => TaggedValue::U128(!v),
        })
    }

    /// Numeric `self < other`; `None` if the tags differ.
    pub fn lt(&self, other: &TaggedValue) -> Option<bool> {
        self.compare(other).map(|o| o == core::cmp::Ordering::Less)
    }

    /// Numeric `self <= other`; `None` if the tags differ.
    pub fn lte(&self, other: &TaggedValue) -> Option<bool> {
        self.compare(other).map(|o| o != core::cmp::Ordering::Greater)
    }

    fn compare(&self, other: &TaggedValue) -> Option<core::cmp::Ordering> {
        Some(match (self, other) {
            (TaggedValue::FF(a), TaggedValue::FF(b)) => a.key().cmp(&b.key()),
            (TaggedValue::U1(a), TaggedValue::U1(b)) => a.cmp(b),
            (TaggedValue::U8(a), TaggedValue::U8(b)) => a.cmp(b),
            (TaggedValue::U16(a), TaggedValue::U16(b)) => a.cmp(b),
            (TaggedValue::U32(a), TaggedValue::U32(b)) => a.cmp(b),
            (TaggedValue::U64(a), TaggedValue::U64(b)) => a.cmp(b),
            (TaggedValue::U128(a), TaggedValue::U128(b)) => a.cmp(b),
            _ => return None,
        })
    }
}

impl fmt::Display for TaggedValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}({})", tag_name(self.tag()), self.to_fr())
    }
}

fn tag_name(tag: Tag) -> &'static str {
    match tag {
        Tag::FF => "FF",
        Tag::U1 => "U1",
        Tag::U8 => "U8",
        Tag::U16 => "U16",
        Tag::U32 => "U32",
        Tag::U64 => "U64",
        Tag::U128 => "U128",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TaggedValue::*;

    #[test]
    fn tags_match_constants() {
        for (i, tag) in Tag::ALL.iter().enumerate() {
            assert_eq!(tag.to_u8(), i as u8);
            assert_eq!(Tag::from_u8(i as u8), Some(*tag));
        }
        assert_eq!(Tag::from_u8(7), None);
    }

    #[test]
    fn integer_arithmetic_wraps() {
        assert_eq!(U8(250).try_add(U8(10)), Ok(U8(4)));
        assert_eq!(U8(5).try_sub(U8(10)), Ok(U8(251)));
        assert_eq!(U16(300).try_mul(U16(300)), Ok(U16((90000u32 % 65536) as u16)));
        assert_eq!(U128(u128::MAX).try_add(U128(2)), Ok(U128(1)));
        assert_eq!(U128(u128::MAX).try_mul(U128(u128::MAX)), Ok(U128(1)));
        assert_eq!(U64(7).try_div(U64(2)), Ok(U64(3)));
    }

    #[test]
    fn u1_arithmetic() {
        assert_eq!(U1(true).try_add(U1(true)), Ok(U1(false)));
        assert_eq!(U1(false).try_sub(U1(true)), Ok(U1(true)));
        assert_eq!(U1(true).try_mul(U1(false)), Ok(U1(false)));
        assert_eq!(U1(true).try_div(U1(true)), Ok(U1(true)));
        assert_eq!(U1(true).try_div(U1(false)), Err(TaggedValueError::DivisionByZero));
        assert_eq!(U1(true).try_shl(U1(false)), Ok(U1(true)));
        assert_eq!(U1(true).try_shr(U1(true)), Ok(U1(false)));
        assert_eq!(U1(true).try_not(), Ok(U1(false)));
    }

    #[test]
    fn field_arithmetic() {
        let a = Fr::from_u64(10);
        let b = Fr::from_u64(4);
        assert_eq!(FF(a).try_sub(FF(b)), Ok(FF(Fr::from_u64(6))));
        assert_eq!(FF(b).try_sub(FF(a)), Ok(FF(-Fr::from_u64(6))));
        let q = FF(a).try_div(FF(b)).unwrap_or_default();
        assert_eq!(FF(b).try_mul(q), Ok(FF(a)));
        assert_eq!(FF(a).try_div(FF(Fr::ZERO)), Err(TaggedValueError::DivisionByZero));
    }

    #[test]
    fn errors() {
        assert_eq!(U8(1).try_add(U16(1)), Err(TaggedValueError::TagMismatch));
        assert_eq!(U8(1).try_div(U8(0)), Err(TaggedValueError::DivisionByZero));
        assert_eq!(FF(Fr::ONE).try_and(FF(Fr::ONE)), Err(TaggedValueError::InvalidOperationTag));
        assert_eq!(FF(Fr::ONE).try_not(), Err(TaggedValueError::InvalidOperationTag));
        assert_eq!(FF(Fr::ONE).try_shl(FF(Fr::ONE)), Err(TaggedValueError::InvalidOperationTag));
        assert_eq!(FF(Fr::ONE).try_shl(U8(1)), Err(TaggedValueError::TagMismatch));
    }

    #[test]
    fn shifts_saturate_to_zero() {
        assert_eq!(U8(0b1011).try_shl(U8(2)), Ok(U8(0b101100)));
        assert_eq!(U8(0xff).try_shl(U8(8)), Ok(U8(0)));
        assert_eq!(U8(0xff).try_shr(U8(200)), Ok(U8(0)));
        assert_eq!(U128(1).try_shl(U128(127)), Ok(U128(1 << 127)));
        assert_eq!(U128(1).try_shl(U128(128)), Ok(U128(0)));
        assert_eq!(U32(0x8000_0000).try_shr(U32(31)), Ok(U32(1)));
    }

    #[test]
    fn comparisons() {
        assert_eq!(U8(1).lt(&U8(2)), Some(true));
        assert_eq!(U8(2).lte(&U8(2)), Some(true));
        assert_eq!(U8(1).lt(&U16(2)), None);
        assert_eq!(FF(-Fr::ONE).lt(&FF(Fr::ONE)), Some(false));
        assert_eq!(FF(Fr::ONE).lte(&FF(-Fr::ONE)), Some(true));
    }

    #[test]
    fn truncation_and_bounds() {
        let v = Fr::from_u64(0x1_2345);
        assert_eq!(TaggedValue::from_tag_truncating(Tag::U8, v), U8(0x45));
        assert_eq!(TaggedValue::from_tag_truncating(Tag::U1, v), U1(true));
        assert_eq!(
            TaggedValue::from_tag_truncating(Tag::U128, -Fr::ONE),
            U128((-Fr::ONE).low_u128())
        );
        assert_eq!(TaggedValue::from_tag(Tag::U16, v), None);
        assert_eq!(TaggedValue::from_tag(Tag::U32, v), Some(U32(0x1_2345)));
        assert_eq!(TaggedValue::from_tag(Tag::U1, Fr::from_u64(2)), None);
        assert_eq!(TaggedValue::from_tag(Tag::FF, -Fr::ONE), Some(FF(-Fr::ONE)));
    }

    /// Ported from `BoundaryCases` in `vm2/common/tagged_value.test.cpp`.
    #[test]
    fn boundary_cases() {
        assert_eq!(U1(true).try_add(U1(true)), Ok(U1(false)));
        assert_eq!(U8(255).try_add(U8(1)), Ok(U8(0)));
        assert_eq!(U16(65535).try_add(U16(1)), Ok(U16(0)));
        assert_eq!(U32(u32::MAX).try_add(U32(1)), Ok(U32(0)));
        assert_eq!(U64(u64::MAX).try_add(U64(1)), Ok(U64(0)));
        assert_eq!(U128(u128::MAX).try_add(U128(1)), Ok(U128(0)));
        assert_eq!(U1(false).try_sub(U1(true)), Ok(U1(true)));
        assert_eq!(U8(0).try_sub(U8(1)), Ok(U8(255)));
        assert_eq!(U16(0).try_sub(U16(1)), Ok(U16(65535)));
        assert_eq!(U32(0).try_sub(U32(1)), Ok(U32(u32::MAX)));
        assert_eq!(U64(0).try_sub(U64(1)), Ok(U64(u64::MAX)));
        assert_eq!(U128(0).try_sub(U128(1)), Ok(U128(u128::MAX)));
        assert_eq!(U8(128).try_mul(U8(128)), Ok(U8(0)));
        assert_eq!(U16(256).try_mul(U16(256)), Ok(U16(0)));
        assert_eq!(U16(65535).try_mul(U16(65535)), Ok(U16(1)));
        assert_eq!(U16(46341).try_mul(U16(46341)), Ok(U16(4633)));
        assert_eq!(U16(65535).try_mul(U16(32769)), Ok(U16(32767)));
        assert_eq!(U8(1).try_shl(U8(8)), Ok(U8(0)));
        assert_eq!(FF(-Fr::ONE).try_add(FF(Fr::ONE)), Ok(FF(Fr::ZERO)));
    }
}

//! Arithmetic, comparison and bitwise operations of the AVM, with their tag rules.

use avm_sim_crypto::advice::Advisor;

use crate::tagged_value::{Tag, TaggedValue, TaggedValueError};

type AluResult = Result<TaggedValue, TaggedValueError>;

pub fn add(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.try_add(b)
}

pub fn sub(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.try_sub(b)
}

pub fn mul(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.try_mul(b)
}

/// Integer division; field elements are rejected.
pub fn div(a: TaggedValue, b: TaggedValue) -> AluResult {
    if a.tag() == Tag::FF {
        return Err(TaggedValueError::TagMismatch);
    }
    a.try_div(b)
}

/// Field division; integers are rejected. The divisor's inverse comes through `advisor`.
pub fn fdiv(a: TaggedValue, b: TaggedValue, advisor: &dyn Advisor) -> AluResult {
    match (a, b) {
        (TaggedValue::FF(a), TaggedValue::FF(b)) => b
            .inverse_advised(advisor)
            .map(|inverse| TaggedValue::FF(a * inverse))
            .ok_or(TaggedValueError::DivisionByZero),
        _ => Err(TaggedValueError::TagMismatch),
    }
}

pub fn eq(a: TaggedValue, b: TaggedValue) -> AluResult {
    if a.tag() != b.tag() {
        return Err(TaggedValueError::TagMismatch);
    }
    Ok(TaggedValue::U1(a == b))
}

pub fn lt(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.lt(&b).map(TaggedValue::U1).ok_or(TaggedValueError::TagMismatch)
}

pub fn lte(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.lte(&b).map(TaggedValue::U1).ok_or(TaggedValueError::TagMismatch)
}

pub fn not(a: TaggedValue) -> AluResult {
    a.try_not()
}

pub fn shl(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.try_shl(b)
}

pub fn shr(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.try_shr(b)
}

pub fn and(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.try_and(b)
}

pub fn or(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.try_or(b)
}

pub fn xor(a: TaggedValue, b: TaggedValue) -> AluResult {
    a.try_xor(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use TaggedValue::*;
    use avm_sim_crypto::Fr;
    use avm_sim_crypto::advice::InPlace;

    #[test]
    fn div_rejects_field_elements_and_fdiv_integers() {
        assert_eq!(div(FF(Fr::ONE), FF(Fr::ONE)), Err(TaggedValueError::TagMismatch));
        assert_eq!(fdiv(U8(1), U8(1), &InPlace), Err(TaggedValueError::TagMismatch));
        assert_eq!(fdiv(FF(Fr::ONE), U8(1), &InPlace), Err(TaggedValueError::TagMismatch));
        assert_eq!(
            fdiv(FF(Fr::from_u64(6)), FF(Fr::from_u64(3)), &InPlace),
            Ok(FF(Fr::from_u64(2)))
        );
        assert_eq!(
            fdiv(FF(Fr::ONE), FF(Fr::ZERO), &InPlace),
            Err(TaggedValueError::DivisionByZero)
        );
    }

    #[test]
    fn comparisons_require_equal_tags_and_return_u1() {
        assert_eq!(eq(U8(1), U8(1)), Ok(U1(true)));
        assert_eq!(eq(FF(Fr::ONE), FF(Fr::ZERO)), Ok(U1(false)));
        assert_eq!(eq(U8(1), U16(1)), Err(TaggedValueError::TagMismatch));
        assert_eq!(lt(U8(1), U16(2)), Err(TaggedValueError::TagMismatch));
        assert_eq!(lte(U64(2), U64(2)), Ok(U1(true)));
    }
}

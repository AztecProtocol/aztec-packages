use aztec::protocol::constants::MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS;

/// The number of fields of a packed public bytecode: the field holding its length in bytes, then one field per 31
/// bytes.
pub(crate) unconstrained fn payload_length(
    packed_public_bytecode: [Field; MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS],
) -> u32 {
    let bytecode_length = packed_public_bytecode[0];
    bytecode_length.assert_max_bit_size::<32>();
    let bytecode_length = bytecode_length as u32;
    let payload_length = 1 + bytecode_length / 31 + (bytecode_length % 31 != 0) as u32;
    assert(payload_length <= MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS, "Public bytecode is too long");
    payload_length
}

mod tests {
    use super::payload_length;
    use aztec::protocol::constants::MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS;

    unconstrained fn payload_length_of(bytecode_length: Field) -> u32 {
        let mut packed_public_bytecode = [0; MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS];
        packed_public_bytecode[0] = bytecode_length;
        payload_length(packed_public_bytecode)
    }

    #[test]
    unconstrained fn payload_length_counts_the_length_field_and_31_bytes_per_field() {
        assert_eq(payload_length_of(0), 1);
        assert_eq(payload_length_of(1), 2);
        assert_eq(payload_length_of(30), 2);
        assert_eq(payload_length_of(31), 2);
        assert_eq(payload_length_of(32), 3);
        assert_eq(payload_length_of(62), 3);
        assert_eq(payload_length_of(300), 11);
        assert_eq(
            payload_length_of(
                ((MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS - 1) * 31) as Field,
            ),
            MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS,
        );
    }

    #[test(should_fail_with = "Public bytecode is too long")]
    unconstrained fn payload_length_rejects_a_bytecode_longer_than_the_capsule() {
        let _ = payload_length_of(
            ((MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS - 1) * 31 + 1) as Field,
        );
    }

    #[test(should_fail_with = "call to assert_max_bit_size")]
    unconstrained fn payload_length_rejects_a_length_over_32_bits() {
        let _ = payload_length_of(0x100000000);
    }
}

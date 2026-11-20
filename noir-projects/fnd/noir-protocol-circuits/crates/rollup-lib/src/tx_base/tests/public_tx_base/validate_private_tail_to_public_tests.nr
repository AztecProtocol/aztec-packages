use super::TestBuilder;
use protocol_test_utils::fixture_builder::FixtureBuilder;
use types::constants::MAX_PROCESSABLE_L2_GAS;

#[test(should_fail_with = "Membership check failed: anchor block header hash not found in archive tree")]
unconstrained fn anchor_block_header_not_in_archive() {
    let mut builder = TestBuilder::new();

    builder.private_tail.constants.anchor_block_header.state.partial.note_hash_tree.root = 999;

    builder.execute_and_fail();
}

#[test(should_fail_with = "Mismatched chain_id between kernel and rollup")]
unconstrained fn mismatch_chain_id() {
    let mut builder = TestBuilder::new();

    builder.private_tail.constants.tx_context.chain_id += 1;

    builder.execute_and_fail();
}

#[test(should_fail_with = "Mismatched version between kernel and rollup")]
unconstrained fn mismatch_version() {
    let mut builder = TestBuilder::new();

    builder.private_tail.constants.tx_context.version += 1;

    builder.execute_and_fail();
}

#[test(should_fail_with = "da gas is higher than the maximum specified by the tx")]
unconstrained fn not_enough_fee_per_da_gas() {
    let mut builder = TestBuilder::new();

    builder.private_tail.constants.tx_context.gas_settings.max_fees_per_gas.fee_per_da_gas = 3;
    builder.avm.global_variables.gas_fees.fee_per_da_gas = 4;

    builder.execute_and_fail();
}

#[test(should_fail_with = "l2 gas is higher than the maximum specified by the tx")]
unconstrained fn not_enough_fee_per_l2_gas() {
    let mut builder = TestBuilder::new();

    builder.private_tail.constants.tx_context.gas_settings.max_fees_per_gas.fee_per_l2_gas = 3;
    builder.avm.global_variables.gas_fees.fee_per_l2_gas = 4;

    builder.execute_and_fail();
}

#[test(should_fail_with = "l2 gas limit exceeds max processable l2 gas")]
unconstrained fn gas_settings_l2_gas_limit_exceeds_max_processable_l2_gas() {
    let mut builder = TestBuilder::new();

    builder.private_tail.constants.tx_context.gas_settings.gas_limits.l2_gas =
        MAX_PROCESSABLE_L2_GAS + 1;

    builder.execute_and_fail();
}

#[test(should_fail_with = "Found non-zero field after breakpoint")]
unconstrained fn non_zero_private_log_fields_beyond_length() {
    let mut builder = TestBuilder::new();

    // Add a private log that only emits 3 of its fields.
    let mut fixture_builder = FixtureBuilder::new();
    fixture_builder.append_private_logs_with_lengths([3]);
    builder.update_private_tail_accumulated_data(fixture_builder);

    // Put a non-zero value in a field that is not emitted.
    builder.private_tail.revertible_accumulated_data.private_logs[0].fields[5] = 99;

    builder.execute_and_fail();
}

#[test(should_fail_with = "Found non-zero field after breakpoint")]
unconstrained fn non_zero_private_log_fields_beyond_length_for_reverted_log() {
    let mut builder = TestBuilder::new();

    // Mark the tx as reverted.
    builder.avm.reverted = true;

    let mut fixture_builder = FixtureBuilder::new();
    fixture_builder.end_setup();
    // Add a revertible private log that only emits 3 of its fields.
    fixture_builder.append_private_logs_with_lengths([3]);
    builder.update_private_tail_accumulated_data(fixture_builder);

    // The log is dropped from the blob because the tx reverted, but the tx hash still commits to it.
    builder.private_tail.revertible_accumulated_data.private_logs[0].fields[5] = 99;

    builder.execute_and_fail();
}

#[test(should_fail_with = "tx expiration_timestamp is smaller than block timestamp")]
unconstrained fn expiration_timestamp_lower_than_block_timestamp() {
    let mut builder = TestBuilder::new();

    builder.private_tail.expiration_timestamp = builder.avm.global_variables.timestamp - 1;

    builder.execute_and_fail();
}

#[test]
unconstrained fn expiration_timestamp_equal_to_block_timestamp() {
    let mut builder = TestBuilder::new();

    builder.private_tail.expiration_timestamp = builder.avm.global_variables.timestamp;

    let pi = builder.execute();
    builder.assert_expected_public_inputs(pi);
}

#[test]
unconstrained fn expiration_timestamp_higher_than_block_timestamp() {
    let mut builder = TestBuilder::new();

    builder.private_tail.expiration_timestamp = builder.avm.global_variables.timestamp + 1;

    let pi = builder.execute();
    builder.assert_expected_public_inputs(pi);
}

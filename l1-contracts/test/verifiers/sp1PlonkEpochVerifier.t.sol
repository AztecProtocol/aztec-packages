// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {IVerifier} from "@aztec/core/interfaces/IVerifier.sol";
import {ISP1Verifier} from "@aztec/vendor/sp1/ISP1Verifier.sol";
import {SP1Verifier as SP1VerifierV6_1} from "@aztec/vendor/sp1/v6.1.0/SP1VerifierPlonk.sol";
import {SP1Verifier as SP1VerifierV6_0} from "@test/vendor/sp1/v6.0.0/SP1VerifierPlonk.sol";
import {EpochVerifierTestBase} from "./EpochVerifierTestBase.sol";
import {Sp1PlonkEpochVerifierHarness} from "./Sp1PlonkEpochVerifierHarness.sol";

/**
 * Tests the SP1 adapter's code path against a real SP1 PLONK verifier, with the only published sample proof: one of
 * SP1's project template, for the v6.0.0 verifier (test/vendor/sp1). The v6.1.0 verifier, the one of this repository's
 * SP1 version, has the same interface and proof layout; nothing here shows that it accepts a proof.
 */
contract Sp1PlonkEpochVerifierTest is EpochVerifierTestBase {
  bytes32 internal constant VERIFIER_HASH_V6_0 = 0xbb1a6f2930e94bfe8b35e794faf43133214534a17d2ad8e51358cad437b3c317;
  bytes32 internal constant VERIFIER_HASH_V6_1 = 0x5a093a2fcb46394f5cadfe55c44d4d572fad9cec7aeb38026b0278322ef07fac;

  /// @dev The selector, the exit code, the recursion key root and the nonce, before the PLONK proof.
  uint256 internal constant PROOF_HEADER_BYTES = 100;

  /// @dev The largest gas of an L1 transaction (EIP-7825).
  uint256 internal constant TRANSACTION_GAS = 1 << 24;

  SP1VerifierV6_0 internal sp1V6_0;
  SP1VerifierV6_1 internal sp1V6_1;
  Sp1PlonkEpochVerifierHarness internal adapter;

  bytes32 internal sampleVKey;
  bytes internal samplePublicValues;
  bytes internal sampleProof;

  function setUp() public {
    string memory json = vm.readFile(string.concat(vm.projectRoot(), "/test/vendor/sp1/plonk-fixture.json"));
    sampleVKey = vm.parseJsonBytes32(json, ".vkey");
    samplePublicValues = vm.parseJsonBytes(json, ".publicValues");
    sampleProof = vm.parseJsonBytes(json, ".proof");

    sp1V6_0 = new SP1VerifierV6_0();
    sp1V6_1 = new SP1VerifierV6_1();
    adapter = new Sp1PlonkEpochVerifierHarness(ISP1Verifier(address(sp1V6_0)), sampleVKey);
  }

  function test_theSampleIsForTheV6_0Verifier() public view {
    assertEq(sp1V6_0.VERIFIER_HASH(), VERIFIER_HASH_V6_0, "v6.0.0 verifier hash");
    assertEq(sp1V6_1.VERIFIER_HASH(), VERIFIER_HASH_V6_1, "v6.1.0 verifier hash");
    assertEq(bytes4(sampleProof), bytes4(VERIFIER_HASH_V6_0), "the sample's selector");
    sp1V6_0.verifyProof(sampleVKey, samplePublicValues, sampleProof);
  }

  function test_adapterAcceptsTheSample() public view {
    assertTrue(adapter.verifyPublicValues(samplePublicValues, sampleProof));
  }

  /**
   * @dev The selector, the exit code, the recursion key root, the nonce, and bytes of the PLONK proof. A changed byte
   * of
   *      a point makes it leave the curve, and the PLONK verifier's call to the BN254 precompile then consumes all the
   *      gas forwarded to it: the call is made with an L1 transaction's gas, and still gives false.
   */
  function test_adapterRejectsTheSampleWithAByteOfTheProofChanged() public {
    uint256[7] memory positions = [
      uint256(0), 35, 67, 99, PROOF_HEADER_BYTES, (PROOF_HEADER_BYTES + sampleProof.length) / 2, sampleProof.length - 1
    ];
    for (uint256 i = 0; i < positions.length; i++) {
      assertFalse(
        adapter.verifyPublicValues{gas: TRANSACTION_GAS}(samplePublicValues, _flipByte(sampleProof, positions[i])),
        string.concat("proof byte ", vm.toString(positions[i]))
      );
      emit log_named_uint(
        string.concat("proof byte ", vm.toString(positions[i]), " changed: execution gas"),
        vm.lastCallGas().gasTotalUsed
      );
    }
  }

  function test_adapterRejectsTheSampleWithAByteOfThePublicValuesChanged() public view {
    for (uint256 i = 0; i < samplePublicValues.length; i++) {
      assertFalse(
        adapter.verifyPublicValues(_flipByte(samplePublicValues, i), sampleProof),
        string.concat("public values byte ", vm.toString(i))
      );
    }
  }

  function test_adapterRejectsTheSampleUnderAnotherProgramKey() public {
    Sp1PlonkEpochVerifierHarness other =
      new Sp1PlonkEpochVerifierHarness(ISP1Verifier(address(sp1V6_0)), sampleVKey ^ bytes32(uint256(1)));
    assertFalse(other.verifyPublicValues(samplePublicValues, sampleProof));
  }

  function test_v6_1VerifierRejectsTheSampleAtItsSelectorCheck() public {
    vm.expectRevert(
      abi.encodeWithSelector(
        SP1VerifierV6_1.WrongVerifierSelector.selector, bytes4(VERIFIER_HASH_V6_0), bytes4(VERIFIER_HASH_V6_1)
      )
    );
    sp1V6_1.verifyProof(sampleVKey, samplePublicValues, sampleProof);

    Sp1PlonkEpochVerifierHarness adapterV6_1 =
      new Sp1PlonkEpochVerifierHarness(ISP1Verifier(address(sp1V6_1)), sampleVKey);
    assertFalse(adapterV6_1.verifyPublicValues(samplePublicValues, sampleProof));
  }

  function test_verifyRejectsAnotherNumberOfPublicInputs() public view {
    assertFalse(adapter.verify(sampleProof, new bytes32[](0)), "no public input");
    assertFalse(adapter.verify(sampleProof, new bytes32[](2)), "two public inputs");
  }

  function test_verifyGivesFalseForARejectedProof() public view {
    // The sample's public values are not a digest, so no digest makes the sample's proof valid.
    assertFalse(adapter.verify(sampleProof, _publicInputs(bytes32(samplePublicValues))));
    assertFalse(adapter.verify(sampleProof, _publicInputs(keccak256(samplePublicValues))));
  }

  function test_proofsOfAnotherLengthGiveFalse() public view {
    uint256[6] memory lengths = [uint256(0), 3, 4, PROOF_HEADER_BYTES - 1, PROOF_HEADER_BYTES, sampleProof.length - 1];
    for (uint256 i = 0; i < lengths.length; i++) {
      bytes memory proof = _slice(sampleProof, lengths[i]);
      assertFalse(
        adapter.verifyPublicValues(samplePublicValues, proof), string.concat("length ", vm.toString(lengths[i]))
      );
      assertFalse(
        adapter.verify(proof, _publicInputs(bytes32(0))), string.concat("verify, length ", vm.toString(lengths[i]))
      );
    }
    bytes memory longer = bytes.concat(sampleProof, bytes1(0));
    assertFalse(adapter.verifyPublicValues(samplePublicValues, longer), "one byte longer");
  }

  /// @dev Execution gas of each call as the callee's frame uses it, and the calldata of `verify` with a digest.
  function test_gas() public {
    adapter.verifyPublicValues(samplePublicValues, sampleProof);
    emit log_named_uint("verifyPublicValues on the sample, accepted: execution gas", vm.lastCallGas().gasTotalUsed);

    sp1V6_0.verifyProof(sampleVKey, samplePublicValues, sampleProof);
    emit log_named_uint("SP1 v6.0.0 verifyProof on the sample, directly: execution gas", vm.lastCallGas().gasTotalUsed);

    bytes32[] memory digest = _publicInputs(keccak256("a digest"));
    adapter.verify(sampleProof, digest);
    emit log_named_uint(
      "verify on the sample proof with a digest, rejected: execution gas", vm.lastCallGas().gasTotalUsed
    );

    bytes memory callData = abi.encodeCall(IVerifier.verify, (sampleProof, digest));
    (uint256 standard, uint256 floor) = _calldataGas(sampleProof);
    emit log_named_uint("proof bytes", sampleProof.length);
    emit log_named_uint("proof calldata gas (EIP-2028)", standard);
    emit log_named_uint("proof calldata gas floor (EIP-7623)", floor);
    (standard, floor) = _calldataGas(callData);
    emit log_named_uint("verify calldata bytes", callData.length);
    emit log_named_uint("verify calldata gas (EIP-2028)", standard);
    emit log_named_uint("verify calldata gas floor (EIP-7623)", floor);
  }
}

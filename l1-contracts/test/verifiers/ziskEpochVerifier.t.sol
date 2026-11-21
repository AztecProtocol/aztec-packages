// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {IPilfflonkVerifier} from "@aztec/core/interfaces/IPilfflonkVerifier.sol";
import {IVerifier} from "@aztec/core/interfaces/IVerifier.sol";
import {PilfflonkVerifier} from "@aztec/vendor/zisk/blake3/PilfflonkVerifier.sol";
import {EpochVerifierTestBase} from "./EpochVerifierTestBase.sol";
import {ZiskEpochVerifierHarness} from "./ZiskEpochVerifierHarness.sol";

/**
 * Tests the ZisK adapter against ZisK's pilfflonk verifier, with ZisK's sample proof for that verifier
 * (test/vendor/zisk): a proof of another program than the epoch program. That program's public output happens to be
 * the public values of a 32-byte digest, so `verify` itself accepts the sample.
 */
contract ZiskEpochVerifierTest is EpochVerifierTestBase {
  /// @dev ZisK's wrapper contract, `ZiskVerifier.hashPublicValues`, gives this public input for the sample.
  uint256 internal constant SAMPLE_PUBLIC_INPUT = 0x0ba0cd9e222d1a07a72df1c74b87af2fbe1245d78cc56df323b35efd16e83462;

  PilfflonkVerifier internal pilfflonk;
  ZiskEpochVerifierHarness internal adapter;

  bytes32 internal sampleProgramVK;
  bytes32 internal sampleRootC;
  bytes internal samplePublicValues;
  bytes internal sampleProof;

  function setUp() public {
    string memory json = vm.readFile(string.concat(vm.projectRoot(), "/test/vendor/zisk/blake3_pilfflonk.json"));
    sampleProgramVK = vm.parseJsonBytes32(json, ".programVK");
    sampleRootC = vm.parseJsonBytes32(json, ".rootCVadcopFinal");
    samplePublicValues = vm.parseJsonBytes(json, ".publicValues");
    sampleProof = vm.parseJsonBytes(json, ".proofBytes");

    pilfflonk = new PilfflonkVerifier();
    adapter = new ZiskEpochVerifierHarness(IPilfflonkVerifier(address(pilfflonk)), sampleProgramVK, sampleRootC);
  }

  function test_theSampleHasTheVerifiersShape() public view {
    assertEq(sampleProof.length, adapter.PROOF_WORDS() * 32, "proof size");
    assertEq(samplePublicValues.length, adapter.PUBLIC_VALUES_BYTES(), "public values size");
    assertEq(IPilfflonkVerifier.verifyProof.selector, PilfflonkVerifier.verifyProof.selector, "selector");
  }

  function test_publicInputOfTheSampleIsZiskVerifiers() public view {
    assertEq(adapter.publicInput(samplePublicValues), SAMPLE_PUBLIC_INPUT);
  }

  function test_pilfflonkVerifierAcceptsTheSampleDirectly() public view {
    bytes32[211] memory words = abi.decode(sampleProof, (bytes32[211]));
    assertTrue(pilfflonk.verifyProof(words, [SAMPLE_PUBLIC_INPUT]), "accepted");
    assertFalse(pilfflonk.verifyProof(words, [SAMPLE_PUBLIC_INPUT + 1]), "another public input");
  }

  function test_adapterAcceptsTheSample() public view {
    assertTrue(adapter.verifyPublicValues(samplePublicValues, sampleProof));
  }

  function test_adapterRejectsTheSampleWithAByteOfTheProofChanged() public view {
    uint256[5] memory positions = [uint256(0), 31, 32 * 100 + 17, sampleProof.length - 32, sampleProof.length - 1];
    for (uint256 i = 0; i < positions.length; i++) {
      assertFalse(
        adapter.verifyPublicValues(samplePublicValues, _flipByte(sampleProof, positions[i])),
        string.concat("proof byte ", vm.toString(positions[i]))
      );
    }
  }

  function test_adapterRejectsTheSampleWithAByteOfThePublicValuesChanged() public view {
    // The first output's value, the zero high half of its 8 bytes, a later output and the last byte.
    uint256[5] memory positions = [uint256(0), 3, 4, 8, samplePublicValues.length - 1];
    for (uint256 i = 0; i < positions.length; i++) {
      assertFalse(
        adapter.verifyPublicValues(_flipByte(samplePublicValues, positions[i]), sampleProof),
        string.concat("public values byte ", vm.toString(positions[i]))
      );
    }
  }

  function test_adapterRejectsTheSampleUnderAnotherProgramKey() public {
    ZiskEpochVerifierHarness other = new ZiskEpochVerifierHarness(
      IPilfflonkVerifier(address(pilfflonk)), sampleProgramVK ^ bytes32(uint256(1)), sampleRootC
    );
    assertFalse(other.verifyPublicValues(samplePublicValues, sampleProof));
  }

  function test_adapterRejectsTheSampleUnderAnotherAggregationKey() public {
    ZiskEpochVerifierHarness other = new ZiskEpochVerifierHarness(
      IPilfflonkVerifier(address(pilfflonk)), sampleProgramVK, sampleRootC ^ bytes32(uint256(1))
    );
    assertFalse(other.verifyPublicValues(samplePublicValues, sampleProof));
  }

  function test_verifyRejectsAnotherNumberOfPublicInputs() public view {
    assertFalse(adapter.verify(sampleProof, new bytes32[](0)), "no public input");
    assertFalse(adapter.verify(sampleProof, new bytes32[](2)), "two public inputs");
  }

  /**
   * @dev The sample's program commits one 32-bit output and leaves the other 63 at zero, which are the public values of
   *      a program that commits the digest whose first 4 bytes are that output's and the rest zero.
   */
  function test_verifyAcceptsTheSampleWithTheDigestOfItsPublicValues() public view {
    bytes32 digest = bytes32(samplePublicValues);
    assertEq(adapter.encodePublicValues(digest), samplePublicValues, "public values of the digest");
    assertTrue(adapter.verify(sampleProof, _publicInputs(digest)));
  }

  function test_verifyGivesFalseForARejectedProof() public view {
    bytes32 digest = bytes32(samplePublicValues);
    assertFalse(adapter.verify(sampleProof, _publicInputs(digest ^ bytes32(uint256(1) << 255))), "first bit");
    assertFalse(adapter.verify(sampleProof, _publicInputs(digest ^ bytes32(uint256(1)))), "last bit");
    assertFalse(adapter.verify(sampleProof, _publicInputs(keccak256(samplePublicValues))), "another digest");
  }

  function test_proofsOfAnotherLengthGiveFalse() public view {
    uint256[4] memory lengths = [uint256(0), 32, sampleProof.length - 32, sampleProof.length - 1];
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
    assertFalse(adapter.verifyPublicValues(samplePublicValues, bytes.concat(sampleProof, bytes32(0))), "a word longer");
  }

  function test_aVerifierWithoutCodeGivesFalse() public {
    ZiskEpochVerifierHarness other =
      new ZiskEpochVerifierHarness(IPilfflonkVerifier(address(0xdead)), sampleProgramVK, sampleRootC);
    assertFalse(other.verifyPublicValues(samplePublicValues, sampleProof));
  }

  /**
   * @dev The 32 bytes of a digest go to the first 8 outputs, 4 bytes each, which are written as 8 little-endian
   *      bytes: each output's 4 bytes at offset 8i in the digest's order, then zeros.
   */
  function test_publicValuesOfADigest(bytes32 _digest) public view {
    bytes memory expected = new bytes(512);
    for (uint256 i = 0; i < 32; i++) {
      expected[(i / 4) * 8 + (i % 4)] = _digest[i];
    }
    assertEq(adapter.encodePublicValues(_digest), expected);
  }

  /// @dev Execution gas of each call as the callee's frame uses it, and the calldata of `verify` with a digest.
  function test_gas() public {
    adapter.verifyPublicValues(samplePublicValues, sampleProof);
    emit log_named_uint("verifyPublicValues on the sample, accepted: execution gas", vm.lastCallGas().gasTotalUsed);

    bytes32[211] memory words = abi.decode(sampleProof, (bytes32[211]));
    pilfflonk.verifyProof(words, [SAMPLE_PUBLIC_INPUT]);
    emit log_named_uint(
      "PilfflonkVerifier verifyProof on the sample, directly: execution gas", vm.lastCallGas().gasTotalUsed
    );

    bytes32[] memory digest = _publicInputs(bytes32(samplePublicValues));
    assertTrue(adapter.verify(sampleProof, digest));
    emit log_named_uint(
      "verify on the sample with the digest of its public values, accepted: execution gas",
      vm.lastCallGas().gasTotalUsed
    );

    adapter.encodePublicValues(digest[0]);
    emit log_named_uint("encodePublicValues of a digest: execution gas", vm.lastCallGas().gasTotalUsed);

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

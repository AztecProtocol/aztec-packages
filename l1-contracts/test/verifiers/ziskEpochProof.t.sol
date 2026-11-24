// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {IPilfflonkVerifier} from "@aztec/core/interfaces/IPilfflonkVerifier.sol";
import {ZiskEpochVerifier} from "@aztec/core/verifiers/ZiskEpochVerifier.sol";
import {PilfflonkVerifier} from "@aztec/vendor/zisk/blake3/PilfflonkVerifier.sol";
import {EpochVerifierTestBase} from "./EpochVerifierTestBase.sol";
import {ZiskEpochVerifierHarness} from "./ZiskEpochVerifierHarness.sol";

/**
 * Tests the ZisK adapter against ZisK's pilfflonk verifier with a real proof of the epoch program
 * (test/fixtures/zisk_epoch_pilfflonk.json), whose public output is the digest the guest committed.
 */
contract ZiskEpochProofTest is EpochVerifierTestBase {
  PilfflonkVerifier internal pilfflonk;
  ZiskEpochVerifier internal verifier;
  ZiskEpochVerifierHarness internal harness;

  bytes32 internal programVK;
  bytes32 internal rootC;
  bytes32 internal digest;
  bytes internal publicValues;
  bytes internal proof;

  function setUp() public {
    string memory json = vm.readFile(string.concat(vm.projectRoot(), "/test/fixtures/zisk_epoch_pilfflonk.json"));
    programVK = vm.parseJsonBytes32(json, ".programVK");
    rootC = vm.parseJsonBytes32(json, ".rootCVadcopFinal");
    digest = vm.parseJsonBytes32(json, ".digest");
    publicValues = vm.parseJsonBytes(json, ".publicValues");
    proof = vm.parseJsonBytes(json, ".proofBytes");

    pilfflonk = new PilfflonkVerifier();
    verifier = new ZiskEpochVerifier(IPilfflonkVerifier(address(pilfflonk)), programVK, rootC);
    harness = new ZiskEpochVerifierHarness(IPilfflonkVerifier(address(pilfflonk)), programVK, rootC);
  }

  function test_verifyAcceptsTheProofOfTheEpochProgram() public {
    assertTrue(verifier.verify(proof, _publicInputs(digest)));
    emit log_named_uint("verify on the epoch proof, accepted: execution gas", vm.lastCallGas().gasTotalUsed);
  }

  function test_theAdapterBuildsTheExportedPublicValues() public view {
    assertEq(proof.length, verifier.PROOF_WORDS() * 32, "proof size");
    assertEq(harness.encodePublicValues(digest), publicValues);
  }

  function test_theAggregationKeyIsTheVendorSamples() public view {
    string memory sample = vm.readFile(string.concat(vm.projectRoot(), "/test/vendor/zisk/blake3_pilfflonk.json"));
    assertEq(rootC, vm.parseJsonBytes32(sample, ".rootCVadcopFinal"));
  }

  function test_verifyRejectsTheProofWithAByteChanged() public view {
    uint256[5] memory positions = [uint256(0), 31, 32 * 100 + 17, proof.length - 32, proof.length - 1];
    for (uint256 i = 0; i < positions.length; i++) {
      assertFalse(
        verifier.verify(_flipByte(proof, positions[i]), _publicInputs(digest)),
        string.concat("proof byte ", vm.toString(positions[i]))
      );
    }
  }

  function test_verifyRejectsAnotherDigest() public view {
    assertFalse(verifier.verify(proof, _publicInputs(digest ^ bytes32(uint256(1)))), "last bit");
    assertFalse(verifier.verify(proof, _publicInputs(digest ^ bytes32(uint256(1) << 255))), "first bit");
    assertFalse(verifier.verify(proof, _publicInputs(bytes32(0))), "zero");
  }

  function test_verifyRejectsAnotherProgramKey() public {
    ZiskEpochVerifier other =
      new ZiskEpochVerifier(IPilfflonkVerifier(address(pilfflonk)), bytes32(uint256(programVK) ^ 1), rootC);
    assertFalse(other.verify(proof, _publicInputs(digest)));
  }
}

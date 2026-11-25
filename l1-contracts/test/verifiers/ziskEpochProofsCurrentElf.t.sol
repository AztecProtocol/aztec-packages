// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {IPilfflonkVerifier} from "@aztec/core/interfaces/IPilfflonkVerifier.sol";
import {ZiskEpochVerifier} from "@aztec/core/verifiers/ZiskEpochVerifier.sol";
import {PilfflonkVerifier} from "@aztec/vendor/zisk/blake3/PilfflonkVerifier.sol";
import {EpochVerifierTestBase} from "./EpochVerifierTestBase.sol";

/**
 * Tests the ZisK adapter with two real epoch proofs of the epoch program the pod network runs
 * (test/fixtures/zisk_epoch_proofs_current_elf.json), made by the prover agent on GPUs.
 */
contract ZiskEpochProofsCurrentElfTest is EpochVerifierTestBase {
  ZiskEpochVerifier internal verifier;
  string internal json;

  function setUp() public {
    json = vm.readFile(string.concat(vm.projectRoot(), "/test/fixtures/zisk_epoch_proofs_current_elf.json"));
    PilfflonkVerifier pilfflonk = new PilfflonkVerifier();
    verifier = new ZiskEpochVerifier(
      IPilfflonkVerifier(address(pilfflonk)),
      vm.parseJsonBytes32(json, ".programVK"),
      vm.parseJsonBytes32(json, ".rootCVadcopFinal")
    );
  }

  function _digest(uint256 _i) internal view returns (bytes32) {
    return vm.parseJsonBytes32(json, string.concat(".proofs[", vm.toString(_i), "].digest"));
  }

  function _proof(uint256 _i) internal view returns (bytes memory) {
    return vm.parseJsonBytes(json, string.concat(".proofs[", vm.toString(_i), "].proofBytes"));
  }

  function test_verifyAcceptsBothEpochProofs() public view {
    for (uint256 i = 0; i < 2; i++) {
      bytes memory proof = _proof(i);
      assertEq(proof.length, verifier.PROOF_WORDS() * 32, "proof size");
      assertTrue(verifier.verify(proof, _publicInputs(_digest(i))), string.concat("proof ", vm.toString(i)));
    }
  }

  function test_verifyRejectsAFlippedDigestByte() public view {
    for (uint256 i = 0; i < 2; i++) {
      bytes memory proof = _proof(i);
      bytes32 digest = _digest(i);
      assertFalse(verifier.verify(proof, _publicInputs(digest ^ bytes32(uint256(1)))), "last byte");
      assertFalse(verifier.verify(proof, _publicInputs(digest ^ bytes32(uint256(1) << 255))), "first byte");
    }
  }

  function test_verifyRejectsTheOtherEpochsDigest() public view {
    assertFalse(verifier.verify(_proof(0), _publicInputs(_digest(1))));
    assertFalse(verifier.verify(_proof(1), _publicInputs(_digest(0))));
  }
}

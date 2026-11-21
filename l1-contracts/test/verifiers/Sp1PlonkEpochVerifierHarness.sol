// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {Sp1PlonkEpochVerifier} from "@aztec/core/verifiers/Sp1PlonkEpochVerifier.sol";
import {ISP1Verifier} from "@aztec/vendor/sp1/ISP1Verifier.sol";

/**
 * @notice Exposes the adapter's verification of arbitrary public values, for proofs of programs that do not commit a
 *         32-byte digest.
 */
contract Sp1PlonkEpochVerifierHarness is Sp1PlonkEpochVerifier {
  constructor(ISP1Verifier _sp1Verifier, bytes32 _programVKey) Sp1PlonkEpochVerifier(_sp1Verifier, _programVKey) {}

  function verifyPublicValues(bytes calldata _publicValues, bytes calldata _proof) external view returns (bool) {
    return _verify(_publicValues, _proof);
  }
}

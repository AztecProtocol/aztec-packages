// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {IPilfflonkVerifier} from "@aztec/core/interfaces/IPilfflonkVerifier.sol";
import {ZiskEpochVerifier} from "@aztec/core/verifiers/ZiskEpochVerifier.sol";

/**
 * @notice Exposes the adapter's verification of arbitrary public values, for proofs of programs that do not commit a
 *         32-byte digest, and the steps of its public input.
 */
contract ZiskEpochVerifierHarness is ZiskEpochVerifier {
  constructor(IPilfflonkVerifier _pilfflonkVerifier, bytes32 _programVK, bytes32 _rootCVadcopFinal)
    ZiskEpochVerifier(_pilfflonkVerifier, _programVK, _rootCVadcopFinal)
  {}

  function verifyPublicValues(bytes calldata _publicValues, bytes calldata _proof) external view returns (bool) {
    return _verify(_publicValues, _proof);
  }

  function publicInput(bytes calldata _publicValues) external view returns (uint256) {
    return _publicInput(_publicValues);
  }

  function encodePublicValues(bytes32 _digest) external pure returns (bytes memory) {
    return _encodePublicValues(_digest);
  }
}

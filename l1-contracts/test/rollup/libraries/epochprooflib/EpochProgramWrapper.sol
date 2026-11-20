// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {BlobLib} from "@aztec/core/libraries/rollup/BlobLib.sol";
import {EpochOutput, EpochProofLib} from "@aztec/core/libraries/rollup/EpochProofLib.sol";

contract EpochProgramWrapper {
  function computeEpochOutputDigest(EpochOutput memory _output) external pure returns (bytes32) {
    return EpochProofLib.computeEpochOutputDigest(_output);
  }

  function encodeEpochOutput(EpochOutput memory _output) external pure returns (bytes memory) {
    return EpochProofLib.encodeEpochOutput(_output);
  }

  function validateBlobOpening(bytes calldata _blobInputs) external view {
    BlobLib.validateBlobOpening(_blobInputs);
  }
}

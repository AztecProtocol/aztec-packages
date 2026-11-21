// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

/**
 * @title IPilfflonkVerifier
 * @author Aztec Labs
 * @notice ZisK's generated pilfflonk verifier (`src/vendor/zisk/blake3/PilfflonkVerifier.sol`): a proof of 211 words
 *         with one public input.
 */
interface IPilfflonkVerifier {
  /**
   * @notice Verifies a pilfflonk proof.
   * @param _proof The proof's 211 big-endian words
   * @param _pubSignals The public input, below the BN254 scalar field's size
   * @return True if the proof is valid for the public input; false otherwise, without reverting
   */
  function verifyProof(bytes32[211] calldata _proof, uint256[1] calldata _pubSignals) external view returns (bool);
}

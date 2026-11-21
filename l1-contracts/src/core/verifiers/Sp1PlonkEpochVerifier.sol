// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {IVerifier} from "@aztec/core/interfaces/IVerifier.sol";
import {ISP1Verifier} from "@aztec/vendor/sp1/ISP1Verifier.sol";

/**
 * @title Sp1PlonkEpochVerifier
 * @author Aztec Labs
 * @notice Verifies an SP1 PLONK proof of the epoch program. The program commits the 32 bytes of the epoch output's
 *         digest as its public values, and proof submission passes that digest as the only public input.
 * @dev The SP1 verifier contract fixes the SP1 version (its PLONK verifying key and recursion key root); the program
 *      key fixes the program. A proof the SP1 verifier rejects gives false, so that proof submission reverts with its
 *      own error.
 */
contract Sp1PlonkEpochVerifier is IVerifier {
  /// @notice The SP1 PLONK verifier of the SP1 version the program is proven with.
  ISP1Verifier public immutable SP1_VERIFIER;

  /// @notice The epoch program's verifying key hash, `vk.bytes32()` of SP1's setup of the program's ELF.
  bytes32 public immutable PROGRAM_VKEY;

  constructor(ISP1Verifier _sp1Verifier, bytes32 _programVKey) {
    SP1_VERIFIER = _sp1Verifier;
    PROGRAM_VKEY = _programVKey;
  }

  /**
   * @notice Verifies an SP1 PLONK proof that the epoch program committed `_publicInputs[0]` as its public values.
   * @param _proof The SP1 PLONK proof bytes: the verifier selector, exit code, recursion key root, nonce and proof
   * @param _publicInputs The epoch output's digest, as the only element
   * @return True if the SP1 verifier accepts the proof
   */
  function verify(bytes calldata _proof, bytes32[] calldata _publicInputs)
    external
    view
    override(IVerifier)
    returns (bool)
  {
    if (_publicInputs.length != 1) {
      return false;
    }
    return _verify(abi.encodePacked(_publicInputs[0]), _proof);
  }

  /**
   * @notice Verifies an SP1 PLONK proof of the program with public values `_publicValues`.
   * @param _publicValues The bytes the program committed
   * @param _proof The SP1 PLONK proof bytes
   * @return True if the SP1 verifier accepts the proof, false if it reverts
   */
  function _verify(bytes memory _publicValues, bytes calldata _proof) internal view returns (bool) {
    try SP1_VERIFIER.verifyProof(PROGRAM_VKEY, _publicValues, _proof) {
      return true;
    } catch {
      return false;
    }
  }
}

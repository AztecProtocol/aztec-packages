// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {IPilfflonkVerifier} from "@aztec/core/interfaces/IPilfflonkVerifier.sol";
import {IVerifier} from "@aztec/core/interfaces/IVerifier.sol";

/**
 * @title ZiskEpochVerifier
 * @author Aztec Labs
 * @notice Verifies a ZisK pilfflonk proof of the epoch program. The program commits the 32 bytes of the epoch
 *         output's digest as its public output, and proof submission passes that digest as the only public input.
 * @dev The pilfflonk proof has one public input: the SHA-256 of the program key, the program's 64 public outputs and
 *      the key of ZisK's final aggregation circuit, reduced modulo the BN254 scalar field's size. This contract
 * computes
 *      it as ZisK's own wrapper of the verifier does. The pilfflonk verifier contract fixes ZisK's release (its SNARK
 *      key); the program key and the aggregation key are this contract's immutables, never values taken from a proof.
 */
contract ZiskEpochVerifier is IVerifier {
  /// @notice The number of 32-byte words of a pilfflonk proof.
  uint256 public constant PROOF_WORDS = 211;

  /// @notice The size of the public values: ZisK's 64 public outputs of 32 bits, each written as 8 little-endian bytes.
  uint256 public constant PUBLIC_VALUES_BYTES = 512;

  /// @notice The BN254 scalar field's size.
  uint256 internal constant R =
    21_888_242_871_839_275_222_246_405_745_257_275_088_548_364_400_416_034_343_698_204_186_575_808_495_617;

  /// @notice ZisK's pilfflonk verifier for the release and hash family the program is proven with.
  IPilfflonkVerifier public immutable PILFFLONK_VERIFIER;

  /// @notice The epoch program's key: the root of its ROM's Merkle tree, four 64-bit words, big-endian.
  bytes32 public immutable PROGRAM_VK;

  /// @notice The key of the release's final aggregation circuit (`vadcop_final`), four 64-bit words, big-endian.
  bytes32 public immutable ROOT_C_VADCOP_FINAL;

  constructor(IPilfflonkVerifier _pilfflonkVerifier, bytes32 _programVK, bytes32 _rootCVadcopFinal) {
    PILFFLONK_VERIFIER = _pilfflonkVerifier;
    PROGRAM_VK = _programVK;
    ROOT_C_VADCOP_FINAL = _rootCVadcopFinal;
  }

  /**
   * @notice Verifies a ZisK pilfflonk proof that the epoch program committed `_publicInputs[0]` as its public output.
   * @param _proof The pilfflonk proof, 211 big-endian words
   * @param _publicInputs The epoch output's digest, as the only element
   * @return True if the pilfflonk verifier accepts the proof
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
    return _verify(_encodePublicValues(_publicInputs[0]), _proof);
  }

  /**
   * @notice Verifies a pilfflonk proof of the program with public values `_publicValues`.
   * @param _publicValues The program's public outputs, as ZisK lays them out for its verifier contract
   * @param _proof The pilfflonk proof, 211 big-endian words
   * @return True if the pilfflonk verifier accepts the proof
   */
  function _verify(bytes memory _publicValues, bytes calldata _proof) internal view returns (bool) {
    if (_proof.length != PROOF_WORDS * 32) {
      return false;
    }
    // The ABI encoding of (bytes32[211], uint256[1]) is the 211 words and the input one after the other, so the proof
    // is passed as it came, without decoding and encoding it again.
    (bool success, bytes memory result) = address(PILFFLONK_VERIFIER)
      .staticcall(abi.encodePacked(IPilfflonkVerifier.verifyProof.selector, _proof, _publicInput(_publicValues)));
    return success && result.length == 32 && abi.decode(result, (uint256)) == 1;
  }

  /**
   * @notice The pilfflonk proof's public input for the public values `_publicValues`.
   * @param _publicValues The program's public outputs, as ZisK lays them out for its verifier contract
   * @return The public input, below the BN254 scalar field's size
   */
  function _publicInput(bytes memory _publicValues) internal view returns (uint256) {
    return uint256(sha256(abi.encodePacked(PROGRAM_VK, _publicValues, ROOT_C_VADCOP_FINAL))) % R;
  }

  /**
   * @notice The public values of a program that commits `_digest` and nothing else.
   * @dev `ziskos::io::commit_slice` writes the 32 bytes to the first 8 public outputs, each the little-endian 32-bit
   *      word of 4 of the bytes, and leaves the other 56 at zero. Each output is written as 8 little-endian bytes, so
   *      the 4 bytes of output i are at offset 8i, in the digest's order, followed by 4 zero bytes.
   * @param _digest The digest the program commits
   * @return The 512 bytes of public values
   */
  function _encodePublicValues(bytes32 _digest) internal pure returns (bytes memory) {
    uint256 digest = uint256(_digest);
    uint256 first = 0;
    uint256 second = 0;
    for (uint256 i = 0; i < 4; ++i) {
      first |= ((digest >> (224 - 32 * i)) & 0xffffffff) << (224 - 64 * i);
      second |= ((digest >> (96 - 32 * i)) & 0xffffffff) << (224 - 64 * i);
    }
    return bytes.concat(bytes32(first), bytes32(second), new bytes(PUBLIC_VALUES_BYTES - 64));
  }
}

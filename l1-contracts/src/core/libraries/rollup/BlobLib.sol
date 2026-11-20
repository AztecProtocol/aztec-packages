// SPDX-License-Identifier: Apache-2.0
// Copyright 2024 Aztec Labs.
pragma solidity >=0.8.27;

import {Constants} from "@aztec/core/libraries/ConstantsGen.sol";
import {Hash} from "@aztec/core/libraries/crypto/Hash.sol";
import {Errors} from "@aztec/core/libraries/Errors.sol";

/**
 * @title BlobLib - Blob Management and Validation Library
 * @author Aztec Labs
 * @notice Core library for handling blob operations, validation, and commitment management in the Aztec rollup.
 *
 * @dev This library provides functionality for managing blobs:
 *      - Blob hash retrieval and validation against EIP-4844 specifications
 *      - Blob commitment verification and validation of an epoch's blob opening
 *      - Blob base fee retrieval for transaction cost calculations
 *
 *      VM_ADDRESS:
 *      The VM_ADDRESS (0x7109709ECfa91a80626fF3989D68f67F5b1DD12D) is a special address used to detect
 *      when the contract is running in a Foundry test environment. This address is derived from
 *      keccak256("hevm cheat code") and corresponds to Foundry's VM contract that provides testing utilities.
 *      When block.chainid == 31337 &&  VM_ADDRESS.code.length > 0, it indicates we're in a test environment,
 *      allowing the library to:
 *      - Use Foundry's getBlobBaseFee() cheatcode instead of block.blobbasefee
 *      - Use Foundry's getBlobhashes() cheatcode instead of the blobhash() opcode
 *      This enables comprehensive testing of blob functionality without requiring actual blob transactions.
 *
 *      Blob Validation Flow:
 *      1. validateBlobs() processes checkpoint blob data, extracting commitments and validating against real blobs
 *      2. validateBlobOpening() verifies the opening of an epoch's blobs using the EIP-4844 point evaluation precompile
 *      3. calculateBlobHash() computes versioned hashes from commitments following EIP-4844 specification
 */
library BlobLib {
  uint256 internal constant VERSIONED_HASH_VERSION_KZG =
    0x0100000000000000000000000000000000000000000000000000000000000000; // 0x01 << 248 to be used in blobHashCheck

  /**
   * @notice  Get the blob base fee
   *
   * @return uint256 - The blob base fee
   */
  function getBlobBaseFee() internal view returns (uint256) {
    return block.blobbasefee;
  }

  /**
   * @notice  Get the blob hash
   *
   * @return blobHash - The blob hash
   */
  function getBlobHash(uint256 _index) internal view returns (bytes32 blobHash) {
    assembly {
      blobHash := blobhash(_index)
    }
  }

  /**
   * @notice  Validate a checkpoint's blobs and return the blobHashes, the hashed blobHashes, and blob commitments.
   *
   *          We assume that the Aztec related blobs will be first in the propose transaction, additional blobs can be
   *          at the end.
   *
   * Input bytes:
   * input[0] - num blobs in checkpoint
   * input[1:] - blob commitments (48 bytes * num blobs in checkpoint)
   * @param _blobsInput - The above bytes to verify our input blob commitments match real blobs
   * @param _checkBlob - Whether to skip blob related checks. Hardcoded to true (See RollupCore.sol -> checkBlob),
   * exists only to be overridden in tests.
   *
   * Returns for proposal:
   * @return blobHashes - All of the blob hashes included in this checkpoint, to be emitted in CheckpointProposed event.
   * @return blobsHashesCommitment - A hash of all blob hashes in this checkpoint, to be included in the checkpoint
   * header. See comment at the end of this fn for more info.
   * @return blobCommitments - All of the blob commitments included in this checkpoint.
   */
  function validateBlobs(bytes calldata _blobsInput, bool _checkBlob)
    internal
    view
    returns (bytes32[] memory blobHashes, bytes32 blobsHashesCommitment, bytes[] memory blobCommitments)
  {
    // We cannot input the incorrect number of blobs below, as the blobsHash check will fail.
    uint8 numBlobs = uint8(_blobsInput[0]);
    require(numBlobs > 0, Errors.Rollup__NoBlobsInCheckpoint());
    blobHashes = new bytes32[](numBlobs);
    blobCommitments = new bytes[](numBlobs);
    bytes32 blobHash;
    // Add 1 for the numBlobs prefix
    uint256 blobInputStart = 1;
    for (uint256 i = 0; i < numBlobs; i++) {
      // Commitments = arrays of bytes48 compressed points
      blobCommitments[i] =
        abi.encodePacked(_blobsInput[blobInputStart:blobInputStart + Constants.BLS12_POINT_COMPRESSED_BYTES]);
      blobInputStart += Constants.BLS12_POINT_COMPRESSED_BYTES;

      bytes32 blobHashCheck = calculateBlobHash(blobCommitments[i]);
      if (_checkBlob) {
        blobHash = getBlobHash(i);
        // The below check ensures that our injected blobCommitments indeed match the real
        // blobs submitted with this checkpoint.
        require(blobHash == blobHashCheck, Errors.Rollup__InvalidBlobHash(blobHash, blobHashCheck));
      } else {
        blobHash = blobHashCheck;
      }
      blobHashes[i] = blobHash;
    }
    // Hash the EVM blob hashes for the checkpoint header
    // TODO(#13430): The below blobsHashesCommitment known as blobsHash elsewhere in the code.
    // blobsHash := sha256([blobhash_0, ..., blobhash_m]) = a hash of all blob hashes in a checkpoint with m+1 blobs
    // inserted into the header. Through the header hash it binds the checkpoint's blobs to the epoch program, which
    // computes it from the commitments it opens.
    blobsHashesCommitment = Hash.sha256ToField(abi.encodePacked(blobHashes));
  }

  /**
   * @notice  Validate the opening of an epoch's blobs with the EIP-4844 point evaluation precompile.
   *
   * @dev     The epoch program folds the openings of every checkpoint's blobs, each at its checkpoint's challenge,
   *          into two points: `D`, a random combination of the commitments and the evaluations, and `E`, the same
   *          combination of the KZG proofs. Every opening holds, up to the soundness of the combination, exactly when
   *          `D` opens to `y = 0` at `z = 0` with proof `E`, that is `e(D, [1]) == e(E, [tau])`, which the precompile
   *          checks. The versioned hash the precompile compares is computed here from `D`, so that comparison always
   *          passes: `D` is not a blob, and the blobs L1 saw reach the epoch program through each checkpoint
   *          header's `blobsHash`.
   *
   * Input bytes:
   * input[0:48]  - D, a compressed BLS12-381 G1 point
   * input[48:96] - E, a compressed BLS12-381 G1 point
   *
   * @param _blobInputs - The above bytes, `D || E`
   */
  function validateBlobOpening(bytes calldata _blobInputs) internal view {
    require(
      _blobInputs.length == 2 * Constants.BLS12_POINT_COMPRESSED_BYTES,
      Errors.Rollup__InvalidBlobInputsLength(2 * Constants.BLS12_POINT_COMPRESSED_BYTES, _blobInputs.length)
    );
    bytes32 versionedHash = calculateBlobHash(_blobInputs[0:Constants.BLS12_POINT_COMPRESSED_BYTES]);
    // Staticcall the point eval precompile https://eips.ethereum.org/EIPS/eip-4844#point-evaluation-precompile with
    // versioned_hash(D) || z || y || D || E.
    (bool success,) = address(0x0a).staticcall(abi.encodePacked(versionedHash, bytes32(0), bytes32(0), _blobInputs));
    require(success, Errors.Rollup__InvalidBlobProof(versionedHash));
  }

  /**
   * @notice  Calculate the expected blob hash given a blob commitment
   * @dev TODO(#14646): Use kzg_to_versioned_hash & VERSIONED_HASH_VERSION_KZG
   * Until we use an external kzg_to_versioned_hash(), calculating it here:
   * EIP-4844 spec blobhash is 32 bytes: [version, ...sha256(commitment)[1:32]]
   * The version = VERSIONED_HASH_VERSION_KZG, currently 0x01.
   * @param _blobCommitment - The 48 byte blob commitment
   * @return bytes32 - The blob hash
   */
  function calculateBlobHash(bytes memory _blobCommitment) internal pure returns (bytes32) {
    return bytes32(
      (uint256(sha256(_blobCommitment)) & 0x00FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF)
        | VERSIONED_HASH_VERSION_KZG
    );
  }
}

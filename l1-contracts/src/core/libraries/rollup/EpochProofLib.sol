// SPDX-License-Identifier: Apache-2.0
// Copyright 2024 Aztec Labs.
pragma solidity >=0.8.27;

import {BlobLib} from "@aztec-blob-lib/BlobLib.sol";
import {IEscapeHatch} from "@aztec/core/interfaces/IEscapeHatch.sol";
import {
  SubmitEpochRootProofArgs,
  ProvenCheckpointFees,
  PublicInputArgs,
  IRollupCore,
  RollupStore,
  RollupConfig
} from "@aztec/core/interfaces/IRollup.sol";
import {CompressedTempCheckpointLog} from "@aztec/core/libraries/compressed-data/CheckpointLog.sol";
import {CompressedFeeHeader, FeeHeaderLib} from "@aztec/core/libraries/compressed-data/fees/FeeStructs.sol";
import {ChainTipsLib, CompressedChainTips} from "@aztec/core/libraries/compressed-data/Tips.sol";
import {Constants} from "@aztec/core/libraries/ConstantsGen.sol";
import {Errors} from "@aztec/core/libraries/Errors.sol";
import {AttestationLib, CommitteeAttestations} from "@aztec/core/libraries/rollup/AttestationLib.sol";
import {ProposedHeader, ProposedHeaderLib} from "@aztec/core/libraries/rollup/ProposedHeaderLib.sol";
import {RewardLib} from "@aztec/core/libraries/rollup/RewardLib.sol";
import {STFLib} from "@aztec/core/libraries/rollup/STFLib.sol";
import {ValidatorSelectionLib} from "@aztec/core/libraries/rollup/ValidatorSelectionLib.sol";
import {Timestamp, Slot, Epoch, TimeLib} from "@aztec/core/libraries/TimeLib.sol";
import {CompressedSlot, CompressedTimeMath} from "@aztec/shared/libraries/CompressedTimeMath.sol";
import {SafeCast} from "@oz/utils/math/SafeCast.sol";

/**
 * @notice The epoch program's output: the values whose encoding the program commits, as a digest, to its proof
 * @param chainId - The L1 chain id
 * @param version - The rollup's version
 * @param vkTreeRoot - The root of the tree of the protocol circuits' verification keys
 * @param protocolContractsHash - The hash of the protocol contracts
 * @param proverId - The prover's address
 * @param previousArchive - The archive root before the range's first checkpoint
 * @param endArchive - The archive root after the range's last checkpoint
 * @param checkpointHeaderHashes - The range's checkpoint header hashes, in order
 * @param fees - Each checkpoint's coinbase and accumulated fees, in order
 * @param outHash - The root of the tree of the L2-to-L1 messages of the epoch, up to the range's last checkpoint
 * @param previousInboxRollingHash - The inbox rolling hash before the range's first checkpoint
 * @param endInboxRollingHash - The inbox rolling hash after the range's last checkpoint
 * @param blobInputs - The opening of the range's blobs, `D || E`: two compressed BLS12-381 G1 points, 96 bytes
 */
struct EpochOutput {
  uint256 chainId;
  uint256 version;
  bytes32 vkTreeRoot;
  bytes32 protocolContractsHash;
  address proverId;
  bytes32 previousArchive;
  bytes32 endArchive;
  bytes32[] checkpointHeaderHashes;
  ProvenCheckpointFees[] fees;
  bytes32 outHash;
  bytes32 previousInboxRollingHash;
  bytes32 endInboxRollingHash;
  bytes blobInputs;
}

/**
 * @title EpochProofLib
 * @author Aztec Labs
 * @notice Core library responsible for epoch proof submission and verification in the Aztec rollup.
 *
 * @dev This library implements epoch proof verification, which advances the proven chain tip.
 *      - Epoch boundary validation and proof deadline enforcement
 *      - Attestation verification for the last checkpoint in the proven range (which may be a partial epoch)
 *      - The epoch program's output, rebuilt and hashed into the digest the proof is verified against
 *      - The blobs' opening, checked with the point evaluation precompile
 *      - Validity proof verification using the configured verifier
 *      - Proven chain tip advancement and reward distribution
 *
 *      Integration with RollupCore:
 *      The submitEpochRootProof() function is the main entry point called from RollupCore.submitEpochRootProof().
 *      It serves as the mechanism by which provers can finalize epochs, advancing the proven chain tip and
 *      triggering reward distribution. This is a critical operation that moves checkpoints from "pending" to "proven"
 *      status.
 *
 *      Attestation Verification:
 *      Before accepting an epoch proof, this library verifies the attestations for the end checkpoint of the proof.
 *      This ensures that the committee has properly validated the final state of the proof. Note that this is
 *      equivalent to verifying the attestations for every prior checkpoint, since the committee should not attest
 *      to a checkpoint unless its ancestors are also valid and have been attested to. This step checks that the
 *      committee have agreed on the same output state of the proven range. For honest nodes, this is done by
 *      re-executing the transactions in the proven range and matching the state root, effectively acting as training
 *      wheels for the proving of public executions (i.e., the AVM).
 *
 *      Proof Submission Window:
 *      Epochs have a configurable proof submission deadline measured in epochs after the epoch's completion.
 *      This prevents indefinite delays in proof submission while allowing reasonable time for proof generation.
 *      If no proof is submitted within the deadline, checkpoints are pruned to maintain chain liveness.
 *
 *      Epoch Program Output:
 *      An epoch proof is a proof of the epoch program, which commits one value: the Keccak-256 of its output's
 *      encoding (encodeEpochOutput). The library rebuilds that output and gives its digest to the verifier as the
 *      only public input. It takes the chain id from the block; the version, vkTreeRoot and protocolContractsHash
 *      from the configuration; the checkpoint header hashes from storage; each checkpoint's coinbase and fees from
 *      headers that hash to them, or from compact fee data for a prefix already proven and accounted for; the
 *      archives, the previous inbox rolling hash and the out hash from the submission, each compared with storage;
 *      and the prover id, the end inbox rolling hash and the blobs' opening from the submission.
 *
 *      Blob Integration:
 *      The epoch program folds the openings of every checkpoint's blobs into two points, D and E, which the library
 *      checks with EIP-4844's point evaluation precompile (BlobLib.validateBlobOpening) and includes in the digest.
 *      Each checkpoint's blob commitments reach the program through its header hash, whose blobsHash the propose
 *      path checks against the blobs of the propose transaction.
 */
library EpochProofLib {
  using TimeLib for Slot;
  using TimeLib for Epoch;
  using TimeLib for Timestamp;
  using FeeHeaderLib for CompressedFeeHeader;
  using SafeCast for uint256;
  using ChainTipsLib for CompressedChainTips;
  using AttestationLib for CommitteeAttestations;
  using CompressedTimeMath for CompressedSlot;

  /**
   * @notice Submit a validity proof for an epoch's state transitions, advancing the proven chain tip
   *
   * @dev This is the main entry point for epoch finalization. It performs comprehensive validation
   *      of the epoch proof including attestation verification, archive root validation, the blobs' opening,
   *      and validity proof verification against the digest of the epoch program's output. Upon success,
   *      advances the proven chain tip and distributes rewards to the prover and validators.
   *
   *      The function will automatically prune unproven checkpoints if the pruning window has expired.
   *
   * @dev Events Emitted:
   *      - L2ProofVerified: When proof verification succeeds and proven tip advances
   *
   * @dev Errors Thrown:
   *      - Rollup__InvalidProof: validity proof verification failed
   *      - Rollup__InvalidPreviousArchive: Previous archive root mismatch
   *      - Rollup__InvalidArchive: End archive root mismatch
   *      - Rollup__InvalidPreviousInboxRollingHash: Previous inbox rolling hash mismatch
   *      - Rollup__InvalidAttestations: Attestation verification failed for last checkpoint
   *      - Rollup__StartAndEndNotSameEpoch: Proof spans multiple epochs
   *      - Rollup__PastDeadline: Proof submitted after deadline
   *      - Rollup__InvalidFirstEpochProof: Invalid first epoch proof structure
   *      - Rollup__StartIsNotFirstCheckpointOfEpoch: Start checkpoint is not epoch boundary
   *      - Rollup__StartIsNotBuildingOnProven: Start checkpoint doesn't build on proven chain
   *      - Rollup__TooManyCheckpointsInEpoch: Epoch exceeds maximum checkpoint count
   *      - Rollup__InvalidBlobInputsLength: The blobs' opening is not 96 bytes
   *      - Rollup__InvalidBlobProof: The point evaluation precompile rejects the blobs' opening
   *
   * @param _args The epoch proof submission arguments containing:
   *              - start: First checkpoint number in the epoch (inclusive)
   *              - end: Last checkpoint number in the epoch (inclusive)
   *              - args: Values of the epoch program's output (previousArchive, endArchive, outHash,
   *                previousInboxRollingHash, endInboxRollingHash, proverId)
   *              - provenCheckpointFees: Fee recipient and value for an already proven and accounted prefix
   *              - headers: Proposed headers for the remaining checkpoints
   *              - attestations: Committee attestations for the last checkpoint in the epoch
   *              - blobInputs: The opening of the range's blobs, `D || E`, two compressed BLS12-381 G1 points
   *              - proof: The proof of the epoch program, passed to the verifier as it is
   * @param _config The rollup's deployment-time configuration
   */
  function submitEpochRootProof(SubmitEpochRootProofArgs calldata _args, RollupConfig memory _config) internal {
    if (STFLib.canPruneAtTime(Timestamp.wrap(block.timestamp))) {
      STFLib.prune();
    }

    (Epoch endEpoch, Epoch currentEpoch, uint256 provenBeforeSubmission) = assertAcceptable(_args.start, _args.end);
    {
      uint256 firstHeaderToVerify = 0;
      if (provenBeforeSubmission >= _args.start) {
        uint256 provenPrefixLength = provenBeforeSubmission - _args.start + 1;
        uint256 accountedPrefixLength = RewardLib.getLongestProvenLength(endEpoch);
        firstHeaderToVerify = provenPrefixLength < accountedPrefixLength ? provenPrefixLength : accountedPrefixLength;
      }

      uint256 prefixLength = _args.provenCheckpointFees.length;
      require(
        prefixLength <= firstHeaderToVerify,
        Errors.Rollup__InvalidProvenCheckpointCount(firstHeaderToVerify, prefixLength)
      );

      // Proof verification binds compact fee data to canonical header hashes. Rewards may only consume full headers.
      bytes32[] memory headerHashes =
        verifyHeaders(_args.start, _args.end, _args.headers, prefixLength, firstHeaderToVerify);

      require(verifyEpochRootProof(_args, _config, headerHashes), Errors.Rollup__InvalidProof());
    }

    // Verify attestations for the last checkpoint in the epoch
    // -> This serves as training wheels for the public part of the system (proving systems used in public and AVM)
    // ensuring committee agreement on the epoch's validity alongside the cryptographic proof verification below.
    address[] memory committee =
      verifyLastCheckpointAttestationsAndOutHash(_args.end, _args.attestations, _args.args.outHash);

    RollupStore storage rollupStore = STFLib.getStorage();
    CompressedChainTips tips = rollupStore.tips;

    bool fullEpochProof = isFullEpochProof(_args.end, endEpoch, currentEpoch, tips.getPending());

    // Advance the proven block number and insert the out hash if the chain is extended.
    if (_args.end > tips.getProven()) {
      rollupStore.tips = tips.updateProven(_args.end);

      // Record who proved this range. Only the end checkpoint gets an entry, so lookups for the checkpoints in
      // between walk forward to it; a later proof of an already proven range cannot reach here and overwrite it.
      STFLib.recordFirstProvenBy(_args.end, _args.args.proverId);

      // Unlock Inbox ring eviction up to the bucket the newly proven tip consumed; its temp-log record was
      // validated against the Inbox at propose time. Equal start and end rolling hashes mean the epoch consumed
      // no messages, so the bucket is the one already recorded and the cross-contract write is skipped: both
      // values are trusted here (the start was checked against storage, the end is bound by the proof), and a
      // rolling hash identifies exactly one bucket since every bucket absorbs at least one message.
      if (_args.args.previousInboxRollingHash != _args.args.endInboxRollingHash) {
        _config.inbox.markProvenConsumed(STFLib.getInboxConsumedBucket(_args.end));
      }

      // Handle L2->L1 message processing.
      // The epoch program outputs the empty out hash tree root if the epoch contains no messages.
      // Since the out hash tree is append-only, with the first checkpoint at index 0, the second at index 1, and so on,
      // a partial epoch cannot produce a non-empty out hash and later revert to an empty one as more checkpoints are
      // included. Therefore, it is safe to skip insertion when the out hash is empty.
      if (_args.args.outHash != bytes32(Constants.EMPTY_EPOCH_OUT_HASH)) {
        // Insert L2->L1 messages root into outbox for consumption. The Outbox keys each root by
        // the number of checkpoints proven in this epoch so off-chain consumers can map a tx's
        // position-within-epoch directly to the smallest proof that covers it.
        uint256 numCheckpointsInEpoch = _args.end - _args.start + 1;
        _config.outbox.insert(endEpoch, numCheckpointsInEpoch, _args.args.outHash);
      }
    }

    // Activity score depends on whether the proof is a full epoch proof
    RewardLib.handleRewardsAndFees(_args, endEpoch, _config, fullEpochProof, committee);

    emit IRollupCore.L2ProofVerified(_args.end, _args.args.proverId);
  }

  /**
   * @notice Returns the digest of the epoch program's output for the given range, the epoch proof's only public input
   *
   * @dev Useful for debugging and testing: a submitter can compare the digest its proof commits with the one this
   *      contract rebuilds.
   *
   * @dev Runs the checks of proof submission that do not involve the proof, the attestations or the out hash: the
   *      headers hash to the stored header hashes, the archives and the previous inbox rolling hash match storage, and
   *      the point evaluation precompile accepts the blobs' opening. Each checkpoint's coinbase and fees come from
   *      `_headers`, so the headers are rehashed here: a caller must not get a digest built from unverified fee
   *      fields.
   *
   * @param  _start - The first checkpoint of the range (inclusive)
   * @param  _end - The last checkpoint of the range (inclusive)
   * @param  _args - The values the submission supplies (previousArchive, endArchive, outHash, previousInboxRollingHash,
   *                 endInboxRollingHash, proverId)
   * @param  _headers - The proposed headers of every checkpoint of the range
   * @param  _blobInputs - The opening of the range's blobs, `D || E`
   * @param  _config - The rollup's deployment-time configuration
   * @return The digest
   */
  function getEpochOutputDigest(
    uint256 _start,
    uint256 _end,
    PublicInputArgs calldata _args,
    ProposedHeader[] calldata _headers,
    bytes calldata _blobInputs,
    RollupConfig memory _config
  ) internal view returns (bytes32) {
    bytes32[] memory headerHashes = verifyHeaders(_start, _end, _headers, 0, 0);
    return
      epochOutputDigest(
        _start, _end, _args, new ProvenCheckpointFees[](0), _headers, _blobInputs, _config, headerHashes
      );
  }

  /**
   * @notice Computes the digest the epoch program commits to its proof: the Keccak-256 of its output's encoding
   *
   * @param _output - The epoch program's output
   * @return The digest
   */
  function computeEpochOutputDigest(EpochOutput memory _output) internal pure returns (bytes32) {
    return keccak256(encodeEpochOutput(_output));
  }

  /**
   * @notice Encodes the epoch program's output as the program does
   *
   * @dev The encoding is these 32-byte big-endian words: chainId, version, vkTreeRoot, protocolContractsHash,
   *      proverId, previousArchive, endArchive, the number of checkpoints n, the n checkpoint header hashes, each
   *      checkpoint's coinbase and accumulated fees (2n words), outHash, previousInboxRollingHash and
   *      endInboxRollingHash; then `D || E`, 96 bytes. Addresses are left-padded with zeros to a word.
   *
   * @param _output - The epoch program's output
   * @return The encoding
   */
  function encodeEpochOutput(EpochOutput memory _output) internal pure returns (bytes memory) {
    uint256 n = _output.checkpointHeaderHashes.length;
    bytes32[] memory words = new bytes32[](11 + 3 * n);
    words[0] = bytes32(_output.chainId);
    words[1] = bytes32(_output.version);
    words[2] = _output.vkTreeRoot;
    words[3] = _output.protocolContractsHash;
    words[4] = addressToField(_output.proverId);
    words[5] = _output.previousArchive;
    words[6] = _output.endArchive;
    words[7] = bytes32(n);
    uint256 offset = 8;
    for (uint256 i = 0; i < n; i++) {
      words[offset + i] = _output.checkpointHeaderHashes[i];
    }
    offset += n;
    for (uint256 i = 0; i < n; i++) {
      words[offset + 2 * i] = addressToField(_output.fees[i].coinbase);
      words[offset + 2 * i + 1] = bytes32(_output.fees[i].accumulatedFees);
    }
    offset += 2 * n;
    words[offset] = _output.outHash;
    words[offset + 1] = _output.previousInboxRollingHash;
    words[offset + 2] = _output.endInboxRollingHash;
    return abi.encodePacked(words, _output.blobInputs);
  }

  /**
   * @notice Verifies committee attestations for the last checkpoint in the epoch before accepting the epoch proof
   *
   * @dev This verification ensures that the committee has properly validated the final state of the epoch
   *      before the proof can be accepted. The function validates that:
   *      1. The provided attestations match the stored attestation hash for the checkpoint
   *      2. The attestations have valid signatures from committee members
   *      3. The attestations meet the required threshold (2/3+ of committee)
   *
   *      For escape hatch epochs, attestation verification is skipped since there is no committee
   *      involvement - only the designated escape hatch proposer can propose blocks.
   *
   * @dev Errors Thrown:
   *      - Rollup__InvalidAttestations: Provided attestations don't match stored hash or fail validation
   *
   * @param _endCheckpointNumber The last checkpoint number in the epoch to verify attestations for
   * @param _attestations The committee attestations containing signatures and validator information
   * @return The reconstructed committee, empty for escape-hatch epochs and zero-size committees
   */
  function verifyLastCheckpointAttestationsAndOutHash(
    uint256 _endCheckpointNumber,
    CommitteeAttestations memory _attestations,
    bytes32 _outHash
  ) private returns (address[] memory) {
    // Get the stored attestation hash and payload digest for the last checkpoint
    CompressedTempCheckpointLog storage checkpointLog = STFLib.getStorageTempCheckpointLog(_endCheckpointNumber);

    // Verify that the out hash matches the stored value
    // The stored out hash is part of the payloadDigest that was attested to.
    require(checkpointLog.outHash == _outHash, Errors.Rollup__InvalidOutHash(checkpointLog.outHash, _outHash));

    // Verify that the provided attestations match the stored hash
    bytes32 providedAttestationsHash = keccak256(abi.encode(_attestations));
    require(providedAttestationsHash == checkpointLog.attestationsHash, Errors.Rollup__InvalidAttestations());

    // Get the epoch for the last checkpoint
    Epoch epoch = STFLib.getEpochForCheckpoint(_endCheckpointNumber);

    // Check if this is an escape hatch epoch - skip attestation verification if so
    // since escape hatch blocks are proposed without committee attestations.
    // Uses epoch-stable lookup so proof verification uses the escape hatch that was
    // active when the epoch started, not whatever is currently configured.
    {
      IEscapeHatch escapeHatch = ValidatorSelectionLib.getEscapeHatchForEpoch(epoch);
      if (address(escapeHatch) != address(0)) {
        // Only the open flag is needed here.
        // forge-lint: disable-next-item(unused-return)
        (bool isOpen,) = escapeHatch.isHatchOpen(epoch);
        if (isOpen) {
          // Skip attestation verification for escape hatch epochs
          return new address[](0);
        }
      }
    }

    return ValidatorSelectionLib.verifyAttestations(epoch, _attestations, checkpointLog.payloadDigest);
  }

  /**
   * @notice Checks the submission's values against storage and the blobs' opening, then rebuilds the epoch program's
   *         output and returns its digest
   *
   * @dev Callers must ensure the supplied fee fields are either rehashed against `_headerHashes` or bound to those
   *      canonical hashes by proof verification.
   *
   * @dev Errors Thrown:
   *      - Rollup__InvalidPreviousArchive: Previous archive root mismatch
   *      - Rollup__InvalidArchive: End archive root mismatch
   *      - Rollup__InvalidPreviousInboxRollingHash: Previous inbox rolling hash mismatch
   *      - Rollup__InvalidBlobInputsLength: The blobs' opening is not 96 bytes
   *      - Rollup__InvalidBlobProof: The point evaluation precompile rejects the blobs' opening
   *
   * @param  _start - The first checkpoint of the range (inclusive)
   * @param  _end - The last checkpoint of the range (inclusive)
   * @param  _args - The values the submission supplies
   * @param  _provenCheckpointFees - Coinbase and fees of the compact prefix
   * @param  _headers - The proposed headers of the checkpoints after the prefix
   * @param  _blobInputs - The opening of the range's blobs, `D || E`
   * @param  _config - The rollup's deployment-time configuration
   * @param  _headerHashes - The canonical stored header hashes returned by verifyHeaders
   * @return The digest
   */
  function epochOutputDigest(
    uint256 _start,
    uint256 _end,
    PublicInputArgs calldata _args,
    ProvenCheckpointFees[] memory _provenCheckpointFees,
    ProposedHeader[] calldata _headers,
    bytes calldata _blobInputs,
    RollupConfig memory _config,
    bytes32[] memory _headerHashes
  ) private view returns (bytes32) {
    verifyArchivesAndPreviousInboxRollingHash(_start, _end, _args);
    BlobLib.validateBlobOpening(_blobInputs);
    return computeEpochOutputDigest(
      assembleEpochOutput(_args, checkpointFees(_provenCheckpointFees, _headers), _blobInputs, _config, _headerHashes)
    );
  }

  /**
   * @notice Compares the range's previous archive, end archive and previous inbox rolling hash with storage
   *
   * @param  _start - The first checkpoint of the range (inclusive)
   * @param  _end - The last checkpoint of the range (inclusive)
   * @param  _args - The values the submission supplies
   */
  function verifyArchivesAndPreviousInboxRollingHash(uint256 _start, uint256 _end, PublicInputArgs calldata _args)
    private
    view
  {
    RollupStore storage rollupStore = STFLib.getStorage();

    // We do it this way to provide better error messages than passing along the storage values
    {
      bytes32 expectedPreviousArchive = rollupStore.archives[_start - 1];
      require(
        expectedPreviousArchive == _args.previousArchive,
        Errors.Rollup__InvalidPreviousArchive(expectedPreviousArchive, _args.previousArchive)
      );
    }

    {
      bytes32 expectedEndArchive = rollupStore.archives[_end];
      require(
        expectedEndArchive == _args.endArchive, Errors.Rollup__InvalidArchive(expectedEndArchive, _args.endArchive)
      );
    }

    // Start anchoring for the Inbox rolling-hash chain, mirroring previousArchive: the start of the claimed chain
    // segment must match the rolling hash recorded at propose for checkpoint _start - 1. This check is required for
    // soundness - the previous checkpoint's header is not in the epoch program's output, so nothing else pins where
    // the segment begins. The end boundary needs no storage check: the program outputs the last checkpoint header's
    // inbox rolling hash, and that header's hash, which verifyHeaders ties to storage, so a wrong end value gives a
    // digest the proof does not commit to (a storage comparison here would only buy a nicer error at the cost of one
    // cold SLOAD per submission).
    {
      bytes32 expectedPreviousInboxRollingHash = STFLib.getInboxRollingHash(_start - 1);
      require(
        expectedPreviousInboxRollingHash == _args.previousInboxRollingHash,
        Errors.Rollup__InvalidPreviousInboxRollingHash(expectedPreviousInboxRollingHash, _args.previousInboxRollingHash)
      );
    }
  }

  /**
   * @notice Rebuilds the epoch program's output from the configuration, storage and the submission
   *
   * @param  _args - The values the submission supplies
   * @param  _fees - Each checkpoint's coinbase and accumulated fees
   * @param  _blobInputs - The opening of the range's blobs, `D || E`
   * @param  _config - The rollup's deployment-time configuration
   * @param  _headerHashes - The canonical stored header hashes
   * @return output - The epoch program's output
   */
  function assembleEpochOutput(
    PublicInputArgs calldata _args,
    ProvenCheckpointFees[] memory _fees,
    bytes calldata _blobInputs,
    RollupConfig memory _config,
    bytes32[] memory _headerHashes
  ) private view returns (EpochOutput memory output) {
    output.chainId = block.chainid;
    output.version = _config.version;
    output.vkTreeRoot = _config.vkTreeRoot;
    output.protocolContractsHash = _config.protocolContractsHash;
    output.proverId = _args.proverId;
    output.previousArchive = _args.previousArchive;
    output.endArchive = _args.endArchive;
    output.checkpointHeaderHashes = _headerHashes;
    output.fees = _fees;
    output.outHash = _args.outHash;
    output.previousInboxRollingHash = _args.previousInboxRollingHash;
    output.endInboxRollingHash = _args.endInboxRollingHash;
    output.blobInputs = _blobInputs;
  }

  /**
   * @notice Rehashes a suffix of the provided checkpoint headers and requires it to match the stored header hashes
   *
   * @param _start The first checkpoint number in the epoch (inclusive)
   * @param _end The last checkpoint number in the epoch (inclusive)
   * @param _headers The proposed headers after the compact prefix
   * @param _prefixLength The number of checkpoints represented by compact fee data
   * @param _firstHeaderToVerify The index of the first header that has not already been proven and accounted for
   * @return headerHashes The canonical stored header hashes for the checkpoint range
   */
  function verifyHeaders(
    uint256 _start,
    uint256 _end,
    ProposedHeader[] calldata _headers,
    uint256 _prefixLength,
    uint256 _firstHeaderToVerify
  ) private view returns (bytes32[] memory headerHashes) {
    uint256 numCheckpoints = _end - _start + 1;
    require(
      _headers.length + _prefixLength == numCheckpoints,
      Errors.Rollup__InvalidCheckpointHeaderCount(numCheckpoints, _headers.length + _prefixLength)
    );

    headerHashes = STFLib.getHeaderHashes(_start, _end);
    for (uint256 i = _firstHeaderToVerify; i < numCheckpoints; i++) {
      bytes32 expectedHeaderHash = headerHashes[i];
      bytes32 providedHeaderHash = ProposedHeaderLib.hashCalldata(_headers[i - _prefixLength]);
      require(
        providedHeaderHash == expectedHeaderHash,
        Errors.Rollup__InvalidCheckpointHeader(expectedHeaderHash, providedHeaderHash)
      );
    }
  }

  /**
   * @notice Validates that an epoch proof submission meets all acceptance criteria
   *
   * @dev Performs comprehensive validation of epoch boundaries, timing constraints, and chain state:
   *      - Ensures start and end checkpoints are in the same epoch
   *      - Verifies proof is submitted within the deadline window
   *      - Confirms start checkpoint is the first checkpoint of its epoch
   *      - Validates start checkpoint builds on the proven chain
   *      - Checks epoch doesn't exceed maximum checkpoint count
   *
   * @dev Errors Thrown:
   *      - Rollup__StartAndEndNotSameEpoch: Start and end checkpoints in different epochs
   *      - Rollup__PastDeadline: Proof submitted after deadline
   *      - Rollup__InvalidFirstEpochProof: Invalid structure for first epoch proof
   *      - Rollup__StartIsNotFirstCheckpointOfEpoch: Start checkpoint is not at epoch boundary
   *      - Rollup__StartIsNotBuildingOnProven: Start checkpoint doesn't build on proven chain
   *      - Rollup__TooManyCheckpointsInEpoch: Epoch exceeds maximum allowed checkpoints
   *
   * @param _start The first checkpoint number in the epoch (inclusive)
   * @param _end The last checkpoint number in the epoch (inclusive)
   * @return endEpoch The epoch number that the proof covers
   * @return currentEpoch The epoch at the time the proof is submitted
   * @return provenBeforeSubmission The proven checkpoint number observed while checking the submission
   */
  function assertAcceptable(uint256 _start, uint256 _end)
    private
    view
    returns (Epoch endEpoch, Epoch currentEpoch, uint256 provenBeforeSubmission)
  {
    RollupStore storage rollupStore = STFLib.getStorage();

    Epoch startEpoch = STFLib.getEpochForCheckpoint(_start);
    // This also checks for existence of the checkpoint.
    endEpoch = STFLib.getEpochForCheckpoint(_end);

    require(startEpoch == endEpoch, Errors.Rollup__StartAndEndNotSameEpoch(startEpoch, endEpoch));

    currentEpoch = Timestamp.wrap(block.timestamp).epochFromTimestamp();

    require(
      startEpoch.isAcceptingProofsAtEpoch(currentEpoch),
      Errors.Rollup__PastDeadline(startEpoch.toDeadlineEpoch(), currentEpoch)
    );

    // By making sure that the previous checkpoint is in another epoch, we know that we were
    // at the start.
    Epoch parentEpoch = STFLib.getEpochForCheckpoint(_start - 1);

    require(startEpoch > Epoch.wrap(0) || _start == 1, Errors.Rollup__InvalidFirstEpochProof());

    bool isStartOfEpoch = _start == 1 || parentEpoch <= startEpoch - Epoch.wrap(1);
    require(isStartOfEpoch, Errors.Rollup__StartIsNotFirstCheckpointOfEpoch());

    provenBeforeSubmission = rollupStore.tips.getProven();
    bool isStartBuildingOnProven = _start - 1 <= provenBeforeSubmission;
    require(isStartBuildingOnProven, Errors.Rollup__StartIsNotBuildingOnProven());

    bool claimedNumCheckpointsInEpoch = _end - _start + 1 <= Constants.MAX_CHECKPOINTS_PER_EPOCH;
    require(
      claimedNumCheckpointsInEpoch,
      Errors.Rollup__TooManyCheckpointsInEpoch(Constants.MAX_CHECKPOINTS_PER_EPOCH, _end - _start)
    );

    return (endEpoch, currentEpoch, provenBeforeSubmission);
  }

  /**
   * @notice Checks if the submitted proof is a full epoch proof
   *
   * @param _end End checkpoint of the proof
   * @param _endEpoch Proof epoch
   * @param _currentEpoch Epoch at the time the proof is submitted
   * @param _pendingCheckpointNumber Current pending checkpoint number
   * @return true if the proof covers the whole epoch
   */
  function isFullEpochProof(uint256 _end, Epoch _endEpoch, Epoch _currentEpoch, uint256 _pendingCheckpointNumber)
    private
    view
    returns (bool)
  {
    // Another checkpoint could be proposed if the epoch being proven is the current one, so we can't be sure that the
    // proof is a full epoch proof
    if (_endEpoch >= _currentEpoch) {
      return false;
    }

    // If the last proof checkpoint is a pending checkpoint while the epoch is closed, then it's the last checkpoint of
    // proof epoch
    if (_end == _pendingCheckpointNumber) {
      return true;
    }

    // If the next checkpoint is in a different epoch, then this one is the final one in the proof epoch
    return STFLib.getSlotNumber(_end + 1).epochFromSlot() > _endEpoch;
  }

  /**
   * @notice Verifies the validity proof of an epoch against the digest of the epoch program's output
   *
   * @dev Performs the core cryptographic verification by:
   *      1. Comparing the previous archive, the end archive and the previous inbox rolling hash with storage
   *      2. Checking the blobs' opening with the EIP-4844 point evaluation precompile
   *      3. Rebuilding the epoch program's output and computing its digest
   *      4. Verifying the validity proof against the digest, its only public input, with the configured verifier
   *
   * @dev Assumes the caller has completed the submit path's required header checks, so assembly does not rehash
   *      headers.
   *
   * @dev Errors Thrown:
   *      - Rollup__InvalidPreviousArchive: Previous archive root mismatch
   *      - Rollup__InvalidArchive: End archive root mismatch
   *      - Rollup__InvalidPreviousInboxRollingHash: Previous inbox rolling hash mismatch
   *      - Rollup__InvalidBlobInputsLength: The blobs' opening is not 96 bytes
   *      - Rollup__InvalidBlobProof: The point evaluation precompile rejects the blobs' opening
   *      - Rollup__InvalidProof: validity proof verification failed
   *
   * @param _args The epoch proof submission arguments containing proof data and public inputs
   * @param _config The rollup's deployment-time configuration
   * @param _headerHashes The canonical stored header hashes returned by verifyHeaders
   * @return True if the proof verifies
   */
  function verifyEpochRootProof(
    SubmitEpochRootProofArgs calldata _args,
    RollupConfig memory _config,
    bytes32[] memory _headerHashes
  ) private view returns (bool) {
    bytes32[] memory publicInputs = new bytes32[](1);
    publicInputs[0] = epochOutputDigest(
      _args.start,
      _args.end,
      _args.args,
      _args.provenCheckpointFees,
      _args.headers,
      _args.blobInputs,
      _config,
      _headerHashes
    );

    require(_config.epochProofVerifier.verify(_args.proof, publicInputs), Errors.Rollup__InvalidProof());

    return true;
  }

  /**
   * @notice Converts an Ethereum address to a 32-byte word, as the epoch program encodes addresses
   *
   * @dev Addresses are 20 bytes (160 bits); the conversion left-pads them with zeros.
   *
   * @param _a The Ethereum address to convert
   * @return The address as a bytes32 word
   */
  function addressToField(address _a) private pure returns (bytes32) {
    return bytes32(uint256(uint160(_a)));
  }

  /**
   * @notice Each checkpoint's coinbase and accumulated fees: the compact fee data of the prefix, then the headers'
   *
   * @param  _provenCheckpointFees - Coinbase and fees of the compact prefix
   * @param  _headers - The proposed headers of the checkpoints after the prefix
   * @return fees - Coinbase and fees of every checkpoint of the range
   */
  function checkpointFees(ProvenCheckpointFees[] memory _provenCheckpointFees, ProposedHeader[] calldata _headers)
    private
    pure
    returns (ProvenCheckpointFees[] memory fees)
  {
    uint256 prefixLength = _provenCheckpointFees.length;
    fees = new ProvenCheckpointFees[](prefixLength + _headers.length);
    for (uint256 i = 0; i < prefixLength; i++) {
      fees[i] = _provenCheckpointFees[i];
    }
    for (uint256 i = 0; i < _headers.length; i++) {
      fees[prefixLength + i] =
        ProvenCheckpointFees({coinbase: _headers[i].coinbase, accumulatedFees: _headers[i].accumulatedFees});
    }
  }
}

// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {DecoderBase} from "@test/base/DecoderBase.sol";
import {ProvenCheckpointFees} from "@aztec/core/interfaces/IRollup.sol";
import {EpochOutput} from "@aztec/core/libraries/rollup/EpochProofLib.sol";
import {ProposedHeader, ProposedHeaderLib} from "@aztec/core/libraries/rollup/ProposedHeaderLib.sol";

/**
 * The epoch program's own values on the committed epoch fixture, exported by `aztec-rs` into
 * test/fixtures/epoch_program.json, and the epoch output proof submission assembles from them.
 */
abstract contract EpochProgramFixtureBase is DecoderBase {
  // Members in alphabetical order, as the JSON cheatcodes decode objects by sorted keys.
  struct EpochProgramFixture {
    EpochProgramCheckpoint[] checkpoints;
    bytes32 digest;
    bytes encoding;
    EpochProgramOutput output;
  }

  struct EpochProgramCheckpoint {
    AlphabeticalHeader header;
    bytes32 headerHash;
  }

  struct EpochProgramOutput {
    bytes blobD;
    bytes blobE;
    bytes32 chainId;
    bytes32[] checkpointHeaderHashes;
    bytes32 endInboxRollingHash;
    EpochProgramFee[] fees;
    bytes32 newArchiveRoot;
    bytes32 outHash;
    bytes32 previousArchiveRoot;
    bytes32 previousInboxRollingHash;
    bytes32 protocolContractsHash;
    bytes32 proverId;
    bytes32 version;
    bytes32 vkTreeRoot;
  }

  struct EpochProgramFee {
    bytes32 amount;
    bytes32 coinbase;
  }

  function _loadFixture() internal view returns (EpochProgramFixture memory) {
    string memory path = string.concat(vm.projectRoot(), "/test/fixtures/epoch_program.json");
    return abi.decode(vm.parseJson(vm.readFile(path)), (EpochProgramFixture));
  }

  /**
   * @dev The output as proof submission assembles it: header hashes as L1 stores them at propose, coinbase and fees
   *      from the headers, the prover id as an address and the version within L1's uint32.
   */
  function _epochOutput(EpochProgramFixture memory _fixture) internal pure returns (EpochOutput memory output) {
    EpochProgramOutput memory programOutput = _fixture.output;
    uint256 n = _fixture.checkpoints.length;

    assertEq(uint256(programOutput.proverId) >> 160, 0, "prover id is not an address");
    assertLe(uint256(programOutput.version), type(uint32).max, "version does not fit in uint32");

    bytes32[] memory headerHashes = new bytes32[](n);
    ProvenCheckpointFees[] memory fees = new ProvenCheckpointFees[](n);
    for (uint256 i = 0; i < n; i++) {
      ProposedHeader memory header = fromAlphabeticalHeader(_fixture.checkpoints[i].header);
      headerHashes[i] = ProposedHeaderLib.hash(header);
      fees[i] = ProvenCheckpointFees({coinbase: header.coinbase, accumulatedFees: header.accumulatedFees});
    }

    output = EpochOutput({
      chainId: uint256(programOutput.chainId),
      version: uint256(programOutput.version),
      vkTreeRoot: programOutput.vkTreeRoot,
      protocolContractsHash: programOutput.protocolContractsHash,
      proverId: address(uint160(uint256(programOutput.proverId))),
      previousArchive: programOutput.previousArchiveRoot,
      endArchive: programOutput.newArchiveRoot,
      checkpointHeaderHashes: headerHashes,
      fees: fees,
      outHash: programOutput.outHash,
      previousInboxRollingHash: programOutput.previousInboxRollingHash,
      endInboxRollingHash: programOutput.endInboxRollingHash,
      blobInputs: bytes.concat(programOutput.blobD, programOutput.blobE)
    });
  }
}

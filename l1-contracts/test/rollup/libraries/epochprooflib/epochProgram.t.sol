// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {ProvenCheckpointFees} from "@aztec/core/interfaces/IRollup.sol";
import {Errors} from "@aztec/core/libraries/Errors.sol";
import {BlobLib} from "@aztec/core/libraries/rollup/BlobLib.sol";
import {EpochOutput} from "@aztec/core/libraries/rollup/EpochProofLib.sol";
import {ProposedHeaderLib} from "@aztec/core/libraries/rollup/ProposedHeaderLib.sol";
import {EpochProgramFixtureBase} from "./EpochProgramFixtureBase.sol";
import {EpochProgramWrapper} from "./EpochProgramWrapper.sol";

/**
 * Tests L1's rebuild of the epoch program's output on the program's own values, exported from the committed epoch
 * fixture by `aztec-rs` into test/fixtures/epoch_program.json.
 */
contract EpochProgramTest is EpochProgramFixtureBase {
  bytes internal constant POINT_AT_INFINITY =
    hex"c00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000";

  EpochProgramWrapper internal wrapper;

  function setUp() public {
    wrapper = new EpochProgramWrapper();
  }

  function test_headerHashesAreTheProgramHeaderHashes() public view {
    EpochProgramFixture memory fixture = _loadFixture();
    uint256 n = fixture.checkpoints.length;
    assertGt(n, 0, "no checkpoints");
    assertEq(fixture.output.checkpointHeaderHashes.length, n, "number of header hashes");

    for (uint256 i = 0; i < n; i++) {
      bytes32 headerHash = ProposedHeaderLib.hash(fromAlphabeticalHeader(fixture.checkpoints[i].header));
      assertEq(headerHash, fixture.checkpoints[i].headerHash, "header hash");
      assertEq(headerHash, fixture.output.checkpointHeaderHashes[i], "output header hash");
    }
  }

  function test_digestOfTheProgramValuesIsTheProgramDigest() public view {
    EpochProgramFixture memory fixture = _loadFixture();
    assertEq(keccak256(fixture.encoding), fixture.digest, "the fixture's digest is not the hash of its encoding");

    EpochOutput memory output = _epochOutput(fixture);
    assertEq(wrapper.encodeEpochOutput(output), fixture.encoding, "encoding");
    assertEq(wrapper.computeEpochOutputDigest(output), fixture.digest, "digest");
  }

  function test_digestChangesWithAnyValue() public view {
    EpochProgramFixture memory fixture = _loadFixture();
    bytes32 digest = wrapper.computeEpochOutputDigest(_epochOutput(fixture));

    // Seven words before the header hashes, three per checkpoint, three after, D, E and the number of checkpoints.
    uint256 numChanges = 13 + 3 * fixture.checkpoints.length;
    for (uint256 i = 0; i < numChanges; i++) {
      EpochOutput memory output = _epochOutput(fixture);
      _change(output, i);
      assertNotEq(wrapper.computeEpochOutputDigest(output), digest, string.concat("change ", vm.toString(i)));
    }
  }

  function test_precompileAcceptsTheProgramOpening() public view {
    EpochProgramFixture memory fixture = _loadFixture();
    wrapper.validateBlobOpening(bytes.concat(fixture.output.blobD, fixture.output.blobE));
  }

  function test_precompileRejectsTheOpeningWithDAndEExchanged() public {
    EpochProgramFixture memory fixture = _loadFixture();
    vm.expectRevert(
      abi.encodeWithSelector(Errors.Rollup__InvalidBlobProof.selector, BlobLib.calculateBlobHash(fixture.output.blobE))
    );
    wrapper.validateBlobOpening(bytes.concat(fixture.output.blobE, fixture.output.blobD));
  }

  function test_precompileRejectsTheOpeningWithAnotherE() public {
    EpochProgramFixture memory fixture = _loadFixture();
    bytes32 versionedHash = BlobLib.calculateBlobHash(fixture.output.blobD);

    // The point at infinity is a valid point: it opens itself.
    wrapper.validateBlobOpening(bytes.concat(POINT_AT_INFINITY, POINT_AT_INFINITY));
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidBlobProof.selector, versionedHash));
    wrapper.validateBlobOpening(bytes.concat(fixture.output.blobD, POINT_AT_INFINITY));

    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidBlobProof.selector, versionedHash));
    wrapper.validateBlobOpening(bytes.concat(fixture.output.blobD, fixture.output.blobD));
  }

  function test_revertWhenBlobInputsHaveAnotherLength(uint256 _length) public {
    uint256 length = bound(_length, 0, 400);
    vm.assume(length != 96);
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidBlobInputsLength.selector, 96, length));
    wrapper.validateBlobOpening(new bytes(length));
  }

  /**
   * @dev Changes the `_index`th value of `_output`, in the order of the encoding; the last change drops the last
   *      checkpoint, which changes the number of checkpoints.
   */
  function _change(EpochOutput memory _output, uint256 _index) internal pure {
    uint256 n = _output.checkpointHeaderHashes.length;
    if (_index == 0) {
      _output.chainId += 1;
    } else if (_index == 1) {
      _output.version += 1;
    } else if (_index == 2) {
      _output.vkTreeRoot = _flip(_output.vkTreeRoot);
    } else if (_index == 3) {
      _output.protocolContractsHash = _flip(_output.protocolContractsHash);
    } else if (_index == 4) {
      _output.proverId = address(uint160(_output.proverId) ^ 1);
    } else if (_index == 5) {
      _output.previousArchive = _flip(_output.previousArchive);
    } else if (_index == 6) {
      _output.endArchive = _flip(_output.endArchive);
    } else if (_index < 7 + n) {
      _output.checkpointHeaderHashes[_index - 7] = _flip(_output.checkpointHeaderHashes[_index - 7]);
    } else if (_index < 7 + 2 * n) {
      ProvenCheckpointFees memory fee = _output.fees[_index - 7 - n];
      fee.coinbase = address(uint160(fee.coinbase) ^ 1);
    } else if (_index < 7 + 3 * n) {
      _output.fees[_index - 7 - 2 * n].accumulatedFees += 1;
    } else if (_index == 7 + 3 * n) {
      _output.outHash = _flip(_output.outHash);
    } else if (_index == 8 + 3 * n) {
      _output.previousInboxRollingHash = _flip(_output.previousInboxRollingHash);
    } else if (_index == 9 + 3 * n) {
      _output.endInboxRollingHash = _flip(_output.endInboxRollingHash);
    } else if (_index == 10 + 3 * n) {
      _output.blobInputs[0] ^= 0x01;
    } else if (_index == 11 + 3 * n) {
      _output.blobInputs[48] ^= 0x01;
    } else if (_index == 12 + 3 * n) {
      bytes32[] memory headerHashes = new bytes32[](n - 1);
      ProvenCheckpointFees[] memory fees = new ProvenCheckpointFees[](n - 1);
      for (uint256 i = 0; i < n - 1; i++) {
        headerHashes[i] = _output.checkpointHeaderHashes[i];
        fees[i] = _output.fees[i];
      }
      _output.checkpointHeaderHashes = headerHashes;
      _output.fees = fees;
    } else {
      revert("no such value");
    }
  }

  function _flip(bytes32 _value) internal pure returns (bytes32) {
    return _value ^ bytes32(uint256(1));
  }
}

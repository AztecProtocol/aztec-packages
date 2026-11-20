// SPDX-License-Identifier: Apache-2.0
// Copyright 2024 Aztec Labs.
pragma solidity >=0.8.27;

import {ProvenCheckpointFees} from "@aztec/core/interfaces/IRollup.sol";

import {DecoderBase} from "./base/DecoderBase.sol";

import {Constants} from "@aztec/core/libraries/ConstantsGen.sol";
import {Hash} from "@aztec/core/libraries/crypto/Hash.sol";
import {Math} from "@oz/utils/math/Math.sol";
import {SafeCast} from "@oz/utils/math/SafeCast.sol";

import {Registry} from "@aztec/governance/Registry.sol";
import {Inbox, INBOX_BUCKET_RING_SIZE} from "@aztec/core/messagebridge/Inbox.sol";
import {Outbox} from "@aztec/core/messagebridge/Outbox.sol";
import {Errors} from "@aztec/core/libraries/Errors.sol";
import {ProposedHeader, ProposedHeaderLib} from "@aztec/core/libraries/rollup/ProposedHeaderLib.sol";
import {EpochOutput, EpochProofLib} from "@aztec/core/libraries/rollup/EpochProofLib.sol";
import {BlobLib} from "@aztec/core/libraries/rollup/BlobLib.sol";
import {IVerifier} from "@aztec/core/interfaces/IVerifier.sol";

import {
  IRollupCore,
  CheckpointLog,
  SubmitEpochRootProofArgs,
  EthValue,
  FeeAssetValue,
  EthPerFeeAssetE12,
  PublicInputArgs
} from "@aztec/core/interfaces/IRollup.sol";
import {FeeJuicePortal} from "@aztec/core/messagebridge/FeeJuicePortal.sol";
import {MerkleTestUtil} from "./merkle/TestUtil.sol";
import {TestERC20} from "@aztec/mock/TestERC20.sol";
import {TestConstants} from "./harnesses/TestConstants.sol";
import {RewardDistributor} from "@aztec/governance/RewardDistributor.sol";
import {IERC20Errors} from "@oz/interfaces/draft-IERC6093.sol";
import {ProposeArgs, OracleInput, ProposeLib} from "@aztec/core/libraries/rollup/ProposeLib.sol";
import {Timestamp, Slot, Epoch, TimeLib} from "@aztec/core/libraries/TimeLib.sol";
import {L1_GAS_PER_EPOCH_VERIFIED} from "@aztec/core/libraries/rollup/FeeLib.sol";
import {PriceLib, ETH_PER_FEE_ASSET_PRECISION} from "@aztec/core/libraries/compressed-data/fees/FeeConfig.sol";
import {Rollup} from "@aztec/core/Rollup.sol";
import {RollupBase, IInstance} from "./base/RollupBase.sol";
import {stdStorage, StdStorage} from "forge-std/StdStorage.sol";
import {RollupBuilder} from "./builder/RollupBuilder.sol";
import {Ownable} from "@oz/access/Ownable.sol";
import {AttestationLib, CommitteeAttestations} from "@aztec/core/libraries/rollup/AttestationLib.sol";
import {AttestationLibHelper} from "@test/helper_libraries/AttestationLibHelper.sol";

// solhint-disable comprehensive-interface

/**
 * Checkpoints are generated using the `integration_l1_publisher.test.ts` tests.
 * Main use of these test is shorter cycles when updating the decoder contract.
 */
contract RollupTest is RollupBase {
  using stdStorage for StdStorage;
  using ProposeLib for ProposeArgs;
  using TimeLib for Timestamp;
  using TimeLib for Slot;
  using TimeLib for Epoch;

  Registry internal registry;
  TestERC20 internal testERC20;
  FeeJuicePortal internal feeJuicePortal;
  RewardDistributor internal rewardDistributor;

  uint256 internal SLOT_DURATION;
  uint256 internal EPOCH_DURATION;

  constructor() {
    TimeLib.initialize(
      block.timestamp,
      TestConstants.AZTEC_SLOT_DURATION,
      TestConstants.AZTEC_EPOCH_DURATION,
      TestConstants.AZTEC_PROOF_SUBMISSION_EPOCHS,
      TestConstants.ETHEREUM_SLOT_DURATION
    );
    SLOT_DURATION = TestConstants.AZTEC_SLOT_DURATION;
    EPOCH_DURATION = TestConstants.AZTEC_EPOCH_DURATION;
  }

  /**
   * @notice  Set up the contracts needed for the tests with time aligned to the provided checkpoint name
   */
  modifier setUpFor(string memory _name) {
    {
      DecoderBase.Full memory full = load(_name);
      uint256 slotNumber = Slot.unwrap(full.checkpoint.header.slotNumber);
      uint256 initialTime = Timestamp.unwrap(full.checkpoint.header.timestamp) - slotNumber * SLOT_DURATION;
      vm.warp(initialTime);
    }

    RollupBuilder builder =
      new RollupBuilder(address(this)).setTargetCommitteeSize(0).setProvingCostPerMana(EthValue.wrap(1000));
    builder.deploy();

    testERC20 = builder.getConfig().testERC20;
    registry = builder.getConfig().registry;
    rewardDistributor = builder.getConfig().rewardDistributor;
    rollup = IInstance(address(builder.getConfig().rollup));

    inbox = Inbox(address(rollup.getInbox()));

    feeJuicePortal = FeeJuicePortal(address(rollup.getFeeAssetPortal()));

    merkleTestUtil = new MerkleTestUtil();
    _;
  }

  function warpToL2Slot(uint256 _slot) public {
    vm.warp(Timestamp.unwrap(rollup.getTimestampForSlot(Slot.wrap(_slot))));
  }

  function testPruneAfterPartial() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", 2);

    Epoch deadline = TimeLib.toDeadlineEpoch(Epoch.wrap(0));

    warpToL2Slot(Slot.unwrap(deadline.toSlots()) - 1);
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__NothingToPrune.selector));
    rollup.prune();

    _proveCheckpoints("mixed_checkpoint_", 1, 1, address(this));

    warpToL2Slot(Slot.unwrap(deadline.toSlots()));
    rollup.prune();

    assertEq(rollup.getPendingCheckpointNumber(), 1);
    assertEq(rollup.getProvenCheckpointNumber(), 1);
  }

  function testSetManaTargetIncreasing(uint256 _initialManaTarget, uint256 _newManaTarget)
    public
    setUpFor("mixed_checkpoint_1")
  {
    // we can increase the mana target
    uint256 initialManaTarget = bound(_initialManaTarget, 1, type(uint32).max / 2);
    uint256 newManaTarget = bound(_newManaTarget, initialManaTarget, type(uint32).max / 2);

    RollupBuilder builder = new RollupBuilder(address(this)).setManaTarget(initialManaTarget).deploy();

    address governance = address(builder.getConfig().governance);
    rollup = IInstance(address(builder.getConfig().rollup));

    assertEq(rollup.getManaTarget(), initialManaTarget);

    vm.expectEmit(true, true, true, true);
    emit IRollupCore.ManaTargetUpdated(newManaTarget);
    vm.prank(governance);
    rollup.updateManaTarget(newManaTarget);
    assertEq(rollup.getManaTarget(), newManaTarget);
  }

  function testSetManaTargetDecreasing(uint256 _initialManaTarget, uint256 _newManaTarget)
    public
    setUpFor("mixed_checkpoint_1")
  {
    // we cannot decrease the mana target
    uint256 initialManaTarget = bound(_initialManaTarget, 1, type(uint32).max / 2);
    uint256 newManaTarget = bound(_newManaTarget, 0, initialManaTarget - 1);

    RollupBuilder builder = new RollupBuilder(address(this)).setManaTarget(initialManaTarget).deploy();

    address governance = address(builder.getConfig().governance);
    rollup = IInstance(address(builder.getConfig().rollup));

    assertEq(rollup.getManaTarget(), initialManaTarget);

    // Cannot decrease the mana target
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidManaTarget.selector, initialManaTarget, newManaTarget));
    vm.prank(governance);
    rollup.updateManaTarget(newManaTarget);
    assertEq(rollup.getManaTarget(), initialManaTarget);
  }

  function testPrune() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);

    CheckpointLog memory checkpoint = rollup.getCheckpoint(1);
    Slot prunableAt = checkpoint.slotNumber + Epoch.wrap(2).toSlots();

    Timestamp timeOfPrune = rollup.getTimestampForSlot(prunableAt);
    vm.warp(Timestamp.unwrap(timeOfPrune));

    assertEq(rollup.getPendingCheckpointNumber(), 1, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 0, "Invalid proven checkpoint number");

    rollup.prune();
    assertEq(rollup.getPendingCheckpointNumber(), 0, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 0, "Invalid proven checkpoint number");

    // @note  We alter what slot is specified in the empty checkpoint!
    //        This means that we keep the `empty_checkpoint_1` mostly as is, but replace the slot number
    //        and timestamp as if it was created at a different point in time. This allow us to insert it
    //        as if it was the first checkpoint, even after we had originally inserted the mixed checkpoint.
    //        An example where this could happen would be if no-one could prove the mixed checkpoint.
    // @note  We prune the pending chain as part of the propose call.
    _proposeCheckpoint("empty_checkpoint_1", Slot.unwrap(prunableAt));

    assertEq(rollup.getPendingCheckpointNumber(), 1, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 0, "Invalid proven checkpoint number");
  }

  function testTimestamp() public setUpFor("mixed_checkpoint_1") {
    // Ensure that the timestamp of the current slot is never in the future.
    for (uint256 i = 0; i < 100; i++) {
      Slot slot = rollup.getCurrentSlot();
      Timestamp ts = rollup.getTimestampForSlot(slot);

      assertLe(ts, vm.getBlockTimestamp(), "Invalid timestamp");

      vm.warp(vm.getBlockTimestamp() + 12);
      vm.roll(vm.getBlockNumber() + 1);
    }
  }

  function testInvalidBlobHash() public setUpFor("mixed_checkpoint_1") {
    DecoderBase.Data memory data = load("mixed_checkpoint_1").checkpoint;

    // We set the blobHash to 1
    bytes32[] memory blobHashes = new bytes32[](1);
    blobHashes[0] = bytes32(uint256(1));
    vm.blobhashes(blobHashes);
    ProposeArgs memory args =
      ProposeArgs({header: data.header, archive: data.archive, oracleInput: OracleInput(0), bucketHint: 0});
    bytes32 realBlobHash = this.getBlobHashes(data.blobCommitments)[0];
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidBlobHash.selector, blobHashes[0], realBlobHash));
    rollup.propose(
      args,
      AttestationLibHelper.packAttestations(attestations),
      signers,
      attestationsAndSignersSignature,
      data.blobCommitments
    );
  }

  function testExtraBlobs() public skipWhenGasReport setUpFor("mixed_checkpoint_1") {
    bytes32[] memory originalBlobHashes = this.getBlobHashes(load("mixed_checkpoint_1").checkpoint.blobCommitments);

    bytes32[] memory extraBlobHashes = new bytes32[](6);
    for (uint256 i = 0; i < extraBlobHashes.length; i++) {
      extraBlobHashes[i] = bytes32(
        uint256(sha256(abi.encode("extraBlob", i))) & 0x00FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF
      ) | 0x0100000000000000000000000000000000000000000000000000000000000000;
    }

    _proposeCheckpointWithExtraBlobs("mixed_checkpoint_1", 1, 1e6, extraBlobHashes);

    assertTrue(Rollup(address(rollup)).checkBlob());
    bytes32[] memory blobs = vm.getBlobhashes();
    assertEq(blobs.length, originalBlobHashes.length + extraBlobHashes.length);
    for (uint256 i = 0; i < originalBlobHashes.length; i++) {
      assertEq(blobs[i], originalBlobHashes[i]);
    }
    for (uint256 i = 0; i < extraBlobHashes.length; i++) {
      assertEq(blobs[i + originalBlobHashes.length], extraBlobHashes[i]);
    }
  }

  function testRevertPrune() public setUpFor("mixed_checkpoint_1") {
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__NothingToPrune.selector));
    rollup.prune();

    _proposeCheckpoint("mixed_checkpoint_1", 1);

    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__NothingToPrune.selector));
    rollup.prune();
  }

  function testShouldNotBeTooEagerToPrune() public setUpFor("mixed_checkpoint_1") {
    warpToL2Slot(1);
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    // we prove epoch 0
    stdstore.enable_packed_slots()
      .target(address(rollup))
      .sig("getProvenCheckpointNumber()")
      .checked_write(rollup.getPendingCheckpointNumber());

    // jump to epoch 1
    warpToL2Slot(EPOCH_DURATION);
    _proposeCheckpoint("mixed_checkpoint_2", EPOCH_DURATION);

    // jump to epoch 2
    warpToL2Slot(EPOCH_DURATION * 2);

    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__NothingToPrune.selector));
    rollup.prune();
  }

  function testPruneDuringPropose() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);

    // the same checkpoint is proposed, with the diff in slot number.
    Epoch deadline = TimeLib.toDeadlineEpoch(Epoch.wrap(0));
    _proposeCheckpoint("mixed_checkpoint_1", Slot.unwrap(deadline.toSlots()));

    assertEq(rollup.getPendingCheckpointNumber(), 1, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 0, "Invalid proven checkpoint number");
  }

  function testNonZeroDaFee() public setUpFor("mixed_checkpoint_1") {
    DecoderBase.Full memory full = load("mixed_checkpoint_1");
    DecoderBase.Data memory data = full.checkpoint;
    ProposedHeader memory header = data.header;

    // Tweak the da fee.
    header.gasFees.feePerDaGas = 1;

    // We jump to the time of the block. (unless it is in the past)
    vm.warp(max(block.timestamp, Timestamp.unwrap(header.timestamp)));

    skipBlobCheck(address(rollup));

    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__NonZeroDaFee.selector));
    ProposeArgs memory args =
      ProposeArgs({header: header, archive: data.archive, oracleInput: OracleInput(0), bucketHint: 0});
    rollup.propose(
      args,
      AttestationLibHelper.packAttestations(attestations),
      signers,
      attestationsAndSignersSignature,
      data.blobCommitments
    );
  }

  function testInvalidL2Fee() public setUpFor("mixed_checkpoint_1") {
    DecoderBase.Full memory full = load("mixed_checkpoint_1");
    DecoderBase.Data memory data = full.checkpoint;
    ProposedHeader memory header = data.header;

    // Tweak the base fee.
    header.gasFees.feePerL2Gas = 1;

    // We jump to the time of the block. (unless it is in the past)
    vm.warp(max(vm.getBlockTimestamp(), Timestamp.unwrap(header.timestamp)));

    skipBlobCheck(address(rollup));

    uint256 expectedFee = rollup.getManaMinFeeAt(Timestamp.wrap(block.timestamp), true);

    // When not canonical, we expect the fee to be 0
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidManaMinFee.selector, expectedFee, 1));
    ProposeArgs memory args =
      ProposeArgs({header: header, archive: data.archive, oracleInput: OracleInput(0), bucketHint: 0});
    rollup.propose(
      args,
      AttestationLibHelper.packAttestations(attestations),
      signers,
      attestationsAndSignersSignature,
      data.blobCommitments
    );
  }

  function testProvingFeeUpdates() public setUpFor("mixed_checkpoint_1") {
    // We need to mint some fee asset to the portal to cover the 2M mana spent.
    deal(address(testERC20), address(feeJuicePortal), 2e6 * 1e18);

    // Checkpoint 1 uses the initial provingCostPerMana = 1000.
    _proposeCheckpoint("mixed_checkpoint_1", 1, 1e6);

    // First post-init update bypasses the cooldown; 1500 is exactly 3/2 * 1000.
    vm.prank(Ownable(address(rollup)).owner());
    rollup.setProvingCostPerMana(EthValue.wrap(1500));
    _proposeCheckpoint("mixed_checkpoint_2", 2, 1e6);

    // At this point in time, we have had different proving costs for the two checkpoints. When we prove them
    // in the same epoch, we want to see that the correct fee is taken for each checkpoint.
    _proveCheckpoints("mixed_checkpoint_", 1, 2, address(this));

    // 1e6 mana at 1000 and 1500 cost per manage multiplied by 10 for the price conversion to fee asset.
    uint256 proverFees = 1e6 * (1000 + 1500);
    // Then we also need the component that is for covering the gas
    proverFees += (Math.mulDiv(
          Math.mulDiv(
            L1_GAS_PER_EPOCH_VERIFIED,
            rollup.getL1FeesAt(rollup.getTimestampForSlot(Slot.wrap(1))).baseFee,
            rollup.getEpochDuration(),
            Math.Rounding.Ceil
          ),
          1,
          rollup.getManaTarget(),
          Math.Rounding.Ceil
        )
        * 1e6);

    proverFees += (Math.mulDiv(
          Math.mulDiv(
            L1_GAS_PER_EPOCH_VERIFIED,
            rollup.getL1FeesAt(rollup.getTimestampForSlot(Slot.wrap(2))).baseFee,
            rollup.getEpochDuration(),
            Math.Rounding.Ceil
          ),
          1,
          rollup.getManaTarget(),
          Math.Rounding.Ceil
        )
        * 1e6);
    // Convert ETH to fee asset using the price: feeAsset = eth * precision / ethPerFeeAsset
    proverFees = Math.mulDiv(
      proverFees, ETH_PER_FEE_ASSET_PRECISION, EthPerFeeAssetE12.unwrap(rollup.getEthPerFeeAsset()), Math.Rounding.Ceil
    );

    uint256 expectedProverRewards = rollup.getCheckpointReward() / 2 * 2 + proverFees;

    assertEq(rollup.getCollectiveProverRewardsForEpoch(Epoch.wrap(0)), expectedProverRewards, "invalid prover rewards");
  }

  struct TestCheckpointFeeStruct {
    EthValue provingCostPerManaInEth;
    FeeAssetValue provingCostPerManaInFeeAsset;
    uint128 minFee;
    uint256 feeAmount;
    uint256 portalBalance;
    uint256 manaUsed;
    uint256 time;
  }

  function testCheckpointFee() public setUpFor("mixed_checkpoint_1") {
    TestCheckpointFeeStruct memory interim;

    DecoderBase.Data memory data = load("mixed_checkpoint_1").checkpoint;
    ProposedHeader memory header = data.header;
    interim.portalBalance = testERC20.balanceOf(address(feeJuicePortal));
    interim.provingCostPerManaInEth = rollup.getProvingCostPerManaInEth();
    interim.provingCostPerManaInFeeAsset = rollup.getProvingCostPerManaInFeeAsset();
    interim.manaUsed = 1e6;

    // Progress time as necessary
    vm.warp(max(vm.getBlockTimestamp(), Timestamp.unwrap(header.timestamp)));

    interim.time = vm.getBlockTimestamp();

    {
      assertEq(testERC20.balanceOf(address(rollup)), 0, "invalid rollup balance");

      // We jump to the time of the block. (unless it is in the past)
      vm.warp(max(vm.getBlockTimestamp(), Timestamp.unwrap(header.timestamp)));

      uint256 coinbaseBalance = testERC20.balanceOf(header.coinbase);
      assertEq(coinbaseBalance, 0, "invalid initial coinbase balance");

      skipBlobCheck(address(rollup));
      interim.minFee = SafeCast.toUint128(rollup.getManaMinFeeAt(Timestamp.wrap(block.timestamp), true));

      header.gasFees.feePerL2Gas = interim.minFee;
      header.totalManaUsed = interim.manaUsed;

      // We mess up the fees and say that someone is paying a massive priority which surpass the amount available.
      interim.feeAmount = interim.manaUsed * interim.minFee + interim.portalBalance;
      header.accumulatedFees = interim.feeAmount;

      // Streaming Inbox: nothing is seeded here, so reference the genesis bucket (hash 0).
      header.inboxRollingHash = bytes32(0);

      // Assert that balance have NOT been increased by proposing the checkpoint
      ProposeArgs memory args =
        ProposeArgs({header: header, archive: data.archive, oracleInput: OracleInput(0), bucketHint: 0});
      rollup.propose(
        args,
        AttestationLibHelper.packAttestations(attestations),
        signers,
        attestationsAndSignersSignature,
        data.blobCommitments
      );

      proposedHeaders[1] = header;
      assertEq(testERC20.balanceOf(header.coinbase), 0, "invalid coinbase balance");
    }

    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);
    Epoch deadline = TimeLib.toDeadlineEpoch(Epoch.wrap(0));
    warpToL2Slot(Slot.unwrap(deadline.toSlots()) - 1);

    address prover = address(0x1234);

    {
      vm.expectRevert(
        abi.encodeWithSelector(
          IERC20Errors.ERC20InsufficientBalance.selector,
          address(feeJuicePortal),
          interim.portalBalance,
          interim.feeAmount
        )
      );
      _submitEpochProof(1, 1, checkpoint.archive, data.archive, data.blobInputs, data.header.outHash, prover);
    }
    assertEq(testERC20.balanceOf(header.coinbase), 0, "invalid coinbase balance");
    assertEq(rollup.getSequencerRewards(header.coinbase), 0, "invalid sequencer rewards");
    assertEq(testERC20.balanceOf(prover), 0, "invalid prover balance");
    assertEq(rollup.getCollectiveProverRewardsForEpoch(Epoch.wrap(0)), 0, "invalid prover rewards");

    {
      vm.prank(testERC20.owner());
      testERC20.mint(address(feeJuicePortal), interim.feeAmount - interim.portalBalance);

      // When the checkpoint is proven we should have received the funds
      _submitEpochProof(1, 1, checkpoint.archive, data.archive, data.blobInputs, data.header.outHash, address(42));

      {
        EthPerFeeAssetE12 price = rollup.getEthPerFeeAsset();
        uint256 provingCosts =
          Math.mulDiv(EthValue.unwrap(interim.provingCostPerManaInEth), 1e12, EthPerFeeAssetE12.unwrap(price));
        assertEq(provingCosts, FeeAssetValue.unwrap(interim.provingCostPerManaInFeeAsset), "invalid proving costs");
      }

      uint256 expectedProverReward = rollup.getCheckpointReward() / 2
        + FeeAssetValue.unwrap(interim.provingCostPerManaInFeeAsset) * interim.manaUsed;
      uint256 expectedSequencerReward = rollup.getCheckpointReward() / 2 + interim.feeAmount
        - FeeAssetValue.unwrap(interim.provingCostPerManaInFeeAsset) * interim.manaUsed;

      assertEq(rollup.getSequencerRewards(header.coinbase), expectedSequencerReward, "invalid sequencer rewards");

      Epoch epoch = rollup.getCheckpoint(1).slotNumber.epochFromSlot();

      assertEq(rollup.getCollectiveProverRewardsForEpoch(epoch), expectedProverReward, "invalid prover rewards");
    }
  }

  function testMixedCheckpoint(bool _toProve) public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);

    if (_toProve) {
      _proveCheckpoints("mixed_checkpoint_", 1, 1, address(0));
    }

    assertEq(rollup.getPendingCheckpointNumber(), 1, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), _toProve ? 1 : 0, "Invalid proven checkpoint number");
  }

  function testConsecutiveMixedCheckpoints(uint256 _checkpointsToProve) public setUpFor("mixed_checkpoint_1") {
    uint256 toProve = bound(_checkpointsToProve, 0, 2);

    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", 2);

    if (toProve > 0) {
      _proveCheckpoints("mixed_checkpoint_", 1, toProve, address(0));
    }

    assertEq(rollup.getPendingCheckpointNumber(), 2, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 0 + toProve, "Invalid proven checkpoint number");
  }

  function testSingleCheckpoint(bool _toProve) public setUpFor("single_tx_checkpoint_1") {
    _proposeCheckpoint("single_tx_checkpoint_1", 1);

    if (_toProve) {
      _proveCheckpoints("single_tx_checkpoint_", 1, 1, address(0));
    }

    assertEq(rollup.getPendingCheckpointNumber(), 1, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), _toProve ? 1 : 0, "Invalid proven checkpoint number");
  }

  function testConsecutiveSingleTxCheckpoints(uint256 _checkpointsToProve) public setUpFor("single_tx_checkpoint_1") {
    uint256 toProve = bound(_checkpointsToProve, 0, 2);

    _proposeCheckpoint("single_tx_checkpoint_1", 1);
    _proposeCheckpoint("single_tx_checkpoint_2", 2);

    if (toProve > 0) {
      _proveCheckpoints("single_tx_checkpoint_", 1, toProve, address(0));
    }

    assertEq(rollup.getPendingCheckpointNumber(), 2, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 0 + toProve, "Invalid proven checkpoint number");
  }

  function testRevertSubmittingProofForCheckpointsAcrossEpochs() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", TestConstants.AZTEC_EPOCH_DURATION + 1);

    DecoderBase.Data memory data = load("mixed_checkpoint_2").checkpoint;

    assertEq(rollup.getProvenCheckpointNumber(), 0, "Invalid initial proven checkpoint number");

    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);

    vm.expectRevert(
      abi.encodeWithSelector(Errors.Rollup__StartAndEndNotSameEpoch.selector, Epoch.wrap(0), Epoch.wrap(1))
    );

    _submitEpochProof(1, 2, checkpoint.archive, data.archive, data.blobInputs, data.header.outHash);

    assertEq(rollup.getPendingCheckpointNumber(), 2, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 0, "Invalid proven checkpoint number");
  }

  function testProveEpochWithTwoMixedCheckpoints() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", 2);

    DecoderBase.Data memory data = load("mixed_checkpoint_2").checkpoint;

    assertEq(rollup.getProvenCheckpointNumber(), 0, "Invalid initial proven checkpoint number");
    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);
    _submitEpochProof(1, 2, checkpoint.archive, data.archive, data.blobInputs, data.header.outHash);

    assertEq(rollup.getPendingCheckpointNumber(), 2, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 2, "Invalid proven checkpoint number");
  }

  function testConsecutiveMixedCheckpointsNonSequentialProof() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 200);
    _proposeCheckpoint("mixed_checkpoint_2", 201);

    // Should fail here.
    _proveCheckpointsFail(
      "mixed_checkpoint_",
      2,
      2,
      address(0),
      abi.encodeWithSelector(Errors.Rollup__StartIsNotFirstCheckpointOfEpoch.selector)
    );

    assertEq(rollup.getPendingCheckpointNumber(), 2, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 0, "Invalid proven checkpoint number");
  }

  function testEmptyCheckpoint(bool _toProve) public setUpFor("empty_checkpoint_1") {
    _proposeCheckpoint("empty_checkpoint_1", 1);

    if (_toProve) {
      _proveCheckpoints("empty_checkpoint_", 1, 1, address(0));
    }

    assertEq(rollup.getPendingCheckpointNumber(), 1, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), _toProve ? 1 : 0, "Invalid proven checkpoint number");
  }

  function testConsecutiveEmptyCheckpoints(uint256 _checkpointsToProve) public setUpFor("empty_checkpoint_1") {
    uint256 toProve = bound(_checkpointsToProve, 0, 2);
    _proposeCheckpoint("empty_checkpoint_1", 1);
    _proposeCheckpoint("empty_checkpoint_2", 2);

    if (toProve > 0) {
      _proveCheckpoints("empty_checkpoint_", 1, toProve, address(0));
    }

    assertEq(rollup.getPendingCheckpointNumber(), 2, "Invalid pending checkpoint number");
    assertEq(rollup.getProvenCheckpointNumber(), 0 + toProve, "Invalid proven checkpoint number");
  }

  function testRevertInvalidTimestamp() public setUpFor("empty_checkpoint_1") {
    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;
    ProposedHeader memory header = data.header;
    setBlobHashesOrSkipCheck(address(rollup), this.getBlobHashes(data.blobCommitments));
    bytes32 archive = data.archive;

    Timestamp realTs = header.timestamp;
    Timestamp badTs = realTs + Timestamp.wrap(1);

    vm.warp(max(block.timestamp, Timestamp.unwrap(realTs)));

    // Tweak the timestamp.
    header.timestamp = badTs;

    skipBlobCheck(address(rollup));
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidTimestamp.selector, realTs, badTs));
    ProposeArgs memory args =
      ProposeArgs({header: header, archive: archive, oracleInput: OracleInput(0), bucketHint: 0});
    rollup.propose(
      args,
      AttestationLibHelper.packAttestations(attestations),
      signers,
      attestationsAndSignersSignature,
      data.blobCommitments
    );
  }

  function testRevertInvalidCoinbase() public setUpFor("empty_checkpoint_1") {
    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;
    ProposedHeader memory header = data.header;
    bytes32 archive = data.archive;

    Timestamp realTs = header.timestamp;

    vm.warp(max(block.timestamp, Timestamp.unwrap(realTs)));

    // Tweak the coinbase.
    header.coinbase = address(0);

    bytes32[] memory blobHashes = this.getBlobHashes(data.blobCommitments);
    setBlobHashesOrSkipCheck(address(rollup), blobHashes);
    skipBlobCheck(address(rollup));
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidCoinbase.selector));
    ProposeArgs memory args =
      ProposeArgs({header: header, archive: archive, oracleInput: OracleInput(0), bucketHint: 0});
    rollup.propose(
      args,
      AttestationLibHelper.packAttestations(attestations),
      signers,
      attestationsAndSignersSignature,
      data.blobCommitments
    );
  }

  function testSubmitProofNonExistentCheckpoint() public setUpFor("empty_checkpoint_1") {
    _proposeCheckpoint("empty_checkpoint_1", 1);
    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;

    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);
    bytes32 wrong = bytes32(uint256(0xdeadbeef));
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidPreviousArchive.selector, checkpoint.archive, wrong));
    _submitEpochProof(1, 1, wrong, data.archive, data.blobInputs, data.header.outHash);
  }

  function testSubmitProofInvalidArchive() public setUpFor("empty_checkpoint_1") {
    _proposeCheckpoint("empty_checkpoint_1", 1);

    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;
    bytes32 wrongArchive = bytes32(uint256(0xdeadbeef));

    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidArchive.selector, data.archive, 0xdeadbeef));
    _submitEpochProof(1, 1, checkpoint.archive, wrongArchive, data.blobInputs, data.header.outHash);
  }

  function testSubmitProofInvalidOutHash() public setUpFor("empty_checkpoint_1") {
    _proposeCheckpoint("empty_checkpoint_1", 1);

    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;
    bytes32 wrongOutHash = bytes32(uint256(0xdeadbeef));

    // Use checkpoint 0 for the previous archive, and checkpoint 1 (the last checkpoint in the epoch) for the outHash
    // validation.
    CheckpointLog memory previousCheckpoint = rollup.getCheckpoint(0);
    CheckpointLog memory endCheckpoint = rollup.getCheckpoint(1);
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidOutHash.selector, endCheckpoint.outHash, wrongOutHash));
    _submitEpochProof(1, 1, previousCheckpoint.archive, data.archive, data.blobInputs, wrongOutHash);
  }

  // The precompile accepts any valid opening, of whatever blobs, so an opening it rejects pairs one range's D with
  // another range's E.
  function testInvalidBlobProof() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint({_name: "mixed_checkpoint_1", _slotNumber: 0});

    DecoderBase.Data memory data = load("mixed_checkpoint_1").checkpoint;
    bytes memory otherOpening = load("empty_checkpoint_1").checkpoint.blobInputs;
    bytes memory d = _slice(data.blobInputs, 0, Constants.BLS12_POINT_COMPRESSED_BYTES);
    bytes memory e =
      _slice(otherOpening, Constants.BLS12_POINT_COMPRESSED_BYTES, Constants.BLS12_POINT_COMPRESSED_BYTES);

    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidBlobProof.selector, BlobLib.calculateBlobHash(d)));
    _submitEpochProof(1, 1, checkpoint.archive, data.archive, bytes.concat(d, e), data.header.outHash);
  }

  function testRevertBlobInputsOfAnotherLength(uint256 _length) public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    DecoderBase.Data memory data = load("mixed_checkpoint_1").checkpoint;

    uint256 length = bound(_length, 0, 400);
    vm.assume(length != 2 * Constants.BLS12_POINT_COMPRESSED_BYTES);

    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);
    vm.expectRevert(
      abi.encodeWithSelector(
        Errors.Rollup__InvalidBlobInputsLength.selector, 2 * Constants.BLS12_POINT_COMPRESSED_BYTES, length
      )
    );
    _submitEpochProof(1, 1, checkpoint.archive, data.archive, new bytes(length), data.header.outHash);
  }

  function testRevertWhenVerifierRejectsTheProof() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    DecoderBase.Data memory data = load("mixed_checkpoint_1").checkpoint;

    vm.mockCall(
      address(rollup.getEpochProofVerifier()), abi.encodeWithSelector(IVerifier.verify.selector), abi.encode(false)
    );

    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);
    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__InvalidProof.selector));
    _submitEpochProof(1, 1, checkpoint.archive, data.archive, data.blobInputs, data.header.outHash);
  }

  // The verifier's only public input is the digest of the epoch program's output, and the proof reaches it unchanged.
  function testVerifierReceivesTheEpochOutputDigest() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", 2);
    DecoderBase.Data memory data = load("mixed_checkpoint_2").checkpoint;

    PublicInputArgs memory args = PublicInputArgs({
      previousArchive: rollup.getCheckpoint(0).archive,
      endArchive: data.archive,
      outHash: data.header.outHash,
      previousInboxRollingHash: 0,
      endInboxRollingHash: proposedHeaders[2].inboxRollingHash,
      proverId: address(0x1234)
    });
    ProposedHeader[] memory headers = new ProposedHeader[](2);
    headers[0] = proposedHeaders[1];
    headers[1] = proposedHeaders[2];
    bytes memory proof = hex"0123456789";

    bytes32[] memory publicInputs = new bytes32[](1);
    publicInputs[0] = rollup.getEpochOutputDigest(1, 2, args, headers, data.blobInputs);
    assertEq(publicInputs[0], _expectedDigest(1, args, headers, data.blobInputs), "digest");

    vm.expectCall(address(rollup.getEpochProofVerifier()), abi.encodeCall(IVerifier.verify, (proof, publicInputs)), 1);
    rollup.submitEpochRootProof(
      SubmitEpochRootProofArgs({
        start: 1,
        end: 2,
        args: args,
        provenCheckpointFees: new ProvenCheckpointFees[](0),
        headers: headers,
        attestations: CommitteeAttestations({signatureIndices: "", signaturesOrAddresses: ""}),
        blobInputs: data.blobInputs,
        proof: proof
      })
    );
    assertEq(rollup.getProvenCheckpointNumber(), 2, "Invalid proven checkpoint number");
  }

  // Any valid opening passes the precompile; it is the digest, and so the proof, that ties the opening to the range.
  function testOpeningOfAnotherRangeChangesTheDigest() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    DecoderBase.Data memory data = load("mixed_checkpoint_1").checkpoint;
    bytes memory otherOpening = load("mixed_checkpoint_2").checkpoint.blobInputs;
    assertNotEq(keccak256(otherOpening), keccak256(data.blobInputs), "the openings are the same");

    PublicInputArgs memory args = PublicInputArgs({
      previousArchive: rollup.getCheckpoint(0).archive,
      endArchive: data.archive,
      outHash: data.header.outHash,
      previousInboxRollingHash: 0,
      endInboxRollingHash: proposedHeaders[1].inboxRollingHash,
      proverId: address(0)
    });
    ProposedHeader[] memory headers = new ProposedHeader[](1);
    headers[0] = proposedHeaders[1];

    bytes32 digest = rollup.getEpochOutputDigest(1, 1, args, headers, data.blobInputs);
    bytes32 otherDigest = rollup.getEpochOutputDigest(1, 1, args, headers, otherOpening);
    assertNotEq(otherDigest, digest, "the digest does not depend on the opening");
    assertEq(otherDigest, _expectedDigest(1, args, headers, otherOpening), "digest");
  }

  function testNoBlob() public setUpFor("empty_checkpoint_1") {
    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;
    ProposedHeader memory header = data.header;
    bytes32 archive = data.archive;

    Timestamp realTs = header.timestamp;

    vm.warp(max(vm.getBlockTimestamp(), Timestamp.unwrap(realTs)));

    header.gasFees.feePerL2Gas = uint128(rollup.getManaMinFeeAt(Timestamp.wrap(block.timestamp), true));

    vm.expectRevert(abi.encodeWithSelector(Errors.Rollup__NoBlobsInCheckpoint.selector));
    ProposeArgs memory args =
      ProposeArgs({header: header, archive: archive, oracleInput: OracleInput(0), bucketHint: 0});
    rollup.propose(
      args,
      AttestationLibHelper.packAttestations(attestations),
      signers,
      attestationsAndSignersSignature,
      new bytes(144)
    );
  }

  function testTooManyCheckpoints() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    DecoderBase.Data memory data = load("mixed_checkpoint_1").checkpoint;

    // Set the pending checkpoint number to be Constants.MAX_CHECKPOINTS_PER_EPOCH + 2, so we don't revert early with a
    // different case
    stdstore.enable_packed_slots()
      .target(address(rollup))
      .sig("getPendingCheckpointNumber()")
      .checked_write(Constants.MAX_CHECKPOINTS_PER_EPOCH + 2);

    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);
    vm.expectRevert(
      abi.encodeWithSelector(
        Errors.Rollup__TooManyCheckpointsInEpoch.selector,
        Constants.MAX_CHECKPOINTS_PER_EPOCH,
        Constants.MAX_CHECKPOINTS_PER_EPOCH + 1
      )
    );
    _submitEpochProof(
      1, Constants.MAX_CHECKPOINTS_PER_EPOCH + 2, checkpoint.archive, data.archive, data.blobInputs, data.header.outHash
    );
  }

  function testShorterEpochProofCannotOverwriteOutHash() public setUpFor("mixed_checkpoint_1") {
    // Propose two checkpoints in epoch 0
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", 2);

    outbox = Outbox(address(rollup.getOutbox()));

    DecoderBase.Data memory checkpoint1Data = load("mixed_checkpoint_1").checkpoint;
    DecoderBase.Data memory checkpoint2Data = load("mixed_checkpoint_2").checkpoint;
    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);

    bytes32 outHash1 = checkpoint1Data.header.outHash;
    bytes32 outHash2 = checkpoint2Data.header.outHash;

    // Submit proof for checkpoints 1-2 with outHash2
    _submitEpochProof(1, 2, checkpoint.archive, checkpoint2Data.archive, checkpoint2Data.blobInputs, outHash2);

    // Verify the state after the first proof (covered 2 checkpoints → K=2).
    assertEq(rollup.getProvenCheckpointNumber(), 2, "Proven checkpoint number should be 2");
    assertEq(outbox.getRootData(Epoch.wrap(0), 2), outHash2, "Root at K=2 should be outHash2");
    assertEq(outbox.getRootData(Epoch.wrap(0), 1), bytes32(0), "Root at K=1 should be unset");

    // Attempt to submit proof for checkpoints 1-1 with outHash1 (shorter proof)
    // This should not revert, but should not update anything
    _submitEpochProof(1, 1, checkpoint.archive, checkpoint1Data.archive, checkpoint1Data.blobInputs, outHash1);

    // Verify that the proven checkpoint number did NOT regress
    assertEq(rollup.getProvenCheckpointNumber(), 2, "Proven checkpoint number should still be 2");

    // Verify that no new root was inserted (the shorter proof gate in EpochProofLib skips insert).
    assertEq(outbox.getRootData(Epoch.wrap(0), 2), outHash2, "Root at K=2 should still be outHash2");
    assertEq(outbox.getRootData(Epoch.wrap(0), 1), bytes32(0), "Root at K=1 should remain unset");
  }

  function testLongerEpochProofCanUpdateAfterShorterProof() public setUpFor("mixed_checkpoint_1") {
    // Propose two checkpoints in epoch 0
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", 2);

    outbox = Outbox(address(rollup.getOutbox()));

    DecoderBase.Data memory checkpoint1Data = load("mixed_checkpoint_1").checkpoint;
    DecoderBase.Data memory checkpoint2Data = load("mixed_checkpoint_2").checkpoint;
    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);

    bytes32 outHash1 = checkpoint1Data.header.outHash;
    bytes32 outHash2 = checkpoint2Data.header.outHash;

    // Submit proof for checkpoints 1-1 with outHash1 (shorter proof first)
    _submitEpochProof(1, 1, checkpoint.archive, checkpoint1Data.archive, checkpoint1Data.blobInputs, outHash1);

    // Verify the state after the first proof (covered 1 checkpoint → K=1).
    assertEq(rollup.getProvenCheckpointNumber(), 1, "Proven checkpoint number should be 1");
    assertEq(outbox.getRootData(Epoch.wrap(0), 1), outHash1, "Root at K=1 should be outHash1");

    // Submit proof for checkpoints 1-2 with outHash2 (longer proof)
    // This SHOULD update the proven checkpoint number and insert a new root at K=2.
    _submitEpochProof(1, 2, checkpoint.archive, checkpoint2Data.archive, checkpoint2Data.blobInputs, outHash2);

    // Verify that the proven checkpoint number progressed to 2
    assertEq(rollup.getProvenCheckpointNumber(), 2, "Proven checkpoint number should be 2");

    // The earlier root at K=1 remains addressable, and the new root sits at K=2.
    assertEq(outbox.getRootData(Epoch.wrap(0), 1), outHash1, "Root at K=1 should remain outHash1");
    assertEq(outbox.getRootData(Epoch.wrap(0), 2), outHash2, "Root at K=2 should be outHash2");
  }

  function testLongerEpochProofAllowsModifiedPreviouslyProvenHeader() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", 2);

    DecoderBase.Data memory checkpoint1Data = load("mixed_checkpoint_1").checkpoint;
    DecoderBase.Data memory checkpoint2Data = load("mixed_checkpoint_2").checkpoint;
    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);

    _submitEpochProof(
      1, 1, checkpoint.archive, checkpoint1Data.archive, checkpoint1Data.blobInputs, checkpoint1Data.header.outHash
    );

    address modifiedCoinbase = makeAddr("modifiedCoinbase");

    // even though his header was tampered with the next _submitEpochProof call will succeed (with a MockVerifier):
    // the correct header for slot 1 was correct when the previous proof was sent
    // the fact that it is now bogus does no matter because its rewards will not be processed again
    // with a RealVerifier the proof will fail because the header's hash is sent as a public input
    proposedHeaders[1].coinbase = modifiedCoinbase;

    _submitEpochProof(
      1, 2, checkpoint.archive, checkpoint2Data.archive, checkpoint2Data.blobInputs, checkpoint2Data.header.outHash
    );

    assertEq(rollup.getProvenCheckpointNumber(), 2);
    assertEq(rollup.getSequencerRewards(modifiedCoinbase), 0);
  }

  function testLongerEpochProofRejectsModifiedNewHeader() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", 2);

    DecoderBase.Data memory checkpoint1Data = load("mixed_checkpoint_1").checkpoint;
    DecoderBase.Data memory checkpoint2Data = load("mixed_checkpoint_2").checkpoint;
    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);

    _submitEpochProof(
      1, 1, checkpoint.archive, checkpoint1Data.archive, checkpoint1Data.blobInputs, checkpoint1Data.header.outHash
    );

    bytes32 expectedHeaderHash = ProposedHeaderLib.hash(proposedHeaders[2]);
    // send bogus header
    proposedHeaders[2].accumulatedFees += 1;
    bytes32 providedHeaderHash = ProposedHeaderLib.hash(proposedHeaders[2]);

    vm.expectRevert(
      abi.encodeWithSelector(Errors.Rollup__InvalidCheckpointHeader.selector, expectedHeaderHash, providedHeaderHash)
    );
    _submitEpochProof(
      1, 2, checkpoint.archive, checkpoint2Data.archive, checkpoint2Data.blobInputs, checkpoint2Data.header.outHash
    );
  }

  // The blob commitments reach the epoch program through the checkpoint header hash, whose blobsHash propose checks
  // against the published blobs; the digest commits to that stored header hash.
  function testEpochOutputDigestBindsPublishedBlobCommitment() public setUpFor("empty_checkpoint_1") {
    _proposeCheckpoint("empty_checkpoint_1", 1);
    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;
    assertEq(uint8(data.blobCommitments[0]), 1);
    bytes memory commitment = _slice(data.blobCommitments, 1, Constants.BLS12_POINT_COMPRESSED_BYTES);

    assertEq(
      proposedHeaders[1].blobsHash,
      Hash.sha256ToField(abi.encodePacked(BlobLib.calculateBlobHash(commitment))),
      "blobsHash is not the hash of the published blob's versioned hash"
    );
    assertEq(rollup.getCheckpoint(1).headerHash, ProposedHeaderLib.hash(proposedHeaders[1]), "stored header hash");

    PublicInputArgs memory args = PublicInputArgs({
      previousArchive: rollup.getCheckpoint(0).archive,
      endArchive: data.archive,
      outHash: data.header.outHash,
      previousInboxRollingHash: 0,
      endInboxRollingHash: proposedHeaders[1].inboxRollingHash,
      proverId: address(0)
    });
    ProposedHeader[] memory headers = new ProposedHeader[](1);
    headers[0] = proposedHeaders[1];
    assertEq(
      rollup.getEpochOutputDigest(1, 1, args, headers, data.blobInputs),
      _expectedDigest(1, args, headers, data.blobInputs)
    );
  }

  // getEpochOutputDigest is the view that the prover-publisher can call off-chain to validate its inputs before
  // submitting. Because each checkpoint's coinbase and fees are taken from the supplied headers, the header check
  // must run here too - not only on the submit path - so a mismatch is caught before publishing rather than reverting
  // on-chain.
  function testGetEpochOutputDigestVerifiesHeaders() public setUpFor("empty_checkpoint_1") {
    _proposeCheckpoint("empty_checkpoint_1", 1);

    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;
    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);

    PublicInputArgs memory args = PublicInputArgs({
      previousArchive: checkpoint.archive,
      endArchive: data.archive,
      outHash: data.header.outHash,
      previousInboxRollingHash: 0,
      endInboxRollingHash: proposedHeaders[1].inboxRollingHash,
      proverId: address(0)
    });

    ProposedHeader[] memory headers = new ProposedHeader[](1);
    headers[0] = proposedHeaders[1];

    // With the canonical header, the getter rebuilds the output, sourcing the coinbase and fees from the header.
    assertEq(
      rollup.getEpochOutputDigest(1, 1, args, headers, data.blobInputs),
      _expectedDigest(1, args, headers, data.blobInputs),
      "Unexpected digest"
    );

    // Tamper a fee field so the header no longer hashes to the stored value; the getter must reject it.
    bytes32 expectedHeaderHash = ProposedHeaderLib.hash(headers[0]);
    headers[0].accumulatedFees += 1;
    bytes32 providedHeaderHash = ProposedHeaderLib.hash(headers[0]);

    vm.expectRevert(
      abi.encodeWithSelector(Errors.Rollup__InvalidCheckpointHeader.selector, expectedHeaderHash, providedHeaderHash)
    );
    rollup.getEpochOutputDigest(1, 1, args, headers, data.blobInputs);
  }

  function testGetEpochOutputDigestUsesCanonicalHeaderHashes() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proposeCheckpoint("mixed_checkpoint_2", 2);

    DecoderBase.Data memory data = load("mixed_checkpoint_2").checkpoint;
    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);

    PublicInputArgs memory args = PublicInputArgs({
      previousArchive: checkpoint.archive,
      endArchive: data.archive,
      outHash: data.header.outHash,
      previousInboxRollingHash: 0,
      endInboxRollingHash: proposedHeaders[2].inboxRollingHash,
      proverId: address(0)
    });

    ProposedHeader[] memory headers = new ProposedHeader[](2);
    headers[0] = proposedHeaders[1];
    headers[1] = proposedHeaders[2];

    assertEq(rollup.getCheckpoint(1).headerHash, ProposedHeaderLib.hash(headers[0]), "Unexpected first header hash");
    assertEq(rollup.getCheckpoint(2).headerHash, ProposedHeaderLib.hash(headers[1]), "Unexpected second header hash");
    assertEq(
      rollup.getEpochOutputDigest(1, 2, args, headers, data.blobInputs),
      _expectedDigest(1, args, headers, data.blobInputs),
      "Unexpected digest"
    );
  }

  // The epoch-proof anchoring pins the rolling-hash chain start to the record written at propose for checkpoint
  // start - 1, mirroring previousArchive. A wrong previousInboxRollingHash must be rejected.
  function testGetEpochOutputDigestRejectsWrongPreviousInboxRollingHash() public setUpFor("empty_checkpoint_1") {
    _proposeCheckpoint("empty_checkpoint_1", 1);

    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;
    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);

    ProposedHeader[] memory headers = new ProposedHeader[](1);
    headers[0] = proposedHeaders[1];

    // Checkpoint 0 is genesis with a zero rolling hash, so any non-zero chain start is wrong.
    bytes32 wrongPrevious = bytes32(uint256(1));
    PublicInputArgs memory args = PublicInputArgs({
      previousArchive: checkpoint.archive,
      endArchive: data.archive,
      outHash: data.header.outHash,
      previousInboxRollingHash: wrongPrevious,
      endInboxRollingHash: proposedHeaders[1].inboxRollingHash,
      proverId: address(0)
    });

    vm.expectRevert(
      abi.encodeWithSelector(Errors.Rollup__InvalidPreviousInboxRollingHash.selector, bytes32(0), wrongPrevious)
    );
    rollup.getEpochOutputDigest(1, 1, args, headers, data.blobInputs);
  }

  // The end of the rolling-hash chain segment needs no storage comparison: the supplied value goes into the digest
  // verbatim, and the epoch program outputs the last checkpoint header's value, whose hash verifyHeaders ties to
  // storage, so a wrong end value fails proof verification. This test pins that pass-through: the wrong value must
  // land in the digest (making the proof unsatisfiable), not be silently replaced by the stored one.
  function testGetEpochOutputDigestPassesEndInboxRollingHashThrough() public setUpFor("empty_checkpoint_1") {
    _proposeCheckpoint("empty_checkpoint_1", 1);

    DecoderBase.Data memory data = load("empty_checkpoint_1").checkpoint;
    CheckpointLog memory checkpoint = rollup.getCheckpoint(0);

    ProposedHeader[] memory headers = new ProposedHeader[](1);
    headers[0] = proposedHeaders[1];

    bytes32 storedEnd = proposedHeaders[1].inboxRollingHash;
    bytes32 wrongEnd = bytes32(uint256(storedEnd) + 1);
    PublicInputArgs memory args = PublicInputArgs({
      previousArchive: checkpoint.archive,
      endArchive: data.archive,
      outHash: data.header.outHash,
      previousInboxRollingHash: 0,
      endInboxRollingHash: wrongEnd,
      proverId: address(0)
    });

    bytes32 digest = rollup.getEpochOutputDigest(1, 1, args, headers, data.blobInputs);
    assertEq(digest, _expectedDigest(1, args, headers, data.blobInputs), "supplied end rolling hash must pass through");
    args.endInboxRollingHash = storedEnd;
    assertNotEq(
      digest, rollup.getEpochOutputDigest(1, 1, args, headers, data.blobInputs), "wrong end must not be replaced"
    );
  }

  // Ring eviction is gated on proven consumption, not pending consumption: proposing records the consumed bucket
  // in the checkpoint's temp log only, and the Inbox's record moves once the epoch proof makes that checkpoint the
  // proven tip.
  function testProvenConsumedBucketAdvancesOnEpochProof() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);

    uint64 consumedBucket = inbox.getCurrentBucketSeq();
    assertGt(consumedBucket, 0, "checkpoint consumed L1 to L2 messages");
    assertEq(inbox.getProvenConsumedBucketSeq(), 0, "pending consumption does not unlock eviction");

    _proveCheckpoints("mixed_checkpoint_", 1, 1, address(this));

    assertEq(inbox.getProvenConsumedBucketSeq(), consumedBucket, "proven consumption caught up with the proposal");
    assertEq(inbox.getRingHeadroom(), INBOX_BUCKET_RING_SIZE, "the whole ring is available again");
  }

  // An epoch that consumed no messages proves with equal start and end rolling hashes, and the proven-tip advance
  // skips the Inbox write since the record could not move.
  function testEmptyInboxEpochProofSkipsInboxWrite() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    _proveCheckpoints("mixed_checkpoint_", 1, 1, address(this));
    uint64 provenConsumedBucket = inbox.getProvenConsumedBucketSeq();
    assertGt(provenConsumedBucket, 0, "the first epoch consumed L1 to L2 messages");

    // The next epoch's checkpoint references the same bucket, adding no messages.
    _proposeCheckpointWithoutInboxMessages("mixed_checkpoint_2", EPOCH_DURATION);
    assertEq(inbox.getCurrentBucketSeq(), provenConsumedBucket, "no new bucket was opened");

    vm.expectCall(address(inbox), abi.encodeWithSelector(inbox.markProvenConsumed.selector), 0);
    _proveCheckpoints("mixed_checkpoint_", 2, 2, address(this));

    assertEq(rollup.getProvenCheckpointNumber(), 2, "second epoch proven");
    assertEq(inbox.getProvenConsumedBucketSeq(), provenConsumedBucket, "record unchanged");
  }

  // A prune rewinds the pending chain along with the temp-log records of what it consumed, but the buckets that
  // chain referenced are exactly the ones the replacement chain has to re-consume, so eviction stays locked.
  function testPruneDoesNotAdvanceProvenConsumed() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    assertGt(inbox.getCurrentBucketSeq(), 0, "checkpoint consumed L1 to L2 messages");

    CheckpointLog memory checkpoint = rollup.getCheckpoint(1);
    Slot prunableAt = checkpoint.slotNumber + Epoch.wrap(2).toSlots();
    vm.warp(Timestamp.unwrap(rollup.getTimestampForSlot(prunableAt)));

    rollup.prune();

    assertEq(rollup.getPendingCheckpointNumber(), 0, "pending chain pruned");
    assertEq(inbox.getProvenConsumedBucketSeq(), 0, "a pruned chain's consumption never unlocks eviction");
  }

  // Re-proposing a checkpoint number after a prune overwrites its temp log wholesale, so proving the replacement
  // records the replacement's consumption — the pruned proposal's stale record cannot leak into the Inbox.
  function testProvenConsumedTracksReplacementChainAfterPrune() public setUpFor("mixed_checkpoint_1") {
    _proposeCheckpoint("mixed_checkpoint_1", 1);
    uint64 staleConsumedBucket = inbox.getCurrentBucketSeq();
    assertGt(staleConsumedBucket, 0, "the pruned proposal consumed L1 to L2 messages");

    CheckpointLog memory checkpoint = rollup.getCheckpoint(1);
    Slot prunableAt = checkpoint.slotNumber + Epoch.wrap(2).toSlots();
    uint256 replacementTimestamp = Timestamp.unwrap(rollup.getTimestampForSlot(prunableAt));

    // An extra message in an L1 block before the replacement's slot opens one more bucket, so the replacement
    // proposal consumes one bucket further than the pruned one did and the two temp-log records differ.
    vm.warp(replacementTimestamp - 12);
    vm.roll(block.number + 1);
    bytes32[] memory contents = new bytes32[](1);
    contents[0] = bytes32(uint256(0x1234));
    _populateInbox(address(this), bytes32(uint256(0x5678)), contents);
    uint64 replacementConsumedBucket = inbox.getCurrentBucketSeq();
    assertEq(replacementConsumedBucket, staleConsumedBucket + 1, "the extra message opened one more bucket");

    // The propose call prunes the stale chain and installs checkpoint 1 from the empty fixture, referencing the
    // newest bucket.
    _proposeCheckpoint("empty_checkpoint_1", Slot.unwrap(prunableAt));
    assertEq(rollup.getPendingCheckpointNumber(), 1, "replacement chain proposed");

    _proveCheckpoints("empty_checkpoint_", 1, 1, address(this));

    assertEq(rollup.getProvenCheckpointNumber(), 1, "replacement checkpoint proven");
    assertEq(
      inbox.getProvenConsumedBucketSeq(),
      replacementConsumedBucket,
      "the replacement's consumption is recorded, not the pruned proposal's"
    );
  }

  function _submitEpochProof(
    uint256 _start,
    uint256 _end,
    bytes32 _prevArchive,
    bytes32 _archive,
    bytes memory _blobInputs,
    bytes32 _outHash
  ) internal {
    _submitEpochProof(_start, _end, _prevArchive, _archive, _blobInputs, _outHash, address(0));
  }

  function _submitEpochProof(
    uint256 _start,
    uint256 _end,
    bytes32 _prevArchive,
    bytes32 _archive,
    bytes memory _blobInputs,
    bytes32 _outHash,
    address _prover
  ) internal {
    PublicInputArgs memory args = PublicInputArgs({
      previousArchive: _prevArchive,
      endArchive: _archive,
      outHash: _outHash,
      previousInboxRollingHash: 0,
      endInboxRollingHash: proposedHeaders[_end].inboxRollingHash,
      proverId: _prover
    });

    uint256 size = _end - _start + 1;
    ProposedHeader[] memory headers = new ProposedHeader[](size);
    for (uint256 i = 0; i < size; i++) {
      headers[i] = proposedHeaders[_start + i];
    }

    rollup.submitEpochRootProof(
      SubmitEpochRootProofArgs({
        start: _start,
        end: _end,
        args: args,
        provenCheckpointFees: new ProvenCheckpointFees[](0),
        headers: headers,
        attestations: CommitteeAttestations({signatureIndices: "", signaturesOrAddresses: ""}),
        blobInputs: _blobInputs,
        proof: ""
      })
    );
  }

  /**
   * @dev The digest of the epoch program's output for a range whose headers are all supplied, assembled from the
   *      rollup's getters and storage rather than by the rollup.
   */
  function _expectedDigest(
    uint256 _start,
    PublicInputArgs memory _args,
    ProposedHeader[] memory _headers,
    bytes memory _blobInputs
  ) internal view returns (bytes32) {
    bytes32[] memory headerHashes = new bytes32[](_headers.length);
    ProvenCheckpointFees[] memory fees = new ProvenCheckpointFees[](_headers.length);
    for (uint256 i = 0; i < _headers.length; i++) {
      headerHashes[i] = rollup.getCheckpoint(_start + i).headerHash;
      fees[i] = ProvenCheckpointFees({coinbase: _headers[i].coinbase, accumulatedFees: _headers[i].accumulatedFees});
    }
    return EpochProofLib.computeEpochOutputDigest(
      EpochOutput({
        chainId: block.chainid,
        version: rollup.getVersion(),
        vkTreeRoot: rollup.getVkTreeRoot(),
        protocolContractsHash: rollup.getProtocolContractsHash(),
        proverId: _args.proverId,
        previousArchive: _args.previousArchive,
        endArchive: _args.endArchive,
        checkpointHeaderHashes: headerHashes,
        fees: fees,
        outHash: _args.outHash,
        previousInboxRollingHash: _args.previousInboxRollingHash,
        endInboxRollingHash: _args.endInboxRollingHash,
        blobInputs: _blobInputs
      })
    );
  }

  function _slice(bytes memory _data, uint256 _start, uint256 _length) internal pure returns (bytes memory slice) {
    slice = new bytes(_length);
    for (uint256 i = 0; i < _length; i++) {
      slice[i] = _data[_start + i];
    }
  }
}

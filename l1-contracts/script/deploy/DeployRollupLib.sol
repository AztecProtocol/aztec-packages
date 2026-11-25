// SPDX-License-Identifier: Apache-2.0
// Copyright 2024 Aztec Labs.
// solhint-disable imports-order, max-states-count, gas-small-strings, comprehensive-interface
pragma solidity >=0.8.27;

import {Vm} from "forge-std/Vm.sol";

import {IERC20} from "@oz/token/ERC20/IERC20.sol";
import {Ownable} from "@oz/access/Ownable.sol";

import {GenesisState, RollupConfigInput} from "@aztec/core/interfaces/IRollup.sol";
import {IVerifier} from "@aztec/core/interfaces/IVerifier.sol";
import {Rollup} from "@aztec/core/Rollup.sol";

import {Governance} from "@aztec/governance/Governance.sol";
import {GSE} from "@aztec/governance/GSE.sol";
import {IRewardDistributor} from "@aztec/governance/interfaces/IRewardDistributor.sol";
import {Registry} from "@aztec/governance/Registry.sol";

import {IPilfflonkVerifier} from "@aztec/core/interfaces/IPilfflonkVerifier.sol";
import {ZiskEpochVerifier} from "@aztec/core/verifiers/ZiskEpochVerifier.sol";
import {PilfflonkVerifier} from "@aztec/vendor/zisk/blake3/PilfflonkVerifier.sol";

import {MockVerifier} from "@aztec/mock/MockVerifier.sol";
import {MultiAdder, CheatDepositArgs} from "@aztec/mock/MultiAdder.sol";
import {TestERC20} from "@aztec/mock/TestERC20.sol";

import {IRollupConfiguration} from "./RollupConfiguration.sol";

/// @notice Input addresses required for rollup deployment (existing L1 infrastructure)
struct RollupAddressInput {
  address deployer;
  Registry registry;
  GSE gse;
  Governance governance;
  IERC20 feeAsset;
  IERC20 stakingAsset;
  IRewardDistributor rewardDistributor;
}

/// @notice Output addresses from rollup deployment (newly deployed contracts)
struct RollupAddressOutput {
  Rollup rollup;
  IVerifier verifier;
}

/// @title DeployRollupLib
/// @author Aztec Labs
/// @notice Library for deploying rollup contracts. Used by DeployAztecL1Contracts and DeployRollupForUpgrade.
/// @dev Serves the env-driven deployer for tests, the spartan/CLI tooling and testnets. Mainnet rollup
/// versions are deployed by bespoke pinned `DeployRollupForUpgradeV<N>.s.sol` scripts that construct the
/// rollup directly with hard-coded configuration. Examples:
///   - v5: `DeployRollupForUpgradeV5.s.sol` on the `v5-next` branch
///   - v6: `DeployRollupForUpgradeV6.s.sol`
/// The `IRollupConfiguration` values honoured here describe a test network, not mainnet.
library DeployRollupLib {
  function deployRollup(RollupAddressInput memory input, IRollupConfiguration config)
    internal
    returns (RollupAddressOutput memory output)
  {
    output.verifier = deployVerifier(config);
    output.rollup = _deployRollupContract(input, output.verifier, config);
    _maybeMintInitialFeeAsset(input, output.rollup, config);
    _maybeRegisterRollup(input, output.rollup);
    _maybeAddInitialValidators(input, output.rollup, config);
    _transferOwnership(input, output.rollup);
  }

  function writeRollupAddressesToJson(Vm vm, string memory jsonKey, RollupAddressOutput memory output)
    internal
    returns (string memory)
  {
    vm.serializeAddress(jsonKey, "rollupAddress", address(output.rollup));
    vm.serializeAddress(jsonKey, "verifierAddress", address(output.verifier));
    vm.serializeAddress(jsonKey, "inboxAddress", address(output.rollup.getInbox()));
    vm.serializeAddress(jsonKey, "outboxAddress", address(output.rollup.getOutbox()));
    vm.serializeAddress(jsonKey, "feeJuicePortalAddress", address(output.rollup.getFeeAssetPortal()));
    return vm.serializeUint(jsonKey, "rollupVersion", output.rollup.getVersion());
  }

  /// @notice Deploys the epoch verifier: ZisK's pilfflonk verifier behind `ZiskEpochVerifier` with the configured
  ///         keys, or the mock verifier when the configuration asks for it. A real verifier never falls back to the
  /// mock.
  function deployVerifier(IRollupConfiguration config) internal returns (IVerifier) {
    if (!config.useRealVerifier()) {
      return new MockVerifier(); // aka MonkVerifier
    }
    bytes32 programVK = config.getZiskProgramVK();
    bytes32 rootCVadcopFinal = config.getZiskRootCVadcopFinal();
    require(programVK != bytes32(0), "DeployRollupLib: the ZisK program key is zero");
    require(rootCVadcopFinal != bytes32(0), "DeployRollupLib: the ZisK aggregation key is zero");
    PilfflonkVerifier pilfflonkVerifier = new PilfflonkVerifier();
    return new ZiskEpochVerifier(IPilfflonkVerifier(address(pilfflonkVerifier)), programVK, rootCVadcopFinal);
  }

  function _deployRollupContract(RollupAddressInput memory input, IVerifier verifier, IRollupConfiguration config)
    private
    returns (Rollup)
  {
    GenesisState memory genesisState = config.getGenesisState();
    RollupConfigInput memory rollupConfigInput =
      config.getRollupConfiguration(IRewardDistributor(address(input.rewardDistributor)));
    validateRollupConfig(input, rollupConfigInput);

    return new Rollup(
      input.feeAsset, input.stakingAsset, input.gse, verifier, input.deployer, genesisState, rollupConfigInput
    );
  }

  /// @notice Reject configuration the Rollup constructor accepts but that leaves the deployed instance unusable.
  /// @dev Every value here is fixed at construction, so a bad one can only be corrected by redeploying. A zero
  ///      `targetCommitteeSize` is not rejected: `ValidatorSelectionLib` treats it as "no committee", which local
  ///      networks and end-to-end tests rely on. An epoch longer than `MAX_CHECKPOINTS_PER_EPOCH` is not rejected
  ///      either: end-to-end tests use long epochs to keep a run inside epoch 0.
  function validateRollupConfig(RollupAddressInput memory input, RollupConfigInput memory config) internal view {
    require(config.ethereumSlotDuration > 0, "DeployRollupLib: ethereumSlotDuration is zero");
    require(config.aztecSlotDuration > 0, "DeployRollupLib: aztecSlotDuration is zero");
    require(config.aztecEpochDuration > 0, "DeployRollupLib: aztecEpochDuration is zero");
    // TimeLib multiplies the two uint32 durations without widening.
    uint256 epochDurationSeconds = config.aztecSlotDuration * config.aztecEpochDuration;
    require(epochDurationSeconds <= type(uint32).max, "DeployRollupLib: epoch duration in seconds overflows uint32");
    require(config.exitDelaySeconds > 0, "DeployRollupLib: exitDelaySeconds is zero");
    // A zero RANDAO lag samples the same epoch it seeds, and the sample-time subtraction is done in uint32.
    require(config.lagInEpochsForRandao >= 1, "DeployRollupLib: lagInEpochsForRandao is zero");
    require(
      config.lagInEpochsForValidatorSet >= config.lagInEpochsForRandao,
      "DeployRollupLib: lagInEpochsForValidatorSet below lagInEpochsForRandao"
    );
    require(
      config.lagInEpochsForValidatorSet * epochDurationSeconds <= type(uint32).max,
      "DeployRollupLib: lag in seconds overflows uint32"
    );
    // SlashingProposer encodes each amount as uint96 when it builds a payload.
    for (uint256 i = 0; i < config.slashAmounts.length; i++) {
      require(config.slashAmounts[i] <= type(uint96).max, "DeployRollupLib: slash amount exceeds uint96");
    }
    require(address(config.rewardConfig.rewardDistributor) != address(0), "DeployRollupLib: rewardDistributor is zero");
    // The GSE only accounts stake in its own asset.
    require(
      address(input.stakingAsset) == address(input.gse.ASSET()), "DeployRollupLib: stakingAsset is not GSE.ASSET()"
    );
  }

  function _maybeMintInitialFeeAsset(RollupAddressInput memory input, Rollup rollup, IRollupConfiguration config)
    private
  {
    // Mints block rewards for 10000 blocks to the rewardDistributor contract
    uint256 initialFeeAssetAmount = config.getFeeJuicePortalInitialBalance();
    if (initialFeeAssetAmount > 0) {
      // NOTE(AD): This hack is needed for tests where the fee asset is a non-mintable token.
      try Ownable(address(input.feeAsset)).owner() returns (address owner) {
        if (owner == input.deployer) {
          address feeAssetPortal = address(rollup.getFeeAssetPortal());
          TestERC20(address(input.feeAsset)).mint(feeAssetPortal, initialFeeAssetAmount);
        }
      } catch {
        // Ignore if fee asset is not mintable or ownable
      }
    }
  }

  function _maybeRegisterRollup(RollupAddressInput memory input, Rollup rollup) private {
    if (input.registry.owner() == input.deployer) {
      input.registry.addRollup(rollup);
    }
    if (input.gse.owner() == input.deployer) {
      input.gse.addRollup(address(rollup));
    }
  }

  function _maybeAddInitialValidators(RollupAddressInput memory input, Rollup rollup, IRollupConfiguration config)
    private
  {
    CheatDepositArgs[] memory initialValidators = config.parseValidators();
    if (initialValidators.length == 0) {
      return;
    }

    MultiAdder multiAdder = new MultiAdder(address(rollup), input.deployer);

    uint256 activationThreshold = rollup.getActivationThreshold();
    uint256 stakeNeeded = activationThreshold * initialValidators.length;
    TestERC20(address(input.stakingAsset)).mint(address(multiAdder), stakeNeeded);

    // Keeps each `addValidators` transaction under the per-transaction gas cap under the Glamsterdam gas schedule.
    uint256 chunkSize = 8;
    for (uint256 i = 0; i < initialValidators.length; i += chunkSize) {
      uint256 end = i + chunkSize > initialValidators.length ? initialValidators.length : i + chunkSize;
      uint256 chunkLen = end - i;

      CheatDepositArgs[] memory chunk = new CheatDepositArgs[](chunkLen);
      for (uint256 j = 0; j < chunkLen; ++j) {
        chunk[j] = initialValidators[i + j];
      }

      multiAdder.addValidators(chunk, 0);
    }
    // The queued validators are activated by `FlushEntryQueue.s.sol`, which `scripts/forge_broadcast.js` runs as a
    // separate broadcast once this one has landed. Flushing inside this broadcast would have its gas limit sized
    // from the simulated gas used, which is below the floor `flushEntryQueue` requires for a flush of a few entries.
  }

  function _transferOwnership(RollupAddressInput memory input, Rollup rollup) private {
    if (rollup.owner() == input.deployer) {
      rollup.transferOwnership(address(input.governance));
    }
  }
}

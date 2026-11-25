// SPDX-License-Identifier: Apache-2.0
// Copyright 2024 Aztec Labs.
pragma solidity >=0.8.27;

import {Test} from "forge-std/Test.sol";
import {stdJson} from "forge-std/StdJson.sol";
import {BN254Lib, G1Point, G2Point} from "@aztec/shared/libraries/BN254Lib.sol";
import {CheatDepositArgs} from "@aztec/mock/MultiAdder.sol";
import {IRewardDistributor} from "@aztec/governance/interfaces/IRewardDistributor.sol";
import {IBoosterCore} from "@aztec/core/reward-boost/RewardBooster.sol";
import {EthValue, EthPerFeeAssetE12} from "@aztec/core/libraries/rollup/FeeLib.sol";
import {GenesisState, RollupConfigInput} from "@aztec/core/interfaces/IRollup.sol";
import {RewardBoostConfig} from "@aztec/core/reward-boost/RewardBooster.sol";
import {StakingQueueConfig} from "@aztec/core/libraries/compressed-data/StakingQueueConfig.sol";
import {RewardConfig, Bps} from "@aztec/core/libraries/rollup/RewardLib.sol";

interface IRollupConfiguration {
  function loadConfig() external;
  function useRealVerifier() external view returns (bool);
  function getZiskProgramVK() external view returns (bytes32);
  function getZiskRootCVadcopFinal() external view returns (bytes32);
  function getFeeJuicePortalInitialBalance() external view returns (uint256);
  function getGenesisState() external view returns (GenesisState memory);
  function getRewardConfiguration(IRewardDistributor rewardDistributor) external view returns (RewardConfig memory);
  function getRewardBoostConfiguration() external pure returns (RewardBoostConfig memory);
  function getStakingQueueConfiguration() external view returns (StakingQueueConfig memory);
  function getRollupConfiguration(IRewardDistributor rewardDistributor) external view returns (RollupConfigInput memory);
  function parseValidators() external view returns (CheatDepositArgs[] memory);
}

/// @title RollupConfiguration
/// @author Aztec Labs
/// @notice Reads rollup deployment configuration from environment variables for the env-driven deployer
/// used by tests, the spartan/CLI tooling and testnets (`DeployAztecL1Contracts`, `DeployRollupForUpgrade`).
/// @dev Mainnet rollup versions are deployed by bespoke pinned `DeployRollupForUpgradeV<N>.s.sol` scripts
/// that hard-code their configuration instead of reading it here. Examples:
///   - v5: `DeployRollupForUpgradeV5.s.sol` on the `v5-next` branch
///   - v6: `DeployRollupForUpgradeV6.s.sol`
/// The environment variables read below describe a test network, not mainnet.
contract RollupConfiguration is IRollupConfiguration, Test {
  using stdJson for string;

  // Storage for loaded config
  string public networkName;
  string internal validatorsJson;

  function loadConfig() external {
    networkName = vm.envOr("NETWORK", string("local"));
    validatorsJson = vm.envOr("INITIAL_VALIDATORS", string("[]"));

    _requireNetworkMatchesChain(networkName, block.chainid);
  }

  /// @dev NETWORK selects the contract defaults and the chain id selects RPC and keys; a mismatch means one of
  ///      them points at the wrong network.
  function _requireNetworkMatchesChain(string memory _networkName, uint256 _chainId) internal pure {
    bool isMainnetName = keccak256(bytes(_networkName)) == keccak256("mainnet");
    require(!isMainnetName || _chainId == 1, "RollupConfiguration: NETWORK=mainnet requires chain id 1");
    require(_chainId != 1 || isMainnetName, "RollupConfiguration: chain id 1 requires NETWORK=mainnet");
  }

  /// @notice The key of the final aggregation circuit of the ZisK release the vendored pilfflonk verifier belongs to.
  bytes32 public constant ZISK_RELEASE_ROOT_C_VADCOP_FINAL =
    0xedf3a1f810d95764e99c0db7affc52918f3bbc7444f222891d1675897a63cb2d;

  /// @dev A stub verifier accepts any proof, so it must be requested explicitly with REAL_VERIFIER=false.
  function useRealVerifier() external view virtual returns (bool) {
    return vm.envOr("REAL_VERIFIER", true);
  }

  /// @notice The ROM Merkle root of the epoch program's ELF, four 64-bit words big-endian (the `programVK` of the
  ///         zisk-runpod bundle's `elf/chonk-epoch-default.vk.json`). It changes with every change of the ELF, so
  ///         there is no default: a real verifier without it would reject every proof.
  function getZiskProgramVK() external view virtual returns (bytes32) {
    bytes32 programVK = vm.envOr("ZISK_PROGRAM_VK", bytes32(0));
    require(programVK != bytes32(0), "RollupConfiguration: ZISK_PROGRAM_VK is unset");
    return programVK;
  }

  /// @notice The release's final aggregation key, unless ZISK_ROOT_C_VADCOP_FINAL overrides it.
  function getZiskRootCVadcopFinal() external view virtual returns (bytes32) {
    return vm.envOr("ZISK_ROOT_C_VADCOP_FINAL", ZISK_RELEASE_ROOT_C_VADCOP_FINAL);
  }

  function getFeeJuicePortalInitialBalance() external view returns (uint256) {
    return vm.envOr("FEE_JUICE_PORTAL_INITIAL_BALANCE", uint256(0));
  }

  /// @dev The genesis roots are immutable once the rollup is constructed and a zero root cannot match any node's
  ///      view of the chain, so each one must be supplied explicitly.
  function getGenesisState() external view returns (GenesisState memory) {
    GenesisState memory genesisState = GenesisState({
      vkTreeRoot: bytes32(vm.envOr("VK_TREE_ROOT", uint256(0))),
      protocolContractsHash: bytes32(vm.envOr("PROTOCOL_CONTRACTS_HASH", uint256(0))),
      genesisArchiveRoot: bytes32(vm.envOr("GENESIS_ARCHIVE_ROOT", uint256(0)))
    });
    _requireGenesisState(genesisState);
    return genesisState;
  }

  function _requireGenesisState(GenesisState memory _genesisState) internal pure {
    require(_genesisState.vkTreeRoot != bytes32(0), "RollupConfiguration: VK_TREE_ROOT is unset");
    require(_genesisState.protocolContractsHash != bytes32(0), "RollupConfiguration: PROTOCOL_CONTRACTS_HASH is unset");
    require(_genesisState.genesisArchiveRoot != bytes32(0), "RollupConfiguration: GENESIS_ARCHIVE_ROOT is unset");
  }

  function getRewardConfiguration(IRewardDistributor _rewardDistributor) external pure returns (RewardConfig memory) {
    uint16 sequencerBps;
    uint96 checkpointReward;
    sequencerBps = 7000;
    checkpointReward = 500e18;

    return RewardConfig({
      rewardDistributor: _rewardDistributor,
      sequencerBps: Bps.wrap(sequencerBps),
      // NOTE(AD): This matches the previous iteration of deployments that were in typescript. We always deploys a new
      // reward booster.
      booster: IBoosterCore(address(0)),
      checkpointReward: checkpointReward
    });
  }

  function getRewardBoostConfiguration() external pure returns (RewardBoostConfig memory) {
    // AZIP-5: https://github.com/AztecProtocol/governance/pull/14
    return RewardBoostConfig({increment: 101_400, maxScore: 367_500, a: 250_000, minimum: 10_000, k: 1_000_000});
  }

  function getStakingQueueConfiguration() external view returns (StakingQueueConfig memory) {
    return StakingQueueConfig({
      bootstrapValidatorSetSize: vm.envUint("AZTEC_ENTRY_QUEUE_BOOTSTRAP_VALIDATOR_SET_SIZE"),
      bootstrapFlushSize: vm.envUint("AZTEC_ENTRY_QUEUE_BOOTSTRAP_FLUSH_SIZE"),
      normalFlushSizeMin: vm.envUint("AZTEC_ENTRY_QUEUE_FLUSH_SIZE_MIN"),
      normalFlushSizeQuotient: vm.envUint("AZTEC_ENTRY_QUEUE_FLUSH_SIZE_QUOTIENT"),
      maxQueueFlushSize: vm.envUint("AZTEC_ENTRY_QUEUE_MAX_FLUSH_SIZE")
    });
  }

  function getRollupConfiguration(IRewardDistributor _rewardDistributor)
    public
    view
    returns (RollupConfigInput memory)
  {
    RollupConfigInput memory config = _getBaseRollupConfiguration();
    config.rewardConfig = this.getRewardConfiguration(_rewardDistributor);
    config.rewardBoostConfig = this.getRewardBoostConfiguration();
    config.stakingQueueConfig = this.getStakingQueueConfiguration();

    // Compute version as first 4 bytes of hash(abi.encode(config, genesisState))
    config.version = _computeConfigVersion(config, this.getGenesisState());

    return config;
  }

  function _getBaseRollupConfiguration() private view returns (RollupConfigInput memory config) {
    uint256 aztecEpochDuration = vm.envUint("AZTEC_EPOCH_DURATION");
    uint256 slashingRoundSize = vm.envUint("AZTEC_SLASHING_ROUND_SIZE_IN_EPOCHS") * aztecEpochDuration;

    config.ethereumSlotDuration = vm.envUint("ETHEREUM_SLOT_DURATION");
    config.aztecSlotDuration = vm.envUint("AZTEC_SLOT_DURATION");
    config.aztecEpochDuration = aztecEpochDuration;
    config.targetCommitteeSize = vm.envUint("AZTEC_TARGET_COMMITTEE_SIZE");
    config.lagInEpochsForValidatorSet = vm.envUint("AZTEC_LAG_IN_EPOCHS_FOR_VALIDATOR_SET");
    config.lagInEpochsForRandao = vm.envUint("AZTEC_LAG_IN_EPOCHS_FOR_RANDAO");
    config.aztecProofSubmissionEpochs = vm.envUint("AZTEC_PROOF_SUBMISSION_EPOCHS");
    config.localEjectionThreshold = vm.envUint("AZTEC_LOCAL_EJECTION_THRESHOLD");
    config.slashingQuorum = vm.envOr("AZTEC_SLASHING_QUORUM", slashingRoundSize / 2 + 1);
    config.slashingRoundSize = slashingRoundSize;
    config.slashingLifetimeInRounds = vm.envUint("AZTEC_SLASHING_LIFETIME_IN_ROUNDS");
    config.slashingExecutionDelayInRounds = vm.envUint("AZTEC_SLASHING_EXECUTION_DELAY_IN_ROUNDS");
    config.slashAmounts = _getSlashAmounts();
    config.slashingOffsetInRounds = _getSlashingOffset();
    config.slasherEnabled = vm.envBool("AZTEC_SLASHER_ENABLED");
    config.slashingVetoer = vm.envAddress("AZTEC_SLASHING_VETOER");
    config.slashingDisableDuration = vm.envUint("AZTEC_SLASHING_DISABLE_DURATION");
    config.manaTarget = vm.envUint("AZTEC_MANA_TARGET");
    config.exitDelaySeconds = vm.envUint("AZTEC_EXIT_DELAY_SECONDS");
    config.version = 0; // Computed below
    config.provingCostPerMana = EthValue.wrap(vm.envUint("AZTEC_PROVING_COST_PER_MANA"));
    config.initialEthPerFeeAsset = EthPerFeeAssetE12.wrap(vm.envUint("AZTEC_INITIAL_ETH_PER_FEE_ASSET"));
    config.sequencerRewardCalculator = _getSequencerRewardCalculator("AZTEC_SEQUENCER_REWARD_CALCULATOR");
  }

  /// @dev Optional: deployers that do not pass it get no calculator, so every checkpoint receives the default reward.
  function _getSequencerRewardCalculator(string memory _envName) internal view returns (address) {
    return vm.envOr(_envName, address(0));
  }

  /// @notice Compute rollup config version by hashing config + genesis state
  /// @dev Version is the first 4 bytes (uint32) of keccak256(abi.encode(rollupConfig, genesisState))
  ///      This DOES NOT match the TS implementation: keccak256(jsonStringify({rollupConfigArgs, genesisStateArgs}))
  function _computeConfigVersion(RollupConfigInput memory _config, GenesisState memory _genesisState)
    private
    pure
    returns (uint32)
  {
    bytes32 hash = keccak256(abi.encode(_config, _genesisState));
    // Extract first 4 bytes as uint32 (big-endian)
    // Casting to bytes4 is intentional because the config version is defined as the first 4 bytes of the hash.
    // forge-lint: disable-next-line(unsafe-typecast)
    return uint32(bytes4(hash));
  }

  function _getSlashingOffset() private view returns (uint256) {
    return vm.envUint("AZTEC_SLASHING_OFFSET_IN_ROUNDS");
  }

  function _getSlashAmounts() private view returns (uint256[3] memory) {
    return [
      vm.envUint("AZTEC_SLASH_AMOUNT_SMALL"),
      vm.envUint("AZTEC_SLASH_AMOUNT_MEDIUM"),
      vm.envUint("AZTEC_SLASH_AMOUNT_LARGE")
    ];
  }

  function parseValidators() external view returns (CheatDepositArgs[] memory) {
    uint256 count = _countValidators();
    if (count == 0) {
      return new CheatDepositArgs[](0);
    }

    CheatDepositArgs[] memory validators = new CheatDepositArgs[](count);
    for (uint256 i = 0; i < count; i++) {
      validators[i] = _parseValidator(i);
    }
    return validators;
  }

  // ============ Validator Parsing (from INITIAL_VALIDATORS env var JSON) ============
  // TODO(AD): Is there anything less clumsy possible here?
  // TODO(AD): but test-only code...
  function _countValidators() private view returns (uint256 count) {
    while (validatorsJson.keyExists(string.concat("[", vm.toString(count), "]"))) {
      count++;
    }
  }

  function _parseValidator(uint256 i) private view returns (CheatDepositArgs memory) {
    string memory basePath = string.concat("[", vm.toString(i), "]");
    (G1Point memory pubKeyG1, G1Point memory pop) = _computeG1Points(basePath);

    return CheatDepositArgs({
      attester: validatorsJson.readAddress(string.concat(basePath, ".attester")),
      withdrawer: validatorsJson.readAddress(string.concat(basePath, ".withdrawer")),
      publicKeyInG2: _parseG2Point(basePath),
      publicKeyInG1: pubKeyG1,
      proofOfPossession: pop
    });
  }

  function _computeG1Points(string memory basePath) private view returns (G1Point memory, G1Point memory) {
    uint256 privateKey = validatorsJson.readUint(string.concat(basePath, ".privateKey"));
    G1Point memory pubKeyG1 = BN254Lib.g1Mul(BN254Lib.g1Generator(), privateKey);
    G1Point memory pop = BN254Lib.g1Mul(BN254Lib.g1ToDigestPoint(pubKeyG1), privateKey);
    return (pubKeyG1, pop);
  }

  function _parseG2Point(string memory basePath) private view returns (G2Point memory) {
    return G2Point({
      x0: validatorsJson.readUint(string.concat(basePath, ".publicKeyInG2.x0")),
      x1: validatorsJson.readUint(string.concat(basePath, ".publicKeyInG2.x1")),
      y0: validatorsJson.readUint(string.concat(basePath, ".publicKeyInG2.y0")),
      y1: validatorsJson.readUint(string.concat(basePath, ".publicKeyInG2.y1"))
    });
  }
}

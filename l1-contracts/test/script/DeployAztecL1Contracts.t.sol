// SPDX-License-Identifier: Apache-2.0
// Copyright 2024 Aztec Labs.
pragma solidity >=0.8.27;

import {Test} from "forge-std/Test.sol";
import {stdJson} from "forge-std/StdJson.sol";

import {IPilfflonkVerifier} from "@aztec/core/interfaces/IPilfflonkVerifier.sol";
import {ZiskEpochVerifier} from "@aztec/core/verifiers/ZiskEpochVerifier.sol";
import {IVerifier} from "@aztec/core/interfaces/IVerifier.sol";
import {MockVerifier} from "@aztec/mock/MockVerifier.sol";
import {DeployAztecL1Contracts} from "../../script/deploy/DeployAztecL1Contracts.s.sol";
import {DeploymentConfiguration, IDeploymentConfiguration} from "../../script/deploy/DeploymentConfiguration.sol";
import {IRollupConfiguration, RollupConfiguration} from "../../script/deploy/RollupConfiguration.sol";

contract RollupConfigurationHarness is RollupConfiguration {
  function getSequencerRewardCalculator(string memory _envName) external view returns (address) {
    return _getSequencerRewardCalculator(_envName);
  }
}

/// @dev The verifier settings of a configuration, fixed in the test instead of read from the process-wide environment,
///      which concurrent tests share.
contract FixedVerifierConfiguration is RollupConfiguration {
  bool internal immutable REAL;
  bytes32 internal immutable PROGRAM_VK;
  bytes32 internal immutable ROOT_C;

  constructor(bool _real, bytes32 _programVK, bytes32 _rootC) {
    REAL = _real;
    PROGRAM_VK = _programVK;
    ROOT_C = _rootC;
  }

  function useRealVerifier() external view override returns (bool) {
    return REAL;
  }

  function getZiskProgramVK() external view override returns (bytes32) {
    return PROGRAM_VK;
  }

  function getZiskRootCVadcopFinal() external view override returns (bytes32) {
    return ROOT_C;
  }
}

contract RealVerifierFromEnvironment is RollupConfiguration {
  function useRealVerifier() external pure override returns (bool) {
    return true;
  }
}

contract DeploymentConfigurationWithRollup is DeploymentConfiguration {
  constructor(IRollupConfiguration _rollupConfig) {
    networkName = "local";
    rollupConfig = _rollupConfig;
    rollupConfig.loadConfig();
  }
}

contract DeployAztecL1ContractsWithConfig is DeployAztecL1Contracts {
  function runWith(IDeploymentConfiguration _config) external {
    config = _config;
    deployer = msg.sender;
    vm.startBroadcast(deployer);
    _deploy();
    vm.stopBroadcast();
  }
}

contract DeployAztecL1ContractsTest is Test {
  using stdJson for string;

  modifier skipWhenCoverage() {
    if (isCoverage()) {
      vm.skip(true);
    }
    _;
  }

  function isCoverage() internal view returns (bool) {
    return vm.envOr("FORGE_COVERAGE", false);
  }

  // Load environment variables from scripts/network-defaults.json (the canonical L1 config defaults).
  function setUp() public skipWhenCoverage {
    string memory root = vm.projectRoot();
    string memory path = string.concat(root, "/scripts/network-defaults.json");
    string memory json = vm.readFile(path);

    vm.setEnv("REAL_VERIFIER", "false");

    // Genesis roots are required by the deployer; any non-zero field element will do here.
    vm.setEnv("VK_TREE_ROOT", vm.toString(uint256(keccak256("vk_tree_root")) >> 8));
    vm.setEnv("PROTOCOL_CONTRACTS_HASH", vm.toString(uint256(keccak256("protocol_contracts_hash")) >> 8));
    vm.setEnv("GENESIS_ARCHIVE_ROOT", vm.toString(uint256(keccak256("genesis_archive_root")) >> 8));

    // Timing config
    vm.setEnv("ETHEREUM_SLOT_DURATION", vm.toString(json.readUint(".ETHEREUM_SLOT_DURATION")));
    vm.setEnv("AZTEC_SLOT_DURATION", vm.toString(json.readUint(".AZTEC_SLOT_DURATION")));
    vm.setEnv("AZTEC_EPOCH_DURATION", vm.toString(json.readUint(".AZTEC_EPOCH_DURATION")));
    vm.setEnv("AZTEC_PROOF_SUBMISSION_EPOCHS", vm.toString(json.readUint(".AZTEC_PROOF_SUBMISSION_EPOCHS")));

    // Validator config
    vm.setEnv("AZTEC_TARGET_COMMITTEE_SIZE", vm.toString(json.readUint(".AZTEC_TARGET_COMMITTEE_SIZE")));
    vm.setEnv(
      "AZTEC_LAG_IN_EPOCHS_FOR_VALIDATOR_SET", vm.toString(json.readUint(".AZTEC_LAG_IN_EPOCHS_FOR_VALIDATOR_SET"))
    );
    vm.setEnv("AZTEC_LAG_IN_EPOCHS_FOR_RANDAO", vm.toString(json.readUint(".AZTEC_LAG_IN_EPOCHS_FOR_RANDAO")));
    vm.setEnv("AZTEC_LOCAL_EJECTION_THRESHOLD", json.readString(".AZTEC_LOCAL_EJECTION_THRESHOLD"));
    vm.setEnv("AZTEC_EXIT_DELAY_SECONDS", vm.toString(json.readUint(".AZTEC_EXIT_DELAY_SECONDS")));

    // Entry queue config
    vm.setEnv(
      "AZTEC_ENTRY_QUEUE_BOOTSTRAP_VALIDATOR_SET_SIZE",
      vm.toString(json.readUint(".AZTEC_ENTRY_QUEUE_BOOTSTRAP_VALIDATOR_SET_SIZE"))
    );
    vm.setEnv(
      "AZTEC_ENTRY_QUEUE_BOOTSTRAP_FLUSH_SIZE", vm.toString(json.readUint(".AZTEC_ENTRY_QUEUE_BOOTSTRAP_FLUSH_SIZE"))
    );
    vm.setEnv("AZTEC_ENTRY_QUEUE_FLUSH_SIZE_MIN", vm.toString(json.readUint(".AZTEC_ENTRY_QUEUE_FLUSH_SIZE_MIN")));
    vm.setEnv(
      "AZTEC_ENTRY_QUEUE_FLUSH_SIZE_QUOTIENT", vm.toString(json.readUint(".AZTEC_ENTRY_QUEUE_FLUSH_SIZE_QUOTIENT"))
    );
    vm.setEnv("AZTEC_ENTRY_QUEUE_MAX_FLUSH_SIZE", vm.toString(json.readUint(".AZTEC_ENTRY_QUEUE_MAX_FLUSH_SIZE")));

    // Fees config
    vm.setEnv("AZTEC_MANA_TARGET", vm.toString(json.readUint(".AZTEC_MANA_TARGET")));
    vm.setEnv("AZTEC_PROVING_COST_PER_MANA", vm.toString(json.readUint(".AZTEC_PROVING_COST_PER_MANA")));
    vm.setEnv("AZTEC_INITIAL_ETH_PER_FEE_ASSET", vm.toString(json.readUint(".AZTEC_INITIAL_ETH_PER_FEE_ASSET")));
    vm.setEnv("AZTEC_SEQUENCER_REWARD_CALCULATOR", json.readString(".AZTEC_SEQUENCER_REWARD_CALCULATOR"));

    // Slashing config
    vm.setEnv("AZTEC_SLASHER_ENABLED", vm.toString(json.readBool(".AZTEC_SLASHER_ENABLED")));
    vm.setEnv("AZTEC_SLASHING_ROUND_SIZE_IN_EPOCHS", vm.toString(json.readUint(".AZTEC_SLASHING_ROUND_SIZE_IN_EPOCHS")));
    vm.setEnv("AZTEC_SLASHING_OFFSET_IN_ROUNDS", vm.toString(json.readUint(".AZTEC_SLASHING_OFFSET_IN_ROUNDS")));
    vm.setEnv("AZTEC_SLASHING_LIFETIME_IN_ROUNDS", vm.toString(json.readUint(".AZTEC_SLASHING_LIFETIME_IN_ROUNDS")));
    vm.setEnv(
      "AZTEC_SLASHING_EXECUTION_DELAY_IN_ROUNDS",
      vm.toString(json.readUint(".AZTEC_SLASHING_EXECUTION_DELAY_IN_ROUNDS"))
    );
    vm.setEnv("AZTEC_SLASHING_DISABLE_DURATION", vm.toString(json.readUint(".AZTEC_SLASHING_DISABLE_DURATION")));
    vm.setEnv("AZTEC_SLASHING_VETOER", json.readString(".AZTEC_SLASHING_VETOER"));
    vm.setEnv("AZTEC_SLASH_AMOUNT_SMALL", json.readString(".AZTEC_SLASH_AMOUNT_SMALL"));
    vm.setEnv("AZTEC_SLASH_AMOUNT_MEDIUM", json.readString(".AZTEC_SLASH_AMOUNT_MEDIUM"));
    vm.setEnv("AZTEC_SLASH_AMOUNT_LARGE", json.readString(".AZTEC_SLASH_AMOUNT_LARGE"));
  }

  // Just exercise the code. It contains assertions internally.
  function test_SmokeTest() public {
    DeployAztecL1Contracts deployScript = new DeployAztecL1Contracts();
    deployScript.run();

    // The network defaults deploy without a sequencer reward calculator.
    assertEq(deployScript.output().rollup.rollup.getSequencerRewardCalculator(), address(0));
  }

  // Unique variable names: the environment is shared with the deployments other tests run concurrently.
  function test_SequencerRewardCalculatorConfiguration() public {
    RollupConfigurationHarness configuration = new RollupConfigurationHarness();

    assertEq(configuration.getSequencerRewardCalculator("TEST_UNSET_SEQUENCER_REWARD_CALCULATOR"), address(0));

    address calculator = makeAddr("calculator");
    vm.setEnv("TEST_SET_SEQUENCER_REWARD_CALCULATOR", vm.toString(calculator));
    assertEq(configuration.getSequencerRewardCalculator("TEST_SET_SEQUENCER_REWARD_CALCULATOR"), calculator);
  }

  function _deployWith(IRollupConfiguration _rollupConfig) internal returns (DeployAztecL1ContractsWithConfig) {
    DeployAztecL1ContractsWithConfig script = new DeployAztecL1ContractsWithConfig();
    script.runWith(new DeploymentConfigurationWithRollup(_rollupConfig));
    return script;
  }

  function test_RealVerifierDeploysTheZiskEpochVerifierWithTheKeys() public {
    bytes32 programVK = keccak256("program vk");
    bytes32 rootC = keccak256("root c");
    DeployAztecL1ContractsWithConfig script = _deployWith(new FixedVerifierConfiguration(true, programVK, rootC));

    ZiskEpochVerifier verifier = ZiskEpochVerifier(address(script.output().rollup.rollup.getEpochProofVerifier()));
    assertEq(address(script.output().rollup.verifier), address(verifier));
    assertEq(verifier.PROGRAM_VK(), programVK);
    assertEq(verifier.ROOT_C_VADCOP_FINAL(), rootC);
    assertGt(address(verifier.PILFFLONK_VERIFIER()).code.length, 0);
  }

  function test_MockVerifierWhenNotRequestedReal() public {
    DeployAztecL1ContractsWithConfig script = _deployWith(new FixedVerifierConfiguration(false, 0, 0));

    address verifier = address(script.output().rollup.rollup.getEpochProofVerifier());
    assertEq(verifier.codehash, keccak256(type(MockVerifier).runtimeCode));
  }

  function test_RealVerifierWithAZeroProgramKeyReverts() public {
    DeployAztecL1ContractsWithConfig script = new DeployAztecL1ContractsWithConfig();
    IDeploymentConfiguration deployment =
      new DeploymentConfigurationWithRollup(new FixedVerifierConfiguration(true, 0, keccak256("root c")));
    vm.expectRevert("DeployRollupLib: the ZisK program key is zero");
    script.runWith(deployment);
  }

  function test_RealVerifierWithAZeroAggregationKeyReverts() public {
    DeployAztecL1ContractsWithConfig script = new DeployAztecL1ContractsWithConfig();
    IDeploymentConfiguration deployment =
      new DeploymentConfigurationWithRollup(new FixedVerifierConfiguration(true, keccak256("program vk"), 0));
    vm.expectRevert("DeployRollupLib: the ZisK aggregation key is zero");
    script.runWith(deployment);
  }

  function test_DeployedVerifierAcceptsTheEpochProofOfTheFixture() public {
    string memory json = vm.readFile(string.concat(vm.projectRoot(), "/test/fixtures/zisk_epoch_pilfflonk.json"));
    DeployAztecL1ContractsWithConfig script = _deployWith(
      new FixedVerifierConfiguration(
        true, vm.parseJsonBytes32(json, ".programVK"), vm.parseJsonBytes32(json, ".rootCVadcopFinal")
      )
    );
    bytes32[] memory publicInputs = new bytes32[](1);
    publicInputs[0] = vm.parseJsonBytes32(json, ".digest");
    bytes memory proof = vm.parseJsonBytes(json, ".proofBytes");

    assertTrue(script.output().rollup.rollup.getEpochProofVerifier().verify(proof, publicInputs));
    publicInputs[0] ^= bytes32(uint256(1));
    assertFalse(script.output().rollup.rollup.getEpochProofVerifier().verify(proof, publicInputs));
  }

  function test_DeployedVerifierAcceptsTheEpochProofsOfTheCurrentElf() public {
    string memory json =
      vm.readFile(string.concat(vm.projectRoot(), "/test/fixtures/zisk_epoch_proofs_current_elf.json"));
    DeployAztecL1ContractsWithConfig script = _deployWith(
      new FixedVerifierConfiguration(
        true, vm.parseJsonBytes32(json, ".programVK"), vm.parseJsonBytes32(json, ".rootCVadcopFinal")
      )
    );
    IVerifier verifier = script.output().rollup.rollup.getEpochProofVerifier();
    bytes32[] memory publicInputs = new bytes32[](1);
    for (uint256 i = 0; i < 2; i++) {
      string memory entry = string.concat(".proofs[", vm.toString(i), "]");
      publicInputs[0] = vm.parseJsonBytes32(json, string.concat(entry, ".digest"));
      bytes memory proof = vm.parseJsonBytes(json, string.concat(entry, ".proofBytes"));
      assertTrue(verifier.verify(proof, publicInputs), "the proof");
      publicInputs[0] ^= bytes32(uint256(1));
      assertFalse(verifier.verify(proof, publicInputs), "a flipped digest");
    }
  }

  // The ZisK variables are read by no other test, so this one sets them without a race.
  function test_ZiskKeysAreReadFromTheEnvironment() public {
    RollupConfiguration configuration = new RollupConfiguration();

    vm.expectRevert("RollupConfiguration: ZISK_PROGRAM_VK is unset");
    configuration.getZiskProgramVK();
    DeployAztecL1ContractsWithConfig script = new DeployAztecL1ContractsWithConfig();
    IDeploymentConfiguration deployment = new DeploymentConfigurationWithRollup(new RealVerifierFromEnvironment());
    vm.expectRevert("RollupConfiguration: ZISK_PROGRAM_VK is unset");
    script.runWith(deployment);

    bytes32 programVK = keccak256("program vk from the environment");
    vm.setEnv("ZISK_PROGRAM_VK", vm.toString(programVK));
    assertEq(configuration.getZiskProgramVK(), programVK);
    assertEq(configuration.getZiskRootCVadcopFinal(), configuration.ZISK_RELEASE_ROOT_C_VADCOP_FINAL());

    bytes32 rootC = keccak256("root c from the environment");
    vm.setEnv("ZISK_ROOT_C_VADCOP_FINAL", vm.toString(rootC));
    assertEq(configuration.getZiskRootCVadcopFinal(), rootC);

    vm.setEnv("ZISK_PROGRAM_VK", vm.toString(bytes32(0)));
    vm.expectRevert("RollupConfiguration: ZISK_PROGRAM_VK is unset");
    configuration.getZiskProgramVK();
  }

  function test_TheDefaultAggregationKeyIsTheReleases() public {
    string memory json = vm.readFile(string.concat(vm.projectRoot(), "/test/fixtures/epoch_program_keys.json"));
    assertEq(
      new RollupConfiguration().ZISK_RELEASE_ROOT_C_VADCOP_FINAL(), vm.parseJsonBytes32(json, ".zisk.rootCVadcopFinal")
    );
  }
}

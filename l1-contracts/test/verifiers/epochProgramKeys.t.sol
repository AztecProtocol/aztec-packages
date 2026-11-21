// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {IPilfflonkVerifier} from "@aztec/core/interfaces/IPilfflonkVerifier.sol";
import {Sp1PlonkEpochVerifier} from "@aztec/core/verifiers/Sp1PlonkEpochVerifier.sol";
import {ZiskEpochVerifier} from "@aztec/core/verifiers/ZiskEpochVerifier.sol";
import {ISP1Verifier} from "@aztec/vendor/sp1/ISP1Verifier.sol";
import {EpochProgramFixtureBase} from "@test/rollup/libraries/epochprooflib/EpochProgramFixtureBase.sol";
import {EpochProgramWrapper} from "@test/rollup/libraries/epochprooflib/EpochProgramWrapper.sol";
import {EpochVerifierTestBase} from "./EpochVerifierTestBase.sol";
import {ZiskEpochVerifierHarness} from "./ZiskEpochVerifierHarness.sol";

/// @notice An SP1 verifier that accepts one program key, public values and proof, and nothing else.
contract Sp1VerifierExpecting is ISP1Verifier {
  bytes32 internal immutable PROGRAM_VKEY;
  bytes32 internal immutable PUBLIC_VALUES_HASH;
  bytes32 internal immutable PROOF_HASH;

  constructor(bytes32 _programVKey, bytes memory _publicValues, bytes memory _proof) {
    PROGRAM_VKEY = _programVKey;
    PUBLIC_VALUES_HASH = keccak256(_publicValues);
    PROOF_HASH = keccak256(_proof);
  }

  function verifyProof(bytes32 _programVKey, bytes calldata _publicValues, bytes calldata _proofBytes)
    external
    view
    override(ISP1Verifier)
  {
    require(_programVKey == PROGRAM_VKEY, "program key");
    require(keccak256(_publicValues) == PUBLIC_VALUES_HASH, "public values");
    require(keccak256(_proofBytes) == PROOF_HASH, "proof");
  }
}

/// @notice A pilfflonk verifier that accepts one public input and proof, and nothing else.
contract PilfflonkVerifierExpecting is IPilfflonkVerifier {
  uint256 internal immutable PUBLIC_INPUT;
  bytes32 internal immutable PROOF_HASH;

  constructor(uint256 _publicInput, bytes memory _proof) {
    PUBLIC_INPUT = _publicInput;
    PROOF_HASH = keccak256(_proof);
  }

  function verifyProof(bytes32[211] calldata _proof, uint256[1] calldata _pubSignals)
    external
    view
    override(IPilfflonkVerifier)
    returns (bool)
  {
    return _pubSignals[0] == PUBLIC_INPUT && keccak256(abi.encodePacked(_proof)) == PROOF_HASH;
  }
}

/**
 * Tests that each adapter gives its zkVM's verifier the public values the epoch program's guest commits for the
 * digest, with the program's keys, on the committed epoch fixture. avm-simulator-rs/scripts/gen_epoch_program_keys.sh
 * records them in test/fixtures/epoch_program_keys.json: the keys from each zkVM's setup of the guest, the public
 * values from executing it. No proof of the epoch program exists, so the zkVMs' verifiers are replaced by ones that
 * accept exactly what a proof would be verified against.
 */
contract EpochProgramKeysTest is EpochVerifierTestBase, EpochProgramFixtureBase {
  /// @dev The BN254 scalar field's size.
  uint256 internal constant R =
    21_888_242_871_839_275_222_246_405_745_257_275_088_548_364_400_416_034_343_698_204_186_575_808_495_617;

  bytes32 internal digest;
  bytes32 internal sp1ProgramVKey;
  bytes internal sp1PublicValues;
  bytes32 internal ziskProgramVK;
  bytes32 internal ziskRootC;
  bytes internal ziskPublicValues;

  /// @dev Stands for a proof: the stand-in verifiers check it is passed unchanged.
  bytes internal proof;

  function setUp() public {
    string memory json = vm.readFile(string.concat(vm.projectRoot(), "/test/fixtures/epoch_program_keys.json"));
    digest = vm.parseJsonBytes32(json, ".digest");
    sp1ProgramVKey = vm.parseJsonBytes32(json, ".sp1.programVKey");
    sp1PublicValues = vm.parseJsonBytes(json, ".sp1.publicValues");
    ziskProgramVK = vm.parseJsonBytes32(json, ".zisk.programVK");
    ziskRootC = vm.parseJsonBytes32(json, ".zisk.rootCVadcopFinal");
    ziskPublicValues = vm.parseJsonBytes(json, ".zisk.publicValues");

    proof = new bytes(211 * 32);
    for (uint256 i = 0; i < proof.length; i++) {
      proof[i] = bytes1(uint8(i * 7 + 1));
    }
  }

  function test_theKeysAreForL1sDigestOfTheEpochFixture() public {
    EpochProgramFixture memory fixture = _loadFixture();
    EpochProgramWrapper wrapper = new EpochProgramWrapper();
    assertEq(digest, wrapper.computeEpochOutputDigest(_epochOutput(fixture)), "L1's digest of the program's values");
    assertEq(digest, fixture.digest, "the program's digest in epoch_program.json");
  }

  function test_sp1GuestCommitsTheDigest() public view {
    assertEq(sp1PublicValues, abi.encodePacked(digest));
  }

  function test_sp1AdapterGivesTheVerifierTheGuestsPublicValues() public {
    Sp1VerifierExpecting sp1 = new Sp1VerifierExpecting(sp1ProgramVKey, sp1PublicValues, proof);
    Sp1PlonkEpochVerifier adapter = new Sp1PlonkEpochVerifier(ISP1Verifier(address(sp1)), sp1ProgramVKey);
    assertTrue(adapter.verify(proof, _publicInputs(digest)), "the digest");
    assertFalse(adapter.verify(proof, _publicInputs(digest ^ bytes32(uint256(1)))), "another digest");
  }

  function test_ziskPublicValuesOfTheDigestAreTheGuests() public {
    ZiskEpochVerifierHarness adapter =
      new ZiskEpochVerifierHarness(IPilfflonkVerifier(address(0)), ziskProgramVK, ziskRootC);
    assertEq(adapter.encodePublicValues(digest), ziskPublicValues);
  }

  function test_ziskAdapterGivesTheVerifierThePublicInputOfTheGuestsValues() public {
    uint256 publicInput = uint256(sha256(abi.encodePacked(ziskProgramVK, ziskPublicValues, ziskRootC))) % R;
    PilfflonkVerifierExpecting pilfflonk = new PilfflonkVerifierExpecting(publicInput, proof);
    ZiskEpochVerifier adapter = new ZiskEpochVerifier(IPilfflonkVerifier(address(pilfflonk)), ziskProgramVK, ziskRootC);
    assertTrue(adapter.verify(proof, _publicInputs(digest)), "the digest");
    assertFalse(adapter.verify(proof, _publicInputs(digest ^ bytes32(uint256(1)))), "another digest");
  }

  /// @dev The release whose pilfflonk verifier accepts ZisK's sample (ziskEpochVerifier.t.sol).
  function test_ziskAggregationKeyIsTheSamplesRelease() public view {
    string memory json = vm.readFile(string.concat(vm.projectRoot(), "/test/vendor/zisk/blake3_pilfflonk.json"));
    assertEq(ziskRootC, vm.parseJsonBytes32(json, ".rootCVadcopFinal"));
  }
}

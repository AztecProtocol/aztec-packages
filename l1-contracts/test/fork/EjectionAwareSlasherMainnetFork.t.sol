// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {Test, Vm} from "forge-std/Test.sol";
import {ISlasher} from "@aztec/core/interfaces/ISlasher.sol";
import {IStaking} from "@aztec/core/interfaces/IStaking.sol";
import {Exit, Status, AttesterView} from "@aztec/core/libraries/rollup/StakingLib.sol";
import {EjectionAwareSlasher} from "@aztec/core/slashing/EjectionAwareSlasher.sol";
import {Slasher} from "@aztec/core/slashing/Slasher.sol";
import {IPayload} from "@aztec/governance/interfaces/IPayload.sol";
import {SlashPayload} from "@aztec/periphery/SlashPayload.sol";
import {IValidatorSelection} from "@aztec/core/interfaces/IValidatorSelection.sol";

interface IRollupSlasherAdmin {
  function owner() external view returns (address);
  function queueSetSlasher(address _slasher) external;
  function finalizeSetSlasher() external;
  function getSlasherExecutionDelay() external view returns (uint256);
  function getLocalEjectionThreshold() external view returns (uint256);
  function getActiveAttesterCount() external view returns (uint256);
  function getAttesterAtIndex(uint256 _index) external view returns (address);
  function initiateWithdraw(address _attester, address _recipient) external returns (bool);
}

/**
 * `EjectionAwareSlasher` against the live canonical rollup and its real validators: every slash goes through the
 * deployed rollup, GSE and token. Each scenario installs a slasher through the rollup's own 60-day
 * queue/finalize path, once with a stock `Slasher` built from this source and once with `EjectionAwareSlasher`,
 * from the same forked state, and runs the same payload through both. That makes the gas figures a like-for-like
 * difference: both are the rollup's active slasher, called by Governance, against identical state.
 *
 * Skips when MAINNET_FORK_RPC is unset. Run isolated, so each call is its own transaction and pays real
 * cold-access costs:
 *
 *   MAINNET_FORK_RPC=<rpc> forge test --isolate --match-path test/fork/EjectionAwareSlasherMainnetFork.t.sol -vv
 *
 * MAINNET_FORK_BLOCK pins the block (default: the RPC's latest).
 */
contract EjectionAwareSlasherMainnetForkTest is Test {
  address internal constant ROLLUP = 0xE37A2663Cc9c119BA41572C40fAb0bbb23a5402f;
  IRollupSlasherAdmin internal constant ADMIN = IRollupSlasherAdmin(ROLLUP);
  IStaking internal constant STAKING = IStaking(ROLLUP);

  uint96 internal constant SMALL = 2000e18;
  uint96 internal constant LARGE = 5000e18;

  address internal governance;
  address internal vetoer;
  uint256 internal threshold;
  address[] internal validators;

  enum Kind {
    STOCK,
    EJECTION_AWARE
  }

  function setUp() public {
    string memory rpc = vm.envOr("MAINNET_FORK_RPC", string(""));
    vm.skip(bytes(rpc).length == 0);
    uint256 forkBlock = vm.envOr("MAINNET_FORK_BLOCK", uint256(0));
    if (forkBlock == 0) vm.createSelectFork(rpc);
    else vm.createSelectFork(rpc, forkBlock);
    emit log_named_uint("fork block", block.number);

    Slasher live = Slasher(STAKING.getSlasher());
    governance = live.GOVERNANCE();
    vetoer = live.VETOER();
    assertEq(ADMIN.owner(), governance, "rollup owned by governance");
    threshold = ADMIN.getLocalEjectionThreshold();

    // Ten validating attesters with at least threshold + 2 * LARGE staked (a full 200k stake at a 190k threshold
    // is exactly that), so each scenario can place them where it needs.
    uint256 count = ADMIN.getActiveAttesterCount();
    for (uint256 i = 0; i < count && validators.length < 10; i++) {
      address a = ADMIN.getAttesterAtIndex(i);
      AttesterView memory v = STAKING.getAttesterView(a);
      if (v.status == Status.VALIDATING && !v.exit.exists && v.effectiveBalance >= threshold + 2 * LARGE) {
        validators.push(a);
      }
    }
    assertEq(validators.length, 10, "found 10 validators");
  }

  function test_fork_ejectingSlashLandsAndLaterSlashesAreSkipped() public {
    EjectionAwareSlasher s = EjectionAwareSlasher(address(_install(Kind.EJECTION_AWARE)));
    address a = validators[0];
    _placeJustAboveThreshold(ISlasher(address(s)), a);

    _slash(ISlasher(address(s)), _one(a), LARGE);
    Exit memory ejected = STAKING.getExit(a);
    assertTrue(ejected.exists, "ejected into an exit");
    assertEq(STAKING.getAttesterView(a).effectiveBalance, 0, "nothing left staked");
    assertEq(s.ejectedInto(a), ejected.withdrawalId + 1, "ejection recorded");

    _slash(ISlasher(address(s)), _one(a), LARGE);
    _slash(ISlasher(address(s)), _one(a), SMALL);
    assertEq(STAKING.getExit(a).amount, ejected.amount, "exit untouched by later slashes");
  }

  function test_fork_stockSlasherKeepsSlashingTheExit() public {
    ISlasher s = _install(Kind.STOCK);
    address a = validators[0];
    _placeJustAboveThreshold(s, a);

    _slash(s, _one(a), LARGE);
    uint256 afterEject = STAKING.getExit(a).amount;
    _slash(s, _one(a), LARGE);
    assertEq(STAKING.getExit(a).amount, afterEject - LARGE, "stock slasher takes from the exit");
  }

  function test_fork_sameAttesterTwiceInOnePayload() public {
    EjectionAwareSlasher s = EjectionAwareSlasher(address(_install(Kind.EJECTION_AWARE)));
    address a = validators[0];
    address b = validators[1];
    _placeJustAboveThreshold(ISlasher(address(s)), a);
    uint256 bBefore = STAKING.getAttesterView(b).effectiveBalance;

    address[] memory list = new address[](3);
    list[0] = a;
    list[1] = a;
    list[2] = b;
    _slash(ISlasher(address(s)), list, LARGE);

    Exit memory e = STAKING.getExit(a);
    assertTrue(e.exists, "first entry ejected");
    assertEq(s.ejectedInto(a), e.withdrawalId + 1, "recorded");
    assertEq(e.amount, threshold - 1, "only the first entry took LARGE");
    assertEq(STAKING.getAttesterView(b).effectiveBalance, bBefore - LARGE, "other offender still slashed");
  }

  function test_fork_voluntaryExitStaysSlashable() public {
    EjectionAwareSlasher s = EjectionAwareSlasher(address(_install(Kind.EJECTION_AWARE)));
    address a = validators[0];
    vm.prank(STAKING.getAttesterView(a).config.withdrawer);
    ADMIN.initiateWithdraw(a, makeAddr("recipient"));
    uint256 exitAmount = STAKING.getExit(a).amount;

    _slash(ISlasher(address(s)), _one(a), LARGE);
    assertEq(STAKING.getExit(a).amount, exitAmount - LARGE, "voluntary exit slashed");
    assertEq(s.ejectedInto(a), 0, "not recorded as an ejection");
  }

  function test_fork_seededEjectionIsSkipped() public {
    // An ejection the previous slasher caused, before this contract existed.
    ISlasher stock = _install(Kind.STOCK);
    address a = validators[0];
    _placeJustAboveThreshold(stock, a);
    _slash(stock, _one(a), LARGE);
    uint256 exitAmount = STAKING.getExit(a).amount;

    EjectionAwareSlasher s = EjectionAwareSlasher(address(_installWith(Kind.EJECTION_AWARE, _one(a))));
    _slash(ISlasher(address(s)), _one(a), LARGE);
    assertEq(STAKING.getExit(a).amount, exitAmount, "seeded exit untouched");
  }

  function test_fork_seedingRejectsAttesterWithoutExit() public {
    vm.expectRevert(abi.encodeWithSelector(EjectionAwareSlasher.Slasher__NotExiting.selector, validators[0]));
    new EjectionAwareSlasher(vetoer, governance, 3 days, STAKING, _one(validators[0]));
  }

  function test_fork_gas() public {
    for (uint256 n = 1; n <= 10; n += 9) {
      emit log_named_uint("=== validators per payload", n);
      _report("normal slash (no ejection)", _gasNormal(Kind.STOCK, n), _gasNormal(Kind.EJECTION_AWARE, n), n);
      _report("ejecting slash", _gasEjecting(Kind.STOCK, n), _gasEjecting(Kind.EJECTION_AWARE, n), n);
      _report("slash after ejection", _gasAfterEject(Kind.STOCK, n), _gasAfterEject(Kind.EJECTION_AWARE, n), n);
      _report("slash of a voluntary exit", _gasVoluntary(Kind.STOCK, n), _gasVoluntary(Kind.EJECTION_AWARE, n), n);
    }
  }

  function _gasNormal(Kind _kind, uint256 _n) internal returns (uint256 gas) {
    uint256 snap = vm.snapshotState();
    ISlasher s = _install(_kind);
    gas = _slash(s, _first(_n), SMALL);
    vm.revertToState(snap);
  }

  function _gasEjecting(Kind _kind, uint256 _n) internal returns (uint256 gas) {
    uint256 snap = vm.snapshotState();
    ISlasher s = _install(_kind);
    address[] memory list = _first(_n);
    for (uint256 i = 0; i < _n; i++) {
      _placeJustAboveThreshold(s, list[i]);
    }
    gas = _slash(s, list, LARGE);
    for (uint256 i = 0; i < _n; i++) {
      assertTrue(STAKING.getExit(list[i]).exists, "ejected");
    }
    vm.revertToState(snap);
  }

  function _gasAfterEject(Kind _kind, uint256 _n) internal returns (uint256 gas) {
    uint256 snap = vm.snapshotState();
    ISlasher s = _install(_kind);
    address[] memory list = _first(_n);
    for (uint256 i = 0; i < _n; i++) {
      _placeJustAboveThreshold(s, list[i]);
    }
    _slash(s, list, LARGE);
    gas = _slash(s, list, LARGE);
    vm.revertToState(snap);
  }

  function _gasVoluntary(Kind _kind, uint256 _n) internal returns (uint256 gas) {
    uint256 snap = vm.snapshotState();
    ISlasher s = _install(_kind);
    address[] memory list = _first(_n);
    for (uint256 i = 0; i < _n; i++) {
      vm.prank(STAKING.getAttesterView(list[i]).config.withdrawer);
      ADMIN.initiateWithdraw(list[i], makeAddr("recipient"));
    }
    gas = _slash(s, list, LARGE);
    vm.revertToState(snap);
  }

  function _report(string memory _label, uint256 _stock, uint256 _aware, uint256 _n) internal {
    emit log(_label);
    emit log_named_uint("  stock Slasher gas", _stock);
    emit log_named_uint("  EjectionAwareSlasher gas", _aware);
    emit log_named_int("  difference", int256(_aware) - int256(_stock));
    emit log_named_int("  difference per validator", (int256(_aware) - int256(_stock)) / int256(_n));
  }

  function _install(Kind _kind) internal returns (ISlasher) {
    return _installWith(_kind, new address[](0));
  }

  /// Deploys a slasher (Governance as proposer stand-in) and makes it the rollup's slasher the way governance
  /// would: queue, wait out the execution delay, finalize.
  function _installWith(Kind _kind, address[] memory _seed) internal returns (ISlasher s) {
    if (_kind == Kind.STOCK) {
      Slasher stock = new Slasher(vetoer, governance, 3 days);
      stock.initializeProposer(governance);
      s = ISlasher(address(stock));
    } else {
      EjectionAwareSlasher aware = new EjectionAwareSlasher(vetoer, governance, 3 days, STAKING, _seed);
      aware.initializeProposer(governance);
      s = ISlasher(address(aware));
    }
    vm.prank(governance);
    ADMIN.queueSetSlasher(address(s));
    vm.warp(block.timestamp + ADMIN.getSlasherExecutionDelay());
    ADMIN.finalizeSetSlasher();
    assertEq(STAKING.getSlasher(), address(s), "installed");
  }

  /// Slashes `_attester` down to threshold + LARGE - 1, so the next LARGE slash ejects them.
  function _placeJustAboveThreshold(ISlasher _s, address _attester) internal {
    uint256 eff = STAKING.getAttesterView(_attester).effectiveBalance;
    uint256 target = threshold + LARGE - 1;
    if (eff > target) _slash(_s, _one(_attester), uint96(eff - target));
  }

  function _slash(ISlasher _s, address[] memory _attesters, uint96 _amount) internal returns (uint256) {
    uint96[] memory amounts = new uint96[](_attesters.length);
    for (uint256 i = 0; i < amounts.length; i++) {
      amounts[i] = _amount;
    }
    IPayload payload = new SlashPayload(_attesters, amounts, IValidatorSelection(ROLLUP));
    vm.prank(governance);
    _s.slash(payload);
    return vm.lastCallGas().gasTotalUsed;
  }

  function _one(address _a) internal pure returns (address[] memory list) {
    list = new address[](1);
    list[0] = _a;
  }

  function _first(uint256 _n) internal view returns (address[] memory list) {
    list = new address[](_n);
    for (uint256 i = 0; i < _n; i++) {
      list[i] = validators[i];
    }
  }
}

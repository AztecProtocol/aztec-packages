// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {ISlasher} from "@aztec/core/interfaces/ISlasher.sol";
import {IStaking, IStakingCore} from "@aztec/core/interfaces/IStaking.sol";
import {Exit} from "@aztec/core/libraries/rollup/StakingLib.sol";
import {IPayload} from "@aztec/governance/interfaces/IPayload.sol";

/**
 * @notice A `Slasher` that stops slashing a validator once a slash has ejected them.
 *
 *         The rollup ejects a validator whose stake a slash leaves below the local ejection threshold: it
 *         withdraws the whole balance and parks what is left after the slash in an exit. Every later slash
 *         against that attester, until the exit matures, is taken out of the exit (`StakingLib.slash`, the
 *         `exit.exists` branch). This slasher lets the ejecting slash land in full and then skips every later
 *         slash against the exit it created.
 *
 *         The rollup cannot say why an exit exists: an exit a slash created and one the attester started with
 *         `initiateWithdrawByAttester` are stored identically (`isRecipient: false`), and the withdrawer can
 *         later flip either to `isRecipient: true`. So this contract records the ejections it causes itself,
 *         keyed by the GSE withdrawal id of the exit the slash created. A voluntary exit is never recorded and
 *         stays slashable through its exit delay, so exiting early is no way to outrun a pending slash. A
 *         re-stake after the exit is finalized gets a new withdrawal id, so it is slashable (and ejectable)
 *         afresh.
 *
 *         Skipping is per action, never a revert: one payload carries every offender of a round, and a
 *         revert would drop all of them. Actions that are not `slash(address,uint256)` on `ROLLUP` run
 *         unchanged, so governance can still use this contract for arbitrary payloads as with `Slasher`.
 *
 *         Everything else (proposer and governance authority, the vetoer, the disable window) is `Slasher`'s.
 */
contract EjectionAwareSlasher is ISlasher {
  event EjectionRecorded(address indexed attester, uint256 withdrawalId);
  event SlashSkipped(address indexed attester, uint256 amount);

  error Slasher__SlashFailed(address target, bytes data, bytes returnData);
  error Slasher__CallerNotAuthorizedToSlash(address caller);
  error Slasher__CallerNotVetoer(address caller, address vetoer);
  error Slasher__PayloadVetoed(address payload);
  error Slasher__AlreadyInitialized();
  error Slasher__ProposerZeroAddress();
  error Slasher__SlashingDisabled();
  error Slasher__NotExiting(address attester);

  address public immutable GOVERNANCE;
  address public immutable VETOER;
  uint256 public immutable SLASHING_DISABLE_DURATION;
  IStaking public immutable ROLLUP;
  // solhint-disable-next-line var-name-mixedcase
  address public PROPOSER;

  uint256 public slashingDisabledUntil = 0;

  mapping(address payload => bool vetoed) public vetoedPayloads;

  /// @notice The withdrawal id of the exit a slash ejected the attester into, plus one (zero: none recorded).
  ///         The offset keeps withdrawal id 0 distinguishable from an empty slot.
  mapping(address attester => uint256 withdrawalIdPlusOne) public ejectedInto;

  /**
   * @param _alreadyEjected Attesters an earlier slasher ejected whose exits have not matured. This contract
   *        did not see those ejections, so without seeding it would keep slashing their exits. Each must be
   *        exiting now; the caller vouches that the exit came from a slash (the rollup cannot tell), so build
   *        the list from the old slasher's `Slashed` events, not from every exiting attester.
   */
  constructor(
    address _vetoer,
    address _governance,
    uint256 _slashingDisableDuration,
    IStaking _rollup,
    address[] memory _alreadyEjected
  ) {
    GOVERNANCE = _governance;
    VETOER = _vetoer;
    SLASHING_DISABLE_DURATION = _slashingDisableDuration;
    ROLLUP = _rollup;

    for (uint256 i = 0; i < _alreadyEjected.length; i++) {
      Exit memory exit = _rollup.getExit(_alreadyEjected[i]);
      require(exit.exists, Slasher__NotExiting(_alreadyEjected[i]));
      ejectedInto[_alreadyEjected[i]] = exit.withdrawalId + 1;
      emit EjectionRecorded(_alreadyEjected[i], exit.withdrawalId);
    }
  }

  // solhint-disable-next-line comprehensive-interface
  function initializeProposer(address _proposer) external {
    require(PROPOSER == address(0), Slasher__AlreadyInitialized());
    require(_proposer != address(0), Slasher__ProposerZeroAddress());
    PROPOSER = _proposer;
  }

  function vetoPayload(IPayload _payload) external override(ISlasher) returns (bool) {
    require(msg.sender == VETOER, Slasher__CallerNotVetoer(msg.sender, VETOER));
    vetoedPayloads[address(_payload)] = true;
    emit VetoedPayload(address(_payload));
    return true;
  }

  function setSlashingEnabled(bool _enabled) external override(ISlasher) {
    require(msg.sender == VETOER, Slasher__CallerNotVetoer(msg.sender, VETOER));
    if (!_enabled) {
      slashingDisabledUntil = block.timestamp + SLASHING_DISABLE_DURATION;
    } else {
      slashingDisabledUntil = 0;
    }
    emit SlashingDisabled(slashingDisabledUntil);
  }

  function slash(IPayload _payload) external override(ISlasher) returns (bool) {
    require(msg.sender == PROPOSER || msg.sender == GOVERNANCE, Slasher__CallerNotAuthorizedToSlash(msg.sender));
    require(block.timestamp >= slashingDisabledUntil, Slasher__SlashingDisabled());
    require(!vetoedPayloads[address(_payload)], Slasher__PayloadVetoed(address(_payload)));

    IPayload.Action[] memory actions = _payload.getActions();
    for (uint256 i = 0; i < actions.length; i++) {
      if (_isRollupSlash(actions[i])) {
        _slash(actions[i].data);
      } else {
        _call(actions[i].target, actions[i].data);
      }
    }

    return true;
  }

  function isSlashingEnabled() external view override(ISlasher) returns (bool) {
    return block.timestamp >= slashingDisabledUntil;
  }

  /**
   * @dev One rollup slash. The exit is read before the call to tell the three cases apart, and after it only
   *      when the attester was not exiting, since only then can this slash have ejected them. Reading state
   *      before and after, rather than predicting the rollup's ejection rule, keeps this correct whatever
   *      threshold the rollup applies; and reading it per action handles an attester listed twice in one
   *      payload (the first entry ejects, the second is skipped).
   */
  function _slash(bytes memory _data) private {
    (address attester, uint256 amount) = _decodeSlash(_data);

    Exit memory before = ROLLUP.getExit(attester);
    if (before.exists) {
      if (ejectedInto[attester] == before.withdrawalId + 1) {
        emit SlashSkipped(attester, amount);
        return;
      }
      // A voluntary exit, or one this contract did not record: slashable as before.
      _call(address(ROLLUP), _data);
      return;
    }

    _call(address(ROLLUP), _data);

    Exit memory afterwards = ROLLUP.getExit(attester);
    if (afterwards.exists) {
      ejectedInto[attester] = afterwards.withdrawalId + 1;
      emit EjectionRecorded(attester, afterwards.withdrawalId);
    }
  }

  function _call(address _target, bytes memory _data) private {
    (bool success, bytes memory returnData) = _target.call(_data);
    require(success, Slasher__SlashFailed(_target, _data, returnData));
  }

  /// @dev Exactly `slash(address,uint256)` on `ROLLUP`, ABI-encoded at its exact length; anything else passes through.
  function _isRollupSlash(IPayload.Action memory _action) private view returns (bool) {
    return _action.target == address(ROLLUP) && _action.data.length == 68
      && bytes4(_action.data) == IStakingCore.slash.selector;
  }

  /// @dev The address is masked to 160 bits. The forwarded call carries the original data, so a dirty address
  ///      word still reverts in the rollup's decoder exactly as it does through `Slasher`.
  function _decodeSlash(bytes memory _data) private pure returns (address attester, uint256 amount) {
    assembly {
      attester := and(mload(add(_data, 36)), 0xffffffffffffffffffffffffffffffffffffffff)
      amount := mload(add(_data, 68))
    }
  }
}

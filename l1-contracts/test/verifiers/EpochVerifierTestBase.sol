// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Aztec Labs.
pragma solidity >=0.8.27;

import {Test} from "forge-std/Test.sol";

abstract contract EpochVerifierTestBase is Test {
  /**
   * @notice The calldata gas of `_data` in a transaction: 4 per zero byte and 16 per other byte (EIP-2028), and the
   *         floor a transaction pays at least (EIP-7623): 10 per token, a zero byte one token and another four.
   */
  function _calldataGas(bytes memory _data) internal pure returns (uint256 standard, uint256 floor) {
    uint256 zeros;
    for (uint256 i = 0; i < _data.length; i++) {
      if (_data[i] == 0) {
        zeros++;
      }
    }
    uint256 others = _data.length - zeros;
    standard = 4 * zeros + 16 * others;
    floor = 10 * (zeros + 4 * others);
  }

  function _publicInputs(bytes32 _digest) internal pure returns (bytes32[] memory inputs) {
    inputs = new bytes32[](1);
    inputs[0] = _digest;
  }

  function _flipByte(bytes memory _data, uint256 _index) internal pure returns (bytes memory changed) {
    changed = bytes.concat(_data);
    changed[_index] ^= 0x01;
  }

  function _slice(bytes memory _data, uint256 _length) internal pure returns (bytes memory sliced) {
    sliced = new bytes(_length);
    for (uint256 i = 0; i < _length; i++) {
      sliced[i] = _data[i];
    }
  }
}

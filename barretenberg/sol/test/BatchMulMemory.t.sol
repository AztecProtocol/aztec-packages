// SPDX-License-Identifier: Apache-2.0
// Copyright 2024 Aztec Labs.
pragma solidity >=0.8.27;

import {Test} from "forge-std/Test.sol";
import {Fr} from "src/honk/Fr.sol";
import {Honk, NUMBER_UNSHIFTED} from "src/honk/HonkTypes.sol";
import {Add2HonkVerifier} from "src/honk/instance/Add2Honk.sol";
import {Add2HonkZKVerifier} from "src/honk/instance/Add2HonkZK.sol";

contract HonkBatchMulHarness is Add2HonkVerifier {
    function exposedBatchMulWithDirtyFreeMem(uint256 dirtyX, uint256 dirtyY)
        external
        view
        returns (Honk.G1Point memory res, uint256 freeBefore, uint256 freeAfter)
    {
        uint256 limit = NUMBER_UNSHIFTED + $LOG_N + 2;
        Honk.G1Point[] memory base = new Honk.G1Point[](limit);
        Fr[] memory scalars = new Fr[](limit);
        base[0] = Honk.G1Point({x: 1, y: 2});
        scalars[0] = Fr.wrap(1);

        assembly {
            freeBefore := mload(0x40)
            mstore(freeBefore, dirtyX)
            mstore(add(freeBefore, 0x20), dirtyY)
        }
        res = batchMul(base, scalars);
        assembly {
            freeAfter := mload(0x40)
        }
    }
}

contract ZKHonkBatchMulHarness is Add2HonkZKVerifier {
    function exposedBatchMulWithDirtyFreeMem(uint256 dirtyX, uint256 dirtyY)
        external
        view
        returns (Honk.G1Point memory res, uint256 freeBefore, uint256 freeAfter)
    {
        uint256 limit = $MSMSize;
        Honk.G1Point[] memory base = new Honk.G1Point[](limit);
        Fr[] memory scalars = new Fr[](limit);
        base[0] = Honk.G1Point({x: 1, y: 2});
        scalars[0] = Fr.wrap(1);

        assembly {
            freeBefore := mload(0x40)
            mstore(freeBefore, dirtyX)
            mstore(add(freeBefore, 0x20), dirtyY)
        }
        res = batchMul(base, scalars);
        assembly {
            freeAfter := mload(0x40)
        }
    }
}

contract BatchMulMemoryTest is Test {
    HonkBatchMulHarness internal honkHarness;
    ZKHonkBatchMulHarness internal zkHonkHarness;

    function setUp() public {
        honkHarness = new HonkBatchMulHarness();
        zkHonkHarness = new ZKHonkBatchMulHarness();
    }

    function test_honk_batchMul_zeroes_accumulator_and_advances_free_mem() public view {
        // Off-curve scratch words at [free, free + 0x20] previously caused ecAdd (0x06) to fail;
        // stale on-curve words (1, 2) previously corrupted the MSM sum.
        (Honk.G1Point memory resOffCurve, uint256 before1, uint256 after1) =
            honkHarness.exposedBatchMulWithDirtyFreeMem(0xdeadbeef, 0xcafebabe);
        assertEq(resOffCurve.x, 1);
        assertEq(resOffCurve.y, 2);
        assertGe(after1, before1 + 0xa0);

        (Honk.G1Point memory resStalePoint,,) = honkHarness.exposedBatchMulWithDirtyFreeMem(1, 2);
        assertEq(resStalePoint.x, 1);
        assertEq(resStalePoint.y, 2);
    }

    function test_zk_honk_batchMul_zeroes_accumulator_and_advances_free_mem() public view {
        (Honk.G1Point memory resOffCurve, uint256 before1, uint256 after1) =
            zkHonkHarness.exposedBatchMulWithDirtyFreeMem(0xdeadbeef, 0xcafebabe);
        assertEq(resOffCurve.x, 1);
        assertEq(resOffCurve.y, 2);
        assertGe(after1, before1 + 0xa0);

        (Honk.G1Point memory resStalePoint,,) = zkHonkHarness.exposedBatchMulWithDirtyFreeMem(1, 2);
        assertEq(resStalePoint.x, 1);
        assertEq(resStalePoint.y, 2);
    }
}

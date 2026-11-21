# ZisK's pilfflonk verifier

Third-party source, copied byte for byte. Do not edit or reformat these files; the formatter, the
linters and coverage skip this directory.

- **Repository:** https://github.com/0xPolygonHermez/zisk
- **Tag:** `v1.4.0-alpha` (commit `64a1f1664184e76053686745d50c6b9aaa51b034`), the release of the
  ZisK that `avm-simulator-rs/zisk` uses

| File here | Path in the repository | Licence (its SPDX header) |
| --- | --- | --- |
| `blake3/PilfflonkVerifier.sol` | `zisk-contracts/blake3/PilfflonkVerifier.sol` | MIT OR Apache-2.0 |

The repository is licensed MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`).

`PilfflonkVerifier.sol` verifies pilfflonk proofs of the release's Blake3 proving key: its pilfflonk
verifying key has the digest `0xe9eb2c78fc2cff7c38c459927e3afd00189a06af869a597c8109240ab0aedd3a`.
`verifyProof` takes the proof as 211 words and one public input, and returns whether it accepts.

ZisK's wrapper of this contract, `zisk-contracts/blake3/ZiskVerifier.sol`, is AGPL-3.0 and is not
copied here. `src/core/verifiers/ZiskEpochVerifier.sol` computes the public input as the wrapper
does, and calls this contract.

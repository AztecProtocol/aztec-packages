# The tx hash as SHA-256: report

Results of `TX_HASH_PLAN.md`, 2026-11-22, on `fc/avm-sim-rs` after the epoch programs split
(`b50488a6b2`). The guest change goes into the `chonk-epoch` program only, as the plan's
"destructive" change; `honk-epoch` keeps the tx bases' Poseidon2 hashes.

| Milestone | State |
|---|---|
| M1. The guest | done, committed: `d4cfc374e1` |
| M2. The node and the client (TypeScript) | done, committed: `28526a8307` (Rust groundwork), `3d925a0d73` (labs patch 0013) |
| M3. The fixture | done: `corpus/epoch-32s` (gitignored) |
| M4. Measurements | done |

## Summary

- **chonk-epoch on a 39-tx epoch: 415.4 M → 133.0 M ZisK steps (−68.0%).** The plan estimated
  ≈ 135 M.
- **The tx hashes: 287.6 M → about 1.7 M steps.** That is about 22 steps per field hashed instead
  of about 3,500.
- **The Chonk verification is now two thirds of the epoch:** 88.3 M, the same as before.
- **The anchor block header's hash is now the larger part of `tx_base_output`:** 3.3 M of
  5.1 M. It's still Poseidon2, 85 k steps per tx.
- The guest's tx hashes are the node's for all 39 txs. An epoch with the old Poseidon2 hashes is
  rejected.

## M1: the guest

- **`avm-sim-epoch-chonk/src/lib.rs`:** `tx_base_output` takes the tx hash from
  `avm_sim_epoch::kernel::compute_tx_hash`, the SHA-256 definition of `28526a8307`, which already
  shares `sha256_to_field_with_separator` with the tx effects' category hash. It now rejects a
  kernel output that is not exactly its kind's length. The anchor hash keeps
  `hash_with_separator` (Poseidon2). `avm-sim epoch tx-base-output` follows.
- **Docs:** the claims that both routes give the same output are replaced, since the routes'
  tx hashes now differ. This covers the `avm-sim-epoch` crate docs and `output.rs`, the
  `chonk-epoch.rs` program, `zisk.sh`, `zisk/README.md` and `zisk_runpod_prepare.sh`. Also
  `Kernel::tx_hash`, and a re-wrapped doc line of `compute_tx_hash`.
- **`tests/chonk_epoch.rs`:** `testdata/epoch`'s node computed Poseidon2 tx hashes. The tests now
  check that:
  - the route verifies the fixture's Chonk proofs to the tx bases' outputs, with the SHA-256 tx
    hash in place of theirs, and the same kernel inputs and anchor hash;
  - the program then rejects the epoch with `Mismatch("tx hash")`.

  This replaces "both routes give the same output". The other three tests are unchanged.
- **Checks:**
  - The CLI's tx hashes for the private-only `0x0232ab26…` and the public `0x01bcfe77…` kernels
    of `corpus/epoch-32k-raw` equal Python's (`0x007ae7d9…`, `0x00a6f0b5…`).
  - `cargo test --release --locked`: 350 pass, none fail. Clippy is clean on the changed crates.

## M3: the fixture

- **Commands:**
  - `BB_CHONK_TRANSCRIPT=keccak gen_epoch_fixture.sh -x -R corpus/epoch-32s-raw -s 16,15,0,1`
    (the e2e test, on main's labs with patch 0013, compiled);
  - then the same with `-c -r corpus/epoch-32s-raw -o corpus/epoch-32s`. Since the split this
    writes a fixture directory, not a `.bin`.
- **Shape:** the same as `epoch-32k`: 39 txs (19 private-only, 20 public) in 4 checkpoints. The
  txs themselves differ.
- **Checks:**
  - Every tx directory's name (the node's hash) equals the tx hash in its `public_inputs`, which
    `tx-base-output` wrote: 39 of 39.
  - `avm-sim epoch blobs` matched the node's blob fields, which hold every tx hash.
  - `chonk-epoch` runs natively to `0xcfefb3e4…`.
  - **Rejection:** `chonk-epoch` on `corpus/epoch-32k`, whose AVM inputs hold Poseidon2 hashes,
    gives `Mismatch("tx hash")`.

## M4: measurements

ZisK, thin LTO, both public outputs equal to the native digests. Before is `CHONK_KECCAK_REPORT.md`'s
`epoch-32k` run of the same program, after the split. After is a `ziskemu -X -S -T 120` run on
the plain ELF.

| ZisK steps | before: epoch-32k | after: epoch-32s |
|---|---|---|
| **Total** | **415,410,975** (10.7 M per tx) | **132,950,235** (3.4 M per tx), −68.0% |
| ZisK main segments (16.8 M) | 24.7 | 7.9 |
| Chonk verification (`reduce` × 39, `pairing_points`, the pairing) | 88.3 M, 21.3% | 88.3 M, **66.4%** |
| `tx_base_output` | 287.6 M, 69.2% | **5.06 M**, 3.8% |
| — the tx hashes | ≈ 284 M (Poseidon2) | ≈ 1.74 M (SHA-256) |
| — the anchor hashes (Poseidon2) | ≈ 3.3 M | 3.32 M (85 k per tx) |
| Everything else (proof decoding, state transition, AVM, trees, blobs) | ≈ 40 M | 39.6 M |
| Poseidon2 permutations | 29,265 | 2,572 |
| Keccak-f permutations | 31,899 | 31,899 |
| SHA-256 compressions | (the category hashes only) | 41,436 |
| Emulation (`ziskemu -m`) | 41.4 s | 23.8 s |
| ELF | 1,906,176 B | 1,904,968 B |

- **Where the "after" numbers come from:**
  - The tx hash is `tx_base_output` (5,063,213) minus `hash_with_separator` (3,324,360). It has
    no function of its own: `sha256_to_field_with_separator`'s 154 calls also count the
    category hashes.
  - The tx hashes hash 80,058 fields: 21.7 steps per field, about 28 k steps per private-only tx
    and 60 k per public one, against 4.5 M and 9.8 M.
  - The Chonk verification is `reduce` 81,937,937, `pairing_points` 5,897,312 and the pairing
    465,019, the same as on `epoch-32k`.
- **The totals differ by 282.46 M, and `tx_base_output` by 282.5 M,** so the other txs change
  nothing measurable.
- **What the numbers don't include:** neither run has the TripleIPA check (`CHONK_KECCAK_PLAN.md`
  M4, about +47 M estimated) or the Grumpkin MSMs' deferral (M5, about −40 M).
- **Precompile cost** (ziskemu's cost estimate, not proving):

  | | Calls | Cost | Per call |
  |---|---|---|---|
  | SHA-256 | 41,436 | 0.364 G | 8,784 |
  | Keccak-f | 31,899 | 1.324 G | 41,513 |

  - The tx hashes' bytes take about 40,058 compressions, ≈ 0.35 G.
  - In Keccak-f the same bytes would be about 18,860 calls, ≈ 0.78 G.
  - So SHA-256 is about 2.2× cheaper here, as the plan's choice assumed.

## What this leaves broken (by reading, not run)

- **`honk-epoch` on any fixture made from now on.** Main's labs gives SHA-256 tx hashes, but the
  tx base circuits (`noir/crates/tx_base_*`, and `hash()` in
  `noir-protocol-circuits/crates/types/src/abis/kernel_circuit_public_inputs/`) output Poseidon2
  ones.
  - `gen_epoch_fixture.sh` without `-c` would write tx base public inputs that disagree with the
    node's blob fields and AVM inputs. So `testdata/epoch` can't be regenerated as it is.
  - The committed `testdata/epoch` and `corpus/epoch-32`/`-72` (old hashes) still run on
    `honk-epoch`.
- **`chonk-epoch` on the earlier fixtures** (`testdata/epoch`, `corpus/epoch-32*`, `-72`): rejected
  at the first public tx (`Mismatch("tx hash")`). `tests/chonk_epoch.rs` now tests exactly that.
- **The rollup circuits in labs against the node:** a prover node with real or simulated circuits,
  the e2e prover tests, `regenerate_rollup_sample_inputs` and the `Prover.toml` samples. Their
  tx base puts a Poseidon2 tx hash in each `TxEffect`.
- **Tests that pin a tx hash:** only stdlib's `tx.test.ts` was run (27 pass). One snapshot holds
  tx hashes as stored data (`pxe/.../SenderTaggingStore.json`). 39 test files compute tx hashes
  at run time; none was run.
- **Nothing else in the tree computes the tx hash**, by a search for the two separators: only the
  Noir `hash()`s above, `compute_tx_hash` and the two TypeScript `hash()`s.

## Next

- Hash the anchor block header once per distinct header: 3.3 M now, the larger part of what
  `tx_base_output` costs.
- `CHONK_KECCAK_PLAN.md`'s M4 and M5, on `corpus/epoch-32s`.

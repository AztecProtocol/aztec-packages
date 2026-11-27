# ZisK recursion guests: plan

A plan for two agents that have not seen the discussion behind it: **track A** (options 1 and 2)
and **track B** (option 3). Read sections 1 to 3 whatever your track, then your track's section.
Each of you works in your own git worktree and writes a report at the end (section 3.9).

## 1. Context

The rollup's epoch proof is a ZisK 1.4.0-alpha proof made with the **blake3** proving key
(`~/.zisk/provingKey`). L1 verifies it through ZisK's pilfflonk SNARK: a 6,752-byte proof, about
277k gas to verify plus 108k of calldata. ZisK makes a 768-byte fflonk or PLONK proof only for
**Poseidon** keys (Poseidon1 or Poseidon2; a blake3 key's final circuit has blake3 custom gates and
takes pilfflonk only), and its tools cannot switch hash family between layers.

The idea under study: after the main blake3 proof, a small ZisK **guest program verifies it**; that
guest is proven under ZisK's published **Poseidon1** proving key and wrapped in fflonk. ZisK
publishes no Poseidon2 key, and its published Poseidon1 SNARK key is a pilfflonk one, so the fflonk
key (`provingKeySnark/final/final.zkey`) has to be made with `cargo-zisk-dev proofman-setup
setup-snark --final-snark fflonk` on that proving key. The guest's cost decides which inner proof it
should verify. Three candidates:

1. the main proof's uncompressed final STARK (`vadcop_final`, blake3, FRI; 412,152-byte payload);
2. the same proof compressed (`cargo-zisk prove|wrap --minimal`: the `vadcop_final_compressed`
   stage, STIR, Merkle multiproof; at most 299,160 bytes);
3. the main proof's pilfflonk SNARK (BN254, KZG/fflonk; 6,752 bytes).

**The metric is ZisK steps** of the guest (thin-LTO build), plus ZisK's cost estimate (`ziskemu
-X`), ELF size and input size for the final numbers. Proving time will be measured later on a GPU
pod; it is not part of this work. No Poseidon1 key is needed.

## 2. What exists

### 2.1 Option 1, measured

A scratch guest calling `zisk_verifier::blake3::vadcop_final::verify_u64` directly, with the shape
checks `zisk_verifier::verify_saved_words` makes, takes **20,649,758 steps** (thin LTO, DMA build,
dlmalloc; ELF 1,091,472 bytes). A one-bit-tampered proof panics at step 14.2 M. Its code, which you
may copy:

- guest: `/tmp/claude-30042/-mnt-user-data-facundo-aztec-packages/09d80788-ac49-48f2-8869-f2ad28e7f3da/scratchpad/zisk-verify/guest/src/main.rs`
- native check and input writer: `/tmp/claude-30042/-mnt-user-data-facundo-aztec-packages/09d80788-ac49-48f2-8869-f2ad28e7f3da/scratchpad/zisk-verify/native/src/main.rs`
- the `ziskemu -X -S` report: `/tmp/claude-30042/-mnt-user-data-facundo-aztec-packages/09d80788-ac49-48f2-8869-f2ad28e7f3da/scratchpad/zisk-verify/emu_direct_stats.log`

Where its steps go:

| Part                                                                          | Steps | Share |
| ----------------------------------------------------------------------------- | ----- | ----- |
| `DeepQueryConsts::eval` (51 queries), mostly 18,360 `cubic_mul` at ~406 steps | 7.8 M | 38%   |
| `deep_denominators_inv`: extension-field inverses in software                 | 4.8 M | 23%   |
| `fri::verify_fold` (204 folds: `intt_tiny`, `eval_pol`)                       | 2.8 M | 14%   |
| Merkle paths (`verify_mt`, 408 paths; 9,238 `blake3f` precompile calls)       | 2.2 M | 11%   |
| `q_verify` (the constraint check)                                             | 1.2 M | 6%    |
| transcript, `DeepQueryConsts::new`, malloc/free, drops                        | 1.8 M | 9%    |

Precompiles are 3.5% of ZisK's cost estimate: the cost is field arithmetic, not hashing.

### 2.2 The proofs and keys

- **Uncompressed blake3 proof**: `/mnt/user-data/facundo/aztec-packages/aztec-rs/target/zisk-work/no-dma/proof`
  (412,800 bytes; 19 November; a leaf `vadcop_final`, 69 publics, 51,519 proof words). Copy it;
  do not modify it. Its program VK is `[8996958355639144401, 13599972763968789587,
16634679497966513966, 3268567568352971061]`.
- **Saved-proof format** (`zisk-verifier`'s `decode.rs`): u64 LE words
  `[minimal][n_publics][publics][proof][vadcop_final_vk(4)][hash tag]`, optionally followed by a
  40-byte seed trailer ending in `ZISKSEED`. `verify_saved_words`, the guest API, refuses the
  trailer: strip it on the host.
- **Pilfflonk test vector**: `/mnt/user-data/facundo/aztec-packages/l1-contracts/test/vendor/zisk/blake3_pilfflonk.json`,
  hex strings `programVK`, `rootCVadcopFinal`, `publicValues` (512 bytes), `proofBytes` (6,752
  bytes, 211 words). It is the release's sample proof, of another program, under the release's
  blake3 pilfflonk key, the key our main proof would be wrapped under.
- The installed proving key has the compressed stage (`hasCompressedFinal: true`,
  `~/.zisk/provingKey/zisk/vadcop_final_compressed/`) but **no const trees** (`*.consttree`)
  anywhere: whatever needs one writes it first.

### 2.3 Code to read or copy

- `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`:
  - `zisk-verifier-1.4.0-alpha`: `decode.rs`, `verifier.rs` (`verify_saved_words`, the shape
    checks), `blake3/vadcop_final.rs` (generated: `verifier_info`, `q_verify`, `verify_u64`),
    `blake3/vadcop_final_compressed.rs` (`verify_multiproof_stir`).
  - `proofman-verifier-1.4.0-alpha` (no_std): `verifier.rs` (`stark_verify`, `DeepQueryConsts`,
    `deep_denominators_inv`), `stir.rs`, `multiproof.rs`, `replay.rs`.
  - `proofman-fields-1.4.0-alpha`: Goldilocks, `extended_field` (cubic), `fri`, `merkle`,
    `blake3_core.rs` (calls `syscall_blake3f` in a ZisK guest), transcripts.
  - `ziskos-1.4.0-alpha`: syscalls (`src/syscalls/`: blake3f, keccakf, sha256f, arith256*mod,
    bn254_curve_add/dbl, bn254_complex*\*, poseidon2…), `zisklib` (pairing), free calls (hints).
- Pilfflonk: the vendored Solidity verifier
  `/mnt/user-data/facundo/aztec-packages/l1-contracts/src/vendor/zisk/blake3/PilfflonkVerifier.sol`
  (generated for this key: 12 G1 scalar multiplications, one 2-pair pairing check, ~2,000 field
  operations, keccak transcript); the adapter that computes its public input,
  `l1-contracts/src/core/verifiers/ZiskEpochVerifier.sol`, and its tests; the JS reference verifier
  `~/.zisk/zisk/pilfflonk-js/src/` (`verify.js`, `shplonk.js`, `qverifier.js`, `transcript.js`).
  The public input is `uint256(sha256(programVK ‖ publicValues ‖ rootCVadcopFinal)) mod r`
  (`L1_VERIFIERS_REPORT.md`, section "ZisK").
- This repo, `aztec-rs/`:
  - `zisk/program/` (the guests: `src/bin/*.rs`, `free_calls.rs` for ZisK free-call advice,
    `pairing.rs` for the BN254 pairing on `ziskos::zisklib::pairing_batch_bn254`),
  - `crates/aztec-crypto` (BN254 field and G1 with ZisK precompile backends, `msm`, `keccak`,
    `advice`), `crates/aztec-honk` and `crates/aztec-chonk` (verifiers with a `zisk` feature, their
    native/guest split, how they use advice),
  - `zisk/script` (host tool `aztec-zisk`: `InputArgs`, `proofs.rs`'s batches and `write_input`),
    `scripts/zisk.sh` (`--program` list, `build`, `execute --steps-only`, `--thin-lto`,
    `--cpu-list`), `zisk/README.md`.
  - Measured BN254 costs in ZisK (`HONK_VERIFIER_REPORT.md`, `CHONK_VERIFIER_REPORT.md` at the repo
    root): a pairing check 1.4–2.2 M steps; G1 MSMs ~6.5–11k steps per term; a precompile G1
    addition ~93 steps.

## 3. Rules for both tracks

1. **Soundness is critical.** An optimized verifier must accept exactly what the reference
   accepts. Keep every check of the reference (for option 1 and 2, every check of
   `verify_saved_words` for that stage). Every advised value (ZisK free calls, hints) is checked in
   the guest (an inverse by one multiplication, with zero handled). Tests: natively, the test
   vector verifies and a few tampered variants are rejected (a byte of the proof body, a public
   value, the key); in the guest, the vector verifies and one tampered proof panics. Keep the
   rejection tests to a few: do not build tamper tooling.
2. **Optimization scope:** algorithmic changes and low-hanging fruit, advice with checks, and at
   most one round of instruction-level tuning (ideally none). Measure every change on its own (thin
   build, `ziskemu -m`) and keep a table of before/after steps.
3. **Builds:** always thin LTO (`zisk.sh … --thin-lto`, or `CARGO_PROFILE_RELEASE_LTO=thin
CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`); never a fat build. Cargo builds and tests in release
   mode only (`cargo test --release --locked -p <crate>`); never debug, never the whole workspace.
   In a fresh worktree, run `aztec-rs/scripts/gen_ipa_srs.sh` once before building (it reads
   `~/.bb-crs`). `zisk.sh` sets `LIBCLANG_PATH`; without it, bindgen fails on `uint8_t`.
4. **Steps:** `ziskemu -e <elf> -i <input> -m` (prints `steps=…`); `-X` (and `-X -S` for
   per-function numbers) only for the final numbers and for a profile.
5. **Resources.** The host is shared (188 CPUs, other tenants, load often 200–300).
   - CPUs: track A `0-15,96-111`, track B `16-31,112-127`. Pass `--cpu-list <yours>` to `zisk.sh`;
     run every other build or heavy command under `taskset -c <yours>`, with `CARGO_BUILD_JOBS=32`
     and `RAYON_NUM_THREADS=OMP_NUM_THREADS=32`.
   - Memory: any job that may use more than a few GB (proving, compression) runs in
     `systemd-run --user --scope -p MemoryMax=50G -p MemorySwapMax=0 …` (as `zisk.sh prove`
     does); 60G only if 50 is not enough and `free -g` shows room. Record its peak
     (`/usr/bin/time -v`, or the scope's `memory.peak`).
   - Disk: `df -h /mnt/user-data/facundo` before any job that writes more than 5 GB; there are
     ~185 GB free; stay under ~40 GB per track, worktree builds included.
   - Check `uptime` and `free -g` before a heavy job. Never kill a process you did not start.
6. **Background jobs:** start long jobs in the background as soon as you can; wait for them on a
   log marker or the process's exit, with a timeout; never a `pgrep -f` loop. Stop everything you
   started before you finish.
7. **Shared state.** Do not write in the main checkout (`/mnt/user-data/facundo/aztec-packages`),
   except your report at its root. `~/.zisk` is shared with other sessions: only track A's
   compression may write there, and it cleans up (section 4, A0). Never run `ziskup`,
   `cargo-zisk setup`, `check-setup`, or anything else that rewrites `~/.zisk`.
8. **Commits** on your worktree's branch: conventional commits scoped `(aztec-rs)`, with the step
   counts, sizes and deltas in the messages. Stage explicit paths; never stage the `labs` gitlink.
   Do not push and do not merge into another branch.
9. **Report:** `/mnt/user-data/facundo/aztec-packages/ZISK_RECURSION_REPORT_A.md` (or `_B.md`),
   conclusion first: the steps of each guest before and after optimization, a table of every
   optimization with its delta, `-X` cost, ELF and input sizes, the top functions of the final
   profile, how every advised value is checked, what was not done and why, the resources used
   (peak memory, disk, wall time of heavy jobs), and your branch name and commits.

## 4. Track A: options 1 and 2

**A0, first and in the background: make the compressed proof.**

1. `cargo-zisk wrap --help` for the exact flags (`-p <proof> --minimal -o <out>`, proving key
   `~/.zisk/provingKey` by default). Copy the uncompressed proof into your worktree (e.g.
   `aztec-rs/target/zisk-work/recursion/proof`).
2. `touch` a marker file, note `du -sh ~/.zisk` and `df -h`, then run the compression in the
   background, logged to a file, in a 50G scope on your CPUs:
   `systemd-run --user --scope -p MemoryMax=50G -p MemorySwapMax=0 taskset -c 0-15,96-111 env
RAYON_NUM_THREADS=32 OMP_NUM_THREADS=32 cargo-zisk wrap -p <proof> --minimal -o <out> -v`.
3. When it ends: verify the result natively with `zisk_verifier::verify_saved` (expect hash
   blake3, compressed, the program VK of section 2.2, a STARK payload of at most 299,160 bytes).
   Then list what the run wrote (`find ~/.zisk -newer <marker>`), delete exactly those files, and
   record them, the wall time, the peak memory and the disk used in the report.
4. If `wrap --minimal` fails, record why. The fallback is proving a small program with
   compression: `scripts/zisk.sh prove --aggregate --minimal --thin-lto --cpu-list 0-15,96-111
--max-memory-gb 60 --avm-inputs <the smallest AVM input you find in aztec-rs/testdata>`. It
   takes ~10–15 minutes on CPU and writes the aggregation's const trees first (~55 GB in
   `~/.zisk`): check disk before, clean up the same way after.

**A1: option 1 in the repository.** A guest bin in `zisk/program/src/bin/` (e.g.
`zisk-final.rs`), a host input option in `aztec-zisk` that takes a saved ZisK proof, strips the
trailer, verifies it natively and writes the input, and a `--program` entry in `zisk.sh`. Reproduce
the baseline (about 20.65 M steps; small differences from the program's features are fine; say
which).

**A2: optimize option 1.** Copy the code you need to change (the generated blake3 module,
`proofman-verifier`, parts of `proofman-fields`) into a crate of this repo (e.g.
`crates/zisk-stark-verifier`) and point the guest at it. Candidates, from section 2.1:

- `deep_denominators_inv`: batch inversion (one inverse and three multiplications each), or ZisK
  free-call inverses checked by one multiplication each;
- the DEEP evaluation: fewer cubic multiplications (precompute per opening point, multiply by base
  field elements where an operand is in the base field, hoist work out of the query loop);
- FRI folds (`intt_tiny`, `eval_pol`) and allocations (malloc/free, `Vec` drops, copies).

**A3: option 2.** Once A0 has a compressed proof: a second guest bin (e.g.
`zisk-final-compressed.rs`) with the compressed stage's checks (`verify_saved_words` for
`minimal = true`: 68 publics, no leaf flag) and `blake3::vadcop_final_compressed::verify_u64`
(`verify_multiproof_stir`). Measure it as is, then with the optimizations of A2 that carry over.
The estimate before optimization was 12–17 M steps.

## 5. Track B: option 3

**B1: a native pilfflonk verifier in Rust** for the release's blake3 pilfflonk key, in a new crate
(e.g. `crates/zisk-pilfflonk`, with a `zisk` feature like `aztec-honk`'s). Port the vendored
Solidity verifier step by step (its constants and constraint check are generated for this key),
cross-checking against the JS verifier where the Solidity is unclear. Reuse `aztec-crypto`'s BN254
field, G1, MSM and keccak, and for the pairing what `aztec-honk` uses natively and
`zisk/program/src/pairing.rs` in the guest. Compute the public input from `programVK`,
`publicValues` and `rootCVadcopFinal` as the adapter does. Tests (release mode): the sample of
section 2.2 verifies; a changed proof byte, a changed public value and a changed program VK are
rejected.

**B2: the guest.** A bin in `zisk/program/src/bin/` (e.g. `pilfflonk.rs`) that reads the program
VK, the public values and the proof, verifies with the key compiled in (pin `rootCVadcopFinal`, a
release constant), and commits the program VK and a digest of the public values; a host input
option in `aztec-zisk` and a `--program` entry in `zisk.sh`. Measure the steps; check that one
tampered proof panics.

**B3: optimize.** Candidates: the 12 scalar multiplications as one MSM with shared doublings (and
GLV if `aztec-crypto` has it); batch inversion or checked free-call inverses for the field
inversions; field arithmetic on the `arith256_mod` precompile; the pairing on zisklib's; no copies.
The estimate before optimization was 2–3.5 M steps (1.4–2.2 M of them the pairing check).

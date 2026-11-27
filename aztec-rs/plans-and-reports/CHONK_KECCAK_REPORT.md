# Keccak transcript for Chonk, verified directly in the epoch guest: report

Results of `CHONK_KECCAK_PLAN.md`, 2026-11-22. M1's bb switch and M2's guest verifier are committed
(`2ce1c468d5`, `58ed922f28`), and so is the epoch programs split, which holds M3's direct-Chonk
epoch (`b50488a6b2`).

## Status

| Milestone | State |
|---|---|
| M1. bb: Chonk with a Keccak transcript, vectors, client timing | done |
| M2. Guest verifier on Keccak | done |
| M3. Epoch integration, before/after | done |
| Epoch programs split: `honk-epoch` and `chonk-epoch` on shared code | done, `b50488a6b2` |
| M4. The TripleIPA check through the IPA fold | done, `283d659500`: 189.0 M steps on epoch-32s (+56.1 M) |
| M5. The ECCVM's Grumpkin MSMs in the fold, with host advice | done, `ee619b6c1c`: 145.9 M steps on epoch-32s (−43.2 M) |

## Summary

- **bb proves Chonk with a Keccak transcript** when `BB_CHONK_TRANSCRIPT=keccak` is set, for
  all four segments and the TripleIPA. It's a change of 5 files.
  - Proof format, length, VKs and VK hashes don't change.
  - No client circuit changes, since no circuit verifies the final proof.
  - All 11 pinned flows prove and verify, natively and in wasm. Each transcript rejects the
    other's proofs.
- **Client proving is not slower.**
  - Native, 4 cores: wall −2.2%, `Chonk::prove` +0.9%.
  - Wasm under V8, 4 threads: −2.2% on the sum of medians.
  - All of these are within the run-to-run noise of this shared host (14–28% per flow).
  - The hashing is milliseconds of a multi-second prove.
- **The guest verifier is 4–7 times cheaper.**
  - Alone: 12.18 M → **2.99 M** steps (private-only), 17.64 M → **3.18 M** (public).
  - In a batch of 16: **2.34 M** and **2.54 M** per proof.
  - The verifier has no Poseidon2 left. The ECCVM's Grumpkin MSMs (1.42 M) are now half of it.
- **Epoch-32 (39 txs): 879.4 M → 415.4 M steps (−53%)**, 52 → 25 ZisK main segments.
  - Chonk verification drops from 63% of the epoch (≈ 552 M) to 21% (88 M).
- **The tx hashes are now 69% of the epoch.** The guest computes them in place of the dropped tx
  base: 287.6 M steps of Poseidon2 over the kernels' 1,282 or 2,785 public inputs, 4.5 M or 9.8 M
  per tx. This is the next thing to change, and it's a protocol question rather than a transcript
  one.
- **The two routes are now two programs on shared code**, `honk-epoch` (tx base proofs, HEAD's
  route, input unchanged) and `chonk-epoch` (M3's direct route). Both give the same output on the
  same epoch, checked on `testdata/epoch`, `epoch-32` and `epoch-72`. The steps don't change:
  `chonk-epoch` takes 415,410,975 on epoch-32k, against M3's 415,411,767.
- **The TripleIPA check is in `chonk-epoch` (M4): +56.1 M steps on epoch-32s, 189.0 M in all.**
  That is 44.6 M once (42.8 M of it the SRS MSM) and 0.29 M per tx, about twice the per-tx
  estimate. The three-point MSM of each combined commitment and the relation MSM take most of
  the per-tx part, and M5 changes both.
- **M5 moves the ECCVM's Grumpkin MSMs into the fold, with host advice: 189.0 M → 145.9 M
  steps on epoch-32s (−22.8%)**, and emulation 32.6 s → 16.4 s. `reduce` drops from 2.10 M to
  0.68 M per tx, and the fold rises from 0.29 M to 0.61 M per tx, as the plan estimated.
- **Per tx, without the final IPA check, on the same commit: `honk-epoch` 0.84 M, `chonk-epoch`
  1.73 M.** The epochs take 111.2 M and 145.9 M ("The two routes, per transaction"). The tx base
  route also needs two tx base proofs per tx, proved outside the guest.
- **Not done:** SP1 chonk-epoch.

## M1: bb

**The change** (5 files):
- `transcript.hpp`: `BaseTranscript::set_keccak_oracle(bool)`, for `FrCodec` transcripts only.
  When set, each challenge is `crypto::Keccak::hash` (the UltraKeccak hash) over the canonical
  `uint256_t` of each buffered element, instead of Poseidon2. Proof encoding, proof length, VKs and
  VK hashes don't change.
- `chonk_transcript_is_keccak()`: `BB_CHONK_TRANSCRIPT=keccak` in the environment.
- It is set on the final proof's four native transcripts only: the shared one in `Chonk::prove`,
  the TripleIPA prover's in `ECCVMProver::prove_triple_ipa`, and the native verifier's two
  (`ChonkVerifier<false>::reduce_to_triple_ipa_opening`,
  `DeferredTripleIpaOpening::reduce_to_accumulator`). The accumulation transcripts, the batch
  merge and every recursive verifier are untouched.
- `cmake --build build --target bb`: 116 steps, 1 min 52 s.

**Vectors:**
- `BB_CHONK_TRANSCRIPT=keccak scripts/gen_chonk_vectors.sh -o corpus/chonk-keccak` proved all 11
  pinned flows, and `bb verify` accepted each (80 s at 32 CPUs).
- The proofs have the usual 2,503 / 4,006 fields, and their VKs are byte-identical to the
  Poseidon2 vectors' (so `EMBEDDED_VKS` holds).

| `bb verify` (new bb) | default | `BB_CHONK_TRANSCRIPT=keccak` |
|---|---|---|
| Keccak proof (both kinds) | rejects | accepts |
| Poseidon2 proof of `corpus/chonk` (old bb, `d1541092fd`) | accepts | rejects |

**Client-side proving time, native.**
- Setup: `bb prove --scheme chonk --print_bench` on the 11 flows, 3 runs per transcript (order
  alternating per run), on 4 cores (`taskset -c 4-7`, `HARDWARE_CONCURRENCY=4`).
- Result: it cannot resolve the difference on this host.
  - Run-to-run spread of `Chonk::prove` per flow: median 28% (Poseidon2) and 18% (Keccak), up to 60%.
  - Cores 4–7 were 25–75% busy with other tenants' niced processes (load average ~150 of 188
    CPUs), and there is no `perf` for instruction counts.
  - Sums of the per-flow medians: wall 113.9 s → 111.4 s (−2.2%); `Chonk::prove` 38.16 s →
    38.49 s (+0.9%). Both are within the noise.
- Expected effect: a proof's transcript hashes 2,505 (private-only) or 4,008 (public) elements
  in 70 hashes, plus the TripleIPA's ~150. That is milliseconds natively against `Chonk::prove`'s
  3–4 s.

**Client-side proving time, wasm.**
- bb.js passed no environment to the wasm module. For the prototype,
  `bb.js/src/backends/node/index.ts` forwards `BB_CHONK_TRANSCRIPT` into the module's WASI environ
  (`wasmEnv()`, both wasm backends).
- Check: a proof made by the threaded wasm with `BB_CHONK_TRANSCRIPT=keccak` verifies with native
  `bb verify` under Keccak and is rejected under Poseidon2.
- Setup: bb.js's `scripts/bench_v8_flow.mjs` (threaded wasm under Node/V8, `PROVE_MS`, which
  includes `AztecClientBackend`'s own verification) on the 11 flows, 3 runs per transcript (order
  alternating), 4 threads on cores 4–7. Every run's proof verified (`VERIFY=1`).

| Flow | Poseidon2 (ms, median) | Keccak (ms, median) | |
|---|---|---|---|
| deploy_ecdsar1+sponsored_fpc | 14,394 | 14,931 | +3.7% |
| deploy_schnorr+sponsored_fpc | 13,743 | 13,331 | −3.0% |
| ecdsar1+amm_add_liquidity_1_recursions+sponsored_fpc | 20,077 | 24,246 | +20.8% |
| ecdsar1+deploy_tokenContract_with_registration+sponsored_fpc | 19,961 | 18,999 | −4.8% |
| ecdsar1+storage_proof_7_layers+sponsored_fpc | 54,591 | 48,120 | −11.9% |
| ecdsar1+token_bridge_claim_private+sponsored_fpc | 13,724 | 13,051 | −4.9% |
| ecdsar1+transfer_0_recursions+private_fpc | 18,976 | 17,373 | −8.4% |
| ecdsar1+transfer_0_recursions+sponsored_fpc | 11,524 | 12,359 | +7.2% |
| ecdsar1+transfer_1_recursions+private_fpc | 19,231 | 20,551 | +6.9% |
| ecdsar1+transfer_1_recursions+sponsored_fpc | 14,953 | 12,529 | −16.2% |
| schnorr+deploy_tokenContract_with_registration+sponsored_fpc | 15,248 | 16,113 | +5.7% |
| **Sum of medians** | **216.4 s** | **211.6 s** | **−2.2%** |
| Sum of per-flow minimums | 194.3 s | 191.1 s | −1.6% |

- Reading: run-to-run spread is 14% per flow and transcript (median), up to 34%, so the per-flow
  differences (−16% to +21%) are noise.
- Both sums put Keccak about 2% faster, within the noise.
- What can be said: Keccak doesn't make client proving slower, and any gain is too small to
  measure on this host.

## M2: guest verifier

**The change:**
- **`avm-sim-chonk`:** an `Oracle` (Poseidon2 or Keccak) per transcript. The Keccak oracle is
  Keccak-256 of the round's elements' 32-byte big-endian encodings (the proof's own bytes), with
  the digest reduced mod r by a new `Fr::from_hash`. That function is `avm-sim-honk`'s
  `fr_from_hash` moved to `avm-sim-crypto`; honk's now calls it.
  - `reduce`, `verify`, `pairing_points` and `batch::verify_encoded` take the oracle.
  - `PROGRAM_ORACLE = Keccak` is what the zkVM programs, the epoch and the host tools' native
    comparisons use.
  - `host::oracle_from_env()` follows `BB_CHONK_TRANSCRIPT` like bb, for the CLI
    (`avm-sim chonk verify [--transcript poseidon2|keccak]`) and the generated-vector tests.
  - `stats` counts Keccak-f permutations.
- **Other crates:** `avm-sim-ipa`'s transcripts (bb's Poseidon2 IPA proofs) pass
  `Oracle::Poseidon2`.
- **Not built:** SP1's program and host tool got the one-argument change only.

**Native checks:**
- The Rust Keccak transcript matched bb's on the first build.
- `BB_CHONK_TRANSCRIPT=keccak AVM_SIM_CHONK_VECTORS_DIR=corpus/chonk-keccak cargo test --test chonk`
  verifies all 11 Keccak vectors, and rejects each with Poseidon2.
- The committed Poseidon2 vectors' tests, `avm-sim-chonk`/`-honk`/`-crypto`/`-ipa` unit tests and the
  `ipa` and `honk` integration tests pass.
- Native verification takes 0.087 s, against 0.109 s with Poseidon2.

**ZisK** (thin LTO, `ecdsar1+transfer_0_recursions+{sponsored,private}_fpc`, digests equal to the
native run's):

| | Poseidon2 (`98014ecc5d`) | Keccak | |
|---|---|---|---|
| private-only, alone | 12,175,626 | **2,988,548** | −75.5% |
| public, alone | 17,635,483 | **3,176,614** | −82.0% |
| private-only, per proof in a batch of 16 | 11,535,035 | **2,344,464** | −79.7% |
| public, per proof in a batch of 16 | 16,999,578 | **2,535,823** | −85.1% |

(The Poseidon2 batch figures are `98014ecc5d`'s commit message.) The chonk ELF is 1,056,840 bytes,
up 1,136 bytes.

**Where a Keccak verification's steps go** (private-only alone, `ziskemu -X -S` on the plain thin
ELF):

| Part | Steps | Share |
|---|---|---|
| Grumpkin MSMs (the ECCVM's 4, 149 terms) | 1.42 M | 47.5% |
| The pairing check (zisklib) | 0.46 M | 15.6% |
| G1 MSMs (the two pairing-point MSMs) | 0.37 M | 12.3% |
| Transcript (Keccak-256, 625 Keccak-f) | 0.12 M | 3.9% |
| Decoding the proof's fields | 0.11 M | 3.8% |
| The rest (relations, sumcheck, PCS scalars, Oink) | 0.52 M | 17% |

The public proof: 979 Keccak-f and 0.17 M of transcript; the Oink's 2,813 public inputs add 0.12 M
to reading and decoding. Poseidon2 is gone from the verifier: the VK hash is compiled in.

## M3: epoch

**Fixtures:**
- **Before:** `corpus/epoch-32` (Poseidon2 Chonk proofs), as a direct-Chonk input:
  `avm-sim epoch chonk-input corpus/epoch-32 corpus/epoch-32-raw -o corpus/epoch-32-chonk.bin`.
  It ran on the guest as it was before M2 (the uncommitted direct-Chonk epoch, Poseidon2).
- **After:** a new epoch with Keccak Chonk proofs from the PXE. The run was
  `BB_CHONK_TRANSCRIPT=keccak gen_epoch_fixture.sh -x -R corpus/epoch-32k-raw -s 16,15,0,1`
  (8 min), then `-c -r corpus/epoch-32k-raw -o corpus/epoch-32k`, giving `corpus/epoch-32k-chonk.bin`.
  - It has the same shape: 39 txs, 19 private and 20 public, in blocks of 18, 19, 0 and 2.
  - The txs themselves differ.
- **Same commands, both runs:** `zisk.sh execute --steps-only --program epoch --thin-lto`, then
  `ziskemu -X -S` on the plain ELF. Both public outputs equal the native digests.

**Script changes:**
- `gen_epoch_fixture.sh -x` stops after the e2e test, and the PXE proves with the script's bb
  (`BB_BINARY_PATH`).
- `-c` skips the tx base circuits and writes `<dir>-chonk.bin`:
  - each tx's `public_inputs` come from `avm-sim epoch tx-base-output`, which uses
    `avm_sim_epoch::tx_base_output`, factored out of `verify_chonk_proofs`;
  - the loader skips the IPA fold when there are no tx base proofs.
- Checks: `-c` on `corpus/epoch-32-raw` reproduces `corpus/epoch-32-chonk.bin` byte for byte, and
  `tx-base-output` reproduces all 39 tx base outputs of `corpus/epoch-32`.

| ZisK steps (thin LTO) | before: epoch-32, Poseidon2 | after: epoch-32k, Keccak |
|---|---|---|
| **Total** | **879,406,271** (22.5 M per tx) | **415,411,767** (10.7 M per tx), −52.8% |
| ZisK main segments (16.8 M) | 52.3 | 24.7 |
| **Chonk verification** (`reduce` × 39, `pairing_points`, one pairing) | ≈ 552 M, **62.8%** | **88.3 M, 21.3%** |
| — `reduce`, per tx | 545.6 M (14.0 M) | 81.9 M (2.10 M) |
| **Tx hash and anchor hash** (`tx_base_output`, Poseidon2) | 287.6 M, 32.7% | 287.6 M, **69.2%** |
| Everything else (state transition, AVM, trees, blobs) | ≈ 40 M | ≈ 40 M |
| Poseidon2 permutations | 73,400 | 29,265 |
| Keccak-f permutations | 416 | 31,899 |

The epoch ELF is 1,912,472 bytes, up 904 bytes.

**The tx hash is now the largest cost.**
- The tx base circuit used to compute it in-circuit. Here the guest does: a Poseidon2 hash of all
  the kernel's public inputs (1,282 or 2,785 fields).
- That is 4.5 M steps per private tx and 9.8 M per public tx, about twice a Keccak Chonk
  verification.
- Keccak in the transcript does not touch it: the tx hash is the protocol's.
- Against the tx base route: epoch-32 there was 61–77 M steps in RUNPOD_DEPLOY, from before the
  guest checked IPA claims, plus about 60 M for that check. The direct route is 415 M plus about
  47 M for the TripleIPA check (below); without the tx hashes it would be about 175 M.

## Epoch programs split

The two routes were one crate with the chonk route switched in destructively. They're now three
crates and two programs, so each can change without flags in the other. Layout and commands are in
the plan's "Epoch programs split" section.

| | |
|---|---|
| `avm-sim-epoch` | shared: input, kernels, ties, state transition, blobs, output; `run` takes a `Route` |
| `avm-sim-epoch-honk` (`HonkEpoch`) | tx base proofs and their IPA fold; the tx base VKs moved here |
| `avm-sim-epoch-chonk` (`ChonkEpoch`) | the Chonk proofs, on either oracle; `tx_base_output` |
| ZisK programs | `honk-epoch.rs`, `chonk-epoch.rs` |
| SP1 programs | `honk-epoch.rs` |

**Removed:** `avm-sim epoch chonk-input`, the `.bin` epoch inputs (`input::to_file`/`from_file`) and
the empty-frame checks. `chonk-epoch` reads a fixture directory whose tx directories hold
`chonk_proof`. `gen_epoch_fixture.sh` now copies it into every tx directory, and `-c` writes no
`proof`. `corpus/epoch-32k`, `epoch-32` and `epoch-72` got theirs from their raw directories.
`testdata/epoch` has its 10 Poseidon2 ones (1.0 MB).

**Checks:**
- **The same output on both routes:**

  | Epoch | `honk-epoch` | `chonk-epoch` |
  |---|---|---|
  | `testdata/epoch` (10 txs) | `f052864e…` (the pinned digest) | the same, Poseidon2 (`tests/chonk_epoch.rs`) |
  | `corpus/epoch-32` (39 txs) | `9e9adba7…` | the same, Poseidon2 |
  | `corpus/epoch-72` (79 txs) | `08e8a437…` (earlier runs) | the same, Poseidon2 |
  | `corpus/epoch-32k` (39 txs) | (no tx base proofs) | `ddf6d6f6…`, Keccak: M3's ZisK output |

- **`tests/chonk_epoch.rs`, 5 tests:**
  - both routes give the same output;
  - `tx_base_output` reproduces all 10 tx base outputs;
  - the program's Keccak oracle rejects the Poseidon2 proofs;
  - a tampered Chonk proof is rejected;
  - exchanged hiding VKs are rejected.
- `tests/epoch.rs` runs `honk-epoch` unchanged. Two of its tests failed at first because a test
  helper removed its temporary fixture before the route read the tx files; fixed.
- The workspace's tests (`cargo test --release --locked`): 348 pass, none fail.
- Clippy (`--all-targets`) is clean, and `cargo fmt` was run on the three workspaces.
- **ZisK (thin LTO), outputs equal to the native digests:**

  | Program, epoch | Steps | ELF |
  |---|---|---|
  | `chonk-epoch`, epoch-32k | 415,410,975 (M3: 415,411,767) | 1,906,176 B |
  | `honk-epoch`, `testdata/epoch` | 71,927,584 (HEAD's `epoch`: 71,924,671) | 18,210,808 B (HEAD: 18,204,152) |

  HEAD's `epoch` guest was built in a scratch worktree (thin LTO) and run on the very `input.bin`
  that `honk-epoch` ran. It commits the same digest, so the honk input is unchanged byte for
  byte, and the split costs +2,913 steps (+0.004%).

- **SP1 `honk-epoch`, `testdata/epoch`:** 313,612,762 cycles, public values equal to the native
  digest, with `sp1.sh`'s default build (portable executor). The `--no-profiling` build's native
  executor crashed with SIGBUS: it maps guest memory in this host's 2 GB `/dev/shm`, as
  `sp1_runpod_prepare.sh` notes. The SP1 lockfiles gained only the new path crates.
- **Not regenerated:** `l1-contracts/test/fixtures/epoch_program_keys.json` (program keys,
  `gen_epoch_program_keys.sh`). It was already stale: 41 guest commits came after it. The split
  changes the `honk-epoch` ELF again. Its digest and public values don't change.

The RunPod scripts were updated by a separate agent:
- `zisk_runpod_prepare.sh --program honk-epoch|chonk-epoch`, one program per bundle. It ships
  `elf/<program>.elf` and records the program in BUILD_INFO, and `zisk_runpod.sh` uses the
  bundle's ELF.
- chonk-epoch needs `--epoch <name>`, since epoch-72 has no Keccak proofs.
- The SP1 scripts call `honk-epoch-execute`/`-prove`.
- Static checks only (`bash -n`); no pod run.

## M4: the TripleIPA check, through the IPA fold

`chonk-epoch` now checks every Chonk proof's TripleIPA opening, the one check it skipped, through
the IPA fold, as `honk-epoch` checks its tx bases' IPA claims. Committed: `283d659500`.

**Code:**
- **`avm-sim-ipa`:**
  - `read_triple_ipa` follows bb `TripleIPA::compute_ipa_verifier_claim` and the transcript of
    `reduce_to_accumulator_internal`, on the proof's own transcript and oracle. It absorbs the
    claim, receives the three cross-sums, draws the three zetas, then computes
    `C = Σ zeta_k·C_k` (a three-point MSM, since the transcript absorbs `C`) and
    `v = Σ zeta_k²·v_k + Σ zeta_j·zeta_k·cross_jk`. Then it runs the IPA rounds, and computes
    `b_0 = zeta_F·<eq(u), s> + zeta_shift·<b_sh, s> + zeta_P·s(x)` in O(log n).
  - Standard claims and TripleIPA openings now reduce to one `Opening` (commitment, evaluation,
    `b_0`, rounds), which `Terms`, the fold and the single check share. The standard entry points
    don't change. honk-epoch's ZisK steps were not re-measured.
  - New: `verify_triple_ipa` (bb `TripleIPA::reduce_verify`), `fold_triple_ipa`,
    `verify_folded_triple_ipa`, and on the host `prove_folded_triple_ipa` and
    `folded_triple_ipa_slopes`. The SHA-256 seed covers each TripleIPA claim's 44 fields and its
    70 proof fields.
  - The folded claim's own IPA proof keeps its Poseidon2 transcript, as in honk-epoch.
- **`avm-sim-epoch-chonk`:**
  - Its tail is now the folded claim's IPA proof and its SRS MSM's slopes, the same two frames as
    honk-epoch's.
  - `ChonkEpoch::verify` collects each `reduced.triple_ipa` and checks them all after the pairing.
  - The loader reduces each Chonk proof natively, then proves the fold and records the slopes. It
    now takes the route, for its VKs and oracle.
- Docs: the crate docs, the `chonk-epoch` program, `avm-sim-chonk`'s, the README crate table,
  `zisk.sh` and `zisk/README.md`. The README's example moves from `epoch-32k` to `epoch-32s`.

**Native checks:**
- **The committed vectors** (`testdata/chonk`, Poseidon2, and `testdata/chonk-keccak`, Keccak):
  - each TripleIPA proof verifies: `G_0 == <s, SRS>` and the relation hold, so the transcript is
    bb's;
  - each is rejected with the other oracle;
  - one changed field is rejected: a cross-sum, `a_0`, an `L_j` (negated), each evaluation, the
    univariate and multilinear challenges, a commitment (negated), and a proof one field short.
- **Every flow of `corpus/chonk` and `corpus/chonk-keccak`** (11 each) verifies alone, and all 11
  verify through one fold.
- **Folds:**
  - three openings verify with the host's proof, with and without its slopes;
  - another fold's proof is rejected, and so is the other oracle;
  - each changed member above is rejected, by the host's prover and by the verifier.
- **`tests/chonk_epoch.rs`** (8 tests, 3 new):
  - the route verifies `testdata/epoch` with the fold, and still rejects at the tx hash;
  - one changed field of one tx's TripleIPA proof is rejected;
  - a changed folded proof is rejected;
  - without the slopes the route verifies the same.
- A unit test checks `<eq(u), s>` and `<b_sh, s>` against the explicit 2^15-entry tensors.
- `avm-sim epoch run corpus/epoch-32s --program chonk-epoch` gives the same digest as before,
  `0xcfefb3e4…`.
- `cargo test --release --locked`: 358 pass (350 + 8), none fail. Clippy is clean.

**ZisK, `corpus/epoch-32s`, thin LTO.** The public output equals the native digest. The split is
`ziskemu -X -S` on the plain ELF.

| ZisK steps | before M4 | after M4 |
|---|---|---|
| **Total** | **132,950,235** (3.4 M per tx) | **189,047,929** (4.85 M per tx), +42.2% |
| ZisK main segments (16.8 M) | 7.9 | 11.3 |
| Chonk verification (`reduce` × 39, `pairing_points`, the pairing) | 88.3 M | 88.3 M |
| **The TripleIPA check** (`verify_folded_triple_ipa`) | — | **56.01 M** |
| — the SRS MSM, once, with the slopes | — | 42.80 M |
| — the folded claim's other checks, once (its transcript, `s`, the relation) | — | 1.85 M |
| — the TripleIPA reductions (`read_triple_ipa` × 39) | — | 5.51 M (141 k per tx) |
| — the fold (`fold_openings`: relation MSM 5.39 M, seed, `s_i(r)`, the `G_0` MSM) | — | 5.86 M (150 k per tx) |
| `tx_base_output` | 5.06 M | 5.06 M |
| Everything else | 39.6 M | 39.6 M |
| Keccak-f permutations | 31,899 | 33,693 (+46 per tx) |
| SHA-256 compressions | 41,436 | 43,663 (the seed: +2,227) |
| Poseidon2 permutations | 2,572 | 2,604 (the folded proof's transcript) |
| Emulation (`ziskemu -m`) | 23.8 s | 32.6 s |
| ELF | 1,904,968 B | 18,817,512 B (the SRS table) |
| Input | — | 23.0 MB: 18.9 MB of slopes (589,793), 2 KB folded proof, 4.2 MB the rest |

**Against the plan's estimate** of ~41 M fixed plus ~0.15 M per tx, ≈ 47 M:
- **Fixed: 44.6 M.** The 41.4 M it came from is the intercept of a fit over claim counts in the
  IPA program, not a function's steps, so the two don't compare exactly.
- **Per tx: 0.29 M**, about twice the estimate:
  - **The three-point MSM of `C` is most of the reduction.** `msm` has 42 calls for 4.93 M, and
    39 of them are `C`'s. The other three are the folded claim's.
  - **The relation MSM is 138 k per tx**, over 33 points per tx (1,288 in all).
  - The TripleIPA's Keccak transcript is about 26 k per tx (`read_inner_product`), as estimated.
- The plan's fallback for a high per-tx cost, the host giving `C` as advice, is part of M5,
  which replaces this MSM anyway.

**Epoch totals with the IPA check, both routes:**

| Route | Epoch (39 txs) | In the guest | Outside the guest |
|---|---|---|---|
| Tx base (`honk-epoch`), measured in `IPA_ACCUMULATION_REPORT.md` | epoch-32 | 108.0 M | two tx base proofs per tx, Poseidon2 tx hashes in-circuit |
| Direct (`chonk-epoch`), SHA-256 tx hashes, M4 | epoch-32s | **189.0 M** | nothing |

The two epochs have the same shape (19 private-only and 20 public txs in 4 checkpoints), but
different txs.

## M5: the ECCVM's Grumpkin MSMs in the fold's relation MSM, with host advice

Each Chonk proof's ECCVM no longer makes its four Grumpkin MSMs (93, 26, 25 and 5 terms), which
only built the TripleIPA claim's three commitments. The host gives the three commitments and their
combination `C`, the TripleIPA transcripts absorb them, and the fold's one relation MSM checks
them against their terms for the whole epoch. Committed: `ee619b6c1c`.

**Design** (user, 2026-11-22: as modular and conceptually separate as possible, no tangled code
for performance):
- **`avm-sim-chonk`:**
  - Shplonk is split into its transcript (`shplonk_challenges`), its scalars (`shplonk_scalars`)
    and its batched claim (`shplonk_batch_claim`).
  - The ECCVM verifier reads the proof and makes every check once (`read_eccvm`). Two finishers
    follow:
    - `eccvm_verify` computes the claim, as bb does. The `chonk` program and `avm-sim chonk verify`
      keep it.
    - `eccvm_verify_deferred` returns its terms.
  - `TripleIpaTerms` is the claim with its three commitments as combinations of one list of
    points: the 93 unshifted commitments, then Shplonk's own points, with the translation
    commitment expanded onto its five columns. That is 117 points per proof, and a proof's
    repeated points (the shifted sources, the translation columns) merge by construction.
    `commitments`, `claim` and `combine` are its only operations.
  - `reduce_deferred` is `reduce` with the deferred finisher: both run one generic body.
- **`avm-sim-ipa`:** the TripleIPA code moved to its own module, `triple_ipa` (`verify`, `fold`,
  `verify_folded`, and the new `advice`, `fold_advised`, `verify_folded_advised`, and the advice's
  encoding). lib.rs keeps the generic parts: openings, the relation MSM's `Terms` (with a plain
  `add`), the seed, `Folded::new` and `fold_openings`.
- **`fold_advised`**, for each opening, with its own power of `rho` for each equation:
  - the IPA relation on the advised `C` (M4's);
  - each advised commitment minus its terms (`TripleIpaTerms::combine` of three weights);
  - `C − Σ zeta_k·C_k` on the advised points.

  The SHA-256 seed covers each proof's binding challenge, which fixes every point and scalar of
  its terms, and its advised points, claim and TripleIPA proof.
- **Not done, by that choice:** the ECCVM VK's four commitments and the SRS's first point are the
  same in every proof but are not merged across proofs (5 of 156 terms per proof).
- **Input:** a new bytes frame before the IPA proof, four points per transaction (256 B). The
  loader runs `reduce_deferred` natively and computes the advice from the terms.

**Native checks:**
- **The deferred reduction is the in-place one** on the four committed vectors: the same public
  inputs, IO, pairing terms and TripleIPA proof, and the terms combine to the in-place claim.
- **Advised folds:**
  - the committed vectors on both transcripts;
  - all 11 flows of `corpus/chonk` and of `corpus/chonk-keccak` in one fold each.

  They verify with the host's proof, with and without the slopes. The advice equals the in-place
  claim's commitments.
- **Rejected, by the host's prover and by the verifier:**
  - each of the four advised points alone, negated, so still on the curve;
  - another proof's advice;
  - a point and a scalar of the terms;
  - a claim evaluation;
  - the other transcript.
- **`tests/chonk_epoch.rs`:** 2 new tests reject changed advice and advice for another number of
  transactions. The earlier 8 pass.
- `avm-sim epoch run corpus/epoch-32s --program chonk-epoch`: the same digest, `0xcfefb3e4…`.
- `cargo test --release --locked`: 362 pass (358 + 4), none fail. Clippy and fmt are clean.

**ZisK, `corpus/epoch-32s`, thin LTO.** The public output equals the native digest. The split is
`ziskemu -X -S` on the plain ELF.

| ZisK steps | M4 | M5 |
|---|---|---|
| **Total** | **189,047,929** (4.85 M per tx) | **145,863,332** (3.74 M per tx), **−22.8%** |
| ZisK main segments (16.8 M) | 11.3 | 8.7 |
| `reduce` × 39 | 82.0 M (2.10 M per tx) | **26.6 M (0.68 M per tx)** |
| — the ECCVM | 63.5 M (1.63 M per tx) | 8.0 M (0.20 M per tx) |
| The TripleIPA check | 56.0 M | 68.2 M |
| — the folded claim's check, once (the SRS MSM 42.80 M) | 44.6 M | 44.4 M |
| — the fold, per tx | 11.4 M (0.29 M) | 23.8 M (0.61 M) |
| — of which the relation MSM | 5.39 M, 1,288 terms | 21.15 M, 6,085 terms |
| — of which the TripleIPA reductions | 5.51 M (141 k per tx, `C`'s MSM in it) | 1.24 M (32 k per tx) |
| Pairing, `tx_base_output`, everything else | 51.0 M | 51.1 M |
| arith256_mod calls | 10,349,077 | 7,668,740 |
| Free calls (inverses) | 472,585 | 178,913 |
| Emulation (`ziskemu -m`) | 32.6 s | **16.4 s** |
| ELF | 18,817,512 B | 18,837,112 B |
| Input | 23,047,720 B | 23,057,680 B: +9,984 B of advice (256 per tx) |

**Against the plan's estimate:**

| | Estimate | Measured |
|---|---|---|
| `reduce` per tx | 2.10 M → about 0.7 M | 2.10 M → 0.68 M |
| The fold over M4's, per tx | about +0.35 M | +0.32 M |
| Net per tx | about −1.0 M | −1.11 M |
| Epoch (39 txs) | about −40 M | −43.2 M |

- **Emulation halves** although the steps fall by 23%. The ECCVM's small MSMs added their
  buckets with one free-call inverse each (about 44 µs of emulation each), and the relation MSM
  needs far fewer of those per term.
- **The relation MSM** is 3.5 k steps per term at 6,085 terms (4.2 k at 1,288). It takes its
  inverses from free calls. The folded claim's SRS MSM is the only one that takes host-recorded
  slopes.

## The two routes, per transaction (2026-11-22, `ee619b6c1c`)

`honk-epoch` re-measured on `corpus/epoch-32`, on the same commit as M5:
- `zisk.sh execute --steps-only --thin-lto`, then `ziskemu -X -S` on the plain ELF;
- 111,207,058 steps, the public output equal to the native digest;
- emulation 10.0 s, ELF 18,183,968 B, input 21,986,208 B.

Both epochs have 39 txs, 19 private-only and 20 public, in 4 checkpoints; the txs differ.

**Epoch totals:**

| Route | Epoch | In the guest | Outside the guest |
|---|---|---|---|
| Tx base (`honk-epoch`) | epoch-32 | **111.2 M** | two tx base proofs per tx |
| Direct (`chonk-epoch`), M4 | epoch-32s | 189.0 M | nothing |
| Direct (`chonk-epoch`), M5 | epoch-32s | **145.9 M** | nothing |

Two parts are about the same in both routes:
- the final IPA check (the folded claim's, with its SRS MSM): 44.5 M and 44.4 M;
- the rest of the epoch (state transition, AVM, trees, blobs): 33.8 M and 34.1 M.

So the 34.7 M between them is per transaction.

**Per tx, without the final IPA check:**

| Per tx | `honk-epoch`, epoch-32 | `chonk-epoch` (M5), epoch-32s |
|---|---|---|
| Proof decoding | (in `reduce`) | 0.14 M |
| Proof check (`reduce`) | 0.26 M | 0.68 M |
| The batch's MSM and its one pairing, per tx | 0.07 M | 0.16 M |
| IPA, the per-tx part | 0.50 M | 0.61 M |
| — the opening's transcript | 0.35 M (Poseidon2) | 0.03 M (Keccak) |
| — its share of the fold | 0.15 M | 0.58 M |
| Tx hash and anchor hash | — (the tx base's outputs) | 0.13 M |
| **Total** | **0.84 M** | **1.73 M** |

- **The Chonk proof check is most of the difference (+0.42 M per tx).** A Chonk proof is a
  much larger proof than a tx base proof, and it is larger to decode (about 3,300 fields: the
  0.14 M).
- **The IPA parts split the other way.** The tx bases' IPA claims carry Poseidon2 transcripts, at
  0.35 M per tx. The TripleIPA's is Keccak, but its fold is heavier because of the ECCVM's terms
  (M5).
- **`EPOCH_PROGRAM_REPORT.md`'s honk figures are stale.** It had `reduce` at 0.52–0.86 M per
  proof, now 0.26 M, and the batch's MSM and pairing at 0.54 M per tx, now 0.07 M.
  `IPA_ACCUMULATION_REPORT.md`'s epoch-32 total was 108.0 M.
- **What the guest totals leave out:** the tx base route also needs two tx base proofs per tx,
  each verifying the Chonk proof in-circuit, proved outside the guest. The direct route proves
  nothing outside it.

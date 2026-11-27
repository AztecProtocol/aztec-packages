# Keccak transcript for Chonk, verified directly in the epoch guest: plan

Prototype. Results go to `CHONK_KECCAK_REPORT.md`.

**Status (2026-11-22).**
- Committed: M1's bb switch (`2ce1c468d5`) and M2's guest verifier on either transcript, with the
  `chonk` programs on Keccak (`58ed922f28`).
- Committed: the epoch programs split (`b50488a6b2`, [below](#epoch-programs-split-done)):
  `honk-epoch` (tx base proofs) and `chonk-epoch` (the Chonk proofs, M3), on shared code. M4 and
  M5 go into the chonk route only.
- Since then, `chonk-epoch` computes the tx hashes with SHA-256 (`TX_HASH_REPORT.md`): measure M4
  and M5 on `corpus/epoch-32s` (132,950,235 steps before them), not `corpus/epoch-32k`, which the
  program now rejects.
- M4 (the TripleIPA check through the IPA fold) is done, `283d659500`: epoch-32s takes
  189,047,929 steps (+56.1 M: 44.6 M once, 0.29 M per tx; see the report's M4 section).
- M5 is done, `ee619b6c1c`; results in the report's M5 section. Its estimates below still
  use epoch-32k's figures. As implemented (user, 2026-11-22: modular over performance):
  - the deferred claim is one list of points (117 per proof) with three scalar vectors, so a
    proof's equal points merge by construction; the fixed points are not merged across proofs;
  - `avm-sim-chonk::reduce_deferred`, and the TripleIPA code in its own module,
    `avm_sim_ipa::triple_ipa`.

## Context

The `chonk-epoch` program (crate `avm-sim-epoch-chonk`) verifies each transaction's
Chonk proof in the guest instead of a tx base proof. It does not yet check the TripleIPA claims
(`ChonkEpoch::verify`).

At `98014ecc5d` (ZisK, thin LTO, one proof alone), a Chonk verification costs **12.18 M steps
(private-only) and 17.64 M (public)**. Poseidon2 accounts for **75% and 82%** of that:
874 / 1,375 permutations at 10,505 steps each. The other costs are the Grumpkin MSMs (1.42 M), the
pairing check (0.46 M), the G1 MSMs (0.37 M) and the rest (0.74 M / 0.93 M). The hiding kernel's
Oink, the merge, the ECCVM and the joint MegaZK + Translator proof are four segments of **one** Poseidon2
transcript. The TripleIPA has its own.

| Segment | Fields absorbed | Challenges | Permutations | Steps |
|---|---|---|---|---|
| Hiding kernel Oink | 1,359 / 2,862 | 2 | 452 / 953 | 4.75 M / 10.01 M |
| Merge | 41 | 13 | 27 | 0.28 M |
| ECCVM | 557 | 28 | 211 | 2.22 M |
| Joint | 479 | 27 | 184 | 1.93 M |

(The VK hash, 40 permutations, is compiled in for the two hiding kernel VKs.)

**Why Keccak is allowed here.** No client circuit verifies any segment of the final Chonk proof.
Kernels verify the HyperNova accumulation and the batch merge, each on its own transcript. With
the tx base dropped, the guest is the only verifier. The TripleIPA proof is native too: in the tx
base route the tx base circuit ran `reduce_verify` on it in-circuit, which no longer happens.

**Approach.**
- **Hash only:** keep `FrCodec` and swap Poseidon2 for Keccak. Proof format, proof length, VKs
  and VK hashes stay the same. The guest's `EMBEDDED_VKS` stay valid, and there's no
  constant/fixture churn.
- **Per-instance switch:** add a Keccak flag on `NativeTranscript` instances. It is set only on
  the final proof's transcripts, and only when `BB_CHONK_TRANSCRIPT=keccak` is set.
- **Why the switch works:** each challenge hashes the previous challenge first, so the hash can
  change on a live transcript.
- **Why an environment variable:** bb.js spawns native bb with the caller's environment
  (`ipc-runtime/ts/src/spawned_backend.ts`), so the e2e PXE picks the variable up without bb.js
  or labs changes. The e2e node does not verify client proofs (`realProofs` off).

## Decisions (user, 2026-11-22)

- Switch every segment, and the TripleIPA transcript.
- The environment variable is fine for the prototype.
- Client-side speed: native `bb prove`, a few runs each, capped to 4 cores (closer to phones).
  Build wasm only if native can't resolve the difference, and only once the code is final.
- Guest hashing: parametric (Poseidon2 or Keccak) if simple. Otherwise destructive is fine.
- ~~The TripleIPA check in the guest is later.~~ It is **M4** (user, 2026-11-22, after M1–M3): the
  epoch's step counts must include the IPA check, since every route pays it.
- One agent may generate the M3 fixture once M1's bb exists.

## Epoch programs split (done)

So that the two routes can be worked on side by side, without flags or exceptions in shared code.

- **`avm-sim-epoch`** is the shared code: everything above the transactions' proofs. `run` takes a
  `Route` (trait in `lib.rs`): it reads a transaction's proof frames and the frames after the
  transactions', and `verify` returns each transaction's kernel output in the tx base's output
  layout. `fixture::load` loads what the routes share (`Loaded`); each route adds its frames
  (`Loaded::frames`, `Loaded::tx_files`).
- **`avm-sim-epoch-honk`** (`HonkEpoch`): HEAD's tx base route, unchanged. The tx base VKs moved
  here (`vks/`, `TX_BASE_VKS`, `gen_tx_base_vks.sh`). Its input is byte for byte HEAD's, so
  `testdata/epoch`'s digest and the L1 fixture are unchanged.
- **`avm-sim-epoch-chonk`** (`ChonkEpoch { vks, oracle }`): M3's direct route
  (`verify_chonk_proofs`, `tx_base_output`). A transaction's proof frame is its Chonk proof, and
  no frame follows the transactions' yet. The program's oracle is `PROGRAM_ORACLE` (Keccak); the
  tests run Poseidon2 proofs.
- **Programs:** ZisK `honk-epoch.rs` and `chonk-epoch.rs`; SP1 `honk-epoch.rs` only.
  - `zisk.sh --program honk-epoch --honk-epoch <dir>` and `--program chonk-epoch --chonk-epoch <dir>`.
  - `sp1.sh --program honk-epoch --honk-epoch <dir>`.
  - `avm-sim epoch run <dir> [--program honk-epoch|chonk-epoch] [--transcript poseidon2|keccak]`.
- **Fixtures:** every transaction directory holds its `chonk_proof` (`gen_epoch_fixture.sh` copies
  it from the raw directory), and `testdata/epoch` has its 10 Poseidon2 ones.
  - `-c` writes no `proof`, so only `chonk-epoch` takes such a fixture.
  - The `.bin` input files and `avm-sim epoch chonk-input` are gone. `corpus/epoch-32k` (and
    `epoch-32`, `epoch-72`) got their `chonk_proof` files from their raw directories.
- **Tests:** `tests/epoch.rs` runs `honk-epoch`, and `tests/chonk_epoch.rs` runs `chonk-epoch` on
  the same `testdata/epoch`. Both routes give the same output, and `tx_base_output` reproduces
  every tx base's public inputs.

## M1: bb

1. **Transcript switch (`transcript/transcript.hpp`):**
   - Add a `keccak_oracle` flag to `BaseTranscript`. It has an effect only for `FrCodec`.
   - When set, `get_next_challenge_hash` hashes the buffer with `crypto::Keccak::hash` over each
     element's canonical `uint256_t`, so challenges stay `fr` and split as before.
   - Add a helper `chonk_transcript_is_keccak()` that reads `BB_CHONK_TRANSCRIPT`.
2. **Set the flag on the final proof's native transcripts only:**
   - prover: `Chonk::prove` (the shared transcript) and `ECCVMProver`'s TripleIPA transcript
     (`eccvm_prover.cpp`);
   - native verifier: `ChonkVerifier<false>::reduce_to_triple_ipa_opening` (`chonk_verifier.cpp`)
     and `DeferredTripleIpaOpening::reduce_to_accumulator` (`eccvm_verifier.hpp`);
   - leave the recursive verifier and the accumulation transcripts alone.
3. **Build:** `cmake --build barretenberg/cpp/build --target bb`. This is close to a full rebuild,
   since `transcript.hpp` is included everywhere.
4. **Vectors:** `BB_CHONK_TRANSCRIPT=keccak scripts/gen_chonk_vectors.sh -o corpus/chonk-keccak`,
   all 11 pinned flows; the script runs `bb verify`.
   - Check that `bb verify` without the variable rejects a Keccak proof.
   - Check that the default (Poseidon2) path still proves and verifies a flow.
5. **Client timing:**
   - For each flow and mode, run `bb prove --scheme chonk --print_bench` 3 times under
     `taskset -c 0-3` with `HARDWARE_CONCURRENCY=4`.
   - Report wall time and `Chonk::prove`'s phase, as medians per flow, with the difference.

## M2: guest verifier

1. **Transcript (`avm-sim-chonk`):** add an oracle choice (Poseidon2 or Keccak) per transcript.
   - Keccak: Keccak-256 of the 32-byte big-endian words, digest → `Fr` as bb's
     `crypto::Keccak::hash`.
   - Reuse the Keccak sponge and digest mapping of `avm-sim-crypto`/`avm-sim-honk` (precompiles
     in the guests).
   - Thread the oracle through `reduce`/`verify` and keep `trace` and `stats` working.
2. **CLI:** `avm-sim chonk verify` takes the transcript.
   - The Keccak vectors verify natively.
   - The Poseidon2 vectors still verify.
   - Each rejects the other kind.
3. **Guest programs** (`chonk.rs`, the epoch program) use Keccak.
4. **ZisK measurements:**
   - Both committed flows' Keccak vectors alone: `zisk.sh execute --steps-only --program chonk --thin-lto`.
   - A per-function split with `ziskemu -X -S` on the plain thin ELF, not `zisk.sh profile`,
     whose line-table build adds about 16% steps.
   - The ELF size.

## M3: epoch integration

(M3's commands are those of the time. Since the split, the input is a fixture directory:
`zisk.sh execute --steps-only --thin-lto --program chonk-epoch --chonk-epoch corpus/epoch-32k`.)

1. **Before** (current guest, before M2's switch):
   - `avm-sim epoch chonk-input corpus/epoch-32 corpus/epoch-32-raw -o corpus/epoch-32-chonk.bin`
     (39 txs: 19 private, 20 public; made with `-s 16,15,0,1`, the test adding the message and
     contract-call txs).
   - Then `zisk.sh execute --steps-only --program epoch --thin-lto --epoch <file>`, and
     `ziskemu -X -S` for `verify_chonk_proofs`' share.
2. **Fixture (agent, after M1):**
   - Run `gen_epoch_fixture.sh -s 16,15,0,1` with `BB_CHONK_TRANSCRIPT=keccak` and
     `BB_BINARY_PATH=<M1 bb>`, into `corpus/epoch-32k` and `corpus/epoch-32k-raw`.
   - Step 2 (tx base proving) can't apply to Keccak proofs. Give the script a mode that skips it,
     and build the Chonk input from the raw directory, with tx hashes from `kernel_public_inputs`.
3. **After:** run the Keccak guest on the new input: total steps, `verify_chonk_proofs`' share,
   per tx by kind.
4. **Report:** before/after, and the share of the epoch spent on Chonk verification.

## M4: the TripleIPA check, through the IPA fold

**Why.** M3's epoch totals (879 M and 415 M) have no IPA check, so they leave out a cost that every
route pays. The check has to be in the measured program.

**There is one IPA obligation per tx, in both routes.** It comes from the ECCVM in the Chonk proof.
- **Tx base route (HEAD).** The tx base circuit ran TripleIPA `reduce_verify` in-circuit (the
  transcript and the relation, with the prover's `G_0`), and its prover re-proved the resulting
  accumulator as a standard IPA claim (`IPA::prove_accumulator_claim`). The guest folded the N
  standard claims and checked the folded claim once (`check_ipa_claims` in HEAD's
  `avm-sim-epoch/src/lib.rs`, `avm_sim_ipa::verify_folded`). Measured: **41.4 M once + 0.50 M per
  claim**.
- **Direct route (`avm-sim-epoch-chonk`).** `avm_sim_chonk::reduce` returns the TripleIPA claim
  and its 70-field proof (`Reduced::triple_ipa`). `ChonkEpoch::verify` drops them, and the route
  has no frames after the transactions'.

**What changes and what doesn't.**
- The fixed cost is the same single check of the one folded claim: the MSM over the 2^15 SRS
  points (~38 M), the expansion of the folded challenge polynomial (~2 M), the folded proof's
  transcript and small MSMs (~1 M). It is paid once per epoch, not once more.
- Only the per-tx part changes. The guest now does what the tx base circuit did: it reduces each
  TripleIPA opening to an accumulator `(u_inv, G_0)`. That replaces reading a standard claim's
  transcript; it does not add to it.
- No per-tx re-proving (`prove_accumulator_claim`) is needed: the fold takes accumulators.

### Steps

1. **TripleIPA reduction (`avm-sim-ipa`, which already depends on `avm-sim-chonk`).**
   Follow bb `TripleIPA::compute_ipa_verifier_claim` and `reduce_to_accumulator_internal`
   (`commitment_schemes/triple_ipa/triple_ipa.hpp`), and bb-ref `triple_ipa_verify`
   (`src/goblin/ipa.rs`).
   - **Transcript:** its own, from the 70 proof fields, on the Chonk proof's oracle (Keccak in the
     guests; M1 set the flag on the TripleIPA prover and verifier transcripts).
     - Absorb the claim (`add_claim_to_hash_buffer`): the three commitments and evaluations, the
       univariate challenge, the 15 coordinates of `u`.
     - Receive the three cross-sums, then draw `zeta_F`, `zeta_shift`, `zeta_P`.
     - Absorb the combined commitment and evaluation.
     - Then the IPA rounds as bb's `read_inner_product_transcript_data`, which `read_rounds`
       already follows: generator challenge, 15 × (`L`, `R`, round challenge), `G_0`, `a_0`. The
       proof must be fully consumed.
   - **Combined claim:**
     - `C = zeta_F·C_F + zeta_shift·C_shift + zeta_P·C_P`. It is needed as a point, because the
       transcript absorbs it.
     - `v = Σ zeta_k²·v_k + Σ_{j<k} zeta_j·zeta_k·cross_jk` (`combined_inner_product`).
   - **`b_0`**, in O(log n) products (`IpaOpeningVector::evaluate_folded`):
     `zeta_F·eq_folded(u, u_inv) + zeta_shift·shifted_eq_folded(u, u_inv) + zeta_P·s(x)`, with the
     first two from `polynomials/shifted_eq_polynomial.hpp` and `s(x)` the existing
     `evaluate_challenge_poly`.
   - **Output:** `C`, `v`, `b_0` and the `Rounds`.
2. **Fold over reduced openings.**
   - `Terms::add_claim` and `fold` compute `b_0 = s(challenge)` from a standard `Claim` today.
     Make them take `(commitment, evaluation, b_0, rounds)` per claim, so both kinds share the
     relation MSM and the fold.
   - Keep the standard entry points (`fold`, `verify_folded`): the `ipa` program and tests use them.
   - Add the TripleIPA entry points, taking `&[DeferredTripleIpa]`, the oracle, the folded claim's
     proof and the advisor.
   - The SHA-256 seed (`Challenges`) covers each TripleIPA claim's fields and its 70 proof fields.
   - `Folded`, `Folded::polynomial` and `verify` of the folded claim do not change.
3. **Host (`avm-sim-ipa/src/prover.rs`):** `prove_folded` and `folded_slopes` for TripleIPA
   openings. Both only call the fold, then the existing `prove` / `verify_folded`.
4. **The chonk route (`avm-sim-epoch-chonk/src/lib.rs`):**
   - `ChonkEpoch::verify` keeps each `reduced.triple_ipa` and checks them through their fold.
   - Its `Tail` becomes the folded claim's IPA proof and its SRS MSM's slopes, read as
     `HonkEpoch::read_tail` reads them (`avm-sim-epoch-honk/src/lib.rs`). Follow the honk route's
     `check_ipa_claims`: `decode_proof`, a `SlopeTape` when the input carries slopes, and an error
     for an IPA proof without transactions.
   - Update the crate docs, which describe the frames.
   - `avm-sim-epoch` and `avm-sim-epoch-honk` do not change.
5. **Loader (`avm-sim-epoch-chonk/src/fixture.rs`):** run `avm_sim_chonk::reduce` natively on each
   proof for its `triple_ipa`, then the host's fold proof and slopes, and pass them to
   `Loaded::frames` as the tail. The honk route's `ipa_proof` (`avm-sim-epoch-honk/src/fixture.rs`)
   is the model. Nothing to regenerate: the loader reads `corpus/epoch-32k` as it is.
6. **Native checks:**
   - Each vector of `corpus/chonk` (Poseidon2) and `corpus/chonk-keccak`: the reduction's relation
     holds and `G_0 == srs_msm(s)`, as `bb verify` accepts them.
   - The other oracle, one changed proof field and one changed claim field are each rejected.
   - Several openings folded, with the host's proof, verify.
   - `avm-sim epoch run --program chonk-epoch` gives the same output as before M4, on
     `corpus/epoch-32k` (Keccak) and on `testdata/epoch` (Poseidon2), and `tests/chonk_epoch.rs`
     gets a test that one changed field of one tx's TripleIPA segment is rejected.
7. **ZisK measurements (thin LTO), with `--program chonk-epoch --chonk-epoch corpus/epoch-32k`:**
   - Total steps (`ziskemu -m`), with the public output equal to the native run's.
   - The split with `ziskemu -X -S` on the plain ELF: the fold per tx (reduction, relation MSM,
     seed) against the folded claim's check.
   - Emulation time, the input's size (the slopes were 17.8 MB at HEAD), and the epoch ELF's size
     (the SRS table was +33.8 MB at HEAD).
8. **Report (`CHONK_KECCAK_REPORT.md`):**
   - A section for M4, and the epoch table restated with the IPA check included.
   - The routes like for like, both with their IPA check: tx base route, epoch-32, 108.0 M in the
     guest (measured, `IPA_ACCUMULATION_REPORT.md`; the tx base proving is outside it) against the
     direct route's new total.

### Expected (estimates)

- **Fixed: ~41 M per epoch**, as at HEAD with host-recorded slopes.
- **Per tx: ~0.15 M**, against 0.50 M for a tx base claim, of which 0.4 M was its Poseidon2
  transcript:
  - ~0.02 M for the TripleIPA's Keccak transcript (~150 words; ~0.7 M on Poseidon2, about 65
    permutations);
  - ~0.1 M for its 33 points in the relation MSM, its share of the SHA-256 seed and `s_i(r)`;
  - the rest for the three-point MSM of `C` and the three-tensor `b_0`.
- **epoch-32k: ≈ 47 M for the check, ≈ 462 M in total.** epoch-72: ≈ 53 M for the check.
- Host: ~1 s for the folded proof and 3–4 s for the slopes.
- If the per-tx cost comes out well above 0.15 M, look at the MSM of `C` first. One option, only
  if needed: the host gives `C` as advice, the guest absorbs it and adds `C − Σ zeta_k·C_k`, with
  its own weight from the seed, to the relation MSM. M5 does this anyway.

## M5: the ECCVM's Grumpkin MSMs in the fold's relation MSM, with host advice

After M4. Decision (user, 2026-11-22): host advice, no bb change.

**Why.** The ECCVM's four Grumpkin MSMs (93, 26, 25 and 5 terms) are 1.42 M of a Keccak
verification's steps (47.5% alone), and about two thirds of the 2.10 M that `reduce` takes per tx in
the epoch. They only build the three commitments of the TripleIPA claim, and M4's relation is linear
in those commitments. So their terms can go into M4's one relation MSM for the whole epoch, where
a term costs about a quarter of what it costs in a small MSM.

**Not the G1 MSMs.** The epoch already defers them: `reduce` returns `PairingTerms`, and
`pairing_points` makes one MSM per pairing point and one pairing for all txs. They are on BN254 G1
and cannot share an MSM with Grumpkin points. Nothing to do.

**Not the SRS MSM.** The terms join the relation MSM over the proofs' points (`Terms`, the bucket
method). The MSM over the 2^15 SRS points keeps its own fixed-table method.

### The obstacle, and the advice

The TripleIPA transcript absorbs four points that the guest would no longer compute: the batched
commitments `C_F`, `C_shift`, `C_P`, and their zeta-combination `C`. The main transcript absorbs
none of them.

- The host gives the four points per tx as advice. The guest absorbs them as they are, so the
  challenges are those of the prover.
- The guest adds one equation per advised point to the relation MSM, so each is proven equal to
  what the guest would have computed. Using the true commitments in the relation while hashing
  unchecked advised ones would not be sound.

Per tx, five equations, each of which must sum to zero:

| | Equation | Terms |
|---|---|---|
| E0 | `C' + Σ (u_j^-1·L_j + u_j·R_j) + (v − a_0·b_0)·U − a_0·G_0` (M4's relation, on the advised `C'`) | 32 points, and the generator |
| E1 | `C_F' − Σ rho^i·comm_i` | the 93 wire commitments |
| E2 | `C_shift' − Σ rho^(93+j)·comm_(s_j)` | 26 of the 93 |
| E3 | `C_P' − Σ scalar_i·commitment_i` (Shplonk's batch) | 25, one of them the translation commitment `T = Σ v^k·col_k`, itself 5 of the 93 |
| E4 | `C' − (zeta_F·C_F' + zeta_shift·C_shift' + zeta_P·C_P')` | the advised points |

- **Weights:** consecutive powers of the seed's `rho`, five per tx (M4 uses one per claim).
- **Equal points merge by construction.** Keep one scalar per wire commitment and add into it
  its contributions from E1, E2 and, through `T`, E3. `msm_buckets` does not merge equal points
  itself. That leaves about 150 distinct points per tx: 93 wire commitments, about 24 of
  Shplonk's own, 4 advised, 30 `L`/`R` and `G_0`.
- **Seed (`Challenges`):** as in M4, with each tx's four advised points in place of the three
  computed commitments, and with the proof's binding challenge (`PairingTerms::binding`, which
  binds the main transcript and so every ECCVM commitment and scalar).

### Steps

1. **`avm-sim-chonk`: a deferred form of the ECCVM's claim.**
   - `eccvm/verifier.rs` and `claim.rs`: instead of `TripleIpaClaims::batch` and the two
     `Point::batch_mul` calls (the translation commitment and Shplonk's batch), return the terms:
     the commitments with their scalars for E1, E2 and E3, `T` expanded onto its five columns.
     The evaluations are still batched in place; they are field operations.
   - `reduce` in this form needs no advice, since the main transcript absorbs none of the four
     points. It returns the terms with the claim's scalar parts and the TripleIPA proof.
   - Keep the in-place form. The `chonk` guest program, `avm-sim chonk verify` and the committed
     vectors' tests use it, and the host needs it to make the advice.
2. **`avm-sim-ipa`: the fold takes the advice and the terms.**
   - The TripleIPA reduction of M4 absorbs the advised `C_F'`, `C_shift'`, `C_P'` and `C'` instead
     of computing `C`. The three-point MSM of `C` goes away.
   - `Terms` gets E1–E4 per tx, with the weights and the merging above.
   - Advised points are decoded as curve points and rejected otherwise.
3. **Host:** the four points per tx, from a native in-place `reduce` (the three commitments) and
   the native TripleIPA reduction (`C`). `prove_folded` and `folded_slopes` take them.
4. **Input and the chonk route (`avm-sim-epoch-chonk`):**
   - One new frame in the route's tail, bytes, before the IPA proof: four points per tx in tx order
     (256 B per tx). Update the crate's frame docs.
   - `ChonkEpoch::verify` calls the deferred `reduce` and passes the terms and the advice to the
     fold.
   - Its loader (`fixture.rs`) makes the frame.
5. **Native checks:**
   - Every vector of `corpus/chonk` and `corpus/chonk-keccak` verifies through the deferred form
     with the host's advice.
   - Each of the four advised points changed, alone, is rejected. So is one tx's advice given to
     another tx.
   - `avm-sim epoch` on the regenerated input gives the same output as after M4.
6. **ZisK measurements (thin LTO), on `corpus/epoch-32k`:** as M4's step 7. In the split,
   report `reduce` per tx and the relation MSM per tx separately, against M4's.
7. **Report (`CHONK_KECCAK_REPORT.md`):** a section for M5, with the epoch table's M4 and M5
   columns side by side.

### Expected (estimates)

From the bucket method's addition count, `⌈256/c⌉·(n + 2^c + c)` at its best window `c`
(`bucket_window` in `avm-sim-crypto/src/msm.rs`):

| | Additions per tx |
|---|---|
| In place: MSMs of 93, 26, 25 and 5 terms (`c` = 5, 4, 4, 3) | ~14,000 |
| M4's relation MSM alone, 39 txs × 34 terms (`c` = 8) | ~1,300 |
| M5's relation MSM, 39 txs × ~150 terms (`c` = 10) | ~4,600 |

- **`reduce`: 2.10 M → about 0.7 M per tx.**
- **The fold: about +0.35 M per tx** over M4's 0.15 M.
- **Net: about −1.0 M per tx, about −40 M for epoch-32k** (≈ 462 M after M4 → ≈ 420 M). The gain
  per tx grows slightly with the number of txs.
- The fixed ~41 M does not change. The input grows by 256 B per tx.

## Later

- bbapi field and bb.js/PXE/node plumbing instead of the environment variable; a typed transcript
  for production; `U256Codec` (smaller proofs, under 0.1 M steps); SP1.
- Instead of M5's advice, a bb change so that the TripleIPA transcript absorbs something the main
  transcript already binds, not the computed points. It saves the four advised points and E1–E4's
  bookkeeping, and changes the proof's transcript once more.

## Expected

About 3.2 M (private-only) and 3.5 M (public) steps per proof alone; about 2.6 M and 2.9 M per
proof in a batch. Keccak absorption costs about 70 steps per word, as measured for the Honk
verifier.

## Notes

- ZisK builds always use `--thin-lto`.
- Builds and heavy runs stay within 32 CPUs.
- Don't touch `EMBEDDED_VKS`. Route-specific work goes in its route's crate; change
  `avm-sim-epoch` only for what both routes need, and keep `tests/epoch.rs` (honk-epoch) passing.
- Don't edit `crates/` while a guest build runs.
- A route change must not drop a check from the measured program. If its real form isn't ready,
  keep a stand-in of the same cost (for the IPA: one fixed folded claim), and say so in the report.

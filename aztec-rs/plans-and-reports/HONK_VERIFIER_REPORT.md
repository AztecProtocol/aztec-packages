# Keccak UltraHonk verifier in the zkVM guest: report

Results of `HONK_VERIFIER_PLAN.md`, 2026-11-19. The conclusion and final numbers come first; the
sections after them record each milestone.

## Status

| Milestone | State |
| --- | --- |
| 1. bb proves Keccak UltraHonk with a deferred IPA claim | done |
| 2. Test vectors | done |
| 3. Native verifier | done |
| 4. In the guests, measured and tuned | done |
| 5. Report | this file |

## Conclusion

- **The split works, and is 6–16 times cheaper in ZisK than verifying Chonk proofs in the guest.**
  bb proves a circuit that verifies a real Chonk proof as UltraHonk with a Keccak transcript and a
  deferred IPA claim. The guest verifies that proof in **3.41 M ZisK steps** (private-only) or
  **3.78 M** (public) alone, and **1.12 M** or **1.49 M per proof in a batch of 16**. The Chonk
  verifier took 20.6 M and 26.5 M alone, and 18.3 M per proof in a batch of 16.
- **The plan's estimate held**: 1–2 M steps per proof plus one pairing check per batch. A
  private-only proof adds 0.97 M steps to a batch (public: 1.33 M). Each batch costs a fixed
  ~2.4 M, mostly the pairing check (2.0–2.2 M with its copies).
- **Against the AVM**: a simulated token transfer is about 0.31 M steps, so verifying its tx base
  proof in a batch of 16 costs about 3.6 times its public simulation. With the Chonk verifier it was
  about 60 times.
- **SP1**: 3.03 M cycles (private-only) and 3.71 M (public) alone; 1.44 M and 2.11 M per proof in a
  batch of 16. The Chonk verifier took 41.0 M, 57.6 M and 38.7 M.
- **bb's side is cheap**: the wrapper circuits are 1.51 M and 1.56 M gates (log_n 21). Proving
  takes 6.4–6.9 s and 1.9 GB on 32 CPUs. The Keccak transcript costs bb nothing measurable against
  Poseidon2 (6.36 s for both on the same circuit), and the proof is smaller: 11.8 KB instead of
  15.4 KB, as it is not padded.
- **The IPA claims are returned and not checked.**

## Final numbers

ZisK `--no-dma` steps (fat LTO, the default build) and SP1 cycles (executor with profiling). Every
run's digest is equal to the native verifier's. ZisK's numbers are from `d9fd9f5c7f`; the last
commit, `b57a17e23a`, changes only SP1's Keccak absorption (ZisK's code differs only in a helper's
name).

| | ZisK steps | per proof | SP1 cycles | per proof |
| --- | --- | --- | --- | --- |
| private-only, alone | 3,414,175 | | 3,029,211 | |
| private-only, batch of 4 | 6,330,017 | 1,582,504 | 7,027,240 | 1,756,810 |
| private-only, batch of 16 | 17,989,117 | 1,124,319 | 22,980,151 | 1,436,259 |
| public, alone | 3,775,254 | | 3,706,044 | |
| public, batch of 4 | 7,777,621 | 1,944,405 | 9,734,661 | 2,433,665 |
| public, batch of 16 | 23,788,212 | 1,486,763 | 33,811,412 | 2,113,213 |

Against the Chonk verifier (`CHONK_VERIFIER_REPORT.md`) and a simulated transfer:

| | ZisK steps | SP1 cycles |
| --- | --- | --- |
| Chonk, private-only alone | 20,622,369 (6.0× this) | 41,018,375 (13.5×) |
| Chonk, public alone | 26,456,093 (7.0×) | 57,565,342 (15.5×) |
| Chonk, private-only per proof in a batch of 16 | 18.27 M (16.3×) | 38.7 M (26.9×) |
| simulated `transfer_in_public` | 0.31 M (this is 3.6× it, batched) | |

A batch of 16 private-only proofs is 18.0 M steps, about 1.07 ZisK main segments (16.8 M).

### Precompile calls per proof (ZisK, alone)

| | private-only | public |
| --- | --- | --- |
| `keccak` (Keccak-f) | 419 | 773 |
| `arith256_mod` | 5,038 | 8,044 |
| `bn254_curve_add`, `bn254_curve_dbl` | 2,590, 560 | 2,604, 561 |
| BN254 Fp2 operations (the pairing) | 27,276 | 27,276 |
| `sha256` (the digest) | 4 | 4 |
| free calls (advised inverses, the pairing's) | 277 | 277 |

In a batch of 16 the curve operations are 1,583 per proof (24,319 additions and 1,012 doublings for
the batch), the Fp2 operations are the batch's one pairing, and `keccak` is 407 per proof (the VK is
hashed once). Precompile calls cost proving time that the step count does not show.

### Operations per verification (native, `avm-sim honk verify`, the `stats` feature)

| | private-only | public |
| --- | --- | --- |
| Keccak-f permutations | 419 | 773 |
| G1 MSMs (terms) | 2 (62) | 2 (62) |
| G1 additions and doublings | 3,150 | 3,165 |
| field inversions outside the MSMs | 3 `Fr` | 3 `Fr` |
| pairing checks | 1 | 1 |

The 419 permutations: 14 for the VK hash, 307 for the first round (the VK hash, 1,297 public inputs
and three commitments: 41.7 KB), 98 for the other rounds. Native time: 18–19 ms (bb: 0.13 s
with the IPA check).

### Where the steps go

Per proof in a batch of 16 private-only proofs (`zisk.sh profile --thin-lto`, 1.19 M per proof,
2% above the default build):

| Part | Per proof | Notes |
| --- | --- | --- |
| The batch's MSMs | 0.40 M | 1,583 curve operations at ~250 steps: 93 for the precompile-backed addition, the rest wNAF bookkeeping and copying points |
| Public-input delta (permutation argument) | 0.26 M | ~200 steps per public input, mostly two reduced `Fr` additions |
| Sumcheck (with the relations) | 0.14 M | |
| The pairing check, shared | 0.14 M | 2.19 M per batch (zisklib) |
| Keccak absorption | 0.11 M | 1,620 words at 70 steps |
| Decoding words to field elements | 0.08 M | |
| Shplemini | 0.06 M | |

A proof alone is dominated by the pairing check: 2.04 M of the 3.94 M of the public proof's first
build (with 0.6 M of `memcpy` inside zisklib).

### What would pay off next

1. **The public-input delta**: about 200 steps per public input, mostly two reduced `Fr` additions
   (arkworks' carry chains, ~40 steps each). In ZisK an addition through the multiply-add precompile
   (`a·1 + b`) would be one call; a public tx base has 2,800 public inputs.
2. **The MSM's overhead**: the curve additions are a third of its cost; the rest is digit
   bookkeeping and copying 64-byte points.
3. **Larger batches** share the pairing check (2.2 M) and the VK's commitments' MSM terms.

## The AVM's `KeccakF1600` opcode on the precompiles

`keccakf1600` now calls the zkVMs' Keccak-f precompiles in the guests, and the AVM's opcode with it.
Only three corpus inputs use it (five permutations). The AVM program is the same at `HEAD` apart
from that: it uses neither the MSM, `Keccak256` nor `mul_sum`.

| Corpus, 64 inputs | before (`28247b9fd6`, the binaries on hand) | after |
| --- | --- | --- |
| SP1 cycles | 185,456,543 | 185,384,243 (−72,300) |
| ZisK steps (`--no-dma`) | 135,124,581 | not measured (no AVM guest build); about −72k expected |

Both runs are 64/64 equal to the native guest. In SP1 each permutation went from about 14,460
cycles to one precompile call: `avm_bulk.001` and `avm_proven_gadgets.001` −14,460 each,
`avm_proven_gadgets.002` −43,380. ZisK's software permutation costs about as many steps as SP1's
cycles, hence the estimate.

## Public inputs parsed into a vector of their size

`63d34b17fd`.
- **Cause:** `Transcript::receive_frs` collected an iterator of `Result`s, which cannot tell the
  vector its length.
  - The vector grew by doubling, copying a proof's public inputs about a dozen times: 1,283 or
    2,786 fields, 41 or 89 KB.
  - `reduce` then copied them once more, to append RollupIO's fields.
  - A profile of the 72-tx epoch fixture put 3.5 M steps in those `realloc` copies alone.
- **Fix:** the public inputs and RollupIO's fields are now parsed into one vector, sized for both.
- **Effect:** the saving grows with the number of public inputs. In ZisK it is 37–39 steps per
  public input (47 k per private-only proof, 110 k per public one); in SP1, 44 k and 69 k cycles.

ZisK `--no-dma` steps (thin LTO, which iterates faster than the default build and differs from it
by about 2%) and SP1 cycles. "Before" is `3786032919`. Every run's digest equals the native
verifier's.

| | ZisK before | ZisK after | SP1 before | SP1 after |
| --- | --- | --- | --- | --- |
| Honk program, 16 private-only | 16,327,419 | 15,573,561 (−4.6%) | 20,187,270 | 19,485,460 (−3.5%) |
| Honk program, 16 public | 21,480,049 | 19,722,802 (−8.2%) | 28,964,101 | 27,859,954 (−3.8%) |
| Epoch program, 32 txs | 60,681,176 | 57,922,874 (−4.5%) | 109,700,717 | 107,684,541 (−1.8%) |
| Epoch program, 72 txs | 170,348,830 | 164,439,425 (−3.5%) | 348,405,702 | 344,096,131 (−1.2%) |

The default build (fat LTO) gains less on the Honk program, about half as much per proof.

| Honk program, ZisK fat | before (`3786032919`) | after (`30cb1f654e`) | per proof |
| --- | --- | --- | --- |
| 16 private-only | 16,294,505 | 15,967,108 (−2.0%) | 1,018,406 → 997,944 |
| 16 public | 21,414,095 | 20,492,351 (−4.3%) | 1,338,380 → 1,280,771 |

`30cb1f654e` and `9dd44b6b6c` do not touch the Honk program's code. The epoch program's fat
totals after all three changes are in `EPOCH_PROGRAM_REPORT.md`.

## bb's side

| | private-only wrapper | public wrapper |
| --- | --- | --- |
| Gates (`bb gates`) | 1,514,931 | 1,563,528 |
| log_n | 21 | 21 |
| `bb prove`, 32 CPUs | 6.36 s, 1,853 MB peak | 6.86 s, 1,927 MB peak |
| Public inputs (circuit's + VK hash) | 1,283 (41 KB) | 2,786 (89 KB) |
| Proof | 368 fields, 11.8 KB | 368 fields, 11.8 KB |

The Poseidon2 rollup path (`--ipa_accumulation` without `--oracle_hash keccak`) on the private-only
wrapper: 6.36 s, 1,867 MB, a proof of 480 fields (15.4 KB, padded to 25 rounds, commitments as four
fields). Proving time is the same; the circuit is the same, and the transcript is a small part of
proving. The proof is 368 fields: 14 of RollupIO's public inputs, 290 of the Honk proof (log_n 21),
64 of the IPA proof.

## What is left

For the real tx base circuits:

- Prove them with `--oracle_hash keccak` in the prover (bb.js, the prover client), and give the
  guest their Keccak VKs: they have their own VK hashes, so the VK tree needs them (membership is
  not checked here).
- Drop what moves to the guest from them (the AVM proof verification and tree insertions), and stop
  verifying them in the tx merge circuits.
- Bind the verified public inputs (the kernel's output) to the guest's transaction logic.
- The IPA claims are returned with their proofs and not checked.

## Milestone 1: bb

`7e37790c46`: `--oracle_hash keccak --ipa_accumulation` dispatches to
`<UltraKeccakFlavor, RollupIO>`, `validate_rollup_settings` accepts keccak, and
`UltraVerifier_<UltraKeccakFlavor, RollupIO>` is instantiated. The Poseidon2 path is unchanged.

One change beyond the plan's two: **the native verifier's IPA transcript is now always
Poseidon2**. It used the flavor's transcript, so with the Keccak flavor it checked a Poseidon2 IPA
proof on a Keccak transcript and rejected every proof. The IPA proof is made in-circuit with the
Poseidon2 transcript whatever the outer flavor. For `UltraFlavor` the type is the same, so its
behaviour is unchanged.

`bb write_vk`, `bb prove` and `bb verify` round-trip on both wrappers; the Poseidon2 rollup path
still proves and verifies the private-only wrapper; a Keccak VK given to the Poseidon2 settings is
rejected (wrong VK size). The prover side needed nothing: `UltraProver_<UltraKeccakFlavor>` already
appended the IPA proof. `chonk_inputs.sh check` was not run: the change adds a dispatch branch and
an instantiation, and changes the IPA transcript's type only where it was already `NativeTranscript`.

## Milestone 2: test vectors

`noir/` (new) holds `chonk_wrapper_private` and `chonk_wrapper_public`: each verifies one Chonk proof
with `std::verify_proof_with_type(..., PROOF_TYPE_CHONK)` and has the kernel's public inputs and
the VK hash as public inputs, with the protocol `types` crate for the constants.
`scripts/gen_honk_vectors.sh` writes each Prover.toml from a committed Chonk vector (the key hash
from `avm-sim chonk verify`), executes with the repository's nargo and proves with bb under the
CPU and memory limits, then records gates, log_n, proving time and peak memory in a manifest.

Committed in `testdata/honk/{private-only,public}/{proof,public_inputs,vk,vk_hash}` (176 KB) with
`manifest.tsv`. The manifest says `28247b9fd6` because the script ran before the bb commit; the
vectors come from bb at `7e37790c46`. Proofs differ between runs of the script; the public inputs
and VKs do not.

## Milestone 3: the native verifier

- **Primitives** (`avm-sim-crypto`): `keccakf1600` on SP1's `KECCAK_PERMUTE` and ZisK's `KECCAKF`
  in the guests; a streaming `Keccak256`, tested against `cast keccak` digests.
- **`crates/avm-sim-honk`** (1.4k lines with unit tests): the Keccak transcript (`U256Codec`), the
  VK and its hash, Oink, the 31 subrelations, the non-ZK unpadded sumcheck and Shplemini, RollupIO
  and the batch. It follows bb's native verifier and the Solidity verifier of the same flavor.
  The relations are transcribed from `Relations.sol`: Ultra's set in this tree (lookup, elliptic,
  memory with ROM LogUp, NNF, Poseidon2 internal) is not MegaZK's. The Chonk crate's sumcheck and
  Shplemini are the committed ZK versions, so these are new (about 120 lines each). Reused from
  `avm-sim-chonk`: the field and group traits, `batch_invert`, the FrCodec decoding of the public
  inputs' pairing points and IPA claim, `PairingPoints`, the arkworks pairing, `VerifyError` and the
  stats.
- **Agreement with bb**: both vectors verify on their first run, including the pairing check on
  arkworks. The VK hashes equal bb's `vk_hash` files. The public inputs' own pairing points also
  pass a pairing check alone (the deferred check of the in-circuit Chonk verification). No
  challenge-by-challenge comparison was needed; nothing disagreed.
- **The aggregation of the two pairing checks**: bb's native verifier combines the public inputs'
  pairing points `A` and the proof's KZG points `P` as `A + s·P` with a random `s`. Here `s` is a
  transcript challenge drawn after `KZG:W`, binding the whole proof. That lets `s·P0` join the MSM
  that computes `P0`.
- **Rejection** (natively): a flipped sumcheck scalar, a changed public input and a negated `w_l`
  are rejected at the sumcheck; a negated KZG quotient, which no challenge depends on, at the
  pairing check; the other circuit's VK and truncated or non-canonical input are errors. The
  flipped scalar also makes both guest programs fail (ZisK's panic shows the native reason).
- `avm-sim honk verify <dir>` prints the verdict, the VK hash, the IPA claim and the operation counts.
- `cargo test` passes (169 tests with the corpus), `cargo fmt` and clippy are clean for the default
  members. The Chonk tests and the corpus parity tests pass unchanged. The pre-existing clippy
  warning in `avm-sim-chonk`'s `stats` without its feature is untouched.

## Milestone 4: in the guests

A `honk` binary in each program (`zisk/program/src/bin/honk.rs`, `sp1/program/src/bin/honk.rs`)
reads the number of proofs and each proof's VK, public inputs and proof. It verifies them with
`avm_sim_honk::batch::verify_encoded` and commits a SHA-256 digest of each proof's VK hash and IPA
claim. The pairing check moved to a module both proof programs share; the host tools' Chonk
module became one for both verifiers. `zisk.sh {build,execute,profile,prove} --program honk
--honk <dir>...` and `sp1.sh execute --program honk --honk <dir>...` run it.

### First numbers

| | ZisK steps | SP1 cycles |
| --- | --- | --- |
| private-only alone | 3,504,647 | 3,057,485 |
| private-only, batch of 16 | 24,836,791 (1,552,299 per proof) | 28,860,721 (1,803,795) |
| public alone | 3,944,354 | 3,758,717 |
| public, batch of 16 | 31,870,293 (1,991,893) | 40,079,833 (2,504,989) |

Profile of the first build (ZisK, public alone, 3.94 M): the pairing check 2.04 M (52%), the two
MSMs 0.73 M, reading the public inputs and the proof 0.48 M (Keccak absorption at 112 steps per
32-byte word, a `memcpy` each), the public-input delta 0.47 M (167 steps per public input), the
sumcheck 0.15 M, Shplemini 0.06 M.

### Tuning

Measured with `zisk.sh --thin-lto` builds (below), then confirmed with the default build.

| Step | ZisK private-only alone | ZisK private-only ×16, per proof | ZisK public ×16, per proof |
| --- | --- | --- | --- |
| baseline (thin LTO, after step 1) | 3,564,182 | 1,493,397 | 1,902,348 |
| 2. one MSM per point for the whole batch | 3,580,906 | 1,174,674 | 1,584,314 |
| 3. the delta's sums multiplied unreduced | 3,545,448 | 1,139,216 | 1,521,400 |

1. **Keccak absorption lane by lane** (`6a6714e967`): XOR each 8-byte lane into the state instead
   of copying into a block buffer. ZisK, built without LTO: 4,023,786 → 3,968,902 steps
   (private-only). In SP1 it cost about 55 cycles per word: SP1 has no unaligned loads, so each
   lane is assembled byte by byte, while its `memcpy` copies whole words into an aligned buffer.
   So SP1 now keeps the block buffer (`b57a17e23a`; `Keccak256Blocks` in SP1, `Keccak256Lanes`
   elsewhere, both tested natively).
2. **One MSM per point for a batch** (`3debed657c`): `reduce` returns a proof's pairing terms;
   `pairing_points` combines a batch with 127-bit coefficients drawn from each proof's binding
   challenge, into one MSM for `P0` (the proofs of a VK share its 28 commitments' terms, all share
   the generator's and the doublings) and one for `P1`. A batch of 16 takes 25.3k curve operations
   instead of 50.4k. It needed `msm_unmerged`, as `msm` merges equal points by comparing every
   pair of terms; `msm` itself is unchanged (SP1's Chonk program: 41,018,371 cycles, 4 fewer than
   before). A proof alone costs 0.5% more.
3. **The public-input delta** (`d9fd9f5c7f`): `Fr::mul_sum` gives the precompile the sum `acc + x`
   unreduced. About 25 steps per public input.

The plan's third candidate, the batch aggregation's hashing, went with step 2: the batch transcript
absorbs one challenge per proof.

## Changes to the plan

- **Milestone 1** needed the IPA transcript fix above.
- **The aggregation challenge**: a transcript challenge instead of bb's random scalar, so the
  aggregation folds into the MSM; batches draw their coefficients from those challenges.
- **`zisk.sh --thin-lto`** (the user's request): thin LTO with 16 codegen units builds the honk
  program in 36 s instead of 4 minutes, for about 2% more steps. Without LTO the build took 2 min 24 s
  for 15% more steps; with 16 codegen units and no LTO, 23 s for twice the steps.
- **The ZisK commit `c273b084a3`** also contains the rename of SP1's host `chonk.rs` to `proofs.rs`
  (staged by `git mv`), so the SP1 host tool does not build at that commit; the next one completes
  it. Not amended.
- **Guest rejection** was checked on one tampered proof per zkVM (not in the plan).
- **The AVM's ZisK step count after the opcode change** was not measured; SP1's was.

# chonk-epoch input builder speed-up: report

Written for: the user, who decides what to do next with the builder (streaming, the pre-flight run).
Plan: `EPOCH_BUILDER_PLAN.md`. Everything is on branch `fc/avm-sim-rs`, four commits on top of
`a6ba35cf51`. Fixture: `corpus/epoch-72-sha256` (79 txs). All timings are the minimum of 3 runs on the
shared dev host (swings of 20-30% from run to run), with `taskset`; `taskset -c 0-15` was used as the
main guide after you asked for it, and 0-31 is kept for the plan's tables.

## 1. What was built

| Milestone | Commit | What |
|---|---|---|
| M0 | `d26a1dcb2b` | `chonk-epoch-input-builder --timings`: phase table to stderr, plus the native run's total with `--expected-output`. A `Timings` record in `aztec_epoch::fixture`, filled by the fixture functions (`load_timed`, `frames_timed`). |
| M1 | `777731e12d` | Thread caps removed (chonk-epoch, honk-epoch fixtures; `--ipa-fold-threads` defaults to every CPU and stays an override). arkworks `parallel` enabled only through the `host` features of `aztec-ipa` and `aztec-chonk`. Test: `prove` gives the same proof for 1, 2, 7 and 32 threads. |
| M2 | `1de5317f82` | `aztec_ipa::prover::advice`: the three commitments and `C` with one arkworks MSM each. `triple_ipa::read` takes how `C` is computed as a closure (`combine` is the guest's MSM; `fold_advised` passes the advice), so no guest-shaped MSM is on the host path and the guest computes what it did. `triple_ipa::advice` stays as the reference. The loader's per-proof loop runs on every core, order-preserving. Test: host advice equals `triple_ipa::advice(.., &InPlace)` for the 10 Chonk proofs of `testdata/epoch`, and is what the frames carry. |
| M3 | `1968fa84e4` | Guest: `SlopeAdder::weighted_sum` by rows and columns, as one shared function `weighted_sum_by_rows` (`ROW` on every target) used by `GrumpkinAdder`, `SlopeAdder` and the recorder; its request order is in its doc comment. Host: `RecordingAdder` (off the zkVMs), `BatchedSlopeRecorder` + `Advisor::slope_log` (default off, compiled out of the zkVMs), `records_slopes_in_batches` for `srs_msm`. `folded_slopes`, `folded_triple_ipa_slopes` and `folded_advised_slopes` record through it; `SlopeRecorder` over `InPlace` is the reference. Tests: batched tape equals the `SlopeRecorder` tape on `srs_msm`'s scalar cases and the guest's code takes it to the same point; the loader's slope frame equals the `SlopeRecorder` tape of the fixture's folded claim. |

Deviation from the plan in M2: the per-proof loop uses `std::thread::scope` threads, each running its
proofs in a rayon pool of one thread, not a rayon parallel iterator (section 5).

## 2. Phase tables (minimum of 3, ms)

| Builder phase | M0, 0-31 | M0, 0-15 | after M3, 0-31 | after M3, 0-15 |
|---|---|---|---|---|
| parse fixture, blobs, header, AVM inputs | 69 | 66 | 62 | 58 |
| start state's witness paths | 175 | 184 | 166 | 164 |
| transition, recording | 219 | 205 | 207 | 199 |
| openings (reduce 79 proofs + advice) | 3,285 | 3,673 | 70 | 60 |
| folded IPA proof | 1,375 | 1,559 | 934 | 943 |
| slopes of the SRS MSM | 3,721 | 4,077 | 660 | 606 |
| **total before the native run** | **8,944** | **9,765** | **2,176** | **2,038** |
| native run (`--expected-output`) | 2,055 | 2,258 | 2,001 | 1,978 |

The totals are the minimum of the totals, so they are not the sum of the column. Under 0-15 the three
runs after M3 were 2.04, 2.53 and 2.76 s. The plan's estimate was 2.5-3.5 s on 32 cores.

### M1 thread scaling: the folded IPA proof phase (M1 build, ms)

| CPUs | 3 runs | min |
|---|---|---|
| 0-7 | 1383, 1263, 1333 | 1263 |
| 0-15 | 939, 952, 1054 | 939 |
| 0-31 | 1020, 953, 1007 | 953 |

M0 was 1375 at 0-31 and 1559 at 0-15. Where the time goes (a temporary timer, not committed), median of
2 runs:

| CPUs | `fold_advised` (one thread) | L/R MSMs, 15 rounds | generator fold | rest (setup) |
|---|---|---|---|---|
| 0-7 | ~315 | ~178 | ~560 | ~150 |
| 0-15 | ~300 | ~125 | ~320 | ~120 |
| 0-31 | ~300 | ~135 | ~210 | ~160 |

The `a, b` fold is 2 ms. The phase scales to 16 cores and then stops: `fold_advised` (0.3 s) is on one
thread. The L/R MSMs and the generator fold were not restructured, since measurement did not call for it.

## 3. ZisK steps, ELF and input sizes

chonk-epoch, thin LTO, on the M0 input and the M3 input:

| | steps | ELF bytes |
|---|---|---|
| M0 (baseline) | 267,217,160 | 18,849,384 |
| after M3 | 268,039,707 | 18,853,480 |
| change | +822,547 (**+0.31%**, budget 1%) | +4,096 |

The public output equals the expected output on both. The +0.31% includes M2's change to
`triple_ipa::read`; the two were not measured apart.

| | input bytes | SHA-256 |
|---|---|---|
| M0 / M1 / M2 | 27,231,968 | `038698786c21637eb7d8cb6478d1302055789bdf3f32a1fac4aca1ea1939ccb9` |
| after M3 | 27,231,904 | `babd82b905e25b203fd08a4c40a8ba4b0a270f7da608b30c89e6db7b6e11081b` |

The expected output is the same in all of them: `72bb06934d4232979ec0a96be65840093a0b24865149228c5a80b181e2fa3fae`.
M1 and M2's inputs are byte-identical to M0's (checked at 0-7, 0-15 and 0-31). After M3 **only frame 121,
the slopes, differs**: 589,790 slopes instead of 589,792 (18,873,280 bytes instead of 18,873,344).

**ELF identity at M1.** The M1 ELF is not byte-identical to M0's as a file: SHA-256 `cc6e39b8...` against
`a08bf7eb...`. Everything the guest loads (ELF headers, `.text`, `.rodata`, `.data`) is identical; the 30
differing bytes are in `.strtab`, the order of two local symbol names (`cfg_if.<hash>-cgu.0`). Rebuilding
gives the same file again, so this is a consequence of the changed `Cargo.toml` features, not noise. I took
this as "`parallel` stays out of the guest" and did not stop; say if you want a stricter reading.

## 4. Not done, not measured, caveats

- **honk-epoch and the IPA program** were built (the SP1 and ZisK guests and host tools, the honk-epoch
  and IPA input builders) and their tests pass, but they were not measured. Their guests change with M3
  (they share `SlopeAdder`), so their step counts moved too; I did not measure them.
- **Stale inputs.** Inputs made before M3 no longer replay on the new ELF (the slope tape's order for the
  weighted sum changed): the RunPod bundles and any saved chonk-epoch, honk-epoch or IPA input file. I did
  not regenerate any.
- **Tests.** aztec-crypto, aztec-ipa, aztec-chonk, aztec-epoch, aztec-epoch-chonk, aztec-epoch-honk and
  aztec-tests pass, except `exports::the_l1_contracts_epoch_program_values_are_current`
  (`l1-contracts/test/fixtures/epoch_program.json` is stale). It fails the same way at M0+M1, before any
  slope change, and the L1 fixture holds no slopes.
- **Where M0 and M1 were measured.** You asked mid-run to work in the default checkout. The M0 baseline
  (timings, steps, ELF) and the M1 measurements were made in a separate worktree of the same code, and the
  M1 changes and M0 commit were moved to your branch afterwards; M2 and M3 were made in the default
  checkout. The guest ELF embeds source paths, so the M0 and M3 ELFs differ in data that the guest does not
  execute; steps and sizes are comparable. The worktree and its branch were removed.
- **Not parallelised**, as in the plan's "Later": the slope recording is single-threaded (0.6-0.8 s),
  `fold_advised` runs natively twice (once in the proof, once in the slope recording), the transition
  runs twice (`epoch blobs` and the builder), and the native run's BN254 MSM is unchanged.
- **Cargo.lock** of the main workspace gained rayon and its dependencies (through arkworks' `parallel`);
  the `zisk/program` and `sp1/program` locks did not change.

## 5. Surprises and proposals

- **arkworks' parallel MSM is slower than one thread on these small MSMs.** The advice phase costs about
  0.3 s of CPU in total (4 ms a proof, from 42 ms), but with arkworks' `parallel` on, per-proof MSMs of
  ~110 points on a rayon pool shared with the per-proof loop took 390-920 ms at 16 CPUs, and 1.2-1.5 s with
  plain threads over the shared pool, against 431 ms on one thread. Giving each worker thread its own
  rayon pool of one thread (so each MSM runs on its worker) gives 52-60 ms at 0-15. The per-item "summed
  CPU time" counters I first added were misleading under nested rayon (blocked tasks steal other items'
  work), so the timings show the phase's wall time only.
- **Streaming.** The per-tx unit is `aztec_ipa::prover::advice(opening, oracle)` plus `reduce_deferred`;
  nothing is batched across proofs. Only `advised_openings`'s driver takes the whole slice, and the folded
  proof and the slope recording (one MSM over the folded claim) need the whole epoch.
- **What is left in the 2.0-2.2 s:** the folded proof 0.94 s (0.3 s of it `fold_advised` on one thread),
  slopes 0.6-0.7 s, the transition's start state and recording 0.37 s, parse 0.06 s. The native run adds
  2.0 s if it stays in production, 1.0-1.2 s of it the guest's BN254 pairing-points MSM.
- **Slope count.** 589,790 slopes, more than the plan's ~557k estimate.
- **Extra checks I would propose, not run:**
  1. A ZisK step count of M2 alone, to split the +0.31% between `read`'s closure and the new weighted sum.
  2. Step counts of honk-epoch and the IPA program on the new tape, since they share `SlopeAdder`.
  3. A full ZisK proof of chonk-epoch on the M3 input, as an end-to-end check of the new tape order.
  4. A fat-LTO step count, since the numbers above are thin LTO (fat is usually 1.5-3.5% fewer).

## 6. Follow-up (M5–M10)

Written for: the user, who picked these five cuts after section 5. Worked in the default checkout on
`fc/avm-sim-rs` (your standing instruction), five commits on top of M3. Timings: minimum of 3 runs,
M3's builder and the final one interleaved, `taskset -c 0-15` as the guide and `0-31` as well. The
host was slower than during section 2 (the M3 builder's total at 0-15 is 2,296 ms here and was 2,038
then), so compare the columns of one table, not tables.

### 6.1 What was built

| Milestone | Commit | What |
|---|---|---|
| M5 | `e2a1df0dfd` | The loader folds once. `prover::fold_advised`, `prover::prove_fold` (now public) and `prover::folded_claim_slopes` (`crate::verify` of the folded claim under the batched recorder); `folded_advised_slopes` and `prove_folded_advised` keep their behaviour on top of them. `--timings` splits the IPA phases: fold, folded polynomial, folded IPA proof (only `prove`), slopes. |
| M6 | `09b2d290b8` | `triple_ipa::fold_advised` is split into `read_advised` (one transcript) and `fold_advised_reads`, which takes its two MSMs (the 12k-term check of the advice, and the folded commitment over the 79 `G_0`) as a generic closure. The guest passes `msm_buckets` with its advisor; `prover::fold_advised` passes arkworks' parallel MSM and reads the 79 transcripts through `parallel_map`, which moved from `aztec-epoch-chonk` into `aztec-ipa` (rayon, `host` feature only). The identity check stays on the host. `Folded` derives `Debug` and `PartialEq`. |
| M7 | `90414f3600` | `prover::folded_polynomial`: the openings are split across threads, each sums its challenge polynomials with their powers of `alpha`, the sums are added. `prove_fold` and the loader use it. |
| M8 | `58480445d1` | `StartTree::add_path` stops at the first level where the node it computed and its sibling are both held with those values. A node or sibling held with another value is an error (it was silently overwritten). `start_state` is split into `start_trees`, `start_paths` and `start_tree`. |
| M9 | `db2d59a639` | `Recorder::simulate` calls `trees.snapshots()` on the trees, no clone. The check stays. |

Tests added (all pass): `the_hosts_fold_is_the_guest_codes` and `the_hosts_fold_rejects_wrong_advice`
(`aztec-tests/tests/chonk_epoch.rs`, on `testdata/epoch`'s 10 Chonk proofs: the host `Folded` equals
`fold_advised(&InPlace)`'s, and a changed commitment, `C`, point or scalar is rejected);
`the_folded_polynomial_does_not_depend_on_the_threads` (1 to 32 threads equal `polynomial()`);
`paths_that_stop_early_give_the_nodes_of_paths_in_full` and `paths_that_disagree_are_rejected`
(`aztec-epoch`, on `testdata/epoch`'s start state). Also run, unchanged and passing: the 14
`chonk_epoch` tests, the 5 `triple_ipa` tests, the 10 `aztec-ipa` tests (`--features host`).

### 6.2 Phase tables (minimum of 3, ms, M3 and the final builder interleaved)

| Builder phase | M3, 0-15 | final, 0-15 | M3, 0-31 | final, 0-31 |
|---|---|---|---|---|
| parse fixture, blobs, header, AVM inputs | 59 | 71 | 67 | 69 |
| start state's witness paths | 180 | **14** | 215 | **11** |
| transition, recording | 204 | **158** | 216 | **161** |
| openings (reduce + advice) | 78 | 73 | 84 | 74 |
| fold the openings | (in the proof) | 38 | (in the proof) | 34 |
| folded polynomial | (in the proof) | 26 | (in the proof) | 18 |
| folded IPA proof (M3: fold + polynomial + prove) | 1,036 | **530** (prove only) | 917 | **399** (prove only) |
| slopes of the SRS MSM (M3: with a second fold) | 690 | **341** | 703 | **323** |
| **total before the native run** | **2,296** | **1,290** | **2,320** | **1,104** |
| native run (`--expected-output`) | 2,061 | 2,098 | 2,181 | 2,114 |

The totals are the minimum of the totals, not the sum of the column. The totals' three runs: 0-15 M3
2.30, 2.47, 2.42 s and final 1.29, 1.45, 1.32 s; 0-31 M3 2.32, 2.56, 2.61 s and final 1.10, 1.26,
1.35 s. The plan expected about 1.1-1.3 s. Where each step landed (minimum, one table of the
milestone's own A/B, 0-15): M5 slopes 616 → 301 (the second fold is gone); M6 fold 328 → 39;
M7 polynomial 151 → 23; M8 start state 195 → 11 (the estimate was 150); M9 transition 207 → 136.

### 6.3 Steps, ELF, inputs

Only M6 touches code the guests compile. ZisK chonk-epoch, thin LTO, on the M3 input:

| | steps | ELF bytes |
|---|---|---|
| M3 | 268,039,707 | 18,853,480 |
| after M6 | 268,110,159 | 18,849,416 |
| change | +70,452 (**+0.026%**, limit +0.1%) | −4,064 |

The public output equals the expected output. M7, M8 and M9 are in `aztec-ipa`'s `prover` and in
`aztec-epoch`'s `fixture` and `snapshot` modules, which only the `host` feature builds, so the guest
is the one measured at M6; I did not rebuild it at the end.

The input after M5, M6, M7, M8, M9 and the final builder at 0-15 and 0-31 is the same file as M3's:
27,231,904 bytes, SHA-256 `babd82b905e25b203fd08a4c40a8ba4b0a270f7da608b30c89e6db7b6e11081b`; the
`--expected-output` file is byte-identical to M3's (`cmp`) every time. No input is stale after M3.

### 6.4 Not done, caveats, what is left

- **Deviation in M8:** the plan stops at a level where the node just computed is already held. I also
  require its sibling to be held with the value the path gives, because a node can be held only as
  an earlier path's sibling, whose parent chain may not exist yet. Both must match, or it is an
  error; the corpus's paths agree, so nothing is rejected.
- **M9:** the recorder's own `Transition` counters change (the in-place roots are counted as they
  happen). Nothing reads them: the CLI's table is the native run's.
- **Not measured:** the step counts of honk-epoch and the IPA program, which share `Terms::sum` and
  `Folded::new` (now closures over the same MSM). Their tests were not rerun beyond the `aztec-ipa`
  unit tests. The M6 measurement is chonk-epoch only.
- **Where the time is now (0-15):** prove 0.53 s (L/R MSMs and the generator fold, as in section 2),
  slopes 0.34 s, transition 0.16 s, parse 0.07 s, openings 0.07 s, fold + polynomial 0.06 s. The
  native pre-flight run, 2.1 s, is now larger than all the rest together; section 4's BN254 MSM item
  (1.0-1.2 s of it) is the next big cut.
- **Extra checks I would propose, not run:** a ZisK step count of the final tree (to confirm the M6
  number, since the guest should be byte-identical); the two passes' slopes in parallel and the
  generator fold, from section 4.

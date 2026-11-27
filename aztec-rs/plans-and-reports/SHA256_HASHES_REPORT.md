# SHA-256 for the Chonk transcript and the blob hashes: report

Results of the SHA-256 task (two Keccak-256 uses in the epoch guest moved to SHA-256), 2026-11-22,
on `fc/avm-sim-rs` after `CHONK_KECCAK_PLAN.md`'s M5 (`ee619b6c1c`). It repeats that plan's M1–M3
with another hash, and changes the blob opening's hashes. Nothing is pushed.

| Part | State |
|---|---|
| 1. bb: a SHA-256 oracle for the Chonk transcripts | done, `f5ffc9a532` |
| 1. Guest: `Oracle::Sha256` as the programs' oracle, vectors, tests, scripts | done, `00ee9bdaf9` |
| 1. Fixture: an epoch of SHA-256 Chonk proofs | done: `corpus/epoch-32-sha256` (gitignored) |
| 2. Blob data chain and challenges on SHA-256 (Rust) | done, `d4f4977e69` |
| 2. The node's blob opening (labs patch 0014) | done, `b914d411f9` |
| Measurements: ZisK `chonk-epoch`, SP1 `chonk` | done |

## Summary

- **ZisK `chonk-epoch`, 39 txs: hash precompile cost 1.78 G → 0.99 G (−44%).**
  - Keccak-f calls: 33,693 → **7**, the output digest alone.
  - SHA-256 compressions: 43,721 → 112,941.
  - The epoch's total ziskemu cost: −4.4%, 24.39 G → 23.33 G.
- **The steps barely move: 145,863,332 → 143,079,613 (−1.9%).** A precompile call is a step or two
  either way. The saving is in what the calls cost to prove.
- **A Chonk proof's transcript:** 625 Keccak-f → 1,290 SHA-256 compressions (private-only), 979 →
  2,042 (public).
  - That is 2.06–2.09 compressions per Keccak-f, and 56% less precompile cost at ziskemu's prices
    (41,513 per Keccak-f, 8,784 per compression).
  - The expected figures were 1,288 and 2,039 ([below](#against-the-expected-figures)).
- **SP1 points the other way.** On the `chonk` program at HEAD, SHA-256 vectors against Keccak
  vectors:
  - cycles rise 3.0% (private-only) and 4.2% (public);
  - sp1-sdk's own gas estimate rises 1.6% and 2.2%.
  - The task's per-call SP1 figures (63,994 per Keccak-f, 22,695 per SHA-256 block) would predict
    26–27% less. Which one reflects proving cost is **not verified**: no proving runs.
- **bb proves Chonk with a SHA-256 transcript** under `BB_CHONK_TRANSCRIPT=sha256`.
  - The proof format and length, the VKs and their hashes are unchanged.
  - `bb verify` accepts each kind of proof only under its own transcript.
- **The blob chain (`h_b`, `F`) and `z`, `gamma`, `alpha` are SHA-256** in the guest, the host's
  KZG code, the vectors and the node's TypeScript. They agree on all five vector cases.
- **One test fails, by the task's scope:** `exports.rs`'s check that
  `l1-contracts/test/fixtures/epoch_program.json` is current
  ([What is left broken](#what-is-left-broken)).

## Commits

| Commit | |
|---|---|
| `f5ffc9a532` | feat(bb): Chonk proofs with a SHA-256 transcript, selected by BB_CHONK_TRANSCRIPT=sha256 |
| `00ee9bdaf9` | feat(avm-sim-rs): the Chonk verifier on a SHA-256 transcript, the zkVM programs on it |
| `d4f4977e69` | feat(avm-sim-rs): the blobs' data chain and challenges on SHA-256 |
| `b914d411f9` | feat(labs-patches): the node's epoch blob opening hashes with SHA-256 |

## Part 1: the Chonk transcript

**bb** (6 files):
- The Keccak flag became an oracle choice: `BaseTranscript::set_oracle(TranscriptOracle)`, with
  `HASH_FUNCTION` (Poseidon2 for `NativeTranscript`), `KECCAK` or `SHA256`, for `FrCodec` only.
  - A second boolean next to the Keccak one would have allowed both at once.
  - The four call sites now read `set_oracle(chonk_transcript_oracle())`.
- `SHA256` hashes the bytes `KECCAK` does: each buffered element's canonical `uint256_t`, 32
  bytes big-endian, the previous challenge first. The digest goes through
  `fr::from_bytes_reduced`, as `crypto::Keccak::hash`'s does.
- `chonk_transcript_oracle()` reads `BB_CHONK_TRANSCRIPT`: `keccak`, `sha256`, else Poseidon2.
- `transcript.test.cpp`: the Keccak test moved to the enum. A SHA-256 test checks two challenges
  against `crypto::sha256` of the round's bytes, and that a verifier on either other oracle
  derives another challenge. 71 of 71 `transcript_tests` pass.
- Build: `ninja bb transcript_tests` uncapped, 67 s.

**`bb verify`** on the two committed flows (the same result for both):

| Proof | unset | `poseidon2` | `keccak` | `sha256` |
|---|---|---|---|---|
| SHA-256 (`corpus/chonk-sha256`) | rejects | rejects | rejects | **accepts** |
| Keccak (`corpus/chonk-keccak`) | rejects | rejects | **accepts** | rejects |
| Poseidon2 (`testdata/chonk`) | **accepts** | **accepts** | rejects | rejects |

The new bb still proves and verifies with Poseidon2 (unset) and with Keccak: one flow each through
`gen_chonk_vectors.sh`.

**Vectors:** `BB_CHONK_TRANSCRIPT=sha256 scripts/gen_chonk_vectors.sh -o corpus/chonk-sha256`.
- All 11 pinned flows proved, and `bb verify` accepted each (51 s).
- 2,503 / 4,006 fields, and VKs byte-identical to the Keccak and Poseidon2 vectors' (so
  `EMBEDDED_VKS` holds).
- `testdata/chonk-sha256` holds the two committed flows (216 KB), next to `testdata/chonk-keccak`.

**Guest** (`avm-sim-chonk`):
- `Oracle::Sha256`: `Fr::from_hash(sha256(round bytes))`, with `avm-sim-crypto`'s SHA-256 (the
  zkVMs' precompiles). The round's bytes are built in one place for both byte oracles.
- `Oracle::ALL` lists the three oracles.
- `PROGRAM_ORACLE = Sha256`, so the `chonk` and `chonk-epoch` programs and the TripleIPA
  transcripts, which run on the proof's oracle, verify SHA-256.
- `host::oracle_from_env` takes `sha256`. `stats` counts SHA-256 compressions (`⌊n/2⌋ + 1` for
  `n` elements). The CLI's `--transcript` takes `sha256`, and `avm-sim chonk verify` prints the
  count.

**Tests:**
- `chonk.rs`: each committed vector (three directories, two flows) verifies with its own oracle
  and with neither other. The SHA-256 vectors verify as a batch with `PROGRAM_ORACLE`. The
  generated-vectors test rejects both other oracles.
- `triple_ipa.rs`: `COMMITTED` gains `chonk-sha256`, and each check rejects both other oracles.
  The slope-tape checks run on the programs' oracle, so they now run on the SHA-256 vectors.
- `chonk_epoch.rs`: the program's oracle is SHA-256 and rejects the fixture's Poseidon2 proofs.
- `BB_CHONK_TRANSCRIPT=sha256 AVM_SIM_CHONK_VECTORS_DIR=$PWD/corpus/chonk-sha256` on `chonk` and
  `triple_ipa`: all 11 flows verify, their TripleIPA openings verify, and the computed and the
  advised folds of all 11 verify.

**Scripts and docs:** `gen_chonk_vectors.sh`, `gen_epoch_fixture.sh`, `zisk.sh`, `sp1.sh`,
`zisk_runpod_prepare.sh`, the three programs, `zisk/script`'s help and `zisk/README.md` now name
SHA-256 transcripts and `BB_CHONK_TRANSCRIPT=sha256`. These scripts only describe the variable;
none of them sets it. The README's `chonk-epoch` example uses `corpus/epoch-32-sha256`.

## Part 2: the blob data chain and challenges

- **`avm-sim-epoch/src/blobs.rs`:**
  - `DataChain` hashes with `Sha256`, and `z`, `gamma`, `alpha` with `S31`, the first 31 bytes
    of SHA-256.
  - Tags, byte layouts, the 31 bytes and the module's equations are unchanged, with `K` renamed
    `S`.
  - The block's fields still go in one update. With a one-byte tag they are never block-aligned,
    and one update compresses whole blocks straight from them.
- **`avm-sim-crypto`:** there was no streaming SHA-256, so `Sha256` was added (`new`, `update`,
  `finalize`, `Default`).
  - It and the one-shot `sha256` share the padding (`finish`), and both compress whole blocks
    from the input without copying.
  - A test checks the hasher against the one-shot hash on 9 lengths fed in 7 piece sizes.
- **`avm-sim-kzg`:** `open` and `vectors` use `avm_sim_epoch::blobs`, so they follow. The
  vectors' description says SHA-256.
- **`testdata/epoch/blobs.json`:** the three checkpoints' KZG proofs at the new `z` (`avm-sim
  epoch blobs`); the commitments are unchanged.
  - The fixture's digest moved, since `D` and `E` did: `f052864e…` → `9e4ee2dc…`
    (`tests/epoch.rs`).
  - L1's check passes on the new `D` and `E`.
- **labs (patch 0014):**
  - `blob-lib/src/epoch_blob_opening.ts` hashes with `@aztec-labs/foundation/crypto/sha256`.
  - `fixtures/epoch_blob_opening.json` is regenerated (`avm-sim epoch blob-vectors`).
  - `epoch_blob_opening.test.ts`: 17 of 17 pass, so the TypeScript gives the program's chain
    values, challenges, `D` and `E` on all five cases.
  - The prover node takes `D` and `E` from it (`top-tree-job.ts`), so node and program agree.
- **Consumers:** no L1 contract or Noir circuit computes the chain or the challenges. The only
  users are `blob-lib`, the prover node, the sequencer's fixture writer (`write_json.ts`) and the
  Rust above. L1 checks only the point evaluation on `(D, E)` and `blobs_hash`, which was already
  SHA-256.

## The fixture

- **Commands:**
  - `BB_CHONK_TRANSCRIPT=sha256 gen_epoch_fixture.sh -x -R corpus/epoch-32-sha256-raw -s
    16,15,0,1` (the e2e test with the new bb, 4 min 55 s);
  - then `-c -r corpus/epoch-32-sha256-raw -o corpus/epoch-32-sha256`.
  - The labs it ran on was not recompiled after patch 0014. That doesn't matter here: the
    automine test runs no prover node.
- **Shape:** the same as `epoch-32s`: 39 txs (19 private-only, 20 public), blocks of 18, 19, 0
  and 2, one per checkpoint. The txs themselves differ.
- **Checks:**
  - All 39 tx hashes in the `public_inputs` (`tx-base-output`) equal the node's in
    `fixture.json`.
  - `avm-sim epoch run corpus/epoch-32-sha256 --program chonk-epoch --transcript sha256` gives
    digest `0x242d29d9…`, and L1's check on `(D, E)` passes.
  - **Rejections:** `chonk-epoch` with the SHA-256 oracle rejects `corpus/epoch-32s` (Keccak
    proofs) at its first proof (`Rejected("merge")`). The Rust tests reject Poseidon2 and Keccak
    proofs under SHA-256 on the committed vectors.

## Measurements

### ZisK, `chonk-epoch`

Thin LTO. The public output equals the native digest. Before is M5's run on `corpus/epoch-32s`
(`ee619b6c1c`), whose `ziskemu -X -S` report the scratchpad kept. After is the same commands at
`d4f4977e69` on `corpus/epoch-32-sha256`:
- `zisk.sh execute --steps-only --thin-lto --program chonk-epoch --chonk-epoch
  corpus/epoch-32-sha256`;
- then `ziskemu -X -S -T 120` on the plain ELF.

| ZisK | M5, epoch-32s, Keccak | Now, epoch-32-sha256, SHA-256 |
|---|---|---|
| **Steps** | **145,863,332** (3.74 M per tx) | **143,079,613** (3.67 M per tx), −2.78 M, −1.9% |
| — `reduce` × 39 | 26,572,778 | 24,678,720 (−1.89 M) |
| — of which the transcript hashes (3,506) | 6,434,459, 1,835 per hash | 4,438,123, 1,265 per hash |
| — the TripleIPA check | 68,189,678 | 68,102,399 |
| — everything else | 34,062,253 | 33,270,134 (the txs differ) |
| **Keccak-f calls** | **33,693** | **7** |
| — the Chonk and TripleIPA transcripts | 33,277 | 0 |
| — the blob chain and challenges | 409 | 0 |
| — the output digest (832 bytes) | 7 | 7 |
| **SHA-256 compressions** | **43,721** | **112,941** |
| — the Chonk and TripleIPA transcripts | 0 | 68,352 |
| — the blob chain and challenges | 0 | 868 |
| — tx hashes, category hashes, the fold's seed, versioned hashes | 43,721 | 43,721 |
| Keccak-f cost (41,513 per call) | 1,398,697,509 | 290,591 |
| SHA-256 cost (8,784 per call) | 384,045,264 | 992,073,744 |
| **Both hashes' cost** | **1,782,742,773** | **992,364,335**, −790.4 M, **−44.3%** |
| All precompiles' cost | 9,079,873,110 | 8,266,088,379, −9.0% |
| **Total cost (ziskemu, cost version 1)** | **24,394,565,801** | **23,329,893,713**, −4.4% |
| Emulation | 16.4 s | 14.5 s (host noise) |
| ELF | 18,837,112 B | 18,843,872 B (+6,760 B) |
| Input | 23,057,680 B | 23,057,640 B |

- **Where the counts come from:**
  - The transcripts' counts are the native verifier's, run on each fixture with the `stats`
    feature (a temporary test, not committed).
  - The blob rows are the formula on each checkpoint's one block. The new fixture's data, with
    1,083, 547, 7 and 24 fields per block, gives 836 + 32 compressions and 393 + 16 Keccak-f.
  - With the rest unchanged (154 category hashes in both), the rows sum exactly to ziskemu's
    totals, 112,941 and 33,693.
- **The transcripts' share:** 1.381 G → 0.600 G of precompile cost (−56.5%). The blobs': 17.0 M →
  7.6 M.
- **`43,663`**, the task's figure for M5's SHA-256 count, is M4's run. M5's has 58 more, for the
  advised points in the fold's seed.
- **The output digest stays Keccak** (out of scope: L1 rebuilds it), so the epoch still makes 7
  Keccak-f calls, and so still needs ZisK's Keccakf state machine. Whether 33,693 calls took more
  than one Keccakf segment was not measured. **Not verified:** no proving run.
- **No AVM `KECCAKF1600`** ran in the epoch: the 7 calls are exactly the digest of the output's
  (11 + 3·4)·32 + 96 = 832 bytes.

### SP1, the `chonk` program on the two committed flows

`sp1.sh execute --program chonk --chonk <flow>`, each flow alone, both at HEAD's code:
- the SHA-256 vectors with HEAD's program;
- the Keccak vectors with `PROGRAM_ORACLE = Keccak`: a temporary edit, built, run and reverted;
  the rest of the code is the same.

The public values equal the native digest in all four runs.

| SP1 | Keccak program, Keccak vectors | SHA-256 program, SHA-256 vectors | |
|---|---|---|---|
| private-only, cycles | 12,354,824 | 12,720,241 | +2.96% |
| public, cycles | 13,163,042 | 13,713,303 | +4.18% |
| private-only, SP1 gas (sp1-sdk 6.10 estimate) | 13,213,735 | 13,431,032 | +1.64% |
| public, SP1 gas | 14,898,000 | 15,231,287 | +2.24% |
| private-only, hash syscalls | `KECCAK_PERMUTE` 625; `SHA_EXTEND`, `SHA_COMPRESS` 6 each | `SHA_EXTEND`, `SHA_COMPRESS` 1,296 each | |
| public, hash syscalls | `KECCAK_PERMUTE` 979; SHA 6 each | SHA 2,048 each | |
| hashes at the task's per-call figures (63,994 / 22,695) | 40.13 M / 62.79 M | 29.41 M / 46.48 M | −26.7% / −26.0% |
| ELF | 1,106,680 B | 1,106,680 B | |

- The 6 SHA-256 blocks in both runs are the batch digest. The other 1,290 and 2,042 are the
  transcript's, as natively.
- **SP1's own measures rise.** Its gas estimate is smaller than the task's per-call figures would
  give for the hashes alone, so the two are not in the same units.
- SHA-256 is two syscalls per block (extend and compress), and the guest packs each block into
  SP1's 64-word schedule. Whether that, or the gas model's weighting of the SHA chips, accounts
  for the rise was not investigated.
- **Not verified:** which number reflects SP1 proving cost. That takes a proving run, which the
  task excluded.

### Against the expected figures

- **Transcript per proof:**
  - Measured natively: **1,290** (private-only) and **2,042** (public) SHA-256 compressions,
    against the expected 1,288 and 2,039.
  - A proof's transcript is 70 hashes, and a hash of `n` 32-byte elements takes `⌊n/2⌋ + 1`
    compressions, padding included.
  - The guests confirm the native count: SP1 makes 1,290 + 6 and 2,042 + 6 compressions, and
    ZisK's epoch total matches the native model to the unit.
- **The gap** is 2 and 3 compressions, 0.2%. The obvious miscount doesn't explain it: dropping the
  padding block of the rounds that fill whole blocks (5 and 6 per proof) gives 1,285 and 2,036.
  **I could not reconstruct how the expected figures were made.**
- **The epoch's remaining Keccak-f** is the output digest alone, as expected (7 calls). No AVM
  opcode call: the epoch's public calls are token transfers.

## Checks run

- `cargo test --release --locked --no-fail-fast` in `avm-simulator-rs`: **363 pass, 1 fails**
  (`the_l1_contracts_epoch_program_values_are_current`, [below](#what-is-left-broken)).
- `cargo clippy --release --locked --workspace --all-targets -- -D warnings` is clean, and
  `cargo fmt --check` passes in the main, `zisk/` and `sp1/` workspaces.
- bb: `transcript_tests` 71/71. The bb test suite (`./bootstrap.sh test`) and `chonk_inputs.sh
  check` were **not run**. The VKs of all 11 SHA-256 vectors are byte-identical to the Keccak
  ones', and the default path proves and verifies.
- labs: `blob-lib`'s `epoch_blob_opening.test.ts`, 17/17. **Not run:** the prover node's tests
  (`prover-node-publisher.test.ts`, `epoch-session.test.ts`), and labs' compile (its `dest/`
  still holds the Keccak opening until the next labs build).
- Genesis constants were not regenerated: no protocol class id moved (no Noir, contract or
  transpiler change).

## What is left broken

- **`exports.rs`'s `the_l1_contracts_epoch_program_values_are_current` fails.**
  - `l1-contracts/test/fixtures/epoch_program.json` still holds the Keccak opening's `blobD`,
    `blobE` and digest (`f052864e…`).
  - I tried to regenerate it, and the session's permission check refused the write: l1-contracts
    is out of this task's scope.
  - The fix is the test's own command: `cargo run --release -p avm-sim-cli -- epoch l1-fixture
    testdata/epoch -o ../l1-contracts/test/fixtures/epoch_program.json` (in `avm-simulator-rs`).
  - L1's own test (`epochProgram.t.sol`) only runs the point-evaluation precompile on the
    fixture's `D` and `E`, which are a valid opening either way. By reading; not run.
- **`l1-contracts/test/fixtures/epoch_program_keys.json`** was already stale (program keys). Its
  digest is now stale too.
- **The six L1 checkpoint fixtures** (`l1-contracts/test/fixtures/*_checkpoint_*.json`) hold
  `blobInputs` that the sequencer's `write_json.ts` made with the Keccak opening.
  - They stay valid for L1, which recomputes no challenge.
  - The next `regenerate_genesis_constants.sh --fixtures` will write the SHA-256 ones.
  - By reading; not run.
- **`chonk-epoch` on any earlier fixture is rejected at its first Chonk proof.** That covers
  `testdata/epoch`, `corpus/epoch-32`, `-72` (Poseidon2), `epoch-32k` and `epoch-32s` (Keccak).
  - Run on `epoch-32s`. The others by reading: their proofs are Poseidon2 or Keccak.
  - `testdata/epoch` was already rejected (its tx hashes); `tests/chonk_epoch.rs` covers it.
- **The corpus fixtures' `blobs.json`** (`corpus/epoch-32`, `-72`, `-32k`, `-32s`; gitignored)
  hold KZG proofs at the Keccak challenges.
  - The programs still run them, since neither checks the opening: L1 does.
  - But `avm-sim epoch run` reports L1's check as FAILS. Seen on `epoch-32s` with `--transcript
    keccak`; the other three by reading.
  - ZisK's comparison with the native digest is unaffected.
  - Fix: `avm-sim epoch blobs <dir>`. Not done, so the directories stay as they were measured.
- **RunPod bundles** prepared for `chonk-epoch` before this change hold the Keccak ELF and
  inputs (by reading).
- **wasm:** bb.js doesn't forward `BB_CHONK_TRANSCRIPT` to the wasm module: M1's forwarding was a
  prototype and is not in the tree. A browser PXE would prove Poseidon2 transcripts. Native
  proving, which the e2e PXE uses, takes the variable.

## Not verified

- Proving cost in either zkVM: no proving runs. This includes the Keccakf segment question and
  SP1's gas going up while the per-call figures predict a fall.
- Client-side proving time with the SHA-256 transcript: not measured. M1's Keccak timing found the
  hashing to be milliseconds of a multi-second prove.
- The bb test suite beyond `transcript_tests`, the labs compile, and the prover node's tests.

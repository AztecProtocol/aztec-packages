# Epoch program: plan

Plan for the step after `HONK_VERIFIER_REPORT.md`, written 2026-11-19 for the agent that takes it
over. Read `HONK_VERIFIER_REPORT.md`, `ROLLUP_CIRCUITS.md` and `avm-simulator-rs/README.md` first;
this file does not repeat them.

Nothing in this plan is built or measured unless it says so. Estimates are marked as estimates.

## Contents

1. Where we are
2. The objective
3. The design that was agreed
4. What was checked in the code
5. Decisions
6. What to do now (milestones)
7. Order of commits
8. What is done later
9. Risks
10. How to work in this repository

## 1. Where we are

- The guest (`avm-simulator-rs`) simulates the public part of a batch of transactions in ZisK and
  SP1. It trusts its DB answers: no Merkle checks.
- bb proves a circuit that verifies a real Chonk proof as UltraHonk with a Keccak transcript and a
  deferred IPA claim (`--scheme ultra_honk --oracle_hash keccak --ipa_accumulation`, commit
  `7e37790c46`).
- `crates/avm-sim-honk` verifies those proofs in the guest: 1.12 M ZisK steps per private-only
  proof and 1.49 M per public proof in a batch of 16, against 18.3 M for a Chonk proof. A simulated
  token transfer is about 0.31 M steps.
- The circuits proven so far are two wrappers of our own (`avm-simulator-rs/noir/`), not protocol
  circuits. They verify a Chonk proof and expose the kernel's public inputs and the Chonk VK hash.
- IPA claims are returned and not checked. The user's instruction is to ignore them for now.

## 2. The objective

In the user's words, shortened:

Today the private tx base verifies the Chonk proof, does the tree insertions and more. The public
tx base verifies the Chonk proof and the AVM proof (the AVM does the insertions). Then tx merges,
block roots, block merges, checkpoint roots, checkpoint merges and the root rollup run.

What we want:

- **The private tx base only verifies the Chonk proof.** Tree insertions and the rest move to the
  guest. The same for the public tx base. The two are unified eventually; keeping two is easier
  now.
- **One guest program replaces everything above the tx bases.** It was thought of as "checkpoint";
  call it "epoch", since it should process a whole epoch. It may be made smaller later.
  - It takes each tx and its DB hints as hinted input, and each tx base proof.
  - It verifies all the tx base proofs.
  - It runs every public tx through the AVM simulator.
  - It will make the tree insertions, but not yet.
- **The program proves the whole transition function**: from DB state A, executing these
  transactions, to DB state B. Its output reflects that, as the root rollup's does today.
- Blobs and logs are ignored for now, but they are in the output's schema.
- The output need not match what L1 verifies today, and it is not expected to be sound for the
  protocol until blobs, logs and the rest are implemented.

## 3. The design that was agreed

This section is the explanation given to the user, who accepted it with the answers in section 5.

### Tx base outputs

The public tx base nearly exists:
[public_chonk_verifier.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/public_chonk_verifier.nr)
(the `chonk-verifier-public` circuit) verifies the Chonk proof, checks the hiding kernel's VK index
and its membership in the VK tree at the kernel's own `constants.vk_tree_root`, and outputs the
kernel's public inputs and a prover id. The private tx base is its twin over
`PrivateToRollupKernelCircuitPublicInputs`.

Both output:

- **The whole kernel output** (1,282 fields private-only, 2,785 public). The guest needs most of
  it: side effects, call requests, gas, fee payer, constants. This is what the wrappers expose, so
  the measured verification cost applies.
- **The tx hash, computed in the circuit.** It is a Poseidon2 hash of the whole kernel output
  (`DOM_SEP__PRIVATE_TX_HASH` or `DOM_SEP__PUBLIC_TX_HASH`), and the guest needs it for the tx
  effect and to match the AVM's inputs. In the guest it would cost about 4.6 M steps (private-only)
  or 9.9 M (public) at 10.6k steps per permutation, several times the proof verification. In the
  circuit it is an estimated tens of thousands of gates on a 1.5 M-gate circuit.
- **The anchor block header's hash**, for the same reason. It saves about 10 permutations per tx;
  the guest needs it later for the archive membership check.
- **No prover id.** The epoch program commits to it once.

The rule: per-tx work that needs no state and is heavy in Poseidon2 stays in the circuit. Anything
that touches state or the block's context moves to the guest. The hiding kernel's VK check stays in
the circuit, so the guest only compares `vk_tree_root` with the epoch's.

Left for later:

- **Trimming the output.** Public inputs cost the guest roughly 250–350 steps per field: about
  0.45 M of the 1.12 M per private-only proof. Most fields are zero padding, so a compact encoding
  could save up to that.
- **Contract class logs.** Checking 3,000 log fields against their hash is about 1,000 permutations
  and belongs in the circuit. It only matters once logs are handled.

### Epoch program output

The state transition is what the root rollup outputs today. The archive is the tree of block header
hashes, and each header holds the four world-state tree snapshots. So "state A to state B" is
`previous_archive_root` to `new_archive_root`.

| Field | What it is for | What computing it needs |
| --- | --- | --- |
| `chain_id`, `version`, `vk_tree_root`, `protocol_contracts_hash`, `prover_id` | L1 checks them against its configuration | a check per tx |
| `tx_base_vk_hashes` (new): private, public | which two circuits the guest accepted | nothing |
| `previous_archive_root`, `new_archive_root` | the state transition; L1 compares with its stored archives | block headers, so trees, tx effects and the blob sponge |
| `checkpoint_header_hashes[]` | ties the proof to what the committee attested (slot, timestamp, coinbase, gas fees, mana) | checkpoint headers |
| `fees[]`: coinbase and amount per checkpoint | rewards on L1 | fee computation |
| `out_hash` | L2→L1 messages, for the Outbox | SHA-256 trees |
| `previous_inbox_rolling_hash`, `end_inbox_rolling_hash` | L1→L2 messages consumed | a SHA-256 chain |
| blob accumulator: `blob_commitments_hash`, `z`, `y`, `c` | data availability | blobs, BLS12-381 |

Differences from `RootRollupPublicInputs`:

- **One digest.** ZisK allows 64 public output words of 32 bits. The guest commits the Keccak-256
  hash of the serialized output, and L1 would recompute it. The arrays then need no padding to 32
  checkpoints.
- **A checkpoint range.** L1's `submitEpochRootProof` takes `start` and `end`. The program is
  called "epoch" and works on any number of checkpoints.
- **The tx base VK hashes** are in the output, until they become constants of the guest or leaves
  of the VK tree.
- **IPA claims are an open hole.** The root rollup checks them today. Here nothing in the output
  covers them.

### What there is besides state

Everything the rollup circuits do today, listed so that nothing is forgotten:

- **Messages:** the L1→L2 tree append per block, the inbox rolling hash, and the out hash.
- **Fees and mana:** each tx's fee, the fee payer's balance write for private-only txs, the gas fee
  checks, and the fee of each checkpoint to its coinbase.
- **Tx effects:** logs (private, public, contract class), the blob encoding and sponge, and the tx
  effects tree root of each block header.
- **Tx validity:** the anchor block in the archive, the expiration timestamp, chain id and version,
  gas limits.
- **Sequencing:** block numbers, timestamps, and the limits of 72 blocks and 1,024 messages per
  checkpoint.
- **Contract DB:** the class, instance and bytecode checks behind the AVM's hints.
- **Blobs:** the evaluation and batching in BLS12-381.

`ROLLUP_CIRCUITS.md` describes each of these as the circuits do them.

### The first version

- **Checked:** every tx base proof against the two VK hashes; the constants of every tx against the
  epoch's; the AVM's tx against the verified kernel output; the AVM execution itself.
- **Not checked:** DB answers, private-only insertions, headers, messages, fees, blobs, logs.
- **Fields the guest cannot compute yet** come from the input as hints and pass through to the
  output. The output keeps its final shape, and each later step turns a hint into a computation
  without changing the expected value.

## 4. What was checked in the code

- **Root rollup output:**
  [root_rollup_public_inputs.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/abis/root_rollup_public_inputs.nr).
  L1 rebuilds it in `computeEpochProofPublicInputs`
  ([EpochProofLib.sol:292](l1-contracts/src/core/libraries/rollup/EpochProofLib.sol#L292)): the
  archives and the previous inbox rolling hash from storage, the header hashes from what was
  proposed, chain id, version, VK tree root and protocol contracts hash from the configuration.
- **Checkpoint header:**
  [checkpoint_header.nr](noir-projects/fnd/noir-protocol-circuits/crates/types/src/abis/checkpoint_header.nr).
  Its hash is `sha256_to_field` of its bytes.
- **Tx hash:** `PrivateToRollupKernelCircuitPublicInputs::hash` and
  `PrivateToPublicKernelCircuitPublicInputs::hash`, Poseidon2 over the serialized struct with a
  separator.
- **VK indices:** `HIDING_KERNEL_TO_ROLLUP_VK_INDEX` 4, `HIDING_KERNEL_TO_PUBLIC_VK_INDEX` 5
  (`types/src/constants.nr`).
- **The guest today:**
  - `crates/avm-sim-guest` takes a `GuestInput` per tx: the simulation config, the block's global
    variables, the AVM's `Tx`, the protocol contracts and the recorded DB answers.
  - `summarize_batch` simulates a batch and commits a summary of the first result only.
  - The AVM's `Tx` (`crates/avm-sim-core/src/types.rs:387`) holds the tx hash, gas settings,
    effective gas fees, contract deployment data, both halves of the accumulated data, the
    setup, app-logic and teardown calls with their calldata, the gas used by private and the fee
    payer.
  - `zisk/program/src/bin/honk.rs` and `sp1/program/src/bin/honk.rs` verify a batch of proofs with
    `avm_sim_honk::batch::verify_encoded` and commit a SHA-256 digest.
- **The test data does not match up.** This is the main gap.
  - The pinned Chonk flows (`barretenberg/cpp/chonk-pinned-flows`) are profile captures:
    `captureProfile` in `labs/yarn-project/end-to-end/src/bench/client_flows/benchmark.ts` records
    the execution steps of a tx that is never sent (a separate tx is sent only with
    `SANITY_CHECKS`). No AVM inputs exist for them.
  - The corpus AVM inputs (`corpus/*.bin`, 128 files averaging 150 KB) come from bb-prover tests
    and end-to-end tests with `DUMP_AVM_INPUTS_TO_DIR`. No Chonk proofs exist for them.
  - So no tx has both a Chonk proof and AVM inputs, and no block or checkpoint data is recorded.
- **What can produce matched data:**
  - `DUMP_AVM_INPUTS_TO_DIR` makes the node dump the AVM inputs of every public tx it simulates
    (`labs/yarn-project/simulator/src/public/public_tx_simulator/factories.ts`).
    `scripts/gen_corpus.sh` already runs end-to-end tests that way.
  - The end-to-end setup has a `proverEnabled` option for the PXE
    (`labs/yarn-project/end-to-end/src/fixtures/setup.ts:146` and `:716`), used by
    `fixtures/e2e_prover_test.ts`. Not tried.
  - `labs/yarn-project` is built in this tree (`node_modules` and `end-to-end/dest` exist).

## 5. Decisions

| Topic | Decision |
| --- | --- |
| Tx base output (user) | The whole kernel output plus the tx hash. Trimming may come later. |
| Epoch output (user) | The root rollup's content plus the tx base VK hashes, committed as one digest. The digest is Keccak-256, since L1 will redo it. |
| Fields not computed yet (user) | Hint them if it is easy. Otherwise zero. |
| Where the circuits live (user) | Whatever is easier. Manual and separate is fine and preferred for now. The user will later want this in the real node and prover stack, so do not design against that. |
| Circuits | New circuits in `avm-simulator-rs/noir/`, next to the wrappers. The protocol circuits and their VKs are not touched. |
| Two tx bases | Kept separate. |
| Prover id | Not in the tx bases. An input of the epoch program, in its output. |
| IPA claims (user, earlier) | Ignored. Returned by the verifier and dropped. Do not estimate or design their handling. |
| Program name | `epoch`. The existing AVM-only program and its corpus parity tests stay as they are: they are the AVM's regression baseline. |
| Measurement | Execution only: ZisK steps and SP1 cycles. No zkVM proving. |

## 6. What to do now

### Milestone 1: the tx base circuits

Two circuits in `avm-simulator-rs/noir/crates/`: `tx_base_private` and `tx_base_public`.

Each one:

1. Verifies the Chonk proof (`std::verify_proof_with_type(..., PROOF_TYPE_CHONK)`, as the wrappers
   do).
2. Checks the hiding kernel's VK: its index, and its membership in the VK tree at the kernel's
   `constants.vk_tree_root`. Use `ChonkProofData` and `validate_in_vk_tree` from the protocol
   `types` crate if they can be used from outside, as `public_chonk_verifier.nr` does.
3. Has as public inputs, in this order: the kernel's public inputs, the tx hash, the anchor block
   header's hash.

Notes:

- The VK membership check needs a VK tree path whose root is the tx's `vk_tree_root`. Milestone 2's
  fixture provides it. If that turns out to be hard, keep the Chonk VK hash as a public input, as
  the wrappers do, have the guest put it in its output, and say so in the report.
- Prove them with bb as the wrappers are proven (`scripts/gen_honk_vectors.sh` is the model).
  Record gates, log_n, proving time and peak memory.
- Keep the wrappers and their vectors: the Honk verifier's tests use them.

**Done when:** both circuits prove and verify with bb on a real Chonk proof, and
`avm-sim honk verify` accepts the proofs.

### Milestone 2: an epoch fixture from the real stack

The epoch program needs, for the same txs: a real Chonk proof, the AVM inputs, and the data of
their blocks. Section 4 says why nothing existing has that.

Make a small one with an end-to-end run:

- **The run:** a test with a PXE that proves for real (`proverEnabled`), a node with
  `DUMP_AVM_INPUTS_TO_DIR`, and fake rollup proofs. It sends a few private-only txs and a few
  public ones (a token `transfer` and `transfer_in_public` are enough), over at least two blocks.
- **What it writes:**
  - per tx: the kernel's public inputs, the Chonk proof, the hiding kernel's VK with its VK tree
    index and sibling path, and for public txs the dumped AVM inputs (matched by tx hash);
  - per block: the header and the global variables;
  - per checkpoint: the header, and what the node exposes of it;
  - for the range: the archive roots before and after, and whichever root rollup public inputs can
    be read off easily. What cannot is left zero.
- **Where the code lives:** the test's source in `avm-simulator-rs/scripts/`, copied into
  `labs/yarn-project/end-to-end/src/` for the run by a script (`scripts/gen_epoch_fixture.sh`).
  Nothing is committed inside `labs/`.
- **Then** the script proves each tx's tx base circuit with bb and writes the epoch input of
  milestone 3.
- **What is committed:** a fixture of a few txs under `testdata/epoch/`, if it stays small (a tx is
  roughly a 12 KB proof, 41 or 89 KB of public inputs and about 150 KB of AVM inputs). Larger ones
  go to `corpus/`, which git ignores.

If real client proving inside the test does not work, try capturing the execution steps of the tx
that is sent and proving them with `bb prove --scheme chonk`, as `scripts/gen_chonk_vectors.sh`
does for the pinned flows.

**Stop and report** if no matched fixture can be made in reasonable time. Do not build the epoch
program on mismatched data with the binding switched off.

**Done when:** one command regenerates the fixture, and every tx in it has a tx base proof that
`avm-sim honk verify` accepts, and every public tx has AVM inputs with the same tx hash.

### Milestone 3: the epoch program, natively

A new crate `crates/avm-sim-epoch` (`no_std` with `alloc`, like `avm-sim-guest`), depending on
`avm-sim-honk` and `avm-sim-guest`.

**Input** (one encoding, in the style of `avm-sim-guest`'s codec):

- the constants: chain id, version, VK tree root, protocol contracts hash, prover id;
- the two tx base VKs;
- the hinted output fields;
- checkpoints, each with its blocks, each with its global variables and its txs in order;
- per tx: its kind, the tx base proof and public inputs, and for a public tx its simulation input
  (today's `GuestInput`, or what is left of it once the tx is built from the kernel output).

**What it does:**

1. Verifies all the tx base proofs as one batch (`avm_sim_honk::batch`), each against the VK of its
   kind. Drops the IPA claims.
2. Decodes each kernel output from the verified public inputs. Only the fields that are used need
   decoding.
3. Checks each tx's chain id, version, VK tree root and protocol contracts hash against the
   epoch's, and each block's global variables against the chain id and version.
4. For each public tx, ties the AVM's `Tx` to the kernel output. This is step 1 of
   [public_tx_base_inputs_validator.nr](noir-projects/fnd/noir-protocol-circuits/crates/rollup-lib/src/tx_base/components/public_tx_base_inputs_validator.nr),
   done against the AVM's inputs:
   - the tx hash (the tx base's output), gas settings, fee payer, gas used by private;
   - the effective gas fees, computed from the block's gas fees and the gas settings;
   - the setup, app-logic and teardown call requests;
   - both halves of the note hashes, nullifiers and L2→L1 messages.

   Prefer building the `Tx` from the kernel output, so the input holds each value once. Comparing a
   hinted `Tx` against it is acceptable as a first step.
5. Find out what ties calldata to the call requests' calldata hashes, and the contract deployment
   data to the kernel's log hashes. If the simulator does not check them, add the checks, measure
   them, and report the cost. If one is too expensive to keep, say so in the report and leave it
   out visibly, not silently.
6. Simulates the public txs in order with the existing batch code.
7. Builds the output and returns its Keccak-256 digest.

**The output's encoding** must be something Solidity can rebuild cheaply: 32-byte big-endian
words in the order of the table in section 3, with the number of checkpoints before the two
per-checkpoint lists. Document it in the crate. For each field, the documentation and the CLI say
whether the guest computed it, checked it, or passed a hint through.

**The simulation's results** are not connected to the output in this version: tree roots and tx
effects only reach it through headers, which are hinted. Say this plainly in the crate's
documentation and the report.

**CLI:** `avm-sim epoch run <fixture>` prints the output's fields, the digest, the number of txs of
each kind and the operation counts.

**Tests:** the fixture runs and gives a pinned digest. Rejections: a tampered proof, a tx base
proof of the other kind's VK, a kernel output that differs from the AVM's tx in each compared
group, a tx with another chain id or VK tree root.

**Done when:** the tests pass, and `cargo fmt` and clippy are clean for the default members.

### Milestone 4: in the guests

- An `epoch` binary in `zisk/program` and `sp1/program`: reads the epoch input, runs the crate,
  commits the 32-byte digest. `zisk.sh` and `sp1.sh` get `--program epoch --epoch <fixture>`, and a
  way to repeat the fixture's txs to reach larger sizes.
- The digest in both guests must equal the native one.
- **Measure:** the fixture as it is, then 16 and 64 txs. Report total steps, and per tx of each
  kind, split into proof verification, decoding and the tie to the AVM, simulation, and the output.
  Compare with the Honk report's 1.12 M and 1.49 M per proof and 0.31 M per simulated transfer.
- Profile once (`zisk.sh profile --thin-lto`) and fix what is cheap to fix. Tuning beyond that is
  not the goal of this round.

**Done when:** both guests run the fixture and the numbers are in the report.

### Milestone 5: the report

`EPOCH_PROGRAM_REPORT.md` at the repository root, untracked, in the form of
`HONK_VERIFIER_REPORT.md`: conclusion and numbers first, then one section per milestone.

It must say:

- the numbers above, and bb's side for the two circuits;
- which output fields are computed, checked or hinted;
- what the fixture holds and how it was made;
- what changed from this plan and why;
- for the tree work of section 8: an estimate from a count of the fixture's txs' insertions, since
  it decides what the program will cost.

## 7. Order of commits

One change per commit, conventional commits, scope `avm-sim-rs`.

1. `feat(avm-sim-rs): tx base circuits that verify a Chonk proof and output the tx hash`
2. `feat(avm-sim-rs): gen_epoch_fixture.sh` (the test source and the script)
3. `test(avm-sim-rs): an epoch fixture of ...` (the committed data)
4. `feat(avm-sim-rs): decode the kernels' public inputs`
5. `feat(avm-sim-rs): the epoch program` (the crate, with its tests)
6. `feat(avm-sim-rs): avm-sim epoch run`
7. `feat(avm-sim-rs): run the epoch program in ZisK`
8. `feat(avm-sim-rs): run the epoch program in SP1`
9. Tuning commits, one each.

## 8. What is done later

Not part of this round. In the order that seems right today:

1. **World state.** The Merkle code, then:
   - check the AVM's DB answers (reads and writes with their sibling paths);
   - make the private-only txs' insertions: note hashes, nullifiers, the fee payer's balance write;
   - chain the tree snapshots through each block, so that state A to state B is real.

   This is likely the largest cost of the whole program: the trees are 40 to 42 levels of Poseidon2
   at 10.6k steps per permutation, so one sibling path is about 0.45 M steps. Counted on
   2026-11-19 (estimates from counts, nothing run in a guest):

   - **Per operation, done as the AVM does it** (`vm2/simulation/gadgets/*_tree_check.cpp`): a read
     is one path (36 to 44 permutations); a note hash append 87; a nullifier insertion 171; a
     public data write 85 for an existing slot and 167 for a new one.
   - **The corpus's 64 public txs** (tree hints of their AVM inputs): median 4.5 reads, 1 public
     data write and 1 nullifier insertion, about 840 permutations or 9 M steps. A token transfer
     is 6–7 reads, 3 public data writes and 1 nullifier insertion, about the same. The largest is
     11,260 permutations (119 M steps). These are test txs, not network traffic.
   - **Caps per tx:** 64 note hashes, 64 nullifiers and 64 public data slots, private and public
     together. Reads are capped by gas only: 6 M L2 gas buys 11,904 `NOTEHASHEXISTS` (504 gas, one
     42-level path each), about 5.3 G steps. Per gas, a read costs the guest about 15 times what a
     write does.

   So do not copy the AVM's path per operation. Check each block's reads against its start root and
   compute its end root once, over the leaves it touched, with the block's own writes kept in
   memory. Per-tx roots are not needed once the AVM's public inputs are gone; per-block roots are,
   for the headers. Count and measure on one tx first, before building it all.
2. **The contract DB's checks**: class ids, bytecode commitments, instance addresses.
3. **Tx validity and fees:** the anchor block in the archive, expiration, gas limits, the fee and
   the fee payer's balance.
4. **Tx effects:** the tx effects tree leaf and root, L2→L1 message siloing and the out hash, logs.
   The contract class log check goes into the tx base circuits.
5. **Headers and messages:** block headers and the archive, the L1→L2 message tree, the inbox
   rolling hash, checkpoint headers, fees per checkpoint. This removes the hints for the archive
   roots, the header hashes, the fees, the out hash and the inbox hashes.
6. **Blobs:** the encoding, the sponge and the BLS12-381 evaluation. This removes the last hints.
7. **IPA claims.**
8. **Cost work:** a trimmed tx base output; one tx base circuit for both kinds.
9. **Integration with the real stack:**
   - the real tx base circuits changed and proven with Keccak by the prover client;
   - their Keccak VKs as leaves of the VK tree or constants of the guest;
   - the orchestrator producing the guest's input, in place of the merge and root circuits;
   - an L1 verifier for the zkVM's proof that rebuilds the digest;
   - proving a run the size of an epoch in the zkVM, and the input's size at that scale.

## 9. Risks

- **The fixture** is the main unknown. Real client proving in an end-to-end test, matching the
  dumps by tx hash, and reading block and checkpoint data from the node have not been tried.
- **The VK tree path** for the hiding kernel must be for the same VK tree root as the txs'. It is
  if the fixture's txs come from this tree's build.
- **Building the AVM's `Tx` from the kernel output** may need more hints than expected (calldata,
  contract deployment data). Comparing against a hinted `Tx` is the fallback.
- **Poseidon2 in the tie to the AVM** (calldata hashes, class log hashes) could cost more than the
  proof verification for some txs.
- **Input size.** An epoch of real size is far larger than anything run so far. Not a goal of this
  round, but note what the fixture's input weighs per tx.
- **`labs/` is a patched submodule.** Files copied into it for the run must be removed afterwards,
  and `yarn.lock` changes must not be committed.

## 10. How to work in this repository

These are standing instructions from the user; follow them without asking again.

- **Resources:** heavy runs use at most 32 CPUs and 50 GB of memory:
  `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G ...`. Do not look into what else
  runs on the host.
- **zkVM guests:** rebuild only when it is worth it. Iterate with `zisk.sh --thin-lto` and confirm
  final numbers with the default build. Do not rebuild ZisK itself. No zkVM proving or aggregation
  unless asked.
- **Commits:** local only, conventional commits, one change per commit. Never push, never amend,
  no `Co-Authored-By` trailer. Stage named files or `git add -u`, then `git restore --staged labs`.
  Never `git add labs`.
- **Plan and report documents** stay untracked at the repository root.
- **Never without the user's permission:** updating VKs (`chonk_inputs.sh update`), regenerating
  genesis constants, `pin-standard-build`.
- **Third-party code** (bb-ref and the like) only in the scratchpad.
- **No subagents or workflows** unless the user asks.
- **Priorities:** working code and step costs over hardening. Compare at `HEAD`; do not rebuild old
  commits.
- **Use the tree's own tools:** `noir/noir-repo/target/release/nargo` and
  `barretenberg/cpp/build/bin/bb`, never globally installed ones.
- **End-to-end tests** run as `scripts/gen_corpus.sh` runs them:
  `env -u root -u ci3 ... ./scripts/test_simple.sh <path>` in `labs/yarn-project/end-to-end`. They
  need anvil.
- **Code comments:** only for a non-obvious why. Never describe a change against an older version.
- **A failing test** is assumed to be caused by your change until shown otherwise. For a bug fix,
  show the failing test first, then the fix.

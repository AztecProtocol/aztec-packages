# Keccak UltraHonk verifier in the zkVM guest: plan

Written on 2026-11-19 for the agent that will do the work. It is self-contained: what the idea is,
why, what was checked, what is not known, and the order of work. Background on the previous attempt
is in `CHONK_VERIFIER_REQUIREMENTS.md`, `CHONK_VERIFIER_PLAN.md` and `CHONK_VERIFIER_REPORT.md` at
the repository root; read the report's summary before starting.

## 1. The idea

The AVM simulator (`avm-simulator-rs/`) runs as a guest in two zkVMs, ZisK and SP1. The longer-term
goal is for the guest to cover a whole rollup checkpoint (`ROLLUP_CIRCUITS.md`). Each transaction
carries a client proof (a Chonk proof) that someone has to verify.

- **What was tried**: verifying Chonk proofs in the guest (`crates/avm-sim-chonk`). It works, and
  costs 20.6 M ZisK steps per private-only proof, 26.5 M per public one, 18.3 M per proof in a batch
  of 16. Half is Poseidon2 (the transcript), a quarter the ECCVM's Grumpkin MSMs. A simulated token
  transfer is 0.31 M steps, so this is too expensive.
- **The new split**: barretenberg (bb) keeps verifying the Chonk proof in-circuit, in the tx base
  circuits, as it does today. Those proofs are independent per transaction, so they parallelize.
  What changes is the proof bb outputs for them: UltraHonk with a **Keccak transcript** instead of
  Poseidon2, still carrying a **deferred IPA claim**. The guest then verifies that proof, which
  needs one sumcheck, one KZG opening, no Grumpkin arithmetic, and a hash both zkVMs have a
  precompile for.
- **Expected cost** (an estimate from the Chonk report's per-operation costs, not measured): 1–2 M
  ZisK steps per proof, plus one pairing check shared by a batch (1.4 M).

This plan is the feasibility prototype: prove such a proof with bb, verify it natively and in both
guests, and measure. Changing the real tx base circuits (dropping their AVM proof verification and
tree insertions) comes later and is out of scope.

## 2. Scope

In scope:

1. bb can prove and verify UltraHonk with a Keccak transcript and a deferred IPA claim.
2. Test vectors: such proofs of a circuit that verifies a real Chonk proof.
3. A verifier for them in `avm-simulator-rs`, running natively and in the ZisK and SP1 guests.
4. Measurements: ZisK steps, SP1 cycles, where they go, and what bb's side costs.

Out of scope (do not start without asking):

- Checking or accumulating the IPA claims. The verifier returns each proof's claim and passes its
  IPA proof through unread, as the Chonk verifier does with the TripleIPA claim.
- Changes to the real protocol circuits in `noir-projects/fnd/noir-protocol-circuits`, their VKs,
  or anything in `labs/`.
- The VK tree membership check, and binding the verified public inputs to the guest's tx logic.
- zkVM proving. Execution only (steps and cycles), as for Chonk, until the user asks.
- CI.

## 3. What was checked (2026-11-19, `HEAD` = `28247b9fd6`, branch `fc/avm-sim-rs`)

### 3.1 The proofs the rollup uses today

- The tx base, tx merge, block and checkpoint circuits are proven with
  `bb prove --scheme ultra_honk --ipa_accumulation`
  (`noir-projects/fnd/rollup_honk_circuits.json`,
  `noir-projects/fnd/noir-protocol-circuits/bootstrap.sh:142`).
- In bb that is `UltraFlavor` (non-ZK, Poseidon2 transcript, proof padded to 25 rounds) with
  `RollupIO` (`barretenberg/cpp/src/barretenberg/bbapi/bbapi_shared.hpp:261`).
- `RollupIO` puts 14 fields at the end of the circuit's public inputs: 8 for the pairing points and
  6 for the IPA claim (`special_public_inputs/special_public_inputs.hpp:102`,
  `honk/types/public_inputs_type.hpp:72`). The proof is the honk proof followed by a 64-field IPA
  proof (`ultra_honk/ultra_prover.cpp:40`, `ultra_honk/ultra_verifier.cpp:56`).
- The claim exists because verifying a Chonk proof in-circuit includes an ECCVM verification whose
  final IPA opening is deferred.

### 3.2 The Keccak flavor

- `UltraKeccakFlavor` exists (`flavor/ultra_keccak_flavor.hpp`): `UltraFlavor` with `U256Codec`, a
  Keccak transcript and `USE_PADDING = false`. The root rollup is proven with it for L1
  (`--oracle_hash keccak`). There is no SHA-256 flavor, and none is needed.
- **Keccak together with IPA deferral is not available.** Three places stop it:
  - `validate_rollup_settings` (`bbapi/bbapi_shared.hpp:230`) throws unless the hash is Poseidon2;
  - `dispatch_by_settings` (same file, line 261) always picks `UltraFlavor` when
    `ipa_accumulation` is set;
  - `UltraVerifier_<UltraKeccakFlavor, RollupIO>` is not instantiated
    (`ultra_honk/ultra_verifier.cpp:280`).
- The prover side looks independent of the hash: `UltraProver_<UltraKeccakFlavor>` is instantiated
  and appends the IPA proof whenever the prover instance has one. Not built or run.
- The circuit does not change: the base circuit verifies the Chonk proof the same way, and only the
  outer transcript differs. The VK's commitments are the same, its hash and encoding are not, so
  the Keccak proofs have their own VK files.

### 3.3 References for the verifier

- **The Solidity verifier is this flavor**: `barretenberg/sol/src/honk/BaseHonkVerifier.sol` (488
  lines), `Transcript.sol` (311), `Relations.sol` (766), `CommitmentScheme.sol`. It is the non-ZK
  Keccak UltraHonk verifier with plain pairing-point public inputs. Ours differs in two ways: 6
  more public-input fields (the IPA claim) and 64 more proof fields (the IPA proof).
- **bb's native verifier**: `ultra_honk/ultra_verifier.cpp` (`verify_proof`, line 205: split the
  proof, reduce to a pairing check, rebuild the IO from the public inputs, aggregate the public
  inputs' pairing points with the proof's own, pairing check, then the IPA check we leave out).
- **bb-ref** (https://github.com/charlielye/bb-ref, Rust, byte-exact against bb) covers UltraHonk;
  whether it has the Keccak flavor is not checked. If you need it, clone it into your scratchpad
  and build with `cargo +1.91.1-x86_64-unknown-linux-gnu build --release --bin bb-ref` (the default
  Rust 1.89 fails). Its author agreed to the code being copied.
- **Ultra's shape**: 28 precomputed, 8 witness and 5 shifted entities
  (`flavor/generated/ultra_flavor_generated.hpp:95`), 8 evaluations per sumcheck round, a final
  MSM of 36 + log_n + 2 terms (`flavor/ultra_flavor.hpp:95`). Ultra's relations are believed to be
  MegaZK's without the op-queue and databus ones; confirm against `Relations.sol`.
- **Not confirmed, check first**: how `U256Codec` encodes a commitment (believed two 32-byte
  coordinates) and how the transcript splits a hash into challenges. Read
  `ecc/fields/field_conversion.hpp`, `transcript/transcript.hpp` and `Transcript.sol`.

### 3.4 What exists in `avm-simulator-rs`

- `crates/avm-sim-chonk` (6.3k lines, `no_std` + `alloc`): the Chonk verifier. Reusable for this
  work: `field.rs` and `group.rs` (traits, pairing points, `aggregate_multiple`,
  `KzgPairingCheck`), `sumcheck.rs`, `relations.rs` (MegaZK's), `pcs.rs` (Shplemini and KZG, with
  the ZK parts), `codec.rs`, `batch.rs`, `host.rs` (the arkworks pairing), `stats.rs`. Its
  transcript is Poseidon2 with bb's field codec.
- `crates/avm-sim-crypto`: `Fr`, `Fq`, G1 on the zkVMs' curve precompiles, the MSM (`msm.rs`),
  inverses as checked advice (`advice.rs`), SHA-256 on the precompiles. **Keccak-f is software**
  (`keccak.rs:39`, used by the AVM's opcode).
- Keccak precompiles exist in both zkVMs and are not bound yet: ZisK
  `ziskos::syscalls::syscall_keccak_f` (`ziskos-1.4.0-alpha/src/syscalls/keccakf.rs`), SP1
  `sp1_lib::syscall_keccak_permute(state: *mut [u64; 25])`.
- Guest programs: `zisk/program/src/bin/chonk.rs`, `sp1/program/src/bin/chonk.rs`. Scripts:
  `scripts/zisk.sh {build,execute,profile} --program chonk --chonk <dir>... [--repeat n]` and
  `scripts/sp1.sh execute --program chonk --chonk <dir>...`; see `zisk/README.md`.
- Chonk test vectors: `testdata/chonk/<flow>/{proof,vk}`, one private-only flow (2,503 fields:
  1,282 kernel public inputs, then 1,221 proof fields) and one public flow (4,006: 2,785 + 1,221).
  `scripts/gen_chonk_vectors.sh` regenerates all 11 flows. The VK is 119 fields.
- Built on this host: `barretenberg/cpp/build/bin/bb` and `bb-avm` (2026-11-17, AVM on in the cmake
  cache), `noir/noir-repo/target/release/nargo`.

## 4. Decisions

| Decision | Choice | Reason |
| --- | --- | --- |
| Transcript hash | Keccak, with the existing `UltraKeccakFlavor` | It exists, bb and Solidity already agree on it, and both zkVMs have a Keccak-f precompile. |
| Zero knowledge of the outer proof | None (as the rollup's proofs today) | The base proof is made by the rollup prover, not the user. |
| Circuit to prove | Two small wrapper circuits of our own that verify a real pinned Chonk proof and expose the kernel's output (section 5.2) | The real tx base fixtures hold fake Chonk proofs (they are generated with `FAKE_PROOFS=1`), the real public base needs an AVM proof, and the mock base circuits are driven from a test in `labs/` that also proves an AVM proof. The wrappers need only `nargo` and `bb`, and give real public-input counts. |
| bb interface | The `bb` CLI with `--oracle_hash keccak --ipa_accumulation` | No bb.js or TypeScript change is needed for a prototype. |
| Where the verifier lives | A new crate `crates/avm-sim-honk` that depends on `avm-sim-chonk` for the shared parts | The Chonk verifier's behaviour and step counts must not change. Make shared items `pub` or generic over the transcript where that is a small change; copying a small file is acceptable in a prototype. |
| Keccak in the guest (user) | `avm-sim-crypto`'s `keccakf1600` moves to the zkVMs' Keccak-f precompiles, for the new transcript and for the AVM's `KeccakF1600` opcode alike | One Keccak-f in the guest. The AVM guest's step counts change for transactions that use the opcode; its results must not. |
| IPA (user) | Ignored for now: return the claim, pass the IPA proof through, and plan nothing further for it | Out of scope until the user says otherwise. |
| Measurement | Execution only | As for Chonk. |

## 5. Milestones

### Milestone 1: bb proves Keccak UltraHonk with a deferred IPA claim

1. In `bbapi/bbapi_shared.hpp`, let `ipa_accumulation` with `oracle_hash_type == "keccak"` dispatch
   to `<UltraKeccakFlavor, RollupIO>`, and relax `validate_rollup_settings` accordingly. Poseidon2
   stays the default and its path must not change.
2. Instantiate `UltraVerifier_<UltraKeccakFlavor, RollupIO>` in `ultra_honk/ultra_verifier.cpp`, and
   whatever else the compiler asks for.
3. Build only what is needed: `cd barretenberg/cpp && cmake --build build --target bb`. Do not use
   the release preset. Follow `barretenberg/cpp/CLAUDE.md` (logging, asserts, clang-format).
4. This is additive, so no existing VK should move. If `barretenberg/cpp/scripts/chonk_inputs.sh
   check` or a VK test says otherwise, stop and report; never update VKs.

**Done when** `bb write_vk`, `bb prove` and `bb verify`, each with
`--scheme ultra_honk --oracle_hash keccak --ipa_accumulation`, round-trip on a wrapper circuit of
milestone 2, and the Poseidon2 rollup path still verifies a proof of the same circuit.

If this turns out to need more than a dispatch branch and instantiations (for example the IPA
claim's public-input encoding assumes the Poseidon2 codec), stop and report what is in the way
before redesigning.

### Milestone 2: test vectors

1. **Two wrapper circuits**, in a small Noir workspace under `avm-simulator-rs/noir/` (new), one per
   kernel kind, depending on the protocol `types` crate by path for the constants:

   ```noir
   fn main(
       vk: [Field; CHONK_VK_LENGTH_IN_FIELDS],
       proof: [Field; CHONK_PROOF_LENGTH],
       public_inputs: pub [Field; N], // 1,282 private-only, 2,785 public
       key_hash: pub Field,
   ) {
       std::verify_proof_with_type(vk, proof, public_inputs, key_hash, PROOF_TYPE_CHONK);
   }
   ```

   `ChonkProofData::verify` in
   `noir-projects/fnd/mock-protocol-circuits/crates/mock-types/src/lib.nr:175` is the model. Use the
   repository's `nargo` (`noir/noir-repo/target/release/nargo`), never a global one.
2. **Inputs** from the committed Chonk vectors: `public_inputs` is the first N fields of the
   `proof` file, `proof` the remaining 1,221, `vk` the 119 fields of the `vk` file, `key_hash` the
   VK hash that `avm-sim chonk verify` prints. A small CLI command or script writes the
   `Prover.toml`.
3. `nargo execute` does not check the Chonk proof; a bad one shows up when bb proves.
4. **`scripts/gen_honk_vectors.sh`**: compile, execute, `bb write_vk`, `bb prove`, `bb verify`, for
   both circuits, writing `<dir>/<name>/{proof,public_inputs,vk}`. Run bb under
   `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`.
5. Record for each circuit: gate count and log_n (`bb gates`), proving time and peak memory. These
   are the numbers behind "the base proofs are fast and parallel".
6. Commit both vectors under `testdata/honk/` if they are small (expected: a proof of about 12 KB,
   public inputs of 41 and 89 KB).

**Done when** bb accepts both proofs and the vectors are committed with a note of the bb commit
they came from.

Fallback if the wrappers do not work: the mock base circuit
(`mock-rollup-tx-base-private`, proven in
`labs/yarn-project/ivc-integration/src/rollup_ivc_integration.test.ts` through `proveRollupHonk`).
Dump its bytecode and witness to files and prove them with the CLI. `labs/` is a patched submodule;
do not commit there.

### Milestone 3: the native verifier

1. **Primitives** in `avm-sim-crypto`, in two commits:
   - `keccakf1600` uses the zkVM precompile in the guests and stays software on the host (bind
     `syscall_keccak_f` in `zisk.rs` and `syscall_keccak_permute` in `sp1.rs`, as the existing
     syscalls are bound). The AVM's `KeccakF1600` opcode calls this function, so it moves too:
     the existing guest tests and the corpus must give the same results, and the AVM's step
     counts for transactions that use the opcode are expected to drop. Note the before and after
     in the report from the numbers on hand; this needs no extra guest build beyond milestone 4's.
   - Keccak-256 over a byte string on top of it, tested against known digests.
2. **`crates/avm-sim-honk`**, `no_std` + `alloc`:
   - the Keccak transcript and `U256Codec` decoding, following `transcript.hpp` and
     `Transcript.sol`;
   - the VK (`UltraKeccakFlavor::VerificationKey`) and its hash;
   - Ultra's Oink, entity layout and relations;
   - the non-ZK, unpadded sumcheck and Shplemini (log_n rounds from the VK, no Libra, no masking);
   - `RollupIO`: the pairing points and the IPA claim from the last 14 public inputs; aggregate the
     public inputs' pairing points with the proof's, as `verify_proof` does;
   - `reduce` (everything but the pairing) and `verify_batch` (one pairing check for a batch), with
     the same shape as the Chonk crate's.
3. **What it returns**: the VK hash, the circuit's public inputs, the pairing points, the IPA claim
   (6 fields) and the 64 IPA proof fields untouched.
4. **Agreement with bb**: both vectors accepted. When a challenge disagrees, compare with bb by
   adding temporary prints to a scratch build of bb's transcript, or with bb-ref if it has this
   flavor; do not commit the prints. A `trace` feature like the Chonk crate's is the place for ours.
5. **Rejection**, kept small (the user's instruction for these prototypes): natively, a flipped
   scalar, a changed public input, a negated commitment and the other circuit's VK are rejected. No
   tamper tooling, no bb runs on the variants.
6. `avm-sim honk verify <dir>` in the CLI, printing the verdict, the VK hash, the claim and the
   operation counts (Keccak-f permutations, G1 additions and doublings, MSM terms, inversions,
   pairing checks) under a `stats` feature.

**Done when** `cargo test` passes with both vectors, `cargo fmt` and clippy are clean for the
workspace, and the Chonk tests and the corpus parity tests give the same results as before.

### Milestone 4: in the guests

1. A `honk` binary in `zisk/program` and `sp1/program`, modelled on `chonk.rs`: read the number of
   proofs, then each VK, public inputs and proof; verify the batch; commit a SHA-256 digest of each
   proof's VK hash and IPA claim, compared by the host tools with a native run's.
2. `--program honk --honk <dir>... [--repeat n]` in `zisk.sh` and `sp1.sh`.
3. Plan the builds: each guest build takes 3–4 minutes, so aim for one per zkVM for the first
   numbers and one after tuning.
4. Measure (ZisK with `--no-dma`):
   - steps and cycles for each vector alone and in batches of 4 and 16;
   - `zisk.sh profile` for one of each kind;
   - the precompile calls by kind from ziskemu's statistics.
5. Tune only what the profile shows. Likely candidates: the G1 MSM (about 60 full-size scalars),
   decoding the public inputs, and the batch aggregation's own hashing (the Chonk crate's
   `aggregate_multiple` uses Poseidon2; Keccak would be cheaper here).

**Done when** both guests give the native verdicts and digests on both vectors, and the numbers are
in the report.

### Milestone 5: the report

`HONK_VERIFIER_REPORT.md` at the repository root, untracked, with the conclusion first:

- steps and cycles per proof, alone and batched, next to the Chonk verifier's (20.6 M and 26.5 M
  ZisK steps, 18.3 M batched; 41.0 M and 57.6 M SP1 cycles, 38.7 M batched) and next to a simulated
  transfer (0.31 M steps);
- where the steps go, and the operation counts;
- bb's side: gate count, proving time and memory of the wrapper circuits;
- the AVM guest's step counts before and after its `KeccakF1600` opcode moved to the precompile;
- what is left: the changes the real tx base circuits need. The IPA claims are returned and not
  checked; say so in one line and do not estimate or design their handling.

## 6. Order of commits

One change per commit, conventional commits, local only:

1. `feat(bb): prove UltraHonk with a Keccak transcript and a deferred IPA claim`
2. `feat(avm-sim-rs): ...` the wrapper circuits and `gen_honk_vectors.sh`
3. `test(avm-sim-rs): ...` the two vectors
4. `perf(avm-sim-rs): ...` Keccak-f on the zkVMs' precompiles; then `feat(avm-sim-rs): ...`
   Keccak-256
5. `feat(avm-sim-rs): ...` the `avm-sim-honk` crate with its tests
6. `feat(avm-sim-rs): ...` `honk verify` in the CLI
7. `feat(avm-sim-rs): ...` the ZisK program and script options; then the same for SP1
8. `perf(avm-sim-rs): ...` each tuning step

## 7. Risks

- **Milestone 1 may be larger than it looks.** Nothing was built. The likely trouble is in code
  that assumes `RollupIO` comes with the Poseidon2 codec (the IPA claim's encoding in the public
  inputs, proof-length formulas, the IPA proof's fields in a `U256Codec` proof).
- **The wrapper may not be accepted as a rollup circuit.** bb asserts that a circuit proven with
  `RollupIO` produced an IPA proof (`bbapi/bbapi_ultra_honk.cpp:48`); a circuit with one
  `PROOF_TYPE_CHONK` verification should, as the mock base circuit does.
- **The estimate may be off.** It assumes Keccak-f on a precompile is close to free in steps and
  that the field work is about a third of Chonk's. Precompile calls still cost proving time that
  the step count does not show; report the call counts.
- **Reused code is written for MegaZK.** The entity layout, the relation set and the ZK branches of
  sumcheck and Shplemini differ; a wrong index gives a rejection with no hint, so compare challenges
  and intermediate values early.
- **The pairing points in the public inputs must be checked.** They carry the in-circuit Chonk
  verification's KZG checks; dropping them would accept a proof of a false statement.

## 8. How to work in this repository

The user's standing rules for this work:

- Heavy runs use at most 32 CPUs and an enforced 50 GB memory limit:
  `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G ...`, or `zisk.sh`'s
  `--cpu-quota 32 --max-memory-gb 50`. Builds may run alongside. Do not look into what else runs on
  the host.
- Rebuild a zkVM guest only when the result is worth it. Do not rebuild ZisK itself, and do not run
  ZisK's aggregation mode or any proving unless asked.
- This is a prototype: working code and step counts come before hardening. Compare against the
  latest numbers on hand at `HEAD`; do not rebuild old commits for baselines.
- Third-party code (bb-ref) is cloned and built in the session's scratchpad, not in the repository.
- Commit locally, one change per commit; never push, never amend, never `git add labs`, no
  Co-Authored-By trailer. Stage files by name. Plan and report documents stay untracked.
- Follow the root `CLAUDE.md` (comments, wording) and `barretenberg/CLAUDE.md` and
  `barretenberg/cpp/CLAUDE.md` when touching bb. No subagents or workflows unless the user asks.
- Never run `chonk_inputs.sh update` or regenerate protocol VKs or genesis constants.

## 9. Answered by the user (2026-11-19)

1. The AVM's `KeccakF1600` opcode moves to the zkVMs' Keccak-f precompiles too (section 4,
   milestone 3).
2. The IPA claims are ignored for now: no accumulation, no final check, no design work.

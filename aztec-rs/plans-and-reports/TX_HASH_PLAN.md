# The tx hash as SHA-256: plan

Prototype. Results go to `TX_HASH_REPORT.md`.

**Status (2026-11-22):** M1–M5 done. M2 and the Rust groundwork are committed (`28526a8307`,
`3d925a0d73`), and so is M1 (`d4cfc374e1`). Since the epoch programs split (`b50488a6b2`), "the epoch
program" below means `chonk-epoch` (`avm-sim-epoch-chonk`), and fixtures are directories, not
`.bin` files (`--program chonk-epoch --chonk-epoch corpus/epoch-32s`).

## Context

The epoch program in the working tree verifies each transaction's Chonk proof in the guest (the
direct route of `CHONK_KECCAK_PLAN.md`). With the tx base circuit gone, the guest computes what
that circuit used to output: the tx hash and the anchor block header's hash
(`avm_sim_epoch::tx_base_output`, `crates/avm-sim-epoch/src/lib.rs`).

The tx hash is a Poseidon2 hash over **all** the kernel's public inputs: 1,282 fields for a
private-only tx, 2,785 for a public one. In the guest that is 4.5 M and 9.8 M ZisK steps per tx.
On `corpus/epoch-32k` (39 txs: 19 private-only, 20 public; `CHONK_KECCAK_REPORT.md`):

| ZisK steps (thin LTO) | epoch-32k |
|---|---|
| Total | 415.4 M |
| Tx hash and anchor hash (`tx_base_output`) | 287.6 M, 69.2% |
| Chonk verification | 88.3 M, 21.3% |
| Everything else | ≈ 40 M |

The same primitives are already measured in this guest: Poseidon2 costs about 3,500 steps per
field hashed, SHA-256 about 42 (`CLASS_LOGS_REPORT.md`, the `SHA256F` precompile, conversion
included).

**Why the hash can change.** Nothing proves the tx hash client-side, and every consumer other
than the one that computes it treats it as an opaque field:

| Place | What it does with the tx hash |
|---|---|
| Client circuits (private kernels, hiding kernel, apps) | Nothing. The Chonk proof carries the kernel's public inputs in the clear. |
| PXE, wallet, aztec.js | Compute it in TypeScript after proving (`Tx.computeTxHash`, `stdlib/src/tx/tx.ts`). An id for receipts and effects. |
| aztec-nr | Unconstrained message discovery only: a `Field` handed over by the PXE. |
| Old tx base circuits | The only circuits that compute it: `private_to_rollup.hash()` / `private_to_public.hash()`, into `TxEffect.tx_hash`. |
| Rest of the rollup, and the epoch program after `tx_base_output` | Opaque field: blob field 1 of each tx, and one input of the tx effects tree leaf, `Poseidon2(tx_hash, categories_hash)`. |
| AVM | Informational (`tx.hash`, a string in the hints, used in log lines). `tie.rs` compares it with the kernel's. |
| L1 | Not used. It only sits in blob data. |
| Node | Recomputes it for every received tx (`p2p/.../data_validator.ts`, the proposal validator). The gossip message id, the mempool key, the `txHashes` a block proposal signs, the archiver's index. |

So a change of hash touches two TypeScript methods and one guest function. No client circuit, no
Chonk VK and no proof changes, and client proving time is unaffected.

## Decisions (user, 2026-11-22)

- **SHA-256**, not Keccak: it is the cheaper of the two in ZisK and SP1.
- **The old tx base circuits will go away.** Their cost under the new hash does not matter.
  - My reading of this, not the user's words: Noir is **not** changed. The two `hash()` in
    `noir-projects/fnd/noir-protocol-circuits/crates/types/src/abis/kernel_circuit_public_inputs/`
    stay Poseidon2, so the old rollup circuits disagree with the node on every tx hash. Whatever
    runs them breaks and is left broken (see M5). No fnd rebuild, no VK change.
- The tx hash **stays a field**, so the blob layout, the tx effects tree leaf, `TxHash`, p2p,
  the archiver and aztec-nr do not change.
- The anchor block header's hash **stays Poseidon2**: it is the archive tree's leaf.
- The guest change is destructive. Earlier fixtures (`corpus/epoch-32*`, `corpus/epoch-72*`,
  `testdata/epoch`) stop running on the new guest. The "before" numbers are
  `CHONK_KECCAK_REPORT.md`'s, on `corpus/epoch-32k`.

## The definition

```
tx_hash = sha256_to_field( be4(separator) ‖ be32(f_0) ‖ … ‖ be32(f_{n-1}) )
```

- `f` is the kernel's public inputs, serialised as today (`toFields()` in TypeScript; the fields
  the Chonk proof carries, in the guest).
- `separator` is `DOM_SEP__PRIVATE_TX_HASH` or `DOM_SEP__PUBLIC_TX_HASH`, unchanged, as 4
  big-endian bytes. Each field is 32 big-endian bytes.
- `sha256_to_field` is the digest's first 31 bytes as a big-endian integer.

This is the form the tx effect category hash already has in all three languages. Follow it:
- Rust: `tx_effects::category_hash` (`crates/avm-sim-epoch/src/tx_effects.rs`), with
  `avm_sim_core::hashing::sha256_to_field`;
- TypeScript: `sha256ToField([numToUInt32BE(DomainSeparator.TX_EFFECT_CATEGORY_HASH), ...fields])`
  (`labs/yarn-project/stdlib/src/tx/tx_effect.ts`).

Unlike a category, the tx hash has no empty case.

## M1: the guest

1. In `crates/avm-sim-epoch`, make `tx_base_output` compute the tx hash by the definition above.
   - Share the byte-building with `category_hash` (one helper taking the separator and the
     fields). Don't write a second copy.
   - The anchor hash keeps `hash_with_separator` (Poseidon2).
   - Update the doc comments that say how the tx hash is computed (`tx_base_output`,
     `verify_chonk_proofs`, `Kernel::tx_hash`).
2. `avm-sim epoch tx-base-output` (the CLI) picks the change up through `tx_base_output`.
3. **Check, native, before M2:** for one private-only and one public tx of
   `corpus/epoch-32k-raw/txs/<hash>/kernel_public_inputs`, compare the tx hash that
   `avm-sim epoch tx-base-output` writes (the field after the kernel's) with Python's:
   `hashlib.sha256(separator.to_bytes(4, "big") + file_bytes).digest()[:31]`. This is independent
   of both implementations, and it costs seconds.
4. `cargo test --release -p avm-sim-epoch` for the crate's unit tests. A test that fails only
   because it runs an earlier fixture is reported, not repaired.

## M2: the node and the client (TypeScript, in `labs/`)

1. Change the two methods to the definition above:
   - `labs/yarn-project/stdlib/src/kernel/private_to_rollup_kernel_circuit_public_inputs.ts`
     (`hash()`, `DomainSeparator.PRIVATE_TX_HASH`);
   - `labs/yarn-project/stdlib/src/kernel/private_to_public_kernel_circuit_public_inputs.ts`
     (`hash()`, `DomainSeparator.PUBLIC_TX_HASH`).
   - Keep what they return to callers (a promise of an `Fr`), so that `Tx.computeTxHash` and its
     callers are untouched. Every other use of the tx hash goes through `Tx.computeTxHash`.
   - Fix the doc comment in `stdlib/src/tx/tx_hash.ts` that says the hash is Poseidon's output.
2. The edits stay **uncommitted in `labs/`'s working tree**. Do not run `labs-patches/bootstrap.sh`
   commands or make targets that apply the patch series while they are there (`apply` stashes
   uncommitted edits; if they vanish, look in `git -C labs stash list`).
3. Compile only what is needed: `scripts/labs_env.sh bash -c 'cd yarn-project && ./bootstrap.sh
   compile_all'`, as `CLASS_LOGS_REPORT.md` did. No `make labs-yarn-project`, no wasm build.
4. Run the stdlib tests of the two kernel files and of `tx/tx.ts`. Update a snapshot only if it
   pins a tx hash.

## M3: the fixture

The earlier raw fixtures cannot be reused: the node's blob fields, the AVM dumps' names and the
tx directories all carry the old hashes. Make a new epoch of the same shape as `epoch-32k`:

1. `BB_CHONK_TRANSCRIPT=keccak scripts/gen_epoch_fixture.sh -x -R corpus/epoch-32s-raw -s 16,15,0,1`
   (the e2e test, about 8 minutes).
2. `scripts/gen_epoch_fixture.sh -c -r corpus/epoch-32s-raw -o corpus/epoch-32s`, which writes
   `corpus/epoch-32s-chonk.bin`.
3. **Checks:**
   - every tx directory's name in `corpus/epoch-32s-raw/txs/` (the node's tx hash) equals the tx
     hash `avm-sim epoch tx-base-output` computes from its `kernel_public_inputs`;
   - the epoch program runs natively on `corpus/epoch-32s-chonk.bin` to a digest, as
     `CHONK_KECCAK_REPORT.md`'s M3 ran it. It can only pass if the guest's tx hashes are the
     node's: the blob commitments come from the node's blob fields, and `tie.rs` compares each
     public tx's hash with its AVM input's.
   - one rejection, native: a public tx's AVM input with another tx hash is rejected (the
     existing `tie.rs` case, on the new fixture, if a test for it runs there; otherwise by hand).

The txs differ from `epoch-32k`'s, as they did between `epoch-32` and `epoch-32k`. Say so in the
report.

## M4: measurements

Same commands as `CHONK_KECCAK_REPORT.md`'s M3, on `corpus/epoch-32s-chonk.bin`:

1. `zisk.sh execute --steps-only --program epoch --thin-lto --epoch <file>`: total steps. The
   public output must equal the native digest.
2. `ziskemu -X -S` on the plain thin-LTO ELF:
   - `tx_base_output`'s steps, split into the tx hash and the anchor hash;
   - the tx hash's steps per private-only and per public tx, and per field;
   - the counts of Poseidon2 permutations, Keccak-f and SHA-256 compressions, against
     `CHONK_KECCAK_REPORT.md`'s table (73,400 → 29,265 Poseidon2, 31,899 Keccak-f).
3. If the statistics run prints a cost per precompile, report the cost of the added SHA-256
   compressions next to what the same bytes would cost in Keccak-f (about 18.8 k calls, at the
   cost of the epoch's existing Keccak-f calls). Steps do not show a precompile's proving cost;
   this is the only view of it short of proving. No proving runs.
4. The epoch ELF's size, against 1,912,472 bytes.

## M5: the report (`TX_HASH_REPORT.md`)

- What changed, by file.
- The table of M4 next to `CHONK_KECCAK_REPORT.md`'s `epoch-32k` column, with what differs between
  the two runs (the txs; anything else in the working tree since).
- Whether each number includes the TripleIPA check (`CHONK_KECCAK_PLAN.md` M4), and the Grumpkin
  MSMs' deferral (M5), depending on what the working tree has when you measure.
- **What this leaves broken**, found by reading, not by running:
  - the old rollup circuits against the node: tx base, and everything proven above it (their tx
    hashes are Poseidon2);
  - the flows that run them: a prover node with real or simulated circuits, the e2e prover
    tests, `regenerate_rollup_sample_inputs` and the `Prover.toml` samples;
  - tests and fixtures that pin a tx hash, and the earlier epoch fixtures on the new guest.
- Anything in the tree you found that computes the tx hash and this plan did not name.

## Later

- Noir: delete the two `hash()` with the tx base circuits, or define them as SHA-256 if a circuit
  must keep computing the tx hash (641 compressions for a private-only tx, 1,393 for a public
  one, in-circuit).
- Hash the anchor block header once per distinct header, not once per tx (about 84 k steps each
  time now).
- A tx hash over only the non-empty items: 1,088 of a private-only kernel's 1,282 fields are its
  64 private log slots. With SHA-256 the saving is small in steps; it would matter for the
  number of compressions proven.
- SP1 numbers.
- The network side: every tx hash changes, so this lands at a protocol version boundary.

## Expected (estimates, unmeasured)

| | Now (Poseidon2) | SHA-256 |
|---|---|---|
| Private-only tx (1,282 fields, 41 KB) | 4.5 M steps | ≈ 0.05 M, 642 compressions |
| Public tx (2,785 fields, 89 KB) | 9.8 M steps | ≈ 0.12 M, 1,393 compressions |
| Epoch-32k shape: tx hashes | ≈ 281 M | ≈ 3.4 M, ≈ 40 k compressions |
| Epoch-32k shape: anchor hashes | ≈ 3.3 M (8 permutations per tx) | unchanged |
| Epoch-32k shape: total | 415.4 M | ≈ 135 M |

With `CHONK_KECCAK_PLAN.md`'s M4 (≈ +47 M) the total would be ≈ 182 M, and ≈ 142 M with its M5.

## Notes

- This plan and `CHONK_KECCAK_PLAN.md`'s M4/M5 both edit `crates/avm-sim-epoch/src/lib.rs` and
  both need a regenerated input. They are independent: do them one after the other, in either
  order, never at once. Whichever runs second makes its input with the other's changes in.
- ZisK builds always use `--thin-lto`.
- Builds and heavy runs stay within 32 CPUs (`gen_epoch_fixture.sh` already caps its runs).
- Don't touch `EMBEDDED_VKS` or the other uncommitted changes in the working tree. A file with
  changes you did not make is someone else's.
- Don't edit `crates/` while a guest build runs.
- Run only the checks this plan names. No subagents or workflows.
- Never without the user's permission: updating VKs (`chonk_inputs.sh update`), regenerating
  genesis constants, `pin-standard-build`. This plan needs none of them.

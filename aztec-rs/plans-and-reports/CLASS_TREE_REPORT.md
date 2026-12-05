# Validated-class tree in Turbo (PLAN R4): report

5 Dec 2026, branch `zkvm/turbo-class-tree` (from `zkvm/hash-pq1fr-rs` 92fcd83). VM rev 4's CLASS
table proves that each called class id is a leaf of a depth-20 validated-class tree under anchor
header field 23 (leanVM-bake `wip/vm-proto-1204` `crates/verifier/src/proto.rs` ~811, `HF_VC = 23`),
and its AIR assumes the registration rules R1-R9 without checking them. This branch gives Turbo the
tree, the 25-field header and the validator.

Everything is behind a new `aztec-epoch` feature, **`validated-class`** (implies `pq1fr`). Without
it nothing changes: the default build reproduces epoch-72's digest
`ee5ad00b...33d7ab` (`chonk-epoch-input-builder` on `testdata/epoch-72`, measured here), and every
existing test passes. The Chonk route needs the 23-field Aztec header (Chonk proofs anchor to it),
so the 25-field header is for the leanVM route only.

## What is built

| Piece | Where |
|---|---|
| R1-R9 validator, no_std, no hashing; strict decode and re-encode (`encode_instr`), `opset_bytes`, GF(2^64) discrete log below 2^16 (baby-step giant-step) | `aztec-core/src/class_validator.rs` |
| With `pq1fr`: `code_digest` (keyed BLAKE3 under `CODE_KEY`), `abiv` v2, `VALFN`, `program_id`, `functions_root`, `validate_functions` | same file, `bind` |
| Tree: `MerkleTreeId::ValidatedClass`, `VALIDATED_CLASS` flavour (pq1-fr `VALIDATED_CLASS_NODE`, 21 empty-subtree constants), `VALIDATED_CLASS_TREE_HEIGHT = 20` | `aztec-core/src/trees/zero_pq1fr.rs`, `types.rs`, `constants/mod.rs` |
| 25-field header: fields 23, 24 = tree root, next index; hash still Poseidon2 + `DOM_SEP__BLOCK_HEADER_HASH` over 25 fields | `aztec-epoch/src/header.rs` |
| Kernel layout: the anchor header in `TxConstantData` is 25 fields (S1: the route emits all 25), so kernel lengths are 1284 / 2787 and the tx hash covers them | `aztec-epoch/src/kernel.rs` |
| Publication hook, genesis seeding | `aztec-epoch/src/validated_class.rs`, `state.rs` |
| Block frame carries `class_preimages`; input `FORMAT_VERSION` 14 | `aztec-epoch/src/input.rs` |

**Hook semantics.** A class is published by a ContractClassRegistry (address 1) contract class log
that the tx's effects hold (private-only: the log; public: non-revertible, or revertible if not
reverted). Header `[magic, class_id, version, artifact_hash, private_functions_root]`, payload digest
= bytecode commitment; the class id must derive (`Mismatch` otherwise). Then, with the block
frame's preimage (selector + unit code bytes per function):
1. the preimage's root (pq1-fr `H_PRIVATE_FUNCTION_LEAF(selector, program_id)`, sorted) must equal
   the header's root, else the input is malformed. This is checked before validity so a prover
   cannot get a valid class refused by hinting other code;
2. no duplicate selector, every unit passes R1-R9 → append class id; otherwise `Refused`, not
   appended, tx stays valid;
3. no preimage → `NoPreimage`, not appended. A preimage for a class the block does not publish, or
   used twice, is a malformed input.
`Transition::classes` lists every publication and its outcome. Genesis: `validated_class::genesis`
/ `genesis_tree` from a list of class ids.

## Tests

- `aztec-core` (`class_validator/tests.rs`): all 54 byte-level `cv4_tamper.py` negatives and all 33
  `validate_ref.selfcheck` refusals, each refused at the reference's rule; the 4 claim-only tamper
  cases are accepted (correct natively, no claims); a differential over 11,295 single-byte and
  K-word mutations of UNIT_A against `validate_ref` (generated, `mutations.txt`); UNIT_A encodes
  byte for byte; UNIT_B and the conditional-JUMP tail pass; opset bytes, `abiv`
  (`35823278...1927`), code digests, VALFN and program ids match `encode_ref.py`/`fn_tree.py`.
- `pq1fr_vectors.rs`: `trees.VALIDATED_CLASS` (Z1, Z2, empty root, root of leaves 1,2,3) through the
  real flavour.
- `aztec-epoch --features validated-class` (60 lib + 3 genesis): header fields 23/24 and hash; a
  valid class appended and both blocks' headers / archive leaves hold it; recorded witness replays to
  the same transition; a class breaking each of R1-R9 refused at publication; duplicate selector;
  no preimage; foreign preimage; unpublished-class preimage; non-registry log; class id not
  deriving; previous header with another snapshot rejected; genesis seeding; frame round trip;
  25-field genesis header hash and archive root pinned (empty seed: `0x2331...c94f` /
  `0x2a89...3306`; seeded with the 3 protocol class ids: `0x0341...d107` / `0x18a1...bc53`).
- Default and `pq1fr` builds: aztec-core, aztec-epoch, avm-simulator, aztec-epoch-chonk,
  aztec-epoch-builder, aztec-tests, aztec-wire all pass; clippy clean on the touched crates.

**epoch-72 with `validated-class`.** It cannot match: `run.bin` holds the node's 23-field headers,
which no longer decode as `BlockHeader` (`chonk-epoch-input-builder --features
aztec-epoch-builder/validated-class` fails "run.bin: decoding: Invalid"); and its Chonk proofs'
anchor hashes, archive leaves and tx hashes are over 23 fields. (With `pq1fr` alone it already fails
earlier, at `seed.bin`, on the pq1-fr `PublicKeys` wire.) The consistency tests above replace it.

## Deviations from gen_cv4 / the spec

1. `program_id = T253(VALFN(abiv, code_digest))` is PROVISIONAL: no spec defines the VM program id.
   VM rev 4's FNLEAF is `H(abiv, sel, code_digest, meta_digest)` under `aztec-pq/v1/` keys; Turbo
   binds no `meta_digest`.
2. Added class-level rules: duplicate selectors refused; more than 128 functions cannot match a root.
3. gen_cv4 proves syntax only (no dataflow, NMAX 256); the port is `validate_ref`'s full R1-R9 with
   `MAX_CHUNKS` length, no NMAX.

## Open issues

1. **Hash domains disagree between the VM and Turbo.** proto.rs uses `aztec-pq/v1/` keys and 256-bit
   outputs for `VALIDATED_CLASS_NODE`, `CLASS_ID`, `FNLEAF`, `MERKLE`; Turbo uses pq1-fr (`fr1`, T253,
   `CONTRACT_CLASS_ID`, `PRIVATE_FUNCTION_LEAF`). Until one side moves, a VM membership proof will
   not open Turbo's root.
2. **Code is not published data.** Preimages are prover hints, so a sequencer can leave a valid class
   unappended (forever, since the class nullifier blocks republishing). The units must go on chain
   (class log payload or blob) for validation to be a function of public data.
3. Blobs do not carry fields 23/24; nodes syncing from L1 cannot rebuild the header yet.
4. The epoch builder has no class preimages and no validated-class witness source (aztec-wsdb has no
   such tree); it builds with the feature but cannot publish classes.
5. Genesis classes: which ids M1 seeds (gen.py corpus, protocol contracts) is still open.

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
| R1-R9 validator for encoding v2 (`VALIDATOR_VERSION` 4, `validate_ref.py` at leanVM-bake r4-merkle-t253 df5d5a506e), no_std, no hashing; strict decode and re-encode (`encode_instr`), `opset_bytes`, GF(2^64) discrete log below 2^16 (baby-step giant-step) | `aztec-core/src/class_validator.rs` |
| With `pq1fr`: the VM's function leaf (E-interface.md §3i): `code_digest` (keyed BLAKE3 under `K_CODE = BLAKE3("aztec-pq/fr1/CODE")`), `unit_span`, `fnleaf_raw`, `program_id`, `functions_root`, `class_id`; `abiv` of the v2 opset (equal to the spec's `0fe0a66c...b649`); `validate_functions` | same file, `bind` |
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
1. the class id the preimage derives (`class_validator::class_id`: E-interface.md §3i's
   `program_id_fr` per function, pq1-fr's leaves `T253(H_PRIVATE_FUNCTION_LEAF(selector,
   program_id_fr))`, sorted, and class id, with the log's artifact hash and bytecode commitment)
   must equal the id the log claims, else the input is malformed. This is checked before validity
   so a prover cannot get a valid class refused by hinting other code;
2. no duplicate selector, every unit passes R1-R9 → append class id; otherwise `Refused`, not
   appended, tx stays valid;
3. no preimage → `NoPreimage`, not appended. A preimage for a class the block does not publish, or
   used twice, is a malformed input.
`Transition::classes` lists every publication and its outcome. Genesis: `validated_class::genesis`
/ `genesis_tree` from a list of class ids.

## Tests

- `aztec-core` (`tests/class_v2_corpus.rs`, 6 tests), against `tests/data/class_v2_corpus.json`,
  which `tests/data/class_v2_corpus.py` generates (`python3 -I`, seeded) from leanVM-bake
  r4-merkle-t253 df5d5a506e `docs/vm-rev4/{validate_ref,encode_ref}.py` (sha256s in the file).
  Every unit gets `validate_ref.validate_unit`'s verdict (`ok` or the rule): its 52
  `refusal_cases()`, each at its rule (every rule but the withdrawn R7); its `cases()` (947: the 4
  accepted units, the 52 refusals, 891 single-byte changes of UNIT_A); the 58 `cv4_tamper.py` byte
  edits (encoding v1's malicious-prover generator, the only negative generator at that commit; its
  v1 pcs mapped onto the v2 UNIT_A, verdicts recomputed: 47 refused, 11 accepted); and 8,000 seeded
  random mutations (multi-byte, K words, opcode / mode / kind swaps, random v2 instructions,
  splices, lengths; 2,055 accepted, every rule but R7 hit). The opset bytes and versions match.
- `aztec-core` (`class_validator/tests.rs`): UNIT_A encodes and decodes byte for byte; UNIT_B, the
  conditional-JUMP tail, MUL's range flag, PHASE (kind 18) and ENQUEUE_PUBLIC's teardown bit pass;
  one refusal per rule (retired kinds 14/15, reserved 16/17/19, the old R7 case now R8); opset
  bytes match `encode_ref.py`; with `pq1fr`, `abiv()` equals `FNLEAF_ABIV`; `K_CODE`, `K_FNLEAF`
  derive; span examples; R1 lengths; the discrete log.
- `class_vectors.rs`: leanVM-bake r4-merkle-t253 df5d5a506e `e_vectors_v3.json` `class` (copied to
  `tests/data`): pq1-fr's contract vector (fn_root `0x088a09f9...6bae`, class_id
  `0x0d437dd9...aa5c`) and the worked class from UNIT_A / UNIT_B code bytes: code_digest, n_chunks,
  span, the 96-byte FNLEAF preimage, FNLEAF, program_id_fr, leaves, fn_root `0x067f7d1b...88c8`,
  class_id `0x0493a63d...c5e9`, every value equal; both units now pass R1-R9 and the class
  validates (`validate_functions`, `validated_functions_root`).
- `pq1fr_vectors.rs`: `trees.VALIDATED_CLASS` (Z1, Z2, empty root, root of leaves 1,2,3) through the
  real flavour.
- `aztec-epoch --features validated-class` (64 lib + 3 genesis; the hook derives the worked
  class's id from its selectors and code and the class is to be appended (`validate` gives
  `Ok(None)`), and other code, another selector or a missing function is a malformed preimage; the
  worked class's units published through the registry are appended at index 3): header fields 23/24 and hash; a
  valid class appended and both blocks' headers / archive leaves hold it; recorded witness replays to
  the same transition; a class breaking each of R1-R9 (R7 withdrawn) refused at publication; duplicate selector;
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

1. RESOLVED (5 Dec): the placeholder `T253(VALFN(abiv, code_digest))` is gone. `program_id_fr =
   T253(H_FNLEAF(abiv, (selector, span, 0, 0), code_digest))` per E-interface.md §3i (leanVM-bake
   r4-merkle-t253 df5d5a506e): 96-byte preimage `abiv || LE64(sel) || LE64(span) || 0^16 ||
   code_digest`, `K_FNLEAF = BLAKE3("aztec-pq/fr1/FNLEAF")`, `abiv` the spec's constant
   `0fe0a66c...b649`, `span = g^(32 ceil(len / 1024))`, no `meta_digest`, no `base_pc`. Selectors
   must be u32 (`ClassRefusal::SelectorRange`; no root otherwise). The vectors reproduce exactly.
2. Added class-level rules: duplicate selectors refused; more than 128 functions cannot match a root.
3. gen_cv4 proves syntax only (no dataflow, NMAX 256); the port is `validate_ref`'s full R1-R9 with
   `MAX_CHUNKS` length, no NMAX.
4. The validator follows `validate_ref.py` at df5d5a506e, the executable reference, where
   encoding.md §4's prose at the same commit is stale: R3 accepts kind 18 (PHASE, r4-pub) besides
   0..13; ENQUEUE_PUBLIC's modes are 0..7 (static, null sender, teardown), not 0..3; R7 is withdrawn
   (spec §18: EMIT_LOG has three 2-cell operands, its `I0`/`I1` nonzero is R8), so `Rule::R7` is kept
   for numbering and never returned; and R5 counts every EFF cell operand as 2 cells
   (`validate_ref`'s PLACEHOLDER(Q31)). No verdict differs from `validate_ref.py` on the corpus.
5. No v2 tamper generator exists at df5d5a506e (`aztec_rollup/cv4_tamper.py` is still encoding v1
   and drives the v1 gen_cv4 circuit); its byte edits are reused on the v2 UNIT_A with the
   reference's verdicts, not its intended rules.

## Open issues

0. RESOLVED (5 Dec): the validator is encoding v2 (`validate_ref.py` at df5d5a506e: ENC 2,
   VALIDATOR_VERSION 4, ALU 10..27 in units, CALL 28 / END 29 / EFF 30, DOT and SHA256 refused, EFF
   kinds 14/15 retired, kind 18 PHASE, the v2 MUL/JUMP/EMIT_LOG/ENQUEUE_PUBLIC layouts). Its `abiv`
   is the spec's, and the worked class's UNIT_A and UNIT_B validate and are appended. v1 is gone
   (nothing in Turbo used it); its `cases.rs` / `mutations.txt` corpora are replaced by
   `class_v2_corpus.json`.

1. **Hash domains disagree between the VM and Turbo.** proto.rs uses `aztec-pq/v1/` keys and 256-bit
   outputs for `VALIDATED_CLASS_NODE`, `CLASS_ID`, `FNLEAF`, `MERKLE`; Turbo uses pq1-fr (`fr1`, T253,
   `CONTRACT_CLASS_ID`, `PRIVATE_FUNCTION_LEAF`). Until one side moves, a VM membership proof will
   not open Turbo's root. (The function leaf, fn tree and class id now agree: E-interface.md §3i
   uses pq1-fr's keys and T253.)
2. **Code is not published data.** Preimages are prover hints, so a sequencer can leave a valid class
   unappended (forever, since the class nullifier blocks republishing). The units must go on chain
   (class log payload or blob) for validation to be a function of public data.
3. Blobs do not carry fields 23/24; nodes syncing from L1 cannot rebuild the header yet.
4. The epoch builder has no class preimages and no validated-class witness source (aztec-wsdb has no
   such tree); it builds with the feature but cannot publish classes.
5. Genesis classes: which ids M1 seeds (gen.py corpus, protocol contracts) is still open.

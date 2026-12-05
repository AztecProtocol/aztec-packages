# V1A guest: Turbo epochs over real leanVM client proofs in ZisK

Branches: aztec-packages `zkvm/turbo-v1a-guest` (off `zkvm/turbo-r3` fedb89d), leanVM-bake
`pq-turbo-v1a-guest` (off `pq-turbo-r3` 679732495). The route's leanVM-bake path dependencies
(`../../../../leanvm-bake`) resolve to the sibling checkout of this worktree; no path changed.
ZisK 1.4.0-alpha, ziskemu, on the shared 4-vCPU box.

## 1. The guest `leanvm-v1a-epoch`

`aztec-rs/zisk/program/src/bin/leanvm-v1a-epoch.rs`: `aztec_epoch::run_frames` on
`LeanVmAggEpochV1a`, the whole epoch program (trees, blobs, output) with the aggregate as the tail.

- Key compiled in from `AZTEC_LEANVM_AGG_KEY_DIR` (`key.txt` + `merge.hdr`, key v3 or v4),
  `LeanVmAggVerifier::from_parts_trusted_any`; the `BAKE_*` switches are the key's, pinned; the
  verifier has the `zisk`, `riscv-fast`, `no-env` features (`aztec-epoch-leanvm/zisk`).
- The route's `vk_tree_root` is the epoch frame's `constants.vk_tree_root`: the guest decodes the
  first frame once and hands it back to `run_frames`. The epoch program checks every kernel's
  `vk_tree_root` against the same constant and commits it, and L1 compares it with its configuration.
  (The program gets `avm-guest` as a direct dependency for the frame's codec.)

Build (cargo-zisk writes to `zisk/program/target/elf`):

```
cd aztec-rs/zisk/program
AZTEC_LEANVM_AGG_KEY_DIR=/home/user/wt/real/data/key-real4 \
AZTEC_LEANVM_BYTECODE_DIR=<aztec-epoch-leanvm/bytecode> \
  cargo-zisk build --release --bin leanvm-v1a-epoch --features agg-bc        # 2 m 33 s, ELF 3.35 MB
ziskemu -e leanvm-v1a-epoch -i <input.bin> -m -c
```

| run (key v3) | steps | committed output |
|---|---:|---|
| `real-a.input.bin` (R3: synthetic epoch, real client a, 1-tx aggregate) | **123,549,384** | `cae124ab…1d345e9ce5` = native digest |
| multi-tx epoch below (4 real txs, 4-tx aggregate) | **123,898,049** | `662fdaa5…bd3eda27b6d` = native digest |
| multi-tx, aggregate byte flipped | panics at step 92.0 M | `Proof(Rejected("the epoch's aggregate proof does not verify"))` |
| multi-tx, txs 0 and 1 swapped (honest aggregate) | panics at step 14.5 M | the same |

Split, with the aggregate verified alone (`leanvm-real-route` mode 0, same key and verifier):

| epoch | aggregate verify | rest (epoch program + v1a route) |
|---|---:|---:|
| 1 tx (agg n=1) | 120.55 M | 3.00 M |
| 4 txs (agg n=4) | 119.44 M | 4.45 M |

The rest is about 2.5 M fixed (trees, blob, output for one block and checkpoint) plus about 0.5 M per
transaction (v1a decode, anchor opening, `D`, kernel, tree inserts).

## 2. Expiry

(Superseded on `zkvm/turbo-expiry`: section 4.) On this branch the statements still carry expiration 0, and the synthetic block keeps timestamp 0; the route was
not changed (0 is not read as "no expiry").

- The gen.py of these clients (`pq-turbo-r3`, PR 60 head 61b1b58) commits `lit(0)`.
- The current spec does set it: `pxe/genfr-align-1205` 131e5f5f2 (also in `pxe/p3fr-real-1205`
  1ecbbede5). Under GEN_FR it commits `anchor_ts + MAX_TX_LIFETIME` (86400). For the default
  `GEN_ANCHOR_TS` 2027-01-01 that is `0x6b383e00`, head cell 23. The circuit also checks
  `expiration ≤ anchor_ts + 86400` and binds the anchor timestamp into
  `ANCHOR(archive, nh, null, pd, ts)`.
- Client a regenerated with it: D `ca815d76…d34ccd`, expiration 1798848000. It cannot be proved here:
  this branch's `zkvm_tx` refuses its fixture (`abi missing or not this build's`). The fixture is the
  S3 v2 host-call ABI from bake/main #59/#62. Merging that branch into the aggregation stack conflicts
  in 9 files (aggregation, verifier `bytecode.rs`, `zk_iop/int.rs`, bench).
- The route would also need to change. Today it opens header fields 0, 4, 6, 8. With this spec the
  anchor hash includes the anchor timestamp, so the route must open header field 16 as well. The
  synthetic epoch's block timestamp then goes in [anchor ts, expiration].

## 3. Multi-tx

- **Clients.** leanVM-bake adds gen.py `GEN_SEED=<s>`. It seeds every pseudo-random value except the
  two the program carries as literals. The program is byte-identical, so the library, the program
  ids and key v3 are unchanged; with no seed set, the outputs are byte-identical to before. There
  are four clients: a:1, b:2, c:3, a:4. Each has a c20 ZK proof that the strict node verifies
  (`leanvm-verify`, `Classes([1])`, no `BAKE_*`). No nullifier repeats.
- **Aggregate.** The plain library-form aggregate (`run_real.sh --n 4`) is 442,221 B and verifies
  natively in 11.0 ms. Its `L_4` is `3f5a1a7c…f98278`.
- **Epoch.** `tests/builder_agg.rs::real_v1a_multi_tx_epoch_through_the_builder` puts all 4 txs in
  one block on `MemoryStart`. The native digest is `662fdaa5…27b6d` (454,016 B input, preflight ok).
  Natively, the real key refuses the flipped aggregate and the swapped order. The guest negatives
  (`flipped.bin`, `swapped.bin`) are written by a builder whose verifier accepts any aggregate.
- **Bug fixed in `MemoryStart`.** `low_leaf_index` ignored the epoch's own insertions, so the second
  transaction in a block failed with `InvalidLowLeaf(NullifierTree)`. It now consults
  `loaded_low_leaf` first, as `SeededStart` does; unit test `genesis::tests`. R3's 4-tx refusal of
  a/b/c/d is now the real one, `a private-only transaction's nullifier exists`; the test assertion
  was updated. `real-a.input.bin` is byte-identical after the fix.

Reproduce (`CARGO_TARGET_DIR=/home/user/wt/g/target`):

```
AZTEC_LEANVM_MULTI_DIR=/home/user/wt/g/data/multi4 \
AZTEC_LEANVM_MULTI_AGG=/home/user/wt/g/data/multi4-out/agg_n4.proof \
AZTEC_LEANVM_MULTI_KEY=/home/user/wt/real/data/key-real4 \
AZTEC_LEANVM_MULTI_OUT=/home/user/wt/g/data/multi4-epoch \
  cargo test --release -p aztec-epoch-leanvm --test builder_agg -- --nocapture
```

Tests run: `builder_agg` 4/4 (with the R3 and multi variables), `aztec-epoch-builder --features leanvm`
all passing, `aztec-epoch-service --features leanvm --test service` 9/9.

## Open

1. Done on `zkvm/turbo-expiry` / leanVM-bake `pq-turbo-expiry` (section 4); S3 v2 was not needed.
2. The key v4 (ZK-PCS children) guest was not built or run for the multi-tx epoch.
3. `MemoryStart` is still the minimal genesis, not the canonical pq1-fr genesis.
4. The ZK c20 proofs used `zkvm_tx`/`leanvm-verify` from `/home/user/wt/real/target-p3fr` (PR 60
   head, the same zkvm_host and node_verifier as this generator). The aggregate used `leanvm-bench`
   from `/home/user/wt/real/target-lvm` (`pq-turbo-real`, the same aggregation sources).

## 4. Real expiration (`zkvm/turbo-expiry`, leanVM-bake `pq-turbo-expiry`)

**Clients.** leanVM-bake `pq-turbo-expiry` (off `pq-turbo-v1a-guest`) cherry-picks the gen.py commits
only: a103b3115 (vectors), 8f879f5d3 (bounds negatives), 166b2d6b9 (M2/M4/M6), 131e5f5f2 (the
expiration). Two doc-only conflicts. 131e5f5f2's own gen.py writes the S3 **v1** fixture (ABI 1);
the ABI 3 fixture that this branch's `zkvm_tx` refused comes from the later #59 merge (`HOST_ADV`,
which leaves the bytecode unchanged), so no `zkvm_host` change is needed. gen_real_clients.py
writes the 5-field anchor and the expiration to `turbo_txs.json`.

| tx | config:seed | classed id (c20) | ZK proof | D |
|---|---|---|---:|---|
| 0 | a:1 | `cf4e211f…54b7dc` | 349,032 B | `d78f902c…ab4729` |
| 1 | b:2 | `1d923a32…c1bfd8` | 348,232 B | `e59344ec…bfbcc3` |
| 2 | c:3 | `726ece0d…5b099f` | 349,544 B | `a0b49ec8…d85ed3` |
| 3 | a:4 | `cf4e211f…54b7dc` | 349,096 B | `5e7ddc3f…cf513c` |

All verified by `leanvm-verify` (strict, `Classes([1])`); 8,780 to 9,371 cycles (+90 per tx). Each
carries anchor ts 1798761600 and expiration 1798848000 (`anchor_ts + 86400`).

**Aggregate and key.** The programs changed, so the library seeds and the merge IV changed and the
key was **re-derived**: `turbo-agg-key v3` (same switches), merge IV `9e714dec…dcd49`, bc root
`1b6d7125…a4fad84`. Plain aggregate n=4: 3 merges 1.6 s, D5 6.4 s, 438,429 B, verify 11.4 ms,
`L_4 = 3fcad04a…4e0ee7`; `--negatives` all refused. The new key and `AggregateProof::verify` agree
(accept it; refuse the old multi4 aggregate).

**Route.** `stmt_v1a::anchor_hash` opens 5 header fields (0, 4, 6, 8, 16 = timestamp), as gen.py's
`ANCHOR(archive, nh, null, pd, ts)`; `to_kernel` also refuses expiration 0 or above
`anchor ts + MAX_TX_LIFETIME` (`V1aError::Expiration`). The 4-field anchor is no longer admitted.
The tests' synthetic block timestamp is the latest anchor's + 3600 (1798765200), and the epoch's tx
base checks `expiration >= block timestamp` (block 9, not exempt).

| run | result |
|---|---|
| native epoch (4 txs, one block) | digest `00e6d100…4ac06a`, 450,224 B, preflight ok |
| ziskemu `input.bin` | **123,880,922** steps, output = native digest |
| ziskemu `at_expiration.bin` (block ts = expiration) | ok, 123,880,667 steps |
| ziskemu `expired.bin` (block ts = expiration + 1) | `Mismatch("a transaction that expired before its block")` at step 1.0 M |
| ziskemu `anchor_ts.bin` (tx 0 header ts + 1) | `Input("a transaction's v1a statement is refused")` at step 0.48 M |
| ziskemu `flipped.bin` / `swapped.bin` | `the epoch's aggregate proof does not verify` |
| native: expired block (stepper and builder), anchor ts +1 / +3600, each of the 5 header fields, expiration over the lifetime or 0 | refused |

Reproduce: `AZTEC_LEANVM_{REAL,MULTI}_*` as above with `/home/user/wt/g/data/agg-expiry`,
`agg-expiry-out/agg_n4.proof`, `key-expiry`, out `expiry-epoch`; the guest built with
`AZTEC_LEANVM_AGG_KEY_DIR=key-expiry`. The guest negatives are byte patches of `input.bin` that the
test writes (the builder refuses to build them).

## 5. On leanVM-bake main's wire (`zkvm/turbo-main`, leanVM-bake `pq-turbo-main`)

leanVM-bake `pq-turbo-main` 3da0d8af8 is main 3173cd5bb (PROTOCOL_VERSION 5: every proof starts with `LVMp` + version) with `pq-turbo-expiry` merged in. The route's path dependencies (`../../../../leanvm-bake`) resolve to that checkout when this worktree sits beside it (`/home/user/wt/m/{ap-main,leanvm-bake}`). This branch is `zkvm/turbo-expiry` with the node thread's 0030 fix (`zkvm/turbo-r3-node` 5f12b2158e) folded into the labs-patches commit, and 0032/0033 updated from aztec-node `zkvm/r3-node` f39ea3613e (`PROVER_NODE_LEANVM_LIBRARY_MANIFEST`) plus 0032's prefer-times lint fix.

- The client programs are byte-identical, so key v3 is unchanged (same `key.txt` and `merge.hdr`). The client proofs are 8 B longer and the n = 4 aggregate is 438,445 B (its two VM proofs carry the header); `L_4 = 3fcad04a…4e0ee7` as before. The old headerless aggregate is refused at decode.
- Native epoch (4 txs, one block): digest `00e6d100…4ac06a` (unchanged), 450,240 B input, preflight ok.

| run | result |
|---|---|
| ziskemu `input.bin` | **124,072,251** steps, output = native digest |
| ziskemu `at_expiration.bin` | ok, 124,071,962 steps |
| ziskemu `expired.bin` | `Mismatch("a transaction that expired before its block")` at step 1.0 M |
| ziskemu `anchor_ts.bin` | `Input("a transaction's v1a statement is refused")` at step 0.48 M |
| ziskemu `flipped.bin` / `swapped.bin` | `the epoch's aggregate proof does not verify` |

The guest costs 191k steps (0.15%) more than on `pq-turbo-expiry` (123,880,922).

Tests: `aztec-epoch-leanvm` all pass (`builder_agg` 4/4, `real_clients` 1/1, `epoch72` 3/3, `epoch72_agg` 3/3, `fixtures` 2/2, `stmt_v3` 6/6, unit 8/8); `aztec-epoch-builder --features leanvm` 34 passed. `builder_agg`'s single-client test wants clients that share nullifiers (the double spend), so `AZTEC_LEANVM_REAL_*` there is the unseeded a, b, c (`real3`, n = 3 and n = 1 aggregates); `real_clients` wants 4 txs, so it runs on the seeded four (`agg-main`). Data in `/home/user/wt/m/data` (`agg-main`, `agg-main-out`, `real3`, `real3-out{,1}`, `key-main`, `main-epoch`); guest built with `AZTEC_LEANVM_AGG_KEY_DIR=key-main`.

## 6. On pq1-fr from the canonical genesis (`zkvm/turbo-pq1fr`, leanVM-bake `pq-turbo-pq1fr`)

`zkvm/turbo-pq1fr` is `zkvm/turbo-main` with `zkvm/hash-pq1fr-protocol-nullifier` merged; the route
(`aztec-epoch-leanvm/pq1fr`), the builder and the guest (`--features agg-bc,pq1fr`) build on pq1-fr.

**What the route and the epoch check against the client statement.** The route: the anchor hash
against header fields 0, 4, 6, 8, 16; the class-registry root against field 8; the kernel id against
`vk_tree_root`. The epoch: `protocol_contracts_hash`, chain id and version against the constants,
the anchor header's archive membership, expiration, nullifier non-membership. The note hashes, the
nullifier silos and the protocol nullifier are taken as they are (Turbo has no preimages); new with
`pq1fr`, the route refuses any of them that is not a T253 output (`V1aError::NotT253`).
`tests/builder_agg.rs` (module `pq1fr`) recomputes all of them with aztec-core from gen.py's
preimages (`model["fr"]["preimages"]`), and every contract's class id, address and class-update
slot and value: all agree. The client's protocol contracts hash literal is the canonical
`PROTOCOL_CONTRACTS_HASH`.

**Fixed on the Turbo side.** `MemoryStart::new` linked its last indexed leaf to 0, not the build's
tail key (r - 1 with `pq1fr`), so every insert failed (`InvalidLowLeaf(NullifierTree)`); its note hash
and L1-to-L2 trees used the `MERKLE` flavour, not `NOTE_HASH` / `L1_TO_L2`. The merge left two
`[features]` tables in aztec-epoch-builder's manifest. The epoch-72 tests are compiled out under
`pq1fr` (a Poseidon2 seed).

**Canonical start.** `MemoryStart::genesis` is the canonical genesis (its roots are the `GENESIS_*`
constants in both builds); block 1, a setup block, appends the clients' settled notes and writes
their contracts' class-update leaves; its header is every transaction's anchor (last archive =
`GENESIS_ARCHIVE_ROOT`, nullifier root = `GENESIS_NULLIFIER_TREE_ROOT`); block 2 funds the fee
payers; block 3 holds the 4 transactions. gen.py's stand-in trees could not match it, so
`GEN_FR_ANCHOR` (bake) takes the anchor `pq1fr_canonical_anchor` writes. The programs are
byte-identical, so key v3 is unchanged.

| run | result |
|---|---|
| aggregate n = 4 (`run_real.sh`, and `leanvm-aggregator epoch --key key-main`, byte-identical) | 436,301 B, `L_4 = 3005e8e0…e51171`, verifies |
| native epoch | digest `77e13f39…cbfdbacb`, 449,536 B, preflight ok |
| ziskemu `input.bin` | **121,742,207** steps, output = native digest |
| ziskemu, the `zkvm/turbo-main` synthetic epoch input rebuilt on pq1-fr | 121,822,306 steps |
| ziskemu `poseidon_note_hash.bin` (tx 0's first note hash Poseidon2-computed, >= 2^253) | `Input("a transaction's v1a statement is refused")` at step 0.48 M |
| ziskemu `poseidon_nullifier.bin` (tx 0's first app nullifier Poseidon2-siloed, < 2^253) | `the epoch's aggregate proof does not verify` at step 12.2 M |
| ziskemu `flipped.bin` | `the epoch's aggregate proof does not verify` |

121,742,207 is 2,330,044 steps (1.9%) below `zkvm/turbo-main`'s 124,072,251: the trees' Poseidon2
became BLAKE3 (ZisK's precompile).

Reproduce: gen.py `a:1 b:2 c:3 a:4` (`GEN_SEED`, `GEN_HOST=1 GEN_STMT=1 GEN_FR=1`), gen_real_clients.py;
`AZTEC_LEANVM_SETUP_DIR=<that> cargo test --release -p aztec-epoch-leanvm --features
pq1fr,aztec-epoch-builder/pq1fr --test builder_agg pq1fr_canonical_anchor` writes `anchor.json`; gen.py
again with `GEN_FR_ANCHOR=anchor.json`; `run_real.sh <dir> --n 4`; then
`AZTEC_LEANVM_PQ_{DIR,AGG,KEY,OUT}` and `pq1fr_real_v1a_epoch_from_the_canonical_genesis`.

## 7. On key v3 with the classed library (`zkvm/turbo-classed`, leanVM-bake `pq-turbo-pq1fr-classed`)

leanVM-bake `pq-turbo-pq1fr-classed` 5e6a745b1 is `pq-turbo-pq1fr` with `pq-turbo-classed` (main
#94: the library's client entries are classed) merged. The library changed, so key v3 is new
(`merge_iv a4eff819…`, new kind seeds and bytecode commitment; `aztec_turbo/keys/v3`). The four
pq1-fr clients are the section 6 ones (same statements, same `txs.txt`), re-aggregated under the new
key: 439,597 B, `L_4 = 4aba07dc…eabeaac6`. No code change on this side: the test data are
environment variables. `pq1fr_real_v1a_epoch_from_the_canonical_genesis` now also writes
`expired.bin` (the block timestamp one second past the earliest expiration, refused natively) and,
with `AZTEC_LEANVM_PQ_OLD_AGG`, `old_key.bin` (another key's aggregate of the same transactions,
refused natively, written by the accepting builder).

| run | result |
|---|---|
| native epoch | digest `77e13f39…cbfdbacb` (unchanged), 452,832 B input, preflight ok |
| ziskemu `input.bin` | **121,788,773** steps, output = native digest |
| ziskemu `flipped.bin` | `the epoch's aggregate proof does not verify` at step 89.9 M |
| ziskemu `old_key.bin` (section 6's 436,301 B aggregate, old key v3) | `the epoch's aggregate proof does not verify` at step 12.2 M |
| ziskemu `expired.bin` | `Mismatch("a transaction that expired before its block")` at step 1.0 M |
| ziskemu `poseidon_note_hash.bin` | `Input("a transaction's v1a statement is refused")` at step 0.48 M |
| ziskemu `poseidon_nullifier.bin` | `the epoch's aggregate proof does not verify` at step 12.2 M |

The guest costs 46,566 steps (0.04%) more than in section 6 (121,742,207): the aggregate is
3,296 B longer.

Tests: `aztec-epoch-leanvm --features pq1fr,aztec-epoch-builder/pq1fr` all pass (unit 8/8,
`builder_agg` 4/4, `epoch72` 3/3, `epoch72_agg` 3/3, `fixtures` 2/2, `real_clients` 1/1 on the pq1-fr
four, `stmt_v3` 6/6); `aztec-epoch-builder --features leanvm,pq1fr` 34 passed. Not rerun: `builder_agg`'s
single-client test (`AZTEC_LEANVM_REAL_*`) wants unseeded clients that share nullifiers, and there
is no classed aggregate of those. Data in `/home/user/wt/m/data` (`pq1c-agg`, `pq1c-out`, `key-cls`,
`cls-epoch`); guest built with `AZTEC_LEANVM_AGG_KEY_DIR=key-cls`, `--features agg-bc,pq1fr`.

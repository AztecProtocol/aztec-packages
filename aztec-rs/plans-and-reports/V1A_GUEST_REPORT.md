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

The statements still carry expiration 0, and the synthetic block keeps timestamp 0; the route was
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

1. A real expiration needs the spec's gen.py and S3 v2 `zkvm_host` merged into the aggregation stack,
   and a route change for the 5-field anchor (section 2).
2. The key v4 (ZK-PCS children) guest was not built or run for the multi-tx epoch.
3. `MemoryStart` is still the minimal genesis, not the canonical pq1-fr genesis.
4. The ZK c20 proofs used `zkvm_tx`/`leanvm-verify` from `/home/user/wt/real/target-p3fr` (PR 60
   head, the same zkvm_host and node_verifier as this generator). The aggregate used `leanvm-bench`
   from `/home/user/wt/real/target-lvm` (`pq-turbo-real`, the same aggregation sources).

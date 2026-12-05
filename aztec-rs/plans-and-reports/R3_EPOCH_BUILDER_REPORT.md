# R3: the epoch builder and prover node carry leanVM client proofs

Branches: aztec-packages `zkvm/turbo-r3` (off `zkvm/turbo-leanvm-real`, merged with `zkvm/turbo-r5`),
leanVM-bake `pq-turbo-r3` (`pq-turbo-real` merged with `pq-turbo-r5`, no other change).

## What is built

### Host (`aztec-rs/input-builders/aztec-epoch-builder`)

- `route.rs`: `trait HostRoute` — the host side of a Turbo `Route`: `prepare` (per tx, off the
  stepper), `kernel`/`reduced`, `tx_frames` (what the tx writes into the input), `finish(epoch,
  &FinishInput)` and `preflight`. `HostChonkEpoch` implements it with exactly the old behaviour
  (frames `[proof, advice]`, fold and slopes moved here; `FinishInput = ()`).
- `builder.rs`: `EpochBuilder<'r, H: HostRoute = HostChonkEpoch>` and `Snapshot<'r, H>`.
  `finish(out)` remains for routes with `FinishInput = ()`; `finish_with(out, &input)` is the
  general form.
- `leanvm.rs` (feature `leanvm`): `HostLeanVmAgg<R>` over the route crate's `LeanVmAggEpochV1a`
  (alias `HostLeanVmAggV1a`) and stand-in `LeanVmAggEpoch` (`HostLeanVmAggStandIn`).
  `prepare` runs the route's own `read_tx` + `reduce` on the tx's frames, so the frames written are
  the ones the guest reads and the digest is the one the ZisK guest commits. A tx is
  `V1aTx { program, statement, anchor_header }` (payload `"LVA1"‖program‖len‖statement‖23 header
  words`); no Chonk conversion. The aggregate is the finish input and becomes the tail.
- `genesis.rs`: `MemoryStart` — an in-memory start state (EagerTree trees, indexed-tree heads,
  `insert_nullifier`, `write_public_data`, archive leaves, `epoch_start`), implementing
  `WitnessSource` and `StartState`.

### Service (`aztec-epoch-service`, feature `leanvm`)

`--route chonk|leanvm-agg-v1a --agg-key <dir> --vk-tree-root <fr>`. Schema: `Tx.leanVm:
LeanVmTx { program, statement }?`, `Finish.aggregatePath?`. The Chonk route refuses both fields.

### Node (labs patches 0032, 0033)

- 0032 stdlib: `getNodeLeanVmTxProof(tx)` reads `Tx.leanVmProof`;
  `leanVmClientProofFromTx(tx, library)` builds the aggregator's client proof (program index from
  `LeanVmProgramLibrary`, D = v1a TxStatement digest, BLAKE3 keyed in TS, checked against Python
  vectors and real tx a's D `3d598d64…`); `leanVmClientProofAccessor(library?)` replaces R5's stub
  when a library is given and falls back to it otherwise.
- 0033 prover-node: `PROVER_NODE_LEANVM_TX_PROOF`, `_PROGRAM_IDS`, `_AGG_KEY_DIR`,
  `_VK_TREE_ROOT`. With it and `PROVER_NODE_LEANVM_AGGREGATE`, the feeder starts the service on
  `leanvm-agg-v1a` and sends each tx's program index + statement (no Chonk proof); the
  `LeanVmAggregator` reads the real proofs; `LeanVmNativeInputSource` writes the aggregate next to
  the output and passes it to `finish`. Otherwise the old transcode path. CHANGELOG-OPERATORS entry.

## Tests

```
(a) epoch-72 (chonk route): 79 txs, digest ee5ad00b…d7ab          byte-identical to r2a epoch-72.input.bin
(b) stand-in route, mock aggregate:  digest ee5ad00b… (5,251,672 B)
    stand-in route, real aggregate (302,869 B): digest ee5ad00b… (5,554,512 B)  byte-identical to r2a agg-epoch-72.input.bin
(c) the four real transactions in one block: block 9: Tree(InvalidLowLeaf(NullifierTree))   (expected refusal, see below)
    synthetic epoch, real v1a client a, real aggregate (415173 B):
      digest cae124ab2614567fe59727aff2f2abdda052290d77262f68f1dcd341d45e9ce5 (421856 B input, preflight ok)
    negatives refused: flipped aggregate byte, empty aggregate, the 4-tx aggregate, tampered anchor header
service: leanVM route service: digest cae124ab… (421856 B); finish without aggregate refused
         ("the epoch's aggregate proof does not decode"); 9/9 service tests
jest harness (/home/user/wt/r3/jsh): 38 passed, 1 skipped, 8 suites
```

Reproduce (`CARGO_BUILD_JOBS=4 CARGO_TARGET_DIR=/home/user/wt/r3/target`):

```
cargo test -p aztec-epoch-builder --test builder
AZTEC_LEANVM_REAL_DIR=/home/user/wt/real/data/agg4 \
AZTEC_LEANVM_REAL_AGG1=/home/user/wt/r3/data/agg1-out/agg_n1.proof \
AZTEC_LEANVM_REAL_KEY=/home/user/wt/real/data/key-real4 \
AZTEC_LEANVM_REAL_RECORD_DIR=/home/user/wt/r3/data/real-a-run \
  cargo test --release -p aztec-epoch-leanvm --test builder_agg -- --nocapture
cargo test --release -p aztec-epoch-service --features leanvm --test service
```

`agg_n1.proof` (client a alone): `THREADS=3 BIN=.../target-lvm/release/leanvm-bench
real/run_real.sh /home/user/wt/real/data/agg4 --n 1 --cache ... --out .../agg1-out`.

## What blocks a full M1b run

1. **No ZisK guest for the v1a epoch.** The input `/home/user/wt/r3/data/real-a.input.bin` is
   ready; guests exist only for the stand-in (`leanvm-agg-epoch`) and route-only
   (`leanvm-real-route`). Needs a `leanvm-agg-epoch-v1a` guest + ziskemu run.
2. **Expiry semantics.** v1a statements carry expiration 0; the Turbo stepper refuses a tx that
   expired before its block, so the synthetic block uses timestamp 0. The statement must carry the
   real `expirationTimestamp` (or the route must treat 0 as none).
3. **Test clients share nullifiers.** gen.py's a/b/c/d cannot coexist in one epoch; only a
   one-tx real epoch was built. New clients with distinct nullifiers are needed for a multi-tx run.
4. **Library-form children.** The aggregator merges plain library re-proofs, not the node's
   classed ZK proofs (D1/D1b); the node needs the program-id → library-index map
   (`PROVER_NODE_LEANVM_PROGRAM_IDS`) and wallets producing library-form proofs.
5. **Genesis.** `MemoryStart` is minimal; the canonical pq1-fr genesis (`GENESIS_*` from
   `zkvm/hash-pq1fr-rs`) is not wired, and strict statement binding needs pq1-fr hashing.
6. **Node type-check.** New files type-check in the harness; feeder/factory/messages were not
   type-checked in the full monorepo build.
7. **L1.** The new verifier VK for the v1a guest and its L1 deployment are not done.

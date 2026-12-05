Written for: the user, who owns this work. Plan: `/mnt/project-files/integration/PLAN.md` row R5 (with R3, p2p.md T13).

# R5: one leanVM aggregate proof per epoch, built by the prover node: report

## Decisions for the user

(None. The open issues are listed at the end.)

## What was built

### leanVM side: `leanvm-aggregator` (leanVM-bake `pq-turbo-r5`, commit 64d2944)

The new crate `crates/turbo_aggregator` builds the binary `leanvm-aggregator`. It reuses `crates/aggregation` and pins `turbo_agg_verifier::pin_flags()`, the canonical switch set. The full doc is `aztec_turbo/AGGREGATOR.md`.

Commands:
- `leaf --kind K --proof P --d D --out L` wraps a raw client VM proof as a tree leaf (claims `[kind, D]`).
- `merge --left A [--right B] (--acc-in H | --prefix prefix.json) --out C [--check]` merges one or two leaves at level 1, in chain mode with `acc_in = L_lo`, or merges two merge nodes.
- `epoch --list manifest.json --out agg.proof [--jobs J] [--incremental] [--key DIR] [--node-out]` builds the whole tree. `export`, `chain`, `verify --key` and `serve` are also provided.
  - `serve` is a persistent process that reads one command per line. It exists because the merge guest compiles at runtime, about 2.5 s per fresh process.
  - `epoch --jobs J` runs a pool of `serve` workers.

The canonical tree, fixed by n:
- Node (l, i) covers `[i*2^l, min((i+1)*2^l, n))`.
- Level 1 merges 1 or 2 clients. A higher level merges two children, or carries the left child up when the right child does not exist.
- The root level is the least l >= 1 with 2^l >= n.
- The root claim is `[0, L_n]`, where L_n is the BLAKE3 link chain the route recomputes. It does not depend on tree shape.
- Full nodes never change as the epoch grows. Only the right edge (at most log2 n merges) waits for the close.
- 79 txs take 79 merges.

### Node side: labs patches 0029-0031 (Turbo `zkvm/turbo-r5`, `labs-patches/`)

- **0029 stdlib.** Adds `ProvingRequestType.LEANVM_MERGE`, `LeanVmMergeInputs` (clients plus prefix statements, or two merge nodes), `LeanVmMergeResult` and `ServerCircuitProver.proveLeanVmMerge`.
  - **This patch also adds a stub: `getLeanVmClientProof(tx)` / `WithLeanVmClientProof`.** The tx format does not carry a leanVM proof yet; that is N1's work.
- **0030 prover-client.** Adds `LeanVmAggregatorBinProver`.
  - Like patch 0026, it shells out to `LEANVM_AGGREGATOR_BIN_PATH`. It keeps one detached `serve` process and kills the whole process group on abort.
  - A refused merge is a `ProvingError` with retry=false. A dead process is retry=true.
  - Also: the facade, the job controller, the priority order `[LEANVM_MERGE, EPOCH_ZKVM_PROOF]`, the `LEANVM_AGGREGATOR_{BIN_PATH,LIB,THREADS}` env vars, and the mock prover.
- **0031 prover-node.** Adds `src/leanvm-agg/`:
  - `tree.ts` is a port of the Rust shape.
  - `LeanVmAggregator` keeps the partial tree per epoch:
    - `addCheckpoint` takes the txs in order, buffers out-of-order checkpoints and raises a conflict error if a checkpoint changes.
    - `getAggregate(epoch, n)` returns the root, and also handles partial-epoch targets.
    - `prune(lastKeptBlock)` handles reorgs: it drops nodes with hi > m and aborts their running jobs.
    - It also has `expire`, retries (`maxAttempts`), token-checked completion and a check that the root's chainIn is zero.
  - `LeanVmAggInputSource` wraps the epoch input feeder:
    - `finish` runs `builder.finish` and `getAggregate` in parallel.
    - It then runs `leanvm-agg-epoch-input-builder`, which transcodes the chonk input into the aggregate route's input. The digest does not change.
  - Wiring:
    - It is behind `PROVER_NODE_LEANVM_AGGREGATE`.
    - The factory, the prover-node hooks (prune, expire, stop) and `checkpoint-prover.ts` call `addCheckpoint` after the feeder does.
    - There is a CHANGELOG-OPERATORS entry.

All 31 patches apply cleanly to the gitlink. They match labs commits aaef4774e9, a19b4d1327 and 522ac197c5 on a local branch.

## Tests run

- **Rust.** 7 unit tests pass: shape and incremental scheduler 6, JSON 1.
- **Rust, `tests/epoch72.rs`, at n=8 and n=79.** All pass (189 s):
  - Batch and incremental runs give byte-identical node bytes.
  - The root verifies with the turbo_agg_verifier key.
  - The verifier refuses a wrong L_n and refuses the n-1 aggregate.
- **CLI outputs.** They are byte-identical to `shared/agg/epoch72/agg_n{2,8,79}.proof`.
- **Jest.** 30 tests pass: stdlib 5, bin prover 5 (with a fake serve script), tree 5, aggregator 13 (ordering, out-of-order checkpoints, reorg prune, epoch boundary and expiry, retries and give-up, abort), input source 2.
  - These ran in a standalone harness (`/home/user/wt/r5/jsh`: jest 30 + swc, with `@aztec-labs/*` mapped to the source tree and bb.js shimmed). The monorepo could not be installed.
  - `tsc` was run on the new files only.
- **`aggregator.real.test.ts` with the real binary.** The root is byte-identical to `agg_n8.proof` and `agg_n79.proof`.

## Measurements

These were taken on a shared box with 4 vCPU and a load average of 3-6, so treat them as upper bounds.

| run | wall | peak RSS |
|---|---|---|
| 79-tx epoch, batch, in one process | 51.4 s | 1173 MiB |
| 79-tx epoch, incremental, in one process | 38.4 s | 1160 MiB |
| 2 `serve` workers × 2 threads | 37.2 s (sum of merges 67.2 s) | 1120 MiB per worker |
| one process per merge | 164.9 s | |

- **Per merge (warm process).**
  - Leaf merge: 0.2-0.6 s, median about 0.4 s.
  - Merge of merges: 0.34-0.84 s.
  - Cycles per merge: 347K-506K; 33.5M in total.
  - A fresh process adds 2.5 s, for 3.6 s total.
- **`leaf`:** 0.40 s.
- **Root:** 302,869 B. It verifies in 78-88 ms.
- **Node tail.** After the last checkpoint arrives, the remaining merges take 2.4 s (n=79) and 1.5 s (n=8).

## Open issues

1. **Client proofs are stubbed.** The tx carries no leanVM client proof yet (N1). `AddTx` in the builder still uses `chonkProof` (R3/N1).
2. **Child proofs must be plain.** Children must be plain proofs of the library form; ZK children do not aggregate.
3. **The tree is in memory only.** A restart re-proves the epoch, which is cheap at about 40 s.
4. **Arity is fixed at 2.**
5. **Monorepo checks were not run.** The full monorepo build, type-check and lint were not run. The edits to the factory, prover-node, checkpoint-prover and facade were not type-checked.
6. **Repo-instruction conflict on commit trailers.** The labs CLAUDE.md asks for no Co-Authored-By trailers, but this task's instructions required them, so the commits carry them.

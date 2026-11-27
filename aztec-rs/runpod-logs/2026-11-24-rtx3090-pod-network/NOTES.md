# Pod network, first run with real proofs (2026-11-24)

POD_NETWORK_RUNBOOK.md with pod A on the dev host and pod B on RunPod, reverse tunnel (`pod_a.sh tunnel`), profile
`fast` with `SEQ_MIN_TX_PER_BLOCK=0` (empty blocks and checkpoints proposed). Times are UTC.

- **Bundles:** both from `9a842494cd`, clean. Node bundle `podA/node-bundle-MANIFEST`; zisk-runpod `podB/BUILD_INFO`
  (fat-LTO chonk-epoch ELF and VK).
- **Pod B:** RunPod `213.192.2.85:40174`, 1x RTX 3090 (24 GB, driver 595.112.07), AMD EPYC 7H12, CPU quota 31.1,
  memory limit 125 GB, 60 GB disk. `zisk_runpod.sh setup` 216 s; `serve` ready in 82 s (worker 76 s, ELF setup 6 s).
- **Pod A:** dev host, under `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G`. The logs in `podA/` are
  the second network's only: the first (20:32 to 20:37, `SEQ_MIN_TX_PER_BLOCK=1`, no blocks without txs) was deleted
  by `pod_a.sh reset`. `podB/aztec-pod/logs/agent.log` covers both.

## Epoch proofs

`epoch_prove.sh` on the 3090, as the agent logged it ("Proved the epoch"); every proof 6,752 bytes.

| Epoch | Txs | Steps | Proof | Submitted to L1 |
|---|---|---|---|---|
| 0 | 0 | 1.4 M | 20.0 s | 20:39:08 |
| 1 to 5, 10, 13, 14, 19 to 21 | 0 | 3.2 M | 20.3 to 20.8 s | on time |
| 6 to 9, 12 | 1 | 53.8 to 57.4 M | 52.7 to 53.1 s | on time |
| 11 | 7 | 74.8 M | 61.2 s | 20:53:08, about 14 s before the deadline |
| 15 | 4 | 66.4 M | 57.0 s | 20:57:56 |
| 16 | 17 | 114.5 M | 77.4 s | late: aborted, chain pruned |
| 17 | none | | | its checkpoints were pruned |
| 18 | 5 restored | 69.6 M | 59.7 s | 21:01:32 |

- An epoch with transactions costs about 51 M steps more than an empty one, plus about 3.4 M (0.4 s) per further
  transaction.
- Proof time is about 20 s for an empty epoch, the fixed cost of `serve`'s remote prove.
- Txs: `wallet/mints-101-108.txt` (8 `mint_to_public`, one wallet, 7 to 11 s each); `wallet/load-3x10-create-account.txt`
  (30 `create-account` from 3 wallets in parallel, 20:56:01 to 20:58:10, 9 to 16 s each).

## The late epoch (16)

- The job was queued at 20:57:56, and the agent started it at 20:58:05.
- At 20:59:08 the prover node predicted the reorg: it removed checkpoints 93 to 104, pruned to block 98, cancelled
  the session and aborted the job on the broker.
- The 26 txs of the pruned blocks: 5 back to pending, 21 invalid (lost).
- The chain rebuilt from block 98. Epoch 18 holds checkpoints 93 to 97 and was proven on time, as was everything
  after it.
- **The agent did not cancel the proof:** `epoch_prove.sh` ran on to 20:59:22, and the agent reported the job
  "completed". No cancel appears in the coordinator's or the worker's log.

## Problems found

1. RunPod's nginx listens on 0.0.0.0:8081 on pod B, so the tunnel's `-R` on 8081 failed and restarted every 5 s.
   `pod_a.sh tunnel` still said "up", because its probe was answered by nginx. The agent got HTTP 405. The run used
   `POD_B_BROKER_PORT=18081` on pod A and `BROKER_URL=http://127.0.0.1:18081` for the agent.
2. `pod_b.sh setup` once exited 141: `ldd --version | head -1` under `pipefail` (a SIGPIPE race). It passed on a
   rerun. `pod_a.sh` has the same line.
3. The agent, while it retried the broker, did not stop within 30 s of SIGTERM and was killed. At the end, stopped
   while idle, it took 15 s.
4. `pod_b.sh status` checks the default broker URL unless `BROKER_URL` is set when it runs.
5. `pod_a.sh start` printed "prover exited before it was ready" while the prover was running and became ready.
6. The agent does not cancel a proof whose job the broker aborted (above).

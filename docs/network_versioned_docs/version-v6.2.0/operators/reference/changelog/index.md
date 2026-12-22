---
id: changelog
displayed_sidebar: operatorsSidebar
title: Changelog
description: Comprehensive changelog documenting configuration changes, new features, and breaking changes across Aztec node versions.
---

## Overview

This changelog documents all configuration changes, new features, and breaking changes across Aztec node versions. Each version has a dedicated page with detailed migration instructions.

## Version history

### [v6.2.0](./v6.2.md)

Mandatory for every sequencer, and a drop-in upgrade on the same rollup. It stops a proposer from building while L1 fees are above its ceilings, cuts its L1 requests for fee estimates about tenfold, and orders proving jobs so that partial proofs finish sooner.

**Key changes:**
- Proposers do not build while L1 fees are above `L1_GAS_PRICE_MAX` or `L1_BLOB_FEE_PER_GAS_MAX`; set `SEQ_SKIP_BUILDING_ABOVE_L1_FEE_CAPS=false` to build anyway
- Checkpoint speed-ups bid the market tip, up to `L1_GAS_PRICE_MAX`; cancellations ignore both ceilings
- The L1 RPC endpoint must serve Multicall3 and accept `eth_call` with a block hash, or the node does not start
- Prover node log lines moved to new logger names: update log filters and alerts
- New opt-in prover settings: `PROVER_NODE_EARLY_BLOCK_PROVING` and `BB_USE_BOOSTED` (amd64 only)
- A proposer whose gossiped block differs from the one it published on L1 is reported for `DUPLICATE_PROPOSAL`

**Migration difficulty**: Low

[View full changelog →](./v6.2.md)

---

### [v6.1.0](./v6.1.md)

Security release, and a drop-in upgrade on the same rollup. It fixes a denial of service through JSON-RPC input, rejects static and underfunded setup calls, and checks a prover's world-state retention at startup.

**Key changes:**
- Security fix: a crafted JSON-RPC request could exhaust a node's memory or crash it. Upgrade first any node whose RPC port untrusted clients can reach
- `TX_PUBLIC_SETUP_ALLOWLIST`: static setup calls are rejected, entries can declare a minimum setup gas with `l2=N` and `da=N`, and `cl=N` now accepts only a plain integer, so a malformed value stops the node at startup
- Prover nodes refuse to start with a `rolling:N` `WS_HISTORY_RETENTION` shorter than the proof submission window; left unset, the default now covers that window
- `aztec sequencers` is removed: use `aztec add-l1-validator`, `aztec remove-l1-validator` and `aztec debug-rollup`, or call the rollup's `flushEntryQueue` directly
- With two or more `ETHEREUM_HOSTS`, the node stops sending requests to URLs that fall behind or stop answering
- New admin method `aztecAdmin_getSnapshotUploadStatus`; new settings `ETHEREUM_HOSTS_GRADER_*`, `L1_MINIMUM_PRIORITY_FEE_PER_GAS_FOR_CAP_GWEI` and `RPC_TRUST_CLIENT_ID_HEADER`

**Migration difficulty**: Low

[View full changelog →](./v6.1.md)

---

### [v6.0.0](./v6.md)

Hard fork: a complete new deployment from genesis. Every artifact location moved, and the executor configuration was renamed with no fallback.

**Key changes:**
- New locations for everything: `azteclabs/aztec` on DockerHub, `@aztec-labs/*` and `@aztec-foundation/*` on npm, `aztec-labs-eng/aztec-node` for source
- `ACVM_*` configuration renamed to `NOIR_EXECUTE_*`, with no fallback. A real-proving node fails to start on the old names; one without real proofs starts anyway on slow WASM simulation, so a clean startup does not prove the config migrated
- Attester-initiated sequencer exits, including batched exits for operators running many delegations. Live on the rollup now; the CLI wrappers ship from `v6.0.0-rc.3`, so on rc.1 call the contract directly
- New RPC methods: `aztec_getTxEffectMembershipWitness`, `aztec_getValidatorStatsBatch`
- `v6.0.0-rc.1` is Testnet only; Mainnet's first v6 release will be `v6.0.0` stable

**Migration difficulty**: High

[View full changelog →](./v6.md)

---

### [v5.2.0](./v5.2.md)

Node-operator hardening release: peerless nodes stop acting, slashing votes against your own validators are surfaced, and the RPC server gains timeout and CORS configuration.

**Key changes:**
- A node whose p2p service fails to start now exits instead of running peerless
- A peerless node warns periodically, skips proposing, and rejects incoming transactions
- Logs and metrics when the network votes to slash your own validators
- L1 event watching moved from server-side filters to bounded `eth_getLogs` polling
- New settings: `SEQ_MIN_PEERS_TO_PROPOSE`, `P2P_HEALTH_MIN_PEERS`, `GOVERNANCE_PROPOSER_FORCE_PAYLOAD_VOTE`, `RPC_HTTP_KEEP_ALIVE_TIMEOUT_MS`, `RPC_HTTP_HEADERS_TIMEOUT_MS`, `RPC_CORS_ALLOWED_HEADERS`, `RPC_CORS_ALLOWED_ORIGINS`, `RPC_CORS_ALLOW_ANY_ORIGIN` (all defaults preserve previous behaviour)

**Migration difficulty**: Low

[View full changelog →](./v5.2.md)

---

### [v4.3.x](./v4.3.md)

Bundled binaries renamed under an `aztec-` prefix on `PATH`. v4.3.1 is a bug-fix release.

**Key changes:**
- `aztec-up` no longer places bare-named binaries (`forge`, `cast`, `nargo`, `bb`, `pxe`, `txe`, `validator-client`, `blob-client`, ...) on `PATH`; use the `aztec-` prefixed names instead
- v4.3.1: fixes a block-stream error loop after finalization, prover proof-submission ordering, and released contract artifact version stamping

**Migration difficulty**: Low

[View full changelog →](./v4.3.md)

---

### [v4.2.0](./v4.2.md)

New features and configuration options for node operators.

**Key changes:**
- Blob retrieval improvements with unified retry loop

**Migration difficulty**: Low

[View full changelog →](./v4.2.md)

---

### [v4.x (Upgrade from Ignition)](./v4.md)

Major upgrade from Ignition (v2.x) to Alpha (v4.x) with significant architectural changes.

**Key changes:**
- Checkpoint-based block architecture (multiple L2 blocks per slot)
- Blob-only data publication (EIP-4844), calldata fallback removed
- Double signing slashing infrastructure
- HA signing with PostgreSQL for redundant sequencer nodes
- Admin API key authentication
- Sequencer environment variable renames
- Withdrawal delay increase (7 to 30 days)

**Migration difficulty**: High

[View full changelog →](./v4.md)

---

### [v2.0.2 (from v1.2.1)](./v2.0.2.md)

Major release with significant configuration simplification, keystore integration, and feature updates.

**Key changes:**
- Simplified L1 contract address configuration (registry-only)
- Integrated keystore system for key management
- Removed component-specific settings in favor of global configuration
- Enhanced P2P transaction collection capabilities
- New invalidation controls for sequencers

**Migration difficulty**: Moderate to High

[View full changelog →](./v2.0.2.md)

---

## Migration guides

When upgrading between versions:

1. Review the version-specific changelog for breaking changes
2. Follow the migration checklist for your node type
3. Test in a non-production environment first
4. Check the troubleshooting section for common upgrade issues
5. Join [Aztec Discord](https://discord.gg/aztec) for upgrade support

## Related resources

- [CLI Reference](../cli-reference.md) - Current command-line options
- [Node API Reference](../node-api-reference.md) - API documentation
- [Ethereum RPC Reference](../ethereum-rpc-reference.md) - L1 RPC usage

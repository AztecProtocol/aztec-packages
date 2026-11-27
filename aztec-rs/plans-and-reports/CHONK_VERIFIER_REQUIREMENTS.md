# Chonk verifier in the zkVM guest: requirements

Requirements for verifying Aztec client (Chonk) proofs inside the AVM simulator's zkVM guest, written
on 2026-11-19 for the agent that will plan the work. Everything a planner needs to know about the
current state is here; the sections end with the decisions left to the plan.

## Why

The AVM simulator (`avm-simulator-rs/`) runs as a guest program in two zkVMs, ZisK and SP1, so that
one zkVM proof covers the public execution of a batch of transactions. The longer-term goal is for
the guest to cover a whole checkpoint of the rollup: see `ROLLUP_CIRCUITS.md` at
the repository root for what the rollup circuits compute from the checkpoint down.

In the rollup circuits, every transaction's tx base circuit verifies the transaction's client proof:
a Chonk proof that the user's private execution (app circuits and private kernels) is correct. Its
public inputs are the private kernel's output, which the rollup uses (side effects, gas, fee payer,
public call requests, tx hash). If the guest replaces those circuits, it has to verify Chonk proofs
itself, once per transaction. Nobody knows yet whether that is affordable in a zkVM. This work is
to find out, by building a Chonk verifier that runs in the guest and measuring it.

## Goal

A Chonk verifier that runs inside the ZisK and SP1 guests, gives the same verdict as barretenberg
(bb) on real proofs, and has been measured: steps (ZisK) and cycles (SP1) per verification, where they
go, and what a proof of N verifications costs.

The verifier stops short of the TripleIPA check (below): it reduces the proof to a TripleIPA claim
and returns it, to be checked or accumulated later. Everything else in Chonk verification, the
pairing checks included, runs in the guest.

## Background: what Chonk verification is

Sources: `barretenberg/cpp/src/barretenberg/chonk/README.md` and `chonk_verifier.cpp` in this
repository; `src/chonk/verifier.rs` and `src/chonk/README.md` in bb-ref (below).

A Chonk proof has five segments, produced on one shared Fiat–Shamir transcript (Poseidon2 over the
BN254 scalar field), except the IPA segment, which has its own:

| Segment     | Fields (without public inputs) | What it proves                                                                                                              |
| ----------- | ------------------------------ | --------------------------------------------------------------------------------------------------------------------------- |
| hiding Oink | 48, plus the public inputs     | the hiding kernel's (MegaZK) commitments before sumcheck                                                                    |
| merge       | 41                             | the hiding kernel's elliptic-curve operations were appended to the op queue                                                 |
| ECCVM       | 556                            | the op queue's Grumpkin operations were computed correctly                                                                  |
| TripleIPA   | 70                             | the opening of the ECCVM's polynomials (Grumpkin, inner product argument)                                                   |
| joint       | 478                            | Translator Oink, then one 17-round sumcheck and one Shplemini/KZG opening for the hiding kernel and the Translator together |

The public inputs sit in the hiding Oink segment: the kernel's output (1,282 fields for a
private-only transaction, `PrivateToRollupKernelCircuitPublicInputs`; 2,785 for one with public
calls, `PrivateToPublicKernelCircuitPublicInputs`) plus 28 fields of `HidingKernelIO` (pairing points,
the kernel's return-data commitment, the op-queue table commitments). The lengths are in
`noir-projects/fnd/noir-protocol-circuits/crates/types/src/constants.nr` (`CHONK_*`).

Verification, in order (`ChonkVerifier::reduce_to_triple_ipa_opening` in bb, `chonk_verify` in bb-ref):

1. MegaZK Oink: read the hiding kernel's commitments and public inputs into the transcript; check
   the pairing points carried in `HidingKernelIO` (a pairing check).
2. Databus consistency: the kernel's calldata commitment equals `HidingKernelIO`'s return-data
   commitment.
3. Merge: reduce to a pairing check, and check it.
4. ECCVM: sumcheck over the ECCVM's relations, then Grumpkin multi-scalar multiplications that
   batch its commitments into the TripleIPA claim; also produces the Translator's inputs.
5. Joint: Translator Oink, the joint sumcheck (17 rounds; MegaZK's relations and the Translator's),
   and the joint Shplemini/KZG reduction: a BN254 G1 multi-scalar multiplication over a few hundred
   commitments, then a pairing check.
6. TripleIPA: a Grumpkin inner product argument whose verification includes a multi-scalar
   multiplication over the ECCVM's full size (2^16 points). **Out of scope**: the verifier returns the
   claim instead. In the rollup circuits too, these claims are carried up and checked once, in the
   root rollup.

The three pairing checks each compare two pairings against fixed G2 points ([1]₂ and [x]₂ of the
reference string); they can be combined into one batched check.

The verification key is the hiding kernel's MegaZK VK (3,808 bytes; 119 fields). In the rollup, it
must also be a member of the protocol's VK tree; that check is not part of this work.

## Current state

### The guest

- `avm-simulator-rs/` is a cargo workspace. Crates: `avm-sim-core` (the simulator), `avm-sim-crypto`
  (field, hashes, curves), `avm-sim-guest` (the guest's library: input decoding, batch simulation),
  `avm-sim-wire`, `avm-sim-cli`, `avm-sim-tests`, `avm-sim-guest-riscv`. `avm-sim-core`,
  `avm-sim-crypto` and `avm-sim-guest` are `#![no_std]` with `alloc`.
- The zkVM programs are separate cargo workspaces with their own lockfiles: `zisk/program` (ZisK
  1.4.0-alpha, `ziskos = "=1.4.0-alpha"` with default features off, toolchain `zisk`, rustc
  1.99.0-dev, target `riscv64ima-zisk-zkvm-elf`) and `sp1/program` (`sp1-zkvm = "=6.10.0"`, toolchain
  `succinct`, rustc 1.96.0-dev). The main workspace uses Rust 1.89.0.
- `avm-sim-crypto` already has, using the zkVMs' precompiles where they exist:
  - `Fr`, the BN254 scalar field: ZisK's `ARITH256_MOD` (a·b + c mod m), SP1's `UINT256_MUL`; field
    inverses come as advice from the host and are checked with one multiplication;
  - Poseidon2 over BN254 (hash and sponge), the transcript's hash;
  - SHA-256, Keccak, and Grumpkin points (affine add, for the AVM's EC addition opcode).
    It has no BN254 base field, no BN254 G1 or G2, and no pairing.
- Precompiles available, besides the ones above:
  - ZisK (`ziskos` syscalls): `bn254_curve_add`, `bn254_curve_dbl`, `bn254_complex_add/sub/mul`
    (Fp2), `arith384_mod`, BLS12-381 equivalents. `ziskos::zisklib` has `pairing_bn254`,
    `pairing_batch_bn254`, `pairing_check_safe_bn254` and `g1_msm` built on them; whether they are
    usable with `ziskos`'s default features off is not checked.
  - SP1 (`sp1-lib` 6.10.0): `syscall_bn254_add`, `syscall_bn254_double`, `syscall_bn254_fp_*`,
    `syscall_bn254_fp2_*`, `syscall_uint256_mulmod`. SP1's BN254 pairing usually comes from its
    patched crates (for example `substrate-bn`); not checked.
- Building and measuring: `scripts/zisk.sh` (`build`, `execute`, `prove`, `profile`) and
  `scripts/sp1.sh`. `zisk.sh profile` builds a copy of the guest with line tables and reports ZisK
  steps by function, by source line and by inlined function; see `avm-simulator-rs/zisk/README.md`.
  Use `--no-dma` for ZisK runs (fewer proof segments).
- The ZisK guest reads its input in frames (`ziskos::io::read_slice`): the number of transactions,
  then one encoded `GuestInput` per transaction. A verifier experiment needs either its own program
  or a new kind of input; the plan decides.
- Reference costs in ZisK today: one Poseidon2 permutation is about 10.6k steps and about 524
  `ARITH256_MOD` calls; a `transfer_in_public` simulated in a batch is about 0.31M steps; a ZisK main
  segment holds 16.8M steps, and each costs about 45 s of proving on 32 CPUs.

### Test vectors

The AVM inputs in the corpus carry no Chonk proofs. Real proofs come from barretenberg's pinned
client flows:

1. The flows are in `barretenberg/cpp/chonk-pinned-flows/<flow>/ivc-inputs.msgpack` (12 entries, 11
   flows; `barretenberg/cpp/scripts/chonk_inputs.sh download` if missing). Seven of them end with
   `private_kernel_reset_tail_to_public` (transactions with public calls), four with
   `private_kernel_reset_tail` (private-only).
2. Prove one with the local bb (`barretenberg/cpp/build/bin/bb`, built 2026-11-17 from this tree):
   `bb prove --scheme chonk --ivc_inputs_path <flow>/ivc-inputs.msgpack -o <dir>` writes
   `<dir>/proof` (the fields, 32 bytes each). For `ecdsar1+transfer_0_recursions+sponsored_fpc`:
   4.5 s, 170 MB, 80,096 bytes (2,503 fields).
3. The VK is the `vk` of the last entry (`hiding_kernel`) of the msgpack, a list of
   `{bytecode, witness, vk, functionName, kind}`. (`bb write_vk --scheme chonk` wants the hiding
   kernel's bytecode instead.)
4. `bb verify --scheme chonk -p <dir>/proof -k <vk>` checks it: 0.13 s natively, IPA included.

These proofs belong to the pinned app flows, not to the transactions of the AVM corpus. A matching
pair (a transaction's Chonk proof and its AVM inputs) would need an end-to-end run that captures
both; not needed for this work.

### bb-ref: an existing Rust verifier

https://github.com/charlielye/bb-ref is the Rust reimplementation of barretenberg by Aztec's CTO:
UltraHonk, Chonk (proving and verifying), Goblin (merge, ECCVM, Translator, IPA), the rollup
recursion and AVM proving. It is byte-exact against a pinned aztec-packages commit: VKs and proofs
equal bb's, and it rejects tampered proofs as bb does. About 42k lines against bb's 118k.

- Checked on 2026-11-19 (bb-ref `acae7e3`, 2026-11-15): built natively in the scratchpad with
  `cargo +1.91.1-x86_64-unknown-linux-gnu build --release --bin bb-ref` (1.5 min on 32 CPUs; the
  default Rust 1.89 fails, as `carrying_add` is unstable there). `bb-ref verify --scheme chonk -k
<vk> -p <proof>` verified the proof above, made by our bb (0.09 s, 17 MB), and rejected a copy with
  one bit flipped.
- Its pin is aztec-packages `1117683` (2026-10-21, branch `cl/bb-ref-conformance`, in this
  repository's history but not an ancestor of our HEAD). Between the pin and our HEAD (`bb4d6e6860`),
  nothing changed in bb's `relations`, `sumcheck`, `eccvm`, `translator_vm` or `goblin` directories;
  the other verifier-side differences are cosmetic.
- Dependencies: arkworks 0.6 (`ark-ff` with `parallel` and `asm`, `ark-ec` with `parallel`,
  `ark-bn254`, `ark-grumpkin`), `rayon`, `rmp-serde`, `serde`, `sha2`, `blake3`, `libc`, `num-bigint`,
  and `ipc-runtime` (C++ built by its build script, on non-wasm targets). It has hand-written field
  kernels for x86 and wasm. It builds for wasm, so x86 assembly is not required.
- The native verifier is `chonk_verify` in `src/chonk/verifier.rs`; its last step,
  `triple_ipa_verify`, is the part to leave out. The claim type is `TripleIpaClaim` in
  `src/goblin/ipa.rs`.
- The verify path, by module (line counts are whole files, which also hold proving code; the path
  itself is estimated at 8–9k lines):
  - `src/chonk/`: `verifier.rs` (241), `proof.rs` (192), `batched.rs` (377, the joint proof);
  - `src/goblin/`: `merge.rs` (218), `eccvm/verifier.rs` (192), `eccvm/mod.rs` (276),
    `eccvm/relations.rs` (980), `translator/mod.rs` (513), `translator/relations.rs` (822),
    `translator/proof.rs` (361), `ipa.rs` (570, claim types only);
  - `src/honk/`: `oink.rs` (157), `sumcheck.rs` (2,567, verifier part), `relations.rs` (859, MegaZK's
    relations), `flavor.rs` (829), `pcs.rs` (1,100, Shplemini and KZG verification);
  - `src/base/`: `field.rs`, `group.rs`, `transcript.rs`, `poseidon2.rs`, `poseidon2_params.rs`,
    `codec.rs`, `vk.rs`.

## Requirements

### Functional

1. **Verify a Chonk proof against a hiding kernel VK** in the guest, through steps 1–5 above,
   including the three pairing checks (separately or batched), and return the TripleIPA claim.
2. **Agree with bb**: accept the proofs of all 11 pinned flows with their VKs; reject each with a bit
   flipped in each of the five segments, with a public input changed, and with another flow's VK.
3. **Return what the rollup will need**: the verified public inputs (the kernel's output and
   `HidingKernelIO`), the VK's hash, and the TripleIPA claim.
4. **Run natively too**: the same code, on the host, in the workspace's test suite, against the test
   vectors.

### Platform

5. Builds for both guests (ZisK's and SP1's targets) and the host, in the guest's `no_std` + `alloc`
   setting: no threads, no host-specific assembly, deterministic.
6. Uses the guest's existing primitives where they exist (`avm-sim-crypto`'s `Fr`, Poseidon2,
   Grumpkin) and the zkVMs' precompiles for the BN254 base field, G1 and the pairing, in the final
   version. An unoptimized first version may use software arithmetic (arkworks or other).
7. Does not change the AVM simulation's results or costs: the existing guest tests and corpus must
   give the same results, and the AVM's step counts must not grow.

### Measurement

8. Steps in ZisK and cycles in SP1 per verification, for a private-only and a public flow, with a
   profile of where the steps go (`zisk.sh profile`).
9. The ZisK proof of one verification and of a batch of several (proof time, segments, memory), so
   the cost per transaction can be compared with the AVM simulation's.
10. The number of Poseidon2 permutations, BN254 G1 operations, Grumpkin operations and pairings per
    verification, to show what precompile work would pay off.

### Maintenance

11. Records which bb commit's Chonk format it matches, and has a way to regenerate the test vectors
    from the current bb (a script), so a format change in bb shows up as a failing test.

## Suggested milestones

The order matters more than the exact cut:

1. **Test vectors**: a script that proves the pinned flows with the local bb and extracts their VKs
   and tampered variants; where they are stored (generated on demand or committed) is the plan's
   choice.
2. **Native**: the verifier as a crate in `avm-simulator-rs`, matching bb on every vector, with no
   threads.
3. **In the guests, first number**: the same code in ZisK and SP1 with whatever arithmetic is
   quickest to get running; steps, cycles and a profile.
4. **Precompiles**: the guest's `Fr` and Poseidon2, the zkVMs' BN254 curve and pairing support,
   Grumpkin; then measure again, and prove one and several verifications in ZisK.

Later, and out of scope here: the TripleIPA check or its accumulation across transactions, the VK
tree membership check, and binding the verified public inputs to the rollup's tx base logic.

## Decisions for the plan

- **Extract, depend or rewrite**: copy bb-ref's verify path into the workspace and adapt it, depend
  on bb-ref (a fork or an upstream feature that builds only the verifier for a zkVM), or write a
  verifier on the guest's own types using bb-ref and bb as references. bb-ref's author (the CTO)
  should agree on the first two, and an upstream feature would let bb-ref's own process keep the
  verifier in step with bb.
- **Arithmetic**: keep arkworks' field and curve types (generic, `no_std`-capable, but software
  arithmetic in the guest) or move to the guest's `Fr` and precompile-backed types, and in which
  milestone.
- **Where it lives**: a new crate in the workspace, and whether the measurements use a separate
  guest program or a new kind of input to the existing one.
- **Pairings**: check the three separately, or batch them into one.
- **Library support**: whether `ziskos::zisklib`'s BN254 pairing and MSM work with the guest's
  `ziskos` configuration, and which pairing crate SP1 needs.

## How to work in this repository

These are the user's standing rules for this work:

- Heavy runs (proving, large emulations) use at most 32 CPUs and an enforced 50 GB memory limit:
  `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G ...`, or `zisk.sh`'s `--cpu-quota 32
--max-memory-gb 50`. Builds may run alongside a proof. Do not look into what else runs on the host.
- Guest builds take 3–4 minutes each: rebuild a zkVM guest only when the result is worth it.
- Do not rebuild ZisK itself, and do not run ZisK's aggregation mode unless asked.
- Third-party code (bb-ref) is cloned and built in the session's scratchpad, not in the repository.
- Commit locally with conventional commits (`feat(avm-sim-rs): ...`), one change per commit; never
  push, never amend, never `git add labs`, no Co-Authored-By trailer. Plan, design and report
  documents like this one stay untracked.
- Follow the root `CLAUDE.md` (comments, jargon) and `barretenberg/CLAUDE.md` if touching bb. No
  subagents or workflows unless the user asks.

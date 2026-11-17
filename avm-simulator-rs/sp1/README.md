# avm-simulator-rs/sp1

The AVM simulator's generic guest (`avm-sim-guest`) as an [SP1](https://github.com/succinctlabs/sp1)
program, and the host tooling that executes and proves it.

**The guest is unconstrained**, like the simulator it wraps: it trusts its hints and performs no
Merkle, hashing or derivation checks. A proof of its execution only shows that the outputs follow
from whatever the hints claim.

## Layout

| Directory | Contents |
|---|---|
| `program/` | The guest: `avm-sim-sp1-program`, built for `riscv64im-succinct-zkvm-elf` |
| `script/` | The host tool (planned) |

Each is a standalone cargo workspace with its own `Cargo.lock`. The main workspace excludes `sp1/`:
the SP1 SDK needs a newer Rust than the main workspace is pinned to, and its dependencies would
otherwise enter the main build graph and the feature guard of `scripts/check_embedded.sh`. The
simulator crates are path dependencies and need no change for SP1.

## Toolchain

SP1 6.10.0, all crates pinned with `=6.10.0`. Install it without editing the shell profile:

```bash
mkdir -p ~/.sp1/bin
curl -sSfL https://raw.githubusercontent.com/succinctlabs/sp1/main/sp1up/sp1up -o ~/.sp1/bin/sp1up
chmod +x ~/.sp1/bin/sp1up
~/.sp1/bin/sp1up --version v6.10.0
```

This installs `cargo-prove` in `~/.sp1/bin` and SP1's Rust toolchain in `~/.sp1/toolchains`, linked
in rustup as `succinct`. The official installer (`curl -L https://sp1up.succinct.xyz | bash`) does
the same and also adds `~/.sp1/bin` to `PATH` in the shell profile.

| Toolchain | Version | Used for |
|---|---|---|
| `succinct` (`rustc +succinct --version`) | `rustc 1.96.0-dev`, LLVM 22.1.2 | the guest, target `riscv64im-succinct-zkvm-elf` |
| `1.91.1` (`rust-toolchain.toml`) | `rustc 1.91.1 (ed61e7d7e 2025-11-07)` | the host tool |

The guest target is 64-bit RISC-V with no compressed instructions and no atomics (`rv64im`), the
simulator's primary target. The guest crate is a `std` crate (SP1's `std` for that target); the
simulator crates it depends on stay `no_std`.

## Building the guest alone

```bash
cd program && ~/.sp1/bin/cargo-prove prove build --locked
```

writes `program/target/elf-compilation/riscv64im-succinct-zkvm-elf/release/avm-sim-sp1-program`.

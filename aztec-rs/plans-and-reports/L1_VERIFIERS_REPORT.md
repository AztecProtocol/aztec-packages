# Real verifiers on L1 for the epoch program, SP1 and ZisK: report

Results of `L1_VERIFIERS_PLAN.md`, 2026-11-21. The conclusion comes first, then each zkVM's
contracts, keys and costs, what is and is not shown without a proof of the epoch program, the
tests, the decisions taken while the user was away, and what the proving of the plan's section 9
needs.

## Status

| Milestone | State |
| --- | --- |
| 1. The third-party contracts | done; both compile unedited with the pinned solc; SP1's `VERIFIER_HASH()` is the installed SP1's, ZisK's verifier is the installed release's |
| 2. The adapters, on the sample proofs | done; 25 tests; both verifiers accept their vendor's sample through the adapter's code path, and ZisK's through `verify` itself |
| 3. The program's keys and public values | done; `sp1.sh vkey --program epoch`, `zisk.sh vkey`, `gen_epoch_program_keys.sh [--check]`, `epoch_program_keys.json`, 6 tests |
| 4. Report | this file |

Head before: `3b30ddde63`; head after: `9e746443d0`. All commits are local, on `fc/avm-sim-rs`, none pushed:

| Commit | |
| --- | --- |
| `3901169c25` | chore(l1-contracts): SP1's PLONK verifier v6.1.0 as third-party source, and v6.0.0 as a test dependency |
| `df777b1ecf` | chore(l1-contracts): ZisK's Blake3 pilfflonk verifier as third-party source |
| `95dc1a388e` | feat(l1-contracts): the SP1 PLONK and ZisK pilfflonk adapters of IVerifier for the epoch program, tested on the vendors' sample proofs |
| `aeac86f2fd` | feat(avm-sim-rs): the commands for the epoch program's keys and public values in SP1 and ZisK, and the script that records them for L1 |
| `9e746443d0` | test(l1-contracts): the epoch program's keys file and the tests of the adapters' encoding |

## Conclusion

- **L1 has a verifier contract and an adapter for each zkVM.** `Sp1PlonkEpochVerifier` and
  `ZiskEpochVerifier` (`l1-contracts/src/core/verifiers/`) implement `IVerifier`. Each takes the
  digest as its only public input, builds the public values the epoch guest commits from it, pins
  the program's key, and returns `false` when the zkVM's verifier rejects. Deployments, the deploy
  scripts and the node are unchanged; nothing deploys them yet.
- **Both real verifiers accept a real proof through the adapter's code.**
  - ZisK: the release's sample pilfflonk proof (of another program) passes through
    `ZiskEpochVerifier.verify` itself, because that program's one 32-bit output has the layout of
    a digest's public values. The public input the adapter computes equals the one ZisK's
    (AGPL, not copied) wrapper computes.
  - SP1: the only published PLONK sample is for SP1's `v6.0.0` verifier. The adapter, over that
    verifier, accepts it. The `v6.1.0` verifier, the one of this repository's SP1, has not
    accepted any proof here: it rejects the sample at its version check, as it must.
- **The epoch program's keys are derived and recorded without proving**, in
  `l1-contracts/test/fixtures/epoch_program_keys.json`:

  | | Value | Derived by |
  | --- | --- | --- |
  | SP1 `programVKey` | `0x0010191a50fa713800667df5b38b9c88d8f5bd04a3bdb91c5777d710e5e50b4d` | `vk.bytes32()` of SP1 6.10.0's setup of the default build's ELF; the light node and the CPU prover agree |
  | ZisK `programVK` | `0x68c327de68a97daa65c5f794b735615d1d1bcae959017c5af025191d9ba911e4` | the ROM's Merkle root from ZisK's ROM setup of the default build's ELF, four words big-endian |
  | ZisK `rootCVadcopFinal` | `0xedf3a1f810d95764e99c0db7affc52918f3bbc7444f222891d1675897a63cb2d` | the installed proving key's `vadcop_final` verkey; equals the sample's and the release's |
  | digest | `0xf052864e34da8e1c970675ae8e1ef0e3f2c568de6dee96565ac138fc2641da22` | both guests commit it on `testdata/epoch`; L1's digest of `epoch_program.json` |

- **Each adapter encodes the digest as its guest commits it.** SP1's guest commits exactly the 32
  bytes. ZisK's emulator puts them in the first 8 of 64 outputs, 4 bytes each, and the verifier
  contract takes each output as 8 little-endian bytes; the adapter builds exactly those 512 bytes.
  With stand-in verifiers that accept only the guest's values, `verify(proof, [digest])` passes
  through both adapters with the recorded keys.
- **Gas** (execution of the verification call, in Foundry; calldata at 16 gas per non-zero byte
  and 4 per zero byte):

  | | Proof | Verification | Proof calldata | Total |
  | --- | --- | --- | --- | --- |
  | SP1 PLONK (`v6.0.0` sample; `v6.1.0` has the same generated code) | 964 bytes | 295,629 | 14,608 | about 310 k |
  | ZisK pilfflonk (release sample, through `verify`) | 6,752 bytes | 276,860 | 107,600 | about 384 k |

## SP1

### The contracts

From `succinctlabs/sp1-contracts`, tag `v6.1.0` (commit `2ac5ecbbe473`), unedited:

| In the tree | In the repository | Licence |
| --- | --- | --- |
| `src/vendor/sp1/ISP1Verifier.sol` | `contracts/src/ISP1Verifier.sol` | MIT |
| `src/vendor/sp1/v6.1.0/SP1VerifierPlonk.sol` | `contracts/src/v6.1.0/SP1VerifierPlonk.sol` | MIT |
| `src/vendor/sp1/v6.1.0/PlonkVerifier.sol` | `contracts/src/v6.1.0/PlonkVerifier.sol` | Apache-2.0 (gnark, Consensys) |
| `test/vendor/sp1/v6.0.0/SP1VerifierPlonk.sol`, `PlonkVerifier.sol` | `contracts/src/v6.0.0/` | MIT, Apache-2.0 |
| `test/vendor/sp1/ISP1Verifier.sol` | `contracts/src/ISP1Verifier.sol` | MIT; a second copy, which `v6.0.0/SP1VerifierPlonk.sol` imports from its parent directory |

- The repository has no licence file; each file's SPDX header is its licence.
- Tag `v6.1.1` differs from `v6.1.0` only in `v6.1.0/Groth16Verifier.sol`, which is not taken.
- **Version match, checked:** `VERIFIER_HASH()` =
  `0x5a093a2fcb46394f5cadfe55c44d4d572fad9cec7aeb38026b0278322ef07fac` = SHA-256 of
  `vk-artifacts/plonk_vk.bin` in the `sp1-verifier` 6.10.0 crate; `VK_ROOT()` =
  `0x002f850e…5352` = that crate's `VK_ROOT_BYTES`. `gen_epoch_program_keys.sh` repeats the first
  check on every run.
- **`v6.0.0` against `v6.1.0`, compared in full:** the two `PlonkVerifier.sol` differ only in the
  verifying key's constants; the generated code is identical. The two `SP1VerifierPlonk.sol` differ
  in the version string, `VERIFIER_HASH()`, `VK_ROOT()` and where the exit code and root checks
  sit, not in what they check.
- **Size:** `SP1Verifier` 9,916 bytes of runtime code; the adapter 876.
- **The sample proof:** `sp1-project-template`'s `contracts/src/fixtures/plonk-fixture.json`
  (commit `d1b0924587ef`, MIT, `LICENSE-MIT`), committed unedited as
  `test/vendor/sp1/plonk-fixture.json`. `sp1-contracts`' `SP1VerifierPlonkV6.t.sol` holds the same
  proof. It is a proof of the template's Fibonacci program: program key `0x004a55ed…3090`, 96 bytes
  of public values, 964 bytes of proof (selector `0xbb1a6f29`, exit code, recursion root, nonce,
  868 bytes of PLONK proof).

### Trusted setup

PLONK over BN254 with the Aztec Ignition SRS, which is universal: no ceremony per SP1 version.

### How L1 identifies the program, and what changes the key

- `Sp1PlonkEpochVerifier(sp1Verifier, programVKey)`. The SP1 verifier contract fixes SP1's
  version (its PLONK verifying key and its recursion keys' root); `programVKey` fixes the program.
- `programVKey` is `vk.bytes32()` of `setup(ELF)`. It changes with any change of the guest's ELF
  (its code, the simulator crates, features, the toolchain, LTO) and with SP1's version.
- `sp1.sh vkey --program epoch --epoch testdata/epoch` derives it from the ELF the host tool embeds
  (the default build, fat LTO; ELF SHA-256 `eb3f6322…4d36`). It runs `setup` in SP1's light node and
  in the CPU prover, whose setup `prove` uses, and fails if they differ; they agree. 33 s, 7.3 GB at
  peak (the CPU prover's creation). No artifact was downloaded (`~/.sp1` unchanged).

### Gas, on the sample

| Call | Execution gas |
| --- | --- |
| adapter, the sample's public values, accepted | 295,629 |
| `SP1Verifier.verifyProof` alone | 291,303 |
| adapter `verify` with a digest, on the sample proof (rejected at the final pairing check) | 293,064 |
| a changed selector, exit code or recursion root | 4,069 to 5,454 |
| a changed nonce, or byte 532 of the proof bytes | 293,140 |
| a changed byte 100 or 963 of the proof bytes | **all the gas forwarded**: 16,253,511 of a 16,777,216-gas call |

- Calldata: the proof is 964 bytes, 14,608 gas (EIP-7623 floor 36,520); the whole `verify` call
  1,156 bytes, 15,880 gas.
- **Some invalid proofs burn the gas.** gnark's verifier calls the BN254 precompiles with all its
  gas, and a precompile given a point off the curve fails and consumes it; that is most likely
  what happens at bytes 100 and 963 (not traced further). The adapter still returns `false` with the 1/64 it
  kept, so `submitEpochRootProof` reverts with its own error, but the submitter pays for nearly the
  whole transaction. The test runs this at EIP-7825's transaction gas limit.

## ZisK

### The contract

- `src/vendor/zisk/blake3/PilfflonkVerifier.sol`, from `0xPolygonHermez/zisk` tag `v1.4.0-alpha`
  (commit `64a1f1664184`), unedited. Licence `MIT OR Apache-2.0`, the repository's.
- **It is the installed release's, checked:** the tag's commit is the installed `cargo-zisk`'s
  (`64a1f16`); the contract's pilfflonk key digest, `0xe9eb2c78…dd3a`, is
  `PILFFLONK_VKEY_DIGEST_BLAKE3` of the `zisk-verifier` 1.4.0-alpha crate the guest resolves
  (`gen_epoch_program_keys.sh` checks it on every run); the installed proving key is the Blake3
  family (`pilout.globalInfo.json`: `"hash": "blake3"`).
- `ZiskVerifier.sol` (AGPL-3.0) was not copied. It was compiled in the scratchpad only, to compare
  public inputs and gas.
- **Size:** `PilfflonkVerifier` 22,039 bytes of runtime code, 2,537 under the limit; the adapter
  1,670.
- **The sample proof:** `zisk-contracts/test/blake3_pilfflonk.bin` of the tag (520,754 bytes,
  SHA-256 `002e1c53…ad8b`), exported with the installed `cargo-zisk-dev export-solidity-calldata`
  and committed as `test/vendor/zisk/blake3_pilfflonk.json` (14,753 bytes). Its program key is
  `0xed39a4bf…bb0b`, which is `verifier/tests/fixtures/blake3_program_vk.json` of the tag; its
  aggregation key is the release's. Its program commits one output, `0x0002e964`.

### Trusted setup

pilfflonk over BN254 with a powers-of-tau file: universal, no ceremony per ZisK version. The STARK
layers below it need no setup.

### How L1 identifies the program, and what changes the keys

- `ZiskEpochVerifier(pilfflonkVerifier, programVK, rootCVadcopFinal)`. The verifier contract fixes
  the release's SNARK key; the two keys are immutables of the adapter, never read from a proof, as
  ZisK's documentation requires.
- The one public input is `uint256(sha256(programVK ‖ publicValues ‖ rootCVadcopFinal)) mod r`.
  The adapter's equals `ZiskVerifier.hashPublicValues` on the sample and on a digest's public
  values (scratchpad).
- **`programVK`** is the Merkle root of the program's ROM, which ZisK's ROM setup computes from the
  ELF and the proving key's hash family; `cargo-zisk prove` runs the same setup first and puts the
  root in the proof's publics, and `export-solidity-calldata` writes those four 64-bit words
  big-endian. The setup's `.verkey.bin` holds them little-endian. It changes with any change of the
  ELF, of the release's ROM layout (`PILOUT_HASH`), and of the hash family. The default build (DMA,
  dlmalloc, fat LTO) was used; a `--no-dma` or thin-LTO ELF has another key.
- **How sure the derivation is:**
  - it is the function `prove` calls (`rom_merkle_setup`), and ZisK's own release tooling checks a
    proof's key against that function's result for its ELF (`release_artifacts.rs`);
  - an aggregated ZisK proof made earlier in this tree (`target/zisk-work/no-dma/proof`, 19
    November) commits exactly the verkey ZisK cached under its ELF's hash;
  - the byte order is ZisK's export's, which reproduces the sample's `programVK` from the tag's
    `blake3_program_vk.json`.
- **`rootCVadcopFinal`** is the `vadcop_final` verkey of the installed proving key, the key a leaf
  proof is wrapped under (an aggregate of several proofs is wrapped under its recurser's key
  instead; a compressed proof cannot be wrapped). It equals the sample's, `ZiskVerifier`'s
  constant and `VADCOP_FINAL_VK_BLAKE3` of the release. It changes with the release.
- `zisk.sh vkey --program epoch --epoch testdata/epoch` runs `cargo-zisk-dev program-setup -o`
  into the work directory, not ZisK's cache (`~/.zisk/cache` unchanged), reads the verkey, and
  removes the directory. 15 s, 2.2 GB. ELF: `epoch-default.elf`, blake3 `ce432139…47f4`.

### Gas, on the sample

| Call | Execution gas |
| --- | --- |
| adapter `verify`, with the digest whose public values are the sample's, accepted | 276,860 |
| adapter, the sample's public values, accepted | 275,634 |
| `PilfflonkVerifier.verifyProof` alone | 266,942 |
| building the public values from a digest (an external call to the harness) | 4,451 |
| ZisK's `ZiskVerifier.verifySnarkProof`, for comparison (scratchpad) | 305,327 |
| a wrong public input (rejected early: the proof's inverses no longer match) | about 25,000 |

- Calldata: the proof is 6,752 bytes, 107,600 gas (EIP-7623 floor 269,000); the whole `verify`
  call 6,916 bytes, 108,412 gas. `verifySnarkProof`'s call is 7,460 bytes, as the plan measured,
  because it also carries the 512 bytes of public values.
- The adapter passes the proof to the verifier as it came (selector, the 211 words, the input) with
  a static call, without decoding it into `bytes32[211]` and encoding it again.

## What a deployment must do to use either verifier

Deploy the zkVM's verifier contract and one adapter, and pass the adapter to the rollup's
constructor as `EPOCH_PROOF_VERIFIER`. In `script/deploy/DeployRollupLib.sol`, `_deployVerifier`
would return one of:

```solidity
new Sp1PlonkEpochVerifier(ISP1Verifier(address(new SP1Verifier())), PROGRAM_VKEY);
new ZiskEpochVerifier(IPilfflonkVerifier(address(new PilfflonkVerifier())), PROGRAM_VK, ROOT_C_VADCOP_FINAL);
```

with the keys of `test/fixtures/epoch_program_keys.json`, regenerated by
`avm-simulator-rs/scripts/gen_epoch_program_keys.sh` for the build that will be proven. There is no
on-chain switch. The prover must then submit the zkVM's proof bytes: SP1's
`SP1ProofWithPublicValues::bytes()`, or ZisK's `proofBytes` from `export-solidity-calldata`.

Note: the deploy scripts' real-verifier branch (`REAL_VERIFIER`, true by default) still deploys the
old root rollup's `HonkVerifier`, which since `L1_PLAN.md` cannot verify `verify(proof, [digest])`.
Deployments that run the node use `REAL_VERIFIER=false`, the mock; nothing was changed there, as
the plan says.

## What is and is not shown without a proof of the epoch program

**SP1:**
- Shown:
  - the `v6.1.0` contract is the one SP1 6.10.0 proves for (its verifying key's hash and recursion
    root are the crate's);
  - the adapter's code accepts a real SP1 PLONK proof (`v6.0.0`, whose generated verifier differs
    from `v6.1.0`'s only in its key) and gives `false` for a changed proof, changed public values,
    another program key, another length, another number of inputs;
  - the epoch guest commits exactly the 32 digest bytes, which is what the adapter passes;
  - the program key is what SP1's setup gives for the ELF the host embeds, in two
    implementations.
- Not shown:
  - **SP1's `v6.1.0` contract has not accepted any proof in this tree.** It only rejected the
    `v6.0.0` sample, at its selector check, which shows the version check and nothing else;
  - that a PLONK proof of the epoch program verifies under `0x0010191a…0b4d`;
  - that SP1's PLONK wrap of this program runs within the machine's limits.

**ZisK:**
- Shown:
  - the contract is the installed release's, and it accepts the release's sample through the
    adapter's `verify` itself;
  - the adapter's public input is ZisK's wrapper's; a changed proof, changed public values, another
    program key, another aggregation key, another length or number of inputs give `false`;
  - the epoch guest's outputs in the emulator are the digest's bytes then zeros, and the 512 bytes
    the adapter builds from the digest are those outputs as the verifier takes them;
  - `rootCVadcopFinal` is the release's; the program key is derived by the function `prove` uses,
    and in the byte order of ZisK's export.
- Not shown:
  - that a pilfflonk proof of the epoch program verifies under `0x68c327de…11e4`;
  - that a real proof's exported public values lay out the outputs as the emulator writes them.
    ZisK's own test (`hash_solidity_is_the_on_chain_public_input`) and the sample's single output
    agree with the layout used, but only a proof of this program shows it;
  - that ZisK's aggregation and pilfflonk wrap of this program run within the machine's limits.

## Tests

### L1 (`forge test`)

| State | Suites | Passed | Failed | Skipped |
| --- | --- | --- | --- | --- |
| Baseline (`3b30ddde63`) | 235 | 1443 | 0 | 9 |
| After commits 1 and 2 | 235 | 1443 | 0 | 9 |
| After commit 3 | 237 | 1468 | 0 | 9 |
| After commit 5 (final) | 238 | 1474 | 0 | 9 |

- **`test/verifiers/sp1PlonkEpochVerifier.t.sol`, 10 tests:** the sample is for `v6.0.0` and that
  verifier accepts it; the adapter accepts it; rejects it with one byte changed at 7 positions
  (selector, exit code, root, nonce, PLONK proof's first, middle and last bytes) at a transaction's
  gas limit, with each of the 96 public values bytes changed, and under another program key;
  `v6.1.0` reverts with `WrongVerifierSelector(0xbb1a6f29, 0x5a093a2f)` and its adapter gives
  `false`; 0 or 2 inputs; `verify` with digests gives `false`; 7 other lengths; gas.
- **`test/verifiers/ziskEpochVerifier.t.sol`, 15 tests:** the sample's shape and the selector of
  our `IPilfflonkVerifier` against the vendor's; the public input is `ZiskVerifier`'s
  (`0x0ba0cd9e…3462`); the verifier accepts the sample directly and rejects input + 1; the adapter
  accepts it, and `verify` accepts it with the digest of its public values; rejects it with a proof
  byte changed (5 positions), a public values byte changed (5, including the zero half of an
  output), another program key, another aggregation key, a digest with its first or last bit
  changed, another digest; 0 or 2 inputs; 6 other lengths; a verifier address without code; the
  public values of any digest (fuzzed, against a byte-by-byte construction); gas.
- **`test/verifiers/epochProgramKeys.t.sol`, 6 tests on `epoch_program_keys.json`:** the digest is
  L1's digest of `epoch_program.json`'s values and its digest; SP1's public values are the digest;
  the SP1 adapter passes them, with the key, to a stand-in verifier that accepts only them; ZisK's
  public values of the digest are the guest's; the ZisK adapter gives a stand-in pilfflonk verifier
  exactly `sha256(programVK ‖ the guest's values ‖ rootC) mod r`; the aggregation key is the
  sample's release's.
- **Red, then green:** with the 4 bytes of each output put in the high half of its 8 bytes (big
  endian), 5 tests fail: both keys-file encoding tests, the fuzzed layout, `verify` on the sample
  and the gas test. Restored, all pass. The keys tests passed on their first run.
- **`--check`:** `gen_epoch_program_keys.sh --check` passes; with one nibble of `programVK`
  changed in the file it fails and prints the difference.
- **Checks of `l1-contracts/bootstrap.sh`:** `forge fmt --check` passes; solhint 0 errors, 17
  warnings with the tree's solhint 5.1.0 and 2,098 with the global 6.2.5, the same as at baseline;
  `forge build`'s lint shows the one warning it showed at baseline; `check_contract_sizes.sh` passes
  with the same two warnings (`ValidatorOperationsExtLib`, `Rollup`).
- **Not run:** `bootstrap.sh`'s other two L1 test commands, the `MerkleCheck` suite with `--ffi`
  and `scripts/test_rollup_upgrade.sh`; neither involves the verifiers, and the deploy scripts did
  not change.
- **Coverage fails at baseline,** before this work: `forge coverage` under the coverage profile
  stops on "Stack too deep" while compiling, with or without the vendor files (the full run, and
  one narrowed to `epochProgram.t.sol`). The vendor files compile with the optimizer off on their
  own. Coverage excludes `vendor` now, but whether it measures the adapters could not be seen.

### `avm-simulator-rs`

- Baseline and after: `sp1.sh check` passes (AVM guest 1,497,456 cycles), `zisk.sh check` passes
  (636,876 steps, fat build).
- After: `cargo fmt --check` and `cargo clippy --locked --all-targets` with `-Dwarnings` are clean;
  `avm-sim-zisk`'s tests pass (3, one new: the public values' layout).
- The epoch program in ZisK's emulator, default fat build with DMA, on `testdata/epoch` (10
  transactions): 25,200,014 steps, its outputs equal to the native digest.

## Builds and runs

- **Guest builds:** one new, ZisK's epoch program, default variant (2 min 46 s), which did not
  exist. The baseline `zisk.sh check` rebuilt the AVM guest's default variant, which was stale
  (3 min 21 s); `sp1.sh check` relinked SP1's four programs (same sizes; the epoch ELF's hash did
  not change afterwards). Nothing else was rebuilt.
- **No proving, aggregation or wrapping; no download into ZisK or SP1.** `~/.zisk/cache` and
  `~/.sp1` are unchanged. ZisK's ROM setup ran in the work directory.
- **Downloaded into the scratchpad only:** `sp1-contracts` and `sp1-project-template` (clones), and
  a sparse checkout of ZisK at `v1.4.0-alpha`. No script from them was run.

## Decisions taken in the user's absence

| Decision | Why |
| --- | --- |
| SP1's files from tag `v6.1.0`, not the newer `v6.1.1` | the version named in the plan; the files taken are identical in both |
| `src/vendor/{sp1,zisk}` and `test/vendor/{sp1,zisk}`, a README each, excluded by `[fmt] ignore`, `[lint] ignore`, `.solhintignore` and the coverage regex of `bootstrap.sh` | the plan's suggestion; `src/**` is linted and formatted otherwise |
| A second copy of `ISP1Verifier.sol` under `test/vendor/sp1` | the unedited `v6.0.0` file imports it from its parent directory |
| The sample proofs committed under `test/vendor`, ZisK's as its exported JSON (14.7 KB), not the 520 KB `.bin` | both licences allow it; the JSON is what the tests read |
| Our own `IPilfflonkVerifier` interface, its selector tested against the vendor's | ZisK's interface file is AGPL |
| The ZisK adapter calls the verifier with a static call on `selector ‖ proof ‖ input` | the ABI encoding of the arguments is exactly that; it avoids decoding and re-encoding 211 words |
| `false`, not a revert, also for a wrong length, a wrong number of inputs and a verifier address without code | one error in `EpochProofLib` for any invalid proof, as the plan decided |
| ZisK's program key from `cargo-zisk-dev program-setup -o <work dir>` (a hidden flag), accepting its later failure when the key was written | it keeps ZisK's cache untouched; the failure is in building the assembly emulator, which needs libgmp to link and which the key does not depend on |
| SP1's key computed by the light node and the CPU prover, required equal | the CPU prover's setup is the one `prove` uses; the light node is cheaper |
| Keys from the default (fat, DMA) builds | the plan; a real proof would be of the default build |
| One keys file, assembled by the script with `jq` from each command's JSON; the script also checks the vendored contracts against the installed zkVMs and the digest against `epoch_program.json` | one file for the tests; a zkVM upgrade then fails the check for the contract as well as the keys |
| `epochProgram.t.sol`'s fixture structs, loader and output builder moved to `EpochProgramFixtureBase.sol` | the keys test needs L1's digest of the same fixture; no copy of that code |
| `test/fixtures/` and `test/vendor/` added to `l1-contracts/.rebuild_patterns` | the new tests read JSON there; a change to it alone would otherwise not rerun them in CI (the existing fixtures had the same gap) |
| Commit 5 holds the keys file with its tests; commit 4 the commands | the plan's order; commit 4's script writes the file commit 5 adds |

## Vendors' contracts and tools that did not behave as documented

- **`cargo-zisk-dev program-setup` exits with an error** on this host after writing the program's
  key: its assembly emulator does not link without `libgmp-dev` (`-lgmp`, `-lgmpxx`). ZisK's
  prerequisites list OpenMPI and libclang, not gmp. Proving with the default Rust emulator does not
  need it; `--asm` would.
- **SP1's PLONK verifier consumes all the gas forwarded** for some changed proof bytes, most
  likely a point off the curve (above). SP1's documentation gives only the cost of an accepted proof.
- **ZisK's sample is accepted by `verify` with a digest.** Not a fault: a program that commits one
  32-bit output has the public values of the digest whose first 4 bytes are that output. It is
  worth knowing that the public values do not record how many bytes were committed.
- **Measured against the plan's figures:** `verifySnarkProof` used 305,327 gas, not about 312 k;
  its calldata is 7,460 bytes, as the plan said.
- Foundry 1.8.5 reports `vm.lastCallGas` as deprecated in favour of `lastFrameGas`, which the
  tree's `forge-std` does not have; existing tests use `lastCallGas` too.

## What the proving of section 9 needs, as far as learned

- **SP1 PLONK:**
  - `client.prove(&pk, stdin).plonk().run()`; `sp1.sh prove` has `core` and `compressed` modes
    only, so a `plonk` mode is needed, and `proof.bytes()` gives the bytes L1 takes.
  - The PLONK circuit's artifacts are downloaded on first use from
    `https://sp1-circuits.s3-us-east-2.amazonaws.com` into `~/.sp1/circuits`; gnark runs in Docker
    unless `sp1-sdk` is built with `native-gnark`.
  - About 60 GB of memory for the wrap (SP1's documentation), over the 50 GB limit.
- **ZisK pilfflonk:**
  - an aggregated, uncompressed proof (`zisk.sh prove --aggregate`, `vadcop_final`), then
    `cargo-zisk wrap -p <proof> --pilfflonk -w <SNARK key>` (or `cargo-zisk prove --pilfflonk`),
    then `cargo-zisk-dev export-solidity-calldata`;
  - the SNARK proving key, `ziskup setup_snark` (4.67 GB download, 6.3 GB on disk; every `ziskup`
    run removes it);
  - above 60 GB of memory for the wrap on CPU (ZisK's notes); aggregation alone took 47 GB and
    700 s on the minimal fixture (`RUNPOD_DEPLOY.md`, `ZISK_REPORT.md`).
- For both, the keys are already known: a proof's own key equal to the file's would confirm the
  derivation, and its acceptance by the adapter the whole chain.

## Risks, as they stand

- **A wrong program key shows nowhere until a proof exists.** Both are derived as the zkVMs' own
  `prove` derives them, and ZisK's was matched against an earlier real ZisK proof's publics.
- **SP1's `v6.1.0` contract is untested with a valid proof.** Its generated verifier differs from
  `v6.0.0`'s only in the key constants, compared line by line.
- **ZisK's public values layout** is checked against the emulator, ZisK's export code and test, not
  a proof of this program.
- **The keys file goes stale** with any change of the epoch program, its dependencies, its build or
  a zkVM's version. `gen_epoch_program_keys.sh --check` shows it; it is not run by CI, since it
  needs both zkVMs installed.
- **Some invalid SP1 proofs are expensive to submit**: the verifier consumes the gas forwarded to
  it; only the submitter pays.

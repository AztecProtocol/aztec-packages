# Real verifiers on L1 for the epoch program, SP1 and ZisK: plan

A plan for an agent that has not seen the discussion behind it. Sections 1 to 4 give the context,
section 5 the design, section 7 the work. When you finish, write `L1_VERIFIERS_REPORT.md` at the
repository root, in the form of `BLOBS_REPORT.md`.

## Contents

1. Where we are
2. The objective
3. Background
4. What changes, and what does not
5. The design
6. Decisions
7. What to do now
8. Order of commits
9. What is done later
10. Risks
11. How to work in this repository

## 1. Where we are

The rollup is being rebuilt around a zkVM guest, the **epoch program**
(`avm-simulator-rs/crates/avm-sim-epoch`). It runs in two zkVMs, SP1 and ZisK, from the same code
(`avm-simulator-rs/sp1`, `avm-simulator-rs/zisk`). In both, the guest commits one value as its
public output: the Keccak-256 of the program's output (`output.rs`), 32 bytes.

`L1_PLAN.md` made L1 check that value. After it, `EpochProofLib.submitEpochRootProof` rebuilds
the program's output from L1's storage and the call's arguments, hashes it, and calls
`epochProofVerifier.verify(proof, [digest])`. The verifier is `MockVerifier`, which accepts
everything. Read `L1_PLAN.md` and `L1_REPORT.md` before you start.

So L1 computes the right digest, and nothing checks a proof of it. This plan adds the contracts
that do, for both zkVMs, and tests them as far as that goes without proving anything.

## 2. The objective

1. `l1-contracts` holds two contracts that implement `IVerifier` for the epoch program: one
   verifies an SP1 PLONK proof, the other a ZisK pilfflonk proof. Each pins the program it
   accepts.
2. Each zkVM's verifier contract is shown to accept a valid proof in our tree, with a sample
   proof its vendor publishes, and its gas is measured.
3. The epoch program's key in each zkVM is derived without proving and recorded, and a test
   shows that each adapter encodes the digest as that zkVM's guest commits it.

**Nothing is proven in this plan.** No proof of the epoch program is made. Deployments and the
node keep the mock verifier. Which real verifier a prototype deployment uses is chosen by
changing which contract the deploy script or a test imports; there is no on-chain switch.

## 3. Background

### Why these two proof kinds

The user's condition is that no trusted setup ceremony is needed per version of the zkVM.

- **SP1:** Groth16 needs a circuit-specific ceremony, so it is out. PLONK uses the Aztec Ignition
  setup, which is universal.
- **ZisK:** its default final SNARK, pilfflonk, takes only a powers-of-tau file. ZisK's PLONK is
  an advanced option with no bundled keys or contracts, so pilfflonk is used.

### SP1 PLONK

Versions: `sp1-zkvm`, `sp1-sdk` 6.10.0 (`avm-simulator-rs/sp1/*/Cargo.toml`).

- **Pipeline:** one STARK per shard (core), recursion into one constant-size proof (compressed),
  a shrink and a wrap step, then a PLONK proof made with gnark. `client.prove(&pk, stdin)
  .plonk().run()` in the SDK runs all of it. gnark runs in Docker unless `sp1-sdk` is built with
  its native gnark feature; the PLONK circuit's artifacts are downloaded on first use.
- **Documented cost:** about 60 GB of memory for the PLONK wrap step; a proof of about 868 bytes;
  about 300k gas. No timing with stated hardware exists in SP1's documentation.
- **Contracts:** `https://github.com/succinctlabs/sp1-contracts`, directory
  `contracts/src/v6.1.0/`: `SP1VerifierPlonk.sol` and the generated `PlonkVerifier.sol`, with
  `ISP1Verifier.sol` one level up. MIT licence.
- **Version match, checked:** the SHA-256 of `plonk_vk.bin` in the installed `sp1-verifier`
  6.10.0 crate (`vk-artifacts/`) is `0x5a093a2f…7fac`, and `SP1VerifierPlonk.sol` of `v6.1.0`
  reports `VERIFIER_HASH() = 0x5a093a2f…`. So proofs from 6.10.0 target that contract. Check the
  full hash when you take the file.
- **Interface:**
  `verifyProof(bytes32 programVKey, bytes calldata publicValues, bytes calldata proofBytes)`,
  `view`, reverts on failure.
  - `programVKey` identifies the guest: `vk.bytes32()` of `client.setup(ELF)`; `sp1.sh vkey`
    prints one for the simulator's guest.
  - `publicValues` are the bytes the guest committed. The epoch guest commits the 32 digest
    bytes (`sp1/program/src/bin/epoch.rs`, `commit_slice(&digest)`).
  - The contract hashes `publicValues` with SHA-256 and masks the result to 253 bits, so a
    digest above the BN254 field's size is not a problem.
  - `proofBytes`: a 4-byte selector, then the exit code, the root of SP1's recursion keys and a
    nonce (32 bytes each), then the PLONK proof. The contract checks the selector, a zero exit
    code and the root against its constant.
- **Published sample proofs, checked:** the only PLONK proofs found are for `v6.0.0`: inline in
  `sp1-contracts`' `contracts/test/SP1VerifierPlonkV6.t.sol` (`PROGRAM_VKEY`, `PUBLIC_VALUES`,
  `PROOF_BYTES`) and in `sp1-project-template`'s `contracts/src/fixtures/plonk-fixture.json`.
  Their selector is `0xbb1a6f29`, the `v6.0.0` verifier's, so the `v6.1.0` contract rejects them
  at its selector check. No sample for `v6.1.0` was found. The `v6.0.0` and `v6.1.0` contracts
  have the same interface and proof layout.
- Succinct also deploys a gateway that routes by version. It is not used here; the verifier
  contract is used directly.

### ZisK pilfflonk

Version: 1.4.0-alpha, installed in `~/.zisk` (`cargo-zisk`, `cargo-zisk-dev`; both report
`64a1f16`). The installed proving key is of the Blake3 family (the names in `~/.zisk/cache` say
so; confirm).

- **Pipeline:** a STARK per segment, aggregation into one final proof (`vadcop_final`), then
  `wrap --pilfflonk` makes the SNARK from it. The SNARK proving key is separate:
  `ziskup setup_snark`, a 4.67 GB download, 6.3 GB on disk. ZisK's notes say every `ziskup` run
  removes the SNARK proving key.
- **Documented cost:** the pilfflonk wrap on CPU peaks above 60 GB; there is a GPU prover for
  it. No wrap time is documented. `ZISK_REPORT.md` measured aggregation of the minimal fixture:
  212 s without, 700 s with, and `RUNPOD_DEPLOY.md` records 47 GB of memory and 54.8 GB of
  constant trees on disk for aggregation on CPU.
- **Contracts:** `https://github.com/0xPolygonHermez/zisk`, directory `zisk-contracts/blake3/`:
  - `PilfflonkVerifier.sol`, generated, `MIT OR Apache-2.0`:
    `verifyProof(bytes32[211] calldata proof, uint256[1] calldata publics) returns (bool)`.
  - `ZiskVerifier.sol`, **AGPL-3.0**, a wrapper:
    `verifySnarkProof(bytes32 programVK, bytes32 rootCVadcopFinal, bytes calldata publicValues,
    bytes calldata proofBytes)`, reverts with `InvalidProof()`. It computes the one public input
    as `uint256(sha256(abi.encodePacked(programVK, publicValues, rootCVadcopFinal))) % r`, with
    `r` the BN254 scalar field's size, and calls `PilfflonkVerifier`.
  - There are also `poseidon1/` and `poseidon2/` families; they are not used here.
- **Values:** `proofBytes` is 6,752 bytes (211 words). `publicValues` is 512 bytes: 64 outputs,
  each written as 8 little-endian bytes holding a 32-bit value. `programVK` identifies the guest
  and `rootCVadcopFinal` the release's aggregation circuit; ZisK's documentation says both must
  be constants of the calling contract.
- **`cargo-zisk-dev export-solidity-calldata -p <snark proof> -o <json>`** writes the four
  values (`programVK`, `rootCVadcopFinal`, `publicValues`, `proofBytes`) as hex.
- **Measured for this plan:** with ZisK's own sample proof
  (`zisk-contracts/test/blake3_pilfflonk.bin`) and the two Blake3 contracts in Foundry,
  `verifySnarkProof` used about 312k gas of execution, and the call's calldata (7,460 bytes)
  about 111k.
- The epoch guest commits the digest with `ziskos::io::commit_slice(&digest)`
  (`zisk/program/src/bin/epoch.rs`). How those 32 bytes become output words is in the `ziskos`
  crate; the adapter must reproduce it (section 5).

### What L1 has

- `l1-contracts/src/core/interfaces/IVerifier.sol`:
  `verify(bytes calldata _proof, bytes32[] calldata _publicInputs) returns (bool)`.
- `EPOCH_PROOF_VERIFIER` is an immutable of `RollupCore`, set in the constructor.
- `l1-contracts/test/fixtures/epoch_program.json` (from `L1_PLAN.md`): the committed epoch
  fixture's output values, the program's encoding and its digest, and a test that L1's digest
  function gives the same digest.
- `l1-contracts/generated/HonkVerifier.sol` is the old root rollup's verifier, written by the
  build. `foundry.toml` pins the compiler (`solc-0.8.37`) and lists lint and format exclusions.

## 4. What changes, and what does not

Changes:

- `l1-contracts`: the SP1 PLONK verifier and ZisK's pilfflonk verifier as third-party sources,
  two adapter contracts, tests, and small fixtures.
- `avm-simulator-rs`: commands that print the epoch program's key in each zkVM and its public
  values as each guest commits them, and a file that records them for L1's tests.

Does not change:

- `EpochProofLib`, the digest, the epoch program, the guests' code.
- Deployments, the deploy scripts' default, and the node: they keep `MockVerifier`.
- The installed ZisK and SP1. Nothing is downloaded into them.

## 5. The design

### Third-party contracts

Put them under one directory of `l1-contracts` that is clearly not ours (for example
`src/vendor/sp1/` and `src/vendor/zisk/`), each with a short `README.md` that gives the source
repository, the commit or tag, the file's path there, and its licence. Do not reformat or edit
them; exclude the directory from the formatter, the linter and coverage the way `lib/` and
`generated/` are excluded.

- **SP1:** `ISP1Verifier.sol`, `v6.1.0/SP1VerifierPlonk.sol`, `v6.1.0/PlonkVerifier.sol`, from a
  tagged release of `sp1-contracts`. The `v6.0.0` pair goes under the test directory only (see
  "The sample proofs").
- **ZisK:** `blake3/PilfflonkVerifier.sol` only, from the tag of the installed release. **Do not
  copy `ZiskVerifier.sol`: it is AGPL-3.0** and this repository is Apache-2.0. The adapter does
  what that wrapper does (below). You may use `ZiskVerifier.sol` in the scratchpad to compare
  results; it must not be committed.
- If a file does not compile with the pinned compiler, stop and report; do not edit it.

### The adapters

Both implement `IVerifier`, require exactly one public input (the digest), and return `false`
when the zkVM's verifier rejects, so that `EpochProofLib` reverts with its own error.

**`Sp1PlonkEpochVerifier`**

- Immutables: the `ISP1Verifier` address and `programVKey`.
- `verify(proof, [digest])`: calls
  `verifyProof(programVKey, abi.encodePacked(digest), proof)` in a `try`; `true` if it returns,
  `false` if it reverts.

**`ZiskEpochVerifier`**

- Immutables: the `PilfflonkVerifier` address, `programVK`, `rootCVadcopFinal`.
- `verify(proof, [digest])`:
  1. `proof` must be 211 × 32 bytes.
  2. Build the 512 bytes of public values from the digest, exactly as `ziskos`'s `commit_slice`
     and ZisK's export lay out a 32-byte commit: read the crate's source for the packing of
     bytes into 32-bit outputs and whether anything else (a length, for example) is written;
     the other outputs are zero.
  3. The public input is
     `uint256(sha256(abi.encodePacked(programVK, publicValues, rootCVadcopFinal))) % r`.
  4. Return `PilfflonkVerifier.verifyProof(proof as bytes32[211], [publicInput])`.

A deployment that wants a real verifier deploys the zkVM's verifier contract and one adapter,
and passes the adapter to the rollup's constructor. Do not add an on-chain switch between the
two, and do not change the deploy scripts' default.

### The program's keys and public values, without proving

- **SP1:** `client.setup(ELF)` gives the verifying key; its `bytes32()` is `programVKey`.
  `sp1.sh vkey` does this for the simulator's guest; extend it to the epoch program. Executing
  the guest gives the public values it commits.
- **ZisK:** the program's setup gives `programVK` (see `cargo-zisk-dev program-setup` and the
  `*.verkey.bin` files in `~/.zisk/cache`; find how `export-solidity-calldata` derives the
  value it writes, and derive the same). `rootCVadcopFinal` is a property of the installed
  release's key (`~/.zisk/provingKey/zisk/vadcop_final/`); find the value there and compare it
  with the one ZisK's sample calldata carries. Executing the guest in the emulator gives its
  public outputs.
- Both keys are a function of the guest's ELF, so they are taken from the default (fat) build.
- One command per zkVM writes these to a small JSON file under `l1-contracts/test/fixtures/`
  (for example `epoch_program_keys.json`): for SP1 `programVKey` and `publicValues`; for ZisK
  `programVK`, `rootCVadcopFinal` and the 512 bytes of `publicValues`; and the digest they are
  for. A script with a `--check` mode reports whether the file is current; it is not a unit
  test, since it needs the guests built.

### The sample proofs

- **ZisK:** `zisk-contracts/test/blake3_pilfflonk.bin` of the installed release's tag, exported
  with `cargo-zisk-dev export-solidity-calldata`. It is a proof of another program, for exactly
  the contract this plan uses.
- **SP1:** the `v6.0.0` sample (section 3). To use it, the `v6.0.0` verifier is added under the
  test directory only, as a test dependency. It shows that the adapter's code path works against
  a real SP1 verifier of the same interface. It does not show that the `v6.1.0` contract accepts
  a proof.
- Commit a sample's data as a fixture only if its licence allows; say in the report where each
  came from.

## 6. Decisions

Made by the user:

| Decision | Note |
| --- | --- |
| SP1 with PLONK, ZisK with pilfflonk | no ceremony per version; pilfflonk because ZisK supports it best |
| Both verifiers are set up on L1 | the choice between them comes later |
| Choosing means changing which contract is imported and deployed | this is a prototype; no on-chain switch |
| Deployments keep the mock verifier for now | the node cannot make these proofs yet |
| Nothing is proven in this plan | the verifier contracts and the program's keys need no proof; real proofs and their cost are separate work (section 9) |
| ZisK's wrapper, `ZiskVerifier.sol`, is not copied | it is AGPL-3.0; the adapter computes the public input itself and calls `PilfflonkVerifier` |

Made in this plan:

| Decision | Note |
| --- | --- |
| SP1's verifier contract is used directly, not Succinct's gateway | the gateway's owner can freeze a version |
| ZisK's Blake3 family | it is the installed key and the default published setup; every ZisK measurement so far used it |
| Adapters return `false` on rejection | `EpochProofLib` keeps one error for an invalid proof |
| The `v6.0.0` SP1 verifier is a test dependency only | it is the only version with a published sample proof |

## 7. What to do now

### Before you start

1. **`L1_PLAN.md` must be finished:** `L1_REPORT.md` exists, proof submission calls
   `verify(proof, [digest])`, and `epoch_program.json` is in the tree. If not, stop and ask.
2. **Permissions.**
   - Given by the user: the contracts and adapters in `l1-contracts`, and the commands and
     scripts in `avm-simulator-rs`.
   - Not given: any proving, aggregation or SNARK wrapping; downloading ZisK's SNARK proving key
     or SP1's circuit artifacts; regenerating the genesis constants; `chonk_inputs.sh update`;
     `pin-standard-build`; changes inside `labs/`; rebuilding ZisK itself. None is needed. If
     something seems to need one, stop and ask.
3. **Baseline.** `l1-contracts`: `forge build` and the test suite, with counts.
   `avm-simulator-rs`: `sp1.sh check` and `zisk.sh check`.
4. **Read:** `L1_REPORT.md`; `sp1/script/src/main.rs` and `zisk/script/src/main.rs`; the
   `ziskos` crate's `commit_slice`; SP1's and ZisK's pages on on-chain verification.

### Milestone 1: the third-party contracts

Section 5. Check `VERIFIER_HASH()` of the SP1 `v6.1.0` contract against the SHA-256 of the
installed `plonk_vk.bin`. Check that the ZisK contract is the one of the installed release.

Gate: `forge build` succeeds; the formatter, linter and coverage commands of
`l1-contracts/bootstrap.sh` behave as at the baseline.

### Milestone 2: the adapters, on the sample proofs

Section 5. To test the adapters with proofs of other programs, whose public values are not a
32-byte digest, give each adapter an internal function that takes the public values as bytes,
and expose it through a test harness; `verify` builds the public values from the digest and
calls it.

- **ZisK:**
  - the public input the adapter computes for the sample equals the one `ZiskVerifier.sol`
    computes (compare in the scratchpad);
  - `PilfflonkVerifier` accepts the sample through the adapter's code path, with the sample's
    program key and aggregation key;
  - it is rejected with one byte of the proof changed, with one byte of the public values
    changed, and with another program key.
- **SP1:**
  - the same three kinds of test against the `v6.0.0` verifier with its sample;
  - the `v6.1.0` contract rejects that sample at its selector check, which shows the version
    check works and nothing else.
- **Both:** more or fewer than one public input is rejected; a rejected proof gives `false`, not
  a revert; a proof of the wrong length gives `false`.
- **Gas:** `verify` through each adapter on its sample, and the calldata's size and gas.

Gate: these pass.

### Milestone 3: the epoch program's keys and public values

Section 5, "The program's keys and public values, without proving": the commands, the JSON
file, the `--check` script. Then Foundry tests on that file:

- for each zkVM, the public values the adapter builds from the digest equal the ones the guest
  commits. For ZisK this is the test of the packing of 32 bytes into output words;
- the digest in the file equals the one L1's digest function gives for `epoch_program.json`.
  If the epoch fixture has been regenerated since, the `--check` script says so; regenerate the
  file.

Gate: these pass, and the `--check` script passes.

### Milestone 4: the report

`L1_VERIFIERS_REPORT.md`, with:

- for each zkVM: the contracts taken, their source and licence; proof size, calldata size and
  verification gas on the sample; the trusted setup it relies on; how the program is identified
  on L1 and how each key is derived, and what makes it change;
- what a deployment must do to use either verifier;
- **what is and is not shown without a proof of the epoch program,** stated plainly for each
  zkVM, including that SP1's `v6.1.0` contract has not accepted any proof here;
- anything in the vendors' contracts or tools that did not behave as their documentation says;
- what the proving of section 9 would need, as far as you learned it: commands, downloads,
  memory.

## 8. Order of commits

1. `chore(l1-contracts)`: SP1's PLONK verifier, as third-party source.
2. `chore(l1-contracts)`: ZisK's pilfflonk verifier, as third-party source.
3. `feat(l1-contracts)`: the two adapters, with their tests on the sample proofs.
4. `feat(avm-sim-rs)`: the commands for the epoch program's keys and public values, and the
   `--check` script.
5. `test(l1-contracts)`: the keys file and the tests of the adapters' encoding.

Every commit's tests pass.

## 9. What is done later

1. **A real proof of the epoch program from each zkVM, and what it costs.** One SP1 PLONK proof
   and one ZisK pilfflonk proof of the committed fixture, committed as fixtures with a copy of
   the values they prove, and a Foundry test of the whole chain: L1's digest function, the
   adapter, the zkVM's verifier. With it, each proving stage's time and peak memory, which is
   what the choice between the two zkVMs needs. It needs from the user:
   - permission to run proving, aggregation and the final SNARK;
   - a machine: SP1's PLONK step and ZisK's pilfflonk wrap on CPU are both documented above
     60 GB of memory, over the standing 50 GB limit; `RUNPOD_DEPLOY.md` describes a GPU pod;
   - two downloads: ZisK's SNARK proving key (`ziskup setup_snark`, 4.67 GB; read what it does
     to the installed ZisK first) and SP1's PLONK circuit artifacts. SP1's PLONK step runs gnark
     in Docker unless `sp1-sdk` is built with its native gnark feature.

   This is also the first time SP1's `v6.1.0` contract would accept a proof in our tree.
2. **Choosing one zkVM** and deploying its verifier in place of the mock.
3. **The node makes the proof:** the prover node runs the epoch program and the zkVM's prover,
   and submits the SNARK.
4. **ZisK with a Poseidon key,** whose pilfflonk proof is a third of the size (69 words against
   211), if calldata matters. It changes ZisK's STARK proving, which was only measured with
   Blake3.
5. **Upgrades of either zkVM.** A new version means a new verifier contract and new program
   keys. Nothing here automates that.
6. **Removing `generated/HonkVerifier.sol`** and its build step, with the old rollup circuits.

## 10. Risks

- **A wrong program key shows nowhere.** Without a proof of the epoch program, nothing checks
  that the key the commands derive is the one a real proof verifies under. A wrong key would
  reject every proof once one exists. Derive each key the way the zkVM's own export does, and
  say in the report how sure that is.
- **SP1's `v6.1.0` contract is untested with a valid proof.** The adapter is tested against
  `v6.0.0`. The two contracts' interfaces were compared for this plan, not their generated
  verifiers.
- **The digest's packing in ZisK's public values** is checked against the emulator's outputs,
  not against a proof. If the export of a real proof lays the outputs out differently from the
  emulator, only item 1 of section 9 shows it.
- **A third-party contract does not compile, or trips a check,** with the pinned compiler and
  the build's lint and coverage steps.
- **Licences.** SP1's contracts are MIT; ZisK's generated verifier is `MIT OR Apache-2.0`; its
  wrapper is AGPL-3.0 and is not copied. Check each file's header when you take it, and the
  licence of each sample proof you commit, and report anything else.
- **The keys file goes stale** with any change of the program or of a zkVM's version. The
  `--check` script shows it.

## 11. How to work in this repository

These are standing instructions from the user; follow them without asking again.

- **Resources:** heavy runs use at most 32 CPUs and 50 GB of memory:
  `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G ...`. Do not look into what else
  runs on the host.
- **zkVM guests:** rebuild only when needed, with the default build for the keys. Do not rebuild
  ZisK itself. No proving, aggregation or SNARK wrapping.
- **Commits:** local only, conventional commits, one change per commit. Never push, never amend,
  no `Co-Authored-By` trailer. Stage named files or `git add -u`, then `git restore --staged labs`.
  Never `git add labs`.
- **No changes inside `labs/`.** If one seems needed, stop and ask.
- **Other agents' work:** a file with changes you did not make is someone else's. Do not revert,
  stage or overwrite it; ask the user if it blocks you.
- **Plan and report documents** stay untracked at the repository root.
- **Never without the user's permission:** updating VKs (`chonk_inputs.sh update`), regenerating
  genesis constants or the L1 checkpoint fixtures, `pin-standard-build`.
- **Generated files** are regenerated, never edited by hand.
- **Third-party code:** only the contracts section 5 names enter the tree, unedited, with their
  source and licence recorded. Everything else third-party stays in the scratchpad. Nothing new
  is linked into the guests.
- **No subagents or workflows** unless the user asks.
- **Priorities:** working code and measured costs over hardening.
- **Build only what the work needs.** No catch-all `make labs-yarn-project`.
- **Use the tree's own tools,** never globally installed ones, and the formatter and linter that
  `l1-contracts/bootstrap.sh` runs.
- **Code comments:** only for a non-obvious why. Never describe a change against an older version.
- **A failing test** is assumed to be caused by your change until shown otherwise.

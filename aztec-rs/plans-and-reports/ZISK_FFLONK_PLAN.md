# ZisK fflonk wrap: plan

A plan for one agent that has not seen the discussion behind it. Read all of it before starting.
You work in your own git worktree and write a report at the end (section 5). Sections 1 and 2 are
context and rules; section 3 is the work; section 4 is what comes later and is **not** part of
this plan. Section 6 surveys the options for the final proof, in ZisK and outside it.

**Status (2026-11-23): on hold.** The prototype keeps ZisK's pilfflonk proof on L1 for now (the
user's decision, section 6.6). Do not start this plan without the user's go-ahead. The next step
agreed is a measurement, not this plan: the epoch proven under the Poseidon1 key on a pod (section
6.8), the cost of route D (prove the epoch itself under Poseidon1 and wrap it directly).

## 1. Context

### 1.1 Goal and decisions

The rollup's epoch proof is a ZisK 1.4.0-alpha proof made with the **blake3** proving key. L1
verifies it through ZisK's pilfflonk SNARK: a 6,752-byte proof, about 277k gas plus 108k of
calldata (`ZISK_RECURSION_PLAN.md`, section 1). The goal is a **768-byte fflonk proof** on L1.

A blake3 proof cannot be wrapped in fflonk. The SNARK recomputes every Merkle and transcript hash
of the STARK it wraps. Poseidon over BN254 is cheap as plain constraints, which PLONK and FFLONK
take. blake3 would be very expensive that way, and ZisK verifies it only with custom gates, which
only pilfflonk's circuit lays out. The code refuses it at every level:
- `setup-snark` refuses `--final-snark fflonk` (or `plonk`) for a blake3 proving key.
- proofman's wrap refuses a blake3 `vadcop_final`: "blake3 proofs have no BN128 recursivef"
  (`proofman/src/snark_wrapper.rs:518`, guard `has_bn128_recursivef`, which accepts only
  `Poseidon1` and `Poseidon2`).
- proofman's blake3 wrap refuses a zkey: "the final SNARK of a blake3 key is pilfflonk's"
  (`snark_wrapper.rs:768`).

proofman has no recursion layer that switches hash family. There are two stock ways to an fflonk
(or PLONK) proof: prove the epoch guest itself under a **Poseidon** proving key and wrap it directly
(route D of section 6: two stages, at the cost of proving the epoch under Poseidon1 instead of
blake3, which is not measured yet), or keep the epoch under blake3 and add a guest that verifies
its proof and is itself proven under a Poseidon key (Poseidon1 or Poseidon2), whose proof is then
wrapped in fflonk. This plan is the second; three stages:

```
epoch guest ──(blake3 proving key)──► vadcop_final ──(blake3 pilfflonk SNARK key)──► pilfflonk proof
                                                                                        │
pilfflonk guest (verifies it) ──(Poseidon proving key)──► vadcop_final ──(fflonk SNARK key)──► fflonk proof ──► L1
```

The `pilfflonk` guest is option 3 of `ZISK_RECURSION_REPORT.md`: 303,911 steps, about 30 times
fewer than option 1 (`zisk-final`, 9.5M steps), which would verify the epoch proof's
`vadcop_final` directly and skip the inner pilfflonk wrap. The fflonk wrap also refuses a
**compressed** `vadcop_final` (`snark_wrapper.rs`, same function): the guest's proof must be made
without `--minimal`.

Decisions made by the user:
- The final proof is **fflonk**: not PLONK, not pilfflonk.
- **Poseidon1** for the prototype. **Poseidon2** stays a possible final version (section 4.2):
  keep everything parametric on the proving key so it can be swapped in.
- Use the public **Hermez** powers of tau; **never make our own** (whoever makes a ptau alone knows
  its secret and could forge proofs).

### 1.2 The keys

A ZisK proof is built in layers, each with its own setup:

```
guest ELF → STARK layers → vadcop_final → recursivef → final SNARK → L1
            └──────── proving key ───────┘ └─────── SNARK key ──────┘
```

Used to prove:
- **Proving key** (`~/.zisk/provingKey` for blake3): the setup of every STARK layer, ZisK's state
  machines and the recursion circuits up to `vadcop_final`; the same for every guest. It is built
  for one **hash family** (`--hash blake3 | Poseidon1 | Poseidon2`), the hash of every Merkle tree
  and transcript of those STARKs. "Poseidon1 key" below means a proving key of that family. Its
  **const trees** (Merkle trees of its constant columns) are derived from it and stored beside it.
- **SNARK key** (`provingKeySnark/`): the last two layers. `recursivef/` is one more STARK, hashed
  with Poseidon over BN254 so a BN254 SNARK can check it; `final/` is the SNARK, exactly one of:
  - a **pilfflonk key** (`final/provingKey/`), what ZisK publishes;
  - a **zkey** (`final/final.zkey`), snarkjs/rapidsnark's file format for a PLONK or FFLONK proving
    key; the file names its protocol. Nothing published.

  A SNARK key is built for **one proving key**: its circuit verifies that key's `recursivef`, which
  verifies that key's `vadcop_final`, whose root (rootC) is compiled in. A new proving key (or
  Poseidon2) needs a new SNARK key and gives a new L1 verifier.
- **ptau**: the output of the Hermez trusted-setup ceremony. Only an input to building a zkey (or a
  pilfflonk SRS), once; the prover does not read it. The zkey adds no secret of its own: for PLONK
  and FFLONK it is computed from the circuit and the ptau, with no ceremony of its own.

Used to verify:
- **Program VK**: commits to one guest ELF, per hash family; made by ZisK's program setup, which
  `cargo-zisk prove` runs, into `~/.zisk/cache/<elf hash>_…_<family>_….verkey.bin`. On L1:
  `PROGRAM_VK`.
- **rootCVadcopFinal**: identifies the proving key. On L1: `ROOT_C_VADCOP_FINAL`.
- **SNARK vkey**: the final SNARK's verification key, compiled into the Solidity verifier.

### 1.3 What is published and what has to be built

| Piece | Status |
| --- | --- |
| blake3 proving key, blake3 pilfflonk SNARK key | Published; already used for the epoch proofs |
| Poseidon1 proving key | Published: `https://storage.googleapis.com/zisk-setup/zisk-provingkey-1.4.0-alpha-poseidon1.tar.gz` (4.9 GB, `.md5` beside it; unpacks to `provingKey/`) |
| Poseidon1 SNARK key | Published, but it is **pilfflonk** (`final/provingKey/final/pilfflonk/`), and its `recursivef` is set up differently from fflonk's (custom gates and full Merkle paths, against circomlib's Poseidon and paths that stop 2 levels short of the root), so nothing of it is reusable. **Do not download it.** |
| fflonk SNARK key | **Build**: `setup-snark --final-snark fflonk` on the proving key (CPU) |
| L1 fflonk verifier | **Generated** by that same setup-snark run (section 1.5) |
| `proofman-cli` (makes and verifies the fflonk proof, section 1.4) | **Build** from pil2-proofman's source: not in ZisK's release binaries, not on crates.io |
| ptau, 2^24 | `https://circom.info/powersOfTau28_hez_final_24.ptau`, 19,327,435,928 bytes, from the table in snarkjs's README (`https://github.com/iden3/snarkjs#7-prepare-phase-2`). Its blake2b-512: `fa404d140d5819d39984833ca5ec3632cd4995f81e82db402371a4de7c2eae8687c62bc632a95b0c6aadba3fb02680a94e09174b7233ccd26d78baca2647c733`. ZisK's book names this file at `storage.googleapis.com/zkevm/ptau/…`, which now returns 403. The 2^25 file is beside it (`…_25.ptau`, blake2b `0377d860cdb09a8a31ea1b0b8c04335614c8206357181573bf294c25d5ca7dff72387224fbd868897e6769f7805b3dab02854aec6d69d7492883b5e4e5f35eeb`). |
| Poseidon2 proving key | Not published (the bucket's `-poseidon2` names return 404). Section 4.2. |

### 1.4 How an fflonk proof is made: proofman's own tools, not `cargo-zisk`

**`cargo-zisk` does not make fflonk proofs.** ZisK (v1.4.0-alpha, commit
`64a1f1664184e76053686745d50c6b9aaa51b034`) proves PLONK and pilfflonk only:
`common/src/snark_protocol.rs` has `SnarkProtocol { Plonk, Pilfflonk }`, and
`prover-backend/src/snark.rs` refuses an FFLONK zkey as "a protocol ZisK does not prove with"
(test `an_fflonk_key_is_refused`). Do not patch it.

**The stock flow is pil2-proofman's**, documented in its `examples/fibonacci-square/README.md`
(tag `v1.4.0-alpha`, commit `27b2fc20d52d8b8899291505c27e156c7cd8ef9c`), sections 2.2 and 2.8:
1. `proofman-setup setup … -r --hash Poseidon1` (or `Poseidon2`): the proving key. Ours is
   ZisK's published Poseidon1 key.
2. `proofman-setup setup-snark -b <build> --final-snark fflonk --powers-of-tau <ptau>
   --publics-info <json>`: the SNARK key. `cargo-zisk-dev proofman-setup setup-snark` is the same
   code (`pil2-stark-setup` 1.4.0-alpha).
3. A `vadcop_final` proof (ours from `cargo-zisk prove`, aggregated, uncompressed).
4. `proofman-cli prove-snark -p vadcop_final_proof.bin -k <provingKeySnark> -o <dir>`: wraps it in
   the key's recursivef and final SNARK, PLONK or FFLONK by what the zkey names, or pilfflonk; writes
   `snark_proof.bin`. By default it loads the `provingKey/` beside `provingKeySnark/`
   (`--proving-key` otherwise). `--gpu` needs a CUDA build.
5. `proofman-cli verify-snark -p snark_proof.bin -k <provingKeySnark>/final/final.verkey.json`:
   snarkjs verifies PLONK and FFLONK. With `--publics-info <json> --publics <json> --rootc
   <verkey.json>` it also recomputes the public digest from the statement; without them it only
   checks the SNARK is self-consistent.

`prove-snark` reads proofman's `VadcopFinalProof` file (`verifier/src/proof.rs`, `save`/`load`).
`cargo-zisk prove` saves ZisK's own proof format, which contains that `VadcopFinalProof`
(`zisk/common/src/proof.rs`, `get_vadcop_final_proof`). So a conversion step may be needed (M4).

**Nothing tests FFLONK end to end.** proofman's CI builds Poseidon1 and Poseidon2 keys but runs
`setup-snark` only with pilfflonk, and its `prove-snark`/`verify-snark` tests
(`cli/tests/snark_pilfflonk.rs`) are pilfflonk's. FFLONK has unit tests only: the conversion of a
made-up 24-word proof to snarkjs's JSON (`an_fflonk_proof_converts_to_snarkjs_fflonk_json`) and
`setup_snark.rs`'s refusal for blake3. ZisK's CI covers pilfflonk only. proofman's book lists
FFLONK as "Work in Progress" (`book/introduction.md`). The prover is rapidsnark's FFLONK code from
Polygon zkEVM (`pil2-stark/src/rapidsnark/fflonk_*`). This untested path is the main risk
(rule 2.9). An FFLONK proof is 24 words, 768 bytes (4 points, 16 evaluations; proofman,
`snark_wrapper.rs`, `proof_bytes`).

### 1.5 The L1 side

- ZisK publishes no fflonk verifier: `zisk-contracts/` at the tag has `blake3/`, `poseidon1/` and
  `poseidon2/`, each a `ZiskVerifier.sol` over a `PilfflonkVerifier.sol`.
- The setup-snark run of M2 writes, in `provingKeySnark/final/`: `FflonkVerifier.sol` (snarkjs's
  `zKey.exportSolidityVerifier`, the vkey compiled in; `verifyProof(bytes32[24], uint256[1])`), and
  `ZiskVerifier.sol` and `IZiskVerifier.sol` (generated in Rust by `gen_solidity`).
- ZisK's own test (`pil2-stark-recurser` 1.4.0-alpha, `stark2circom/circuit_templates/templates.rs`,
  `the_pilfflonk_verifier_is_imported_from_its_source_with_a_proof_of_its_words`) shows the fflonk
  wrapper equals the pilfflonk one except for the import, the base contract and the proof length.
  So the public input stays `sha256(programVK ‖ publicValues ‖ rootCVadcopFinal) mod r`, as
  `l1-contracts/src/core/verifiers/ZiskEpochVerifier.sol` computes it (`_publicInput`).
- **Licence:** snarkjs's template (`templates/verifier_fflonk.sol.ejs`, v0.7.6) is GPL-3.0, and so
  is the generated `FflonkVerifier.sol`. `l1-contracts/src/vendor/zisk/README.md` vendors MIT/Apache
  code only and left out ZisK's AGPL wrapper on purpose. Whether to vendor a GPL-3.0 verifier is the
  user's decision, not made yet (rule 2.8).

### 1.6 What to read

- `ZISK_RECURSION_REPORT.md` (the `pilfflonk` guest, its input, how it was run) and
  `ZISK_RECURSION_PLAN.md` sections 1-3.
- `aztec-rs/scripts/zisk.sh` (usage at the top; `prove` takes `--input`, `--aggregate`, the CPU
  options and `--max-memory-gb`, but not `--proving-key`), `aztec-rs/scripts/input_builder.sh`,
  `aztec-rs/zisk/script/src/main.rs` (`aztec-zisk prove` has `--proving-key` and
  `--proving-key-snark`), `aztec-rs/scripts/ziskup.sh`, and `aztec-rs/crates/zisk-stark-verifier`
  (parses ZisK's saved proofs).
- pil2-proofman at `v1.4.0-alpha`: `examples/fibonacci-square/README.md` (2.2, 2.8),
  `cli/src/commands/prove_snark.rs` and `verify_snark.rs`, `proofman/src/snark_wrapper.rs`,
  `verifier/src/proof.rs`, `setup/pil2-stark/src/proving_key/snark_setup.rs`.
- ZisK at `v1.4.0-alpha`: `book/getting_started/installation.md` ("Build Setup"),
  `common/src/proof.rs`, `tools/test-env/setup_build.sh` (its `FINAL_SNARK` override).
- `l1-contracts/src/core/verifiers/ZiskEpochVerifier.sol`, `l1-contracts/src/vendor/zisk/README.md`.

## 2. Rules

1. **Worktree.** Branch off `fc/avm-sim-rs` into your own worktree. Do not write in the main
   checkout (`/mnt/user-data/facundo/aztec-packages`) except your report at its root. Before
   building `aztec-rs` in a fresh worktree, run `aztec-rs/scripts/gen_ipa_srs.sh` once.
2. **Work directory** for everything large and not committed: `/mnt/user-data/facundo/zisk-fflonk/`
   (`ptau/`, `provingKey-poseidon1/`, `zisk-src/`, `pil2-proofman/`, `p1-build/`, `proofs/`,
   `forge/`). Downloads go into their own empty directory; check every checksum before use.
3. **`~/.zisk` is shared with other sessions.** Never run `ziskup`, `aztec-rs/scripts/ziskup.sh` or
   `zisk_runpod.sh setup` on the dev host: they would replace `~/.zisk/bin` (the dev host has the
   CPU build) and may delete `~/.zisk/cache`. Keys live in the work directory and are passed with
   `-k`/`-w`. Proving writes program setups into `~/.zisk/cache`; that is allowed, as those names
   carry the hash family, but touch a marker first and list `find ~/.zisk -newer <marker>` in the
   report. Never delete a file you did not create. Run `proofman-cli` from its build directory;
   install nothing into `~/.zisk/bin`.
4. **Resources.** The host is shared (188 CPUs, load often 200-300).
   - CPUs `0-15,96-111`: `taskset -c 0-15,96-111` on every heavy command, `CARGO_BUILD_JOBS=32`,
     `RAYON_NUM_THREADS=OMP_NUM_THREADS=32`; `zisk.sh` takes `--cpu-list`.
   - Memory: every setup, prove or wrap runs in `systemd-run --user --scope -p MemoryMax=50G -p
     MemorySwapMax=0 …`; 60G only if 50 fails and `free -g` shows room. Record each peak (`/usr/bin/time
     -v` or the scope's `memory.peak`). proofman's CI notes that a pilfflonk `prove-snark` at 2^19
     rows needs about 35 GB.
   - Disk: about 177 GB free; budget 80 GB for the work directory and builds. `df -h` before
     anything that writes more than 5 GB.
   - `uptime` and `free -g` before each heavy job. Never kill a process you did not start.
5. **Background jobs.** Start long downloads and builds in the background early, logged to files;
   wait on a log marker or the process's exit, with a timeout; never a `pgrep -f` loop. Stop
   everything you started before you finish.
6. **No pod.** Everything here runs on the dev host. A GPU run is later (section 4.1) and needs the
   user's go-ahead.
7. **Prototype priorities.** A working fflonk proof and its costs matter more than hardening.
   Correctness checks: the fflonk proof verifies natively and in Solidity, and one tampered proof
   word is rejected. No tamper tooling.
8. **Licence.** Do not commit `FflonkVerifier.sol`, or anything else generated from snarkjs's
   templates, anywhere in the repository. The gas test runs in a scratch Foundry project in the
   work directory (M5).
9. **If FFLONK fails inside proofman** (setup-snark, `prove-snark` or `verify-snark` fails in
   proofman's or rapidsnark's code), debug for a reasonable while, then stop and report the failure
   with its logs. Do not switch to PLONK without asking, and do not patch ZisK.
10. **Builds.** Release mode only. Guests with thin LTO (`--thin-lto`); none should need a change.
11. **Commits** on your branch: conventional commits scoped `(aztec-rs)`, measurements in the
    messages (times, peak memory, sizes, steps, gas). Stage explicit paths; never stage the `labs`
    gitlink. Do not push or merge.

## 3. Milestones

### M0. Inputs, in the background, in parallel

1. **ptau:** download `powersOfTau28_hez_final_24.ptau` from `circom.info` into
   `zisk-fflonk/ptau/` and check its blake2b (`b2sum`) against section 1.3.
2. **Poseidon1 proving key:** stream the tarball and its `.md5` from the bucket, check the MD5,
   unpack it (its top directory is `provingKey/`) and move it to
   `zisk-fflonk/provingKey-poseidon1/`. Record its unpacked size. Not the SNARK key.
3. **Sources** at their release tags, each checked against its commit (section 1.4):
   `git clone --branch v1.4.0-alpha --depth 1` of `https://github.com/0xPolygonHermez/zisk.git` into
   `zisk-fflonk/zisk-src/` and of `https://github.com/0xPolygonHermez/pil2-proofman.git` into
   `zisk-fflonk/pil2-proofman/`.

### M1. Build `proofman-cli`

1. In `zisk-fflonk/pil2-proofman/`: `cargo build --release --bin proofman-cli` (on your CPUs). The
   dev host has no `nvcc`, so proofman builds for the CPU. The crate's default feature is `mpi`; if
   OpenMPI's development files are missing, build with `--no-default-features` and say so.
2. Check `proofman-cli prove-snark --help` and `verify-snark --help` match section 1.4. Record the
   build time and the binary's size.

### M2. The fflonk SNARK key (CPU)

1. Make `zisk-fflonk/p1-build/` with `provingKey` as a symlink to `../provingKey-poseidon1`. Touch a
   marker. setup-snark reads only `provingKey/pilout.globalInfo.json` and
   `provingKey/zisk/vadcop_final/vadcop_final.{verkey,starkinfo,verifierinfo}.json`, and writes
   `provingKeySnark/`, `circom/`, `build/` and `pil/` beside it; afterwards check that nothing under
   `provingKey-poseidon1/` is newer than the marker.
2. Run, with the **installed** release binary (`~/.zisk/bin/cargo-zisk-dev`, whose setup helpers are
   in `~/.zisk/bin/setup`), in the 50G scope on your CPUs, logged:
   ```
   cargo-zisk-dev proofman-setup setup-snark -b zisk-fflonk/p1-build --final-snark fflonk \
     --powers-of-tau zisk-fflonk/ptau/powersOfTau28_hez_final_24.ptau \
     --publics-info zisk-fflonk/zisk-src/state-machines/publics.json -v
   ```
   setup-snark installs its Node tooling (pil2-compiler, snarkjs 0.7.6, circomlib) from its
   embedded `package.json`. pil2-compiler is pinned to a branch (`develop-0.15.0`), not a tag:
   record the commit it resolved to.
3. Record: the log line `Final circuit: N plonk constraints, … (circuit power P, …)`, wall time and
   peak memory of each phase (recursivef, final circuit, zkey, exports), the size of `final.zkey`
   and of `provingKeySnark/`, the disk used in total.
4. If the ptau is too small for the circuit, download the 2^25 file (section 1.3; check `df -h`
   first; ask if under 60 GB would remain) and run again.
5. Expected in `p1-build/provingKeySnark/`: `recursivef/`, and in `final/`: `final.zkey`,
   `final.verkey.json`, `FflonkVerifier.sol`, `ZiskVerifier.sol`, `IZiskVerifier.sol`, the witness
   library (`final.so`, `final.dat`).

### M3. The `pilfflonk` guest's STARK under Poseidon1 (CPU)

1. Input: the release's sample pilfflonk proof, `l1-contracts/test/vendor/zisk/blake3_pilfflonk.json`:
   `input_builder.sh pilfflonk --pilfflonk-proof <json> -o input.bin --expected-output out.bin`, as
   in the recursion report. A real epoch proof is later (4.1).
2. Const trees of the Poseidon1 key: `cargo-zisk-dev check-setup --proving-key
   zisk-fflonk/provingKey-poseidon1`, in the 50G scope. `ziskup.sh` adds `-a` (`--no-aggregation`,
   the segment circuits only) and `--gpu`; this CPU build has no `--gpu`, and an aggregated proof
   also uses the recursion circuits, so run it without `-a` (read `--help` first). Record time,
   memory and the disk it adds.
3. Prove to `vadcop_final`, aggregated, **not** `--minimal`, no SNARK, with the Poseidon1 key, in
   the 50G scope: through `zisk.sh prove --program pilfflonk --thin-lto --input <file> --aggregate`,
   after adding a `--proving-key` pass-through to `zisk.sh` (commit it), or with `aztec-zisk prove
   … --aggregate --proving-key zisk-fflonk/provingKey-poseidon1` directly. Keep the proof in
   `zisk-fflonk/proofs/`. Record: ZisK's proof time, wall time, peak memory, proof size, steps, the
   program VK.
4. If 50G is not enough: one retry at 60G if `free -g` allows; if that fails too, stop M3 and M4,
   do M2 and M5's compile step without a proof, and report. The STARK then moves to the GPU pod
   (4.1).

### M4. The fflonk wrap with `proofman-cli` (CPU)

1. **The `vadcop_final` file.** First check whether the prove's output directory already holds a
   proofman `vadcop_final_proof.bin`. Otherwise convert ZisK's saved proof into one: take the
   `VadcopFinalProof` (proof words, public values, `compressed`, `hash`) out of ZisK's format
   (`zisk/common/src/proof.rs`; `aztec-rs/crates/zisk-stark-verifier` already parses it) and write it
   as proofman's `VadcopFinalProof::save` does (`verifier/src/proof.rs`). Put the converter in
   `aztec-zisk` (a subcommand) and commit it, with a test that a converted proof loads back with
   proofman's `load` layout.
2. **Wrap**, in the 50G scope on your CPUs:
   `proofman-cli prove-snark -p <vadcop_final_proof.bin> -k zisk-fflonk/p1-build/provingKeySnark -o
   zisk-fflonk/proofs/fflonk -v`. Record the recursivef and final SNARK stages' times (log), peak
   memory, and the size of `snark_proof.bin` (expect 768 bytes of proof plus the public values).
3. **Verify** with the statement bound: `proofman-cli verify-snark -p <snark_proof.bin> -k
   zisk-fflonk/p1-build/provingKeySnark/final/final.verkey.json --publics-info
   zisk-fflonk/zisk-src/state-machines/publics.json --publics <json of the vadcop_final publics>
   --rootc zisk-fflonk/provingKey-poseidon1/zisk/vadcop_final/vadcop_final.verkey.json`.
4. Compute `sha256(programVK ‖ publicValues ‖ rootCVadcopFinal) mod r` yourself, as
   `ZiskEpochVerifier._publicInput` does, and check it equals the proof's public signal.

### M5. Verifier and gas (scratch Foundry project)

1. `forge init` in `zisk-fflonk/forge/`; copy `FflonkVerifier.sol`, `ZiskVerifier.sol` and
   `IZiskVerifier.sol` from M2. Record their pragma against `l1-contracts`' solc version. The
   calldata comes from the proof's JSON (`SnarkProof::convert_to_json`, which `verify-snark` uses)
   or `cargo-zisk-dev export-solidity-calldata` if it takes the proof.
2. Tests: `FflonkVerifier.verifyProof` accepts M4's proof; the generated `ZiskVerifier` accepts it
   with the program VK and public values; one flipped proof word is rejected.
3. `forge test --gas-report`: the gas of `verifyProof` and of the wrapper's verify, and the
   calldata bytes, against today's pilfflonk (about 277k gas plus 108k calldata). No `-vvvv`
   traces, never `--decode-internal`.

### M6. Scripts and records (commit)

1. `aztec-rs/scripts/zisk_fflonk.sh`: the commands M0-M4 actually ran, as subcommands (`fetch`,
   `build-proofman-cli`, `setup-snark`, `wrap`, `verify`), taking the proving key's directory as an
   argument so a Poseidon2 key slots in. A record of what worked, not a framework.
2. `ziskup.sh --poseidon1`: install the Poseidon1 **proving key only** (drop the 2.1 GB pilfflonk
   SNARK key, which nothing uses); adjust `zisk_runpod.sh` (`setup --poseidon1`, `prove
   --poseidon1`, `info`) and their comments, which claim that a Poseidon key alone enables
   `--plonk` (it takes a zkey SNARK key, which nothing publishes).
3. In the report, list the changes the root documents need (`RUNPOD_DEPLOY.md` around line 148,
   `ZISK_PRODUCTION_SETUP.md`); do not edit them.

## 4. Later (not in this plan)

### 4.1 Next steps on the Poseidon1 prototype
- **GPU pod:** the outer STARK with the stock GPU release and the Poseidon1 key, and `prove-snark
  --gpu` (a CUDA build of `proofman-cli`), for proof times. With `--gpu` only the `recursivef`
  runs on the GPU: proofman's GPU class for FFLONK (`FflonkFinalProverGPU`,
  `pil2-stark/src/starkpil/final_snark_proof_gpu.cuh`) wraps the CPU FFLONK prover, while PLONK
  has a CUDA prover (`pil2-stark/src/rapidsnark/plonk_prover_gpu.cuh`). Pod rules of
  `RUNPOD_DEPLOY.md`: normal run first, `--minimal-memory` only as a retry; no `execute`.
- **The chain:** a real epoch proof (blake3, `--pilfflonk`) as the outer guest's input. Option 1
  (`zisk-final`, which verifies `vadcop_final` and skips the inner pilfflonk wrap) as an
  alternative.
- **L1 integration:** an adapter for the 24-word proof, after the licence decision (1.5).
- **Production:** two key sets per epoch; a ZisK worker loads one set at startup
  (`ZISK_PRODUCTION_SETUP.md`). `prove-snark` runs outside ZisK's coordinator and workers.
- **Upstream:** ask ZisK whether `cargo-zisk` will expose FFLONK, and whether FFLONK is meant to
  be tested.

### 4.2 The Poseidon2 route
Nothing blocks it; everything it needs is public at the release's versions. Steps (ZisK's book,
"Build Setup", with `Poseidon2`):
1. ZisK's source at `v1.4.0-alpha` and, beside it, pil2-proofman at tag `v1.4.0-alpha` (the PIL
   compile includes its `pil2-components/lib/std/pil`, which the crates do not ship). Node 20 or
   later (the dev host has v26). Pin pil2-compiler to a commit (the setup crate names the branch
   `develop-0.15.0`).
2. Fixed data (`zisk-*-fixed-gen`), `proofman-setup compile-pil`, the pil-helpers, then
   `cargo-zisk-dev proofman-setup setup --airout pil/zisk.pilout --fixed-dir tmp/fixed
   --stark-structs setup/starkstructs.poseidon.json --hash Poseidon2 --recursive -b <dir>`. CPU;
   about 45-60 minutes by ZisK's book (not measured); 1-4 GB per recursive slot. Only
   `--gen-exps` (CUDA kernels for faster GPU proving) needs `nvcc`, not a GPU.
   `starkstructs.poseidon.json` has no hash setting; the book pairs it with Poseidon1, so check
   it suits Poseidon2. proofman's own CI builds a Poseidon2 key for its example the same way.
3. Const trees, then M2 to M5 with that key. proofman treats Poseidon1 and Poseidon2 alike
   (`proofman-common`, `hash_family.rs`) and has Poseidon2 code for CPU and CUDA
   (`proofman-starks-src`).
4. Costs against Poseidon1: the build itself, shipping our own key (about 20 GB with const trees)
   to pods, and no published key to compare against. The reason to choose it would be a faster
   outer proof on GPU, to measure against Poseidon1's.

## 5. Report

`/mnt/user-data/facundo/aztec-packages/ZISK_FFLONK_REPORT.md`, conclusion first:
- whether an fflonk proof was made and verified natively (`verify-snark`, statement bound) and in
  Solidity, and its size;
- the final circuit's size, the ptau used, the setup-snark phases' times, peak memory and disk;
- the zkey's and the SNARK key's sizes;
- the const trees', the outer STARK's and the wrap's times and peak memory, the steps, the program
  VK and rootC;
- the gas and calldata of the verifier and the wrapper, against pilfflonk;
- `proofman-cli`'s build (features, time), the proof conversion, and what of proofman's FFLONK
  path needed fixing, if anything;
- the npm versions setup-snark resolved (the pil2-compiler commit);
- what `~/.zisk` gained (the `find -newer` list) and what the work directory holds;
- the changes the root documents need (M6.3); what was not done and why; branch and commits.

## 6. Options for the final proof (survey of 2026-11-23)

### 6.1 Goals

The final proof on L1 should be:
1. **small**, ideally under 1 kB;
2. **cheap to verify** on L1;
3. made **without a trusted-setup ceremony of our own**. Reusing a public one is fine.

Where each proof kind stands:
- **pilfflonk** (today) meets 2 and 3, natively in ZisK, but not 1 (6,752 B).
- **FFLONK** meets all three. In ZisK it needs the extra Poseidon1 stage of this plan.
- **Groth16** meets all three only if a ceremony was already run for that exact circuit. ZisK cannot
  make it (`setup-snark` takes fflonk, plonk or pilfflonk only). SP1 can, but SP1 is ruled out as
  too slow.
- **Noir/UltraHonk** is ruled out: its proof is big and expensive to verify.

Since the route anyway recursively verifies something ZisK outputs (its pilfflonk proof), that
step does not have to run in ZisK. The survey looked for anything that verifies a ZisK output and
meets the three goals.

### 6.2 What limits the options

1. **Groth16 needs a ceremony per circuit** (a "phase 2"); only PLONK, FFLONK and halo2-KZG reuse a
   public universal setup (Hermez ptau, Aztec Ignition, Perpetual Powers of Tau). A new
   pilfflonk-verifier circuit proven with Groth16 would need its own ceremony, which goal 3 rules
   out. Groth16 with someone else's ceremony means proving through their fixed circuit, in
   practice another zkVM's wrap (SP1's, RISC Zero's).
2. **Verifying pilfflonk outside a zkVM is expensive.** In a BN254 circuit its scalar-field
   arithmetic is native and cheap. Its 12-term multi-scalar multiplication and its 2-pair pairing
   must be emulated: gnark measures one emulated BN254 pairing in a BN254 circuit at about 1.39M
   R1CS constraints. Its transcript makes 54 Keccak calls. The total is an estimated ~10M
   constraints (not measured). In ZisK, with precompiles, the same verifier is 303,911 steps.
3. **Nothing ready-made exists.** No published circom, gnark or halo2 circuit verifies a pilfflonk
   proof, and pilfflonk's own docs say it has no recursion support (`pilfflonk/docs/README.md`,
   "Scope").

### 6.3 Options

"est." marks an estimate; the other figures are published or measured.

| | Route | Final proof (kind, size) | L1 gas (verify + calldata) | Wrap on GPU | Setup reused | What we'd build | Main risk |
|---|---|---|---|---|---|---|---|
| **Today** | ZisK blake3 → pilfflonk | pilfflonk, 6,752 B | **~384k measured**: 276,860 verify through the adapter (266,942 for `verifyProof` alone) + 107,600 proof calldata (`L1_VERIFIERS_REPORT.md`) | Yes (proofman's pilfflonk GPU prover) | Hermez ptau | — | — |
| **A** | ZisK: pilfflonk guest under Poseidon1 → `proofman-cli prove-snark` (this plan) | FFLONK, 768 B | ~205k est.: 181.6k `verifyProof` (snarkjs FFLONK, 1 public, measured by proofman, `pilfflonk/docs/verifier.md`) + ~10k adapter (as today's) + ~12k proof calldata | **Partly**: `recursivef` on GPU, the FFLONK SNARK on CPU (section 4.1) | Hermez ptau | Setup and scripts only | FFLONK path untested in proofman's CI |
| **A′** | Same, PLONK via `cargo-zisk prove --plonk` | PLONK, 768 B | ~272–282k est.: ~250–260k `verifyProof` (snarkjs's PLONK verifier does 16–18 G1 scalar multiplications at 6,000 gas each to FFLONK's 5, on the same 113k pairing check: FFLONK's 181.6k plus ~66–78k; the benchmark paper's "FFLONK about 30% below PLONK" gives ~260k too) + ~10k adapter + ~12k proof calldata (24 words) | Yes (proofman's CUDA PLONK prover) | Hermez ptau | Nothing | Not in ZisK's CI either |
| **D** | ZisK: the **epoch guest itself** proven under Poseidon1, wrapped directly: PLONK (`cargo-zisk prove --plonk`) or FFLONK (`proofman-cli prove-snark`); no recursion guest, two stages | PLONK or FFLONK, 768 B | As A′ (PLONK, ~272–282k est.) or A (FFLONK, ~205k est.) | PLONK: yes. FFLONK: partly, as A | Hermez ptau | The SNARK key, `--plonk` in the scripts, a way to ship the key to pods (section 6.7) | **The epoch's proving time under Poseidon1 against blake3**, ZisK's default: not measured (section 6.8). Poseidon keys aggregate 3 proofs per recursion step, blake3 keys 2 |
| **B1** | gnark: a new pilfflonk-verifier circuit, gnark PLONK | PLONK, ~964 B (SP1 v6's gnark PLONK proof, measured) | ~310k: 295,629 verify + 14,608 proof calldata (SP1 v6's gnark PLONK, measured, `L1_VERIFIERS_REPORT.md`) | **No**: gnark's GPU backend (ICICLE) is Groth16 only; our SP1 run spent 553 s on gnark PLONK on CPU | Aztec Ignition (176 participants) | The circuit: emulated BN254 multi-scalar multiplication and pairing, Keccak | Size and CPU prover time |
| **B2** | halo2-KZG (Axiom's halo2-lib / snark-verifier) | halo2 KZG; size not found (probably over 1 kB, unchecked) | Not found | Not found | Perpetual Powers of Tau | The same circuit in halo2 | Size, effort |
| **C1** | ZKsync Airbender guest verifies pilfflonk → its FFLONK wrap | FFLONK (ZKsync's); size not found, likely about 768 B like snarkjs's | ~210k est.: ~200k verify (a FFLONK verifier, as snarkjs's) + ~12k calldata; ZKsync's own verifier not measured | Yes: ZKsync publishes a CUDA FFLONK prover (`fflonk-cuda`) | Aztec Ignition (per L2BEAT) | A guest; a third zkVM | Guest BN254 cost and pipeline time unknown |
| **C2** | RISC Zero guest verifies pilfflonk → Groth16 | Groth16, ~256 B | ~235–285k est.: ~230–280k verify (generic Groth16 figures; RISC Zero's own not found) + ~4k calldata (256 B) | Not found | RISC Zero's public ceremony (238 contributions) | A guest; another zkVM | Guest and wrap costs unknown |
| **C3** | SP1 (ruled out) | Groth16 ~260 B or PLONK 964 B (measured) | Groth16 ~270k per SP1's docs (calldata inclusion not stated); PLONK ~310k measured (295,629 + 14,608 calldata) | No, in our run: both wraps are gnark on CPU (`RUNPOD_DEPLOY.md`, run S2) | Groth16: Succinct's 7-person ceremony. PLONK: Aztec Ignition | A guest | Slow fixed wrap |

### 6.4 Ruled out

- **A circom/snarkjs pilfflonk verifier.** An emulated pairing in R1CS is millions of constraints,
  and the only circom pairing library found is for BLS12-381, not BN254. With PLONK or FFLONK the
  circuit is expected to outgrow the largest Hermez ptau (2^28; not sized). With Groth16 it fits,
  but needs its own ceremony.
- **Wrapping ZisK's blake3 STARK directly in another system.** blake3 is very expensive in
  circuits, and none of these systems has a blake3 precompile. pilfflonk is the right thing to
  verify outside ZisK.
- **ZKsync's Rust fflonk prover** (`zksync-crypto`, crate `fflonk`, Aztec Ignition setup). It gives
  FFLONK with no ceremony, but the verifier circuit would have to be written in franklin-crypto's
  older constraint system: B1's work with worse tooling.

### 6.5 Reading

- **A is the cheapest on gas** of the no-new-ceremony routes and needs no new code. Its FFLONK
  SNARK runs on CPU; its CPU time is not known (M2 and M4 would measure it).
- **Against today's ~384k** (measured), PLONK (A′) would cost ~272–282k and FFLONK (A) ~205k
  (both est., calldata included): savings of ~100–110k and ~180k per proof. Of PLONK's saving,
  ~95k is calldata (107.6k → ~12k) and only ~5–15k execution; FFLONK also saves ~70k of execution.
- **A′ is the only route whose whole wrap runs on GPU with stock tools**, for roughly 70k more gas
  than A (est.) and the same 768 B proof.
- **D is the closest to "a different parameter to ZisK"**: the same proofs and gas as A′ or A, with
  no recursion guest and no blake3 pilfflonk wrap. Its cost is the epoch's proving time under
  Poseidon1 instead of blake3, which one pod run measures with today's scripts (section 6.8). It is A's fallback if proofman's FFLONK path breaks.
- **B1 is the serious "not in ZisK" option**: a large emulated-pairing circuit to write and
  maintain, with a CPU-only prover taking minutes, for ~868 B and ~300k gas.
- **C1 is the only route with an FFLONK prover on GPU**, but ZKsync's FFLONK is for their own
  constraint system and cannot take ZisK's zkeys: it means adding Airbender as a third zkVM.

### 6.6 Decision

For now the prototype keeps **pilfflonk** on L1 (6,752 B; 276,860 gas plus 107,600 of calldata,
measured in `L1_VERIFIERS_REPORT.md`). This
plan (route A) and the alternatives above are kept for when the final proof is revisited. Next:
the measurement of section 6.8, which prices route D, with the user's go-ahead for the pod.

### 6.7 What our scripts support for a ZisK PLONK proof (routes A′ and D)

Not just a parameter: either route needs a Poseidon proving key (a blake3 proof cannot be wrapped
in PLONK), a PLONK SNARK key built once (`setup-snark --final-snark plonk` on the Poseidon1 proving
key, CPU, the 2^24 ptau; ZisK publishes none), and on L1 snarkjs's generated `PlonkVerifier.sol`
(GPL-3.0, as FFLONK's) with an adapter for 24 words instead of 211 and the new program VK and
rootC.

| Script | Has | Missing for PLONK |
| --- | --- | --- |
| `aztec-zisk prove` | `--pilfflonk` (runs `cargo-zisk-dev prove --pilfflonk`), `--aggregate`, `--proving-key`, `--proving-key-snark` | a `--plonk` branch in `prover_command` (`zisk/script/src/main.rs`), mirroring `--pilfflonk` |
| `zisk.sh prove` | `--aggregate [--minimal]` | any SNARK option (it has no `--pilfflonk` either) and `--proving-key` |
| `zisk_runpod.sh prove` | `--pilfflonk`; `--poseidon1`, which passes `--proving-key ~/.zisk/provingKey-poseidon1 --proving-key-snark ~/.zisk/provingKeySnark-poseidon1` | `--plonk`; and `provingKeySnark-poseidon1` holds the published pilfflonk key, the wrong one for PLONK |
| `zisk_runpod.sh setup`, `ziskup.sh` | download ZisK's published keys (`--poseidon1` adds the Poseidon1 proving key, its const trees and the unused Poseidon1 pilfflonk key) | a way to install a SNARK key we built: bundles carry the ELF, the inputs and the asm-cache, never keys |
| `l1-contracts` | `ZiskEpochVerifier` for pilfflonk (211 words, `IPilfflonkVerifier`) | a PLONK adapter and verifier |

### 6.8 First measurement: the epoch under Poseidon1 (pod; needs the user's go-ahead)

Route D's unknown is the epoch's proving time under the Poseidon1 proving key against the blake3
one. Today's scripts measure it with no change: `prove --aggregate` proves to `vadcop_final` and
does not use the SNARK key.

1. **Pod:** one GPU with 40 GB or more, as sessions J to M of `RUNPOD_DEPLOY.md` (Z20 failed
   initializing a chonk epoch on a 24 GB card). A bundle with two epochs already measured under
   blake3: chonk `epoch-32-sha256` (138.8 M steps) and `epoch-72-sha256` (259.8 M steps), the
   assembly emulator (`--asm`).
2. **Setup:** `zisk_runpod.sh setup --poseidon1`. It also downloads the Poseidon1 proving key
   (4.9 GB) and writes its const trees, and downloads the unused Poseidon1 pilfflonk key (2.1 GB).
   Record the setup time against a blake3-only setup.
3. **Proofs**, for each epoch, on the same pod, in this order:
   - `zisk_runpod.sh prove --job <epoch> --aggregate` (blake3, to `vadcop_final`);
   - `zisk_runpod.sh prove --job <epoch> --aggregate --poseidon1` (Poseidon1, to `vadcop_final`);
   - `zisk_runpod.sh prove --job <epoch> --pilfflonk` (blake3 with today's wrap, the pipeline to
     compare against; Z21 and Z22 measured it on another pod).

   Pod rules of `RUNPOD_DEPLOY.md`: the normal run first and `--minimal-memory` only as a retry
   after a failure; no `execute`.
4. **Record**, per run, the columns of `RUNPOD_DEPLOY.md` section 3.2: init (a first Poseidon1
   proof also pays its program setup and, if setup wrote no SNARK const files, the regeneration of
   the aggregation circuits' const pols; init is outside ZisK's proof time), execute,
   contributions, inner proofs, the final aggregation, ZisK's proof time, wall time, peak RAM and
   VRAM, the AIR instances, the proof's size; and the program VK under Poseidon1.
5. **What it answers:** Poseidon1's `vadcop_final` time against blake3's `vadcop_final` time
   (the cost of route D's first stage), and against blake3 with the pilfflonk wrap (today's
   pipeline). Still unknown afterwards: the PLONK wrap's time on GPU, which needs the PLONK SNARK
   key (section 6.7).

### 6.9 Sources

Local (pil2-proofman at `v1.4.0-alpha`): `pilfflonk/docs/verifier.md` (snarkjs FFLONK gas),
`pilfflonk/docs/README.md` (scope), `pil2-stark/src/starkpil/final_snark_proof_gpu.cuh` and
`pil2-stark/src/rapidsnark/plonk_prover_gpu.cuh` (GPU provers). This repository: `RUNPOD_DEPLOY.md`
(run S2, SP1's gnark wraps on CPU).

Web:
- gnark emulated pairing (Linea/Consensys): https://hackmd.io/@yelhousni/emulated-pairing
- gnark in-circuit PLONK verifier: https://pkg.go.dev/github.com/consensys/gnark/std/recursion/plonk
- gnark accelerated backends (ICICLE, Groth16 only): https://github.com/Consensys/gnark/tree/master/backend/accelerated
- SP1 proof types (sizes, gas): https://docs.succinct.xyz/docs/sp1/generating-proofs/proof-types
- SP1 security model (Ignition for PLONK, own Groth16 ceremony): https://docs.succinct.xyz/docs/sp1/security/security-model
- L2BEAT, SP1: https://l2beat.com/zk-catalog/sp1
- Benchmarking SNARK systems for the EVM (fflonk vs PLONK and Groth16 gas): https://arxiv.org/pdf/2409.01976
- snarkjs verifier gas estimates: https://hackmd.io/@nebra-one/ByoMB8Zf6
- Groth16 gas measurements: https://arxiv.org/pdf/2611.11567 (250,960 gas), https://arxiv.org/pdf/2603.26970 (~241k)
- RISC Zero on-chain verification: https://risczero.com/blog/on-chain-verification
- RISC Zero trusted setup ceremony: https://risczero.com/blog/verifying-risc-zeros-trusted-setup-ceremony
- ZKsync `fflonk-cuda`: https://lib.rs/crates/fflonk-cuda
- L2BEAT, Airbender (FFLONK wrap, Aztec Ignition): https://l2beat.com/zk-catalog/airbender, https://config-diff-v2.l2beat.com/pr-11383
- Airbender overview: https://docs.zksync.io/zk-stack/components/zksync-airbender
- L2BEAT, OpenVM (halo2 KZG, Perpetual Powers of Tau): https://l2beat.com/zk-catalog/openvmprover
- OpenVM halo2 wrapper: https://deepwiki.com/openvm-org/openvm/6.3-halo2-wrapper-and-evm-verifier
- ePrint 2024/640 (pairing residue check): https://eprint.iacr.org/2024/640
- BitVM (fflonk verifier listed as work in progress): https://github.com/BitVM/BitVM

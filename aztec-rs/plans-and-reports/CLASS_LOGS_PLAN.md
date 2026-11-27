# Contract class logs, bytecode commitments and contract instances: plan

A plan for an agent that has not seen the discussion behind it. Sections 1 to 4 give the context,
section 5 the design, section 7 the work. When you finish, write `CLASS_LOGS_REPORT.md` at the
repository root, in the form of `BLOBS_REPORT.md`.

## Contents

1. Where we are
2. The objective
3. Background: how a contract class is published today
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
(`avm-simulator-rs/crates/avm-sim-epoch`). It verifies every transaction's tx base proof, runs
public transactions on a Rust AVM simulator (`avm-sim-core`), does all tree insertions, builds
each checkpoint's blob data and proves that L1's blobs hold it. The reports at the repository
root describe each step: `HONK_VERIFIER_REPORT.md`, `EPOCH_PROGRAM_REPORT.md`,
`WORLD_STATE_REPORT.md`, `BLOBS_REPORT.md`. Read the last two before you start.

Three things are still unchecked in the epoch program, and this plan closes all three:

- **Contract class log fields.** When a transaction publishes a contract class, the class's
  bytecode travels beside the transaction as a list of fields and goes into the blob. The epoch
  program takes these fields as a hint and does not check them (`state.rs::class_log`). A
  proposer could publish garbage in place of a class's bytecode.
- **The bytecode a public call runs.** The simulator takes each contract class from recorded
  answers. It hashes the bytecode with SHA-256 but compares the digest with nothing
  (`avm-sim-core/src/contracts.rs`, `BatchBytecodes`). A prover could run any bytecode.
- **The contract instance a public call starts from.** The simulator checks that the instance
  is deployed (its deployment nullifier, against the checked trees). It does not check that the
  address derives from the instance, nor that the instance's current class id is the right one
  after class updates (`contracts.rs::get_contract_instance`). A prover could give a deployed
  address any class id, and so any bytecode, with that address's storage.

After this plan, nothing the contract DB answers is trusted.

The first two were left out because the checks, as the protocol defines them today, are Poseidon2 hashes
over about 3,000 fields: an estimated 12.6 M ZisK steps per class publication, against about 400
steps per field for the rest of the blob. The third was not yet done.

## 2. The objective

Change how a contract class's bytecode and its log are committed to, so that:

- the epoch program checks every contract class log that reaches a blob, with SHA-256;
- the simulator checks every bytecode it runs against the class id, with the same SHA-256;
- the simulator checks every contract instance it uses: the address derivation and the class
  updates, as the AVM circuit does;
- the private circuit that publishes a class no longer hashes the bytecode at all;
- the epoch program knows nothing about the contract class registry: no address, no event
  layout, no nullifier lookup.

Every fact is still checked by something: either the private circuit or the epoch program. A
transaction whose class log does not match its commitment is an invalid transaction, as one with
an invalid proof is. It is never included. There is no "revert and charge the fee" for it.

Then measure what it costs in the guests, and what the registry's private function saves.

## 3. Background: how a contract class is published today

### The registry

`noir-projects/fnd/noir-contracts/contracts/protocol/contract_class_registry_contract/src/main.nr`
has one private function, `publish(artifact_hash, private_functions_root,
public_bytecode_commitment)`. It:

1. loads the packed bytecode from a capsule (unconstrained): 3,000 fields
   (`MAX_PACKED_PUBLIC_BYTECODE_SIZE_IN_FIELDS`). Field 0 is the length in bytes. Each next field
   holds 31 bytes;
2. checks the packing and recomputes the commitment (`validate_bytecode.nr`): the length fits 32
   bits and the maximum, the bytecode is not empty, each field is below 2^248, the last field has
   zero bytes after the bytecode's end, and Poseidon2 over the used fields equals
   `public_bytecode_commitment`. **This is the first Poseidon2 pass over the bytecode**;
3. computes `class_id = Poseidon2(DOM_SEP__CONTRACT_CLASS_ID, artifact_hash,
   private_functions_root, public_bytecode_commitment)` and emits it as a nullifier;
4. emits a contract class log with the fields `[magic, class_id, version, artifact_hash,
   private_functions_root, packed bytecode...]` (`events/class_published.nr`).

### The log channel

`emit_contract_class_log` is in the registry's library,
`noir-projects/fnd/noir-contracts/contracts/protocol/aztec_sublib/src/context/private_context.nr`.
aztec-nr has its own copy in `labs/noir-projects/aztec-nr/aztec/src/context/private_context.nr`.
It:

1. pads the log to `CONTRACT_CLASS_LOG_SIZE_IN_FIELDS`;
2. takes the log's length as an unconstrained hint (the length without trailing zeros);
3. computes `log_hash = Poseidon2(padded log)`. **This is the second Poseidon2 pass**;
4. hands the fields to the PXE through an oracle (`notify_created_contract_class_log`);
5. pushes `LogHash { value: log_hash, length }` to the function's output.

The private kernel carries the log hash with the emitting contract's address, and charges DA gas
from `length`. It does not look at `value`. A transaction has at most one contract class log
(`MAX_CONTRACT_CLASS_LOGS_PER_TX`). For a transaction with public calls, the kernel puts the log
hash in the non-revertible or the revertible half; a reverted transaction drops the revertible
one.

Any contract may call `emit_contract_class_log`. In this repository only the registry and a
benchmarking test contract do.

### Who checks the fields

The fields are not in the proof. They travel in `Tx.contractClassLogFields`.

- **P2P** (`labs/yarn-project/p2p/src/msg_validators/tx_validator/data_validator.ts`,
  `#hasCorrectContractClassLogs`) recomputes the Poseidon2 log hash for every transaction that
  has a class log, and requires the length to be the trimmed length.
- **The old tx base circuits** (`rollup-lib/src/tx_base/components/private_tail_validator.nr`,
  `validate_contract_class_logs`) do the same. The new tx base circuits, which only verify the
  Chonk proof, do not.
- **The epoch program** does not: the fields are an unchecked hint.

### Who uses the bytecode commitment

- **The AVM.** To run a public call it takes the instance's class id, the class (artifact hash,
  private functions root, bytecode) and checks that the class id derives from them. The AVM
  circuit hashes the bytecode with Poseidon2 for that. The C++ fast simulation, which the node
  uses to build blocks, skips the hash (`vm2/simulation/standalone/pure_bytecode_manager.cpp`).
  The Rust simulator computes a SHA-256 and discards it.
- **TypeScript.** `computePublicBytecodeCommitment`
  (`labs/yarn-project/stdlib/src/contract/contract_class_id.ts`) is behind every class id that
  wallets, the PXE, the archiver and the public simulator compute.
- **C++.** `aztec::compute_public_bytecode_commitment`
  (`barretenberg/cpp/src/barretenberg/aztec/contract_hashing.hpp`), used by `bbapi_aztec.cpp`,
  the AVM fuzzer and test helpers.

### From an address to its code

Every call has to answer which code runs at an address. The chain is address, instance, class
id, code. It is enforced in two places:

- **Private calls: the private kernel** (`private-kernel-lib/.../validate_contract_address.nr`).
  It goes from the function's VK to the private functions root, the class id and the address,
  and checks class updates with a public data read. This is inside the Chonk proof, so the tx
  base proofs cover it. It takes the bytecode commitment as an opaque hint.
- **Public calls: the AVM.** In the new architecture this is the Rust simulator in the guest.
  The `GETCONTRACTINSTANCE` opcode goes through the same lookup.

What the C++ AVM proves for a public call, and what the Rust simulator does today:

| Step | C++ AVM | Rust simulator |
| --- | --- | --- |
| The instance is deployed (deployment nullifier) | `contract_instance_manager.cpp` | checked, against the checked trees |
| Protocol contracts (derived address list, no updates) | `contract_instance_manager.cpp` | checked |
| The address derives from the instance | `address_derivation.cpp` | not checked |
| The current class id is the right one after updates | `update_check.cpp` | not checked |
| The class id derives from the class | `class_id_derivation.cpp` | not checked |
| The bytecode matches the commitment | `bytecode_hashing.cpp`, Poseidon2 | not checked |

All five files are in `barretenberg/cpp/src/barretenberg/vm2/simulation/gadgets/`.

### Nothing in the protocol reads a class log

Only the archiver interprets class logs. It keeps those from the registry's address that start
with the magic value (`ContractClassPublishedEvent.isContractClassPublishedEvent`) and stores the
class. The AVM never reads a log. It trusts a class through its registration nullifier and the
class id derivation. This is why the kernel does not need to restrict who emits class logs, and
this plan keeps it so.

## 4. What changes, and what does not

| | Today | After this plan |
| --- | --- | --- |
| Bytecode commitment | Poseidon2 over the packed bytecode, in the registry's circuit | SHA-256 over the published payload, not computed in any circuit |
| Class log hash | Poseidon2 over the whole padded log, in the emitting circuit | Poseidon2 over 5 header fields and the payload's SHA-256 digest: 2 permutations |
| Who checks the log's fields | P2P and the old tx base, with Poseidon2 | P2P and the epoch program, with SHA-256 |
| Who checks the bytecode a call runs | the AVM circuit, with Poseidon2 | the Rust simulator in the guest, with SHA-256 |
| Who checks the instance a call starts from | the AVM circuit | the Rust simulator in the guest, with the same formulas |
| Packing checks (length, top bytes, trailing bytes, not empty) | in the registry's circuit | none: any payload decodes to some bytecode (section 5) |
| Log length | the trimmed length, a hint | the header plus the payload, a hint that the published fields must match |

Not changed:

- the class id formula, `Poseidon2(separator, artifact_hash, private_functions_root, commitment)`;
- the address derivation and the class update rules: the simulator follows the C++ AVM;
- the registration nullifier, and everything that reads it;
- the private kernels and the new tx base circuits: their VKs must not change. The kernel takes
  the bytecode commitment as an opaque hint (`validate_contract_address.nr`) and does not look
  at the log hash's value;
- the blob layout of a class log: the contract address, then the log's first `length` fields;
- one contract class log per transaction at most.

Every class id changes value, because the commitment inside it does. So do contract addresses,
the protocol contracts hash and the genesis constants (section 10).

## 5. The design

### The channel

A contract class log is a **header** of 5 fields and a **payload** of `n` fields. Its `length` is
`5 + n`. A new protocol constant holds the 5 (`CONTRACT_CLASS_LOG_HEADER_LENGTH`, or the name the
constants file's conventions suggest).

```
payload_digest = sha256_to_field( be32(p_0) || be32(p_1) || ... || be32(p_{n-1}) )
log_hash       = Poseidon2( h_0, h_1, h_2, h_3, h_4, payload_digest )
```

- `be32(x)` is the field as 32 big-endian bytes.
- `sha256_to_field` is the first 31 bytes of the SHA-256, as a big-endian field. It is the Noir
  function of that name in `types/src/hash.nr`, L1's `sha256ToField`, and
  `avm-sim-epoch/src/blobs.rs::sha256_to_field`.
- `Poseidon2` is the plain `poseidon2_hash` of the six fields, as today's log hash has no
  separator. If an existing domain separator fits, use it and say so in the report.

**In the private function**, `emit_contract_class_log` takes the header, the payload, the payload
length and the payload digest. It constrains only:

- `log_hash`, from the header and the digest it was given;
- `5 <= length <= CONTRACT_CLASS_LOG_SIZE_IN_FIELDS`.

The payload, its length and its digest are not constrained against each other. The function
still passes the padded fields and `length` to the same oracle, so the PXE needs no change.

**What this proves.** The circuit proves "this contract emitted a log with this header, whose
payload has this digest and this length". Whoever publishes the fields must supply `length`
fields whose payload hashes to that digest. The contract cannot inspect the payload in its
circuit; it can use the digest.

### The registry

`publish` keeps its three arguments. It:

1. loads the packed bytecode from the capsule, as today;
2. takes the payload length `n = 1 + ceil(bytecode_length / 31)` from field 0, unconstrained;
3. computes the payload digest in an unconstrained function and asserts that it equals the
   `public_bytecode_commitment` argument. The assertion proves nothing, since the prover controls
   the unconstrained result. It makes a wrong argument fail during simulation, in the wallet,
   and not later at the node. Say so in the `Safety` comment;
4. computes the class id from `public_bytecode_commitment` and emits the nullifier, as today;
5. emits the log with the header `[magic, class_id, version, artifact_hash,
   private_functions_root]`, the payload, `n`, and `public_bytecode_commitment` as the digest.

So **the bytecode commitment of a class is the payload digest of its log**. The circuit ties the
nullifier, the class id, the header and the digest together. The epoch program ties the digest to
the published fields. Nobody can register class X while publishing the bytecode of class Y.

`validate_bytecode.nr` and its tests go away. The payload is published with exactly `n` fields,
trailing zero fields included: there is no trimming.

### The epoch program: the channel check

For every contract class log that reaches the blob, from any contract:

1. the hint must have exactly `length` fields, and `5 <= length <=
   CONTRACT_CLASS_LOG_SIZE_IN_FIELDS`;
2. compute `payload_digest` over fields `5..length` and `log_hash` over fields `0..5` and the
   digest;
3. `log_hash` must equal the kernel's log hash value.

A failure rejects the epoch, as a wrong tx base proof does. The fields then go into the blob as
they do today. A class log that a reverted public transaction dropped is not checked and needs no
hint.

There is no emitter test, no magic value and no nullifier lookup.

### The simulator: the class check

When a public call needs a class, the contract DB supplies the artifact hash, the private
functions root and **the payload as it was published**: `32 * n` bytes. The simulator:

1. rejects a payload longer than a class log can hold;
2. computes `commitment = sha256_to_field(payload)`;
3. computes `Poseidon2(DOM_SEP__CONTRACT_CLASS_ID, artifact_hash, private_functions_root,
   commitment)` and requires it to equal the instance's current class id;
4. decodes the bytecode from the payload (below).

A failure is an error of the input (`SimulationError`), not a revert: a correct host never
produces it. The check runs once per class per epoch, where `BatchBytecodes` hashes today.
`ContractDb::get_bytecode_commitment` is no longer needed by this path.

The guest must hash the bytes it is given. It must not repack bytecode into fields itself: the
host supplies the payload.

### The simulator: the instance check

Before the class check, for every instance the simulator uses, as the C++ AVM does it
(`contract_crypto.cpp::compute_contract_address`, `update_check.cpp`):

**Address derivation.**

```
salted_init_hash = Poseidon2(DOM_SEP__SALTED_INITIALIZATION_HASH, salt, initialization_hash,
                             deployer, immutables_hash)
partial_address  = Poseidon2(DOM_SEP__PARTIAL_ADDRESS, original_class_id, salted_init_hash)
ivpk_hash        = Poseidon2(DOM_SEP__SINGLE_PUBLIC_KEY_HASH, ivpk.x, ivpk.y)
public_keys_hash = Poseidon2(DOM_SEP__PUBLIC_KEYS_HASH, nullifier_key_hash, ivpk_hash,
                             outgoing_viewing_key_hash, tagging_key_hash,
                             message_signing_key_hash, fallback_key_hash)
h                = Poseidon2(DOM_SEP__CONTRACT_ADDRESS_V3, public_keys_hash, partial_address)
address          = (h * G + ivpk).x                      on Grumpkin; ivpk must be on the curve
```

For a protocol contract, the derived value must equal its entry in the protocol contracts'
derived addresses, not its canonical address. Check these formulas against the C++ before you
write them; the C++ is the reference.

**The update check**, for a contract that is not a protocol contract:

```
slot      = Poseidon2(DOM_SEP__PUBLIC_STORAGE_MAP_SLOT, UPDATED_CLASS_IDS_SLOT, address)
hash      = storage of CONTRACT_INSTANCE_REGISTRY at slot + UPDATES_DELAYED_PUBLIC_MUTABLE_VALUES_LEN
if hash == 0:   current_class_id must equal original_class_id
else:           (metadata, pre, post) with Poseidon2(metadata, pre, post) == hash
                timestamp_of_change = low 32 bits of metadata; the rest fits its bit size
                pre, post: a zero stands for original_class_id
                current_class_id must be pre if timestamp_of_change > block timestamp, else post
```

- The read of `hash` is a public data read at the current state, checked against the trees as
  every other read is.
- The preimage needs no tree read: it is given by the host and checked against `hash`.
- The address derivation depends only on the instance, so it is done once per contract per
  epoch. The update check depends on the state and the block's timestamp, so it is done where
  the C++ AVM does it.

A failure of either check is an error of the input, as for the class check.

### Decoding a payload into bytecode

Nobody validates the payload when it is published, so every payload must decode to some
bytecode:

```
n         = number of payload fields
if n == 0:  the bytecode is empty
declared  = p_0 as an integer            (it may be as large as a field)
available = 31 * (n - 1)
len       = min(declared, available)
bytecode  = low 31 bytes of p_1 || low 31 bytes of p_2 || ...     cut to len bytes
```

- The top byte of each field is ignored.
- Bytes after `len` are ignored.
- A length larger than what was published is cut to what was published.

For a payload that a correct wallet made, this gives back the bytecode.

**Empty bytecode.** A call to a contract whose bytecode is empty succeeds at once, with empty
return data, and executes no instruction. It behaves as a contract whose only instruction is a
`RETURN` of nothing, without that instruction's gas. A top-level enqueued call to it succeeds.

Jumping or running past the end of non-empty bytecode already halts the call
(`FetchError::PcOutOfRange`). That does not change.

### The node side

- **`computePublicBytecodeCommitment`** (TypeScript) and
  **`aztec::compute_public_bytecode_commitment`** (C++) become the payload digest of the
  canonical packing: `[length, 31-byte chunks...]`, exactly `1 + ceil(length / 31)` fields.
- **`ContractClassLog.hash()`** becomes the new log hash. It needs the emitted length, which
  `ContractClassLogFields.hash()` does not have today.
- **The P2P validator** computes the new hash with the kernel's length. In place of the trimmed
  length rule it requires `5 <= length <= CONTRACT_CLASS_LOG_SIZE_IN_FIELDS` and zero fields
  after `length`.
- **`ContractClassPublishedEvent.fromLog`** decodes with the rule above: it cuts the length; it
  does not throw. Today a failed decode makes the archiver skip the class.
- **aztec-nr's `emit_contract_class_log`** and the benchmarking contract take the new form.

### A test vector for all four languages

Fix one bytecode (a few hundred bytes, not a multiple of 31) and one header. Record its payload
digest and its log hash once, and assert the same values in Noir, TypeScript, C++ and Rust.

## 6. Decisions

Made by the user:

| Question | Decision |
| --- | --- |
| Bytecode hash | SHA-256, unconstrained in the registry, checked by the protocol side |
| A class log that does not match | The transaction is invalid and never included. An epoch that contains one cannot be proven. No revert-and-charge |
| Registry knowledge in the epoch program | None. It must not test the emitter |
| Bytecode length field | Not checked at publication; the AVM's decoding handles it |
| Empty bytecode | Allowed; public execution is a no-op, as executing a return |
| Top byte of a payload field | Not checked; the fields are read as bytes |
| Bytes after the bytecode's end | Copy only `length` bytes |
| Genesis constants | May be regenerated for this plan |
| The node stack | May be changed |
| The old path: the old rollup circuits, the AVM circuit | May be changed where this plan breaks it: either moved to its final form, or deleted so that things build cleanly |
| The contract instance checks | In this plan, as a milestone |

**The old path, in practice.** Take the smallest change that leaves the tree building and its
tests meaningful:

- where old code only needs the new hash to keep working, give it the new hash;
- where a check has no place in the new architecture, delete it with its tests. Examples: the
  old tx base's `validate_contract_class_logs`, and the AVM circuit's Poseidon2 bytecode
  hashing;
- do not change the private kernels or the new tx base circuits;
- the old rollup circuits' VKs may change as a result. Let the build regenerate what it
  regenerates; do not run `chonk_inputs.sh update`;
- list in the report every piece you changed or deleted, and why.

Made in this plan, open to the user's review:

| Question | Decision | Reason |
| --- | --- | --- |
| How the circuit ties the log to the class | A 5-field header hashed in the circuit with the payload digest | Without it, the nullifier and the log are unrelated once both hashes are unconstrained |
| Log length | Explicit, header plus payload, no trimming | The digest must cover exactly the published payload; trimming makes that depend on trailing zeros |
| What the simulator is given | The payload as published, not the bytecode | So that a malformed payload still has a defined bytecode, and the guest does no repacking |
| A declared length above the published bytes | Cut to the published bytes | No allocation larger than what was published. `bufferFromFields` pads with zeros today; the node must follow the new rule |
| Logs of reverted transactions | Not checked | They do not reach the blob |

## 7. What to do now

### Before you start

1. **The tree.** `git status` must show nothing but ` M labs` and the untracked documents. If
   it shows someone else's changes, do not touch those files; ask the user if they block you.
2. **Permissions the user gave for this plan:**
   - regenerating the genesis constants, with the script and never by hand;
   - changing the node stack, inside `labs/` through the patch series;
   - changing or deleting code of the old path (the old rollup circuits, the AVM circuit and
     its simulation with event collection, their tests) where this plan breaks it (section 6).

   Not given: `chonk_inputs.sh update` and `pin-standard-build`.
3. **Read** `avm-simulator-rs/scripts/gen_epoch_fixture.sh` and
   `avm-simulator-rs/scripts/epoch_fixture.test.ts`. The fixture already records
   `contractClassLogFields` for a transaction that has a class log.
4. **Find out, and write down for the report:**
   - which C++ simulation the fixture's node uses to build blocks and to collect AVM hints.
     The fast simulation does not hash bytecode. The simulation with event collection does, with
     Poseidon2, in `vm2/simulation/gadgets/bytecode_hashing.cpp`;
   - whether the fixture's run executes the old tx base circuits on its transactions. If it
     does, a class publication fails there after this plan, and the old circuit needs the
     change section 6 allows;
   - the gate count of the registry's `publish` today, with the tree's `nargo` and `bb`.

### Part A: the guest side

Part A changes `avm-simulator-rs`, and adds one constant to `constants.nr` with its generated
copies. Milestones 1 and 2 are tested on synthetic data and do not change what the fixtures
check. Milestone 3 adds checks that today's fixtures must pass. So every commit's tests pass
without any change to the contracts or the node.

#### Milestone 1: the functions

1. `sha256_to_field` where both `avm-sim-core` and `avm-sim-epoch` can use it. Move it; do not
   copy it.
2. The payload digest and the log hash of section 5.
3. The decoding of a payload into bytecode.
4. The class check: payload to commitment to class id.
5. The header length among the generated protocol constants, as `081b7c361a` did for the blob
   constants. It comes from `constants.nr`, so this step adds the constant there.

**Tests:**

- the test vector of section 5, with values computed independently (a few lines of Python or
  TypeScript in the scratchpad);
- decoding: a canonical payload gives back its bytecode, for lengths 0, 1, 30, 31, 32, 62 and a
  full-size one; no fields; a declared length above the published bytes; a declared length that
  does not fit 64 bits; non-zero top bytes; non-zero bytes after the end;
- the class check accepts a class made with the canonical packing and rejects one changed byte,
  a wrong artifact hash and an oversized payload.

#### Milestone 2: empty bytecode

A call to empty bytecode succeeds with empty return data. Find where the simulator starts a
call's execution (`execution.rs`, `tx_execution.rs`).

**Tests:** a nested call to an empty contract returns success and the caller continues; a
top-level enqueued call to it succeeds; return data is empty; the gas the call consumed is what
the caller's `CALL` charged and nothing else.

Milestone 2 changes behaviour that the C++ simulator does not share. Check that no existing
fixture or test calls an empty contract.

#### Milestone 3: the contract instance

The two checks of section 5, "The simulator: the instance check". They need no change to the
contracts or the node, and the fixtures' instances must pass them as they are.

1. **Address derivation**, as a function of the instance, with the on-curve check of the
   incoming viewing key. The Grumpkin point and the MSM are in `avm-sim-crypto`
   (`grumpkin.rs`, `msm.rs`); the domain separators are among the generated constants.
2. **The update check**, as a function of the address, the instance, the block's timestamp and
   the world state. Follow `update_check.cpp` step by step, including the two range checks on
   the metadata.
3. **Wire both into `get_contract_instance`** (`contracts.rs`), for the bytecode retrieval and
   for the `GETCONTRACTINSTANCE` opcode. A protocol contract is derived against its entry in
   the protocol contracts' derived addresses, and has no update check, as today.
4. **Derive each address once per epoch.** Keep what was derived beside `BatchBytecodes`, and
   compare the instance's fields on a later retrieval. The update check is not cached: it
   depends on the state and the timestamp.

**The update check's read needs a witness.** Find out whether the AVM hints hold the public data
read of the update slot: the C++ fast simulation has a `noop_update_check.hpp`, so they may
not. If they do not:

- the fixture test must record, from the world-state snapshot, the low leaf of the update slot
  of every contract the epoch's public transactions call, as it records the low leaves of the
  slots they write;
- the fixtures must be regenerated. You may wire the update check after milestone 6's fixture
  to regenerate once. Say which you did.

**Tests:**

- every instance of both fixtures derives its address, protocol contracts included;
- rejected: a changed salt, deployer, initialization hash, immutables hash, original class id,
  each public key field, and an incoming viewing key off the curve;
- the update check on a synthetic state: never updated, with equal and with different class
  ids; an update scheduled after the block's timestamp, at it, and before it; a zero pre or
  post class id; a preimage that does not hash to the stored value; metadata beyond its bit
  size;
- on the fixtures: a public call whose instance carries another current class id is rejected.

**Measure** (ZisK, thin LTO): the steps of one address derivation, and of one update check for
a contract that was never updated. If the scalar multiplication dominates, say what a fixed
table for the generator would save. Do not build it in this plan.

### Part B: the contracts, the node and the fixture

Part B changes Noir, TypeScript and C++. Rebuild in dependency order, as the root `CLAUDE.md`
says. Changes inside `labs/` go through the patch series: commit inside `labs/` on top of the
applied series, run `labs-patches/bootstrap.sh export`, and commit the regenerated `.patch`
files. Never `git add labs`.

#### Milestone 4: the registry and the channel

1. `aztec_sublib`: `emit_contract_class_log` in its new form, and an unconstrained function for
   the payload digest. `types/src/hash.nr` has `sha256_to_field` for fixed-size input; the
   payload's size varies, so use the `sha256` library's variable-length function. If you add
   anything to the `types` crate, check that no private kernel VK changes.
2. `compute_public_bytecode_commitment` in `aztec_sublib/src/hash.nr`: remove it.
3. The registry: `main.nr`, `events/class_published.nr`; delete `validate_bytecode.nr`.
4. `types::compute_contract_class_log_hash` and its users in the old tx base
   (`private_tail_validator.nr`, `blob_data/tx_effect.nr`, the test fixture builder): change or
   delete them as section 6 allows, if the build or the fixture's run needs it.

**Tests:** the registry's own Noir tests; the test vector; `publish` with a wrong commitment
argument fails in simulation.

**Measure:** the gate count of `publish` before and after.

#### Milestone 5: the node

The list of section 5, "The node side". Then:

1. the public simulator's contract DB (`simulator/src/public/public_db_sources.ts`) and the
   archiver follow from `computePublicBytecodeCommitment`; check each caller;
2. the tx effects tree leaf (`stdlib/src/tx/tx_effect.ts`) uses the log hash; it follows from
   `ContractClassLog.hash()`;
3. regenerate the genesis constants with
   `noir-projects/fnd/scripts/regenerate_genesis_constants.sh --fixtures`. The user allowed it
   for this plan. Never edit them by hand;
4. unit tests of the packages you changed. Update snapshots that hold class ids or addresses. Do
   not update `aztec/src/{mainnet,testnet}_compatibility.test.ts`: they record deployed
   networks, and they will fail. Do not run `pin-standard-build`.

**Tests:** the test vector in TypeScript and C++; the P2P validator accepts a correct log and
rejects a changed payload field, a changed header field, a wrong length and non-zero fields
after the length; `fromLog` on a payload with a declared length above the published bytes.

#### Milestone 6: the fixture

1. In the fixture test, inside the recorded blocks:
   - a transaction that publishes a class and deploys an instance of it. Use a small contract
     with a public function;
   - in a later block, a transaction that calls that public function.
2. Regenerate `testdata/epoch` and `corpus/epoch-32` as `gen_epoch_fixture.sh` does.
3. The fixture's contract classes carry the payload, not the bytecode. Make the conversion on
   the host, where the input is built.

The registry's private function is proven on the client in this test. Note how long the
publishing transaction takes to prove, against a transfer.

#### Milestone 7: the checks in the epoch program

1. `state.rs::class_log`: the channel check of section 5. Remove the "unchecked" marks in
   `input.rs`, `lib.rs`'s "what it does not do yet" and `output.rs`'s table.
2. The simulator's class check, in the guest and in the native run.
3. The update check, if milestone 3 left its wiring for the regenerated fixture.

**Tests** (`avm-sim-tests/tests/epoch.rs`):

- both fixtures run, and the blob fields still equal the node's, field for field;
- rejected: one changed payload field, one changed header field, a hint one field short, one
  field long, and a class log without its hint;
- rejected: a class whose payload differs in one byte from the published one, for the class the
  fixture publishes and for the token's;
- the call to the class published inside the epoch runs, and its result equals the node's.

#### Milestone 8: the guests, measured

1. `zisk.sh check` and `sp1.sh check`; both guests commit the native digest on both fixtures.
2. Measure, in ZisK (thin LTO for the split, the default build for totals, `--no-dma` as the
   earlier reports) and in SP1:
   - the channel check, for the fixture's publication and for a synthetic log of the largest
     size;
   - the class check and the decoding, per class and per byte;
   - the instance checks: the address derivation per contract, the update check per retrieval;
   - the epoch totals against `BLOBS_REPORT.md`'s. The fixtures hold new transactions, so say
     what is comparable.
3. If the decoding's copy is a visible share of a class's cost, say so. Do not optimise it in
   this plan.

Estimates to compare with, not measured: 0.3 to 0.5 M ZisK steps for the SHA-256 of the largest
payload, from the 107 steps per 32-byte field that `BLOBS_REPORT.md` measured for Keccak; and
about 21 k steps for the two Poseidon2 permutations of the log hash.

#### Milestone 9: the report

`CLASS_LOGS_REPORT.md`, in the form of `BLOBS_REPORT.md`: status, commits, conclusion, numbers,
each milestone, what changed from the plan, risks as they stand. Include:

- what Part B broke that this plan did not fix: tests, the old rollup path, the AVM circuit;
- a table of every answer of the contract DB and what checks it now. Nothing should be left
  unchecked; if something is, say what;
- the `publish` gate counts and the proving time.

## 8. Order of commits

One change per commit, each with passing tests for what it touches:

1. `sha256_to_field` moved; the header length constant.
2. The payload digest, the log hash and the decoding, with the test vector.
3. The class check as a function.
4. Empty bytecode in the simulator.
5. The address derivation, then the update check, then both in `get_contract_instance`. If the
   update check needs the fixture regenerated, its wiring moves after the fixture.
6. `aztec_sublib` and the registry.
7. TypeScript: the commitment, the log hash, the P2P validator, `fromLog` (as patches).
8. C++: the commitment.
9. aztec-nr and the benchmarking contract (as a patch).
10. The genesis constants.
11. The fixture test, then the regenerated fixture.
12. The channel check in the epoch program.
13. The class check in the simulator.
14. The guests' documentation and lockfiles, if they change.

Commits 7 to 10 may have to be ordered differently for the tree to build at each one. Say what
you did.

## 9. What is done later

1. **The C++ simulator.** It must follow the decoding rule and the empty-bytecode rule, or the
   node and the guest disagree on a malformed class. A correct wallet never publishes one.
2. **The rest of the old rollup circuits and the AVM circuit.** This plan changes or deletes
   only what it breaks. Removing the old architecture as a whole is separate work.
3. **A class update on a fixture.** The update check is tested on synthetic state only, unless
   a fixture with an updated contract is easy to make. An update takes effect after a delay, so
   it may not fit an end-to-end test.
4. **A fixed table for the Grumpkin generator** in the address derivation, if the measurement
   says the scalar multiplication is worth it.
5. **A class published and called in one epoch** is hashed twice: once as a log, once as a
   class. The second hash could be skipped.
6. **Reading the bytecode without the copy.** The interpreter could read the payload in place,
   skipping each field's top byte.
7. **Documentation** of the channel for contract developers, and the changelog entries, when
   this goes to the real stack.

## 10. Risks

- **Everything derived from a class id moves.** Contract addresses, the protocol contracts
  hash, the genesis constants, test snapshots, the deployed-network pins and the standard
  contracts' addresses. The pins fail on purpose. If something needs `pin-standard-build` or
  `chonk_inputs.sh update` to pass, leave it failing and report it.
- **The old rollup path.** Any test that publishes a class and runs the old tx base circuits
  fails, because the log hash is no longer Poseidon2 over the fields. Section 6 says what you
  may do about it. The amount of old code and tests this touches is not known; if it grows
  beyond the tx base's class log check and its tests, say so in the report before going
  further.
- **The AVM circuit path.** The simulation with event collection asserts the Poseidon2
  commitment. With SHA-256 class ids it fails, so AVM proving and its tests break. Section 6
  applies here too. If hint collection for the fixture goes through it, remove the assertion
  there first.
- **SHA-256 in Brillig.** The registry's unconstrained digest hashes up to 96 KB in the PXE's
  simulation. Measure it. If it is slow, the digest can come from the wallet alone, without the
  assertion.
- **Trailing zero fields are now published.** A bytecode whose last packed field is zero used to
  be trimmed. Check `bufferFromFields`'s zero padding and the archiver's reconstruction against
  the new exact length.
- **The node and the guest disagree** on malformed payloads and empty bytecode until the C++
  simulator follows (section 9, item 1).
- **The update check's read has no witness.** The node's fast simulation may skip the update
  check, so the AVM hints may not hold that read. Milestone 3 says what to do. The trees take a
  low leaf from the leaves they hold, or else from the start state (`WORLD_STATE_REPORT.md`,
  "The witness"), so recording the start state's low leaf for each update slot is enough.
- **The update check is tested on synthetic state only.** No fixture has an updated contract.
  The C++ gadget and its test (`update_check.test.cpp`) are the reference for the cases.
- **The address derivation's cost.** Grumpkin has no curve precompile in either zkVM. A rough
  estimate is 100 to 200 k ZisK steps per contract, not measured. It is paid once per contract
  per epoch.
- **A wrong tie in the circuit.** The registry must use the same value as the class id's
  commitment and as the log's digest. A Noir test must check it on the function's outputs: the
  emitted nullifier is the class id derived from the digest inside the emitted log hash, and the
  log's header holds that class id.

## 11. How to work in this repository

These are standing instructions from the user; follow them without asking again.

- **Resources:** heavy runs use at most 32 CPUs and 50 GB of memory:
  `systemd-run --user --scope -p CPUQuota=3200% -p MemoryMax=50G ...`. Do not look into what else
  runs on the host.
- **zkVM guests:** rebuild only when it is worth it. Iterate with `zisk.sh --thin-lto` and confirm
  final numbers with the default build. Do not rebuild ZisK itself. No zkVM proving or aggregation
  unless asked.
- **Commits:** local only, conventional commits, one change per commit. Never push, never amend,
  no `Co-Authored-By` trailer. Stage named files or `git add -u`, then `git restore --staged labs`.
  Never `git add labs`.
- **Changes inside `labs/`** only through the patch series (`labs-patches/README.md`). The
  fixture test's source stays in `avm-simulator-rs/scripts/` and is copied in for the run.
- **Other agents' work:** a file with changes you did not make is someone else's. Do not revert,
  stage or overwrite it; ask the user if it blocks you.
- **Plan and report documents** stay untracked at the repository root.
- **Never without the user's permission:** updating VKs (`chonk_inputs.sh update`), regenerating
  genesis constants, `pin-standard-build`. For this plan the user allowed regenerating the
  genesis constants, and only that.
- **Third-party code** only in the scratchpad. Nothing new is linked into the guests except
  through `avm-sim-crypto`.
- **No subagents or workflows** unless the user asks.
- **Priorities:** working code and step costs over hardening. Compare at `HEAD`; do not rebuild
  old commits.
- **Use the tree's own tools:** `noir/noir-repo/target/release/nargo` and
  `barretenberg/cpp/build/bin/bb`, never globally installed ones.
- **End-to-end tests** run as `scripts/gen_epoch_fixture.sh` runs them. They need anvil.
- **Code comments:** only for a non-obvious why. Never describe a change against an older version.
- **A failing test** is assumed to be caused by your change until shown otherwise. For a bug fix,
  show the failing test first, then the fix.

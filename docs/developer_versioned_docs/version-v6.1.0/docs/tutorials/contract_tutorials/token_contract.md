---
title: Private Token Contract
sidebar_position: 1
tags: [privacy, tokens, intermediate]
description: Build a privacy-preserving token for employee mental health benefits that keeps spending habits confidential.
references: ["docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr", "docs/lines/v6/examples/ts/bob_token_contract/index.ts"]
---

## The Privacy Challenge: Mental Health Benefits at Giggle

Giggle (a fictional tech company) wants to support their employees' mental health by providing BOB tokens that can be spent at Bob's Psychology Clinic. However, employees have a crucial requirement: **complete privacy**. They don't want Giggle to know:

- How many BOB tokens they've actually used
- When they're using mental health services
- Their therapy patterns or frequency

In this tutorial, we'll build a token contract that allows Giggle to mint BOB tokens for employees while ensuring complete privacy in how those tokens are spent.

## Prerequisites

This is an intermediate tutorial that assumes you have:

- Completed the [Counter Contract tutorial](./counter_contract.md)
- A Running Aztec local network (see the Counter tutorial for setup)
- Basic understanding of Aztec.nr syntax and structure
- Aztec toolchain installed (`VERSION=6.1.0 bash -i <(curl -sL https://install.aztec.network/6.1.0)`)

If you haven't completed the Counter Contract tutorial, please do so first as we'll skip the basic setup steps covered there.

## What We're Building

We'll create BOB tokens with:

- **Public and Private minting**: Giggle can mint tokens in private or public
- **Public and Private transfers**: Employees can spend tokens at Bob's clinic with full privacy

### Project Setup

Let's create a simple yarn + aztec.nr project:

```bash
aztec new bob_token
cd bob_token
yarn init -y
# This is to ensure yarn uses node_modules instead of pnp for dependency installation
yarn config set nodeLinker node-modules
yarn add @aztec-labs/aztec.js@v6.1.0 @aztec-labs/accounts@v6.1.0 @aztec-labs/kv-store@v6.1.0 @aztec-labs/wallets@v6.1.0
```

:::tip Packages published in the last 24 hours
Yarn 4.15 and later refuse packages published less than a day ago by default, reporting them as "quarantined". If you install a release on its publication day, add this to `.yarnrc.yml`. It exempts only the versions this page installs, so a later publication still waits out the gate:

```yaml
npmPreapprovedPackages:
  - "@aztec-labs/*@6.1.0"
  - "@aztec-foundation/*@6.1.0"
```
:::

## Contract structure

The `aztec new` command created a workspace with two crates: a `bob_token_contract` crate for your smart contract code and a `bob_token_test` crate for Noir tests. In `bob_token_contract/src/main.nr` we have a proto-contract. Let's replace it with a simple starting point:

```rust
use aztec::macros::aztec;

#[aztec]
pub contract BobToken {
    // We'll build the mental health token here
}
```

:::note Clear the scaffold's placeholder test
The scaffolded `bob_token_test/src/lib.nr` imports the default contract name (`Main`) we just replaced above, so it now fails to compile. Tests aren't used in this tutorial — replace its contents with a single-line stub so `aztec compile` stays clean:

```rust
// Tests are out of scope for this tutorial. See https://docs.aztec.network/developers/docs/aztec-nr/testing_contracts for examples.
```
:::

The `#[aztec]` macro transforms our contract code to work with Aztec's privacy protocol.

Make sure the Aztec.nr library is listed as a dependency in `bob_token_contract/Nargo.toml`:

```toml
[package]
name = "bob_token_contract"
type = "contract"

[dependencies]
aztec = { git = "https://github.com/aztec-labs-eng/aztec-nr", tag = "v6.1.0", directory = "aztec" }
```

Since we're here, let's import more specific stuff from this library:

```rust
#[aztec]
pub contract BobToken {
    use aztec::{
        macros::{functions::{external, initializer, only_self}, storage::storage},
        messages::delivery::MessageDelivery,
        protocol::address::AztecAddress,
        state_vars::{Map, Owned, PublicMutable},
    };
}
```

These are the different macros we need to define the visibility of functions, and some handy types and functions.

:::note
You may see "unused import" warnings from your IDE or compiler for `only_self`, `MessageDelivery`, and `Owned`. That's expected at this stage — we'll start using them in Part 2 when we add the private half of the contract.
:::

## Building the Mental Health Token System

### The Privacy Architecture

Before we start coding, let's understand how privacy works in our mental health token system:

1. **Public Layer**: Giggle mints tokens publicly - transparent and auditable
2. **Private Layer**: Employees transfer and spend tokens privately - completely confidential
3. **Cross-layer Transfer**: Employees can move tokens between public and private domains as needed

This architecture ensures that while the initial allocation is transparent (important for corporate governance), the actual usage remains completely private.

:::info Privacy Note
In Aztec, private state uses a UTXO model with "notes" - think of them as encrypted receipts that only the owner can decrypt and spend. When an employee receives BOB tokens privately, they get encrypted notes that only they can see and use.
:::

Let's start building! Remember to import types as needed - your IDE's Noir extension can help with auto-imports.

## Part 1: Public Minting for Transparency

Let's start with the public components that Giggle will use to mint and track initial token allocations.

### Setting Up Storage

First, define the storage for our BOB tokens:

```rust
#[storage]
struct Storage<Context> {
    // Giggle's admin address
    owner: PublicMutable<AztecAddress, Context>,
    // Public balances - visible for transparency
    public_balances: Map<AztecAddress, PublicMutable<u64, Context>, Context>,
}
```

This storage structure allows:

- `owner`: Stores Giggle's admin address (who can mint tokens)
- `public_balances`: Tracks public token balances (employees can verify their allocations)

:::tip Why Public Balances?
While employees want privacy when spending, having public balances during minting allows:

1. Employees to verify they received their mental health benefits
2. Auditors to confirm fair distribution
3. Transparency in the allocation process

:::

### Initializing Giggle as Owner

When deploying the contract, we need to set Giggle as the owner:

```rust title="setup" showLineNumbers 
#[initializer]
#[external("public")]
fn setup() {
    // Giggle becomes the owner who can mint mental health tokens
    self.storage.owner.write(self.msg_sender());
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L34-L41" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L34-L41</a></sub></sup>


The `#[initializer]` decorator ensures this runs once during deployment. Only Giggle's address will have the power to mint new BOB tokens for employees.

### Minting BOB Tokens for Employees

Giggle needs a way to allocate mental health tokens to employees:

```rust title="mint_public" showLineNumbers 
#[external("public")]
fn mint_public(employee: AztecAddress, amount: u64) {
    // Only Giggle can mint tokens
    assert_eq(self.msg_sender(), self.storage.owner.read(), "Only Giggle can mint BOB tokens");

    // Add tokens to employee's public balance
    let current_balance = self.storage.public_balances.at(employee).read();
    self.storage.public_balances.at(employee).write(current_balance + amount);
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L43-L53" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L43-L53</a></sub></sup>


This public minting function:

1. Verifies that only Giggle (the owner) is calling
2. Transparently adds tokens to the employee's public balance
3. Creates an auditable record of the allocation

:::info Real-World Scenario
Imagine Giggle allocating 100 BOB tokens to each employee at the start of the year. This public minting ensures employees can verify they received their benefits, while their actual usage remains private.
:::

### Public Transfers (Optional Transparency)

While most transfers will be private, we'll add public transfers for cases where transparency is desired:

```rust title="transfer_public" showLineNumbers 
#[external("public")]
fn transfer_public(to: AztecAddress, amount: u64) {
    let sender = self.msg_sender();
    let sender_balance = self.storage.public_balances.at(sender).read();
    assert(sender_balance >= amount, "Insufficient BOB tokens");

    // Deduct from sender
    self.storage.public_balances.at(sender).write(sender_balance - amount);

    // Add to recipient
    let recipient_balance = self.storage.public_balances.at(to).read();
    self.storage.public_balances.at(to).write(recipient_balance + amount);
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L55-L69" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L55-L69</a></sub></sup>


This might be used when:

- An employee transfers tokens to a colleague who's comfortable with transparency
- Bob's clinic makes a public refund
- Any scenario where privacy isn't required

### Admin Transfer (Future-Proofing)

In case Giggle's mental health program administration changes:

```rust title="transfer_ownership" showLineNumbers 
#[external("public")]
fn transfer_ownership(new_owner: AztecAddress) {
    assert_eq(
        self.msg_sender(),
        self.storage.owner.read(),
        "Only current admin can transfer ownership",
    );
    self.storage.owner.write(new_owner);
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L71-L81" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L71-L81</a></sub></sup>


## Your First Deployment - Let's See It Work

### Compile Your Contract

You've written enough code to have a working token! Let's compile and test it:

```bash
aztec compile
```

### Generate TypeScript Interface

```bash
aztec codegen target --outdir artifacts
```

You should now have a nice typescript interface in a new `artifacts` folder. Pretty useful!

### Deploy and Test

Create `index.ts`. We will connect to our running local network and its wallet, then deploy the test accounts and get three wallets out of it. Ensure that your local network is running:

```bash
aztec start --local-network
```

Then we will use the `giggleWallet` to deploy our contract, mint 100 BOB to Alice, then transfer 10 of those to Bob's Clinic publicly... for now. Let's go:

```typescript
import { BobTokenContract } from "./artifacts/BobToken.js";
import { AztecAddress } from "@aztec-labs/aztec.js/addresses";
import { createAztecNodeClient } from "@aztec-labs/aztec.js/node";
import { getInitialTestAccountsData } from "@aztec-labs/accounts/testing";
import { EmbeddedWallet } from "@aztec-labs/wallets/embedded";

async function main() {
  // Connect to local network
  const node = createAztecNodeClient(
    process.env.AZTEC_NODE_URL ?? "http://localhost:8080",
  );

  // `ephemeral: true` keeps PXE state in memory, so restarting the local
  // network won't leave this script pointing at stale block hashes.
  const wallet = await EmbeddedWallet.create(node, { ephemeral: true });

  const [giggleWalletData, aliceWalletData, bobClinicWalletData] =
    await getInitialTestAccountsData();
  const giggleAccountManager = await wallet.createSchnorrInitializerlessAccount(
    giggleWalletData.secret,
    giggleWalletData.salt,
    giggleWalletData.signingKey,
  );
  const aliceAccountManager = await wallet.createSchnorrInitializerlessAccount(
    aliceWalletData.secret,
    aliceWalletData.salt,
    aliceWalletData.signingKey,
  );
  const bobClinicAccountManager =
    await wallet.createSchnorrInitializerlessAccount(
      bobClinicWalletData.secret,
      bobClinicWalletData.salt,
      bobClinicWalletData.signingKey,
    );

  const giggleAddress = giggleAccountManager.address;
  const aliceAddress = aliceAccountManager.address;
  const bobClinicAddress = bobClinicAccountManager.address;

  const { contract: bobToken } = await BobTokenContract.deploy(wallet).send({
    from: giggleAddress,
  });

  await bobToken.methods
    .mint_public(aliceAddress, 100n)
    .send({ from: giggleAddress });

  await bobToken.methods
    .transfer_public(bobClinicAddress, 10n)
    .send({ from: aliceAddress });
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
```

Run your test:

```bash
npx tsx index.ts
```

:::tip

What's this `tsx` dark magic? `tsx` is a tool that compiles and runs TypeScript using reasonable defaults. `npx` will auto-install it if you don't have it. If you'd prefer to install it explicitly, run `yarn add -D tsx` first.

:::

:::tip Ephemeral PXE state

We pass `{ ephemeral: true }` to `EmbeddedWallet.create`. This tells the PXE to keep its state in memory instead of writing it to `pxe_data_*` / `wallet_data_*` folders on disk. If you ever stop and restart your local network (or wipe its state), the next run starts clean instead of failing with errors like `No local block hash for block number …` because on-disk PXE state no longer matches the chain.

For real applications you typically want persistent state, but for tutorials that spin up a fresh network each run, ephemeral is the safer default.

:::

### 🎉 Celebrate

Congratulations! You've just deployed a working token contract on Aztec! You can:

- ✅ Mint BOB tokens as Giggle
- ✅ Transfer tokens between employees
- ✅ Track balances publicly

But there's a problem... **Giggle can see everything!** They know:

- Who's transferring tokens
- How much is being spent
- When mental health services are being used

This defeats the whole purpose of our mental health privacy initiative. Let's fix this by adding private functionality!

## Part 2: Adding Privacy - The Real Magic Begins

Now let's add the privacy features that make our mental health benefits truly confidential.

### Understanding Private Notes

Here's where Aztec's privacy magic happens. Unlike public balances (a single number), private balances are collections of encrypted "notes". Think of it this way:

- **Public balance**: "Alice has 100 BOB tokens" (visible to everyone)
- **Private balance**: Alice has encrypted notes [Note1: 30 BOB, Note2: 50 BOB, Note3: 20 BOB] that only she can decrypt

When Alice spends 40 BOB tokens at Bob's clinic:

1. She consumes Note1 (30 BOB) and Note2 (50 BOB) = 80 BOB total
2. She creates a new note for Bob's clinic (40 BOB)
3. She creates a "change" note for herself (40 BOB)
4. The consumed notes are nullified (marked as spent)

:::info What is a nullifier?
A **nullifier** is a unique, one-way tag emitted when a private note is spent. The network adds it to a nullifier tree so the same note can't be spent twice, but because the nullifier is derived from secrets only the note's owner knows, nobody can link a nullifier back to the note it invalidated. See [State Management](../../foundational-topics/state_management.md#private-state) for more.
:::

In this case, all that the network sees (including Giggle) is just "something happening to some state in some contract". How cool is that?

### Updating Storage for Privacy

For something like balances, you can use a simple library called `balance_set` which abstracts away a custom private Note. A Note is at the core of how private state works in Aztec and you can read about it [here](../../foundational-topics/state_management.md). For now, let's add it by replacing the `[dependencies]` section in `Nargo.toml`:

```toml
[dependencies]
aztec = { git="https://github.com/aztec-labs-eng/aztec-nr", tag="v6.1.0", directory="aztec" }
balance_set = { git = "https://github.com/aztec-labs-eng/aztec-nr", tag = "v6.1.0", directory = "balance-set" }
```

Then import `BalanceSet` in our contract, below the other `use` lines:

```rust title="balance_set_import" showLineNumbers 
use balance_set::BalanceSet;
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L16-L18" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L16-L18</a></sub></sup>


We need to update the contract storage to have private balances as well:

```rust title="storage" showLineNumbers 
#[storage]
struct Storage<Context> {
    // Giggle's admin address
    owner: PublicMutable<AztecAddress, Context>,
    // Public balances - visible for transparency
    public_balances: Map<AztecAddress, PublicMutable<u64, Context>, Context>,
    // Private balances - only the owner can see these
    private_balances: Owned<BalanceSet<Context>, Context>,
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L21-L32" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L21-L32</a></sub></sup>


The `private_balances` use `BalanceSet` which manages encrypted notes automatically.

### Moving Tokens to Privateland

Great, now our contract knows about private balances. Let's implement a method to allow users to move their publicly minted tokens there:

```rust title="public_to_private" showLineNumbers 
#[external("private")]
fn public_to_private(amount: u64) {
    let sender = self.msg_sender();
    // This will enqueue a public function to deduct from public balance
    self.enqueue_self._deduct_public_balance(sender, amount);
    // Add to private balance
    self.storage.private_balances.at(sender).add(amount as u128).deliver(
        MessageDelivery::onchain_constrained(),
    );
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L83-L94" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L83-L94</a></sub></sup>


And the helper function:

```rust title="_deduct_public_balance" showLineNumbers 
#[external("public")]
#[only_self]
fn _deduct_public_balance(owner: AztecAddress, amount: u64) {
    let balance = self.storage.public_balances.at(owner).read();
    assert(balance >= amount, "Insufficient public BOB tokens");
    self.storage.public_balances.at(owner).write(balance - amount);
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L96-L104" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L96-L104</a></sub></sup>


By calling `public_to_private` we're telling the network "deduct this amount from my balance" while simultaneously creating a Note with that balance in privateland.

### Private Transfers

Now for the crucial privacy feature - transferring BOB tokens in privacy. This is actually pretty simple:

```rust title="transfer_private" showLineNumbers 
#[external("private")]
fn transfer_private(to: AztecAddress, amount: u64) {
    let sender = self.msg_sender();
    // Spend sender's notes (consumes existing notes)
    self.storage.private_balances.at(sender).sub(amount as u128).deliver(
        MessageDelivery::onchain_constrained(),
    );
    // Create new notes for recipient
    self.storage.private_balances.at(to).add(amount as u128).deliver(
        MessageDelivery::onchain_constrained(),
    );
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L106-L119" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L106-L119</a></sub></sup>


This function simply nullifies the sender's notes, while adding them to the recipient.

:::info Real-World Impact

When an employee uses 50 BOB tokens at Bob's clinic, this private transfer ensures Giggle has no visibility into:

- The fact that the employee is seeking mental health services
- The frequency of visits
- The amount spent on treatment

:::

### Checking Balances

Employees can check their BOB token balances without hitting the network by using utility unconstrained functions:

```rust title="check_balances" showLineNumbers 
#[external("utility")]
unconstrained fn private_balance_of(owner: AztecAddress) -> pub u128 {
    self.storage.private_balances.at(owner).balance_of()
}

#[external("utility")]
unconstrained fn public_balance_of(owner: AztecAddress) -> pub u64 {
    self.storage.public_balances.at(owner).read()
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L121-L131" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L121-L131</a></sub></sup>


## Part 3: Securing Private Minting

Let's make this a little bit harder, and more interesting. Let's say Giggle doesn't want to mint the tokens in public. Can we have private minting on Aztec?

Sure we can. Let's see.

### Understanding Execution Domains

Our BOB token system operates in two domains:

1. **Public Domain**: Where Giggle mints tokens transparently
2. **Private Domain**: Where employees spend tokens confidentially

The key challenge: How do we ensure only Giggle can mint tokens when the minting happens in a private function?

:::warning Privacy Trade-off

Private functions can't directly read current public state (like who the owner is). They can only read historical public state or enqueue public function calls for validation.

:::

### The Access Control Challenge

We want Giggle to mint BOB tokens directly to employees' private balances (for maximum privacy), but we need to ensure only Giggle can do this. The challenge: ownership is stored publicly, but private functions can't read current public state.

Let's use a clever pattern where private functions enqueue public validation checks. First we make a little helper function in public. Remember, public functions always run _after_ private functions, since private functions run client-side.

```rust title="_assert_is_owner" showLineNumbers 
#[external("public")]
#[only_self]
fn _assert_is_owner(address: AztecAddress) {
    assert_eq(address, self.storage.owner.read(), "Only Giggle can mint BOB tokens");
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L133-L139" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L133-L139</a></sub></sup>


Now we can add a secure private minting function. It looks pretty easy, and it is, since the whole thing will revert if the public function fails:

```rust title="mint_private" showLineNumbers 
#[external("private")]
fn mint_private(employee: AztecAddress, amount: u64) {
    // Enqueue ownership check (will revert if not Giggle)
    self.enqueue_self._assert_is_owner(self.msg_sender());

    // If check passes, mint tokens privately
    self.storage.private_balances.at(employee).add(amount as u128).deliver(
        MessageDelivery::onchain_constrained(),
    );
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L141-L152" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L141-L152</a></sub></sup>


This pattern ensures:

1. The private minting executes first (creating the proof)
2. The public ownership check executes after
3. If the check fails, the entire transaction (including the private part) reverts
4. Only Giggle can successfully mint BOB tokens

## Part 4: Converting Back to Public

For the sake of completeness, let's also have a function that brings the tokens back to publicland:

```rust title="private_to_public" showLineNumbers 
#[external("private")]
fn private_to_public(amount: u64) {
    let sender = self.msg_sender();
    // Remove from private balance
    self.storage.private_balances.at(sender).sub(amount as u128).deliver(
        MessageDelivery::onchain_constrained(),
    );
    // Enqueue public credit
    self.enqueue_self._credit_public_balance(sender, amount);
}

#[external("public")]
#[only_self]
fn _credit_public_balance(owner: AztecAddress, amount: u64) {
    let balance = self.storage.public_balances.at(owner).read();
    self.storage.public_balances.at(owner).write(balance + amount);
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L154-L172" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/bob_token_contract/src/main.nr#L154-L172</a></sub></sup>


Now you've made changes to your contract, you need to recompile your contract.

Here are the steps from above, for reference:

```bash
aztec compile
aztec codegen target --outdir artifacts
```

## Testing the Complete Privacy System

Before running the updated script, double-check your local network is still running:

```bash
aztec start --local-network
```

If you stopped it between parts of the tutorial, start it again here. Because we set `ephemeral: true` when creating the wallet, restarting the network is safe — the script won't try to reuse stale PXE state from a previous run.

Now that you've implemented all the privacy features, let's update our test script to showcase the full privacy flow:

### Update Your Test Script

Let's stop being lazy and add a nice little "log" function that just spits out everyone's balances to the console, for example:

```typescript
// at the top of your file
async function getBalances(
  contract: BobTokenContract,
  aliceAddress: AztecAddress,
  bobAddress: AztecAddress,
) {
  await Promise.all([
    contract.methods
      .public_balance_of(aliceAddress)
      .simulate({ from: aliceAddress })
      .then(({ result }) => result),
    contract.methods
      .private_balance_of(aliceAddress)
      .simulate({ from: aliceAddress })
      .then(({ result }) => result),
    contract.methods
      .public_balance_of(bobAddress)
      .simulate({ from: bobAddress })
      .then(({ result }) => result),
    contract.methods
      .private_balance_of(bobAddress)
      .simulate({ from: bobAddress })
      .then(({ result }) => result),
  ]).then(
    ([
      alicePublicBalance,
      alicePrivateBalance,
      bobPublicBalance,
      bobPrivateBalance,
    ]) => {
      console.log(
        `📊 Alice has ${alicePublicBalance} public BOB tokens and ${alicePrivateBalance} private BOB tokens`,
      );
      console.log(
        `📊 Bob's Clinic has ${bobPublicBalance} public BOB tokens and ${bobPrivateBalance} private BOB tokens`,
      );
    },
  );
}
```

Looks ugly but it does what it says: prints Alice's and Bob's balances. This will make it easier to see our contract working.

Now let's add some more stuff to our `index.ts`:

```typescript
async function main() {
    // ...etc
  await getBalances(bobToken, aliceAddress, bobClinicAddress);

  await bobToken.methods.public_to_private(90n).send({ from: aliceAddress });
  await getBalances(bobToken, aliceAddress, bobClinicAddress);

  await bobToken.methods
    .transfer_private(bobClinicAddress, 50n)
    .send({ from: aliceAddress });
  await getBalances(bobToken, aliceAddress, bobClinicAddress);

  await bobToken.methods.private_to_public(10n).send({ from: aliceAddress });
  await getBalances(bobToken, aliceAddress, bobClinicAddress);

  await bobToken.methods
    .mint_private(aliceAddress, 100n)
    .send({ from: giggleAddress });
  await getBalances(bobToken, aliceAddress, bobClinicAddress);
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
```

The flow is something like:

- Giggle mints Alice 100 BOB in public
- Alice transfers 10 BOB to Bob in public
- Alice makes the remaining 90 BOB private
- Alice transfers 50 of those to Bob, in private
- Of the remaining 40 BOB, she makes 10 public again
- Giggle mints 100 BOB tokens for Alice, in private

Let's give it a try:

```bash
npx tsx index.ts
```

You should see the complete privacy journey from transparent allocation to confidential usage. The final pair of log lines should look like:

```text
📊 Alice has 10 public BOB tokens and 130 private BOB tokens
📊 Bob's Clinic has 10 public BOB tokens and 50 private BOB tokens
```

If your output doesn't match, double-check that the local network is running and that you started this run with a fresh `aztec start --local-network`.

## Summary

You've built a privacy-preserving token system that solves a real-world problem: enabling corporate mental health benefits while protecting employee privacy. This demonstrates Aztec's unique ability to provide both transparency and privacy where each is most needed.

The BOB token shows how blockchain can enable new models of corporate benefits that weren't possible before - where verification and privacy coexist, empowering employees to seek help without fear of judgment or career impact.

### What You Learned

- How to create tokens with both public and private states
- How to bridge between public and private domains
- How to implement access control across execution contexts
- How to build real-world privacy solutions on Aztec

## Going Further: The AIP-20 Token Standard

The BOB token you built in this tutorial implements a simplified version of the patterns formalized in **AIP-20**, Aztec's fungible token standard. AIP-20 extends these patterns with commitment-based transfers for DeFi composability, recursive note consumption for large balances, and tokenized vault support (AIP-4626).

Read the full [AIP-20 standard reference](../../aztec-nr/standards/aip-20.md) for details, or explore all [Aztec Contract Standards](../../aztec-nr/standards/index.md).

### Continue Your Journey

- Explore [cross-chain communication](../../foundational-topics/ethereum-aztec-messaging/index.md) to integrate with existing health systems
- Learn about [account abstraction](../../foundational-topics/accounts/index.md) for recovery mechanisms

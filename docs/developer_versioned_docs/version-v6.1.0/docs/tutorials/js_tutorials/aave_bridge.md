---
title: "Deposit to Aave from Aztec"
sidebar_position: 2
description: "Build a cross-chain DeFi integration that deposits tokens into Aave from Aztec L2 and claims yield back."
tags: [defi, cross-chain, messaging, portals, advanced]
references: ["docs/lines/v6/examples/contracts/aave_bridge/src/main.nr", "docs/lines/v6/examples/ts/aave_bridge/contracts/AavePortal.sol", "docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts"]
---

## Why DeFi from Aztec?

Imagine you hold DAI on Aztec L2. Gas is cheap, transactions are private, but your tokens are just sitting there. What if you could deposit them into Aave on Ethereum, earn yield, and then bring those yield-bearing tokens back to Aztec?

In this tutorial, you'll build exactly that: a **cross-chain DeFi bridge** that moves tokens between Aztec and Aave's lending pool on Ethereum. By the end, you'll understand how to compose L1 DeFi protocols with Aztec's cross-chain messaging system.

## What You'll Build

The diagram below shows the full round-trip, starting from tokens the user already holds on L2:

```mermaid
graph LR
    subgraph Ethereum["Ethereum (L1)"]
        Portal["🌉 AavePortal"]
        Aave["🏦 Aave Pool"]
    end

    subgraph Aztec["Aztec (L2)"]
        Bridge["🔗 AaveBridge"]
        Token["🪙 Token"]
    end

    Bridge -->|"1. Burn tokens"| Token
    Bridge -->|"2. L2→L1 Message"| Portal
    Portal -->|"3. Deposit"| Aave

    Aave -.->|"4. Withdraw + Yield"| Portal
    Portal -.->|"5. L1→L2 Message"| Bridge
    Bridge -.->|"6. Mint (with yield)"| Token

    style Bridge fill:#4ade80,stroke:#22c55e,stroke-width:3px
    style Portal fill:#4ade80,stroke:#22c55e,stroke-width:3px
    style Token fill:#f0f0f0,stroke:#999,stroke-width:2px
    style Aave fill:#f0f0f0,stroke:#999,stroke-width:2px
```

You'll create:

- **AaveBridge (L2)** — A Noir contract that burns/mints tokens and sends/consumes cross-chain messages
- **AavePortal (L1)** — A Solidity contract that interacts with Aave and handles L1↔L2 messaging
- **Mock Aave contracts** — Simplified mocks of Aave's lending pool for local testing
- **Integration script** — A TypeScript script that deploys everything and runs the full flow

## Prerequisites

- [Aztec local network running at version v6.1.0](../../../getting_started_on_local_network.md) (includes the Aztec CLI, and the Node.js version it requires)
- Yarn 4, through Corepack: `npm install -g corepack && corepack enable` (Node.js 25 and later no longer include Corepack)
- Familiarity with the [Token Bridge tutorial](./token_bridge.md) (recommended)
- Basic understanding of [cross-chain messaging](../../foundational-topics/ethereum-aztec-messaging/index.md)

## Understanding the Flow

The bridge has two directions: **depositing** tokens from L2 into Aave on L1, and **claiming** them back (with yield) on L2.

### Deposit Flow (L2 → Aave)

```mermaid
sequenceDiagram
    participant User
    participant Bridge as AaveBridge (L2)
    participant Token as Token (L2)
    participant Outbox as Outbox
    participant Portal as AavePortal (L1)
    participant Aave as Aave Pool (L1)

    User->>Bridge: exit_to_l1_public(amount)
    Bridge->>Outbox: message_portal(content)
    Bridge->>Token: burn_public(user, amount)
    Note over Outbox: Wait for epoch to be submitted to L1
    User->>Portal: depositToAave(amount, proof)
    Portal->>Outbox: consume(message)
    Portal->>Aave: supply(underlying, amount)
    Aave-->>Portal: aTokens
```

### Claim Flow (Aave → L2)

```mermaid
sequenceDiagram
    participant User
    participant Portal as AavePortal (L1)
    participant Aave as Aave Pool (L1)
    participant Inbox as Inbox
    participant Bridge as AaveBridge (L2)
    participant Token as Token (L2)

    User->>Portal: claimFromAavePublic(aTokenAmount)
    Portal->>Aave: withdraw(aTokenAmount)
    Aave-->>Portal: underlying + yield
    Portal->>Inbox: sendL2Message(content)
    Note over Inbox: Wait for an L2 block to include the message (12-30s)
    User->>Bridge: claim_public(amount_with_yield)
    Bridge->>Inbox: consume_l1_to_l2_message
    Bridge->>Token: mint_to_public(user, amount_with_yield)
```

## Project Setup

The Ethereum side is a [Hardhat](https://hardhat.org) project, and the Aztec contract goes in its `contracts/aztec` folder. Create the project folder, with an empty `yarn.lock` so Yarn treats it as a project of its own even inside another one:

```bash
mkdir aztec-aave-bridge
cd aztec-aave-bridge
touch yarn.lock
```

Create `package.json`:

```json title="package.json"
{
  "name": "aztec-aave-bridge",
  "private": true,
  "type": "module",
  "packageManager": "yarn@4.13.0"
}
```

Create `.yarnrc.yml`. It installs into a plain `node_modules` folder and only takes package versions published at least 7 days ago, except the Aztec packages at your network's version, which you install below:

```yaml title=".yarnrc.yml"
nodeLinker: node-modules
npmMinimalAgeGate: 7d
npmPreapprovedPackages: ["@aztec-labs/*@6.1.0", "@aztec-foundation/*@6.1.0"]
```

Install Hardhat, the sources of Aztec's L1 contracts, and the Aztec packages:

```bash
yarn add hardhat@3.21.2 @aztec-foundation/l1-artifacts@6.1.0 @aztec-labs/aztec.js@6.1.0 @aztec-labs/accounts@6.1.0 @aztec-labs/wallets@6.1.0 @aztec-labs/stdlib@6.1.0 @aztec-labs/foundation@6.1.0 @aztec-labs/ethereum@6.1.0 @aztec-labs/noir-contracts.js@6.1.0 @aztec/viem@2.38.2 tsx@4.23.15
```

The portal's Aztec interfaces come from `@aztec-foundation/l1-artifacts`, so they match the contracts deployed by your running network. Hardhat applies none of your remappings to files inside `node_modules`, so link those sources into the project:

```bash
ln -sfn node_modules/@aztec-foundation/l1-artifacts/l1-contracts l1-contracts
```

Create `hardhat.config.ts`:

```typescript title="hardhat_config" showLineNumbers 
import { defineConfig } from "hardhat/config";

export default defineConfig({
  solidity: {
    version: "0.8.30",
    settings: { evmVersion: "prague", optimizer: { enabled: true } },
  },
});
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/hardhat.config.ts#L1-L10" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/hardhat.config.ts#L1-L10</a></sub></sup>


Create `remappings.txt`. It resolves the `@oz/` and `@aztec/` imports, in your contracts and in the l1-contracts sources, through that link:

```text title="remappings" showLineNumbers 
@oz/=l1-contracts/lib/openzeppelin-contracts/contracts/
@aztec/=l1-contracts/src/
@aztec-blob-lib/=l1-contracts/src/core/libraries/rollup/
@zkpassport/=l1-contracts/lib/circuits/src/solidity/src/
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/remappings.txt#L1-L6" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/remappings.txt#L1-L6</a></sub></sup>


When complete, your project will have this structure:

```
aztec-aave-bridge/
  package.json
  .yarnrc.yml
  hardhat.config.ts
  remappings.txt
  l1-contracts -> node_modules/@aztec-foundation/l1-artifacts/l1-contracts
  contracts/                     # Solidity contracts
    MockERC20.sol
    MockAToken.sol
    MockAavePool.sol
    AavePortal.sol
  contracts/aztec/               # Noir contracts
    aave_bridge/
      Nargo.toml                 # workspace
      aave_bridge_contract/
        Nargo.toml
        src/main.nr
        src/config.nr
      aave_bridge_test/
        Nargo.toml
        src/lib.nr
    artifacts/                   # Generated by aztec codegen
  scripts/
    index.ts                     # Integration script
  artifacts/                     # Generated by npx hardhat compile
```

Start the local network in another terminal:

```bash
aztec start --local-network
```

## Part 1: The L2 Bridge Contract

The L2 bridge is the simpler side. It doesn't know anything about Aave — it just burns/mints tokens and passes messages. All the Aave-specific logic lives on L1.

:::note
The L2 bridge is intentionally protocol-agnostic — it just burns/mints tokens and relays messages. All Aave-specific logic lives on L1. This means you can compose with any L1 protocol without changing your L2 contract. If you've completed the [Token Bridge tutorial](./token_bridge.md), you'll recognize the pattern and can skim to [Part 2](#part-2-the-ethereum-side).
:::

Create the bridge contract:

```bash
aztec new contracts/aztec/aave_bridge
cd contracts/aztec/aave_bridge
```

The `aztec new` command creates a workspace with an `aave_bridge_contract` crate and an `aave_bridge_test` crate. Replace the generated test file at `aave_bridge_test/src/lib.nr` with a basic constructor test:

```rust
use aztec::protocol::address::{AztecAddress, EthAddress};
use aztec::protocol::traits::FromField;
use aztec::test::helpers::test_environment::TestEnvironment;
use aave_bridge_contract::AaveBridge;

#[test]
unconstrained fn test_constructor() {
    let mut env = TestEnvironment::new();
    let deployer = env.create_light_account();

    let token = AztecAddress::from_field(1);
    let portal = EthAddress::from_field(2);

    let initializer = AaveBridge::interface().constructor(token, portal);
    let _contract_address =
        env.deploy("@aave_bridge_contract/AaveBridge").with_public_initializer(deployer, initializer);
}
```

The test crate must depend on the same `aztec` source as the contract, or `aztec compile` fails with "`PublicCall` and `PublicCall` are distinct types". Set `contracts/aztec/aave_bridge/aave_bridge_test/Nargo.toml` to:

```toml
[package]
name = "aave_bridge_test"
type = "lib"

[dependencies]
aztec = { git="https://github.com/aztec-labs-eng/aztec-node", tag = "v6.1.0", directory = "noir-projects/aztec-nr/aztec" }
aave_bridge_contract = { path = "../aave_bridge_contract" }
```

The bridge reuses the existing `Token` contract and the `token_portal_content_hash_lib` for content hash functions. Add these dependencies to `contracts/aztec/aave_bridge/aave_bridge_contract/Nargo.toml`:

```toml
[dependencies]
aztec = { git="https://github.com/aztec-labs-eng/aztec-node", tag = "v6.1.0", directory = "noir-projects/aztec-nr/aztec" }
token_portal_content_hash_lib = { git="https://github.com/aztec-labs-eng/aztec-node", tag = "v6.1.0", directory = "noir-projects/noir-contracts/contracts/libs/token_portal_content_hash_lib" }
token = { git="https://github.com/aztec-labs-eng/aztec-node", tag = "v6.1.0", directory = "noir-projects/noir-contracts/contracts/app/token_contract" }
```

### Bridge Storage

The bridge stores two things: the L2 token address and the L1 portal address. First, create the config module at `contracts/aztec/aave_bridge/aave_bridge_contract/src/config.nr`:

```rust title="config" showLineNumbers 
use aztec::protocol::{
    address::{AztecAddress, EthAddress},
    traits::{Deserialize, Packable, Serialize},
};
use std::meta::derive;

#[derive(Deserialize, Eq, Packable, Serialize)]
pub struct Config {
    pub token: AztecAddress,
    pub portal: EthAddress,
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/aave_bridge/src/config.nr#L1-L13" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/aave_bridge/src/config.nr#L1-L13</a></sub></sup>


Then replace `contracts/aztec/aave_bridge/aave_bridge_contract/src/main.nr`:

<!-- wrapped in a code block to add a "}" at the end -->

```rust
mod config;

// A bridge contract that allows users to deposit tokens into Aave on L1 from Aztec L2,
// and claim yield-bearing tokens back on L2. The bridge mirrors TokenBridge's pattern:
// all Aave-specific logic lives on L1, while L2 simply burns/mints tokens and passes messages.

use aztec::macros::aztec;
#[aztec]
pub contract AaveBridge {
    use crate::config::Config;

    use aztec::{protocol::address::{AztecAddress, EthAddress}, state_vars::PublicImmutable};

    use token_portal_content_hash_lib::{
        get_mint_to_private_content_hash, get_mint_to_public_content_hash,
        get_withdraw_content_hash,
    };

    use token::Token;

    use aztec::macros::{functions::{external, initializer, view}, storage::storage};

    #[storage]
    struct Storage<Context> {
        config: PublicImmutable<Config, Context>,
    }

    #[external("public")]
    #[initializer]
    fn constructor(token: AztecAddress, portal: EthAddress) {
        self.storage.config.initialize(Config { token, portal });
    }

    #[external("private")]
    #[view]
    fn get_config() -> Config {
        self.storage.config.read()
    }
}
```

:::warning Assembling the Contract
The code above shows the contract opening — imports, storage, constructor, and a getter — followed by a closing `}`. In the sections below, you'll add more functions **inside** this contract body. Place them before the final `}` so they are part of `pub contract AaveBridge { ... }`.
:::

### Public Claim and Exit

Add the following functions inside the `AaveBridge` contract body (before the closing `}`). `claim_public` consumes an L1→L2 message and mints tokens. `exit_to_l1_public` burns tokens and sends an L2→L1 message:

```rust title="claim_public" showLineNumbers 
/// Consume an L1->L2 message and mint tokens publicly.
/// Called after the L1 AavePortal withdraws from Aave and sends a message.
#[external("public")]
fn claim_public(to: AztecAddress, amount: u128, secret: Field, message_leaf_index: Field) {
    let content_hash = get_mint_to_public_content_hash(to, amount);
    let config = self.storage.config.read();

    // Consume message and emit nullifier
    self.context.consume_l1_to_l2_message(
        content_hash,
        [secret],
        config.portal,
        message_leaf_index,
    );

    // Mint tokens (including any yield from Aave)
    self.call(Token::at(config.token).mint_to_public(to, amount));
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/aave_bridge/src/main.nr#L42-L61" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/aave_bridge/src/main.nr#L42-L61</a></sub></sup>


```rust title="exit_to_l1_public" showLineNumbers 
/// Burn tokens publicly and create an L2->L1 message.
/// The L1 AavePortal will consume this message and deposit into Aave.
#[external("public")]
fn exit_to_l1_public(
    recipient: EthAddress,
    amount: u128,
    caller_on_l1: EthAddress,
    authwit_nonce: Field,
) {
    let config = self.storage.config.read();

    // Send an L2 to L1 message
    let content = get_withdraw_content_hash(recipient, amount, caller_on_l1);
    self.context.message_portal(config.portal, content);

    // Burn tokens
    self.call(Token::at(config.token).burn_public(self.msg_sender(), amount, authwit_nonce));
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/aave_bridge/src/main.nr#L89-L108" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/aave_bridge/src/main.nr#L89-L108</a></sub></sup>


The `authwit_nonce` parameter supports [authentication witnesses](../../aztec-js/how_to_use_authwit.md). When the caller is the token owner (`msg.sender`), pass `0` — no authorization witness is needed. If a third party calls this function on behalf of the owner, they must provide a valid nonce from an authwit the owner previously created.

### Private Claim and Exit

Still inside the contract body, add the private variants. They work the same way but use private token operations. The recipient's address is hidden when claiming privately:

```rust title="claim_private" showLineNumbers 
/// Consume an L1->L2 message and mint tokens privately.
/// The recipient's address is not revealed, but the amount is.
#[external("private")]
fn claim_private(
    recipient: AztecAddress,
    amount: u128,
    secret_for_L1_to_L2_message_consumption: Field,
    message_leaf_index: Field,
) {
    let config = self.storage.config.read();

    // Consume L1 to L2 message and emit nullifier
    let content_hash = get_mint_to_private_content_hash(amount);
    self.context.consume_l1_to_l2_message(
        content_hash,
        [secret_for_L1_to_L2_message_consumption],
        config.portal,
        message_leaf_index,
    );

    // Mint tokens privately
    self.call(Token::at(config.token).mint_to_private(recipient, amount));
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/aave_bridge/src/main.nr#L63-L87" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/aave_bridge/src/main.nr#L63-L87</a></sub></sup>


```rust title="exit_to_l1_private" showLineNumbers 
/// Burn tokens privately and create an L2->L1 message.
/// The L1 AavePortal will consume this message and deposit into Aave.
#[external("private")]
fn exit_to_l1_private(
    token: AztecAddress,
    recipient: EthAddress,
    amount: u128,
    caller_on_l1: EthAddress,
    authwit_nonce: Field,
) {
    let config = self.storage.config.read();

    // Assert that user provided token address is same as seen in storage
    assert_eq(config.token, token, "Token address is not the same as seen in storage");

    // Send an L2 to L1 message
    let content = get_withdraw_content_hash(recipient, amount, caller_on_l1);
    self.context.message_portal(config.portal, content);

    // Burn tokens privately
    self.call(Token::at(token).burn_private(self.msg_sender(), amount, authwit_nonce));
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/contracts/aave_bridge/src/main.nr#L110-L133" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/contracts/aave_bridge/src/main.nr#L110-L133</a></sub></sup>


:::info Content Hash Matching

The content hash is the critical link between L1 and L2. Both sides must produce the exact same hash for a message to be consumed. The `token_portal_content_hash_lib` handles this by encoding parameters identically to the Solidity side's `abi.encodeWithSignature`. For example, `get_mint_to_public_content_hash(to, amount)` on L2 matches `Hash.sha256ToField(abi.encodeWithSignature("mint_to_public(bytes32,uint256)", to, amount))` on L1.

:::

### Compile

```bash
aztec compile
```

Generate TypeScript bindings:

```bash
aztec codegen target --outdir ../artifacts
```

:::note Token Contract
The integration script imports `TokenContract` from `@aztec-labs/noir-contracts.js`, which provides pre-built bindings for the standard Token contract. Only the custom `AaveBridge` contract needs codegen.
:::

## Part 2: The Ethereum Side

Go back to the project root:

```bash
cd ../../..
```

### Mock Aave Contracts

For local testing, you'll use simplified mocks of Aave's lending pool. The mock pool accepts deposits and returns them with a configurable yield — 10% in this tutorial (1000 basis points, where 10000 bps = 100%).

:::tip Mock vs Real Aave

In production, replace `MockAavePool` with Aave V3's `IPool` interface at `0x87870Bca3F3fD6335C3F4ce8392D69350B4fA4E2` (Ethereum mainnet). The portal contract's `IAavePool` interface already matches Aave V3's function signatures. For realistic testing, fork mainnet with `aztec-anvil --fork-url <your-rpc-url>` (the Aztec installer ships Foundry's `anvil` as `aztec-anvil`; substitute your own `anvil` if its version matches `aztec-anvil --version`).

:::

Create the following mock contracts in `contracts/`.

`contracts/MockERC20.sol` — a minimal ERC20 with public minting:

```solidity title="mock_erc20" showLineNumbers 
// SPDX-License-Identifier: Apache-2.0
pragma solidity >=0.8.27;

import {ERC20} from "@oz/token/ERC20/ERC20.sol";

contract MockERC20 is ERC20 {
    constructor(string memory name, string memory symbol) ERC20(name, symbol) {}

    function mint(address to, uint256 amount) external {
        _mint(to, amount);
    }
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/contracts/MockERC20.sol#L1-L14" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/contracts/MockERC20.sol#L1-L14</a></sub></sup>


`contracts/MockAToken.sol` — Aave's yield-bearing token mock:

```solidity title="mock_atoken" showLineNumbers 
// SPDX-License-Identifier: Apache-2.0
pragma solidity >=0.8.27;

import {ERC20} from "@oz/token/ERC20/ERC20.sol";

contract MockAToken is ERC20 {
    constructor(string memory name, string memory symbol) ERC20(name, symbol) {}

    function mint(address to, uint256 amount) external {
        _mint(to, amount);
    }

    function burn(address from, uint256 amount) external {
        _burn(from, amount);
    }
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/contracts/MockAToken.sol#L1-L18" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/contracts/MockAToken.sol#L1-L18</a></sub></sup>


`contracts/MockAavePool.sol` — simplified Aave lending pool that returns a configurable yield:

```solidity title="mock_aave_pool" showLineNumbers 
// SPDX-License-Identifier: Apache-2.0
pragma solidity >=0.8.27;

import {IERC20} from "@oz/token/ERC20/IERC20.sol";
import {SafeERC20} from "@oz/token/ERC20/utils/SafeERC20.sol";
import {MockERC20} from "./MockERC20.sol";
import {MockAToken} from "./MockAToken.sol";

/// @notice A simplified mock of Aave V3's lending pool for tutorial purposes.
/// Supports supply and withdraw with a configurable yield in basis points.
contract MockAavePool {
    using SafeERC20 for IERC20;

    MockERC20 public underlyingToken;
    MockAToken public aToken;
    uint256 public yieldBps; // e.g. 1000 = 10%

    constructor(address _underlyingToken, address _aToken, uint256 _yieldBps) {
        underlyingToken = MockERC20(_underlyingToken);
        aToken = MockAToken(_aToken);
        yieldBps = _yieldBps;
    }

    /// @notice Deposit underlying tokens and receive aTokens (mimics Aave V3 IPool.supply)
    function supply(
        address asset,
        uint256 amount,
        address onBehalfOf,
        uint16 /* referralCode */
    ) external {
        require(asset == address(underlyingToken), "Wrong asset");
        IERC20(asset).safeTransferFrom(msg.sender, address(this), amount);
        aToken.mint(onBehalfOf, amount);
    }

    /// @notice Withdraw underlying tokens by burning aTokens (mimics Aave V3 IPool.withdraw)
    /// Returns the original amount plus simulated yield
    function withdraw(address asset, uint256 amount, address to) external returns (uint256) {
        require(asset == address(underlyingToken), "Wrong asset");

        // Burn caller's aTokens
        aToken.burn(msg.sender, amount);

        // Simulate yield: return amount + yield
        uint256 yieldAmount = (amount * yieldBps) / 10000;
        uint256 totalReturn = amount + yieldAmount;

        // Mint extra underlying to cover yield (mock-only behavior)
        underlyingToken.mint(address(this), yieldAmount);

        // Transfer underlying + yield to recipient
        IERC20(address(underlyingToken)).safeTransfer(to, totalReturn);
        return totalReturn;
    }
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/contracts/MockAavePool.sol#L1-L57" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/contracts/MockAavePool.sol#L1-L57</a></sub></sup>


### AavePortal Contract

The portal is where the magic happens. It bridges Aztec's cross-chain messages with Aave's lending pool. Create `contracts/AavePortal.sol`:

<!-- wrapped in a code block to add a "}" at the end -->

```solidity
// SPDX-License-Identifier: Apache-2.0
pragma solidity >=0.8.27;

import {IERC20} from "@oz/token/ERC20/IERC20.sol";
import {SafeERC20} from "@oz/token/ERC20/utils/SafeERC20.sol";

import {IRegistry} from "@aztec/governance/interfaces/IRegistry.sol";
import {IInbox} from "@aztec/core/interfaces/messagebridge/IInbox.sol";
import {IOutbox} from "@aztec/core/interfaces/messagebridge/IOutbox.sol";
import {IRollup} from "@aztec/core/interfaces/IRollup.sol";
import {DataStructures} from "@aztec/core/libraries/DataStructures.sol";
import {Hash} from "@aztec/core/libraries/crypto/Hash.sol";
import {Epoch} from "@aztec/core/libraries/TimeLib.sol";

interface IAavePool {
    function supply(address asset, uint256 amount, address onBehalfOf, uint16 referralCode) external;
    function withdraw(address asset, uint256 amount, address to) external returns (uint256);
}

contract AavePortal {
    using SafeERC20 for IERC20;

    IRegistry public registry;
    IERC20 public underlying;
    IERC20 public aToken;
    IAavePool public aavePool;
    bytes32 public l2Bridge;

    IRollup public rollup;
    IOutbox public outbox;
    IInbox public inbox;
    uint256 public rollupVersion;

    bool private _initialized;

    function initialize(address _registry, address _underlying, address _aToken, address _aavePool, bytes32 _l2Bridge)
        external
    {
        require(!_initialized, "Already initialized");
        _initialized = true;

        registry = IRegistry(_registry);
        underlying = IERC20(_underlying);
        aToken = IERC20(_aToken);
        aavePool = IAavePool(_aavePool);
        l2Bridge = _l2Bridge;

        rollup = IRollup(address(registry.getCanonicalRollup()));
        outbox = rollup.getOutbox();
        inbox = rollup.getInbox();
        rollupVersion = rollup.getVersion();
    }
}
```

:::warning Assembling the Contract
Like the L2 contract, the code above shows the contract opening — imports, state variables, and `initialize()`. The subsequent function snippets go **inside** this contract body, before the closing `}`.
:::

The portal has three key functions. First, `depositToAave` consumes an L2→L1 message (proving the user burned tokens on L2) and deposits the underlying tokens into Aave:

```solidity title="portal_deposit_to_aave" showLineNumbers 
/// @notice Consume an L2->L1 withdraw message and deposit the underlying tokens into Aave
/// @dev The content hash must match what the L2 bridge emits via get_withdraw_content_hash
function depositToAave(
    address _recipient,
    uint256 _amount,
    bool _withCaller,
    Epoch _epoch,
    uint256 _numCheckpointsInEpoch,
    uint256 _leafIndex,
    bytes32[] calldata _path
) external {
    // Reconstruct the L2->L1 message (must match the L2 bridge's exit_to_l1_public/private)
    DataStructures.L2ToL1Msg memory message = DataStructures.L2ToL1Msg({
        sender: DataStructures.L2Actor(l2Bridge, rollupVersion),
        recipient: DataStructures.L1Actor(address(this), block.chainid),
        content: Hash.sha256ToField(
            abi.encodeWithSignature(
                "withdraw(address,uint256,address)", _recipient, _amount, _withCaller ? msg.sender : address(0)
            )
        )
    });

    // Consume the message from the outbox (verifies merkle proof)
    outbox.consume(message, _epoch, _numCheckpointsInEpoch, _leafIndex, _path);

    // Deposit into Aave instead of sending tokens to the recipient.
    // The portal must already hold the underlying tokens (pre-funded or bridged separately).
    underlying.forceApprove(address(aavePool), _amount);
    aavePool.supply(address(underlying), _amount, address(this), 0);
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/contracts/AavePortal.sol#L57-L89" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/contracts/AavePortal.sol#L57-L89</a></sub></sup>


Then, `claimFromAavePublic` withdraws from Aave (including any yield earned) and sends an L1→L2 message so the user can mint tokens on L2:

```solidity title="portal_claim_public" showLineNumbers 
/// @notice Withdraw from Aave and send an L1->L2 message to mint tokens publicly on L2
function claimFromAavePublic(uint256 _aTokenAmount, bytes32 _to, bytes32 _secretHash)
    external
    returns (bytes32, uint256)
{
    // Withdraw from Aave (returns underlying + yield)
    aToken.forceApprove(address(aavePool), _aTokenAmount);
    uint256 withdrawn = aavePool.withdraw(address(underlying), _aTokenAmount, address(this));

    // Send L1->L2 message with the total withdrawn amount (including yield)
    DataStructures.L2Actor memory actor = DataStructures.L2Actor(l2Bridge, rollupVersion);
    bytes32 contentHash =
        Hash.sha256ToField(abi.encodeWithSignature("mint_to_public(bytes32,uint256)", _to, withdrawn));

    (bytes32 key, uint256 index) = inbox.sendL2Message(actor, contentHash, _secretHash);
    return (key, index);
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/contracts/AavePortal.sol#L91-L110" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/contracts/AavePortal.sol#L91-L110</a></sub></sup>


There's also a private variant that lets the user claim without revealing their L2 address:

```solidity title="portal_claim_private" showLineNumbers 
/// @notice Withdraw from Aave and send an L1->L2 message to mint tokens privately on L2
function claimFromAavePrivate(uint256 _aTokenAmount, bytes32 _secretHash) external returns (bytes32, uint256) {
    // Withdraw from Aave (returns underlying + yield)
    aToken.forceApprove(address(aavePool), _aTokenAmount);
    uint256 withdrawn = aavePool.withdraw(address(underlying), _aTokenAmount, address(this));

    // Send L1->L2 message for private minting
    DataStructures.L2Actor memory actor = DataStructures.L2Actor(l2Bridge, rollupVersion);
    bytes32 contentHash = Hash.sha256ToField(abi.encodeWithSignature("mint_to_private(uint256)", withdrawn));

    (bytes32 key, uint256 index) = inbox.sendL2Message(actor, contentHash, _secretHash);
    return (key, index);
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/contracts/AavePortal.sol#L112-L126" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/contracts/AavePortal.sol#L112-L126</a></sub></sup>


### Compile

```bash
npx hardhat compile
```

The compiler warns about EIP-1153 transient storage in `TransientSlot.sol`. That warning is expected: the file is OpenZeppelin code bundled with l1-contracts, which the portal reaches through the `IRollup` interface.

:::note Solidity Artifact Paths
Hardhat compiles Solidity contracts to `artifacts/contracts/` by default. The integration script imports ABIs from this location (e.g., `../artifacts/contracts/AavePortal.sol/AavePortal.json`).
:::

## Part 3: Deploying and Testing

Create `scripts/index.ts` to run the full flow. This script deploys all contracts, initializes them, deposits tokens into Aave from L2, and claims them back with yield.

### Setup

```typescript title="setup" showLineNumbers 
import { getInitialTestAccountsData } from "@aztec-labs/accounts/testing";
import { AztecAddress, EthAddress } from "@aztec-labs/aztec.js/addresses";
import { SetPublicAuthwitContractInteraction } from "@aztec-labs/aztec.js/authorization";
import { Fr } from "@aztec-labs/aztec.js/fields";
import { createAztecNodeClient, waitForNode } from "@aztec-labs/aztec.js/node";
import { createExtendedL1Client } from "@aztec-labs/ethereum/client";
import { deployL1Contract } from "@aztec-labs/ethereum/deploy-l1-contract";
import { sha256ToField } from "@aztec-labs/foundation/crypto/sha256";
import {
  computeL2ToL1MessageHash,
  computeSecretHash,
} from "@aztec-labs/stdlib/hash";
import { EmbeddedWallet } from "@aztec-labs/wallets/embedded";
import { decodeEventLog, pad, toFunctionSelector } from "@aztec/viem";
import { foundry } from "@aztec/viem/chains";
import AavePortal from "../artifacts/contracts/AavePortal.sol/AavePortal.json" with { type: "json" };
import MockERC20 from "../artifacts/contracts/MockERC20.sol/MockERC20.json" with { type: "json" };
import MockAToken from "../artifacts/contracts/MockAToken.sol/MockAToken.json" with { type: "json" };
import MockAavePool from "../artifacts/contracts/MockAavePool.sol/MockAavePool.json" with { type: "json" };
import { TokenContract } from "@aztec-labs/noir-contracts.js/Token";
import { AaveBridgeContract } from "../contracts/aztec/artifacts/AaveBridge.js";

// Setup L1 client using anvil's default mnemonic
const MNEMONIC = "test test test test test test test test test test test junk";
const l1Client = createExtendedL1Client(
  [process.env.ETHEREUM_HOST ?? "http://localhost:8545"],
  MNEMONIC,
);

// Setup L2 using Aztec's local network
console.log("Setting up L2...\n");
const node = createAztecNodeClient(
  process.env.AZTEC_NODE_URL ?? "http://localhost:8080",
);
await waitForNode(node);
const aztecWallet = await EmbeddedWallet.create(node, { ephemeral: true });
const [accData] = await getInitialTestAccountsData();
const account = await aztecWallet.createSchnorrInitializerlessAccount(
  accData.secret,
  accData.salt,
  accData.signingKey,
);
console.log(`Account: ${account.address.toString()}\n`);

// Get node info
const nodeInfo = await node.getNodeInfo();
const registryAddress = nodeInfo.l1ContractAddresses.registryAddress.toString();
const inboxAddress = nodeInfo.l1ContractAddresses.inboxAddress.toString();
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L1-L50" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L1-L50</a></sub></sup>


:::note About EmbeddedWallet
`EmbeddedWallet` is a simplified wallet for local development. It handles key management, transaction signing, and proof generation in-process. Code written against `EmbeddedWallet` works with any `Wallet` implementation, so your application logic transfers directly to production.
:::

### Deploy L1 Contracts

```typescript title="deploy_l1" showLineNumbers 
console.log("Deploying L1 contracts...\n");

// Deploy MockERC20 (underlying token, e.g. DAI)
const { address: underlyingAddress } = await deployL1Contract(
  l1Client,
  MockERC20.abi,
  MockERC20.bytecode as `0x${string}`,
  ["Mock DAI", "mDAI"],
);

// Deploy MockAToken (Aave's yield-bearing token)
const { address: aTokenAddress } = await deployL1Contract(
  l1Client,
  MockAToken.abi,
  MockAToken.bytecode as `0x${string}`,
  ["Aave Mock DAI", "amDAI"],
);

// Deploy MockAavePool with 10% yield (1000 basis points)
const { address: poolAddress } = await deployL1Contract(
  l1Client,
  MockAavePool.abi,
  MockAavePool.bytecode as `0x${string}`,
  [underlyingAddress.toString(), aTokenAddress.toString(), 1000n],
);

// Deploy AavePortal
const { address: portalAddress } = await deployL1Contract(
  l1Client,
  AavePortal.abi,
  AavePortal.bytecode as `0x${string}`,
);

console.log(`MockERC20 (DAI): ${underlyingAddress}`);
console.log(`MockAToken (aDAI): ${aTokenAddress}`);
console.log(`MockAavePool: ${poolAddress}`);
console.log(`AavePortal: ${portalAddress}\n`);
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L52-L90" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L52-L90</a></sub></sup>


### Deploy L2 Contracts

```typescript title="deploy_l2" showLineNumbers 
console.log("Deploying L2 contracts...\n");

// Deploy the Token contract on L2 (this is the standard Aztec token)
const { contract: l2Token } = await TokenContract.deploy(
  aztecWallet,
  account.address, // admin
  "Bridged DAI",
  "bDAI",
  18,
).send({ from: account.address });

// Deploy the AaveBridge on L2
const { contract: l2Bridge } = await AaveBridgeContract.deploy(
  aztecWallet,
  l2Token.address,
  EthAddress.fromString(portalAddress.toString()),
).send({ from: account.address });

console.log(`L2 Token: ${l2Token.address.toString()}`);
console.log(`L2 Bridge: ${l2Bridge.address.toString()}\n`);
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L92-L113" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L92-L113</a></sub></sup>


### Initialize

```typescript title="initialize" showLineNumbers 
console.log("Initializing contracts...");

// Initialize the L1 portal
// @ts-expect-error - viem type inference doesn't work with JSON-imported ABIs
const initHash = await l1Client.writeContract({
  address: portalAddress.toString() as `0x${string}`,
  abi: AavePortal.abi,
  functionName: "initialize",
  args: [
    registryAddress,
    underlyingAddress.toString(),
    aTokenAddress.toString(),
    poolAddress.toString(),
    l2Bridge.address.toString(),
  ],
});
await l1Client.waitForTransactionReceipt({ hash: initHash });

// Set the bridge as a minter on the L2 token so it can mint when claiming
await l2Token.methods
  .set_minter(l2Bridge.address, true)
  .send({ from: account.address });

console.log("All contracts initialized\n");
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L115-L140" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L115-L140</a></sub></sup>


### Fund the User

For this tutorial, you need tokens in two places:

- **L2 tokens for the user** — The user needs tokens on L2 to burn and bridge to L1. In production, these would come from a prior bridge operation.
- **L1 underlying tokens at the portal** — When the portal calls `depositToAave`, it transfers underlying tokens to Aave. The portal must already hold these tokens. In production, the tokens would arrive via a separate bridging mechanism.

For simplicity, mint directly to both:

```typescript title="fund_user" showLineNumbers 
// Pre-fund the portal with L1 tokens and mint L2 tokens to the user
// In a real scenario, tokens would already exist on L2 from a prior bridge
console.log("Funding user with tokens on L2...");

const depositAmount = 1000n * 10n ** 18n; // 1000 DAI

// Mint underlying tokens on L1
// @ts-expect-error - viem type inference doesn't work with JSON-imported ABIs
const mintHash = await l1Client.writeContract({
  address: underlyingAddress.toString() as `0x${string}`,
  abi: MockERC20.abi,
  functionName: "mint",
  args: [portalAddress.toString(), depositAmount],
});
await l1Client.waitForTransactionReceipt({ hash: mintHash });

// Also mint tokens directly to the user on L2 (admin mints for simplicity)
await l2Token.methods
  .mint_to_public(account.address, depositAmount)
  .send({ from: account.address });

console.log(`User funded with ${depositAmount / 10n ** 18n} tokens on L2\n`);
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L142-L165" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L142-L165</a></sub></sup>


### Deposit to Aave (L2 → L1)

Now for the main flow. Burn tokens on L2 and send a message to L1.

:::info Why is the portal the recipient?
The `recipient` in `exit_to_l1_public` is the L1 address that receives the withdrawal message. Since the AavePortal contract needs to deposit the tokens into Aave, the portal itself is the recipient. Setting `caller_on_l1` to `EthAddress.ZERO` means anyone can relay the message on L1 — there's no access restriction on who calls `depositToAave`.
:::

```typescript title="deposit_to_aave" showLineNumbers 
// ============================================================
// STEP 1: Deposit to Aave (L2 -> L1 flow)
// ============================================================
console.log("=== Depositing to Aave ===\n");

const amountToDeposit = 500n * 10n ** 18n; // 500 DAI

// Create authwit for the bridge to burn tokens on our behalf.
// The bridge calls Token::burn_public(user, amount, nonce), where msg_sender
// is the bridge, so the token contract requires a public authwit.
const burnNonce = Fr.random();
const burnAuthwit = await SetPublicAuthwitContractInteraction.create(
  aztecWallet,
  account.address,
  {
    caller: l2Bridge.address,
    action: l2Token.methods.burn_public(
      account.address,
      amountToDeposit,
      burnNonce,
    ),
  },
  true,
);
await burnAuthwit.send();

// On L2: burn tokens and send L2->L1 message.
// exit_to_l1_public sends tokens to the portal as the L1 recipient,
// and caller_on_l1 is set to ZERO so anyone can relay the message.
const { receipt: exitReceipt } = await l2Bridge.methods
  .exit_to_l1_public(
    EthAddress.fromString(portalAddress.toString()), // recipient on L1 (the portal itself)
    amountToDeposit,
    EthAddress.ZERO, // caller_on_l1: anyone can relay
    burnNonce, // authwit nonce authorizing the bridge to burn on our behalf
  )
  .send({ from: account.address });

console.log(`Exit sent (block: ${exitReceipt.blockNumber})`);
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L192-L232" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L192-L232</a></sub></sup>


Compute the membership witness to prove the message on L1:

```typescript title="get_deposit_witness" showLineNumbers 
// Compute the L2->L1 content hash for the withdrawal witness.
// This must match what the L1 portal reconstructs via abi.encodeWithSignature.
// toFunctionSelector computes keccak256 of the signature and takes the first 4 bytes.
const portalEthAddress = EthAddress.fromString(portalAddress.toString());
const withdrawContent = sha256ToField([
  Buffer.from(
    toFunctionSelector("withdraw(address,uint256,address)").substring(2),
    "hex",
  ),
  portalEthAddress.toBuffer32(),
  new Fr(amountToDeposit).toBuffer(),
  EthAddress.ZERO.toBuffer32(),
]);

// @ts-expect-error - viem type inference doesn't work with JSON-imported ABIs
const version = (await l1Client.readContract({
  address: portalAddress.toString() as `0x${string}`,
  abi: AavePortal.abi,
  functionName: "rollupVersion",
})) as bigint;

const msgLeaf = computeL2ToL1MessageHash({
  l2Sender: l2Bridge.address,
  l1Recipient: portalEthAddress,
  content: withdrawContent,
  rollupVersion: new Fr(version),
  chainId: new Fr(foundry.id),
});

// Wait for the block to be proven
if (!exitReceipt.blockNumber) {
  throw new Error("Exit transaction was not included in a block");
}
const exitBlockNumber = exitReceipt.blockNumber;
console.log("Waiting for block to be proven...");
let provenBlockNumber = await node.getBlockNumber("proven");
const provenDeadline = Date.now() + 10 * 60 * 1000;
while (provenBlockNumber < exitBlockNumber) {
  if (Date.now() > provenDeadline) {
    throw new Error(
      `Block ${exitBlockNumber} was not proven within 10 minutes (proven: ${provenBlockNumber})`,
    );
  }
  console.log(
    `   Waiting... (proven: ${provenBlockNumber}, needed: ${exitBlockNumber})`,
  );
  await new Promise((resolve) => setTimeout(resolve, 10000));
  provenBlockNumber = await node.getBlockNumber("proven");
}
console.log("Block proven!\n");

// Compute the membership witness using the message hash and the L2 tx hash.
// The node picks the smallest partial-proof root that covers the tx's checkpoint.
const witness = await node.getL2ToL1MembershipWitness(
  exitReceipt.txHash,
  msgLeaf,
);
const epoch = witness!.epochNumber;
const numCheckpointsInEpoch = witness!.numCheckpointsInEpoch;

const siblingPathHex = witness!.siblingPath
  .toBufferArray()
  .map((buf: Buffer) => `0x${buf.toString("hex")}` as `0x${string}`);
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L234-L298" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L234-L298</a></sub></sup>


Execute the deposit on L1:

```typescript title="execute_deposit_l1" showLineNumbers 
// On L1: consume the outbox message and deposit into Aave
console.log("Depositing into Aave on L1...");
// @ts-expect-error - viem type inference doesn't work with JSON-imported ABIs
const depositToAaveHash = await l1Client.writeContract({
  address: portalAddress.toString() as `0x${string}`,
  abi: AavePortal.abi,
  functionName: "depositToAave",
  args: [
    portalAddress.toString(), // recipient (matches L2 exit)
    amountToDeposit,
    false, // withCaller = false (matches caller_on_l1 = address(0))
    BigInt(epoch),
    BigInt(numCheckpointsInEpoch),
    BigInt(witness!.leafIndex),
    siblingPathHex,
  ],
});
await l1Client.waitForTransactionReceipt({ hash: depositToAaveHash });
console.log("Tokens deposited into Aave!\n");
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L300-L320" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L300-L320</a></sub></sup>


### Claim from Aave with Yield (L1 → L2)

Before withdrawing from Aave, generate a random secret and compute its hash. The secret hash is included in the L1-to-L2 message — only someone who knows the pre-image (the secret) can consume the message on L2. This prevents front-running: without the secret, no one else can claim your tokens.

Withdraw from Aave on L1 and send the message to L2. The mock pool returns 10% yield:

```typescript title="claim_from_aave_l1" showLineNumbers 
// ============================================================
// STEP 2: Claim from Aave with yield (L1 -> L2 flow)
// ============================================================
console.log("=== Claiming from Aave (with yield) ===\n");

const secret = Fr.random();
const secretHash = await computeSecretHash(secret);

// On L1: withdraw from Aave and send L1->L2 message
// @ts-expect-error - viem type inference doesn't work with JSON-imported ABIs
const claimHash = await l1Client.writeContract({
  address: portalAddress.toString() as `0x${string}`,
  abi: AavePortal.abi,
  functionName: "claimFromAavePublic",
  args: [
    amountToDeposit, // aToken amount to withdraw
    pad(account.address.toString() as `0x${string}`, { dir: "left", size: 32 }), // L2 recipient
    pad(secretHash.toString() as `0x${string}`, { dir: "left", size: 32 }),
  ],
});
const claimReceipt = await l1Client.waitForTransactionReceipt({
  hash: claimHash,
});
console.log("Aave withdrawal complete, L1->L2 message sent");
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L322-L347" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L322-L347</a></sub></sup>


Extract the message leaf index:

```typescript title="get_claim_leaf_index" showLineNumbers 
// Extract the message leaf index from the MessageSent event
const INBOX_ABI = [
  {
    type: "event",
    name: "MessageSent",
    inputs: [
      { name: "hash", type: "bytes32", indexed: true },
      { name: "inboxRollingHash", type: "bytes32", indexed: false },
      { name: "bucketSeq", type: "uint256", indexed: false },
      {
        name: "message",
        type: "tuple",
        indexed: false,
        components: [
          {
            name: "sender",
            type: "tuple",
            components: [
              { name: "actor", type: "address" },
              { name: "chainId", type: "uint256" },
            ],
          },
          {
            name: "recipient",
            type: "tuple",
            components: [
              { name: "actor", type: "bytes32" },
              { name: "version", type: "uint256" },
            ],
          },
          { name: "content", type: "bytes32" },
          { name: "secretHash", type: "bytes32" },
          { name: "index", type: "uint256" },
        ],
      },
    ],
  },
] as const;

const messageSentLogs = claimReceipt.logs
  .filter((log) => log.address.toLowerCase() === inboxAddress.toLowerCase())
  .map((log: any) => {
    try {
      const decoded = decodeEventLog({
        abi: INBOX_ABI,
        data: log.data,
        topics: log.topics,
      });
      return { log, decoded };
    } catch {
      return null;
    }
  })
  .filter(
    (item): item is { log: any; decoded: any } =>
      item !== null && (item.decoded as any).eventName === "MessageSent",
  );

const messageLeafIndex = new Fr(messageSentLogs[0].decoded.args.message.index);
console.log(`Message leaf index: ${messageLeafIndex}\n`);
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L349-L410" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L349-L410</a></sub></sup>


On the local network, L2 blocks are only produced when transactions are submitted. An L1-to-L2 message can only be consumed once an L2 block includes it, and the network waits until the message is at least 12 seconds old before including it. This utility deploys two dummy contracts (with random salts for unique addresses) to force block production. On devnet or testnet, blocks are produced continuously and this step is unnecessary:

```typescript title="mine_blocks" showLineNumbers 
// On the local network, L2 blocks are only produced when transactions are submitted.
// L1-to-L2 messages require 2 L2 blocks before they can be consumed, so we deploy
// two dummy contracts (with random salts for unique addresses) to force block production.
async function mine2Blocks(
  aztecWallet: EmbeddedWallet,
  accountAddress: AztecAddress,
) {
  await AaveBridgeContract.deploy(
    aztecWallet,
    accountAddress,
    EthAddress.ZERO,
  ).send({
    from: accountAddress,
  });
  await AaveBridgeContract.deploy(
    aztecWallet,
    accountAddress,
    EthAddress.ZERO,
  ).send({
    from: accountAddress,
  });
}
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L167-L190" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L167-L190</a></sub></sup>


Claim the tokens (with yield) on L2:

```typescript title="claim_on_l2" showLineNumbers 
// Mine blocks so the L1->L2 message is available
await mine2Blocks(aztecWallet, account.address);

// The mock Aave pool returns 10% yield, so 500 DAI becomes 550 DAI
const expectedWithYield = amountToDeposit + (amountToDeposit * 1000n) / 10000n;
console.log(
  `Expected amount with yield: ${expectedWithYield / 10n ** 18n} tokens`,
);

// On L2: consume the L1->L2 message and mint tokens (with yield)
console.log("Claiming tokens on L2...");
await l2Bridge.methods
  .claim_public(account.address, expectedWithYield, secret, messageLeafIndex)
  .send({ from: account.address });
console.log("Tokens claimed on L2!\n");
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L412-L428" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L412-L428</a></sub></sup>


### Verify

```typescript title="verify" showLineNumbers 
// Verify the user's balance includes yield
console.log("=== Verifying balances ===\n");

const { result: finalBalance } = await l2Token.methods
  .balance_of_public(account.address)
  .simulate({ from: account.address });

const initialRemaining = depositAmount - amountToDeposit; // 500 DAI not deposited
const expectedFinal = initialRemaining + expectedWithYield; // 500 + 550 = 1050 DAI

console.log(`Initial deposit:     ${depositAmount / 10n ** 18n} tokens`);
console.log(`Deposited to Aave:   ${amountToDeposit / 10n ** 18n} tokens`);
console.log(
  `Yield earned (10%):  ${(expectedWithYield - amountToDeposit) / 10n ** 18n} tokens`,
);
console.log(`Expected balance:    ${expectedFinal / 10n ** 18n} tokens`);
console.log(`Actual balance:      ${finalBalance / 10n ** 18n} tokens`);
console.log(
  `\nYield earned successfully: ${finalBalance >= expectedFinal ? "YES" : "NO"}`,
);
```
> <sup><sub><a href="https://github.com/AztecProtocol/aztec-packages/blob/10ed5e21d8871df437975aa34424c6ca71a7ec2c/docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L430-L451" target="_blank" rel="noopener noreferrer">Source code: docs/lines/v6/examples/ts/aave_bridge/scripts/index.ts#L430-L451</a></sub></sup>


Run the full flow:

```bash
npx hardhat run scripts/index.ts --network localhost
```

You should see the user start with 1000 tokens, deposit 500 to Aave, and end up with 1050 tokens (500 remaining + 550 from Aave with 10% yield).

## What You Built

A complete cross-chain DeFi integration with:

1. **L2 Bridge** (Noir) — Burns/mints tokens and handles cross-chain messages. Supports both public and private operations.
2. **L1 Portal** (Solidity) — Deposits into Aave and withdraws with yield. Handles message consumption and creation.
3. **Mock Aave** (Solidity) — Simulates yield generation for local testing.
4. **Full Flow** — Deposit tokens from L2 into Aave, earn yield, and claim back on L2.

:::warning Production Considerations

This tutorial uses mock contracts for simplicity. In production:

- Replace `MockAavePool` with a real Aave V3 pool address
- Handle Aave's variable interest rates (the withdrawn amount may differ from expectations)
- Add slippage protection and error handling for failed messages
- Consider that funds are "in flight" between chains — implement recovery mechanisms
- Add proper access controls to the portal contract

:::

## Troubleshooting

### Script hangs waiting for block to be published

The deposit flow waits for the L2 block containing your exit transaction to be included in an epoch that is submitted to L1. On the local network, this typically takes 30–60 seconds. If it takes longer, check that your local network is running and producing blocks.

### Content hash mismatch — L1 message consumption reverts

This is the most common cross-chain debugging issue. The content hash computed on L2 (via `get_withdraw_content_hash`) must exactly match what the L1 portal reconstructs via `abi.encodeWithSignature`. Double-check that:
- The function signature string matches on both sides (e.g., `"withdraw(address,uint256,address)"`)
- Parameters are in the same order and encoded as the same types
- The `caller_on_l1` value matches: `EthAddress.ZERO` on L2 corresponds to `address(0)` on L1

### "Minter not set" — L2 claim fails

If `claim_public` reverts, ensure you called `set_minter(l2Bridge.address, true)` on the Token contract **after** deploying the bridge. The bridge must be authorized as a minter before it can mint tokens on claim.

### L1→L2 message not found — claim reverts after mining blocks

An L1-to-L2 message becomes consumable once an L2 block includes it, which takes 12 to 30 seconds after the L1 transaction. Make sure `mine2Blocks` runs before the claim. If the issue persists, verify the `messageLeafIndex` extracted from the `MessageSent` event is correct.

## Next Steps

- **Test with a mainnet fork**: Use `aztec-anvil --fork-url` (or your own `anvil` install) to test against real Aave
- **Add private deposits**: Use the `claim_private` and `exit_to_l1_private` functions for privacy-preserving DeFi
- **Build a frontend**: Add a web UI for easy depositing and claiming
- **Compose with other protocols**: The same pattern works for Uniswap, Compound, or any L1 DeFi protocol

:::tip Learn More

- [Cross-chain messaging](../../foundational-topics/ethereum-aztec-messaging/index.md)
- [Token Bridge Tutorial](./token_bridge.md)
- [State management](../../foundational-topics/state_management.md)

:::

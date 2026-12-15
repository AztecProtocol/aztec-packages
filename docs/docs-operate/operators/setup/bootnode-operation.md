---
id: bootnode_operation
displayed_sidebar: operatorsSidebar
title: Using and running a bootnode
description: Learn how to connect to and operate bootnodes for peer discovery in the Aztec network.
references: ["labs/yarn-project/aztec/src/cli/cmds/start_p2p_bootstrap.ts"]
---

## Overview

Bootnodes facilitate peer discovery in the Aztec network by maintaining a list of active peers that new nodes can connect to. This guide covers how to connect your node to a bootnode and how to run your own bootnode.

## What is a bootnode?

Nodes in the Aztec network must connect to peers to gossip transactions and propagate them across the network. Bootnodes help new nodes discover and connect to these peers, enabling them to join the peer-to-peer layer.

## Prerequisites

Before proceeding, you should:

- Have the Aztec node software installed
- Understand basic command-line operations
- For running a bootnode: Have the necessary network infrastructure and port access

## Connecting to a bootnode

To connect your node to a bootnode for peer discovery, obtain the bootnode's ENR (Ethereum Node Record) and pass it to your node at startup. The setting accepts a comma-separated list of bootstrap node ENRs.

### Connect with Docker Compose

Add the ENR to your node's `.env` file using the `BOOTSTRAP_NODES` environment variable:

```bash
BOOTSTRAP_NODES=[ENR]
```

For multiple bootnodes:

```bash
BOOTSTRAP_NODES=[ENR1],[ENR2],[ENR3]
```

Then add the environment variable to your `docker-compose.yml`:

```yaml
environment:
  # ... other environment variables
  BOOTSTRAP_NODES: ${BOOTSTRAP_NODES}
```

### Connect with the CLI

Pass the ENR to your node using the `--p2p.bootstrapNodes` flag:

```bash
aztec start --node --p2p.bootstrapNodes [ENR]
```

For multiple bootnodes:

```bash
aztec start --node --p2p.bootstrapNodes [ENR1],[ENR2],[ENR3]
```

## Running a bootnode

You can run a bootnode with Docker Compose or with the CLI. Both start the node with `--p2p-bootstrap` and take the same two settings:

| Setting | `.env` variable | CLI flag |
| --- | --- | --- |
| The port the bootnode advertises in its ENR (defaults to the `P2P_PORT` value) | `P2P_BROADCAST_PORT` | `--p2pBootstrap.p2pBroadcastPort` |
| The file holding the bootnode's private key, which keeps its identity across restarts | `PEER_ID_PRIVATE_KEY_PATH` | `--p2pBootstrap.peerIdPrivateKeyPath` |

If a private key exists at that path, the bootnode uses it for its identity. If none exists, the bootnode generates one and saves it there, so it keeps the same ENR across restarts.

### Run with Docker Compose

Create a `docker-compose.yml` file for your bootnode:

```yaml
services:
  aztec-bootnode:
    image: "azteclabs/aztec:#release_version"
    container_name: "aztec-bootnode"
    ports:
      - ${P2P_PORT}:${P2P_PORT}
      - ${P2P_PORT}:${P2P_PORT}/udp
    volumes:
      - ${DATA_DIRECTORY}:/var/lib/data
    environment:
      P2P_PORT: ${P2P_PORT}
      P2P_BROADCAST_PORT: ${P2P_BROADCAST_PORT}
      PEER_ID_PRIVATE_KEY_PATH: ${PEER_ID_PRIVATE_KEY_PATH}
    entrypoint: >-
      node
      --no-warnings
      /usr/src/yarn-project/aztec/dest/bin/index.js
      start
      --p2p-bootstrap
    networks:
      - aztec
    restart: always

networks:
  aztec:
    name: aztec
```

Then set the ports, the data directory and the key path in your `.env` file:

```bash
P2P_PORT=40400
P2P_BROADCAST_PORT=[PORT]
DATA_DIRECTORY=./data
PEER_ID_PRIVATE_KEY_PATH=/var/lib/data/bootnode-peer-id
```

### Run with the CLI

```bash
aztec start --p2p-bootstrap \
  --p2pBootstrap.p2pBroadcastPort [PORT] \
  --p2pBootstrap.peerIdPrivateKeyPath [PATH]
```

### Obtaining your bootnode's ENR

After starting your bootnode, obtain its ENR from the startup logs. You can share this ENR with node operators who want to connect to your bootnode.

### Adding your bootnode to the default set

:::info

The process for adding bootnodes to Aztec's default bootnode list is currently being finalized. For now, share your bootnode ENR directly with node operators who
want to connect.

:::

## Verification

To verify your bootnode setup:

### For nodes connecting to a bootnode

1. **Check logs**: Look for messages indicating successful peer discovery
2. **Verify peer count**: Confirm your node has connected to peers from the bootnode
3. **Monitor network activity**: Ensure transactions are being gossiped correctly

### For bootnode operators

1. **Confirm bootnode is running**: Check that the process started successfully
2. **Verify port accessibility**: Ensure the configured port is open and accessible
3. **Monitor peer connections**: Check logs for incoming peer connection requests
4. **Validate ENR generation**: Confirm your bootnode's ENR is displayed in the logs

## Troubleshooting

### Cannot connect to bootnode

**Issue**: Your node fails to connect to the specified bootnode.

**Solutions**:
- Verify the ENR is correct and properly formatted
- Check network connectivity to the bootnode's address
- Ensure the bootnode is running and accessible
- Confirm firewall rules allow P2P connections

### Bootnode not discovering peers

**Issue**: Your bootnode isn't discovering or storing peers.

**Solutions**:
- Verify the bootnode (its container, or the `aztec start --p2p-bootstrap` process) is running with the correct configuration
- Check that the P2P port is properly configured and accessible
- Review logs for error messages or connection issues
- Ensure sufficient system resources are available

### Private key path errors

**Issue**: Errors occur when specifying the peer ID private key path (`PEER_ID_PRIVATE_KEY_PATH` or `--p2pBootstrap.peerIdPrivateKeyPath`).

**Solutions**:

- Verify the path exists and is writable (on Docker, within the container)
- Check file permissions for the directory and file
- Ensure the path doesn't contain invalid characters
- On Docker, ensure the volume mount is correctly configured in docker-compose.yml
- Confirm the private key file format is correct (if reusing an existing key)

## Next Steps

- Monitor your bootnode or node connections regularly
- Consider running multiple bootnodes for redundancy
- Join the Aztec community to share your bootnode ENR with other operators

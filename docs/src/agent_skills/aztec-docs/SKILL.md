---
name: aztec-docs
description: Find and read the Aztec documentation (docs.aztec.network) as markdown. Use when a task involves Aztec, Aztec.nr, Aztec.js, the PXE, Aztec nodes or the Aztec networks, and you need current docs, API reference or migration notes instead of training data.
---

# Aztec documentation

Aztec is the decentralized Ethereum L2 for building private apps. Its documentation at https://docs.aztec.network changes with each release, and your training data is likely out of date: read the docs before you write Aztec code or answer Aztec questions.

## Find a page

- **Search**: `GET https://docs.aztec.network/.well-known/search?q=[QUERY]` returns the best matching pages as markdown, each with a link to its markdown version. Search covers the developer docs, the operator docs and the Aztec.nr API reference of the version the networks run.
- **Index**: [llms.txt](https://docs.aztec.network/llms.txt) lists every page with a one-line summary. Its "Start here" section names the pages for the common tasks.
- **Everything at once**: [llms-full.txt](https://docs.aztec.network/llms-full.txt) holds the complete docs in one file. It is large: prefer search or the index.

## Read a page

- Append `.md` to any page URL for its markdown, for example https://docs.aztec.network/developers/overview.md.
- Or request the normal URL with an `Accept: text/markdown` header.
- The Aztec.nr API reference has an index per version, linked from llms.txt, with a markdown page per module and item.

## Upgrade a project

The [migration notes](https://docs.aztec.network/developers/docs/resources/migration_notes.md) list every breaking change by version. Add `?from=[YOUR_VERSION]&to=[TARGET_VERSION]` (for example `?from=5.2.0&to=6.0.0`) to get only the notes an upgrade crosses, oldest first.

## Rules that save time

- Compile and test contracts with `aztec compile` and `aztec test`, never `nargo compile` or `nargo test`: plain nargo produces incomplete artifacts.
- Never call `bb` directly: the PXE and Aztec.js handle proving.
- Hash with Poseidon2 unless a protocol requires another hash.
- Match the docs version to the network: the networks page, https://docs.aztec.network/networks.md, names the version each network runs.

## Tools

- MCP server for these docs (Streamable HTTP, no authentication): `https://docs.aztec.network/mcp`, with `search_docs` and `read_page` tools.
- For code search across the Aztec repositories, the [AI tooling page](https://docs.aztec.network/developers/ai_tooling.md) describes the `@aztec/mcp-server` package and project instruction files.

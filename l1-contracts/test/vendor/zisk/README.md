# ZisK's sample pilfflonk proof, for tests only

Third-party data. Do not edit it.

`blake3_pilfflonk.json` is ZisK's sample pilfflonk proof for its Blake3 verifier contract, as its
verifier takes it: the program key (`programVK`), the aggregation key (`rootCVadcopFinal`), the
512 bytes of public values and the 211 words of the proof. It is a proof of another program than
the epoch program, for the release whose verifier is in `src/vendor/zisk/`.

- **Repository:** https://github.com/0xPolygonHermez/zisk, tag `v1.4.0-alpha` (commit
  `64a1f1664184e76053686745d50c6b9aaa51b034`)
- **Source:** `zisk-contracts/test/blake3_pilfflonk.bin` (SHA-256
  `002e1c53bd52a05f733835d10d12b7506e215e33e9be08e4d5c210245596ad8b`), exported with the release's
  own tool: `cargo-zisk-dev export-solidity-calldata -p blake3_pilfflonk.bin -o blake3_pilfflonk.json`
- **Licence:** MIT OR Apache-2.0, the repository's (`LICENSE-MIT`, `LICENSE-APACHE`)

# Compressing public bytecode for the zkVM guest: findings

Date: 2026-11-20. Measurements: ZisK 1.4.0-alpha's emulator (`ziskemu`) on the shared dev host, a
standalone decompression guest (section 7), contract artifacts from `labs` at `4c44e495`. Reference
costs of the epoch program come from the reports at `avm-simulator-rs` `462dd7cda8`.

## 1. Summary

The question: which compression format for public bytecode gives the most saving per zkVM step
spent decompressing it in a RISC-V guest?

- **Recommended: the LZ4 block format with a fixed 64 KB dictionary that is part of the
  protocol.** It brings bytecode to 37.6% of its size at 5.9 ZisK steps per output byte (7.8
  without DMA, close to SP1). A class of the largest size (92,969 bytes) would cost about 0.5 M
  steps, about what decoding it into instructions already costs (0.52 M).
- **The dictionary is the largest single gain.** Every contract repeats aztec-nr's dispatch and
  storage code. The median contract goes from 69% of raw with plain LZ4 to 33% with the
  dictionary. Half the corpus is under 2.6 KB, too small for plain LZ77 to find much.
- **Entropy-coded formats save 3 to 10 more points of raw for 4 to 10 times the steps.**
  Deflate with a dictionary reaches 34.6% at 24 steps per byte, zstd with a dictionary 27.7% at
  57. Each byte saved beyond LZ4 with a dictionary costs about 500 to 600 steps, against about
  13 steps per byte that the guest spends on blob data.
- **Brotli, LZMA and zstd without a dictionary are beaten on both size and cost** by another
  option.
- **The format's simplicity matters as much as its cost.** Under the class logs plan the class id
  commits to the published payload, so the decoder is consensus-critical: it must be a total
  function of adversarial input, identical in TypeScript, C++ and Rust. The LZ4 block format is
  the smallest such specification of the candidates.

## 2. Where decompression would run

`CLASS_LOGS_PLAN.md` makes a class's bytecode commitment the SHA-256 digest of its log payload, and
requires every payload to decode to some bytecode. A compressed payload fits that design
unchanged: the guest hashes the published, compressed bytes, and decompression becomes one more
step of decoding a payload into bytecode.

The consequence is that **decompression runs once per class per batch that calls it**, where
decoding into instructions runs today, not once per publication. A class used in many epochs is
decompressed in each of them, so the per-use cost decides the choice.

The alternative is to commit to the raw bytecode and decompress only in the epoch that publishes
the class. Executions would then hash raw bytes and never decompress, which would make a heavier
codec affordable. But nothing would check at publication that the payload decompresses to the
committed bytecode, unless the private registry circuit decompressed in Noir. A mismatched class
would be registered with no runnable bytecode. These findings do not pursue it.

## 3. Measurements

### 3.1 Corpus

- The `public_dispatch` bytecode (raw AVM bytecode, base64 in the artifact) of every artifact in
  `labs/noir-projects/noir-contracts/target` and `noir-projects/fnd/protocol-contracts-artifacts`,
  deduplicated by SHA-256.
- 52 bytecodes, 339,499 bytes in all. 12 are test contracts (`AvmTest`, `AvmGadgetsTest`,
  `TestToken`, ...); 2 are protocol contracts (`ContractInstanceRegistry`, `FeeJuice`).
- Sizes from 22 bytes (`Counter`) to 52,193 bytes (`AvmTest`); quartiles 1,375, 2,622 and 8,185
  bytes.
- All were compiled by one toolchain version.

### 3.2 Method

- **Each bytecode is compressed alone**, as a class is published, with each compressor at its
  strongest setting, since compression is off-chain:
  - LZ4: LZ4-HC level 12 (lz4 1.10.0), block format;
  - deflate: raw deflate, zlib level 9;
  - zstd: 1.5.7, level 22, no checksum, no dictionary id in the frame;
  - Brotli: quality 11, window 22;
  - LZMA: the `.lzma` format, preset 9e (liblzma).
- **Dictionaries** come from zstd's trainer (the `zstd` crate's `dict::from_samples`), with 4-fold
  cross-validation: bytecode i is in fold i mod 4 and is compressed with a dictionary trained on
  the other three folds, never on itself. The same dictionary bytes serve LZ4 (external
  dictionary), deflate (preset dictionary, of which only the last 32 KB is reachable) and zstd.
- **Decoders** run in a standalone ZisK guest built like `avm-simulator-rs/zisk/program` (ZisK's
  toolchain, `riscv64ima-zisk-zkvm-elf`, fat LTO, one codegen unit, dlmalloc):
  - `lz4_flex` 0.11.7 with `safe-decode` and `checked-decode`, the configuration for untrusted
    input;
  - `miniz_oxide` 0.8.9, core inflate, with the dictionary as a prefix of the output buffer;
  - `ruzstd` 0.8.3;
  - `brotli-decompressor` 5.0.3;
  - `lzma-rs` 0.3.0.
- **Inputs** are frames read with `ziskos::io::read_slice` (no copy): the codec, the dictionary,
  the compressed bytes, the length. The guest commits a checksum of its output, which the host
  checks against the original. All 1,456 runs matched.
- **Decode cost** is `ziskemu`'s step count minus that of a run of the same guest that checksums
  the raw bytes without decoding. It includes allocating the output. A linear fit over the corpus
  gives a fixed cost and a cost per output byte.
- **A second build without DMA** (`-C target-feature=-zisk-dma`, and `memcpy`, `memmove`, `memset`
  and `memcmp` as plain loops, as `zisk.sh --no-dma` does) stands in for SP1. The ZisK README
  measures that build within 5% of SP1's cycles.

### 3.3 Size

Compressed size as a percentage of raw:

| Codec | All 52 (aggregate) | 40 non-test | Median contract | 31 contracts under 4 KB |
|---|---|---|---|---|
| LZ4 | 55.3 | 61.6 | 69.3 | 69.6 |
| **LZ4 + 64K dictionary** | **37.6** | **37.1** | **33.0** | **29.9** |
| Deflate | 42.3 | 45.9 | 50.8 | 51.4 |
| Deflate + 32K dictionary | 34.6 | 34.8 | 31.7 | 29.4 |
| zstd | 38.6 | 42.7 | 49.8 | 50.1 |
| zstd + 64K dictionary | 27.7 | 28.6 | 25.5 | 24.3 |
| Brotli | 37.0 | 41.3 | 47.9 | 48.4 |
| LZMA | 35.3 | 39.8 | 47.2 | 48.2 |

Without a dictionary, the small contracts barely compress with any codec. With one, they compress
best.

### 3.4 Decode cost

ZisK steps, with DMA (ZisK's default) unless the column says otherwise:

| Codec | Steps per byte | Fixed | Per byte (fit) | Median contract (2.6 KB) | Largest class (92,969 B)* | Steps per byte, no DMA |
|---|---|---|---|---|---|---|
| LZ4 | 3.7 | ~0 | 3.8 | 9 k | 0.35 M | 5.3 |
| **LZ4 + 64K dictionary** | **5.9** | **3.6 k** | **5.3** | **18 k** | **0.50 M** | **7.8** |
| Deflate | 27.2 | 59 k | 18.2 | 106 k | 1.75 M | 30.1 |
| Deflate + 32K dictionary | 24.1 | 37 k | 18.3 | 86 k | 1.74 M | 31.0 † |
| zstd | 56.5 | 90 k | 42.6 | 202 k | 4.05 M | 68.9 |
| zstd + 64K dictionary | 57.4 | 122 k | 38.6 | 224 k | 3.71 M | 91.4 † |
| Brotli | 68.4 | 148 k | 45.7 | 268 k | 4.40 M | 73.1 |
| LZMA | 183.2 | 186 k | 154.7 | 592 k | 14.6 M | 192.4 |

\* Extrapolated from the fit; the largest bytecode measured is 52 KB.
† Measured with a 16 KB dictionary. Both harness decoders copy the whole dictionary on each call
(deflate into its output buffer, `ruzstd` into its window), which shows up in the fixed cost
without DMA. A real implementation would avoid that copy.

- Steps per byte is the aggregate: total decode steps over total raw bytes.
- **ZisK's own cost estimate** (`VARIABLE` in `ziskemu -X`) is 90 to 110 units per step for every
  codec, so the ranking is the same on cost as on steps.
- **Fixed costs dominate small contracts** for the entropy coders: building Huffman or FSE tables
  per block. Deflate's 37 to 59 k steps is more than the whole LZ4 decode of a median contract.
- **Without DMA**, LZ4's cost rises most in relative terms, because its matches are copies, but
  it stays the cheapest by a factor of 4.

### 3.5 Dictionary size

Aggregate size, % of raw, by dictionary size (cross-validated as above):

| Dictionary | LZ4 | Deflate | zstd |
|---|---|---|---|
| 4 KB | 46.9 | 37.4 | 33.3 |
| 8 KB | 44.5 | 36.2 | 32.0 |
| 16 KB | 42.0 | 35.2 | 30.9 |
| 32 KB | 39.9 | 34.6 | 29.7 |
| 64 KB | 37.6 | 34.5 | 27.7 |

LZ4's window is 64 KB, so a 64 KB dictionary is the useful maximum; deflate's 32 KB window caps it
at 32 KB. LZ4 reads the dictionary in place, so its size costs no decode steps; it is a constant
in the guest's image and in every node.

### 3.6 Against the guest's other costs

| Work in the epoch program | Cost | Source |
|---|---|---|
| Decoding a class's bytecode into instructions | 5.5 steps per byte | `CLASS_LOGS_REPORT.md` |
| SHA-256 of a class's payload | ~42 steps per field, ~1.4 per byte | `CLASS_LOGS_REPORT.md` |
| A class id | ~21 k per class | `CLASS_LOGS_REPORT.md` |
| A blob field | ~400 steps per field, ~13 per byte | `BLOBS_REPORT.md` |
| One tx in a mixed epoch | ~1.17 M steps | `EPOCH_PROGRAM_REPORT.md` |

- **LZ4 with a dictionary costs about the same as the decoding pass that already runs**, and
  about 9.4 steps per byte saved (12.5 without DMA). That is less than the ~13 steps per byte the
  guest spends on blob data, so decompressing a class once costs less than the blob work the saved
  bytes would have cost.
- **The next steps up cost far more per extra byte saved.** From LZ4 with a dictionary to deflate
  with one: 3.0 points of raw for 18 more steps per byte, about 610 steps per extra byte saved.
  From deflate to zstd, both with dictionaries: 6.9 points for 33 more, about 480 steps per byte.
- **For a class of the largest size**, zstd with a dictionary would publish about 830 fields
  against LZ4's 1,130 (at the corpus's average ratios), about 9 KB less blob data. It would cost
  about 3.2 M more steps in every batch that calls the class, nearly three transactions' worth.

## 4. Recommendation and format notes

Use the LZ4 block format with a protocol dictionary:

- **The payload carries a header**: a dictionary id (0 for none) and the decompressed length,
  then the LZ4 block. The length must be capped at the maximum bytecode size: LZ4 can expand
  about 255 to 1, so a full-size payload could otherwise declare tens of megabytes.
- **Decoding is a total function.** Any malformed block decodes to a defined result, empty
  bytecode for example, in line with the class logs plan's rule that every payload decodes to some
  bytecode.
- **Write the decoder's behaviour on malformed input into the specification**, with test vectors
  shared by every language, rather than inheriting what a library accepts. Cases: offset 0, an
  offset before the start of the dictionary, output past the declared length, input left after
  the last sequence, the end-of-block rules. The LZ4 block specification states its end-of-block
  rules as encoder restrictions, so two decoders can disagree on a block that breaks them.
- **The dictionary is a protocol constant** with its hash among the constants. A dictionary
  trained on a later aztec-nr gets a new id; classes published under an older id keep it.
- **Compression is the wallet's choice.** Only the decoder is protocol. LZ4-HC level 12 or an
  optimal parser gives the sizes measured here.

A heavier codec is the right call only if blob space, not proving, turns out to be the binding
constraint, or if the commitment moves to the raw bytecode (section 2). These findings do not
price L1 data against proving.

## 5. Caveats

- **One toolchain version, test-heavy.** Cross-validation shows the dictionary generalizes to
  contracts it was not trained on, built with the same aztec-nr. How quickly it loses value as
  aztec-nr and the transpiler change was not measured.
- **Off-the-shelf decoders.** None is tuned for a zkVM; `ruzstd` in particular is not a fast
  decoder. Absolute costs could drop, but the gaps between codecs are 4 to 30 times.
- **Emulation only.** Nothing was proven. ZisK proves fixed-size segments, so a small addition
  can fall inside a segment's padding (`ZISK_REPORT.md`).
- **SP1 was not run.** The no-DMA build stands in for it.
- **Not tried:** a transform that knows the AVM's wire format (for example, separate streams for
  opcodes and operands) before LZ4, or fixed Huffman tables for literals. Either might land
  between LZ4 and deflate on both axes.

## 6. Next steps

1. Confirm that the commitment stays on the published payload (section 2), since the choice of
   codec depends on it.
2. Write the strict LZ4-with-dictionary specification and its cross-language vectors. Implement
   it where a payload becomes bytecode: the guest's class check, and the node's
   `ContractClassPublishedEvent.fromLog`.
3. Train the dictionary on the contracts that matter at the release toolchain (token, AMM,
   accounts, protocol contracts). Measure its drift by compressing contracts built with an older
   and a newer aztec-nr.
4. Optionally, measure an AVM-aware transform before LZ4.

## 7. Reproducing the measurements

The harness is not in the repository. It has three parts:

- **A host tool** (Rust, `lz4-sys`, `flate2` with zlib, `zstd`, `brotli`, `xz2`). It trains the
  per-fold dictionaries, compresses every bytecode with every codec, checks each round trip with
  the decoders the guest uses, and writes a size table.
- **A ZisK guest** with the decoders of section 3.2, built twice with `cargo-zisk build --release`:
  as is, and with `--features no-dma` and
  `CARGO_TARGET_RISCV64IMA_ZISK_ZKVM_ELF_RUSTFLAGS="-C target-feature=-zisk-dma"`. Its `build.rs`
  and `mem.rs` are copies of `avm-simulator-rs/zisk/program`'s.
- **A runner** that writes each input in `zisk.sh`'s frame format (length as 8 little-endian bytes,
  data padded to 8), runs `ziskemu -e <elf> -i <input> -X -o <outputs>`, reads `STEPS` and
  `VARIABLE`, and checks the committed checksum.

All 1,456 emulator runs take about 30 s on 8 parallel jobs. Each guest build takes about 3
minutes.

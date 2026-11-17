#!/usr/bin/env node
// Runs the C++ simulator (SimulateWithHints, through @aztec-foundation/bb-avm-sim) on msgpack
// AvmProvingInputs files and writes each msgpack TxSimulationResult next to its input as
// <name>.cpp_result.bin, or into --out-dir.
//
// Usage: gen_cpp_results.mjs [--out-dir <dir>] <input file or directory>...
//
// Directories are scanned for *.bin files that are not themselves results. The bb-avm-sim binary
// is taken from BB_AVM_SIM_PATH, defaulting to barretenberg/cpp/build/bin/bb-avm-sim.
import {
  existsSync,
  readdirSync,
  readFileSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const RESULT_SUFFIX = ".cpp_result.bin";

const args = process.argv.slice(2);
let outDir;
const targets = [];
for (let i = 0; i < args.length; i++) {
  if (args[i] === "--out-dir") {
    outDir = args[++i];
  } else {
    targets.push(args[i]);
  }
}
if (targets.length === 0) {
  console.error(
    "usage: gen_cpp_results.mjs [--out-dir <dir>] <input file or directory>...",
  );
  process.exit(1);
}

const inputs = targets.flatMap((target) =>
  statSync(target).isDirectory()
    ? readdirSync(target)
        .filter(
          (name) => name.endsWith(".bin") && !name.endsWith(RESULT_SUFFIX),
        )
        .sort()
        .map((name) => join(target, name))
    : [target],
);

process.env.BB_AVM_SIM_PATH ??= join(
  root,
  "barretenberg/cpp/build/bin/bb-avm-sim",
);
if (!existsSync(process.env.BB_AVM_SIM_PATH)) {
  console.error(
    `bb-avm-sim not found at ${process.env.BB_AVM_SIM_PATH}; build it or set BB_AVM_SIM_PATH`,
  );
  process.exit(1);
}

const pkg = join(root, "barretenberg/ts/bb-avm-sim/dest/index.js");
const { AvmService } = await import(pathToFileURL(pkg).href);
const service = await AvmService.create({ backend: "process" });
let failures = 0;
try {
  for (const input of inputs) {
    const name = basename(input, ".bin");
    const output = join(outDir ?? dirname(input), name + RESULT_SUFFIX);
    try {
      const { result } = await service.simulateWithHints({
        inputs: readFileSync(input),
      });
      writeFileSync(output, result);
      console.log(`${input} -> ${output}`);
    } catch (err) {
      failures++;
      console.error(`${input}: C++ simulation failed: ${err?.message ?? err}`);
    }
  }
} finally {
  await service.destroy();
}
process.exit(failures === 0 ? 0 : 1);

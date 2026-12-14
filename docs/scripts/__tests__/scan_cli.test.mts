import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import path from "node:path";
import { test } from "node:test";

const generator = path.resolve(import.meta.dirname, "../cli_reference_generation");

// Commander prints an aliased command as `name|alias`; scanning that string runs `aztec name|alias --help`,
// which prints the parent's help, so the command and its subcommands drop out of the reference.
test("a commander alias does not become part of the command name", () => {
  const help = [
    "Usage: aztec [options] [command]",
    "",
    "Commands:",
    "  validator-keys|valKeys [options]   Manage validator keystores for node operators",
    "  start [options]                    Starts Aztec modules.",
    "",
  ].join("\n");
  const names = execFileSync(
    "python3",
    [
      "-I",
      "-c",
      "import json, sys; sys.path.insert(0, sys.argv[1]); from scan_cli import CLIScanner; " +
        "print(json.dumps(sorted(c['name'] for c in CLIScanner.__new__(CLIScanner).parse_commander_help(sys.stdin.read())['commands'])))",
      generator,
    ],
    { input: help, encoding: "utf8" },
  );
  assert.deepEqual(JSON.parse(names), ["start", "validator-keys"]);
});

// Commander exits with process.exit after printing help, and Node drops whatever a pipe has not taken
// by then: `aztec start --help` (over 64 KiB) lost its tail when the scanner read it through a pipe.
test("help output longer than a pipe buffer is captured whole", () => {
  const size = 200_000;
  const printer = `process.stdout.write("x".repeat(${size})); process.exit(0)`;
  const captured = execFileSync(
    "python3",
    [
      "-I",
      "-c",
      "import sys; sys.path.insert(0, sys.argv[1]); from scan_cli import CLIScanner; " +
        "print(len(CLIScanner().run_command([sys.argv[2], '-e', sys.argv[3]])))",
      generator,
      process.execPath,
      printer,
    ],
    { encoding: "utf8" },
  );
  assert.equal(Number(captured.trim()), size);
});

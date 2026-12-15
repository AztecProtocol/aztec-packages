import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { test } from "node:test";
import line from "../../src/preprocess/line.js";

const docsDir = path.resolve(import.meta.dirname, "../..");
const read = (rel: string) => fs.readFileSync(path.join(docsDir, rel), "utf8");

// A release's snapshot serves Alpha and Testnet alike, so a page must read right on both: a branch on the
// release type freezes one network's text into the snapshot the other also reads.
const TREES = ["docs", "docs-participate", "docs-developers", "docs-operate"];
const ALLOWED_BRANCHES: Record<string, string> = {
  "docs-participate/token/index.md":
    "unversioned, so it is never snapshotted; production builds with no RELEASE_TYPE, which renders no testnet block",
};
const lineRoots = () => line.lineNames(path.dirname(docsDir)).map((name: string) => `lines/${name}`);

function pages(dir: string): string[] {
  if (!fs.existsSync(path.join(docsDir, dir))) return [];
  return fs
    .readdirSync(path.join(docsDir, dir), { recursive: true, encoding: "utf8" })
    .filter((f) => /\.mdx?$/.test(f))
    .map((f) => path.posix.join(dir, f.split(path.sep).join("/")));
}

test("no page branches on testnet or mainnet", () => {
  const files = [...TREES, ...lineRoots().flatMap((root) => ["docs-developers", "docs-operate"].map((t) => `${root}/${t}`))].flatMap(pages);
  // The directives as conditional_content.js finds them: `#if(...)` anywhere on a line, `#elif(...)` at its start.
  const branching = files.filter((f) => /#if\((?:testnet|mainnet)\)\s*\n|^#elif\((?:testnet|mainnet)\)\s*\n/m.test(read(f)));
  assert.deepEqual(branching.filter((f) => !Object.hasOwn(ALLOWED_BRANCHES, f)), []);
  assert.deepEqual(Object.keys(ALLOWED_BRANCHES).filter((f) => !branching.includes(f)), [], "an allowed page no longer branches: drop it");
});

const ADDRESS = /0x[0-9a-fA-F]{40}\b/g;

/** The Governance Staking Escrow row of networks.md: [Alpha, Testnet]. */
function networksGse(): [string, string] {
  const row = read("docs/networks.md").split("\n").find((l) => /^\|\s*\*\*Governance Staking Escrow\*\*/.test(l));
  // Each cell names its address twice, as link text and in the explorer URL.
  const found = [...new Set((row?.match(ADDRESS) ?? []).map((a) => a.toLowerCase()))];
  assert.equal(found.length, 2, `networks.md: no Governance Staking Escrow row with two addresses: ${row}`);
  return [found[0], found[1]];
}

const GSE = /gse|governance staking escrow/i;
const isRow = (line = "") => /^[\s>]*\|/.test(line);

/** Lines of a page that state a GSE address: those naming the GSE, and every row of a table whose header does. */
function gseLines(page: string): [number, string][] {
  let gseTable = false;
  return page.split("\n").flatMap((text, i, lines): [number, string][] => {
    gseTable = isRow(text) && (isRow(lines[i - 1]) ? gseTable : GSE.test(text));
    return gseTable || GSE.test(text) ? [[i + 1, text]] : [];
  });
}

/** The GSE addresses a line may hold: the named network's, or either when it names both or neither. */
function allowedGse(text: string, [alpha, testnet]: [string, string]): string[] {
  const isAlpha = /\b(?:alpha|mainnet)\b/i.test(text);
  const isTestnet = /\b(?:testnet|sepolia)\b/i.test(text);
  return isAlpha === isTestnet ? [alpha, testnet] : isAlpha ? [alpha] : [testnet];
}

function wrongGse(f: string, gse: [string, string]): string[] {
  return gseLines(read(f)).flatMap(([n, text]) =>
    (text.match(ADDRESS) ?? []).filter((a) => !allowedGse(text, gse).includes(a.toLowerCase())).map((a) => `${f}:${n}: ${a}`),
  );
}

const operateRoots = () => ["docs-operate", ...lineRoots().map((root) => `${root}/docs-operate`)];

test("every GSE address on an operator page is the one networks.md lists", () => {
  const gse = networksGse();
  assert.deepEqual(operateRoots().flatMap(pages).flatMap((f) => wrongGse(f, gse)), []);
});

test("the keystore guide's GSE table still lists both networks", () => {
  // Without this, renaming the table's header out of the GSE pattern would leave its rows unchecked.
  for (const root of operateRoots()) {
    const f = `${root}/operators/keystore/creating-keystores.md`;
    const found = new Set(gseLines(read(f)).flatMap(([, text]) => (text.match(ADDRESS) ?? []).map((a) => a.toLowerCase())));
    assert.deepEqual([...found].sort(), [...networksGse()].sort(), f);
  }
});

test("NETWORK_TOKENS holds the GSE addresses networks.md lists", () => {
  const tokens = read("src/components/OperatorConfig/context.js");
  const got = ["mainnet", "testnet"].map(
    (network) => new RegExp(`\\n  ${network}: \\{[^}]*?GSE_ADDR: '(0x[0-9a-fA-F]{40})'`).exec(tokens)?.[1]?.toLowerCase(),
  );
  assert.deepEqual(got, networksGse());
});

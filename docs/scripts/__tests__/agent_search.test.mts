import assert from "node:assert/strict";
import { test } from "node:test";
import { loadPagefind, readPage, renderResults, scopeTags, searchHandler, searcher } from "../../netlify/lib/docs_agent.mjs";

const ORIGIN = "https://docs.example";
const CONFIGS = { developer: { mainnet: "v6.0.0", testnet: "v7.0.0" }, network: { testnet: "v6.0.0" } };
const TAGS = { default: 9, "docs-root-current": 1, "docs-participate-current": 1, "docs-developer-v5.2.0": 1, "docs-developer-v6.0.0": 1, "docs-developer-v7.0.0": 1, "docs-network-v6.0.0": 1 };

type Page = { url: string; tag: string; title: string; excerpt: string };
const PAGES: Page[] = [
  { url: "/developers/docs/aztec-js/how_to_deploy_contract", tag: "docs-developer-v6.0.0", title: "Deploying contracts", excerpt: "Deploy a <mark>contract</mark> with &lt;T&gt;" },
  { url: "/aztec-nr-api/v6.0.0/noir_aztec/state_vars/struct.PrivateSet", tag: "default", title: "aztec-nr", excerpt: "pub struct PrivateSet" },
  { url: "/developers/v5.2.0/docs/old", tag: "docs-developer-v5.2.0", title: "Old", excerpt: "old" },
];

/** A Pagefind that returns, in order, the PAGES whose tag a search allows; `searches` records each filter. */
function fakePagefind() {
  const searches: unknown[] = [];
  return {
    searches,
    filters: async () => ({ docusaurus_tag: TAGS }),
    search: async (_query: string, options: { filters: { docusaurus_tag: { any: string[] } } }) => {
      searches.push(options.filters.docusaurus_tag.any);
      const allowed = new Set(options.filters.docusaurus_tag.any);
      return {
        results: PAGES.filter((p) => allowed.has(p.tag)).map((p) => ({
          data: async () => ({ url: `${ORIGIN}${p.url}`, meta: { title: p.title }, filters: { docusaurus_tag: [p.tag] }, excerpt: p.excerpt }),
        })),
      };
    },
  };
}

test("search covers the version the root serves (mainnet's) and every unversioned page", () => {
  assert.deepEqual(scopeTags(TAGS, CONFIGS), ["default", "docs-participate-current", "docs-root-current", "docs-developer-v6.0.0", "docs-network-v6.0.0"]);
});

test("results name each page, its markdown twin and its section, with the excerpt as plain text", async () => {
  const pagefind = fakePagefind();
  const body = await searcher({ load: async () => pagefind, configs: CONFIGS })("deploy", { origin: ORIGIN, limit: "5" });
  assert.equal(
    body,
    [
      '# Search results for: "deploy"',
      "",
      "2 pages from the Aztec documentation, best match first. Fetch a result's Markdown URL to read the whole page.",
      "",
      "## 1. Deploying contracts",
      "",
      `- Page: ${ORIGIN}/developers/docs/aztec-js/how_to_deploy_contract`,
      `- Markdown: ${ORIGIN}/developers/docs/aztec-js/how_to_deploy_contract.md`,
      "- Section: Build, v6.0.0",
      "",
      "Deploy a contract with <T>",
      "",
      "## 2. struct PrivateSet",
      "",
      `- Page: ${ORIGIN}/aztec-nr-api/v6.0.0/noir_aztec/state_vars/struct.PrivateSet`,
      `- Markdown: ${ORIGIN}/aztec-nr-api/v6.0.0/noir_aztec/state_vars/struct.PrivateSet.md`,
      "- Section: Aztec.nr API",
      "",
      "pub struct PrivateSet",
      "",
    ].join("\n"),
  );
});

test("no results point at the index", () => {
  assert.match(renderResults("zzz", [], ORIGIN), /No pages matched\. .*https:\/\/docs\.example\/llms\.txt/);
});

test("the endpoint answers GET, HEAD and QUERY in markdown, and rejects what it cannot search", async () => {
  const seen: unknown[] = [];
  const handler = searchHandler(async (query: string, options: unknown) => {
    seen.push([query, options]);
    return `# Search results for: "${query}"\n`;
  });
  const get = await handler(new Request(`${ORIGIN}/.well-known/search?q=${encodeURIComponent(" deploy  ")}&limit=3`));
  assert.equal(get.status, 200);
  assert.equal(get.headers.get("content-type"), "text/markdown; charset=utf-8");
  assert.equal(get.headers.get("accept-query"), "text/plain, application/json");
  assert.equal(await get.text(), '# Search results for: "deploy"\n');
  const head = await handler(new Request(`${ORIGIN}/.well-known/search?q=x`, { method: "HEAD" }));
  assert.deepEqual([head.status, await head.text()], [200, ""]);
  for (const [type, body] of [["text/plain", "notes"], ["application/json", '{"q":"notes"}']]) {
    const query = await handler(new Request(`${ORIGIN}/.well-known/search`, { method: "QUERY", headers: { "content-type": type }, body }));
    assert.equal(await query.text(), '# Search results for: "notes"\n');
  }
  assert.deepEqual(seen[0], ["deploy", { origin: ORIGIN, limit: "3" }]);
  for (const url of ["/.well-known/search", "/.well-known/search?q=%20", `/.well-known/search?q=${"a".repeat(501)}`]) {
    assert.equal((await handler(new Request(`${ORIGIN}${url}`))).status, 400, url);
  }
  const bad = await handler(new Request(`${ORIGIN}/.well-known/search`, { method: "QUERY", headers: { "content-type": "application/json" }, body: "{" }));
  assert.equal(bad.status, 400);
  const post = await handler(new Request(`${ORIGIN}/.well-known/search?q=x`, { method: "POST" }));
  assert.deepEqual([post.status, post.headers.get("allow")], [405, "GET, HEAD, QUERY"]);
});

test("an index that does not load answers 503 with Retry-After, never an HTML page", async (t) => {
  t.mock.method(console, "error", () => {});
  const handler = searchHandler(searcher({ load: async () => Promise.reject(new Error("pagefind.js answered 404")), configs: CONFIGS }));
  const reply = await handler(new Request(`${ORIGIN}/.well-known/search?q=x`));
  assert.deepEqual([reply.status, reply.headers.get("retry-after"), reply.headers.get("content-type")], [503, "30", "text/plain; charset=utf-8"]);
});

test("a limit outside 1 to 20 falls back to the default of 8", async () => {
  const many = Array.from({ length: 30 }, (_, i) => ({ url: `/p${i}`, tag: "default", title: `P${i}`, excerpt: "x" }));
  const pagefind = {
    filters: async () => ({ docusaurus_tag: TAGS }),
    search: async () => ({ results: many.map((p) => ({ data: async () => ({ url: p.url, meta: { title: p.title }, filters: { docusaurus_tag: [p.tag] }, excerpt: p.excerpt }) })) }),
  };
  const search = searcher({ load: async () => pagefind, configs: CONFIGS });
  const count = async (limit: unknown) => ((await search("x", { origin: ORIGIN, limit })).match(/^## /gm) ?? []).length;
  assert.deepEqual([await count("3"), await count(20), await count("0"), await count("21"), await count("2.5"), await count(null)], [3, 20, 8, 8, 8, 8]);
});

test("loadPagefind loads the deploy's pagefind.js once, against the deploy's bundle, and retries a failed load", async () => {
  const module = (name: string) =>
    `export let basePath; export async function options(o) { basePath = o.basePath; } export async function init() {} export const name = ${JSON.stringify(name)};`;
  let fetches = 0;
  const fetchImpl = (async (url: string) => {
    fetches++;
    return fetches === 1 ? new Response("", { status: 503 }) : new Response(module(url));
  }) as unknown as typeof fetch;
  const origin = `https://load-${Date.now()}.example`;
  await assert.rejects(loadPagefind(origin, fetchImpl), /pagefind\.js answered 503/);
  const pagefind = await loadPagefind(origin, fetchImpl);
  assert.equal(pagefind.basePath, `${origin}/pagefind/`);
  assert.equal(pagefind.name, `${origin}/pagefind/pagefind.js`);
  assert.equal(await loadPagefind(origin, fetchImpl), pagefind);
  assert.equal(fetches, 2);
});

test("readPage returns a page's markdown twin from this site only", async () => {
  const fetched: string[] = [];
  const fetchImpl = (async (url: URL) => {
    fetched.push(url.href);
    if (url.pathname === "/developers/overview.md") return new Response("# Overview\n", { headers: { "content-type": "text/markdown; charset=UTF-8" } });
    if (url.pathname === "/big.md") return new Response("x".repeat(200_001), { headers: { "content-type": "text/markdown" } });
    if (url.pathname === "/discord.md") return Object.defineProperty(new Response("<html>", { headers: { "content-type": "text/html" } }), "url", { value: "https://discord.example/" });
    return new Response("Page Not Found", { status: 404, headers: { "content-type": "text/html" } });
  }) as unknown as typeof fetch;
  const read = async (input: string) => (await readPage(input, ORIGIN, fetchImpl)) as { text?: string; error?: string };
  assert.deepEqual(await readPage("/developers/overview/", ORIGIN, fetchImpl), { ok: true, text: "# Overview\n" });
  assert.match((await read("/big")).text ?? "", /\[Cut at 200000 characters of 200001\.\]\n$/);
  assert.match((await read("/discord")).error ?? "", /redirects off the site/);
  assert.match((await read("/missing")).error ?? "", /^No markdown at https:\/\/docs\.example\/missing\.md \(404\)/);
  assert.match((await read("https://evil.example/x")).error ?? "", /^Not a page of this site/);
  assert.deepEqual(fetched, [`${ORIGIN}/developers/overview.md`, `${ORIGIN}/big.md`, `${ORIGIN}/discord.md`, `${ORIGIN}/missing.md`]);
});

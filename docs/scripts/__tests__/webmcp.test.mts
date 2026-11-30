import assert from "node:assert/strict";
import { test } from "node:test";
import { modelContextOf, registerDocsTools } from "../../src/utils/webmcp.mjs";

const ORIGIN = "https://docs.example";
type Tool = { name: string; execute: (input: object, options?: { signal?: AbortSignal }) => Promise<string> };

function fakeFetch() {
  const fetched: string[] = [];
  const fetchImpl = (async (url: URL) => {
    fetched.push(url.href);
    if (url.pathname === "/.well-known/search") return new Response(`# Search results for: "${url.searchParams.get("q")}"\n`);
    if (url.pathname === "/developers/overview.md") return new Response("# Overview\n");
    return new Response("Page Not Found", { status: 404 });
  }) as unknown as typeof fetch;
  return { fetched, fetchImpl };
}

test("the page registers search_docs and read_page, which call the search endpoint and the markdown twins", async () => {
  const tools: Tool[] = [];
  const options: unknown[] = [];
  const modelContext = {
    registerTool: async (tool: Tool, o: unknown) => {
      tools.push(tool);
      options.push(o);
    },
  };
  const { fetched, fetchImpl } = fakeFetch();
  assert.deepEqual(await registerDocsTools(modelContext, { origin: ORIGIN, fetchImpl }), ["search_docs", "read_page"]);
  assert.deepEqual(options, [{}, {}]);
  const [search, read] = tools;
  assert.equal(await search.execute({ query: "private state", limit: 3 }), '# Search results for: "private state"\n');
  assert.equal(await read.execute({ url: `${ORIGIN}/developers/overview#intro` }), "# Overview\n");
  await assert.rejects(read.execute({ url: "/missing" }), /\/missing\.md answered 404/);
  await assert.rejects(read.execute({ url: "https://evil.example/x" }), /Not a page of this site/);
  assert.deepEqual(fetched, [`${ORIGIN}/.well-known/search?q=private+state&limit=3`, `${ORIGIN}/developers/overview.md`, `${ORIGIN}/missing.md`]);
});

test("a tool the browser refuses is skipped, and a signal unregisters the tools", async (t) => {
  t.mock.method(console, "warn", () => {});
  const signal = new AbortController().signal;
  const options: unknown[] = [];
  const modelContext = {
    registerTool: async (tool: Tool, o: unknown) => {
      options.push(o);
      if (tool.name === "search_docs") throw new Error("duplicate name");
    },
  };
  assert.deepEqual(await registerDocsTools(modelContext, { origin: ORIGIN, fetchImpl: fakeFetch().fetchImpl, signal }), ["read_page"]);
  assert.deepEqual(options, [{ signal }, { signal }]);
});

test("the model context is the document's, else the navigator's, else absent", () => {
  const a = { registerTool: () => {} };
  const b = { registerTool: () => {} };
  assert.equal(modelContextOf({ modelContext: a }, { modelContext: b }), a);
  assert.equal(modelContextOf({}, { modelContext: b }), b);
  assert.equal(modelContextOf({}, {}), null);
  assert.equal(modelContextOf(undefined, undefined), null);
});

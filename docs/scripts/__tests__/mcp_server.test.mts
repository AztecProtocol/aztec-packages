import assert from "node:assert/strict";
import { test } from "node:test";
import { mcpHandler } from "../../netlify/lib/mcp_server.mjs";

const ORIGIN = "https://docs.example";
type Call = [string, unknown];

function server(search = async (query: string) => `# Search results for: "${query}"\n`) {
  const calls: Call[] = [];
  const handler = mcpHandler({
    search: async (query: string, options: unknown) => {
      calls.push(["search", [query, options]]);
      return search(query);
    },
    read: async (url: string, origin: string) => {
      calls.push(["read", [url, origin]]);
      return url === "/developers/overview" ? { ok: true, text: "# Overview\n" } : { ok: false, error: `No markdown at ${url}` };
    },
  });
  const post = (body: unknown, headers: Record<string, string> = {}) =>
    handler(new Request(`${ORIGIN}/mcp`, { method: "POST", headers: { "content-type": "application/json", ...headers }, body: typeof body === "string" ? body : JSON.stringify(body) }));
  const rpc = async (method: string, params?: unknown, id: number | string = 1) => (await post({ jsonrpc: "2.0", id, method, params })).json();
  return { handler, post, rpc, calls };
}

test("initialize agrees on a protocol version the client knows, else the newest, and advertises tools", async () => {
  const { rpc } = server();
  const init = await rpc("initialize", { protocolVersion: "2025-03-26", capabilities: {}, clientInfo: { name: "c", version: "1" } });
  assert.equal(init.result.protocolVersion, "2025-03-26");
  assert.deepEqual(init.result.capabilities, { tools: { listChanged: false } });
  assert.equal(init.result.serverInfo.name, "aztec-docs");
  assert.equal((await rpc("initialize", { protocolVersion: "1999-01-01" })).result.protocolVersion, "2025-11-25");
  assert.deepEqual((await rpc("ping")).result, {});
});

test("tools/list names the two read-only tools", async () => {
  const { rpc } = server();
  const { tools } = (await rpc("tools/list")).result;
  assert.deepEqual(
    tools.map((t: { name: string; annotations: unknown; inputSchema: { required: string[] } }) => [t.name, t.inputSchema.required, t.annotations]),
    [
      ["search_docs", ["query"], { readOnlyHint: true, openWorldHint: false }],
      ["read_page", ["url"], { readOnlyHint: true, openWorldHint: false }],
    ],
  );
});

test("tools/call runs the search and the page read on the request's origin", async () => {
  const { rpc, calls } = server();
  const found = await rpc("tools/call", { name: "search_docs", arguments: { query: " notes ", limit: 3 } });
  assert.deepEqual(found.result, { content: [{ type: "text", text: '# Search results for: "notes"\n' }] });
  const page = await rpc("tools/call", { name: "read_page", arguments: { url: "/developers/overview" } });
  assert.deepEqual(page.result, { content: [{ type: "text", text: "# Overview\n" }] });
  const missing = await rpc("tools/call", { name: "read_page", arguments: { url: "/nope" } });
  assert.deepEqual(missing.result, { content: [{ type: "text", text: "No markdown at /nope" }], isError: true });
  assert.deepEqual(calls, [
    ["search", ["notes", { origin: ORIGIN, limit: 3 }]],
    ["read", ["/developers/overview", ORIGIN]],
    ["read", ["/nope", ORIGIN]],
  ]);
});

test("a search that fails is a tool error the agent can read, not a protocol error", async (t) => {
  t.mock.method(console, "error", () => {});
  const { rpc } = server(async () => Promise.reject(new Error("index down")));
  const reply = await rpc("tools/call", { name: "search_docs", arguments: { query: "x" } });
  assert.equal(reply.result.isError, true);
  assert.match(reply.result.content[0].text, /search index is not available.*https:\/\/docs\.example\/llms\.txt/);
});

test("bad tool calls are invalid-params errors", async () => {
  const { rpc, calls } = server();
  const error = async (params: unknown) => (await rpc("tools/call", params)).error;
  assert.deepEqual(await error({ name: "nope", arguments: {} }), { code: -32602, message: "Unknown tool: nope" });
  assert.equal((await error({ name: "search_docs", arguments: {} })).message, "search_docs: missing query");
  assert.match((await error({ name: "search_docs", arguments: { query: "   " } })).message, /^search_docs: query must be a string/);
  assert.match((await error({ name: "search_docs", arguments: { query: "x", limit: 50 } })).message, /^search_docs: limit must be an integer/);
  assert.equal((await error({ name: "read_page", arguments: { url: "/x", extra: 1 } })).message, "read_page: unknown argument extra");
  assert.equal((await error({ name: "read_page", arguments: [] })).message, "arguments must be an object");
  assert.deepEqual(calls, []);
});

test("JSON-RPC envelopes: notifications get 202, unknown methods -32601, malformed bodies 400", async () => {
  const { post, rpc } = server();
  const note = await post({ jsonrpc: "2.0", method: "notifications/initialized" });
  assert.deepEqual([note.status, await note.text()], [202, ""]);
  assert.deepEqual((await rpc("resources/list")).error, { code: -32601, message: "Method not found: resources/list" });
  assert.deepEqual((await rpc("toString")).error.code, -32601);
  const parse = await post("{");
  assert.deepEqual([parse.status, (await parse.json()).error.code], [400, -32700]);
  for (const body of [[{ jsonrpc: "2.0", id: 1, method: "ping" }], { id: 1, method: "ping" }, "null"]) {
    const reply = await post(body);
    assert.deepEqual([reply.status, (await reply.json()).error.code], [400, -32600], JSON.stringify(body));
  }
});

test("HTTP: POST only (GET has no event stream), CORS preflight, and an unknown protocol version header is refused", async () => {
  const { handler, post } = server();
  const get = await handler(new Request(`${ORIGIN}/mcp`, { headers: { accept: "text/event-stream" } }));
  assert.deepEqual([get.status, get.headers.get("allow")], [405, "POST, OPTIONS"]);
  const preflight = await handler(new Request(`${ORIGIN}/mcp`, { method: "OPTIONS" }));
  assert.deepEqual([preflight.status, preflight.headers.get("access-control-allow-origin")], [204, "*"]);
  assert.match(preflight.headers.get("access-control-allow-headers") ?? "", /mcp-protocol-version/);
  const old = await post({ jsonrpc: "2.0", id: 1, method: "ping" }, { "mcp-protocol-version": "2024-11-05" });
  assert.equal(old.status, 400);
  const known = await post({ jsonrpc: "2.0", id: 1, method: "ping" }, { "mcp-protocol-version": "2025-06-18" });
  assert.deepEqual([known.status, known.headers.get("content-type")], [200, "application/json"]);
});

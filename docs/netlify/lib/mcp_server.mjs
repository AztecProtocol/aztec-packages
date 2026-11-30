// The docs MCP server: a stateless Streamable HTTP endpoint (no sessions, no server-sent events) that
// answers each JSON-RPC request with one JSON response. Its tools are AGENT_TOOLS in
// src/agent_discovery.js, served by netlify/lib/docs_agent.mjs.
import discovery from "../../src/agent_discovery.js";

const LATEST = discovery.MCP_PROTOCOL_VERSIONS[0];
const CORS = {
  "access-control-allow-origin": "*",
  "access-control-allow-methods": "POST, OPTIONS",
  "access-control-allow-headers": "content-type, accept, authorization, mcp-protocol-version, mcp-session-id, last-event-id",
};
const INSTRUCTIONS =
  "Search and read the Aztec documentation. Call search_docs to find pages, then read_page on a result's " +
  "Markdown URL for the whole page. The docs cover the version the Aztec networks run.";

class RpcError extends Error {
  constructor(code, message) {
    super(message);
    this.code = code;
  }
}

const json = (status, body, headers = {}) =>
  new Response(body === null ? null : JSON.stringify(body), {
    status,
    headers: { ...CORS, ...(body === null ? {} : { "content-type": "application/json" }), ...headers },
  });
const rpcError = (id, code, message, status = 200) => json(status, { jsonrpc: "2.0", id, error: { code, message } });

/** Whether `value` meets a property schema of AGENT_TOOLS: an integer in range, or a non-blank string. */
const meets = (schema, value) =>
  schema.type === "integer"
    ? Number.isInteger(value) && value >= schema.minimum && value <= schema.maximum
    : typeof value === "string" && value.trim() !== "" && value.length <= (schema.maxLength ?? Number.POSITIVE_INFINITY);

/** The arguments of a tool call, checked against the tool's input schema; throws -32602 otherwise. */
function toolArguments(tool, args = {}) {
  const { properties, required } = tool.inputSchema;
  if (typeof args !== "object" || args === null || Array.isArray(args)) throw new RpcError(-32602, "arguments must be an object");
  for (const key of required) if (args[key] === undefined) throw new RpcError(-32602, `${tool.name}: missing ${key}`);
  for (const [key, value] of Object.entries(args)) {
    const schema = properties[key];
    if (!schema) throw new RpcError(-32602, `${tool.name}: unknown argument ${key}`);
    if (!meets(schema, value)) throw new RpcError(-32602, `${tool.name}: ${key} must be ${schema.type === "integer" ? "an integer" : "a string"}: ${schema.description}`);
  }
  return args;
}

async function searchTool(search, { query, limit }, origin) {
  try {
    return { ok: true, text: await search(query.trim(), { origin, limit }) };
  } catch (error) {
    console.error(`search failed: ${error instanceof Error ? error.message : error}`);
    return { ok: false, error: `The search index is not available. Try again shortly, or read_page ${origin}/llms.txt.` };
  }
}

/**
 * @param {{search: (query: string, options: {origin: string, limit?: number}) => Promise<string>,
 *   read: (url: string, origin: string) => Promise<{ok: true, text: string} | {ok: false, error: string}>}} tools
 */
function methods(tools) {
  const run = {
    search_docs: (args, origin) => searchTool(tools.search, args, origin),
    read_page: ({ url }, origin) =>
      tools.read(url, origin).catch((error) => ({ ok: false, error: `Could not read ${url}: ${error instanceof Error ? error.message : error}` })),
  };
  return {
    initialize: (params) => ({
      protocolVersion: discovery.MCP_PROTOCOL_VERSIONS.includes(params?.protocolVersion) ? params.protocolVersion : LATEST,
      capabilities: { tools: { listChanged: false } },
      serverInfo: { name: "aztec-docs", title: "Aztec documentation", version: discovery.MCP_SERVER_VERSION },
      instructions: INSTRUCTIONS,
    }),
    ping: () => ({}),
    "tools/list": () => ({
      tools: discovery.AGENT_TOOLS.map((tool) => ({ ...tool, annotations: { readOnlyHint: true, openWorldHint: false } })),
    }),
    "tools/call": async (params, origin) => {
      const tool = discovery.AGENT_TOOLS.find((t) => t.name === params?.name);
      if (!tool) throw new RpcError(-32602, `Unknown tool: ${params?.name}`);
      const result = await run[tool.name](toolArguments(tool, params.arguments), origin);
      return result.ok ? { content: [{ type: "text", text: result.text }] } : { content: [{ type: "text", text: result.error }], isError: true };
    },
  };
}

/** The one JSON-RPC message a POST carries, or the error Response that refuses it. */
async function readMessage(request) {
  const version = request.headers.get("mcp-protocol-version");
  if (version && !discovery.MCP_PROTOCOL_VERSIONS.includes(version)) {
    return rpcError(null, -32600, `Unsupported MCP-Protocol-Version ${version}; supported: ${discovery.MCP_PROTOCOL_VERSIONS.join(", ")}`, 400);
  }
  let message;
  try {
    message = await request.json();
  } catch {
    return rpcError(null, -32700, "Parse error", 400);
  }
  if (typeof message !== "object" || message === null || Array.isArray(message) || message.jsonrpc !== "2.0") {
    return rpcError(null, -32600, "Invalid request: send one JSON-RPC 2.0 message", 400);
  }
  return message;
}

async function answer(handlers, message, origin) {
  const handler = Object.hasOwn(handlers, message.method) ? handlers[message.method] : null;
  if (!handler) return rpcError(message.id, -32601, `Method not found: ${message.method}`);
  try {
    return json(200, { jsonrpc: "2.0", id: message.id, result: await handler(message.params, origin) });
  } catch (error) {
    if (error instanceof RpcError) return rpcError(message.id, error.code, error.message);
    console.error(`mcp ${message.method} failed: ${error instanceof Error ? error.message : error}`);
    return rpcError(message.id, -32603, "Internal error");
  }
}

/** The handler for the MCP endpoint. */
export function mcpHandler(tools) {
  const handlers = methods(tools);
  return async (request) => {
    if (request.method === "OPTIONS") return json(204, null);
    if (request.method !== "POST") return json(405, null, { allow: "POST, OPTIONS" });
    const message = await readMessage(request);
    if (message instanceof Response) return message;
    // Notifications and responses need no answer.
    if (!("id" in message) || !("method" in message)) return json(202, null);
    return answer(handlers, message, new URL(request.url).origin);
  };
}

// The docs MCP server at /mcp (netlify/lib/mcp_server.mjs), with the search and page reads of the
// search endpoint. Its Server Card is /mcp/server-card, a static file the build writes.
import developer from "../../developer_version_config.json" with { type: "json" };
import network from "../../network_version_config.json" with { type: "json" };
import { loadPagefind, readPage, searcher } from "../lib/docs_agent.mjs";
import { mcpHandler } from "../lib/mcp_server.mjs";

export default mcpHandler({ search: searcher({ load: loadPagefind, configs: { developer, network } }), read: (url, origin) => readPage(url, origin) });

// A literal: Netlify reads `config` without running the module. Equals MCP_PATH in src/agent_discovery.js.
export const config = { path: "/mcp" };

// Search for Agents: GET /.well-known/search?q=<query> answers the best matching docs pages in markdown
// (netlify/lib/docs_agent.mjs). HTML pages advertise it in <meta name="agent:endpoint">.
import developer from "../../developer_version_config.json" with { type: "json" };
import network from "../../network_version_config.json" with { type: "json" };
import { loadPagefind, searchHandler, searcher } from "../lib/docs_agent.mjs";

export default searchHandler(searcher({ load: loadPagefind, configs: { developer, network } }));

// A literal: Netlify reads `config` without running the module. Equals SEARCH_PATH in src/agent_discovery.js.
export const config = { path: "/.well-known/search" };

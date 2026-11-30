// The documents that tell agents what this site offers beyond its pages: the search endpoint, the docs
// MCP server, the published Agent Skills, and the catalogs that list them. docusaurus.config.js reads
// the search advertisement, scripts/write_agent_discovery.mjs writes the rest into the build, and the
// Netlify functions read the paths, so the three cannot disagree. Node built-ins only.

const { SITE_URL } = require("./site_url");

/** Search for Agents (https://developers.cloudflare.com/ai-search/how-to/search-for-agents/). */
const SEARCH_PATH = "/.well-known/search";
/** The docs MCP server, over Streamable HTTP; its Server Card is at `<endpoint>/server-card`. */
const MCP_PATH = "/mcp";
const SERVER_CARD_PATH = `${MCP_PATH}/server-card`;
/** The same card where scanners that predate SEP-2127 look for it. */
const LEGACY_SERVER_CARD_PATH = "/.well-known/mcp/server-card.json";
const SKILLS_INDEX_PATH = "/.well-known/agent-skills/index.json";
const API_CATALOG_PATH = "/.well-known/api-catalog";
const AI_CATALOG_PATH = "/.well-known/ai-catalog.json";

const SKILLS_SCHEMA = "https://schemas.agentskills.io/discovery/0.2.0/schema.json";
const SERVER_CARD_SCHEMA = "https://static.modelcontextprotocol.io/schemas/v1/server-card.schema.json";
const SEARCH_DOCUMENTATION = "https://developers.cloudflare.com/ai-search/how-to/search-for-agents/";
const MCP_PROTOCOL_VERSIONS = ["2025-11-25", "2025-06-18", "2025-03-26"];
const MCP_SERVER_VERSION = "1.0.0";

const SEARCH_INSTRUCTIONS =
  "Use this search API to find relevant content across the Aztec documentation with keywords or " +
  "natural-language queries, instead of crawling individual pages. Results are returned in Markdown, " +
  "each with a link to the page's Markdown version.";

const HOST = new URL(SITE_URL).host;

const DEFAULT_RESULTS = 8;
const MAX_RESULTS = 20;

/**
 * The tools agents call, as the MCP server lists them and the WebMCP client registers them: a search,
 * and a page read that returns a page's markdown twin.
 */
const AGENT_TOOLS = [
  {
    name: "search_docs",
    title: "Search the Aztec docs",
    description:
      "Search the Aztec documentation (developer guides, operator guides, concepts and the Aztec.nr API " +
      "reference) for the version the networks run. Returns the best matching pages in Markdown, each with " +
      "an excerpt and the URL of its Markdown version, which read_page fetches.",
    inputSchema: {
      type: "object",
      properties: {
        query: { type: "string", minLength: 1, maxLength: 500, description: "Keywords or a natural-language question." },
        limit: { type: "integer", minimum: 1, maximum: MAX_RESULTS, description: `How many pages to return (default ${DEFAULT_RESULTS}).` },
      },
      required: ["query"],
      additionalProperties: false,
    },
  },
  {
    name: "read_page",
    title: "Read an Aztec docs page",
    description:
      "Read a page of the Aztec documentation as Markdown. Takes the page's URL or path, such as " +
      "/developers/overview, or a URL search_docs returned. Also reads /llms.txt, the index of every page.",
    inputSchema: {
      type: "object",
      properties: { url: { type: "string", minLength: 1, description: "The page's URL or path on the docs site." } },
      required: ["url"],
      additionalProperties: false,
    },
  },
];

/**
 * The URL of the markdown for a docs page, given as a path or as a URL on `origin` or the production
 * site (moved to `origin`): `<page>.md`, `/index.md` for the root, and `.md` and `.txt` files as they
 * are. Null for anything on another host or that is not a URL. Keeps the query (migration-notes ranges).
 *
 * @param {string} input
 * @param {string} origin no trailing slash
 * @returns {URL | null}
 */
function markdownUrlFor(input, origin) {
  let url;
  try {
    url = new URL(input, `${origin}/`);
  } catch {
    return null;
  }
  if (url.origin === new URL(SITE_URL).origin) url = new URL(url.pathname + url.search, `${origin}/`);
  if (url.origin !== new URL(origin).origin || url.username || url.password) return null;
  url.hash = "";
  if (!/\.(md|txt)$/.test(url.pathname)) {
    const page = url.pathname.replace(/\.html$/, "").replace(/\/+$/, "");
    url.pathname = page ? `${page}.md` : "/index.md";
  }
  return url;
}

/**
 * The `<head>` tags that advertise the search endpoint and the AI catalog on every HTML page.
 *
 * @param {string} origin the origin that serves the build, no trailing slash
 */
function discoveryHeadTags(origin) {
  const meta = (name, content) => ({ tagName: "meta", attributes: { name, content } });
  return [
    meta("agent:instructions", SEARCH_INSTRUCTIONS),
    meta("agent:endpoint", `${origin}${SEARCH_PATH}?q={query}`),
    meta("agent:method", "GET"),
    meta("agent:documentation", SEARCH_DOCUMENTATION),
    { tagName: "link", attributes: { rel: "ai-catalog", href: AI_CATALOG_PATH, type: "application/json" } },
  ];
}

/**
 * The docs MCP server's Server Card (SEP-2127, experimental-ext-server-card v1 schema).
 *
 * @param {string} origin
 */
function serverCard(origin) {
  return {
    $schema: SERVER_CARD_SCHEMA,
    name: "network.aztec.docs/docs",
    version: MCP_SERVER_VERSION,
    title: "Aztec documentation",
    description: "Search and read the Aztec documentation and the Aztec.nr API reference.",
    websiteUrl: `${origin}/`,
    repository: { url: "https://github.com/AztecProtocol/aztec-packages", source: "github", subfolder: "docs" },
    icons: [{ src: `${origin}/img/brand/favicon.svg`, mimeType: "image/svg+xml" }],
    remotes: [{ type: "streamable-http", url: `${origin}${MCP_PATH}`, supportedProtocolVersions: MCP_PROTOCOL_VERSIONS }],
  };
}

/**
 * The API catalog (RFC 9727): the two HTTP APIs this site serves, as an RFC 9264 linkset.
 *
 * @param {string} origin
 */
function apiCatalog(origin) {
  const doc = (path) => [{ href: `${origin}${path}`, type: "text/html" }];
  return {
    linkset: [
      {
        anchor: `${origin}${SEARCH_PATH}`,
        "service-doc": [...doc("/developers/ai_tooling"), { href: SEARCH_DOCUMENTATION, type: "text/html" }],
      },
      {
        anchor: `${origin}${MCP_PATH}`,
        "service-desc": [{ href: `${origin}${SERVER_CARD_PATH}`, type: "application/mcp-server-card+json" }],
        "service-doc": doc("/developers/ai_tooling"),
      },
    ],
  };
}

/**
 * The AI catalog (ARD, https://github.com/Agent-Card/ai-catalog): the MCP server, the skills and the
 * API catalog. Identifiers name the production host, so they stay the same on a preview.
 *
 * @param {string} origin
 * @param {{name: string, url: string}[]} skills
 */
function aiCatalog(origin, skills) {
  return {
    specVersion: "0.9",
    host: { displayName: "Aztec documentation", identifier: SITE_URL },
    entries: [
      {
        identifier: `urn:air:${HOST}:docs:mcp`,
        displayName: "Aztec documentation MCP server",
        type: "application/mcp-server-card+json",
        url: `${origin}${SERVER_CARD_PATH}`,
        representativeQueries: [
          "how do I deploy an Aztec contract",
          "what is a note in Aztec",
          "PrivateSet API in Aztec.nr",
        ],
      },
      ...skills.map(({ name, url }) => ({
        identifier: `urn:air:${HOST}:${name}:skill`,
        displayName: `Agent Skill: ${name}`,
        type: "application/agent-skills+md",
        url: new URL(url, origin).href,
        representativeQueries: ["find the Aztec docs page for a task", "read an Aztec docs page as markdown"],
      })),
      {
        identifier: `urn:air:${HOST}:api-catalog`,
        displayName: "Aztec documentation API catalog",
        type: "application/linkset+json",
        url: `${origin}${API_CATALOG_PATH}`,
        representativeQueries: ["search the Aztec docs over HTTP"],
      },
    ],
  };
}

/**
 * The Agent Skills discovery index (v0.2.0).
 *
 * @param {{name: string, description: string, url: string, digest: string}[]} skills
 */
function skillsIndex(skills) {
  return {
    $schema: SKILLS_SCHEMA,
    skills: skills.map(({ name, description, url, digest }) => ({ name, type: "skill-md", description, url, digest })),
  };
}

/**
 * The `name` and `description` of a SKILL.md's YAML front matter, each on one line; null when either
 * is missing.
 *
 * @param {string} text
 * @returns {{name: string, description: string} | null}
 */
function skillFrontMatter(text) {
  const block = /^---\n([\s\S]*?)\n---\n/.exec(text)?.[1];
  if (!block) return null;
  const field = (key) => new RegExp(`^${key}:\\s*(.+)$`, "m").exec(block)?.[1].trim().replace(/^(["'])(.*)\1$/, "$2");
  const name = field("name");
  const description = field("description");
  return name && description ? { name, description } : null;
}

/** Agent Skills names: 1-64 lowercase letters, digits and single hyphens, no hyphen at either end. */
const validSkillName = (name) => name.length <= 64 && /^[a-z0-9]+(-[a-z0-9]+)*$/.test(name);

module.exports = {
  AGENT_TOOLS,
  AI_CATALOG_PATH,
  DEFAULT_RESULTS,
  MAX_RESULTS,
  markdownUrlFor,
  API_CATALOG_PATH,
  LEGACY_SERVER_CARD_PATH,
  MCP_PATH,
  MCP_PROTOCOL_VERSIONS,
  MCP_SERVER_VERSION,
  SEARCH_DOCUMENTATION,
  SEARCH_INSTRUCTIONS,
  SEARCH_PATH,
  SERVER_CARD_PATH,
  SKILLS_INDEX_PATH,
  aiCatalog,
  apiCatalog,
  discoveryHeadTags,
  serverCard,
  skillFrontMatter,
  skillsIndex,
  validSkillName,
};

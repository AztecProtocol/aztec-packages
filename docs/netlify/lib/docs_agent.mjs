// The docs search and page reads the agent endpoints serve: the search function
// (netlify/functions/agent-search.mjs) and the MCP server (netlify/functions/mcp.mjs). Search runs the
// deploy's own Pagefind bundle, the code and index the site's search box loads, so results match it.
import { contextTags, resultMeta } from "../../src/theme/SearchBar/search.mjs";
import discovery from "../../src/agent_discovery.js";

const MAX_PAGE_CHARS = 200_000;
const loaded = new Map();

/** The browser globals pagefind.js reads; its page claims another origin, so result URLs stay absolute. */
function browserGlobals() {
  globalThis.window ??= globalThis;
  globalThis.document ??= { documentElement: { lang: "en" }, querySelector: () => null, currentScript: null };
  globalThis.location ??= new URL("http://page.invalid/");
}

/**
 * The Pagefind API of the deploy at `origin`, loaded once per origin from `/pagefind/pagefind.js`.
 * A failed load is forgotten, so the next request tries again.
 *
 * @param {string} origin
 * @param {typeof fetch} fetchImpl
 */
export function loadPagefind(origin, fetchImpl = fetch) {
  let pending = loaded.get(origin);
  if (!pending) {
    pending = (async () => {
      const response = await fetchImpl(`${origin}/pagefind/pagefind.js`);
      if (!response.ok) throw new Error(`${origin}/pagefind/pagefind.js answered ${response.status}`);
      browserGlobals();
      // The origin comment gives each origin its own module instance, and so its own basePath.
      const source = `${await response.text()}\n// ${origin}\n`;
      const pagefind = await import(`data:text/javascript;base64,${Buffer.from(source).toString("base64")}`);
      await pagefind.options({ basePath: `${origin}/pagefind/` });
      await pagefind.init();
      return pagefind;
    })();
    pending.catch(() => loaded.delete(origin));
    loaded.set(origin, pending);
  }
  return pending;
}

/**
 * The `docusaurus_tag` values a search covers: what the search box covers on a page outside the
 * versioned docs, the version the root serves (mainnet's, else testnet's) plus every unversioned page.
 *
 * @param {Record<string, number>} tagCounts the index's `docusaurus_tag` filter counts
 * @param {{developer: Record<string, string>, network: Record<string, string>}} configs the version configs
 */
export function scopeTags(tagCounts, configs) {
  const versions = {};
  for (const plugin of ["developer", "network"]) {
    const names = Object.keys(tagCounts).flatMap((tag) => (tag.startsWith(`docs-${plugin}-`) ? [tag.slice(`docs-${plugin}-`.length)] : []));
    versions[plugin] = { names, latest: configs[plugin].mainnet ?? configs[plugin].testnet };
  }
  return contextTags({ versions });
}

/**
 * The top `limit` pages for `query` among `tags`.
 *
 * @returns {Promise<{title: string, url: string, markdown: string, section: string, version: string | null, excerpt: string}[]>}
 */
export async function searchDocs(pagefind, query, { tags, limit, origin }) {
  const { results } = await pagefind.search(query, { filters: { docusaurus_tag: { any: tags } } });
  const pages = await Promise.all(results.slice(0, limit).map((result) => result.data()));
  return pages.map((page) => {
    const url = new URL(page.url, `${origin}/`);
    const meta = resultMeta(url.pathname, page.filters?.docusaurus_tag?.[0], []);
    const excerpt = page.plain_excerpt ?? page.excerpt.replace(/<\/?mark>/g, "");
    return {
      title: meta.title ?? page.meta?.title ?? url.pathname,
      url: url.href,
      markdown: discovery.markdownUrlFor(url.href, origin)?.href ?? url.href,
      section: meta.section,
      version: meta.version,
      excerpt: excerpt.replaceAll("&lt;", "<").replaceAll("&gt;", ">").replace(/\s+/g, " ").trim(),
    };
  });
}

/** Search results as the markdown both endpoints return. */
export function renderResults(query, hits, origin) {
  const lines = [`# Search results for: "${query.replace(/\s+/g, " ")}"`, ""];
  if (!hits.length) {
    lines.push(`No pages matched. Try fewer or other keywords, or browse the index of every page: ${origin}/llms.txt`, "");
    return lines.join("\n");
  }
  lines.push(`${hits.length} pages from the Aztec documentation, best match first. Fetch a result's Markdown URL to read the whole page.`, "");
  hits.forEach((hit, i) => {
    const where = [hit.section, hit.version].filter(Boolean).join(", ");
    lines.push(`## ${i + 1}. ${hit.title}`, "", `- Page: ${hit.url}`, `- Markdown: ${hit.markdown}`);
    if (where) lines.push(`- Section: ${where}`);
    lines.push("", hit.excerpt, "");
  });
  return lines.join("\n");
}

/**
 * A docs page's markdown, from `origin` only: its twin for a page path or URL, and `.md` and `.txt`
 * files as they are, cut at MAX_PAGE_CHARS.
 *
 * @returns {Promise<{ok: true, text: string} | {ok: false, error: string}>}
 */
export async function readPage(input, origin, fetchImpl = fetch) {
  const url = discovery.markdownUrlFor(String(input), origin);
  if (!url) return { ok: false, error: `Not a page of this site: ${input}. Pass a path such as /developers/overview, or a URL on ${origin}.` };
  const response = await fetchImpl(url, { headers: { accept: "text/markdown, text/plain" } });
  const type = response.headers.get("content-type") ?? "";
  if (new URL(response.url || url).origin !== url.origin) return { ok: false, error: `${url.pathname} redirects off the site.` };
  if (!response.ok || !/^text\/(markdown|plain)/.test(type)) {
    return { ok: false, error: `No markdown at ${url.href} (${response.status}). Find the page with search_docs, or in ${origin}/llms.txt.` };
  }
  const text = await response.text();
  if (text.length <= MAX_PAGE_CHARS) return { ok: true, text };
  return { ok: true, text: `${text.slice(0, MAX_PAGE_CHARS)}\n\n[Cut at ${MAX_PAGE_CHARS} characters of ${text.length}.]\n` };
}

const reply = (status, body, type, headers = {}) =>
  new Response(body, {
    status,
    headers: { "content-type": `${type}; charset=utf-8`, "x-content-type-options": "nosniff", "access-control-allow-origin": "*", ...headers },
  });

/** The query of a search request: `q` for GET and HEAD, and for QUERY a text body or a JSON `{"q": ...}`. */
async function searchQuery(request) {
  if (request.method !== "QUERY") return new URL(request.url).searchParams.get("q") ?? "";
  const body = await request.text();
  if (!(request.headers.get("content-type") ?? "").startsWith("application/json")) return body;
  try {
    const q = JSON.parse(body)?.q;
    return typeof q === "string" ? q : "";
  } catch {
    return "";
  }
}

/** A `limit` from 1 to MAX_RESULTS, else DEFAULT_RESULTS. */
export function resultLimit(value) {
  const n = Number(value);
  return Number.isInteger(n) && n >= 1 && n <= discovery.MAX_RESULTS ? n : discovery.DEFAULT_RESULTS;
}

/**
 * Searches the deploy's index for `query` and renders the results; throws when the index does not load.
 *
 * @param {{load: (origin: string) => Promise<any>, configs: {developer: Record<string, string>, network: Record<string, string>}}} deps
 * @returns {(query: string, options: {origin: string, limit?: unknown}) => Promise<string>}
 */
export const searcher = ({ load, configs }) => async (query, { origin, limit }) => {
  const pagefind = await load(origin);
  const tags = scopeTags((await pagefind.filters()).docusaurus_tag ?? {}, configs);
  return renderResults(query, await searchDocs(pagefind, query, { tags, limit: resultLimit(limit), origin }), origin);
};

const SEARCH_USAGE = `Pass the search text as q, for example ${discovery.SEARCH_PATH}?q=deploy%20a%20contract, up to 500 characters.`;

/**
 * The Search for Agents endpoint: GET (or HEAD) `?q=` and HTTP QUERY, answered in markdown.
 *
 * @param {(query: string, options: {origin: string, limit?: unknown}) => Promise<string>} search
 */
export const searchHandler = (search) => async (request) => {
  if (!["GET", "HEAD", "QUERY"].includes(request.method)) {
    return reply(405, `${request.method} is not supported. ${SEARCH_USAGE}\n`, "text/plain", { allow: "GET, HEAD, QUERY" });
  }
  const query = (await searchQuery(request)).trim();
  if (!query || query.length > 500) return reply(400, `${query ? "Query too long" : "Missing query"}. ${SEARCH_USAGE}\n`, "text/plain");
  const url = new URL(request.url);
  let body;
  try {
    body = await search(query, { origin: url.origin, limit: url.searchParams.get("limit") });
  } catch (error) {
    console.error(`search failed: ${error instanceof Error ? error.message : error}`);
    return reply(503, "The search index is not available. Try again shortly, or use /llms.txt.\n", "text/plain", { "retry-after": "30" });
  }
  return reply(200, request.method === "HEAD" ? null : body, "text/markdown", {
    "accept-query": "text/plain, application/json",
    "cache-control": "public, max-age=300",
  });
};

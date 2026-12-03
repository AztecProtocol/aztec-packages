// WebMCP (https://webmachinelearning.github.io/webmcp/): registers the docs tools, AGENT_TOOLS in
// src/agent_discovery.js, with the browser so an agent driving the page can search and read the docs
// without scraping them. They call the same search endpoint and markdown twins as other agents.
import discovery from "../agent_discovery.js";

/** The document's model context, or the older `navigator.modelContext`; null without WebMCP. */
export function modelContextOf(doc, nav) {
  return doc?.modelContext ?? nav?.modelContext ?? null;
}

async function text(response, what) {
  const body = await response.text();
  if (!response.ok) throw new Error(`${what} answered ${response.status}: ${body.slice(0, 200)}`);
  return body;
}

/**
 * The tools with their `execute` callbacks, against `origin`.
 *
 * @param {string} origin
 * @param {typeof fetch} fetchImpl
 */
export function docsTools(origin, fetchImpl) {
  const execute = {
    search_docs: async ({ query, limit }, options) => {
      const url = new URL(discovery.SEARCH_PATH, origin);
      url.searchParams.set("q", String(query ?? ""));
      if (limit !== undefined) url.searchParams.set("limit", String(limit));
      return text(await fetchImpl(url, { signal: options?.signal }), "search");
    },
    read_page: async ({ url }, options) => {
      const markdown = discovery.markdownUrlFor(String(url ?? ""), origin);
      if (!markdown) throw new Error(`Not a page of this site: ${url}`);
      return text(await fetchImpl(markdown, { headers: { accept: "text/markdown" }, signal: options?.signal }), markdown.pathname);
    },
  };
  return discovery.AGENT_TOOLS.map((tool) => ({ ...tool, annotations: { readOnlyHint: true }, execute: execute[tool.name] }));
}

/**
 * Registers the docs tools with `modelContext`; aborting `signal`, when given, unregisters them. A tool the browser
 * refuses is skipped, so one bad registration never breaks the page.
 *
 * @param {{registerTool: (tool: any, options: object) => unknown}} modelContext
 * @param {{origin: string, fetchImpl: typeof fetch, signal?: AbortSignal}} options
 * @returns {Promise<string[]>} the names registered
 */
export async function registerDocsTools(modelContext, { origin, fetchImpl, signal }) {
  const registered = [];
  for (const tool of docsTools(origin, fetchImpl)) {
    try {
      await modelContext.registerTool(tool, signal ? { signal } : {});
      registered.push(tool.name);
    } catch (error) {
      console.warn(`WebMCP: ${tool.name} not registered: ${error instanceof Error ? error.message : error}`);
    }
  }
  return registered;
}

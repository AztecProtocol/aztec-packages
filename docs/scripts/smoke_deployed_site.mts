// Checks what a deployed docs site answers outside the build (Netlify redirects, edge functions, the
// search and MCP functions, header rules, the 404 page, the published commit id), against production or
// a deploy preview; Node built-ins only, so it
// runs without an install.
//
//   node docs/scripts/smoke_deployed_site.mts <base-url> [--commit <sha>]
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import discovery from "../src/agent_discovery.js";
import networkDocs from "../src/network_docs.js";

const TIMEOUT_MS = 20_000;
const RETRY_PAUSE_MS = 2_000;
const MAX_BYTES = 5 * 1024 * 1024;
const COMMIT = /^[0-9a-f]{40}$/;
const BROWSER_ACCEPT = "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8";
const PAGE = "/developers/overview";
const LLMS_DIRECTIVE = "> For the complete documentation index";
const API_CONFIG = JSON.parse(fs.readFileSync(new URL("../developer_version_config.json", import.meta.url), "utf8"));
const API_PAGE = "noir_aztec/macros/fn.aztec";
const SEARCH_QUERY = "deploy contract";

type Reply = { url: URL; status: number; type: string; header: (name: string) => string; body: string };
/** A GET, or with `json` a POST of that JSON body. */
type Get = (pathAndQuery: string, accept?: string, json?: unknown) => Promise<Reply>;

/** Reads at most MAX_BYTES of a body, so a misbehaving host cannot exhaust memory. */
async function readCapped(res: Response): Promise<string> {
  if (!res.body) return "";
  const chunks: Uint8Array[] = [];
  let size = 0;
  for await (const chunk of res.body) {
    size += chunk.byteLength;
    if (size > MAX_BYTES) throw new Error(`body over ${MAX_BYTES / 1024 / 1024} MiB`);
    chunks.push(chunk);
  }
  return Buffer.concat(chunks).toString("utf8");
}

const message = (error: unknown) => (error instanceof Error ? error.message : String(error));

/**
 * Whether `error` left nothing to judge: a timeout, a failure before any response, or the connection dropping
 * mid-body. A body that arrived but is malformed (bad compression, over the cap) is an answer.
 */
const unanswered = (error: unknown, responded: boolean) =>
  (error instanceof DOMException && error.name === "TimeoutError") ||
  (error instanceof TypeError && (!responded || (error.cause as { code?: unknown } | undefined)?.code === "UND_ERR_SOCKET"));

/** A request that retries once, after a pause, a request that got no answer; each retry is recorded in `retried`. */
const getter = (base: URL, retried: string[]): Get => async (pathAndQuery, accept = "*/*", json = undefined) => {
  const url = new URL(pathAndQuery, base);
  let responded = false;
  const attempt = async (): Promise<Reply> => {
    responded = false;
    // The signal also bounds reading the body.
    const post = json === undefined ? {} : { method: "POST", body: JSON.stringify(json) };
    const headers: Record<string, string> = json === undefined ? { accept } : { accept, "content-type": "application/json" };
    const res = await fetch(url, { redirect: "manual", headers, ...post, signal: AbortSignal.timeout(TIMEOUT_MS) });
    responded = true;
    const body = await readCapped(res);
    return { url, status: res.status, type: res.headers.get("content-type") ?? "", header: (n) => res.headers.get(n) ?? "", body };
  };
  try {
    return await attempt();
  } catch (error) {
    // The first request to a just-published edge function can outlast the timeout.
    if (!unanswered(error, responded)) throw error;
    retried.push(`${pathAndQuery}: ${message(error)}`);
    await new Promise((resolve) => setTimeout(resolve, RETRY_PAUSE_MS));
    return attempt();
  }
};

const isType = (reply: Reply, type: string) => reply.type.split(";")[0].trim().toLowerCase() === type;

/** Problems with a `status` redirect from `reply` to `expected` (a path on the base's origin); the target URL when there are none. */
function redirectTo(reply: Reply, expected: string, problems: string[], status = 301): URL | null {
  if (reply.status !== status) {
    problems.push(`${reply.url.pathname}: expected ${status}, got ${reply.status}`);
    return null;
  }
  const target = new URL(reply.header("location"), reply.url);
  if (target.origin !== reply.url.origin) problems.push(`${reply.url.pathname}: redirects off the site, to ${target.origin}`);
  else if (target.pathname !== expected) problems.push(`${reply.url.pathname}: redirects to ${target.pathname}, expected ${expected}`);
  else return target;
  return null;
}

/** Records problems unless a markdown request for `pathname` answers `twin`, as text/markdown that varies on Accept. */
async function negotiates(get: Get, pathname: string, twin: string | undefined, label: string, problems: string[]) {
  const reply = await get(pathname, "text/markdown");
  if (reply.status !== 200 || !isType(reply, "text/markdown")) problems.push(`${label}: got ${reply.status} ${reply.type}, expected 200 text/markdown`);
  else if (!reply.header("vary").toLowerCase().split(",").some((v) => v.trim() === "accept")) problems.push(`${label}: no Vary: Accept`);
  else if (reply.body !== twin) problems.push(`${label}: body differs from ${pathname}.md`);
}

type Check = { id: string; name: string; run: (get: Get, state: { twin?: string; commit?: string }) => Promise<string[] | string> };

export const CHECKS: Check[] = [
  {
    id: "B1",
    name: "plain redirect",
    run: async (get) => {
      const problems: string[] = [];
      return redirectTo(await get("/developers"), "/developers/overview", problems) ? "/developers → /developers/overview" : problems;
    },
  },
  {
    id: "B2",
    name: "splat redirect",
    run: async (get) => {
      const problems: string[] = [];
      const target = redirectTo(await get("/network/operators/full-node/setup"), "/operate/operators/full-node/setup", problems);
      if (!target) return problems;
      const destination = target.pathname + target.search;
      const page = await get(destination, BROWSER_ACCEPT);
      if (page.status !== 200 || !isType(page, "text/html")) return [`${destination}: got ${page.status} ${page.type}, expected 200 text/html`];
      return `/network/* → ${destination} (200)`;
    },
  },
  {
    id: "B3",
    name: "markdown twin",
    run: async (get, state) => {
      const twin = await get(`${PAGE}.md`);
      if (twin.status !== 200) return [`${PAGE}.md: expected 200, got ${twin.status}`];
      if (!isType(twin, "text/markdown")) return [`${PAGE}.md: content-type ${twin.type || "(none)"}, expected text/markdown`];
      if (!twin.body.startsWith(LLMS_DIRECTIVE)) return [`${PAGE}.md: does not start with the llms.txt directive`];
      state.twin = twin.body;
      return `${PAGE}.md (${twin.type})`;
    },
  },
  {
    id: "B4",
    name: "content negotiation",
    run: async (get, state) => {
      const problems: string[] = [];
      await negotiates(get, PAGE, state.twin, "markdown request", problems);
      const browser = await get(PAGE, BROWSER_ACCEPT);
      if (browser.status !== 200 || !isType(browser, "text/html")) problems.push(`browser request: content-type ${browser.type}, status ${browser.status}, expected 200 text/html`);
      else if (!/<\/llms\.txt>;\s*rel="describedby"/.test(browser.header("link"))) problems.push('browser request: no Link: </llms.txt>; rel="describedby"');
      // Asked again after the HTML, so a cache that keys on the URL alone serves the wrong representation here.
      await negotiates(get, PAGE, state.twin, "markdown request after the browser one", problems);
      return problems.length ? problems : `${PAGE}: markdown, html, markdown`;
    },
  },
  {
    id: "B5",
    name: "migration-notes range",
    run: async (get) => {
      const notes = "/developers/docs/resources/migration_notes.md";
      const range = await get(`${notes}?from=5.2.0&to=6.0.0`);
      if (range.status !== 200 || !isType(range, "text/markdown")) return [`range: got ${range.status} ${range.type}, expected 200 text/markdown`];
      // Only the edge function writes this line, and it is "none" when the published index has no sections.
      const included = /^Included versions: (.*)$/m.exec(range.body)?.[1].split(",").map((v) => v.trim()) ?? [];
      if (!included.includes("6.0.0")) return [`range: 6.0.0 not among the included versions (${included.join(", ") || "no Included versions line"})`];
      const bad = await get(`${notes}?from=bogus`);
      if (bad.status !== 400) return [`bad range: expected 400, got ${bad.status}`];
      return `${notes}?from=5.2.0&to=6.0.0 (${included.length} versions), bad range 400`;
    },
  },
  {
    id: "B6",
    name: "404 page",
    run: async (get) => {
      const missing = `/smoke-test-missing-${Math.random().toString(36).slice(2, 10)}`;
      const reply = await get(missing, BROWSER_ACCEPT);
      if (reply.status !== 404) return [`${missing}: expected 404, got ${reply.status}`];
      if (!isType(reply, "text/html") || !reply.body.includes("Page Not Found")) return [`${missing}: 404 without the site's "Page Not Found" page`];
      return `${missing} → 404 page`;
    },
  },
  {
    id: "B7",
    name: "commit id",
    run: async (get, state) => {
      const reply = await get("/commit.txt");
      if (reply.status !== 200) return [`/commit.txt: expected 200, got ${reply.status}`];
      const sha = reply.body.trim();
      if (!COMMIT.test(sha)) return ["/commit.txt: not a commit id"];
      if (state.commit && sha !== state.commit) return [`/commit.txt: ${sha}, expected ${state.commit}`];
      return sha;
    },
  },
  {
    id: "B8",
    name: "API reference folders",
    run: async (get) => {
      const problems: string[] = [];
      const folders = new Map<string, string>();
      for (const network of Object.keys(API_CONFIG)) {
        const folder = networkDocs.networkApiFolder(API_CONFIG, network);
        if (folder) folders.set(network, folder);
      }
      const mainnet = folders.get("mainnet");
      if (!mainnet) return ["developer_version_config.json maps no mainnet version"];
      // A network's URL redirects (302: the target moves at each release) to the same path in its version's folder;
      // the rule's `/:splat` keeps its slash, so the bare folder lands on `<folder>/`.
      const lands = async (root: string, network: string, rest: string, type: string) => {
        const expected = `/${root}/${folders.get(network)}/${rest.replace(/^\//, "")}`;
        if (!redirectTo(await get(`/${root}/${network}${rest}`, BROWSER_ACCEPT), expected, problems, 302)) return undefined;
        const page = await get(expected, BROWSER_ACCEPT);
        if (page.status === 200 && isType(page, type)) return page;
        problems.push(`${expected}: got ${page.status} ${page.type}, expected 200 ${type}`);
        return undefined;
      };
      // The build writes each TypeScript folder's index.html; Netlify 301s the folder without its slash to it.
      const indexPage = (page: Reply | undefined, folder: string) => {
        if (page && !page.body.includes(`href="/typescript-api/${folder}/llms.txt"`)) problems.push(`${page.url.pathname}: not the folder's index page, which links its llms.txt`);
      };
      for (const [network, folder] of folders) {
        await lands("aztec-nr-api", network, "/noir_aztec/index.html", "text/html");
        await lands("typescript-api", network, "/llms.txt", "text/plain");
        for (const rest of ["", "/"]) indexPage(await lands("typescript-api", network, rest, "text/html"), folder);
      }
      for (const folder of new Set(folders.values())) redirectTo(await get(`/typescript-api/${folder}`, BROWSER_ACCEPT), `/typescript-api/${folder}/`, problems);
      await lands("aztec-nr-api", "mainnet", "", "text/html");
      await lands("aztec-nr-api", "mainnet", "/", "text/html");
      const twin = await lands("aztec-nr-api", "mainnet", `/${API_PAGE}.md`, "text/markdown");
      if (twin) {
        const negotiated = `/aztec-nr-api/mainnet/${API_PAGE}`;
        await negotiates(get, negotiated, twin.body, "markdown request", problems);
        redirectTo(await get(negotiated, BROWSER_ACCEPT), `/aztec-nr-api/${mainnet}/${API_PAGE}`, problems, 302);
        await negotiates(get, negotiated, twin.body, "markdown request after the browser one", problems);
      }
      return problems.length ? problems : [...folders].map(([network, folder]) => `${network} → ${folder}`).join(", ");
    },
  },
  {
    id: "B9",
    name: "retired page's markdown",
    run: async (get) => {
      const problems: string[] = [];
      const target = redirectTo(await get("/developers/docs.md"), "/developers/docs/foundational-topics.md", problems);
      if (!target) return problems;
      const twin = await get(target.pathname + target.search);
      if (twin.status !== 200 || !isType(twin, "text/markdown")) return [`${target.pathname}: got ${twin.status} ${twin.type}, expected 200 text/markdown`];
      return `/developers/docs.md → ${target.pathname} (200)`;
    },
  },
  {
    id: "B10",
    name: "agent search",
    run: async (get) => {
      const reply = await get(`${discovery.SEARCH_PATH}?q=${encodeURIComponent(SEARCH_QUERY)}`, "text/markdown");
      if (reply.status !== 200 || !isType(reply, "text/markdown")) return [`search: got ${reply.status} ${reply.type}, expected 200 text/markdown`];
      if (!reply.body.startsWith(`# Search results for: "${SEARCH_QUERY}"`)) return ["search: no results heading"];
      const hits = (reply.body.match(/^- Markdown: /gm) ?? []).length;
      if (!hits) return [`search: no results for "${SEARCH_QUERY}"`];
      const empty = await get(discovery.SEARCH_PATH, "text/markdown");
      if (empty.status !== 400) return [`search without q: expected 400, got ${empty.status}`];
      return `${discovery.SEARCH_PATH}?q=${SEARCH_QUERY}: ${hits} results; without q 400`;
    },
  },
  {
    id: "B11",
    name: "docs MCP server",
    run: async (get) => {
      const rpc = async (id: number, method: string, params: unknown) => {
        const reply = await get(discovery.MCP_PATH, "application/json, text/event-stream", { jsonrpc: "2.0", id, method, params });
        if (reply.status !== 200 || !isType(reply, "application/json")) throw new Error(`${method}: got ${reply.status} ${reply.type}, expected 200 application/json`);
        return JSON.parse(reply.body);
      };
      const init = await rpc(1, "initialize", { protocolVersion: discovery.MCP_PROTOCOL_VERSIONS[0], capabilities: {}, clientInfo: { name: "smoke", version: "0" } });
      if (init.result?.serverInfo?.name !== "aztec-docs") return [`initialize: unexpected reply ${JSON.stringify(init).slice(0, 200)}`];
      const found = await rpc(2, "tools/call", { name: "search_docs", arguments: { query: SEARCH_QUERY, limit: 1 } });
      const text: string = found.result?.content?.[0]?.text ?? "";
      if (found.result?.isError || !text.includes("- Markdown: ")) return [`search_docs: no result (${text.slice(0, 200)})`];
      return `${discovery.MCP_PATH}: initialize, search_docs`;
    },
  },
  {
    id: "B12",
    name: "agent discovery headers",
    run: async (get) => {
      const problems: string[] = [];
      const expect = async (pathname: string, type: string) => {
        const reply = await get(pathname, "*/*");
        if (reply.status !== 200 || !isType(reply, type)) problems.push(`${pathname}: got ${reply.status} ${reply.type}, expected 200 ${type}`);
        else if (reply.header("access-control-allow-origin") !== "*") problems.push(`${pathname}: no Access-Control-Allow-Origin: *`);
      };
      await expect(discovery.API_CATALOG_PATH, "application/linkset+json");
      await expect(discovery.SERVER_CARD_PATH, "application/mcp-server-card+json");
      await expect(discovery.SKILLS_INDEX_PATH, "application/json");
      await expect(discovery.AI_CATALOG_PATH, "application/json");
      const page = await get(PAGE, BROWSER_ACCEPT);
      if (!/<\/\.well-known\/api-catalog>;\s*rel="api-catalog"/.test(page.header("link"))) problems.push(`${PAGE}: no Link: </.well-known/api-catalog>; rel="api-catalog"`);
      return problems.length ? problems : "api-catalog, server card, skills index, ai-catalog, Link api-catalog";
    },
  },
];

/** The base URL, if it names a site root over http(s) with nothing a request could not carry over. */
function parseBase(arg: string | undefined): URL | null {
  if (!arg) return null;
  let url: URL;
  try {
    url = new URL(arg);
  } catch {
    return null;
  }
  const plain = !url.username && !url.password && !url.search && !url.hash && url.pathname === "/";
  return (url.protocol === "https:" || url.protocol === "http:") && plain ? url : null;
}

export async function main(args: string[], log: (line: string) => void = console.log): Promise<number> {
  const [baseArg, flag, commit, ...rest] = args;
  const base = parseBase(baseArg);
  if (!base || rest.length || (flag !== undefined && (flag !== "--commit" || !COMMIT.test(commit ?? "")))) {
    log("usage: node docs/scripts/smoke_deployed_site.mts <base-url> [--commit <40-hex sha>]");
    log("  <base-url>: a site root over http(s), such as https://docs.aztec.network or https://deploy-preview-<n>--aztec-docs-dev.netlify.app");
    return 2;
  }
  const retried: string[] = [];
  const get = getter(base, retried);
  const state: { twin?: string; commit?: string } = { commit };
  let failed = 0;
  for (const check of CHECKS) {
    retried.length = 0;
    let result: string[] | string;
    try {
      result = await check.run(get, state);
    } catch (error) {
      result = [`request failed: ${message(error)}`];
    }
    const note = retried.length ? ` (retried ${retried.join("; ")})` : "";
    if (typeof result === "string") log(`ok   ${check.id} ${check.name}: ${result}${note}`);
    else {
      failed++;
      log(`FAIL ${check.id} ${check.name}: ${result.join("; ")}${note}`);
    }
  }
  log(`deployed site ${base.origin}: ${CHECKS.length} checks, ${failed} failed`);
  return failed ? 1 : 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(fs.realpathSync(path.resolve(process.argv[1]))).href) {
  process.exitCode = await main(process.argv.slice(2));
}

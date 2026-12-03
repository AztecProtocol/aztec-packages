import assert from "node:assert/strict";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { test } from "node:test";
import discovery from "../../src/agent_discovery.js";
import { discoveryProblems } from "../check_agent_readiness.mts";
import { config as mcpConfig } from "../../netlify/functions/mcp.mjs";
import { config as searchConfig } from "../../netlify/functions/agent-search.mjs";
import { digestOf, discoveryFiles, readSkills, writeAgentDiscovery } from "../write_agent_discovery.mjs";

const SITE = "https://docs.aztec.network";
const PREVIEW = "https://deploy-preview-7--aztec-docs-dev.netlify.app";
const SKILLS_DIR = new URL("../../src/agent_skills/", import.meta.url).pathname;
/** The pages and files the discovery documents link, besides their own. */
const PAGES = ["index.html", "developers/ai_tooling.html", "img/brand/favicon.svg"];

function build(env: Record<string, string> = {}, skillsDir = SKILLS_DIR) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "agent-discovery-"));
  const written = writeAgentDiscovery(dir, env, skillsDir);
  for (const page of PAGES) {
    fs.mkdirSync(path.dirname(path.join(dir, page)), { recursive: true });
    fs.writeFileSync(path.join(dir, page), "");
  }
  const files = new Set([...written, ...PAGES]);
  const read = (file: string) => fs.readFileSync(path.join(dir, file), "utf8");
  return { dir, written, files, read };
}

function skillsDir(skills: Record<string, string>) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "agent-skills-"));
  for (const [folder, text] of Object.entries(skills)) {
    fs.mkdirSync(path.join(dir, folder));
    fs.writeFileSync(path.join(dir, folder, "SKILL.md"), text);
  }
  return dir;
}

test("the build gets every discovery document, and the readiness check passes it", () => {
  const { written, files, read } = build();
  assert.deepEqual(written, [
    ".well-known/agent-skills/aztec-docs/SKILL.md",
    ".well-known/agent-skills/index.json",
    ".well-known/ai-catalog.json",
    ".well-known/api-catalog",
    ".well-known/mcp/server-card.json",
    "mcp/server-card",
  ]);
  assert.deepEqual(discoveryProblems(files, read, SITE), []);
});

test("the skills index carries each skill's name, description and the digest of the bytes served", () => {
  const { read } = build();
  const index = JSON.parse(read(".well-known/agent-skills/index.json"));
  const skill = read(".well-known/agent-skills/aztec-docs/SKILL.md");
  assert.equal(index.$schema, "https://schemas.agentskills.io/discovery/0.2.0/schema.json");
  assert.deepEqual(index.skills, [
    {
      name: "aztec-docs",
      type: "skill-md",
      description: discovery.skillFrontMatter(skill)?.description,
      url: "/.well-known/agent-skills/aztec-docs/SKILL.md",
      digest: `sha256:${crypto.createHash("sha256").update(skill).digest("hex")}`,
    },
  ]);
  assert.equal(skill, fs.readFileSync(path.join(SKILLS_DIR, "aztec-docs/SKILL.md"), "utf8"));
});

test("the Server Card meets the v1 schema's rules and names the MCP endpoint", () => {
  const card = discovery.serverCard(SITE);
  assert.equal(card.$schema, "https://static.modelcontextprotocol.io/schemas/v1/server-card.schema.json");
  assert.match(card.name, /^[a-zA-Z0-9.-]+\/[a-zA-Z0-9._-]+$/);
  assert.ok(card.description.length >= 1 && card.description.length <= 100);
  assert.deepEqual(card.remotes, [{ type: "streamable-http", url: `${SITE}/mcp`, supportedProtocolVersions: discovery.MCP_PROTOCOL_VERSIONS }]);
});

test("the catalogs list the search and MCP endpoints and the skill", () => {
  const api = discovery.apiCatalog(SITE);
  assert.deepEqual(api.linkset.map((l: { anchor: string }) => l.anchor), [`${SITE}/.well-known/search`, `${SITE}/mcp`]);
  const ai = discovery.aiCatalog(SITE, [{ name: "aztec-docs", url: "/.well-known/agent-skills/aztec-docs/SKILL.md" }]);
  assert.deepEqual(
    ai.entries.map((e: { identifier: string; type: string; url: string }) => [e.identifier, e.type, e.url]),
    [
      ["urn:air:docs.aztec.network:docs:mcp", "application/mcp-server-card+json", `${SITE}/mcp/server-card`],
      ["urn:air:docs.aztec.network:aztec-docs:skill", "application/agent-skills+md", `${SITE}/.well-known/agent-skills/aztec-docs/SKILL.md`],
      ["urn:air:docs.aztec.network:api-catalog", "application/linkset+json", `${SITE}/.well-known/api-catalog`],
    ],
  );
  for (const entry of ai.entries) assert.ok(entry.representativeQueries.length >= 1 && entry.representativeQueries.length <= 5);
});

test("a deploy preview's documents and skill name the preview; identifiers keep the production host", () => {
  const { files, read } = build({ CONTEXT: "deploy-preview", DEPLOY_PRIME_URL: PREVIEW });
  const card = JSON.parse(read("mcp/server-card"));
  assert.equal(card.remotes[0].url, `${PREVIEW}/mcp`);
  const skill = read(".well-known/agent-skills/aztec-docs/SKILL.md");
  assert.ok(skill.includes(`${PREVIEW}/llms.txt`) && !skill.includes(SITE));
  const ai = JSON.parse(read(".well-known/ai-catalog.json"));
  assert.equal(ai.entries[0].identifier, "urn:air:docs.aztec.network:docs:mcp");
  assert.deepEqual(discoveryProblems(files, read, PREVIEW), []);
});

test("the readiness check fails a skill whose served bytes changed, a missing document and a link to nothing", () => {
  const { dir, files, read } = build();
  fs.appendFileSync(path.join(dir, ".well-known/agent-skills/aztec-docs/SKILL.md"), "\nedited after the index\n");
  files.delete(".well-known/api-catalog");
  files.delete("img/brand/favicon.svg");
  assert.deepEqual(
    discoveryProblems(files, read, SITE).map((p) => `${p.file}: ${p.message}`),
    [
      ".well-known/api-catalog: missing: run scripts/write_agent_discovery.mjs",
      `mcp/server-card: ${SITE}/img/brand/favicon.svg has no built target`,
      `.well-known/mcp/server-card.json: ${SITE}/img/brand/favicon.svg has no built target`,
      `.well-known/ai-catalog.json: ${SITE}/.well-known/api-catalog has no built target`,
      ".well-known/agent-skills/index.json: skill aztec-docs: digest is not .well-known/agent-skills/aztec-docs/SKILL.md's",
    ],
  );
});

test("the readiness check fails Server Card copies that differ", () => {
  const { dir, files, read } = build();
  fs.writeFileSync(path.join(dir, ".well-known/mcp/server-card.json"), "{}\n");
  assert.deepEqual(
    discoveryProblems(files, read, SITE).map((p) => p.message),
    ["differs from mcp/server-card"],
  );
});

test("a skill must name its folder, with a valid name, and have a description", () => {
  const good = "---\nname: aztec-docs\ndescription: Reads the docs.\n---\n\n# Docs\n";
  assert.deepEqual(
    readSkills(skillsDir({ "aztec-docs": good }), SITE).map((s) => s.name),
    ["aztec-docs"],
  );
  assert.throws(() => readSkills(skillsDir({ other: good }), SITE), /name "aztec-docs" must equal its folder/);
  assert.throws(() => readSkills(skillsDir({ "Bad--name": good.replace("aztec-docs", "Bad--name") }), SITE), /must equal its folder and be lowercase/);
  assert.throws(() => readSkills(skillsDir({ "aztec-docs": "---\nname: aztec-docs\n---\n" }), SITE), /no name and description/);
});

test("discoveryFiles serves both Server Card paths the same bytes and digests what it serves", () => {
  const files = discoveryFiles(SITE, [{ name: "a-b", description: "d", text: "---\nname: a-b\ndescription: d\n---\n" }]);
  assert.equal(files.get("mcp/server-card"), files.get(".well-known/mcp/server-card.json"));
  const index = JSON.parse(files.get(".well-known/agent-skills/index.json") ?? "{}");
  assert.equal(index.skills[0].digest, digestOf(files.get(".well-known/agent-skills/a-b/SKILL.md") ?? ""));
});

test("pages advertise the search endpoint and the AI catalog", () => {
  const tags = discovery.discoveryHeadTags(PREVIEW) as { tagName: string; attributes: Record<string, string> }[];
  const meta = Object.fromEntries(tags.filter((t) => t.tagName === "meta").map((t) => [t.attributes.name, t.attributes.content]));
  assert.equal(meta["agent:endpoint"], `${PREVIEW}/.well-known/search?q={query}`);
  assert.equal(meta["agent:method"], "GET");
  assert.ok(tags.some((t) => t.attributes.rel === "ai-catalog" && t.attributes.href === "/.well-known/ai-catalog.json"));
});

test("the functions are routed at the paths the documents name", () => {
  assert.deepEqual(searchConfig, { path: discovery.SEARCH_PATH });
  assert.deepEqual(mcpConfig, { path: discovery.MCP_PATH });
});

test("markdownUrlFor gives a page's twin on this site only", () => {
  const twin = (input: string, origin = SITE) => discovery.markdownUrlFor(input, origin)?.href ?? null;
  assert.equal(twin("/developers/overview"), `${SITE}/developers/overview.md`);
  assert.equal(twin("/developers/overview/#setup"), `${SITE}/developers/overview.md`);
  assert.equal(twin("developers/overview"), `${SITE}/developers/overview.md`);
  assert.equal(twin("/"), `${SITE}/index.md`);
  assert.equal(twin("/aztec-nr-api/v6.0.0/noir_aztec/index.html"), `${SITE}/aztec-nr-api/v6.0.0/noir_aztec/index.md`);
  assert.equal(twin("/llms.txt"), `${SITE}/llms.txt`);
  assert.equal(twin("/developers/docs/resources/migration_notes.md?from=5.2.0"), `${SITE}/developers/docs/resources/migration_notes.md?from=5.2.0`);
  assert.equal(twin(`${SITE}/networks`, PREVIEW), `${PREVIEW}/networks.md`);
  assert.equal(twin(`https://user:pw@${SITE.slice(8)}/x`), `${SITE}/x.md`);
  assert.equal(twin(`https://user:pw@${PREVIEW.slice(8)}/x`, PREVIEW), null);
  for (const offSite of ["https://evil.example/x", "//evil.example/x", "javascript:alert(1)"]) {
    assert.equal(twin(offSite), null, offSite);
  }
});

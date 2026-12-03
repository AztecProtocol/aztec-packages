#!/usr/bin/env node
// Post-build: writes the agent discovery documents (src/agent_discovery.js) into the build: the Agent
// Skills index and each skill in src/agent_skills/, the docs MCP server's Server Card, the API catalog
// and the AI catalog. Their absolute URLs name the host that serves the build (a deploy preview's own),
// as llms.txt does. Runs after every step that rewrites markdown, so a skill's digest matches the
// bytes served.
//
//   node scripts/write_agent_discovery.mjs [build-dir]
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import discovery from "../src/agent_discovery.js";
import siteUrl from "../src/site_url.js";

const SKILLS_DIR = path.join(import.meta.dirname, "..", "src", "agent_skills");

/** `sha256:<hex>` of the bytes, as the Agent Skills index records a digest. */
export const digestOf = (bytes) => `sha256:${crypto.createHash("sha256").update(bytes).digest("hex")}`;

/**
 * Each skill folder's SKILL.md, with its absolute production links moved to `origin`.
 *
 * @param {string} skillsDir
 * @param {string} origin
 * @returns {{name: string, description: string, text: string}[]}
 * @throws on a folder without SKILL.md, a SKILL.md without name and description, or a name that is
 *   not its folder's or not a valid Agent Skills name
 */
export function readSkills(skillsDir, origin) {
  return fs
    .readdirSync(skillsDir, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort()
    .map((folder) => {
      const file = path.join(skillsDir, folder, "SKILL.md");
      const text = fs.readFileSync(file, "utf8").replaceAll(siteUrl.SITE_URL, origin);
      const meta = discovery.skillFrontMatter(text);
      if (!meta) throw new Error(`${file}: no name and description in its front matter`);
      if (meta.name !== folder || !discovery.validSkillName(meta.name)) {
        throw new Error(`${file}: name "${meta.name}" must equal its folder and be lowercase letters, digits and single hyphens`);
      }
      if (meta.description.length > 1024) throw new Error(`${file}: description over 1024 characters`);
      return { ...meta, text };
    });
}

/**
 * Every discovery file, by its path in the build.
 *
 * @param {string} origin the origin that serves the build, no trailing slash
 * @param {{name: string, description: string, text: string}[]} skills
 * @returns {Map<string, string>}
 */
export function discoveryFiles(origin, skills) {
  const files = new Map();
  const json = (value) => `${JSON.stringify(value, null, 2)}\n`;
  const published = skills.map(({ name, description, text }) => {
    const file = `.well-known/agent-skills/${name}/SKILL.md`;
    files.set(file, text);
    return { name, description, url: `/${file}`, digest: digestOf(text) };
  });
  files.set(discovery.SKILLS_INDEX_PATH.slice(1), json(discovery.skillsIndex(published)));
  const card = json(discovery.serverCard(origin));
  files.set(discovery.SERVER_CARD_PATH.slice(1), card);
  files.set(discovery.LEGACY_SERVER_CARD_PATH.slice(1), card);
  files.set(discovery.API_CATALOG_PATH.slice(1), json(discovery.apiCatalog(origin)));
  files.set(discovery.AI_CATALOG_PATH.slice(1), json(discovery.aiCatalog(origin, published)));
  return files;
}

/**
 * Writes the discovery files into `buildDir`.
 *
 * @param {string} buildDir
 * @param {Record<string, string | undefined>} env the Netlify build variables that pick the host
 * @returns {string[]} the files written, relative to `buildDir`
 */
export function writeAgentDiscovery(buildDir, env = process.env, skillsDir = SKILLS_DIR) {
  const origin = siteUrl.llmsSiteUrl(env);
  const files = discoveryFiles(origin, readSkills(skillsDir, origin));
  for (const [file, text] of files) {
    const target = path.join(buildDir, file);
    fs.mkdirSync(path.dirname(target), { recursive: true });
    fs.writeFileSync(target, text);
  }
  return [...files.keys()].sort();
}

if (process.argv[1] && import.meta.url === pathToFileURL(fs.realpathSync(process.argv[1])).href) {
  const buildDir = path.resolve(process.argv[2] ?? path.join(import.meta.dirname, "..", "build"));
  for (const file of writeAgentDiscovery(buildDir)) console.log(`agent discovery: ${file}`);
}

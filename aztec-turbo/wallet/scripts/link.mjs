// Links the packages of package.json's `link:` dependencies (and vite) into ./node_modules, which is what
// `yarn install` would do, without touching the labs workspace. Idempotent.
import { existsSync, lstatSync, mkdirSync, readFileSync, rmSync, symlinkSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const manifest = JSON.parse(readFileSync(join(root, 'package.json'), 'utf8'));
const labsModules = resolve(root, '../../labs/yarn-project/node_modules');

const links = Object.entries(manifest.dependencies).map(([name, spec]) => [name, resolve(root, spec.replace(/^link:/, ''))]);
links.push(['vite', join(labsModules, 'vite')]);

for (const [name, target] of links) {
  if (!existsSync(target)) {
    throw new Error(`${name}: ${target} does not exist; build labs/yarn-project first`);
  }
  const dest = join(root, 'node_modules', name);
  mkdirSync(dirname(dest), { recursive: true });
  if (existsSync(dest) || lstatSync(dest, { throwIfNoEntry: false })) {
    rmSync(dest, { recursive: true, force: true });
  }
  symlinkSync(target, dest);
}

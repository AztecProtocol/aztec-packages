#!/usr/bin/env node
// Screenshot a URL with labs' playwright chromium and print the page's console errors.
// Usage: node scripts/shoot.mjs <url> <out.png> [--width 1440] [--height 900] [--full-page] [--reduced-motion] [--wait ms]
//   [--scroll <selector>] [--click <selector>]... [--wait-after-click ms]
import { createRequire } from 'node:module';
import { mkdirSync } from 'node:fs';
import { dirname, resolve } from 'node:path';

process.env.PLAYWRIGHT_BROWSERS_PATH ??= '/opt/ms-playwright';
const require = createRequire(import.meta.url);
const { chromium } = require('/mnt/user-data/facundo/aztec-packages/labs/yarn-project/node_modules/playwright');

const argv = process.argv.slice(2);
const flag = (name) => argv.includes(`--${name}`);
const value = (name, fallback) => {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : fallback;
};
const values = (name) => argv.flatMap((a, i) => (a === `--${name}` ? [argv[i + 1]] : []));
const BOOLEAN_FLAGS = ['--full-page', '--reduced-motion'];
const positional = argv.filter((a, i) => !a.startsWith('--') && !(i > 0 && argv[i - 1].startsWith('--') && !BOOLEAN_FLAGS.includes(argv[i - 1])));
const [url, out] = positional;
if (!url || !out) {
  console.error('usage: shoot.mjs <url> <out.png> [--width N] [--height N] [--full-page] [--reduced-motion] [--wait ms] [--scroll selector] [--click selector]...');
  process.exit(2);
}
const width = Number(value('width', 1440));
const height = Number(value('height', 900));
const wait = Number(value('wait', 1500));

const browser = await chromium.launch();
let errors = 0;
try {
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 1, reducedMotion: flag('reduced-motion') ? 'reduce' : 'no-preference' });
  page.on('console', (m) => {
    if (m.type() === 'error' || m.type() === 'warning') {
      console.log(`console.${m.type()}: ${m.text()}`);
      if (m.type() === 'error') errors++;
    }
  });
  page.on('pageerror', (e) => {
    console.log(`pageerror: ${e.message}`);
    errors++;
  });
  page.on('requestfailed', (r) => {
    console.log(`requestfailed: ${r.url()} ${r.failure()?.errorText}`);
    errors++;
  });
  await page.goto(url, { waitUntil: 'load' });
  await page.evaluate(() => document.fonts?.ready);
  await page.waitForTimeout(wait);
  if (value('scroll')) {
    await page.locator(value('scroll')).first().scrollIntoViewIfNeeded();
    await page.waitForTimeout(600);
  }
  for (const selector of values('click')) {
    await page.locator(selector).first().click();
    await page.waitForTimeout(Number(value('wait-after-click', 400)));
  }
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
  if (overflow > 0) console.log(`horizontal overflow: ${overflow}px`);
  const target = resolve(out);
  mkdirSync(dirname(target), { recursive: true });
  await page.screenshot({ path: target, fullPage: flag('full-page') });
  console.log(`wrote ${target}`);
} finally {
  await browser.close();
}
console.log(`${errors} console error(s)`);

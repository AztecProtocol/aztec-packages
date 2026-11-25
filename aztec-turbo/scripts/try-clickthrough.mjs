#!/usr/bin/env node
// Click-through of the floating "Try it yourself" panel against the mock network, plus the live-mode failure.
// Usage: node scripts/try-clickthrough.mjs [--base http://localhost:9104]
// Needs the dev server: node scripts/serve.mjs --port 9104. Writes shots/g2b-*.png (the viewport scrolled to the
// live section, so the panel shows over it); exits 1 on a console error from the panel or a failed expectation.
import { createRequire } from 'node:module';
import { mkdirSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

process.env.PLAYWRIGHT_BROWSERS_PATH ??= '/opt/ms-playwright';
const require = createRequire(import.meta.url);
const { chromium } = require('/mnt/user-data/facundo/aztec-packages/labs/yarn-project/node_modules/playwright');

const argv = process.argv.slice(2);
const base = argv.includes('--base') ? argv[argv.indexOf('--base') + 1] : 'http://localhost:9104';
const shots = resolve(dirname(fileURLToPath(import.meta.url)), '../shots');
mkdirSync(shots, { recursive: true });

const failures = [];
const expect = (cond, message) => {
  if (!cond) {
    failures.push(message);
    console.log(`FAIL: ${message}`);
  } else console.log(`ok: ${message}`);
};

function watch(page, label) {
  const own = (text, url = '') => /\/js\/try|try\.css|#try/.test(url + text);
  page.on('console', (m) => {
    if (m.type() !== 'error') return;
    const text = m.text();
    const url = m.location()?.url ?? '';
    console.log(`[${label}] console.error: ${text} ${url}`);
    if (own(text, url)) failures.push(`console error from the section (${label}): ${text}`);
  });
  page.on('pageerror', (e) => {
    console.log(`[${label}] pageerror: ${e.message}`);
    if (own(e.stack ?? '', '') || own(e.message)) failures.push(`page error from the section (${label}): ${e.message}`);
  });
}

const step = (n) => `#try .try-step:nth-child(${n})`;
const dockState = (page) => page.locator('#try').getAttribute('data-collapsed');

// The panel is shown (and focusable) only while #live is on screen; it starts collapsed on phones.
const showDock = async (page, { expand = true } = {}) => {
  await page.locator('#live').scrollIntoViewIfNeeded();
  await page.waitForSelector('#try[data-visible="true"]', { timeout: 15000 });
  if (expand && (await dockState(page)) === 'true') await page.locator('#try .try-dock__pill').click();
  if (expand) await page.waitForSelector('#try .try-step');
};
const currentSteps = (page) => page.locator('#try .try-step:not([hidden]) .try-step__count').allTextContents();
const shoot = async (page, name) => {
  await page.locator('#live').scrollIntoViewIfNeeded();
  await page.waitForTimeout(400);
  const path = `${shots}/g2b-${name}.png`;
  await page.screenshot({ path });
  console.log(`wrote ${path}`);
};

const browser = await chromium.launch();
try {
  for (const width of [1440, 390]) {
    const context = await browser.newContext({ viewport: { width, height: 900 }, deviceScaleFactor: 1 });
    const page = await context.newPage();
    watch(page, `mock ${width}`);
    await page.goto(`${base}/index.html?source=mock`, { waitUntil: 'load' });
    await page.waitForSelector('#try .try-step', { state: 'attached' });
    await page.evaluate(() => document.fonts?.ready);
    await page.waitForTimeout(500);
    expect((await page.locator('#try').getAttribute('data-visible')) === 'false', `${width}: the panel is hidden while the live section is off screen`);
    expect(await page.locator('#try').evaluate((e) => e.inert), `${width}: the hidden panel is inert`);
    await showDock(page, { expand: false });
    expect((await dockState(page)) === (width < 641 ? 'true' : 'false'), `${width}: the panel starts ${width < 641 ? 'collapsed' : 'open'}`);
    if (width < 641) await shoot(page, `${width}-0a-collapsed-bar`);
    await showDock(page);
    expect((await page.locator('#try').evaluate((e) => getComputedStyle(e).backgroundColor)) === 'rgba(0, 0, 0, 0)', `${width}: nothing paints behind the panel's rounded corner`);
    expect((await page.locator('#try .try-node, #try .try-balance__kv').count()) === 0, `${width}: no node row and no account/token/block row`);
    await shoot(page, `${width}-0-start`);

    const names = ['init', 'account', 'token', 'mint'];
    for (let i = 1; i <= 4; i++) {
      const button = page.locator(`${step(i)} button.btn`);
      expect(JSON.stringify(await currentSteps(page)) === JSON.stringify([`Step ${i} of 4`]), `${width}: only step ${i} shows (${JSON.stringify(await currentSteps(page))})`);
      expect(await page.locator(step(i)).getAttribute('data-state') === 'ready', `${width}: step ${i} is ready before its click`);
      await button.click();
      expect(await page.locator(step(i)).getAttribute('data-state') === 'running', `${width}: step ${i} runs after the click`);
      if (i > 1) await page.waitForTimeout(1500);
      if (i === 2) await shoot(page, `${width}-1b-running`);
      await page.waitForSelector(`${step(i)}[data-state="done"]`, { state: 'attached', timeout: 90000 });
      await page.waitForTimeout(i === 4 ? 1500 : 600);
      await shoot(page, `${width}-${i}-${names[i - 1]}`);
      if (width === 1440 && i === 2) {
        const text = await page.locator(`${step(2)} .try-result__time`).textContent();
        expect(/Proved in \d+\.\d s on this device/.test(text), `account result reports the proving time (${text})`);
        expect(await page.locator(`${step(2)} .try-hash`).count() === 1, 'account result shows the hash');
      }
    }
    if (width === 390) {
      await page.locator('#try .try-dock__toggle').click();
      expect((await dockState(page)) === 'true', '390: minimise collapses the sheet to a bar');
      expect((await page.locator('#try .try-dock__summary').innerText()).length > 0, '390: the bar shows the state');
      await shoot(page, '390-5-collapsed-after-mint');
    }
    if (width === 1440) {
      await page.waitForFunction(() => document.querySelector('.try-balance__num')?.textContent === '1,000', null, { timeout: 15000 }).catch(() => {});
      const shown = await page.locator('.try-balance__num').innerText();
      expect(shown === '1,000', `balance shows 1,000 after the mint (got ${shown})`);
      const reached = await page.locator('#try .try-journey__stage.is-reached').count();
      expect((await page.locator(`${step(4)} .try-result`).count()) >= 1 && (await page.locator(`${step(4)} .try-result`).first().isVisible()), 'the mint result shows under the Mint step');
      expect(reached >= 1, `journeys reached at least one stage (${reached})`);
      const mine = await page.evaluate(() => localStorage.getItem('turbo-mytxs'));
      expect(/"label":"mint"/.test(mine ?? '') && /"label":"account"/.test(mine ?? ''), 'myTxs holds the account and mint hashes');

      const mintHash = Object.values(JSON.parse(mine)).flat().find((t) => t.label === 'mint')?.hash;
      const yoursSel = `#live [data-hash="${mintHash}" i].btx--yours, #live [data-hash="${mintHash}" i][data-status="yours"]`;
      await page.waitForSelector(yoursSel, { state: 'attached', timeout: 30000 }).catch(() => {});
      expect((await page.locator(yoursSel).count()) >= 1, `the minted transaction shows as yours in the live view (${String(mintHash).slice(0, 12)})`);
      await shoot(page, `${width}-4b-yours-in-live`);

      // A second mint with a bad amount shows an error without failing the step.
      await page.fill('#try-amount', '0');
      await page.locator(`${step(4)} button.btn`).click();
      const msg = await page.locator(`${step(4)} .try-error`).innerText();
      expect(/whole number/.test(msg), `a bad amount is rejected (${msg})`);
      await page.fill('#try-amount', '250');
      await page.locator(`${step(4)} button.btn`).click();
      await page.waitForFunction(() => document.querySelector('.try-balance__num')?.textContent === '1,250', null, { timeout: 90000 });
      expect(true, 'a second mint raises the balance to 1,250');
      await shoot(page, `${width}-5-second-mint`);

      // After a reload the section restarts the wallet by itself and restores account, token and balance.
      await page.reload({ waitUntil: 'load' });
      await showDock(page);
      await page.waitForSelector(`${step(1)}[data-state="done"]`, { state: 'attached', timeout: 30000 });
      expect(true, 'after a reload the wallet restarts without a click');
      await page.waitForSelector(`${step(2)}[data-state="done"]`, { state: 'attached', timeout: 15000 });
      await page.waitForSelector(`${step(3)}[data-state="done"]`, { state: 'attached', timeout: 15000 });
      expect(JSON.stringify(await currentSteps(page)) === JSON.stringify(['Step 4 of 4']), 'after the reload only the Mint step shows');
      await page.waitForFunction(() => document.querySelector('.try-balance__num')?.textContent === '1,250', null, { timeout: 15000 }).catch(() => {});
      const restored = await page.locator('.try-balance__num').innerText();
      expect(restored === '1,250', `the balance is restored after the reload (got ${restored})`);
      expect(await page.locator(`${step(4)}[data-state="ready"]`).count() === 1, 'the mint step is ready after the reload');
      await shoot(page, `${width}-6-reloaded`);

      // Minimise: the pill shows the balance, the choice survives a reload, and the panel hides away from the live section.
      await page.locator('#try .try-dock__toggle').click();
      expect((await dockState(page)) === 'true', 'minimise collapses the panel to a pill');
      expect(await page.locator('#try .try-step').first().isHidden(), 'the collapsed panel hides its steps');
      expect((await page.locator('#try .try-dock__summary').innerText()) === '1,250 TRB', 'the pill shows the balance');
      await shoot(page, `${width}-7-collapsed`);
      await page.reload({ waitUntil: 'load' });
      await showDock(page, { expand: false });
      expect((await dockState(page)) === 'true', 'the collapsed state survives a reload');
      await page.waitForFunction(() => document.querySelector('.try-dock__summary')?.textContent === '1,250 TRB', null, { timeout: 15000 });
      expect(true, 'the wallet restores while the panel is collapsed');
      await page.locator('#how').scrollIntoViewIfNeeded();
      await page.waitForSelector('#try[data-visible="false"]', { timeout: 5000 });
      await page.waitForSelector('#try .try-dock__pill', { state: 'hidden', timeout: 5000 });
      expect(await page.locator('#try').evaluate((e) => e.inert), 'the panel is hidden and inert again past the live section');
      await page.locator('#live').scrollIntoViewIfNeeded();
      await page.waitForSelector('#try[data-visible="true"]');
      await page.locator('#try .try-dock__pill').click();
      expect((await dockState(page)) === 'false', 'the pill reopens the panel');
    }
    const overflow = await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    expect(overflow <= 0, `${width}: no horizontal overflow (${overflow}px)`);
    await context.close();
  }

  for (const width of [1440, 390]) {
    const context = await browser.newContext({ viewport: { width, height: 900 }, deviceScaleFactor: 1 });
    const page = await context.newPage();
    watch(page, `live ${width}`);
    await page.goto(`${base}/index.html?node=http://localhost:9&telemetry=http://localhost:9`, { waitUntil: 'load' });
    await showDock(page);
    await page.locator(`${step(1)} button.btn`).click();
    await page.waitForSelector(`${step(1)}[data-state="error"]`, { timeout: 60000 });
    const message = await page.locator(`${step(1)} .try-error`).innerText();
    console.log(`live error: ${message}`);
    expect(message.length > 10, `${width}: the live failure shows a readable message`);
    expect(/Try again/.test(await page.locator(`${step(1)} button.btn`).innerText()), `${width}: the failed step offers a retry`);
    await shoot(page, `live-error-${width}`);

    // A node that had a wallet is restored on load; when that fails the error and the retry button show without a click.
    await page.evaluate(() => localStorage.setItem('turbo-has-wallet:http://localhost:9', '1'));
    await page.reload({ waitUntil: 'load' });
    await showDock(page);
    await page.waitForSelector(`${step(1)}[data-state="error"]`, { timeout: 60000 });
    expect(/Try again/.test(await page.locator(`${step(1)} button.btn`).innerText()), `${width}: a failed restore offers a retry`);
    expect((await page.locator(`${step(1)} .try-error`).innerText()).length > 10, `${width}: a failed restore shows the error`);
    await context.close();
  }
} finally {
  await browser.close();
}

if (failures.length) {
  console.log(`\n${failures.length} failure(s):\n- ${failures.join('\n- ')}`);
  process.exit(1);
}
console.log('\nall checks passed');

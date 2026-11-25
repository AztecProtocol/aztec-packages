#!/usr/bin/env node
// Integration run (milestone 5): drives the page against a live network with the real wallet.
// Usage: node scripts/m5-clickthrough.mjs --base http://localhost:9107 --node http://localhost:29080 \
//          --telemetry http://localhost:29090 --provider-pid-file <file> --provider-cmd "<node server.mjs ...>" \
//          [--out <results.json>] [--prefix m5] [--skip-provider-stop]
// Needs the static server (scripts/serve.mjs), a running network and telemetry provider. Writes shots/<prefix>-*.png
// and a JSON file of measurements; exits 1 on a failed expectation.
import { createRequire } from "node:module";
import { mkdirSync, writeFileSync, readFileSync } from "node:fs";
import { spawn } from "node:child_process";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

process.env.PLAYWRIGHT_BROWSERS_PATH ??= "/opt/ms-playwright";
const require = createRequire(import.meta.url);
const {
  chromium,
} = require("/mnt/user-data/facundo/aztec-packages/labs/yarn-project/node_modules/playwright");

const argv = process.argv.slice(2);
const arg = (name, dflt) =>
  argv.includes(`--${name}`) ? argv[argv.indexOf(`--${name}`) + 1] : dflt;
const base = arg("base", "http://localhost:9107");
const nodeUrl = arg("node");
const telemetry = arg("telemetry");
const pidFile = arg("provider-pid-file");
const providerCmd = arg("provider-cmd");
const prefix = arg("prefix", "m5");
const outFile = arg("out", "/tmp/m5-results.json");
const shots = resolve(dirname(fileURLToPath(import.meta.url)), "../shots");
mkdirSync(shots, { recursive: true });
const url = `${base}/index.html?node=${nodeUrl}&telemetry=${telemetry}`;

const results = { url, steps: {}, notes: [] };
const save = () => writeFileSync(outFile, JSON.stringify(results, null, 2));
const failures = [];
const t0 = Date.now();
const stamp = () => `[+${((Date.now() - t0) / 1000).toFixed(0)}s]`;
const log = (...a) => console.log(stamp(), ...a);
const expect = (cond, message) => {
  if (!cond) failures.push(message);
  log(cond ? "ok:" : "FAIL:", message);
  results.notes.push(`${cond ? "ok" : "FAIL"}: ${message}`);
  save();
};

const step = (n) => `#try .try-step:nth-child(${n})`;
// The "Try it yourself" dock is shown (and focusable) only while #live is on screen, and starts collapsed on phones.
const showDock = async (page) => {
  await page.locator("#live").scrollIntoViewIfNeeded();
  await page.waitForSelector('#try[data-visible="true"]', { timeout: 30000 });
  if ((await page.locator("#try").getAttribute("data-collapsed")) === "true") {
    await page.locator("#try .try-dock__pill").click();
  }
  await page.waitForSelector("#try .try-step");
};
const shoot = async (page, locator, name, opts = {}) => {
  if (locator === "#try") await showDock(page);
  const path = `${shots}/${prefix}-${name}.png`;
  const loc = page.locator(locator).first();
  await loc.scrollIntoViewIfNeeded().catch(() => {});
  await page.waitForTimeout(500);
  await loc.screenshot({ path, ...opts }).catch(async (e) => {
    log(
      `screenshot of ${locator} failed (${e.message.split("\n")[0]}), using the viewport`,
    );
    await page.screenshot({ path });
  });
  log(`wrote ${path}`);
};

const browser = await chromium.launch({
  args: ["--enable-features=SharedArrayBuffer"],
});
const context = await browser.newContext({
  viewport: { width: 1440, height: 900 },
  deviceScaleFactor: 1,
});
const page = await context.newPage();
page.on("console", (m) => {
  if (m.type() === "error" || m.type() === "warning")
    log(`console.${m.type()}: ${m.text().slice(0, 300)}`);
});
page.on("pageerror", (e) => log(`pageerror: ${e.message.slice(0, 300)}`));
page.on("requestfailed", (r) =>
  log(`requestfailed: ${r.url().slice(0, 120)} ${r.failure()?.errorText}`),
);

const fetchState = async () => (await fetch(`${telemetry}/state`)).json();

try {
  await page.goto(url, { waitUntil: "load" });
  await showDock(page);
  results.crossOriginIsolated = await page.evaluate(
    () => self.crossOriginIsolated,
  );
  expect(
    results.crossOriginIsolated === true,
    `crossOriginIsolated = ${results.crossOriginIsolated}`,
  );
  await page
    .waitForSelector('.live-body[data-conn="open"]', { timeout: 60000 })
    .catch(() => {});
  results.liveConnAtLoad = await page.evaluate(
    () => document.querySelector(".live-body")?.dataset.conn,
  );
  log("live connection", results.liveConnAtLoad);
  await shoot(page, "#try", "0-try-start");

  const names = ["init", "account", "token", "mint"];
  for (let i = 1; i <= 4; i++) {
    const s = step(i);
    expect(
      (await page.locator(s).getAttribute("data-state")) === "ready",
      `step ${i} (${names[i - 1]}) is ready`,
    );
    const started = Date.now();
    await page.locator(`${s} button.btn`).click();
    // Capture the stage and detail text while it runs.
    const seen = [];
    const watcher = setInterval(async () => {
      try {
        const t = await page.locator(s).innerText({ timeout: 500 });
        const line = t.replace(/\s+/g, " ").slice(0, 220);
        if (seen[seen.length - 1]?.t !== line)
          seen.push({ at: Math.round((Date.now() - started) / 1000), t: line });
      } catch {}
    }, 2000);
    let shotRunning = false;
    const runShot = setTimeout(async () => {
      shotRunning = true;
      await shoot(page, "#try", `${i}-${names[i - 1]}-running`).catch(() => {});
    }, 15000);
    try {
      await page.waitForSelector(
        `${s}[data-state="done"], ${s}[data-state="error"]`,
        { state: "attached", timeout: 20 * 60 * 1000 },
      );
    } finally {
      clearInterval(watcher);
      clearTimeout(runShot);
    }
    const state = await page.locator(s).getAttribute("data-state");
    // A finished step hides itself, so read its text rather than its rendered text.
    const text = (await page.locator(s).textContent()).replace(/\s+/g, " ");
    results.steps[names[i - 1]] = {
      state,
      wallMs: Date.now() - started,
      text,
      progress: seen,
    };
    log(
      `step ${i} ${state} in ${((Date.now() - started) / 1000).toFixed(1)} s: ${text.slice(0, 240)}`,
    );
    expect(state === "done", `step ${i} (${names[i - 1]}) done`);
    if (state !== "done") {
      await shoot(page, "#try", `${i}-${names[i - 1]}-FAILED`);
      throw new Error(`step ${i} failed: ${text}`);
    }
    await page.waitForTimeout(i === 4 ? 2500 : 800);
    await shoot(page, "#try", `${i}-${names[i - 1]}`);
    save();
  }

  await page
    .waitForFunction(
      () =>
        document.querySelector(".try-balance__num")?.textContent === "1,000",
      null,
      { timeout: 30000 },
    )
    .catch(() => {});
  results.balanceShown = await page.locator(".try-balance__num").innerText();
  expect(
    results.balanceShown === "1,000",
    `balance shows 1,000 (got ${results.balanceShown})`,
  );
  results.myTxs = JSON.parse(
    (await page.evaluate(() => localStorage.getItem("turbo-mytxs"))) ?? "null",
  );
  results.walletStorage = await page.evaluate(() =>
    Object.fromEntries(
      Object.keys(localStorage)
        .filter((k) => k.startsWith("aztec-turbo:wallet"))
        .map((k) => [k, localStorage.getItem(k).length]),
    ),
  );
  log("myTxs", JSON.stringify(results.myTxs).slice(0, 400));
  save();

  // Step 5: follow the txs to verified.
  const hashes = [];
  const collect = (v) => {
    if (!v) return;
    if (typeof v === "string" && /^0x[0-9a-f]{64}$/.test(v)) hashes.push(v);
    else if (typeof v === "object") Object.values(v).forEach(collect);
  };
  collect(results.myTxs);
  const mineHashes = [...new Set(hashes)];
  results.txs = {};
  const epochOfTx = (st, hash) => {
    const t = st.state.tx[hash];
    if (!t || t.block == null) return { tx: t ?? null };
    const b = st.state.block[t.block];
    const epoch = Math.floor((b.slot - 1) / st.config.timing.epochSlots);
    return { tx: t, block: b, slot: b.slot, epoch };
  };
  await shoot(page, "#live", "5a-live-after-mint");
  let lastShot = 0;
  const deadline = Date.now() + 15 * 60 * 1000;
  let allVerified = false;
  const phaseSeen = {};
  while (Date.now() < deadline && !allVerified) {
    const st = await fetchState();
    allVerified = true;
    for (const h of mineHashes) {
      const info = epochOfTx(st, h);
      const ep =
        info.epoch != null
          ? Object.values(st.state.epoch).find(
              (e) =>
                e.firstCheckpoint <= (info.block?.checkpoint ?? -1) &&
                (info.block?.checkpoint ?? -1) <= e.lastCheckpoint,
            )
          : null;
      const rec = (results.txs[h] ??= { hash: h, statusLog: [] });
      const label = `${info.tx ? (info.tx.block != null ? "in block " + info.tx.block : "pending") : "not in state"} / epoch ${ep?.number ?? "?"} ${ep?.status ?? "?"}`;
      if (rec.statusLog[rec.statusLog.length - 1]?.s !== label)
        rec.statusLog.push({ at: new Date().toISOString(), s: label });
      if (ep) {
        rec.epoch = ep.number;
        rec.block = info.block?.number;
        rec.slot = info.slot;
        rec.epochFinal = {
          status: ep.status,
          steps: ep.steps,
          inputBytes: ep.inputBytes,
          phases: ep.phases,
          l1: ep.l1,
          txCount: ep.txCount,
        };
        (phaseSeen[ep.number] ??= new Set()).add(ep.status);
      }
      if (ep?.status !== "verified") allVerified = false;
    }
    if (Date.now() - lastShot > 20000) {
      lastShot = Date.now();
      const tag =
        [...Object.values(phaseSeen).map((s) => [...s].pop())].join("-") || "x";
      await shoot(
        page,
        "#live",
        `5-live-${Math.round((Date.now() - t0) / 1000)}s-${tag}`,
      ).catch(() => {});
    }
    if (!allVerified) await page.waitForTimeout(2000);
  }
  results.phaseSeen = Object.fromEntries(
    Object.entries(phaseSeen).map(([k, v]) => [k, [...v]]),
  );
  expect(allVerified, "every tx of mine reached a verified epoch");
  await page.waitForTimeout(3000);
  await shoot(page, "#live", "5b-live-verified");
  await shoot(page, ".live-chain", "5c-live-chain-yours");
  await shoot(page, ".erows", "5d-prover-rows");
  results.liveDom = await page.evaluate(() => ({
    yoursBlocks: document.querySelectorAll(".btx--yours").length,
    yoursPending: document.querySelectorAll('.ptx[data-status="yours"]').length,
    erows: [...document.querySelectorAll(".erow:not(.erow--head)")].map(
      (e) => ({
        epoch: e.dataset.epoch,
        status: e.dataset.status,
        text: e.innerText.replace(/\s+/g, " ").slice(0, 200),
      }),
    ),
  }));
  save();
  expect(
    results.liveDom.yoursBlocks >= 1,
    `your txs are highlighted in the chain view (${results.liveDom.yoursBlocks})`,
  );

  // Step 6: reload; the wallet restores.
  await page.reload({ waitUntil: "load" });
  await showDock(page);
  await page.waitForTimeout(1500);
  await shoot(page, "#try", "6a-after-reload");
  const initState = await page.locator(step(1)).getAttribute("data-state");
  results.afterReloadInit = initState;
  log("after reload, step 1 state", initState);
  if (
    (await page.locator(`${step(1)} button.btn`).count()) &&
    initState !== "done"
  ) {
    const started = Date.now();
    await page.locator(`${step(1)} button.btn`).click();
    await page.waitForSelector(
      `${step(1)}[data-state="done"], ${step(1)}[data-state="error"]`,
      { state: "attached", timeout: 5 * 60 * 1000 },
    );
    results.reloadInitMs = Date.now() - started;
    log(
      `re-initialize after reload took ${(results.reloadInitMs / 1000).toFixed(1)} s`,
    );
  }
  await page
    .waitForFunction(
      () =>
        /^[0-9][0-9,]*$/.test(
          document.querySelector(".try-balance__num")?.textContent ?? "",
        ) && document.querySelector(".try-balance__num").textContent !== "0",
      null,
      { timeout: 60000 },
    )
    .catch(() => {});
  results.balanceAfterReload = await page
    .locator(".try-balance__num")
    .innerText()
    .catch(() => null);
  results.stepStatesAfterReload = await page.evaluate(() =>
    [...document.querySelectorAll("#try .try-step")].map(
      (e) => e.dataset.state,
    ),
  );
  await page.waitForTimeout(1000);
  await shoot(page, "#try", "6b-restored");
  expect(
    results.balanceAfterReload === "1,000",
    `balance after reload ${results.balanceAfterReload}, step states ${results.stepStatesAfterReload}`,
  );
  save();

  // Step 7: provider stop and restart.
  if (pidFile && providerCmd && !argv.includes("--skip-provider-stop")) {
    await page.locator("#live").scrollIntoViewIfNeeded();
    const conn = [];
    const connWatch = setInterval(async () => {
      try {
        const c = await page.evaluate(
          () => document.querySelector(".live-body")?.dataset.conn,
        );
        if (conn[conn.length - 1]?.c !== c) conn.push({ c, at: Date.now() });
      } catch {}
    }, 300);
    const pid = Number(readFileSync(pidFile, "utf8").trim());
    const stopAt = Date.now();
    process.kill(pid, "SIGTERM");
    log(`provider ${pid} stopped`);
    let shotR = false;
    let closedAt = null;
    while (Date.now() - stopAt < 90000) {
      const c = conn[conn.length - 1]?.c;
      if (c === "reconnecting" && !shotR) {
        shotR = true;
        await shoot(page, "#live", "7a-reconnecting");
      }
      if (c === "closed") {
        closedAt = Date.now();
        break;
      }
      await page.waitForTimeout(300);
    }
    results.providerStop = {
      transitions: conn.map((x) => ({ c: x.c, afterMs: x.at - stopAt })),
      closedAfterMs: closedAt ? closedAt - stopAt : null,
    };
    expect(
      closedAt && closedAt - stopAt <= 45000,
      `closed sign after ${closedAt ? closedAt - stopAt : "never"} ms`,
    );
    await page.waitForTimeout(1500);
    await shoot(page, "#live", "7b-closed");
    const child = spawn(
      "/bin/sh",
      ["-c", `${providerCmd} & echo $! > ${pidFile}; wait`],
      { detached: true, stdio: "ignore" },
    );
    child.unref();
    const restartAt = Date.now();
    log("provider restarted");
    let recovered = null;
    while (Date.now() - restartAt < 90000) {
      const c = conn[conn.length - 1]?.c;
      const view = await page.evaluate(
        () =>
          document.querySelector(".live-body")?.dataset.view ??
          document.querySelector(".live-body")?.dataset.conn,
      );
      if (c === "open") {
        recovered = Date.now();
        break;
      }
      await page.waitForTimeout(300);
    }
    clearInterval(connWatch);
    results.providerRestart = {
      recoveredAfterMs: recovered ? recovered - restartAt : null,
      transitions: conn.map((x) => ({ c: x.c, afterStopMs: x.at - stopAt })),
    };
    expect(
      recovered && recovered - restartAt <= 30000,
      `page recovered ${recovered ? recovered - restartAt : "never"} ms after the restart`,
    );
    await page.waitForTimeout(2000);
    await shoot(page, "#live", "7c-recovered");
  }
} catch (e) {
  log("ABORTED:", e.stack ?? e.message);
  results.aborted = String(e.stack ?? e.message);
  failures.push(`aborted: ${e.message}`);
  await page
    .screenshot({ path: `${shots}/${prefix}-aborted.png` })
    .catch(() => {});
} finally {
  save();
  await browser.close();
}

if (failures.length) {
  log(`${failures.length} failure(s):\n- ${failures.join("\n- ")}`);
  process.exit(1);
}
log("all checks passed");

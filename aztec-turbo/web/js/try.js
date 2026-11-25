// "Try it yourself": a floating panel with a guided sequence (wallet, account, token, mint) and the token balance as
// the payoff. It is shown only while the live section is on screen, so the transactions can be watched as they land.
import { createBalanceView } from './try/balance.js';
import { fmtDur, fmtInt, h, reducedMotion } from './shared/dom.js';
import { getLocalStorage } from '../lib/mytxs.js';
import { createDock } from './try/dock.js';
import { hashWithCopy } from './try/dom.js';
import { createJourneyView } from './try/journey.js';
import { createStep } from './try/step.js';

const TX_STAGES = [
  ['simulate', 'Simulate'],
  ['prove', 'Prove'],
  ['send', 'Send'],
  ['mine', 'Mine'],
];
const DOWNLOAD_STAGES = [['download', 'Download']];
const INIT_STAGES = [...DOWNLOAD_STAGES, ['init', 'Start prover']];
const CONNECT_TX_STAGES = [['init', 'Connect'], ...TX_STAGES];
const STEP_COUNT = 4;
const POLL_MS = 2000;
const DEFAULT_MINT = '1000';
const PRUNE_NOTES = {
  account: "The network was pruned before your account's deploy was proven; create it again.",
  token: "The network was pruned before your token's deploy was proven; deploy it again.",
};
const PRUNE_RESETS = { account: ['account', 'token', 'mint'], token: ['token', 'mint'] };

/**
 * @param {HTMLElement} el the <aside id="try"> element.
 * @param {object} ctx { config, source, createWallet, myTxs, claims }
 */
export function mount(el, ctx) {
  const { config, source, createWallet, myTxs } = ctx;
  const mock = config.mode === 'mock';

  let wallet = null;
  let synced = false;
  let account = null;
  let token = null;
  let minted = 0;
  let running = null;
  let restoring = false;
  const errors = {};
  const journeys = [];
  let last = { state: null, meta: null };
  let dock = null;

  const steps = {};

  function journeyFor(hash) {
    const view = createJourneyView(hash);
    journeys.push(view);
    if (last.state) view.update(last.state, last.meta);
    return view.el;
  }

  function resultBlock({ txHash, provingMs, totalMs }, title) {
    return h(
      'div',
      { class: 'try-result' },
      title ? h('p', { class: 'try-result__title label', text: title }) : null,
      h(
        'p',
        { class: 'try-result__time' },
        'Proved in ',
        h('span', { class: 'try-result__num num-label', text: fmtDur(provingMs, { precise: true }) }),
        ' on this device',
        h('span', {
          class: 'try-result__total small muted',
          text: `Total ${fmtDur(totalMs, { precise: true })}, including the network`,
        }),
      ),
      h('div', { class: 'try-result__tx' }, h('span', { class: 'label', text: 'Transaction' }), hashWithCopy(txHash)),
      journeyFor(txHash),
    );
  }

  function refresh() {
    const ready = wallet != null;
    const view = (key, done, prereq, opts = {}) => {
      const status = running === key ? 'running' : errors[key] ? 'error' : done ? 'done' : prereq ? 'ready' : 'waiting';
      const restoringNow = restoring && status === 'running';
      steps[key].setStatus(status, {
        hideControls: done && !opts.repeat && status !== 'error',
        label: restoringNow
          ? 'Restoring your wallet…'
          : status === 'error'
            ? 'Try again'
            : done && opts.repeat
              ? 'Mint again'
              : undefined,
        chip: restoringNow ? 'Restoring' : undefined,
        disabled: running != null || status === 'waiting' || (status === 'done' && !opts.repeat),
      });
    };
    view('init', ready, true);
    view('account', account != null, ready);
    view('token', token != null, account != null);
    view('mint', minted > 0, token != null, { repeat: true });
    steps.mint.el.classList.toggle('has-minted', minted > 0);
    const current = !ready ? 'init' : account == null ? 'account' : token == null ? 'token' : 'mint';
    for (const [key, step] of Object.entries(steps)) step.el.hidden = key !== current;
    balancePanel.sync();
    dock?.setSummary(...summarise());
  }

  function summarise() {
    const failed = Object.keys(errors)[0];
    if (running) return [`${steps[running].title}…`, 'proving'];
    if (failed) return [`${steps[failed].title} failed`, 'failed'];
    if (!wallet) return ['Initialize wallet', 'pending'];
    if (!account) return ['Create account', 'proposed'];
    if (!token) return ['Deploy token', 'proposed'];
    if (balance != null && balance > 0n) return [`${fmtInt(balance)} TRB`, 'proven'];
    return ['Mint some TRB', 'proposed'];
  }

  function fail(key, err) {
    errors[key] = err?.message ?? String(err);
    steps[key].endRun(false);
    steps[key].showError(errors[key]);
    running = null;
    active = null;
    refresh();
  }

  let active = null;
  let activeLabel = null;
  const onProgress = (p) => {
    if (p.txHash && activeLabel) myTxs.add(wallet.networkId, p.txHash, activeLabel);
    active?.progress(p);
  };

  async function run(key, work) {
    if (running) return;
    running = key;
    active = steps[key];
    delete errors[key];
    steps[key].startRun();
    refresh();
    try {
      await work();
    } catch (err) {
      fail(key, err);
      return;
    }
    steps[key].endRun(true);
    running = null;
    active = null;
    refresh();
  }

  async function txStep(key, label, title, call) {
    await run(key, async () => {
      activeLabel = label;
      const result = await call().finally(() => {
        activeLabel = null;
      });
      if (!result) return null;
      myTxs.add(wallet.networkId, result.txHash, label);
      steps[key].addResult(resultBlock(result, title));
      return result;
    });
  }

  const walletFlagKey = `turbo-has-wallet:${mock ? 'mock' : config.nodeUrl}`;
  const hasSavedWallet = () => {
    try {
      return getLocalStorage()?.getItem(walletFlagKey) === '1';
    } catch {
      return false;
    }
  };
  const rememberWallet = () => {
    try {
      getLocalStorage()?.setItem(walletFlagKey, '1');
    } catch {}
  };

  /** Connects the wallet to the node (a no-op if it already is) and adopts its saved account and token. */
  const connectWallet = async () => {
    if (!wallet.connected) await wallet.connect();
    if (synced) return;
    synced = true;
    rememberWallet();
    const saved = wallet.state();
    account = saved.account ?? null;
    token = saved.token ?? null;
    applyPrune(saved.pruned);
    startPolling();
  };

  /** Resets the steps a prune undid (the wallet already dropped the saved addresses) and notes why on the step the panel returns to. */
  function applyPrune(pruned) {
    if (!pruned) return false;
    const saved = wallet.state();
    account = saved.account ?? null;
    token = saved.token ?? null;
    minted = 0;
    lastBlock = null;
    for (const key of PRUNE_RESETS[pruned]) {
      delete errors[key];
      steps[key].clearError();
      steps[key].setResults([]);
    }
    pollNote.hidden = true;
    balancePanel.set(null);
    steps[pruned].showNote(PRUNE_NOTES[pruned]);
    refresh();
    return true;
  }

  /** Asks the wallet whether the node still has its account and token. True when it found a prune and reset the panel. */
  async function checkPruned() {
    try {
      return applyPrune((await wallet.verify()).pruned);
    } catch {
      return false;
    }
  }

  const afterPrune = async err => {
    if (await checkPruned()) return null;
    throw err;
  };

  const restoreOnLoad = hasSavedWallet();

  const initWallet = () =>
    run('init', async () => {
      wallet = await createWallet({ nodeUrl: config.nodeUrl, onProgress });
      if (restoring || wallet.connected) await connectWallet();
    });

  steps.init = createStep({
    n: 1,
    total: STEP_COUNT,
    title: 'Initialize wallet',
    desc: mock
      ? 'Starts the mock wallet. Nothing is downloaded and nothing leaves this page.'
      : 'Downloads the wallet and its prover (tens of MB, cached after the first visit) into this browser. The network is contacted when you create the account.',
    button: 'Initialize wallet',
    stages: mock || restoreOnLoad ? INIT_STAGES : DOWNLOAD_STAGES,
    onClick: () => {
      restoring = false;
      initWallet();
    },
  });

  steps.account = createStep({
    n: 2,
    total: STEP_COUNT,
    title: 'Create account',
    desc: 'Connects to the network, creates a Schnorr account in this browser and deploys it. A sponsored fee payer covers the fee, so you need no funds.',
    button: 'Create account',
    stages: mock ? TX_STAGES : CONNECT_TX_STAGES,
    onClick: () =>
      txStep('account', 'account', null, async () => {
        await connectWallet();
        if (account) return null;
        const result = await wallet.createAccount();
        account = wallet.state().account;
        return result;
      }),
  });

  steps.token = createStep({
    n: 3,
    total: STEP_COUNT,
    title: 'Deploy token',
    desc: 'Deploys Turbo (TRB), a standard token with your account as its admin.',
    button: 'Deploy token',
    stages: TX_STAGES,
    onClick: () =>
      txStep('token', 'token', null, async () => {
        const result = await wallet.deployToken().catch(afterPrune);
        token = wallet.state().token;
        return result;
      }).then(() => token && poll(true)),
  });

  const amountInput = h('input', {
    class: 'try-amount__input num',
    id: 'try-amount',
    type: 'text',
    inputmode: 'numeric',
    autocomplete: 'off',
    value: DEFAULT_MINT,
    maxlength: '12',
    'aria-label': 'Amount of TRB to mint',
  });
  const amountField = h(
    'label',
    { class: 'try-amount', for: 'try-amount' },
    h('span', { class: 'label', text: 'Amount' }),
    amountInput,
    h('span', { class: 'try-amount__unit label', text: 'TRB' }),
  );

  steps.mint = createStep({
    n: 4,
    total: STEP_COUNT,
    title: 'Mint publicly',
    desc: '',
    button: 'Mint publicly',
    stages: TX_STAGES,
    controls: amountField,
    onClick: async () => {
      const text = amountInput.value.trim().replace(/[,_\s]/g, '');
      if (!/^\d{1,12}$/.test(text) || BigInt(text) <= 0n) {
        steps.mint.showError('Enter a whole number of tokens above zero.');
        return;
      }
      const amount = BigInt(text);
      await txStep('mint', 'mint', `Mint ${fmtInt(amount)} TRB`, async () => {
        const result = await wallet.mintPublic(amount).catch(afterPrune);
        if (result) minted += 1;
        return result;
      });
      if (!errors.mint) poll(true);
    },
  });
  amountInput.addEventListener('input', () => {
    if (!errors.mint) steps.mint.clearError();
  });

  const balanceValue = h('span', { class: 'try-balance__num' });
  const balanceView = createBalanceView(balanceValue);
  const delta = h('span', { class: 'try-balance__delta label', 'aria-hidden': 'true' });
  const balanceSub = h('p', { class: 'try-balance__sub small' });
  const pollNote = h('p', { class: 'try-balance__warn small', hidden: true });
  const balanceEl = h(
    'section',
    { class: 'try-balance', 'aria-label': 'Token balance' },
    h(
      'div',
      { class: 'try-balance__row' },
      h('span', { class: 'stat__label', text: 'Your balance' }),
      h(
        'div',
        { class: 'stat stat--tabular try-balance__stat' },
        h('div', { class: 'stat__value' }, balanceValue, h('span', { class: 'stat__unit', text: ' TRB' })),
        delta,
      ),
    ),
    h('span', { class: 'sr-only', 'aria-live': 'polite', role: 'status' }),
    balanceSub,
    pollNote,
  );
  const balanceStat = balanceEl.querySelector('.stat');
  const balanceLive = balanceEl.querySelector('[role="status"]');

  let balance = null;
  const balancePanel = {
    sync() {
      balanceStat.classList.toggle('stat--placeholder', balance == null);
      balanceSub.textContent = !wallet
        ? 'The four steps below start a balance.'
        : !account
          ? 'Create an account, then deploy the token.'
          : !token
            ? 'Deploy the token to start a balance.'
            : balance === 0n
              ? 'Mint some TRB. The balance follows the chain.'
              : '';
      balanceSub.hidden = !balanceSub.textContent;
    },
    set(next) {
      const changed = next !== balance;
      const added = balance != null && next != null && next > balance ? next - balance : null;
      balance = next;
      if (next == null) {
        balanceView.set(null);
      } else {
        balanceView.set(next);
        if (changed && added) flashDelta(added);
        if (changed) balanceLive.textContent = `Balance ${fmtInt(next)} TRB`;
      }
      balancePanel.sync();
      dock?.setSummary(...summarise());
    },
  };

  function flashDelta(amount) {
    delta.textContent = `+${fmtInt(amount)}`;
    if (reducedMotion() || !delta.animate) {
      return;
    }
    delta.animate(
      [
        { opacity: 0, transform: 'translateY(8px)' },
        { opacity: 1, transform: 'translateY(0)', offset: 0.2 },
        { opacity: 1, transform: 'translateY(0)', offset: 0.75 },
        { opacity: 0, transform: 'translateY(-6px)' },
      ],
      { duration: 2600, easing: 'ease-out' },
    );
  }

  let polling = false;
  let rerun = null;
  let lastBlock = null;

  async function poll(force = false) {
    if (!synced) return;
    if (polling) {
      rerun = { force: force || rerun?.force };
      return;
    }
    polling = true;
    try {
      const block = await wallet.blockNumber();
      if (token && (force || block !== lastBlock || balance == null)) {
        const value = await wallet.balance();
        balancePanel.set(value);
      }
      lastBlock = block;
      pollNote.hidden = true;
    } catch (err) {
      if (!(await checkPruned())) {
        pollNote.textContent = err?.message ?? String(err);
        pollNote.hidden = false;
      }
    } finally {
      polling = false;
      if (rerun) {
        const next = rerun;
        rerun = null;
        poll(next.force);
      }
    }
  }

  function startPolling() {
    poll(true);
    setInterval(() => {
      if (!document.hidden) poll();
    }, POLL_MS);
  }

  source.subscribe((state, meta) => {
    last = { state, meta };
    for (const view of journeys) view.update(state, meta);
  });

  dock = createDock(el, {
    title: 'Try it yourself',
    watch: document.getElementById('live'),
    body: [
      balanceEl,
      h('ol', { class: 'try-steps' }, steps.init.el, steps.account.el, steps.token.el, steps.mint.el),
    ],
  });

  refresh();

  if (restoreOnLoad) {
    restoring = true;
    initWallet().finally(() => {
      restoring = false;
      refresh();
    });
  }
}

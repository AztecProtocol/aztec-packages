// "Try it yourself": a guided sequence (wallet, account, token, mint) with the token balance as the payoff.
import { createBalanceView } from './try/balance.js';
import { fmtDur, fmtInt, h, reducedMotion, sectionHead } from './shared/dom.js';
import { getLocalStorage } from '../lib/mytxs.js';
import { hashWithCopy, shorten } from './try/dom.js';
import { createJourneyView } from './try/journey.js';
import { createStep } from './try/step.js';

const TX_STAGES = [
  ['simulate', 'Simulate'],
  ['prove', 'Prove'],
  ['send', 'Send'],
  ['mine', 'Mine'],
];
const INIT_STAGES = [
  ['download', 'Download'],
  ['init', 'Start prover'],
];
const POLL_MS = 2000;
const DEFAULT_MINT = '1000';

/**
 * @param {HTMLElement} el the <section id="try"> element.
 * @param {object} ctx { config, source, createWallet, myTxs, claims }
 */
export function mount(el, ctx) {
  const { config, source, createWallet, myTxs } = ctx;
  const mock = config.mode === 'mock';

  let wallet = null;
  let account = null;
  let token = null;
  let minted = 0;
  let running = null;
  let restoring = false;
  const errors = {};
  const journeys = [];
  let last = { state: null, meta: null };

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
        h('span', { class: 'try-result__total small muted', text: `Total ${fmtDur(totalMs, { precise: true })}, including the network` }),
      ),
      h('div', { class: 'try-result__tx' }, h('span', { class: 'label', text: 'Transaction' }), hashWithCopy(txHash)),
      journeyFor(txHash),
    );
  }

  function restoredNote(text, value) {
    return h('p', { class: 'try-restored small muted' }, `${text} `, h('span', { class: 'mono', text: shorten(value) }));
  }

  function refresh() {
    const ready = wallet != null;
    const view = (key, done, prereq, opts = {}) => {
      const status = running === key ? 'running' : errors[key] ? 'error' : done ? 'done' : prereq ? 'ready' : 'waiting';
      const restoringNow = restoring && status === 'running';
      steps[key].setStatus(status, {
        hideControls: done && !opts.repeat && status !== 'error',
        label: restoringNow ? 'Restoring your wallet…' : status === 'error' ? 'Try again' : done && opts.repeat ? 'Mint again' : undefined,
        chip: restoringNow ? 'Restoring' : undefined,
        disabled: running != null || status === 'waiting' || (status === 'done' && !opts.repeat),
      });
    };
    view('init', ready, true);
    view('account', account != null, ready);
    view('token', token != null, account != null);
    view('mint', minted > 0, token != null, { repeat: true });
    steps.mint.el.classList.toggle('has-minted', minted > 0);
    balancePanel.sync();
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
  const onProgress = (p) => active?.progress(p);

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
      const result = await call();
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

  const initWallet = () =>
    run('init', async () => {
      wallet = await createWallet({ nodeUrl: config.nodeUrl, onProgress });
      rememberWallet();
      const saved = wallet.state();
      account = saved.account ?? null;
      token = saved.token ?? null;
      steps.init.setResults([
        h(
          'dl',
          { class: 'try-facts kv' },
          h('dt', { text: 'Node' }),
          h('dd', { text: nodeLabel }),
          h('dt', { text: 'Rollup' }),
          h('dd', { class: 'mono', text: shorten(wallet.networkId) }),
        ),
      ]);
      if (account) steps.account.setResults([restoredNote('Restored from this browser: account', account)]);
      if (token) steps.token.setResults([restoredNote('Restored from this browser: token at', token)]);
      startPolling();
    });

  steps.init = createStep({
    n: 1,
    title: 'Initialize wallet',
    desc: mock
      ? 'Starts the mock wallet. Nothing is downloaded and nothing leaves this page.'
      : 'Downloads the wallet and its prover (tens of MB, cached after the first visit) and starts it in this browser.',
    button: 'Initialize wallet',
    stages: INIT_STAGES,
    onClick: () => {
      restoring = false;
      initWallet();
    },
  });

  steps.account = createStep({
    n: 2,
    title: 'Create account',
    desc: 'Creates a Schnorr account in this browser and deploys it. A sponsored fee payer covers the fee, so you need no funds.',
    button: 'Create account',
    stages: TX_STAGES,
    onClick: () =>
      txStep('account', 'account', null, async () => {
        const result = await wallet.createAccount();
        account = wallet.state().account;
        return result;
      }),
  });

  steps.token = createStep({
    n: 3,
    title: 'Deploy token',
    desc: 'Deploys Turbo (TRB), a standard token with your account as its admin.',
    button: 'Deploy token',
    stages: TX_STAGES,
    onClick: () =>
      txStep('token', 'token', null, async () => {
        const result = await wallet.deployToken();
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
  const amountField = h('label', { class: 'try-amount', for: 'try-amount' }, h('span', { class: 'label', text: 'Amount' }), amountInput, h('span', { class: 'try-amount__unit label', text: 'TRB' }));

  steps.mint = createStep({
    n: 4,
    title: 'Mint publicly',
    desc: 'Mints tokens to your account’s public balance. You can mint as often as you like.',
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
        const result = await wallet.mintPublic(amount);
        minted += 1;
        return result;
      });
      if (!errors.mint) poll(true);
    },
  });
  amountInput.addEventListener('input', () => {
    if (!errors.mint) steps.mint.clearError();
  });

  const nodeLabel = mock ? 'Mock network (simulated in this page)' : config.nodeUrl;

  const balanceValue = h('span', { class: 'try-balance__num' });
  const balanceView = createBalanceView(balanceValue);
  const delta = h('span', { class: 'try-balance__delta label', 'aria-hidden': 'true' });
  const balanceSub = h('p', { class: 'try-balance__sub small' });
  const kvAccount = h('dd', { class: 'mono' }, '-');
  const kvToken = h('dd', { class: 'mono' }, '-');
  const kvBlock = h('dd', { class: 'num-label' }, '-');
  const pollNote = h('p', { class: 'try-balance__warn small', hidden: true });
  const balanceEl = h(
    'aside',
    { class: 'try-balance panel panel--accent', 'aria-label': 'Token balance' },
    h('span', { class: 'stat__label', text: 'Your balance' }),
    h('div', { class: 'stat stat--tabular try-balance__stat' }, h('div', { class: 'stat__value' }, balanceValue, h('span', { class: 'stat__unit', text: ' TRB' })), delta),
    h('span', { class: 'sr-only', 'aria-live': 'polite', role: 'status' }),
    balanceSub,
    pollNote,
    h('dl', { class: 'kv try-balance__kv' }, h('dt', { text: 'Account' }), kvAccount, h('dt', { text: 'Token' }), kvToken, h('dt', { text: 'Block' }), kvBlock),
  );
  const balanceStat = balanceEl.querySelector('.stat');
  const balanceLive = balanceEl.querySelector('[role="status"]');

  let balance = null;
  const balancePanel = {
    sync() {
      kvAccount.textContent = account ? shorten(account) : '-';
      kvToken.textContent = token ? shorten(token) : '-';
      balanceStat.classList.toggle('stat--placeholder', balance == null);
      balanceSub.textContent = !wallet
        ? 'Initialize the wallet, create an account and deploy the token to start a balance.'
        : !account
          ? 'Create an account, then deploy the token.'
          : !token
            ? 'Deploy the token to start a balance.'
            : balance === 0n
              ? 'Mint some TRB. The balance follows the chain by itself.'
              : 'Read from the node; it updates by itself when a new block arrives.';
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
    if (!wallet) return;
    if (polling) {
      rerun = { force: force || rerun?.force };
      return;
    }
    polling = true;
    try {
      const block = await wallet.blockNumber();
      kvBlock.textContent = fmtInt(block);
      if (token && (force || block !== lastBlock || balance == null)) {
        const value = await wallet.balance();
        balancePanel.set(value);
      }
      lastBlock = block;
      pollNote.hidden = true;
    } catch (err) {
      pollNote.textContent = `Could not read the balance: ${err?.message ?? err}`;
      pollNote.hidden = false;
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

  el.innerHTML = '';
  el.append(
    h(
      'div',
      { class: 'container try' },
      sectionHead({
        index: '02',
        eyebrow: 'Try it yourself',
        title: 'Send a transaction <em>yourself.</em>',
        lede: 'Four steps in your browser: a wallet, an account, a token and a mint. Each transaction is proven on this device. Then watch it land on the network below.',
      }),
      h(
        'div',
        { class: 'try-layout' },
        h(
          'div',
          { class: 'try-main' },
          h('p', { class: 'try-node small' }, h('span', { class: 'dot', 'data-status': 'pending' }), h('span', { class: 'label', text: mock ? 'Network' : 'Node' }), h('span', { class: 'mono', text: nodeLabel })),
          h('ol', { class: 'try-steps' }, steps.init.el, steps.account.el, steps.token.el, steps.mint.el),
        ),
        balanceEl,
      ),
    ),
  );

  refresh();

  if (hasSavedWallet()) {
    restoring = true;
    initWallet().finally(() => {
      restoring = false;
      refresh();
    });
  }
}

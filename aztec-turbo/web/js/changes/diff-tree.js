import { esc } from '../shared/dom.js';
import { diffTree } from '../../lib/diff-tree.js';

const nf = new Intl.NumberFormat('en-US');
const added = (n) => `+${nf.format(n)}`;
const deleted = (n) => `−${nf.format(n)}`;
const net = (n) => (n > 0 ? added(n) : n < 0 ? deleted(-n) : '0');

/** Rows in display order: each node with its depth and, per level, whether a guide line continues past it. */
function flatten(nodes, depth = 0, open = [], out = []) {
  nodes.forEach((node, i) => {
    const last = i === nodes.length - 1;
    out.push({ node, depth, open, last });
    flatten(node.children, depth + 1, depth === 0 ? [] : [...open, !last], out);
  });
  return out;
}

/** The tree lines left of a name: a pipe or a blank per ancestor level, then a tee or an elbow. */
function guide({ depth, open, last }) {
  if (depth === 0) return '';
  const cells = open.map((on) => `<span class="dt-g${on ? ' dt-g--pipe' : ''}"></span>`);
  cells.push(`<span class="dt-g ${last ? 'dt-g--elbow' : 'dt-g--tee'}"></span>`);
  return `<span class="dt-guide" aria-hidden="true">${cells.join('')}</span>`;
}

function name(node) {
  if (node.name === 'other') return '<span class="dt-name dt-name--other">other</span>';
  const parts = node.name.split('/');
  const dir = parts.at(-1) === '';
  const segments = (dir ? parts.slice(0, -1) : parts).map(esc);
  return `<span class="dt-name">${segments.join('<span class="dt-slash">/</span><wbr>')}${
    dir ? '<span class="dt-slash">/</span>' : ''
  }</span>`;
}

const COPY = {
  eyebrow: 'The diff',
  title:
    diffTree.net < 0
      ? `One branch, <em>${Math.round(-diffTree.net / 1000)}k fewer lines.</em>`
      : `One branch, <em>${Math.round(diffTree.net / 1000)}k more lines.</em>`,
  lede:
    `Every line the branch added or deleted across the monorepo, by directory: ${nf.format(diffTree.add)} added and ` +
    `${nf.format(diffTree.del)} deleted. Most of the deletions are the rollup circuits and the AVM circuit; most of ` +
    'the additions are aztec-rs, the Rust that replaces them.',
  note:
    'Counted with git against the base branch, without this page. labs/ counts the diff its patch series makes. ' +
    'Generated files, lockfiles and sample inputs count like any other line.',
};

/** The subsection: the totals, then one row per directory with its lines as bars either side of a shared axis. */
export function diffTreeSection() {
  const rows = flatten(diffTree.children);
  const maxAdd = Math.max(...rows.map((r) => r.node.add));
  const maxDel = Math.max(...rows.map((r) => r.node.del));
  // One scale for both sides: the axis sits where the largest deletion and the largest addition just fit.
  const axis = (100 * maxDel) / (maxDel + maxAdd);
  // --f is the bar's share of its side of the axis; CSS turns it into a width.
  const bar = ({ add, del }) =>
    `<span class="dt-bar" aria-hidden="true">${
      del ? `<span class="dt-bar__del" style="--f: ${(del / maxDel).toFixed(5)}"></span>` : ''
    }${add ? `<span class="dt-bar__add" style="--f: ${(add / maxAdd).toFixed(5)}"></span>` : ''}</span>`;
  const row = (r) => {
    const { node, depth } = r;
    const kind = node.name === 'other' ? ' dt-row--other' : depth === 0 ? ' dt-row--top' : '';
    return `<div class="dt-row${kind}" role="row">
      <span class="dt-dir" role="rowheader">${guide(r)}${name(node)}</span>
      ${bar(node)}
      <span class="dt-num dt-num--add" role="cell">${added(node.add)}</span>
      <span class="dt-num dt-num--del" role="cell">${deleted(node.del)}</span>
      <span class="dt-num dt-num--net" role="cell">${net(node.net)}</span>
    </div>`;
  };

  const section = document.createElement('div');
  section.className = 'difftree';
  section.setAttribute('role', 'region');
  section.setAttribute('aria-labelledby', 'difftree-title');
  section.style.setProperty('--axis', `${axis.toFixed(3)}%`);
  section.innerHTML = `
    <header class="cost-head">
      <p class="eyebrow">${esc(COPY.eyebrow)}</p>
      <h3 class="cost-title" id="difftree-title">${COPY.title}</h3>
      <p class="cost-lede">${esc(COPY.lede)}</p>
    </header>
    <dl class="difftree__stats">
      <div class="stat stat--sm stat--tabular">
        <dt class="stat__label"><span class="dt-swatch dt-swatch--add"></span>Added</dt>
        <dd class="stat__value">${added(diffTree.add)}</dd>
      </div>
      <div class="stat stat--sm stat--tabular">
        <dt class="stat__label"><span class="dt-swatch dt-swatch--del"></span>Deleted</dt>
        <dd class="stat__value">${deleted(diffTree.del)}</dd>
      </div>
      <div class="stat stat--sm stat--tabular difftree__net">
        <dt class="stat__label">Net</dt>
        <dd class="stat__value">${net(diffTree.net)}</dd>
      </div>
    </dl>
    <div class="dt-table panel" role="table" aria-label="Lines added, deleted and net, by directory">
      <div class="dt-row dt-row--head" role="row">
        <span class="dt-dir" role="columnheader">Directory</span>
        <span aria-hidden="true"></span>
        <span class="dt-num dt-num--add" role="columnheader"><span class="dt-swatch dt-swatch--add"></span>Added</span>
        <span class="dt-num dt-num--del" role="columnheader"><span class="dt-swatch dt-swatch--del"></span>Deleted</span>
        <span class="dt-num dt-num--net" role="columnheader">Net</span>
      </div>
      ${rows.map(row).join('')}
    </div>
    <p class="cost-note">${esc(COPY.note)}</p>`;
  return section;
}

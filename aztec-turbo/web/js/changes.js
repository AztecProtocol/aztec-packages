/**
 * "What had to change?" content. Edit this array: one object per item, a title and two or three sentences.
 * Remove `placeholder: true` from an item once it has real text.
 */
const CHANGES = [
  { title: 'To be written', text: 'One line on what changed and why it had to.', placeholder: true },
  { title: 'To be written', text: 'One line on what changed and why it had to.', placeholder: true },
  { title: 'To be written', text: 'One line on what changed and why it had to.', placeholder: true },
  { title: 'To be written', text: 'One line on what changed and why it had to.', placeholder: true },
  { title: 'To be written', text: 'One line on what changed and why it had to.', placeholder: true },
  { title: 'To be written', text: 'One line on what changed and why it had to.', placeholder: true },
];

import { esc, sectionHead } from './shared/dom.js';

const INTRO = 'The list below is a draft outline. Each entry gets a title and a few sentences.';

/**
 * @param {HTMLElement} el the <section id="changes"> element.
 * @param {object} ctx { config, source, createWallet, myTxs, claims }
 */
export function mount(el, ctx) {
  const items = CHANGES.map(
    (item) => `
      <li class="change${item.placeholder ? ' is-placeholder' : ''}">
        <h3 class="change__title h3">${esc(item.title)}</h3>
        <p class="change__text">${esc(item.text)}</p>
        ${item.placeholder ? '<span class="chip chip--pending change__tag">placeholder</span>' : ''}
      </li>`,
  ).join('');

  el.innerHTML = `
    <div class="container changes">
      ${sectionHead({ index: '04', eyebrow: 'What had to change?', title: 'What had to <em>change.</em>', lede: INTRO }).outerHTML}
      <ul class="changes__list">${items}</ul>
    </div>`;
}

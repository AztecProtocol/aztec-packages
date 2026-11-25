# Aztec Turbo design system

`tokens.css` holds everything the sections share. Section stylesheets (`hero.css`, `try.css`, `live.css`, `how.css`, `changes.css`) add only what is specific to their section and should build on these classes and tokens instead of redefining colours, fonts or radii. Every component is shown, on paper and on ink, in `styleguide.html` (open it from the dev server, not linked from the page).

The brand fonts and logo live in `web/fonts/` and `web/img/`; `web/fetch-fonts.sh` downloads or refreshes them from aztec.network.

## How a section mounts

`app.js` calls `mount(el, ctx)` with the `<section>` element, which already carries its band class (`band`, `band band--ink` for `#live`, ...). The section renders its own `<div class="container">` inside, so it can go full-bleed (a gradient, a canvas) where it wants to.

## Tokens

All are CSS custom properties on `:root`.

- **Brand colours** (names as on aztec.network): `--paper-2` (page), `--paper`, `--surface` (cards), `--ink`, `--ink-soft`, `--black` (dark band), `--green` (lime fill), `--green-light`, `--accent` (lime that reads as text on paper; hover `--accent-hover`), `--periwinkle`, `--sky`, `--stone`, `--stone-strong`, `--line`, `--line-strong`, tints `--tint-coral`, `--tint-plum`, `--tint-sky`, `--tint-accent`. Two additions for the live view: `--amber`, `--coral`.
- **Gradients:** `--gradient` (lime to sky), `--gradient-periwinkle`, `--gradient-paper`.
- **Roles** (use these in components so they work on both bands; `.band--ink` and `.on-ink` re-scope them): `--bg`, `--fg`, `--fg-soft`, `--fg-faint`, `--panel-bg`, `--panel-bg-2`, `--hair`, `--hair-strong`, `--em` (colour of the italic accent), `--link`, `--focus`.
- **Status colours**, each in three parts: `--st-<status>` (solid: dots, bars, fills), `--st-<status>-soft` (chip fill), `--st-<status>-ink` (text on the soft fill). Statuses: `pending`, `proposed`, `checkpointed`, `proving`, `proven`, `verified`, `failed`, `pruned`, and `yours` (periwinkle, for the viewer's own transactions). `proven` and `verified` are lime and the same on purpose. Ladder: pending (dashed, stone) then proposed (sky) then checkpointed (pale lime) then proven (solid lime).
- **Type:** `--font-serif` (Arizona Serif Light; Georgia fallback), `--font-sans` (Oracle Medium; system sans), `--font-label` (Oracle Triple Medium; system mono), `--font-mono` (system mono). Sizes `--fs-2xs`, `--fs-xs`, `--fs-sm`, `--fs-base`, `--fs-lg`, `--fs-h3`, `--fs-h2`, `--fs-h1`, `--fs-stat-xl`, `--fs-stat`, `--fs-stat-sm` (fluid, they work at 390 px).
- **Space:** `--s-1` 4, `--s-2` 8, `--s-3` 12, `--s-4` 16, `--s-5` 24, `--s-6` 32, `--s-7` 48, `--s-8` 64, `--s-9` 96, `--s-10` 128 px; `--gutter` (16 px up to 48 px), `--container` (1240 px content width).
- **Layout:** `--topbar-h` (56 px, the sticky top bar's height; anchors and sticky elements offset by it).
- **Radii:** `--r-s` 7 px (controls, chips), `--r-m` 14 px (panels).
- **Motion:** `--dur-fast` 140 ms, `--dur` 280 ms, `--dur-slow` 640 ms, `--dur-roll` 900 ms (counters), `--dur-sweep` 1400 ms (proof sweeps); easings `--ease-out`, `--ease-in-out`, `--ease-drop` (small overshoot, for blocks dropping in), `--ease-linear` (bars that track real time). Under `prefers-reduced-motion` the durations become 1 ms, all CSS animations stop, and `--motion-scale` is 0. Web Animations code must check it: `getComputedStyle(document.documentElement).getPropertyValue('--motion-scale') === '0'` means skip the animation and set the end state.

## Type decisions

- Headlines: Arizona Serif Light. Put the accent word in `<em>` inside a headline class: it turns italic and takes `--em` (olive on paper, lime on ink).
- Body, buttons, UI text: Oracle Medium (the only weight; `font-synthesis: none` stops fake bold, so do not use `<b>` for emphasis in text, use colour or `.stat__vs b`).
- Big numerals: Arizona Serif Light, proportional lining figures (the tabular set is too loose at 100 px). Use `.stat--tabular` or `.num-serif` when digits change in place and must not shift.
- Labels, chips, badges, anything that ticks (slot clocks, counters): Oracle Triple Medium, which is near-monospaced, uppercase for labels. `.num-label` for a live number in this face.
- Hashes and code: system mono.

## Classes

Layout
- The `hidden` attribute always wins (`[hidden]{display:none !important}` in tokens.css), so sections do not need their own overrides.
- `.container`: max width with the side gutter. `.band`: a full-width section band (vertical padding, `--bg`/`--fg`). Variants `.band--ink` (the dark band), `.band--tint`, `.band--gradient`, `.band--gradient-periwinkle`, `.band--gradient-paper`, `.band--tight` (less padding). Consecutive plain bands get a hairline between them.
- `.stack` (vertical rhythm; `--stack` sets the gap), `.grid-12`, `.rule` / `.rule--strong` (hairlines), `.sr-only`.
- `.on-ink`: put on any element inside a light band to re-scope it to the ink roles.

Type
- `.display`, `.h1`, `.h2`, `.h3`: serif headlines; `em` inside is the italic accent. `.section-title` equals `.h2`.
- `.lede` (intro paragraph), `.body`, `.small`, `.muted`, `.faint`, `.label` (uppercase Oracle Triple), `.mono`, `.link`.
- `.num` (tabular figures), `.num-serif` (serif tabular), `.num-label` (Oracle Triple tabular).
- `.eyebrow`: label with a lime diamond. `.eyebrow--plain` drops the diamond.

Section header (every section starts with one; `sectionHead()` in `web/js/shared/dom.js` builds it)
```html
<header class="section-head">
  <p class="eyebrow section-head__eyebrow"><span class="section-head__index">02</span>&nbsp; Try it yourself</p>
  <div class="section-head__body">
    <h2 class="section-title">Send a transaction <em>yourself.</em></h2>
    <p class="section-lede">One or two sentences.</p>
  </div>
</header>
```
The eyebrow sits in a narrow left column under a hairline from 880 px, and stacks above the headline on phones.

Buttons: `.btn` plus `.btn--primary` (lime), `.btn--secondary` (outline), `.btn--ink` (ink on paper, paper on ink); `.btn--sm`, `.btn--block`. Busy: add `.is-busy` and `aria-busy="true"` (a diamond spins, clicks are ignored; keep the label). Disabled: the `disabled` attribute or `.is-disabled`. `<span class="btn__arrow">&rarr;</span>` nudges on hover.

Chips and badges
- `.chip` with one of `.chip--pending|proposed|checkpointed|proving|proven|verified|failed|pruned|yours`, or the same as `data-status="<status>"` on any element (that sets `--st`, `--st-soft`, `--st-ink` for its children: use it to colour a row, a block or a bar from one attribute). `.chip--lg` is bigger. `proving` pulses; `pruned` is hatched and struck through; `pending` is dashed.
- `.dot`: a small status dot (colour from `--st`, so put `data-status` on it).
- `.badge` (quiet tag), `.badge--lime`, `.badge--warn`. `.you-tag`: the small "you" label that goes next to the viewer's own transactions everywhere they appear.

Panels: `.panel` (14 px, hairline) with `.panel--quiet`, `.panel--flat` (a hairline on top, no box), `.panel--accent|sky|plum|coral|gradient` (tints; translucent on ink), `.panel--yours` (periwinkle edge). Inside: `.panel__head` (title row) and `.panel__title` (serif, `em` accent).

Numerals
```html
<div class="stat">
  <span class="stat__label">Checkpoint finality</span>
  <div class="stat__value">72<span class="stat__unit">s</span></div>
  <p class="stat__vs">against <b>about 40 min</b> on v6</p>
  <p class="stat__sub">Emulated as 72 s epochs in the live demo.</p>
</div>
```
Sizes `.stat--xl`, default, `.stat--sm`; `.stat--tabular` (digits that change in place); `.stat--mono` (Oracle Triple, for clocks); `.stat--placeholder` (dimmed, for a number that is not measured yet).

Hashes (`hashEl()` in `web/js/shared/dom.js` builds this): `<span class="hash"><span class="hash__head">0x7ab3...full hash minus the last 6</span><span class="hash__tail">c91e04</span></span>`. The head truncates with an ellipsis when the box is narrow and the tail always shows; give the parent a width. `.hash--clip` is a single-element variant that clips at the end. `.hash--yours` highlights the viewer's own hash.

Other: `.kv` (a `dl` of label and right-aligned value rows), `.bar` + `.bar__fill` (progress; set `--value` from 0 to 1 and `--st` or `.bar--lime` for the colour), `.spinner`, `.section-error` (what `app.js` shows when a section fails), `.topbar*` (the shell's top bar).

## Dark band

`.band--ink` uses `--black` with paper text and `#fff9f280` for soft text, lime for `em` and links, translucent panels, and re-tuned status colours so every chip keeps its contrast. Components need no extra classes: write them with the role tokens (`--fg`, `--hair`, `--panel-bg`, `--st-*`) and they follow.

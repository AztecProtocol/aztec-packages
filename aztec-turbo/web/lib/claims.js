/**
 * The five headline claims. Every number on the page's claim cards comes from here; change them here.
 * Each claim: { id, label, number, unit, comparison: { number, unit, label } | null, subtitle, placeholder }.
 * `number` is a string, already formatted. `placeholder: true` means the number is not measured yet.
 */
export const claims = [
  {
    // AZTEC_TURBO_PLAN.md, Where the numbers come from: "v6's gas to finalize" (32 slots x 72 s = 38.4 min).
    id: 'finality',
    label: 'Checkpoint-level finality',
    number: '72',
    unit: 's',
    comparison: { number: '≈ 40', unit: 'min', label: 'on v6' },
    subtitle: 'Emulated as 72 s epochs in the live demo.',
    placeholder: false,
  },
  {
    // AZTEC_TURBO_PLAN.md, Where the numbers come from: "v6's gas to finalize" (median of the first
    // submission of 10 full epochs, 2.33M to 2.77M) and "Turbo's gas to finalize" (about 814K: a measured
    // mock-verifier submission plus the real verifier's execution and calldata).
    id: 'gas',
    label: 'L1 gas to finalize',
    number: '≈ 0.8M',
    unit: 'gas',
    comparison: { number: '≈ 2.6M', unit: 'gas', label: 'on v6' },
    subtitle: 'About 3× cheaper.',
    placeholder: false,
  },
  {
    // AZTEC_TURBO_PLAN.md, Where the numbers come from: "Turbo's proving cost" ($1.39/h, RunPod list price
    // 2026-11-22, one RTX 5090 per epoch) and "v6 proving at 1 TPS" (25 machines x $1.40/h = $35/h).
    id: 'proving',
    label: 'Proving cost at 1 TPS',
    number: '$1.39',
    unit: '/h',
    comparison: { number: '$35', unit: '/h', label: 'on v6' },
    subtitle: '1× RTX 5090 against 25 32-CPU machines. About 25× cheaper.',
    placeholder: false,
  },
  {
    // AZTEC_TURBO_PLAN.md, Headline claims, item 4: the protocol is written in Rust, so there are no rollup
    // circuits and no AVM constraints. A statement, not a measurement.
    id: 'rust',
    label: 'The protocol',
    number: 'Rust',
    unit: '',
    comparison: null,
    subtitle: 'No more rollup circuits, no more AVM constraints.',
    placeholder: false,
  },
  {
    // AZTEC_TURBO_PLAN.md, Headline claims, item 5: client-side proving is unchanged, or faster for some
    // cases. The wallet section shows each viewer's measured proving time.
    id: 'client',
    label: 'Client-side speed',
    number: '1×',
    unit: '',
    comparison: null,
    subtitle: 'Unchanged, or faster for some cases.',
    placeholder: false,
  },
];

export default claims;

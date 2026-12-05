#!/usr/bin/env python3
"""Generates class_v2_corpus.json: units and the verdict leanVM-bake's encoding-v2 `validate_ref.validate_unit` gives
each ('ok' or the refused rule), for `tests/class_v2_corpus.rs`.

Usage: python3 -I class_v2_corpus.py <dir> > class_v2_corpus.json
where <dir> holds validate_ref.py and encode_ref.py of leanVM-bake r4-merkle-t253 df5d5a506e (docs/vm-rev4/), e.g.
  git -C <leanvm-bake> show df5d5a506e:docs/vm-rev4/validate_ref.py > <dir>/validate_ref.py   (and encode_ref.py)

Sections, every unit's verdict computed by validate_ref:
  refusals  validate_ref.refusal_cases() (its rule asserted equal to the computed one)
  selfcheck validate_ref.cases(): the accepted units, the refusals, every single-byte change of UNIT_A to 1 and 0x80
  tamper    aztec_rollup/cv4_tamper.py's byte edits (encoding v1, the only negative generator at df5d5a506e), applied
            to the v2 UNIT_A: v1 pcs 0..8 and KECCAK (10) are v2's; v1 SHA256 (9) edits land on ALU_ADDC (9), v1
            EC_DSM (11) edits on ALU_ROTR (11), v1 END (12) edits on END (13). Claim-only cases (no byte change) are
            accepted bytes.
  random    seeded random mutations (multi-byte, words, opcode/mode/kind swaps, splices, lengths) of UNIT_A, UNIT_B
            and random v2 instructions.
A unit of UNIT_A's or UNIT_B's length is given as "base" ("A" or "B") and its differing bytes [[offset, value], ...]
("diff"), any other as "hex".
"""
import hashlib
import json
import os
import random
import sys

REF = os.path.abspath(sys.argv[1])
sys.path.insert(0, REF)
import encode_ref as E  # noqa: E402
import validate_ref as V  # noqa: E402

A = E.encode_unit(E.UNIT_A)
B = E.encode_unit(E._unit_b(100))


def verdict(code):
    try:
        V.validate_unit(code)
        return 'ok'
    except V.Refused as r:
        return r.rule


def entry(code, **extra):
    v = verdict(code)
    base = {len(A): ('A', A), len(B): ('B', B)}.get(len(code))
    if base:
        out = {'base': base[0], 'diff': [[i, code[i]] for i in range(len(code)) if code[i] != base[1][i]]}
    else:
        out = {'hex': code.hex()}
    out['verdict'] = v
    out.update(extra)
    return out


def tamper_cases():
    """cv4_tamper.cases' byte edits (names kept), on the v2 UNIT_A."""
    ins = [bytearray(A[32 * i:32 * i + 32]) for i in range(len(E.UNIT_A))]
    SET, MUL, DEREF, BLK, MM, CALL, EFF, LOG, ENQ, SHA, KEC, ECD, END = 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 13
    g8 = lambda v: v.to_bytes(8, 'little')  # noqa: E731

    def s(at, v):
        return lambda b: b.__setitem__(at, v)

    def k13(b):
        b[1], b[9] = 13, 116
    edits = [
        ("opcode ALU_AND (12), claimed MUL", MUL, s(0, 12)),
        ("opcode KECCAK (5) on MUL bytes, claimed MUL", MUL, s(0, 5)),
        ("opcode DOT (8), claimed MUL", MUL, s(0, 8)),
        ("opcode ALU_ADD (10), claimed MUL", MUL, s(0, 10)),
        ("opcode 19, claimed EFF", EFF, s(0, 19)),
        ("SET bytes, claimed XOR", SET, lambda b: None),
        ("DEREF mode 3, claimed DEREF Fp", DEREF, s(1, 3)),
        ("MUL mode 1", MUL, s(1, 1)),
        ("MULMOD mode 2", MM, s(1, 2)),
        ("CALL mode 2", CALL, s(1, 2)),
        ("EFF EMIT_NOTE_HASH mode 1", EFF, s(1, 1)),
        ("EFF ENQUEUE_PUBLIC mode 4", ENQ, s(1, 4)),
        ("cell byte 128 (MUL a)", MUL, s(2, 128)),
        ("cell byte 200 (BLAKE3 m1)", BLK, s(4, 200)),
        ("cell byte 128 (EMIT_LOG ptr)", LOG, s(4, 128)),
        ("run byte 127 (BLAKE3 cv)", BLK, s(2, 127)),
        ("run byte 127 (BLAKE3 out)", BLK, s(8, 127)),
        ("run byte 127 (MULMOD p)", MM, s(5, 127)),
        ("run byte 127 (END returns)", END, s(3, 127)),
        ("run byte 127 (EMIT_NOTE_HASH inner)", EFF, s(3, 127)),
        ("run byte 127 (ENQUEUE_PUBLIC calldata)", ENQ, s(5, 127)),
        ("EFF kind byte 15, claimed SLH_VERIFY", EFF, s(2, 15)),
        ("EFF kind 16 (reserved), claimed EC_DSM", ECD, s(2, 16)),
        ("EC_DSM curve mode 3", ECD, s(1, 3)),
        ("EC_DSM zero slot s7 nonzero", ECD, s(5, 1)),
        ("EC_DSM cell 128 (in ptr)", ECD, s(3, 128)),
        ("SHA256 mode 1", SHA, s(1, 1)),
        ("run byte 127 (SHA256 h)", SHA, s(2, 127)),
        ("run byte 127 (SHA256 out)", SHA, s(7, 127)),
        ("KECCAK mode 8 (out_all w/o out_two)", KEC, s(1, 8)),
        ("KECCAK mode 16", KEC, s(1, 16)),
        ("KECCAK 4-run byte 125 (tail)", KEC, s(6, 125)),
        ("KECCAK 4-run byte 127 (cap)", KEC, s(8, 127)),
        ("KECCAK out 127 under out_two", KEC, s(9, 127)),
        ("KECCAK out 116 under out_all (13 cells)", KEC, k13),
        ("KECCAK flag byte (a9)", KEC, s(10, 1)),
        ("EFF kind 16, claimed EMIT_NOTE_HASH", EFF, s(2, 16)),
        ("EFF kind byte 3, claimed EMIT_NOTE_HASH", EFF, s(2, 3)),
        ("EMIT_LOG len 17", LOG, lambda b: b.__setitem__(slice(16, 24), g8(E.g_pow(17)))),
        ("EMIT_LOG len 0 (I0 = 1)", LOG, lambda b: b.__setitem__(slice(16, 24), g8(1))),
        ("EMIT_LOG I0 = 3 (not a g-power)", LOG, lambda b: b.__setitem__(slice(16, 24), g8(3))),
        ("EMIT_LOG a2 (its K slot) nonzero", LOG, s(3, 1)),
        ("I0 nonzero (EMIT_NOTE_HASH)", EFF, s(16, 1)),
        ("I1 nonzero (EMIT_LOG)", LOG, s(24, 1)),
        ("unused byte (MUL a4)", MUL, s(5, 1)),
        ("unused byte (SET a2, its k slot)", SET, s(3, 1)),
        ("unused byte (EMIT_NOTE_HASH a3)", EFF, s(4, 1)),
        ("flag byte (DEREF a4)", DEREF, s(5, 1)),
        ("flag byte (ENQUEUE_PUBLIC a5)", ENQ, s(6, 1)),
        ("reserved byte 14", MUL, s(14, 1)),
        ("reserved byte 15", SET, s(15, 0x80)),
        ("I0 nonzero (MUL)", MUL, s(16, 1)),
        ("I1 nonzero (DEREF)", DEREF, s(31, 1)),
        ("DEREF I0 = 3 (not a g-power)", DEREF, lambda b: b.__setitem__(slice(16, 24), g8(3))),
        ("DEREF I0 = g^65536", DEREF, lambda b: b.__setitem__(slice(16, 24), g8(E.g_pow(65536)))),
        ("tail: last instruction MUL", END, lambda b: b.__setitem__(slice(0, 32), ins[MUL])),
        ("tail: last instruction KECCAK", END, lambda b: b.__setitem__(slice(0, 32), ins[KEC])),
        ("tail: last instruction EFF", END, lambda b: b.__setitem__(slice(0, 32), ins[EFF])),
    ]
    for name, i, edit in edits:
        x = [bytearray(y) for y in ins]
        edit(x[i])
        yield name, i, b''.join(bytes(y) for y in x)


# ---------------------------------------------------------------------------------------------------------------
rng = random.Random(0xC1A55_2)
EFF_KINDS = sorted(E.EFF_KIND)
CELLS = [0, 1, 2, 63, 64, 100, 112, 114, 115, 116, 117, 120, 123, 124, 125, 126, 127, 128, 129, 200, 255]


def rand_cell(lim):
    if rng.random() < 0.3:
        return rng.choice([c for c in CELLS if c <= lim] or [0])
    return rng.randrange(0, lim + 1)


def rand_instr():
    """A random valid v2 instruction (EFF cells within the 2-cell R5 bound)."""
    name = rng.choice(E.UNIT_OPS)
    kind = rng.choice(EFF_KINDS) if name == 'EFF' else None
    kinds, modes = E.layout(name, kind)
    mode = rng.choice(sorted(modes))
    ops = []
    for k in kinds:
        if k.startswith('f') or k == 'z':
            continue
        if k == 'kind':
            ops.append(kind)
        elif k in E.RUN or k == 'cout':
            run = 2 if name == 'EFF' else E.run_of(k, mode)
            ops.append(rand_cell(E.FRAME_CAP - run))
        elif k in ('k0', 'k1'):
            ops.append(rng.choice([0, 1, rng.getrandbits(64), rng.getrandbits(8)]))
        elif k == 'g2':
            ops.append(rng.choice([0, 1, 65535, rng.randrange(1 << 16)]))
    return E.encode_instr(name, mode, ops)


def rand_tail():
    return rng.choice([E.encode_instr('END', 0, [rand_cell(126), rand_cell(126)]),
                       E.encode_instr('JUMP', 1, [rand_cell(127), rand_cell(127), rand_cell(127)])])


def rand_word():
    return rng.choice([0, 1, 2, 3, E.g_pow(rng.randrange(1 << 16)), E.g_pow(65535), E.g_pow(65536),
                       E.g_pow(rng.randrange(1 << 16, 1 << 20)), E.g_pow(17), rng.getrandbits(64), 1 << 63])


def mutate(code, n):
    b = bytearray(code)
    ni = len(b) // 32
    for _ in range(n):
        i = rng.randrange(ni)
        at = 32 * i
        r = rng.random()
        if r < 0.30:      # any byte, any value
            b[at + rng.randrange(32)] = rng.choice([0, 1, 2, 0x80, 0xff, rng.randrange(256)])
        elif r < 0.42:    # opcode
            b[at] = rng.choice([rng.randrange(31), rng.randrange(256), 8, 9, 28, 29, 30, 31])
        elif r < 0.54:    # mode
            b[at + 1] = rng.choice([0, 1, 2, 3, 4, 5, 7, 8, 12, 13, 15, 16, rng.randrange(256)])
        elif r < 0.62:    # EFF kind byte / an operand byte at a boundary
            b[at + 2] = rng.choice([0, 5, 9, 13, 14, 15, 16, 17, 18, 19, rng.randrange(256)])
        elif r < 0.72:
            b[at + rng.randrange(2, 14)] = rng.choice(CELLS)
        elif r < 0.82:    # a K word
            w = rng.choice([16, 24])
            b[at + w:at + w + 8] = rand_word().to_bytes(8, 'little')
        elif r < 0.92:    # replace the instruction with a random valid one
            b[at:at + 32] = rand_instr()
        else:             # reserved / flag bytes
            b[at + rng.choice([14, 15, 10, 11, 12, 13])] = rng.choice([1, 0x80])
    return bytes(b)


def rand_unit():
    r = rng.random()
    if r < 0.45:
        return mutate(A, rng.choice([1, 1, 1, 2, 2, 3, 4]))
    if r < 0.50:
        return mutate(B, rng.choice([1, 2]))
    n = rng.randrange(0, 4)
    code = b''.join(rand_instr() for _ in range(n)) + rand_tail()
    if r < 0.62:
        return code                               # (mostly) valid short units
    if r < 0.70:
        return b''.join(rand_instr() for _ in range(n + 1))   # tail: anything
    if r < 0.75:                                  # lengths
        cut = rng.choice([0, 1, 16, 31, 33, len(code) - 1, len(code) + 16])
        return (code + bytes(64))[:cut]
    return mutate(code, rng.choice([1, 1, 2, 3]))


def main():
    out = {'source': 'leanVM-bake r4-merkle-t253 df5d5a506e docs/vm-rev4/validate_ref.py over encode_ref.py '
                     '(encoding v2, VALIDATOR_VERSION 4); aztec_rollup/cv4_tamper.py edits; generated by '
                     'class_v2_corpus.py (python3 -I)',
           'validate_ref_sha256': hashlib.sha256(open(os.path.join(REF, 'validate_ref.py'), 'rb').read()).hexdigest(),
           'encode_ref_sha256': hashlib.sha256(open(os.path.join(REF, 'encode_ref.py'), 'rb').read()).hexdigest(),
           'enc_version': E.ENC_VERSION, 'validator_version': E.VALIDATOR_VERSION,
           'opset_bytes': E.opset_bytes().hex(), 'abiv': E.abiv().hex(),
           'unit_a': A.hex(), 'unit_a_decoded': [list(x) for x in E.UNIT_A], 'unit_b': B.hex()}
    V.selfcheck()
    refusals = []
    for rule, code in V.refusal_cases():
        e = entry(code)
        assert e['verdict'] == rule, (rule, e)
        refusals.append(e)
    out['refusals'] = refusals
    sc = []
    for want, code in V.cases():
        e = entry(code)
        assert want is None or e['verdict'] == want, (want, e)
        sc.append(e)
    out['selfcheck'] = sc
    out['tamper'] = [entry(code, name=name, pc=pc) for name, pc, code in tamper_cases()]
    out['random'] = [entry(rand_unit()) for _ in range(8000)]
    tally = {}
    for sec in ('refusals', 'selfcheck', 'tamper', 'random'):
        t = {}
        for e in out[sec]:
            t[e['verdict']] = t.get(e['verdict'], 0) + 1
        tally[sec] = dict(sorted(t.items()))
    out['tally'] = tally
    print(json.dumps(tally), file=sys.stderr)
    json.dump(out, sys.stdout, separators=(',', ':'))
    sys.stdout.write('\n')


if __name__ == '__main__':
    main()

"""Smallest v6 prover fleet that keeps up with 1 TPS, all-public txs, with the proof tree's dependencies.

Jobs and seconds on one 16-core prover (user's screenshot, 2026-11-25; TX_MERGE assumed = BLOCK_MERGE).
Greedy list scheduling: a free prover takes the ready job of the oldest epoch, deepest tree level first.
The smallest fleet must meet every epoch's deadline (end of the next epoch) with a backlog that does not grow.
Run: python3 v6_fleet.py (about a minute). Result on 2026-11-25: 49 provers (25 machines) when checkpoints
are proven as they arrive, as v6's prover node does; 55 (28 machines) if proving starts at the epoch's end.
"""
import heapq, itertools, sys

T = dict(vm=7.34, chonk=7.94, base=25.7, txm=7.35, broot=7.47, bmerge=7.35, parity=0.62,
         croot=47.8, cmerge=9.14, root=46.9)
SLOT, CK_PER_EPOCH, BLOCKS, TX_PER_BLOCK = 72, 32, 12, 6
EPOCH = SLOT * CK_PER_EPOCH
L1_DELAY = 24          # a checkpoint reaches the prover node about two L1 slots after its slot ends
SUBMIT_MARGIN = 60     # time to send the proof and get it mined before the deadline


class Job:
    __slots__ = ("kind", "level", "epoch", "deps", "parent", "release", "done")

    def __init__(self, kind, level, epoch):
        self.kind, self.level, self.epoch = kind, level, epoch
        self.deps, self.parent, self.release, self.done = 0, None, 0.0, None


def link(children, parent):
    for c in children:
        c.parent = parent
    parent.deps += len(children)


def tree(leaves, merge_kind, root_kind, level, epoch, jobs, extra=()):
    """Pairs leaves level by level until two remain; the root takes those two (n leaves -> n-2 merges)."""
    cur = list(leaves)
    lv = level
    while len(cur) > 2:
        nxt = []
        for i in range(0, len(cur) - 1, 2):
            m = Job(merge_kind, lv, epoch)
            link(cur[i:i + 2], m)
            jobs.append(m)
            nxt.append(m)
        if len(cur) % 2:
            nxt.append(cur[-1])
        cur, lv = nxt, lv + 1
    r = Job(root_kind, lv + 1, epoch)
    link(cur + list(extra), r)
    jobs.append(r)
    return r


def build(n_epochs, batch):
    jobs, roots = [], []
    for e in range(n_epochs):
        croots = []
        for c in range(CK_PER_EPOCH):
            if batch:
                rel = (e + 1) * EPOCH
            else:
                rel = e * EPOCH + (c + 1) * SLOT + L1_DELAY
            broots = []
            for b in range(BLOCKS):
                bases = []
                for t in range(TX_PER_BLOCK):
                    vm, ch, base = Job("vm", 0, e), Job("chonk", 0, e), Job("base", 1, e)
                    vm.release = ch.release = rel
                    link([vm, ch], base)
                    jobs += [vm, ch, base]
                    bases.append(base)
                broots.append(tree(bases, "txm", "broot", 2, e, jobs))
            parity = Job("parity", 0, e)
            parity.release = rel
            jobs.append(parity)
            croots.append(tree(broots, "bmerge", "croot", 6, e, jobs, extra=[parity]))
        roots.append(tree(croots, "cmerge", "root", 12, e, jobs))
    return jobs, roots


def run(P, n_epochs, batch):
    jobs, roots = build(n_epochs, batch)
    seq = itertools.count()
    ready, pending = [], []
    for j in jobs:
        if j.deps == 0:
            heapq.heappush(pending, (j.release, next(seq), j))
    free, busy, now, work = P, [], 0.0, 0.0

    def make_ready(t):
        while pending and pending[0][0] <= t:
            _, _, j = heapq.heappop(pending)
            heapq.heappush(ready, (j.epoch, -j.level, next(seq), j))

    while pending or ready or busy:
        make_ready(now)
        while free and ready:
            _, _, _, j = heapq.heappop(ready)
            free -= 1
            work += T[j.kind]
            heapq.heappush(busy, (now + T[j.kind], next(seq), j))
        nxt = busy[0][0] if busy else None
        if pending and (nxt is None or pending[0][0] < nxt):
            now = pending[0][0]
            continue
        if nxt is None:
            break
        now, _, j = heapq.heappop(busy)
        free += 1
        j.done = now
        p = j.parent
        if p is not None:
            p.deps -= 1
            if p.deps == 0:
                p.release = now
                heapq.heappush(pending, (now, next(seq), p))
    late = []
    for e, r in enumerate(roots):
        deadline = (e + 2) * EPOCH - SUBMIT_MARGIN
        late.append(r.done - deadline)
    return late, work, roots


def min_fleet(batch, n_epochs=12):
    for P in range(30, 400):
        late, work, roots = run(P, n_epochs, batch)
        stable = late[-1] - late[-2] <= 1.0
        if max(late) <= 0 and stable:
            return P, late, work, roots
    return None


if __name__ == "__main__":
    for batch in (False, True):
        P, late, work, roots = min_fleet(batch)
        per_epoch = work / len(roots)
        util = per_epoch / (P * EPOCH)
        name = "batch at epoch end" if batch else "checkpoints proven as they arrive (v6)"
        print(f"{name}: min provers {P} -> machines {-(-P // 2)}; work/epoch {per_epoch:,.0f} s; "
              f"utilization {util:.0%}; slack per epoch {[round(-x) for x in late]} s")
        for e, r in enumerate(roots):
            print(f"   epoch {e}: root done {r.done - (e + 1) * EPOCH:,.0f} s after the epoch ended")

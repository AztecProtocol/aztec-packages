"""Compares what PROOFMAN_DEBUG_CHALLENGES=1 logs per basic proof in two ZisK runs of the same
input: python3 diff_roots.py <log A> <log B>.

Stage-1 roots depend only on each instance's witness: instances whose stage-1 roots differ were
built differently. When every stage-1 root is equal, both runs drew the same challenges, so the
later roots and the airgroup values are comparable too, and the first instances to differ there
are where the runs part."""
import re
import sys

ANSI = re.compile(r"\x1b\[[0-9;]*m")
LINE = re.compile(r"Instance (\d+) \[(\d+):(\d+)\]: (root stage (\w+)|airgroup values): \[([0-9, ]*)\]")


def load(path):
    out = {}
    for line in open(path, errors="replace"):
        m = LINE.search(ANSI.sub("", line))
        if m:
            what = f"stage {m.group(5)}" if m.group(5) else "airgroup values"
            out[(int(m.group(1)), what)] = ((int(m.group(2)), int(m.group(3))), m.group(6))
    return out


def compare(a, b, what):
    """The instances logged under `what` in either run, those that differ by air, and those
    logged in one run only."""
    keys = {k for k in a.keys() | b.keys() if k[1] == what}
    differ = sorted(k[0] for k in keys if k in a and k in b and a[k][1] != b[k][1])
    only = sorted(k[0] for k in keys if (k in a) != (k in b))
    by_air = {}
    for i in differ:
        by_air.setdefault(a[(i, what)][0], []).append(i)
    return len(keys), by_air, only


def report(a, b, what, indent=""):
    n, by_air, only = compare(a, b, what)
    print(f"{indent}{what}: {n} instances, {sum(len(v) for v in by_air.values())} differ")
    for air, ids in sorted(by_air.items()):
        print(f"{indent}  air {air[0]}:{air[1]}: {len(ids)} instance(s): {ids[:20]}")
    if only:
        print(f"{indent}  logged in one run only: {only[:20]}")
    return not by_air and not only


def full_report(a, b, indent=""):
    if not a or not b:
        print(f"{indent}no per-instance values in {'A' if not a else 'B'} (PROOFMAN_DEBUG_CHALLENGES=1?)")
        return
    if report(a, b, "stage 1", indent):
        print(f"{indent}every stage-1 root is equal: the same challenges, so the later stages are comparable")
        for what in sorted({k[1] for k in a.keys() | b.keys()} - {"stage 1"}):
            report(a, b, what, indent)


if __name__ == "__main__":
    full_report(load(sys.argv[1]), load(sys.argv[2]))

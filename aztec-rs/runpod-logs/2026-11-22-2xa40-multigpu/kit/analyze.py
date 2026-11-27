"""Summarises a multi-GPU diagnosis pulled by `pod.sh pull`: python3 analyze.py <logs>.

Prints tier 1's peer-access lines, then a line per run of the queue (result, ZisK's proof time,
the failure, the peer copies the shim logged), then each two-GPU run's per-instance values against
the one-GPU run's (diff_roots.py)."""
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import diff_roots  # noqa: E402

ANSI = re.compile(r"\x1b\[[0-9;]*m")
COPY = re.compile(r"\[cuda-shim\] ([0-9.]+) (cuMemcpyPeer\w*) (\d+) bytes gpu (-?\d+) -> gpu (-?\d+)")
FAILURES = ("Failed assert", "does not match expected accumulated challenge", "Error generating", "panicked")

logs = sys.argv[1]
tier1 = os.path.join(logs, "multigpu-tier1.txt")
if os.path.exists(tier1):
    print("== tier 1")
    for line in open(tier1, errors="replace"):
        if re.search(r"GPU[0-9]|cudaDeviceCanAccessPeer|gpu \d -> gpu \d|cuda-shim|Legend|OK|NS|CNS|TNS", line):
            print("  " + line.rstrip())

runs = []
listing = os.path.join(logs, "multigpu-runs.txt")
if not os.path.exists(listing):
    sys.exit(f"no {listing}")
for line in open(listing):
    parts = line.split()
    if len(parts) >= 2:
        runs.append((parts[0], os.path.join(logs, "runs", parts[1]), " ".join(parts[2:])))

print("\n== runs")
for name, d, settings in runs:
    log = os.path.join(d, "log")
    if not os.path.exists(log):
        print(f"{name}: no log at {d}")
        continue
    text = ANSI.sub("", open(log, errors="replace").read())
    status = re.findall(r"^exit status: (\d+)", text, re.M)
    proof = re.findall(r"Proof Time: ([0-9.]+)", text)
    failure = next((f for f in FAILURES if f in text), "")
    copies = [m.groups() for m in COPY.finditer(text)]
    moved = sum(int(c[2]) for c in copies) / 2**20
    directions = sorted({f"{c[3]}->{c[4]}" for c in copies})
    shim = "shim active" if "[cuda-shim] active" in text else ""
    result = "ok" if status and status[-1] == "0" else f"FAILED ({status[-1] if status else '?'})"
    if name.startswith("t4-"):
        result = "see log"
        failure = "; ".join(sorted({line.strip()[:120] for line in text.splitlines()
                                    if re.search(r"constraint", line, re.I) and re.search(r"fail|error", line, re.I)}))[:300]
    print(f"{name:26} {result:12} proof {proof[-1] if proof else '-':>8} s  {failure:45}"
          f" copies {len(copies)} ({moved:.0f} MB, {' '.join(directions) or '-'}) {shim}  [{settings}]")

reference = next((d for name, d, _ in runs if name == "t2-gpu0"), None)
if reference:
    ref = diff_roots.load(os.path.join(reference, "log"))
    for name, d, _ in runs:
        if name == "t2-gpu0" or name.startswith("t4-") or not os.path.exists(os.path.join(d, "log")):
            continue
        print(f"\n== {name} against t2-gpu0")
        diff_roots.full_report(ref, diff_roots.load(os.path.join(d, "log")), "  ")

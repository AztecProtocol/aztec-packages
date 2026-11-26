#!/usr/bin/env python3
"""The branch's diff as a directory tree of added, deleted and net lines, for "What had to change?".

Usage:
  scripts/diff-tree.py                          # ASCII tree of the current branch against origin/next
  scripts/diff-tree.py --js web/lib/diff-tree.js  # write the page's data module
  scripts/diff-tree.py --json | --write-tsv f | --tsv f | --base <commit> | --min 0.0075

What is counted:
- `git diff --numstat --no-renames <merge base with origin/next> HEAD`, without aztec-turbo/ (the page itself) and
  without labs-patches/*.patch: labs' changes count as the diff the applied patch series makes inside labs/
  (the recorded gitlink to the last series commit), paths prefixed labs/. Binary files count as 0 lines.
- EXCLUDE drops code the prototype does not use (SP1, the ZisK STARK verifier and its recursion programs).

How the tree is drawn:
- A directory or file is shown when its churn (added + deleted) is at least --min of the whole diff's churn. The
  rest of a directory's content is one "other" line, so every node's numbers are the sum of its lines.
- A directory whose content is one shown subdirectory plus less than the threshold is printed as one path (a/b/c)
  when that path is expanded or in COLLAPSE. Its numbers are the inner directory's; what the outer directories hold
  besides it goes into the parent's "other". A leaf reached otherwise keeps its own name and numbers.
- --depth caps how many levels are expanded below a top-level directory; DEPTH sets the levels expanded below a
  given path. A merged path counts as one level. COLLAPSE paths are one line, without children.
- REWRITES regroup paths before counting, e.g. every rollup-* crate into one "rollup-*" entry.
"""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

DEPTH = {'aztec-rs': 1, 'aztec-rs/crates': 1}
COLLAPSE = {
    'noir-projects/fnd/noir-protocol-circuits/crates',
    'barretenberg/cpp/src/barretenberg/vm2',
    'labs/yarn-project/prover-client/src',
    'l1-contracts',
}
EXCLUDE = [
    re.compile(r'sp1', re.IGNORECASE),
    re.compile(r'^aztec-rs/crates/zisk-stark-verifier/'),
    re.compile(r'^aztec-rs/zisk/program/src/bin/zisk-final(-compressed)?\.rs$'),
    re.compile(r'^aztec-rs/input-builders/zisk-final-input-builder/'),
    re.compile(r'^aztec-rs/testdata/zisk-recursion/'),
]
REWRITES = [
    (re.compile(r'^(noir-projects/fnd/noir-protocol-circuits/crates)/rollup-[^/]+/'), r'\1/rollup-*/'),
]
LABS_MARKER = 'labs-patches: use-local rewrite (never exported)'
ROOT = Path(__file__).resolve().parents[2]


def git(*args, cwd=ROOT):
    return subprocess.run(['git', *args], cwd=cwd, check=True, capture_output=True, text=True).stdout


def collect(base):
    """numstat lines (added, deleted, path) and a description of where they come from."""
    base = base or git('merge-base', 'HEAD', 'origin/next').strip()
    head = git('rev-parse', 'HEAD').strip()
    outer = git('diff', '--numstat', '--no-renames', base, head, '--', '.', ':(exclude)aztec-turbo',
                ':(exclude)labs-patches/*.patch')
    gitlink = git('ls-tree', 'HEAD', 'labs').split()[2]
    series = [line.split('\t', 1) for line in git('log', '--format=%H\t%s', f'{gitlink}..HEAD', cwd=ROOT / 'labs')
              .splitlines()]
    labs_end = next((sha for sha, subject in series if subject != LABS_MARKER), gitlink)
    labs = git('diff', '--numstat', '--no-renames', gitlink, labs_end, cwd=ROOT / 'labs')
    lines = outer.splitlines() + ['\t'.join(l.split('\t')[:2] + ['labs/' + l.split('\t')[2]]) for l in labs.splitlines()]
    return lines, {'base': base, 'head': head, 'labsBase': gitlink, 'labsEnd': labs_end}


def parse(lines):
    rows, excluded = [], [0, 0, 0]
    for line in lines:
        if line.startswith('#') or not line.strip():
            continue
        a, d, p = line.rstrip('\n').split('\t')
        a, d = 0 if a == '-' else int(a), 0 if d == '-' else int(d)
        if any(x.search(p) for x in EXCLUDE):
            excluded[0] += a
            excluded[1] += d
            excluded[2] += 1
            continue
        for pattern, repl in REWRITES:
            p = pattern.sub(repl, p)
        rows.append((a, d, p))
    return rows, excluded


class Node:
    def __init__(self, name, path, is_dir=True):
        self.name, self.path, self.is_dir = name, path, is_dir
        self.add = self.dele = self.files = 0
        self.kids = {}

    @property
    def churn(self):
        return self.add + self.dele


def build(rows):
    root = Node('total', '')
    for a, d, p in rows:
        parts = p.split('/')
        node = root
        for i, part in enumerate([None] + parts):
            if part is not None:
                path = f'{node.path}/{part}' if node.path else part
                node = node.kids.setdefault(part, Node(part, path, is_dir=i < len(parts)))
            node.add += a
            node.dele += d
            node.files += 1
    return root


def entry(name, add, dele, files, children=()):
    return {'name': name, 'add': add, 'del': dele, 'net': add - dele, 'files': files, 'children': list(children)}


def display(node, budget, min_churn):
    """The node as an entry; children is empty for a leaf."""
    budget = DEPTH.get(node.path, budget)
    shown = lambda n: sorted((k for k in n.kids.values() if k.churn >= min_churn), key=lambda k: -k.churn)
    label, cur = node.name, node
    while cur.is_dir and cur.path not in COLLAPSE:
        kids = shown(cur)
        if len(kids) == 1 and kids[0].is_dir and cur.churn - kids[0].churn < min_churn:
            cur = kids[0]
            label += '/' + cur.name
            budget = DEPTH.get(cur.path, budget)
        else:
            break
    kids = [] if cur.path in COLLAPSE or budget <= 0 or not cur.is_dir else shown(cur)
    if len(kids) == 1 and cur.churn - kids[0].churn < min_churn:
        kids = []
    suffix = '/' if cur.is_dir else ''
    if not kids:
        if cur.path in COLLAPSE:
            return entry(label + suffix, cur.add, cur.dele, cur.files)
        return entry(node.name + ('/' if node.is_dir else ''), node.add, node.dele, node.files)
    children = [display(k, budget - 1, min_churn) for k in kids]
    return entry(label + suffix, cur.add, cur.dele, cur.files, children + rest(cur, children))


def rest(node, children):
    add = node.add - sum(c['add'] for c in children)
    dele = node.dele - sum(c['del'] for c in children)
    files = node.files - sum(c['files'] for c in children)
    return [entry('other', add, dele, files)] if add or dele else []


def tree(root, min_frac, depth):
    min_churn = min_frac * root.churn
    top = sorted((k for k in root.kids.values() if k.churn >= min_churn), key=lambda k: -k.churn)
    children = [display(k, depth, min_churn) for k in top]
    return entry('total', root.add, root.dele, root.files, children + rest(root, children))


def ascii_lines(node, prefix='', connector='', out=None):
    out = [] if out is None else out
    out.append((prefix + connector + node['name'], node['add'], node['del'], node['net']))
    kids = node['children']
    child_prefix = prefix + ('   ' if connector.startswith('└') else '│  ' if connector else '')
    for i, k in enumerate(kids):
        ascii_lines(k, child_prefix, '└─ ' if i == len(kids) - 1 else '├─ ', out)
    return out


JS_HEADER = """// Generated by aztec-turbo/scripts/diff-tree.py --js; do not edit by hand, rerun the script.
// Lines added and deleted from {base} (the merge base with next) to {head}, by directory. Without
// aztec-turbo/; labs/ is the diff of the labs-patches series ({labsBase}..{labsEnd}); SP1 code and the
// unused ZisK STARK verifier are left out. Each node: {{ name, add, del, net, files, children }}.
"""


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument('--tsv', help='read numstat lines from this file instead of git')
    ap.add_argument('--write-tsv', help='also write the collected numstat lines here')
    ap.add_argument('--base', help='base commit (default: the merge base of HEAD and origin/next)')
    ap.add_argument('--min', type=float, default=0.0075, help='minimum churn as a fraction of the total')
    ap.add_argument('--depth', type=int, default=4)
    ap.add_argument('--json', action='store_true')
    ap.add_argument('--js', help='write the tree as an ES module exporting `diffTree`')
    args = ap.parse_args()

    if args.tsv:
        lines, source = Path(args.tsv).read_text().splitlines(), {'base': '?', 'head': '?', 'labsBase': '?',
                                                                   'labsEnd': '?'}
    else:
        lines, source = collect(args.base)
    if args.write_tsv:
        Path(args.write_tsv).write_text('# added\tdeleted\tpath\n' + '\n'.join(lines) + '\n')
    rows, excluded = parse(lines)
    t = tree(build(rows), args.min, args.depth)

    if args.js:
        short = {k: v[:10] for k, v in source.items()}
        Path(args.js).write_text(JS_HEADER.format(**short) + 'export const diffTree = ' + json.dumps(t, indent=2)
                                 + ';\n')
        return
    if args.json:
        json.dump({**t, 'excluded': dict(zip(('add', 'del', 'files'), excluded)), 'source': source}, sys.stdout,
                  indent=1)
        print()
        return
    lines = ascii_lines(t)
    width = max(len(l) for l, *_ in lines)
    print(f'{"".ljust(width)}  {"added":>9}  {"deleted":>9}  {"net":>9}')
    for l, a, d, n in lines:
        print(f'{l.ljust(width)}  {"+" + format(a, ","):>9}  {"-" + format(d, ","):>9}  {format(n, "+,"):>9}')
    print(f'\nexcluded ({excluded[2]} files): +{excluded[0]:,} -{excluded[1]:,}')


if __name__ == '__main__':
    main()

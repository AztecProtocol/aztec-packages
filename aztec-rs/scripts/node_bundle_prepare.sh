#!/usr/bin/env bash
# Gathers on the dev host everything the two pods run, from a built tree, into one directory (and a tarball
# of it when asked). The same bundle goes to both pods.
#
#   node_bundle_prepare.sh [-o <dir>] [--tar]
#
#   -o <dir>   the bundle directory (default aztec-rs/target/node-bundle)
#   --tar      also write <dir>.tar.gz, compressed with pigz when it is installed and with gzip otherwise
#
# The layout is
#
#   tree/      the repository's runtime paths: labs/yarn-project (the files labs' release image ships, read from
#              labs/release-image/Dockerfile.dockerignore, and its node_modules), the targets of the portal links in
#              yarn-project/node_modules (barretenberg/ts, native-packages, l1-contracts, noir, ...) and the
#              node_modules directories above them. The relative symlinks between them are kept, so the layout
#              resolves the same as the dev tree does.
#   bin/       as real files: node, anvil, forge, cast, bb, noir-execute, aztec-epoch-builder, and the wrapper
#              aztec (and aztec-wallet, the CLI wallet), which runs the node CLI from tree/ with the environment the release image sets (bb and
#              noir-execute paths, UV_THREADPOOL_SIZE, tcmalloc when installed) and PROVER_NODE_EPOCH_BUILDER_BIN
#              pointing into the bundle, when not already set
#   scripts/   a copy of aztec-rs/scripts/pod/ (the pod scripts locate the bundle as the parent of their scripts/)
#   turbo/     the demo page's telemetry provider, aztec-turbo/telemetry (without its tests) and the web/lib modules it
#              imports, which pod_a.sh start runs
#   vk/chonk-epoch-default.vk.json
#              the VK file of the epoch program's ELF, which pod A's real L1 verifier is deployed with. It is the
#              file zisk_runpod_prepare.sh ships as elf/chonk-epoch-default.vk.json: the same ELF (zisk.sh's default
#              build of chonk-epoch with fat LTO, rebuilt when stale) and the same derivation and cache
#              (runpod_vk_file, target/zisk-work/vk-cache-by-elf), so both bundles from one commit agree
#   MANIFEST   the root and labs commits (and whether they are dirty), the epoch program's key and its ELF's sha256,
#              labs' fnd-hashes, the sha256 of each binary, the node and anvil versions, and the sizes
#
# The bundle carries no epoch program, only its VK file: nothing on the node side runs it. The agent spawns the epoch
# prover script of the zisk-runpod bundle (EPOCH_PROVE_BIN_PATH, see pod_b.sh). Deriving the VK file needs ZisK on the
# dev host (cargo-zisk-dev); a cached one costs nothing, a new ELF about 4 minutes to build and its ROM setup.
#
# What it does: checks that the tree is built (labs' yarn-project compiled in the use-local state, bb and
# noir-execute built, anvil, forge and cast installed); builds the epoch builder (cargo, incremental) while it
# stages the tree, every directory in a job of its own, with rsync -a --delete; copies the binaries and the pod
# scripts; writes MANIFEST; and checks the result: no broken or absolute symlink,
# each portal link resolves to a real path inside the bundle, each portal target finds its dependencies inside the
# bundle, and `bin/aztec --version` and `bin/aztec-wallet --version` run.
#
# Rerunning it with nothing changed takes seconds (rsync finds nothing to transfer). After editing the pod scripts,
# the bundle's copy is refreshed with
#
#   rsync -a --delete aztec-rs/scripts/pod/ <dir>/scripts/
#
# The bundle goes to a pod, compressed on the wire, with
#
#   rsync -az --delete <dir>/ <pod>:<dir on the pod>/
#
# The environment variable NODE_BUNDLE_JOBS (default 8) caps the number of jobs that run at once.
# labs-aztec-toolchain/bin/{bb,noir-execute}, which the dockerignore lists, are symlinks into the dev tree. The
# bundle has them in bin/ instead, and the wrapper points BB_BINARY_PATH and NOIR_EXECUTE_BINARY_PATH there.
set -euo pipefail

root=$(git rev-parse --show-toplevel)
here="$root/aztec-rs"
labs="$root/labs"
yp="$labs/yarn-project"
out="$here/target/node-bundle"
tar_it=0
max_jobs=${NODE_BUNDLE_JOBS:-8}

while [ $# -gt 0 ]; do
  case $1 in
    -o) out=$2; shift 2 ;;
    --tar) tar_it=1; shift ;;
    *) echo "usage: $0 [-o <dir>] [--tar]" >&2; exit 1 ;;
  esac
done
out=$(realpath -m "$out")
work="$out.work"
start=$(date +%s)

fail() { echo "node_bundle_prepare: $*" >&2; exit 1; }

source "$here/scripts/runpod_lib.sh"
export PATH=$HOME/.zisk/bin:$PATH

# 1. Preconditions.
command -v cargo-zisk-dev >/dev/null ||
  fail "cargo-zisk-dev is not installed (ZisK, aztec-rs/scripts/ziskup.sh): the epoch program's VK file needs it"
[ -L "$yp/node_modules/@aztec-foundation/bb.js" ] ||
  fail "labs is not in the use-local state: $yp/node_modules/@aztec-foundation/bb.js is not a symlink (make labs-use-local, then build yarn-project)"
workspaces=$(cd "$yp" && node -e 'for (const w of require("./package.json").workspaces) console.log(w)')
for w in $workspaces; do
  # docs and scripts compile nothing.
  case $w in docs | scripts) continue ;; esac
  [ -d "$yp/$w/dest" ] || fail "$yp/$w/dest does not exist (build labs' yarn-project: compile_all in labs/yarn-project)"
done
bb=$root/barretenberg/cpp/build/bin/bb
noir_execute=$root/noir/noir-repo/target/release/noir-execute
[ -x "$bb" ] || fail "$bb does not exist (make bb-cpp-native)"
[ -x "$noir_execute" ] || fail "$noir_execute does not exist (make noir)"
for tool in anvil forge cast node rsync; do
  command -v "$tool" >/dev/null || fail "$tool is not on the PATH"
done
[ -f "$labs/release-image/Dockerfile.dockerignore" ] || fail "labs/release-image/Dockerfile.dockerignore does not exist"

mkdir -p "$out" "$work/ok" "$work/log"
rm -f "$work"/ok/* "$work"/log/*

jobs_pids=()
jobs_names=()
# job <name> <command...>: runs the command in the background (at most $max_jobs at a time) with its output in
# $work/log/<name>.log, and marks $work/ok/<name> when it succeeded.
job() {
  local name=$1
  shift
  while [ "$(jobs -rp | wc -l)" -ge "$max_jobs" ]; do sleep 0.2; done
  (
    set -e
    "$@"
    touch "$work/ok/$name"
  ) >"$work/log/$name.log" 2>&1 &
  jobs_pids+=($!)
  jobs_names+=("$name")
}
wait_jobs() {
  local bad=0 i
  for i in "${!jobs_pids[@]}"; do
    wait "${jobs_pids[$i]}" || true
    if [ ! -f "$work/ok/${jobs_names[$i]}" ]; then
      echo "node_bundle_prepare: job ${jobs_names[$i]} failed; its log, $work/log/${jobs_names[$i]}.log:" >&2
      tail -n 25 "$work/log/${jobs_names[$i]}.log" >&2
      bad=1
    fi
  done
  [ "$bad" -eq 0 ] || exit 1
}

# 2. What this script owns: the epoch builder.
build_builder() { (cd "$here" && cargo build --quiet --release --locked -p aztec-epoch-service); }
job build-builder build_builder

# The epoch program's VK file.
epoch_vk() {
  local elf
  "$here/scripts/zisk.sh" build --program chonk-epoch
  elf=$("$here/scripts/zisk.sh" elf --program chonk-epoch)
  [ "$(basename "$elf")" = chonk-epoch-default.elf ] || fail "zisk.sh names the epoch program's ELF $elf, not chonk-epoch-default.elf"
  mkdir -p "$out/vk"
  runpod_vk_file "$here/target/release/aztec-zisk" "$elf" "$out/vk/chonk-epoch-default.vk.json" "$here/target/zisk-work"
  echo "$(sha256sum <"$elf" | cut -c1-64) $(jq -r .programVK "$out/vk/chonk-epoch-default.vk.json")" >"$work/epoch-vk"
}
job epoch-vk epoch_vk

# 3. The tree.
stage() { # stage <name> <src dir, with a trailing slash> <dest dir> [rsync options...]
  local name=$1 src=$2 dest=$3
  shift 3
  mkdir -p "$dest"
  LC_ALL=C rsync -a --delete --stats "$@" "$src" "$dest/"
}

# The dockerignore's `!/path` lines are the yarn-project runtime files: each becomes an include of the path (and of
# everything under it when it is a directory) after includes of its ancestors, and everything else is excluded.
filter=$work/yarn-project.filter
awk '
  /^!\// {
    p = substr($0, 2)
    if (p ~ /^\/labs-aztec-toolchain\/bin\//) next
    isdir = (p ~ /\/$/)
    sub(/\/$/, "", p)
    n = split(p, parts, "/")
    acc = ""
    for (i = 2; i < n; i++) { acc = acc "/" parts[i]; print "+ " acc "/" }
    print isdir ? "+ " p "/***" : "+ " p
  }
' "$labs/release-image/Dockerfile.dockerignore" | sort -u >"$filter"
[ -s "$filter" ] || fail "no runtime files found in the dockerignore"
{
  echo "+ /yarn-project/node_modules/***"
  echo "+ /yarn-project/*/node_modules/***"
  cat "$filter"
  echo "- *"
} >"$filter.full"

stage_labs() { stage labs "$labs/" "$out/tree/labs" --filter="merge $filter.full" --delete-excluded --prune-empty-dirs; }
job stage-labs stage_labs

# The portal targets: the out-of-tree symlinks in yarn-project/node_modules and in the workspaces' own node_modules
# (depth 2), without the ones inside another target.
portals=$work/portals.tsv
: >"$portals"
while IFS= read -r link; do
  target=$(realpath "$link")
  case $target in
    "$yp"/*) continue ;;
    "$root"/*) printf '%s\t%s\n' "${link#"$yp"/}" "${target#"$root"/}" >>"$portals" ;;
    *) fail "$link points outside the tree: $target" ;;
  esac
done < <(find "$yp/node_modules" "$yp"/*/node_modules -mindepth 1 -maxdepth 2 -type l | sort)
[ -s "$portals" ] || fail "no portal links in $yp/node_modules"
cut -f2 "$portals" | sort -u | awk '{ for (i = 0; i < n; i++) if (index($0 "/", kept[i] "/") == 1) next; kept[n++] = $0; print }' >"$work/targets"

while IFS= read -r rel; do
  [ -d "$root/$rel" ] || fail "portal target $root/$rel does not exist"
  job "target-${rel//\//_}" stage target "$root/$rel/" "$out/tree/$rel"
done <"$work/targets"

# The node_modules directories in the ancestors of the targets, up to the repository root.
while IFS= read -r rel; do
  d=$(dirname "$rel")
  while [ "$d" != . ]; do
    echo "$d"
    d=$(dirname "$d")
  done
  echo .
done <"$work/targets" | sort -u | while IFS= read -r d; do
  if [ -d "$root/$d/node_modules" ]; then echo "$d"; fi
done >"$work/ancestors"
while IFS= read -r d; do
  job "nm-${d//\//_}" stage nm "$root/$d/node_modules/" "$(realpath -m "$out/tree/$d/node_modules")"
done <"$work/ancestors"

wait_jobs

# 4. Binaries and the wrapper.
mkdir -p "$out/bin" "$out/scripts"
node_bin=$(command -v node)
declare -A bins=(
  [node]=$node_bin
  [anvil]=$(command -v anvil)
  [forge]=$(command -v forge)
  [cast]=$(command -v cast)
  [bb]=$bb
  [noir-execute]=$noir_execute
  [aztec-epoch-builder]=$here/target/release/aztec-epoch-builder
)
for name in "${!bins[@]}"; do
  [ -x "${bins[$name]}" ] || fail "${bins[$name]} does not exist"
  rsync -aL "${bins[$name]}" "$out/bin/$name"
done

wrapper=$work/aztec
cat >"$wrapper" <<'EOF'
#!/usr/bin/env bash
# Runs the aztec CLI of this bundle: tree/labs/yarn-project/aztec with the bundle's node, and the environment of
# labs' release image. PROVER_NODE_EPOCH_BUILDER_BIN defaults to the bundle's file.
set -euo pipefail
bundle=$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")/.." && pwd)
work=${AZTEC_BUNDLE_WORK:-${TMPDIR:-/tmp}/aztec-bundle-$(id -u)}
export PATH="$bundle/bin:$PATH"
export FOUNDRY_DISABLE_NIGHTLY_WARNING=1
export UV_THREADPOOL_SIZE=${UV_THREADPOOL_SIZE:-8}
export BB_BINARY_PATH=${BB_BINARY_PATH:-$bundle/bin/bb}
export BB_WORKING_DIRECTORY=${BB_WORKING_DIRECTORY:-$work/bb}
export NOIR_EXECUTE_BINARY_PATH=${NOIR_EXECUTE_BINARY_PATH:-$bundle/bin/noir-execute}
export NOIR_EXECUTE_WORKING_DIRECTORY=${NOIR_EXECUTE_WORKING_DIRECTORY:-$work/noir-execute}
export PROVER_NODE_EPOCH_BUILDER_BIN=${PROVER_NODE_EPOCH_BUILDER_BIN:-$bundle/bin/aztec-epoch-builder}
mkdir -p "$BB_WORKING_DIRECTORY" "$NOIR_EXECUTE_WORKING_DIRECTORY"
if [ -z "${LD_PRELOAD:-}" ] && ldconfig -p 2>/dev/null | grep -q 'libtcmalloc_minimal.so.4'; then
  export LD_PRELOAD=libtcmalloc_minimal.so.4
fi
exec "$bundle/bin/node" --no-warnings "$bundle/tree/labs/yarn-project/aztec/dest/bin/index.js" "$@"
EOF
chmod +x "$wrapper"
rsync -a "$wrapper" "$out/bin/aztec"

wallet_wrapper=$work/aztec-wallet
sed -e '2,3c\
# Runs the CLI wallet of this bundle: tree/labs/yarn-project/cli-wallet with the bundle'"'"'s node, and the same environment\
# as bin/aztec (BB_BINARY_PATH for the native client prover).' \
  -e 's#aztec/dest/bin/index.js#cli-wallet/dest/bin/index.js#' "$wrapper" >"$wallet_wrapper"
chmod +x "$wallet_wrapper"
rsync -a "$wallet_wrapper" "$out/bin/aztec-wallet"

# 5. The pod scripts.
if [ -d "$here/scripts/pod" ]; then
  rsync -a --delete "$here/scripts/pod/" "$out/scripts/"
else
  echo "node_bundle_prepare: $here/scripts/pod does not exist yet; scripts/ is empty" >&2
fi

mkdir -p "$out/turbo/web"
rsync -a --delete --exclude /test/ "$root/aztec-turbo/telemetry/" "$out/turbo/telemetry/"
rsync -a --delete "$root/aztec-turbo/web/lib/" "$out/turbo/web/lib/"

# 6. MANIFEST.
dirty() { # dirty <git dir> [pathspec...]: "dirty" when tracked files differ from HEAD
  local dir=$1
  shift
  if [ -n "$(git -C "$dir" status --porcelain --untracked-files=no -- "$@" 2>/dev/null)" ]; then echo dirty; else echo clean; fi
}
size() { du -sb "$@" 2>/dev/null | awk '{ s += $1 } END { printf "%d", s }'; }
mb() { awk -v b="$1" 'BEGIN { printf "%.0f MB", b / 1000000 }'; }
nm_dirs=$(find "$out/tree/labs/yarn-project" -maxdepth 2 -name node_modules -prune)
portal_dirs=$(while IFS= read -r rel; do echo "$out/tree/$rel"; done <"$work/targets")
anc_dirs=$(while IFS= read -r d; do realpath -m "$out/tree/$d/node_modules"; done <"$work/ancestors")
sz_nm=$(size $nm_dirs)
sz_labs=$(size "$out/tree/labs")
sz_files=$((sz_labs - sz_nm))
sz_portal=$(size $portal_dirs)
sz_anc=$(size $anc_dirs)
sz_bin=$(size "$out/bin")
sz_total=$(size "$out/tree" "$out/bin" "$out/scripts")
{
  echo "bundle: $out"
  echo "created: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  echo "root commit: $(git -C "$root" rev-parse HEAD) $(dirty "$root" . ':!labs')"
  echo "labs commit: $(git -C "$labs" rev-parse HEAD) $(dirty "$labs")"
  read -r elf_sha program_vk <"$work/epoch-vk"
  echo "epoch program: vk/chonk-epoch-default.vk.json, programVK $program_vk, of the ELF with sha256 $elf_sha"
  echo "node: $("$out/bin/node" --version)"
  echo "anvil: $("$out/bin/anvil" --version | head -n 1)"
  echo "forge: $("$out/bin/forge" --version | head -n 1)"
  if [ -f "$labs/labs-aztec-toolchain/fnd-hashes" ]; then
    sed 's/^/fnd-hashes: /' "$labs/labs-aztec-toolchain/fnd-hashes"
  else
    echo "fnd-hashes: missing"
  fi
  (cd "$out" && sha256sum bin/* | sed 's/^/sha256: /')
  echo "size, yarn-project files: $(mb "$sz_files")"
  echo "size, yarn-project node_modules: $(mb "$sz_nm")"
  echo "size, portal targets: $(mb "$sz_portal")"
  echo "size, ancestor node_modules: $(mb "$sz_anc")"
  echo "size, bin: $(mb "$sz_bin")"
  echo "size, total: $(mb "$sz_total")"
} >"$out/MANIFEST.tmp"
mv "$out/MANIFEST.tmp" "$out/MANIFEST"

# 7. Checks.
# Dropped: the links in the targets' ancestor node_modules to sibling workspaces that are not portal targets
# (barretenberg/ts's wsdb-ref, bb-cli, ...), and the .bin links to files the release image does not ship (such as
# aztec/scripts/aztec.sh). Any other broken link is a file the staging missed.
pruned=0
while IFS= read -r link; do
  drop=0
  [[ $link == */node_modules/.bin/* ]] && drop=1
  while IFS= read -r d; do
    [[ $link == "$(realpath -m "$out/tree/$d/node_modules")"/* ]] && drop=1
  done <"$work/ancestors"
  [ "$drop" -eq 1 ] || fail "broken symlink in the bundle: $link -> $(readlink "$link")"
  rm "$link"
  pruned=$((pruned + 1))
done < <(find "$out" -xtype l)
absolute=$(find "$out" -type l -lname '/*' | head -n 5)
[ -z "$absolute" ] || fail "absolute symlinks in the bundle:"$'\n'"$absolute"
while IFS=$'\t' read -r name _; do
  real=$(realpath "$out/tree/labs/yarn-project/$name")
  case $real in
    "$out/tree/"*) ;;
    *) fail "$name resolves to $real, outside the bundle" ;;
  esac
done <"$portals"
# Each target's dependencies must be found by walking up from it, as node does, wherever the dev tree finds them.
# (Some noir packages declare dependencies that nothing in the dev tree resolves either; they are not used.)
"$out/bin/node" - "$out/tree" "$out" "$root" <<'EOF2' || fail "a portal target does not find its dependencies in the bundle"
const fs = require("fs");
const path = require("path");
const [tree, bundle, root] = process.argv.slice(2);
const targets = fs.readFileSync(bundle + ".work/targets", "utf8").split("\n").filter(Boolean);
const walk = (base, dir, dep) => {
  for (let d = dir; d.startsWith(base); d = path.dirname(d)) {
    const candidate = path.join(d, "node_modules", dep);
    if (fs.existsSync(candidate)) return fs.realpathSync(candidate);
  }
  return null;
};
let bad = 0;
let unused = 0;
for (const rel of targets) {
  const pkgFile = path.join(tree, rel, "package.json");
  if (!fs.existsSync(pkgFile)) continue;
  const deps = Object.keys(JSON.parse(fs.readFileSync(pkgFile, "utf8")).dependencies ?? {});
  for (const dep of deps) {
    const found = walk(tree, path.join(tree, rel), dep);
    if (found === null) {
      if (walk(root, path.join(root, rel), dep) === null) unused++;
      else { console.error(`${rel}: ${dep} is not found in the bundle`); bad++; }
    } else if (!found.startsWith(bundle + "/")) {
      console.error(`${rel}: ${dep} resolves to ${found}`);
      bad++;
    }
  }
}
console.log(`dependency check: ${bad} missing, ${unused} unresolved in the dev tree too`);
process.exit(bad ? 1 : 0);
EOF2
version=$("$out/bin/aztec" --version 2>&1 | tail -n 1) || fail "bin/aztec --version failed: $version"
[ -n "$version" ] || fail "bin/aztec --version printed nothing"
wallet_version=$("$out/bin/aztec-wallet" --version 2>&1 | tail -n 1) || fail "bin/aztec-wallet --version failed: $wallet_version"
[ -n "$wallet_version" ] || fail "bin/aztec-wallet --version printed nothing"

# 8. The tarball.
if [ "$tar_it" -eq 1 ]; then
  if command -v pigz >/dev/null; then zip=pigz; else zip=gzip; fi
  tar -C "$(dirname "$out")" -cf - "$(basename "$out")" | $zip >"$out.tar.gz.tmp"
  mv "$out.tar.gz.tmp" "$out.tar.gz"
  echo "tarball: $out.tar.gz ($(du -h "$out.tar.gz" | cut -f1))"
fi

transferred=$(cat "$work"/log/*.log | awk -F': ' '/^Total transferred file size/ { gsub(/[ ,]|bytes/, "", $2); s += $2 } END { printf "%d", s }')
echo "bundle: $out ($(mb "$sz_total"); yarn-project files $(mb "$sz_files"), node_modules $(mb "$sz_nm"), portal targets $(mb "$sz_portal"), ancestor node_modules $(mb "$sz_anc"), bin $(mb "$sz_bin"))"
echo "aztec --version: $version ($pruned dev-only links dropped)"
echo "rsync transferred $transferred bytes; $(($(date +%s) - start)) s"
echo "copy to a pod: rsync -az --delete $out/ <pod>:<dir>/"

#!/usr/bin/env bash
# Installs a ZisK release's GPU build and its proving keys into ~/.zisk ($ZISK_DIR if set): what
# ZisK's own installer does with `ziskup --version <version> --gpu -y` and then
# `ziskup setup_snark`, in a fraction of the time. Linux x86_64 only.
#
#   ziskup.sh --version <version> [--key-version <version>] [--poseidon1] [--no-snark]
#             [--no-const-trees]
#
# It downloads the release (from GitHub) and the proving and SNARK keys (from ZisK's bucket) at the
# same time, and unpacks each as it arrives, checking a key's MD5 on the same stream, so the time is
# about that of unpacking the proving key alone. ziskup does them one after another and reads each
# key twice more (its MD5, then tar).
#
# The result is the files ziskup leaves: bin/ with the GPU build's binaries under their plain
# names (cargo-zisk, cargo-zisk-dev, zisk-worker, zisk-coordinator, ziskemu), zisk/ (the assembly
# emulator's sources), provingKey/ and provingKeySnark/, and the const trees of the segment
# circuits that ziskup writes with `cargo-zisk-dev check-setup -a --gpu`. Not: ZisK's Rust
# toolchain, which only guest builds use; the PATH and PILFFLONK_JS lines ziskup adds to the
# shell's profile (the caller sets PATH; PILFFLONK_JS is for `cargo-zisk verify`'s JS verifier);
# and .zisk-bundle, ziskup's own record, which the binaries don't read (they take the hash mode
# from the proving key).
#
# The keys are the blake3 ones, ZisK's default, in provingKey/ and provingKeySnark/. --poseidon1
# also installs the Poseidon1 ones (the bucket's `...-poseidon1.tar.gz` files), beside them, in
# provingKey-poseidon1/ and provingKeySnark-poseidon1/, which a prover uses when given them
# (`cargo-zisk prove -k ... -w ...`); the default stays the blake3 keys. ZisK 1.4.0-alpha publishes
# no Poseidon2 keys.
#
# --key-version names the keys' version when it is not the release's (ziskup reads it from the
# release's setup_version file; this script fails if that file names another version).
# --no-snark skips the SNARK key. --no-const-trees skips the const trees, which need the GPU and
# the prover's shared libraries (OpenMPI, libsodium, OpenMP): a caller that installs those at the
# same time runs this script again afterwards, which then only writes the const trees.
#
# Each part is recorded in $ZISK_DIR/.ziskup-<part> once in place, and a run skips the parts whose
# record matches, so a run after an interruption redoes only what was not finished. A download
# that stalls below 1 MB/s for a minute fails.
#
# Written from ZisK's ziskup at v1.4.0-alpha (ziskup/ziskup, sha256 82035c8bc4f334e1…). Before
# installing another version with it, diff that version's ziskup against v1.4.0-alpha's for new
# steps, file names or binary names.
set -euo pipefail

function usage {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 1
}

version=
key_version=
snark=1
const_trees=1
poseidon1=0
while [ $# -gt 0 ]; do
  case "$1" in
    --version)
      version=${2:?--version needs a version}
      shift
      ;;
    --key-version)
      key_version=${2:?--key-version needs a version}
      shift
      ;;
    --poseidon1) poseidon1=1 ;;
    --no-snark) snark=0 ;;
    --no-const-trees) const_trees=0 ;;
    *) usage ;;
  esac
  shift
done
[ -n "$version" ] || usage
key_version=${key_version:-$version}

zisk_dir=${ZISK_DIR:-$HOME/.zisk}
release_url=https://github.com/0xPolygonHermez/zisk/releases/download/v$version
release_url=$release_url/cargo_zisk_linux_amd64.tar.gz
bucket_url=https://storage.googleapis.com/zisk-setup
curl_args=(--fail --silent --show-error --location --speed-limit 1048576 --speed-time 60)

function say {
  echo "ziskup.sh: $*"
}

# Whether the part $1 is installed as $2.
function installed {
  [ "$(cat "$zisk_dir/.ziskup-$1" 2>/dev/null)" = "$2" ]
}

# Unpacks the gzipped tarball at the URL $1 into the directory $2 as it downloads, and prints the
# MD5 of what it downloaded.
function fetch_unpack {
  local url=$1 dest=$2 fifo tar_pid md5 status=0
  fifo=$dest.fifo
  mkfifo "$fifo"
  tar --no-same-owner --overwrite -xzf "$fifo" -C "$dest" &
  tar_pid=$!
  md5=$(curl "${curl_args[@]}" "$url" | tee "$fifo" | md5sum) || status=$?
  wait "$tar_pid" || status=1
  rm -f "$fifo"
  [ "$status" -eq 0 ] || return 1
  echo "${md5%% *}"
}

function install_release {
  local start=$SECONDS name
  if installed release "$version"; then
    say "release $version: already installed"
    return
  fi
  # As ziskup does: files of an earlier release that this one may have dropped.
  rm -rf "$zisk_dir/setup_version" "$zisk_dir/bin/setup" "$zisk_dir/bin/pil2-components" \
    "$zisk_dir/bin/pil2-stark" "$zisk_dir/zisk/pilfflonk-js"
  if ! curl "${curl_args[@]}" "$release_url" \
    | tar --no-same-owner --overwrite -xzf - -C "$zisk_dir"; then
    say "release $version: downloading or unpacking $release_url failed"
    return 1
  fi
  for name in cargo-zisk cargo-zisk-dev zisk-worker; do
    if [ ! -f "$zisk_dir/bin/$name-gpu" ]; then
      say "release $version: it has no bin/$name-gpu"
      return 1
    fi
    rm -f "$zisk_dir/bin/$name-cpu"
    mv -f "$zisk_dir/bin/$name-gpu" "$zisk_dir/bin/$name"
  done
  # The coordinator needs no GPU, so the release has one build of it, under its plain name.
  if [ ! -f "$zisk_dir/bin/zisk-coordinator" ]; then
    say "release $version: it has no bin/zisk-coordinator"
    return 1
  fi
  echo "$version" >"$zisk_dir/.ziskup-release"
  say "release $version: $((SECONDS - start)) s"
}

# Installs the key tarball $3 of ZisK's bucket, whose top directory is $1, into $zisk_dir/$2.
function install_key {
  local top=$1 dir=$2 file=$3 start=$SECONDS stage expected actual
  if installed "$dir" "$file" && [ -d "$zisk_dir/$dir" ]; then
    say "$dir: $file already installed"
    return
  fi
  if ! expected=$(curl "${curl_args[@]}" "$bucket_url/$file.md5"); then
    say "$dir: cannot fetch $bucket_url/$file.md5"
    return 1
  fi
  expected=${expected%% *}
  stage=$(mktemp -d "$zisk_dir/.$dir.partial.XXXXXX")
  if ! actual=$(fetch_unpack "$bucket_url/$file" "$stage"); then
    rm -rf "$stage"
    say "$dir: downloading or unpacking $file failed"
    return 1
  fi
  if [ "$actual" != "$expected" ]; then
    rm -rf "$stage"
    say "$dir: $file has MD5 $actual, the bucket's .md5 says $expected"
    return 1
  fi
  if [ ! -d "$stage/$top" ]; then
    say "$dir: $file holds $(ls "$stage" | tr '\n' ' ')and no $top/"
    rm -rf "$stage"
    return 1
  fi
  rm -rf "${zisk_dir:?}/$dir"
  # As ziskup does: what the prover cached with the previous key.
  if [ "$dir" = provingKey ]; then rm -rf "${zisk_dir:?}/cache"; fi
  mv "$stage/$top" "$zisk_dir/$dir"
  rm -rf "$stage"
  echo "$file" >"$zisk_dir/.ziskup-$dir"
  say "$dir: $file in $((SECONDS - start)) s (MD5 checked)"
}

mkdir -p "$zisk_dir/bin"
start=$SECONDS
pids=()
install_release &
pids+=($!)
install_key provingKey provingKey "zisk-provingkey-$key_version.tar.gz" &
pids+=($!)
if [ "$snark" -eq 1 ]; then
  install_key provingKeySnark provingKeySnark "zisk-provingkey-pilfflonk-$key_version.tar.gz" &
  pids+=($!)
fi
if [ "$poseidon1" -eq 1 ]; then
  install_key provingKey provingKey-poseidon1 "zisk-provingkey-$key_version-poseidon1.tar.gz" &
  pids+=($!)
  if [ "$snark" -eq 1 ]; then
    install_key provingKeySnark provingKeySnark-poseidon1 \
      "zisk-provingkey-pilfflonk-$key_version-poseidon1.tar.gz" &
    pids+=($!)
  fi
fi
failed=0
for pid in "${pids[@]}"; do
  wait "$pid" || failed=1
done
[ "$failed" -eq 0 ] || exit 1

setup_version=$(cat "$zisk_dir/setup_version" 2>/dev/null || echo "$key_version")
if [ "$setup_version" != "$key_version" ]; then
  say "the release names its keys $setup_version, not $key_version:" \
    "run again with --key-version $setup_version"
  exit 1
fi

if [ "$const_trees" -eq 1 ]; then
  key_dirs=(provingKey)
  [ "$poseidon1" -eq 0 ] || key_dirs+=(provingKey-poseidon1)
  for dir in "${key_dirs[@]}"; do
    if installed "const-trees-$dir" "$(cat "$zisk_dir/.ziskup-$dir")"; then
      say "$dir: const trees already written"
    else
      const_start=$SECONDS
      "$zisk_dir/bin/cargo-zisk-dev" check-setup --proving-key "$zisk_dir/$dir" -a --gpu >/dev/null
      cp "$zisk_dir/.ziskup-$dir" "$zisk_dir/.ziskup-const-trees-$dir"
      say "$dir: const trees: $((SECONDS - const_start)) s"
    fi
  done
fi
say "ZisK $version in $zisk_dir: $((SECONDS - start)) s"

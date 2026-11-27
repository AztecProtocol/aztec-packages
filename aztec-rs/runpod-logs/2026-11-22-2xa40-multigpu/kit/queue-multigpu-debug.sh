# Multi-GPU diagnosis queue (MULTI_GPU_FIX.md, section 4). Run in tmux `main` on a pod with two
# GPUs, after `zisk_runpod.sh setup`, from a directory holding this script, p2p_check.py and
# cuda_peer_shim.so (copied to ~/multigpu), with the bundle unpacked in ~/zisk-runpod-chonk-32-72.
set -o pipefail
M=~/multigpu
B=~/zisk-runpod-chonk-32-72
SHIM=$M/cuda_peer_shim.so
export PATH=$HOME/.zisk/bin:$PATH
cd "$B"
filter='INFO: (>>>|<<<) (EXECUTE|CALCULATING_CONTRIBUTIONS|GENERATING_INNER_PROOFS|GENERATE_VADCOP_FINAL_PROOF|GENERATING_WRAPPER_SNARK_PROOF) |^(prove|wall|steps|container|exit|out-of-memory)|on each of [0-9]+ GPUs|Failed assert|proving failed|Proof Time|rror|cuda-shim\] active'
input=inputs/epoch-32-sha256.input.bin
flags=(--pilfflonk -v --asm --unlock-mapped-memory)

# Each run's name and its directory under ~/work/runs, for analyze.py.
runs=~/work/multigpu-runs.txt

# One proof of the 32-tx epoch; $1 names it, the rest are VAR=value settings for that run only.
function run {
  local name=$1 before
  shift
  echo "=== $name $(date +%T)"
  before=$(ls -td ~/work/runs/zisk-epoch-32-sha256-* 2>/dev/null | head -1)
  env "$@" PROOFMAN_DEBUG_CHALLENGES=1 ./zisk_runpod.sh prove --input "$input" "${flags[@]}" 2>&1 \
    | grep --line-buffered -E "$filter"
  local dir
  dir=$(ls -td ~/work/runs/zisk-epoch-32-sha256-* 2>/dev/null | head -1)
  if [ -n "$dir" ] && [ "$dir" != "$before" ]; then echo "$name $(basename "$dir") ${*//$SHIM/shim}" >>"$runs"; fi
  echo "--- end of $name"
}

mkdir -p ~/work/runs

# Tier 1: the topology and the peer copy itself, with and without the shim (which also shows
# whether the shim takes effect).
echo "=== tier 1 $(date +%T)"
{
  nvidia-smi topo -m
  nvidia-smi topo -p2p r
  nvidia-smi topo -p2p w
  python3 "$M/p2p_check.py"
  echo "--- with CUDA_SHIM_NO_P2P=1"
  LD_PRELOAD=$SHIM CUDA_SHIM_NO_P2P=1 CUDA_SHIM_LOG_PEER=1 python3 "$M/p2p_check.py"
} 2>&1 | tee ~/work/multigpu-tier1.txt
echo "--- end of tier 1"

# Tier 2: per-instance stage-1 roots on one GPU and on two in one process (diff_roots.py), the
# two-GPU run logging every peer copy.
run t2-gpu0 CUDA_VISIBLE_DEVICES=0
run t2-both LD_PRELOAD=$SHIM CUDA_SHIM_LOG_PEER=1

# Tier 3: one subsystem off at a time, on two GPUs in one process. A run that passes names the
# subsystem; the baseline repeats show whether the failure changes from run to run.
run t3-no-p2p LD_PRELOAD=$SHIM CUDA_SHIM_NO_P2P=1 CUDA_SHIM_LOG_PEER=1
run t3-no-prefetch LD_PRELOAD=$SHIM CUDA_SHIM_LOG_PEER=1 PROOFMAN_PREFETCH=0
run t3-no-pipeline LD_PRELOAD=$SHIM CUDA_SHIM_LOG_PEER=1 PROOFMAN_NO_PIPELINE=1
run t3-no-graphs LD_PRELOAD=$SHIM CUDA_SHIM_LOG_PEER=1 CUDA_GRAPHS=0
run t3-no-phase-b LD_PRELOAD=$SHIM CUDA_SHIM_LOG_PEER=1 PROOFMAN_NO_PHASE_B=1
run t3-no-cluster-schedule LD_PRELOAD=$SHIM CUDA_SHIM_LOG_PEER=1 PROOFMAN_CLUSTER_SCHEDULE=0
run t3-baseline-2 LD_PRELOAD=$SHIM CUDA_SHIM_LOG_PEER=1
run t3-baseline-3 LD_PRELOAD=$SHIM CUDA_SHIM_LOG_PEER=1

# Tier 4: ZisK's constraint check, which checks every instance's own constraints as well as the
# global ones, on one GPU and on two.
threads=$(source ./runpod_lib.sh && runpod_cpus)
for mode in gpu0 both; do
  dir=~/work/runs/zisk-verify-constraints-$mode-$(date +%Y%m%d-%H%M%S)
  mkdir -p "$dir"
  echo "=== t4-verify-constraints-$mode $(date +%T)"
  if [ "$mode" = gpu0 ]; then devices=0; else devices=0,1; fi
  CUDA_VISIBLE_DEVICES=$devices RAYON_NUM_THREADS=$threads OMP_NUM_THREADS=$threads \
    /usr/bin/time -f "wall %e s, largest resident process %M KB" \
    cargo-zisk-dev verify-constraints -e "$B/elf/chonk-epoch.elf" -i "$input" -a -u -g -v 2>&1 \
    | tee "$dir/log" | grep --line-buffered -E 'rror|fail|Fail|constraint|wall'
  echo "t4-verify-constraints-$mode $(basename "$dir") CUDA_VISIBLE_DEVICES=$devices" >>"$runs"
  echo "--- end of t4-verify-constraints-$mode"
done
echo "--- end of multigpu queue"

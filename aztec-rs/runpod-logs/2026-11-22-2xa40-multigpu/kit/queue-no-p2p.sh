# Follow-up queue once peer copies are known to be the cause (MULTI_GPU_FIX.md): one process on
# both GPUs with direct peer access hidden from CUDA, on both epochs, to measure the workaround.
set -o pipefail
M=~/multigpu
B=~/zisk-runpod-chonk-32-72
SHIM=$M/cuda_peer_shim.so
cd "$B"
filter='INFO: (>>>|<<<) (EXECUTE|CALCULATING_CONTRIBUTIONS|GENERATING_INNER_PROOFS|GENERATE_VADCOP_FINAL_PROOF|GENERATING_WRAPPER_SNARK_PROOF) |^(prove|wall|steps|container|exit|out-of-memory|GPU:)|on each of [0-9]+ GPUs|Failed assert|proving failed|Proof Time|rror|cuda-shim\] active'
flags=(--pilfflonk -v --asm --unlock-mapped-memory)
runs=~/work/multigpu-runs.txt

function run {
  local name=$1 epoch=$2 before dir
  shift 2
  echo "=== $name $(date +%T)"
  before=$(ls -td ~/work/runs/zisk-"$epoch"-* 2>/dev/null | head -1)
  env "$@" ./zisk_runpod.sh prove --input "inputs/$epoch.input.bin" "${flags[@]}" 2>&1 \
    | grep --line-buffered -E "$filter"
  dir=$(ls -td ~/work/runs/zisk-"$epoch"-* 2>/dev/null | head -1)
  if [ -n "$dir" ] && [ "$dir" != "$before" ]; then echo "$name $(basename "$dir") ${*//$SHIM/shim}" >>"$runs"; fi
  echo "--- end of $name"
}

run t5-72-no-p2p epoch-72-sha256 LD_PRELOAD=$SHIM CUDA_SHIM_NO_P2P=1 CUDA_SHIM_LOG_PEER=1
run t5-32-no-p2p-2 epoch-32-sha256 LD_PRELOAD=$SHIM CUDA_SHIM_NO_P2P=1 CUDA_SHIM_LOG_PEER=1
echo "--- end of no-p2p queue"

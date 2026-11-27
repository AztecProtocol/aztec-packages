set -o pipefail
cd ~/zisk-runpod-serve
for j in epoch-32 epoch-72; do
echo "=== remote $j --pilfflonk $(date +%T)"
./zisk_runpod.sh prove --remote --job $j --pilfflonk 2>&1 \
  | grep --line-buffered -E 'INFO: (>>>|<<<) |^(prove|prover process|wall|steps|container|GPU|exit|public|out-of-memory|whole run|verif)|Proof generated|rror|panick'
echo "--- end of remote $j"
done
./zisk_runpod.sh status
echo "--- end of queue"

set -o pipefail
cd ~/zisk-runpod-serve
for i in 1 2 3 4; do
echo "=== remote epoch-72 run $i --pilfflonk $(date +%T)"
./zisk_runpod.sh prove --remote --job epoch-72 --pilfflonk 2>&1 \
  | grep --line-buffered -E 'INFO: (>>>|<<<) (GENERATING_INNER|EXECUTE|CALCULATING)|^(wall|steps|container|GPU|exit|out-of-memory|whole run)|Proof generated|panick'
echo "--- end of remote epoch-72 run $i"
done
./zisk_runpod.sh status
echo "--- end of runs4"

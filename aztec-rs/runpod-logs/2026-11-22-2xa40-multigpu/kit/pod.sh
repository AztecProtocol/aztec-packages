#!/usr/bin/env bash
# Runs the multi-GPU diagnosis (MULTI_GPU_FIX.md, section 4) on a pod, from the repository root,
# with kit=aztec-rs/runpod-logs/2026-11-22-2xa40-multigpu/kit (this directory).
#
#   $kit/pod.sh start <ip> <port>   copy the bundle and this kit, unpack, start the tmux sessions,
#                                   run setup in `main` with the queue typed in behind it
#   $kit/pod.sh pull <ip> <port> <logs>
#                                   copy the runs, the tmux log, the queue's run list and tier 1's
#                                   output into <logs> (e.g.
#                                   aztec-rs/runpod-logs/<date>-<gpus>-multigpu)
#
# Then: python3 $kit/analyze.py <logs>.
set -euo pipefail
bundle=aztec-rs/target/zisk-runpod-chonk-32-72.tar.gz
cmd=${1:?start or pull}
ip=${2:?ip}
port=${3:?port}
ssh_=(ssh -o StrictHostKeyChecking=accept-new -o ConnectTimeout=20 -p "$port" "root@$ip")

case "$cmd" in
  start)
    [ -f "$bundle" ] || { echo "no $bundle" >&2; exit 1; }
    "${ssh_[@]}" 'echo "pod: $(hostname)"; nvidia-smi --query-gpu=index,name,memory.total,pci.bus_id --format=csv,noheader'
    # ~/.zisk takes 36 GB, the first proof adds 6.2 GB of const files, and the bundle 0.6 GB.
    free_gb=$("${ssh_[@]}" 'df --output=avail -B1G /root | tail -1')
    if [ "$free_gb" -lt 50 ]; then
      echo "only ${free_gb} GB free in /root: ZisK needs about 45 GB; recreate the pod with a 60 GB container disk" >&2
      exit 1
    fi
    "${ssh_[@]}" 'apt-get update -qq >/dev/null && apt-get install -y -qq --no-install-recommends tmux >/dev/null && echo "tmux installed"' &
    apt_pid=$!
    scp -q -P "$port" "$bundle" "root@$ip:/root/"
    scp -q -P "$port" -r "$(dirname "$0")" "root@$ip:/root/multigpu"
    wait "$apt_pid"
    "${ssh_[@]}" bash -s <<'EOF'
set -e
cd /root
tar xzf zisk-runpod-chonk-32-72.tar.gz
mkdir -p ~/work
tmux new-session -d -s main -x 200 -y 50 -c /root
tmux set -g history-limit 100000
tmux set -g mouse on
tmux pipe-pane -o -t main "cat >> ~/work/tmux-main.log"
tmux new-session -d -s logs -x 200 -y 50 "watch -t -n 2 /root/zisk-runpod-chonk-32-72/runpod_watchlog.sh"
tmux split-window -v -t logs -l 8 "nvidia-smi --query-gpu=timestamp,index,utilization.gpu,memory.used,power.draw --format=csv -l 1"
tmux send-keys -t main 'cd ~/zisk-runpod-chonk-32-72 && ./zisk_runpod.sh setup; echo "--- end of zisk setup"' Enter
sleep 1
tmux send-keys -t main 'cat ~/multigpu/queue-multigpu-debug.sh; bash ~/multigpu/queue-multigpu-debug.sh' Enter
echo "setup started in tmux main, the queue typed in behind it"
EOF
    echo "follow: ssh -p $port -t root@$ip tmux attach -r -t main"
    ;;
  pull)
    logs=${4:?logs directory}
    mkdir -p "$logs/runs"
    rsync -az -e "ssh -p $port" "root@$ip:work/runs/" "$logs/runs/"
    for f in tmux-main.log multigpu-runs.txt multigpu-tier1.txt; do
      rsync -az -e "ssh -p $port" "root@$ip:work/$f" "$logs/" 2>/dev/null || true
    done
    ls "$logs" "$logs/runs"
    ;;
  *)
    echo "start or pull" >&2
    exit 1
    ;;
esac

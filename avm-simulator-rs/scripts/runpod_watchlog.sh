#!/bin/sh
# Prints the end of the newest run's log in ~/work/runs, without the DEBUG lines and the colour
# codes. For a tmux pane: watch -t -n 2 <this script>.
dir=$(ls -dt "$HOME"/work/runs/*/ 2>/dev/null | head -n 1)
[ -n "$dir" ] || { echo "no run yet"; exit 0; }
echo "$dir"
sed 's/\x1b\[[0-9;]*m//g' "${dir}log" | grep -a -v DEBUG | tail -n 20 | cut -c1-190

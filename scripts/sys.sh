#!/usr/bin/env bash
# CPU (1-minute load average over the number of cores) and RAM in use, for the status bar.
cpu=$(awk -v n="$(nproc)" '{printf "%.0f", $1*100/n}' /proc/loadavg)
ram=$(free | awk '/Mem:/ {printf "%.0f", $3/$2*100}')
printf 'cpu %s%%  ram %s%%' "$cpu" "$ram"

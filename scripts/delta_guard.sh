#!/usr/bin/env bash
# A judge of the delta between two prints of the main pass, standing
# beside the observer in ci.yml:
#   delta_guard.sh <previous green main.txt> <current main.txt>
# It judges the run/flatten quotient of the delta (run ratio over
# flatten ratio, from ratio_delta.sh), which cancels the runner's
# weather the way the band's ratio does. Limit: twice the worst quiet
# pair of the runner's history (12.7%), with the clean pairs of one
# compiler inside half of it (docs/ANALYSIS.md). Main pass only: the
# dear pass reads 1.154 on equal work over fourteen models. It sees a
# step once, since the next green print becomes the base; the band in
# library_floor.sh keeps seeing the level. No base = not judged, green.
#
# One step is known beforehand. On 2026-12-29 a change took a third off
# the flatten half and nothing off the run (0.667, the arithmetic is at
# RATIO_LOW in library_floor.sh), so the first print after it stands
# near 1.5 of the print before. A base that looks up as many names as
# the compiler before that change did, within STEP_PPM, has the edges
# moved by STEP_FACTOR when the print judged looks up fewer. The count
# has no weather, and once a green print of the new compiler is the
# base the count is another one: the edges are 0.75..1.25 again by
# themselves, with nothing to put back. STEP_NAMES is the main pass of
# 65413959, the names of its print in run 52486587219.
set -uo pipefail
hi=${DELTA_GUARD_HIGH:-1.25}; lo=${DELTA_GUARD_LOW:-0.75}
STEP_NAMES=1251436939
STEP_PPM=2000
STEP_FACTOR=1.499
if [[ $# -ne 2 || ! -s "${1:-}" || ! -s "${2:-}" ]]; then
  echo "delta guard: no base print, not judged"; exit 0
fi
names_of() {
  awk '/^work: flattening/ { for (i = 2; i <= NF; i++) if ($i ~ /^names/) { print $(i - 1); exit } }' "$1"
}
base=$(names_of "$1"); now=$(names_of "$2")
if awk -v b="${base:-0}" -v n="${now:-0}" -v s="$STEP_NAMES" -v p="$STEP_PPM" \
  'BEGIN { d = b - s; if (d < 0) d = -d; exit !(n > 0 && d * 1e6 <= s * p && n < b * 0.9) }'; then
  lo=$(awk -v e="$lo" -v f="$STEP_FACTOR" 'BEGIN { printf "%.2f", e * f }')
  hi=$(awk -v e="$hi" -v f="$STEP_FACTOR" 'BEGIN { printf "%.2f", e * f }')
  echo "delta guard: the base is the compiler before 2026-12-29 ($base names, $now now), edges x$STEP_FACTOR"
fi
line=$("$(dirname "$0")/ratio_delta.sh" "$1" "$2" | grep '^delta: flatten') || {
  echo "delta guard: delta not taken, not judged"; exit 0; }
r=$(echo "$line" | tr -d 's();' | awk '{printf "%.3f", $11/$6}')
if awk -v r="$r" -v lo="$lo" -v hi="$hi" 'BEGIN{exit !(r>=lo && r<=hi)}'; then
  echo "delta guard: run/flatten delta $r inside $lo..$hi"
else
  echo "delta guard: run/flatten delta $r OUTSIDE $lo..$hi"; exit 1
fi

#!/usr/bin/env bash
#
# Everything CI checks, before the push rather than after it.
#
# CI runs six jobs, and it is easy to run the two that are on the mind
# at the time - the tests and the library floor - push, and find out
# from the machine that a linter or the coverage threshold had
# something to say. That round trip costs several minutes and a red
# commit on the branch. This runs the same checks here.
#
# What is skipped and why: the three-platform matrix, since this is one
# machine; the advisories job, which asks about the world rather than
# about the commit and is on a weekly schedule of its own. Everything
# else is the same command CI runs, so a pass here means a pass there
# unless the difference is the platform itself.
#
# Usage: scripts/preflight.sh [--quick] [--heavy] [<library directory>]
#
#   --quick  leaves out coverage and the linters, which are the slow
#            ones and are noise while a change is still moving; run the
#            whole thing before the push. What it does NOT leave out is
#            the library floor: the step below runs whatever the flag
#            says, so a quick run still reads the standard library and
#            still costs those minutes. This line used to say "the fast
#            checks only - formatting, clippy, tests, examples", and a
#            run on 2026-12-10 believed it and spent the library pass it
#            had been told it was skipping.
#   --heavy  after the library step, the heavy models as well, against
#            their own floors in scripts/heavy_floor.sh. Twenty minutes
#            more, and wanted by a change to the solver: the main pass
#            does not see the heavy models, push CI does not run them,
#            and a regression in `Spice3.Examples.Oscillator` went
#            twenty hours and three pushes before the nightly run
#            caught it. Without the flag the step is named as skipped.
#
# The library directory defaults to `.msl` at the root of the tree,
# which is where every honest measurement of this project was taken,
# and after that to where `library add` puts it. Where there is none
# the floor check says so and is skipped rather than failing: the
# floors are about a library this machine may not have. A skipped step
# is named in the summary, and the summary then says what was checked
# rather than claiming everything was.
set -uo pipefail
cd "$(dirname "$0")/.."

quick=0
heavy=0
library=""
for argument in "$@"; do
  case "$argument" in
    --quick) quick=1 ;;
    --heavy) heavy=1 ;;
    -*) echo "unknown option: $argument" >&2; exit 2 ;;
    *) library="$argument" ;;
  esac
done

if [ -z "$library" ]; then
  if [ -d .msl ]; then
    library=".msl"
  else
    library="${XDG_DATA_HOME:-$HOME/.local/share}/oxidelica/libraries/Modelica"
  fi
fi

# Every failure is reported at the end rather than stopping the run.
# A push is held up by the whole list, and finding out about one thing
# at a time is what makes this slow enough to skip.
failures=()
skipped=()

step() {
  local name="$1"
  shift
  printf '\n\033[1m== %s\033[0m\n' "$name"
  if "$@"; then
    printf '\033[32mok\033[0m: %s\n' "$name"
  else
    printf '\033[31mFAILED\033[0m: %s\n' "$name"
    failures+=("$name")
  fi
}

# A linter this machine does not have is not a failure of the commit.
# CI has them all; here they are reported as unchecked so the gap is
# visible rather than silently passing.
optional_step() {
  local name="$1"
  local tool="$2"
  shift 2
  if ! command -v "$tool" > /dev/null 2>&1; then
    printf '\n\033[1m== %s\033[0m\n\033[33mskipped\033[0m: `%s` is not installed\n' "$name" "$tool"
    skipped+=("$name")
    return
  fi
  step "$name" "$@"
}

examples_all_simulate() {
  cargo build --release -p oxidelica-cli || return 1
  local status=0
  for model in examples/*.mo; do
    if ! ./target/release/oxidelica simulate "$model" > /dev/null 2>&1; then
      echo "FAILED: $model"
      status=1
    fi
  done
  return $status
}

# The desk's band on the ratio of the two halves, read by the library
# step and seen red and green by time_band_judges; the arithmetic is at
# the library step.
#
# The floor is 0.86 since 2026-11-12, Roman's word, lowered from the
# 0.88 of his word of 2026-11-09; both edges are named by him and not
# computed here. On 2026-11-12 the desk printed 0.869 / 0.871 / 0.879 /
# 0.885 with work counters equal byte for byte: the level fell about 6%,
# and 0.86 stands only 1.0% under the worst print against a spread of
# 1.8%, so it may go red again without any code moving. Of 0.88: It
# was lowered with the settling fix, which makes the run half cheaper
# and the flatten half dearer, so the ratio falls without any model
# being lost. Witnesses, seven quiet desk prints of
# the judge on 2026-11-09 (/tmp/m622/ratio{1,2,_head}.txt and
# /tmp/m623/{h1,r1,h2,r2}.txt, binaries md5 ae40a54f head and 595f9d3c
# fix): head 1.054 / 1.032 / 1.021, fix 0.940 / 0.935 / 0.923 / 0.933.
# The fix stands 4.9% over the edge (0.923 / 0.88) against an
# instrument noise of 0.53% and an evening drift near 1% a print.
# 0.96 comes back when a delta over one fixed set of models replaces
# this band, as library_floor.sh:2680-2686 already asks.
#
# Since 2026-11-14 the edges are 0.28 and 0.40, Roman's word (variant
# A), moved with the cache of property answers per body that makes the
# run half about three times cheaper and moves no model (census m674
# against m676 equal row for row, 176 refusals equal by name). The desk
# printed 0.342 under it (/tmp/m676/preflight_props.txt, the run half
# 1995 s to 703 s), and the edges are worked by the old trick of the
# carvings of 2026-10-06, the edges by the measured factor and the room
# kept: 0.342 / 1.22 = 0.28 and 0.342 x 1.17 = 0.40. One print, so the
# edges stand on one point and are worked again by the next desk prints.
#
# Since 2026-11-15 the ceiling is 0.47, Roman's word (a) of that day:
# centre the band on the fresh prints and keep its relative width. The
# desk prints with true counts are 0.342 (/tmp/m676/preflight_props.txt,
# 14.11), 0.399 (head, /tmp/m686/headlib/judge.log, 15.11) and 0.404
# (the record operators chain, /tmp/m686/preflight2.txt, 15.11), so by
# the precedent of 2026-10-14 the edges keep the room over all points:
# 0.342 / 1.22 = 0.28 stands, and 0.404 x 1.17 = 0.4727, written 0.47.
# The width before was 0.28..0.40; the runner's band is not moved.
#
# Since 2026-11-16 the ceiling is 0.67, Roman's word on question 112:
# the narrow state swap moves the desk ratio, measured in five full
# prints of one tree (0.557, 0.569, 0.572, 0.580, 0.583; /tmp/m691 and
# /tmp/m692 preflight*.txt), median 0.572 x 1.17 = 0.669, written 0.67.
# The floor stays 0.28 by the precedent of 15.11: only the ceiling moves.
DESK_RATIO_LOW=0.28
DESK_RATIO_HIGH=0.67

library_floor() {
  if [ ! -d "$library" ]; then
    return 0
  fi
  cargo build --release -p oxidelica-cli || return 1
  # The desk's own band on the ratio of the two halves; the numbers and
  # the arithmetic behind them are at the band in library_floor.sh.
  #
  # Moved on 2026-10-06 from 0.97..2.10 by the factor the carving of
  # five refused giants put on the ratio, the same width kept. All five
  # were dearer to run than to flatten (run / flatten s, quiet desk,
  # /tmp/m364/slow.txt): DynamicPipesWithTraceSubstances 495.1 / 161.0,
  # BranchingPipes12 324.8 / 39.4, R134a2 193.0 / 91.7,
  # DynamicPipesAndFittings 47.1 / 151.0, R134a1 114.7 / 79.3. Quiet
  # desk passes with them gave 1.034 and 1.025 (/tmp/m364/slow.txt,
  # floor2.txt), the pass without them 0.848 (/tmp/m365/main_new.txt):
  # 0.848 / 1.030 = 0.823, and 0.97 and 2.10 times that are 0.80 and
  # 1.73. The runner's band in library_floor.sh is not moved.
  #
  # Not moved on 2026-10-12, when the runner's band was recentred from
  # 0.70..1.50 to 1.45..2.02. Moving the desk by the factors it stood at
  # (1.143 and 1.153) would give 1.66..2.33, and the factors assumed the
  # desk runs above the runner, which on the present code it does not:
  # three desk passes of it gave 1.333 (/tmp/m401/preflight.txt), 1.346
  # (/tmp/m402/preflight.txt) and 1.303 (/tmp/m403/corpus_off.txt),
  # against the runner's 1.725 and 1.745. Under 1.66 every one of them
  # would have been red. 0.80..1.73 holds all three, and the desk's
  # edges wait for more desk points rather than being fitted to three.
  #
  # Set again on 2026-10-12 from the desk's own measurement, on Roman's
  # word, and no longer as a factor of the runner's band: the desk ran
  # above the runner once and runs below it now, so a factor carried
  # from one to the other was carrying a fact that had changed. Eight
  # refused giants were carved out of the main pass that day; the quiet
  # desk pass after the carving, one binary built from ffd3bcb with this
  # list (/tmp/m405/main2.txt), printed 3834ms per model flattening and
  # 3655ms running, a ratio of 0.953. The edges keep the room the
  # runner's band keeps, 18.9% under and 15.8% over: 0.953 / 1.189 =
  # 0.80 and 0.953 x 1.158 = 1.10. They stand on ONE point. Desk passes
  # of one code have spread from 1.30 to 1.69 before, wider than that
  # room, so the next desk passes are the next points, and one that
  # falls outside on right counts has the edges worked over all of them
  # rather than fitted to it.
  #
  # Worked over on 2026-10-14, when two such passes fell outside. Both
  # were alone on a quiet desk, the eight giants carved out, every count
  # right: the compiler of 8be7895 with its two switches off printed
  # 3747ms flattening and 4305ms running, 1.149
  # (/tmp/m419/floor_alone_off.txt), and with them on 3675ms and 4324ms,
  # 1.177 (/tmp/m419/floor_alone.txt). A third pass of 1.106 is left
  # out: it shared the desk with a corpus pair, which is not this set's
  # weather. Passes of 1.30..1.35 from before the carving are another
  # set and left out too. Over the three points 0.953, 1.149 and 1.177
  # the edges keep the same room: 0.953 / 1.189 = 0.80 under the lowest
  # and 1.177 x 1.158 = 1.36 over the highest.
  #
  # Worked over again on 2026-10-16, on Roman's word, because the edge
  # of 0.80 had gone red on every quiet preflight since the compiler
  # changed, which made the guard dead: a true fall of the ratio could
  # no longer be told from the normal. Five quiet passes on the new
  # compiler, each read from its preflight file (flattening ms, running
  # ms, ratio): m431/lib2 4278 3362 0.786, m431/pf_full 4295 3329
  # 0.775, m432/pf 4234 3251 0.768, m433/pf 4142 3236 0.781, m435/pf
  # 4227 3252 0.769. Two passes are left out as a busy desk:
  # m431/pf_quick 5034 3387 0.673 and m429/pf 6592 4186 0.635. The sign
  # that sorts them is flattening: the quiet five sit at 4142..4295, a
  # spread of 3.6%, and a busy desk swells flattening by 19% and 56%
  # while barely moving the run. Two of the five came after the
  # question was put on three and fell inside the old spread, so the
  # base will not grow firmer. The room is the same, kept by dividing
  # and multiplying as both precedents did: 0.768 / 1.189 = 0.6459,
  # written 0.64, and 0.786 x 1.158 = 0.9102, written 0.91. A busy desk
  # of 0.673 now passes and one of 0.635 stays red; catching a busy desk
  # is not this band's work. The runner's band of 0.70..1.50 is not
  # touched.
  #
  # Worked over on 2026-11-03, on Roman's word that each machine is
  # held by its own print. The edges of 2026-10-16 had been red on every
  # desk preflight since the compiler moved again. Eleven desk prints
  # of the ratio, each read from its file (`run/flatten ratio is`):
  # m543/preflight 1.231, m544/pre 1.230, m546/preflight 1.179,
  # m547/preflight 1.182, m549/preflight 1.242, m550/pre 1.219,
  # m551/preflight 1.248, m552/preflight 1.224, m564/pf_quick 1.164,
  # m564/preflight 1.148, m566/preflight 1.143. The room is the same as
  # every precedent: 1.143 / 1.189 = 0.9613, written 0.96 (history: the
  # floor is now 0.86, Roman's word of 2026-11-12, which lowered the 0.88
  # of his word of 2026-11-09, see DESK_RATIO_LOW), and
  # 1.248 x 1.158 = 1.4452, written 1.44. The desk's centres of work
  # come with FLOOR_DESK=1, at the centres in library_floor.sh. The
  # runner's band and centres are not touched.
  #
  # The two passes and the judge, one after the other, as CI runs them
  # side by side since 2026-10-13: the desk measures the same set and
  # judges the same sum, so a fault in the cut shows here first. The
  # reports stay in a directory of their own for whoever wants the names.
  local reports
  reports="$(mktemp -d)"
  ./scripts/library_floor.sh --pass main "$library" "$reports/main.txt" || return 1
  ./scripts/library_floor.sh --pass dear "$library" "$reports/dear.txt" || return 1
  echo "the two reports: $reports"
  desk_delta "$reports/main.txt"
  FLOOR_DESK=1 RATIO_LOW="$DESK_RATIO_LOW" RATIO_HIGH="$DESK_RATIO_HIGH" \
    ./scripts/library_floor.sh --judge "$library" \
    "$reports/main.txt" "$reports/dear.txt" || return 1
  desk_delta_store "$reports/main.txt"
}

# The desk's delta, built as the runner's is (ci.yml, the observer
# after the judge): the fresh print of the main pass against the last
# print of a green library step on this desk, through ratio_delta.sh.
# Mode, machine and set agree by construction, and the models both
# prints ran are counted and printed.
#
# It replaces a written base (3945 / 3910 ms per model) that had been
# taken in the plain mode, without OXIDELICA_WORK_EACH, while the judge
# prints with it: every line carried the shift of mode, and the judge's
# own walk over four prints (/tmp/m628/drift5..drift8) spread 3.9% in
# flattening and 2.3% in running, wider than a constant can live with.
# Those plain prints (/tmp/m626/drift3, drift4) stay in the analysis as
# the measure of the plain mode and leave the machinery here.
#
# Resolution, in numbers: two spans of the judge's walk are 7.7% in
# flattening and 4.5% in running (spans 165 and 92 ms at middles of
# 4280 / 4061, drift5..drift8, one sitting, one binary, one shape).
# Under that the line judges nothing. The doubling per model in
# ratio_delta.sh was called here the only check above every measured
# noise, and a pair has since said otherwise: across two prints whose
# compiled code is identical, 30 models doubled their flattening and
# 12 their running, none halved (6c445674 against a5ee694b, the
# library-main artifacts of runs 49609961496 and 49654401458, 15
# December). The noise those spans of 7.7% and 4.5% measured is one
# machine's own walk; what a doubling meets is a machine slowing under
# sustained load, where a dear model is the most exposed thing in the
# print rather than the least. It is kept, and read as a model worth
# timing again rather than as a verdict. The checks above the noise
# are the quotients - the band here and the delta guard - because a
# slowdown common to both halves divides out of them.
#
# Advisory: it never touches the exit status of the step. The store is
# not seeded by hand; the first green library step seeds it with its
# own set and shape. Only a green step writes it, since the print of a
# red pass is not a base. DESK_RATIO_LOW goes back to 0.96 after at
# least three prints of this line, in a commit of its own, on numbers.
DESK_DELTA_DIR="${DESK_DELTA_DIR:-$HOME/.oxidelica/delta}"
desk_delta() {
  local fresh="$1"
  if [ ! -s "$DESK_DELTA_DIR/main.txt" ]; then
    echo "delta: no stored print in $DESK_DELTA_DIR yet; a green step seeds it"
    return 0
  fi
  echo "delta: base $(tr '\n' ' ' < "$DESK_DELTA_DIR/main.env" 2> /dev/null || echo 'without a witness')"
  ./scripts/ratio_delta.sh "$DESK_DELTA_DIR/main.txt" "$fresh" || true
}
desk_delta_store() {
  local fresh="$1" bin=target/release/oxidelica
  mkdir -p "$DESK_DELTA_DIR"
  cp "$fresh" "$DESK_DELTA_DIR/main.txt"
  {
    echo "date=$(date '+%Y-%m-%dT%H:%M:%S%z')"
    echo "head=$(git rev-parse --short HEAD)$(git diff --quiet HEAD -- || echo '+dirty')"
    echo "md5=$(md5 -q "$bin" 2> /dev/null || md5sum "$bin" | cut -d' ' -f1)"
    echo "cmd=library_floor.sh --pass main"
  } > "$DESK_DELTA_DIR/main.env"
}

# The guard on the cut of the library job, seen red on a name left out,
# a name read twice and a name from outside, and green on a true cut.
partition_judges() {
  local sets
  sets="$(mktemp -d)"
  printf 'A\nB\nC\n' > "$sets/all"
  printf 'A\n' > "$sets/main"
  printf 'B\nC\n' > "$sets/dear"
  printf 'B\n' > "$sets/short"
  printf 'A\nB\nC\n' > "$sets/twice"
  printf 'B\nC\nD\n' > "$sets/outside"
  ./scripts/library_floor.sh --partition-check "$sets/all" "$sets/main" "$sets/dear" || return 1
  local wrong
  for wrong in short twice outside; do
    ./scripts/library_floor.sh --partition-check "$sets/all" "$sets/main" "$sets/$wrong" > /dev/null && return 1
  done
  rm -rf "$sets"
  return 0
}

# The band on the ratio of the two halves' times, seen to fire on
# either side and to stay quiet in the middle. The library step is the
# only other place it runs, and there it is green whenever the pass
# is, so without this nobody would see it red until it mattered.
time_band_judges() {
  # The runner's band: under its floor, past its top, and inside. Since
  # 2026-11-14 the edges are 0.41 and 0.63, so the old median of 1.045
  # is now past the top and 0.520, the middle of the expected row 0.49
  # to 0.54, stands inside.
  # Since 2026-11-16 the top is 0.96 (the judge's 0.822 x 1.17), and
  # 1.045 is still past it.
  # Since 2026-11-27 the band is 0.83..1.22 round the judge's centre of
  # 1.010: 0.700 under it, 1.300 past it, and 1.010 inside.
  # Since 2026-12-29 the band is 1.24..1.82, both edges and the three
  # points times 1.499: 1.050 under it, 1.950 past it, 1.510 inside.
  ./scripts/library_floor.sh --ratio-check 1000 1050 > /dev/null && return 1
  ./scripts/library_floor.sh --ratio-check 1000 1950 > /dev/null && return 1
  ./scripts/library_floor.sh --ratio-check 1000 1510 || return 1
  # And the desk's band, at what the desk has measured and past either
  # end of it. Since 2026-11-14, with the cache of property answers:
  # inside, the two desk prints 0.342 (/tmp/m676/preflight_props.txt)
  # and 0.351 (/tmp/m677/preflight.txt) and one between, and since
  # 2026-11-15 (ceiling 0.47) 0.404 (/tmp/m686/preflight2.txt). Outside, 0.200
  # under the floor and 0.923, the quiet print of the compiler before -
  # should the ratio go back to that shape, the band has to go red.
  local desk="env RATIO_LOW=$DESK_RATIO_LOW RATIO_HIGH=$DESK_RATIO_HIGH ./scripts/library_floor.sh --ratio-check"
  $desk 1000 342 > /dev/null || return 1
  $desk 1000 351 > /dev/null || return 1
  $desk 1000 346 > /dev/null || return 1
  $desk 1000 404 > /dev/null || return 1
  # Since 2026-11-16 (ceiling 0.67) 0.569 (/tmp/m691/preflight2.txt).
  $desk 1000 569 > /dev/null || return 1
  $desk 1000 200 > /dev/null && return 1
  $desk 1000 923 > /dev/null && return 1
  return 0
}

# The delta against the stored print, seen in its shapes on small
# synthetic prints: the overlap counted with both sums, a model on one
# side named, a doubling over OUTLIER_MS named and one under it not, a
# model without a work line left out of the sums, and an empty overlap
# answered with status 2, which the step's `|| true` absorbs.
delta_judges() {
  local d out
  d="$(mktemp -d)"
  printf 'ran A\nran B\nran C\nwork A 1000 ms flattening 1000 ms running\nwork B 2000 ms flattening 10 ms running\nwork C 5 ms flattening 5 ms running\n' > "$d/prev"
  printf 'ran A\nran B\nran D\nwork A 1100 ms flattening 900 ms running\nwork B 4500 ms flattening 30 ms running\nwork D 5 ms flattening 5 ms running\n' > "$d/cur"
  out="$(./scripts/ratio_delta.sh "$d/prev" "$d/cur")" || return 1
  echo "$out" | grep -q '^delta: 2 models ran in both' || return 1
  echo "$out" | grep -q 'flatten 3s -> 6s' || return 1
  echo "$out" | grep -q 'previous only: C' || return 1
  echo "$out" | grep -q 'current only:  D' || return 1
  echo "$out" | grep -q 'flatten B 2000 -> 4500' || return 1
  echo "$out" | grep -q 'run     B' && return 1
  printf 'ran A\nran B\nwork A 1000 ms flattening 1000 ms running\n' > "$d/nowork"
  ./scripts/ratio_delta.sh "$d/nowork" "$d/cur" | grep -q '1 without a work line, not summed' || return 1
  printf 'ran Z\nwork Z 1 ms flattening 1 ms running\n' > "$d/other"
  local rc=0
  ./scripts/ratio_delta.sh "$d/prev" "$d/other" > /dev/null 2>&1 || rc=$?
  [ "$rc" -eq 2 ] || return 1
  DESK_DELTA_DIR="$d/store" desk_delta "$d/cur" | grep -q 'no stored print' || return 1
  DESK_DELTA_DIR="$d/store" desk_delta_store "$d/prev"
  DESK_DELTA_DIR="$d/store" desk_delta "$d/other" > /dev/null 2>&1 || return 1
  DESK_DELTA_DIR="$d/store" desk_delta "$d/cur" | grep -q '^delta: base date=' || return 1
  rm -rf "$d"
  return 0
}

# The delta guard on both sides of its limit: 1.20 inside, 1.30
# outside, and a missing base not judged. The points move with
# DELTA_GUARD_HIGH in delta_guard.sh, in one commit.
delta_guard_judges() {
  local d
  d="$(mktemp -d)"
  printf 'ran A\nwork A 1000 ms flattening 1000 ms running\n' > "$d/p"
  printf 'ran A\nwork A 1000 ms flattening 1200 ms running\n' > "$d/in"
  printf 'ran A\nwork A 1000 ms flattening 1300 ms running\n' > "$d/out"
  ./scripts/delta_guard.sh "$d/p" "$d/in" > /dev/null || return 1
  ./scripts/delta_guard.sh "$d/p" "$d/out" > /dev/null && return 1
  ./scripts/delta_guard.sh /missing "$d/in" > /dev/null || return 1
  # The step known on 2026-12-29: a base with the names of the compiler
  # before it takes a flatten half of 0.667 and refuses none; the same
  # quotient over a base with the new names is outside again.
  local old='work: flattening 1 classes, 1251436939 names; running 1 points'
  local new='work: flattening 1 classes, 1000000000 names; running 1 points'
  printf 'ran A\nwork A 1000 ms flattening 1000 ms running\n%s\n' "$old" > "$d/before"
  printf 'ran A\nwork A 667 ms flattening 1000 ms running\n%s\n' "$new" > "$d/after"
  printf 'ran A\nwork A 1000 ms flattening 1000 ms running\n%s\n' "$new" > "$d/same"
  printf 'ran A\nwork A 445 ms flattening 1000 ms running\n%s\n' "$new" > "$d/again"
  ./scripts/delta_guard.sh "$d/before" "$d/after" > /dev/null || return 1
  ./scripts/delta_guard.sh "$d/before" "$d/same" > /dev/null && return 1
  ./scripts/delta_guard.sh "$d/after" "$d/after" > /dev/null || return 1
  ./scripts/delta_guard.sh "$d/after" "$d/again" > /dev/null && return 1
  rm -rf "$d"
  return 0
}

# The band on the counts of work, seen the same way: five percent
# either side of the written number fires, inside it is quiet, and a
# band of its own in parts per million is honoured.
work_band_judges() {
  ./scripts/library_floor.sh --work-check 640 605 > /dev/null && return 1
  ./scripts/library_floor.sh --work-check 570 605 > /dev/null && return 1
  ./scripts/library_floor.sh --work-check 630 605 || return 1
  ./scripts/library_floor.sh --work-check 1003000 1000000 2000 > /dev/null && return 1
  ./scripts/library_floor.sh --work-check 1001000 1000000 2000 || return 1
  return 0
}

step "Formatting" cargo fmt --all -- --check
step "Clippy" cargo clippy --workspace --all-targets -- -D warnings
# Debug, no --release, the way CI runs them. Not a saving of time: a
# recursion deep but not infinite survives the main thread's eight
# megabytes and aborts a test thread's two, so a release binary run on
# the main thread returns where a debug test on a small stack dies.
# ce42b15 shipped green from a hand-run `cargo test --release` and
# SIGABRTed CI on the next command. Measure where the failure lives.
step "Tests" cargo test --workspace
step "The examples all simulate" examples_all_simulate
step "The time band fires on both sides" time_band_judges
step "The delta against the stored print speaks in its shapes" delta_judges
step "The delta guard judges both sides of its limit" delta_guard_judges
step "The work band fires on both sides" work_band_judges
step "The cut of the library job is guarded" partition_judges

if [ -d "$library" ]; then
  step "The standard library still reads" library_floor
else
  printf '\n\033[1m== The standard library still reads\033[0m\n'
  printf '\033[33mskipped\033[0m: no library at %s\n' "$library"
  skipped+=("The standard library still reads")
fi

heavy_name="The heavy models hold their floors"
if [ "$heavy" -eq 1 ] && [ -d "$library" ]; then
  step "$heavy_name" ./scripts/heavy_floor.sh "$library"
else
  printf '\n\033[1m== %s\033[0m\n' "$heavy_name"
  if [ "$heavy" -eq 1 ]; then
    printf '\033[33mskipped\033[0m: no library at %s\n' "$library"
    skipped+=("$heavy_name")
  else
    # Not run is not unchecked: push CI does not run these either, so
    # the step is named in the summary without changing its verdict.
    printf '\033[33mnot run\033[0m: wanted by solver changes, run with --heavy\n'
  fi
fi

if [ "$quick" -eq 0 ]; then
  optional_step "Coverage, the floor is 92.5% of lines" cargo-llvm-cov \
    ./scripts/coverage.sh --summary-only
  optional_step "TOML" taplo taplo fmt --check --diff
  optional_step "Spelling" typos typos
  # The workflow checks the prose as well as the code, and a green
  # commit here that went red there was a formatter this script never
  # ran: the same versions the workflow names, so what passes here
  # passes there.
  # The same files CI lints, which is the ones git tracks: the running
  # note left for fable is ignored by git and is a journal rather than
  # a document - one heading per round, the same headings every round -
  # so linting it here made the preflight red for something CI never
  # sees, and a check that is always red is a check nobody runs.
  # A library fetched to be measured against is the same case from the
  # other end. `.msl/` is the standard library, git-ignored and written
  # by somebody else, and its release notes carry a thousand duplicate
  # headings: a desk that had run `library check` went red on prose no
  # commit here can mend, while CI - which has no such directory when
  # it lints - stayed green. Whatever the check ignores it ignores in
  # both halves, or the two verdicts are not the same verdict.
  optional_step "Markdown, JSON and YAML" npx \
    npx --yes prettier@3.9.6 --check "**/*.{md,json,yaml,yml}" --log-level warn \
    --ignore-path .gitignore
  optional_step "Markdown style" npx \
    npx --yes markdownlint-cli2@0.23.2 "**/*.md" "!target" "!.msl" \
    "!QUESTION_FOR_FABLE.md" "!QUESTION_FOR_FABLE_ARCHIVE.md"
  step "No Cyrillic outside the files that may hold it" python3 scripts/check_cyrillic.py
  optional_step "Unused dependencies" cargo-machete cargo machete
  step "Documentation builds, and every public item has some" \
    env RUSTDOCFLAGS=-Dwarnings cargo doc --workspace --no-deps
fi

printf '\n\033[1m== summary ==\033[0m\n'
if [ "$heavy" -eq 0 ]; then
  printf '\033[33mnot run\033[0m: %s (--heavy)\n' "$heavy_name"
elif [ -d "$library" ] && [[ ! " ${failures[*]:-} " == *"$heavy_name"* ]]; then
  printf '\033[32mpassed\033[0m: %s\n' "$heavy_name"
fi
unchecked=0
for name in "${skipped[@]:-}"; do
  if [ -n "$name" ]; then
    printf '\033[33munchecked\033[0m: %s\n' "$name"
    unchecked=$((unchecked + 1))
  fi
done
if [ "${#failures[@]}" -eq 0 ]; then
  # A summary that says more than was measured is the quiet number this
  # project hunts in the compiler: "everything passes" printed under a
  # step that never ran reads exactly like a full pass.
  if [ "$unchecked" -gt 0 ]; then
    printf '\033[32meverything checked here passes\033[0m; %d step(s) unchecked above - CI decides those\n' "$unchecked"
  elif [ "$quick" -eq 1 ]; then
    printf '\033[32mthe fast checks pass\033[0m - run without --quick before pushing\n'
  else
    printf '\033[32meverything CI checks on one platform passes\033[0m\n'
  fi
  exit 0
fi
for name in "${failures[@]}"; do
  printf '\033[31mfailed\033[0m: %s\n' "$name"
done
exit 1

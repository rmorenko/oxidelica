#!/usr/bin/env bash
# What the library was refused for, gathered into kinds and counted.
#
# Both halves: the models that would not flatten, and the models that
# flattened and then would not run. A barrier is a number from this
# script before a change and a number from it after; a kind that is
# absent prints nothing, which is why the counts are printed as a
# whole list rather than grepped for one name.
#
# The heavy models are left out, exactly as `library_floor.sh` leaves
# them out: their refusals are counted by the scheduled run instead.
# Three known refusals live there - two underdetermined algebraic loops
# and one structurally singular model - and paying forty-five minutes a
# census to be told about them again is the whole reason they were
# carved out.
#
# Usage: scripts/refusals.sh <library directory> [half]
#   half: refused (default), built, both, or unbalanced
#
# The raw report is kept as well as counted. Counting kinds throws the
# model names away, and the names are what a family is mapped from, so
# a shift that wants both used to pay for the pass twice - six minutes
# to learn which kinds, six more to learn who. The report is written to
# the file named by REFUSALS_RAW, or to a name beside the library's in
# the temporary directory, and the path is printed first so that the
# list can be read from the same run that produced the counts.
set -euo pipefail

usage="usage: refusals.sh <library directory> [refused|built|both|unbalanced]"
directory="${1:?$usage}"
half="${2:-refused}"
# An argument this script does not know is a failure, not an empty
# report. A pipe that answers a mistyped question with nothing prints
# the same as a pipe that found nothing, and that reading has cost
# this project three rounds of work already.
case "$half" in
refused | built | both | unbalanced) ;;
*)
    echo "refusals.sh: unknown half \`$half'" >&2
    echo "$usage" >&2
    exit 2
    ;;
esac
cd "$(dirname "$0")/.."

raw="${REFUSALS_RAW:-${TMPDIR:-/tmp}/refusals-raw.txt}"
report="$(./target/release/oxidelica library check --without scripts/heavy_models.txt "$directory" --refused)"
printf '%s\n' "$report" >"$raw"
echo "=== the raw report is in $raw ==="

kinds() {
    # The message with the model name and the quoted particulars taken
    # out, so that one wording of one barrier counts as one kind. A
    # message that lists the unknowns of an unbalanced model names
    # thousands of them, and the list is cut off: what is being
    # counted is the kind of barrier, not the model behind it.
    #
    # The flat model's own particulars are taken out as well, because
    # they split one barrier into rows of one: the model's name at the
    # head of a message, the dump of the equation a singular subset
    # named, the parameter that happened to come first, the variable
    # under a `der`, and the list of names an unbalanced model or a
    # loop prints. Measured on the census of 18 October, the run half
    # went from 112 rows, 91 of them singles, to 31 rows over the same
    # 163 models.
    sed -E 's/^Modelica\.[A-Za-z0-9_.]*: //' |
        sed -E 's/(the )?equation .* (constrains no state|needs|that determines)/\1equation E \2/' |
        sed -E 's/(index reduction cannot help),.*/\1/' |
        sed -E 's/parameter [A-Za-z0-9_.]+(\[[^]]*\])? has no value/parameter X has no value/' |
        sed -E 's/^der\([^)]*\)+: /der(X): /' |
        sed -E 's/(nothing determines|nothing is left for) .*/\1 [...]/' |
        sed -E 's/(than the run so far) - .*/\1/' |
        sed "s/\`[^\`]*\`/\`X\`/g" |
        sed -E 's/ \[.*/ [...]/' |
        sed 's/[0-9][0-9]*/N/g' |
        cut -c1-120 |
        sort | uniq -c | sort -rn
}

# The largest family of all, split along the two axes that are already
# printed: by how far the balance misses and which way, and by the
# chapter the model comes from. A count is taken with the sign because
# too few equations and too many are different illnesses; the chapter
# is there because a hundred models of one chapter behind one figure
# are one shared component rather than a hundred illnesses.
# Every refusal already prints both the counts and the names the
# matching could not pair, so how many names were named can be held
# against how far the balance misses without the compiler being
# touched. The two readings are different illnesses and want
# different work. Named exactly as many as the deficit, and the model
# is honestly short of that many equations - the barrier is whatever
# does not write them. Named more than the deficit, and the equations
# may well be there: the matching saw the names and could not pair
# them, and the barrier is in what it can reach through.
#
# The names are the six the message prints plus the tail it counts,
# `and N more`, which is why both are read.
unbalanced() {
    echo "$report" | awk -F'\t' '
        $1 ~ /^  built/ && $2 ~ /unbalanced model/ {
            split($1, a, " ")
            match($2, /[0-9]+ algebraic/); eqs = substr($2, RSTART) + 0
            match($2, /[0-9]+ unknown/);   unk = substr($2, RSTART) + 0
            # What the refusal named. The list follows the last
            # semicolon and the kind that introduces it, its entries
            # separated by commas, with any remainder counted off.
            tail = $2
            sub(/^.*(nothing determines|nothing is left for) /, "", tail)
            more = 0
            if (match(tail, / and [0-9]+ more$/)) {
                more = substr(tail, RSTART + 5) + 0
                tail = substr(tail, 1, RSTART - 1)
            }
            named = more
            if (tail != "") { named += split(tail, _ignored, ", ") }
            deficit = eqs - unk; if (deficit < 0) deficit = -deficit
            reading = (named > deficit) ? "matching-fell-short" : "honestly-short"
            printf "%+d\t%s\t%d\t%d\t%s\n", eqs - unk, a[2], named, deficit, reading
        }'
}

if [ "$half" = unbalanced ]; then
    echo "=== how far the balance misses ==="
    unbalanced | cut -f1 | sort -n | uniq -c
    echo "=== how far it misses, by chapter ==="
    unbalanced | awk -F'[\t.]' '{ print $1, $3 }' | sort | uniq -c | sort -rn
    echo "=== named against deficit ==="
    unbalanced | cut -f5 | sort | uniq -c | sort -rn
    echo "=== the matching fell short, by chapter ==="
    unbalanced | awk -F'\t' '$5 == "matching-fell-short" { print $2 }' |
        awk -F. '{ print $1 "." $2 }' | sort | uniq -c | sort -rn
    echo "=== honestly short, by chapter ==="
    unbalanced | awk -F'\t' '$5 == "honestly-short" { print $2 }' |
        awk -F. '{ print $1 "." $2 }' | sort | uniq -c | sort -rn
fi
if [ "$half" = refused ] || [ "$half" = both ]; then
    echo "=== would not flatten ==="
    echo "$report" | sed -n 's/^  refused  [^	]*	//p' | kinds
fi
if [ "$half" = built ] || [ "$half" = both ]; then
    echo "=== flattened, would not run ==="
    echo "$report" | sed -n 's/^  built    [^	]*	//p' | kinds
    # The parameter-without-value family, split the way the numerical
    # queue was split out. A service class - a `Utilities`, a
    # `BaseClasses`, an `Interfaces`, a `Components` - is written to be
    # finished by whoever instantiates it: its parameters are unbound
    # on purpose and a compiler that refuses it is right. Counted in
    # with the rest, they read as a queue of work that does not exist,
    # and the row has been read that way for several shifts.
    #
    # Both wordings are gathered, because the counter splits this
    # family by its spelling: `parameter X has no value` and `cannot
    # evaluate parameters` are one illness at two depths.
    echo "=== a parameter without a value, by whose fault ==="
    echo "$report" |
        awk -F'	' '
            $1 ~ /^  built/ &&
            ($2 ~ /parameter .* has no value/ || $2 ~ /cannot evaluate parameters/) {
                split($1, a, " ")
                where = (a[2] ~ /\.(Utilities|BaseClasses|Interfaces|Components|ExampleUtilities|OpAmpCircuits)\./) \
                    ? "service class (refusing rightly)" : "a model of its own (the queue)"
                print where
            }' |
        sort | uniq -c | sort -rn
    # The structurally singular row, split the same way and for the
    # same reason. A name the check marks `(part)` is a piece of a
    # circuit left open on purpose - an unconnected pin whose flow is
    # set to zero, with nothing to drive its potential - and refusing
    # it is right. Counted in with the rest, the row reads as more
    # work than there is. Not counted: the two counted halves above
    # stay as they were, so censuses taken across commits still diff.
    echo "=== structurally singular, by whose fault ==="
    echo "$report" |
        awk -F'	' '
            $1 ~ /^  built/ && $2 ~ /structurally singular/ {
                split($1, a, " ")
                print (a[3] == "(part)") ? "part (refusing rightly)" : "a model of its own (the queue)"
            }' |
        sort | uniq -c | sort -rn
    # A name the check marks `(part)` has neither an `experiment` nor
    # the Example icon: it is not written to be run alone, and is in
    # the queue only until somebody reads the mark.
    echo "=== and the queue by name ==="
    echo "$report" |
        awk -F'	' '
            $1 ~ /^  built/ &&
            ($2 ~ /parameter .* has no value/ || $2 ~ /cannot evaluate parameters/) {
                split($1, a, " ")
                if (a[2] !~ /\.(Utilities|BaseClasses|Interfaces|Components|ExampleUtilities|OpAmpCircuits)\./) {
                    part = (a[3] == "(part)") ? " (part)" : ""
                    print "  " a[2] part "	" substr($2, 1, 70)
                }
            }' | sort
fi

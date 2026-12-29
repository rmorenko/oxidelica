# Working on Oxidelica

Notes for anyone, human or otherwise, picking the project up. What the
project _is_ belongs in [README.md](README.md) and
[docs/CONCEPT.md](docs/CONCEPT.md); this is about how work on it is
done, and mostly it is the things that were learned by getting them
wrong.

## What counts as progress

The measure is how much of the Modelica Standard Library this compiler
can actually run, not how much of the specification is nominally
covered. `scripts/library_floor.sh <library>` prints three numbers -
files read, models flattened, models run - and holds them against
floors it will not let drop. Quote the numbers before and after a
change; a change that moves none of them should say why it was worth
making anyway.

A commit that moves the numbers moves the floors in the same commit -
when the runner is the one that printed them. This was learned the
hard way: twenty-three models were won over a session and the floors
left where they were, so a regression giving all twenty-three back
would have passed CI without a word. A ratchet that is not wound is
not a ratchet. There are five floors and the runnable pair is easy to
forget - take all five from one run of the script rather than from
what the commit messages said. Where only the desk has counted the
tree, the two halves part: the change lands in its own commit and the
floors follow in the next, after the judge has printed. Twice an order
to wind the ratchet from a desk print was written and struck before it
ran, because this line was read without the one below it.

And the floor is raised whenever a measurement comes out above it, not
only when the shift's own change is what raised it. The ratchet as
first written guarded against a fall and said nothing about a base
that had risen on its own, so the floors sat at 510 while the corpus
had long counted 512 and the build machine 514: every shift measured
before and after its own edit, saw the same two numbers, and never
looked at what the floor stood on. A ratchet that has fallen behind
reality does not measure, it merely exists - a regression of four
models would have passed without a word. Where the two machines
disagree, name the difference model by model and set the floor from
the lower of them.

A floor rises to what the runner has printed, not ahead of it. A desk
pair taken on a tree the runner has not yet counted is a reason to
wait for the runner's number, not a licence to move the floor to the
desk's: the two machines already differ by a swinging model, and a
floor set on the desk alone can turn the next commit red for a
difference nobody changed.

Something long is started so that it outlives the shell and not the
shift. A census died with its shell and cost four minutes; a measure
that outlived its shift burned two cores for five hours. The two
requirements do not argue: `nohup ... </dev/null &` with the job
disowned for the start, and a sweep for orphans at the end. Not
`setsid`, which macOS does not have at all - a start written with it
dies immediately and reads exactly like a run that finished.

A script that is running is not edited. Bash reads a script as it
goes, so a line changed under a pass that has twenty minutes of models
still to print is read at the wrong offset when the models end, and
the pass dies with a syntax error at its last step. That cost a whole
corpus pass. Run a long measurement from a copy of the script, or
edit only after it has finished.

A change that gives a name a definition changes which states index
reduction keeps, and that is what to measure - not the number of
models. Three shifts running, a rule true in itself cost models with
no explanation: `sign` for `der(abs(x))`, "what a `when` assigns does
not move", and narrowing the skip so a connection still defines its
other side. The instrument settles it in one run - print the demoted
victim at each reduction and diff the lists:

```text
Pendulum        off: 6 victims   on: 1
DoublePendulum  off: 13 victims  on: 10
```

And the census will not show it. That change cost nine models and the
refusal counts by kind moved not at all: the nine scattered one apiece
into kinds that already existed. So the instruments are a hierarchy,
and picking the wrong one reads as "no harm done". The floors catch a
total that drops. The census catches a family that moves from one wall
to another. A diffuse loss - a handful of models each failing
differently - is caught by nothing but the list of which models run,
diffed before against after. For a change that adds a definition, that
diff is the witness; the census is not.

Definitions are how reduction decides what it can reach through, so
supplying one takes a variable out of the running as a state. The
three hundred and ninety-one models that run stand on the present
choice. So a definition-adding change is not wrong for costing models,
and not right for taking a small one: measure the victims, and if they
move, the change is a different compiler rather than a fix.

The small suite has a blind spot, and it is worth naming rather than
discovering twice. A change on a path that only switches on at
complexity cannot be guarded by a small model: reading
`derivative(zeroDerivative = ...)` matters only when the body is too
hard to differentiate, and a body simple enough to write in a test is
simple enough that the rule is never reached. For those changes the
only witness is the corpus census, and the commit should say so
outright instead of implying a test exists.

A rule that is true locally is not safe for a pass that outlives the
locality. What a `when` assigns holds between events, so its
derivative there is zero - true, and useless: index reduction demotes
a state on the strength of that zero and has built something that
stops being true the moment the clause fires. Measured, it cost two
models while the totals did not move. The same shape as `sign(x)` for
`der(abs(x))`, which is right except at the one point the models care
about. The narrow form of the same rule is in the tree, and the
difference is what the zero is asked to carry. Where it let index
reduction demote a state, it cost two models; where it only answers
for a name that `when` alone assigns and that is no unknown of the
continuous system, nothing demotes on it and the supply cycle stops
refusing. Measured on a quiet machine, off and on and off again:
four models won - `Nor`, `Spice3BenchmarkMosfetCharacterization` and
both `Test33` - none lost, the lists equal to the line, and the
drift of the two off halves wider than the difference between them
(29dd011, judge 973 / 815 and runnable 855 / 768). Before using a
rule, ask what outlives it - and what leans on it.

A rule that is right everywhere beats one that is right almost
everywhere, even where the second is what other tools do. `abs` under
a derivative could have taken `sign(x)*der(x)`, which is wrong at
exactly zero - and zero is not a corner physical models avoid, it is
where they work: a relay switching, friction breaking away, a gap
closing, a flow reversing. The rule taken instead says nothing about
`abs`: whatever does not move has a derivative of zero. Narrower,
true everywhere, and it generalises past the case that prompted it.

Anything that survives flattening carries the flat model's names. A
call left standing, a body left for the walk, a parameter put off to
the run - each is named as the flat model names it and never as the
class that wrote it did. Two rules already said half of this from
different ends: a name shortened to its tail is a guess, and a
measuring pipe does not trim its own output. A name that lost its
prefix is the same guess from the other end, and with the invariant
stated the fourth appearance of the aggregate fault reads as a
violation of it rather than as a fresh puzzle.

A name shortened to its tail is a guess, not a resolution. Twice now
the same fault: a namesake of `fill` took the built-in's shape, and a
derivative rule was matched by the last part of a dotted name, which
would have given anybody's own `sin` the built-in's derivative. Both
give a wrong number where a refusal was owed, and a wrong number is
the worst thing this compiler can do. What resolution looks like here
is an empty head - `.sin`, the compiler's own function with its path
resolved away - and anything with a path still on it belongs to
whoever wrote it. If a name has to be shortened to be recognised, the
lookup is in the wrong place. Third time, the same breed wearing a
different coat: a record table narrowed by whether the key contains
`].` is a test of _who wrote the entry_ dressed as a test of what the
name is, because the writer that must be excluded is the only one that
reads dimensions. When a test on the spelling of a name stands in for
a fact the structure does not record, the fix is to make the structure
record it.

When two readings of a value are both true, ask where the value came
from. Three times in a month the same breed wore a different coat, and
each time it read as a fresh puzzle: a record's constants counted two
ways, both right, because a constructor writes none and a name written
out whole writes them all; a record table narrowed by whether its key
held `].`, which is a test of who wrote the entry dressed as a test of
what the name is; a table answering two different questions at two
different times. The question in all three is not which reading is
right - both are - but which writer produced the value, and a reading
that cannot see the writer cannot choose. Picking one of the two cost
nine models in a shift. Where the structure does not record the
origin, make it record the origin rather than finding a cleverer test
on the spelling.

Two numbers are comparable only if the same binary produced them. A
lookup was recorded as firing nowhere, then as costing thirteen
models: the difference was two builds mistaken for one. Put the change
behind an environment switch and run the corpus twice from one binary,
so that the only thing that differs between the numbers is the thing
being measured.

And a pair compares the time of both halves, not the lists alone. Two
changes in one week made the run half a quarter dearer and passed
their pairs with victims 0: one of them let six models through a wall
of parameters into index reduction, where each burned minutes and was
refused at 0 points - and a refusal adds nothing to any list or work
counter, so the lists came back identical while the minutes piled up.
The witness is the `time:` line the corpus prints for each half, so a
pair quotes it from both runs beside the lists, and a "victims 0"
without those seconds is half a measurement. CI's run-over-flatten
band judges the same thing, but it judges it a commit late.

What a pair costs is a question with a standing answer, given by Roman
on 26 October: a change goes in without a word of his own when all
three hold. The run lists of both halves agree line for line, not only
in their count. The run half is no more than 6% dearer, taken from a
pair made with one binary, the halves one after the other, and counted
from the off half. And the models that made it dearer are named, with
why. Miss any of the three and the change goes to the park and the
question to him, as before: victims go to him at any price, and more
than 6% goes to him whatever it wins. The rule is about the run half.
A flattening half that moves visibly is a finding of its own, carried
as a question rather than hidden under the six percent.

A centre of a work counter has a standing answer of its own, given by
Roman on 14 November. When a pair is clean (lists equal apart from what it
wins, no victims) and moves a centre by less than 5%, the centre follows
the pair's print in the same commit. The band stays as it is, and the
comment above the centre names both files and both numbers. At 5% or
more, the question goes to him. A hit of a cache counts as the lookups it
saves, so a cache does not move the names centre at all.

The six percent is counted in minutes of the run half, not in the
counters of work. The counters are the better instrument for lists and
for victims, where they are exact and the two halves of a pair agree on
them byte for byte. They are not the instrument for price, because work
a change adds is not always work the counters count. Measuring with an
instrument that does not register the quantity is not a second opinion;
it is no measurement - so ask the line what it counts before reading a
nothing out of it. The example this note was written on no longer
serves: a stack of four keys that won `BranchingPipes3` showed `work:`
moved by nothing but that model's own - 526 points, 2565 Newton steps,
7 Jacobians - while the clock showed sixteen percent, twelve of it
after the flattening drift was taken out (/tmp/m579/p3_off.txt and
p3_on.txt, 4 November); the damped trials it was spent on were not
Newton iterations and no counter saw them. Thirty-one minutes after
this paragraph was written, `6280c260` gave them one, documented at
`work.rs:34` as counted apart for exactly that reason and tested at
`cli.rs:746`, and the line now ends `jacobians apart, damped`. The
warning stands; its example does not, and it was carried for five weeks
as though it did. And minutes are
what is spent: the heavy job's ceiling of 240 and the library job's of
180 are both in minutes. The drift of the run half between halves of
equal work is about two percent, measured, so a figure above that is
the change and not the desk.

Reproduce small before measuring large. Three shifts went on the
corpus at five minutes a run, reasoning about shapes from the outside,
for a fault that a twelve-line model showed in one second - and the
small model then served as the test. If a family of models refuses for
one reason, write the smallest model that refuses the same way and
work there.

One corpus run gives both halves. `library check --list` prints the
flattened list and the run list in a single pass; taking flat and ran
is two runs at most, not four, and diffing before against after needs
one baseline file, not a fresh run each time. Watch the example filter
too - a `--list` that returned 1182 lines for 1043 examples was
catching helpers like `BusUsage_Utilities.Part` that are not examples.

Match the instrument to the question. The full corpus is for shipping
and for the diff of which models run; asking what became of _one_
model is `library check <library> --only <Class>`, which answers in
under a second what the corpus answers in six minutes. Four corpus
runs to learn the fate of one name is a habit rather than a
measurement. The ladder, smallest first: a small model shows the
mechanism, one corpus model shows a single victim's fate, the census
shows a family moving, the diff of run lists shows a scattered loss,
the floors show the total.

Point the instrument at the root of the corpus, not at a subtree of
it. `--only <Class>` run against `.msl/Modelica` sees a library cut
off from its siblings, and what comes back is `unknown base class` -
a refusal about the context rather than about the model, which reads
exactly like "the change under test had nothing to do with it". The
root is `.msl`. This cost a shift's reading before it was caught, and
it was caught by comparing the two roots rather than by believing the
first number.

`oxidelica library check <library>` ranks what the library stumbles
over, commonest first. That ranking is the work queue. Take the top of
it, not whatever is most interesting.

## Before pushing

`scripts/preflight.sh` runs on one machine what CI's checks run between
them, and stops the round trip of pushing, waiting several minutes and
finding out a linter had something to say. `--quick` is the fast half
while a change is still moving.

CI is _twelve_ jobs on a push, out of ten written in
`.github/workflows/ci.yml`: one that works out what the push touched
and gates the rest, the tests on three platforms, the library floor in
three, the heavy models in three more, the advisories, and a coverage
and linters job holding a 92.5% line threshold that is easy to forget
until it turns a commit red. This note said six for a long time, and
its own next sentence then made eight of them: a reader counting green
marks against the number had no way to be right. The heavy three are
skipped on a push and taken on the schedule, so nine green and three
skipped is what a full push run looks like (48605445139, 10 December).

The library floor is itself three jobs since 2026-10-13: a main pass, a
pass of the dear models in `scripts/dear_models.txt`, and a judge under
the old name that adds the two up and holds the sum, refusing a model
that neither pass read.

Coverage is measured by `scripts/coverage.sh --summary-only`. Write
its output to a file rather than piping it to `tail`, which eats it.

`cargo build` and `cargo test` passing is not the same as CI passing,
and the difference is the linters and the coverage floor. Clippy's
lints are warnings on a local build and errors under CI's `-D
warnings`, so a change can be green on the desk and red three commits
later on the server - which is exactly what a refactor does, since
turning owned locals into borrowed arguments leaves `&x` where `x` is
now wanted, sixty times over. The coverage floor catches the other
half: three hundred new lines with two tests over them will hold every
threshold this project measures and still turn the build red.

Both are in `scripts/preflight.sh`, along with the formatters that
check the prose. Run it before pushing rather than after; the round
trip of ten red commits was paid for once already, and three more went
red for a note whose emphasis was written with the wrong character.

Editing a note counts. The Markdown is held to a style, and a commit
that only touches `AGENTS.md` can turn the build red exactly as a
commit touching the compiler can.

A corpus pair may stand in for the library step of preflight, and
only on three conditions, each of them checkable: the pair was taken
with one binary built from the final tree; nothing that the step
measures - compiler, scripts, floors - changed after it; and the
mark that claims the substitution names the files of both halves.
A pair like that is the same measurement made minutes earlier, and
repeating it buys forty minutes of nothing. The substitution covers
the library step alone - the linters, the coverage and the prose
still run. A substitution missing any of the three conditions is
not a judgement but a skipped step, and the summary already refuses
to call a skipped step a pass.

## Finding out why a model will not run

`oxidelica why <model> <variable>` says where a variable's value was
meant to come from: the declaration, the binding, the start attribute,
every equation and `when` naming it, and what the compiler in the end
made of it. It takes a file or a class of the libraries, so a
standard-library model can be asked about directly. A record is
answered field by field, which is where values usually go missing.

This replaced the routine of writing a throwaway model, adding
`eprintln!` to the flattener, rebuilding, and taking it all out again.
Where it does not answer the question, the fix is usually to make it
answer the question rather than to go back to the printlns.

Shrink the failing model rather than growing a synthetic one. A
synthetic model tests the layer you already imagined: seven of them
were written against a refusal about redeclared media, all seven
passed, and the bug turned out to be in the record builder, where no
redeclaration layer goes. Throwing components out of the real model
while the refusal survives leads to the layer that could not be
imagined.

`OXIDELICA_WHERE=1` puts the file and line on a compiler refusal, which
answers which of the several places raising a message raised this one.
A debugger was measured against this and lost: it has no Rust plugin
here, so `String` and `Expr` read as addresses. It answers "where" and
not "what", and "where" is the cheaper half to build in.

## Refusals

A refusal must name what it refused. "Subscripts survive flattening
only as scalars" hid a named argument for weeks; saying _which_
construction was found is what uncovered it. The same went for the
parameters a model could not evaluate: a list printed in the
compiler's inner spelling of the expressions said far less than naming
the one variable nothing gives a value to.

Guessing is worse than refusing. A value quietly defaulted to zero is
a wrong answer presented as a right one, and every one of those found
so far had been silently wrong for a long time.

So `unwrap_or(0.0)` does not stand in the path of a value. Where an
evaluation can fail, the failure is either a refusal naming what
failed, or a `NaN` that a later reader turns into one - never a zero.
The idiom has cost the project three wrong answers found one at a
time. A discrete start nobody could work out drew 0.5 from every
`Xorshift64star` generator on every tick. A walked body's unassigned
output answered 0. A start written as `core1(H(start = HStart[1]))`
kept its subscript through flattening, and the values the pivot reads
took it as zero without a word. At the time of writing, `crates/`
holds 16 `unwrap_or(0.0)` against one `unwrap_or(f64::NAN)`. Some of
those are honest: the start time of an experiment that names none,
the depth axis of a plot that has two. Each one that is not honest is
a zero waiting for a model to lean on it. A new one is written only
with a comment saying why zero is the value and not the absence of
one.

A number has a unit and a boundary. Saying what a family counts, say
what the count is of - models, rows of the register, lines of output,
occurrences in a file - and over which set it was taken. Five times
running the total agreed while the parts did not, and each time the
next shift planned from the wrong parts: rows given as models, lines
of the register given as models, a split by library given as a split
by what a loop contained, eighteen of one kind and three of another
called by a single name, and a name found by grep in a file with
sections credited to the whole file. A total that agrees while its
parts disagree is a coincidence and not a confirmation. A name found
by grep belongs to its section, not to the file.

## A census entry is not a family

The run half's census is read by counting kinds, and a kind that
counts high is not therefore one cause. Measured on the library at
733 flatten / 334 run: 71 models refused as unbalanced, of which the
machine-shaped ones - `airGap`, `pin_ap`, `fire_n` - are 13. The
machine chain and the census's top entry are not the same family, and
work aimed at the top of the list would not have reached the machines.

The reverse also happens: a whole entry can be emptied without a model
moving. The nine `$initial` refusals were one cause, one line, and the
entry is now absent from the census - and the nine models still do not
run, because behind the refusal that named the compiler's own name
stood an algebraic loop that diverges. A kind removed is worth
recording as a kind removed, and the run count is a separate claim
that needs its own number.

The general shape: the census counts refusals, and one model has one
refusal at a time - the first one it meets. Emptying an entry uncovers
whatever stood behind it, which may be a wall of its own. Expect the
first number to move only when the last wall in a model's way falls,
and say which of the two a change was.

## Measuring a barrier

A barrier is a pair of numbers from one pipe: how many models stood at
it before a change, and how many stand at it after. `scripts/refusals.sh`
is that pipe, and it prints both halves - the models that would not
flatten and the models that flattened and would not run - because a
plan made from one half alone is made half blind.

A zero counts only where the same pipe can print something other than
zero. This rule is written because of what happened without it: a
barrier was measured for three rounds of work with
`./scripts/why_not.sh`, a script that does not exist. The shell said
so on stderr, the measuring command sent stderr to `/dev/null`, `grep
-c` counted an empty input, and `0` was printed and read as "the
barrier is gone". It had not moved at all: the true count was the same
before and after, and three rounds of work were built on the reading.

So: a measuring pipe does not silence stderr. A script lives in
`scripts/` under `set -euo pipefail`, where a missing file is a
failure and not a zero. And before a number is believed to have fallen
to nothing, the same command is run on unchanged code to see it print
the number it is supposed to have removed.

There is a fourth way of the same breed, and it costs a whole
measurement rather than a number: an argument that is empty. A census
was run with a variable that had never been set, the command took it
for no argument at all, and what came back was a report about nothing
wearing the shape of a report about everything. The three above are
about a number that is wrong; this one is about a measurement that was
never made. So an argument is checked to be non-empty before the pipe
is believed, the same way a script is checked to exist.

And there is a fifth, which no check on the pipe can catch, because it
happens after the pipe has done its work: a number recalled instead of
read. A report said a row held sixty-five models; the instrument had
printed something else, and the figure came from memory of an earlier
pass. The conclusion drawn from it happened to survive, which is the
trap - a retelling that lands near the truth reads exactly like a
measurement. So a number in a report is only what the instrument
printed, and it is quoted beside the file it was printed into, so that
a reader can go and look. A number without that file beside it is a
guess however confident the hand that wrote it.

And a key that can be forgotten belongs in the default. `--without
scripts/heavy_models.txt` was left off a corpus pass and eleven minutes
went on three giants that were carved out precisely so nobody would
wait for them. The instrument was right and the hand was wrong, which
is the definition of a trap rather than of a mistake: the main pass
should exclude the carved-out set of its own accord, with the key kept
for the run that wants them back.

And ask the instrument what it counts before reading meaning out of
it. `read N of M models` counts the models that have _finished_, not
the ones that have been started, so a check with one model wedged
shows a count that climbs and then stops - which reads exactly like a
check stuck in the half it has already left. An hour went on looking
for a stall in flattening while the run half was the half that hung.
A counter's wording is not its definition; the definition is in the
line that increments it.

### Every phase of a run has a size

A measurement that can be taken to a hundred gigabytes by one model
is not a measurement, it is a wager on which models happen to be in
the corpus. And the wager is laid by the _next_ change rather than by
the one that built the unbounded phase: a fix that lets new models
reach a phase with no ceiling loses the whole pass and the machine
with it, and reads as though the fix were at fault.

So a phase whose work is not bounded by something the compiler
already holds - the number of equations, the number of branches -
gets a ceiling of its own, and the refusal at that ceiling names the
model and where in the run it stood. The event iteration inside one
event was bounded from the start and it was not enough: a model that
settles every event and immediately raises another creeps forward by
whatever the step size has fallen to, and each event there is
perfectly well behaved. The bound that catches it counts events
against a fixed stretch of time rather than against an instant,
because the spacing a chattering model creeps by is not a number
anybody can choose an epsilon against.

### A chain is taken whole or not at all

A probe sometimes shows that one barrier stands on another, and that
one on a third: remove the first and the model dies one step later,
in the same family, for the same underlying reason. Four such links
were found in an afternoon on a single parameter of a water tank.

Do not take such a chain apart a link at a time, measuring after each
and reverting what measures zero. A link removed from the middle of a
chain moves no number by construction - the model still dies, one
step further along - and reverting it throws away the only work that
was actually done.

Instead: walk the chain to its end with the probe first, keeping each
removal local and unrecorded, until the model either runs or reaches
something that is not the same family. Write the list of links down.
Then take the chain as one series, with the thresholds moved once at
its end, and the numbers in the message the numbers of the whole
chain.

A zero on a link of a mapped chain is not grounds for reverting the
link. What is grounds for reverting is a chain that was not walked to
its end - because then nobody knows whether it has one.

### A list of work is finished, not sampled

Where the work arrives as a numbered list, every number is answered
before the shift is reported: taken with its number, or measured and
written down with what it cost, or named as parked with the reason.
A pause in the middle to report progress is not the end of the list -
the next thing after reporting is the next number.

What is never done is picking the interesting ones. The dull number
is where the surprise usually is, and a list half-done is a list
whose remainder nobody can plan against.

A chain deeper than five links takes its map to a second reader. Not
because the walk is beyond one pair of hands: because ten links held
in one head are ten chances at the same blind spot, and by the fifth
the map is already written - which is the expensive half of asking.
The map goes as it is: every link numbered, what was taken and on
what number, what was parked and why, and the last measurement made
rather than the last guess.

## Counting kinds, and what the count cannot see

`refusals.sh` counts kinds of refusal, and the ranking it prints is
the work queue. It has a blind spot worth stating outright: it reads
the _text_ of a refusal, and a probe reads the _layer_ the refusal
comes from. One family whose message quotes whichever parameter came
first is ten kinds to the counter and one layer to the probe.

So: the count of kinds is a lower bound on the number of families,
and probing is the upper one. The gap between them is the work. A
half of the register that looks like nothing but singles may be one
family that has not been probed yet - which is exactly what the first
batch of singles found, ten notes on one layer.

Which leaves the method for singles standing but narrowed: it is for
where probing has actually put models in different layers, not for
wherever the counter shows a column of ones. Probe first, then
decide which method the batch wants.

## The register is an instrument, not a report

`refusals.sh` costs five and a half minutes now, which changes what it
is for. It used to be a thing done once a stage, to decide what to work
on next. It is cheap enough to be a measurement.

Two uses follow, and both were learned by doing them:

**Before and after a series, to see a family move.** Two adjacent
censuses say what one cannot: taking the derivative's input count made
the `derivative takes N inputs` row (9) vanish and the `arrays of N and
M do not fit` row go from 8 to 17. The same nine models, one floor up.
No count of models could have shown that, and neither could reading the
diff.

**After a fix, to see where a family went.** A repair that takes a
family one storey up moves no count at all - the models still refuse,
at the next wall. The register is the only instrument that shows it:
the row that named the old wall empties, and another fills by the same
number. That is how nine `nXi` models were followed from a derivative's
input count to `arrays of N and M do not fit`. Without it, a shift's
work on a chain looks like a shift with nothing to show.

**Before and after a pure move, to prove it was one.** A refactor that
moves code and changes nothing must leave the register identical line
for line. If a row moves, the move was not pure - something was
improved or broken on the way, and the difference is the finding. This
is a stronger check than the tests, which only know what someone
thought to ask about; the register asks the whole library at once.

**Against a reading of itself, because a kind is a row and not a
family.** Two rows may carry the same words: the register holds both
`unknown variable X` and `unknown variable X in equation`. Read as one
row, the count went 21 to 41 and twenty models looked new. Added
together, the two went 45 to 48 - a growth of three, the rest being
one row draining into the other as models travel past a wall. A shift
that had read the single row would have gone looking for seventeen
models that never existed.

So the rule before choosing work from the register: add the rows that
mean the same thing, and only then read the number. The counter splits
a family by its wording, and the wording is not the family - which is
the same blind spot named above, seen now from the other side. It is
worth stating twice because the first statement did not stop it.

## A document may be lowered on one counterexample

A claim this repository makes about itself - a chapter marked Full in
the coverage map, a sentence in a document saying what the compiler
does - is a claim like any other, and a single probe that contradicts
it settles the matter. Lower it in the same shift, name the probe
beside the new wording, and say so in the chapter. No word from Roman
is needed for that, and waiting for one leaves a known untruth standing
in a document the outside reads.

Raising a claim is not the same act and still goes through him. The
asymmetry is not caution but logic: one counterexample refutes "this
works", and no number of passing examples proves it. A probe that
passes shows that one case passed; a chapter is a statement about all
of them. So a status may fall on evidence a shift holds in its hand,
and may rise only on a judgement somebody else makes.

Three bounds on the lowering. The evidence is a probe or a test named
in place, small enough that the next reader can run it - not "measured
and found wanting". The correction is a correction and not work: a
status moved and a defect named is a correction, a chapter rewritten is
a shift of its own. And nothing that changes behaviour travels with it

- floors, bands, ceilings, model lists and code are untouched by this
  rule, which is about what a document says and never about what the
  compiler does.

Measured on 16 October. Chapter 17, state machines, had stood at Full
since the map was written. Four probes in twenty minutes found parallel
automata in one class refused with "one initial state too many", an
empty state block refused, a state entered with a reset reading its
start rather than its previous value, and the specification's own
example 17.1 failing. The status had survived a month and 790 commits
because nobody's work was steered by it, and the first hour anybody
spent probing it brought it down. Probe the confident chapters first:
"Partial" says honestly that something is missing, while "Full" closes
the question and stops it being asked.

## A cancelled run is not a passed run

CI's verdict is read from a run that finished, not from the absence of
a red mark. A cancelled or superseded run leaves the same blank space
on the page as a green one, and a commit pushed on that reading has
been checked by nobody.

`scripts/preflight.sh` before pushing is what makes this cheap to
live with: the local answer is known before the remote one is asked
for, so a cancelled run means the next push covers it rather than
meaning something has to be reconstructed.

## When a change makes the compiler slow

Two scars, both paid for in whole shifts.

**A cache trims repeats, not a giant.** The first reach for a slow
path is a table of answers, and it is usually the wrong one. A cache
of _misses_ is worse than useless: it remembers an entry for every
name a library ever writes, which is unbounded, and still pays a hash
on each. Cache hits over a bounded key, or do not cache.

**Sort the tests by price, and judge cheaply first.** The giant that
cost a shift was neither a missing gate nor a missing cache: it was
the order of the tests. Minting a medium's constant asked for the
value - which gathers a whole package - before asking whether the
declaration had a unit at all, which is one comparison over one
class. `T_default` has no unit, was asked forty thousand times over
one model, and paid the full price each time to hear a cheap "no".
The same rule as the refusal that costs nothing: a test that can say
no for free says it first.

And the stopping rule for either: the library check returns to its
usual eleven minutes, and the counts outside the layer that changed
are identical to the digit. A change that slows models with nothing
to do with it changed the hot path for everybody, whatever it was
meant to touch. Narrow the pipe while hunting - a handful of models
from the chain plus a handful of controls, timed one by one - and
spend the full pass once, at the close. Ten forty-minute passes are a
shift.

**Before reaching for a table, ask what makes two askings
different - and then what holds it still.** This is the general form
of the other two, and it was earned three separate times. The wrong
first question is "how do I remember this"; the right one is "which
parts of the world does this answer depend on", and after that "over
what stretch of the run are those parts guaranteed not to move".
This compiler already had three answers to the second question -
`Inlined::open` over one class's instantiation, `StandingNames` over
the life of a registry, `WALKED` cleared with it - and the array
layer's table became simple only once it was given the first of them
as a bracket. A key built without a bracket must name the whole
world; a key inside one names what the bracket does not hold still,
which is usually two things and not twenty.

And the tests are the judge of it, not the clock. A key that was
wrong three times running was called wrong by three different tests,
each naming a dependency the key had missed - the medium on the
mark, the shapes handed in from a class above. A red test on a
performance change is the cheapest possible news.

The same order was got wrong three more times in one shift, all in
the constants layer, and each cost the whole pass: a binding
substituted whole before asking whether it could answer at all; a
package's entire basket substituted before the fixpoint that settles
nearly every constant without substitution; a ledger that remembered
its successes and not its refusals, so every name that was not a
candidate did the dear work again to say so. Eleven minutes to fifty,
three times, one cause.

There is a known one waiting: `DoublePendulum` takes forty-five
seconds on its own, and has for as long as anyone has measured. When
the pass time next presses the ceiling, that is where to start - one
model eating more than most families. The reference numbers for that
judgment: the whole corpus is eleven minutes over 1043 models, and
CI's main library pass ran in forty-four against a ceiling of a hundred
and eighty (48605445139 and `timeout-minutes` at ci.yml:255; the ninety
this note gave was the ceiling before it was raised).
One model taking minutes is a giant, not work that was bought.

And there are now two instruments for it, so that a shift is not spent
hunting with two binaries what one run can say.

`library check <library> --slow N` prints the N dearest models by
name, the flatten half and the run half apart. That is what says
whether a cost is spread over hundreds or sits in five, and which
five. Measured on the whole corpus: the dearest to flatten is
`Spice3BenchmarkFourBitBinaryAdder.FOURBIT` at 66s, then three
`MultiBody.Examples.Loops.Engine1*` at 44 to 53; the dearest to run
are `RollingWheelSetPulling` and `RollingWheelSetDriving` at 54 to
56s, with `Engine1a` beside them. `DoublePendulum` at 23s is no
longer the giant the note above made it - the wheel sets and the
engines are, and MultiBody owns almost the whole list either way.

`scripts/library_floor.sh` holds the time per model by the ratio of
the two halves, running over flattening, to a band of 1.24 to 1.82
(`RATIO_LOW` and `RATIO_HIGH` in `scripts/library_floor.sh`). It was
centred on 2026-11-27 at 1.010, the mean of four judge prints, with a
room of 21% either way, and moved by a factor of 1.499 on 2026-12-29,
when flattening lost a third of its time. Both halves are timed in one pass under one
weather, which cancels out of their ratio and out of neither alone:
the absolute ceilings that stood there before sat inside the build
machine's own band of noise and turned three right commits red in
fifteen hours. The band is the build machine's, and a desk's ratio
runs lower - the preflight holds it to its own band, `DESK_RATIO_LOW`
and `DESK_RATIO_HIGH` - so a red band on the desk alone is read against the
runner before anything is concluded. What the band cannot see is both
halves slowing together, and a regression under about 44%; the
milliseconds are still printed for the eye.

### A giant is carved out with a floor, or not at all

A handful of models can own a measurement. Three `Spice3` benchmarks
took 2693 seconds of a 3757 second run half - seventy-two percent of
the time on three names - which is what walked the library job into
its then ninety minute ceiling, and a cancelled run is a commit nobody
checked. Where what a model measures is the speed of the solver rather
than how much of the library reads, it belongs in a run of its own:
`scripts/heavy_models.txt` names the set, `library check --without`
takes it out of the main pass and `--only-from` makes it the whole of
the scheduled one, from that one file so the two cannot drift.

Two rules go with it, and both are about honesty rather than speed.
A model carved out of a measurement and given no floor has its
regression hidden for ever, so the scheduled run holds the same counts
over exactly that list. And the floors of the main pass come down by
exactly what left, with the arithmetic written where they are set -
`flatten 822 = 819 here + 3 in the scheduled run` - because a number
that fell for a good reason and a number that fell from a regression
look identical a week later.

What does not get carved out is a model that is dear because it checks
an answer. `DynamicPipeEnergyConservationCheck` costs 199 seconds and
stays: a physical check is not a benchmark however dear it is.

And before carving, rule out the weather. A slowdown suspected across
two 91 minute CI runs and a 32 minute local pass turned out to be
nothing - the same models timed one at a time came out at 1598s
against 1643s and 196s against 241s, inside the noise band these notes
already record and on the faster side of it. `--only` on the dearest
models answers that in minutes, where a corpus pass answers it in
half an hour and a bisect in a shift.

## Tests

A bug fix comes with a test that fails without it. Check that it does:
undo the fix, watch the test go red, put it back. A test written after
a fix and never seen to fail has not been shown to test anything.

Prefer a test that checks a number came out right over one that checks
a model flattened. Flattening is not evidence that anything is
correct.

## Asking fable

Some walls are not worth ramming alone. When a cause has survived a
few honest attempts at a local fix - each attempt moving the failure
rather than removing it - that is the sign the question is
architectural, and there is a standing arrangement for those: a
consultation with a stronger model that reads this repository.

The convention is a document, `QUESTION_FOR_FABLE.md` at the
repository root. Append a question to it - the symptom, a reproduction
small enough to quote whole, the trace that establishes the cause, and
what was already tried - then run `scripts/ask_fable.sh`. The script
hands the document to a fresh session of the consulting model, which
studies the code the question names and appends its answer to the same
document. The document is the memory: it carries every earlier
question and answer, so append to it rather than rewriting it, and a
later consultation can build on an earlier one.

Facts before opinions, in the question as everywhere: a quoted trace
is worth more than a paragraph of suspicion, and listing the fixes
already tried saves the answer from recommending them. The document
and its reproductions are scratch, kept out of the repository by
`.gitignore` - which is also what lets them be written in Russian.
Each consultation is a full session on the shared subscription, so it
is for being stuck, not for code review.

## Refactoring

Refactor by friction, not by schedule. The planned rounds are over;
what remains is to cut when the code says it is time, which it does in
three ways:

- a fix had to be threaded through three or more places;
- what you needed was not findable in a file inside a minute;
- a new kind of silent mistake turned up - a walk that skipped a node,
  a catch-all that swallowed a case.

Any of those is the signal. Cut then and there, in the middle of the
feature work, rather than writing it down for a round that may not
come: one step per commit, the thresholds unmoved, the preflight
before the push, exactly as the rounds did it.

Cutting because a file is long is not on the list. Several files
carved this way turned out to need nothing - `check.rs` was already
one function per check, and the component loop in `instantiate` reads
eleven things its neighbours worked out, so naming it would have moved
the names rather than explained them. Say so and move on; a stage that
was considered and left is worth a sentence saying it was considered.

And a line count is not the measure of a top phase. Where a
function's body is a sequence of calls to named phases, read it by how
many phases it has rather than by how many lines they take to call:
the number worth holding down is the number of things happening one
after another, and splitting a sequence in half gives two sequences
and no fewer steps. A stretch of calls, with the comments saying why
each phase is a phase, is a readable function. The criterion is for a
phase that is a blob, never for the list of phases.

The rule has a precondition, and it is worth checking rather than
assuming - the first report that leaned on it got the function it was
about wrong. The joining of connections had come down from eleven
hundred and three lines to two hundred and ninety-five over eight
steps, and every piece it had become carried a name, but a hundred and
forty-two of those lines, eighty-four of them code, were still one
stretch of gathering with nothing naming it: the paths, the names
nothing is joined to, and the two kinds of half seam. So the measure
said to cut that stretch and leave the function, which is the opposite
of what the line count alone said, and it was visible only because the
precondition was read off the body instead of recalled. Cutting the
stretch into seven named phases took the function to a hundred and
seventy-seven lines and the gathering itself to thirty-nine, sixteen of
them code, which is the shape the rule is about.

## Walking an expression

`Expr::map_children` applies a function to each expression one level
down, and `try_map_children` does it for a walk that may refuse. Nearly
every pass is one interesting case and then the same twenty lines of
taking every variant apart and putting it back together; written out
by hand, a variant added to `Expr` is a variant that pass quietly walks
past, which no compiler can see.

Use them for the machinery only. Several walks in this repository stop
at the variants they do not name - they read a subscript and not what
it subscripts, or a call and not a matrix - and that is deliberate,
so they go on saying it themselves. The helper is for the walk that
means "and the same, further down".

A pass that has to _decide_ about a node is another matter, and there
a catch-all is a trap: `const_eval` answering `None`, `shape_of`
naming the node, `to_scalar` reducing it. A variant added to `Expr`
then joins the catch-all silently, and what that looks like from
outside is a dimension that cannot be measured or a value that cannot
be carried, three layers further on. Those match every variant by
name, so the next one has to be decided about rather than absorbed.
A `matches!` asking whether a node is _one of a set_ - is this a
Boolean, is this a list - is not one of these: the question there is
membership, and the catch-all is the answer.

A phase that has been given a ceiling is not thereby a phase somebody
throttled. `MAX_DEPTH = 32` on expression nesting looks exactly like a
conservative number waiting to be raised, and raising it to 48 behind
an environment switch killed the corpus pass with signal nine on the
three hundred and twelfth model, three runs out of three. Before
reading a ceiling as timidity, ask what the phase behind it does per
storey.

And an out-of-memory death wears a costume this project already knows:
a background run that vanishes leaves a truncated file and no process,
which reads exactly like a shell that outlived its job. Two things
tell them apart, and both are cheap. A shell death lands wherever the
shell died, so a run dying on the same model every time is dying of
its own work; and macOS writes the verdict down, in
`/Library/Logs/DiagnosticReports/JetsamEvent-*.ips`, where
`largestProcess` names who was asked to leave.

What does not follow is repeating the corpus pass. A budget is not
spent evenly over a thousand models, it is spent on a handful, and the
handful is nameable from the last lines the dead run printed. One run
each under `--only` with the process's resident size sampled costs a
minute apiece where the pass costs twenty-five, and it separates the
cause from the crowd: at 48, two Fluid base classes went from 238 MB
and 170 MB to 19.0 GB and 20.4 GB while a third from the same tail
cost 1 MB. The growth was a property of two models meeting the depth
rather than of the depth. So when a measurement dies of its own size,
the next instrument is smaller than the one that died, never the same
one again.

## Language

Everything in the repository is English - code, comments, commit
messages, documentation - except files ending `.ru.md` and the Russian
locale. `scripts/check_cyrillic.py` enforces it and runs in CI.

Commit messages are prose, and they explain why the change was worth
making and what was wrong before. Not bullet lists, and no mention of
the tools that happened to be involved.

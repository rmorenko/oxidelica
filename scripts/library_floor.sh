#!/usr/bin/env bash
#
# How much of the standard library this compiler reads, held to a floor.
#
# The numbers this project reports - how many files parse, how many
# example models flatten, how many run - were measured by hand before
# every commit and believed on trust afterwards. Nothing stopped one of
# them going down. This is what stops it.
#
# A floor rather than an exact number: going up is the point, and
# should not need the threshold edited in the same commit.
#
# The run halves differ by a model between the build machine and a
# desk - 342 there against 341 here at the time of writing - so the
# floors are set from the LOWER of the two. Set from the higher, the
# build machine would stay green while every desk went red, which is
# the worst way round for a check nobody can reproduce. The names are
# printed above for exactly this: the difference is one model, and
# subtracting the two lists is how it gets found.
#
# A full measurement is dear - it reads every model of the library -
# so a run of small fixes may be measured once at the end rather than
# after each. What the run may not do is end without measuring: the
# commit that raises the floors names the commits it covers, and the
# numbers it writes are numbers this script printed, not numbers
# anybody expected. A floor raised on an expectation is the same trust
# this script was written to replace.
#
# The time per model is held to a ceiling, one for each half. The
# whole check grows longer as more models pass - a model refused early
# used to cost nothing, and the ones that newly pass are the dear
# ones, which is why they were stuck - so the total says little on its
# own and is not held to anything. What says something is the time per
# model that reached each half: that moving is the compiler changing,
# where the total moving alone is coverage changing.
#
# The ceilings are written from the build machine's numbers, which are
# the slower pair: a desk at the time of writing measured 1666ms
# flattening and 889ms running against the machine's 3612-4143 and
# 2449-2657. That is the opposite way round from the counts above,
# which take the lower of the two - and for the same reason. A count
# set from the higher machine goes red on every desk; a time set from
# the faster machine does the same. Both are set where the check can
# be reproduced where it fires.
#
# The headroom is wide on purpose, and it was measured too narrow
# once. The first pair was set about two thirds over the dearest run
# then seen, on a belief that two runs of one code differ by a
# seventh. They differ by far more than that. One commit was run
# twice on this machine, once by a push and once by the schedule an
# hour later, with the same binary over the same 1043 models: 5939ms
# per model flattening on the green run and 7686ms on the red one, a
# spread of 29% with nothing between them but which runners the day
# handed out. The desk is wilder still - two whole-corpus passes of
# one binary reporting the same 471 models printed 1725ms and 3412ms,
# a factor of two.
#
# So the ceilings are set above the noise rather than above the
# dearest sample, which is what makes them readable: a firing is then
# news instead of a coin toss. This is not a benchmark and a third of
# a percent is not a finding. It is a trap for the kind of regression
# that was paid for once: an index reduction that took the run half
# from 591s to 3153s, a factor of five, went unnoticed for two days
# and then killed two build machine runs on the ninety minute cap. A
# factor of five still clears these by a mile, and the noise band no
# longer wakes them.
#
# `--slow N` on the check itself is the other half of this pair: the
# ceiling says the compiler got slower, and the list of the dearest
# models by half says where, from the same run rather than from two
# more.
#
# A handful of models are not measured here at all. The names are in
# `scripts/heavy_models.txt` with what each cost and when: three
# `Spice3` benchmarks took 2693s of a 3757s run half between them,
# seventy-two percent of the time on three names, and what they measure
# is the speed of the solver rather than how much of the library reads.
# They are held to floors of their own by `scripts/heavy_floor.sh` on a
# schedule, so nothing is hidden by the carving - and the floors below
# came down by exactly what moved:
#
#   flatten 831 = 828 here + 3 in the scheduled run
#   run     492 = 492 here + 0 in the scheduled run
#   runnable flatten 733 = 732 here + 1 in the scheduled run
#   runnable run     461 = 461 here + 0 in the scheduled run
#
# The run halves did not move because none of the three runs yet: what
# they cost is spent reaching a refusal. That is written down because a
# number that did not fall is as easy to misread a week later as one
# that did.
#
# A fourth name joined that list on 2026-09-21, and this one is carved
# out of the flatten half rather than the run half:
# `Mechanics.MultiBody.Examples.Loops.EngineV6` cost 270.1s of a 2032s
# flatten half, 13.3% on one name, with the next dearest model three
# times cheaper. It flattens and does not run, so only the two flatten
# floors move, and the arithmetic is written out because a number that
# fell for a good reason and a number that fell from a regression look
# identical a week later:
#
#   flatten 867 = 866 here + 1 in the scheduled run
#   runnable flatten 752 = 751 here + 1 in the scheduled run
#   run 536 and runnable run 502 are unmoved: EngineV6 does not run,
#   so nothing left the run half with it.
#
# Both numbers are from one pass of one binary over the corpus with
# EngineV6 already in `heavy_models.txt` (/tmp/m218/corpus.txt) - the
# check reported 867 flatten and 752 runnable flatten - and the
# scheduled half from /tmp/m218/heavy.txt.
#
# Two more names joined that list on 2026-09-22, both from
# `ModelicaTest.Fluid.TestComponents.Pipes`, and both for the same
# reason as the others: what they cost is spent reaching a wall that
# is already on the map. `DynamicPipeWithNominalLaminarFlow` cost at
# least 293s of a 1989s run half - 14.7% on one name, with the next
# dearest at 147.6s, twice cheaper - and what it reaches is the parked
# IF97 wall, `pipeN20.mediums[3].d` bound to a `waterBaseProp` call
# the compiler will not evaluate before the run.
# `DynamicPipeEnergyConservationCheck2` cost at least 67s, nearly all
# of it in the flatten half, and stands at the same wall. Both flatten
# and neither runs, so again only the flatten floors move:
#
#   flatten 867 = 865 here + 2 in the scheduled run
#   runnable flatten 752 = 750 here + 2 in the scheduled run
#   run 540 and runnable run 506 are unmoved: neither of the two runs.
#
# The main numbers are from /tmp/m229/main.txt and the scheduled half
# from /tmp/m229/heavy.txt, both from one build of one binary.
#
# Its namesake without the `2` is a different matter and stays in the
# main run at 199s: a physical check is not a benchmark however dear.
#
# Three more names joined that list on 2026-09-24, the moist-air
# examples of `Modelica.Media.Examples.ReferenceAir`: `MoistAir2`
# 377.7s, `MoistAir1` 372.1s and `MoistAir` 369.4s to flatten, 1119s
# between them of a 4192s flatten half - 26.7% on three names, with the
# next dearest at 155.9s, two and a half times cheaper. What they cost
# is the reference air's Helmholtz tables built whole three times over,
# not how much of the library reads. This is the first carving that
# takes a model that RUNS: `ReferenceAir.MoistAir` runs, so the run
# floors come down by one here and the scheduled run holds that one
# under a run floor of its own, which until now stood at zero. A fall
# from 583 to 582 is this and nothing else:
#
#   flatten          917 = 914 here + 3 in the scheduled run
#   run              583 = 582 here + 1 in the scheduled run
#   runnable flatten 802 = 799 here + 3 in the scheduled run
#   runnable run     541 = 540 here + 1 in the scheduled run
#
# The main numbers are from /tmp/m266/main.txt and the scheduled half
# from /tmp/m266/heavy.txt, both from one build of one binary.
#
# Usage: scripts/library_floor.sh <library directory>
#        scripts/library_floor.sh --pass main|dear <library directory> <report>
#        scripts/library_floor.sh --judge <library directory> <main report> <dear report>
#        scripts/library_floor.sh --partition-check <all> <main> <dear>
set -euo pipefail

FILES_FLOOR=2671
# The flatten floor moved by four, and the four are named: giving a
# constant imported by an enclosing class its number, and letting a
# check written under a condition be counted, brought in
# Modelica.Media.Examples.ReferenceAir.CO2, ConstantPropertyLiquidWater,
# DryAirNasa and LinearWater_pT_Ambient - the last of which flattens
# and does not run, which is why the run floor moves by three and this
# one by four.
#
#   flatten 869 = 865 before, plus CO2, ConstantPropertyLiquidWater,
#                 DryAirNasa and LinearWater_pT_Ambient
#
# And one more, from deciding a loop head the way the body beside it is
# decided:
#
#   flatten 870 = 869 above, plus Modelica.Blocks.Examples.Filter
#
# And five from unrolling a `for` in an `if` branch the run chooses,
# with a flag worked out in a loop kept a flag - the LossyGear chain:
#
#   flatten 875 = 870 above, plus Rotational.Examples.HeatLosses,
#                 LossyGearDemo1, LossyGearDemo2, LossyGearDemo3 and
#                 ModelicaTest.Rotational.TestBearingConversion
#
# Measured from one binary either side of `OXIDELICA_NO_LOOP_IN_BRANCH`
# and `OXIDELICA_NO_BOOL_FOLD` (/tmp/m257/before.txt: 870/568 and
# 755/526; /tmp/m257/after.txt: 875/571 and 760/529), nothing leaving
# either list.
#
# And four from the subscript family and what stood behind it - a colon
# on the left, `scalar` folded, a record handed by name read in order,
# and a record local of a body given its declared fields:
#
#   flatten 879 = 875 above, plus
#                 ModelicaTest.Fluid.TestComponents.Machines.TestLinearPower
#                 and ModelicaTest.Media.TestOnly.R134a_setState_pTX,
#                 R134a_setState_pTX_high_T and R134a_setState_phX
#
# Measured from one binary either side of `OXIDELICA_NO_COLON_WRITE`,
# `OXIDELICA_NO_SCALAR_FOLD`, `OXIDELICA_NO_NAMED_IN_ORDER` and
# `OXIDELICA_NO_RECORD_LOCALS` (/tmp/m258/off.txt: 875/571 and
# 760/529; /tmp/m258/on.txt: 879/572 and 764/530), nothing leaving
# either list.
#
# And five that stood on the order of their declarations: a time table
# handed `table = startTime.table` from a block declared below it, whose
# `:` nothing had measured yet and whose elements were each bound to
# the whole of the other table:
#
#   flatten 884 = 879 above, plus
#                 ModelicaTest.Tables.CombiTimeTable.Test68 to Test72
#
# Measured from one binary either side of `OXIDELICA_NO_SIBLING_SHAPE`
# (/tmp/m259/c2.txt, the binary before the change: 879/572 and 764/530;
# /tmp/m259/on.txt: 884/577 and 769/535), nothing leaving either list.
#
# And two the table-based media series let through, measured from one
# binary either side of its four switches (/tmp/m260/off.txt:
# 884/577 and 769/535; /tmp/m260/on.txt: 886/578 and 771/536),
# nothing leaving either list:
#
#   flatten 886 = 884 above, plus
#                 Modelica.Media.Examples.SolveOneNonlinearEquation.
#                 InverseIncompressible_sh_T, which stops at a parameter
#                 of `s_T` the run cannot evaluate, and
#                 ModelicaTest.Math.TestPolynomials, whose fit now comes
#                 from `dgelsy` written here
#
# And five the conditions of components let through, measured from one
# binary either side of its six switches (/tmp/m261/off2.txt:
# 886/578 and 771/536; /tmp/m261/on2.txt: 891/578 and 776/536),
# nothing leaving either list. None of the five runs yet, so only the
# flatten floors move:
#
#   flatten 891 = 886 above, plus
#                 Machines.Examples.InductionMachines.IMC_DCBraking,
#                 wired by a string handed down from a setting record,
#                 which stops at `der(imc.is[1])` of a non-state;
#                 FundamentalWave...SynchronousMachines.SMEE_DOL, whose
#                 condition reads a sibling declared below it, at a
#                 singular Jacobian in the air gap's loop;
#                 MultiBody.Examples.Systems.RobotR3.FullRobot, whose
#                 condition reads an `outer` one level down, at two
#                 equations for a gear spring's derivative; and
#                 Constraints.SphericalConstraint and Elementary.
#                 PointGravityWithPointMasses2, whose joints draw their
#                 graph branch before the graph is asked, both at a
#                 structurally singular model
#
# And six a medium's constant named bare let through, measured from
# one binary either side of `OXIDELICA_NO_ENCLOSING_MINT`
# (/tmp/m262/off2.txt: 891/578 and 776/536; /tmp/m262/on2.txt:
# 897/579 and 782/537), nothing leaving either list. `reference_p` in
# `u = h - reference_p/d` of the table-based media now keeps its unit:
#
#   flatten 897 = 891 above, plus Incompressible.Examples.TestGlycol,
#                 which runs; TestAllProperties.IncompleteMedia.Glycol47
#                 and Essotherm650, at `1:2` in the walked `s_T`;
#                 TestsWithFluid...Incompressible.Glycol47 and
#                 Essotherm650, at an algebraic loop through
#                 `shortPipe.flowModel.states[1].p`; and
#                 TestValvesIncompressibleReverse, at a
#                 `solveOneNonlinearEquation` of `V2.state_b.T`
#
# And one a member of an array of components let through, measured
# from one binary either side of both `OXIDELICA_NO_MEMBER_SHAPES` and
# `OXIDELICA_INTERFACE_DIGIT` (/tmp/m263/d_off.txt: 897/579 and
# 782/537; /tmp/m263/d_on.txt: 898/579 and 783/537), nothing leaving
# either list and the run list the same to the name. `medium_T[1].Xi`
# now keeps the shape the size table measured for it:
#
#   flatten 898 = 897 above, plus Media.Examples.PsychrometricData,
#                 which flattens and does not run. The medium's own
#                 `reference_T` read in an inherited body moved no
#                 count: LinearColdWater now reads 278.15 - 278.15,
#                 and stands at the next wall, a bare `2*101325` in
#                 `isentropicEnthalpy`
#
# And seven layers of the trace-substance chain, measured from one
# binary either side of all seven switches (OXIDELICA_NO_SLICE_MEMBER_
# SHAPES, _DISABLED_BY_NAME, _ARRAY_SEEDS, _ENCLOSING_RECORDS,
# _LOOP_CONSTANTS, _ELEMENT_STREAMS, _WHEN_VECTORS). The off side
# printed 898/579 and 783/537 and the work counts above to the digit
# (/tmp/m264/off.txt); the on side (/tmp/m264/on.txt) printed:
#
#   flatten 908 = 898 above, plus ten, none lost:
#                 Blocks.Examples.Interaction1,
#                 Fluid.Examples.ControlledTankSystem.ControlledTanks,
#                 StateGraph.Examples.ControlledTanks (a `when` over a
#                 vector named whole), Media.Examples.ReferenceAir.
#                 MoistAir, MoistAir1, MoistAir2, ModelicaTest.Media.
#                 TestOnly.MoistAir (moist air's default enthalpy),
#                 and TestJunctionTraceSubstances, TestMultiPort,
#                 DynamicPipesWithTraceSubstances (the trace-substance
#                 ports)
#
# Then the m265 series, measured as one pair from one binary
# (/tmp/ox265i) with its three switches set and clear
# (OXIDELICA_SPREAD_COPIES, _NO_NAMED_FIELD_LENGTHS,
# _UNGUARDED_RECORD_READS). The off side printed 908/583 and 793/541
# (/tmp/m265/p2/off.txt); the on side (/tmp/m265/p2/on.txt) printed:
#
#   flatten 917 = 908 above, plus nine, none lost:
#                 Fluid.Examples.TraceSubstances.RoomCO2 and
#                 RoomCO2WithControls, ModelicaTest.Fluid.TestComponents.
#                 Fittings.TestMultiPortTraceSubstances, ModelicaTest.
#                 Media.TestsWithFluid.MediaTestModels.Air.MoistAir (all
#                 four the divisor wall), Sources.TestSources and
#                 Sensors.TestTraceSubstances (shapes [] and [1]),
#                 Fluid.Examples.BranchingDynamicPipes, and both
#                 Inverse_sh_TX, of ReferenceAir and of
#                 SolveOneNonlinearEquation (the copy of Brent's method
#                 spread over its array input). None of the nine runs
#                 yet, so the run floors stand.
#
# And flatten 917 = 914 plus three, from /tmp/m267/on2.txt against
# /tmp/m267/off2.txt (one binary, the five switches of the series off
# together; the off side is the floors to the digit). The three are
# Fluid.Examples.HeatingSystem, Media.Examples.R134a.R134a1 and
# R134a2, all runnable examples: a `redeclare function extends` that
# declares no inputs of its own now has its inherited ones read when
# the resolver asks which arguments may be arrays. Nothing left the
# flatten list.
#
# And flatten 918 = 917 plus ModelicaTest.Utilities.TestReadFile, a
# runnable example, which reads a file three ways and now has the
# count of its lines, `readLine`'s end-of-file flag and `readFile`'s
# lines by place (/tmp/m270/off2.txt against /tmp/m270/off12.txt, one
# binary, OXIDELICA_NO_FILE_COUNTS the only difference). Nothing left
# the flatten list.
#
# And flatten 919 = 918 plus ModelicaTest.Math.TestMatrices2b, a
# runnable example, which takes the `dgesvd` chain of m272 whole: the
# decomposition, `dgetrf` and `dgetri` answered here, a shape handed in
# outranking an input's default, and a call standing as a statement
# given the body's bindings before its arguments are read
# (/tmp/m274/on.txt against /tmp/m274/off.txt, one binary, the off side
# with OXIDELICA_NO_SVD, OXIDELICA_DEFAULT_SHAPES_WIN and
# OXIDELICA_STATEMENT_ARGS_LATE set). Nothing left the flatten list.
#
# And flatten 928 = 919 plus nine tables read from files, from
# /tmp/m284/on.txt against /tmp/m284/off.txt (one binary,
# OXIDELICA_OLD_FILE_TABLES the only difference): CombiTable1Ds.Test35,
# CombiTable1Dv.Test35 and CombiTimeTable.Test89 read a comma-separated
# file, CombiTimeTable.Test80 and Test81 a field of a MATLAB structure,
# CombiTable2Ds.Test12 and CombiTable2Dv.Test12 a compressed version 7
# file, CombiTable2Ds.Test32 and CombiTable2Dv.Test32 a comma-separated
# grid. All nine are runnable examples and all nine run. Nothing left
# the flatten list.
#
# And flatten 936 is the runner's count of 563c39f (job 108413191618 of
# run 36245267382, /tmp/m287/runner.log), which covers af2249e as
# well: 928 plus the eight Noise examples of m286 whose walked body
# could not draw. The desk counts the same 936 on that tree
# (/tmp/m286/new.txt), so there is no lower of the two to take.
#
# And flatten 944 is the runner's count of 307a790 (job 108441560249 of
# run 36255558366, /tmp/m288/runner307.log), which covers 8c110ff and,
# ce66aca being prose alone, the whole m287 series: 936 plus the eight
# registers DFFREG, DFFREGL, DFFREGSRH, DFFREGSRL, DLATREG, DLATREGL,
# DLATREGSRH and DLATREGSRL, whose loop is left on a flag. The desk
# counts the same 944 on that tree (/tmp/m287/new.txt).
#
# And flatten 948 is the runner's count of d0a39b4 (job 108464947025 of
# run 36263962445, /tmp/m289/runner_d0a.log), which covers eed1ce0,
# 3bc838b and 06fc779, d0a39b4 being prose on top of them: 944 plus the
# three BackSample examples, whose clocks can never tick at one instant,
# and LinearColdWater, whose constant array is now read under the
# medium. The desk counts the same 948 on that tree
# (/tmp/m288/sub_new.txt).
#
# And flatten 957 is the runner's count of 0cabdad (job 108591424474 of
# run 36309091249, /tmp/m292/runner0cab.log): 948 plus the two CCCV
# stacks of the m290 series (eee4fe9, 82e6206) and the seven mixtures
# of 5a12a7b, whose field is read across a medium's array of records.
# The desk counts the same 957 on that tree (/tmp/m291/on.txt). The run
# lists of the two differ by the two names known to swing, Dimmer_RL on
# the runner and SpringWithMass on the desk, and are 658 on both.
#
# And flatten 959 is the runner's count of 61a974c (job 108616432147 of
# run 36318060838, /tmp/m293/runner61a.log), which carries the m292
# series of 9d0a598: 957 plus BatchPlant_StandardWater and
# TestWaterPumpNPSH, whose modifier calls are now read under the
# writer's medium. The desk counts the same 959 on that tree
# (/tmp/m292/e/on.txt, /tmp/m293/p/on.txt). The runner's log names only
# the models that run, so the flatten lists were compared by count.
#
# And flatten 961 is the runner's count of 50b0413 (job 108722878063 of
# run 36355702803, /tmp/m297/runner.log): 959 plus
# ModelicaTest.Math.Random.TestDistributions and
# TestTruncatedDistributions, whose `derTwoSided` answers `Y[size(X,
# 1)]` and is now taken at the length the call hands in. Both flatten
# and neither runs: their run wall is `unknown function linspace`. The
# desk counts the same 961 on that tree (/tmp/m296/q/on.txt), and run
# stays 665 on both. The run lists differ by the two names known to
# swing, Dimmer_RL on the runner and SpringWithMass on the desk.
#
# And flatten 963 = 961 plus ModelicaTest.Tables.CombiTimeTable.Test87
# and Test88, whose array handed down an extends clause is now cut into
# its elements (f999f45). The runner counts 963 in job 109136903901 of
# run 36484179633 (/tmp/m306/runner_job.log), the desk 963 on the same
# code (/tmp/m305/on.txt).
#
# And flatten 962 = 963 less Modelica.Electrical.Spice3.Examples.Oscillator,
# carved into `scripts/heavy_models.txt` on 2026-09-30. It runs since
# the zero-parameter quench took `i*R` with `R = 0` (e45a2aa), and it
# costs 233s and 456922 Newton steps alone: a solver benchmark of the
# adders' class. This is a deepening by the carving rule, not a loss:
#
#   flatten          963 = 962 here + 1 in the scheduled run
#   runnable flatten 847 = 846 here + 1 in the scheduled run
#   run 681 and runnable run 639 are unmoved: the Oscillator did not
#   run on the tree those floors were set from.
#
# Main numbers from one binary over the corpus (/tmp/m318/p_new.txt,
# 963/683 and 847/641 with the Oscillator still in), the scheduled
# half from the same binary (/tmp/m318/heavy.txt, 10/2 and 8/2).
#
# And flatten 966 = 962 plus the four of the impure generator, which
# hold its state in the model rather than in C since 7ba42fa5961357cefd4efcd27be59702a71dec10:
# ImpureGenerator, TestRandomIntegers, TestRandomNumbers and the block
# Noise.Utilities.ImpureRandom. The runner printed 966 / 685 and
# 849 / 643 on 7ba42fa5961357cefd4efcd27be59702a71dec10, in job 110171228157 of run 36799759552
# (/tmp/m325/ci_7ba42fa.log), the desk the same four numbers with the
# binary of m324 (/tmp/m324/corpus_new.txt:140-141). Set from the
# runner, which is not above the desk on any of them.
#
# And flatten 961 = 966 less the five refused giants carved into the
# scheduled run on 2026-10-06 on Roman's word: DynamicPipesWithTrace-
# Substances, BranchingPipes12, R134a2, DynamicPipesAndFittings and
# R134a1. All five flatten, none runs, and all five are runnable
# examples (/tmp/m365/five_only.txt, `--only-from` the five: 5 / 0 and
# 5 / 0). This is a carving, not a loss:
#
#   flatten          966 = 961 here + 5 in the scheduled run
#   runnable flatten 849 = 844 here + 5 in the scheduled run
#   run 711 and runnable run 669 are unmoved: none of the five ran.
#
# And flatten 953 = 961 less eight refused giants carved into the
# scheduled run on 2026-10-12 on Roman's word: IMC_YDarc,
# LineForceWithTwoMasses, Fourbar2, Engine1b, SeriesPipes13,
# DynamicPipeInitialization, SeriesPipes12 and BranchingPipes18. Set by
# the print and not by the arithmetic: the quiet desk pass without them,
# one binary built from ffd3bcb (/tmp/m405/main2.txt), printed 953 / 753
# and runnable 836 / 710, where the runner had printed 961 / 753 and
# 844 / 710 for that tree (job 114648189923). All eight flatten, none
# runs, all eight are runnable examples:
#
#   flatten          961 = 953 here + 8 in the scheduled run
#   runnable flatten 844 = 836 here + 8 in the scheduled run
#   run 750 and runnable run 707 are unmoved: none of the eight ran.
#
# And flatten 955 = 953 + TestComplexFunctions and TestComplexOperations
# of ModelicaTest.ComplexMath, which flatten and run once five walls
# of operator records inside function bodies are down. From one desk
# binary (/tmp/m449/ox13), the six switches of the series set against
# unset, the flattened and the run lists gained exactly those two and
# lost nothing, 529 Jacobians in both (/tmp/m449/pair/p1.txt against
# all.txt, 953 / 781 against 955 / 783; the off half equals HEAD's
# binary line for line, /tmp/m449/pair/off.txt):
#
#   953 + 2 = 955
#
# And flatten 956 = 955 + LogicalSample of Modelica.Clocked, which
# flattens and runs once a constraining clause's modifiers reach the
# declaration and a connection between two clocks hands the clock
# either way. From one desk binary built from the final tree
# (/tmp/m451/ox20), every switch of this series and of the last one
# set against none (/tmp/m451/pair/off.txt against all.txt, 953 / 781
# against 956 / 784), the flattened and the run lists gained exactly
# LogicalSample and the two ComplexMath tests already counted, and
# lost nothing, 529 Jacobians in both:
#
#   955 + 1 = 956
#
# And flatten 960 = 956 + TestNonlinear and TestColorMapToSvg of
# ModelicaTest.Math, and TestAllProperties.MoistAir and
# TestAllProperties.IncompleteMedia.ReferenceMoistAir of
# ModelicaTest.Media, which flatten once the series of 2e4d380 is in.
# From one desk binary, the series' switches set against unset, the
# flattened list gained exactly those four and lost nothing, 529 and
# 1974 Jacobians in both halves (/tmp/m456/p3off_lists.txt against
# p3on_lists.txt, 956 / 789 against 960 / 791). Set from the print:
# the runner printed 960 / 791 and runnable 843 / 747 on de01c8e, in
# job 39143596312; the head 0661060 differs from it by one heading of
# prose in docs/ANALYSIS.md and by nothing the library step measures.
#
#   956 + 4 = 960
#
# And flatten 962 = 960 + IMC_InverterDrive of Electrical.Machines and
# ThreePhaseTwoLevel_PWM of PowerConverters, which flatten once the
# four places that took an array for one scalar are taken apart
# (bd6900d). From one desk binary, the four switches set against
# unset, the flattened list gained exactly those two and lost nothing
# (/tmp/m459/pair3/off_lists.txt against on_lists.txt, 960 against
# 962). Set from the print: the runner printed 962 / 793 and runnable
# 845 / 749 on bd6900d, in the library job of run 39160476888; the head
# differs from it by three commits of prose in docs/ANALYSIS.md and by
# nothing the library step measures.
#
#   960 + 2 = 962
#
# And flatten 964 = 962 + ControlledMixingUnit of Fluid, which
# flattens once a short function's body runs from its base (f916b2d),
# and TestWaterPumpCharacteristics of ModelicaTest.Fluid, which
# flattens once a body's length named by one of its own scalar locals
# is measured (5a4fa0d). The flattened list of the desk binary of
# 5a4fa0d holds 964 (/tmp/m460/pair/on7_lists.txt). Set from the
# print: the runner printed 964 / 794 and runnable 847 / 750 on
# 5a4fa0d, in the library job of run 39173922127; the head differs
# from it by four commits of prose in docs/ANALYSIS.md and by nothing
# the library step measures.
#
#   962 + 2 = 964
#
# And flatten 965 = 964 + TestMatricesExamplesSolveLinearEquations of
# ModelicaTest.Math, which flattens and runs once a system whose
# right-hand side is a matrix is solved column by column (b451820).
# The flattened list of the desk binary of 676ea18 holds 965
# (/tmp/m460s/head.txt), and the runner printed 965 / 795 and
# runnable 848 / 751 on 676ea18, in the library job of run
# 39193932414. Both machines flatten the same 965.
#
#   964 + 1 = 965
#
# And flatten 967 = 965 + TestInterpolateParametric and
# TestInterpolateTimeVarying of ModelicaTest.Math, which flatten once a
# loop's trip count is read from the shape it walks (bfee5f5). The
# desk list of bfee5f5 holds 967 (/tmp/m460s/pair7/on.txt), and the
# runner printed 967 / 796 and runnable 850 / 752 on 7f9b251, in the
# judge of run 39240925726. Both machines flatten the same 967.
#
#   965 + 2 = 967
#
# And flatten 968 = 967 + ShowImpedance of Batteries, which flattens
# once a record handed whole to a component above it is measured first
# (72fe1c0). The desk list of cedf4ed holds 968
# (/tmp/s462/pair3/off.txt, the head's code under the three switches
# of the next commit), and the runner printed 968 / 796 and runnable
# 851 / 752 on f1d75dc, in the judge of run 39263588929. Both machines
# flatten the same 968.
#
#   967 + 1 = 968
#
# And flatten 969 = 968 + TestTankWithTopPorts of ModelicaTest.Fluid,
# which flattens once a subscript written after a member of an array
# of components goes to the member. The desk pair of one binary
# (/tmp/m467/on.txt against off.txt, OXIDELICA_OUTER_MEMBER_SUBSCRIPTS)
# differs in its flattened list by exactly that name and in its run
# list by nothing. Raised with the change, as the order of the shift
# asked: flattening is the same on both machines, and no flattened
# count has swung between them.
#
#   968 + 1 = 969
#
# And flatten 971 = 969 + EngineThrottleControl and
# ComponentsThrottleControl.Engine of Clocked (acdb28d). the judge of 5bdd695 (job 120788355488 of push run 40059091482)
# printed 971 / 809 and runnable 853 / 763; the desk pair of m498 and m499 (/tmp/m498/on.txt, /tmp/m499/on.txt) printed 971 / 808 and
# 853 / 762. Both machines flatten the same 971.
#
#   969 + 2 = 971
#
# And 972 by QuasiStatic.SinglePhase.Examples.Transformer (b73fd9b):
# the judge of eae8911 (job 120879696214 of push run 40087755731)
# printed 972 / 810 and runnable 854 / 764; the desk pair of m502
# (/tmp/m502/on.txt) printed 972 / 809 and 854 / 763.
#
#   971 + 1 = 972
#
# And 973 by the tree of 19f2c55, counted by the judge of 6d683d8
# (push run 40102876975, job 120922213566), which printed 973 / 810
# and runnable 855 / 764, ratio 1.445; the desk pair of m503
# (/tmp/m503/on.txt) printed 973 / 809 and 855 / 763.
#
#   972 + 1 = 973
#
# And 974 = 973 + `SimpleNaturalGas`, flattened by measuring a size
# against the redeclared package: printed by the judge of ad240e6
# (job 126381832108 of push run 41759587581), 974 / 826 and runnable
# 856 / 778. The run floors stay: 826 - 3 swings = 823 and
# 778 - 3 = 775 (SpringWithMass, SMPM_VoltageSource FW,
# TestJunctionIdeal), as they stood.
#
# And 975 = 974 + QuasiStatic `IMC_withLosses`, its print under
# `when initial()` let past the guard on values: printed by the judge
# of 6a8f9e5 (job 126437647954 of push run 41780306883), 975 / 826 and
# runnable 857 / 778. The run floors stay: 826 - 3 = 823 and
# 778 - 3 = 775, the same three swings.
#
# And 974 = 975 - HeatExchangerSimulation, carried into the heavy set
# on 2026-11-05 (1e2c9f2): it flattened and did not run, so it leaves
# this floor and the runnable one, 857 - 1 = 856, and no run floor. The
# quick preflight on 51b334d printed 974 / 830 and runnable 856 / 782
# (/tmp/m580/pf_quick.txt). The run floors wait for the judge.
# And 976 = 974 + TestBooleanFunctions and SMPM_ResistiveBraking, won by
# the array-input repairs of m671; the pair /tmp/m672/p_on.raw printed
# 976 flatten, no victims.
# And 977 = 976 + IncompressibleFluidNetwork, won by declaring an inner
# parameter's modifier in order; its preflight (/tmp/m676/preflight.txt)
# printed 977 flatten, no victims against the pair /tmp/m673, /tmp/m674.
# And 978 = 977 + EquilibriumDrumBoiler, won by reading the alias an
# extends clause redeclares; the pair /tmp/m681/eon.txt printed 978
# flatten against 977 off, no victims.
# And 985 = 978 + the seven cheap names taken back out of the carved-out
# set on 2026-11-18, on Roman's word. The judge printed it: run
# 44197305414 on 93e9178, `OK: 2671 files read, 985 flatten, 854 run;
# runnable 866 flatten, 805 run`, the same census the desk had printed
# (/tmp/m715/preflight.txt) to the model.
# And 986 = 985 + TestWallFriction, won by the homotopy catcher (eb0599e7):
# the judge of run 44488845654 (job 135465267523) on b1ee56d4 printed
# `OK: 2671 files read, 986 flatten, 855 run; runnable 867 flatten, 806 run`,
# the same census the desk pair printed (/tmp/m727/c2_on.txt), so the
# gates stand confirmed on two machines.
# Raised on 2026-12-26 by the judge of 1d818a65 (run 51814579292, job
# 160200829379): "987 flatten and 866 run; runnable 868 flatten and
# 816 run", the win being HysteresisModelComparison. 987 printed.
# Raised on 2026-12-27 by the judge of 79b64efd (run 52094582210, job
# 161094766815): "993 flatten, 872 run; runnable 874 flatten, 822 run",
# the wins being TestFiles, TestInternal and TestStreams. 993 printed.
# Raised on 2026-12-27 by the judge of d4544b55 (run 52129628314, job
# 161209208746): "994 flatten, 873 run; runnable 875 flatten, 823 run",
# the win being CascadeControlledDrive.AbsoluteClocks. 994 printed.
# `dhseqr` and `dgglse` of LAPACK answered here: the pair
# /tmp/m899/off.txt and on.txt (binary ox5, md5 2e2551d3) printed
# flatten and run 996 / 876 on against 994 / 874 off, no victims, the wins being
# ModelicaTest.Math.TestMatrices and TestVectors, running 1846 s off
# and 1822 s on. 996 printed. Raised with the change itself, ahead of
# the judge.
# A short class keeps the values written in its brackets, and a matrix
# is raised to a power by multiplying: the pair /tmp/m900/off.txt and
# on.txt (binary ox1, md5 09e11060) printed
# flatten and run 998 / 878 on against 996 / 876 off, no victims, the
# wins being
# ModelicaTest.Fluid.TestExamplesVariants.InverseParameterization_laminar
# and InverseParameterization_turbulent, running 1977 s off and 1816 s
# on. 998 printed.
# Raised with the change itself, ahead of the judge.
# And 1002 = 998 + four short models of ModelicaTest.Fluid's
# TestExamplesVariants, which are classes of their own now that a short
# model keeps what it redeclares: BranchingDynamicPipes_Momentum-
# SteadyState, HeatingSystem_FixedInitial, HeatingSystem_SteadyState and
# IncompressibleFluidNetwork_StandardWaterOnePhase. The pair
# /tmp/m904/off.txt and on.txt (binary ox1, md5 dd07434f) printed
# flatten and run 1002 / 878 on against 998 / 878 off, runnable
# 883 / 828 against 879 / 828, no victims, running 1843 s off and
# 1840 s on. None of the four runs, so no run floor moves. The fifth,
# BranchingDynamicPipes_StandardWater, is in scripts/heavy_models.txt.
# Raised with the change itself, ahead of the judge.
FLATTEN_FLOOR=1002
# The two run floors came down by one, and the one is named: giving a
# record constructor called with no arguments the values its `extends`
# stated took `Modelica.Thermal.FluidHeatFlow.Examples.WaterPump` out
# of the run list. It asked for water and had been given the base
# record's placeholder of one for every property - a heat capacity of
# one where water's is 4177 - and it ran on that wrong number. With
# water's own figures it reaches the parked `do not mention` wall that
# its siblings stand at, which is where a model asking for water
# belongs. A number that fell for a good reason and a number that fell
# from a regression look identical a week later, so:
#
#   run          530 = 531 before, less WaterPump
#   runnable run 498 = 499 before, less WaterPump
# Judging a torn block's divisor by what it comes to at the starts,
# rather than by whether it mentions a name that starts at zero, moved
# the run pair by three and by two. Named both ways, from
# /tmp/m209/ran_before.txt against /tmp/m209/ran_after.txt:
#
#   arrived  SaturatedInductor, ComparisonQuasiStatic,
#            NonLinearInductor, Analog.Examples.Utilities.Transistor
#   left     QuadraticCoreAirgap, which now stands at
#            `underdetermined algebraic loop ["leakage.Phi", ...]`
#
# The departure is the plan's doing and not the Jacobian's: with
# OXIDELICA_NO_ROW_SCALING it refuses the same way, and with
# OXIDELICA_DIVISOR_BY_MENTION it runs. A block that grew smaller can
# come out nearer to square than the check likes, which is the price of
# four, and it is written here so that a number that fell for a good
# reason does not read as a regression a week later.
#
#   run          533 = 530 before, plus four, less QuadraticCoreAirgap
#   runnable run 500 = 498 before, plus the two of those four that are
#                runnable examples
# Not dividing by a state that starts at zero brought one more, and
# the runnable pair did not move because it is not a runnable example.
# Named from one binary, /tmp/m210/before_list.txt against
# /tmp/m210/after_list.txt, with the fix behind
# OXIDELICA_NO_STATE_DIVISOR so that only the rule differs:
#
#   arrived  MultiBody.Examples.Elementary.
#            PointGravityWithPointMasses2.SystemWithStandardBodies
#   left     nothing
#
#   run          534 = 533 before, plus one
#   runnable run 500, unmoved
#
# Putting a Newton step's columns in their own units brought one more,
# and this time the runnable pair moves with it. An enthalpy carried by
# a mass flow that is zero at rest gives a column at 1e-24 beside a
# volume flow at 1e-4, and pivots judged against 1e-14 flat called it
# dead; scaled, the block is plainly invertible, and the step it yields
# is damped from its first use because a pivot that small says the
# block is nearly flat that way. Named from one binary,
# /tmp/m212/chainoff.txt against /tmp/m212/chain.txt, with the rule
# behind OXIDELICA_NO_COLUMN_UNITS:
#
#   arrived  Modelica.Thermal.FluidHeatFlow.Examples.PumpAndValve
#   left     nothing
#
#   run          535 = 534 before, plus one
#   runnable run 501 = 500 before, plus one
#
# And one more, from the line search refusing to count a fall it
# could buy only by cutting the step to a sliver (/tmp/m214/on2.ran
# against /tmp/m214/off.ran, the two halves from one binary with the
# rule behind OXIDELICA_SLIVER_STEPS):
#
#   arrived  Modelica.Electrical.Machines.Examples.Transformers.Rectifier12pulse
#   left     nothing
#
#   run          537 = 536 before, plus one: an exponent that was two
#                 literals divided is folded before being called live,
#                 and a dry air medium runs on the strength of it
#   runnable run 503 = 502 before, plus the same one
#
# And two more, from a `noDerivative` over a Real input being left
# without a rule rather than read as though it named a record. The
# diff was taken from two binaries of one machine - the list after in
# /tmp/m226f/ran_after_fable.txt against the list before in
# /tmp/m226f/ran_before.txt, the latter built in a worktree on
# 7b76dd0 - and confirmed by a second run of the same tree
# (/tmp/m226g/corpus_mine.txt, 867 flatten and 539 run, 752 and 505
# runnable):
#
#   arrived  Modelica.Fluid.Examples.DrumBoiler.DrumBoiler
#            ModelicaTest.Fluid.TestComponents.Sensors.TestFlowRate
#   left     nothing
#
#   run          539 = 537 before, plus the two above
#   runnable run 505 = 503 before, plus the same two, both of them
#                 examples by the Example icon
#
# Flattening does not move: both models flattened before as well.
#
# Both run floors go up by one, and the one is named: the
# initialisation now knows the derivative of a state index reduction
# demoted, which is the dummy the plan already computes, so
# Modelica.Blocks.Examples.FilterWithDifferentiation runs where it
# refused with `der(Bessel.x[2])`.
#
#   run          540 = 539 before, plus that one model
#   runnable run 506 = 505 before, plus the same model, an example by
#                     its experiment annotation
#
# Flattening does not move: it flattened before as well. The diff of
# the run lists is exactly that one name arriving and none leaving.
#
# And again for the same shape of reason, this time in the solver's
# finite-difference step: a column of the Jacobian that came back all
# zeros is now asked again from further away before it is believed
# dead, because a coefficient too small for the residual to resolve
# subtracted away to an exact zero. `CCCV_Cell` runs on it.
#
#   run          541 = 540 before, plus that one model
#   runnable run 507 = 506 before, plus the same model
#
# Flattening is unmoved on both counts, and the diff of the run lists
# taken from one binary with the fix switched off and on is that one
# name arriving and none leaving.
#
# A step further along the same road. Asking a dead column again from
# further away told the solver which kind it was; taking the slope it
# found and putting it into the matrix lets the block be solved. The
# two kinds stay apart: a column that does not move from a unit away
# keeps its refusal in the words it always had, because there the
# equations really have lost the unknown.
#
# The slope is asked in both directions and kept only where the two
# agree, which is what decides whether a block has one solution here
# or two. That narrowing took a model back off the list rather than
# adding one: `TestSuddenExpansion` was answered by the first
# direction tried and is now refused by its own ambiguity, so two
# models arrive and not three - a thyristor bridge and `WaterPump`.
# The whole of the repair lives past a step that already came back as
# nothing, so a model that ran cannot be touched by it.
#
#   run          543 = 541 before, plus those two
#   runnable run 509 = 507 before, plus the same two
#
# Flattening is unmoved on both counts, and the diff of the run lists
# taken from one binary with the repair switched off and on is those
# two names arriving and none leaving (/tmp/m243/off.txt and
# /tmp/m243/on.txt: 865/541 and 750/507 against 865/543 and 750/509).
#
# The whole of `Modelica.Electrical.Digital` that was standing at the
# event iteration arrives at once: thirteen models, because the
# `when initial()` inside the inertial delay no longer fires on a
# round where the definitions behind it still hold the values from
# before the event. Six of the thirteen are `Examples.Utilities`
# helpers rather than examples proper, which is why the two run
# floors move by different amounts.
#
#   run          556 = 543 before, plus the thirteen
#   runnable run 516 = 509 before, plus the seven that are examples
#
# Flattening is unmoved on both counts - all thirteen flattened
# already and refused in the run half. The diff of the run lists,
# taken from one tree built twice (/tmp/m245/before.txt and
# /tmp/m245/after.txt: 865/543 and 750/509 against 865/556 and
# 750/516), is those thirteen names arriving and none leaving.
#
# A variable typed by an enumeration started at zero, which is not a
# position any literal has, and a table read at it fell through the
# chain of `if index == k` a run-time subscript becomes, to a value
# that is no number. Ten of the thirteen that had just arrived were
# filling their results with NaN and being counted as having run -
# `Counter` held 284 columns of them out of 323. Starting such a
# variable at its first literal, and seeding what `pre` of it was
# worth before the run began from the same place, takes the NaN out.
#
#   run          557 = 556 before, less four, plus five
#   runnable run 515 = 516 before, less four, plus three
#
# The four that left - `Counter`, `Counter3`, `FlipFlop`,
# `Multiplexer` - are four of the ten that were filling their rows
# with NaN, and what they meet now is the chatter guard: a gate that
# genuinely oscillates raises more than ten thousand events inside one
# output interval. A run that refused is worth more than a run that
# answered with no number, so the fall of four is the point of the
# change rather than its price. The five that arrived -
# `Adder4`, `HalfAdder`, `Utilities.FullAdder`, `Utilities.HalfAdder`,
# `VectorDelay` - were standing at a fixed start the NaN made
# impossible, and three of them are runnable examples.
#
# Flattening is unmoved on both counts. The diff of the run lists,
# taken from one tree built twice (/tmp/m245/a.ran against
# /tmp/m246/a.ran: 865/556 and 750/516 against 865/557 and 750/515),
# is those four names leaving and those five arriving.
#
# The run pair comes down by six and by one, and the six are named.
# A discrete variable that reaches NaN used to be carried untouched to
# the stop time, so the model finished and the check counted it as a
# win while every column it wrote from that point on was not a number.
# Asked after the event has come to rest, six models of
# `Electrical.Digital` say so: `Adder4`, `Utilities.Counter`,
# `Utilities.Counter3`, `Utilities.DFF`, `Utilities.JKFF` and
# `Utilities.RSFF`. Five of the six name `TD1.x_delayed` inside the
# transport delay, so this is one layer rather than six faults. A
# refusal that names the variable is worth more than a row of NaN
# presented as an answer, which is the trade this whole compiler is
# built on, so the fall is the point of the change rather than a
# regression to be held against.
#
#   run          551 = 557 before, less the six
#   runnable run 514 = 515 before, less the one of the six that is a
#                runnable example
#
# Both halves from one binary built once and run twice, with the check
# off and on (/tmp/m247/off.txt: 865/557 and 750/515;
# /tmp/m247/on.txt: 865/551 and 750/514), and the diff of the two run
# lists is exactly those six names and nothing else - nothing outside
# `Digital` was answering with NaN. Flattening is unmoved on both
# counts, as it must be: the check lives in the run half.
#
# Five of the six are back, and by the writer rather than by the
# reader: `delay(u, T)` before anything has been remembered is `u` at
# the start time, and an empty memory used to answer zero instead.
# `Electrical.Digital`'s transport delay indexes a table of logic
# values by that answer and `LogicValues[0]` has no element, so the
# whole of the first delay came out NaN. The sixth, `Adder4`, has a
# wall of its own - a gate's `auxiliary[2]` reaches NaN in the fifth
# round of the initial event - and is left standing.
#
#   run          556 = 551 before, plus the five flip-flops
#   runnable run 514 unmoved: none of the five is a runnable example,
#                and `Adder4`, which is one, still does not run
#
# Measured on /tmp/m248/corpus.txt: 865/556 and 750/514, and the diff
# of the run lists against /tmp/m247/b.ran is exactly `Counter`,
# `Counter3`, `DFF`, `JKFF` and `RSFF` arriving with nothing leaving.
#
# And now the sixth as well, by the language rather than by the gate:
# a branch of an `if` inside a `when` that says nothing about a
# variable leaves it the value it had, which at an event is `pre` of
# it. The algorithm side read that as the type's start, so the
# inertial delay's `y_auxiliary` came out of a tick it did not fire on
# as zero - a logic value no table has - and `AndTable` answered with
# no number a round later. The `if` written among equations had read
# it the right way all along; the two roads to an event now agree.
#
#   run          557 = 556 before, plus `Adder4`
#   runnable run 515 = 514 before, plus `Adder4`, which is a runnable
#                example: it carries `experiment(StopTime=...)`
#   both flatten counts unmoved: the model always flattened
#
# Measured on /tmp/m249/corpus.txt: 865/557 and 750/515, and the diff
# of the run lists (/tmp/m248/b.ran against /tmp/m249/a.ran) is the
# single line `Modelica.Electrical.Digital.Examples.Adder4` arriving
# with nothing leaving.
# And again a road, this time the walk's search for a crossing. An
# indicator reading exactly zero was taken for a relation leaving its
# threshold as the walk left, so the walk stepped a hair along - and
# a digital gate holds zero over a stretch before stepping off it, so
# at the hair the reading was zero still and the same turn was found
# again. Five Digital examples crept forward by 1e-12 at a time from
# t = 0.003 and raised ten thousand events without moving. The hair
# was standing in for the instant zero gives out, and that instant is
# now found by asking.
#
#   run          563 = 557 before, plus the five Digital examples that
#                stood at the one signature - Counter, Counter3,
#                FlipFlop, FullAdder, Multiplexer - and
#                Analog.AD_DA_conversion, which chattered on the same
#                layer at another instant
#   runnable run 521 = 515 before, plus the same six, all of them
#                runnable examples
#   both flatten counts unmoved: all six always flattened
#
# Measured on /tmp/m250/corpus.txt: 865/563 and 750/521, and the diff
# of the run lists (/tmp/m249/a.ran against /tmp/m250/b.ran) is those
# six names arriving with nothing leaving.
#
# And a wired logic node ran once its declared start stopped being read
# as a condition on the first instant. `fixed = true` on a discrete
# name pins what the name was before the first event, not what it is
# at t = 0, so a node that starts at `'Z'` and is at once defined by
# its input was refused for keeping the standard.
#
#   run          564 = 563 before, plus Electrical.Digital.Examples.WiredX
#   runnable run 522 = 521 before, plus the same one, a runnable example
#   both flatten counts unmoved: it always flattened
#
# Measured from one binary either side of an environment switch
# (/tmp/m252/before.txt: 865/563 and 750/521; /tmp/m252/after.txt:
# 865/564 and 750/522), and the diff of the run lists is that one
# name arriving with nothing leaving.
#
# And a record constant brought in by an enclosing class's `import` is
# now read where a function body names it. The walk out of the
# enclosing packages answered with an `f64`, so `import
# Modelica.ComplexMath.j` at the top of a block left `j` inside
# `powerOfJ` with no road at all: the bare name travelled into the flat
# model and met `unknown variable j` a storey lower.
#
#   run          565 = 564 before, plus ComplexBlocks.Examples.ShowTransferFunction
#   runnable run 523 = 522 before, plus the same one, a runnable example
#   both flatten counts unmoved: it always flattened
#
# Measured from one binary either side of `OXIDELICA_NO_IMPORTED_RECORDS`
# (/tmp/m253/before.txt: 865/564 and 750/522; /tmp/m253/after.txt:
# 865/565 and 750/523), and the diff of the run lists
# (/tmp/m253/b.ran against /tmp/m253/a.ran) is that one name arriving
# with nothing leaving.
#
# And the check-only `if` above, whose numbers are set out at
# `FLATTEN_FLOOR`:
#
#   run          568 = 565 before, plus CO2,
#                ConstantPropertyLiquidWater and DryAirNasa
#   runnable flatten 754 = 750 before, plus those three and
#                LinearWater_pT_Ambient, which flattens and does not run
#   runnable run 526 = 523 before, plus the same three, all runnable
#                examples
#
# And the LossyGear chain set out at `FLATTEN_FLOOR`:
#
#   run          571 = 568 above, plus HeatLosses, LossyGearDemo1 and
#                LossyGearDemo3; LossyGearDemo2 and TestBearingConversion
#                flatten and stop at an algebraic loop
#   runnable flatten 760 = 755 below, plus all five, runnable examples
#   runnable run 529 = 526 below, plus the three that run
#
# And the subscript family set out at `FLATTEN_FLOOR`:
#
#   run          572 = 571 above, plus TestLinearPower, whose `p`
#                comes out 23 as the library's own assert asks; the
#                three R134a tests flatten and stop at a slice the
#                run decides inside a walked `dofpT`, and at `sat`
#   runnable flatten 764 = 760 below, plus all four, runnable examples
#   runnable run 530 = 529 below, plus TestLinearPower
#
# And the five time tables set out at `FLATTEN_FLOOR`, all of which run:
#
#   run          577 = 572 above, plus Test68 to Test72
#   runnable flatten 769 = 764 below, plus the same five, runnable
#                examples
#   runnable run 535 = 530 below, plus the same five
#
# And the table-based media series set out at `FLATTEN_FLOOR`:
#
#   run          578 = 577 above, plus TestPolynomials, whose own assert
#                holds the fitted cubic to the one it was built from
#   runnable flatten 771 = 769 below, plus both, runnable examples
#   runnable run 536 = 535 below, plus TestPolynomials
#
# And the bare constant set out at `FLATTEN_FLOOR`:
#
#   run          579 = 578 above, plus TestGlycol, whose `u` comes out
#                h - 101300/d by hand
#   runnable flatten 782 = 776 below, plus all six, runnable examples
#   runnable run 537 = 536 below, plus TestGlycol
#
# And run 583 = 579, plus Interaction1, both ControlledTanks and
# ReferenceAir.MoistAir, from /tmp/m264/on.txt. The run list lost
# nothing.
#
# And run 587 = 582 after the carving above, plus the five of the
# Wagner wall: Media.Examples.MoistAir, PsychrometricData,
# TestOnly.MoistAir, TestMultiPort and TestTraceSubstances, all
# runnable examples (/tmp/m266/on.txt against /tmp/m266/off.txt from
# one binary; the off side is the carving's main pass to the digit).
# Nothing left the run list and the flatten list did not move. Runnable
# run 545 = 540 plus the same five.
#
# And run 589 = 587 plus the two bends of the new fittings,
# NewFittings.Bends.CurvedBend and EdgedBend, both runnable examples,
# whose `dp_small` is worked out by walking the library's pressure
# loss (/tmp/m267/on2.txt against /tmp/m267/off2.txt). Nothing left
# the run list. Runnable run 547 = 545 plus the same two.
#
# And run 590 = 589 plus TestAllProperties.LinearWater_pT_Ambient, a
# runnable example, whose linear fluid now reads its reference state
# through the water package that fills it in (/tmp/m268/on.txt against
# /tmp/m268/off.txt, one binary). Nothing left the run list and the
# flatten list did not move. Runnable run 548 = 547 plus the same one.
#
# And run 591 = 590 plus TestReadFile, set out at `FLATTEN_FLOOR`,
# which runs as well. Nothing left the run list.
#
# And run 592 = 591 plus QuadratureLobatto3, whose integrand is handed
# on to `quadStep` rather than called, and is now specialized one call
# deeper (/tmp/m272/on.txt against /tmp/m272/off.txt, one binary). The
# run list gained exactly that name and lost none; the flatten list did
# not move.
#
# And run 593 = 592 plus TestMatrices2b, set out at `FLATTEN_FLOOR`,
# which runs and whose own comparisons hold. The run list gained that
# name and lost none.
#
# And run 594 = 593 plus
# Modelica.Mechanics.MultiBody.Examples.Elementary.Surfaces, a runnable
# example, whose colour map `ColorMaps.jet` sizes a local array by a
# single local worked out before it, which is now handed to the arrays
# as well (/tmp/m276/on.txt against /tmp/m276/off.txt, one binary, the
# off side with OXIDELICA_NO_SCALAR_HANDED). The run list gained that
# name and lost none, and the flatten list did not move.
#
# And run 595 = 594 plus
# Modelica.Media.Examples.TwoPhaseWater.TestTwoPhaseStates, a runnable
# example, written inside a package that extends the water medium and
# now read under that package, so `ph_explicit` is the medium's `true`
# and not a name nothing declares (/tmp/m276/on2.txt against
# /tmp/m276/off2.txt, one binary, the off side with
# OXIDELICA_NO_BARE_ENCLOSING). The run list gained that name and lost
# none, and the flatten list did not move.
#
# And run 596 = 595 plus
# Modelica.Magnetic.QuasiStatic.FundamentalWave.Examples.BasicMachines.InductionMachines.IMS_Start,
# a runnable example, whose rotor power is handed through a
# redeclaration two levels down and now reaches its body with the
# length of `vr` rather than the number of fields of one `Complex`
# (/tmp/m277/on.txt against /tmp/m277/off.txt, one binary, the off
# side with OXIDELICA_NO_WRITERS_LENGTHS_BELOW). The run list gained
# that name and lost none, and the flatten list did not move.
#
# And run 606 is the runner's count of ec6c163 (job 108096607540 of
# run 36142840775): its 595 of the red job of c5a80bc, plus the eleven
# models that tree brought in - the eight of the fixed-start column,
# ArmatureStroke, IMC_Characteristics, IMS_Characteristics, HeatLosses,
# SimpleLiquidWater, TestCylinder, MixingUnitWithContinuousControl and
# ComparisonPullInStroke, and the three of the inner loudness,
# SMPM_Braking, Polyphase.Rectifier and IMC_DOL. The desk counts 607
# on the same tree (/tmp/m278/k_on.txt), and the two run lists differ
# by exactly three names: only the desk runs DrumBoiler and
# SpringWithMass, only the runner runs Dimmer_RL. The floor is taken
# from the lower machine. Flatten 919 is the same on both.
#
# And run 614 is the runner's count of 9e6f772 (job 108171900686 of
# run 36165430620): 606 above plus the eight m279 won before
# `firstTick` - IdealGasN2, HoldWithDAeffects1, HoldWithDAeffects2,
# TickBasedPulse, TickBasedSine, UniformNoise, SampleWithADeffects and
# ClockedWith_AD_DA_Effects - each of them in the runner's run list.
# The desk counts 615 on the same tree (/tmp/m279/on4.txt), and the two
# lists differ by the same three names as before: only the desk runs
# DrumBoiler and SpringWithMass, only the runner runs Dimmer_RL.
#
# And run 615 is the runner's count of 385dce3 (job 108182204408 of
# run 36168556508): 614 plus RotationalSample, the one name its run
# list gained over 9e6f772's. The desk counts 616 on that tree
# (/tmp/m279/on5.txt) by the same three swinging names.
# MomentumBalanceFittings came after it, with 01e0b09, and is not in
# this floor: the runner has not yet counted a tree that holds it.
#
# And run 616 is the runner's count of b87de9e (job 108229171421 of
# run 36182860646): 615 plus MomentumBalanceFittings. The desk counts
# 617 on that tree (/tmp/m280/on2.txt) by the same three swinging
# names: only the desk runs DrumBoiler and SpringWithMass, only the
# runner runs Dimmer_RL.
#
# And run 627 is the runner's count of 72ad638 (job 108267726337 of
# run 36194686934): 616 plus the ten m281 won - five pump Machines,
# TestTemperature2, TestInitialization, BranchingPipes15,
# BranchingPipes16 and LinearColdWater - plus DrumBoiler, which the
# runner now runs as the desk always did. The desk counts 627 on the
# same tree (/tmp/m281/on2.txt), and the two run lists differ by two
# names: only the desk runs SpringWithMass, only the runner runs
# Dimmer_RL (/tmp/m282/d_ran.txt against r_ran.txt).
#
# And run 629 is the runner's count of 473a9bb (job 108304685526 of
# run 36206714158, /tmp/m284/runner.log): 627 plus the two m282 won,
# TestWaterPumpDefault and InverseParameterization. The desk counts
# 629 on the same code (/tmp/m282/on4.txt), and the two run lists
# differ by the same two swinging names and no other: only the desk
# runs SpringWithMass, only the runner runs Dimmer_RL
# (/tmp/m284/d_ran.txt against r_ran.txt).
#
# And run 638 = 629 plus the nine tables set out at `FLATTEN_FLOOR`,
# each of them in the run list of /tmp/m284/on.txt and none in that of
# /tmp/m284/off.txt; nothing left the run list. They are the desk's
# count, and the runner has not counted them yet: they read files and
# no solver is in their way, so nothing swings between the machines.
#
# And run 643 is the runner's count of 563c39f (job 108413191618 of
# run 36245267382): 638 plus AutomaticSeed, Distributions,
# DrydenContinuousTurbulence, UniformNoise and
# UniformNoiseXorshift64star, the five of m286 that run. The desk
# counts 643 on the same tree (/tmp/m286/new.txt).
#
# And run 651 is the runner's count of 307a790 (job 108441560249):
# 643 plus the eight registers set out at `FLATTEN_FLOOR`, all of which
# run. The desk counts 651 on the same tree (/tmp/m287/new.txt).
#
# And run 655 is the runner's count of d0a39b4 (job 108464947025): 651
# plus the four set out at `FLATTEN_FLOOR`, all of which run. The desk
# counts 655 on the same tree (/tmp/m288/sub_new.txt).
#
# And run 658 is the runner's count of 8ce586b (job 108489002796 of run
# 36272505121), which carries the code of e3b8651: 655 plus
# TestCheckValve, ReferenceAir_pT and ReferenceAir_ph, the three of
# m289 that run. The desk counts 658 on the same tree
# (/tmp/m289/on.txt), and flatten stays 948 on both.
#
# And run 662 is the runner's count of 61a974c (job 108616432147,
# /tmp/m293/runner61a.log): 658 plus TestWaterPumpNPSH,
# AST_BatchPlant.Test.TankWithEmptyingPipe1, AST_BatchPlant.Test.TwoTanks
# and Polyphase.Examples.TestSensors, the four of the m292 series that
# run. The desk counts 662 (/tmp/m293/p/on.txt); the two lists differ
# by Dimmer_RL on the runner and SpringWithMass on the desk, as before.
#
# And run 665 is the runner's count of 82f6834, which carries the code
# of b910fdd (job 108663101910 of run 36334661929,
# /tmp/m295/runner8a0.log): 662 plus TestOnly.FlueGas, IdealGasN2Mix
# and MixIdealGasAir, the three mixtures that were handed a record's
# text in a walked body. The desk counts 665 on the same code
# (/tmp/m295/p/ox1.txt), and flatten stays 959 on both.
#
# And run 667 is the lower of two counts of the linspace series of
# 2599b60. The runner's count of 21dc0aa (job 108790150900 of run
# 36378836704, /tmp/m299/ci_lib_full.log) is 668: 665 plus
# ModelicaTest.Math.Random.TestSpecial, TestDistributions and
# TestTruncatedDistributions, whose wall was `unknown function
# linspace`. The desk's pair of 86c8d93 (/tmp/m299/on2.txt, off2.txt)
# counts 667 on both halves: the same three, with SpringWithMass
# refused at its algebraic loop while two passes shared the machine,
# though it runs on its own. The runner has Dimmer_RL and not
# SpringWithMass, as before. Flatten stays 961 on both.
#
# And run 668 is where the runner and the desk now agree. 667 was the
# desk's lower count while two passes shared the machine; the desk now
# counts 668 on both halves of the pair of e44cd03 (/tmp/m302/on.txt,
# off.txt), and the runner counts 668 in the scheduled job
# 108946559041 of run 36427973736 on 3a4b9a6
# (/tmp/m303/runner_job.log). The two lists differ by the swing alone:
# Dimmer_RL on the runner, SpringWithMass on the desk. Flatten stays
# 961 on both.
#
# And run 671 = 668 plus InverseIncompressible_sh_T,
# TestValvesIncompressibleReverse and IncompleteMedia.Glycol47, the
# three that the fold and the slice of 5f435c3 brought to run. The
# runner counts 671 in job 109072163529 of run 36464829405 on 5f435c3
# (/tmp/m305/runner_job.log), and the desk 671 on the pair of the same
# code (/tmp/m303/on.txt). The two lists differ by the swing alone:
# Dimmer_RL on the runner, SpringWithMass on the desk. Flatten stays
# 961 on both.
#
# And run 673 = 671 plus the same Test87 and Test88, both of which
# run: 673 on the runner in job 109136903901 (/tmp/m306/runner_job.log)
# and 673 on the desk (/tmp/m305/on.txt), the lists differing by the
# swing alone, Dimmer_RL on the runner and SpringWithMass on the desk.
#
# And run 675 = 673 plus Modelica.Blocks.Examples.Noise.
# NormalNoiseProperties and UniformNoiseProperties, which fell to a
# step size underflow chasing `time >= t_0 + 1e-7` and run now that the
# threshold is scheduled as a time event: 675 on the runner in job
# 109207542783 of run 36506020824 on b7f04a3 (/tmp/m307/runner_raw.log)
# and 675 on the desk (/tmp/m307/pfq.txt), the lists differing by the
# swing alone, Dimmer_RL on the runner and SpringWithMass on the desk.
#
# And run 676 = 675 plus Modelica.Mechanics.MultiBody.Examples.
# Elementary.ForceAndTorque, which runs now that a component is built
# before the declaration above it that reads its members: 676 on the
# runner in job 109306337264 of run 36537969995 on 5ad730f
# (/tmp/m309/runner_job.log) and 676 on the desk (/tmp/m308/on3.txt),
# the lists differing by the swing alone, Dimmer_RL on the runner and
# SpringWithMass on the desk.
#
# And run 679 = 676 plus ModelicaTest.Media.TestOnly.R134a_setState_phX,
# R134a_setState_pTX and R134a_setState_pTX_high_T, which run since
# d81de04 gave a walked body's local records the values their
# declarations write: 679 on the runner in job 109491191619 of run
# 36593157901 on ea2e93e (/tmp/m312/ci_ea2.log), the same list as run
# 36593103106 on d81de04 (/tmp/m312/ci_d81.log), and 679 on the desk
# (/tmp/m312/on.txt), the lists differing by the swing alone, Dimmer_RL
# on the runner and SpringWithMass on the desk. Raised to what the
# runner printed rather than ahead of it, which is what ea2e93e undid.
#
# And run 680 = 679 less the swing plus AsymmetricalLoad and
# GearConstraint, which run since 02121e2 differentiated another member
# of the singular subset. The runner printed 681 in job 109671097541 of
# run 36646659434 on a0f96f1, code identical to 02121e2
# (/tmp/m316/ci_a0f96f1.log); the desk printed 680 with one binary
# built from the same code (/tmp/m316/old.txt, the old half of the m316
# pair). The lists differ by the swing alone: the runner has Dimmer_RL,
# the desk has neither Dimmer_RL nor SpringWithMass. Set from the lower.
#
# And run 681 = 680 plus ReferenceAir_dT, which runs since 00f3cd2 left
# a call too deep to read again under the flat model's name. The runner
# printed 682 in job 109725113083 of run 36664150519 on 5e0d945
# (/tmp/m317/ci_5e0d945.log, red on the time ceiling alone); the desk
# printed 681 on the same code without either swinging model
# (/tmp/m316/new.txt) and 682 with SpringWithMass (/tmp/m317/p_old.txt).
# Set from the lower.
#
# And run 682, a floor catching up with the runner rather than a model
# won here. The runner printed 682 on f76e71b (/tmp/m318/ci_f76e71b.log)
# and 962 / 682 again on d064889, in job 109821528831 of run 36695245820
# (/tmp/m319/ci_d064889.log:1283), and the two lists of models run are
# identical name for name. The desk printed 962 / 682 with the binary of
# m319 under its old key (/tmp/m319/p_old.txt). The totals agree while
# the swing still sits between them: the runner has Dimmer_RL and not
# SpringWithMass, the desk the other way round.
#
# And run 685 = 682 plus ImpureGenerator, TestRandomIntegers and
# TestRandomNumbers, by the same runner job as `FLATTEN_FLOOR`. The
# lists of models run on the runner and on the desk are 685 each and
# differ by the swing alone, Dimmer_RL on the runner and SpringWithMass
# on the desk, so the lower of the two is the same number.
#
# And run 686, a floor catching up with the runner after the series of
# the `pre` fix, the ladder and the crossing guard (m331). The runner
# printed 966 / 686 and runnable 849 / 644 on 62ebd6b, in job
# 110631858208 of run 36940891022 (/tmp/m332/ci_62ebd6b.log:1309-1310);
# the desk printed 966 / 687 and 849 / 645 with the series in
# (/tmp/m331/on.txt). The two lists of models run differ by one name,
# SpringWithMass, run on the desk and not on the runner
# (/tmp/m332/ran_runner.txt against /tmp/m332/ran_desk_on.txt). Set
# from the lower: 686 = 685 + RLV_Characteristic.
#
# And run 687 = 686 + TestJunctionVolume, the merge of 18da348. The
# runner printed 966 / 687 and runnable 849 / 645 on 0598f2b, in job
# 111268548956 of run 37145520603 (/tmp/m346/runner.log); the desk
# printed 966 / 689 and 849 / 647 on the same tree
# (/tmp/m345/pair/k.txt:1203-1204). The two lists of models run differ
# by the two known swings and nothing else, SpringWithMass and IMC_DOL,
# run on the desk and not on the runner (/tmp/m346/runner_ran_0598f2b.txt
# against /tmp/m346/desk_ran.txt). Set from the lower.
#
# And run 688 = 687 + DiodeBridge2mPulse, the growth past rounding of
# 61533d5. The runner printed 966 / 688 and runnable 849 / 646 on that
# tree, in job 111297535223 of run 37155353522
# (/tmp/m347/ci/ci_61533d5.log); the desk printed 966 / 690 and 849 / 648
# on the same tree (/tmp/m346/pair/k.txt). The two lists of models run
# differ by the same two swings and nothing else, SpringWithMass and
# IMC_DOL (/tmp/m347/ci/runner.ran against /tmp/m347/ci/desk.ran). Set
# from the lower.
#
# And run 689 = 688 + ThyristorBridge2mPulse_RLV, the singular step
# rejected by BDF of eb5c473. The runner printed 966 / 689 and runnable
# 849 / 647 on 0a5dc21, in job 111323897143 of run 37164271055
# (/tmp/m348/ci_0a5dc21.log); the desk printed 966 / 691 and 849 / 649
# on the same compiler (/tmp/m348/b/off.txt). The two lists of models
# run differ by the same two swings and nothing else, SpringWithMass and
# IMC_DOL (/tmp/m348/runner.ran against /tmp/m348/desk_off.ran). Set
# from the lower.
#
# And run 690 = 689 + TestWaterPumpStorage, whose half step of the
# initialization had been refused with the whole step's complaint
# (cee1e83). The runner printed 966 / 690 and runnable 849 / 648 on that
# tree, in job 111370703396 of run 37180073086
# (/tmp/m350/ci_cee1e83.txt); the desk printed 966 / 692 and 849 / 650
# on the same compiler (/tmp/m349/q/on.txt). The two lists of models run
# differ by the same two swings and nothing else, SpringWithMass and
# IMC_DOL (/tmp/m350/runner_ran_cee1e83.txt against
# /tmp/m350/desk_ran_on.txt). Set from the lower.
#
# And run 695 = 690 + DryAirNasa, IdealGases.Air, IdealGases.Nitrogen,
# IdealSteam and SimpleAir, whose steady start is now solved on the
# balances it stands on (8f8af8c). The runner printed 966 / 695 and
# runnable 849 / 653 on that tree, in job 111411398184 of run
# 37193805518 (/tmp/m352/runner.log); the desk printed 966 / 697 and
# 849 / 655 on the same compiler (/tmp/m351/on.txt). The two lists of
# models run differ by the same two swings and nothing else,
# SpringWithMass and IMC_DOL (/tmp/m352/runner_ran.txt against
# /tmp/m352/desk_ran.txt). Set from the lower.
#
# And run 698 = 695 + WaterIF97_ph, WaterIF97OnePhase_ph and
# WaterIF97_pT, whose free start is now read from the modifier an
# `extends` writes on the shared `system` (fdafa44). The runner printed
# 966 / 698 and runnable 849 / 656 on that tree, in job 111444668699 of
# run 37205135184 (/tmp/m353/runner.log); the desk printed 966 / 700 and
# 849 / 658 on the same compiler (/tmp/m352/on.txt). The two lists of
# models run differ by the same two swings and nothing else,
# SpringWithMass and IMC_DOL (/tmp/m353/runner_ran.txt against
# /tmp/m353/desk352.txt). Set from the lower.
#
# And run 700 = 698 + Glycol47 and Essotherm650, which run once an
# equation grounding a name defines nothing else (d85eeb5). The runner printed
# 966 / 700 and runnable 849 / 658 on that tree, in job 111477558821 of
# run 37216348928 (/tmp/m354/runner.log); the desk printed 966 / 702 and
# 849 / 660 on the same compiler (/tmp/m353/r_on.txt). The two lists of
# models run differ by the same two swings and nothing else,
# SpringWithMass and IMC_DOL (/tmp/m354/runner_ran.txt against
# /tmp/m354/desk_ran.txt). Set from the lower.
#
# And run 707 = 700 + IMC_DOL, IMC_Steinmetz, IMC_YD and IMS_Start of
# Machines, IMC_DOL and IMS_Start of FundamentalWave and the FluxTubes
# QuadraticCoreAirgap, which run once a converged block is divided by
# its rows before its columns (dc8ef8d). The runner printed 966 / 707
# and runnable 849 / 665 on that tree, in job 111696260269 of run
# 37289471517 (/tmp/m357/ci/runner.log); the desk printed 966 / 709 and
# 849 / 667 on the same compiler (/tmp/m357/r_off.txt). The difference
# is the same two swings, SpringWithMass and IMC_DOL of QuasiStatic.
# Set from the lower.
#
# And run 708 = 707 + TestSharpEdgedOrifice, which runs once a block
# is solved after the when initial() clauses it reads (1203fe8). The
# runner printed 966 / 708 and runnable 849 / 666 on cabd2b5, in job
# 112028686165 of run 37388781374 (/tmp/m361/runner_names.txt); the desk
# printed 966 / 710 and 849 / 668 on the same compiler
# (/tmp/m360/pair_on.txt). The difference is the same two swings,
# SpringWithMass and IMC_DOL of QuasiStatic. Set from the lower.
#
# And run 710 = 708 + HeatingNPN_NORGate and HeatingPNP_NORGate, which
# run once a derivative whose coefficient is zero is quenched through a
# quotient or a variable (b705c60). The runner printed 966 / 710 and
# runnable 849 / 668 on 06d5a34, in job 112066341819 of run 37400464807
# (/tmp/m362/ci/runner.log), names 1915365239 as before. Against the
# runner's own list on cabd2b5 (/tmp/m361/runner_ran.txt) the two gates
# came, IMC_DOL of QuasiStatic came, and SMPM_VoltageSource of
# FundamentalWave went: the runner's swings traded one model for
# another without the total noticing. The desk runs all three swings
# (/tmp/m362/pair_off.txt, 966 / 712). Set from the runner.
#
# And run 711 = 710 + WaterIF97, which runs once a fixed start is
# weighed against the size of its value (69b4a17). The runner printed
# 966 / 711 and runnable 849 / 669 on 5fe7065, in job 112105401006 of
# run 37412993597 (/tmp/m363/ci_lib.txt). Against the runner's own
# list on 06d5a34 (/tmp/m362/ci/runner_ran.txt) WaterIF97 came and
# nothing went. Set from the runner.
#
# And run 713 = 711 + DryAir1 and DryAir2, which run once two streams
# joined end to end are rewritten as the language says (9d8a4dd, with
# the chapter of 50efbcd). The runner printed 961 / 713 and runnable
# 844 / 671 on 9d8a4dd, in job 112461453652 of run 37519619270
# (/tmp/m369/ci_9d8a4dd.log). The desk pair read 961 / 715 and 844 /
# 673 (/tmp/m368/pair_on.txt); the difference is the two swings
# SpringWithMass and SMPM_VoltageSource, which run on the desk and not
# on the runner. Set from the runner.
#
# And run 716 = 713 + BatteryDischargeCharge, CCCV_CellRC and
# CCCVcharging, which run once a record redeclared by an extends is
# filed under its own class (58a504c). The runner printed 961 / 716
# and runnable 844 / 674 on d58700e, in job 112530851204 of run
# 37540119396 (/tmp/m370/ci_d58700e.log). The desk read 961 / 718 and
# 844 / 676 (/tmp/m370/pair_off.txt); the difference is the same two
# swings, SpringWithMass and SMPM_VoltageSource. Set from the runner.
#
# And run 717 = 716 + QuasiStatic SMPM_Mains, which runs once a slope
# the size of rounding is read as the zero it stands for (fa896d0;
# desk pair /tmp/m372/on.txt against off.txt). The runner printed 961
# / 718 and runnable 844 / 676 on fa896d0, in job 112639640479 of run
# 37574293572 (/tmp/m373/ci_fa896d0b.log); against d58700e its run
# list gained SMPM_Mains and SpringWithMass and lost nothing. The
# second is the swing named above: absent from the runner's list on
# d58700e, present on afd29e6, 75b6878 and fa896d0. A floor that holds
# a swing turns red the first time it swings back, so it is left out
# until it has stood still longer. Set from the runner, less the swing.
#
# And run 718 = 717 + ParallelPumpDropOut, which a re-selected run now
# stops at the caller's ten steps instead of running on to its own
# stop time and refusing there (4a9082d). The runner printed 961 / 719
# and runnable 844 / 677 on 4a9082d, in job 112761438351 of run
# 37612047384 (/tmp/m375/ci_4a9082d.log); against fa896d0 its run list
# gained ParallelPumpDropOut and lost nothing. The 719 holds
# SpringWithMass, the swing named above, which is left out as there.
# Set from the runner, less the swing.
#
# And run 721 = 718 + Rectifier6pulse, Analog.Examples.Rectifier and
# OvervoltageProtection, which the floor reading how far a row's
# coefficients carry the rounding of its unknowns lets past their ten
# steps (e259916). The runner printed 961 / 722 and runnable 844 / 680
# on e259916, in job 112849644622 of run 37638105372
# (/tmp/m376/ci_e259916.log); against 4a9082d its run list gained
# exactly those three and lost nothing. The 722 holds SpringWithMass,
# the swing named above, which is left out as there:
#
#   722 printed - 1 SpringWithMass = 721
#
# And run 724 = 721 + the three IMC_Transformer models, the two of
# Machines and the one of FundamentalWave, which the carried floor
# lets past their first steps (2c67c3d). The runner printed 961 / 726
# and runnable 844 / 684 on 2c67c3d, in job 112910619622 of run
# 37655696217 (/tmp/m377/ci_2c67c3d.log); against e259916 its run
# list gained exactly those three and SMPM_VoltageSource, and lost
# nothing. Both swings named above ran there this time, and both are
# left out:
#
#   726 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 724
#
# And run 732 = 724 + the eight machines the joint weight of a
# zero-slope tie lets run (7135756): IMC_Conveyor, IMC_DCBraking,
# IMC_Inverter, SMPM_Inverter, SMR_DOL and SMR_Inverter of Machines,
# and SMPM_Inverter and SMR_Inverter of FundamentalWave. The runner
# printed 961 / 734 and runnable 844 / 692 on 6251721, the commit
# after it, in job 113205797147 of push run 37745456183
# (/tmp/m380/ci_6251721.log); against a711d1a its run list gained
# exactly those eight and lost nothing. The desk pair printed the same
# 734 / 692 (/tmp/m379/pair_on.txt). Both swings named above ran this
# time, and both are left out, as there:
#
#   734 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 732
#
# A second measurement of the same head, the hand-started run
# 37746692327, had not finished when this was set, and is not read
# here.
#
# And run 734 = 732 + the two five-phase machines the star in a sum of
# two equations lets run (7d0b4ab): SMPM_Inverter_Polyphase and
# SMR_Inverter_Polyphase of FundamentalWave's ComparisonPolyphase. The
# runner printed 961 / 736 and runnable 844 / 694 on 7d0b4ab, in job
# 113332217982 of push run 37783472775 (/tmp/m383/ci_7d0b.log);
# against 6251721 its run list gained exactly those two and lost
# nothing, and it is the desk's run list (/tmp/m381/on.txt) name for
# name. Both swings named above ran this time, and both are left out:
#
#   736 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 734
#
# And run 736 = 734 + SMEE_DOL and SMEE_Rectifier of Machines'
# SynchronousMachines, which the cone's forward pass lets run. The
# runner printed 961 / 738 and runnable 844 / 696 on 72a2372, in job
# 113388412125 of push run 37799702438 (/tmp/m383/ci_72a2.log);
# against 7d0b4ab its run list gained exactly those two and lost
# nothing (/tmp/m384/r7d against /tmp/m384/r72). Both swings named
# above ran again, and both are left out:
#
#   738 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 736
#
# And run 739 = 736 + DemonstrateLightning,
# LightningLosslessTransmissionLine and
# LightningSegmentedTransmissionLine of Analog's Examples, which the
# initialization's second road, weighed by its rows, lets start. The
# runner printed 961 / 741 and runnable 844 / 699 on b71dd3d, in job
# 113588851710 of push run 37858636951 (/tmp/m386/ci_b71d.log);
# against 0441528 (job 113520270320) its run list gained exactly those
# three and lost nothing (/tmp/m386/ran.diff). Both swings named above
# ran again, and both are left out:
#
#   741 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 739
#
# And run 740 = 739 + PolyphaseRectifier of Polyphase's Examples, which
# runs once a refusal the step made is taken for the step's. The
# runner printed 961 / 742 and runnable 844 / 700 on 55e3254, in job
# 113771681244 of push run 37915823345 (/tmp/m388/ci/ci_55e3.log);
# against b71dd3d (job 113588851710) its run list gained exactly
# PolyphaseRectifier and lost nothing. Both swings named above ran
# again, and both are left out:
#
#   742 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 740
#
# And run 741 = 740 + RobotR3.Utilities.MechanicalStructure of
# MultiBody's Systems, which the folding of the reduction's candidate
# names lets run inside the ratio band. The runner printed 961 / 743
# and runnable 844 / 700 on 934d5b8, in job 114323652631 of push run
# 38089761168, at 9245ms flattening and 12749ms running, a ratio of
# 1.379. MechanicalStructure is not a runnable example, so the
# runnable floors do not move. Both swings named above ran again, by
# name in the same log, and both are left out:
#
#   743 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 741
#
# And run 748 = 741 + the seven the dummy given once lets run
# (f3d1bd0): HeatLosses, SpringDamperSystem, BevelGear1D, ActuatedDrive,
# EddyCurrentLosses, HeatTransfer GenerationOfFMUs and
# DifferenceAmplifier. The runner printed 961 / 750 and runnable
# 844 / 707 on 99ec8fc, in job 114379354140 of push run 38108622514,
# at a ratio of 1.478. Both swings ran again, by name in the same log,
# and both are left out:
#
#   750 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 748
#
# And run 750 = 748 + SMEE_Generator and SMPM_VoltageSource of
# Electrical.Machines' SynchronousMachines, which run once the
# reduction goes back to the step that spent a free state when only
# anchored ones are left (9ab5210). The runner printed 961 / 752 and
# runnable 844 / 709 on eb79c22, in job 114480391223 of push run
# 38142945947; that job went red on the ratio band (1.745), not on a
# count, and the counts are printed before the band is judged. Against
# 99ec8fc (job 114379354140) its run list gained exactly those two and
# lost nothing. The swing of the same name is FundamentalWave's, and
# it and SpringWithMass both ran, by name in the same log, and both
# are left out:
#
#   752 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 750
#
# And run 751 = 750 + IMC_Transformer of Electrical.Machines, which
# runs once the implied row of its transformer is read the other way.
# The runner printed 961 / 753 and runnable 844 / 710 twice running,
# on f36fa61 (job 114636827553) and on ffd3bcb (job 114648189923);
# against 3a1480c its run list gained exactly IMC_Transformer. The two
# swings are left out by name as before:
#
#   753 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 751
#
# And run 753 = 751 + SMEE_LoadDump of Electrical.Machines, which runs
# once the chain of c17026e is taken, and SMPM_OpenCircuit of
# QuasiStatic.FundamentalWave. The runner printed 953 / 755 and
# runnable 836 / 712 on c17026e, in job 115050181995 of push run
# 38321408977; that job went red on the Jacobian band alone, and the
# counts are printed before the band is judged. Against ffd3bcb (job
# 114648189923) its run list gained exactly those two and lost nothing.
# The two swings ran, by name in the same log, and are left out:
#
#   755 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 753
#
# And run 754 = 753 + PendulumWithSpringDamper of MultiBody.Elementary,
# which runs once an equation that does not hold its name is kept out
# of the implicit theorem (8788c44). The runner printed 953 / 756 and
# runnable 836 / 713 on 8788c44, in job 115160315372 of push run
# 38356421713; that job went red on the time band alone (run/flatten
# 1.552 against 0.70..1.50), and the counts are printed before the
# band is judged. Against c17026e (job 115050181995) its run list
# gained exactly that one model and lost nothing. The two swings ran
# again, by name in the same log, and are left out:
#
#   756 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 754
#
# And run 757 = 754 + InductorWithHysteresis,
# SinglePhaseTransformerWithHysteresis1 and
# SinglePhaseTransformerWithHysteresis2 of FluxTubes, which run once a
# der of a linear expression is written as the same of the derivatives
# (30b6af6). The runner printed 953 / 759 and runnable 836 / 716 on
# 30b6af6, in job 115236280738 of push run 38379534846; that job went
# red on the work band of points alone (below), and the counts are
# printed before the bands are judged. Against b70320c (job
# 115223810190, whose list is that of 8788c44 name for name) its run
# list gained exactly those three and lost nothing. The two swings ran,
# by name in the same log, and are left out:
#
#   759 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 757
#
# And run 758 = 757 + CompareLineTrunks of Analog.Lines, which runs once
# a section two conditions over leaves out the rows the matching paired
# with nothing and holds them to the answer. Taken as a pair on one
# desk binary (/tmp/s416/ox1, OXIDELICA_NO_SURPLUS_INIT=1 for the off
# half): 760 against 759, the run list gaining exactly that one and
# losing nothing, flatten 953 in both. The two swings ran on the desk
# and are left out:
#
#   760 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 758
#
# And run 761 = 758 + TankWithEmptyingPipe2, TanksWithEmptyingPipe1
# and TestDensity, which run once a swing across a root is read as a
# circle at a hundredth (4be296e). The runner printed 940 / 758 and
# runnable 825 / 716 in the main pass (job 115597617788) and 13 / 5 and
# 11 / 4 in the dear pass (job 115597617937) of push run 38485358468,
# 953 / 763 and 836 / 720 together. Against
# 2e2afe5fe5f09b072389069a296897d2aacf47cf (push run
# 38479447293), the main pass's run list gained exactly those three
# and lost nothing (/tmp/m418/ci/a2, a4). The two swings ran, by name
# in the same list, and are left out:
#
#   763 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 761
#
# And run 762 = 761 + Inverse_sh_TX of
# Modelica.Media.Examples.SolveOneNonlinearEquation, which runs once a
# body carries its medium's records (84f9f7f). The runner printed
# 940 / 759 and runnable 825 / 717 in the main pass (job 115704078965)
# and 13 / 5 and 11 / 4 in the dear pass (job 115704079559) of push run
# 38518964308 for 8be7895, 953 / 764 and 836 / 721 together. Against
# f07ab37 (push run 38497487843) the run list of both passes gained
# exactly Inverse_sh_TX and lost nothing (/tmp/m420/ci/ran_f07.txt,
# art/ran_8be.txt). The two swings ran, by name in the same list, and
# are left out:
#
#   764 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 762
#
# And run 764 = 762 + CCCV_Stack and CCCV_StackRC of
# Modelica.Electrical.Batteries.Examples, which run once a column a
# loud row loses to rounding is read from further away and the line
# search stops counting a row's rounding floor as distance. The
# runner printed 764 / 721 for 0bf1b70 (job 38561302113). From one
# desk binary against the tree of 8050fef, the run list gained
# exactly those two and lost nothing (/tmp/m422/c/pf.txt against
# on.txt), so the runner is expected to print 766:
#
#   766 expected - 1 SpringWithMass - 1 SMPM_VoltageSource = 764
#
# And run 765 = 764 + TanksWithEmptyingPipe2 of
# Modelica.Fluid.Examples.AST_BatchPlant.Test, which runs once a run
# whose first event is refused from the declared starts is taken again
# from where the initialisation left its unknowns. From one desk
# binary, the switch OXIDELICA_NO_INIT_GUESS on and off, the run list
# gained exactly that model and lost nothing (/tmp/m427/pair_off.txt,
# pair_on.txt), and the desk printed 767:
#
#   767 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 765
#
# And run 766 = 765 + SMPM_FieldWeakening of
# Modelica.Electrical.Machines.Examples, which runs once a divisor with
# no names in it at all - `sin(0)` from a rotation the parameters
# folded away - is asked whether it is zero before an inner assignment
# divides by it. From one desk binary, the switch on and off, the run
# list gained exactly that model and lost nothing
# (/tmp/m427/cd_off.txt, cd_on.txt), and the desk printed 768:
#
#   768 printed - 1 SpringWithMass - 1 SMPM_VoltageSource = 766
#
# And run 768 = 766 + 2, the narrowed quench: a variable held at zero
# takes any product it carries to zero, and not only a derivative,
# where the zero is the variable's and not a literal written into the
# product. From one desk binary, OXIDELICA_ZERO_VAR_DER_ONLY on and
# off, the run list gained DoublePendulum, DoublePendulumInitTip and
# IdealMixing1 and lost IdealSteam (/tmp/m430/p_off.txt against
# p_B.txt, 953 / 768 against 953 / 770, 527 Jacobians in both). The
# loss was taken on Roman's word of 2026-10-15; IdealSteam's wall is
# in the solver, not in the quench. The floor is the old floor plus
# the net gain, not the desk's print:
#
#   766 + 3 - 1 = 768
#
# And run 769 = 768 + IdealSteam, the inner edge narrowed to its own:
# an inner value of a torn block that is not a number puts the point
# over an edge only where no residual saw it, and only once the solve
# has stood on a point with every inner value a number. That gives
# back the model the quench took, and its temperature is no longer
# walked to 97 K inside an assignment no residual reads. From one desk
# binary, OXIDELICA_NO_INNER_NAN_EDGE on and off, the run list gained
# exactly IdealSteam and lost nothing, with 527 Jacobians in both
# (/tmp/m432/p_off.txt against p_on.txt, 953 / 770 against 953 / 771):
#
#   768 + 1 = 769
#
# And run 771 = 769 + 2, the narrow handover made the default on
# Roman's word of 2026-10-15: a stage refused as outside what a medium
# answers hands an `Auto` run to the implicit solver once the explicit
# one has taken a step. From one desk binary, OXIDELICA_EDGE_HANDOFF=off
# against unset, the run list gained TestWaterPumpCheckValve and
# TestWaterPumpPowerCharacteristic and lost nothing, the flattened list
# the same line for line, Jacobians 527 to 529, one for each model
# gained (/tmp/m433/pair/off.txt against on.txt, 953 / 771 against
# 953 / 773):
#
#   769 + 2 = 771
#
# And run 772 = 771 + Fourbar_analytic, the second link of the analytic
# loops: a parameter whose initial equation cannot be worked out before
# the run is left to the initialisation instead of being spent as a
# discrete start. From one desk binary, the link off against on, the
# run list gained exactly Fourbar_analytic and lost nothing, the
# flattened list the same line for line, 529 Jacobians in both
# (/tmp/m435/pair2/l1.txt against l12n.txt, 953 / 773 against
# 953 / 774):
#
#   771 + 1 = 772
#
# And run 776 = 772 + 4, a walked body that promises `smoothOrder`
# differentiated through its own statements, and the slope of a call
# that does not name the unknown read as nothing. From one desk binary,
# OXIDELICA_NO_WALKED_DERIVATIVE and OXIDELICA_NO_STILL_SLOPE set
# against unset, the run list gained exactly TestPressureLossDerivatives,
# TestRegRoot2Derivatives, TestRegRoot2ZeroDerivative and
# TestRegSquare2Derivatives and lost nothing, the flattened list the
# same line for line, 529 Jacobians in both (/tmp/m446/pair/off.txt
# against on.txt, 953 / 774 against 953 / 778):
#
#   772 + 4 = 776
#
# And run 778 = 776 + 2, an array handed to a walked body read as
# still where the call proves it so, and a body of nothing but
# assignments differentiated without a promise. From one desk binary,
# OXIDELICA_NO_STILL_ARRAY_INPUT and OXIDELICA_NO_STRAIGHT_BODY set
# against unset, the run list gained exactly Media.Examples.MixtureGases
# and SimpleNaturalGasFixedComposition and lost nothing, the flattened
# list the same line for line, 529 Jacobians in both
# (/tmp/m447/pair/off.txt against on.txt, 953 / 778 against 953 / 780):
#
#   776 + 2 = 778
#
# And run 779 = 778 + ThrottleBody, a second definition of one
# derivative by a bare name read as an alias of the first. From one
# desk binary, OXIDELICA_NO_DER_ALIAS set against unset, the run list
# gained exactly the Clocked utility class ThrottleBody, which is not a
# runnable example, and lost nothing, the flattened list the same line
# for line, 529 Jacobians in both (/tmp/m448/pair/off.txt against
# on.txt, 953 / 780 against 953 / 781, less the swinging SpringWithMass
# and SMPM_VoltageSource):
#
#   778 + 1 = 779
#
# And run 781 = 779 + the same two ComplexMath tests, by the same pair
# as `FLATTEN_FLOOR` (781 against 783 printed, less the same two swings):
#
#   779 + 2 = 781
#
# And run 782 = 781 + LogicalSample, by the same pair as
# `FLATTEN_FLOOR` (784 printed, less the two swings SpringWithMass and
# SMPM_VoltageSource, which are not taken into the floors):
#
#   784 - 2 = 782 = 781 + 1
#
# And run 784 = 782 + LumpedPipeInitialization + TestSources, the
# outflow of an outside stream connector written as 15.2 asks, the
# side of a neighbour read from the set it shares, and the equation
# written element by element. From one desk binary built from the
# final tree, OXIDELICA_NO_OUTSIDE_STREAM, OXIDELICA_NO_STREAM_SIDE_BY_SET
# and OXIDELICA_NO_OUTSIDE_STREAM_ELEMENTS set against unset, the run
# list gained exactly TestJunctionIdeal, TestSources and
# LumpedPipeInitialization and lost nothing, the flattened list the same
# line for line, 529 Jacobians in both (/tmp/m452/pair/off.txt against
# on.txt, 956 / 784 against 956 / 787). TestJunctionIdeal is left out:
# it runs only inside the library check, and on dopri45, on bdf and on
# a plain `simulate` it is refused in the Newton direction of the
# junction's loop at t = 0.50475. That is the review's judgement, by
# analogy with Roman's word of 09.10 on the two swings, not his word on
# this model; if it comes to run on two solvers it may be taken without
# asking. The other two run on dopri45 and bdf and agree:
#
#   787 - 2 swings - TestJunctionIdeal = 784 = 782 + 2
#
# And run 785 = 784 + LinearWater_pT of the media tests with fluid,
# whose steady start is solved on the volume's balances and was
# refused by the substitution of a row nobody reads. From one desk
# binary built from the final tree, OXIDELICA_NO_SWAPPED_ROW_SKIP set
# against unset, the run list gained exactly that model and lost
# nothing, the flattened list the same line for line, 529 Jacobians in
# both (/tmp/m453/pair/off.txt against on.txt, 956 / 787 against
# 956 / 788). It runs on dopri45 and bdf and they agree to twelve
# digits. The swings and TestJunctionIdeal stay out as above:
#
#   788 - 2 swings - TestJunctionIdeal = 785 = 784 + 1
#
# And run 786 = 785 + VolumeFlowRate of the generic resistances, whose
# `dp_small` is worked out by a function with an `assert` and whose
# failed settling left that check behind in the body's own spelling.
# From one desk binary built from the final tree, both switches set
# (OXIDELICA_KEEP_FAILED_SETTLING_CHECKS and
# OXIDELICA_DROP_TAKEN_LENGTH_CHECKS) against unset, the run list
# gained exactly that model and lost nothing, the flattened list the
# same line for line, 529 Jacobians in both (/tmp/m454/off.txt against
# on.txt, 956 / 788 against 956 / 789). It runs on dopri45 and bdf to
# the same numbers. The swings and TestJunctionIdeal stay out:
#
#   789 - 2 swings - TestJunctionIdeal = 786 = 785 + 1
#
# And run 788 = 786 + TestNonlinear and TestColorMapToSvg, by the same
# pair and the same runner print as `FLATTEN_FLOOR` (791 printed by job
# 39143596312 on de01c8e). The swings stay out, SpringWithMass and
# Modelica.Magnetic.FundamentalWave.Examples.BasicMachines
# .SynchronousMachines.SMPM_VoltageSource (the one of
# Electrical.Machines does not swing), and TestJunctionIdeal as above;
# all three stand in the run list of p3on_lists.txt by name:
#
#   791 - 2 swings - TestJunctionIdeal = 788 = 786 + 2
#
# And run 789 = 788 + ThreePhaseTwoLevel_PWM, by the same pair and the
# same runner print as `FLATTEN_FLOOR`. The two machines disagree by
# one model: the runner printed 793 because IMC_InverterDrive runs
# there (4151 points), and on the desk it is refused with a step size
# underflow at t = 0 (`library check --only`, 138 s), so the desk pair
# gave 792. The floor is set from the lower of the two. The swings and
# TestJunctionIdeal stay out, all four stand by name in the run list
# of on_lists.txt and of the runner's print:
#
#   792 - 2 swings - TestJunctionIdeal = 789 = 788 + 1
#
# And run 790 = 789 + TestWaterPumpCharacteristics, by the same desk
# list and runner print as `FLATTEN_FLOOR`. The runner's run list of
# 794 against the desk's of 793 differs by exactly IMC_InverterDrive,
# which still runs there and not here, so the lower is taken. The two
# swings and TestJunctionIdeal stand by name in both run lists and
# stay out:
#
#   793 - 2 swings - TestJunctionIdeal = 790 = 789 + 1
#
# And run 791 = 790 + TestMatricesExamplesSolveLinearEquations, by the
# same desk list and runner print as `FLATTEN_FLOOR`. The runner ran
# 795 and the desk 794, and the floor has to hold on both machines -
# set from the higher, a green compiler turns the preflight red on the
# lower - so the desk is taken. The two swings and TestJunctionIdeal
# stand by name in the desk's run list and stay out:
#
#   794 - 2 swings - TestJunctionIdeal = 791 = 790 + 1
#
# And run 792 = 791 + GyroscopicEffects of MultiBody's
# Rotational3DEffects, by the same desk list and runner print as
# `FLATTEN_FLOOR`. The runner ran 796 and the desk 795, and the lower
# is taken. The two swings and TestJunctionIdeal stand by name in the
# desk's run list and stay out:
#
#   795 - 2 swings - TestJunctionIdeal = 792 = 791 + 1
#
# Held at 792 by the judge of f1d75dc (run 39263588929): the runner ran
# 796 and the desk 795 (/tmp/s462/pair3/off.txt), the same as for
# 7f9b251, and the lower less the same three is the floor as it stands.
#
# And run 793 = 792 + ShowImpedance of Batteries, which runs once an
# import of `ComplexMath.sum` is the function it names and a record's
# fields are measured with what its declaration hands down (a50b920).
# The runner ran 797 in the judge of adac25c (run 39284969969), the
# desk 796 on the same code (/tmp/s462/pair3/on.txt), and the lower is
# taken. The two swings and TestJunctionIdeal stand by name in that run
# list (lines 338, 379 and 481) and stay out:
#
#   796 - 2 swings - TestJunctionIdeal = 793 = 792 + 1
#
# And run 794 = 793 + Blocks.Examples.Filter, which runs once a table
# handed into a walked body stays a table on every road (61d69c1). The
# runner ran 798 in the judge of e193277 (run 39409365054), the desk
# 797 on the same code (/tmp/m469/p13_on_ran.lst), and the lower is
# taken. The runner's one more is IMC_InverterDrive, the model 6ef503d
# named, and nothing else: its run list (artifacts library-main and
# library-dear) against the desk's differs by that name alone. The two
# swings and TestJunctionIdeal stand by name in the desk's run list
# (lines 339, 380 and 482) and stay out. The census of the head
# (/tmp/m470/census.txt) prints the same 797 and 753:
#
#   797 - 2 swings - TestJunctionIdeal = 794 = 793 + 1
#
# And run 795 = 794 + MultiBody's Elementary.InitSpringConstant, which
# runs once a demoted fixed start may speak for a parameter left to the
# initialisation and a parameter bound to that one reads it by name
# rather than as a copy folded from its start. The pair is one binary
# from the final tree, both keys set and unset (/tmp/m474/p2off.txt,
# p2on.txt): 969 / 797 to 969 / 798, the run lists differing by that
# name alone. The runner has not yet counted this tree, so the desk is
# taken, less the same three, which stand by name in its run list
# (lines 224, 381 and 483 of state/m474/p2on.lst):
#
#   798 - 2 swings - TestJunctionIdeal = 795 = 794 + 1
#
# And run 796 = 795 + Fluid's TestComponents.Vessels.TestTankWithTopPorts,
# which runs once a mode is chosen on what an alias says rather than on a
# zero nobody wrote (b295560). The runner printed 969 / 800 and runnable
# 852 / 756 for b295560, judge job 119179925708 of push run 39576520573
# (/tmp/m478/ci_judge.log); the desk pair from one binary printed
# 969 / 799 and 852 / 755, its run lists differing by that name alone
# (state/m477/off.ran, on.ran). The lower machine is the desk, and the
# same three stand by name in its run list (lines 339, 381 and 483 of
# state/m477/on.ran):
#
#   799 - 2 swings - TestJunctionIdeal = 796 = 795 + 1
#
# And run 794 = 796 - 2, lowered on Roman's word of 21.10 (queue item
# 46, answer (a)): a block accepted on the arithmetic floor outside a
# validated solve is now asked whether it is determined, and refused
# when it is not. The word covers the loss of two named models and only
# them, and the pair names exactly those two:
# Polyphase.Examples.PolyphaseRectifier and
# PowerConverters...RectifierBridge2mPulse.ThyristorBridge2mPulse_RLV,
# each of which stood once on a point where a family of switch states
# fits the equations and handed on whichever one it held. The pair is
# one binary from the final tree, `OXIDELICA_NO_FLOOR_DOORS` set and
# unset (state/m479/off.txt, on.txt): 969 / 799 to 969 / 797, the
# flattened lists identical and the run lists differing by those two
# names alone. The runner has not counted this tree, so the desk is
# taken, less the same three, which stand by name in its run list
# (lines 337, 379 and 481 of state/m479/on.ran):
#
#   797 - 2 swings - TestJunctionIdeal = 794 = 796 - 2
#
# And run 795 = 794 + SoftStarter
# (PowerConverters.Examples.ACAC.SoftStarter), which runs once an `if`
# of an initial section whose condition only the run decides joins the
# initial equations rather than the running ones, and once a discrete
# start that only the initial instant can work out is assigned there
# rather than left at zero. The pair is one binary from the final tree
# with both keys set, one set and neither (state/m480/p_off.txt,
# p_mid.txt, p_on.txt): 969 / 797, 969 / 797 and
# 969 / 798, the flattened lists identical and the run lists differing
# by that name alone. The runner has not counted this tree, so the desk
# is taken, less the same three (lines 338, 380 and 482 of
# state/m480/on.ran):
#
#   798 - 2 swings - TestJunctionIdeal = 795 = 794 + 1
#
# And run 796 = 795 + Adder
# (Electrical.Digital.Examples.Utilities.Adder), which runs once a
# model's own output is no longer taken for the source of a set that
# also holds one of its inputs. The pair is one binary from the final
# tree with both keys of m481 set, only the second set, and neither
# (state/m481/q_off.txt, q_mid.txt, q_on.txt): 969 / 798, 969 / 799
# and 969 / 799, the flattened lists identical and the run lists
# differing by that name alone. Adder is not a runnable example, so the
# runnable floors stay. The runner has not counted this tree, so the
# desk is taken, less the same three (lines 339, 381 and 483 of
# state/m481/q_on.ran):
#
#   799 - 2 swings - TestJunctionIdeal = 796 = 795 + 1
#
# Raised to 797 by PressureLoss.Bend, which the bends' records read by
# field name let run. The judge of 13b108f (job 119655055209) printed
# 969 / 801 and runnable 852 / 756; the desk pair of m483 printed
# 800 / 755 (state/m483/pair/on.txt). From the lower, the desk, less
# the same three that swing - SpringWithMass, SMPM_VoltageSource of
# FundamentalWave and TestJunctionIdeal:
#
#   800 - 3 = 797 = 796 + Bend
#
# Raised to 799 by PressureLoss.SeveralTestCases and
# Math.TestInterpolateParametric, which the secant across an overshot
# root and the derivative of a table hunt let run (0dbc757). The judge
# of 6fbf74e (job 119724420475) printed 969 / 803 and runnable
# 852 / 758; the desk pair of m484 printed 802 / 757
# (state/m484/f_on.txt). From the lower, the desk, less the same three
# that swing - SpringWithMass, SMPM_VoltageSource of FundamentalWave
# and TestJunctionIdeal:
#
#   802 - 3 = 799 = 797 + 2
#
# Raised to 803 by the four the narrow-2 merge lets run (8784fce):
# Fluid's TraceSubstances.RoomCO2 and RoomCO2WithControls,
# TestMultiPortTraceSubstances and MediaTestModels.Air.MoistAir. The
# judge of 8784fce (job 120369329657 of push run 39930241700) printed
# 969 / 807 and runnable 852 / 762; the desk pair of m491 printed
# 969 / 806 and 852 / 761 (state/m491/on.txt). From the lower, the
# desk, less the same three that swing, which stand by name in its run
# list (lines 341, 383 and 487 of state/m491/on.ran):
#
#   806 - 3 = 803 = 799 + 4
#
# Raised to 805 by the same two of Clocked. From the lower, the desk
# (808; the runner's extra name is IMC_InverterDrive), less the same
# three that swing, all three in /tmp/m499/on.list:
#
#   808 - 3 = 805 = 803 + 2
#
# Raised to 806 by Transformer, by the judge of eae8911 (job 120879696214 of push run 40087755731),
# 810, and the desk pair of m502, 809 (/tmp/m502/on.txt). From the
# lower, the desk, less the same three that swing:
#
#   809 - 3 = 806 = 805 + 1
#
# Raised to 807 by the judge of run 40199290194 (job 121212082719),
# 973 / 811, and the desk, 973 / 810 (/tmp/m517/c_off.txt). From the
# lower, the desk, less the same three that swing:
#
#   810 - 3 = 807 = 806 + 1
#
# Raised to 809 by the fold of 586c99c, by the judge of push run
# 40475886296 (job 122130937702), 973 / 812, the same as the desk
# (/tmp/m521/on.txt). The runner gains InverseCapacity only, since
# IMC_InverterDrive ran there already (811 + 1); the desk gains both
# (810 + 2). The two machines print the same for the first time since
# IMC_InverterDrive parted them. Less the same three that swing:
#
#   812 - 3 = 809 = 807 + 2
#
# Lowered by one, and the one is named: the silent chain was turned off
# by default (m529), and `Modelica.Fluid.Examples.AST_BatchPlant.Test.
# OneTank` ran only through it. The pair of one binary differs by that
# line alone (/tmp/m529/off.txt 973 / 811, /tmp/m529/on.txt 973 / 812):
#
#   809 - OneTank = 808
#
# Raised to 812 by the zero for what a `when` assigns (29dd011), by the
# judge of push run 40794887161 (job 123225951329), 973 / 815, the same
# as the desk (/tmp/m534/t_on.txt 973 / 815). The four it gains are
# `Spice3.Examples.Nor`, `Spice3BenchmarkMosfetCharacterization` and
# both `Test33`. Less the same three that swing:
#
#   815 - 3 = 812 = 808 + 4
#
# And up by the three of e5cde1d, `QuasiStatic` `TransformerTestbench`,
# `SMPM_MTPA` and `SMR_CurrentSource`, by the judge of push run
# 40925505232 for b555acb, 973 / 818, less the same three that swing:
#
#   818 - 3 = 815 = 812 + 3
#
# And up by the two of the alternating path (9db0344), `SMPM_NoLoad`
# and `Noise.Utilities.Parts.MotorWithCurrentControl`, by the judge of
# push run 40995031093 for 6a40553, 973 / 820, the same as the desk
# (/tmp/m543/preflight.txt), less the same three that swing:
#
#   820 - 3 = 817 = 815 + 2
#
# Then 9533804, which narrows a blind tie at index reduction to the
# states the bordered constraint determines, won
# SMEE_Generator_Polyphase. The judge of push run 41298725243 for
# 9533804 printed 973 / 821, runnable 855 / 773, less the same three
# that swing (SpringWithMass, SMPM_VoltageSource of FundamentalWave,
# TestJunctionIdeal):
#
#   821 - 3 = 818
#
# Then 9bd18d2, which prefers in an open bordered tie the states no
# earlier reduction weighed, won SMEE_Generator of FundamentalWave.
# The judge of push run 41315515070 for c107c7e printed 973 / 822,
# runnable 855 / 774, less the same three that swing:
#
#   822 - 3 = 819
#
# Then 6f65957, which weighs a re-selection's candidates by the change
# their own size makes, won SMPM_Braking, and MovingActuatedDrive came
# back beside it. The judge of push run 41337538135 for c9c3306 printed
# 973 / 825, runnable 855 / 777, the same as the desk, the run lists
# against those of 41327110542 differing by exactly those two. That
# judge was red on its Jacobian band, not on a count. Less the same
# three that swing:
#
#   825 - 3 = 822
#
# The fold guard (a9a1c63) won one more. The desk printed 973 / 826
# (/tmp/m570/preflight2.txt) and the judge of run 41692484782 on
# 84ae176 printed `OK: 2671 files read, 973 flatten, 826 run; runnable
# 855 flatten, 778 run`. Less the three that swing, SpringWithMass,
# SMPM_VoltageSource of FundamentalWave and TestJunctionIdeal:
#
#   826 - 3 = 823
#
# Then the modes rule (2aa8a6f), which reads the chosen branches'
# definitions before settling a mode, won TestBearingConversion. The
# desk printed 975 / 827 (/tmp/m577x/preflight.txt) and the judge of
# run 41928064535 on fb1ccec printed `OK: 2671 files read, 975 flatten,
# 827 run; runnable 857 flatten, 779 run`. Less the same three that
# swing:
#
#   827 - 3 = 824
#
# Then the start-block default (4c22325), which takes the start's
# implicit blocks as systems, won the three IMC_Initialize of Machines,
# FundamentalWave and QuasiStatic. The desk printed 974 / 830
# (/tmp/m581/on.txt) and the judge of push run 42027424096 on bd735a5
# printed `OK: 2671 files read, 974 flatten, 830 run; runnable 856
# flatten, 782 run`. Less the same three that swing:
#
#   830 - 3 = 827
#
# Then the fold of a guard written over parameters alone (c0a559b)
# won three Spice3 inverters. The desk printed 974 / 833
# (/tmp/m585/on.txt) and the judge of push run 42116543027 on e847455
# printed `OK: 2671 files read, 974 flatten, 833 run; runnable 856
# flatten, 785 run`. Less the same three that swing (SpringWithMass,
# SMPM_VoltageSource FW, TestJunctionIdeal):
#
#   833 - 3 = 830
# The split secant's one side won Inverter: the judge of 42163083623
# printed 834 run, so 834 - 3 = 831.
# A delay of nought won Modelica.Electrical.Digital.Examples.Utilities.RS,
# which has no experiment and so counts in the run total only. The
# desk's preflight printed `OK: 2671 files read, 974 flatten, 835 run;
# runnable 856 flatten, 786 run` (/tmp/m596/pre.txt:2399), so
# 835 - 3 = 832, and the runnable floor stays at 786 - 3 = 783.
# The chain through arithmetic (8a669d9) won OneTank and
# TestSweptVolume. The judge of push run 42310740390 printed 974
# flatten, 837 run (the desk's /tmp/m598/on.txt printed the same), so
# 837 - 3 = 834.
# The moving table (ea84255): the judge of push run 42354475664 (job
# 128371171177) printed 974 flatten, 838 run, so 838 - 3 = 835.
# The unknown-divisor rule (5c9197c) won the three IMC_withLosses of
# Machines, FundamentalWave and QuasiStatic.FundamentalWave: the judge
# of push run 43409657587 (job 131860987835) printed 974 flatten,
# 841 run, so 841 - 3 = 838.
# The array-input repairs won ModelicaTest.Math.TestBooleanFunctions:
# the pair /tmp/m672/p_on.raw printed 842 run, so 842 - 3 = 839.
# IncompressibleFluidNetwork: the preflight /tmp/m676/preflight.txt
# printed 843 run, so 843 - 3 (SpringWithMass, SMPM_VoltageSource of
# FundamentalWave, TestJunctionIdeal) = 840.
# NonCircularPipes, won by pairing a lost written initial condition with
# a state of its own instance: the pair /tmp/m681/p2on.txt printed 844
# run against 843 off, no victims, so 844 - 3 = 841.
# Rotational.Examples.Friction, won by setting a ring of switches down
# once: the pair /tmp/m683/p1_on.txt printed 845 run against 844 off,
# no victims, and the preflight /tmp/m684/preflight.txt the same, so
# 845 - 3 (SpringWithMass, SMPM_VoltageSource FW, TestJunctionIdeal) = 842.
# ReferenceAir.Inverse_sh_TX and IncompleteMedia.ReferenceMoistAir, won
# by walking the ice's Gibbs function with its Complex arithmetic: the
# pair /tmp/m686/p_on.txt printed 847 run against 845 off, no victims,
# so 847 - 3 (SpringWithMass, SMPM_VoltageSource FW, TestJunctionIdeal)
# = 844.
# BranchingPipes1, BranchingPipes13, BranchingPipes14, SeriesPipes2 and
# TestMixingVolumesPressureStates, won by the narrow state swap with the
# stall gate: the full desk prints /tmp/m691/preflight2.txt and
# /tmp/m692/preflight{3,4,5,6}.txt all printed 852 run against the
# head's 847 (/tmp/m692/head1.txt), no victims, so 852 - 3
# (SpringWithMass, SMPM_VoltageSource FW, TestJunctionIdeal) = 849,
# Roman's word of 2026-11-16.
# And 851 = 854 - 3 on 2026-11-18, the judge's print of run 44197305414
# on 93e9178 less the same three swinging models, after the seven cheap
# names came back into this pass. Two of the three that ran in the
# carved-out set are among those seven, which is why the heavy run floor
# fell in the same move while this one rose.
# And 852 = 855 - 3 (SpringWithMass, SMPM_VoltageSource FW,
# TestJunctionIdeal, all three seen running in that same print), the
# judge of run 44488845654 on b1ee56d4; see `FLATTEN_FLOOR`.
# And 855 = 858 - 3: the long initialization step for every dead column
# won AmplifierWithOpAmpDetailed, ReferenceAir.MoistAir1 and MoistAir2.
# The pair /tmp/m783/pair_on.txt (binary oxa, md5 8b077aa6) printed
# 986 / 858 against the off half's 855, flattening work equal byte for
# byte, no victims, less the same three swings (SpringWithMass,
# SMPM_VoltageSource FW, TestJunctionIdeal). Roman's word of 2026-11-24.
# And 856 = 855 + RobotR3.OneAxis, won by the resume bordered rule of
# m832 made the default: the pair /tmp/m832/c_off.cap and c_on.cap
# (binary ox2, md5 0b7db456) printed 858 against 859, no victims, and
# the heavy basket equal by lists and counters (/tmp/m833, /tmp/m834
# A/A). Raised on Roman's word of 2026-12-21, ahead of the judge.
# And 857 = 856 + ThyristorBridge2mPulse_RLV, won by the backward
# difference made the default: the pair of m845 printed 986 / 860 on
# against 859 off, no victims, running 1789 s both halves, so 860 less
# the same three swings. Roman's word of 2026-12-22.
# And 860 = 863 - 3: the switches asked again before the start, made
# the default, won SMEE_DOL, SMEE_Rectifier and RobotR3 GearType2. The
# pair /tmp/m849/pair_off.txt and pair_on.txt (binary ox1, md5
# b0d6b3dd) printed 986 / 863 on against 860 off, no victims, running
# 1790 s off and 1793 s on, so 863 less the same three swings.
# And 862 = 865 - 3: the hidden-constraint search asked where the
# matching stumbles, made the default, won IMC_DOL_Polyphase and
# IMS_Start_Polyphase. The pair /tmp/m872/off.txt and on.txt (binary
# ox6b, md5 557c49ac) printed 986 / 865 on against 863 off, run lists
# equal but for the two, no victims, running 1827 s off and 1831 s on,
# so 865 less the same three swings (SpringWithMass,
# SMPM_VoltageSource FW, TestJunctionIdeal).
# Raised on 2026-12-26 by the judge of 1d818a65 (run 51814579292, job
# 160200829379): "987 flatten and 866 run; runnable 868 flatten and
# 816 run", the win being HysteresisModelComparison. 866 printed - 3 swings = 863.
# Raised on 2026-12-27 by the judge of 79b64efd (run 52094582210, job
# 161094766815): "993 flatten, 872 run; runnable 874 flatten, 822 run",
# the wins being TestFiles, TestInternal and TestStreams. 872 printed - 3 swings = 869.
# Raised on 2026-12-27 by the judge of d4544b55 (run 52129628314, job
# 161209208746): "994 flatten, 873 run; runnable 875 flatten, 823 run",
# the win being CascadeControlledDrive.AbsoluteClocks. 873 printed - 3 swings = 870.
# The creeping run handed to the implicit solver: the pair
# /tmp/m896/off.txt and on.txt (binary ox6, md5 d1618a98) printed
# 994 / 874 on against 994 / 873 off, no victims, the win being
# Sensors.TestTemperature1, running 1891 s off and 1864 s on.
# 874 printed - 3 swings (SpringWithMass, SMPM_VoltageSource FW,
# TestJunctionIdeal) = 871. Raised with the change itself, ahead of the
# judge, on Roman's word of 2026-12-28.
# `dhseqr` and `dgglse` of LAPACK answered here: the pair
# /tmp/m899/off.txt and on.txt (binary ox5, md5 2e2551d3) printed
# flatten and run 996 / 876 on against 994 / 874 off, no victims, the wins being
# ModelicaTest.Math.TestMatrices and TestVectors, running 1846 s off
# and 1822 s on. 876 printed - 3 swings (SpringWithMass,
# SMPM_VoltageSource FW, TestJunctionIdeal) = 873. Raised with the change
# itself, ahead of the judge.
# A short class keeps the values written in its brackets, and a matrix
# is raised to a power by multiplying: the pair /tmp/m900/off.txt and
# on.txt (binary ox1, md5 09e11060) printed
# flatten and run 998 / 878 on against 996 / 876 off, no victims, the
# wins being
# ModelicaTest.Fluid.TestExamplesVariants.InverseParameterization_laminar
# and InverseParameterization_turbulent, running 1977 s off and 1816 s
# on. 878 printed - 3 swings
# (SpringWithMass, SMPM_VoltageSource FW, TestJunctionIdeal) = 875.
# Raised with the change itself, ahead of the judge.
RUN_FLOOR=875
# And runnable flatten 755 = 754 above, plus Filter, which is a
# runnable example and flattens without running.
#
# And runnable flatten 776 = 771, plus the five conditions of
# components set out at `FLATTEN_FLOOR`, all runnable examples.
#
# And runnable flatten 783 = 782, plus PsychrometricData, a runnable
# example set out at `FLATTEN_FLOOR`.
#
# And runnable flatten 793 = 783 plus the ten, runnable run 541 = 537
# plus the four, all of them runnable examples (/tmp/m264/on.txt).
#
# And runnable flatten 802 = 793 plus the nine set out at
# `FLATTEN_FLOOR`, all runnable examples (/tmp/m265/p2/on.txt).
#
# And runnable flatten 802 = 799 plus the three of m267 set out at
# `FLATTEN_FLOOR`, runnable run 547 = 545 plus the two bends set out at
# `RUN_FLOOR` (/tmp/m267/on2.txt).
#
# And runnable flatten 803 = 802, runnable run 549 = 548, both plus
# TestReadFile set out at `FLATTEN_FLOOR` (/tmp/m270/off2.txt).
#
# And runnable run 550 = 549 plus QuadratureLobatto3, a runnable
# example, set out at `RUN_FLOOR` (/tmp/m272/on.txt).
#
# And runnable flatten 804 = 803, runnable run 551 = 550, both plus
# TestMatrices2b set out at `FLATTEN_FLOOR` (/tmp/m274/on.txt).
#
# And runnable run 552 = 551 plus Surfaces, set out at `RUN_FLOOR`
# (/tmp/m276/on.txt).
#
# And runnable run 553 = 552 plus TestTwoPhaseStates, set out at
# `RUN_FLOOR` (/tmp/m276/on2.txt).
#
# And runnable run 554 = 553 plus the quasi-static IMS_Start, set out
# at `RUN_FLOOR` (/tmp/m277/on.txt).
#
# And runnable run 564 is the runner's count of ec6c163: its 553 of
# the red job of c5a80bc plus the eleven set out at `RUN_FLOOR`, all
# runnable examples. The desk counts 565, by the same three names;
# runnable flatten is 804 on both.
#
# And runnable run 572 is the runner's count of 9e6f772: 564 plus the
# same eight set out at `RUN_FLOOR`, all runnable examples. The desk
# counts 573 on that tree; runnable flatten is 804 on both.
#
# And runnable run 573 is the runner's count of 385dce3: 572 plus
# RotationalSample, a runnable example.
#
# And runnable run 574 is the runner's count of b87de9e (run
# 36182860646): 573 plus MomentumBalanceFittings, a runnable example.
# The desk counts 575 on that tree; runnable flatten is 804 on both.
#
# And runnable run 585 is the runner's count of 72ad638 (run
# 36194686934), the same as the desk's on that tree
# (/tmp/m281/on2.txt): the eleven set out at `RUN_FLOOR` are all
# runnable examples, and the two swinging names cancel. Runnable
# flatten is 804 on both.
#
# And runnable run 587 is the runner's count of 473a9bb (job
# 108304685526 of run 36206714158), the same as the desk's
# (/tmp/m282/on4.txt): the two m282 won are runnable examples.
# Runnable flatten is 804 on both.
#
# And runnable flatten 813 and runnable run 596 are both nine above,
# the tables set out at `FLATTEN_FLOOR` (/tmp/m284/on.txt).
#
# And runnable flatten 820 = 813 plus seven of the eight Noise examples
# set out at `FLATTEN_FLOOR`, runnable run 601 = 596 plus the five set
# out at `RUN_FLOOR`: the runner's count of 563c39f, the same as the
# desk's on that tree (/tmp/m286/new.txt).
#
# And runnable flatten 828 = 820 plus the eight registers, runnable run
# 609 = 601 plus the same eight: the runner's count of 307a790, the
# same as the desk's (/tmp/m287/new.txt).
#
# And runnable flatten 832 = 828 plus the four set out at
# `FLATTEN_FLOOR`, runnable run 613 = 609 plus the same four: the
# runner's count of d0a39b4, the same as the desk's
# (/tmp/m288/sub_new.txt).
#
# And runnable run 616 = 613 plus the same three set out at
# `RUN_FLOOR`, all runnable examples; runnable flatten stays 832. The
# runner's count of 8ce586b, the same as the desk's (/tmp/m289/on.txt).
#
# And runnable flatten 841 = 832 plus the same two stacks and seven
# mixtures set out at `FLATTEN_FLOOR`, all runnable examples: the
# runner's count of 0cabdad (/tmp/m292/runner0cab.log), the same as
# the desk's (/tmp/m291/on.txt). Runnable run stays 616 on both.
#
# And runnable flatten 843 = 841 plus BatchPlant_StandardWater and
# TestWaterPumpNPSH, runnable run 620 = 616 plus the four set out at
# `RUN_FLOOR`, all runnable examples: the runner's count of 61a974c
# (/tmp/m293/runner61a.log), the same as the desk's (/tmp/m293/p/on.txt).
#
# And runnable run 623 = 620 plus the same three set out at
# `RUN_FLOOR`, all runnable examples; runnable flatten stays 843. The
# runner's count of 82f6834 (/tmp/m295/runner8a0.log), the same as the
# desk's (/tmp/m295/p/ox1.txt).
#
# And runnable flatten 845 = 843 plus TestDistributions and
# TestTruncatedDistributions, both runnable examples set out at
# `FLATTEN_FLOOR`; runnable run stays 623. The runner's count of
# 50b0413 (/tmp/m297/runner.log), the same as the desk's
# (/tmp/m296/pffull.txt).
#
# And runnable run 625 = 623 plus the three set out at `RUN_FLOOR` and
# less SpringWithMass, the lower of the runner's 626
# (/tmp/m299/ci_lib_full.log) and the desk's 625 (/tmp/m299/on2.txt);
# runnable flatten stays 845 on both.
#
# And runnable run 626 is the same agreement as run 668 above: the
# runner's 626 in job 108946559041 (/tmp/m303/runner_job.log) and the
# desk's 626 on both halves of /tmp/m302; runnable flatten stays 845.
#
# And runnable run 629 = 626 plus the same three set out at
# `RUN_FLOOR`, all runnable examples: the runner's 629 in job
# 109072163529 (/tmp/m305/runner_job.log) and the desk's 629
# (/tmp/m303/on.txt); runnable flatten stays 845.
#
# And runnable 847 and 631 = 845 and 629 plus Test87 and Test88, both
# runnable examples: the runner's 847/631 in job 109136903901
# (/tmp/m306/runner_job.log) and the desk's 847/631 (/tmp/m305/on.txt).
#
# And runnable run 633 = 631 plus the same two Noise models, both
# runnable examples: the runner's 847/633 in job 109207542783
# (/tmp/m307/runner_raw.log) and the desk's 847/633 (/tmp/m307/pfq.txt).
#
# And runnable run 634 = 633 plus ForceAndTorque, a runnable example:
# the runner's 847/634 in job 109306337264 (/tmp/m309/runner_job.log)
# and the desk's 847/634 (/tmp/m308/on3.txt).
#
# And runnable run 637 = 634 plus the same three R134a models, all
# runnable examples: the runner's 847/637 in job 109491191619
# (/tmp/m312/ci_ea2.log) and the desk's 847/637 (/tmp/m312/on.txt).
#
# And runnable run 638 by the same pair: the runner's 847/639 and the
# desk's 847/638, set from the lower for the same swing.
#
# And runnable run 639 = 638 plus ReferenceAir_dT, a runnable example,
# by the same three: the runner's 847/640 on 5e0d945, the desk's 847/639
# without the swing and 847/640 with it. Set from the lower.
#
# And runnable flatten 846 = 847 less the Oscillator, a runnable
# example carved into the scheduled run; see `FLATTEN_FLOOR`.
#
# And runnable run 640 by the same runner job as `RUN_FLOOR` above: the
# runner printed 846 / 640 on d064889 (/tmp/m319/ci_d064889.log:1284) and
# the desk 846 / 640 (/tmp/m319/p_old.txt).
#
# And runnable 849 / 643, the three runnable examples of the impure
# generator, by the runner job of `FLATTEN_FLOOR` on 7ba42fa5961357cefd4efcd27be59702a71dec10; the
# helper block is not runnable and moves only the flatten count.
#
# And runnable run 644 by the same runner job as `RUN_FLOOR` (62ebd6b,
# job 110631858208): 849 / 644 there against 849 / 645 on the desk, the
# difference SpringWithMass. Flatten 849 stands, the runner printing no
# more.
#
# And runnable run 645 by the same runner job as `RUN_FLOOR` (0598f2b,
# job 111268548956): 849 / 645 there against 849 / 647 on the desk, the
# difference the same two swings.
#
# And runnable run 646 by the same runner job as `RUN_FLOOR` (61533d5,
# job 111297535223): 849 / 646 there against 849 / 648 on the desk, the
# difference the same two swings.
#
# And runnable run 647 by the same runner job as `RUN_FLOOR` (0a5dc21,
# job 111323897143): 849 / 647 there against 849 / 649 on the desk, the
# difference the same two swings.
#
# And runnable run 648 by the same runner job as `RUN_FLOOR` (cee1e83,
# job 111370703396): 849 / 648 there against 849 / 650 on the desk, the
# difference the same two swings; TestWaterPumpStorage is a runnable
# example.
#
# And runnable run 653 by the same runner job as `RUN_FLOOR` (8f8af8c,
# job 111411398184): 849 / 653 there against 849 / 655 on the desk, the
# difference the same two swings; all five gas and steam test models are
# runnable examples.
#
# And runnable run 656 by the same runner job as `RUN_FLOOR` (fdafa44,
# job 111444668699): 849 / 656 there against 849 / 658 on the desk, the
# difference the same two swings; the three water test models are
# runnable examples.
#
# And runnable run 658 = 656 + Glycol47 and Essotherm650 by the same
# runner job as `RUN_FLOOR` (d85eeb5, job 111477558821): 849 / 658
# there against 849 / 660 on the desk, the difference the same two
# swings; both media test models are runnable examples.
#
# And runnable run 665 = 658 + the seven of `RUN_FLOOR` above, by the
# same runner job (dc8ef8d, job 111696260269): 849 / 665 there against
# 849 / 667 on the desk, the difference the same two swings.
#
# And runnable run 666 = 665 + TestSharpEdgedOrifice, a runnable
# example, by the same runner job as `RUN_FLOOR` (cabd2b5, job
# 112028686165): 849 / 666 there against 849 / 668 on the desk, the
# difference the same two swings.
#
# And runnable run 668 = 666 + the two NOR gates of `RUN_FLOOR` above,
# both runnable examples, by the same runner job (06d5a34, job
# 112066341819): 849 / 668 there against 849 / 670 on the desk.
#
# And runnable run 669 = 668 + WaterIF97, a runnable example, by the
# same runner job as `RUN_FLOOR` (5fe7065, job 112105401006).
#
# And runnable run 671 = 669 + DryAir1 and DryAir2, both runnable
# examples, by the same runner job as `RUN_FLOOR` (9d8a4dd, job
# 112461453652): 844 / 671 there against 844 / 673 on the desk, the
# difference the same two swings.
#
# And runnable flatten 844 = 849 less the five refused giants carved
# into the scheduled run; see `FLATTEN_FLOOR`.
#
# And runnable flatten 836 = 844 less the eight refused giants carved
# out on 2026-10-12, all runnable examples; see `FLATTEN_FLOOR`.
#
# And runnable flatten 838 = 836 + the two ComplexMath tests, both
# runnable examples, by the same pair as `FLATTEN_FLOOR`.
#
# And runnable flatten 839 = 838 + LogicalSample, a runnable example,
# by the same pair as `FLATTEN_FLOOR`: 839 printed.
#
# And runnable flatten 843 = 839 + the four of `FLATTEN_FLOOR`, all
# runnable examples, by the same pair and runner print (job
# 39143596312): 843 printed.
#
# And runnable flatten 845 = 843 + the two of `FLATTEN_FLOOR`, both
# runnable examples, by the same pair and runner print (run
# 39160476888): 845 printed.
#
# And runnable flatten 847 = 845 + the two of `FLATTEN_FLOOR`, both
# runnable examples, by the same desk list and runner print (run
# 39173922127): 847 printed on both machines.
#
# And runnable flatten 848 = 847 + the one of `FLATTEN_FLOOR`, a
# runnable example, by the same desk list and runner print (run
# 39193932414): 848 printed on both machines.
#
# And runnable flatten 850 = 848 + the two of `FLATTEN_FLOOR`, both
# runnable examples, by the same desk list and runner print (run
# 39240925726): 850 printed on both machines.
#
# And runnable flatten 851 = 850 + ShowImpedance of `FLATTEN_FLOOR`, a
# runnable example, by the same desk list and runner print (run
# 39263588929): 851 printed on both machines.
#
# And runnable flatten 852 = 851 + TestTankWithTopPorts of
# `FLATTEN_FLOOR`, a runnable example, by the same desk pair
# (/tmp/m467/on.txt, off.txt).
#
# And runnable flatten 853 = 852 + the one of those two that is a
# runnable example (which one is not looked up here): 853 printed on
# both machines.
#
# And runnable flatten 854 = 853 + Transformer, a runnable example:
# 854 printed by the judge of eae8911 (job 120879696214 of push run 40087755731) and the
# desk pair of m502 (/tmp/m502/on.txt).
#
# And runnable flatten 855 = 854 + 1: printed by the judge of 6d683d8
# (job 120922213566 of push run 40102876975) and the desk pair of m503
# (/tmp/m503/on.txt).
# And 856 = 855 + `SimpleNaturalGas`, by the same judge of ad240e6
# (job 126381832108).
# And 857 = 856 + QuasiStatic `IMC_withLosses`, a runnable example let
# past the guard on values by its print under `when initial()`: printed
# by the judge of 6a8f9e5 (job 126437647954 of push run 41780306883).
# And 856 = 857 - HeatExchangerSimulation, carried into the heavy set;
# see `FLATTEN_FLOOR`.
# And 858 = 856 + TestBooleanFunctions and SMPM_ResistiveBraking; see
# `FLATTEN_FLOOR`.
# And 859 = 858 + IncompressibleFluidNetwork; see `FLATTEN_FLOOR`.
# And 866 = 859 + the seven, all of them runnable examples; the judge's
# print of run 44197305414 on 93e9178.
# And 867 = 866 + TestWallFriction; the judge of run 44488845654 on
# b1ee56d4, see `FLATTEN_FLOOR`.
# Raised on 2026-12-26 by the judge of 1d818a65 (run 51814579292, job
# 160200829379): "987 flatten and 866 run; runnable 868 flatten and
# 816 run", the win being HysteresisModelComparison. 868 printed.
# Raised on 2026-12-27 by the judge of 79b64efd (run 52094582210, job
# 161094766815): "993 flatten, 872 run; runnable 874 flatten, 822 run",
# the wins being TestFiles, TestInternal and TestStreams. 874 printed.
# Raised on 2026-12-27 by the judge of d4544b55 (run 52129628314, job
# 161209208746): "994 flatten, 873 run; runnable 875 flatten, 823 run",
# the win being CascadeControlledDrive.AbsoluteClocks. 875 printed.
# `dhseqr` and `dgglse` of LAPACK answered here: the pair
# /tmp/m899/off.txt and on.txt (binary ox5, md5 2e2551d3) printed
# runnable 877 / 826 on against 875 / 824 off, no victims, the wins being
# ModelicaTest.Math.TestMatrices and TestVectors, running 1846 s off
# and 1822 s on. 877 printed. Raised with the change itself, ahead of
# the judge.
# A short class keeps the values written in its brackets, and a matrix
# is raised to a power by multiplying: the pair /tmp/m900/off.txt and
# on.txt (binary ox1, md5 09e11060) printed
# runnable 879 / 828 on against 877 / 826 off, no victims, the wins being
# ModelicaTest.Fluid.TestExamplesVariants.InverseParameterization_laminar
# and InverseParameterization_turbulent, running 1977 s off and 1816 s
# on. 879 printed.
# Raised with the change itself, ahead of the judge.
# And 883 = 879 + the four short models named at FLATTEN_FLOOR, all four
# runnable examples (/tmp/m904/on.txt).
RUNNABLE_FLATTEN_FLOOR=883
# And runnable run 674 = 671 + the three batteries, all runnable
# examples, by the same runner job as `RUN_FLOOR` (d58700e, job
# 112530851204).
# And runnable run 675 = 674 + SMPM_Mains, a runnable example, by the
# same runner job as `RUN_FLOOR` (fa896d0, job 112639640479), which
# printed 676; the one left out is SpringWithMass, as there.
# And runnable run 676 = 675 + ParallelPumpDropOut, a runnable example,
# by the same runner job as `RUN_FLOOR` (4a9082d, job 112761438351),
# which printed 677; the one left out is SpringWithMass, as there.
#
# And runnable run 679 = 676 + the same three, all runnable examples,
# by the same runner job as `RUN_FLOOR` (e259916, job 112849644622),
# which printed 680; the one left out is SpringWithMass, as there.
#
# And runnable run 682 = 679 + the three IMC_Transformer, all runnable
# examples, by the same runner job as `RUN_FLOOR` (2c67c3d, job
# 112910619622), which printed 684; the two left out are
# SpringWithMass and SMPM_VoltageSource, as there.
#
# And runnable run 690 = 682 + the same eight, all runnable examples,
# by the same runner job as `RUN_FLOOR` (6251721, job 113205797147),
# which printed 692; the two left out are SpringWithMass and
# SMPM_VoltageSource, as there.
#
# And runnable run 692 = 690 + the same two, both runnable examples,
# by the same runner job as `RUN_FLOOR` (7d0b4ab, job 113332217982),
# which printed 694; the two left out are SpringWithMass and
# SMPM_VoltageSource, as there.
#
# And runnable run 694 = 692 + SMEE_DOL and SMEE_Rectifier, both
# runnable examples, by the same runner job as `RUN_FLOOR` (72a2372,
# job 113388412125), which printed 696; the two left out are
# SpringWithMass and SMPM_VoltageSource, as there.
#
# And runnable run 697 = 694 + the three lightning examples, all
# runnable, by the same runner job as `RUN_FLOOR` (b71dd3d, job
# 113588851710), which printed 699; the two left out are
# SpringWithMass and SMPM_VoltageSource, as there.
#
# And runnable run 698 = 697 + PolyphaseRectifier, a runnable example,
# by the same runner job as `RUN_FLOOR` (55e3254, job 113771681244),
# which printed 700; the two left out are SpringWithMass and
# SMPM_VoltageSource, as there.
#
# And runnable run 705 = 698 + the seven of f3d1bd0, all runnable, by
# the same runner job as `RUN_FLOOR` (99ec8fc, job 114379354140), which
# printed 707; the two left out are SpringWithMass and
# SMPM_VoltageSource, as there.
#
# And runnable run 707 = 705 + SMEE_Generator and SMPM_VoltageSource of
# Electrical.Machines, both runnable, by the same runner job as
# `RUN_FLOOR` (eb79c22, job 114480391223), which printed 709; the two
# left out are SpringWithMass and SMPM_VoltageSource of FundamentalWave,
# as there.
#
# And runnable run 708 = 707 + IMC_Transformer, runnable, by the same
# two runner jobs as `RUN_FLOOR` (114636827553 and 114648189923), which
# printed 710; the two left out are SpringWithMass and
# SMPM_VoltageSource, as there.
#
# And runnable run 710 = 708 + SMEE_LoadDump and SMPM_OpenCircuit, both
# runnable, by the same runner job as `RUN_FLOOR` (c17026e, job
# 115050181995), which printed 712; the two left out are SpringWithMass
# and SMPM_VoltageSource, as there.
#
# And runnable run 711 = 710 + PendulumWithSpringDamper, runnable, by
# the same runner job as `RUN_FLOOR` (8788c44, job 115160315372), which
# printed 713; the two left out are SpringWithMass and
# SMPM_VoltageSource, as there.
#
# And runnable run 714 = 711 + the three hysteresis examples, all
# runnable, by the same runner job as `RUN_FLOOR` (30b6af6, job
# 115236280738), which printed 716; the two left out are SpringWithMass
# and SMPM_VoltageSource, as there.
#
# And runnable run 715 = 714 + CompareLineTrunks, runnable, by the same
# desk pair as `RUN_FLOOR`, which printed 717; the two left out are
# SpringWithMass and SMPM_VoltageSource, as there.
#
# And runnable run 718 = 715 + the three of the circle at a hundredth,
# all runnable, by the same runner jobs as `RUN_FLOOR` (4be296e, push
# run 38485358468), which printed 716 + 4 = 720; the two left out are
# SpringWithMass and SMPM_VoltageSource, as there.
#
# And runnable run 719 = 718 + Inverse_sh_TX, runnable, by the same
# runner jobs as `RUN_FLOOR` (8be7895, push run 38518964308), which
# printed 717 + 4 = 721; the two left out are SpringWithMass and
# SMPM_VoltageSource, as there.
#
# And runnable run 721 = 719 + CCCV_Stack and CCCV_StackRC, both
# runnable, by the same pair as `RUN_FLOOR`: 721 printed for 0bf1b70,
# 723 expected, less the same two swings.
#
# And runnable run 722 = 721 + TanksWithEmptyingPipe2, runnable, by the
# same pair as `RUN_FLOOR`: 724 printed, less the same two swings.
#
# And runnable run 723 = 722 + SMPM_FieldWeakening, runnable, by the
# same pair as `RUN_FLOOR`: 725 printed, less the same two swings.
#
# And runnable run 725 = 723 + 2, the narrowed quench, by the same pair
# as `RUN_FLOOR`: 725 against 727 printed, the three gained and the one
# lost all runnable.
#
# And runnable run 726 = 725 + IdealSteam, runnable, by the same pair
# as `RUN_FLOOR`: 727 against 728 printed.
#
# And runnable run 728 = 726 + 2, the narrow handover, both pumps
# runnable, by the same pair as `RUN_FLOOR`: 728 against 730 printed.
#
# And runnable run 729 = 728 + Fourbar_analytic, runnable, by the same
# pair as `RUN_FLOOR`: 730 against 731 printed.
#
# And runnable run 733 = 729 + 4, the walked derivative, all four
# runnable, by the same pair as `RUN_FLOOR`: 731 against 735 printed.
#
# And runnable run 735 = 733 + 2, the still array input, both runnable,
# by the same pair as `RUN_FLOOR`: 735 against 737 printed.
#
# And runnable run 737 = 735 + the two ComplexMath tests, both runnable,
# by the same pair as `FLATTEN_FLOOR`: 737 against 739 printed.
#
# And runnable run 738 = 737 + LogicalSample, by the same pair as
# `FLATTEN_FLOOR`: 740 printed, less the same two swings.
#
#   740 - 2 = 738 = 737 + 1
#
# And runnable run 740 = 738 + LumpedPipeInitialization + TestSources,
# both runnable, by the same pair as `RUN_FLOOR`: 743 printed, less the
# two swings and TestJunctionIdeal, for the same reason.
#
#   743 - 2 - 1 = 740 = 738 + 2
#
# And runnable run 741 = 740 + LinearWater_pT, runnable, by the same
# pair as `RUN_FLOOR`: 744 printed, less the same three.
#
#   744 - 2 - 1 = 741 = 740 + 1
#
# And runnable run 742 = 741 + VolumeFlowRate, runnable, by the same
# pair as `RUN_FLOOR`: 745 printed, less the same three.
#
#   745 - 2 - 1 = 742 = 741 + 1
#
# And runnable run 744 = 742 + TestNonlinear and TestColorMapToSvg,
# both runnable, by the same pair and runner print as `RUN_FLOOR`: 747
# printed (job 39143596312), less the same three.
#
#   747 - 2 - 1 = 744 = 742 + 2
#
# And runnable run 745 = 744 + ThreePhaseTwoLevel_PWM, by the same pair
# and runner print as `RUN_FLOOR`: 749 printed (run 39160476888), 748
# on the desk where IMC_InverterDrive does not run, and the lower is
# taken, less the same three.
#
#   748 - 2 - 1 = 745 = 744 + 1
#
# And runnable run 746 = 745 + TestWaterPumpCharacteristics, by the
# same desk list and runner print as `RUN_FLOOR`: 750 printed (run
# 39173922127), 749 on the desk where IMC_InverterDrive does not run,
# and the lower is taken, less the same three.
#
#   749 - 2 - 1 = 746 = 745 + 1
#
# And runnable run 747 = 746 + TestMatricesExamplesSolveLinearEquations,
# by the same desk list and runner print as `RUN_FLOOR`: 751 printed
# (run 39193932414), 750 on the desk, and the lower is taken, less the
# same three.
#
#   750 - 2 - 1 = 747 = 746 + 1
#
# And runnable run 748 = 747 + GyroscopicEffects, by the same desk
# list and runner print as `RUN_FLOOR`: 752 printed (run 39240925726),
# 751 on the desk, and the lower is taken, less the same three.
#
#   751 - 2 - 1 = 748 = 747 + 1
#
# Held at 748 by the judge of f1d75dc (run 39263588929): 752 printed,
# 751 on the desk (/tmp/s462/pair3/off.txt), less the same three.
#
# And runnable run 749 = 748 + ShowImpedance, a runnable example, by
# the same desk list and runner print as `RUN_FLOOR`: 753 printed (run
# 39284969969), 752 on the desk, and the lower is taken, less the same
# three.
#
#   752 - 2 - 1 = 749 = 748 + 1
#
# And runnable run 750 = 749 + Blocks.Examples.Filter, a runnable
# example, by the same desk list and runner print as `RUN_FLOOR`: 754
# printed (run 39409365054), 753 on the desk, and the lower is taken,
# less the same three.
#
#   753 - 2 - 1 = 750 = 749 + 1
#
# And runnable run 751 = 750 + InitSpringConstant, a runnable example,
# by the same desk pair as `RUN_FLOOR` (754 printed in
# /tmp/m474/p2on.txt, 753 in p2off.txt), less the same three.
#
#   754 - 2 - 1 = 751 = 750 + 1
#
# And runnable run 752 = 751 + TestTankWithTopPorts, a runnable example,
# by the same runner job as `RUN_FLOOR` (756 printed, job 119179925708)
# against 755 on the desk (state/m477/on.txt); the lower is taken, less
# the same three.
#
#   755 - 2 - 1 = 752 = 751 + 1
#
# And runnable run 750 = 752 - 2, by the same word and the same pair as
# `RUN_FLOOR`: both victims are runnable examples, 755 on the desk
# without the check and 753 with it (state/m479/off.txt, on.txt), less
# the same three.
#
#   753 - 2 - 1 = 750 = 752 - 2
#
# And runnable run 751 = 750 + SoftStarter, a runnable example, by the
# same pair as `RUN_FLOOR` (753 printed in state/m480/p_off.txt, 754 in
# p_on.txt), less the same three.
#
#   754 - 2 - 1 = 751 = 750 + 1
#
# And 752 by the same pair and the same three, Bend being a runnable
# example: 755 printed on the desk, 756 by the runner.
#
#   755 - 3 = 752 = 751 + Bend
#
# And 754 by the same judge and pair, both models being runnable
# examples: 757 printed on the desk, 758 by the runner.
#
#   757 - 3 = 754 = 752 + 2
#
# And 758 by the same judge and pair, the four of the narrow-2 merge
# being runnable examples: 761 printed on the desk, 762 by the runner.
#
#   761 - 3 = 758 = 754 + 4
#
# And 759 by the same judge and pair, one of the two of Clocked being
# a runnable example: 762 on the desk, 763 by the runner.
#
#   762 - 3 = 759 = 758 + 1
#
# And 760 by Transformer, a runnable example: 763 on the desk
# (/tmp/m502/on.txt), 764 by the judge of eae8911 (job 120879696214 of push run 40087755731).
#
#   763 - 3 = 760 = 759 + 1
#
# And 761 by the same judge, 855 / 765, and desk, 855 / 764
# (/tmp/m517/c_off.txt):
#
#   764 - 3 = 761 = 760 + 1
#
# And 762 by the judge of 586c99c (job 122130937702), 855 / 765, the
# same as the desk. InverseCapacity is not a runnable example, and
# IMC_InverterDrive, which is, already ran on the runner:
#
#   765 - 3 = 762 = 761 + 1
#
# And down by the same OneTank, a runnable example (/tmp/m529/off.txt
# 855 / 764, /tmp/m529/on.txt 855 / 765):
#
#   762 - OneTank = 761
#
# And up by the same four of 29dd011, by the same judge (job
# 123225951329 of push run 40794887161), 855 / 768, the same as the
# desk (/tmp/m534/t_on.txt 855 / 768):
#
#   768 - 3 = 765 = 761 + 4
#
# And by the same three of e5cde1d, by the same judge (push run
# 40925505232), 855 / 771:
#
#   771 - 3 = 768 = 765 + 3
#
# And by the alternating path (9db0344), by the same judge (push run
# 40995031093), 855 / 772. Of its two, only one is in the runnable set,
# which is why this floor moves by one where the other moves by two:
#
#   772 - 3 = 769 = 768 + 1
#
# And SMEE_Generator_Polyphase, won by 9533804, is a runnable example:
# the judge of 41298725243 printed 855 / 773, so 773 - 3 = 770.
# And SMEE_Generator of FundamentalWave, won by 9bd18d2, is one too:
# the judge of 41315515070 printed 855 / 774, so 774 - 3 = 771.
# And SMPM_Braking and MovingActuatedDrive are both runnable examples:
# the judge of 41337538135 printed 855 / 777, so 777 - 3 = 774.
# And the fold guard: the judge of 41692484782 printed 855 / 778, so
# 778 - 3 = 775.
# And TestBearingConversion, won by the modes rule, is a runnable
# example: the judge of 41928064535 printed 857 / 779, so 779 - 3 = 776.
# And the three IMC_Initialize, won by the start-block default, are
# all runnable examples: the judge of 42027424096 printed 856 / 782,
# so 782 - 3 = 779.
# And the three Spice3 inverters won by the guard fold are runnable
# examples: the judge of 42116543027 printed 856 / 785, so
# 785 - 3 = 782.
# Inverter is a runnable example: the judge of 42163083623 printed
# 856 / 786, so 786 - 3 = 783.
# OneTank and TestSweptVolume are runnable examples: the judge of
# 42310740390 printed 856 / 788, so 788 - 3 = 785.
# The judge of 42354475664 (job 128371171177) printed 856 / 789, so
# 789 - 3 = 786.
# The three IMC_withLosses won by the unknown-divisor rule are all
# runnable examples: the judge of 43409657587 (job 131860987835)
# printed 856 / 792, so 792 - 3 = 789.
# TestBooleanFunctions: the pair /tmp/m672/p_on.raw printed 858 / 793,
# so 793 - 3 = 790.
# IncompressibleFluidNetwork: the preflight /tmp/m676/preflight.txt
# printed 859 / 794, so 794 - 3 = 791.
# NonCircularPipes: the pair /tmp/m681/p2on.txt printed 859 / 795, so
# 795 - 3 = 792.
# Friction: the pair /tmp/m683/p1_on.txt printed 859 / 796, so
# 796 - 3 = 793.
# The two reference-air models: the pair /tmp/m686/p_on.txt printed
# 859 / 798, so 798 - 3 = 795.
# The narrow state swap: the desk prints /tmp/m692/preflight{3..6}.txt
# printed 859 / 803, so 803 - 3 = 800.
# The seven cheap names back in the main check: the judge of run
# 44197305414 printed 866 / 805, so 805 - 3 = 802.
# The homotopy catcher: the judge of run 44488845654 on b1ee56d4
# printed 867 / 806, so 806 - 3 = 803, the same three swings.
# The long initialization step: the pair /tmp/m783/pair_on.txt printed
# 867 / 809, so 809 - 3 = 806, the same three swings.
# The resume bordered rule: RobotR3.OneAxis, 809 -> 810 on the pair
# /tmp/m832/c_on.cap, so 807. Roman's word of 2026-12-21.
# The backward difference: ThyristorBridge2mPulse_RLV, 810 -> 811 on
# the pair of m845, so 811 - 3 = 808. Roman's word of 2026-12-22.
# The switches asked before the start: SMEE_DOL and SMEE_Rectifier,
# 811 -> 813 on /tmp/m849/pair_on.txt, so 813 - 3 = 810.
# The search at a stumble: IMC_DOL_Polyphase and IMS_Start_Polyphase,
# 813 -> 815 on /tmp/m872/on.txt, so 815 - 3 = 812.
# Raised on 2026-12-26 by the judge of 1d818a65 (run 51814579292, job
# 160200829379): "987 flatten and 866 run; runnable 868 flatten and
# 816 run", the win being HysteresisModelComparison. 816 printed - 3 swings = 813.
# Raised on 2026-12-27 by the judge of 79b64efd (run 52094582210, job
# 161094766815): "993 flatten, 872 run; runnable 874 flatten, 822 run",
# the wins being TestFiles, TestInternal and TestStreams. 822 printed - 3 swings = 819.
# Raised on 2026-12-27 by the judge of d4544b55 (run 52129628314, job
# 161209208746): "994 flatten, 873 run; runnable 875 flatten, 823 run",
# the win being CascadeControlledDrive.AbsoluteClocks. 823 printed - 3 swings = 820.
# The creeping run handed to the implicit solver: the pair
# /tmp/m896/off.txt and on.txt (binary ox6, md5 d1618a98) printed
# runnable 875 / 824 on against 875 / 823 off, no victims, the win being
# Sensors.TestTemperature1, running 1891 s off and 1864 s on.
# 824 printed - 3 swings (SpringWithMass, SMPM_VoltageSource FW,
# TestJunctionIdeal) = 821. Raised with the change itself, ahead of the
# judge, on Roman's word of 2026-12-28.
# `dhseqr` and `dgglse` of LAPACK answered here: the pair
# /tmp/m899/off.txt and on.txt (binary ox5, md5 2e2551d3) printed
# runnable 877 / 826 on against 875 / 824 off, no victims, the wins being
# ModelicaTest.Math.TestMatrices and TestVectors, running 1846 s off
# and 1822 s on. 826 printed - 3 swings (SpringWithMass,
# SMPM_VoltageSource FW, TestJunctionIdeal) = 823. Raised with the change
# itself, ahead of the judge.
# A short class keeps the values written in its brackets, and a matrix
# is raised to a power by multiplying: the pair /tmp/m900/off.txt and
# on.txt (binary ox1, md5 09e11060) printed
# runnable 879 / 828 on against 877 / 826 off, no victims, the wins being
# ModelicaTest.Fluid.TestExamplesVariants.InverseParameterization_laminar
# and InverseParameterization_turbulent, running 1977 s off and 1816 s
# on. 828 printed - 3 swings
# (SpringWithMass, SMPM_VoltageSource FW, TestJunctionIdeal) = 825.
# Raised with the change itself, ahead of the judge.
RUNNABLE_RUN_FLOOR=825
# Every file of the library parses. This is a ceiling reached rather
# than a floor to hold, so it is written as the number left over: one
# file that stops parsing takes its whole tree of classes with it, and
# the counts below would hide that behind a handful of models.
UNREAD_CEILING=0
# The time a model costs is held by the ratio of the two halves, and
# not by a ceiling on either. Both halves are measured in one pass, on
# one machine, under one weather, so the weather cancels out of their
# ratio and does not cancel out of either alone.
#
# The absolute ceilings of 12000ms per model that stood here sat inside
# the build machine's own band: over one and the same code it printed
# anything from 6622 to 12957ms per model running, and in fifteen hours
# three commits went red on counts that were right (02121e2 at 12957,
# 5e0d945 at 12185, f76e71b at 12578). A threshold inside the noise
# measures the noise.
#
# The band was first set over 46 library jobs, whose ratio of running
# to flattening came out between 0.832 and 1.295, median 1.045, and
# spread 7.9% where running alone spread 14.9%; it stood at 0.70..1.50,
# 18.9% of room under the lowest and 15.8% over the highest.
#
# Recentred on 2026-10-12 on the code that is here now, by the same
# room. The proportion moved, and the counts in every print were
# right: the retreat of 9ab5210 made the reductions cheaper, so
# flattening fell, and two machines of Electrical.Machines were let
# into the run half, which has to integrate them. Both are
# improvements, and both move the ratio up. Four runner prints over
# one count (961 / 752, runnable 844 / 709):
#
#   934d5b8  flatten 9245  run 12749  ratio 1.379  (the old code)
#   eb79c22  flatten 6873  run 11993  ratio 1.745  (job 114480391223)
#   8cf7695  flatten 8738  run 15071  ratio 1.725  (job 114534440451)
#   bea6d5b  flatten 7373  run 12307  ratio 1.669  (job 114591215714)
#
# The absolute times moved by a third between them, which is the
# runner's weather. The edges were worked on the two points before
# bea6d5b: 1.725 / 1.189 = 1.45 and 1.745 x 1.158 = 2.02. The third,
# bea6d5b's 1.669 (IMC_YDarc left out, as the line above the verdict
# prints), came in while the band was being moved and falls inside
# it, so the edges stand. The old code's 1.379 falls under the new
# floor, as it should.
# This band stands on few points where the old one stood on 46: the
# next green print is the next point, and one that falls outside means
# the edges are worked again over all the points, not fitted to it.
#
# Returned to 0.70..1.50 on 2026-10-12, on Roman's word, in the same
# commit that carved eight refused giants out of the main pass into
# `scripts/heavy_models.txt`. Those eight were 2986.3s of a 6002s run
# half and 235.6s of a 3806s flatten half on the quiet desk
# (/tmp/m404/slow.txt), so their leaving takes the run half down far
# more than the flatten half: the desk's ratio over the rest is
# 3015.7 / 3570.4 = 0.845. The desk ran at 0.909 of the runner on this
# code (1.577 against 1.735), which puts the runner near 0.93, inside
# the old band. So this is the recentring of the morning undone rather
# than a new calibration, and the old 46 points are again the code's
# neighbourhood. One runner print after the carving is the first point
# of it; one that falls outside 0.70..1.50 has the edges worked again
# by the same room, 18.9% under and 15.8% over, and the comment says
# they stand on one point.
#
# It is two-sided on purpose: a regression in flattening moves the
# ratio down, and a one-sided check would never see it.
#
# What it does not catch, said outright: both halves slowing together,
# which the ratio cancels exactly as it cancels the weather - the job's
# own time limit is what stops a catastrophe of that kind - and any
# regression smaller than about 44%, which this machine cannot tell
# from its weather at all. The milliseconds per model are still
# printed, for the eye and for the next measurement of drift; they are
# only no longer judged.
#
# The band is the runner's, and a desk runs higher: 45 desk passes
# (the list is kept beside the shift notes, desk_ratios_m319_dedup.tsv)
# gave ratios from 1.139 to 1.795, median 1.396, 95th percentile 1.717,
# so the runner's band turned a right desk pass red about one time in
# three. The environment may therefore move the edges, and the
# preflight does, to 0.97 and 2.10 - the same room of about 17% on
# either side that the runner's band leaves round the runner's spread.
# CI sets nothing and keeps the band below. Since the five refused
# giants were carved out on 2026-10-06 the desk's edges are 0.80 and
# 1.73, moved by the factor the carving put on the ratio. They were
# not moved with the runner's band on 2026-10-12: the desk now runs
# below the runner (1.30 to 1.35 against 1.73), so the old factors
# would have put every desk pass under the floor. Since the eight
# refused giants left on 2026-10-12 the desk's edges are 0.80 and 1.10,
# worked from the desk's own ratio after the carving (0.953, one point)
# by the runner's room, and not as a factor of this band. On
# 2026-10-14 two quiet desk passes of 1.149 and 1.177 fell above that,
# and the edges were worked over all three points to 0.80 and 1.36.
# The arithmetic is in `scripts/preflight.sh`.
#
# On 2026-10-24 the runner's ceiling was raised from 1.50 to 1.67 and
# the floor left at 0.70. The green judge prints of 23 and 24 October
# ran 1.383, 1.398, 1.411, 1.420, 1.445 and 1.447, the last 3.7% under
# the old ceiling, and between 8784fce (1.197) and 3ad0316 (1.398) no
# compiler change stood at all, so the instrument's own weather is a
# factor of about 1.168. The ceiling is the top of that row worked by
# the same room of 15.8%: 1.447 x 1.158 = 1.6756, written 1.67, rounded
# down as before. What it no longer catches, said outright: the first
# print of the autumn regression f7282ae was 1.595 and would pass under
# this ceiling; only its second run, 1.914, would have been caught. The
# ceiling is a stopgap, and the cure is a delta over one fixed set of
# models rather than a band on one print.
#
# On 2026-11-14 both edges were moved by a factor, Roman's word (variant
# A), with the cache of property answers per body: it moves no model and
# makes the run half 0.353 to 0.375 of what it was (census run half 4410
# s to 1652 s, desk preflight 1995 s to 703 s, /tmp/m676). The judge's
# green prints 1.383 to 1.447 times that factor give an expected row of
# 0.49 to 0.54, and the old room round it gives 0.70 x 0.353 = 0.25 at
# the bottom, kept nearer at 0.41, and 1.67 x 0.375 = 0.63 at the top.
# Said outright: this band stands on arithmetic and not on a print of
# the runner; the first judge print after this commit is its first real
# point and the band is worked again from it.
#
# On 2026-11-16 the ceiling went 0.63 -> 0.96, Roman's word on question
# 112 (variant ii: the merge is the measurement, the printed number goes
# in a second commit). The judge of 4c5f2da, which carries the narrow
# state swap (f974da9), printed `CEILING: run/flatten ratio is 0.822`
# (run 43917571028, job 133504130605), and 0.822 x 1.17 = 0.962,
# written 0.96. The floor 0.41 stays: only the ceiling moves. The 1045
# probe point stays outside, since 0.96 < 1.045.
#
# On 2026-11-27 the band was centred again, Roman's word: four judge
# prints in a row - 1.038 (125711b1, run 45923472246), 0.940 (4446a6e2,
# run 45930661283), 1.000 (86aa9635, run 45938013475) and 1.061
# (3572afef, run 45946079680) - put the runner's centre at 1.010, three
# of them past the old ceiling of 0.96 with no model lost. The room is
# his word of 15 November, 21% either way: 1.010 / 1.21 = 0.835, written
# 0.83, and 1.010 x 1.21 = 1.222, written 1.22. Floors untouched.
#
# On 2026-12-29 both edges went to 1.24..1.82 with 80b320b8 and came
# back the same day. The desk had put the flatten half of that change at
# 0.667 of what it was, and the edges were moved by 1 / 0.667 before the
# runner had printed. The runner then printed 1.047 (run 52521058322),
# and over the 870 models that ran in both prints a quotient of 1.131
# where the desk had promised 1.499: flatten 2278 s to 2169 s, run 1745 s
# to 1880 s on equal work. A band the runner refutes with its first print
# is not a band, so the last one the runner itself made stands. If the
# quotient holds, the level is 1.010 x 1.131 = 1.14, inside and nearer
# the top, and the centre is to be taken again from the runner's prints.
#
# On 2027-01-01 the centre was taken again from them, as that note asked.
# Five green judge prints since 80b320b8 - 0.914 (2ca59d01, run
# 52780732700), 0.877 (b9316140, run 52970334942), 0.887 (90f46102, run
# 52999139037), 0.893 (1931a44e, run 53052092743) and 0.883 (0c4a26ed,
# run 53071232121, second attempt) - sum to 4.454 and put the centre at
# 0.891. The level of 1.14 guessed above did not come. The first attempt
# of 0c4a26ed printed 0.823 and was red under 0.83 on a commit its second
# attempt found green: the old floor stood 7% under the row. The room is
# the same 21% either way: 0.891 / 1.21 = 0.736, written 0.74, and
# 0.891 x 1.21 = 1.078, written 1.08. Floors untouched.
RATIO_LOW="${RATIO_LOW:-0.74}"
RATIO_HIGH="${RATIO_HIGH:-1.08}"

# The band itself, as a function, so that it can be seen red without a
# library pass: `library_floor.sh --ratio-check <flatten ms> <run ms>`
# judges the two numbers it is given and nothing else. A check nobody
# has seen fail is a check nobody has checked.
ratio_verdict() {
  awk -v f="$1" -v r="$2" -v lo="$RATIO_LOW" -v hi="$RATIO_HIGH" 'BEGIN {
    if (f <= 0) { printf "CEILING: flattening cost %sms per model, and a ratio over it means nothing\n", f; exit 1 }
    x = r / f
    if (x < lo || x > hi) { printf "CEILING: run/flatten ratio is %.3f, and the band is %.2f..%.2f\n", x, lo, hi; exit 1 }
    printf "ratio: run/flatten is %.3f, inside %.2f..%.2f\n", x, lo, hi
  }'
}
if [ "${1:-}" = "--ratio-check" ]; then
  ratio_verdict "${2:?usage: library_floor.sh --ratio-check <flatten ms> <run ms>}" \
    "${3:?usage: library_floor.sh --ratio-check <flatten ms> <run ms>}"
  exit $?
fi

# The work the check did, counted in steps rather than seconds, and
# held to within five percent of what is written here either way.
#
# The ceilings above are catastrophe traps: the clock over one binary
# and one library has come out twice as long on one desk pass as on the
# next, so a ceiling can only sit far above the noise, and a doubling of
# the work clears it without a word. That happened: flattening went from
# 2619ms to 5455ms per model with no model won, and a person caught it,
# not a check. The steps do not have weather. Two whole passes of one
# binary over the corpus, run side by side on 2026-09-23
# (/tmp/m258/corpus1.txt and corpus2.txt), printed the same six counts
# below to the digit. A seventh, the names looked up, differed by 47 in
# 1.2 billion between the two passes, and was printed and not held on
# the grounds that a count that wanders cannot be a ratchet. That was
# the wrong comparison: the wander was set against zero and not against
# the signal. Every count wanders somewhere; what decides is how far
# below what it is there to catch. The names wander by about one part
# in 37 million and caught a rise of 18% that no held count saw (m268,
# below), about 4 600 000 to one; the expansions caught the same change
# at 3.6% against a band of five, about 44 to one. So the names are
# held too, under a band of their own measured from their own noise -
# see WORK_NAMES. A ratchet that fires for nothing is still one
# somebody turns off, which is why the band is set from a measurement
# and wide above it.
#
# Five percent is wide against a count that does not move at all and
# narrow against the doubling it is there for. Going above it is a
# change that made the compiler do more: if models were won by it, the
# numbers are moved in the same commit with the reason beside them;
# if not, that is the regression. Going below it is written down the
# same way, because a count that fell for a good reason and one that
# fell because a pass stopped being reached look alike a week later.
#
# Set from the pass that also moved the floors to 879/572 on
# 2026-09-23 (/tmp/m258/on.txt), with the four switches of that change
# on. The same binary with them off printed 275971 classes, 89508344
# expansions, 1278449 bodies, 31347957 points, 43593540 newton and 324
# jacobians (/tmp/m258/off.txt), so the change itself did 0.3% more
# expansions and 0.07% more bodies for the four models it let through.
# The counts are a desk's; the build machine's run half may count
# differently where a floating point library answers a last digit
# differently, and if it does, the build machine's numbers go here and
# the difference is named.
#
# The flattening counts also depend on where the library stands on the
# disk, and not only on the binary and the library. A model that reads
# its table from `loadResource("modelica://...")` has the absolute path
# worked over by the string functions, and that work grows with the
# path - by its length or by its segments, which has not been told
# apart. The same binary over the same
# revision printed 89763460 expansions and 1279374 bodies from `.msl`
# (/tmp/m259/c1.txt and c2.txt, which agree to the
# digit) and 89881564 and 1292028 from the preflight's default
# `~/.local/share/oxidelica/libraries/Modelica`
# (/tmp/m259/c3-L.txt). Model by model, over the 187 table and
# utilities models that flatten, the difference sits on the table tests
# that read a file, 3192 expansions and 342 bodies apiece on a
# one-dimensional or time table and 4788 and 513 on a two-dimensional
# one, and comes to 105336 of the 118104 expansions over that set. The
# other 12768 are four times 3192 and lie outside it, not yet traced
# by name. So the numbers here are from `.msl`
# under this checkout. The build machine's checkout path is another
# path, and its flattening counts may sit a fraction of a percent off
# these for that reason alone: 27 characters more moved them 0.13% and
# 0.99%, inside the five percent the ratchet allows.
#
# Refreshed with the floors, from the same run that set them
# (/tmp/m260/on.txt). The same binary with the table-media switches off
# printed 275990 classes, 89768564 expansions, 1279649 bodies and
# 31348264 points (/tmp/m260/off.txt), so the series itself did 1.4%
# more expansions and 0.9% more bodies: the fits of the table-based
# media are worked out wherever a medium of theirs is named, and the
# models that name one are more than the two that came in.
#
# Refreshed again with the floors, from the run that moved them
# (/tmp/m261/on2.txt). The same binary with the six switches of the
# conditions of components off printed exactly the numbers above
# (/tmp/m261/off2.txt), so the series did 1.9% more classes, 0.4% more
# expansions and 0.4% more bodies: the five models that flatten now
# are machines and multi-body systems, and each is built whole.
#
# Refreshed again with the floors, from the run that moved them
# (/tmp/m262/on2.txt). The same binary with the enclosing mint off
# printed exactly the numbers of m261 (/tmp/m262/off2.txt), so the
# series did 0.004% more expansions and 0.09% more bodies: the six
# models that flatten now are small media tests.
#
# Refreshed again with the floors, from the run that moved them
# (/tmp/m263/d_on.txt). The same binary with both switches of m263 off
# printed exactly the numbers of m262 (/tmp/m263/d_off.txt), so the
# series did 0.12% more classes, 0.1% fewer expansions and 0.24% more
# bodies. PsychrometricData is built whole now; which of the two
# changes moved the expansions was not measured apart.
#
# Refreshed again with the floors, from /tmp/m264/on.txt. The off side
# of the same binary printed the numbers of m263 above to the digit
# (/tmp/m264/off.txt), so the series did 0.16% more classes, 1.6% more
# expansions, 7.1% more bodies, 2.9% more points and 2.1% more Newton
# steps. Nearly all of it is ten models built whole, and three of them
# are dear: the ReferenceAir moist-air examples cost about 340s each to
# flatten and DynamicPipesWithTraceSubstances 120s, measured one at a
# time (/tmp/m264/new10_time.txt). They were left in the main pass
# rather than carved out: carving another giant was declined on
# 2026-09-24, with the CI ceiling raised to 150 minutes instead.
#
# Refreshed again with the floors, from /tmp/m265/p2/on.txt. The off
# side of the same binary printed the numbers of m264 above to the
# digit (/tmp/m265/p2/off.txt), so the series did 0.35% more classes,
# 0.68% more expansions, 1.26% more bodies and three more points: nine
# models built whole that do not run yet. The flattening time per
# model read 4162ms off and 3957ms on, over the same 1037 models from
# the same binary run one after the other; the fall was not traced and
# is taken for weather, not for a saving.
#
# Refreshed again on 2026-09-24 for a carving and not for a change of
# the compiler: the three ReferenceAir moist-air examples left for the
# scheduled run (see the head of this file), which reverses the
# "declined" above - Roman decided the other way the same day. Built
# whole they were a quarter of the flatten half, and the counts fell
# with them far enough to leave the band for no fault: from
# /tmp/m266/main.txt, 283282 classes (0.04% fewer), 92505304
# expansions (0.96% fewer), 1337023 bodies (5.19% fewer - outside the
# band), 32249779 points and 44495032 Newton steps (49 and 60 fewer,
# the one of the three that ran).
#
# And the run counts refreshed from /tmp/m266/on.txt, where the five
# Wagner models run: 741 more points and 31 more Newton steps than the
# off side of the same binary, the flattening counts identical to the
# digit.
#
# Refreshed from /tmp/m267/on2.txt, the off side of the same binary
# (/tmp/m267/off2.txt) printing the numbers above to the digit. The
# expansions rose 5.83% and left the band, the bodies 4.13%: that is
# the three models the series built whole for the first time, which
# alone count 6032970 expansions and 58743 bodies on the on side and
# 551996 and 5890 where they refused before (both measured over just
# those three with --only-from). Their 5480974 more expansions are
# more than the whole rise of 5396078, the other 1031 models doing
# 84896 fewer between them (0.09%); that difference was not traced.
# The two bends that now run add 102 points and 220 Newton steps.
#
# Refreshed from /tmp/m268/on.txt, the off side of the same binary
# (/tmp/m268/off.txt) printing the numbers above to the digit. The
# classes did not move; the expansions fell 3.58% and the bodies rose
# 0.78%, both inside the band. Those two were not traced model by
# model. The names looked up, printed and not held, rose 18% (1509 to
# 1781 million), so a later rise in the flatten half's time is to be
# looked for here first. The one model that runs now adds 46 points and
# 50 Newton steps.
#
# Refreshed from /tmp/m270/off2.txt; its off side, /tmp/m270/off12.txt,
# printed 283567 / 94393401 / 1402995 / 32250670 / 44495461 from the
# same binary. The file counts add 983 expansions, 64 bodies and the
# six points of TestReadFile.
#
# Refreshed from /tmp/m274/on.txt after the `dgesvd` chain; its off
# side, /tmp/m274/off.txt, printed 283567 / 94394474 / 1403059 /
# 32250713 / 44495461 and 1780978093 names from the same binary. The
# expansions rose 7399 and the bodies fell 66, both far inside the
# band; the points rose six, TestMatrices2b's. The names fell 1630140,
# 915 per million, while TestMatrices2b alone counts 197201 of its own
# (`--only`): the rest is the other models looking up fewer, which
# was not traced model by model.
#
# Refreshed from /tmp/m292/e/on.txt, the m292 series; its off side,
# /tmp/m292/e/off.txt, printed 285496 / 95078516 / 1406275 / 32446799 /
# 44912614 from the same binary, the lists of m291 name for name. The
# expansions rose 11.1% and the bodies 9.9%, and one model owns them:
# BatchPlant_StandardWater counted 12074718 expansions and 159644
# bodies flattened against 2063004 and 23598 refused
# (/tmp/m292/bp_on.txt, bp_off.txt), 10011714 of the 10276799 and
# 136046 of the 139883. The four that now run add 252 points and 1350
# Newton steps.
#
# Moved on 2026-10-06 by the five refused giants carved into the
# scheduled run (see `FLATTEN_FLOOR`), by exactly what the five count
# on their own: one binary, `--only-from` the five
# (/tmp/m365/five_only.txt), 3585 classes, 9603982 expansions, 124116
# bodies, 169510771 names, 585 points, 1999 Newton steps, no Jacobians.
# The pass without them from the same binary (/tmp/m365/main_new.txt)
# printed 284406 / 95838100 / 1419572 / 1744716049, against which the
# moved centres stand at x1.003, x1.001, x0.998 and x0.99935: the
# desk's old prints less the five come to within 227 expansions and
# 301274 names of it, the swinging models and the names' own wander.
#
#   classes     287278 - 3585      = 283693
#   expansions  105355315 - 9603982 = 95751333
#   bodies      1546158 - 124116    = 1422042
#
# And moved on 2026-10-12 by the eight refused giants carved out that
# day, by exactly what the eight count on their own: one binary built
# from ffd3bcb, `--only-from` the eight (/tmp/m405/eight_only.txt),
# 3896 classes, 6952878 expansions, 91959 bodies, 85852741 names. The
# split is exact on the desk: the pass without them
# (/tmp/m405/main2.txt) and the eight add up to the quiet pass with
# them (/tmp/m404/slow.txt) to the digit on all four. Against the moved
# centres the desk stands at x1.003, x1.001, x0.998, and 1062 per
# million under on the names, as it stood before the carving.
#
#   classes     283693 - 3896       = 279797
#   expansions  95751333 - 6952878  = 88798455
#   bodies      1422042 - 91959     = 1330083
#
# Expansions and bodies moved on 2026-11-17, on Roman's word, for the
# seven cheap names taken back out of the carved-out set and into this
# pass. The measured population changed, and a centre answers for a
# population: 88798455 -> 95302141 and 1330083 -> 1403973, both read
# from the desk's preflight with the move in place
# (/tmp/m712/preflight.txt), both good for the judge as well because
# the two machines print flattening work to the digit on one code - see
# the note at WORK_NAMES for the four measurements that say so. Classes
# stands: the desk prints 286530 against this centre, 24 per thousand
# over, which its band holds, and the carve-out arithmetic above would
# have to be redone to move it honestly. The bands are not moved.
WORK_CLASSES=279797
#
# Expansions and bodies follow the pair of 2026-12-29 as well, for the
# reason given at WORK_NAMES: 95319262 -> 97227950 and 1404952 ->
# 1429546 (/tmp/m900/off.txt, on.txt), 2.0% and 1.8% up. Classes stand,
# as above.
#
# And with the pair of 2026-12-29 that reads four short models for the
# first time: 97227950 -> 108019207 and 1429546 -> 1619327
# (/tmp/m904/off.txt, on.txt), 11.1% and 13.3% up. The four alone are
# 10800669 and 189871 (/tmp/m904/four.txt), and without them both counts
# are those of the other half to the digit. The bands are not moved.
#
# Followed to 108031373 and 1619668 on 2026-12-30 with the names, 0.01%
# and 0.02% up (/tmp/m904/on.txt, on6.txt), as said at WORK_NAMES.
#
# Moved to 89458133 and 1406364 on 2027-01-01 with the names, 17.2% and
# 13.2% down (/tmp/m914/c_on.txt), for the same five rules. This is past
# the 5% a clean pair may move a centre by, so it moves on Roman's word
# of 2027-01-01 (question 154), put into English: "(a) on No. 154: merge
# P7, move the centres of expansions to 89458133 and of bodies to 1406364
# by the print of the clean pair m914 (-17.2% and -13.2%), as with No.
# 149; do not move the bands."
#
# Followed to 89458453 and 1406400 on 2027-01-01 with the names, 0.0004%
# and 0.003% up (/tmp/m915/c_on.txt), as said at WORK_NAMES.
WORK_EXPANSIONS=89458453
WORK_BODIES=1406400
#
# Refreshed from /tmp/m328/new.txt, the warm start restored on a
# rejected step; its off side, /tmp/m328/old.txt
# (OXIDELICA_REJECT_KEEPS_GUESS, one binary /tmp/m328/ox), printed
# 32450181 points and 44916212 Newton steps. The fall of 4921899 points
# and 4736967 steps is Dimmer_RL, which burned 30415181 and 41888615
# before it was refused and spends 25482572 and 37132737 running
# (/tmp/m328/each_old.txt, each_new.txt, OXIDELICA_WORK_EACH).
#
# Split in two on 2026-10-01 (m330), the precedent of the Jacobians
# apart. Dimmer_RL is 92.6% of the corpus's points, runs on a desk and
# is refused on the build machine, and the band of five percent stood on
# which way it fell: the library job for 691b9e3 printed 33122763
# points and 47567421 Newton steps against 27528282 and 40179245 here,
# x1.2032 and x1.1839, red three runs running with every floor held
# (/tmp/m329/ci_691b9e3.log:1303-1307). Its run lists differ from the
# desk's by Dimmer_RL and SpringWithMass one way and RLV_Characteristic
# the other.
#
# So Dimmer_RL is held on lines of its own, and the band here is the
# corpus without it. What the two places are known to print for that:
#
#   desk     27528282 - 25482572 =  2045710 points
#            40179245 - 37132737 =  3046508 newton
#            (/tmp/m329/off.txt, /tmp/m328/each_new.txt)
#   machine  33122763 - 30415181 =  2707582 points
#            47567421 - 41888615 =  5678806 newton
#
# The machine's pair is a subtraction and not a print: 30415181 and
# 41888615 are what Dimmer_RL burned before its refusal on a desk
# (/tmp/m328/each_old.txt), and whether the build machine's refusal
# costs the same is not known. Read the other way, with the desk's rest,
# the machine's Dimmer_RL is 31077053 and 44520913. Both readings are
# covered below. The script now prints the dearest models by name, so
# the next log of the build machine says its own split, and the band is
# drawn tight on that print rather than on this subtraction.
#
# Drawn tight on 2026-10-01 (m331) on the build machine's own print.
# The library job for 1b8eadb (run 36904852421, the first under this
# split) named Dimmer_RL 31079574 points and 44524678 Newton steps, so
# the subtraction above guessed the machine's refusal 0.66 million
# points too cheap: the rest of the corpus is the same there as here.
# The two later runs, 40b5309 and 936f265, printed the same to the
# digit (/tmp/m331/lib_*.txt). What the places print for the rest:
#
#   machine  33122763 - 31079574 = 2043189 points
#            47567421 - 44524678 = 3042743 newton
#   desk     27528282 - 25482572 = 2045710 points    (main, m330)
#            40179245 - 37132737 = 3046508 newton
#   desk     25740111 - 23662990 = 2077121 points    (the m331 series
#            37426193 - 34340892 = 3085301 newton     of the pre fix,
#                                                     the ladder and
#                                                     the crossing)
#
# the last from /tmp/m331/on.txt, one binary whose other half
# /tmp/m331/off.txt repeats main's 27528282 and 40179245. The series
# adds 31411 points and 38558 Newton steps to the rest, named model by
# model in /tmp/m331/w_diff.txt: DemoPowerSupplyWithBuffer +21724,
# ComparisonPullInStroke +12777, ComparisonQuasiStatic -10773 among
# them. Centred on the three and held to five percent again:
#
#   points  2060155 +- 5%  =  1957147 .. 2163163
#           x0.992 .. x1.008
#   newton  3064022 +- 5%  =  2910821 .. 3217223
#           x0.993 .. x1.007
#
# Moved by letting an equation that stumbles twice give way to its
# subset (m355), which turned the desk's preflight red on this line:
# 3236503 against 3064022 (/tmp/m355/preflight.txt). The rise is named
# model by model, one binary under OXIDELICA_NO_REPEAT_MEMBER=1 and
# without it (`--only`, /tmp/m355/work18.txt): IMC_YDarc 30 -> 88830
# Newton steps, now reaching the integrator before it refuses, and the
# other machines of the row +10 to +35 each, 88936 in all. The centre
# moves by exactly that, 3064022 + 88936 = 3152958, and five percent
# around it is 2995310 .. 3310606.
#
# Moved again on 2026-10-05 (m356), when IMC_YDarc was taken apart
# with Dimmer_RL (below). What the rest is without both, from the
# desk's preflight on cc38da1 and the runner's job for 604e210 (run
# 37244006659, /tmp/m355/preflight3.txt, /tmp/m356/ci_604e210.log):
#
#   desk    37577395 - 34340892 - 88830 = 3147673 newton
#   runner  45914579 - 42669790 - 97685 = 3147104 newton
#
# The centre is the middle of the two, 3147388, and five percent around
# it is 2990019 .. 3304757. The points are left where they were: the
# desk's rest without IMC_YDarc is 25785863 - 23662990 - 18081 =
# 2104792, x1.022 of the centre, and the runner did not print
# IMC_YDarc's points, which its next log will.
#
# Widened to ten percent on Roman's word, 2026-10-05: the two platforms
# count Newton steps and Jacobians apart by up to a fifth on one machine
# model, and a five-percent band calibrated on one of them turns red on
# the other. The centres stay, both machines inside: points without
# the apart set, desk 2113351 and runner 2103352 against 2060155
# (x1.026, x1.021); Newton steps, desk 3147673 and runner 3147104
# against 3147388.
#
# And moved by the five refused giants carved out on 2026-10-06, by
# what they count on their own (/tmp/m365/five_only.txt): 585 points,
# 1999 Newton steps.
#
#   points  2060155 - 585  = 2059570
#   newton  3147388 - 1999 = 3145389
#
# Moved on 2026-10-07 (m375) to the runner's print for 4a9082d (job
# 112761438351, /tmp/m375/ci_4a9082d.log), and moved by a factor of
# five, which is not a loss. The old centres measured a defect: a model
# that re-selected its states ran on to its own stop time at the
# annotation's step instead of the ten steps the check asks for, and
# the rest of the corpus was mostly those runs. 4a9082d carries the
# caller's stop across the re-selection, and these are the first
# centres that count ten steps. IMC_YDarc is counted in them now (see
# `WORK_APART`), so the centre is the runner's rest plus that model:
#
#   points  368995 + 61285  = 430280
#   newton  644528 + 293486 = 938014
#
# And moved the same day by the floor that reads how far a row's
# coefficients carry the rounding of its unknowns, which takes three
# models over their ten steps and sends IMC_YDarc to its refusal far
# sooner. One binary with the switch set and unset
# (/tmp/m375/pair/off.txt, on.txt), the rest without Dimmer_RL:
#
#   desk    409520 -> 372261 points, 839044 -> 663045 newton
#
# Taken to the runner the way 4a9082d's print stood against the desk,
# the rest at x1.001 and x1.003 and IMC_YDarc at x1.494 and x1.492:
#
#   points  370390 + 3527  = 373916    desk x0.996
#   newton  652647 + 18850 = 671496    desk x0.987
#
# The runner's next print settles it.
#
# It did, and not as drawn (e259916, job 112849644622 of run
# 37638105372, /tmp/m376/ci_e259916.log): 431695 points and 947756
# Newton iterations, x1.155 and x1.411, red. The whole of the miss is
# IMC_YDarc. The runner printed it among the dearest at 61614 points and
# 296547 Newton iterations, where the centre had taken it at the desk's
# 2360 and 12635 carried by 4a9082d's ratio, 3527 and 18850. Without it
# the runner's rest is 370081 and 651209, x0.999 and x0.998 of what
# was written. The model refuses on both machines; what it spends
# before the refusal is the platform's, here x26 and x23 of the desk.
# So the centres go to the runner's print as it stands, and the model
# that owns the difference is named for the word on whether it is
# counted at all:
#
#   points  370081 + 61614  = 431695
#   newton  651209 + 296547 = 947756
#
# The word came on 2026-10-07: IMC_YDarc is counted in no band (see
# `WORK_UNCOUNTED`). The runner's print for 2c67c3d (run 37655696217,
# /tmp/m377/ci_2c67c3d.log) gave it 725070 points and 9083514 Newton
# steps, thirty times what it spent for e259916, and the rest of the
# corpus without it and without Dimmer_RL is the centre:
#
#   points  30820097 - 29718304 - 725070  = 376723   (370081 + 6642)
#   newton  52473967 - 42669790 - 9083514 = 720663   (651209 + 69454)
#
# Over e259916 the rest grew by the three IMC_Transformer models the
# carried floor let run, which the runner names among the dearest by
# Newton steps at 24845, 24845 and 18227.
#
# And grown by DifferenceAmplifier of Analog's Examples, which runs
# once a demoted state is given its dummy once and spends 106658
# Newton steps doing it, the fourth dearest of the corpus. One binary
# with OXIDELICA_NO_DUMMY_ONCE set and unset (state/m398, f_off.txt
# and f_on.txt) gives 44468640 and 44577094 Newton steps in all,
# 108454 apart, the rest being the six other models the change lets
# run. Without it the desk's rest is 743372, x1.031 of the centre;
# with it 851826, x1.182 and outside. The model is carried over at
# the desk's count, since what the runner spends on it has not been
# printed yet, and the runner's next print settles it:
#
#   newton  720663 + 106658 = 827321
#
# Moved to the runner's print for 30b6af6 (job 115236280738), which
# turned red on points alone, 415001 against 376723, x1.102. Most of it
# had stood since before: the runner's rest for b70320c and for 8788c44
# was already 411098 points and 895346 Newton steps, x1.091 and x1.082,
# inside the band by less than a tenth, the drift of the series since
# the centre was drawn. The last 3903 points and 9408 Newton steps are
# the three hysteresis examples that run now. The desk's judge over the
# two passes of the cut printed 415534 and 910324 for the same code
# (/tmp/m415/pf/main.txt and dear.txt, the two passes of the next
# commit summed), x1.001 and x1.006 of the new
# centres:
#
#   points  30133306 - 29718305 = 415001
#   newton  43574546 - 42669792 = 904754
#
# Moved to the runner's print for 6fbf74e (job 119724420475), which
# turned red on points alone, 457143 against 415001, x1.102. The judge
# of 13b108f (job 119655055209) already printed 453390, x1.093, the
# drift of the series since the centre was drawn; the last 3753 are
# SeveralTestCases and TestInterpolateParametric, which run now, and
# the desk's pair over them moved by exactly that (25244219 to
# 25247972 points, state/m484/f_off.txt and f_on.txt). Newton steps
# stayed inside (944777 against 904754, x1.044) and are not moved:
#
#   points  30212813 - 29755670 = 457143
#
# Moved on 2026-10-27 (m521) by the fold of continuous variables held
# still, on Roman's word of that day: IMC_InverterDrive runs on the
# desk with the fold, and alone it spends 594163 points and 928586
# Newton steps (`--only` with OXIDELICA_WORK_EACH, /tmp/m521). The
# desk's preflight over the folded tree printed the rest at 1018872
# points and 1809736 Newton steps (/tmp/m521/preflight.txt), x2.229 and
# x2.000 of the old centres; the owner of the growth is that one model.
# Those were the desk's numbers. The desk's moved to their own set in
# a75d0e9, and these two are now the judge's, from its own print: run
# 41692484782 on 84ae176, 2026-11-03, the line `running 30760813
# points, 44507575 newton` less `work apart: Dimmer_RL 29755670
# points, 42710370 newton`:
#
#   points  30760813 - 29755670 = 1005143
#   newton  44507575 - 42710370 = 1797205
#
# Both moved on 2026-11-17, on Roman's word, for the seven cheap names
# taken back into this pass. Two things move them at once, and the
# second is why the old numbers look so far away. The tree had already
# drifted below them: the judge's print on 9ec2218 (run 44154196440,
# and the same line to the digit from the run on a880aca) is `running
# 30750144 points, 44355146 newton` less `work apart: Dimmer_RL
# 29755670 points, 42710370 newton`, so the pass stood at 994474 and
# 1644776 - the newton centre was 85 per cent of the way to its lower
# edge before anybody touched the baskets. And the seven add their own
# work on top of that.
#
# Unlike the flattening centres above, these cannot be taken from the
# desk: the two machines disagree on run counters, and they disagree
# per model rather than by a factor. Measured on one code, the desk
# against the judge: Rectifier, ComparisonPullInStroke,
# ControlledSwitchWithArc, NandGate, PreLoad and
# LightningSegmentedTransmissionLine agree to the digit, Dimmer_RL runs
# 1.26 times dearer on the judge, ActuatorWithNoise 1.89 times, and
# Oscillator - which carries almost the whole of this move - runs
# CHEAPER there, at 0.71. So the judge's own print of the one model was
# asked for by hand (run 44180493689, job 134383223396, the branch
# merged as 8d9a386): 183902 points and 528215 newton, against the
# desk's 255284 and 744726 for the same model and the same code
# (/tmp/m714/osc_desk2.txt). The remaining six are 91 points and 188
# newton on the desk, and are carried over unscaled - an estimate, and
# the only one in these two numbers.
#
#   points  994474 + 183902 + 91  = 1178467
#   newton  1644776 + 528215 + 188 = 2173179
WORK_POINTS=1178467
WORK_POINTS_PPM=100000
WORK_NEWTON=2173179
WORK_NEWTON_PPM=100000
# And Dimmer_RL, whichever way it falls, centred between the desk's run
# under the series and the machine's printed refusal:
#
#   points  27371282 +- 20%  =  21897026 .. 32845538
#           desk run 23662990 x0.865 (main's 25482572 x0.931),
#           machine 31079574 x1.135
#   newton  39432785 +- 20%  =  31546228 .. 47319342
#           desk run 34340892 x0.871 (main's 37132737 x0.942),
#           machine 44524678 x1.129
#
# A refusal early in the run, or a run that doubles its work, fires.
# The runner printed 29718304 and 42669790 for 604e210, x1.086 and
# x1.082, running there now as on the desk.
#
# And IMC_YDarc beside it since 2026-10-05 (m356). Letting an equation
# that stumbles twice give way to its subset (cc38da1) took it to the
# integrator, where it is refused for a step underflow at t = 0, and
# what it spends before the refusal depends on the platform: 22
# Jacobians and 88830 Newton steps on the desk, 11 and 97685 on the
# runner. The runner then printed 151 Jacobians against the 164 the
# desk's rise had drawn (run 37244006659), and 167 / 151 = 1.106 is
# wider than any centre with five percent can hold. Without it the
# two machines print 145 and 140, which 142 holds. Its Jacobians are
# counted with the solenoids' in `scripts/loose_jacobians.txt`, and
# its points and Newton steps here:
#
#   points  18081 +- 20%  =  14465 .. 21697
#           the desk's print (/tmp/m355/work18.txt); the runner's
#           newton runs x1.100 of the desk's, so ~19900 is expected
#   newton  97685 +- 20%  =  78148 .. 117222
#           the runner's print, the desk's 88830 x0.909
#
# IMC_YDarc held apart no longer, on Roman's word of 2026-10-07. It is
# refused for a Newton direction that does not descend, and what it
# spends before that depends on the machine: 41012 points and 196725
# Newton steps on the desk against 61285 and 293486 on the runner for
# 4a9082d, a factor of 1.5 that no centre with twenty percent holds on
# both. Its work goes back into the rest of the corpus.
#
# One line per model held apart: the name, its points, its Newton steps.
WORK_APART="Modelica.Electrical.PowerConverters.Examples.ACAC.Dimmer_RL 27371282 39432785"
WORK_APART_PPM=200000
# The models whose work is counted in no band at all: not in the rest,
# not apart, not in the Jacobians and not in the Jacobians apart. Each
# is still run, its refusal still counts against the floors, and its
# work is still printed among the dearest; only no band holds it.
#
# IMC_YDarc on Roman's word of 2026-10-07. It is refused, and the road
# to the refusal belongs to the machine and not to the compiler: for
# one and the same 2c67c3d the desk spends 2363 points, 12694 Newton
# steps and 2 Jacobians, the runner 725070 points, 9083514 Newton
# steps and about 20028 Jacobians (22002 apart, less the solenoids'
# 1974). The models that run cost the same on both machines, the
# dearest lists agreeing name for name, so a band that holds this one
# holds a coin toss. It owned the last three red library jobs alone.
#
# Empty since 2026-10-12, when IMC_YDarc was carved into the scheduled
# run with seven other refused giants (`scripts/heavy_models.txt`): a
# model the main pass does not run is a model the report does not
# name, and the loops below would turn that into a failure. The
# machinery stays for the next model of the same kind.
WORK_UNCOUNTED=""
# How many of the dearest models the log names on each count.
WORK_DEAREST=12
# Jacobians refreshed from /tmp/m278/k_on.txt, 605, after the m278
# series; the off side of one binary (/tmp/m278/off.txt, all three
# switches of the series set) printed 327. 275 of the 278 are named
# model by model (/tmp/m278/jac.txt, `--only` on each running model
# both ways), and the other three were not traced:
# ComparisonQuasiStatic 8 to 124 and ComparisonPullInStroke 0 to 150,
# both on the road that pairs a demoted coil current with its flux, so
# the currents start at 1e-12 where they started at 1e-21 and BDF
# takes 5642 points where it took 3105 - the same answer to 4e-6, at a
# cost in one model; SMPM_Braking 0 to 7 and IMC_DOL 1 to 3, which run
# now. Points and Newton steps rose 0.6% and 0.9%, inside the band.
#
# Split in two on 2026-10-01 (m327). The two solenoids named in
# `scripts/loose_jacobians.txt` build a number of Jacobians that says
# which difference step the run happened to take: ComparisonQuasiStatic
# built 0, 124 and 2812 at steps of 5e-9, 1e-8 and 2e-8, and
# ComparisonPullInStroke 131 to 150 (/tmp/m327/p_*.out). Summed with the
# rest they owned the band. `library check` now counts them apart, and
# one pass of one binary over the code of main (/tmp/m327b/old.txt)
# printed
#
#   597 = 323 here + 274 apart
#
# against 605 written before, the 597 being the sum the pair of m327
# printed for the same code (/tmp/m327/old.txt). The 274 is the two at
# the default step, 124 and 150, as measured one at a time.
#
# Moved by the warm start restored on a rejected step (m328), the pair
# /tmp/m328/old.txt and new.txt of one binary:
#
#   323 here + 274 apart  ->  130 here + 733 apart
#
# Apart, ComparisonQuasiStatic went 124 to 615 and ComparisonPullInStroke
# 150 to 118 (/tmp/m328/each_*.txt), 274 to 733. Here the fall of 193
# is named model by model (/tmp/m328/w_*.txt, OXIDELICA_WORK_EACH over
# the union of both run lists): ControlledSwitchWithArc 100 to 32,
# Dimmer_RL 146 to 13, IMC_Steinmetz 0 to 6 (runs now), SMPM_Braking
# 7 to 9, and three thyristor bridges 3 to 4, 5 to 6 and 7 to 5.
#
# Moved by the series of m331 (the `pre` fix, the ladder, the crossing
# guard), which was measured at 130 to 136 here and 733 to 600 apart on
# the desk (/tmp/m331/off.txt, on.txt) and drew the band of points and
# Newton steps but left this line where it was. The runner then printed
# 138 here and 600 apart on 62ebd6b (job 110631858208,
# /tmp/m332/ci_62ebd6b.log:1312) and turned red on this line alone, 1.06
# of 130. The rise of six on the desk is named model by model
# (OXIDELICA_WORK_EACH, /tmp/m332/jac_off.txt against jac_on.txt):
# Dimmer_RL 13 to 19, ThyristorBridge2mPulse_DC_Drive 5 to 9,
# Rectifier6pulse 4 to 5, Rectifier12pulse 8 to 7, IMC_Steinmetz 6 to 4,
# SMPM_Braking 9 to 7. The centre is the middle of the two readings of
# the same code, (136 + 138) / 2 = 137, and five percent around it is
# 130.15 to 143.85, which holds both.
#
# Moved by the two series of m346 and turned the desk's preflight red
# on this line alone, 145 against 137 (/tmp/m347/preflight.txt). The
# desk printed 137 on 0598f2b, 141 on 61533d5 and 145 on eb5c473
# (/tmp/m346/pair/base.txt, k.txt, s_on.txt), and the rise of the last
# four is ThyristorBridge2mPulse_RLV alone, 2 Jacobians refused and 6
# run, one binary under OXIDELICA_NO_SINGULAR_REJECT and without it
# (`--only`). The runner printed 136 on 61533d5 (job 111297535223,
# /tmp/m347/ci/ci_61533d5.log), five under the desk's 141. Three of
# the five are IMC_DOL, which builds 3 and runs on the desk only
# (`--only`); the other two were not traced and are most likely
# Dimmer_RL, refused on the runner. So the runner's eb5c473 should
# print 140 if RLV runs there. The centre
# is the middle of that and the desk's 145, (140 + 145) / 2 = 142, and
# five percent around it is 134.9 to 149.1, which holds both and the
# runner's printed 136 besides. The next runner log is what confirms
# the 140.
#
# Moved by the same series of m355: 167 against 142 on the desk, and
# the rise is IMC_YDarc alone, 0 -> 22 Jacobians (/tmp/m355/work18.txt).
# The centre moves by that, 142 + 22 = 164, and five percent around it
# is 155.8 to 172.2, which holds the desk's 167 and the runner's
# expected 158 to 162.
#
# The runner printed 151 (run 37244006659): IMC_YDarc builds 11 there.
# So IMC_YDarc is counted apart (m356), and the line goes back to what
# both machines print without it, desk 145 and runner 140, centred at
# 142 as before: 134.9 to 149.1.
#
# Moved by dividing a converged block by its rows before its columns
# (m356), which let six machines run: one binary both ways under
# OXIDELICA_COLUMNS_FIRST (/tmp/m356/r_off.txt, r_on.txt) printed 145
# and 192, and the 47 are those six by name (/tmp/m356/wdiff.txt):
# IMC_DOL 11, IMC_Steinmetz 15, IMC_YD 3, IMS_Start 7 and the two
# FundamentalWave machines 6 and 5. The centre moves by that, 142 + 47
# = 189, and five percent around it is 179.55 to 198.45, which holds
# the desk's 192. The runner's own count for the six is not yet known.
#
# The runner then printed 178 for dc8ef8d (run 37289471517, job
# 111696260269) and turned red on this line alone, 0.942 of 189. The
# desk printed 192 for the same code (/tmp/m356/r_on.txt). The six
# machines stand +47 on the desk and +38 on the runner, so the two
# platforms differ by more than any one centre with five percent can
# hold: 192 / 178 = 1.079. Widened to ten percent on Roman's word,
# 2026-10-05: the machines count differently on the two platforms and
# no five-percent centre holds both. The centre is 185, between the
# two prints, and ten percent around it is 166.5 to 203.5.
#
# Moved by the carried floor (2c67c3d), and the rise is named model by
# model from one binary with the arm set and unset (m377, `--only`
# from the root of the library): the two Machines IMC_Transformer 10
# and 10 against 0, the FundamentalWave one 3 against 0, which now run
# under BDF and pay for its finite-difference Jacobians, and
# Rectifier12pulse 8 against 9. That is +22, the desk pair's 201 ->
# 223 (/tmp/m376/pair). The inverse the arm builds is not counted:
# IMC_DOL counts 11 and IMC_YDarc 0 either way. The runner printed 234
# (run 37655696217, job 112910619622), and the centre is set there:
# ten percent around it is 210.6 to 257.4, which holds the desk's 223.
#
# Moved by the dummy given once (f3d1bd0), which let seven models run
# and pay for their Jacobians. The desk counted 250 for that tree
# (20278 - 20028 IMC_YDarc), 6.8% over 234 and inside the band, but
# the margin was thinner than the known difference between machines,
# and the runner printed 262 for 99ec8fc (run 38108622514, job
# 114379354140: 20290 - 20028 IMC_YDarc) and turned red on this line
# alone, 1.120 of 234. The seven cost +28 on the runner and +16 on the
# desk. The centre is set at the runner's print: ten percent around
# it is 235.8 to 288.2, which holds the desk's 250.
#
# Moved by the chain that lets SMEE_LoadDump run (c17026e). The runner
# printed 485 for that tree (run 38321408977, job 115050181995) and
# turned red on this line alone, 1.851 of 262, with every count right.
# The rise is named model by model from one binary with the chain off
# and on: SMEE_LoadDump 0 -> 190, the chain's win, and
# ActuatorWithNoise 0 -> 28, which refuses both ways but runs 4292
# points under the chain before it does. The desk prints 486. The
# centre is set at the runner's print: ten percent around 485 is 436.5
# to 533.5, which holds the desk's 486.
#
# After the divisor with no names in it (m428) the band judges 527, the
# sum of the two passes: 505 for the main pass and 22 for the dear one
# (/tmp/m428/preflight.txt, the two `work` lines and the judge's own
# line after them). The judge adds the passes before it judges, as the
# note on the cut says, so the margin is 6.5 of 533.5 and not 28.5. A
# note set here in m428 read the band as the main pass's alone, and
# that reading was the consultant's mistake, not the band's. It was
# measured the hard way in m429: a change that left the main pass at
# 505 and took the dear pass from 22 to 47 was refused by this band at
# 552 (/tmp/m429/preflight.txt, `WORK: jacobians is 552 against 485`).
# So the next change that touches the Jacobians is measured against the
# sum, beforehand.
#
# Moved by the four places taken apart (bd6900d), and turned red on this
# line alone with every count right: the runner printed 537, 511 for
# the main pass and 26 for the dear one, 1.107 of 485. Named model by
# model from the per-model work of the main pass, the runner's print
# for bd6900d against its print for 0a39075 (run 39155049717): the only
# models whose Jacobians moved are IMC_InverterDrive, 0 -> 26, which
# now runs there, and nothing else. The desk prints 529 for the same
# tree (/tmp/m459/pair3/on.txt), where that model is refused. The
# centre is set at the runner's print: ten percent around 537 is 483.3
# to 590.7, which holds the desk's 529.
#
# Moved on 2026-10-27 (m521), when the fold made IMC_InverterDrive run
# on the desk as well. Its Jacobians, 10007 by its own print (`--only`
# with OXIDELICA_WORK_EACH, /tmp/m521), are held on a line of their own
# below (`WORK_JACOBIANS_OWN`), not here and not among the solenoids'
# 143. What stays is 10616 - 10007 = 609 on the desk's preflight
# (/tmp/m521/preflight.txt), x1.134 of 537, outside the band, so the
# centre moves to the measured rest. A DESK number waiting for the
# judge, like the points above.
#
# Moved by the judge of 586c99c (job 122130937702 of push run
# 40475886296), red on this line alone: 10541 in all, of which
# IMC_InverterDrive 10007 on its own line (the same to the digit as the
# desk), so the rest is 10541 - 10007 = 534, x0.877 of 609. The desk's
# 609 counted Jacobians the runner does not build; the centre is the
# runner's print, 534. The desk's preflight on the same tree prints
# 609 and turns this line red on the desk: named model by model
# (OXIDELICA_WORK_EACH over the fifty models with Jacobians on the
# runner, /tmp/m522/desk_each.txt against the runner's library-main
# artifact), the 75 are SoftStarter 103 against 44, and eleven machine
# models a few apiece either way. Nothing is refused on either side; the
# two machines rebuild at different steps. The band is the runner's.
#
# Moved by the judge of f928882 (push run 41543693797), red on this
# line alone: "jacobians is 683 against 534 written here (1.279026x)",
# with ratio 1.456 inside its band and the counts 973 / 825 and
# 855 / 777. Every commit since is docs/ANALYSIS.md only, so the print
# stands for this tree. Of the 683, 434 are the two SMEE_LoadDump
# models (Machines 255, FundamentalWave 179), whose event indicator
# chatters on its threshold inside the ten steps library check takes;
# the rest is the corpus less the machine models made cheaper by the
# merge before. The centre carries that chatter on purpose: an absolute
# dead zone was measured and parked (no one threshold separates the
# families), and when the chatter is cured another way this centre
# comes down by the judge's print in a commit of its own, by
# arithmetic on these two names rather than by digging.
# Wound 683 -> 797 on 2026-11-16 by the judge of 4c5f2da, which carries
# the narrow state swap (f974da9): "jacobians is 797 against 683 written
# here (1.166911x)" (run 43917571028, job 133504130605), outside the 10%
# band, moved by the pahan's word under Roman's variant (ii). The desk
# saw the same growth for a named cause: +64 on 586, of which 63 are the
# five winners' own work and 1 the head's drift (/tmp/m692/jac2_on.txt).
# The runner's +114 is not split by name here.
# Wound 797 -> 905 on 2026-12-26 by the same judge: "jacobians is 905
# against 797 written here (1.135508x)", the growth that of the win
# HysteresisModelComparison, moved by Roman's word (variant a) rather
# than a line of its own.
WORK_JACOBIANS=905
WORK_JACOBIANS_PPM=100000
# One model whose Jacobians are held on a line of their own, with a
# centre of its own: the name and the count. IMC_InverterDrive throws
# its Jacobian away at every event and builds ten thousand of them,
# which summed with the rest would own the band, and summed with the
# solenoids would own theirs. Twenty percent either side: a refusal
# (0) fires, and so does a run that changes how often it rebuilds.
# 10007 is the desk's print, and the judge of 586c99c (job
# 122130937702) printed 10007 too.
#
# Moved by the judge of 0fa5966 (push run 41520127889), which printed
# 5 for this model where the desk pair (/tmp/m564) gave 11: merging
# smooth without events stops the model throwing its Jacobian away at
# every event, 10007 -> 5. The centre follows the runner, not the desk;
# twenty percent around 5 still rounds to 4..6, so a refusal fires.
WORK_JACOBIANS_OWN="Modelica.Electrical.Machines.Examples.InductionMachines.IMC_InverterDrive 5"
WORK_JACOBIANS_OWN_PPM=200000
# The pair is held on a line of its own and to a band of its own, an
# order of magnitude wide in either direction rather than five percent:
# 90% either side of 274 is 27 to 520, so a refusal (0) or the swing to
# 2812 fires, and a wander between the steps that both run does not.
# Around 733 (m328) the same width is 73 to 1393: a refusal still fires,
# and so does the swing to 2812.
#
# Moved by the growth past rounding of 61533d5, which turned the
# library job for that tree red on this line alone: 1974 against 733,
# every floor held (job 111297535223, /tmp/m347/ci/ci_61533d5.log). One
# binary of eb5c473 with the growth switched off and on names the pair
# one at a time (`--only`, OXIDELICA_NO_GROWTH_PAST_ROUNDING), and the
# two on sum to the runner's 1974 to the digit:
#
#   ComparisonQuasiStatic   28 -> 1841
#   ComparisonPullInStroke 679 ->  133
#                          707 -> 1974
#
# The answer did not move with it: over the ten seconds of the
# experiment the armature positions of the two runs agree to 2.5e-14 m
# and the coil current to 3e-5 A of 1.2 (/tmp/m347/qs/q10_on.csv
# against q10_off.csv). Which difference step the run took is what
# this pair has always counted, and the reason it is held apart. The
# centre moves to the printed 1974, and 90% either side is 197 to
# 3750: a refusal still fires, and so does a run that doubles.
#
# IMC_YDarc joined the pair on 2026-10-05 (m356) and adds 22 on the
# desk and 11 on the runner, 1996 and 1985, inside the band unmoved.
#
# And left it on 2026-10-07 for no band at all (`WORK_UNCOUNTED`),
# after the runner printed 22002 for 2c67c3d: about 20028 of it was
# IMC_YDarc's, against 2 on the desk. Without it the pair is the
# solenoids' 1974 on both machines (desk 1841 + 133, `--only`), and
# the centre stands where it was.
#
# Moved to 143 on 2026-10-26 (m518): after the chain of 5f6a40b the
# quasi-static solenoid counts ten Jacobians apart instead of 1841:
#
#   ComparisonQuasiStatic  1841 ->  10
#   ComparisonPullInStroke  133 -> 133
#                          1974 -> 143
#
# Both machines printed the same 143: the judge (job 121212082719 of
# run 40199290194) and the desk (/tmp/m516/solenoids.txt, /tmp/m517).
# The answer did not move: armature position agrees to 2.57e-14 m and
# coil current to 1.54e-6 A of 1.2 (/tmp/m517/agree.txt), the same
# order as the precedent above and twenty times better on the current.
#
# Returned to 1974 on 2026-10-28 (m529): the chain is off by default,
# so the consequence of m518 leaves with its cause and the
# quasi-static solenoid counts 1841 again (10 -> 1841). One binary,
# /tmp/m529: off 1974 / on 143, and 1841 + 133 = 1974, the value that
# stood here from 2026-10-05 to 2026-10-26. The band does not move.
#
# Back to 143 on 2026-11-07: 8a669d9 made the chain through arithmetic
# the default, and the judge of push run 42310740390 printed `143
# jacobians apart` and refused on this centre alone. It is the same 143
# as m518, which points at the quasi-static solenoid's 1841 leaving
# again; that carrier was not checked by name this time. The band does
# not move.
WORK_JACOBIANS_APART=143
WORK_JACOBIANS_APART_PPM=900000
WORK_PERCENT=5

# The desk's own centres, beside the judge's and not instead of them.
# The two machines rebuild at different steps and spend different
# points, so one centre held by both under a band of ten or twenty
# percent satisfies neither: on an untouched compiler the desk printed
# jacobians 530 against the judge's 683 (x0.78) and IMC_InverterDrive
# 11 against 5 (x2.2). Each machine is held to its own print instead,
# under the same narrow bands. The preflight sets FLOOR_DESK=1 and gets
# these; CI sets nothing and gets the judge's numbers above, untouched.
#
# Taken from the desk's prints of 2026-11-03 on the tree of the clean pair, untouched
# compiler (/tmp/m564/pf_quick.txt, the lines `WORK: points evaluated
# is 450379`, `newton iterations is 1102467`, `jacobians of
# IMC_InverterDrive is 11`, `jacobians is 530`).
#
# This also closes the promise written at WORK_POINTS and WORK_NEWTON
# on 2026-10-27 (m521): 1018872 and 1809736 were THE DESK'S prints,
# waiting for the judge. The growth they carried has gone, and the desk
# now prints 450379 and 1102467, so the desk's numbers move here. The
# judge's two lines above were then set from the judge's own print of
# run 41692484782, as written there.
#
# Moved 450379 -> 694013 on 2026-11-17, on Roman's word, for the seven
# cheap names taken back into this pass. Read from the desk's preflight
# with the move in place, the line `points evaluated is 694013`
# (/tmp/m712/preflight.txt). The band is unchanged.
WORK_POINTS_DESK=694013
#
# Newton moved 1102467 -> 911704 on 2026-11-13 when the unknown-divisor
# rule went on by default: a derivative is no longer isolated by
# dividing by an unknown, and the solver does less work for it. Taken
# from the desk's preflight print (/tmp/m662/pf.txt, the line
# `newton iterations is 911704`), binary /tmp/m662/ox1 md5 735b46af.
# The band is unchanged; only the centre moves.
#
# Moved 911704 -> 1684566 on 2026-11-17, on Roman's word, for the seven
# cheap names taken back into this pass. Read from the desk's preflight
# with the move in place, the line `newton iterations is 1684566`
# (/tmp/m712/preflight.txt). Oscillator carries 744726 of the 772862 -
# 96 per cent of it - which is why the growth is this large for seven
# cheap names. The band is unchanged.
WORK_NEWTON_DESK=1684566
#
# Jacobians wound 530 -> 586 on 2026-11-06 from the desk's preflight
# print (/tmp/m595/pre.txt:2386, 597 counted less IMC_InverterDrive 11).
# The growth is common to both machines: the judge printed 740 against
# its centre 683 on the same tree (job 127974967996). The carrier is
# not the start blocks taken as systems (4c22325): with
# OXIDELICA_NO_INIT_BLOCK_SYS=1 the main pass still counts 576
# jacobians, the same as with the key on (/tmp/m596/jac_off.txt against
# /tmp/m595/pre.txt:1471), so the growth came from elsewhere and is
# left unnamed here rather than guessed.
#
# Wound 586 -> 650 on 2026-11-16 with the narrow state swap, Roman's
# word (a move over 5% goes to him): 586 + 1 (the head's own drift, 598
# counted less 11 = 587, /tmp/m692/head1.txt) + 63 (the five winners'
# own work by OXIDELICA_WORK_EACH=1: SeriesPipes2 34, BranchingPipes1
# 11, BranchingPipes14 10, BranchingPipes13 6,
# TestMixingVolumesPressureStates 2; /tmp/m692/jac2_on.txt against
# jac2_oxh.txt) = 650, as the swap's prints count (661 less 11).
#
# And 654 = 650 + 4 on 2026-12-22, the switches asked before the start,
# a clean pair moving the centre by 0.6% (Roman's word of 14 November):
# /tmp/m849/pair_off.txt counts 723 jacobians and pair_on.txt 727, the
# four the three winners spend; the desk's main pass then printed 716
# (/tmp/m849/pf.txt), 712 before the change.
#
# And 716 = 654 + 62 on 2026-12-22, Roman's word on a move of 9.5%: the
# whole drift since 650 named by model with OXIDELICA_WORK_EACH=1
# (~/oxideflow/park/m850_jac_drift.md, /tmp/m850/jac_each.txt): +46
# Spice3.Examples.Oscillator, taken back into the main pass (population);
# +11 the work of models won (AmplifierWithOpAmpDetailed 3,
# ThyristorBridge2mPulse_RLV 4, SMEE_Rectifier 4, the last already in
# 654); +9 ActuatorWithNoise under the bordered pivot tolerance
# (1a438515). The desk's main pass prints 727, judged 716 (/tmp/m849/pf.txt).
WORK_JACOBIANS_DESK=716
WORK_JACOBIANS_OWN_DESK="Modelica.Electrical.Machines.Examples.InductionMachines.IMC_InverterDrive 11"
if [ "${FLOOR_DESK:-}" = 1 ]; then
  echo "centres: the desk's (FLOOR_DESK=1)"
  WORK_POINTS="$WORK_POINTS_DESK"
  WORK_NEWTON="$WORK_NEWTON_DESK"
  WORK_JACOBIANS="$WORK_JACOBIANS_DESK"
  WORK_JACOBIANS_OWN="$WORK_JACOBIANS_OWN_DESK"
fi
# The names looked up, held to a band of their own in parts per
# million. Measured on 2026-09-25 over one binary of 3103c80 and `.msl`
# under this checkout, four passes one after another:
# 1780978119, 1780978071, 1780978082, 1780978119 (/tmp/m273/on.txt,
# n2.txt, n3.txt, n4.txt). The widest spread is 48, 0.027 per million.
#
# That is not the noise that matters. The count depends on where the
# library stands on the disk, as the flattening counts do (see above),
# and far more than it wanders: the preflight's default library path
# printed 1781437975 (/tmp/m272/pf.txt, 258 per million above), and
# the build machine 1782419170 and 1782419122 for 78f754f and a03ad78
# (their library jobs, 809 per million above; that code sits 514
# names below this one on a desk, /tmp/m272/off.txt against on.txt).
# A band of a hundred times the run's wander, as first planned, would
# have been 2.7 per million and red on the build machine every time.
#
# So the band is 2000 per million: two and a half times the widest
# difference between two places, seventy-four thousand times the
# wander of one place, and still ninety times narrower than the 18%
# rise it is there to catch.
#
# Moved to 1779347953 from /tmp/m274/on.txt, the `dgesvd` chain; see
# the refresh above for the fall of 915 per million, which would have
# left the band less than half its width on the desk side.
#
# Moved to 1781489445 from /tmp/m284/off.txt, a desk pass over the
# code of 473a9bb. The reference had stood since m274 while the
# series after it each added a few hundred names per million, and the
# build machine's library job for 473a9bb (job 108304685526 of run
# 36206714158) printed 1782930267, 2013 per million above 1779347953
# and so red with every floor held. Against the new reference the
# build machine stands 809 per million above and the desk at zero.
#
# Moved to 1786972232 from /tmp/m287/new.txt, the m287 loop exit. One
# binary printed 1781541757 with OXIDELICA_NO_LOOP_EXIT set
# (/tmp/m287/old.txt) and 1786972232 without it, 3048 per million up, and
# the flatten lists differ by the eight DFF and DLAT registers alone:
# measured one at a time, the two DFFREGSR take 1.6 million names each,
# the two DLATREGSR 1.1 million and the four plain ones 0.2 million,
# where each had cost 0.12 million to refuse. That is the rise, bought
# with eight models, and the old reference would have been red on it.
#
# Moved to 1782427540 from /tmp/m288/sub_new.txt, the m288 series. Two
# of its three changes moved the count, each measured on one binary
# both ways: reading a medium's constant array under the medium first
# took 1786972150 to 1786595989 (/tmp/m288/arr_old.txt, arr_new.txt,
# 210 per million down, the flatten and run lists identical), and
# substituting a body's bindings once rather than twice took
# 1786595982 to 1782427540 (/tmp/m288/sub_old.txt, sub_new.txt, 2333
# per million down, with LinearColdWater added to both lists). Fewer
# names looked up for more models: the second pass was walking every
# name of every assignment's value again. Together 2543 per million
# below the old reference, which would have been red on the fall.
#
# Moved to 1907264675 from /tmp/m292/e/on.txt, the m292 series. One
# binary printed 1784082596 with its four keys set (/tmp/m292/e/off.txt,
# lists identical to m291 name for name) and 1907264675 without them,
# 69045 per million up. BatchPlant_StandardWater alone accounts for
# 119700548 of the 123182079: refused, it looked up 20293435 names, and
# flattened 139993983 (/tmp/m292/bp_off.txt, bp_on.txt). The rest is
# TestWaterPumpNPSH, which now runs. The rise is bought with a model
# that flattens, and the old reference would have been red on it.
#
# Moved to 1914710601 from /tmp/m298/q2/on.txt, the m298 pair. The
# guard of 006e952 asks every name of a body left standing twice, under
# the medium and without it, and the reference was not moved with it:
# one binary of m297 printed 1910204761 with the guard switched off
# (/tmp/m297/q/off.txt) and 1914710562 with it on (/tmp/m297/q/on.txt),
# 2359 per million up with the lists identical, and the build machine's
# library job for 006e952 (run 36366920031) printed 1914321460, 3700 per
# million above the old reference and so red with every floor held. The
# m298 walk adds 36 names on the desk (1914710565 off, 1914710601 on).
# Against the new reference the build machine for 006e952 stands 203
# per million below.
#
# Moved to 1916826359 from /tmp/m300/on.txt, step 1 of the gate series.
# One binary printed 1913669702 with `OXIDELICA_NO_CARRIED_MARK` set
# (/tmp/m300/off.txt) and 1916826359 without it, 1650 per million up,
# with the flatten and run lists identical both ways and the register
# identical line for line. The rise is the gate asking each body left
# standing under a medium whether that medium changes what it reads.
# The new reference is 1105 per million above the old one, inside the
# band, and is moved so the band is spent on what comes next rather
# than on this.
#
# Moved to 1915365239, the build machine's own print for c6d3883 (job
# 111522625639 of run 37231702970, /tmp/m355/ci_c6d3883.log), the first
# library job with the order of streams fixed by 9dde68e. The desk
# printed 1913925546 on the same code (/tmp/m354/preflight2.txt), 752
# per million below, and the difference is not the hash's luck again:
# expansions (105445026 against 105442309) and bodies (1543779 against
# 1543697) differ too, which is the two swinging models, SpringWithMass
# and the quasi-static IMC_DOL, running on the desk and not on the
# runner. So the centre is the runner's, as every floor is, and the
# band stays at 2000 per million: narrowed to 200 it would be red on
# the desk for that difference alone.
#
# And moved by the five refused giants carved out on 2026-10-06, by the
# 169510771 names they look up on their own (/tmp/m365/five_only.txt):
# 1915365239 - 169510771 = 1745854468. The desk printed 1744716049
# without them (/tmp/m365/main_new.txt), 652 per million below.
#
# And by the eight refused giants carved out on 2026-10-12, by the
# 85852741 names they look up on their own (/tmp/m405/eight_only.txt):
# 1745854468 - 85852741 = 1660001727. The desk printed 1658239533
# without them (/tmp/m405/main2.txt), 1062 per million below.
#
# Moved to 1656431234 from /tmp/m457/p_on.txt, the m457 order of the
# conditions' constants. One binary printed 1732340625 with
# OXIDELICA_CONDITION_CONSTANTS_AFTER set (/tmp/m457/p_off.txt) and
# 1656431234 without it, 43819 per million down, with the flatten and
# run lists identical name for name (1751 lines, /tmp/m457/L_off.txt,
# L_on.txt), 960 / 791 and 843 / 747 both ways, and 529 and 1974
# jacobians apart both ways. The build machine printed the same
# 1732340625 for 2e4d380 (job 117650837991), so the count agrees with
# the desk to the digit and the centre is taken from the desk. The m456
# series cost 1732340625 - 1659658471 = 72682154 names and the new order
# gives back 75909391. Fewer names looked up for more models holds only
# against the count before that series: 3227237 fewer (1944 per million
# down) while the series flattens four models more (956 / 789 to
# 960 / 791). Those four were won by the series and not by the order,
# whose two halves give one list, and ReferenceMoistAir among them did
# not flatten before and carries 20.6 million names alone. The old
# reference would have been red on the fall, 2151 per million below it
# and 250489 names under its lower edge.
#
# Moved to 1668297756 from /tmp/m460/pair/on7.txt, by two changes of
# m460 that each let a model flatten. From one binary with the three
# switches of f916b2d set against unset, the count went 1659388140 to
# 1659393903 (/tmp/m460/pair/off5.txt, on5.txt) with ControlledMixingUnit
# the only new line. From one binary with OXIDELICA_NO_LOCAL_LENGTHS set
# against unset it went 1659393903 to 1668297756 (off7.txt, on7.txt),
# 5366 per million up, with TestWaterPumpCharacteristics the only new
# line in either list. That model alone looks up 16668051 names
# flattened against 7764198 refused (`--only`, both ways), 8903853 of
# the 8903853 added. The lists hold no loss, and 529 and 1974 jacobians
# apart both ways. Without the move this line would turn red for a
# model won, 7164 per million above the old centre.
#
# Moved to 1672242797, which the judge of 13b108f printed (job
# 119655055209) and turned red on, 2365 per million above the old
# centre. The m483 pair from one binary, `OXIDELICA_RECORDS_BY_PLACE`
# set against unset, printed 1671049009 and 1672242797
# (state/m483/pair/off.txt, on.txt), the second to the digit what the
# runner printed: reading a record handed to an input of another type
# by its field names looks up 1193788 names more, 714 per million.
# The flattened lists of the two halves are identical (off4.flat,
# on4.flat) and the run lists differ by PressureLoss.Bend alone, a
# model won. The old centre had already been drifting up to it: the
# judge of 8a8a152 printed 1671049009, 2365 - 714 = 1651 per million
# above it and still inside.
#
# Moved to 1686740341 from /tmp/m574/shape_on.txt, by measuring a
# class's arrays with the packages its redeclarations chose. One binary
# (/tmp/m574/ox8) printed 1670892995 with the old reading and 1686740341
# with the new (shape_off.txt, shape_on.txt), 9484 per million up, with
# SimpleNaturalGas the only new line in either list: that model alone
# looks up 17664158 names flattened against 2157168 refused (`--only`,
# both ways), 15506990 of the 15847346 added. The run lists are equal
# line for line, and 1974 jacobians apart both ways. The preflight on
# the final tree printed 1686740341 to the digit. Without the move this
# line would turn red for a model won.
#
# Moved to 1670061690 = 1686740341 - 16678651 when
# HeatExchangerSimulation was carried into the heavy set: that is its
# own count, `--only --with-heavy` with OXIDELICA_WORK_EACH=1 on the
# binary of 51b334d (/tmp/m580/hex_only.txt). The quick preflight on
# that tree printed 1670378977 (/tmp/m580/pf_quick.txt), 190 per
# million above the new centre, where against the old one it stood
# 9700 per million below and turned red for a model that moved.
#
# Moved to 1709225508 on 2026-11-11 for 8a0aa34, which reads a type's
# min and max where its medium writes them through extends and so looks
# up more names: its pair printed 1670378977 off and 1709225508 on
# (/tmp/m649/off.txt, on.txt), 23259 per million up. The judge of that
# commit never ran (its main pass died uploading the artefact), and the
# pushes after it touched prose only, so the centre was left behind. Two
# later prints of the same tree agree to the digit: the soft-tolerance
# half (/tmp/m651/soft.txt) and the preflight (/tmp/m651/preflight.txt).
# Moved to 1717443649 on 2026-11-14 for IncompressibleFluidNetwork,
# which arrives with the inner-parameter repair and alone looks up
# 8578570 names: the preflight /tmp/m675/preflight.txt printed
# 1717443649, equal to the digit to the on half /tmp/m674/raw.txt,
# against 1709225112 off (/tmp/m673). The band is not moved.
# Moved to 1722724050 on 2026-11-14 for the extends clause's redeclared
# alias, which media test models now read through the extends clause and
# so look up more names (LinearWater_pT alone about 2.28M of them). One
# binary with the recursion cache counting its hits printed 1717485997
# off and 1722724050 on (/tmp/m681/eoff.txt, eon.txt), 3050 per million
# up, under Roman's standing rule that a clean pair moves a centre by
# less than 5%. The lists differ by EquilibriumDrumBoiler flattened
# alone. The band is not moved.
# Moved to 1728707801 on 2026-11-15 for the carried bodies that now
# take a record's operators and lay an array of records out as a table,
# which the reference air's ice reads through. One binary printed
# 1722724050 off and 1728707801 on (/tmp/m686/p_off.txt, p_on.txt),
# 3473 per million up, under Roman's standing rule that a clean pair
# moves a centre by less than 5%. The lists differ by the two models
# won. The band is not moved.
#
# Moved to 1821624878 on 2026-11-17 for the seven cheap names taken
# back out of the carved-out set and into this pass, on Roman's word:
# the population the centre is taken over is a different population,
# and a centre is tied to its population rather than to the compiler
# alone. 1728707801 before the move (the judge's own print, run
# 44154196440) against 1821624878 after it (the desk's preflight with
# the move, /tmp/m712/preflight.txt), a growth of 53749 per million on
# a band of 2000. The number is the same on both machines: the desk and
# the judge print flattening work to the digit on one code, measured
# four times over - two whole passes (/tmp/m712/desk.txt:978 against
# /tmp/m712/judge_a880aca.log, and /tmp/m667/raw.txt against run
# 43420587616) and one model on each side (/tmp/m714/osc_desk2.txt
# against run 44180493689). The band is not moved.
#
# Moved to 1817152430 on 2026-12-29 for the nearer name, which is read
# before a constant or an import from outside (5.3.1): where the class
# declares the name itself, some of the walks outwards are no longer
# made. One binary printed 1821618799 off and 1817152430 on
# (/tmp/m898/off.txt, on.txt), 2452 per million down, under Roman's
# standing rule that a clean pair moves a centre by less than 5%. The
# lists are equal line for line. The band is not moved.
#
# Moved to 1839762251 on 2026-12-29 for the short class that keeps its
# values: it is a class with a base now and not a second name for one,
# and what it inherits is looked up. One binary printed 1817166811 off
# and 1839762251 on (/tmp/m900/off.txt, on.txt), 1.24% up, two models
# won and no victims, under the same standing rule. The band is not
# moved.
#
# Moved to 1845012255 on 2026-12-29 for the base that keeps the package
# it was named through and the record given to another by the names of
# its fields, which asks what class a value is of. One binary printed
# 1844955811 off and 1845012255 on (/tmp/m900/p2off.txt, p2on.txt), the
# centre before being 1839762251: 0.29% up, the lists equal line for
# line, under the same standing rule. The band is not moved.
#
# Moved to 1459351428 on 2026-12-29 for the question put first: whether
# the class declares a name is asked before the walk outwards and not
# after it, so a class's own names walk nowhere. One binary, its halves
# one after the other on a desk with nothing else on it, printed
# 1849512629 under OXIDELICA_NO_NEARER_NAMES and 1459351428 without
# (/tmp/m903/off.txt, on.txt), 21.1% down, and 20.9% down from the
# centre before. That is past the standing rule of 5% and stands on
# Roman's word of 2026-12-29 (question 145). The band is not moved.
#
# Moved to 2028129390 on 2026-12-29 for the four short models named at
# FLATTEN_FLOOR, on Roman's word of that day (question 147). One binary
# printed 1459372725 off and 2028129390 on (/tmp/m904/off.txt, on.txt),
# 39% up. The four alone look up 549067405 (/tmp/m904/four.txt), so the
# 998 that were read before look up 1479061985, 1.35% up. The band is
# not moved.
#
# Moved to 2037948316 on 2026-12-30 for the six patches that carry a
# value through a short package, a redeclared class and an array inside
# a component: 0.48% up, past the band of 0.2% and under the standing
# rule of 5%. One binary, its switches thrown and not
# (/tmp/m904/off6.txt, on6.txt), printed 2047145877 and 2037948316, but
# the first half read BranchingDynamicPipes_StandardWater as well, so
# the 0.48% is against the half on the same 1032 models that the centre
# before stands on (/tmp/m904/on.txt). The run lists are equal line for
# line. The band is not moved.
#
# Moved to 2049212597 on 2026-12-30 for the twelve patches of chapters 6
# and 7, which look a class up by the package it was reached through and
# hold a replacement to its constraint: 0.55% up, past the band of 0.2%
# and under the standing rule of 5%. One binary, its twelve switches
# thrown and not (/tmp/m905/off14.txt, on14.txt), printed 2037948316 and
# 2049212597. Expansions, bodies, points, newtons and jacobians are the
# same to the digit, and the run lists line for line. The band is not
# moved.
#
# Moved to 1847224747 on 2026-12-31 for the patches that let a class read
# the constants of the instance it is written in, a record the values of
# its own fields, and a package written short its own values: 9.9% down,
# past the standing rule of 5%, so it moves on Roman's word alone. One
# binary, its twenty-three switches thrown and not
# (/tmp/m907/W_off.txt, W_on.txt), printed 2049280125 and 1847224747.
# Points, newtons and jacobians are the same to the digit, and the run
# lists line for line. The band is not moved.
#
# Moved to 1849502988 on 2026-12-31 for the four patches of m909, which
# hand an heir the packages it inherits with its own constants and refuse
# what the language forbids: 2278241 more, 0.12% up, inside the band and
# under the standing rule of 5%. Three pairs, each of one binary with its
# switches thrown and not: 1847224747 to 1847275557 (/tmp/m909/S_off.txt,
# S_on.txt), 1847312516 to 1848058188 (V_off.txt, V_on.txt), 1848058188
# to 1849502988 (R_off.txt, R_on.txt). Points, newtons and jacobians are
# the same to the digit in all six halves, and the run lists line for
# line. The band is not moved.
#
# Moved to 1851424218 on 2027-01-01 for the rule that what a class
# inherits and declares again is the same both times (7.1), which looks
# the bases of every class up: 1921230 more, 0.10% up, inside the band
# and under the standing rule of 5%. One binary, its two switches thrown
# and not (/tmp/m911/c_off.txt, c_on.txt), printed 1849502988, the centre
# before to the digit, and 1851424218. Every other count of both halves
# is the same to the digit, and the run lists line for line. The band is
# not moved.
#
# Moved to 1866004652 on 2027-01-01 for the fifteen rules about functions
# handed over, names nearer than the built-ins and what a call is held
# to: a function given by its name is looked for, and so is every name a
# built-in would have answered to. 14580434 more, 0.79% up, past the band
# and under the standing rule of 5%. One binary, its fifteen switches
# thrown and not (/tmp/m912/c_off.txt, c_on.txt), printed 1851530586 and
# 1866004652. Every other count of both halves is the same to the digit,
# and the run lists line for line. The band is not moved.
#
# Moved to 1860724185 on 2027-01-01 for five rules about functions handed
# over, an output nothing assigned and `time` read in a function. 5280472
# fewer, 0.28% down, past the band and under the standing rule of 5%. One
# binary, its five switches thrown and not (/tmp/m913/c_off.txt,
# c_on.txt), printed 1866004657 and 1860724185. The models of Media are
# 375504 of it (/tmp/m913/fam.txt), and who the rest are was not found.
# Points, newtons and jacobians of both halves are the same to the digit,
# and the run lists line for line. The band is not moved.
#
# Moved to 1826064685 on 2027-01-01 for five rules about the package a
# tuple is asked through, functions handed over and answers nothing
# assigned. 34659500 fewer, 1.86% down, past the band and under the
# standing rule of 5%. One binary, its five switches thrown and not
# (/tmp/m914/c_off.txt, c_on.txt), printed 1860708440 and 1826064685.
# Expansions fall by 17% and bodies by 13%; points, newtons and
# jacobians of both halves are the same to the digit, and the run lists
# line for line. The band is not moved.
#
# Moved to 1833399295 on 2027-01-01 for two rules, a tuple below the top
# of a class and a local of a function read where nothing assigned it.
# 7334610 more, 0.40% up, past the band and under the standing rule of
# 5%. One binary, its two switches thrown and not (/tmp/m915/c_off.txt,
# c_on.txt), printed 1826064685 and 1833399295. Points, newtons and
# jacobians of both halves are the same to the digit, and the run lists
# line for line. The band is not moved.
#
# Moved to 1834740352 on 2027-01-01 for an output of a function read where
# nothing assigned it. 1341057 more, 0.07% up, inside the band and under the
# standing rule of 5%. One binary, its switch thrown and not
# (/tmp/m916/c_off.txt, c_on.txt), printed 1833399295 and 1834740352, with
# classes, expansions, bodies and every count of the run the same to the
# digit, and the run lists line for line. The band is not moved.
#
# Moved to 1848291803 on 2027-01-01 for a record inside a record of a
# function bound by its own fields. 13551451 more, 0.74% up, under the
# standing rule of 5%. One binary, its switch thrown and not
# (/tmp/m917/c_off.txt, c_on.txt), printed 1835361378 and 1848291803, with
# every count of the run the same to the digit and the run lists line for
# line. The band is not moved.
WORK_NAMES=1848291803
WORK_NAMES_PPM=2000

# The band, as a function, so that it can be seen red without a library
# pass: `library_floor.sh --work-check <now> <written> [<band ppm>]`
# judges the one count it is given against the one number and nothing
# else, the way `--ratio-check` does for the times.
status=0
held() {
  local what="$1" now="$2" written="$3"
  # A count may bring a band of its own, in parts per million, where
  # its noise is so far below a percent that a percent would catch
  # nothing. The rest go under WORK_PERCENT, which is 10000 per
  # million per point. The largest product is about 1.8e9 * 1e6, far
  # inside the shell's 9.2e18.
  local band="${4:-$((WORK_PERCENT * 10000))}"
  if [ -z "$now" ]; then
    echo "WORK: the report did not say how many $what; the work line changed shape"
    status=1
    return
  fi
  # Within the band of the written number, in integers: now * 1e6
  # against written * (1e6 +- band).
  if [ $((now * 1000000)) -gt $((written * (1000000 + band))) ] ||
    [ $((now * 1000000)) -lt $((written * (1000000 - band))) ]; then
    echo "WORK: $what is $now against $written written here ($(awk "BEGIN { printf \"%.6f\", $now / $written }")x), outside $band per million"
    status=1
  fi
}
if [ "${1:-}" = "--work-check" ]; then
  held "the count" "${2:?usage: library_floor.sh --work-check <now> <written> [<band ppm>]}" \
    "${3:?usage: library_floor.sh --work-check <now> <written> [<band ppm>]}" ${4:+"$4"}
  exit "$status"
fi

# The library job is cut in two on Roman's word of 2026-10-13, because
# one pass had grown to 92-115 minutes of a 180 minute ceiling and grew
# with every model won. The main pass reads every model but the
# carved-out giants and the dear models named in
# `scripts/dear_models.txt`; the dear pass reads those alone; and a
# judge adds the two reports up and holds the sum to everything below,
# exactly as the one pass was held. There is ONE band and one set of
# centres: the ratio is the sum of the two run halves over the sum of
# the two flatten halves, which is the number the band has measured
# all along, and the counts of work are added before they are judged.
# A pair of bands of their own would be two calibrations on two points
# each, which is the churn the cut was made to avoid.
#
# The danger of a cut is a model that falls out of both passes: nobody
# judges it and every floor still holds. So the judge asks the binary
# for the set each pass reads (`library check --models`, the same
# filter the check applies) and for the set the whole library has
# without the giants, and refuses with the name if the two passes do
# not cover the whole between them or if a model is read twice.
DEAR_MODELS=scripts/dear_models.txt
HEAVY_MODELS=scripts/heavy_models.txt

# The guard itself, as a function over three files of names, so that it
# can be seen red without a library pass: `library_floor.sh
# --partition-check <all> <main> <dear>`.
partition_verdict() {
  local all="$1" main="$2" dear="$3" st=0 name
  while read -r name; do
    [ -n "$name" ] || continue
    echo "PARTITION: $name is read by both passes"
    st=1
  done <<< "$(sort "$main" "$dear" | uniq -d)"
  while read -r name; do
    [ -n "$name" ] || continue
    echo "PARTITION: $name is in the library and read by neither pass"
    st=1
  done <<< "$(sort -u "$main" "$dear" | comm -23 <(sort -u "$all") -)"
  while read -r name; do
    [ -n "$name" ] || continue
    echo "PARTITION: $name is read by a pass and is not in the library's set"
    st=1
  done <<< "$(sort -u "$main" "$dear" | comm -13 <(sort -u "$all") -)"
  if [ ! -s "$all" ]; then
    echo "PARTITION: the library's set is empty, and a cover of nothing proves nothing"
    st=1
  fi
  [ "$st" -eq 0 ] && echo "partition: $(wc -l < "$main" | tr -d ' ') + $(wc -l < "$dear" | tr -d ' ') = $(wc -l < "$all" | tr -d ' ') models, none twice"
  return "$st"
}
if [ "${1:-}" = "--partition-check" ]; then
  partition_verdict "${2:?usage: library_floor.sh --partition-check <all> <main> <dear>}" \
    "${3:?usage: library_floor.sh --partition-check <all> <main> <dear>}" \
    "${4:?usage: library_floor.sh --partition-check <all> <main> <dear>}"
  exit $?
fi

# What each pass passes to the check, in one place, so that the pass
# and the judge's question about its set cannot drift apart.
pass_flags() {
  case "$1" in
    main) echo "--without $HEAVY_MODELS --without $DEAR_MODELS" ;;
    dear) echo "--only-from $DEAR_MODELS" ;;
    *)
      echo "usage: the passes are main and dear, not '$1'" >&2
      return 1
      ;;
  esac
}

# A path given before the `cd` below, made absolute so it still names
# the same file after it.
absolute() { echo "$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"; }

mode=whole
case "${1:-}" in
  --pass)
    mode=pass
    pass="${2:?usage: library_floor.sh --pass main|dear <library directory> <report>}"
    directory="${3:?usage: library_floor.sh --pass main|dear <library directory> <report>}"
    pass_report="$(absolute "${4:?usage: library_floor.sh --pass main|dear <library directory> <report>}")"
    ;;
  --judge)
    mode=judge
    directory="${2:?usage: library_floor.sh --judge <library directory> <main report> <dear report>}"
    main_report="$(absolute "${3:?usage: library_floor.sh --judge <library directory> <main report> <dear report>}")"
    dear_report="$(absolute "${4:?usage: library_floor.sh --judge <library directory> <main report> <dear report>}")"
    ;;
  *) directory="${1:?usage: library_floor.sh <library directory>}" ;;
esac
cd "$(dirname "$0")/.."

# One pass: the check over its set, written whole to a file for the
# judge, and its own counts printed for the eye. Nothing is held here;
# a half is not judged against floors that stand for the whole.
if [ "$mode" = pass ]; then
  flags="$(pass_flags "$pass")"
  # shellcheck disable=SC2086
  OXIDELICA_WORK_EACH=1 ./target/release/oxidelica library check --list $flags "$directory" > "$pass_report"
  # The split of the run half (what ran against what was refused at run)
  # is printed per pass so the runner's log carries it; the judge's
  # combined summary does not, since adding it would need the awk below
  # to learn to sum it.
  grep -E '^(files:|classes:|runnable examples|time:|work:| +of which ran )' "$pass_report"
  exit 0
fi

# The two reports added up into the shape of one, so that everything
# below reads the sum exactly as it read the one pass. Each count is
# summed by its place on its line; the per-model times are worked out
# again from the summed seconds and models, which is the whole-library
# ratio and not an average of two ratios.
combined_report() {
  awk '
    # Plain names only: FS and RS are the separators of awk itself.
    function nums(s, out,   n) {
      split("", out); n = 0
      while (match(s, /[0-9]+(\.[0-9]+)?/)) { out[++n] = substr(s, RSTART, RLENGTH) + 0; s = substr(s, RSTART + RLENGTH) }
      return n
    }
    FNR == 1 { f++ }
    /^files:/ { nf[f]++; if (f == 1) files = $0 }
    /^classes:/ { nc[f]++; nums($0, t); C = t[1]; M += t[2]; F += t[3]; R += t[4] }
    /^runnable examples/ { nr[f]++; nums($0, t); rb_n += t[1]; rb_f += t[2]; rb_r += t[3] }
    # The milliseconds each times the models, rather than the whole
    # seconds, which are rounded to the second and would move a small
    # pass by a tenth.
    /^time:/ { nt[f]++; nums($0, t); fl_s += t[3] * t[2] / 1000; fl_n += t[2]; ru_s += t[6] * t[5] / 1000; ru_n += t[5] }
    /^work:/ { nw[f]++; k = nums($0, t); for (i = 1; i <= k; i++) W[i] += t[i]; wk = k }
    /^  (flat|ran |work)  / { rest = rest $0 "\n" }
    END {
      for (g = 1; g <= 2; g++)
        if (nf[g] != 1 || nc[g] != 1 || nr[g] != 1 || nt[g] != 1 || nw[g] != 1) {
          print "JUDGE: report " g " does not have one line of each count; it is not a pass report" > "/dev/stderr"
          exit 1
        }
      if (f != 2 || wk != 9) { print "JUDGE: two reports with nine counts of work were wanted" > "/dev/stderr"; exit 1 }
      print files
      printf "classes: %d; example models: %d, of which %d flatten and %d run\n", C, M, F, R
      printf "runnable examples (experiment or Example icon): %d, of which %d flatten and %d run\n", rb_n, rb_f, rb_r
      printf "time: flattening %.0fs over %d models (%.0fms each); running %.0fs over %d (%.0fms each)\n", \
        fl_s, fl_n, (fl_n > 0 ? fl_s * 1000 / fl_n : 0), ru_s, ru_n, (ru_n > 0 ? ru_s * 1000 / ru_n : 0)
      printf "work: flattening %.0f classes, %.0f expansions, %.0f bodies, %.0f names; running %.0f points, %.0f newton, %.0f jacobians, %.0f jacobians apart, %.0f damped\n", \
        W[1], W[2], W[3], W[4], W[5], W[6], W[7], W[8], W[9]
      printf "%s", rest
    }' "$1" "$2"
}

if [ "$mode" = judge ]; then
  # The guard, before any count is believed.
  sets="$(mktemp -d)"
  trap 'rm -rf "$sets"' EXIT
  names_of() {
    # shellcheck disable=SC2068
    OXIDELICA_QUIET=1 ./target/release/oxidelica library check --models $@ "$directory" |
      sed -n 's/^  model  //p'
  }
  names_of --without "$HEAVY_MODELS" > "$sets/all"
  # shellcheck disable=SC2046
  names_of $(pass_flags main) > "$sets/main"
  # shellcheck disable=SC2046
  names_of $(pass_flags dear) > "$sets/dear"
  partition_verdict "$sets/all" "$sets/main" "$sets/dear"
  # A name in the dear list that the library does not hold is a model
  # that was meant to be judged in the dear pass and is judged nowhere,
  # or a giant that belongs to the scheduled run.
  dear_unknown="$(grep -v '^#' "$DEAR_MODELS" | sed '/^[[:space:]]*$/d' | sort -u | comm -23 - "$sets/all" || true)"
  if [ -n "$dear_unknown" ]; then
    echo "$dear_unknown" | sed 's/^/PARTITION: the dear list names a model outside the library'"'"'s set: /'
    exit 1
  fi
  # And each report is the report of its set: the count of models it
  # read is the size of the set the judge was told it reads.
  for side in main dear; do
    file="$main_report"
    [ "$side" = dear ] && file="$dear_report"
    read_models="$(sed -n 's/^classes:.*example models: \([0-9]*\),.*/\1/p' "$file")"
    want="$(wc -l < "$sets/$side" | tr -d ' ')"
    if [ "${read_models:-none}" != "$want" ]; then
      echo "PARTITION: the $side report read ${read_models:-no} models, and its set holds $want"
      exit 1
    fi
  done
  report="$(combined_report "$main_report" "$dear_report")"
else
  # The names as well as the counts: the run half differs between one
  # machine and another, and a difference nobody can name is a
  # difference nobody can fix. The list goes to a file rather than the
  # log, and the log gets the run half of it, which is where the
  # machines disagree.
  report="$(OXIDELICA_WORK_EACH=1 ./target/release/oxidelica library check --list --without "$HEAVY_MODELS" "$directory")"
fi
# The work of each model by name, taken out of the report and kept for
# the band below: a total that moved on the build machine and not on a
# desk said by how much and not who, and the build machine's log is the
# only place its own models can be named.
each_work="$(echo "$report" | grep '^  work  ' || true)"
report="$(echo "$report" | grep -v '^  work  ' || true)"
ran_list="$(echo "$report" | grep '^  ran   ' | sed 's/^  ran   //' | sort)"
printf '%s\n' "$ran_list" > /tmp/oxidelica_ran.txt
echo "models that ran: $(wc -l < /tmp/oxidelica_ran.txt)"
sed 's/^/  ran   /' /tmp/oxidelica_ran.txt
report="$(echo "$report" | grep -v '^  \(flat\|ran\)  ')"
# A measuring pipe does not cut its own output short. `... | head -1`
# has `head` close the pipe on the line it wanted, `echo` takes a
# SIGPIPE for writing into a closed one, and `pipefail` turns that
# into the whole script failing - a green measurement reported as a
# red job. It hid on a desk, where the report fits a pipe buffer and
# `echo` finishes before `head` leaves, and fired every time on the
# build machine, where the list of models that ran does not fit.
#
# The rule this is the third instance of: a measuring pipe must not
# lie about its result. It does not swallow stderr, it does not
# answer nothing where nothing ran, and it does not cut its own
# output short. Where one line is wanted, take it without a pipe.
printf '%s\n' "${report%%$'\n'*}"
echo "$report" | grep -E '^(classes:|runnable examples|time:|work:)'

read_now="$(echo "$report" | sed -n 's/^files: \([0-9]*\) read.*/\1/p')"
unread_now="$(echo "$report" | sed -n 's/^files: [0-9]* read, \([0-9]*\) not read.*/\1/p')"
flatten_now="$(echo "$report" | sed -n 's/^classes:.*of which \([0-9]*\) flatten.*/\1/p')"
run_now="$(echo "$report" | sed -n 's/^classes:.*flatten and \([0-9]*\) run.*/\1/p')"
runnable_flatten_now="$(echo "$report" | sed -n 's/^runnable.*of which \([0-9]*\) flatten.*/\1/p')"
runnable_run_now="$(echo "$report" | sed -n 's/^runnable.*flatten and \([0-9]*\) run.*/\1/p')"
# The two times per model, taken from the line the check prints. The
# fraction is cut rather than rounded: the shell compares integers,
# and a ceiling wide enough to swallow a seventh of noise does not
# care about a millisecond.
flatten_ms_now="$(echo "$report" | sed -n 's/^time: flattening [0-9.]*s over [0-9]* models (\([0-9]*\)ms each).*/\1/p')"
run_ms_now="$(echo "$report" | sed -n 's/^time:.*running [0-9.]*s over [0-9]* (\([0-9]*\)ms each).*/\1/p')"

status=0
short() {
  echo "FLOOR: $1 is $2, and the floor is $3"
  status=1
}
[ "${read_now:-0}" -ge "$FILES_FLOOR" ] || short "files read" "${read_now:-none}" "$FILES_FLOOR"
[ "${unread_now:-1}" -le "$UNREAD_CEILING" ] || {
  echo "FLOOR: ${unread_now:-some} file(s) did not parse, and the ceiling is $UNREAD_CEILING"
  status=1
}
[ "${flatten_now:-0}" -ge "$FLATTEN_FLOOR" ] || short "models flattened" "${flatten_now:-none}" "$FLATTEN_FLOOR"
[ "${run_now:-0}" -ge "$RUN_FLOOR" ] || short "models run" "${run_now:-none}" "$RUN_FLOOR"
[ "${runnable_flatten_now:-0}" -ge "$RUNNABLE_FLATTEN_FLOOR" ] || short "runnable models flattened" "${runnable_flatten_now:-none}" "$RUNNABLE_FLATTEN_FLOOR"
[ "${runnable_run_now:-0}" -ge "$RUNNABLE_RUN_FLOOR" ] || short "runnable models run" "${runnable_run_now:-none}" "$RUNNABLE_RUN_FLOOR"
# The times. A missing number is a failure and not a pass: the line
# the two are read from is printed by the same check that printed the
# counts, so nothing there means the report changed shape, and a
# ceiling that silently stops measuring is the thing this project has
# already been bitten by twice.
if [ -z "${flatten_ms_now:-}" ] || [ -z "${run_ms_now:-}" ]; then
  echo "CEILING: the report did not say what a model cost; the time line changed shape"
  status=1
else
  echo "time per model: ${flatten_ms_now}ms flattening, ${run_ms_now}ms running"
  # The models no band counts (`WORK_UNCOUNTED`, below) are left out of
  # the ratio too, on Roman's word of 2026-10-08: their seconds and the
  # place each held in the count of either half. IMC_YDarc's road to its
  # refusal takes 9083514 Newton steps on the runner against 12694 on a
  # desk, and with it the runner's ratio went from 1.037 (e259916) to
  # 1.494 (2c67c3d) and 1.603 (973ae82) on work that agreed to the digit
  # between the last two. A model the report does not name is a failure
  # here as everywhere else below.
  flatten_s_now="$(echo "$report" | sed -n 's/^time: flattening \([0-9.]*\)s over \([0-9]*\) models.*/\1 \2/p')"
  run_s_now="$(echo "$report" | sed -n 's/^time:.*running \([0-9.]*\)s over \([0-9]*\) (.*/\1 \2/p')"
  ratio_flatten_ms="$flatten_ms_now"
  ratio_run_ms="$run_ms_now"
  ratio_named=1
  uncounted_ms=""
  for uncounted_model in $WORK_UNCOUNTED; do
    timed="$(echo "$each_work" | awk -v m="$uncounted_model" '$2 == m && $10 == "ms" && $13 == "ms" { print $9, $12 }' || true)"
    if [ -z "$timed" ]; then
      echo "CEILING: the report did not say how long $uncounted_model took"
      status=1
      ratio_named=0
      continue
    fi
    echo "time not counted: $uncounted_model $(echo "$timed" | awk '{ printf "%.0fms flattening, %.0fms running", $1, $2 }')"
    uncounted_ms="$uncounted_ms$timed"$'\n'
  done
  if [ "$ratio_named" -eq 1 ] && [ -n "$uncounted_ms" ]; then
    read -r ratio_flatten_ms ratio_run_ms <<< "$(printf '%s' "$uncounted_ms" | awk \
      -v fs="${flatten_s_now% *}" -v fn="${flatten_s_now#* }" \
      -v rs="${run_s_now% *}" -v rn="${run_s_now#* }" '
      NF == 2 { f += $1; n_f += 1; r += $2; if ($2 > 0) n_r += 1 }
      END {
        ff = fn - n_f; rr = rn - n_r
        printf "%d %d\n", (ff > 0 ? (fs * 1000 - f) / ff : 0), (rr > 0 ? (rs * 1000 - r) / rr : 0)
      }')"
    echo "time per model without them: ${ratio_flatten_ms}ms flattening, ${ratio_run_ms}ms running"
  fi
  ratio_verdict "$ratio_flatten_ms" "$ratio_run_ms" || status=1
fi

# The work. Each count is read off the `work:` line by the word that
# follows it, and a count that is not there is a failure for the same
# reason a missing time is.
work_line="$(echo "$report" | grep '^work:' || true)"
work_of() {
  echo "$work_line" | sed -n "s/.* \([0-9][0-9]*\) $1[;,].*/\1/p; s/.* \([0-9][0-9]*\) $1\$/\1/p" | head -n 1
}
held "classes instantiated" "$(work_of classes)" "$WORK_CLASSES"
held "expansions" "$(work_of expansions)" "$WORK_EXPANSIONS"
held "bodies worked out" "$(work_of bodies)" "$WORK_BODIES"
held "names looked up" "$(work_of names)" "$WORK_NAMES" "$WORK_NAMES_PPM"
# The dearest models by the run half's two counts, named in the log so
# that a band that fires on the build machine says which models it
# fired for without a desk having to guess by subtraction.
if [ -z "$each_work" ]; then
  echo "WORK: the report named no model's work; OXIDELICA_WORK_EACH changed shape"
  status=1
fi
# A measuring pipe is not cut short by `head` (see below), so the top
# is taken by `awk`, which reads its input to the end.
echo "dearest by points:"
echo "$each_work" | awk '{ print $3, $2 }' | sort -nr | awk -v n="$WORK_DEAREST" 'NR <= n { print "  " $0 }'
echo "dearest by newton:"
echo "$each_work" | awk '{ print $5, $2 }' | sort -nr | awk -v n="$WORK_DEAREST" 'NR <= n { print "  " $0 }'
# The models held apart, each on lines of its own, and the rest of the
# corpus without them. A model the report does not name is a failure,
# not a zero subtracted.
apart_points_sum=0
apart_newton_sum=0
apart_named=1
while read -r apart_model apart_points_written apart_newton_written; do
  [ -n "$apart_model" ] || continue
  apart_line="$(echo "$each_work" | awk -v m="$apart_model" '$2 == m' || true)"
  apart_points="$(echo "$apart_line" | awk '{ print $3 }')"
  apart_newton="$(echo "$apart_line" | awk '{ print $5 }')"
  if [ -z "$apart_points" ] || [ -z "$apart_newton" ]; then
    echo "WORK: the report did not say what $apart_model cost"
    status=1
    apart_named=0
    continue
  fi
  echo "work apart: $apart_model $apart_points points, $apart_newton newton"
  held "points evaluated apart by ${apart_model##*.}" "$apart_points" "$apart_points_written" "$WORK_APART_PPM"
  held "newton iterations apart by ${apart_model##*.}" "$apart_newton" "$apart_newton_written" "$WORK_APART_PPM"
  apart_points_sum=$((apart_points_sum + apart_points))
  apart_newton_sum=$((apart_newton_sum + apart_newton))
done <<< "$WORK_APART"
# The models no band counts, taken out of the rest the same way and
# held to nothing. Not named by the report is a failure here too: a
# model that left the corpus would otherwise subtract a silent zero.
uncounted_jacobians_sum=0
for uncounted_model in $WORK_UNCOUNTED; do
  uncounted_line="$(echo "$each_work" | awk -v m="$uncounted_model" '$2 == m' || true)"
  uncounted_points="$(echo "$uncounted_line" | awk '{ print $3 }')"
  uncounted_newton="$(echo "$uncounted_line" | awk '{ print $5 }')"
  uncounted_jacobians="$(echo "$uncounted_line" | awk '{ print $7 }')"
  if [ -z "$uncounted_points" ] || [ -z "$uncounted_newton" ] || [ -z "$uncounted_jacobians" ]; then
    echo "WORK: the report did not say what $uncounted_model cost"
    status=1
    apart_named=0
    continue
  fi
  echo "work not counted: $uncounted_model $uncounted_points points, $uncounted_newton newton, $uncounted_jacobians jacobians"
  apart_points_sum=$((apart_points_sum + uncounted_points))
  apart_newton_sum=$((apart_newton_sum + uncounted_newton))
  uncounted_jacobians_sum=$((uncounted_jacobians_sum + uncounted_jacobians))
done
if [ "$apart_named" -eq 1 ]; then
  points_all="$(work_of points)"
  newton_all="$(work_of newton)"
  jacobians_all="$(work_of jacobians)"
  held "points evaluated" "${points_all:+$((points_all - apart_points_sum))}" "$WORK_POINTS" "$WORK_POINTS_PPM"
  held "newton iterations" "${newton_all:+$((newton_all - apart_newton_sum))}" "$WORK_NEWTON" "$WORK_NEWTON_PPM"
  own_jacobians_sum=0
  if [ -n "$WORK_JACOBIANS_OWN" ]; then
    read -r own_model own_written <<< "$WORK_JACOBIANS_OWN"
    own_jacobians="$(echo "$each_work" | awk -v m="$own_model" '$2 == m { print $7 }' || true)"
    if [ -z "$own_jacobians" ]; then
      echo "WORK: the report did not say what $own_model cost"
      status=1
    else
      echo "jacobians on their own: $own_model $own_jacobians"
      held "jacobians of ${own_model##*.}" "$own_jacobians" "$own_written" "$WORK_JACOBIANS_OWN_PPM"
      own_jacobians_sum="$own_jacobians"
    fi
  fi
  held "jacobians" "${jacobians_all:+$((jacobians_all - uncounted_jacobians_sum - own_jacobians_sum))}" "$WORK_JACOBIANS" "$WORK_JACOBIANS_PPM"
fi
held "jacobians counted apart" "$(work_of "jacobians apart")" "$WORK_JACOBIANS_APART" "$WORK_JACOBIANS_APART_PPM"

# Which state a reduction demotes, asked of a model that needs the
# library and so cannot stand in the test suite. A change that gives a
# name a value moves no count here and still changes the compiler, so
# the choice it changed is held by name; see the script for the model.
if ! ./scripts/victim_witness.sh "$directory"; then
  status=1
fi

if [ "$status" -eq 0 ]; then
  echo "OK: $read_now files read, $flatten_now flatten, $run_now run; runnable $runnable_flatten_now flatten, $runnable_run_now run"
  echo "OK: ${flatten_ms_now}ms per model flattening, ${run_ms_now}ms running"
fi
exit "$status"

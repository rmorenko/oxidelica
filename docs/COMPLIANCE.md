# Modelica 3.7 coverage

An honest map of what Oxidelica implements against the
[Modelica Language Specification 3.7](https://specification.modelica.org/maint/3.7/),
chapter by chapter. "Partial" names what is missing; anything not listed
under a chapter works as specified for the subset this project covers.

| Ch. | Area                          | Status  |
| --- | ----------------------------- | ------- |
| 2   | Lexical structure             | Mostly  |
| 3   | Operators and expressions     | Mostly  |
| 4   | Classes, types, declarations  | Mostly  |
| 5   | Scoping, lookup, flattening   | Partial |
| 6   | Type relationships            | Minimal |
| 7   | Inheritance, redeclaration    | Mostly  |
| 8   | Equations                     | Mostly  |
| 9   | Connectors and connections    | Mostly  |
| 10  | Arrays                        | Mostly  |
| 11  | Statements and algorithms     | Partial |
| 12  | Functions                     | Mostly  |
| 13  | Packages                      | Mostly  |
| 14  | Overloaded operators          | Mostly  |
| 15  | Stream connectors             | Mostly  |
| 16  | Synchronous language elements | Mostly  |
| 17  | State machines                | Partial |
| 18  | Annotations                   | Mostly  |
| 19  | Unit expressions              | Mostly  |

## What works

Flat and hierarchical models; packages with qualified names and imports
(`import A.B;`, `import C = A.B;`, `import A.B.*;`, `import A.{B, C};`),
spread over one file or over a
directory tree whose files say with `within` where they sit, found
through `MODELICAPATH`; inheritance with modifiers, nested
modifiers down to a child's attribute, including a whole array handed
to a component (`Chain c(m = {1, 2, 3}, x(start = {0, 1, 2}))`), which
is spread over the elements; `replaceable`/`redeclare` for
components and for classes (`replaceable package Medium = …` with
`constrainedby` checked), conditional components, `inner`/`outer`,
enumerations; connectors with `flow` and `stream`
(`inStream`/`actualStream` with junction mixing), `expandable
connector` buses whose members come from the connections and are
shared with joined buses, connections with
subscripts, inside `for` loops and between whole connector arrays;
DAE index
reduction with dynamic state re-selection; events (`when`/`elsewhen`,
`pre`, `edge`, `change`, `initial()`, `sample`, `reinit`, `terminate`,
`noEvent`, `smooth`, `semiLinear`, `delay`, `nthRoot`, `terminal`,
`getInstanceName`, `spatialDistribution`, `cardinality`), a `when`
watching several
conditions at once and one standing among the statements of an
algorithm; event iteration; `if` equations, structural on a
compile-time condition and balanced-branch on a run-time one — each
mode is matched, torn and solved as its own model and rebuilt when the
condition flips, so branches may constrain different unknowns, which
is how an ideal switch is written (though the rebuild loses a delay's
history and the next sample tick, and refuses a `spatialDistribution`,
which are the tenth and eleventh wrong answers below);
`initial equation`; runtime
`assert` with its message, among the equations or among the actions of
a `when`, where it is made at the moment the event fires rather than at
every step; functions with several outputs
(`(a, , c) = f(...)` in equations and algorithms), named and defaulted
call arguments (`f(x, precision = 6)`); algorithm
sections in models and functions with `:=`, `if`, `for`, and `while`
with `break` and `return` where the compiler can decide the
conditions — a loop runs over a range, a stepped range, a set or an
array alike, takes several indices at once (`for i in 1:2, j in 1:3`),
and takes none at all (`for i loop`), reading the range off the array
the body subscripts by it; `assert` may be written among the statements
of a model, where inside a loop it is one check per round; arrays as
values (literals, empty ones, flexible sizes read from the value a component or a function input
is given, with results shaped by `size(v, 1)`, ranges, slicing with `end`,
comprehensions,
elementwise operators, matrix algebra with `transpose`, `identity`,
`diagonal`, `cross`, concatenation via `cat` and `[ , ; ]`, reductions,
`size`, `zeros`/`ones`/`fill`/`linspace`, array-valued functions);
discrete variables, clocked blocks and periodic `Clock` partitions with
`sample`/`hold`/`previous`/`interval`; state machines of block states
with declared transitions; `operator record` classes whose
arithmetic operators are dispatched on the record they belong to;
a static type layer
(Boolean/Integer/Real) and dimensional unit checking (ch. 19), both
permissive: an error needs two declared facts to contradict; `String`
constants and parameters, built from literals, from each other and
from `String(number)`, compared with `==` and `<>`, and settled before
the run.

Arrived since this map was last revised on 18 September, each named by
the test that holds it: a function handed to another with its inputs
filled in, specialized one call deeper and inside a walked body
(`a_function_handed_on_is_specialized_one_call_deeper`,
`a_hand_over_inside_a_walked_body_is_specialized`); a walked body
that answers with a number and an array together
(`a_walked_answer_of_a_number_and_an_array_fills_both_targets`), with
an array as long as an input says
(`a_walked_answer_as_long_as_its_input_is_taken_element_by_element`),
with a record built by its constructor, with comprehensions, `linspace`
grids and lists written in place; least-squares fits, singular value
decompositions and the rank of a matrix answered here rather than by
LAPACK (`a_least_squares_fit_is_answered_here`,
`a_rank_is_worked_out_of_the_singular_values_of_a_written_matrix`);
tables read from comma-separated text and from compressed MATLAB
files (`a_comma_separated_table_is_read_past_its_header`,
`compressed_matlab_elements_are_read_one_after_another`); a `for`
equation inside an `if` branch only the run decides
(`a_loop_in_a_branch_the_run_chooses_is_written_out_into_it`) and a
loop among a model's statements left by a `break` the run decides
(`a_loop_left_on_a_condition_the_run_decides_is_written_out_with_a_flag`);
`der` of an expression linear in its moving names
(`der_of_a_linear_expression_is_the_same_of_the_derivatives`); index
reduction through `min`, `max`, `atan2` and an `abs` whose sign the
branch settles (`index_reduction_differentiates_min_and_max_as_the_branch_they_are`,
`index_reduction_differentiates_atan2_by_both_of_its_arguments`,
`a_branch_that_settles_a_sign_differentiates_the_abs_inside_it`); a
`when` over a Boolean vector named whole
(`a_when_over_a_vector_named_whole_fires_on_each_element`); `fixed`
handed down over arrays and as a parameter element
(`a_fixed_written_over_an_array_pins_each_element`,
`a_fixed_handed_down_as_a_parameter_element_pins_the_state`); and an
initial section one or two conditions over, solved where the
conditions agree and named where they do not
(`a_section_two_conditions_over_is_solved_if_they_agree_and_named_if_not`).

Chapter 2 is at Mostly, on item 17 of the list below: `time` and the
names of the four built-in types are accepted as declared names, a
quoted identifier may hold what its grammar leaves out, and a real too
large for a double is read as infinity. The rest is there: the
other 59 reserved words are reserved, quoted
identifiers, the escape sequences, numbers with the digits missing on
either side of the point (`13.`, `.13E2`), non-nesting block comments,
Unicode in strings and comments and 7-bit ASCII in names all follow
the specification. An `impure` function called from a model outside a
`when`, the start and `pure(...)` is refused since 1 January (12.3,
`an_impure_function_is_called_where_it_may_be`); called from a pure
function, or as an equation that gives no answer, it is let by, since
the standard library writes both. `external` is read so that a file holding one such
function alongside others still loads, and refused where such a
function is called; the exception is `external "builtin" y = asin(u)`,
which says the function is the operator the language already has, and
a call to it becomes a call to the operator.

## Known gaps, largest first

**Typing is shallow.** The type and unit layers only reject
contradictions between declarations: a variable with no unit, a call
the checker does not know, or a unit spelled in a symbol outside its
table all pass unexamined, and everything is still carried as a
floating-point number at runtime. `quantity` is parsed and ignored;
`nominal` is read in one place only, as the first guess for an unknown
that has no `start` (`a_nominal_on_the_type_is_where_an_unknown_begins`),
and `stateSelect` is read by index reduction, below; numeric literals
never carry units, so `x = 5`
is accepted whatever `x` is declared in. `min` and `max` are the assertions the specification says
they are: a value settled before the run is refused by the checker,
and one the run produces stops it at the first output point past where
it left the bounds - the check is made where a row is written, so a
variable crossing its `max` at 0.5 on an interval of 0.1 is stopped at
0.6 and on 0.07 at 0.56. An
`Integer` is refused a value that works out to a fraction, in a
binding, a `start` or an assignment - though `Integer i = 3.0` passes,
since a whole number spelled with a point contradicts nothing.

**Inheritance** (ch. 7): a class extends its bases with
their modifiers and redeclarations, a declaration written `final` is
closed to modification from an enclosing class, `each` spreads a
modifier over an array where a bare list is handed out one entry per
element, and a selective `extends Base(break f)` leaves a component and
its connections out - `break connect(a, b)` one connection - refusing a
break that matches nothing. A modifier or a redeclaration of what is not
there is refused since 29 December. It is not complete: a list handed
through a component to an array inside it is dropped, and some of what
the chapter forbids is accepted, which is item 18 of the list below.

**Class restrictions** (ch. 4): what a class kind may hold and who may
reach into it. A declaration under `protected` is visible inside its
own class and in the classes extending it, and a class reaching across
a component into one - naming `a.hidden`, `a[1].hidden`, or modifying
it from the declaration with `Inner a(hidden = 5)` - is refused,
whether the component was declared or inherited and whether the member
was declared by the component's class or inherited by it. A `block` is
a model whose connectors all have a direction: one that holds a
connector nothing gave a direction is refused, the direction being read
from the declaration, from the short definition the connector came from
(`connector RealInput = input Real`) or from every signal it holds, and
an `expandable connector` exempt since a bus takes its directions from
the connections that fill it. A block also settles its own outputs, so
one declaring an output nothing in it or in its bases ever speaks of is
refused too - a `partial` block excepted, which is exactly the case
where the outputs are left for whoever finishes it.

A class declared under `protected` is kept back the same way: naming
`P.shut` from outside `P` is refused, whether the name is what a
component is declared to be, what a class extends, or what a call
names, while `P` itself and the classes inside it write it freely.

Balanced models (4.7) are enforced by their two exact consequences
rather than by the count itself. A block settles the outputs it
declares, above; and an `input` of a model or block is settled by
something - a value on its own declaration, a modifier or an equation
from the class holding it, or a connection - where a class reading its
own input settles nothing, since asking to be given one is what
declaring an input means. The standard library keeps both: no example
model of it has an input nothing gives a value to.

The count itself is not made per class, and what stands in its way was
measured rather than argued. Counting every instance of the
standard-library models that flatten started at 10 627 instances whose
equations and unknowns disagree and came down to 3 428 as each term
was put right - a record is not an instance of its own, a scalar
connector carries its direction on itself, a declaration value is an
equation of the class that wrote it. What is left is not the rule but
this compiler: a `when` clause carries no instance to be counted
against, a record-valued `input` yields no declaration equations, and
a class inherited down two paths of a diamond has its declarations
counted twice. Each of those is a flattening question rather than a
chapter 4 one, and until they are settled a count built on them would
refuse correct models.

**Scoping and flattening** (ch. 5) is the largest working part of this
compiler and the one this map has said least about. A name is looked up
where it was written and resolved under the name it was asked by: a
constant of a package reached from inside it, a function reached through
the component that holds it, a member of an array of records reached by
subscript, a declaration a base wrote reached through the `extends` that
took it. `inner`/`outer` pairs are matched up the tree of instances, and
a modifier written on an outer declaration reaches the inner one it
names. What is still partial is the shape of the pass rather than any
rule of it: instantiation, the settling of constants and the working out
of shapes happen in an order fixed by the code, so a length known to a
later pass cannot be asked for by an earlier one. Most refusals that
remain in this chapter are of that kind - the value is knowable and is
not knowable _there_ - and each is recorded in the analysis with the
place it is asked from.

**Type relationships** (ch. 6) are the thinnest layer here, and
deliberately so. A replacement is held to what it replaces, or to what
is written after `constrainedby`, by its members since 29 December: a
class that extends the one wanted is taken at once, and another has to
declare what it declares (6.4), take a function's inputs by the same
names in the same order (6.6), and hold a package's classes. Outside a
redeclaration nothing is compared that way, and the distinction between
a type and the class that names it is not made. What that costs
the standard library is not measured. What it costs a model of one's own
is item 26 of the list below. One part of it was a wrong number, a
record laid over a record of another class by place, and that goes by
the names of the fields since 29 December.

**Inheritance and redeclaration** (ch. 7) stand at Mostly since 12
November. The three probes it was lowered on are mended, asked again on
29 December (probes m900 `w7a`, `w7b`, `k1`, `k1b`): a replaceable class
in long form takes a `redeclare model C = C2`, 0.1353; a component
redeclared to `model G3 = G(k = 3)` keeps the 3, 0.0498; and a class
extension, `redeclare model extends C(k = 3) end C;`, keeps both its
modifier and the equations it adds. What holds the chapter at Mostly is
item 18 of the list below.

**Statements and algorithms** (ch. 11) hold every form the chapter
names, with the faults of item 22 of the list below. `if`, `for`, `while`, `when`, `break`,
`return`, `assert` and `terminate` are all worked, in functions and in
algorithm sections alike, and an algorithm section settles the
variables it assigns the way an equation section settles the ones it
names. Eighty-eight tests in `tests/flattening/algorithms.rs` hold
that behaviour. What is missing besides is the
other direction: an algorithm is a list of assignments carried out in
order, and where the specification allows a tool to treat a tick as
something to be solved rather than executed - an implicit method on a
clocked partition being the case that arises - this compiler refuses by
name instead. That refusal is the wall ch. 11 stands behind, and it is
named where it is met rather than left for the run to discover.

**Packages** (ch. 13) hold classes and constants and nothing else - a
parameter or a variable in one is refused, since a package has no
instance to own a value. The imports are all four forms (`import A.B;`,
`import C = A.B;`, `import A.B.*;`, `import A.{C, D};`), a wildcard
reaching a package's constants as well as its classes but outranked by
a component of the model with the same name; `extends` merges a base
package's constants into the derived one, later declarations winning;
and `encapsulated` is a wall a class named simply inside a package does
not reach past, so it must be imported or built in - the overloads under a
quoted operator symbol excepted, since they exist to serve their
record and still see it
(`an_encapsulated_package_does_not_see_out_of_itself`). The wall
stands for classes only: `walk_out` in
`crates/oxidelica-parser/src/flatten/lookup.rs` stops there, while
constants are found by a second road, `enclosing_constant_at` in
`crates/oxidelica-parser/src/flatten/constants.rs`, which walks out
through every enclosing package and asks nothing about the wall. So a
constant of the enclosing package is still read by its simple name
inside an encapsulated one, in an equation and in a function body
alike, where 13.2.1.1 asks for a refusal. That is why the chapter is
not Full.

Lookup asks a loop's own variable first, then what the class declares or
inherits, and only then its imports and the packages around it (5.3.1).
That order holds in equations, bindings, algorithms and the bodies of
functions alike, for a constant of an enclosing package and for all four
forms of import
(`a_name_of_the_function_is_read_over_a_constant_outside`,
`a_name_of_the_model_is_read_over_a_constant_outside`,
`an_inherited_name_is_read_over_a_constant_outside`,
`a_value_handed_down_keeps_the_name_of_the_model_that_wrote_it`). One
form of the fault is left, and it is wrong without a word: a name with a
path. Beside a package `d` holding `constant Real k = 7;`, or a constant
record `d` of the enclosing package, a component `R d(k = 3)` of the
model reads `2*d.k` as 14 where 6 is right (probes m898 `DotVar`,
`DotPkg`, `DotEq`, `DotInput`).

**Unit expressions** (ch. 19) are at Mostly, on item 16 of the list
below: a unit the reader cannot read is accepted in silence,
`debye` is among those, and the unitful literals of 19.2 (`5'cm'`) are
refused by the parser. What is read follows the grammar: the SI base
and derived units with every prefix, six of the seven non-SI units the
chapter asks for (`min`, `h`, `d`, `l`/`L`, `eV`, `deg`) and `bar`
beside them, a single division with
a parenthesised compound denominator, and rational exponents written
`m(1/2)`, which the dimensions are kept as fractions to hold exactly -
so `sqrt` of a length is `m(1/2)` and squaring it gives the length
back. The one thing dropped is the scale factor, on purpose: `g` and
`kg` are the same dimension and `displayUnit` does nothing, which is
exactly right for checking consistency and says nothing about a value.

**Strings** are worked out at the end of flattening and take no part
in a run: the arrays a step works on hold numbers. A `String` constant
or parameter may be built from literals, from another string and from
`String(number)`, joined with `+` and compared with `==` and `<>` -
which is how a model names a medium or a mode and reads it in an `if`.
A comparison becomes the Boolean it comes to and the declaration
disappears. What is missing: a `String` that only a run could produce
(`String(x)` of a variable), string variables in results, and most of
the string functions of ch. 12 - `length`, `substring`, `compare` and
`skipWhiteSpace` are answered (`the_string_bodies_written_outside_are_answered_here`).
An `assert` message built by joining keeps the parts that are text
and writes `?` for a number only the run knows
(`a_check_inside_a_branch_holds_only_while_the_branch_does`).

**Operators and expressions** (ch. 3): the precedence and the
non-associativity of `^` and of the relations are as written, every
relational operator orders strings the way `strcmp` does, and two
Reals may not be compared for equality - the specification forbids it,
and a run gives no reason to expect a stepped quantity to land on a
value exactly. `terminal()` is true at the stop time of a run that finished, and a
`when` watching it fires there on every solver - a run the model
stopped itself never reaches it, which is the difference between an
analysis that ended and one that succeeded.
`getInstanceName()` answers with the simulated model's name and the
path of the instance that asked, settled before the run like every
other string. `spatialDistribution()` carries a profile along a coordinate rather
than holding a value for a time: what enters at one end leaves at the
other once the coordinate has moved by one, in either direction and
across a reversal, from whatever profile the model started with. It is
not exact between output points: what leaves depends on the output
grid, so a coarse interval gives a coarse answer (the probes at the
end of this map). Its arguments but
the two inflows are checked before the run.

Zero is the one number that fits a unit of any kind: a rate of change
may be nothing, and nothing has no dimension of its own. Everything
else is dimensionless until a declaration says otherwise.

`cardinality(c)` answers how many `connect` equations name a port,
which is settled while the connections are still in hand. The
specification deprecates it and says it will be removed in a coming
release, so a model is better off without it - but while it is defined
it is answered, including in the assertion it is nearly always asked
inside and in the `if` that decides whether an equation exists at all.
That last one is a question about the model as a whole asked while the
model is being built, so the first pass is kept for its connections
alone and everything is built again with the counts in hand - the same
two passes `Connections.isRoot` already needed.

Two forms the grammar gives a primary are refused as syntax errors: a
parenthesised expression followed by subscripts or by a member,
`(g(3))[1]` and `(f(3)).a`, and with them a subscript on an array
written in place, `{1, 2, 3}[2]`, which the grammar reaches only through
the parentheses. A call subscripted directly, `pair(2)[2]`, is read
(`a_call_may_be_subscripted_where_it_is_written`).

Chapter 3 is complete but for one wrong answer: `semiLinear` with
slopes that are names reads their difference at zero flow, where it
is zero, from a rewrite that supplies a stream's missing equation there
(the sixth entry of the probes at the end of this map).

**Arrays** (ch. 10): literals, ranges, slicing with `end`,
comprehensions, elementwise operators and the matrix algebra
(`transpose`, `identity`, `diagonal`, `cross`, `outerProduct`,
`symmetric`, `skew`, `cat` and `[ , ; ]`), the reductions and the
constructors. A dimension may be a number, a type - `Real x[Boolean]`
has two elements indexed off `false`, `Real x[E]` one per enumeration
literal - or a `:` that reads its length from the value the component
is given. It is not complete: a power of a matrix, a constructor with
several iterators and a binding of the wrong shape answer wrongly
without a word, which is item 19 of the list below.

A subscript the compiler cannot settle is read at the run instead, by
asking which place the index names: this is how the logic tables read
`NotTable[x]` off a signal. An index outside the array gives no number
at all rather than the nearest element - a `NaN` that is written to the
results, the run carrying on and ending as a success, rather than a
refusal naming the subscript. Two things are missing. Such a
subscript may be read but not assigned, so `v[k] = 9` with a `k` only
the run knows is refused, where the specification allows it. And an
index that is a `Boolean` _variable_ is refused for want of its
declared type at the point the subscript is worked out, though a
Boolean _expression_ - `x[a > b]` - is read correctly; the dimension
`Real x[Boolean]` itself is built either way.

**Functions** (ch. 12): a function may be handed to another as an
argument, `solve(function f(a = 2), 0, 1)`, which is how the standard
library asks for a root; the receiver is specialized into a copy that
calls the target directly rather than carrying a function value
(`a_function_may_be_handed_over_with_its_inputs_filled_in`). Since 1
January it is handed over by its bare name as well, `solve(f, 0, 1)`
(`a_function_is_handed_over_by_its_name`). A body written
outside Modelica is answered where this compiler has an answer of its
own - the strings, the tables, the generators, the files, and of
LAPACK `dgesv`, `dgelsy`, `dgesvd`, `dgetrf`, `dgetri`, `dgglse` and
the eigenvalues of `dhseqr` - and refused by name where it has none; [EXTERNAL.md](EXTERNAL.md) says
which and why. A function is inlined symbolically
wherever it can be, which is what lets the compiler differentiate
through one and fold it away where the arguments are known — and a
skipped tuple slot still costs the work of computing that output's
expression.

Where inlining cannot reach, the call is left standing and the run
walks the body for itself. Three things cannot be inlined: a function
that leads back to itself, directly or through others, which has no
bottom to unroll to; a `while` whose trip count the model decides
rather than the compiler; and a body that leaves by a `break` or a
`return` on a condition only the run settles, since which statements
run is what the leaving decides. So recursion and a data-dependent
loop both run, and `5!` written with an `if` statement comes out at
a hundred and twenty. Written as an `if` expression,
`r := if n <= 1 then 1 else n * f(n - 1)`, it is refused as calling
itself 64 deep: the walk works out both branches of an expression
before choosing, so the recursion has no bottom.

A walked body carries arrays, and records written out as their
members at the boundary. It may answer with more than one output, laid
end to end, where the targets are filled inside a `when`
(`a_walked_answer_of_a_number_and_an_array_fills_both_targets`), and
with an array as long as an input says
(`a_local_array_as_long_as_an_input_says_is_walked_to_its_value`).
What it may not do is answer with an array whose length the compiler
cannot see, or hold a `String` - a `when` has no meaning there either,
since there is no event inside a call. A walk that will not end is
stopped and named - 64 calls deep
(`a_body_nothing_could_inline_is_walked_by_the_run`), or ten million
rounds of one loop. And a walked body is opaque to everything the
symbolic layer does: it cannot be differentiated except through a
`derivative` annotation, and it is not folded where its arguments are
known.

A record is built by naming its fields or by giving them in order, and
a field left out takes the value its own declaration gives it; a
record that declares a `'constructor'` is built by that instead. A
handle to something outside Modelica - a table's data - is built the
same way, by name or in order. One shape is refused that should not
be: a variable record, not a parameter, whose fields have defaults and
which is bound by its constructor, `R r1 = R(b = 5)`, is refused as
unbalanced, the field's default and the binding both written as
equations. The same record bound as a parameter, or modified as
`R r1(b = 5)`, or with no defaults, comes out right.

A body reads its own locals before they leave it: `Integer m = size(x,
1)` is written in terms of an input, and left to be read later it
would carry the input's name out of the body, where the name means
nothing. One that comes to a number is stored as one, so an `if`
written on it is one arithmetic can decide; one that is an array keeps
its name, since an element is read off a name rather than off a list
written in its place.

A run of elements may be named along more than one axis - `oM[1:mBase,
1:mBase] := ...` - and is given that many values, the last subscript
moving fastest. A name bound whole and then written into element by
element is taken apart first.

An answer of more than one dimension is an array of arrays rather than
a flat list, since whoever was handed it reads `den2[i, 2]` and a
second subscript has nowhere to go in a flat one.

A tuple filled by a call - `(r, a, b, ku) = lowPass(cr, c0, c1,
f_cut)` - may stand at the top of a class or inside a branch the
compiler settles, and is read the same way in both.

A `when` written among a model's statements holds an algorithm like
any other - an `if`, a loop, a write to one element, a check - and
running it is what says which names it leaves changed and what each of
them is worth. That is what the standard library's Fourier transform
does: it counts ticks at an event and branches on the count.

Among a model's own statements a `while` is still unrolled where it
stands, so its trip count has to be settled there: only a call can be
left for the run to walk.

A function may say how to differentiate itself:
`annotation(derivative = f_der)` names a function taking what this one
takes and then one derivative for each input that has one - a `Real`,
or a library's alias of one, and neither an `Integer` nor a handle to
something outside - and the call is inlined for its value while keeping
that rule beside it. Differentiation reaches for
the rule instead of taking the body apart, which is what lets a body
the differentiator cannot read — one with `abs` in it — still carry a
model that needs its constraint differentiated or its Jacobian built.
Of the options the specification allows beside it, `zeroDerivative` is
read: `derivative(zeroDerivative = delta) = f_der` says the rule holds
wherever `delta` does not change with time, which is how the fluid
library writes its smoothing functions, and the inputs it names are
carried beside the rule. They are not yet checked to stand still: a
rule taken over an input that moves gives a wrong derivative (the
probes at the end of this map). That is what
lets a body with an `abs` in it carry a model needing its Jacobian
built. `noDerivative = aux` is read too: the rule is handed that input
as it stands and no derivative beside it, since the caller worked it
out from the other arguments - how the water library carries its
property record from one call into the next
(`an_auxiliary_the_caller_worked_out_is_handed_on_without_a_derivative`).
The remaining option, an order, changes what the named function
answers, so an annotation carrying one is read past and not kept
(`a_function_may_say_how_to_differentiate_itself`): the call stands
with no derivative rule of its own rather than a wrong one, and a
derivative asked of it is refused by name. Reading one wrong would give
a wrong derivative and nothing downstream could catch it.
`InlineAfterIndexReduction` is not read either - inlining here happens
before reduction or not at all, so honouring it would want a second
inlining pass that does not exist.
`annotation(inverse(x = f_inv(y)))` is read
and checked — the function has to exist, the input has to be one this
one takes, the arguments have to be things it has to hand — and then
set aside: the nonlinear corrector already solves `f(x) = u` for `x`,
so an inverse would save work rather than make anything possible.

**Stream connectors** (ch. 15) are at Mostly, on item 15 of the list
below, whose defect is mended: a component behind a port of its own
enclosing class now hears what stands outside that port. Raising the
status is a separate judgement. What is there: `stream` variables - one
`flow` beside them, as the chapter requires - `inStream` and
`actualStream`, unconnected ports, pairwise sets and junctions of any
size. A junction weighs each port by what it pushes into the node,
with a regularising floor of 1e-10 on both halves of the fraction,
which is what `positiveMax` is for: a port pushing nothing has a say of
1e-10 and no more, and a node where nothing flows mixes to the plain
average of the others. Which way a port pushes depends on the side of
its class it sits on: a port of the class the connection is written in
has its flow entering the node where a component's port has it
leaving, the sign convention of 9.1.2. The one thing dropped is
regularisation scaled by `nominal`, which follows the shallow typing
above - `nominal` is parsed and ignored everywhere.

**Overloaded operators** (ch. 14) are at Mostly, on item 14 of the list
below: overloads are not matched by the types of their arguments, and
the record a nested expression belongs to can be misread, both wrong
numbers. A matrix of records times a vector or a matrix is refused.
`'and'`, `'or'` and `'not'` are not dispatched. The rest
is there: an `operator record`
may declare `'+'`, `'-'`, `'*'`, `'/'`, `'^'`, the six relational
operators, `'constructor'`, `'0'` and `'String'`, each either as one
function or as a package of them told apart by how many arguments they
take. A constructor is consulted before the default field-order one; a
comparison of records dispatches and returns a Boolean; `String(a)` is
what the record's own `'String'` makes of it; and `sum` over an array
of records adds them with `'+'` starting from `'0'`, or from the first
element where no `'0'` is declared. An operator function may build its
record output field by field. A variable declared with a record value -
`Complex vs[m] = plug.pin.v` - says that value of its fields, since
there is no name in the flat model for a record itself. A parameter
may not become an equation, so its value is handed down as one
modifier per field instead; a field the record declares `final` is not
one a value may hand down, and a value that will not come apart is
left where it was written. An operator written for one record and
handed a whole array of them works on each in turn - `v1 - v2` of two
`Complex[3]` is three subtractions - which is the same vectorization
an ordinary function gets, and it reaches functions taking records
too: `abs(v)` of a `Complex[m]` is `m` calls. The record a value belongs to is still
worked out from the expression rather than from a type of its own, so
an operator whose result is a different record than its operands is
misread where that result is an operand in its turn.

**Synchronous elements** (ch. 16) have all four constructors and all
the conversions. A clock is `Clock(interval)`, the exact fraction
`Clock(counter, resolution)`, the event clock `Clock(condition,
startInterval)`, or one of those carrying a solver method. Which
equations belong to a clock is inferred and spreads from a sampled
value to whatever reads it; `sample`, `hold`, `previous`, `interval`
and `firstTick` say what they say, and what cannot be on a clock must
ask for the held value by name. Where the inference cannot decide -
two clocks reaching one variable, a factor with nothing to settle it -
it refuses and names what it could not decide, rather than picking one
and carrying on.

A clock constructed inside the call, `ud = sample(u, Clock(0.1))`, was
refused until 29 December as if the event form `sample(start, interval)`
had been read. It is given a name before the model is split into
partitions, and one form written twice is one clock
(`a_sample_may_construct_its_own_clock`). The library writes it once, in
`ModelicaReference` (`dc.yd=sample(plant.y, Clock(3))`). What holds the
chapter at Mostly is item 24 of the list below.

A derived clock is kept as its root plus two exact fractions — the rate
and the shift — so `subSample`, `superSample`, `shiftSample` and
`backSample` are arithmetic on the fractions rather than on seconds,
and a round trip lands back on the clock it started from instead of a
rounding away from it. Clocks said as `Clock(counter, resolution)` stand
on one base clock however many constructors wrote them, and are the same
clock where the reduced fractions of a second agree, for the interval and
for the first tick. A period in seconds, `Clock(0.1)`, keeps a base of
its own, and so does `Clock(2)`: by then a whole number of seconds is
not told apart from a Real one. `noClock` reads a clocked value without
inferring its clock. Partitions are ordered by what they read, so two
clocks ticking at the same instant compute in an order where each has
what it needs; a pair that needs each other within one tick is refused,
as is a value written on two clocks at once.

An event clock's `interval` is measured — the time now less the time at
the tick before — and its first tick answers with the start interval
the constructor was given. It may be sub-sampled, which counts rising
edges; the other three conversions ask where a tick falls between two
others, which 16.5 forbids on an event clock and which nothing could
answer anyway.

`Clock(c, solverMethod)` steps a `der` across the ticks with the
tableau of the named method: `ExplicitEuler`, `ExplicitMidPoint2` and
`ExplicitRungeKutta4` are worked, and an event clock takes the
one-stage method only, the others needing a step known before it is
taken. `ImplicitEuler`, `ImplicitTrapezoid` and `External` are refused
by name — an implicit method makes every tick an equation to solve
where a tick here is a list of assignments, which is the wall ch. 11
stands behind. The specification asks a tool to spell the methods it
works the way it spells them, not to work them all.

A clock or a factor may be left unsaid. An equation is on one clock, so
where it names a clock that knows its rate beside one that does not,
the second takes the first: `Clock()` and `Clock(0, resolution)` become
the clock they meet, and a `subSample` or `superSample` with no factor —
or with the zero that means the same — finds it from the two rates. The
factor is worked back out and checked rather than divided out and
trusted, so a ratio that merely rounds to a whole number is refused,
with the factor it would have taken named. `Clock(0, resolution)` keeps
the denominator it was given, so what turns up for it has to be a whole
number of those. Nothing left to work a clock out from is refused too:
an unsettled clock would have nothing lifted onto it, and the equations
meant to tick would quietly stay continuous.

A clock also travels back across a conversion whose factor is written:
in `y = superSample(u, 5)` with `y` on a clock, a `u` fed by a bare
`sample(s)` ticks once for five of `y`.

A bare `sample(u)` that no clock reaches is refused by the name it
defines. Three forms were probed on 27 December, each beside a value on
`Clock(2, 10)` or `Clock(1, 10)`: `u = sample(time)` read by nothing on a
clock, `u` under `superSample(u)` with no factor, and `u` under
`shiftSample(u, 1, 2)` where the clock behind would first tick before the
start. Before, `u` stayed continuous in each and changed between ticks.

The refusal is narrower than the specification. A `superSample(u)` with
no factor leaves a tool free to choose one, and here it is refused
rather than solved. Nor does a clock travel between two names that meet
only inside a `hold`: in `out = hold(u + b)` with `b` on a clock, a `u`
fed by a bare `sample(time)` is refused. A model with no clock at all is
refused too, though as an unknown function `sample`.

Apart from that chapter 16 computes what it says. One form is refused: the
constructors by argument name -
`Clock(condition = c, startInterval = 0.1)`,
`Clock(intervalCounter = 3, resolution = 10)`,
`Clock(c = k, solverMethod = "ExplicitEuler")` - since only `interval`
and `resolution` are known by name; every one of them works written by
position. Probed on 16 October with a count of ticks and an interval
worked by hand for each form, and those held.

**State machines** (ch. 17) are built on the clock: states are block
instances, `initialState` and `transition` declare the graph, and
`activeState`, `ticksInState` and `timeInState` answer from the
machine's own bookkeeping — `timeInState` counting periods, so a
machine on an event clock is refused it and keeps `ticksInState`. A
state's equations count only while it is in force, the rest hold what
they had, and an arrival puts a state's variables back to their start
values as `reset = true` asks.
A transition is judged on this tick's condition, and an immediate one
is taken on that tick, as 17.3.4 says; `immediate = false` keeps the
answer for a tick and is taken on what it kept. What 17.3.4 also says,
and this compiler does not do, is run the equations of the state that
is active on the tick it becomes so - which is the first of the four
defects below. `reset` belongs to
the arrow rather than to the state it arrives
at, so a state reached by two arrows starts over by the one that asked
and carries on by the one that did not. Two arrows out of one state
saying the same thing about which goes first are refused, as the
chapter requires.

The chapter is Partial, on Roman's word of 16 October, for four defects
found by probes on that day (models parked with the m439 notes, a test
for the first written and failing):

1. A state's equations do not run on the tick it becomes active, the
   first tick of the initial state included, and `ticksInState()`
   answers zero there where 17.1 counts one. 17.1's own example - `A1`
   entered at 10 ms, left on `ticksInState() >= 5` by a delayed arrow -
   is active here from 10 through 15 ms where the chapter says 10
   through 14.
2. The same defect seen from inside the state: a counter
   `n = previous(n) + 1` with `start = 0` reads 0 on the tick its state
   is entered, where 17.3.7's equivalent model, which writes
   `i_previous = if activeReset then 0 else previous(i)`, gives 1, and
   where the same counter outside any machine reads 1 on its first
   tick. Every state value is a tick behind what the chapter computes.
3. Two machines in one class are refused: a second `initialState` is
   "one initial state too many"
   (`crates/oxidelica-parser/src/parser/classes.rs`), so 17.3.7's own
   example, two parallel machines side by side in `State1`, does not
   read. Machines in separate components do run.
4. A state may not be empty: 17.1's own `block State end State;` is
   refused as "not a component with anything in it".

The first two have one layer, by reading: on the tick of arrival
`crates/oxidelica-parser/src/flatten/machines.rs` replaces a reset
state's equation with the start value instead of running it on the
start in place of `previous`, and writes the tick counter as zero
there.

The tests that hold `reset`, `immediate` and the hierarchy were
written against this compiler's counts, so a repair of the first
defect has to read them again against 17.3.4 rather than trust them.
The nesting, `synchronize` and the merging of definitions below are
what works, judged on this compiler's own tick.

A model may hold several machines, each in a class of its own, and a
state of one machine may hold others:
the arrows say which, since a machine is a set of states joined by
arrows and nothing joins one machine to another. A machine whose states
all live under one state of another is inside it, and runs only while
that state is in force — nowhere at all before its first arrival,
starting over where the arrow that reached it asked, and keeping where
it got to after the state is left. That is 17.3.3's `active` input, and
it is the whole of what makes a machine hierarchical. `synchronize`
follows from it: the arrow waits until every machine inside the state
it leaves has reached one no arrow leaves, and asks about the tick
before — asking about this one would be asking the machine inside about
an answer that waits on the machine outside, which waits on it.

A variable declared outside the states and written by several of them
is one definition of it (17.3.5): whichever state is in force has its
say, and where none does the variable keeps what it held - which is
what `last()` says there and what the value from the tick before says
here. Writing it both inside a state and outside every state is
refused, since a variable has one definition. Every equation carries
the instance it was written inside, which is what tells one state's say
from another's when what they define lives outside them both.

**Annotations** (ch. 18) are read rather than stepped over. An
annotation is a tree of `name = value` where a value is an expression -
a number, a string, a list, a call with named arguments - which is what
the expression parser already reads, so that is what is kept: the
drawing of an `Icon`, a `Documentation`, a `Dialog` group, a `version`.
They travel with the class and with the declaration, and `class_info`
hands the class's out to whatever draws it. What the parser cannot read
is stepped over rather than refused, and the rest of the annotation is
still read - an annotation says things to tools, and one a tool does
not understand must not stop it.

Everything the chapter calls an error is one. `mustBeConnected` refuses
a port nothing connects to and `mayOnlyConnectOnce` a port named twice,
each with the message its declaration wrote. `Evaluate = true` is a
proposal and not a demand - the chapter's word is `proposes`, beside
`Inline` and `smoothOrder` - so a parameter whose value the compiler
can settle takes the proposal and is evaluated, and one it cannot is
carried into the run with a note saying which binding defeated it,
which declines the offer. An offer declined is no broken law, where
refusing the model would be a wall built out of an annotation.
`fixed` may be any Boolean expression, as the language allows and as
the fluid valves use - `Av(fixed = CvData == CvTypes.Av)` - and the
expression is carried to where the enumeration is known rather than
being dropped or read as `false`. `experiment` says
where a run begins, how long it is and how often it writes - a
`StartTime` other than zero is the time the run starts at, which is
how the flux tubes sweep a coil from `-4` millimetres with `time`
standing for the position rather than for a clock - and `HideResult` leaves a
variable out of the results while changing nothing else about it -
which the chapter leaves to the tool and this one does.

What is left is not the language's half but the tool's, and it is one
thing said three ways: the chapter requires a tool to draw `Icon`,
`Diagram` and `Placement`, to build a dialog from `Dialog`, `choices`
and `connectorSizing`, and to enforce `Protection`. All three are read
and carried and reachable - `class_info` hands a class's annotations to
whatever draws it - and none is acted on, because what would act on
them is the editor rather than the compiler. The editor draws symbols
written by hand today. `uses` and `conversion` are the same shape:
there is nothing to convert between until libraries are loaded by
version. `Inline`, `LateInline`, `smoothOrder`, `singleInstance` and
`TestCase` the chapter leaves to the tool, and this one does not act on
them.

**The standard library** is the measure this map is checked against:
every one of the Modelica Standard Library's 2671 files parses, and of
its 1020 example models 953 flatten and 774 run. Of the 891 written to
be run - marked by an `experiment` annotation or the Example icon - 836
flatten and 731 run. Those are the numbers CI's library job printed
on 16 October (run 38837611219); [MSL.md](MSL.md) keeps them current.
What stands in the way of the rest is measured rather than guessed -
`oxidelica library check` ranks the reasons - and the list is in
MSL.md: the wall has moved from flattening to running, and the
families at it are structurally singular systems, algebraic loops,
unbalanced models and parameters with no value.

**Structure**: an `expandable connector` takes each member's
type from the other side of the connection that names it, so a member
connected only to another bus member has nowhere to get one, and
`each`-style array members of a bus are not supported. A member the bus
does not declare is also refused when what connects to it is a short
connector, `connector RealOutput = output Real` as the standard library
writes its signals: `connect(s.y, b.sig); connect(b.sig, k.u)` on an
empty bus is "unknown variable `b.sig`", on the bus itself, through a
joined sub-bus and across two components alike. Declared in the bus,
`expandable connector Bus Real sig; end Bus;`, or carried by a connector
with a field inside it, the same wiring runs; the library's own
`ControlBus` declares its members, which is why `BusUsage` runs. The
layer, by reading: `expand_buses` in
`crates/oxidelica-parser/src/flatten/connections.rs` mints a member by
instantiating the other side's class under the prefix `b.sig.`, which
makes `b.sig.y` of a connector with a field and nothing at all of a
short one, whose value is the connector itself. Every bus of the
standard library declares the members it carries, so no library model
meets this; a model of one's own that leaves the bus empty, as 9.1.3
allows, does. A library may be a directory tree, but
a file's place in it comes from its `within` clause rather than from
where the file sits, so a tree without `within` headers is read as
though it were flat.

A call whose body is written outside Modelica and which answers with
nothing is read and dropped: `Streams.print(...)` writes a line on a
terminal, there is none here, and no value goes missing. One that does
answer is answered where this compiler has an answer of its own, and
refused by name where it has none - never quietly given a number that
came from nowhere.

**Semantics**: `StateSelect` is the language's own enumeration, and
index reduction reads it where the weights it measures leave a choice
open: a tie goes against `never` first and `prefer` last
(`a_tie_between_positions_keeps_the_one_the_model_prefers`), and an
`always` stands aside from demotion wherever another candidate is
constrained (`a_state_the_model_says_is_always_one_is_not_demoted_while_another_can_be`).
It is not a demand the compiler enforces: where only the `always`
candidate is determined at all, it is demoted rather than leaving a
block nothing can solve, and the weights come before the attribute.
`der()` of a plain variable, or of an expression linear in its moving
names (`der(k*x + 3)`), though the equation holding one need not state
it: `der(x) + der(y) = 1` says
something about two derivatives at once and neither can be got out of
it, so each is solved for like any other unknown, which is what a DAE
is. A condition of a
run-time `if` equation must be readable from the parameters, the
states and plain `name = expr` definitions at the instant the mode is
settled — a condition that only an algebraic loop could produce falls
back to the `else`. A `when` may stand among the statements of
a model's algorithm section, but only at the top of one - inside it
may hold an algorithm of its own. `homotopy` takes the real problem and goes
straight at it, which the specification permits and which means no
continuation is run. The operators with declared argument names -
`homotopy`, `smooth`, `delay`, `semiLinear`, the clocked
conversions and `spatialDistribution` among them - take their arguments
by name as well as by position, and a name none of them declares, or one
given twice, is refused by that name. `Clock` knows two of its names,
`interval` and `resolution` (`crates/oxidelica-parser/src/flatten/names.rs`);
`intervalCounter`, `condition`, `startInterval`, `c` and
`solverMethod`, which 16.3 also names, are refused, so those clocks
must be written by position. `Connections.root`, `potentialRoot`, `branch`,
`isRoot` and `rooted` decide the roots of an overconstrained graph and
refuse one with no root or with two. `rooted(a)` answers by depth in
the spanning tree - whether `a` is the end of its branch nearer the
root - and not by whether `a` is itself a root, which are different
answers wherever a branch is longer than one edge. A connection that
closes a loop owes the record's `equalityConstraint(r1, r2)` and gets
it, so an overdetermined connector is balanced by the residue its own
function writes rather than by the equality a tree connection takes.
`delay(u, T)` keeps what `u` was at each output point and reads
between them in a straight line, so the shift is as exact as
`Interval` is fine and the step is never longer than the delay; `T`
must be known before the run - one that moves, `delay(u, T, Tmax)` with
`T = 0.1 + 0.1*time`, is refused, though as "unknown variable `T`"
rather than by the rule it breaks - and a continuation after a
re-compilation starts its memory over, which a run-time `if` changing
mode causes: the delay then reads the present value for one delay's
length (the tenth wrong answer of the probes below). Subtype
compatibility (ch. 6) is approximated by the `extends` chain for
`constrainedby`, though a connection set matches its connectors by
shape — same member names, same `flow` and `stream` prefixes — rather
than by class name.

## What this map says that no test holds

Each statement above was checked on 16 October against the 1141 tests
of the tree, by searching test bodies for the construct and reading
the test that came up. Most hold. These are the places where the map
says something and nothing in the test suite would turn red if it
stopped being true, each with its chapter. Each was then put to the
binary with a small model, and what came back is said beside it; the
models are kept outside the repository with the shift's notes. A probe
is not a test, so every one of these is still owed one.

Eleven came back as wrong answers, with no refusal, and are first,
with those that later shifts found after them. Items 4 to 11 were found by putting the chapters to the binary as well, and
moved chapters 3 and 13 to Mostly and chapter 17 to Partial:

1. Ch. 12: `zeroDerivative` is taken where the input it names moves.
   `f(x, d) = (1 + d)*x` with a body only the run can walk, a rule
   `f_der = (1 + d)*x_der` under `derivative(zeroDerivative = d)`, and
   `f(x, d) = 2 + time` with `d = 1 + time` makes `x` one and its rate
   zero; the run answers a rate of 0.5 falling to 0.33. With `d` a
   parameter, and with the annotation taken away, it answers correctly.
   The layer, by reading: the one use of the held inputs, in
   `crates/oxidelica-parser/src/flatten/inlining.rs`, removes their
   seeds so the rule's arity fits, and nothing asks whether they move.
   The sentence above saying the rule "is taken only where they stand
   still" is therefore not what the compiler does, and is corrected.
2. Ch. 3: `spatialDistribution` is not exact between output points. A
   profile fed `time^2` and moved at unit speed gives `(t - 1)^2` at the
   far end; the run answers 1.12 at `t = 2` on an interval of 0.7 and
   1.00 on an interval of 0.1, so the answer depends on the output
   grid. Corrected above.
3. Ch. 8: a run-time `if` whose condition an algebraic loop settles
   runs its `else` until the first output point. With `x + y = 3`,
   `x - y = 1` and `if x > 1.5 then der(z) = 1 else der(z) = -1`, `z`
   falls for one output interval and then climbs, so `z(1)` is 0 on an
   interval of 0.5 where it should be 1. The sentence above says the
   condition "falls back to the `else`", which is true and is the
   defect: a silent branch is a wrong number, and a refusal is owed.
   The layer, by reading: `settle_modes` in
   `crates/oxidelica-sim/src/compile.rs` follows only equations of the
   form `name = expr` over the start values, so a loop's unknown keeps
   its start of zero when its condition is asked.
4. Ch. 17: a state entered on a tick does not run its equations on
   that tick, and `ticksInState()` answers zero there. 17.1's own
   example is active from 10 ms through 15 where it should stop at 14.
   The layer is in `crates/oxidelica-parser/src/flatten/machines.rs`,
   named in the chapter's own passage above.
5. Ch. 13: the `encapsulated` wall stops classes and not constants: a
   constant of the enclosing package is read inside the wall, `y = 3`
   where a refusal is owed. The two lookup roads are named in the
   chapter's passage above.
6. Ch. 3: `semiLinear(m, a, b)` with slopes that are names - a
   parameter or a variable, not a literal - reads `a - b` at zero flow
   where it is zero. The rewrite that supplies a stream's missing
   equation at zero flow (`semilinear_at_zero` in
   `crates/oxidelica-parser/src/flatten/mod.rs`) guards against exactly
   this with a test for plain names, and a parameter is a plain name
   too. A flow held at zero integrates the error: with `a = 2`, `b = 5`
   and `m = 0` until `t = 0.5`, an integral of `y` ends at -1.25 where
   0.25 is owed. Chapter 3 moved from Full to Mostly on this.
7. Ch. 8: a relation on a smooth signal that is not a state stops
   turning after its first switch or two, on the adaptive solvers,
   whenever the model has a continuous state. A Boolean
   `b = sin(20*time) > 0.5` beside `der(x) = 1` turns true at 0.026 and
   stays true to the end, where it should be false again at 0.131 and
   turn three more times; anything read through `b` is wrong for the
   rest of the run. A `when` on the same condition fires once where it
   rises four times, and `cos(20*time) < -0.5` fires never where it
   falls three times. Without the state, or on `rk4`, every crossing is
   found; a condition that is itself a state - a bouncing ball - is
   found too. The same relation written inline,
   `z = if sin(20*time) > 0.5 then 1 else 0`, turns every time but only
   at output points, with no event at the crossing. The step taken
   again short of a crossing (`0bf1b70`, 14 October) took the Boolean
   from three turns of seven to one; the commit before it already lost
   four, and the `cos` case is older still. The indicators are compared
   at the two ends of a step only, and a smooth state lets the step grow
   past half the signal's period, so two crossings inside one step
   cancel; a state that forces short steps finds all seven. It reaches
   the standard library's own blocks: `Sources.Sine` into
   `Logical.GreaterThreshold(threshold = 0.5)` through `BooleanToReal`
   into `Continuous.Integrator` ends at 0.974 on `dopri45` and 0.136 on
   `bdf` where 0.346 is owed, and `rk4` gives 0.340; through
   `Logical.Hysteresis(uLow = -0.5, uHigh = 0.5)` the same integral is
   0.974 on `dopri45` where 0.503 is owed. A `BooleanPulse`, whose
   switches are time events known in advance, integrates exactly. A
   run-time `if`
   equation on the same relation - the ideal switch of chapter 8 -
   sees every turn but takes each at the next output point, 0.140 for a
   crossing at 0.131 on an interval of 0.01. Chapter 8
   stays at Mostly, where it already stood. Since m440 `dopri45` reads
   the indicators at the stages inside a step as well, and finds every
   crossing of the cases above: four rises of four, seven of seven for
   `sin(10*time)` over four seconds, three falls of three for the `cos`
   case, and the two library chains at 0.3455 and 0.5026 (tests in
   `crates/oxidelica-sim/tests/simulation/events.rs`). `bdf` is
   untouched and still loses them - two rises of four, 0.136 for the
   `GreaterThreshold` chain - and so is the run-time `if` that takes a
   turn at the next output point; both stand as written here.
8. Ch. 3: a parameter or a constant bound to `time` -
   `parameter Real m = 2*time`, `constant Real m = 2*time`,
   `parameter Real m = sin(time)` - is accepted and holds its value at
   the start time for
   the whole run, where 3.8 says a binding may be no more variable than
   the name it binds and a refusal is owed. A constant given the
   `size` of a variable or a parameter is refused since 1 January
   (3.8.3, `a_constant_is_not_given_the_size_of_a_variable`). One bound
   to a plain
   variable is refused, naming it. Parameters are settled with the
   evaluator's time at the start (`crates/oxidelica-sim/src/code.rs`),
   and the type check reads `time` as a `Real` with no variability.
   Mended for a parameter on 31 December: what its declaration gives it
   is refused by its name where it reads `time`, in a record and through
   a modifier too (`a_parameter_is_not_given_the_time`). A `start`
   that reads `time` is refused the same way, and so are `min`, `max` and
   `nominal` (`an_attribute_is_not_given_the_time`), and a constant given
   a parameter (`a_constant_is_given_no_parameter`). A constant given
   `size(v, 1)`, where a parameter says how long `v` is, still runs.
   Chapter 3 is already at Mostly.
9. Ch. 8: a parameter left free by `fixed = false` and settled by an
   initial equation that reads a state is solved and then not used
   except as an alias. With `initial equation p = 2 * x`, a variable
   `q = p` reads 2, while `y = p * x` reads 0 and `der(x) = -p * x`
   leaves `x` at 1 where `exp(-2)` is owed. Settled by `p = 2`, with no
   state in the equation, it is right, and so it is from a state when
   the parameter declares a nonzero `start` of its own. The rule that
   drops a term scaled by a parameter of exactly zero - there so that
   `L * der(i) = v` with `L = 0` means a short - reads a free
   parameter's default start of zero as its value before the initial
   solve has given it one, and quenches every product it is in;
   `OXIDELICA_NO_ZERO_DER` gives `exp(-2)` exactly. The library's one running example
   with such a parameter, `HeatTransfer.Examples.TwoMasses`, settles
   `T_final_K` at 323.15 as it should and reads it nowhere, which is why
   no floor met this.
10. Ch. 8: a `delay` loses its history at a change of mode. A run-time
    `if` equation - an ideal switch - re-compiles the model when its
    condition turns, and the delay starts its memory over there: with
    `y = delay(time, 0.3)` and a switch at 0.5, `y` reads 0.6 from 0.6
    to 0.9 where it is 0.3 to 0.6. Without the switch, or across a
    `reinit`, the delay is right. The map stated the restart as a
    property; it is a wrong answer for every model whose switch sits
    beside a delay. A `spatialDistribution` meets the same change of
    mode and is refused rather than wrong: "unbalanced model: 8
    algebraic equation(s) for 6 unknown(s)", its two boundary equations
    written a second time in the re-compiled model. Without the switch,
    or with one that never turns, it runs.
11. Ch. 8 and 16: the same change of mode costs the sample tick after
    it. A run-time `if` turning at 0.45 beside `when sample(0, 0.1)`,
    or beside a `Clock(0.1)` counter, gives ten ticks over `[0, 1]`
    where there are eleven: the tick at 0.5 is lost. Without the switch
    both count eleven.
12. Ch. 8: of a `when` and its `elsewhen` turning true at one instant,
    the `elsewhen` was taken, where 8.3.5 gives the first branch
    priority (probe m878 `E1`: `y = 2`, `n = 10` where `y = 1`, `n = 1`
    is owed). Mended: the event iteration spent only the edge of the
    branch that fired, so the shadowed one fired on the next round of
    the same event; every edge seen in a round is now spent in it. Test
    `elsewhen_fires_one_branch_when_two_conditions_rise_together`.
    Chapter 8 stays at Mostly.
13. Ch. 10: `matrix` was not known - `vector(matrix({4, 5}))` was
    refused with "unknown function `matrix`" (probe m878 `A2`). Mended:
    `matrix` promotes to two dimensions and refuses by name an argument
    with a dimension past the second longer than one. Tests
    `matrix_promotes_a_vector_to_a_column` and
    `matrix_refuses_a_third_dimension_longer_than_one`. Chapter 10 stays
    at Mostly.

14. Ch. 14: overloads are told apart by the number of arguments and
    then by the alphabet, never by type, where 14.2 and 14.5 match the
    types and refuse two matches. With `mul(P, P)` and `scale(P, Real)`
    under one `'*'`, `a*2` of `a = (2, 3)` is `(4, 0)` where `(4, 6)` is
    owed (probe m893 `ch14_two_by_type`); a record's own `scalarProduct`
    over two arrays is passed over for a sum of products, 26 where the
    function answers 1000 (`ch14_vecvec_own`), and that sum is supplied
    also where no such function is declared and 14.5 asks for a refusal
    (`ch14_vecvec_none`). Two functions with the same inputs are not
    refused as ambiguous (`ch14_ambiguous`), and `P(1, 2)` falls back on
    the fields where the declared constructor takes one argument
    (`ch14_ctor_nomatch`). The record of a nested expression is read
    from its operands: with `Pt - Pt` answering a `Vec`,
    `(p - q)*(p - q)` takes the `'*'` of `Pt` and answers 1000 where
    the same through a named `Vec` answers 25 (`ch14_nested_inline`), and
    where `Pt * Pt` answers a `Real`, `p*q + 1` is refused for want of a
    `'+'` (`ch14_nested_scalar`). `u .* w` over two arrays of records is
    refused as unbalanced (`ch14_elementwise`). Mended: a record beside
    an array of exactly as many records as it has fields was dealt out
    one field to each, and `2*v` of a `Complex v[2] = {(1, 1), (2, 0)}`
    ended in `(0, 0)`. It ends in `(4, 0)` now, as length three always
    had it (`ch14_len2_msl`, `ch14_len3_msl`), and `2*A` of a
    `Complex A[2, 2]` is right too. `A*v` with a matrix of records
    answered `(5, 0)` where `(1, 3)` is owed, and is now refused by name
    at every size (`ch14_matvec`, `ch14_matvec23_msl`). Tests
    `a_record_beside_an_array_as_long_as_its_fields_goes_whole_to_each_call`
    and `a_matrix_of_records_times_a_vector_is_refused_by_name`. Chapter 14 moved from
    Full to Mostly on this.
15. Ch. 15, mended: `inStream` inside a class did not look through the
    class's own port. For one component joined to one outside port 15.2
    gives `inStream(m.h) = inStream(c.h)`; the compiler read `c.h`,
    which the same connection had set to the component's own outflow. A
    tank filling at 2 from a reservoir of enthalpy 5 holds 10 after one
    second, and with a box drawn round it held 0 and now holds 10
    (`ch15_tank_bare`, `ch15_tank_boxed`). With the library's own water
    sources, a sink drawing through such a port reads the enthalpy
    outside, 112340, and not its own 321540 (`ch15_msl_box`).
    `LumpedPipeInitialization` of ModelicaTest stands at the 2000000
    J/kg of its source and not at 1981842. A junction behind a port
    gives 4.33 where it gave 3.0 (`ch15_mix_and_port`), and a box
    reading its own port beside the connection inside it agrees with
    that connection (`ch15_top_port`). The parent's set is read by
    `heard_by` in `crates/oxidelica-parser/src/flatten/connections.rs`,
    one class up at a time. Chapter 15 moved from Full to Mostly on
    this, and stays there until it is judged again.
16. Ch. 19: a unit string outside the grammar, or with a symbol the
    table does not hold, carries no information and says nothing about
    it. `m/s/s`, `m*s`, `m^2`, `Nm` and `foo` are each accepted against
    any unit at all, where 19.1 says a unit string shall match the
    grammar; `debye`, which the chapter requires, is one of the
    unread. The literals of 19.2 are not parsed: `5'cm'` stops at the
    quote. Chapter 19 moved from Full to Mostly on this.
17. Ch. 2: `time` is a reserved word and is accepted as a declared
    name, and every reading of it is the clock. A function with an input
    called `time` is refused since 1 January once its body reads it
    (`ch2_time_input`). `Real`, `Integer`, `Boolean` and `String`
    are accepted as names of components, which 2.3.3 forbids. `'é'` and
    a line break stand in a quoted identifier where only printable ASCII
    may, and `'a\?b'` is a different name from `'a?b'`, where 2.3.1 makes
    them one. `1e999` is infinity, and `1/a` of it a quiet zero.
    Chapter 2 moved from Full to Mostly on this.
18. Ch. 7: a value that reaches an array of components from outside the
    class holding it is heard since 30 December, a list, one for all and
    one with `each` alike: `B b(a(p = {5, 6}))` over an `A a[2](p = {3, 4})`
    left 3 and 4 until then (test
    `a_modifier_from_outside_reaches_an_array_inside`, m904 `ch7_e.py`, 9
    of 9 where it was 2). So is what is written on a package in short
    form, `package P2 = P0(k = 6)`, and two made in one model from one
    package no longer both read the last list
    (`a_short_package_keeps_what_it_was_written_with`, `ch7_p.py`, 17 of
    21 where it was 8). A class a package redeclares whole is what its
    other classes build with, and so is a constant of a package it
    redeclares (`a_package_builds_with_the_class_it_redeclares`,
    `ch7_q.py`, 29 of 29 where it was 12). Since
    31 December `C c(redeclare package Q = P0(k = 3))` gives its 3 and
    not the `k` of `P0`, and so do the values of a `constrainedby` to
    the package put there
    (`a_package_written_short_in_a_redeclaration_keeps_its_values`,
    `a_constraint_gives_its_values_to_the_package_put_there`); which
    package that is must be known before the model is built, or it is
    refused. `package P2 = P0(k = 2*k)` reads its `k` in the class
    around it (`a_short_package_reads_its_values_in_the_class_around_it`),
    and the classes and functions of a replaced package are those of
    the replacement
    (`a_replaced_package_gives_its_classes_and_its_functions`).
    A class written inside a model reads the constants of that model,
    each instance its own (`a_constant_of_a_model_is_read_inside_it`,
    `each_instance_reads_its_own_constants`); a body left to the run is
    refused where two instances differ. Of the same day: a package
    inside an inherited package reads the constants of the heir
    (`an_inherited_package_reads_the_constants_of_its_heir`), a field an
    heir writes on an inherited record constant is laid over it
    (`an_heir_writes_a_field_of_an_inherited_record_constant`), a default
    of a record field is read in the record and not where the record is
    built (`a_default_of_a_field_is_read_in_the_record`), a package that
    redeclares what is not `replaceable` is refused
    (`a_package_redeclares_only_what_is_replaceable`), and so is a base
    that comes by two ways with two values (7.1,
    `a_base_inherited_twice_brings_the_same_both_times`). Still wrong
    without a word: `package S = P0(k = 2*c)` where an heir changed `c`
    reads the old one (m907 `S_probes_q.py`, 5 probes). Refused since
    1 January: a package, a model or a record that declares what it
    inherits over again, without `redeclare` and not in the same words
    (7.1, `a_package_repeats_only_what_is_identical`,
    `a_class_repeats_only_what_is_identical`); word for word the same, the
    two are one. Still accepted there: a function that does so with an
    input of its base (m911 `pr.py`, `d2`), and a declaration beside an
    inherited one whose attribute the `extends` modifies. Refused of the
    same day: a package that redeclares a constant (7.3.3,
    `a_package_redeclares_no_constant`). Refused since
    31 December, each wrong or too lenient without
    a word before: a package or a function that extends what is
    replaceable (7.1.4,
    `a_package_and_a_function_extend_nothing_replaceable`), a value for
    one field of a record that is given whole (7.2.3,
    `a_record_given_whole_is_not_given_in_part`), and a constant further
    out read past a variable of the same name (5.3.1,
    `a_variable_in_between_hides_the_constant_further_out`). The
    attributes of a `redeclare` among modifiers are kept
    (`a_redeclaration_among_modifiers_brings_its_attributes`), and a
    record with `parameter` fields, given whole, gives them values
    (`a_record_given_whole_gives_its_parameters_values`).
    Mended later on 30 December, most of it wrong without a word before:
    what a class is given after `constrainedby` reaches the default and
    every replacement, that of a redeclaration as well as that of a
    declaration (`a_constraint_of_a_short_class_gives_its_values`,
    `a_redeclaration_brings_its_own_constraint`); a class brought in
    from a package by an `import`, a short class or a redeclaration keeps
    the package it was reached through; `redeclare type` is read
    (`a_type_is_redeclared`); and a class a package names in short form
    is replaced for everything else the package holds
    (`a_short_package_of_a_package_is_replaced`). Probes m905 `ch7_a.py`
    to `ch7_e.py`, 164 of 167.
    A short
    model or block keeps all it writes since 29 December: its literals,
    a value that names something of the package around it, 8 for
    `A(p = 2*k)`, and what it redeclares (tests
    `a_short_class_keeps_the_values_it_was_written_with`,
    `a_short_model_keeps_what_it_redeclares_and_names`).
    Refused by name since the same day, where each ran on what the class
    had before: a modifier or a redeclaration of an element there is
    not, an attribute the type has not, one element written twice in a
    list, a modifier over a value given as `final`, a redeclaration of
    what is `protected` or of what was replaced without `replaceable`, a
    class that extends itself, directly or in a circle, a model that
    extends a package, what a `protected extends` brings read from
    outside, and a `break` outside an `extends` (tests
    `a_modifier_names_an_element_there_is`,
    `a_modifier_is_written_once_and_of_what_the_type_has`,
    `a_redeclaration_needs_an_element_open_to_it`,
    `an_extends_clause_is_held_to_what_may_be_a_base`,
    `a_break_belongs_to_an_extends_clause`). Where the class cannot be
    told, behind a replaceable package or type, nothing is said.
    `redeclare Real a = 6` and `redeclare parameter Real a` are read
    (`a_variable_is_redeclared_with_its_prefixes_and_its_value`).
    A base that is replaceable or found only through another base,
    `extends Real` in a model and `each` where there is no array are
    refused since 30 December
    (`a_base_is_named_through_nothing_that_may_change`,
    `each_on_a_scalar_type_is_refused`), as are one element broken twice
    or broken and modified in one clause, a default that misses its own
    `constrainedby`, and a package that changes what its base does not
    have or holds `final`.
    Still accepted where a refusal is owed: a scalar over an array
    without `each` (`each_missing`), a parameter redeclared without its
    prefix and given a value that moves (`var_weaker`), and a modifier of
    an element the default has and the class after `constrainedby` has
    not, `C c(d(p = 6))`, which 7.3.2 applies to both (m905, `co5`). The
    probes are m903 `ch7_v.py` to `ch7_b.py`, 136 of 139 right. Chapter 7 stays at
    Mostly.
19. Ch. 10: of three wrong answers without a word two are mended. `A^n`
    of a matrix was taken element by element where 10.6.8 multiplies, 8
    where 54 is owed; it is multiplied now, `A^0` is the identity, and a
    vector, a matrix that is not square and an exponent that is
    negative, broken or unknown before the run are refused, as is a
    power that would write more than 65536 factors into an entry (tests
    `a_matrix_is_raised_to_a_power_by_multiplying_it`,
    `a_matrix_power_that_cannot_be_written_out_says_why`).
    `{e for i in 1:2, j in 1:3}` came out as two rows of three where
    10.4.1.2 makes it three rows of two, and is the latter now (test
    `the_last_iterator_of_a_constructor_is_the_outer_one`). Still wrong:
    the value a declaration binds is measured by its count of elements
    and not by its shape: `Real b[2, 3] = a` of an `a[3, 2]` is poured
    in row by row, and so is `{1, 2, 3, 4}` into a two by two
    (`sh_var`, `sh_lit`, `sh_41`); the same written as an equation is
    refused (`sh_eq`). Accepted where a refusal is owed: `a + 1` and
    `1 - a` of a vector, which the chapter leaves to `.+` and `.-`
    (`x_add_s`, `x_sub_s`), an array over an enumeration or `Boolean`
    indexed by a number (`x_enumidx`, `x_boolidx`) and an empty `{}`
    (`x_empty_ctor`). `ndims` is read since 1 January
    (`ndims_counts_the_dimensions`). Refused where it should run:
    `array` over an iterator (`ct_arr`), `for e in E` and
    `for b in Boolean` in a loop and in a reduction (`loop_enum`,
    `loop_bool`, `enum_for`), a reduction whose range is left to be
    inferred (`for_infer`) and `max` over nothing (`max_empty_for`).
    Chapter 10 stays at Mostly.
20. Ch. 12: most of what stood here is mended since 1 January. A
    function is handed over by its bare name
    (`a_function_is_handed_over_by_its_name`), with any of its inputs
    filled in and the rest left free
    (`a_function_handed_over_keeps_all_its_free_inputs`), two at a time
    (`two_functions_are_handed_on_together`), from inside a component
    where a redeclaration put it
    (`a_function_put_in_place_of_another_is_handed_over`), and with the
    constants of the instance it is handed over from
    (`a_function_handed_over_keeps_the_constants_of_its_instance`). Until
    then a second argument was dropped and a filled input could land in
    the place of another, each a wrong number without a word. One whose
    free inputs are not those it is called with is refused (12.4.2, 6.8,
    `a_function_that_does_not_fit_is_not_handed_over`), which takes in
    `sin` for an input called `u`. A call is held to the declaration of
    what it calls: a length another input settles
    (`an_array_is_as_long_as_the_input_that_settles_it`), a `Real` given
    to an `Integer` input or output
    (`a_real_is_not_put_into_an_integer_by_a_statement_or_a_call`), an
    assignment to an input or to the variable of a loop
    (`a_loop_variable_and_an_input_are_not_assigned`) and a public
    variable that is neither input nor output
    (`a_function_shows_its_inputs_and_outputs_and_nothing_else`) are
    refused. What a handed-over function calls in turn reads the
    constants of that instance too
    (`what_a_function_handed_over_calls_keeps_the_constants_too`), one
    put in place of another brings the numbers it was given,
    `redeclare function s2 = k2(k = 4)`
    (`a_function_handed_over_brings_the_values_it_was_given`), and with
    `package L1 = L2(c = 2)` the call `L1.to(s, x)` of a function that
    receives another reads the `c` of `L1`, in the functions it calls as
    well (`a_function_that_receives_another_reads_its_package`,
    `what_a_receiving_function_calls_reads_its_package_too`,
    `an_imported_function_handed_over_is_of_the_package_it_names`). An
    output no road through the body assigned is refused where it read 0
    (12.4.4, `an_output_left_unassigned_is_not_zero`), and so is `time`
    read by a function (3.6.7, `a_function_does_not_read_time`).
    Since the same day a tuple, `(y, b) = K.o(x)` with
    `package K = L(c = 3)`, reads the `c` of `K`, among equations, in an
    algorithm, at an event and through an import
    (`a_tuple_takes_the_values_of_the_package_named`), where it read the
    one of `L` without a word. A `Boolean` output and a field of a record
    output that nothing was assigned to are refused where they read
    `false` and 0
    (`a_boolean_output_left_unassigned_is_not_false`,
    `a_field_of_an_answer_left_unassigned_is_not_zero`). A function
    received is called where a protected variable is declared, and goes
    to the input it is named for, `ap(x = x, g = s)`
    (`a_function_handed_over_is_called_in_a_declaration`), and `k2(k = -4)`
    or `k2(k = 2*3)` brings its number along
    (`a_function_handed_over_brings_what_numbers_come_to`).
    Refused though allowed: a value that reads a name beside the
    function, `k2(k = g)` (m913 `J_probes.py`, `v2`), a function out of a
    package an instance had replaced, `ap(b.L.v, x)` (m912
    `E_probes.py`, `q3`), a function handed over in a call whose answers
    a tuple takes, `(y, b) = K.g(K.s, x)` (m914 `ed.py`, `t4`). A tuple
    stands among the initial equations, in a `for` and in an `if` the run
    decides as it does elsewhere (8.3,
    `a_tuple_stands_wherever_an_equation_does`), and a single protected
    variable read before anything assigned it is refused, where it read 0
    or the variable of the caller that has its name (12.4.4,
    `a_local_read_unassigned_is_refused`), and so is a single output read
    before its assignment, `w := w + u`, which read the variable of the
    caller (`an_output_read_unassigned_is_refused`). Still wrong without
    a word: a field of a protected record that nothing assigned reads the
    field of the caller's record of that name (m914 `cap.py`, `a10`), a
    field of a record output that only the branch not taken assigns reads
    0 (m914 `fb.py`, `q1`), and an element of an array of the body that
    nothing assigned, `v[1] := u; w := v[2]`, reads the element of the
    caller's array of that name (m917 `arr.py`, `c1`). A field of a record
    inside a record of the body is the body's own
    (`a_record_inside_a_record_is_the_bodys_own`).
    Still accepted: a matrix given to `a[:]`
    (`dim_mat`), an assignment to a constant of the body
    (`x_param_write`), a component of a `model` (`x_model_in`) and a pure
    function that calls an `impure` one. Chapter 12 stays at Mostly.
21. Ch. 9: a component whose port is wired inside it and left open
    outside is refused as soon as the class above reads that port. With
    `W` holding `connect(a, s.p)`, a model `W w; Real y = w.a.v;` is
    "unbalanced model: 4 algebraic equation(s) for 5 unknown(s)", and
    with `y = w.s.p.v` it runs with `w.a.i` at 0 (probes m898
    `h_port_v`, `h_inner`). The zero owed to an open port is withheld
    where the class above writes any equation that names the port, and
    reading it counts as writing (`the_ports_the_model_speaks_for` in
    `crates/oxidelica-parser/src/flatten/mod.rs`). An input connector of
    a component that nothing is joined to stands at its start, 0 where
    none is written, and the model runs: `Gain g;` alone answers 0
    (`x_in_alone`, `in_msl`, `in_arr`), where an input declared without
    a connector class is refused by name (`in_start`). Accepted where a
    refusal is owed: a connection that reaches past a component into a
    part of it, `connect(w.r.n, g.p)` (`x_inner_out`), and one between
    connectors whose parameters or constants differ (`x_par_ne`,
    `x_const`). Chapter 9 stays at Mostly.
22. Ch. 11: a wrong answer without a word, and one mended. Two `when`
    statements of one section that turn true at one instant are two
    statements of one list since 29 December: `n := n + 1` in the first
    and `n := n*10` in the second leave 10
    (`a_when_reads_what_an_earlier_one_of_its_section_left`), where they
    left 0. A second that writes over the name and then reads it again,
    `n := n*10; k := n + 1`, or that exchanges two names, is refused by
    name, since nothing holds the value in between (probes m899
    `w_lost`, `w_swap`). The one left: `if edge(c) then n := n + 1; end if;`
    outside a `when` gives an infinite `n` where 1 is owed; with `pre(n)` it is
    right (`e_if_edge`, `e_if_edge_pre`). Accepted where a refusal is
    owed: a variable assigned in two sections, `algorithm y := 1;
algorithm y := 2;` (`two_algs`), and an assignment to a constant of a
    function (`f_const`). One to a loop's variable or to an input is
    refused since 1 January, and a loop gives the name it counts with
    back: an outer `i` was left at the last count, and a `sum` over
    its own `i` inside `for i` read the outer one (11.2.2, 10.4.1,
    `a_loop_gives_the_name_it_counts_with_back`). The sections of one
    class are read as one list, so a variable read above its assignment
    answers with the value below it, 4 where its start makes it 10 (m910
    `A_probes.py`, `a8`). Refused though
    allowed: a loop over `Boolean` or over an enumeration by its name,
    an array assigned whole and then by element in a model's section
    (in a function it is read), a loop whose count is known only in the
    run, a target of a tuple that is an element of an array, and a
    variable that falls back on its start. Chapter 11 stays at Partial.
23. Ch. 4: of 84 small models one gives a value it may not: an
    `Integer` set by an equation to a moving `Real`, `Integer i;
equation i = time;`, holds 0.25 at a quarter of a second (probe m899
    `int_cont`); only a value settled before the run is held to being
    whole. Accepted where a refusal is owed: a `constant` bound to a
    parameter (`const_from_par`), a modifier of an attribute the type
    declared `final` (`final_in_type`), a modifier of an attribute that
    does not exist or that the type does not have (`attr_bad`,
    `attr_bool_unit`), a scalar `start` without `each` over an array
    (`start_scalar_for_array`), an enumeration given a number or a
    literal of another, added to one or naming a literal twice
    (`enum_int`, `enum_two_types`, `enum_arith`, `enum_dup`), a number
    as the subscript of an array over an enumeration
    (`enum_index_wrong`), an equation or a `protected` part in a record
    or a connector (`record_eq`, `connector_eq`, `record_protected`), a
    component added to a type that extends `Real` (`type_ext_comp`), a
    class declared twice in a package (`dup_class`), `flow` outside a connector
    (`flow_outside`), and an unbalanced component made good by the class
    above it (`balance_local`). Refused though allowed: `E(3)` and
    `E.max` of an enumeration (`enum_ctor`, `enum_min`). Mended since: a name
    given to two elements of one class body, `dup_class` among them, is
    refused (4.2, `a_name_given_to_two_elements_of_one_class_is_refused`),
    and so is an `Integer` declared equal to a `Real` that moves (3.8,
    `an_integer_declared_equal_to_a_moving_real_is_refused`). Chapter 4
    stays at Mostly.
24. Ch. 16: `sample(u, c)` on a tick that falls on an event reads `u`
    after the event, where 16.5.1 asks for its left limit. With
    `when time >= 0.5 then d = pre(d) + 10` and a clock of half a second,
    `sample(d, c)` is 10 at 0.5 and not 0, and a sum over the ticks
    comes to 20 at the end where 10 is owed. A signal stepping by an
    `if` does the same. A tick away from the event is right, and so is
    a `reinit` (probes m899 `ch16/q16.py`). `pre` of a clocked value is
    accepted, though the chapter keeps it out of a clocked partition.
    Refused though allowed: an equation inside `when Clock(...)` that
    is not a plain assignment (`clocked_loop`, `clock_solver`), `previous`
    in an algorithm under such a `when` (`alg_clocked`), an interval
    counter that is itself clocked (`var_interval`), and `noClock` over
    a sample of another clock (`noclock`).
25. Ch. 5: a base class named through a package read another package
    until 29 December. With `k = 1` in `P0`, a model `A` that reads it,
    and `package P1 extends P0(k = 6)`, a model that says `extends P1.A`
    now computes with 6, as a component `P1.A a` does, and so do a
    length, an algorithm and a call of a function `P1` redeclares
    (`a_base_named_through_a_package_reads_that_package`). A type that
    `P1` redeclares still comes from `P0` there (probe m900
    `b_ext_typ`), and a package written short, `package P2 = P0(k = 6)`,
    still drops the 6 (`b_const_s`, `b_short_comp`, `b_short_ext`). A component
    `d` with a member `k` is nearer than the constant `d.k` of a package
    of that name outside, since 29 December
    (`a_component_is_nearer_than_a_package_of_its_name`). A function
    named as a built-in, `sum` or `max`, is nearer than the built-in
    since 1 January, where the built-in answered in its place without a
    word (5.3.1, `a_function_in_view_is_nearer_than_a_built_in`).
    And a class that is `inner outer` reads its own instance, 5, where
    5.4 gives it the outer one, 3 (`io_both_up`): the parser keeps the
    `inner` half of such a declaration and drops the other
    (`declarations.rs`). Refused though allowed:
    a constant of a model read from a class written inside that model
    (`cm_direct`, `cm_block`, `cm_type`), a class two packages down in
    one that is inherited, `P1.S.A` (`b_nest_plain`, `b_nest_comp`), and
    `inner` or `outer` on a class or a function (`io_class`, `io_func`).
    Accepted where a refusal is owed: an import of what does not exist
    (`imiss`, `imiss_star`), of what is protected (`iprot`), from a class
    that is not a package (`imodel`) or by a name that is not the full
    one (`imp_relative`), two imports of one name (`idup`) and two
    wildcards that both hold it (`iambig`), a name imported by a base
    (`iinh`), a member of a model named by its class, `A.k`
    (`comp_member_model`, `comp_model_param`), a class named through a
    component (`comp_class_in_comp`), a component called as its class,
    `A A` (`comp_vs_class`), a binding on an `outer` (`io_outer_mod`),
    and a constant read from inside an encapsulated model (`encap_out`).
    Chapter 5 stays at Partial.
26. Ch. 6: a record given to a record of another class goes by the names
    of its fields since 29 December, in a binding, an equation, an
    algorithm, a modifier, from a constructor and from a function
    (`a_record_given_to_another_goes_by_the_names_of_its_fields`), as it
    already did into a function and through a `connect`. Until then `a, b`
    given to `b, a` exchanged the two without a word. A record whose
    fields have other names altogether is refused, naming the field
    (`a_record_whose_fields_have_other_names_is_refused`). Of 62 small
    models of the chapter 59 are right, and of the 14 for records all
    (probes m900 `ch6_p.py`, `ch6_q.py`). A replacement is compared by
    its members, with `constrainedby` and without
    (`a_replacement_is_judged_by_what_it_declares`): one that lacks a
    member, or has it of another type, size, variability or visibility,
    or is another kind of class, is refused by the member's name, and one
    that has them all is taken without extending anything. So is a
    function by its inputs (`a_function_replaces_one_with_the_same_inputs`).
    What cannot be told is not judged: a type reached through a
    replaceable alias, a base that does not resolve, a size that is not a
    literal, an expandable connector. A fraction given to an `Integer`
    through a parameter is refused as the literal is
    (`an_integer_does_not_hold_the_fraction_of_a_parameter`). An
    enumeration that takes a number or gives one, a literal of another
    enumeration, and a `Real` parameter as an index are refused since 29
    December, as are a fraction given to an `Integer` input and a list
    of another length given to an input
    (`a_value_of_another_kind_is_refused_before_it_is_a_number`). Still
    accepted where a refusal is owed: a `Real` that is whole given to an
    `Integer` (`ex_real_int_w`). An input the replacement adds and
    nothing joins read 0 until 30 December and is refused now, as is an
    enumeration redeclared as another
    (`a_replacement_brings_no_input_of_its_own`); an input under a
    condition, one of unknown length and one a `redeclare model` brings
    are not judged. A `Real` put into an `Integer` by a statement or a
    call is refused since 1 January, and a function handed over is held
    to the one asked for (6.7, 6.8, item 20). An enumeration is judged
    where it is declared and not in an equation or a modifier, and an index that
    moves is read as it stands. Chapter 6 stays at Minimal.
27. Ch. 7: five ways of losing a redeclaration without a word, found by
    probe on 29 December and mended the same day. One written among the
    modifiers of another, `redeclare D a(redeclare package S = Q)`
    (`a_redeclaration_inside_a_redeclaration_is_carried_out`), and one
    written on the target of a class redeclaration, are carried out;
    a modifier of the default goes with the default where
    `constrainedby` is written (7.3.2)
    (`what_a_class_redeclaration_redeclares_inside_is_carried_out`); one
    from outside outranks one in the body of a base
    (`a_redeclaration_from_outside_outranks_one_in_a_body`); and in a
    file that is one package a class kept inside the last model is not
    run in place of that model
    (`a_class_inside_the_last_model_is_not_the_one_to_run`). The short
    models of item 18 are the fifth. The library writes five of them,
    all in `ModelicaTest.Fluid.TestExamplesVariants`. They are counted
    among its examples now, and all five flatten and are refused in the
    run. Probes m901 `ch6_s.py` and `ch6_t.py`, 28 of 28 and 15 of 15.

The rest came back as the map says:

1. Ch. 12: ten million rounds of one loop. The ceiling stands in
   `crates/oxidelica-sim/src/walk.rs` (`MAX_ROUNDS`) and no test reaches
   it; the 64-call ceiling beside it is tested. Probed, it fires: a
   `while` that never ends is refused at `t = 0` with "took more than
   10000000 rounds", in two and a half seconds and 190 MB, which is
   cheap enough to be a test.
2. Ch. 8: `delay` starting its memory over after a re-compilation is
   true, and is the tenth wrong answer above rather than a property.
3. Ch. 9: a connection set matches connectors by shape. Two connector
   classes with the same members connect and run; two with different
   members are refused, naming both classes.
4. Ch. 9: a bus member connected only to another bus member is refused
   with "a bus member takes its type from the other side", and an array
   handed to a bus member is refused as a connection between two and one
   connectors.
5. Ch. 13: a library tree without `within` headers is read as though
   it were flat: `L.Sub.K` is not found, a bare `K` is.
6. Ch. 14: an operator whose result is a different record than its
   operands is said to be misread. `A * A` answering a `B` comes out
   right where the result is bound to a name, and is misread where it is
   an operand in its turn: item 14 above has the number.
7. Ch. 18: `Protection` and `uses` are read without complaint. Whether
   they are carried is not visible from a run. `connectorSizing` and
   `conversion` were probed on 29 December and are read past: a
   connector array sized by its parameter runs, one left at size 0 and
   connected to is refused by its subscript, and `uses` naming another
   version than the one loaded says nothing (probes m900 `cs_written`,
   `cs_unwritten`, `conv`). Of 26 small models of the chapter none gives
   a wrong value. `Dialog` and `Evaluate` are tested
   (`crates/oxidelica-parser/tests/flattening/names.rs`).
8. Ch. 4: the count of 10 627 instances down to 3 428 is a measurement
   with no file beside it and no script that prints it, so it cannot be
   taken again as it stands.
9. Ch. 6: structural subtyping was said to have "cost nothing
   measurable" on the standard library. Nothing measures it: no
   refusal in the census is tagged as a type relation, so the claim
   was unfalsifiable as written and is taken out above. Item 26 has what
   small models found instead.

Two sentences were found false against tests and are corrected above
rather than listed: functions handed as arguments (said to be absent,
tested since 31 August) and a walked body answering with several
outputs (said to be refused, tested since 26 September). Six more were
narrower than the tree: `nominal`, `stateSelect`, `noDerivative`, `der`
of an expression, the joined `assert` message and the string
functions.

Narrowed later by probes and said in their passages: `Clock` takes two
of its argument names, a `min` or `max` is checked at output points, an
index outside an array writes `NaN` and the run succeeds, factorial as
an `if` expression is refused, and three forms are refused that should
not be - `(g(3))[1]` and its kin, a variable record bound by its
constructor over field defaults, and an undeclared bus member reached
through a short connector.

One more defect turned up on the way, written here rather than fixed: a
tuple `(p, q) = f(u)` among the continuous equations, where `f` holds
a `while` only the run can end, is refused with `the trip count of a
loop is not settled here`, though the same call inside a `when`, or
written as `p = f(u)`, runs. The refusal names the wrong wall.

What this pass does not see is the other half. Tests added in a month
show what arrived; what narrowed or broke shows in the census and in
the families of refusals, which this pass did not read.

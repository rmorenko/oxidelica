//! Functions at run time: bodies walked rather than written out, and what they answer with.

use super::shared::*;
use oxidelica_parser::parse_model;
use oxidelica_sim::{compile, SimResult};

#[test]
fn evaluates_every_builtin_function() {
    let result = run("model F Real y; equation \
         y = sin(1) + cos(1) + tan(1) + asin(0.5) + acos(0.5) + atan(1) \
           + atan2(1, 2) + sinh(1) + cosh(1) + tanh(1) + exp(1) + log(2) \
           + log10(100) + sqrt(4) + abs(-3) + sign(-2) + min(1, 2) + max(1, 5) + 2 ^ 10; \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end F;");
    let expected = 1f64.sin()
        + 1f64.cos()
        + 1f64.tan()
        + 0.5f64.asin()
        + 0.5f64.acos()
        + 1f64.atan()
        + 1f64.atan2(2.0)
        + 1f64.sinh()
        + 1f64.cosh()
        + 1f64.tanh()
        + 1f64.exp()
        + 2f64.ln()
        + 100f64.log10()
        + 2.0
        + 3.0
        + (-1.0)
        + 1.0
        + 5.0
        + 1024.0;
    assert!((result.rows[0][1] - expected).abs() < 1e-12);
}

#[test]
fn an_output_element_a_branch_rewrites_keeps_the_branch() {
    // `b[1] := 5` under an `if` the compiler cannot decide is read by
    // no statement after it, only by the caller. It was left in its
    // branch, and `z[1]` came out as `time - 1` everywhere: at t = 2 it
    // read 1 where the body says 5.
    let result = run("package R function f input Real a; output Real b[2]; \
         algorithm b[1] := a - 1; b[2] := a; \
         if b[1] > 0 then b[1] := 5; end if; end f; \
         model M Real z[2]; equation z = f(time); \
         annotation(experiment(StopTime = 2, Interval = 0.5)); end M; end R;");
    let z1 = result.columns.iter().position(|c| c == "z[1]").unwrap();
    let first = result.rows.first().unwrap();
    let last = result.rows.last().unwrap();
    assert!((first[z1] + 1.0).abs() < 1e-9, "z[1](0) = {}", first[z1]);
    assert!((last[z1] - 5.0).abs() < 1e-9, "z[1](2) = {}", last[z1]);
}

#[test]
fn a_body_nothing_could_inline_is_walked_by_the_run() {
    // Two things inlining cannot do. A function that leads back to
    // itself has no bottom to unroll to where what decides the
    // recursion comes from the run - `fact(5)` written out would be
    // unrolled here, so the count is what the run holds. `5!` is the
    // plainest example there is, and it comes out at 120.
    let factorial = run("model M function fact input Real n; output Real y; \
         algorithm if n <= 1 then y := 1; else y := n * fact(n - 1); end if; end fact; \
         Real n; Real y; equation n = 5 * time; y = fact(n); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let index =
        |result: &SimResult, name: &str| result.columns.iter().position(|c| c == name).unwrap();
    assert_eq!(
        factorial.rows.last().unwrap()[index(&factorial, "y")],
        120.0
    );

    // And a loop whose trip count the model decides rather than the
    // compiler: `u` counts up with time, and the body counts with it.
    let counted = run("model M function count input Real x; output Real y; \
         algorithm y := 0; while y < x loop y := y + 1; end while; end count; \
         Real u; Real y; equation u = time * 3; y = count(u); \
         annotation(experiment(StopTime = 2, Interval = 1)); end M;");
    let y = index(&counted, "y");
    // At t = 0 nothing to count to, at 1 up to 3, at 2 up to 6.
    assert_eq!(counted.rows[0][y], 0.0);
    assert_eq!(counted.rows.last().unwrap()[y], 6.0);

    // Everything a walked body may hold, in one body: a loop whose
    // range the model decides, a `break` out of it, a set written out,
    // a check, an early `return`, and the call that made it walked at
    // all. Worked out by hand: 0, 31, 64, 100, 136, 172.
    let broad = run(
        "model M function walkme input Real n; output Real y; protected Real acc; \
         algorithm acc := 0; \
         for i in 1:n loop if i > 3 then break; end if; acc := acc + i; end for; \
         for j in {10, 20} loop acc := acc + j; end for; \
         assert(acc > 0, \"the sum must be positive\"); \
         if n <= 0 then y := 0; return; end if; \
         y := acc + walkme(n - 1); end walkme; \
         Real n; Real y; equation n = 5 * time; y = walkme(n); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    assert_eq!(broad.rows.last().unwrap()[index(&broad, "y")], 172.0);

    let runaway = |source: &str| {
        compile(&parse_model(source).unwrap())
            .expect("builds")
            .simulate()
            .expect_err("does not end")
            .to_string()
    };

    // A walk that will not end is stopped and told about, rather than
    // left to run the stack or the clock out.
    assert!(runaway(
        "model M function loops input Real a; output Real b; algorithm b := loops(a); end loops; \
         Real y; equation y = loops(1); \
         annotation(experiment(StopTime = 0, Interval = 1)); end M;"
    )
    .contains("called itself 64 deep"));
    // A range with a step, worked out where it stands: 1 + 3 + 5 twice
    // over, once for each round of the recursion.
    let stepped = run(
        "model M function f input Real a; output Real b; protected Real acc; \
         algorithm acc := 0; for i in 1:2:5 loop acc := acc + i; end for; b := acc; \
         if a > 0 then b := b + f(a - 1); end if; end f; \
         Real n; Real y; equation n = time; y = f(n); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    assert_eq!(stepped.rows.last().unwrap()[index(&stepped, "y")], 18.0);

    // What a `for` in a walked body cannot run over: a range the body
    // was meant to read off an array, and a single value.
    let walked = |body: &str| {
        runaway(&format!(
            "model M function f input Real a; output Real b; protected Real acc; \
             algorithm acc := 0; {body} \
             if a > 0 then b := b + f(a - 1); end if; end f; \
             Real n; Real y; equation n = time; y = f(n); \
             annotation(experiment(StopTime = 0, Interval = 1)); end M;"
        ))
    };
    assert!(walked("for i loop acc := acc + i; end for; b := acc;")
        .contains("a walked body holds no arrays"));
    assert!(
        walked("for i in acc loop acc := acc + i; end for; b := acc;")
            .contains("runs over a range or a set written out")
    );
    // And a call given more than the body takes.
    assert!(runaway(
        "model M function f input Real a; output Real b; \
         algorithm b := a; if a > 0 then b := f(a - 1); end if; end f; \
         Real y; equation y = f(1, 2); \
         annotation(experiment(StopTime = 0, Interval = 1)); end M;"
    )
    .contains("takes 1 argument(s), given 2"));

    // A `when` has no meaning inside a call: there is no event there,
    // and the walk says so where it meets one.
    assert!(runaway(
        "model M function w input Real a; output Real b; \
         algorithm when a > 0 then b := 1; end when; b := b + w(a - 1); end w; \
         Real y; equation y = w(1); \
         annotation(experiment(StopTime = 0, Interval = 1)); end M;"
    )
    .contains("no event inside a call"));
    assert!(runaway(
        "model M function away input Real a; output Real b; \
         algorithm b := 0; while b < a loop b := b - 1; end while; end away; \
         Real u; Real y; equation u = time + 1; y = away(u); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;"
    )
    .contains("without its condition turning false"));
}

/// A table a walked body holds is handed on to the next call as a
/// table. The normalization of the Chebyshev filter does this: its
/// `while` keeps it walked, and it passes its coefficient table `c2`
/// to the residue it is searching on. Sent by its first axis alone,
/// the callee found `c2[1]` where it looks for `c2[1,1]`, and the run
/// refused with an unknown variable.
#[test]
fn a_table_is_handed_on_whole_from_a_walked_body() {
    let result = run("model M \
         function res input Real c2[:, 2]; input Real alpha; output Real r; \
         algorithm r := c2[1, 1] + c2[2, 2] - alpha; end res; \
         function g input Real c2[:, 2]; output Real alpha = 1.0; \
         algorithm while res(c2, alpha) >= 0 loop alpha := 2 * alpha; end while; end g; \
         Real a; equation a = g([3.0 + time, 0.5; 0.25, 2.0]); \
         annotation(experiment(StopTime = 5, Interval = 5)); end M;");
    let a = result.columns.iter().position(|c| c == "a").unwrap();
    // At t = 0, c2[1,1] + c2[2,2] = 5: doubling from 1 stops at 8. At
    // t = 5 it is 10, and doubling goes on to 16.
    assert_eq!(result.rows[0][a], 8.0);
    assert_eq!(result.rows.last().unwrap()[a], 16.0);

    // The same table written where the model calls - `[a, b; c, d]` -
    // and handed by the called body to a body of its own, whose `while`
    // asks a third: the three roads a table travels into a walk. The
    // normalization of the Chebyshev filter takes all three. Doubling
    // from 1 while 1 + 2 + 4 + 3 + time is not below it: 16 at t = 0,
    // and at t = 9 the sum is 19, so 32.
    let nested = run("model M \
         function g input Real c2[:, 2]; output Real alpha; \
         protected \
           function res input Real c2[:, 2]; input Real alpha; output Real r; \
           algorithm r := c2[1, 1] + c2[1, 2] + c2[2, 1] + c2[2, 2] - alpha; end res; \
           function find input Real c2[:, 2]; output Real alpha = 1.0; \
           algorithm while res(c2, alpha) >= 0 loop alpha := 2 * alpha; end while; end find; \
         algorithm alpha := find(c2); end g; \
         Real a; equation a = g([1.0, 2.0; 4.0, 3.0 + time]); \
         annotation(experiment(StopTime = 9, Interval = 9)); end M;");
    let a = nested.columns.iter().position(|c| c == "a").unwrap();
    assert_eq!(nested.rows[0][a], 16.0);
    assert_eq!(nested.rows.last().unwrap()[a], 32.0);

    // And a body walked in its own right handing its table to the
    // next, by the filter's own steps: `g` takes a pair from one body
    // and hands it with the table to a second, whose answer it then
    // halves while it stands above the table's last element times
    // two - a trip count only the run can know, so `g` is walked and
    // the table travels from a walk into a walk. 16 halves to 8 at
    // t = 0 (bound 6) and 32 to 16 at t = 9 (bound 24, so 32 stays).
    let walked = run("model M \
         function g input Real c2[:, 2]; output Real alpha; \
         protected \
           Real lo; Real hi; \
           function res input Real c2[:, 2]; input Real alpha; output Real r; \
           algorithm r := c2[1, 1] + c2[1, 2] + c2[2, 1] + c2[2, 2] - alpha; end res; \
           function find input Real c2[:, 2]; output Real lo; output Real hi; \
           algorithm lo := 0; hi := 1; \
             while res(c2, hi) >= 0 loop hi := 2 * hi; end while; end find; \
           function settle input Real c2[:, 2]; input Real lo; input Real hi; output Real u; \
           algorithm u := hi + lo * res(c2, hi); end settle; \
         algorithm (lo, hi) := find(c2); alpha := settle(c2, lo, hi); \
           while alpha > 2 * c2[2, 2] loop alpha := alpha / 2; end while; end g; \
         Real a; equation a = g([1.0, 2.0; 4.0, 3.0 + time]); \
         annotation(experiment(StopTime = 9, Interval = 9)); end M;");
    let a = walked.columns.iter().position(|c| c == "a").unwrap();
    assert_eq!(walked.rows[0][a], 4.0);
    assert_eq!(walked.rows.last().unwrap()[a], 16.0);
}

/// A call standing on its own inside a body the run walks: nothing
/// takes its outputs, so what it is there for is the checks it makes.
#[test]
fn a_call_on_its_own_is_walked_for_its_checks() {
    // `counted` cannot be unrolled - how many rounds it runs is the
    // model's to decide - so it stays a call and the run walks it. The
    // walk meets `guard(n);`, which nothing receives, and carries out
    // the check inside it.
    let source = "model M \
         function guard input Real u; output Real ok; \
         algorithm assert(u > -1, \"not too small\"); ok := u; end guard; \
         function counted input Real n; output Real y; \
         algorithm y := 0; guard(n); while y < n loop y := y + 1; end while; end counted; \
         Real y; equation y = counted(3 * time); \
         annotation(experiment(StopTime = 1, Interval = 0.5, Tolerance = 1e-10)); end M;";
    let result = run(source);
    let last = result.rows.last().unwrap();
    // At t = 1 the loop counts to 3.
    assert!((last[1] - 3.0).abs() < 1e-12, "y(1) = {}", last[1]);

    // The same check, failing: the walk stops the run and says what
    // the body said.
    let failing = source.replace("u > -1", "u < -1");
    let model = parse_model(&failing).unwrap();
    let error = compile(&model).unwrap().simulate().unwrap_err().to_string();
    assert!(error.contains("not too small"), "{error}");
}

#[test]
fn a_walked_body_carries_arrays() {
    // A length worked out by a `while` whose rounds the model decides,
    // over an array handed in. Nothing here can be unrolled while
    // flattening, so the run walks the body - and now it may be handed
    // an array and hold one while it goes. Three and four make five.
    let result = run(
        "model M function norm input Real v[:]; input Real a; output Real n; \
         protected Real acc; Integer k; \
         algorithm acc := 0; k := 1; \
         while k <= size(v, 1) and a > 0 loop acc := acc + v[k] * v[k]; k := k + 1; end while; \
         n := sqrt(acc); end norm; \
         Real y; equation y = norm({3 * time, 4 * time}, time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let column = result.columns.iter().position(|c| c == "y").unwrap();
    let y = result.rows.last().unwrap()[column];
    assert!((y - 5.0).abs() < 1e-12, "y(1)={y}, expected 5");

    // The same over a scalar product and a fold, which the walk writes
    // out element by element rather than one number at a time.
    let result = run(
        "model M function power input Real v[:]; input Real i[size(v, 1)]; input Real a; \
         output Real p; \
         protected Integer rounds; \
         algorithm rounds := 0; p := 0; \
         while rounds < 1 and a > 0 loop p := v * i; rounds := rounds + 1; end while; end power; \
         Real y; equation y = power({1, 2 * time}, {3, 4}, time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let column = result.columns.iter().position(|c| c == "y").unwrap();
    let y = result.rows.last().unwrap()[column];
    assert!((y - 11.0).abs() < 1e-12, "y(1)={y}, expected 1*3 + 2*4");

    // An array the body declares for itself: as long as what it was
    // handed, filled in a loop, then folded. Sum, product and the
    // smallest of them are all written out element by element.
    let result = run(
        "model M function shape input Real v[:]; input Real a; output Real p;          protected Real w[size(v, 1)]; Real doubled[2]; Integer k;          algorithm k := 1;          while k <= size(v, 1) and a > 0 loop w[k] := v[k] + 1; k := k + 1; end while;          doubled := 2 .* w;          p := sum(w) + product(w) + min(w) + max(w) + sum(doubled) + sum({a, 0}) - a; end shape;          Real y; equation y = shape({1 * time, 2 * time}, time);          annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let column = result.columns.iter().position(|c| c == "y").unwrap();
    let y = result.rows.last().unwrap()[column];
    // w = {2, 3}: 5 + 6 + 2 + 3, and twice w sums to 10.
    assert!((y - 26.0).abs() < 1e-12, "y(1)={y}, expected 26");
}

#[test]
fn a_walked_body_says_what_it_cannot_carry() {
    // A subscript the model decides, and decides badly: the loop runs
    // as long as `time` says, so nothing could have been settled while
    // flattening. What the walk cannot do it says, and the answer that
    // comes back is not a number.
    let model = parse_model(
        "model M function odd input Real v[:]; input Real a; output Real y; \
         protected Integer k; \
         algorithm k := 0; y := 0; while k < a loop y := v[k]; k := k + 1; end while; end odd; \
         Real y; equation y = odd({1, 2}, time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    )
    .expect("parses");
    let trouble = compile(&model)
        .expect("compiles")
        .simulate()
        .expect_err("a subscript the model decided badly");
    assert!(
        trouble.to_string().contains("a whole number from one"),
        "{trouble}"
    );

    // An array given a value of the wrong length.
    let model = parse_model(
        "model M function odd input Real v[:]; input Real a; output Real y; \
         protected Real w[3]; Integer k; \
         algorithm k := 0; while k < a loop w := 2 .* v; k := k + 1; end while; y := w[1]; \
         end odd; \
         Real y; equation y = odd({1, 2}, time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    )
    .expect("parses");
    let trouble = compile(&model)
        .expect("compiles")
        .simulate()
        .expect_err("three long, given two");
    assert!(trouble.to_string().contains("was given 2"), "{trouble}");
}

/// An output the body never assigned on the road it took is refused by
/// name rather than answered as zero: MLS 3.6 section 12.4.4 makes it
/// an error to return an uninitialized variable from a function. The
/// only assignment here stands in a branch `time` never reaches, and
/// before the refusal `x` came out 0 and the model ran on it.
#[test]
fn a_walked_body_refuses_an_output_it_never_assigned() {
    let model = parse_model(
        "model M function g input Real a; output Real y; protected Integer k; \
         algorithm k := 0; while k < a loop k := k + 1; end while; \
         if k > 100 then y := k; end if; end g; \
         Real x; equation x = g(time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    )
    .expect("parses");
    let trouble = compile(&model)
        .expect("compiles")
        .simulate()
        .expect_err("an output the road never assigned");
    assert!(
        trouble.to_string().contains("the output `y`")
            && trouble.to_string().contains("not assigned"),
        "{trouble}"
    );
}

#[test]
fn a_walked_body_lays_out_what_it_answers_with() {
    // What a body answers with is laid out before it runs, so an
    // element it never fills is nothing rather than a name with no
    // value - which is what the language says an unassigned local is.
    let result = run("model M function half input Real a; output Real w[2]; \
         protected Integer k; \
         algorithm k := 0; while k < a loop w[1] := a; k := k + 1; end while; end half; \
         Real y[2]; equation y = half(time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    assert!((last[at("y[1]")] - 1.0).abs() < 1e-12);
    assert_eq!(last[at("y[2]")], 0.0);
}

#[test]
fn a_tuple_equation_walks_a_body_hunting_through_a_table() {
    // `(x, i) = interpolate(tabx, taby, time)` of `Math.Vectors`: the
    // `while` hunts the row that holds `time`, which only the run can
    // say. The same call in an algorithm went to the walk; written as
    // an equation it was refused for its trip count.
    let result = run(
        "model M function f input Real t[:]; input Real v[size(t, 1)]; \
         input Real xi; output Real y; output Integer k; \
         protected Integer i; \
         algorithm i := 1; while i < size(t, 1) - 1 and xi >= t[i + 1] loop i := i + 1; end while; \
         y := v[i] + (v[i + 1] - v[i]) * (xi - t[i]) / (t[i + 1] - t[i]); k := i; end f; \
         Real x; Integer j; equation (x, j) = f({0, 1, 2, 3}, {0, 1, 4, 9}, time); \
         annotation(experiment(StopTime = 2.5, Interval = 0.5)); end M;",
    );
    let last = result.rows.last().unwrap();
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    assert!((last[at("x")] - 6.5).abs() < 1e-9, "{}", last[at("x")]);
    assert_eq!(last[at("j")], 3.0);
}

#[test]
fn a_walked_body_takes_a_record_holding_a_matrix() {
    // The frames' `resolve2(R, v)`: a record holding a matrix and a
    // list, handed whole, read as `R.T * v`. The record came written
    // out as nested rows, which reached the run as an array; once
    // seated, `R.T` had no name in the frame; once named, the walk did
    // not know a matrix times a list.
    let result = run("model M record Ori Real T[2, 2]; Real w[2]; end Ori; \
         function f input Ori r; input Real v[2]; output Real y[2]; \
         protected Integer k; \
         algorithm k := 0; while k < v[1] loop k := k + 1; end while; y := r.T * v; end f; \
         Ori o(T = {{1, 2}, {3, 4}}, w = {0, 0}); Real y[2]; \
         equation y = f(o, {time + 0.5, 1}); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    assert!(
        (last[at("y[1]")] - 3.5).abs() < 1e-9,
        "{}",
        last[at("y[1]")]
    );
    assert!(
        (last[at("y[2]")] - 8.5).abs() < 1e-9,
        "{}",
        last[at("y[2]")]
    );
}

#[test]
fn a_walked_body_decides_over_arrays() {
    // Conditions, choices and negation over what was handed in, all
    // written out element by element on the way to one answer.
    let result = run(
        "model M function pick input Real v[:]; input Real a; output Real y; \
         protected Integer k; Real best; \
         algorithm best := -1e30; k := 1; \
         while k <= size(v, 1) and a > 0 loop \
           if v[k] > best and not (v[k] > 100 or v[k] < -100) then best := v[k]; end if; \
           k := k + 1; end while; \
         y := if sum(v) > 0 then best else -best; end pick; \
         Real y; equation y = pick({1, 5 * time, 200}, time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let column = result.columns.iter().position(|c| c == "y").unwrap();
    let y = result.rows.last().unwrap()[column];
    // The two hundred is passed over, so the largest kept is five.
    assert!((y - 5.0).abs() < 1e-12, "y(1)={y}, expected 5");

    // Two arrays multiplied are their scalar product, and a single
    // number goes with every element whichever side it is written on.
    let result = run(
        "model M function paired input Real v[:]; input Real w[size(v, 1)]; input Real a; \
         output Real y; protected Real scaled[size(v, 1)]; Integer k; \
         algorithm k := 0; y := 0; \
         while k < 1 and a > 0 loop scaled := v .* 2; y := scaled * w + sum(3 .* w); \
           k := k + 1; end while; end paired; \
         Real y; equation y = paired({1, 2 * time}, {3, 4}, time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let column = result.columns.iter().position(|c| c == "y").unwrap();
    let y = result.rows.last().unwrap()[column];
    // Twice {1, 2} against {3, 4} is 22, and three times {3, 4} sums
    // to 21.
    assert!((y - 43.0).abs() < 1e-12, "y(1)={y}, expected 43");
}

#[test]
fn a_walked_body_answers_with_several_numbers() {
    // Nothing here can be unrolled while flattening, so the run walks
    // the body - and it answers with three numbers rather than one.
    // The model takes them one at a time, by the subscript Modelica
    // would write. v = {1, 2, 3} scaled by position is {1, 4, 9}.
    let result = run(
        "model M function scaled input Real v[3]; input Real a; output Real w[3]; \
         protected Integer k; \
         algorithm k := 1; \
         while k <= 3 and a > 0 loop w[k] := v[k] * k; k := k + 1; end while; end scaled; \
         Real y[3]; Real z; equation y = scaled({1, 2, 3 * time}, time); z = y[3]; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let last = result.rows.last().unwrap();
    for (name, want) in [("y[1]", 1.0), ("y[2]", 4.0), ("y[3]", 9.0), ("z", 9.0)] {
        assert!(result.columns.iter().any(|c| c == name), "{name} is there");
        let column = result.columns.iter().position(|c| c == name).unwrap();
        assert!(
            (last[column] - want).abs() < 1e-12,
            "{name} = {}, expected {want}",
            last[column]
        );
    }
}

#[test]
fn a_record_given_to_a_function_whole_is_read_field_by_field() {
    // The shape a machine works its nominal voltage out in: a
    // function takes a record of brush parameters and reads `V` and
    // `ILinear` out of it, and the caller hands the record over by
    // name rather than writing its fields out. Binding the name alone
    // left the body reading fields nothing was bound to, and the
    // parameter it was working out went missing with no word said
    // about which name was wanting.
    let result = run(
        "record Brush parameter Real V = 2; parameter Real ILinear = 4; end Brush; \
         function drop input Brush brush; input Real i; output Real v; \
         algorithm v := if i > brush.ILinear then brush.V \
           else brush.V * i / brush.ILinear; end drop; \
         model M parameter Brush brushParameters; \
         parameter Real i = 2; \
         parameter Real v = drop(brushParameters, i); \
         Real y; equation y = v * time; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let y = result.columns.iter().position(|c| c == "y").expect("no y");
    // `2 * 2 / 4` is one, and a reading of one says both fields
    // arrived: a missing `V` or a missing `ILinear` refuses the model
    // outright rather than answering with the wrong number.
    assert!((result.rows.last().unwrap()[y] - 1.0).abs() < 1e-9);
}

#[test]
fn a_walked_body_hands_a_record_it_was_just_given() {
    // The shape the water tables are written in throughout:
    // `hvl_p(p, boilingcurve_p(p))` works the whole property record
    // out at the call site and hands it straight on. Taken as a
    // single number - which is what a call argument used to become -
    // the reader's `bpro[1]` names nothing at all, and the run stops
    // on an unknown variable rather than on anything the model said.
    let result = run("package P record Props Real a; Real b; end Props; \
         function mk input Real p; output Props bpro; \
         algorithm bpro.a := p; bpro.b := 2 * p; end mk; \
         function take input Real p; input Props bpro; output Real y; \
         algorithm y := bpro.a + bpro.b; end take; \
         function pass input Real p; output Real y; \
         algorithm y := take(p, mk(p)); end pass; end P; \
         model M function walked input Real p; output Real r; \
         protected Real h; \
         algorithm h := P.pass(p); \
         if h > 0 then r := h; else r := -h; end if; \
         while r > 100 loop r := r - 1; end while; end walked; \
         Real y; equation y = walked(time + 1); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    // Two at the end: the record's own fields are `2` and `4`, and
    // their sum is six. A number, not a refusal.
    assert!((result.rows.last().unwrap()[at("y")] - 6.0).abs() < 1e-12);
}

#[test]
fn a_walked_body_answers_with_a_record() {
    // The shape the standard library's water is written in: a body
    // that cannot be unrolled fills one member of a record in one
    // branch and another in the other, and whoever reads a member
    // knows which branch it was. What no branch filled is nothing.
    let result = run(
        "package P record Props Real a; Real b; Real c; end Props; end P; \
         model M function boundary input Real p; input Real go; output P.Props pro; \
         protected Integer k; \
         algorithm k := 0; \
         while k < go loop \
           if p > 1 then pro.a := p; pro.b := 2 * p; \
           else pro.a := -p; pro.c := 3 * p; end if; \
           k := k + 1; end while; end boundary; \
         P.Props q; Real y; \
         equation q = boundary(2 * time, time); y = q.a + q.b + q.c; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let last = result.rows.last().unwrap();
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    // Two at the end, so the first branch: 2 and 4, and nothing for
    // the member the other branch would have filled.
    assert!((last[at("q.a")] - 2.0).abs() < 1e-12);
    assert!((last[at("q.b")] - 4.0).abs() < 1e-12);
    assert_eq!(last[at("q.c")], 0.0);
    assert!((last[at("y")] - 6.0).abs() < 1e-12);

    // The other branch, and with it the other member.
    let result = run(
        "package P record Props Real a; Real b; Real c; end Props; end P; \
         model M function boundary input Real p; input Real go; output P.Props pro; \
         protected Integer k; \
         algorithm k := 0; \
         while k < go loop \
           if p > 1 then pro.a := p; pro.b := 2 * p; \
           else pro.a := -p; pro.c := 3 * p; end if; \
           k := k + 1; end while; end boundary; \
         P.Props q; Real y; \
         equation q = boundary(0.5 * time, time); y = q.a + q.b + q.c; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let last = result.rows.last().unwrap();
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    assert!((last[at("q.a")] + 0.5).abs() < 1e-12);
    assert_eq!(last[at("q.b")], 0.0);
    assert!((last[at("q.c")] - 1.5).abs() < 1e-12);

    // A record of more than plain numbers is left as it was written:
    // a name and a subscript are not enough for it, and the model is
    // told what does not add up rather than given a guess.
    // Since the walk's answer for such a record is laid out as its
    // numbers - three here, `a` and the two of `v` - the flattening
    // itself sees three places against a record of two fields and says
    // so; before, the model flattened and compile found it unbalanced.
    // Either is a refusal naming the mismatch, and neither is a guess.
    let trouble = match parse_model(
        "package P record Deep Real a; Real v[2]; end Deep; end P; \
         model M function boundary input Real p; input Real go; output P.Deep pro; \
         protected Integer k; \
         algorithm k := 0; while k < go loop pro.a := p; k := k + 1; end while; \
         end boundary; \
         P.Deep q; Real y; equation q = boundary(time, time); y = q.a; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    ) {
        Err(refused) => refused.to_string(),
        Ok(model) => compile(&model)
            .expect_err("a record of more than numbers")
            .to_string(),
    };
    assert!(
        trouble.contains("unbalanced") || trouble.contains("between shapes [2] and [3]"),
        "{trouble}"
    );
}

/// A value handed down an `extends` reaches the run as a number.
///
/// Flattening leaves the call inlined; what matters here is that the
/// parameters can then evaluate it, which is where a model whose
/// nominal voltage comes down from a base class used to stop.
#[test]
fn a_parameter_handed_a_call_down_an_extends_is_evaluated() {
    let result = run("package Top \
           function twice input Real i; output Real v; algorithm v := 2 * i; end twice; \
           partial model Base parameter Real k = 0; Real x(start = 1, fixed = true); \
             equation der(x) = -k; end Base; \
           model M extends Base(final k = twice(3)); \
             annotation(experiment(StopTime=1.0)); end M; \
         end Top;");
    let x = result.columns.iter().position(|c| c == "x").unwrap();
    let last = result.rows.last().unwrap();
    // k is 6, so x falls from 1 to -5 over the second.
    assert!(
        (last[x] + 5.0).abs() < 1e-6,
        "x = {}, expected the run to have used k = 6",
        last[x]
    );
}

/// A function body may leave a variable unset in one branch.
///
/// The language says an unassigned local or output of a function
/// starts where its type starts, and the standard library writes whole
/// property functions that way: the steam tables fill `cp` on one side
/// of a region boundary and `cv` on the other, each meant to be left
/// at zero where the other was set. Refusing that took thirty-two
/// models out of reach, the Fluid examples among them.
#[test]
fn a_function_may_leave_a_value_unset_in_one_branch() {
    let result = run("package Top \
           record Pair Real hot; Real cold; end Pair; \
           function pick input Real u; output Real y; \
           protected Pair p; \
           algorithm \
             if u > 0 then p.hot := u; else p.cold := -u; end if; \
             y := p.hot + p.cold; \
           end pick; \
           model M \
             Real warm = pick(time + 1); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end Top;");
    let last = result.rows.last().expect("a final row");
    let warm = last[1];
    // The branch that ran set `hot` to 1.1; the branch that did not
    // leaves `cold` where its type starts, which is zero.
    assert!(
        (warm - 1.1).abs() < 1e-9,
        "the unset field should count as its own start of zero: {warm}"
    );
}

/// A constant whose value only a walked body knows.
#[test]
fn a_constant_whose_value_a_body_must_be_walked_for() {
    // How the media of the library write their defaults: `h_default =
    // specificEnthalpy_pTX(p_default, T_default, X_default)`, which
    // folds to a body asked for a whole property vector with one
    // field taken - `waterBaseProp_pT(101325, 293.15, 0)[5]` - and no
    // further, because that body iterates. A model naming such a
    // constant in an equation used to be told `unknown variable
    // Medium.h_default`: the compiler's own name for a value it was
    // holding the recipe for. The recipe is handed on now, arguments
    // folded in, and the run walks it.
    let result = run("package Medium \
         function props input Real p; input Real t; output Real[2] h; \
         protected Integer k; \
         algorithm h[1] := 0; h[2] := 0; k := 0; \
         while k < 3 loop h[1] := h[1] + p * t; h[2] := h[1] * 2; k := k + 1; \
         end while; end props; \
         constant Real p_default = 2; \
         constant Real T_default = 5; \
         constant Real h_default = props(p_default, T_default)[1]; end Medium; \
         model M Real y; equation y = Medium.h_default + time; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    // Three rounds of two times five, and one for the time at the end.
    assert!((result.rows.last().unwrap()[at("y")] - 31.0).abs() < 1e-12);
}

#[test]
fn a_body_called_only_inside_a_run_time_branch_travels_with_the_model() {
    // An `if` whose condition the run decides is not among the
    // equations of the flat model: its branches are held apart, one
    // list each, because which one holds is not known until the run
    // picks it. The bodies a model has to walk were gathered from the
    // equations alone, so a function called only from inside such a
    // branch travelled with nothing, and the run refused a name whose
    // text the compiler was carrying. Seven models of the standard
    // library stopped there, all on `Fluid.Utilities.regSquare2`,
    // which a vessel calls inside `if regularFlow[i]`.
    let result = run("function halve input Real x; output Real y; \
         algorithm y := x; while y > 1 loop y := y / 2; end while; end halve; \
         model M Real x = 1 + time; Boolean big; Real y; equation \
         big = x > 0; \
         if big then y = halve(x); else y = 0; end if; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    // Two halved once is one.
    assert!((result.rows.last().unwrap()[at("y")] - 1.0).abs() < 1e-12);
}

#[test]
fn a_walked_body_may_shout_and_read_a_constant() {
    // Two things the standard library's own numerical bodies do, and
    // both used to kill the model rather than the body. A body with a
    // `while` on simulated values is carried to the run rather than
    // inlined, and then: a call to something that takes a String and
    // answers nothing was carried too, where it failed the walk for
    // both reasons at once - and a local declared from
    // `Modelica.Constants.eps` was a name the frame had never heard.
    let result = run(
        "package Modelica package Constants constant Real eps = 1e-15; end Constants; end Modelica; \
         package Top \
           function shout input String s; \
             external \"C\" ModelicaStreams_print(s); end shout; \
           function halve input Real u; output Real y; \
           protected \
             Real step; \
             constant Real eps = Modelica.Constants.eps; \
           algorithm \
             y := u; \
             step := 1.0; \
             while abs(step) > 100*eps loop \
               step := step/2; \
               y := y + step; \
               if y < 0 then shout(\"negative\"); end if; \
             end while; \
           end halve; \
           model M \
             Real y = halve(time); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end Top;",
    );
    let last = result.rows.last().expect("a final row");
    // The steps halve from one and sum to one: 0.1 + 1 at the end.
    assert!(
        (last[1] - 1.1).abs() < 1e-6,
        "the body did not run to its end: {}",
        last[1]
    );
}

/// A function handed to another function, with some inputs filled in.
#[test]
fn a_function_may_be_handed_over_with_its_inputs_filled_in() {
    // `solveOneNonlinearEquation(function f(a = 2, b = -1), 0, 1)` is
    // how the standard library asks for a root. There is nowhere to
    // put a function value and nowhere it would survive to - the walk
    // takes numbers - so the receiver is specialized instead: a copy
    // with the function input replaced by ordinary numeric ones, and
    // every call to it rewritten into a direct call of the target.
    //
    // The receiver here bisects, as Brent's method does, so it never
    // inlines and is walked at run time. The root of `2u - 1` is a
    // half, and that is the number this asks for.
    let result = run("package P \
           partial function Scalar input Real u; output Real y; end Scalar; \
           function solve \
             input Scalar f; input Real lo; input Real hi; output Real x; \
           protected \
             Real mid; Real step; \
           algorithm \
             x := lo; \
             step := hi - lo; \
             while abs(step) > 1e-9 loop \
               step := step/2; \
               mid := x + step; \
               if f(mid) < 0 then x := mid; end if; \
             end while; \
           end solve; \
           model M \
             function line extends Scalar; input Real a = 1; input Real b = 0; \
               algorithm y := a*u + b; end line; \
             Real root; \
           equation \
             root = solve(function line(a = 2, b = -1), 0, 1); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 0.5).abs() < 1e-6,
        "the root of 2u - 1 is a half, and this said {}",
        last[1]
    );
}

/// A function handed over inside a body that is walked rather than
/// inlined is specialized all the same.
///
/// The reference air solves for a temperature with a residual that
/// calls the saturation limit, and the saturation limit solves for a
/// temperature of its own with a local function. The outer solve was
/// specialized and its residual walked, and the inner hand-over reached
/// the run as written: `unknown variable Tsub_res`. Here the inner
/// root is `sqrt(4) = 2`, so the outer one is `3 + time - 2`, which at
/// the end of the run is 1.1.
#[test]
fn a_hand_over_inside_a_walked_body_is_specialized() {
    let result = run("package P \
           partial function Scalar input Real u; output Real y; end Scalar; \
           function solve \
             input Scalar f; input Real lo; input Real hi; output Real x; \
           protected \
             Real mid; Real step; \
           algorithm \
             x := lo; \
             step := hi - lo; \
             while abs(step) > 1e-9 loop \
               step := step/2; \
               mid := x + step; \
               if f(mid) < 0 then x := mid; end if; \
             end while; \
           end solve; \
           function psub input Real T; output Real p; algorithm p := T*T; end psub; \
           function Tsub \
             input Real p; output Real T; \
           protected \
             function Tsub_res extends Scalar; input Real p; \
               algorithm y := psub(u) - p; end Tsub_res; \
           algorithm \
             T := solve(function Tsub_res(p = p), 0, 10); \
           end Tsub; \
           model M \
             function res extends Scalar; input Real p; input Real hh; \
               algorithm y := u + Tsub(p) - hh; end res; \
             Real T; \
           equation \
             T = solve(function res(p = 4, hh = 3 + time), 0, 10); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 1.1).abs() < 1e-6,
        "3 + time less the root of u^2 - 4 is 1.1 at the end, and this said {}",
        last[1]
    );
}

/// A copy made for a function handed over takes an array its handed
/// function was given as an array, wherever its call ends up standing.
///
/// `Modelica.Math.Nonlinear.Examples.solveNonlinearEquations1` hands
/// over `function fun3(p = {5, 1})`, and the copy of the solver it makes
/// is in no registry. Its call was put in for `r` and then read inside
/// `abs(r)` of an assertion as a call of scalars, so the `{5, 1}` it
/// carries refused: "an array value cannot be used where a scalar is
/// expected". Here the root of `5u - 1` is a fifth, and the run checks
/// it twice: an assertion that holds, and the value it holds of.
#[test]
fn a_copy_for_a_handed_over_function_keeps_its_array_inputs() {
    let result = run("package P \
           partial function Scalar input Real u; output Real y; end Scalar; \
           function f extends Scalar; input Real p[2]; \
             algorithm y := p[1]*u - p[2]; end f; \
           function solve \
             input Scalar g; input Real lo; input Real hi; output Real x; \
           protected \
             Real mid; Real step; \
           algorithm \
             x := lo; \
             step := hi - lo; \
             while abs(step) > 1e-12 loop \
               step := step/2; \
               mid := x + step; \
               if g(mid) < 0 then x := mid; end if; \
             end while; \
           end solve; \
           function check \
           protected Real r; \
           algorithm \
             r := solve(function f(p = {5, 1}), 0, 1); \
             assert(abs(r - 0.2) < 1e-9, \"the root of 5u - 1 is a fifth\"); \
           end check; \
           model M \
             Real x; \
           algorithm \
             when initial() then check(); end when; \
             x := abs(solve(function f(p = {5, 1}), 0, 1)); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 0.2).abs() < 1e-9,
        "the root of 5u - 1 is a fifth, and this said {}",
        last[1]
    );
}

/// The place an assignment writes may be named by a constant of the
/// package the body was written in.
///
/// The moist air writes `dddX[Water] := ...` with `Water = 1` a
/// constant of `MoistAir`. The value of an assignment was resolved
/// where the body was written and its place was not, so `Water` was
/// asked of the body's own bindings and the model refused: "the
/// subscript of `dddX` must be a whole number the compiler can see".
#[test]
fn a_package_constant_names_the_place_an_assignment_writes() {
    let result = run("package P \
           package Q \
             constant Integer Water = 1; constant Integer Air = 2; \
             function f input Real s; output Real d[2]; \
               algorithm d[Water] := 2*s; d[Air] := 3*s; end f; \
           end Q; \
           model M Real x[2]; equation x = Q.f(1 + time); \
             annotation(experiment(StopTime=1)); end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    let x1 = result
        .columns
        .iter()
        .position(|c| c == "x[1]")
        .expect("x[1]");
    let x2 = result
        .columns
        .iter()
        .position(|c| c == "x[2]")
        .expect("x[2]");
    assert!(
        (last[x1] - 4.0).abs() < 1e-9 && (last[x2] - 6.0).abs() < 1e-9,
        "at t = 1 the places are 2*2 and 3*2, and this said {} and {}",
        last[x1],
        last[x2]
    );
}

/// An output a `redeclare function extends` inherits keeps the shape
/// its base declared, and is gathered element by element.
///
/// `MoistAir.density_derX` declares nothing of its own and writes
/// `dddX[Water]` and `dddX[Air]`; the `Density[nX] dddX` is its base's.
/// The shapes were measured through a plain lookup of the base, which
/// from inside the redeclaration finds the redeclaration itself, so
/// the output had no length and the two elements were never gathered:
/// "function never assigns its output `dddX`".
#[test]
fn an_inherited_output_of_a_redeclared_function_keeps_its_shape() {
    let result = run("package P \
           partial package Base \
             constant Integer nX = 2; \
             replaceable partial function der_X input Real s; \
               output Real[nX] d; end der_X; \
           end Base; \
           package Moist extends Base; \
             redeclare function extends der_X \
               algorithm d[1] := 2*s; d[2] := 3*s; end der_X; \
           end Moist; \
           model M package Medium = Moist; Real x[2]; \
           equation x = Medium.der_X(1 + time); \
             annotation(experiment(StopTime=1)); end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    let x1 = result
        .columns
        .iter()
        .position(|c| c == "x[1]")
        .expect("x[1]");
    let x2 = result
        .columns
        .iter()
        .position(|c| c == "x[2]")
        .expect("x[2]");
    assert!(
        (last[x1] - 4.0).abs() < 1e-9 && (last[x2] - 6.0).abs() < 1e-9,
        "at t = 1 the elements are 2*2 and 3*2, and this said {} and {}",
        last[x1],
        last[x2]
    );
}

/// A body's `if` is decided by a constant of the package it was
/// written in.
///
/// The reference moist air asks `if (useDissociation == false)` with
/// `useDissociation` a `constant Boolean` of its package. Undecided,
/// both branches were merged, and `Mmix`, written only in the `else`,
/// refused as "assigned in one branch only". Here the `else` is taken:
/// at t = 1 the input is 2, `w` is {2, 4} and the answer 1 + 1/6.
#[test]
fn a_package_constant_decides_a_branch_of_a_body() {
    let result = run("package P \
           package Q \
             constant Boolean useDis = true; \
             function f input Real T; output Real u; \
             protected Real Mmix; Real w[2]; \
             algorithm \
               if (useDis == false) then u := 0; \
               else w := {T, 2*T}; Mmix := 1/(w*{1, 1}); u := Mmix + 1; \
               end if; \
             end f; \
           end Q; \
           model M Real x; equation x = Q.f(1 + time); \
             annotation(experiment(StopTime=1)); end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - (1.0 + 1.0 / 6.0)).abs() < 1e-9,
        "the else branch gives 1 + 1/6 at t = 1, and this said {}",
        last[1]
    );
}

/// What a function's base is modified with is the value of the input
/// it modifies, in the short form and the long.
///
/// `function g2 = BaseIF97.Basic.g2(final checkLimits = false)` is how
/// the moist air takes IF97's region 2 without its validity checks.
/// The short form was kept as a second name for the target and the
/// long form read the base's own default, so either way the checks
/// that had been switched off fired - on the first temperature below
/// freezing of a bracket that starts at 143 K.
#[test]
fn a_function_base_modifier_gives_the_input_its_value() {
    let result = run("model M \
           function g \
             input Real x; input Boolean check = true; output Real y; \
           algorithm \
             if check then assert(x > 10, \"the check was switched off\"); end if; \
             y := 2*x; \
           end g; \
           function short = g(final check = false); \
           function long extends g(final check = false); end long; \
           Real a = short(1 + time); \
           Real b = long(1 + time); \
           annotation(experiment(StopTime=0.1)); \
         end M;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 2.2).abs() < 1e-9 && (last[2] - 2.2).abs() < 1e-9,
        "twice 1.1 is 2.2 by either road, and this said {} and {}",
        last[1],
        last[2]
    );
}

/// The short form in a package of its own, called by its path, keeps
/// its modifier.
///
/// Declared in the model that calls it the short form happened to keep
/// the modifier on the alias road as well, so only a definition in
/// another package - where `IF97_new.g2` stands - shows the alias
/// losing it: the check that was switched off fires at the first
/// value.
#[test]
fn a_short_function_in_a_package_keeps_its_base_modifier() {
    let result = run("package U \
           package Base \
             function g \
               input Real x; input Boolean check = true; output Real y; \
             algorithm \
               if check then assert(x > 10, \"the check was switched off\"); end if; \
               y := 2*x; \
             end g; \
           end Base; \
           package New \
             function g2 = U.Base.g(final check = false); \
           end New; \
           model M \
             Real a = New.g2(1 + time); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end U;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 2.2).abs() < 1e-9,
        "twice 1.1 is 2.2, and this said {}",
        last[1]
    );
}

/// A local record whose fields its declaration settles is read by a
/// walked body with those values.
///
/// R134a writes its Helmholtz coefficients as `R134aData.Residual res`,
/// a record given every field by `extends EOSResidualCoeff(nc = 21, ns1
/// = 8, c = {...})`, and walks a loop to `res.ns1`. Carried to the walk
/// the local was bound to nothing, and the walk met `res.ns1` as a name
/// nobody declares. Here, as in R134a, the body is large enough to be
/// carried rather than inlined (at eighteen coefficients it was still
/// inlined and ran): the loop takes 2^1 + 2^3 and then nineteen ones,
/// so at the end of the run, where the argument is 2, the answer is 29.
#[test]
fn a_walked_body_reads_a_local_record_its_base_fills_in() {
    let result = run("package P \
           package Common \
             record Co \
               parameter Integer nc = 20; \
               parameter Integer ns1; \
               parameter Real[nc] t; \
               parameter Real[nc] c; \
             end Co; \
           end Common; \
           package Data \
             record Residual \
               extends Common.Co(nc = 21, ns1 = 2, \
                 t = {1, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0}, \
                 c = {0, 0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1}); \
             end Residual; \
           end Data; \
           model M \
             record Rc Real f; Real tau; end Rc; \
             function leaf \
               input Real tau; output Rc f; \
             protected \
               P.Data.Residual res; \
             algorithm \
               f.tau := abs(tau); \
               f.f := 0; \
               for i in 1:res.ns1 loop f.f := f.f + f.tau^res.t[i]; end for; \
               for i in res.ns1 + 1:21 loop f.f := f.f + res.c[i]; end for; \
             end leaf; \
             function hop \
               input Real d; output Rc f; \
             algorithm \
               f := leaf(d); \
             end hop; \
             function w \
               input Real d; output Real y; \
             protected \
               Rc f; Integer j = 0; \
             algorithm \
               while j < 1 loop f := hop(d); j := j + 1; end while; \
               y := f.f; \
             end w; \
             Real y = w(1 + time); \
           end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 29.0).abs() < 1e-9,
        "2 + 8 + 19 is 29 at the end, and this said {}",
        last[1]
    );
}

/// A function a medium only inherits, called from a body written in
/// the medium, reads the medium's redeclarations - inlined or walked.
///
/// R134a writes `R134a_liqofdT` and `derivsOf_ph`, which call
/// `setSat_T`; R134a does not redeclare `setSat_T`, and the interface's
/// body calls `saturationPressure`, which the interface left partial and
/// R134a redeclared. Nothing said the call was made in R134a: it was
/// written by the path the function has, so no mark was pushed, and the
/// interface's partial body was reached - refused inlined, and walked it
/// assigned nothing. The same shape here: `D.liq` calls `st`, which `B`
/// writes as `2*T` through `sp`. At `T = 2` the answer is 4.
#[test]
fn a_body_written_in_a_medium_calls_what_it_inherits_under_the_medium() {
    let package = "package P \
           partial package B \
             replaceable partial function sp input Real T; output Real p; end sp; \
             replaceable function st input Real T; output Real p; algorithm p := sp(T); end st; \
             replaceable function stw \
               input Real T; output Real p; \
             algorithm \
               p := 0; \
               while p < T loop p := p + sp(T); end while; \
             end stw; \
           end B; \
           package D \
             extends B; \
             redeclare function extends sp algorithm p := 2*T; end sp; \
             function inlined input Real T; output Real y; algorithm y := st(T); end inlined; \
             function walked \
               input Real T; output Real y; \
             algorithm \
               y := 0; \
               while y < T loop y := y + st(T); end while; \
             end walked; \
           end D; \
           model M \
             package Medium = P.D; \
             Real a = P.D.inlined(1 + time); \
             Real b = P.D.walked(1 + time); \
             Real c = Medium.stw(1 + time); \
           end M; \
         end P;";
    let last = run(package).rows.last().expect("a final row").clone();
    for (column, name) in [(1, "inlined"), (2, "walked"), (3, "the base's walked body")] {
        assert!(
            (last[column] - 4.0).abs() < 1e-9,
            "{name}: 2*T at T = 2 is 4, and this said {}",
            last[column]
        );
    }
}

/// A local record a walked body declares with modifiers of its own is
/// laid out with what they give it, not with zeros.
///
/// R134a's `getPhase_ph` declares `SaturationProperties sat(psat = p,
/// Tsat = 0)` and hands it to the saturation enthalpies. Walked, `sat`
/// was laid out with no binding and held zeros, the enthalpies were
/// those of zero pressure, a liquid at ten bar was taken for two phases
/// and its heat capacity answered as 0 - without a word. Here the
/// "bubble enthalpy" counts the halvings of `psat` down to one, ten for
/// a thousand, so a body at `h = 5` is below it, in phase 1, and the
/// answer is 1400; read with zeros it was 0.
#[test]
fn a_walked_body_lays_out_a_local_record_with_its_modifiers() {
    let result = run("package P \
           record Sat Real psat; Real Tsat; end Sat; \
           model M \
             function bubble \
               input Sat sat; output Real h; \
             protected Real x; \
             algorithm \
               x := sat.psat; h := 0; \
               while x >= 1 loop x := x/2; h := h + 1; end while; \
             end bubble; \
             function phase \
               input Real p; input Real h; output Real ph; \
             protected \
               Sat sat(psat = p, Tsat = 0); \
               Real hl = bubble(sat); \
             algorithm \
               ph := if h < hl then 1 else 2; \
             end phase; \
             function cp \
               input Real p; input Real h; output Real c; \
             algorithm \
               c := if phase(p, h) == 2 then 0 else 1400; \
             end cp; \
             function w \
               input Real p; input Real h; output Real y; \
             protected Real x; \
             algorithm \
               x := p; y := 0; \
               while x >= 1 loop x := x/2; y := cp(p, h); end while; \
             end w; \
             Real y = w(1000 + time, 5); \
           end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 1400.0).abs() < 1e-9,
        "a thousand halves ten times, so h = 5 is liquid and cp is 1400, and this said {}",
        last[1]
    );
}

/// A guard - a function with no outputs, called as a statement - in a
/// body the run walks is carried and walked for its checks.
///
/// R134a guards every property it reads from `p` and `T` with
/// `phaseBoundaryAssert(p, T)`. A body with no outputs was left behind
/// when bodies were carried, so the walk met the guard as a function
/// nobody had heard of. Here the guard holds while `2*(1 + time) < 3`
/// and fails at exactly t = 0.5, so a run to 0.4 ends at `3*1.4` and a
/// run to 1 stops with the guard's own words.
#[test]
fn a_guard_in_a_walked_body_is_walked_for_its_checks() {
    let model = |stop: f64| {
        format!(
            "model M \
               function guard input Real x; protected Real lim; \
               algorithm lim := 2*x; assert(lim < 3, \"the guard fired\"); end guard; \
               function f input Real x; output Real y; \
               algorithm guard(x); y := 3*x; \
                 while y > 1e9 loop y := y/2; end while; end f; \
               Real y = f(1 + time); \
               annotation(experiment(StopTime={stop})); \
             end M;"
        )
    };
    let result = run(&model(0.4));
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 4.2).abs() < 1e-9,
        "three times 1.4 is 4.2, and this said {}",
        last[1]
    );
    let refused = run_err(&model(1.0));
    assert!(
        refused.contains("the guard fired"),
        "the guard's own words, and this said {refused}"
    );
}

/// A function handed on rather than called is specialized one call
/// deeper, and a receiver handing it to itself calls its own copy.
///
/// The adaptive quadrature never calls the integrand: it hands it to
/// `quadStep`, which calls it and hands it to itself. The copy made
/// for the outer call left `f` standing where it was handed on, a
/// name the copy no longer declares, and the evaluator refused with
/// `unknown variable f`. Here `step` both calls `f` and hands it to
/// itself twice more, so the answer is three times `3*2`.
#[test]
fn a_function_handed_on_is_specialized_one_call_deeper() {
    let result = run("model M \
           partial function PF input Real u; output Real y; end PF; \
           function g extends PF; input Real A; algorithm y := A*u; end g; \
           function step \
             input PF f; input Real x; input Integer n; output Real r; \
           algorithm \
             if n <= 0 then r := f(x); else r := f(x) + step(f, x, n - 1); end if; \
           end step; \
           function outerf \
             input PF f; input Real x; output Real r; \
           algorithm r := step(f, x, 2); \
           end outerf; \
           parameter Real A = 3; \
           final parameter Real s = outerf(function g(A = A), 2); \
           Real z = s*time; \
           annotation(experiment(StopTime=1)); \
         end M;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 18.0).abs() < 1e-9,
        "three calls of 3*2 are 18, and this said {}",
        last[1]
    );
}

/// A receiver whose own input was left out keeps the handed-over
/// record's fields in their seats.
///
/// Brent's method declares `tolerance` with a default and no medium
/// writes it, so the call has three arguments where the copy declares
/// four inputs before the record's fields begin. Appended straight
/// after what the call wrote, every field landed one seat early: a
/// molar mass read as a tolerance and each NASA coefficient as its
/// neighbour. Nothing refused - the entropy of air came out fifteen
/// orders too large, and the bracket reported itself as the fault.
#[test]
fn an_omitted_default_does_not_shift_a_handed_over_record() {
    let result = run("package P \
           record Gas Real lo; Real hi; end Gas; \
           constant Gas air(lo = 2, hi = -1); \
           partial function Scalar input Real u; output Real y; end Scalar; \
           function solve \
             input Scalar f; input Real lo; input Real hi; \
             input Real tolerance = 1e-9; output Real x; \
           protected \
             Real mid; Real step; \
           algorithm \
             x := lo; \
             step := hi - lo; \
             while abs(step) > tolerance loop \
               step := step/2; \
               mid := x + step; \
               if f(mid) < 0 then x := mid; end if; \
             end while; \
           end solve; \
           model M \
             function line extends Scalar; input Gas data; \
               algorithm y := data.lo*u + data.hi; end line; \
             Real root; \
           equation \
             root = solve(function line(data = air), 0, 1); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    assert!(
        (last[1] - 0.5).abs() < 1e-6,
        "the root of 2u - 1 is a half, and this said {}",
        last[1]
    );
}

/// What a handed-over function is refused for.
#[test]
fn a_handed_over_function_says_what_it_cannot_be() {
    let why = parse_model(
        "model M function solve input Real g; output Real x; \
           algorithm x := g; end solve; \
         Real y; equation y = solve(function nowhere(a = 2)); end M;",
    )
    .expect_err("no such function")
    .message;
    assert!(
        why.contains("is handed over and is not a function"),
        "{why}"
    );
    // A function with nothing to be solved for.
    let why = parse_model(
        "model M function flat output Real y; algorithm y := 1; end flat; \
         function solve input Real g; output Real x; algorithm x := g; end solve; \
         Real y; equation y = solve(function flat()); end M;",
    )
    .expect_err("nothing to solve for")
    .message;
    assert!(why.contains("takes nothing to be solved for"), "{why}");
}

/// A redeclaration may fill in some of a function's inputs.
#[test]
fn a_redeclared_function_keeps_what_was_written_on_it() {
    // `redeclare function flowCharacteristic = quadraticFlow(
    // V_flow_nominal = {0, 0.25, 0.5}, head_nominal = {100, 60, 0})`
    // is how every pump of the standard library asks for its curve:
    // partial application written where a declaration goes. The
    // modifiers were parsed and thrown away - "set aside", said the
    // comment - so the function was called with one argument and
    // refused for missing the other.
    let result = run("package P \
           partial function Base input Real u; output Real y; end Base; \
           function quad extends Base; input Real a[2]; \
             algorithm y := a[1]*u + a[2]; end quad; \
           model Pump \
             replaceable function characteristic = Base; \
             Real y; \
           equation \
             y = characteristic(time); \
           end Pump; \
           model M \
             Pump p(redeclare function characteristic = quad(a = {2, 1})); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    // 2*0.1 + 1, with both coefficients coming from the redeclaration.
    assert!(
        (last[1] - 1.2).abs() < 1e-9,
        "the filled-in inputs did not arrive: {}",
        last[1]
    );
}

/// A walked body takes what the caller left out from its own
/// declaration, and says which input it cannot do without.
#[test]
fn a_walked_body_fills_in_what_the_caller_left_out() {
    // The water of the library asks `region_pT(p, T)` of a body whose
    // third input is a region it defaults to zero. The walk counted
    // arguments against inputs and refused - the arity of the call
    // and the shape of the frame are two different accounts, and they
    // had been kept as one.
    let result = run("package P \
           function pick input Real u; input Real gain = 3; input Real bias = 0; \
             output Real y; \
           protected \
             Real step; \
           algorithm \
             y := 0; \
             step := 1; \
             while step > u loop y := y + gain + bias; step := step/2; end while; \
           end pick; \
           model M \
             Real y = pick(0.4); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end P;");
    let last = result.rows.last().expect("a final row");
    // Two rounds of the loop at a gain of three: the default arrived.
    assert!(
        (last[1] - 6.0).abs() < 1e-9,
        "the left-out input did not take its own value: {}",
        last[1]
    );
    // And one with nothing to fall back on is refused by name.
    let why = parse_model(
        "model M function needs input Real a; input Real b; output Real y; \
           algorithm y := a + b; end needs; \
         Real y; equation y = needs(1); end M;",
    )
    .expect_err("an input nobody gave and nobody defaulted");
    assert!(
        why.message.contains("missing its argument `b`"),
        "the refusal does not name the input: {}",
        why.message
    );
}

#[test]
fn a_table_travels_whole_into_a_body_the_run_walks() {
    // The `while` hunting the next row of a table cannot be unrolled -
    // which row is next is what the run decides - so the call stands
    // and the walk answers it. The table has to arrive as a table:
    // both dimensions, every element under the two subscripts the body
    // writes.
    let model = "\
        function pick \
          input Real t[:, :]; \
          input Real now; \
          output Real y; \
          output Integer rows; \
          protected Integer at; \
        algorithm \
          at := 1; \
          while at < size(t, 1) and now >= t[at, 1] loop \
            at := at + 1; \
          end while; \
          y := t[at, 2]; \
          rows := size(t, 1); \
        end pick; \
        model M \
          parameter Real table[3, 2] = [0, 10; 1, 20; 2, 30]; \
          Real y; \
          discrete Real held; \
          discrete Real rows; \
        equation \
          when {initial(), time > 0.5} then \
            (held,rows) = pick(table, time); \
          end when; \
          y = held + rows; \
          annotation(experiment(StopTime = 1, Interval = 0.5)); \
        end M;";
    let result = run(model);
    let last = result.rows.last().unwrap();
    let at = |name: &str| last[result.columns.iter().position(|c| c == name).unwrap()];
    // At the start the hunt stops at the second row, whose value is
    // 20; the table has three rows either way.
    let held = at("held");
    let rows = at("rows");
    assert!(rows == 3.0, "rows = {rows}");
    assert!(held == 20.0 || held == 30.0, "held = {held}");
}

#[test]
fn a_constant_folds_a_wrappers_redeclared_sibling() {
    // A medium's `constant h_default = enthalpy_pT(p, T)` where the
    // body of `enthalpy_pT` is written in the partial base and calls a
    // `replaceable partial` sibling - `enthalpy(setState(p, T))` -
    // that only the package extending the base redeclares. The wrapper
    // call is bare, so nothing at the fold said under which class the
    // body's own names were to be read; the bare `enthalpy`/`setState`
    // inside resolved in the base, where they are still partial, and
    // the constant stayed a bare name. Reading it as a parameter start
    // was then refused as `cannot evaluate parameters`. The scope the
    // constant was asked from is held across the wrapper body, so the
    // redeclared siblings are found and the constant folds.
    let source = "package P \
        partial package PartialMedium \
          constant Real p_default = 100000; \
          constant Real T_default = 293.15; \
          record State Real p; Real T; Real h; end State; \
          replaceable partial function setState \
            input Real p; input Real T; output State s; end setState; \
          replaceable partial function enthalpy \
            input State s; output Real h; end enthalpy; \
          function enthalpy_pT input Real p; input Real T; output Real h; \
          algorithm h := enthalpy(setState(p, T)); end enthalpy_pT; \
          constant Real h_default = enthalpy_pT(p_default, T_default); \
        end PartialMedium; \
        package Air extends PartialMedium; \
          redeclare function extends setState \
          algorithm s := State(p = p, T = T, h = 1000*T + p/1000); end setState; \
          redeclare function extends enthalpy \
          algorithm h := s.h; end enthalpy; \
        end Air; \
        model DryAir1 \
          replaceable package Medium = PartialMedium; \
          parameter Real h_start = Medium.h_default; \
          Real x(start = h_start, fixed = true); \
        equation der(x) = 0; \
          annotation(experiment(StopTime = 1)); end DryAir1; \
        model M DryAir1 d(redeclare package Medium = Air); end M; \
      end P;";
    let result = run(source);
    // h_default = enthalpy(setState(100000, 293.15))
    //           = 1000*293.15 + 100000/1000 = 293250.
    let x = result.columns.iter().position(|c| c == "d.x").unwrap();
    assert!(
        (result.rows[0][x] - 293_250.0).abs() < 1e-6,
        "d.x = {}",
        result.rows[0][x]
    );
}

#[test]
fn a_constant_folds_a_while_loop_over_a_sibling() {
    // A package constant whose binding is a call the arithmetic round
    // cannot fold - `h_default = dsolve(target)`, where `dsolve`
    // iterates with a `while` whose trip count depends only on the
    // sibling constant `target`. The loop is decidable at translation,
    // but the call reached the fold with `target` still a bare name,
    // which the substitution under the package's scope did not resolve
    // as one of the package's own constants. Left unfolded, the call
    // reached the flat model with an argument nothing declares and the
    // parameter reading it was refused. The fix folds the settled
    // siblings into the binding first, so `dsolve(target)` becomes
    // `dsolve(16)` and the loop runs to a number.
    let source = "package P \
        function dsolve input Real target; output Real x; \
        protected Integer i = 0; Boolean found = false; Real f; \
        algorithm x := 1.0; \
          while ((i < 100) and not found) loop \
            f := x*x - target; \
            if abs(f) <= 1e-9 then found := true; end if; \
            x := x - f/(2*x); i := i + 1; \
          end while; \
        end dsolve; \
        package Medium \
          constant Real target = 16.0; \
          constant Real h_default = dsolve(target); \
        end Medium; \
        model Use \
          parameter Real h_start = Medium.h_default; \
          Real z(start = h_start, fixed = true); \
        equation der(z) = 0; \
          annotation(experiment(StopTime = 1)); end Use; \
        model M Use u; end M; \
      end P;";
    let result = run(source);
    // dsolve(16) is Newton for sqrt(16) = 4.
    let z = result.columns.iter().position(|c| c == "u.z").unwrap();
    assert!(
        (result.rows[0][z] - 4.0).abs() < 1e-6,
        "u.z = {}",
        result.rows[0][z]
    );
}

#[test]
fn a_field_of_a_record_constant_built_by_modifiers_folds() {
    // `constant FundamentalConstants Constants(R_s = 287.117, ...)` is
    // a record component with `constant` variability whose fields are
    // set by a modifier list, not by an equation. Reading
    // `Constants.R_s` asks a class named `Constants`, which is a
    // component rather than a class, so the ordinary constant road
    // bailed and the name reached the flat model bare - the true wall
    // in front of the ReferenceAir media, whose density iteration
    // starts from `p/(R_s*T)`. The fix reads the field off the record
    // constant's modifiers, or off the record's own default where the
    // modifier list leaves it out. Both are exercised.
    let source = "package P \
        record FundamentalConstants Real R_s; Real MM = 0.0289586; end FundamentalConstants; \
        package Basic \
          constant FundamentalConstants Constants(final R_s = 287.117); \
        end Basic; \
        model Use \
          parameter Real gas = Basic.Constants.R_s; \
          parameter Real molar = Basic.Constants.MM; \
          Real z(start = gas + 1000*molar, fixed = true); \
        equation der(z) = 0; \
          annotation(experiment(StopTime = 1)); end Use; \
        model M Use u; end M; \
      end P;";
    let result = run(source);
    // 287.117 from the modifier, 0.0289586 from the record default.
    let z = result.columns.iter().position(|c| c == "u.z").unwrap();
    assert!(
        (result.rows[0][z] - 316.0756).abs() < 1e-4,
        "u.z = {}",
        result.rows[0][z]
    );
}

#[test]
fn a_deep_field_of_a_record_folds_while_a_parameter_settles() {
    // A parameter reads a field of a record a function builds, and the
    // field is an arithmetic expression deeper than the compiler walks
    // - a media property is a polynomial dozens of terms deep, and the
    // air density iteration reads exactly such a field. Carried whole
    // the tree runs past MAX_DEPTH and the record call stands, so the
    // field read becomes `build(x)[1]`, an index the settler cannot
    // evaluate. At the depth guard, and only while a parameter is being
    // settled - where a number is the whole of what is wanted - the
    // deep expression is folded to its number. Gated on the parameter
    // mark: an ungated fold at the same boundary cost six equation-side
    // models that need a deep expression to stand for the run.
    let source = "package P \
        record R Real f; end R; \
        function build input Real x; output R r; protected Real t; \
        algorithm t := x; \
          for k in 1:40 loop t := t*1.01 + 1; end for; \
          r.f := t; end build; \
        function readf input Real x; output Real y; protected R r; \
        algorithm r := build(x); y := r.f; end readf; \
        model Use \
          parameter Real v = readf(2.0); \
          Real z(start = v, fixed = true); \
        equation der(z) = 0; \
          annotation(experiment(StopTime = 1)); end Use; \
        model M Use u; end M; \
      end P;";
    let result = run(source);
    // t starts at 2 and runs t := t*1.01 + 1 forty times.
    let mut expected = 2.0_f64;
    for _ in 0..40 {
        expected = expected * 1.01 + 1.0;
    }
    let z = result.columns.iter().position(|c| c == "u.z").unwrap();
    assert!(
        (result.rows[0][z] - expected).abs() < 1e-6,
        "u.z = {}, expected {expected}",
        result.rows[0][z]
    );
}

#[test]
fn a_constant_of_a_deep_iterating_medium_is_read_by_a_parameter() {
    // A medium's `constant h_default = specificEnthalpy_pT(p, T)` whose
    // body is `enthalpy(setState(p, T))`, where the medium redeclares
    // `setState` to build a state whose enthalpy divides by a density
    // computed with a Newton `while` over a polynomial deep enough that
    // the constant road cannot fold it. Read by a parameter through a
    // replaceable package - the shape of the ReferenceAir media. Without
    // the fix the parameter is refused (`nothing gives a value`); with
    // it the constant's binding is handed to the parameter's own walk,
    // arguments folded, and the enthalpy comes to a number.
    let source = "package P \
        partial package Base \
          constant Real p_default = 100000; \
          constant Real T_default = 293; \
          replaceable record State Real h; Real d; end State; \
          replaceable partial function setState \
            input Real p; input Real T; output State s; end setState; \
          replaceable partial function enthalpy \
            input State s; output Real h; end enthalpy; \
          function specificEnthalpy_pT input Real p; input Real T; output Real h; \
          algorithm h := enthalpy(setState(p, T)); end specificEnthalpy_pT; \
          constant Real h_default = specificEnthalpy_pT(p_default, T_default); \
        end Base; \
        package Air \
          extends Base; \
          record HD Real f; Real pd; end HD; \
          function helm input Real d; input Real T; output HD r; \
          protected \
            final constant Real[19] N = {0.11,0.71,0.61,0.07,0.08,0.13,0.01,0.04,0.03,0.0001,0.10,0.17,0.04,0.01,0.14,0.03,0.0002,0.014,0.009}; \
          algorithm r.f := 0; \
            for k in 1:19 loop r.f := r.f + N[k]*d^k*T^(0.001*k); end for; \
            r.pd := 287*T; end helm; \
          function density_pT input Real p; input Real T; output Real d; \
          protected Integer i=0; Boolean found=false; Real dp; HD f; \
          algorithm d := p/(287*T); \
            while ((i<100) and not found) loop \
              f := helm(d, T); \
              dp := d*287*T - p + 0.0001*f.f; \
              if abs(dp) <= 1e-6 then found := true; end if; \
              d := d - dp/f.pd; i := i+1; end while; end density_pT; \
          redeclare record extends State Real d; end State; \
          redeclare function extends setState \
          algorithm s := State(h = 1000*T + p/density_pT(p, T), d = density_pT(p, T)); end setState; \
          redeclare function extends enthalpy \
          algorithm h := s.h; end enthalpy; \
        end Air; \
        model Use \
          replaceable package Medium = Base; \
          parameter Real h = Medium.h_default; \
          Real z(start = h, fixed = true); \
        equation der(z) = 0; \
          annotation(experiment(StopTime = 1)); end Use; \
        model M Use u(redeclare package Medium = Air); end M; \
      end P;";
    let result = run(source);
    // density_pT(100000, 293) solves near 1.189; h = 1000*293 + 100000/d.
    let z = result.columns.iter().position(|c| c == "u.z").unwrap();
    assert!(
        (result.rows[0][z] - 377091.0).abs() < 5.0,
        "u.z = {}",
        result.rows[0][z]
    );
}

#[test]
fn a_walked_body_reads_a_package_record_constant_field() {
    // A body that cannot be inlined - its `for` runs to an input-given
    // bound, so the unroller leaves the call standing and the run walks
    // it - reads `Ref.Basic.Constants.R_s`, a field of a record constant
    // built by modifiers in another package. This is the shape of
    // ReferenceAir's `Helmholtz`, whose loops run to nineteen and whose
    // body reads `Constants.R_s`. The parameter road already folds such a
    // field; the walk carried none of it, so the run met a bare
    // `Constants.R_s` and every value flowing from it was a NaN. The
    // carried body now folds its class constants the way a binding does,
    // and the number reaches the walk.
    let source = "package Outer \
        package Common \
          record FundamentalConstants Real R_s; end FundamentalConstants; \
        end Common; \
        package Basic \
          constant Outer.Common.FundamentalConstants Constants(final R_s = 287.117); \
          function iterate input Real p; input Integer n; output Real y; \
          protected Real acc; \
          algorithm acc := p; \
            for k in 1:n loop acc := 0.5 * (acc + p); end for; \
            y := acc / Basic.Constants.R_s; end iterate; \
        end Basic; \
        function gasProp input Real p; input Integer n; output Real h; \
        algorithm h := Basic.iterate(p, n); end gasProp; \
        model M Real h; Real z(start = 0, fixed = true); Integer n; \
        equation n = 3; h = Outer.gasProp(101325, n); der(z) = h - z; \
          annotation(experiment(StopTime = 1)); end M; \
      end Outer;";
    let result = run(source);
    // iterate(101325, 3) settles acc at 101325; h = 101325 / 287.117.
    let h = result.columns.iter().position(|c| c == "h").unwrap();
    assert!(
        (result.rows[0][h] - 352.904913).abs() < 0.01,
        "h = {}",
        result.rows[0][h]
    );
}

#[test]
fn a_walked_body_answers_with_a_record_of_si_typed_fields() {
    // A body that cannot be inlined - its `for` runs to an input-given
    // bound - answers with a record whose fields are typed through the
    // `SI` aliases, `Density` and `Temperature`, rather than bare
    // `Real`. This is the shape of ReferenceAir's `Helmholtz`, whose
    // output `HelmholtzDerivs` is eleven such fields. The walk writes a
    // record's fields as elements of an array named for the record, but
    // only for a record of plain numbers - and the bare test for one saw
    // `SI.Temperature` (an alias of an alias of `Real`) as foreign and
    // left the record whole. The caller then asked for the third field
    // of a one-element answer and the run indexed past the end. Reading
    // the alias chain to its primitive lets the record expand, and the
    // field is read.
    let source = "package SIRec \
        package Units \
          type Density = Real(final quantity=\"Density\", final unit=\"kg/m3\"); \
          type ThermodynamicTemperature = Real(final unit=\"K\"); \
          type Temperature = ThermodynamicTemperature; \
        end Units; \
        record Derivs \
          SIRec.Units.Density d; SIRec.Units.Temperature T; Real f; \
        end Derivs; \
        function build input Real p; input Real t; input Integer n; output Derivs r; \
        algorithm r.d := p/287.0; r.T := t; r.f := 0; \
          for k in 1:n loop r.f := r.f + p; end for; end build; \
        function firstDeriv input Real p; input Real t; input Integer n; output Real f; \
        protected Derivs r; \
        algorithm r := build(p, t, n); f := r.f + r.T; end firstDeriv; \
        model M Real h; Real z(start=0, fixed=true); Integer n; \
        equation n = 2; h = firstDeriv(101325, 293, n); der(z) = h - z; \
          annotation(experiment(StopTime=1)); end M; \
      end SIRec;";
    let result = run(source);
    // firstDeriv sums p twice and adds T: 2*101325 + 293 = 202943.
    let h = result.columns.iter().position(|c| c == "h").unwrap();
    assert!(
        (result.rows[0][h] - 202943.0).abs() < 0.5,
        "h = {}",
        result.rows[0][h]
    );
}

#[test]
fn a_walked_body_reads_a_constant_array_by_index() {
    // A body that cannot be inlined - its `for` runs to an input-given
    // bound - reads a constant array declared with its numbers,
    // `constant Real[5] w = {10, 20, 30, 40, 50}`, subscripted by the
    // loop. This is the shape of every polynomial the media walk over -
    // ReferenceAir's `Helmholtz` sums thirteen `N_0[k]` and nineteen
    // `N[k]`. The walk laid such an array out at its length but filled
    // the elements with the zero of a placeholder, dropping the binding,
    // so every `w[k]` read nothing and the sum came to nothing. The
    // binding is now laid into the elements.
    let source = "package G \
        function weightedSum input Real x; input Integer n; output Real y; \
        protected constant Real[5] w = {10, 20, 30, 40, 50}; \
        algorithm y := 0; \
          for k in 1:n loop y := y + w[k] * x; end for; end weightedSum; \
        model M Real y; Real z(start=0, fixed=true); Integer n; \
        equation n = 3; y = weightedSum(2.0, n); der(z) = y - z; \
          annotation(experiment(StopTime=1)); end M; \
      end G;";
    let result = run(source);
    // (10 + 20 + 30) * 2 = 120.
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    assert!(
        (result.rows[0][y] - 120.0).abs() < 0.01,
        "y = {}",
        result.rows[0][y]
    );
}

#[test]
fn a_walked_body_assigns_a_record_answered_by_a_call_inside_a_loop() {
    // A Newton solve of the shape the media iterate their density by:
    // inside a `while`, a whole record is assigned from a call -
    // `r := helm(d)`, where `helm` answers with a `Derivs` the walk
    // holds as an array of its fields, built from a constant array - and
    // the record's fields are read back to take the next step. This is
    // ReferenceAir's `dofpT`, whose `while` runs `f := Basic.Helmholtz(d,
    // T)` and reads `f`'s fields through `Helmholtz_pT(f)`. The walk had
    // no way to spread a call's whole-record answer over the elements, so
    // `r` stayed a single unknown and the fields it should hold were
    // never written. Walking the call and laying its answer out by
    // element - and passing a whole record on as an argument - lets the
    // iteration run.
    let source = "package G \
        record Derivs Real val; Real slope; end Derivs; \
        function helm input Real d; output Derivs r; \
        protected constant Real[3] c = {2, 3, 4}; \
        algorithm r.val := 0; r.slope := 0; \
          for k in 1:3 loop r.val := r.val + c[k]*d; r.slope := r.slope + c[k]; end for; \
        end helm; \
        function solve input Real p; input Integer maxit; output Real d; \
        protected Derivs r; Integer i; Boolean found; \
        algorithm d := p; i := 0; found := false; \
          while (i < maxit) and not found loop \
            r := helm(d); \
            if abs(r.val - p) < 0.001 then found := true; \
            else d := d - (r.val - p)/r.slope; end if; \
            i := i + 1; end while; end solve; \
        model M Real d; Real z(start=0, fixed=true); Integer maxit; \
        equation maxit = 50; d = solve(90, maxit); der(z) = d - z; \
          annotation(experiment(StopTime=1)); end M; \
      end G;";
    let result = run(source);
    // helm sums c[k]*d = 9*d; the solve settles 9*d = 90, so d = 10.
    let d = result.columns.iter().position(|c| c == "d").unwrap();
    assert!(
        (result.rows[0][d] - 10.0).abs() < 0.01,
        "d = {}",
        result.rows[0][d]
    );
}

#[test]
fn a_record_constant_written_by_modifiers_is_read_through_an_extends() {
    // `constant FluidConstants[1] waterConstants(each molarMass = ...)`
    // is how the standard library states a medium's fluid data: a
    // record constant with no binding at all, every field given by a
    // modifier of the declaration. A medium then reaches it through an
    // `extends` of its interface - `extends PartialMedium(fluidConstants
    // = waterConstants)` - where the name belongs to the package the
    // medium is written inside rather than to any base of it.
    //
    // Both halves were missing. The gathering asked only for a binding,
    // so the declaration's modifiers were dropped and the constant was
    // carried with no value; and the hop from the `extends` modifier to
    // the named constant looked only in the gathered basket, which
    // holds bases and not parents. `fluidConstants[1].molarMass` reached
    // the flat model as a name nothing declares, and eighteen models of
    // Media and Fluid stood on exactly that.
    //
    // Checked as a number rather than as a flattening: the molar mass
    // has to arrive, not merely resolve.
    let source = "package Outer \
        record FluidConstants Real molarMass; Real criticalPressure; end FluidConstants; \
        constant FluidConstants[1] waterConstants( \
          each molarMass = 0.018015268, each criticalPressure = 22064000.0); \
        package Interfaces \
          constant Integer nS = 1; \
          constant Outer.FluidConstants[nS] fluidConstants; \
          model BaseProperties Real MM; \
          equation MM = fluidConstants[1].molarMass; end BaseProperties; \
        end Interfaces; \
        package Water \
          extends Outer.Interfaces(fluidConstants = waterConstants); \
        end Water; \
        model M Water.BaseProperties medium; Real z(start = 0, fixed = true); \
        equation der(z) = medium.MM; \
          annotation(experiment(StopTime = 1)); end M; \
      end Outer;";
    let result = run(source);
    let mm = result
        .columns
        .iter()
        .position(|c| c == "medium.MM")
        .unwrap();
    assert!(
        (result.rows[0][mm] - 0.018015268).abs() < 1e-9,
        "medium.MM = {}",
        result.rows[0][mm]
    );
}

#[test]
fn a_record_answered_by_a_call_hands_down_its_inherited_fields() {
    // A record three `extends` deep, built by a function and handed to
    // a parameter: the shape the Spice3 mosfets are written in, where
    // `mos1RenameParameters` answers with a record whose `IsGiven`
    // fields are declared two records above the one the declaration
    // names. Taking the fields from the record's own declarations
    // alone left the inherited ones with nothing - the value came
    // apart into more pieces than there were names to take them, and
    // the whole hand-over was dropped, so twenty models refused with
    // `parameter ... has no value` for a number their constructor had
    // already worked out.
    let result = run("model M \
           record Base Real a; end Base; \
           record Mid extends Base; Real b; end Mid; \
           record Sub extends Mid; end Sub; \
           function make input Real x; output Mid r; \
           algorithm r.a := x; r.b := 2 * x; end make; \
           parameter Sub p = make(3.0); \
           Real y; \
         equation y = p.a + p.b; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    // The inherited field as well as the record's own, by value: 3 and
    // 6, not a flattening that happened to go through.
    assert!((last[at("y")] - 9.0).abs() < 1e-12, "y = {}", last[at("y")]);
}

#[test]
fn a_field_no_branch_assigned_holds_the_start_its_record_declares() {
    // A variable of a function body starts at its `start` attribute,
    // and a field of an output record is such a variable. The Spice3
    // precalculations lean on it outright: `jfetInitEquations` assigns
    // four fields of a record of fifteen and leaves the rest at the
    // zeros their declarations name. Refusing them left twenty models
    // without a number the language had already given.
    let result = run("model M \
           record R Real a; Real c(start = 7.0); end R; \
           function make input Real x; output R r; \
           algorithm r.a := x; end make; \
           parameter R p = make(3.0); \
           Real y; \
         equation y = p.a + p.c; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    // The start the declaration names, not a zero invented here.
    assert!(
        (last[at("y")] - 10.0).abs() < 1e-12,
        "y = {}",
        last[at("y")]
    );
}

#[test]
fn a_record_assigned_whole_from_another_carries_its_fields() {
    // `out_c := in_c` and then a handful of fields written over is how
    // every Spice3 precalculation starts. The name on the right was
    // bound field by field and has no value of its own, so the copy
    // answered nothing and every field not written over was left with
    // no value at all.
    let result = run("model M \
           record R Real a; Real b; end R; \
           function make input R i; output R r; \
           algorithm r := i; r.b := 2 * i.a; end make; \
           parameter R src(a = 3.0, b = 1.0); \
           parameter R p = make(src); \
           Real y; \
         equation y = p.a + p.b; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    // `a` copied over as 3, `b` written over as 6, so 9 - and not the
    // 4 the copy's own value would have made.
    assert!((last[at("y")] - 9.0).abs() < 1e-12, "y = {}", last[at("y")]);
}

#[test]
fn a_mediums_unfoldable_constant_reaches_a_parameter_with_its_path() {
    // A medium declares `reference_h` in its interface with no value and
    // gives it one in the `extends` - a call on the steam tables, taken
    // apart by an index, which the constant road cannot fold to a
    // number. Minting the name as the flat model's own asks for a
    // number and used to refuse when there was none; what the refusal
    // let go was the *bare* name, so `reference_h` arrived in the flat
    // model with its prefix gone and nothing out there declared it.
    // That is what every Fluid model on a compressible liquid met, as
    // `nothing gives a value to reference_h`. The binding is handed on
    // instead, read under the medium the asking was made from.
    let source = "package Liq \
        type SpecificEnthalpy = Real(unit = \"J/kg\"); \
        partial package PartialFluid \
          constant Liq.SpecificEnthalpy reference_h; \
          constant Real cp_const; \
          function enth input Real T; output Real h; \
          algorithm h := reference_h + (T - 298.15) * cp_const; end enth; \
        end PartialFluid; \
        function props input Real p; input Real T; output Real[3] v; \
        algorithm v := {p * 0.001, T * 4.2, p / T}; end props; \
        package Water \
          extends Liq.PartialFluid( \
            reference_h = Liq.props(reference_p, reference_T)[2], \
            cp_const = 4181.9); \
          constant Real reference_p = 101325; \
          constant Real reference_T = 298.15; \
        end Water; \
        model Inner package Medium = Liq.Water; \
          parameter Real h_start = Medium.enth(300.0); \
          Real y(start = h_start, fixed = true); \
        equation der(y) = 0; end Inner; \
        model M Liq.Inner heater; \
          annotation(experiment(StopTime = 1)); end M; \
      end Liq;";
    let result = run(source);
    // reference_h = 298.15 * 4.2 = 1252.23, and the slope on top is
    // (300 - 298.15) * 4181.9 = 7736.515: 8988.745 in all.
    let y = result.columns.iter().position(|c| c == "heater.y").unwrap();
    assert!(
        (result.rows[0][y] - 8988.745).abs() < 0.01,
        "heater.y = {}",
        result.rows[0][y]
    );
}

#[test]
fn a_mediums_record_constant_is_read_through_the_extends_that_gave_it() {
    // The link below the one above. The medium's reference enthalpy is
    // a function of a record constant - `constant ThermodynamicState
    // state = setState_pT(reference_p, reference_T)` - and the record
    // is declared empty in the interface and given its value by the
    // `extends` of whichever medium the model chose. The record road
    // read the declaration it walked out to, which is the interface's
    // blank, and the fields arrived in the flat model as bare
    // `state.p`, `state.T`. Now the medium on the mark is asked first,
    // and the value is taken from the `extends` the way the scalar
    // road already takes it.
    let source = "package Liq \
        type SpecificEnthalpy = Real(unit = \"J/kg\"); \
        record State Real p; Real T; end State; \
        partial package PartialFluid \
          constant Liq.SpecificEnthalpy reference_h; \
          constant Real cp_const; \
          constant Liq.State state; \
          function fromState input Liq.State s; output Real h; \
          algorithm h := s.p * 0.001 + s.T; end fromState; \
          function enth input Real T; output Real h; \
          algorithm h := reference_h + (T - 298.15) * cp_const; end enth; \
        end PartialFluid; \
        package Water \
          extends Liq.PartialFluid( \
            reference_h = Liq.Water.fromState(state), \
            cp_const = 4181.9, \
            state = Liq.State(p = 101325, T = 298.15)); \
        end Water; \
        model Inner package Medium = Liq.Water; \
          parameter Real h_start = Medium.enth(300.0); \
          Real y(start = h_start, fixed = true); \
        equation der(y) = 0; end Inner; \
        model M Liq.Inner heater; \
          annotation(experiment(StopTime = 1)); end M; \
      end Liq;";
    let result = run(source);
    // reference_h = 101325*0.001 + 298.15 = 399.475, and the slope on
    // top is (300 - 298.15) * 4181.9 = 7736.515: 8135.99 in all.
    let y = result.columns.iter().position(|c| c == "heater.y").unwrap();
    assert!(
        (result.rows[0][y] - 8135.99).abs() < 0.01,
        "heater.y = {}",
        result.rows[0][y]
    );
}

#[test]
fn a_computed_array_of_records_spreads_a_call_written_for_one() {
    // The shape a quasi-static machine states its stator power in:
    // `activePower(vs, is)` sums `real(v[k] * conj(i[k]))` over the
    // phases, and `conj` is a function written for one record handed
    // an array of them. An element of the array that a model declared
    // arrives as a name - `vs[1]` - and was recognised by that; one
    // that was computed has no name left, only the fields it came out
    // as. Read by the name alone, three phasors were taken for the
    // fields of one record and the call was refused, or worse, spread
    // over the elements so that every equation of the power balance
    // named an array the flat model never declared.
    let result = run("package P record C Real re; Real im; end C; \
         function conj input C c; output C y; \
         algorithm y.re := c.re; y.im := -c.im; end conj; \
         function re input C c; output Real y; algorithm y := c.re; end re; \
         end P; \
         model M P.C vs[3]; Real r[3]; \
         equation \
         for k in 1:3 loop vs[k].re = 1.0 * k; vs[k].im = 0; end for; \
         r = P.re({P.conj(vs[k]) for k in 1:3}); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    // One, two and three, each element its own: a call spread wrongly
    // gives every element the first phasor, and one not spread at all
    // refuses the model.
    for k in 1..=3 {
        assert!((last[at(&format!("r[{k}]"))] - k as f64).abs() < 1e-12);
    }
}

#[test]
fn a_check_a_body_makes_carries_the_names_of_the_body_that_made_it() {
    // The pump characteristics of the standard library fit a quadratic
    // through three operating points: a local of the fitting function
    // squares the flow rates, and the fit is a `solve` over a matrix
    // one of whose columns is that local. `solve` asserts that the
    // system it was handed was not singular, and that check travels
    // out of the call while the names it is written in do not - so
    // the run met `V_flow_nominal2[1]`, a local of a body nobody kept,
    // and refused ten models of the library over it.
    //
    // The outputs of a body are substituted on the way out; the checks
    // it made are written in the same names and take the same
    // treatment.
    let result = run(
        "model M function dgesv_vec input Real a[:, size(a, 1)]; input Real b[size(a, 1)]; \
         output Real x[size(a, 1)]; output Integer info; \
         external \"FORTRAN 77\" dgesv(a, b, x, info); end dgesv_vec; \
         function solve input Real a[:, size(a, 1)]; input Real b[size(a, 1)]; \
         output Real x[size(a, 1)]; protected Integer info; \
         algorithm (x, info) := dgesv_vec(a, b); \
         assert(info == 0, \"the system is singular\"); end solve; \
         function fit input Real v[3]; output Real y; \
         protected Real v2[3] = {v[1]^2, v[2]^2, v[3]^2}; \
         Real c[3] = solve([ones(3), v, v2], {1, 4, 9}); \
         algorithm y := c[3]; end fit; \
         Real y; \
         equation y = fit({1, 2, 3}); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let column = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    // The points (1, 1), (2, 4) and (3, 9) lie on `x^2` exactly, so
    // the quadratic coefficient is one and the other two are nothing.
    assert!((last[column("y")] - 1.0).abs() < 1e-9, "{:?}", last);
}

#[test]
fn a_hint_about_events_inside_a_walked_body_answers_with_its_value() {
    // `smooth` and `noEvent` say something about continuity and about
    // when events may be raised, and nothing about the number. The
    // model's own equations lose them while flattening; a function
    // body is carried whole and asked for at the run, so the run is
    // where the library's `regRoot2` - written `y := smooth(2, if x >=
    // x_small then ... )` - hands one over. Answered with "unknown
    // function `smooth`", which names the wrong thing entirely: the
    // library used an operator of the language, not a function this
    // compiler had never met.
    //
    // The body is made too hard to inline on purpose. A body simple
    // enough to be substituted whole never reaches the walk, and the
    // walk is where the fault was.
    let result = run(
        "model M function g input Real x; output Real y; protected Real t; \
         algorithm t := x; while t > 10 loop t := t - 1; end while; \
         y := smooth(2, if t >= 1 then t else t * t) + noEvent(t); \
         end g; \
         Real b; \
         equation b = g(3.0 + time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let column = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    // At the stop time `t` is four, so the branch taken is `t` and
    // the whole is eight.
    assert!((last[column("b")] - 8.0).abs() < 1e-12, "{:?}", last);
}

/// A body carried out to the walk reads its package's constants and
/// puts a named argument in the seat the callee declares.
///
/// Two readings the inlining road had and the walk did not. A body
/// too large to inline names its package's constants without a path -
/// `reference_p` of a medium is written beside the functions reading
/// it - and that name reached the run with nothing giving it a value.
/// And the walk binds what it is handed by position, the name a call
/// wrote being nothing to a frame that is a list of inputs: so
/// `scaled(T = m, k = 2.0)` put each number in the other's seat,
/// which is a wrong answer rather than a refusal, and worse for it.
///
/// Both bodies hold a `while` whose trip count the run decides, which
/// is what keeps them off the inliner and on the walk where the two
/// readings live. The answer is checked rather than the flattening:
/// `2 * 300 - 1000` is minus four hundred, and the seats swapped give
/// six hundred less than nothing like it.
#[test]
fn a_walked_body_reads_its_package_and_its_named_arguments() {
    let answered = run("package Base constant Real ref_p = 1000.0; \
         function scaled input Real k; input Real T; output Real h; \
         protected Real n; \
         algorithm n := T; while n > T loop n := n - 1; end while; \
         h := k * n - ref_p; end scaled; \
         function solve input Real T; output Real y; \
         protected Real m; \
         algorithm m := T; while m > T loop m := m - 1; end while; \
         y := scaled(T = m, k = 2.0); end solve; \
         end Base; \
         model M Real y; equation y = Base.solve(300.0); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let y = answered
        .columns
        .iter()
        .position(|c| c == "y")
        .expect("the model's one variable");
    assert_eq!(answered.rows.last().unwrap()[y], -400.0);
}

/// The value of `y` at the first row of a model's run.
fn first_y(source: &str) -> f64 {
    let result = run(source);
    let y = result
        .columns
        .iter()
        .position(|c| c == "y")
        .expect("the model's `y`");
    result.rows[0][y]
}

#[test]
fn a_row_written_with_a_colon_on_the_left_is_every_element_of_it() {
    // `A[1, :] := ...` is how a companion matrix is built, and the
    // colon is the whole width the declaration gave. Each element
    // lands on its own place: 2 + 3 * 100 + 10 * 1000.
    let y = first_y(
        "model Colon
           function f
             input Real p[3];
             output Real y;
           protected
             Real A[2, 2];
           algorithm
             A[1, :] := {p[1], p[2]};
             A[2, :] := {p[3], 10};
             y := A[1, 2] + A[2, 1] * 100 + A[2, 2] * 1000;
           end f;
           Real y = f({1, 2, 3});
           annotation(experiment(StopTime=0.01, Interval=0.01));
         end Colon;",
    );
    assert_eq!(y, 10302.0);
}

#[test]
fn scalar_of_a_length_is_that_length() {
    // `n = scalar(size(b)) - 1` is how the media write the last index
    // of a grid, and a slice bounded by it is a slice of known length:
    // `b[2:n]` of four elements is the second and the third.
    let y = first_y(
        "model Scal
           function f
             input Real x;
             input Real b[:];
             output Real y;
           protected
             Integer n = scalar(size(b)) - 1;
           algorithm
             y := sum(b[2:n]) + x;
           end f;
           Real y = f(time, {1, 2, 4, 8});
           annotation(experiment(StopTime=0.01, Interval=0.01));
         end Scal;",
    );
    assert_eq!(y, 6.0);
}

#[test]
fn a_record_handed_by_name_is_the_record_handed_in_order() {
    // `eta(state = s)` is `eta(s)`: the body reads the field it was
    // given, and 2 * sqrt(4) is what comes back.
    let y = first_y(
        "model Top
           record S
             Real T;
             Real p;
           end S;
           function eta
             input S state;
             output Real e;
           algorithm
             e := 2 * sqrt(state.T);
           end eta;
           S s(T = 4 + time, p = 1);
           Real y = eta(state = s);
           annotation(experiment(StopTime=0.01, Interval=0.01));
         end Top;",
    );
    assert_eq!(y, 4.0);
}

#[test]
fn a_record_local_of_a_body_has_the_values_its_declaration_gives() {
    // A table of coefficients kept as a record local: the base sizes
    // the array, the extending record fills it, and the body reads it
    // by element. 2 * 10 + 3.
    let y = first_y(
        "model Id
           record Base
             parameter Integer nc = 5;
             parameter Real[nc] a;
           end Base;
           record Ideal
             extends Base(nc = 3, a = {1, 2, 3});
           end Ideal;
           function f
             input Real x;
             output Real y;
           protected
             Ideal id;
           algorithm
             y := id.a[2] * x + id.a[3];
           end f;
           Real y = f(time + 10);
           annotation(experiment(StopTime=0.01, Interval=0.01));
         end Id;",
    );
    assert_eq!(y, 23.0);
}

/// The value of `name` at the last point of a run.
fn last_of(result: &SimResult, name: &str) -> f64 {
    let at = result.columns.iter().position(|c| c == name).unwrap();
    result.rows.last().unwrap()[at]
}

/// Compile under the table-media readings held back, and say what was
/// refused - at compiling or at running.
fn refused_held_back(source: &str) -> String {
    let _held = oxidelica_parser::hold_back_table_media_here();
    let model = match parse_model(source) {
        Ok(model) => model,
        Err(e) => return e.message,
    };
    match compile(&model) {
        Err(e) => e.to_string(),
        Ok(compiled) => match compiled.simulate() {
            Err(e) => e.to_string(),
            Ok(_) => panic!("should have been refused with the readings held back"),
        },
    }
}

/// A medium whose state is named by the extends clause rather than
/// written in the medium.
const REDECLARED_STATE: &str = "package P \
     partial package Base \
       replaceable record State end State; \
       replaceable partial function visc input State state; output Real eta; end visc; \
       replaceable function mk input Real T; output State state; end mk; \
     end Base; \
     record Props Real T; Real p; end Props; \
     package Med \
       extends Base(redeclare record State = Props); \
       redeclare function extends visc algorithm eta := 2*state.T; end visc; \
       redeclare function extends mk algorithm state := State(T = T, p = 1e5); end mk; \
     end Med; \
     model M \
       package Medium = Med; \
       Medium.State state = Medium.mk(300); \
       Real eta = Medium.visc(state); \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
     end M; \
     end P;";

#[test]
fn a_state_the_extends_clause_redeclares_is_the_state_the_functions_take() {
    // `extends PartialMedium(redeclare record ThermodynamicState =
    // Common.BaseProps_Tpoly)` is how the incompressible media say what
    // their state is. Read from the base alone the state was the
    // interface's empty record, and a function taking it was told it
    // takes nothing: `dynamicViscosity is missing its argument state`.
    let result = run(REDECLARED_STATE);
    assert_eq!(last_of(&result, "eta"), 600.0);
    assert!(
        refused_held_back(REDECLARED_STATE).contains("is missing its argument `state`"),
        "the reading is what the number stands on"
    );
}

/// A least-squares fit the way the standard library writes one: a
/// Vandermonde matrix handed to LAPACK's `dgelsy`.
const LEAST_SQUARES: &str = "package L \
     function dgelsy_vec input Real A[:, :]; input Real b[size(A, 1)]; input Real rcond = 0.0; \
       output Real x[max(size(A, 1), size(A, 2))] = cat(1, b, zeros(max(nrow, ncol) - nrow)); \
       output Integer info; output Integer rank; \
       protected Integer nrow = size(A, 1); Integer ncol = size(A, 2); Integer nrhs = 1; \
       Integer nx = max(nrow, ncol); Integer lwork = 10; Real work[10]; \
       Real Awork[size(A, 1), size(A, 2)] = A; Integer jpvt[size(A, 2)] = zeros(ncol); \
       external \"FORTRAN 77\" dgelsy(nrow, ncol, nrhs, Awork, nrow, x, nx, jpvt, rcond, rank, \
         work, lwork, info); \
     end dgelsy_vec; \
     function leastSquares input Real A[:, :]; input Real b[size(A, 1)]; \
       output Real x[size(A, 2)]; protected Integer info; Integer rank; \
       Real xx[max(size(A, 1), size(A, 2))]; \
       algorithm (xx, info, rank) := dgelsy_vec(A, b, 1e-13); x := xx[1:size(A, 2)]; \
       assert(info == 0, \"the fit failed\"); \
     end leastSquares; \
     function fitting input Real u[:]; input Real y[size(u, 1)]; input Integer n; \
       output Real p[n + 1]; protected Real V[size(u, 1), n + 1]; \
       algorithm V[:, n + 1] := ones(size(u, 1)); \
       for j in n:-1:1 loop V[:, j] := {u[i] * V[i, j + 1] for i in 1:size(u, 1)}; end for; \
       p := leastSquares(V, y); \
     end fitting; \
     model M \
       Real p[2] = fitting({0, 1, 2, 3}, {1, 3.5, 5, 7.5}, 1); \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
     end M; \
     end L;";

#[test]
fn a_least_squares_fit_is_answered_here() {
    // The points lie about the line 2.1 u + 1.1 and not on it: the
    // normal equations give a slope of 21/10 and an intercept of 11/10
    // exactly, which is the answer LAPACK gives as well. A system that
    // was merely solved rather than fitted would not come out so.
    let result = run(LEAST_SQUARES);
    assert!((last_of(&result, "p[1]") - 2.1).abs() < 1e-12);
    assert!((last_of(&result, "p[2]") - 1.1).abs() < 1e-12);
    assert!(
        refused_held_back(LEAST_SQUARES).contains("FORTRAN 77"),
        "held back, the name goes back to being one nobody answers for"
    );
}

/// LAPACK's singular value decomposition as the standard library
/// declares it, a matrix whose values are known, and a body that asks
/// it for a norm in a call standing on its own.
const SINGULAR_VALUES: &str = "package S \
     function dgesvd input Real A[:, :]; \
       output Real sigma[min(size(A, 1), size(A, 2))]; \
       output Real U[size(A, 1), size(A, 1)] = zeros(size(A, 1), size(A, 1)); \
       output Real VT[size(A, 2), size(A, 2)] = zeros(size(A, 2), size(A, 2)); \
       output Integer info; \
       protected Integer m = size(A, 1); Integer n = size(A, 2); \
       Real Awork[size(A, 1), size(A, 2)] = A; \
       Integer lwork = max(1, 5*size(A, 1) + 5*size(A, 2)); \
       Real work[max(1, 5*size(A, 1) + 5*size(A, 2))]; \
       external \"FORTRAN 77\" dgesvd(\"A\", \"A\", m, n, Awork, m, sigma, U, m, VT, n, \
         work, lwork, info); \
     end dgesvd; \
     function mnorm input Real A[:, :]; output Real r; \
       protected Real s[min(size(A, 1), size(A, 2))]; Real U[size(A, 1), size(A, 1)]; \
       Real VT[size(A, 2), size(A, 2)]; Integer info; \
       algorithm (s, U, VT, info) := dgesvd(A); r := max(s); \
     end mnorm; \
     function show input Real x; algorithm assert(x > 0, \"shown\"); end show; \
     function check output Boolean ok = false; protected Real As[2, 2]; \
       algorithm As := [3, 0; 4, 5]; \
       show(mnorm(As)); \
       ok := abs(mnorm(As) - sqrt(45)) < 1e-12; \
     end check; \
     model M \
       Real s[2]; Real U[2, 2]; Real VT[2, 2]; Integer info; \
       Real t[2]; Real W[2, 2]; Real WT[3, 3]; Integer info2; \
       Boolean ok; \
     equation \
       (s, U, VT, info) = dgesvd([3, 0; 4, 5]); \
       (t, W, WT, info2) = dgesvd([0, 2, 0; 1, 0, 0]); \
     algorithm \
       when initial() then ok := check(); end when; \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
     end M; \
     end S;";

#[test]
fn a_singular_value_decomposition_is_answered_here() {
    // `[3, 0; 4, 5]` has `A^T A = [25, 20; 20, 25]`, whose eigenvalues
    // are 45 and 5: the singular values are their roots, largest first.
    let result = run(SINGULAR_VALUES);
    assert!((last_of(&result, "s[1]") - 45f64.sqrt()).abs() < 1e-12);
    assert!((last_of(&result, "s[2]") - 5f64.sqrt()).abs() < 1e-12);
    assert_eq!(last_of(&result, "info"), 0.0);
    // The factors put back together give the matrix, whatever signs
    // the vectors took: `A[i, j] = sum U[i, k] s[k] VT[k, j]`.
    let a = [[3.0, 0.0], [4.0, 5.0]];
    for (i, row) in a.iter().enumerate() {
        for (j, want) in row.iter().enumerate() {
            let got: f64 = (1..=2)
                .map(|k| {
                    last_of(&result, &format!("U[{},{k}]", i + 1))
                        * last_of(&result, &format!("s[{k}]"))
                        * last_of(&result, &format!("VT[{k},{}]", j + 1))
                })
                .sum();
            assert!((got - want).abs() < 1e-12, "A[{i},{j}] = {got}");
        }
    }
    // Wider than tall: two values, and the third right vector is the
    // one the matrix sends to nothing.
    assert!((last_of(&result, "t[1]") - 2.0).abs() < 1e-12);
    assert!((last_of(&result, "t[2]") - 1.0).abs() < 1e-12);
    assert!((last_of(&result, "WT[3,3]").abs() - 1.0).abs() < 1e-12);
    // And the norm through it, asked for by a call standing on its
    // own as well as by an assignment.
    assert_eq!(last_of(&result, "ok"), 1.0);
}

/// A rank worked out by a `while` over the singular values of a matrix
/// written in a body, the way `nullSpace` works out its own, and a
/// decomposition of a wide matrix of less than full rank.
const RANK_BY_SINGULAR_VALUES: &str = "package R \
     function dgesvd input Real A[:, :]; \
       output Real sigma[min(size(A, 1), size(A, 2))]; \
       output Real U[size(A, 1), size(A, 1)] = zeros(size(A, 1), size(A, 1)); \
       output Real VT[size(A, 2), size(A, 2)] = zeros(size(A, 2), size(A, 2)); \
       output Integer info; \
       protected Integer m = size(A, 1); Integer n = size(A, 2); \
       Real Awork[size(A, 1), size(A, 2)] = A; \
       Integer lwork = max(1, 5*size(A, 1) + 5*size(A, 2)); \
       Real work[max(1, 5*size(A, 1) + 5*size(A, 2))]; \
       external \"FORTRAN 77\" dgesvd(\"A\", \"A\", m, n, Awork, m, sigma, U, m, VT, n, \
         work, lwork, info); \
     end dgesvd; \
     function rank input Real A[:, :]; output Integer r; output Integer info; \
       protected Real s[2]; Real U[2, 2]; Real VT[4, 4]; Integer i = 2; \
       algorithm (s, U, VT, info) := dgesvd(A); r := 0; \
       while i > 0 loop if s[i] > 1e-10 then r := i; i := 0; end if; i := i - 1; \
       end while; \
     end rank; \
     function check output Integer r; output Integer info; \
       protected Real A[2, 4] = [1, 2, 1, 2; 2, 4, 2, 4]; \
       algorithm (r, info) := rank(A); \
     end check; \
     model M Integer r; Integer info; \
     algorithm when initial() then (r, info) := check(); end when; \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
     end M; \
     end R;";

#[test]
fn a_rank_is_worked_out_of_the_singular_values_of_a_written_matrix() {
    // `[1, 2, 1, 2; 2, 4, 2, 4]` is one row twice over: rank one, and
    // the decomposition converges although three of its four columns
    // are turned down to rounding.
    let result = run(RANK_BY_SINGULAR_VALUES);
    assert_eq!(last_of(&result, "r"), 1.0);
    assert_eq!(last_of(&result, "info"), 0.0);
}

/// LAPACK's eigenvalues of a Hessenberg matrix and its fit held to
/// equations, declared as the standard library declares them, and
/// asked both by an equation and by a body the run walks.
const HESSENBERG_AND_HELD_FIT: &str = "package H \
     function dhseqr input Real H[:, size(H, 1)]; input Boolean eigenValuesOnly = true; \
       input String compz = \"N\"; input Real Z[:, :] = H; \
       output Real alphaReal[size(H, 1)]; output Real alphaImag[size(H, 1)]; \
       output Integer info; output Real Ho[:, :] = H; output Real Zo[:, :] = Z; \
       output Real work[3*max(1, size(H, 1))]; \
       protected Integer n = size(H, 1); String job = if eigenValuesOnly then \"E\" else \"S\"; \
       Integer ilo = 1; Integer ihi = n; Integer ldh = max(n, 1); \
       Integer lwork = 3*max(1, size(H, 1)); \
       external \"FORTRAN 77\" dhseqr(job, compz, n, ilo, ihi, Ho, ldh, alphaReal, alphaImag, \
         Zo, ldh, work, lwork, info); \
     end dhseqr; \
     function dgglse_vec input Real A[:, :]; input Real c[size(A, 1)]; \
       input Real B[:, size(A, 2)]; input Real d[size(B, 1)]; \
       output Real x[size(A, 2)]; output Integer info; \
       protected Integer nrow_A = size(A, 1); Integer nrow_B = size(B, 1); \
       Integer ncol_A = size(A, 2); Real Awork[size(A, 1), size(A, 2)] = A; \
       Real Bwork[size(B, 1), size(A, 2)] = B; Real cwork[size(A, 1)] = c; \
       Real dwork[size(B, 1)] = d; Integer lwork = 50; Real work[50]; \
       external \"FORTRAN 77\" dgglse(nrow_A, ncol_A, nrow_B, Awork, nrow_A, Bwork, nrow_B, \
         cwork, dwork, x, work, lwork, info); \
     end dgglse_vec; \
     function largest input Real H[:, size(H, 1)]; output Real r; \
       protected Real re[size(H, 1)]; Real im[size(H, 1)]; Integer info; \
       algorithm (re, im, info) := dhseqr(H); r := max(re) + info; \
     end largest; \
     function check output Real r; protected Real C[3, 3]; \
       algorithm C := [2, 1, 0.5; 1, 0, 0; 0, 1, 0]; r := largest(C); \
     end check; \
     function roots input Real p[:]; output Real z[size(p, 1) - 1, 2]; \
       protected Integer n = size(p, 1) - 1; Real A[size(p, 1) - 1, size(p, 1) - 1]; \
       Real re[size(p, 1) - 1]; Real im[size(p, 1) - 1]; Integer info; \
       algorithm A[1, :] := -p[2:n + 1]/p[1]; \
       A[2:n, :] := [identity(n - 1), zeros(n - 1)]; \
       (re, im, info) := dhseqr(A); z := [re, im]; \
     end roots; \
     function held output Real left; \
       protected Real p[4] = {2, -4, -2, -1}; Real z[3, 2]; Real re; Real im; Real was; \
       algorithm z := roots(p); left := 0; \
       for i in 1:3 loop re := 0; im := 0; \
         for j in 1:4 loop was := re; re := was*z[i, 1] - im*z[i, 2] + p[j]; \
           im := was*z[i, 2] + im*z[i, 1]; end for; \
         left := left + sqrt(re^2 + im^2); \
       end for; \
       assert(abs(left) < 1e-13, \"not roots\"); \
     end held; \
     model M \
       Real re[3]; Real im[3]; Integer info; Real x[2]; Integer info2; Real r; Real left; \
     equation \
       (re, im, info) = dhseqr([2, 1, 0.5; 1, 0, 0; 0, 1, 0]); \
       (x, info2) = dgglse_vec([1, 0; 0, 1; 1, 1], {1, 2, 4}, [1, -1], {0.5}); \
     algorithm \
       when initial() then r := check(); left := held(); end when; \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
     end M; \
     end H;";

#[test]
fn hessenberg_eigenvalues_and_a_fit_held_to_equations_are_answered_here() {
    let result = run(HESSENBERG_AND_HELD_FIT);
    let is = |name: &str, want: f64| {
        let got = last_of(&result, name);
        assert!((got - want).abs() < 1e-12, "{name} = {got} against {want}");
    };
    // The roots of `2 z^3 - 4 z^2 - 2 z - 1`, by its companion matrix.
    is("re[1]", 2.483682570698014);
    is("im[1]", 0.0);
    is("re[2]", -0.24184128534900592);
    is("im[2]", 0.37792428248764653);
    is("im[3]", -0.37792428248764653);
    is("info", 0.0);
    is("r", 2.483682570698014);
    // Every root put back into its polynomial, checked by the body that
    // asked for them.
    assert!(last_of(&result, "left") < 1e-13);
    // The nearest to three rows among those with `x - y = 1/2`.
    is("x[1]", 25.0 / 12.0);
    is("x[2]", 19.0 / 12.0);
    is("info2", 0.0);
    // Both were handed nothing but numbers, so neither is left for the
    // run: a call left standing carries its matrix to every place that
    // reads it, and a body that raises a root to a power is refused for
    // the depth of what is under it.
    let flat = format!("{:?}", parse_model(HESSENBERG_AND_HELD_FIT).unwrap());
    assert!(!flat.contains("dhseqr") && !flat.contains("dgglse"));
}

/// A matrix handed to an input whose default is empty: the balancing
/// of the standard library takes `B[size(A, 1), :] = fill(0.0,
/// size(A, 1), 0)` and answers with `Bs[size(A, 1), size(B, 2)]`.
const HANDED_OVER_DEFAULT: &str = "package H \
     function scaled input Real A[:, size(A, 1)]; \
       input Real B[size(A, 1), :] = fill(0.0, size(A, 1), 0); \
       output Real Bs[size(A, 1), size(B, 2)]; \
       algorithm Bs := B; Bs[1, :] := Bs[1, :]*2; \
     end scaled; \
     model M \
       Real Bs[2, 2] = scaled([1, 0; 0, 1], [1, 2; 3, 4]); \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
     end M; \
     end H;";

#[test]
fn a_shape_handed_in_outranks_the_default_of_the_input() {
    // Read from the default, `B` had no columns and neither had `Bs`,
    // which was then handed two values for a row of nothing.
    let result = run(HANDED_OVER_DEFAULT);
    assert_eq!(last_of(&result, "Bs[1,2]"), 4.0);
    assert_eq!(last_of(&result, "Bs[2,1]"), 3.0);
}

/// A medium's coefficients fitted from a table in matrix brackets, by
/// a function its base brought into view with an import.
const TABLE_MEDIUM: &str = "package T \
     package Fns \
       function scaled input Real u[:]; input Integer n; output Real y[n]; \
         algorithm for i in 1:n loop y[i] := 2*u[i]; end for; end scaled; \
       function dot input Real a[:]; input Real b[:]; input Real k; output Real y = 0.0; \
         algorithm for i in 1:size(a, 1) loop y := y + k*a[i] + b[i]; end for; end dot; \
     end Fns; \
     partial package Base \
       import F = T.Fns; \
       constant Real tab[:, 2]; \
       constant Boolean has = not (size(tab, 1) == 0); \
       final constant Real c[:] = if has then F.scaled(tab[:, 2], 3) else zeros(3); \
       final constant Real inv[:] = if has then 1 ./ tab[:, 1] else zeros(3); \
       function total input Real k; output Real y; algorithm y := F.dot(c, inv, k); end total; \
     end Base; \
     package Med extends Base(tab = [1, 1; 2, 3; 4, 5]); end Med; \
     model M \
       package Medium = Med; \
       Real y = Medium.total(10); \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
     end M; \
     end T;";

#[test]
fn a_medium_fits_its_coefficients_from_a_table_in_matrix_brackets() {
    // The table-based media write every table in matrix brackets, pick
    // between a fit and `zeros` on whether a table was given, and call
    // the fit by a name their base imported - which the medium that
    // extends the base does not have in view. Each of
    // those was a wall of its own; together they are what the numbers
    // stand on. `c` is 2, 6, 10 and `inv` is 1, 1/2, 1/4, so ten of the
    // one and one of the other is 181.75.
    let result = run(TABLE_MEDIUM);
    assert_eq!(last_of(&result, "y"), 181.75);
    let why = refused_held_back(TABLE_MEDIUM);
    assert!(why.contains("c is of shape []"), "{why}");
}

#[test]
fn an_output_declared_with_a_value_holds_it_from_the_start_of_the_body() {
    // `Polynomials.integralValue` declares `output Real integral = 0.0`
    // and builds the integral up in a loop that reads it. With nothing
    // seeded the first reading carried the body's own name out, and the
    // run refused `unknown variable integral`.
    let source = "model M \
         function iv input Real p[:]; input Real u; output Real integral = 0.0; \
           protected Integer n = size(p, 1); \
           algorithm for j in 1:n loop integral := u*(p[j]/(n - j + 1) + integral); end for; \
         end iv; \
         Real T(start = 1); Real z = iv({2, 1}, T); \
         equation der(T) = 1; \
         annotation(experiment(StopTime = 1, Interval = 1)); \
         end M;";
    let result = run(source);
    // The integral of 2u + 1 from nothing to two is six.
    assert!((last_of(&result, "z") - 6.0).abs() < 1e-9);
    assert!(refused_held_back(source).contains("integral"));
}

#[test]
fn a_local_array_is_sized_by_a_single_local_worked_out_before_it() {
    // `Colors.ColorMaps.jet` writes `Real d = ...; Real v[:] = d:d:1`:
    // the array is written against what was handed to the arrays, and
    // a single local was kept only among the singles, so the range
    // carried the name `d` and had no length. A quarter up to one is
    // four elements summing to two and a half, in every one of the
    // eight rows the call fills.
    let source = "model M \
         function f input Integer n; output Real y[n]; \
           protected Real d = 0.25; Real v[:] = 0 + d:d:1; \
           algorithm y := fill(sum(v), n); \
         end f; \
         parameter Real c[8] = f(8); \
         Real z = c[3]*(1 + time); \
         annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
         end M;";
    let result = run(source);
    assert!((last_of(&result, "z") - 2.5 * 1.01).abs() < 1e-9);
}

#[test]
fn a_model_written_inside_a_package_reads_what_the_package_extends_with() {
    // `Media.Examples.TwoPhaseWater` extends the medium with `final
    // ph_explicit = true` and declares its example models inside itself.
    // The interface's equations ask for the constant by name, and a
    // model reached with no dotted head had nothing holding the package
    // that gave it a value: the run refused `unknown variable bp.flag`.
    // Under the package, the flag is true and `x` is one more than time.
    let source = "package P1 \
         partial package Base constant Boolean flag; \
           model BP Real x; equation if flag then x = 1 + time; else x = 2 + time; end if; end BP; \
         end Base; \
         extends Base(final flag = true); \
         model T BP bp; annotation(experiment(StopTime = 0.01, Interval = 0.01)); end T; \
         end P1;";
    let result = run(source);
    assert!((last_of(&result, "bp.x") - 1.01).abs() < 1e-9);
}

#[test]
fn a_table_in_matrix_brackets_is_counted_along_either_side() {
    // `hasDensity = not (size(tableDensity, 1) == 0)` is how a
    // table-based medium says it was given a table; the width is asked
    // the same way. A dimension past the second says nothing and the
    // name is left for whoever can read it.
    let source = "package S \
         package Med constant Real tab[:, 2] = [1, 1; 2, 3; 4, 5]; \
           constant Integer rows = size(tab, 1); constant Integer cols = size(tab, 2); \
           function f input Real k; output Real y; algorithm y := k*rows + cols; end f; \
         end Med; \
         model M Real y = Med.f(10); \
           annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M; \
         end S;";
    assert_eq!(last_of(&run(source), "y"), 32.0);
    assert!(refused_held_back(source).contains("unknown variable `rows`"));
}

/// The table-based media's `u = h - reference_p/d`, shrunk: the
/// constant is the medium's own, named bare in `BaseProperties`.
const REFERENCE_PRESSURE: &str = "package U \
     type Pressure = Real(unit = \"Pa\"); \
     type Density = Real(unit = \"kg/m3\"); \
     type SpecificEnthalpy = Real(unit = \"J/kg\"); \
     partial package PM \
       constant Pressure reference_p = 101325; \
       constant Real factor(unit = \"1\") = 2; \
       partial model BP Density d; SpecificEnthalpy h; SpecificEnthalpy u; \
         Real twice; end BP; \
     end PM; \
     package TB \
       extends PM(reference_p = 1.013e5); \
       model BaseProperties extends BP; \
       equation u = h - reference_p/d; d = 1000; h = 4000; \
         twice = factor*d; end BaseProperties; \
     end TB; \
     model M TB.BaseProperties medium; \
       parameter Real pressure(unit = \"Pa\") = TB.reference_p; \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M; \
   end U;";

#[test]
fn a_medium_constant_an_equation_names_bare_keeps_its_unit() {
    // What the medium's `extends` gave it, not the interface's 101325:
    // 4000 - 101300/1000.
    let result = run(REFERENCE_PRESSURE);
    assert!((last_of(&result, "medium.u") - 3898.7).abs() < 1e-9);
    // A dimensionless constant has nothing a name would keep, and stays
    // the digit it was.
    assert!((last_of(&result, "medium.twice") - 2000.0).abs() < 1e-9);
    // A parameter's road wants the number, and gets it.
    let model = parse_model(REFERENCE_PRESSURE).unwrap();
    let pressure = model
        .components
        .iter()
        .find(|c| c.name == "pressure")
        .unwrap();
    assert_eq!(
        pressure.binding,
        Some(oxidelica_parser::Expr::Number(101300.0))
    );
    let minted = model
        .components
        .iter()
        .find(|c| c.name == "U.TB.reference_p")
        .expect("the constant became a name of the flat model");
    assert_eq!(minted.unit.as_deref(), Some("Pa"));
    assert!(!model.components.iter().any(|c| c.name == "U.TB.factor"));

    // Held back, the digit arrives without its unit and the equation
    // is refused for a mismatch it does not have.
    let _held = oxidelica_parser::hold_back_enclosing_mint_here();
    let refused = match parse_model(REFERENCE_PRESSURE) {
        Err(e) => e.message,
        Ok(model) => compile(&model)
            .map(|_| String::new())
            .unwrap_or_else(|e| e.to_string()),
    };
    assert!(
        refused.contains("cannot subtract `medium.h` (m2.s-2) and `101300 / medium.d`"),
        "{refused}"
    );
}

#[test]
fn a_record_constant_settled_through_a_bare_sibling_keeps_its_number() {
    // An ideal gas's `data.R_s` is written on the package's own
    // `R_NASA`, named bare. Settling it wants the number: a name in
    // its place leaves the field with no value at all, which is how
    // four models were lost when the bare road first learned to mint.
    let source = "package V \
         type SpecificHeatCapacity = Real(unit = \"J/(kg.K)\"); \
         record DataRecord Real MM(unit = \"kg/mol\"); SpecificHeatCapacity R_s; end DataRecord; \
         package Data \
           constant Real R_NASA(unit = \"J/(mol.K)\") = 8.314472; \
           constant DataRecord gas(MM = 0.044, R_s = R_NASA/0.044); \
         end Data; \
         package Gas \
           constant DataRecord data = Data.gas; \
           model BaseProperties SpecificHeatCapacity R_s; Real T(unit = \"K\") = 300; \
             Real u(unit = \"J/kg\"); \
           equation R_s = data.R_s; u = R_s*T; end BaseProperties; \
         end Gas; \
         model M Gas.BaseProperties medium; \
           annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M; \
       end V;";
    let result = run(source);
    assert!((last_of(&result, "medium.R_s") - 8.314472 / 0.044).abs() < 1e-9);
}

/// A medium whose `extends` moves a constant its interface already
/// gave a value, read in the body of a function the medium inherits.
const MOVED_REFERENCE: &str = "package W \
     partial package Base \
       constant Real reference_T(unit = \"K\") = 298.15; \
       replaceable function density \
         input Real T(unit = \"K\"); output Real d(unit = \"kg/m3\"); \
       end density; \
     end Base; \
     partial package Linear \
       extends Base; \
       constant Real beta(unit = \"1/K\"); \
       constant Real reference_d(unit = \"kg/m3\"); \
       redeclare function extends density \
       algorithm d := (1 - (T - reference_T)*beta)*reference_d; \
       end density; \
     end Linear; \
     package Cold \
       extends Linear(reference_T = 278.15, beta = 2.5713e-4, reference_d = 997.05); \
     end Cold; \
     model M \
       replaceable package Medium = Base; \
       Real d2(unit = \"kg/m3\") = Medium.density(Medium.reference_T); \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
     end M; \
     model Test extends M(redeclare package Medium = Cold); end Test; \
   end W;";

#[test]
fn a_constant_a_medium_moved_is_the_one_its_inherited_body_reads() {
    // At the reference temperature the density is the reference
    // density. The body read the interface's 298.15 against the
    // argument's 278.15 and came to 1002.18 - twenty kelvin of
    // expansion that nobody wrote, with no refusal to say so.
    let result = run(MOVED_REFERENCE);
    assert!(
        (last_of(&result, "d2") - 997.05).abs() < 1e-9,
        "{}",
        last_of(&result, "d2")
    );
}

#[test]
fn a_derivative_rule_over_an_array_argument_is_seeded_element_by_element() {
    // `h_pTX(p, T, X)` of moist air says `derivative = h_pTX_der`, and
    // `X` is an array. Its seed was one array standing where a number
    // belongs, and every moist-air medium was refused for its default
    // enthalpy. The rule here is ten times the true derivative, so the
    // number says the rule was used and not the body taken apart. At
    // x = 2, h = 2 * 0.02 + 0.99 = 1.03, and the rule gives
    // 10 * (1 * 0.02 + 2 * 0.01) = 0.4 where the true rate is 0.04.
    let result = run("model M \
           function f input Real p; input Real X[:]; output Real h; \
           algorithm h := p*X[1] + X[2]; annotation(derivative = f_der); end f; \
           function f_der input Real p; input Real X[:]; input Real dp; \
             input Real dX[:]; output Real dh; \
           algorithm dh := 10*(dp*X[1] + p*dX[1] + dX[2]); end f_der; \
           Real x(start = 1, fixed = true); \
           Real h = f(x, {0.01*x, 0.99}); Real v = der(h); \
         equation der(x) = 1; \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    assert!(
        (last_of(&result, "h") - 1.03).abs() < 1e-6,
        "{}",
        last_of(&result, "h")
    );
    assert!(
        (last_of(&result, "v") - 0.4).abs() < 1e-6,
        "{}",
        last_of(&result, "v")
    );
}

#[test]
fn a_record_constant_of_the_callers_package_is_handed_over_as_its_record() {
    // Moist air writes `constant DataRecord steam = SingleGasesData.H2O`
    // beside `h_pTX`, which hands `data = steam` to the ideal gas
    // enthalpy. The bare name was read from the scope of the function
    // being called, where nothing declares it, and the body carried
    // `steam.R_s` into a flat model that has no such variable.
    let result = run("model M \
           package Data record R Real a; Real b; end R; \
             constant R H2O = R(a = 2, b = 3); end Data; \
           package Pk constant Data.R r = Data.H2O; \
             function g input Data.R d; input Real x; output Real y; \
             algorithm y := d.a * x + d.b; end g; \
             function f input Real x; output Real y; \
             algorithm y := g(d = r, x = x); end f; \
           end Pk; \
           Real h = Pk.f(time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    assert!(
        (last_of(&result, "h") - 5.0).abs() < 1e-9,
        "{}",
        last_of(&result, "h")
    );
}

#[test]
fn the_range_of_a_loop_in_an_algorithm_counts_a_package_constant() {
    // The trace substance sensor walks `for i in 1:Medium.nC` in its
    // initial algorithm to find its substance. The range was the one
    // part of a statement nobody put the package's constants into.
    let result = run("model M \
           package Pk constant Integer nC = 2; end Pk; \
           model S replaceable package Medium = Pk; Integer ind; \
           algorithm ind := -1; \
             for i in 1:Medium.nC loop ind := i; end for; end S; \
           S s; \
           annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M;");
    assert!((last_of(&result, "s.ind") - 2.0).abs() < 1e-12);
}

/// A specialized copy handed an array on an array input answers one
/// number, not one per element.
///
/// `MoistAir.T_phX` hands Brent's method `function f_nonlinear(p = p,
/// h = h, X = X[1:nXi])`, and the copy made of it takes the mass
/// fractions as `Real[:] X`. The copy lives outside the registry, so
/// the call reached the road of an ordinary scalar function and was
/// spread over a vector of one: the temperature came back as `{T}`,
/// and a density `p/(R*T)` over it was refused for having an array as
/// its divisor. The root of `1000 u (1 + X[1]) = 300000` at `X[1] =
/// 0.01` is `300000/1010`, and that is the number this asks for.
#[test]
fn a_specialized_copy_takes_an_array_input_whole() {
    let result = run("package P \
           partial function Scalar input Real u; output Real y; end Scalar; \
           function solve \
             input Scalar f; input Real lo; input Real hi; output Real x; \
           protected \
             Real mid; Real step; \
           algorithm \
             x := lo; \
             step := hi - lo; \
             while abs(step) > 1e-9 loop \
               step := step/2; \
               mid := x + step; \
               if f(mid) < 0 then x := mid; end if; \
             end while; \
           end solve; \
           model M \
             function g extends Scalar; input Real h; input Real X[:]; \
               algorithm y := 1000*u*(1 + X[1]) - h; end g; \
             function T_hX input Real h; input Real X[:]; output Real T; \
               algorithm T := solve(function g(h = h, X = X[1:1]), 190, 647); end T_hX; \
             Real Xi[1] = {0.01}; \
             Real T; \
             Real d; \
           equation \
             T = T_hX(300000, Xi); \
             d = 1e5/(287*T); \
             annotation(experiment(StopTime=0.1)); \
           end M; \
         end P;");
    let at = |name: &str| {
        let column = result
            .columns
            .iter()
            .position(|held| held == name)
            .unwrap_or_else(|| panic!("no column {name} in {:?}", result.columns));
        result.rows.last().expect("a final row")[column]
    };
    let expected = 300000.0 / 1010.0;
    assert!(
        (at("T") - expected).abs() < 1e-5,
        "the root is {expected}, and this said {}",
        at("T")
    );
    assert!((at("d") - 1e5 / (287.0 * expected)).abs() < 1e-6);
}

/// A record field whose length is a name is bound element by element
/// when the record is an element of an array.
///
/// A medium's state declares `X[nX]`, and the length was measured
/// against an empty table: `nX` answered nothing, the field fell out of
/// the list bound one by one, and a body inlined for `st[1]` read
/// `state.X[1]` with nothing bound to it. The name reached the flat
/// model, which declares no `state`, and was refused there. A record
/// handed by a plain name was spared only because that road binds the
/// bare name as well. `287 (1 - 0.01) + 461 (0.01)` is `288.74`.
#[test]
fn a_record_field_with_a_named_length_is_bound_through_an_element() {
    let result = run("model M \
           package P \
             constant Integer nX = 2; \
             record S Real p; Real X[nX]; end S; \
             function gc input S state; output Real R; \
               algorithm R := 287*(1 - state.X[1]) + 461*state.X[1]; end gc; \
           end P; \
           P.S st[1](p = {1e5}, X = {{0.01, 0.99}}); \
           Real R; \
         equation \
           R = P.gc(st[1]); \
           annotation(experiment(StopTime=0.1)); \
         end M;");
    let column = result
        .columns
        .iter()
        .position(|held| held == "R")
        .expect("a column for R");
    let last = result.rows.last().expect("a final row")[column];
    assert!((last - 288.74).abs() < 1e-9, "R came to {last}");
}

/// An array that reaches the evaluator from a walked body says which
/// expression of which body brought it. The refusal used to show the
/// array alone - `{-7.86, 1.84, ...}` for five moist-air models - and
/// which body had written it was a guess. The innermost expression is
/// the one named, once, and the body it stands in beside it.
#[test]
fn an_array_in_a_walked_body_is_refused_with_its_address() {
    let why = run_err(
        "model M function f input Real x; output Real y; protected Real i; \
           algorithm i := 0; while i < x loop i := i + 1; end while; \
           y := {x, 1}*{1, 1}*{1, 1}; end f; \
         Real y; equation y = f(time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    assert!(why.contains("an array reached the evaluator"), "{why}");
    assert!(
        why.contains("standing in `({x, 1} * {1, 1}) * {1, 1}`"),
        "{why}"
    );
    assert!(why.contains("of the walked body `M.f`"), "{why}");
    assert_eq!(why.matches("standing in").count(), 1, "{why}");
}

/// `Real a[:] = {2, 3, 5}` in a walked body is three numbers, as long
/// as its binding. The water's saturation pressure declares Wagner's
/// six coefficients this way, and the walk took the whole literal for
/// one number. `2 + 3 x + 5 x^2` at `x = 1` is 10.
#[test]
fn a_local_sized_by_a_colon_takes_the_length_of_its_binding() {
    let result = run("model M function f input Real x; output Real y; \
           protected Real a[:] = {2, 3, 5}; Real i; \
           algorithm i := 0; while i < x loop i := i + 1; end while; \
           y := a[1] + a[2]*x + a[3]*x*x; end f; \
         Real y; equation y = f(time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let column = result.columns.iter().position(|c| c == "y").unwrap();
    assert_eq!(result.rows.last().unwrap()[column], 10.0);
}

/// Three things moist air's `h_pTX` needs of a walked body, all at
/// once: a call written inside a list travels with the body that
/// writes it, a record constant of the package handed by its bare name
/// goes over as its fields, and an input left out takes the default
/// its own function wrote, read where that function was written. With
/// `a = 2`, `b[2] = 4`, the default offset `k = 10` and `z = 100`, at
/// `x = 1` the call is `2 + 4 + 10 + 100 = 116`, and the list product
/// adds the one: 117.
#[test]
fn a_walked_body_hands_a_package_record_to_a_call_inside_a_list() {
    let result = run("model M \
           package Data record R Real a; Real b[2]; end R; \
             constant R base(a = 2, b = {3, 4}); end Data; \
           package P \
             constant Data.R c = Data.base; \
             constant Real k = 10; \
             function g input Data.R d; input Real x; input Real off = k; input Real z; \
               output Real y; algorithm y := d.a*x + d.b[2] + off + z; end g; \
             function f input Real x; output Real y; protected Real i; \
               algorithm i := 0; while i < x loop i := i + 1; end while; \
               y := {g(d = c, x = x, z = 100), 1}*{1, x}; end f; \
           end P; \
           Real y; equation y = P.f(time); \
           annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let column = result.columns.iter().position(|c| c == "y").unwrap();
    assert_eq!(result.rows.last().unwrap()[column], 117.0);
}

#[test]
fn a_walked_body_reads_its_record_and_its_calls_in_the_bindings_of_its_locals() {
    // The pressure losses of the standard library's bends work out
    // every coefficient as a protected local bound on the input record
    // - `frac_RD = R_0/d_hyd` - and on library functions -
    // `Re_lam_leave = ... Modelica.Math.exp(...)`. A body walked rather
    // than inlined had only its statements renamed and searched: the
    // record field went to the run under the spelling the frame does
    // not hold, and the function the binding called was never carried
    // out with the body. A loop counted by the time is what keeps this
    // one from being inlined.
    let result = run("package P \
           package Lib function exp input Real u; output Real y; \
             algorithm y := .exp(u); annotation(Inline = true); end exp; end Lib; \
           record Geo Real d; Real R; end Geo; \
           function dp input Geo g; input Real m; output Real y; \
           protected Real frac = g.R / g.d; \
             Real boost = P.Lib.exp(if frac > 2 then 1 else 0); Integer k; \
           algorithm y := 0; k := 0; \
             while k < m loop y := y + boost * frac * m / 2; k := k + 1; end while; \
             annotation(Inline = false); end dp; \
           model M parameter Geo g(d = 0.1, R = 0.5); \
             Real small = dp(Geo(d = g.d, R = g.R), 2 + time); \
             annotation(experiment(StopTime = 1, Interval = 1)); end M; end P;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    // At the end the loop runs three times, each adding e * 5 * 3 / 2.
    let expected = 3.0 * std::f64::consts::E * 5.0 * 3.0 / 2.0;
    let got = result.rows.last().unwrap()[at("small")];
    assert!((got - expected).abs() < 1e-9, "{got} against {expected}");
}

#[test]
fn a_record_input_handed_on_whole_keeps_the_instance_it_belongs_to() {
    // A bend of the standard library takes its geometry as a record and
    // hands it straight on to the pressure-loss function the run walks:
    // `m_flow := dp_curvedOverall_MFLOW(geometry, ...)`. Inlined into
    // the component, the bare `geometry` was left unbound and reached
    // the flat model without the instance it belongs to, a name nothing
    // declares. A loop counted by the input keeps the callee walked.
    let result = run("package G record Geo Real d; Real R; end Geo; \
           function g input Geo geo; input Real dp; output Real m; \
           protected Integer k; \
           algorithm m := 0; k := 0; \
             while k < dp loop m := m + geo.R / geo.d; k := k + 1; end while; \
             annotation(Inline = false); end g; \
           function f input Real dp; input Geo geometry; output Real m; \
           algorithm m := g(geometry, dp); end f; \
           model Fit parameter Geo geometry(d = 0.1, R = 0.5); Real m; input Real dp; \
           equation m = f(dp, geometry); end Fit; \
           model M Fit fitting1(dp = 2 + time); \
             annotation(experiment(StopTime = 1, Interval = 1)); end M; end G;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    // Three passes at the end, each adding 0.5 / 0.1.
    let got = result.rows.last().unwrap()[at("fitting1.m")];
    assert!((got - 15.0).abs() < 1e-9, "{got}");
}

#[test]
fn a_function_filled_in_by_a_redeclaration_reads_the_names_of_whoever_wrote_it() {
    // A controlled pump of the standard library fills in its
    // characteristic where it extends the partial pump: `extends
    // PartialPump(redeclare function flowCharacteristic =
    // quadraticFlow(V_flow_nominal = {0, V_flow_op, 1.5*V_flow_op}))`.
    // The redeclaration already wears the flat name `pump.V_flow_op`
    // when it is written, and taking the component's prefix a second
    // time named `pump.pump.V_flow_op`, which nothing declares. The
    // same holds for a redeclaration written on the component, where
    // the name belongs to the model around it.
    let source = |pump: &str| {
        format!(
            "package P \
               function line input Real x; input Real a[2]; output Real y; \
               algorithm y := a[1] + a[2] * x; end line; \
               partial model Base replaceable function fc = line(a = {{1, 1}}); \
                 parameter Real d = fc(2.0); end Base; \
               model Extending extends Base(redeclare replaceable function fc = \
                 line(a = {{k, 2 * k}})); parameter Real m = 3; \
                 final parameter Real k = m / 2; end Extending; \
               model Plain replaceable function fc = line(a = {{1, 1}}); \
                 parameter Real d = fc(2.0); end Plain; \
               model M parameter Real k = 1.5; {pump} Real z; \
                 equation z = pump.d * (1 + time); \
                 annotation(experiment(StopTime = 1, Interval = 1)); end M; end P;"
        )
    };
    for pump in [
        "Extending pump;",
        "Plain pump(redeclare function fc = line(a = {k, 2 * k}));",
    ] {
        let result = run(&source(pump));
        let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
        // k + 2k * 2 with k = 1.5.
        let got = result.rows[0][at("z")];
        assert!((got - 7.5).abs() < 1e-12, "`{pump}`: {got}");
    }
}

/// A pipe handed its length as the name of its holder's parameter.
const LENGTH_HANDED_AS_A_NAME: &str = "model HX2 \
     partial model Base \
       parameter Integer n = 2; \
       parameter Real dheights[n]; \
       Real y = sum(dheights) * time; \
     end Base; \
     model Pipe \
       extends Base(final dheights = h * dxs); \
       parameter Real h = 2; \
       final parameter Real[n] dxs = fill(1/n, n); \
     end Pipe; \
     model Holder \
       parameter Integer nNodes = 4; \
       Pipe p(n = NODES); \
     end Holder; \
     Holder hx(nNodes = 5); \
     annotation(experiment(StopTime = 1, Interval = 0.5)); \
   end HX2;";

#[test]
fn a_length_handed_as_the_holders_name_measures_the_base() {
    // A heat exchanger hands each pipe `n = nNodes`, and the pipe
    // hands its base `final dheights = height_ab*dxs`, where `dxs[n]`
    // is a declaration of the pipe. What reaches the pipe is the
    // holder's name, whose number had settled one floor up but not
    // under the pipe's own; so `dxs` had no length, the product came
    // back whole, and every element of `dheights` was tied to the
    // whole array. Five heights of 2/5 sum to 2, and so do four of
    // 2/4: the number written and the name handed must agree.
    for handed in ["5", "nNodes"] {
        let source = LENGTH_HANDED_AS_A_NAME.replace("NODES", handed);
        let result = run(&source);
        assert!(
            (last_of(&result, "hx.p.y") - 2.0).abs() < 1e-9,
            "n = {handed}"
        );
    }
}

#[test]
fn a_check_in_a_branch_not_taken_holds_its_fire() {
    // An `else` is taken only where no condition before it held, and
    // what it checks is guarded by that. Left bare, the check fired at
    // the first step although the `elseif` above it was the branch
    // every point of the run takes. The `elseif` itself is guarded by
    // the branches before it too: its check must not fire where the
    // first branch was taken.
    let result = run("model NI \
           function h input Real u; input Real p = 2; output Real y = 0; \
           algorithm \
             if u >= 10 then y := 1; \
             elseif p >= 1.5 then y := 2*u; \
             else assert(false, \"no branch\"); end if; \
           end h; \
           function g input Real u; output Real y = 0; \
           algorithm \
             if u >= 2 then y := u; \
             elseif u >= 1 then assert(u < 2, \"shadowed\"); y := -u; \
             else y := 0; end if; \
           end g; \
           Real s; Real r; \
         equation s = h(time + 3); r = g(time + 3); \
         annotation(experiment(StopTime = 1.0, Interval = 0.1)); end NI;");
    assert!(result.terminated.is_none());
    let s = result.columns.iter().position(|c| c == "s").unwrap();
    let r = result.columns.iter().position(|c| c == "r").unwrap();
    let time = result.columns.iter().position(|c| c == "time").unwrap();
    for row in &result.rows {
        assert!((row[s] - 2.0 * (row[time] + 3.0)).abs() < 1e-9, "{row:?}");
        assert!((row[r] - (row[time] + 3.0)).abs() < 1e-9, "{row:?}");
    }
}

/// The three roads a modifier takes more than one level down, each
/// naming an array of records declared after the component it lands in.
/// `size(v, 1)` of that array is four; before, the array reached the
/// body with no length and the answer was the number of fields of one
/// record, three, with nothing said. So the value is `v[1].b + 10*4`,
/// and a three in its place is the old silence.
fn an_array_named_two_levels_down(holder: &str) -> String {
    format!(
        "model T \
         record R Real a; Real b; Real c; end R; \
         function fr input R v[:]; output Real y; \
           algorithm y := v[1].b + 10*size(v, 1); end fr; \
         model PB0 Real p; end PB0; \
         model PB1 extends PB0; end PB1; \
         model B replaceable PB0 pb; end B; \
         model M {holder} R vr[4]; \
           equation for i in 1:4 loop vr[i].a = i; vr[i].b = 2*i; vr[i].c = 3*i; end for; \
         end M; \
         M u; \
         annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
         end T;"
    )
}

#[test]
fn an_array_of_records_named_two_modifiers_down_keeps_its_length() {
    let result = run(&an_array_named_two_levels_down("B b(pb(p = fr(vr)));"));
    assert!((last_of(&result, "u.b.pb.p") - (2.0 + 10.0 * 4.0)).abs() < 1e-9);
}

#[test]
fn an_array_of_records_named_through_an_extends_keeps_its_length() {
    let result = run(&an_array_named_two_levels_down(
        "extends B(pb(p = fr(vr)));",
    ));
    assert!((last_of(&result, "u.pb.p") - (2.0 + 10.0 * 4.0)).abs() < 1e-9);
}

#[test]
fn an_array_of_records_named_in_a_redeclaration_keeps_its_length() {
    // How the slip-ring machines write their rotor power:
    // `extends Machine(redeclare PowerBalanceIMS powerBalance(final
    // powerRotor = activePower(vr, ir)))`.
    let result = run(&an_array_named_two_levels_down(
        "extends B(redeclare PB1 pb(p = fr(vr)));",
    ));
    assert!((last_of(&result, "u.pb.p") - (2.0 + 10.0 * 4.0)).abs() < 1e-9);
}

/// The generator of the standard library, as its own package writes
/// it: a draw is `external "C"`, and the first state is built by a
/// Modelica loop that draws ten times. Shared by the tests below.
const XORSHIFT64STAR: &str = "function random input Integer stateIn[2]; output Real result; \
       output Integer stateOut[2]; \
       external \"C\" ModelicaRandom_xorshift64star(stateIn, stateOut, result); \
     end random; \
     function initialState input Integer localSeed; input Integer globalSeed; \
       output Integer state[2]; protected Real r; \
     algorithm state := {localSeed, globalSeed}; \
       for i in 1:10 loop (r, state) := random(state); end for; \
     end initialState;";

#[test]
fn a_walked_body_answers_an_external_call_written_here() {
    // `initialState` cannot be written out where the seed is settled
    // only at the start of the run, so it is walked - and the body it
    // calls ten times has no statements at all, only `external "C"`.
    // The walk used to lay out that body's outputs, run no statements
    // and answer with them unassigned, and the start fell to zero, or
    // it refused. The answer is ten draws of xorshift64* from {614657,
    // 30020}, worked out independently of this compiler.
    let result = run(&format!(
        "model W {XORSHIFT64STAR} \
         parameter Integer ls(fixed = false); \
         discrete Integer st[2](start = initialState(ls, 30020)); \
         initial equation ls = 614657; \
         equation when sample(0, 0.1) then st = pre(st); end when; \
         annotation(experiment(StopTime = 0.2, Interval = 0.1)); end W;"
    ));
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let first = &result.rows[0];
    assert_eq!(first[at("st[1]")], 427651634.0);
    assert_eq!(first[at("st[2]")], 603884885.0);
}

#[test]
fn a_walked_answer_of_a_number_and_an_array_fills_both_targets() {
    // `(r, s) = random(pre(s))` where `random` is itself walked: a
    // number and then an array of two, laid end to end. Walking such a
    // body was refused outright, as a mixture of shapes nobody could
    // take apart - but the array's length is written in the
    // declaration, so every reader knows where the number ends and the
    // array starts. Each place is checked against the draw after the
    // ten that seeded the state.
    let result = run(&format!(
        "model T {XORSHIFT64STAR} \
         function step input Integer s[2]; output Real r; output Integer next[2]; \
           protected Integer k; \
         algorithm k := 0; next := s; r := 0; \
           while k < 1 loop (r, next) := random(next); k := k + 1; end while; \
         end step; \
         parameter Integer ls(fixed = false); \
         discrete Integer s[2](start = initialState(ls, 30020)); \
         discrete Real r(start = 0); \
         initial equation ls = 614657; \
         equation when sample(0.05, 1) then (r, s) = step(pre(s)); end when; \
         annotation(experiment(StopTime = 0.1, Interval = 0.1)); end T;"
    ));
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    assert_eq!(last[at("s[1]")], 179407653.0);
    assert_eq!(last[at("s[2]")], 1483008893.0);
    assert!(
        (last[at("r")] - 0.698959362134558).abs() < 1e-15,
        "{}",
        last[at("r")]
    );
}

#[test]
fn a_walked_body_reads_a_length_its_package_states() {
    // The library's generators declare `state[nState]`, with `nState` a
    // constant of their package. The walk's frame has never heard of a
    // package's constants, so a length carried as the name laid the
    // output out as one number and the first state reached the
    // evaluator as the array `{localSeed, globalSeed}`. The numbers are
    // the same ten draws as above.
    let result = run("package G constant Integer nState = 2; \
         function random input Integer stateIn[nState]; output Real result; \
           output Integer stateOut[nState]; \
           external \"C\" ModelicaRandom_xorshift64star(stateIn, stateOut, result); \
         end random; \
         function initialState input Integer localSeed; input Integer globalSeed; \
           output Integer state[nState]; protected Real r; \
         algorithm state := {localSeed, globalSeed}; \
           for i in 1:10 loop (r, state) := random(state); end for; \
         end initialState; end G; \
         model P parameter Integer ls(fixed = false); \
         discrete Integer st[2](start = G.initialState(ls, 30020)); \
         initial equation ls = 614657; \
         equation when sample(0, 0.1) then st = pre(st); end when; \
         annotation(experiment(StopTime = 0.2, Interval = 0.1)); end P;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let first = &result.rows[0];
    assert_eq!(first[at("st[1]")], 427651634.0);
    assert_eq!(first[at("st[2]")], 603884885.0);
}

/// A medium that gives its own composition, and a model of the
/// interface reading it from inside.
const MEDIUM_ARRAY_INSIDE: &str = "package G \
     partial package Base \
       constant Integer nS = 1; constant Integer nX = nS; \
       constant Real r[nX] = fill(1/nX, nX); \
       replaceable model BP Real q[nX] = r; end BP; \
     end Base; \
     package Mix extends Base(nS = 2, r = {0.768, 0.232}); end Mix; \
     model M \
       package Medium = Mix; \
       Medium.BP medium; \
       annotation(experiment(StopTime = 0.01, Interval = 0.01)); \
     end M; \
     end G;";

#[test]
fn a_constant_array_the_medium_gives_is_the_one_its_models_read() {
    // `CombustionAir` extends the mixture interface with `reference_X =
    // {0.768, 0.232}`, and `BaseProperties` is written inside the
    // interface. Read by scope alone the list was the interface's
    // `fill(1/nX, nX)` with the medium's length - `{1, 1}`, a
    // composition summing to two, and no word said about it.
    let result = run(MEDIUM_ARRAY_INSIDE);
    assert_eq!(last_of(&result, "medium.q[1]"), 0.768);
    assert_eq!(last_of(&result, "medium.q[2]"), 0.232);
}

/// A body that hands a record built from its input to another body,
/// called from a body whose own local has the input's name.
const NAMESAKE_THROUGH_TWO_BODIES: &str = "package Namesake \
     record R Real re; Real im; end R; \
     function swap input R c1; output R c2; algorithm c2 := R(-c1.im, c1.re); end swap; \
     function wrap input R c1; output R c2; algorithm c2 := swap(R(c1.re + 10, c1.im)); end wrap; \
     function f input Real x; output Real re; output Real im; \
       protected R c1; R res; \
       algorithm c1 := R(x, 1); res := wrap(c1); re := res.re; im := res.im; end f; \
     model M Real a; Real b; equation (a, b) = f(5); \
       annotation(experiment(StopTime = 0, Interval = 0.1)); end M; \
     end Namesake;";

#[test]
fn a_callers_local_named_like_the_callees_input_is_substituted_once() {
    // `wrap` binds its `c1.re` to the caller's `c1.re`, hands `swap`
    // the record `R(c1.re + 10, c1.im)`, and gets back `c1.re + 10`
    // in the caller's spelling. Substituted a second time the caller's
    // `c1.re` was taken for `wrap`'s own and the ten was added twice:
    // 25 where 15 is right. The complex `cos` of the standard library
    // is written this way and answered `0.199 - 0.310i` for `cos(1 +
    // i)`, which is `0.834 - 0.989i`.
    let result = run(NAMESAKE_THROUGH_TWO_BODIES);
    assert_eq!(last_of(&result, "a"), -1.0);
    assert_eq!(last_of(&result, "b"), 15.0);
}

/// A loop the model decides keeps a body from being inlined, so each of
/// these is walked by the run - the road the R134a medium takes.
const WALKED: &str = "protected Real s; algorithm s := p; \
     while s > 100 loop s := s/2; end while;";

/// A named argument to a call left standing in the flat model reaches
/// the walk in the seat the callee declares. The walk binds by position,
/// and the name used to reach it whole and be refused as a subscript.
#[test]
fn a_named_argument_of_a_flat_call_is_seated_for_the_walk() {
    let result = run(&format!(
        "model M function f input Real p; input Real q = 2; output Real y; \
           {WALKED} y := s + q; end f; \
         Real x = f(p = 1 + time); Real z = f(1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;"
    ));
    // At t = 1 the input is 2, and the default `q` adds 2.
    assert_eq!(last_of(&result, "x"), 4.0);
    assert_eq!(last_of(&result, "z"), 4.0);
}

/// A record local declared `sat(psat = p, Tsat = 0)` takes its field
/// from the body's input and goes whole to a walked call as its fields.
#[test]
fn a_record_local_given_by_an_input_reaches_a_walked_call() {
    let result = run("model M record Sat Real psat; Real Tsat; end Sat; \
         function hl input Sat sat; output Real y; protected Real s; \
           algorithm y := 2*sat.psat + sat.Tsat; s := y; \
           while s > 100 loop s := s/2; end while; end hl; \
         function g input Real p; output Real y; \
           protected Sat sat(psat = p, Tsat = 3); Real h = hl(sat); \
           algorithm y := h; end g; \
         Real x = g(1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    assert_eq!(last_of(&result, "x"), 7.0);
}

/// A walked body's table of constants is laid into its frame, its rows
/// can be cut and handed on, and a grid is measured by
/// `scalar(size(b))` - how the R134a splines are evaluated.
#[test]
fn a_walked_body_reads_a_row_of_its_own_table() {
    let result = run(&format!(
        "model M function ev input Real x; input Real c[4]; output Real y; \
           algorithm y := c[1] + x*(c[2] + x*(c[3] + x*c[4])); end ev; \
         function fi input Real x; input Real[:] b; output Integer i; \
           protected Integer n = scalar(size(b)) - 1; \
           algorithm i := 1; while i < n and x >= b[i + 1] loop i := i + 1; end while; end fi; \
         function g input Real p; output Real y; \
           protected constant Real k[:, :] = {{{{1, 2, 3, 4}}, {{5, 6, 7, 8}}}}; \
           constant Real br[:] = {{0, 1.5, 3}}; Integer i; \
           {WALKED} i := fi(p, br); y := ev(p, k[i, 1:4]) + k[i, 2]; end g; \
         Real x = g(1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;"
    ));
    // At p = 2 the second row: 5 + 12 + 28 + 64 = 109, and k[2, 2] = 6.
    assert_eq!(last_of(&result, "x"), 115.0);
}

/// A record local the body writes to is not bound whole before the body
/// runs: the whole would keep the value its declaration gave, and the
/// walked call would read the old field. Refusing is allowed; the old
/// field's 7 is not.
#[test]
fn a_record_local_the_body_writes_is_not_bound_whole() {
    let source = "model M record Sat Real psat; Real Tsat; end Sat; \
         function hl input Sat sat; output Real y; protected Real s; \
           algorithm y := 2*sat.psat + sat.Tsat; s := y; \
           while s > 100 loop s := s/2; end while; end hl; \
         function g input Real p; output Real y; \
           protected Sat sat(psat = p, Tsat = 3); \
           algorithm sat.psat := 10*p; y := hl(sat); end g; \
         Real x = g(1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;";
    let answer = compile(&parse_model(source).unwrap())
        .map_err(|e| e.to_string())
        .and_then(|model| model.simulate().map_err(|e| e.to_string()));
    if let Ok(result) = answer {
        assert_eq!(last_of(&result, "x"), 43.0);
    }
}

/// A walked body builds its record with the record's constructor, the
/// value of one field a call to another walked body - how the reference
/// air writes `ThermodynamicState(d = d, T = T, h = specificEnthalpy_dT(d,
/// T), ...)`. The constructor is written out as the fields and the call
/// inside the named argument is named the way the run knows it.
#[test]
fn a_walked_body_builds_its_record_with_the_constructor() {
    let result = run(&format!(
        "model M record St Real d; Real h; end St; \
         function hh input Real p; output Real h; {WALKED} h := 3*s; end hh; \
         function mk input Real p; output St state; {WALKED} \
           state := St(d = s, h = hh(s)); end mk; \
         St st = mk(1.2 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;"
    ));
    assert!((last_of(&result, "st.d") - 2.2).abs() < 1e-12);
    assert!((last_of(&result, "st.h") - 6.6).abs() < 1e-12);
}

/// A list of a body's own constants written out as an argument - the
/// reference air hands a polynomial `{b[5], b[4], ..., b[1]}` - has each
/// element read from the frame.
#[test]
fn a_walked_body_hands_on_a_list_of_its_constants() {
    let result = run(&format!(
        "model M function ev input Real[:] c; input Real u; output Real y; \
           algorithm y := 0; for j in 1:size(c, 1) loop y := y*u + c[j]; end for; end ev; \
         function g input Real p; output Real y; \
           protected final constant Real[3] b = {{1, 2, 3}}; {WALKED} \
           y := ev({{b[3], b[2], b[1]}}, s); end g; \
         Real x = g(1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;"
    ));
    // 3*4 + 2*2 + 1 at s = 2.
    assert_eq!(last_of(&result, "x"), 17.0);
}

/// A call written as the value of a named argument inside a walked body
/// is a call all the same, and is named the way the run knows it: left
/// under the bare name it was written with, the walk had never heard of
/// it.
#[test]
fn a_call_inside_a_named_argument_of_a_walked_body_is_known() {
    let result = run(&format!(
        "model M package P \
           function hh input Real p; output Real h; {WALKED} h := 3*s; end hh; \
           function add input Real p; input Real b; output Real y; {WALKED} y := s + b; end add; \
           function g input Real p; output Real y; {WALKED} y := add(p = s, b = hh(s)); end g; \
         end P; \
         Real x = P.g(1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;"
    ));
    // 2 + 3*2 at t = 1.
    assert_eq!(last_of(&result, "x"), 8.0);
}

/// A table of components takes an array modifier one entry per cell.
/// Cut along the outer axis alone, a list of rows was never as long as
/// the four cells, every cell was handed the whole table, and each
/// record field fell back to its default: 1 everywhere, silently.
#[test]
fn a_table_of_components_takes_its_modifier_cell_by_cell() {
    let result = run("model M record Cell parameter Real Q = 1; end Cell; \
         model One parameter Cell cd; Real y = cd.Q * time; end One; \
         parameter Cell a0(Q = 2); parameter Cell b0(Q = 5); \
         One cell[2, 2](cd = {{a0, b0}, {b0, a0}}); \
         model Two parameter Real q = 1; Real y = q * time; end Two; \
         Two plain[2, 2](q = {{2, 5}, {5, 2}}); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    for (name, want) in [
        ("[1,1]", 2.0),
        ("[1,2]", 5.0),
        ("[2,1]", 5.0),
        ("[2,2]", 2.0),
    ] {
        assert_eq!(
            last_of(&result, &format!("cell{name}.y")),
            want,
            "cell{name}"
        );
        assert_eq!(
            last_of(&result, &format!("plain{name}.y")),
            want,
            "plain{name}"
        );
    }
}

#[test]
fn a_redeclared_array_of_components_takes_the_redeclarations_modifier_element_by_element() {
    // The battery stacks replace their cells in an `extends` and write
    // the cell data again on the replacement. Handed whole, that
    // modifier outranked each cell's slice and the table of records
    // was refused as the wrong length; `each` still spreads it whole.
    let result = run("model M record Cd parameter Real Q = 1; \
         parameter Real T[:, 2] = [0, 0.5; 1, 1]; end Cd; \
         model Base parameter Cd cd; parameter Real g = 0; \
         Real y = cd.Q + cd.T[2, 2] + g; end Base; \
         model Cell extends Base; end Cell; \
         model Stk parameter Cd cds[2]; replaceable Base cell[2](cd = cds); end Stk; \
         model Stk2 extends Stk(redeclare Cell cell(cd = cds, each g = 10)); end Stk2; \
         parameter Cd a(Q = 2, T = [0, 0.1; 0.5, 0.6; 1, 1]); \
         parameter Cd b(Q = 5, T = [0, 0.2; 0.5, 0.7; 1, 1]); \
         Stk2 st(cds = {a, b}); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    assert_eq!(last_of(&result, "st.cell[1].y"), 12.6);
    assert_eq!(last_of(&result, "st.cell[2].y"), 15.7);
}

#[test]
fn a_bus_array_joined_inside_a_component_states_each_signal_once() {
    // Joined from inside its own class, a bus that is a port of that
    // class stood in its set from both sides and stated every signal
    // twice: one equation over per signal of every cell of a stack.
    let result = run(
        "model M connector Ro = output Real; connector Ri = input Real; \
         expandable connector Cb Real v; end Cb; \
         expandable connector Sb Cb cellBus[2, 1]; end Sb; \
         block C parameter Real k = 1; Cb cellBus; \
         Ro v = k * time; \
         equation connect(v, cellBus.v); end C; \
         model Stk C cell[2, 1](k = {{2}, {3}}); Sb stackBus; \
         equation connect(cell.cellBus, stackBus.cellBus); end Stk; \
         Stk st; \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;",
    );
    assert_eq!(last_of(&result, "st.stackBus.cellBus[1,1].v"), 2.0);
    assert_eq!(last_of(&result, "st.stackBus.cellBus[2,1].v"), 3.0);
}

#[test]
fn two_buses_joined_join_the_buses_they_hold() {
    // `connect(stack.stackBus, transcription.stackBus)` makes the cell
    // buses on either side one; without that the block reading them
    // was handed nothing and its gains were left undetermined.
    let result = run(
        "model M connector Ro = output Real; connector Ri = input Real; \
         expandable connector Cb Real v; end Cb; \
         expandable connector Sb Cb cellBus[2]; end Sb; \
         block C parameter Real k = 1; Cb cellBus; \
         Ro v = k * time; \
         equation connect(v, cellBus.v); end C; \
         model Stk C cell[2](k = {2, 5}); Sb stackBus; \
         equation connect(cell.cellBus, stackBus.cellBus); end Stk; \
         block Gain parameter Real k = 1; Ri u; Ro y; equation y = k * u; end Gain; \
         block T Sb stackBus; Gain g[2](each k = 3); \
         equation connect(g.u, stackBus.cellBus.v); end T; \
         Stk st; T t; \
         equation connect(st.stackBus, t.stackBus); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;",
    );
    assert_eq!(last_of(&result, "t.g[1].y"), 6.0);
    assert_eq!(last_of(&result, "t.g[2].y"), 15.0);
}
#[test]
fn a_field_read_across_a_packages_array_of_records_is_one_value_per_record() {
    // A mixture of ideal gases keeps a record per gas and asks for
    // `data.R_s` against its mass fractions; left a bare name it was
    // one number over two fractions, refused as a divisor of the wrong
    // shape. The slice spelled out, `data[:].R_s`, is the same list.
    let result = run("model M record D Real R_s; end D; \
         package Data constant D A(R_s = 287); constant D B(R_s = 461); end Data; \
         partial package Base constant D data[:]; \
         function f input Real X[:]; output Real d; \
         algorithm d := 1 / (X * data.R_s); end f; \
         function g input Real X[:]; output Real d; \
         algorithm d := X * data[:].R_s; end g; end Base; \
         package Med extends Base(data = {Data.A, Data.B}); end Med; \
         Real d = Med.f({0.25, 0.75} * (1 + time)); \
         Real e = Med.g({0.25, 0.75}); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let d = last_of(&result, "d");
    assert!(
        (d - 1.0 / (2.0 * (0.25 * 287.0 + 0.75 * 461.0))).abs() < 1e-12,
        "{d}"
    );
    assert_eq!(last_of(&result, "e"), 0.25 * 287.0 + 0.75 * 461.0);
}

#[test]
fn a_record_operator_in_a_modifier_of_a_field_is_the_records_own() {
    // The quasi-static machines state their power balance as a
    // modifier, `powerBalance(power2 = real(v2[j]*conj(-i2[j])))`.
    // Worked out with no table of records, the negation and the
    // product were not the record's own operators, the body took the
    // operand for a number and came back naming its own input's field,
    // `c.re`, which nothing declares. The same formula written as an
    // equation was always right.
    let result = run("operator record C Real re; Real im; \
         encapsulated operator '-' \
         function negate input C a; output C c; algorithm c := C(-a.re, -a.im); end negate; \
         end '-'; \
         encapsulated operator function '*' input C a; input C b; output C c; \
         algorithm c := C(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re); \
         end '*'; end C; \
         function re input C c; output Real r; algorithm r := c.re; end re; \
         model M record PB Real power; end PB; \
         C v(re = 1 + time, im = 2); C i(re = 3, im = 4); \
         PB pb(power = re(v * (-i))); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    // (2 + 2i) * (-3 - 4i) = -6 + 8 - 8i - 6i, whose real part is 2.
    assert_eq!(last_of(&result, "pb.power"), 2.0);
}

#[test]
fn a_constant_written_as_a_field_across_records_is_that_list() {
    // An ideal-gas mixture declares `constant MolarMass[nX] MMX =
    // data[:].MM` and its entropy reads `MMX[i]` inside the package.
    // The constant's binding was neither a list nor a way of building
    // one, so it was turned away and the run met `MMX[1]`, which
    // nothing declares. And a model names the same field with the
    // medium in front, `parameter Real MMx[2] = Medium.data.MM`, which
    // was refused as nothing giving a value to `Medium.data.MM`.
    let result = run("model M record D Real MM; end D; \
         package Data constant D A(MM = 2); constant D B(MM = 4); end Data; \
         partial package Base constant D data[:]; constant Real MMX[2] = data[:].MM; \
         function f input Real X[2]; output Real s; \
         algorithm s := sum(X[i] / MMX[i] for i in 1:2); end f; end Base; \
         package Med extends Base(data = {Data.A, Data.B}); end Med; \
         package Medium = Med; \
         parameter Real MMx[2] = Medium.data.MM; \
         Real s = Med.f({1, 1}) * (1 + time); \
         Real m = MMx[2] * (1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    assert_eq!(last_of(&result, "s"), 2.0 * 0.75);
    assert_eq!(last_of(&result, "m"), 2.0 * 4.0);
}

#[test]
fn a_constant_of_a_base_package_is_read_in_the_terms_of_the_package_that_wrote_it() {
    // A mixture's `T_hX` defaults an input to `referenceChoice`, which
    // its base package writes as `ReferenceEnthalpy.ZeroAt0K` through
    // an import only that base has. Settled under the mixture, the
    // head meant nothing, and the call handed to the solver carried
    // `referenceChoice` as a name nothing declares.
    let result = run("package P \
         package Choices type Choice = enumeration(A, B, C); end Choices; \
         partial function Scalar input Real u; output Real y; end Scalar; \
         function solve input Scalar f; input Real lo; input Real hi; output Real x; \
         protected Real mid; Real step; \
         algorithm x := lo; step := hi - lo; \
         while abs(step) > 1e-9 loop step := step/2; mid := x + step; \
         if f(mid) < 0 then x := mid; end if; end while; end solve; \
         partial package Base import P.Choices.Choice; \
         constant Choice ref = Choice.B; \
         function h_T input Real T; input Choice c; output Real h; \
         algorithm h := if c == Choice.B then 2 * T else T; end h_T; \
         function T_h input Real h; input Choice refChoice = ref; output Real T; \
         protected function g extends Scalar; input Real h; input Choice refChoice; \
         algorithm y := h_T(u, refChoice) - h; end g; \
         algorithm T := solve(function g(h = h, refChoice = refChoice), 0, 1000); end T_h; \
         end Base; \
         package Med extends Base; end Med; \
         model M Real T = Med.T_h(100 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;");
    assert!((last_of(&result, "T") - 50.5).abs() < 1e-6);
}

#[test]
fn a_call_written_in_a_modifier_means_the_writers_medium() {
    // A pump writes its monitor as `Mon monitoring(redeclare package
    // Medium = W2, final u = Medium.f(time))`: the call is the pump's,
    // and the pump's medium is `W`, where `f` doubles. Read where the
    // monitor stands it met the monitor's medium, which multiplies by
    // five, and the model ran with the wrong number and no word.
    let result = run("package L \
         partial package PM replaceable partial function f input Real x; output Real y; end f; end PM; \
         package W extends PM; redeclare function extends f algorithm y := 2*x; end f; end W; \
         package W2 extends PM; redeclare function extends f algorithm y := 5*x; end f; end W2; \
         model Mon replaceable package Medium = PM; input Real u; Real w = Medium.f(1); end Mon; \
         model Pump replaceable package Medium = PM; \
         Mon monitoring(redeclare package Medium = W2, final u = Medium.f(time)); end Pump; \
         model M Pump pump(redeclare package Medium = W); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end L;");
    assert_eq!(last_of(&result, "pump.monitoring.u"), 2.0);
    assert_eq!(last_of(&result, "pump.monitoring.w"), 5.0);
}

#[test]
fn a_package_redeclared_at_the_site_outranks_the_one_an_extends_narrows_to() {
    // A monitor extends its base with `redeclare replaceable package
    // Medium = PM2`, which only narrows what may stand there; the pump
    // that holds it hands down `redeclare package Medium = W`. Read in
    // the other order the state the base declares took the narrowed
    // package's fields, and the density `W` adds was lost.
    let result = run("package L \
         partial package PM replaceable record State end State; end PM; \
         partial package PM2 extends PM; \
         redeclare replaceable record extends State Integer phase; end State; end PM2; \
         package W extends PM2; redeclare record extends State Real d; end State; end W; \
         model Base replaceable package Medium = PM; Medium.State s; end Base; \
         model Mon extends Base(redeclare replaceable package Medium = PM2); end Mon; \
         model M Mon m(redeclare package Medium = W, s(d = 3 + time, phase = 1)); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end L;");
    assert_eq!(last_of(&result, "m.s.d"), 4.0);
    assert_eq!(last_of(&result, "m.s.phase"), 1.0);
}

#[test]
fn a_loop_in_an_initial_equation_section_says_where_the_run_begins() {
    // A tank writes `for i in 1:nPorts loop pre(aboveLevel[i]) = ...;
    // end for;` under `initial equation`. Read as a running loop, what
    // it held joined the model's equations, and a model with two states
    // started from `x[i] = i` was refused as having equations left over.
    let result = run(
        "model U Real x[2]; initial equation for i in 1:2 loop x[i] = i; end for; \
         equation der(x) = -x; annotation(experiment(StopTime = 1, Interval = 0.5)); end U;",
    );
    assert!((last_of(&result, "x[1]") - (-1.0f64).exp()).abs() < 1e-4);
    assert!((last_of(&result, "x[2]") - 2.0 * (-1.0f64).exp()).abs() < 1e-4);
}

#[test]
fn a_mode_chosen_on_what_a_switch_was_is_chosen_at_the_start() {
    // A tank's port writes `if pre(ports_m_flow_out[i]) then m_flow = 0;
    // else p = p_ambient; end if;`. Where a mode is chosen what a
    // variable was and what it is are one number, and the condition
    // asked as written was a call the evaluator had never heard of.
    let result = run(
        "model V Boolean out(start = false, fixed = true); Real m; Real p; \
         Real x(start = 1, fixed = true); \
         equation der(x) = -m; out = (pre(out) and not p > 0) or m < -1e-6; \
         if pre(out) then m = 0; else p = x - 0.5; end if; p + m = x; \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end V;",
    );
    assert!((last_of(&result, "m") - 0.5).abs() < 1e-9);
    assert!((last_of(&result, "x") - 0.5).abs() < 1e-9);
}

#[test]
fn a_call_in_a_modifier_reads_the_constants_its_medium_gave_the_base() {
    // Resolved whole, `Medium.f` landed on the base that writes the
    // body, and the constant the medium gave that base was a name
    // nothing declared. Only the head is the writer's to resolve.
    let result = run("package L \
         partial package PM constant Real d_const; \
         function f input Real x; output Real y; algorithm y := d_const*x; end f; end PM; \
         package W extends PM(d_const = 3); end W; \
         model Mon replaceable package Medium = PM; input Real u; end Mon; \
         model Pump replaceable package Medium = PM; \
         Mon monitoring(redeclare package Medium = Medium, final u = Medium.f(time)); end Pump; \
         model M Pump pump(redeclare package Medium = W); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end L;");
    assert_eq!(last_of(&result, "pump.monitoring.u"), 3.0);
}

#[test]
fn a_record_handed_to_a_walked_body_goes_without_its_text() {
    // A medium's gas record names its gas beside its constants, and
    // `h_T` is walked rather than inlined. The body lays the record out
    // as its numbers alone, and the call handed it the name among them,
    // so every mixture asking a gas for its enthalpy stopped at `"N2"`
    // being a String. The loop keeps `f` from being inlined.
    let result = run("package P \
         record D String name; Real a; Real b[2]; end D; \
         package Data constant D gas(name = \"N2\", a = 2, b = {3, 5}); end Data; \
         function f input D d; input Real x; output Real y; \
         protected Real s = 0; \
         algorithm while s < x loop s := s + 0.25; end while; \
         y := d.a * s + d.b[1] * d.b[2]; end f; \
         model M Real y = f(Data.gas, 1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;");
    // 2 * 2 + 3 * 5 at the end.
    assert_eq!(last_of(&result, "y"), 19.0);
    // A body that asks the name has no seat for it, and says which.
    let why = run_err(
        "package P \
         record D String name; Real a; Real b[2]; end D; \
         package Data constant D gas(name = \"N2\", a = 2, b = {3, 5}); end Data; \
         function f input D d; input Real x; output Real y; \
         protected Real s = 0; \
         algorithm while s < x loop s := s + 0.25; end while; \
         y := d.a * s; if d.name == \"N2\" then y := y + 1000; end if; end f; \
         model M Real y = f(Data.gas, 1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;",
    );
    assert!(why.contains("d.name"), "{why}");
}

#[test]
fn a_constant_written_as_array_call_is_laid_out_in_a_walked_body() {
    // `constant Real[42] nn = array(0.5132047, ...)` is how the water's
    // viscosity writes its coefficients, and the walk laid a binding it
    // could not read as zeros: the viscosity of water at 25 C came out
    // at 9.9e-6 where it is 8.9e-4. The loop keeps `w` from inlining.
    let result = run("package P \
         function w input Real x; output Real y; \
         protected constant Real[3] nn = array(0.5, 0.25, 2.0); Real s = 0; \
         algorithm while s < x loop s := s + 0.25; end while; \
         y := s * (nn[1] + nn[2] + nn[3]); end w; \
         model M Real y = w(1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;");
    // 2 * (0.5 + 0.25 + 2) at the end.
    assert_eq!(last_of(&result, "y"), 5.5);
}

#[test]
fn a_local_array_as_long_as_an_input_says_is_walked_to_its_value() {
    // A walked body declaring `Real[2] Y = toY(X, MM)` on a function
    // the run was never handed laid `Y` out as zeros, and answered as
    // though every element were nothing: `y = 0` where the body gives
    // `2 * (0.5/2 + 0.5/4) = 0.75`. The loop keeps `w` from inlining.
    // `toY` answers with `Y[n]`, a length the call hands in as `n`:
    // this was refused while the walk could not carry such a length,
    // and it carries one now - the frame holds `n` before the outputs
    // are laid out, as the generators' seeding `state[nState]` needs.
    // What matters is still that the answer is the body's and not a
    // zero: at the start `s` climbs to 1, at the end to 2.
    let result = run("package P \
         function toY input Real X[:]; input Real MM[:]; input Integer n; output Real Y[n]; \
         algorithm for i in 1:n loop Y[i] := X[i] / MM[i]; end for; end toY; \
         function w input Real x; input Real X[2]; output Real y; \
         protected Real[2] Y = toY(X, {2, 4}, 2); Real s = 0; \
         algorithm while s < x loop s := s + 0.25; end while; y := s * (Y[1] + Y[2]); end w; \
         model M Real y = w(1 + time, {0.5, 0.5}); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;");
    assert_eq!(result.rows.first().unwrap()[1], 0.375);
    assert_eq!(last_of(&result, "y"), 0.75);
}

#[test]
fn a_walked_answer_as_long_as_its_input_is_taken_element_by_element() {
    // `Y[size(X, 1)]` is how a medium's mass-to-mole conversion writes
    // its answer, and such a body was refused a walk for a length the
    // compiler could not see. Let through with nothing more, the call
    // was taken for one number and every element of the model read the
    // walk's first: `Y[2] = 0.5` where the body gives `0.3 / 5 * 2 =
    // 0.12`. The loop keeps `toY` from inlining.
    let result = run("package P \
         function toY input Real x; input Real X[:]; input Real MM[:]; \
         output Real Y[size(X, 1)]; protected Real s = 0; \
         algorithm while s < x loop s := s + 0.25; end while; \
         for i in 1:size(X, 1) loop Y[i] := s * X[i] / MM[i]; end for; end toY; \
         model M Real Y[2] = toY(1 + time, {0.5, 0.3}, {2, 5}); Real y = Y[1] + Y[2]; \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;");
    // 2 * {0.5 / 2, 0.3 / 5} at the end.
    assert_eq!(last_of(&result, "Y[1]"), 0.5);
    assert!((last_of(&result, "Y[2]") - 0.12).abs() < 1e-12);
    assert!((last_of(&result, "y") - 0.62).abs() < 1e-12);
    // And the same body bound on a local of another walked one, which
    // used to be the local refused for having no layout.
    let local = run("package P \
         function toY input Real X[:]; input Real MM[:]; output Real Y[size(X, 1)]; \
         algorithm for i in 1:size(X, 1) loop Y[i] := X[i] / MM[i]; end for; end toY; \
         function w input Real x; input Real X[2]; output Real y; \
         protected Real[2] Y = toY(X, {2, 4}); Real s = 0; \
         algorithm while s < x loop s := s + 0.25; end while; y := s * (Y[1] + Y[2]); end w; \
         model M Real y = w(1 + time, {0.5, 0.5}); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;");
    // 2 * (0.5 / 2 + 0.5 / 4) at the end.
    assert_eq!(last_of(&local, "y"), 0.75);
}

/// A body a medium's package inherits, left for the run to walk, used to
/// read the constants of the package that wrote it rather than those of
/// the medium it was called under: `Med.w` with `Med` extending
/// `Base(k = 2)` came to `s * 1`, with not a word said, where the same
/// body inlined gives `s * 2`. Such a body is now carried as a copy of
/// its own, prepared under the medium, and walks to the medium's 4.
/// Held back to the name that wrote it, the call is refused naming the
/// constant and both values, as it was before the copy.
#[test]
fn a_walked_body_reads_the_medium_s_constant_it_was_asked_under() {
    const SOURCE: &str = "package P partial package Base constant Real k = 1; \
           function w input Real x; output Real y; protected Real s = 0; \
           algorithm while s < x loop s := s + 0.25; end while; y := s * k; end w; \
         end Base; \
         package Med extends Base(k = 2); end Med; \
         model M Real y = Med.w(1 + time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;";
    // 2 * 2 at the end: `s` stops at the first quarter past 2.
    assert_eq!(last_of(&run(SOURCE), "y"), 4.0);
    // The same body the inliner can write out reads the medium's 2.
    let inlined = run("package P partial package Base constant Real k = 1; \
           function w input Real x; output Real y; algorithm y := x * k; end w; end Base; \
         package Med extends Base(k = 2); end Med; \
         model M Real y = Med.w(1 + time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;");
    assert_eq!(last_of(&inlined, "y"), 4.0);
    let _held = oxidelica_parser::hold_back_carried_mark_here();
    let why = parse_model(SOURCE)
        .expect_err("held back, the walk that would read the base's constant is refused")
        .message;
    assert!(
        why.contains(
            "`P.Base.w` is left for the run to walk under `P.Med`, and the walk would read \
             `k` of `P.Base.w` as 1 where `P.Med` makes it 2"
        ),
        "{why}"
    );
}

/// The constant read one call further down: the copy carried under the
/// medium calls `h` as a copy of its own, so `h` reads the medium's
/// `k = 2` and `Med.w` walks to `h(2) = 4`. Held back to the name that
/// wrote it, the call is refused naming the constant of the callee, as
/// it was before the copies reached one call down.
#[test]
fn a_walked_body_s_callee_reads_the_medium_s_constant() {
    const SOURCE: &str = "package P partial package Base constant Real k = 1; \
           function h input Real x; output Real y; algorithm y := x * k; end h; \
           function w input Real x; output Real y; protected Real s = 0; \
           algorithm while s < x loop s := s + 0.25; end while; y := h(s); end w; \
         end Base; \
         package Med extends Base(k = 2); end Med; \
         model M Real y = Med.w(1 + time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;";
    assert_eq!(last_of(&run(SOURCE), "y"), 4.0);
    let _held = oxidelica_parser::hold_back_carried_mark_here();
    let why = parse_model(SOURCE)
        .expect_err("held back, a callee that would read the base's constant is refused")
        .message;
    assert!(
        why.contains(
            "`P.Base.w` is left for the run to walk under `P.Med`, and the walk would read \
             `k` of `P.Base.h` as 1 where `P.Med` makes it 2"
        ),
        "{why}"
    );
}

/// The same reading through a local's binding rather than a statement:
/// `protected Real a = k` is prepared by the walk as the statements are,
/// so under the name of the package that wrote the body `Med.w` ran to
/// `y = 2` where the medium's `k = 2` makes it 4. Carried under the
/// medium it reads 4; held back to the writer's name it is refused.
#[test]
fn a_walked_body_reads_the_medium_s_constant_in_a_binding() {
    const SOURCE: &str = "package P partial package Base constant Real k = 1; \
           function w input Real x; output Real y; protected Real s = 0; Real a = k; \
           algorithm while s < x loop s := s + 0.25; end while; y := s * a; end w; \
         end Base; \
         package Med extends Base(k = 2); end Med; \
         model M Real y = Med.w(1 + time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;";
    assert_eq!(last_of(&run(SOURCE), "y"), 4.0);
    let _held = oxidelica_parser::hold_back_carried_mark_here();
    let why = parse_model(SOURCE)
        .expect_err("held back, the binding's constant is refused")
        .message;
    assert!(
        why.contains(
            "`P.Base.w` is left for the run to walk under `P.Med`, and the walk would read \
             `k` of `P.Base.w` as 1 where `P.Med` makes it 2"
        ),
        "{why}"
    );
}

/// A binding that names a constant the body itself defines: settling
/// `a = if x > 10 then r else k` reaches `r = w(0.5)`, which inlines `w`
/// under the same medium and asks about `w` again. Asked again from
/// inside its own answer, the guard went round until the stack gave
/// out, and `Modelica.Fluid.Examples.HeatingSystem` took the whole
/// corpus pass down this way. The question whether to carry the body
/// under its medium did the same. Each is asked once; the body walks to
/// the medium's 4 (`a = k = 2`, and `s` stops at 2), and held back to
/// the writer's name it refuses `k` by name.
#[test]
fn a_binding_that_leads_back_to_its_own_body_is_asked_once() {
    const SOURCE: &str = "package P partial package Base constant Real k = 1; \
           constant Real r = w(0.5); \
           function w input Real x; output Real y; protected Real s = 0; \
             Real a = if x > 10 then r else k; \
           algorithm while s < x loop s := s + 0.25; end while; y := s * a; end w; \
         end Base; \
         package Med extends Base(k = 2); end Med; \
         model M Real y = Med.w(1 + time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;";
    assert_eq!(last_of(&run(SOURCE), "y"), 4.0);
    let _held = oxidelica_parser::hold_back_carried_mark_here();
    let why = parse_model(SOURCE)
        .expect_err("the binding's constant is refused, not recursed into")
        .message;
    assert!(
        why.contains("the walk would read `k` of `P.Base.w` as 1 where `P.Med` makes it 2"),
        "{why}"
    );
}

/// A medium's list, read by a walked body through a local's binding: the
/// shape of `reference_X` in the standard library, and the one family of
/// such bodies it holds. `data.MM` is `{2, 4}` under the medium and
/// nothing at all under the base, which declares `data` without a value,
/// so the walk met a name nobody declares. Carried under the medium,
/// `Y = {0.5/2, 0.5/4}` and `y = 2 * 0.375 = 0.75`.
#[test]
fn a_walked_body_reads_the_medium_s_list_in_a_binding() {
    const SOURCE: &str = "package B4 \
         record D Real MM; end D; \
         function toY input Real X[:]; input Real MM[:]; output Real Y[size(X, 1)]; \
         algorithm for i in 1:size(X, 1) loop Y[i] := X[i] / MM[i]; end for; end toY; \
         partial package Base \
           constant Integer nX = 2; \
           constant D[:] data; \
           function w input Real x; input Real X[nX]; output Real y; \
           protected Real s = 0; Real[nX] Y = toY(X, data.MM); \
           algorithm \
             while s < x loop s := s + 0.25; end while; \
             y := s * (Y[1] + Y[2]); \
           end w; \
         end Base; \
         package Med extends Base(data = {D(MM = 2), D(MM = 4)}); end Med; \
         model M \
           Real y = Med.w(1 + time, {0.5, 0.5}); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); \
         end M; \
       end B4;";
    assert_eq!(last_of(&run(SOURCE), "y"), 0.75);
    let _held = oxidelica_parser::hold_back_carried_mark_here();
    let why = run_err(SOURCE);
    assert!(why.contains("unknown variable `data.MM`"), "{why}");
}

/// The same list read one call further down: the walked `w` reads
/// nothing of the medium itself and calls `h`, whose local is bound on
/// `data.MM`. A copy carried under the medium called `h` under the name
/// that wrote it, and the walk met `data.MM` as a name nobody declares.
/// The copy now calls `h` as a copy of its own, and `y = 0.75` as in
/// the one-storey shape; held back, the old refusal stands.
#[test]
fn a_walked_body_s_callee_reads_the_medium_s_list() {
    const SOURCE: &str = "package B8 \
         record D Real MM; end D; \
         function toY input Real X[:]; input Real MM[:]; output Real Y[size(X, 1)]; \
         algorithm for i in 1:size(X, 1) loop Y[i] := X[i] / MM[i]; end for; end toY; \
         partial package Base \
           constant Integer nX = 2; \
           constant D[:] data; \
           function h input Real X[nX]; output Real y; \
           protected Real[nX] Y = toY(X, data.MM); \
           algorithm y := Y[1] + Y[2]; \
           end h; \
           function w input Real x; input Real X[nX]; output Real y; \
           protected Real s = 0; \
           algorithm \
             while s < x loop s := s + 0.25; end while; \
             y := s * h(X); \
           end w; \
         end Base; \
         package Med extends Base(data = {D(MM = 2), D(MM = 4)}); end Med; \
         model M \
           Real y = Med.w(1 + time, {0.5, 0.5}); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); \
         end M; \
       end B8;";
    assert_eq!(last_of(&run(SOURCE), "y"), 0.75);
    let _held = oxidelica_parser::hold_back_carried_mark_here();
    let why = run_err(SOURCE);
    assert!(why.contains("unknown variable `data.MM`"), "{why}");
}

/// The same list read by a function handed to another: `T_s` hands its
/// own `g`, whose local is bound on `data.MM`, to a solver that bisects
/// and so is walked. The copy made of the solver called `g` under the
/// name that wrote it, and the walk met `data.MM` as a name nobody
/// declares. Called under the pair, `g` reads the medium's `{2, 4}`:
/// `Y = {0.25, 0.125}`, and the root of `0.375 u = 10 + time` at one
/// second is `11 / 0.375 = 29.333`. Held back, the old refusal stands.
#[test]
fn a_function_handed_over_reads_the_medium_it_was_asked_under() {
    const SOURCE: &str = "package B9 \
         record D Real MM; end D; \
         function toY input Real X[:]; input Real MM[:]; output Real Y[size(X, 1)]; \
         algorithm for i in 1:size(X, 1) loop Y[i] := X[i] / MM[i]; end for; end toY; \
         partial function Scalar input Real u; output Real y; end Scalar; \
         function solve input Scalar f; input Real lo; input Real hi; output Real x; \
         protected Real mid; Real step; \
         algorithm \
           x := lo; step := hi - lo; \
           while abs(step) > 1e-10 loop \
             step := step / 2; mid := x + step; \
             if f(mid) < 0 then x := mid; end if; \
           end while; \
         end solve; \
         partial package Base \
           constant Integer nX = 2; \
           constant D[:] data; \
           function T_s input Real s; input Real X[nX]; output Real T; \
           protected \
             function g extends Scalar; input Real s; input Real X[nX]; \
             protected Real[nX] Y = toY(X, data.MM); \
             algorithm y := u * (Y[1] + Y[2]) - s; end g; \
           algorithm T := solve(function g(s = s, X = X), 0, 100); \
           end T_s; \
         end Base; \
         package Med extends Base(data = {D(MM = 2), D(MM = 4)}); end Med; \
         model M \
           Real T = Med.T_s(10 + time, {0.5, 0.5}); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); \
         end M; \
       end B9;";
    let t = last_of(&run(SOURCE), "T");
    assert!((t - 11.0 / 0.375).abs() < 1e-6, "{t}");
    let _held = oxidelica_parser::hold_back_carried_mark_here();
    let why = run_err(SOURCE);
    assert!(why.contains("unknown variable `data.MM`"), "{why}");
}

/// The inverse of a medium fitted by least squares, in the shape of
/// `TableBased`: `poly` is bound on `fitting` over `dgelsy`, and `T_h`
/// hands `g`, which reads `h_T`, to a solver that bisects and so is
/// walked. `h_T` reads `poly` either sliced by the package's `npol` or
/// whole, as `s_T` and `h_T` of the library do.
fn fitted_inverse(read: &str) -> String {
    format!(
        "package G \
         function dgelsy_vec input Real A[:, :]; input Real b[size(A, 1)]; input Real rcond = 0.0; \
           output Real x[max(size(A, 1), size(A, 2))] = cat(1, b, zeros(max(nrow, ncol) - nrow)); \
           output Integer info; output Integer rank; \
           protected Integer nrow = size(A, 1); Integer ncol = size(A, 2); Integer nrhs = 1; \
           Integer nx = max(nrow, ncol); Integer lwork = 10; Real work[10]; \
           Real Awork[size(A, 1), size(A, 2)] = A; Integer jpvt[size(A, 2)] = zeros(ncol); \
           external \"FORTRAN 77\" dgelsy(nrow, ncol, nrhs, Awork, nrow, x, nx, jpvt, rcond, \
             rank, work, lwork, info); \
         end dgelsy_vec; \
         function leastSquares input Real A[:, :]; input Real b[size(A, 1)]; \
           output Real x[size(A, 2)]; protected Integer info; Integer rank; \
           Real xx[max(size(A, 1), size(A, 2))]; \
           algorithm (xx, info, rank) := dgelsy_vec(A, b, 1e-13); x := xx[1:size(A, 2)]; \
         end leastSquares; \
         function fitting input Real u[:]; input Real y[size(u, 1)]; input Integer n; \
           output Real p[n + 1]; protected Real V[size(u, 1), n + 1]; \
           algorithm V[:, n + 1] := ones(size(u, 1)); \
           for j in n:-1:1 loop V[:, j] := {{u[i] * V[i, j + 1] for i in 1:size(u, 1)}}; end for; \
           p := leastSquares(V, y); \
         end fitting; \
         function integralValue input Real p[:]; input Real u_high; input Real u_low = 0; \
           output Real integral = 0.0; protected Integer n = size(p, 1); Real y_low = 0; \
         algorithm \
           for j in 1:n loop \
             integral := u_high * (p[j] / (n - j + 1) + integral); \
             y_low := u_low * (p[j] / (n - j + 1) + y_low); \
           end for; \
           integral := integral - y_low; \
         end integralValue; \
         partial function Scalar input Real u; output Real y; end Scalar; \
         function solve input Scalar f; input Real lo; input Real hi; output Real x; \
           protected Real mid; Real step; \
         algorithm \
           x := lo; step := hi - lo; \
           while abs(step) > 1e-10 loop \
             step := step / 2; mid := x + step; \
             if f(mid) < 0 then x := mid; end if; \
           end while; \
         end solve; \
         partial package Base \
           constant Real T0 = 1; \
           constant Integer npol = 2; \
           constant Real table[:, 2]; \
           constant Boolean has = not (size(table, 1) == 0); \
           final constant Real poly[:] = if has then fitting(table[:, 1], table[:, 2], npol) \
             else zeros(npol + 1); \
           function h_T input Real T; output Real h; \
           algorithm h := integralValue({read}, T, T0); \
           end h_T; \
           function T_h input Real h; output Real T; \
           protected \
             function g extends Scalar; input Real h; \
             algorithm y := h_T(u) - h; end g; \
           algorithm T := solve(function g(h = h), 0, 100); \
           end T_h; \
         end Base; \
         package Med extends Base(T0 = 0, table = [0, 1; 1, 3; 2, 6; 3, 10]); end Med; \
         model M \
           Real T = Med.T_h(10 + 10 * time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); \
         end M; \
       end G;"
    )
}

/// The table is fitted exactly by `0.5 u^2 + 1.5 u + 1`. The answer of
/// `dgelsy` reached the walk written out and subscripted, and a walked
/// body subscripts only names; the slice by `npol` reached it as a list
/// written out and sliced. Folded to its numbers and cut to the slice,
/// the list is read: at one second `h = 20`, and the root of
/// `0.25 T^2 + 1.5 T = 20` (the slice drops the constant) is 6.433981, the
/// root of `T^3/6 + 0.75 T^2 + T = 20` (the whole) 3.513432. Held back,
/// both stop at the old refusal.
#[test]
fn a_fitted_medium_s_inverse_reads_the_fit_as_numbers() {
    let sliced = fitted_inverse("poly[1:npol]");
    let whole = fitted_inverse("poly");
    let t = last_of(&run(&sliced), "T");
    assert!((t - (-6.0 + 356f64.sqrt()) / 2.0).abs() < 1e-6, "{t}");
    let t = last_of(&run(&whole), "T");
    assert!((t - 3.513_431_535_149_114).abs() < 1e-6, "{t}");
    let _held = oxidelica_parser::hold_back_fold_outside_here();
    for source in [&sliced, &whole] {
        let why = run_err(source);
        assert!(
            why.contains("only a name is subscripted in a walked body"),
            "{why}"
        );
    }
}

/// A pair of copies handed a list, inside a body the inliner writes out:
/// `o` inlines to `h(st(x, X))`, and both are carried under the medium.
/// A copy is not in the registry, so the list handed to `st` was spread
/// over it element by element like any unknown call, and `h` came back
/// as two answers where the model wanted one. The flue gas of the media
/// tests stopped flattening that way the moment the callees of a copy
/// became copies of their own. The body behind the pair takes the list
/// whole: `q` stops at 1 (`2 * 0.5`), `y = 1 * 2 + 0.5 = 2.5` at t = 0,
/// and 4.5 at the end.
#[test]
fn a_carried_copy_handed_a_list_takes_it_whole() {
    const SOURCE: &str = "package B11 \
         record S Real a; Real b; end S; \
         partial package Base \
           constant Real k = 1; \
           function st input Real x; input Real X[2]; output S s; \
           protected Real q = 0; \
           algorithm while q < x loop q := q + 0.25; end while; \
             s := S(a = q * k * X[1], b = X[2]); \
           end st; \
           function o input Real x; input Real X[2]; output Real y; \
           algorithm y := h(st(x, X)); end o; \
           function h input S s; output Real y; \
           protected Real q = 0; \
           algorithm while q < s.a loop q := q + 0.25; end while; y := q * k + s.b; \
           end h; \
         end Base; \
         package Med extends Base(k = 2); end Med; \
         model M \
           Real y = Med.o(1 + time, {0.5, 0.5}); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); \
         end M; \
       end B11;";
    assert_eq!(last_of(&run(SOURCE), "y"), 4.5);
}

/// A medium's Boolean and list read in a walked body's statement: `inK`
/// chooses a branch and `tab` is a polynomial, and neither has a value
/// in the base. Carried under the medium, `ev({1, 5}, 3) = 8` and
/// `y = 2 * 8 = 16` at the end; the inlined twin without the loop
/// gives the same `x * 8` for `x = 2`.
#[test]
fn a_walked_body_reads_the_medium_s_boolean_and_list() {
    let source = |body: &str| {
        format!(
            "package T2 \
               function ev input Real p[:]; input Real x; output Real y; \
               algorithm y := 0; for i in 1:size(p, 1) loop y := y * x + p[i]; end for; end ev; \
               partial package Base \
                 constant Boolean inK; \
                 constant Real tab[:]; \
                 function w input Real x; output Real y; \
                 {body} \
                 end w; \
               end Base; \
               package Med extends Base(inK = false, tab = {{1, 5}}); end Med; \
               model M \
                 Real y = Med.w(1 + time); \
                 annotation(experiment(StopTime = 1, Interval = 0.5)); \
               end M; \
             end T2;"
        )
    };
    let walked = source(
        "protected Real s = 0; algorithm while s < x loop s := s + 0.25; end while; \
         y := s * (if inK then ev(tab, 2) else ev(tab, 3));",
    );
    assert_eq!(last_of(&run(&walked), "y"), 16.0);
    let inlined = source("algorithm y := x * (if inK then ev(tab, 2) else ev(tab, 3));");
    assert_eq!(last_of(&run(&inlined), "y"), 16.0);
    let _held = oxidelica_parser::hold_back_carried_mark_here();
    let why = run_err(&walked);
    assert!(why.contains("unknown variable `inK`"), "{why}");
}

/// A walked body that lays its grid out with `linspace` and reads it
/// back through the array operations the random-number tests of the
/// standard library write: a length given by an input's default, a
/// `print` of a sentence, `2*u - ones(n)`, `abs` and `max` over the
/// result, and a walked body of one number called over the whole grid.
///
/// `linspace(-1, 1, 5)` is -1, -0.5, 0, 0.5, 1. Doubled and less one it
/// is -3, -2, -1, 0, 1, whose largest magnitude is 3. The squares of
/// the grid add to 1 + 0.25 + 0 + 0.25 + 1 = 2.5. So the answer is 5.5
/// at every point; before, the walk refused `linspace` by name.
#[test]
fn a_walked_body_lays_out_a_linspace_grid_and_reads_it_whole() {
    let result = run("package Modelica package Utilities package Streams \
           function print input String s; external \"C\" ModelicaStreams_print(s); end print; \
         end Streams; end Utilities; end Modelica; \
         model M \
           function sq input Real x; output Real y; protected Integer k; \
             algorithm k := 0; y := 0; while k < 1 loop y := x * x; k := k + 1; end while; \
           end sq; \
           function grid input Real a; input Integer n = 5; output Real y; \
             protected Real u[n] = linspace(-1, 1, n); Real w[n]; Real s[n]; Integer k; \
             algorithm \
               Modelica.Utilities.Streams.print(\"grid of \" + String(n)); \
               k := 0; while k < 1 and a > -1 loop k := k + 1; end while; \
               w := 2 * u - ones(n); \
               s := sq(u); \
               y := max(abs(w)) + sum(s); \
           end grid; \
           Real y; equation y = grid(time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    for row in &result.rows {
        assert!((row[y] - 5.5).abs() < 1e-12, "y = {}", row[y]);
    }
}

/// A grid of fewer than two points is what the language forbids, and
/// a walk that meets one says so rather than laying out something.
#[test]
fn a_walked_linspace_of_one_point_is_refused() {
    let source = "model M \
           function grid input Real a; input Integer n = 1; output Real y; \
             protected Real u[n] = linspace(0, 1, n); Integer k; \
             algorithm k := 0; while k < 1 and a > -1 loop k := k + 1; end while; \
               y := sum(u); \
           end grid; \
           Real y; equation y = grid(time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M;";
    let why = match compile(&parse_model(source).unwrap()) {
        Err(error) => error.to_string(),
        Ok(compiled) => compiled.simulate().unwrap_err().to_string(),
    };
    assert!(
        why.contains("linspace needs a whole number of at least two points, got 1"),
        "{why}"
    );
}

/// The rest of what a walked body writes over a whole array, each
/// checked against the number worked out by hand on the grid
/// `linspace(0, 2, 3)` = 0, 1, 2:
///
/// - `u / 2 + fill(1, n)` is 1, 1.5, 2, and its sum 4.5;
/// - `-u + zeros(n)` is 0, -1, -2, whose smallest is -2;
/// - `sin(u)` adds to sin 1 + sin 2;
/// - `twice(u, 3)`, a walked body of two numbers called over the grid
///   with the second held, is 0, 3, 6, and its largest is 6.
///
/// So the answer is 4.5 - 2 + sin 1 + sin 2 + 6.
#[test]
fn a_walked_body_works_elementwise_over_a_linspace_grid() {
    let result = run("model M \
           function twice input Real x; input Real k; output Real y; protected Integer j; \
             algorithm j := 0; y := 0; while j < 1 loop y := x * k; j := j + 1; end while; \
           end twice; \
           function grid input Real a; input Integer n = 3; output Real y; \
             protected Real u[n] = linspace(0, 2, n); Real h[n]; Real m[n]; Real t[n]; \
             Integer k; \
             algorithm \
               k := 0; while k < 1 and a > -1 loop k := k + 1; end while; \
               h := u / 2 + fill(1, n); \
               m := -u + zeros(n); \
               t := twice(u, 3); \
               y := sum(h) + min(m) + sum(sin(u)) + max(t); \
           end grid; \
           Real y; equation y = grid(time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    let expected = 4.5 - 2.0 + 1f64.sin() + 2f64.sin() + 6.0;
    for row in &result.rows {
        assert!((row[y] - expected).abs() < 1e-12, "y = {}", row[y]);
    }
}

#[test]
fn a_walked_body_writes_a_run_of_an_array_and_hands_one_over() {
    // The generators' seeding steps a state two numbers at a time:
    // `(r, aux) := random(state[i-2:i-1]); state[i:i+1] := aux`. The
    // `while` keeps the body from inlining, so the run walks it, and
    // the walk has to read a run of an array as its elements where a
    // tuple hands it over, and write one element by element where a
    // statement fills it. The pair function answers its two inputs
    // swapped, so four numbers `a, b` come out `a, b, b, a`.
    let result = run("package P \
         function pair input Real v[2]; output Real r; output Real w[2]; \
         algorithm r := v[1]; w := {v[2], v[1]}; end pair; \
         function seed input Real a; input Real b; input Integer n; output Real s[n]; \
         protected Real r; Real aux[2]; Real k = 0; \
         algorithm while k < a loop k := k + 1; end while; \
         s[1:2] := {a, b}; \
         for i in 3:2:n loop (r, aux) := pair(s[i-2:i-1]); s[i:i+1] := aux; end for; \
         end seed; \
         function w input Real x; output Real y; protected Real s[4]; \
         algorithm s := seed(x, 2 * x, 4); y := s[1] + 10 * s[2] + 100 * s[3] + 1000 * s[4]; \
         end w; \
         model M Real y = w(1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;");
    // At the start a = 1 and b = 2: 1 + 20 + 200 + 1000.
    assert_eq!(result.rows.first().unwrap()[1], 1221.0);
    // At the end a = 2 and b = 4.
    assert_eq!(last_of(&result, "y"), 2442.0);
}

/// A residual handed to a bisection, whose body `g` is walked at run
/// time and reads a list as `g_body` writes it. The root asked for is
/// `0.5 T + 0.25 * 2 T = 3 + time`, which is 4 at the end of the run.
fn walked_list_root(g_body: &str) -> f64 {
    let source = format!(
        "package P \
           partial function Scalar input Real u; output Real y; end Scalar; \
           constant Boolean fixedX = false; \
           constant Real ref[2] = {{1, 1}}; \
           constant Real c[2] = {{1, 2}}; \
           function solve \
             input Scalar f; input Real lo; input Real hi; output Real x; \
           protected \
             Real mid; Real step; \
           algorithm \
             x := lo; \
             step := hi - lo; \
             while abs(step) > 1e-9 loop \
               step := step/2; \
               mid := x + step; \
               if f(mid) < 0 then x := mid; end if; \
             end while; \
           end solve; \
           function g input Real T; input Real X[2]; output Real y; \
           algorithm y := {g_body}; end g; \
           function res extends Scalar; input Real h; input Real X[2]; \
             algorithm y := g(u, X) - h; end res; \
           model M \
             Real T; \
           equation \
             T = solve(function res(h = 3 + time, X = {{0.5, 0.25}}), 0, 100); \
             annotation(experiment(StopTime=1)); \
           end M; \
         end P;"
    );
    let result = run(&source);
    result.rows.last().expect("a final row")[1]
}

/// An `if` choosing between two lists, inside a walked body, is the
/// list its condition picks. The ideal gas mixtures write their
/// enthalpy as `(if fixedX then reference_X else X) * {...}`, and read
/// as one number the `if` handed the product a bare `X`, which the
/// frame holds only element by element: `unknown variable X`.
#[test]
fn a_walked_body_takes_the_list_its_condition_picks() {
    let root = walked_list_root("(if fixedX then ref else X) * {T, 2*T}");
    assert!(
        (root - 4.0).abs() < 1e-6,
        "the root is 4, and this said {root}"
    );
}

/// A comprehension in a walked body is its body once for each value
/// of the range, the iterator standing for that value.
#[test]
fn a_walked_body_lays_out_a_comprehension() {
    let root = walked_list_root("X * {i*T for i in 1:2}");
    assert!(
        (root - 4.0).abs() < 1e-6,
        "the root is 4, and this said {root}"
    );
}

/// A package constant reaches a walked body written out in place, so
/// `c[1]` arrives as `{1, 2}[1]`, and that is subscripted where it
/// stands rather than refused as a subscript on something not a name.
#[test]
fn a_walked_body_subscripts_a_list_written_in_place() {
    let root = walked_list_root("X * {c[1]*T, c[2]*T}");
    assert!(
        (root - 4.0).abs() < 1e-6,
        "the root is 4, and this said {root}"
    );
}

/// A record with text among its fields, built by its constructor and
/// handed to a body called inside a comprehension of a walked body.
///
/// The ideal gas mixtures write `{h_T(data[i], T, ...) for i in
/// 1:nX}`, where `data[i]` is a `DataRecord` whose first field is the
/// gas's name. Two things stood in the way: the body called inside the
/// comprehension never travelled with the model, and the record went
/// over with its name, which the walk refused as a String. The root of
/// `0.5 T + 0.25 * 2 T = 3 + time` is 4 at the end of the run.
#[test]
fn a_walked_comprehension_hands_a_record_over_without_its_text() {
    let result = run("package P \
           partial function Scalar input Real u; output Real y; end Scalar; \
           record Data String name; Real a; Real b[2]; end Data; \
           constant Data data[2] = {Data(name = \"A\", a = 1, b = {0, 0}), \
                                    Data(name = \"B\", a = 2, b = {0, 0})}; \
           function solve \
             input Scalar f; input Real lo; input Real hi; output Real x; \
           protected \
             Real mid; Real step; \
           algorithm \
             x := lo; \
             step := hi - lo; \
             while abs(step) > 1e-9 loop \
               step := step/2; \
               mid := x + step; \
               if f(mid) < 0 then x := mid; end if; \
             end while; \
           end solve; \
           function hi input Data d; input Real T; output Real y; \
           algorithm y := d.a*T + d.b[1]; end hi; \
           function g input Real T; input Real X[2]; output Real y; \
           algorithm y := X * {P.hi(data[i], T) for i in 1:2}; end g; \
           function res extends Scalar; input Real h; input Real X[2]; \
             algorithm y := g(u, X) - h; end res; \
           model M \
             Real T; \
           equation \
             T = solve(function res(h = 3 + time, X = {0.5, 0.25}), 0, 100); \
             annotation(experiment(StopTime=1)); \
           end M; \
         end P;");
    let root = result.rows.last().expect("a final row")[1];
    assert!(
        (root - 4.0).abs() < 1e-6,
        "the root is 4, and this said {root}"
    );
}

/// A body of a base package that reads nothing of its medium but the
/// records the medium writes out whole, walked under that medium.
///
/// The ideal gas mixtures solve for a temperature from an entropy with
/// `s_TX`, which sums `s0_T(data[i], T) * X[i]` and reads nothing else
/// of the medium. Whether a body is carried under its medium was asked
/// of numbers and lists of numbers alone, so a list of `DataRecord`
/// constructors - text, negative coefficients, `R / MM` - did not count,
/// the body was walked under the base's name, and `data[1]` named
/// nothing there. Under the medium, the element of the list went over
/// as a constructor with its gas's name in it. The root of
/// `1 * T * 0.5 + 3 * T * 0.5 = 8 + time`, with the medium's own data,
/// is 4.5 at the end of the run; the base's data would give another
/// number or none.
#[test]
fn a_walked_body_reads_the_records_its_medium_writes_out() {
    let result = run("package P \
           partial function Scalar input Real u; output Real y; end Scalar; \
           record Data String name; Real a; Real b; end Data; \
           function solve \
             input Scalar f; input Real lo; input Real hi; output Real x; \
           protected \
             Real mid; Real step; \
           algorithm \
             x := lo; \
             step := hi - lo; \
             while abs(step) > 1e-9 loop \
               step := step/2; \
               mid := x + step; \
               if f(mid) < 0 then x := mid; end if; \
             end while; \
           end solve; \
           function one input Data d; input Real T; output Real y; \
           algorithm y := d.a*T + d.b; end one; \
           package Base \
             constant Integer nX = 2; \
             constant Data data[nX]; \
             function s input Real T; input Real X[nX]; output Real y; \
             algorithm y := sum(P.one(data[i], T)*X[i] for i in 1:size(X, 1)); \
               annotation(Inline = true); end s; \
             function sp input Real T; input Real X[nX]; output Real y; \
             algorithm y := s(T, X); end sp; \
             function T_s input Real h; input Real X[nX]; output Real T; \
             protected \
               function f extends P.Scalar; input Real h; input Real X[nX]; \
               algorithm y := sp(u, X) - h; end f; \
             algorithm T := P.solve(function f(h = h, X = X), 0, 100); end T_s; \
           end Base; \
           package Gas extends Base( \
             data = {Data(name = \"A\", a = 2/2, b = -0.5 + 0.5), \
                     Data(name = \"B\", a = 3, b = -0.0)}); \
           end Gas; \
           model M \
             Real T; \
           equation \
             T = Gas.T_s(8 + time, {0.5, 0.5}); \
             annotation(experiment(StopTime=1)); \
           end M; \
         end P;");
    let root = result.rows.last().expect("a final row")[1];
    assert!(
        (root - 4.5).abs() < 1e-6,
        "the root is 4.5, and this said {root}"
    );
}

/// A record the walk lays out as a list, given the product of two such
/// records. The walk knows no record operator: `a * b` of two lists
/// is read as their scalar product, a single number, and that number
/// landed on the name `c` while the walk reads `c.re` from `c[1]`,
/// which was never written. The answer came out 0 every time, where
/// the real part is 1*3 - 2*4 = -5 per pass. Until the walk can work
/// the record's own `'*'`, the assignment is refused by name. Red with
/// `OXIDELICA_NO_WHOLE_ARRAY_GUARD=1`, on a silent zero.
#[test]
fn a_walked_record_given_one_number_is_refused_and_not_left_at_zero() {
    // A record that declares no operator: `a * b` of two of them is
    // nothing the language defines, and the walk still says so rather
    // than leave `c` at zero.
    let source = "model V8 record C Real re; Real im; end C; \
         function f input Real x; output Real y; \
         protected C a = C(1, 2); C b = C(3, 4); C c; Integer k = 0; \
         algorithm y := 0; while k < integer(x) + 1 loop k := k + 1; c := a * b; \
         y := y + c.re; end while; end f; \
         Real y = f(1 + time); end V8;";
    let error = run_err(source);
    assert!(error.contains("`c` is held element by element"), "{error}");
}

/// The same product of two records that do declare `'*'` is that
/// operator's answer: (1 + 2i)(3 + 4i) = -5 + 10i, added up twice at
/// the start, where `x` is one.
#[test]
fn a_walked_product_of_operator_records_is_their_operator() {
    let source = "model V8 operator record C Real re; Real im; \
         encapsulated operator function '*' input C a; input C b; output C c; \
         algorithm c := C(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re); end '*'; \
         end C; \
         function f input Real x; output Real y; \
         protected C a = C(1, 2); C b = C(3, 4); C c; Integer k = 0; \
         algorithm y := 0; while k < integer(x) + 1 loop k := k + 1; c := a * b; \
         y := y + c.re; end while; end f; \
         Real y = f(1 + time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end V8;";
    let result = run(source);
    let at = result.columns.iter().position(|c| c == "y").unwrap();
    assert!(
        (result.rows[0][at] + 10.0).abs() < 1e-12,
        "{}",
        result.rows[0][at]
    );
}

/// A record field whose value is a call the run walks takes that call
/// as its value, even where the record is chosen by an `if`.
///
/// The analytic loops' `Cylinder` orients itself with
/// `if rotationType == ... then from_nxy(...) else if ...`, a three-way
/// choice of records whose matrix field is a body the run walks. That
/// value comes apart into one expression per field - the choice of
/// calls for the matrix, three zeros for the vector - which is four
/// things where the record holds twelve numbers, and counted by numbers
/// it fitted nothing and was dropped: every field bound to nothing.
/// One expression standing for a whole array field is that field's
/// value. The orientation here is not the identity, so a field taken
/// from the wrong place, or left at zero, shows in the number.
#[test]
fn a_record_chosen_by_an_if_hands_its_walked_matrix_field_on() {
    let r = run("model M \
           function length input Real v[:]; output Real r; algorithm r := sqrt(v*v); end length; \
           function normalize input Real v[:]; output Real r[size(v, 1)]; \
             algorithm r := smooth(0, if length(v) >= 1e-13 then v/length(v) else v/1e-13); \
           end normalize; \
           function from_nxy input Real n_x[3]; input Real n_y[3]; output Real T[3,3]; \
           protected \
             Real e_x[3] = normalize(n_x); \
             Real e_y[3] = normalize(n_y); \
             Real n_z_aux[3] = cross(e_x, e_y); \
             Real n_y_aux[3] = if n_z_aux*n_z_aux > 1e-6 then e_y \
               else if abs(e_x[1]) > 1e-6 then {0,1,0} else {1,0,0}; \
             Real e_z[3] = normalize(cross(e_x, n_y_aux)); \
           algorithm T := {e_x, cross(e_z, e_x), e_z}; \
           end from_nxy; \
           record Rr Real T[3,3]; Real w[3]; end Rr; \
           function f input Real a[3]; input Real b[3]; output Rr r; \
             algorithm r := Rr(T = from_nxy(a, b), w = zeros(3)); end f; \
           parameter Integer k = 2; \
           parameter Real n_x[3] = {0,2,0}; \
           parameter Real n_y[3] = {-3,0,0}; \
           final parameter Rr R = if k == 1 then f(n_y, n_x) \
             else if k == 2 then f(n_x, n_y) else f(n_y, n_x); \
           Real x(start = 0, fixed = true); \
         equation der(x) = R.T[1,2] + 10*R.T[2,1] + 100*R.T[3,3]; \
         annotation(experiment(StopTime = 1)); end M;");
    // e_x = {0,1,0}, e_y = {-1,0,0}, e_z = {0,0,1}: T[1,2] = 1,
    // T[2,1] = -1, T[3,3] = 1, so x grows at 1 - 10 + 100 = 91.
    let x = r.columns.iter().position(|c| c == "x").unwrap();
    let last = r.rows.last().unwrap();
    assert!((last[x] - 91.0).abs() < 1e-9, "x = {}", last[x]);
}

/// The column of a result named `name`.
fn column(result: &SimResult, name: &str) -> usize {
    result.columns.iter().position(|c| c == name).unwrap()
}

#[test]
fn a_walked_body_that_promises_a_derivative_is_differentiated_through_its_statements() {
    // A `return` under a condition only the run can decide leaves the
    // call standing, and `der(y)` reaches it in index reduction. The
    // body says it is twice differentiable, so its derivative is
    // written out from its statements: `k*x^2` with `x = 2t` and
    // `k = 3` is `12t^2`, whose rate is `24t` and whose second rate
    // is 24. The second derivative is a derived body of a derived body,
    // whose rates must not take the names of the first one's: spelled
    // alike, the first rate came out as `-2x` rather than `2x`.
    let source = "model M function f input Real x; input Real k = 1; output Real y; \
         algorithm if x < -5 then y := 0; return; end if; y := k*x*x; \
         annotation(smoothOrder = 2); end f; \
         Real x; Real y; Real yd; Real ydd; Real z; Real zd; \
         equation x = 2*time; y = f(x, 3); yd = der(y); ydd = der(yd); \
         z = f(time); zd = der(z); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;";
    let result = run(source);
    let last = result.rows.last().unwrap();
    assert!((last[column(&result, "y")] - 12.0).abs() < 1e-9);
    assert!(
        (last[column(&result, "yd")] - 24.0).abs() < 1e-9,
        "yd = {}",
        last[column(&result, "yd")]
    );
    assert!(
        (last[column(&result, "ydd")] - 24.0).abs() < 1e-9,
        "ydd = {}",
        last[column(&result, "ydd")]
    );
    assert!(
        (last[column(&result, "zd")] - 2.0).abs() < 1e-9,
        "zd = {}",
        last[column(&result, "zd")]
    );
    // A body that promises nothing is still refused by name.
    let silent = source.replace("annotation(smoothOrder = 2); ", "");
    assert!(compile_err(&silent).contains("cannot differentiate a call of several arguments"));
}

#[test]
fn a_walked_body_takes_abs_on_the_side_the_walk_stands_on() {
    // `abs` inside a derived body is `du` above zero and `-du` below.
    // `abs(x - 1)` with `x = time` is `1 - t` until one and `t - 1`
    // after: the rate is -1 at the half and 1 at the end.
    let result = run("model M function f input Real x; output Real y; \
         algorithm if x > 100 then y := 0; return; end if; y := abs(x - 1); \
         annotation(smoothOrder = 1); end f; \
         Real y; Real yd; equation y = f(time); yd = der(y); \
         annotation(experiment(StopTime = 2, Interval = 0.5)); end M;");
    let yd = column(&result, "yd");
    assert!(
        (result.rows[1][yd] + 1.0).abs() < 1e-9,
        "yd = {}",
        result.rows[1][yd]
    );
    assert!((result.rows.last().unwrap()[yd] - 1.0).abs() < 1e-9);
}

#[test]
fn a_walked_body_reads_an_array_handed_to_it_as_still() {
    // The gas data of the media are an array of coefficients handed to
    // a walked body. Still at the call, they are still inside it, and
    // the derivative of `a[1] + a[2]*x + a[3]*x^2` with `a = {1, 2, 3}`
    // and `x = 1 + t` is `2 + 6x`: 14 at t = 1. The body also calls a
    // function of its own that promises nothing and is one assignment,
    // which differentiates as its expression would inlined. Handed a
    // moving array instead, the array carries a rate of its own:
    // `y = x + 2x + 3x^2` has the rate `1 + 2 + 6x`, 15 at t = 1,
    // where the array read as still would have answered 14.
    let source = "model M function g input Real u; output Real v; \
         algorithm v := u*u; end g; \
         function f input Real a[3]; input Real x; output Real y; \
         algorithm if x > 100 then y := 0; return; end if; \
         y := a[1] + a[2]*x + a[3]*g(x); \
         annotation(Inline = false, smoothOrder = 2); end f; \
         constant Real d[3] = {1, 2, 3}; \
         Real x(start = 1, fixed = true); Real y; Real yd; \
         equation der(x) = 1; y = f(d, x); yd = der(y); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;";
    let result = run(source);
    let last = result.rows.last().unwrap();
    assert!((last[column(&result, "y")] - 17.0).abs() < 1e-9);
    assert!(
        (last[column(&result, "yd")] - 14.0).abs() < 1e-9,
        "yd = {}",
        last[column(&result, "yd")]
    );
    let moving = source.replace("y = f(d, x)", "y = f({x, 2, 3}, x)");
    let result = run(&moving);
    let last = result.rows.last().unwrap();
    assert!(
        (last[column(&result, "yd")] - 15.0).abs() < 1e-9,
        "yd = {}",
        last[column(&result, "yd")]
    );
}

#[test]
fn a_walked_body_handed_a_moving_array_takes_its_rate() {
    // The array carries a rate of its own:
    // `f({x, 2, 3}, x) = x + 2x + 3x^2`, whose rate at x = 2 is
    // 1 + 2 + 12 = 15. Read as still it would answer 14.
    let source = "model M \
         function f input Real a[3]; input Real x; output Real y; \
         algorithm if x > 100 then y := 0; return; end if; \
         y := a[1] + a[2]*x + a[3]*x*x; \
         annotation(Inline = false, smoothOrder = 2); end f; \
         Real x(start = 1, fixed = true); Real y; Real yd; \
         equation der(x) = 1; y = f({x, 2, 3}, x); yd = der(y); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;";
    let result = run(source);
    let last = result.rows.last().unwrap();
    assert!(
        (last[column(&result, "yd")] - 15.0).abs() < 1e-9,
        "yd = {}",
        last[column(&result, "yd")]
    );
}

#[test]
fn a_call_that_does_not_name_the_unknown_has_no_slope_in_it() {
    // `abs(-0.01)` names nothing that moves, and the slope of this
    // equation in `x` is `sqrt(0.01)`, whatever `abs` would need to be
    // differentiated by. It used to be refused for the `abs`.
    let result = run("model M Real x; Real y; Real yd; \
         equation x = time - 1; y = x*sqrt(abs(-0.01)); yd = der(y); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let last = result.rows.last().unwrap();
    assert!((last[column(&result, "yd")] - 0.1).abs() < 1e-12);
}

#[test]
fn a_record_input_divided_inside_a_body_is_the_records_own_division() {
    // An input handed a record is bound field by field, `x.re` and
    // `x.im`, and the bare `x` was asked of the caller's table of
    // records, which had never heard of it. So `x / C(3, 1)` took `x`
    // for a number, built `C(x, 0)` from it, and the input's own name
    // reached the flat model with nothing declaring it. A local record
    // went the same way.
    let result = run("operator record C Real re; Real im; \
         encapsulated operator function '/' input C a; input C b; output C c; \
         algorithm c := C((a.re * b.re + a.im * b.im) / (b.re * b.re + b.im * b.im), \
         (a.im * b.re - a.re * b.im) / (b.re * b.re + b.im * b.im)); \
         end '/'; end C; \
         function f input C x; output C y; algorithm y := x / C(3, 1); end f; \
         function g input C x; output C y; protected C z; \
         algorithm z := C(3, 1); y := x / z; end g; \
         model M C a(re = 1, im = 2); C p = f(a); C q = g(a); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    // (1 + 2i) / (3 + i) = (5 + 5i) / 10.
    for name in ["p.re", "p.im", "q.re", "q.im"] {
        assert!((last_of(&result, name) - 0.5).abs() < 1e-12, "{name}");
    }
}

#[test]
fn a_function_answering_a_record_is_divided_by_the_records_own_division() {
    // `sin(a) / cos(a)` of the complex library: a call whose one output
    // is a record was not read as that record, so the two results
    // reached the array layer as two lists of two and the model was
    // refused for an array standing as a divisor.
    let result = run("operator record C Real re; Real im; \
         encapsulated operator function '/' input C a; input C b; output C c; \
         algorithm c := C((a.re * b.re + a.im * b.im) / (b.re * b.re + b.im * b.im), \
         (a.im * b.re - a.re * b.im) / (b.re * b.re + b.im * b.im)); \
         end '/'; end C; \
         function twice input C x; output C y; algorithm y := C(2 * x.re, 2 * x.im); end twice; \
         function swap input C x; output C y; algorithm y := C(x.im, x.re); end swap; \
         model M C a(re = 1, im = 2); C q = twice(a) / swap(a); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    // (2 + 4i) / (2 + i) = (8 + 6i) / 5.
    assert!((last_of(&result, "q.re") - 1.6).abs() < 1e-12);
    assert!((last_of(&result, "q.im") - 1.2).abs() < 1e-12);
}

#[test]
fn a_check_in_a_body_compares_records_with_the_records_own_relation() {
    // `assert(ref == res, ...)` of two local records was worked out with
    // no table of records, so it compared two numbers named `ref` and
    // `res` and the run met names nothing declares. A comparison that
    // is false must still stop the run.
    let source = |im: &str| {
        format!(
            "operator record C Real re; Real im; \
             encapsulated operator function '==' input C a; input C b; output Boolean r; \
             algorithm r := a.re == b.re and a.im == b.im; end '=='; end C; \
             function t output Boolean ok; protected C ref; C res; \
             algorithm res := C(-1, -1); ref := C(-1, {im}); \
             assert(ref == res, \"differ\"); ok := true; end t; \
             model M Boolean result; algorithm when initial() then result := t(); end when; \
             annotation(experiment(StopTime = 0)); end M;"
        )
    };
    let result = run(&source("-1"));
    assert_eq!(last_of(&result, "result"), 1.0);
    let model = parse_model(&source("-2")).unwrap();
    let refused = compile(&model).unwrap().simulate().unwrap_err().to_string();
    assert!(refused.contains("differ"), "{refused}");
}

#[test]
fn a_record_local_given_a_value_on_its_declaration_is_read_by_field() {
    // `C b = C(2, 3)` of a body was bound whole, as a list of two, and
    // the body's `b.im` then reached the flat model as a name nothing
    // declares.
    let result = run("record C Real re; Real im; end C; \
         function t output Real r; protected C b = C(2, 3); algorithm r := b.re + 10 * b.im; end t; \
         model M Real result; algorithm when initial() then result := t(); end when; \
         annotation(experiment(StopTime = 0)); end M;");
    assert_eq!(last_of(&result, "result"), 32.0);
}

#[test]
fn a_package_record_constant_is_read_bare_and_by_field() {
    // `constant C j = C(0, 1)` of a package, read inside its functions:
    // bare, as `ComplexMath.asin` writes `-j*log(...)`, and by field.
    // The constructor gives its fields in order, and the field road
    // read only named arguments, so `j.im` had no value; and a bare `j`
    // was asked only as a number or a list and reached the flat model
    // as a name nothing declares.
    let result = run("package P operator record C Real re; Real im; \
         encapsulated operator function '*' input C a; input C b; output C c; \
         algorithm c := C(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re); \
         end '*'; end C; \
         constant C j = C(0, 1); \
         function f input Real x; output Real y; algorithm y := x * j.im; end f; \
         function h input Real x; output Real y; protected C z; \
         algorithm z := j; y := x * z.im + z.re; end h; \
         model M Real a = f(2); Real c = h(4); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M; end P;");
    assert_eq!(last_of(&result, "a"), 2.0);
    assert_eq!(last_of(&result, "c"), 4.0);
}

#[test]
fn a_parameter_worked_out_by_a_checking_body_keeps_the_check_in_flat_names() {
    // `p = f(R(a = a))`, where the body checks `c.a > 0`. A settling
    // that failed left that check on the pile in the body's own
    // spelling, and the run refused `c.a` as a name nothing declares.
    // And where `p` comes to a whole number, the loop that measures
    // lengths took it as the parameter's value and threw the check away,
    // so `a = -3` ran to `y = -12`. The model runs where the check holds
    // and is refused where it does not, whether `p` is whole or not.
    let source = |a: &str| {
        format!(
            "model W record R Real a = 1; end R; \
             function f input R c; output Real y; \
             algorithm assert(c.a > 0, \"positive\"); y := 2 * c.a; end f; \
             parameter Real a = {a}; parameter Real p = f(R(a = a)); Real y; \
             equation y = p * (1 + time); \
             annotation(experiment(StopTime = 1)); end W;"
        )
    };
    let result = run(&source("3"));
    assert_eq!(last_of(&result, "y"), 12.0);
    for a in ["-3", "-1.25"] {
        let model = parse_model(&source(a)).unwrap();
        let refused = compile(&model).unwrap().simulate().unwrap_err().to_string();
        assert!(refused.contains("assertion failed"), "{a}: {refused}");
        assert!(refused.contains("positive"), "{a}: {refused}");
    }
}

#[test]
fn a_walked_function_written_as_a_short_class_runs_its_base_body() {
    // `function g = f(final check = false)` writes no statements of its
    // own: they are `f`'s. A body walked at run time travelled with the
    // short class's empty algorithm, every field of its record stayed
    // at nought, and the moist air's speed of sound came out as zero
    // through `sqrt(max(0, NaN))`. The `while` keeps `f` from being
    // written out, so it is walked; `g` must answer what `f` answers.
    let result = run("package Y record R Real a; Real b; end R; \
         function f input Real x; input Boolean check = true; output R r; \
         protected Real s; Integer i; \
         algorithm s := 0; i := 0; \
         while s < x loop s := s + 1; i := i + 1; end while; \
         r.a := s; r.b := 2*i; end f; \
         function g = f(final check = false); \
         model M Real x = 2.5 + time; R r1 = f(x); R r2 = g(x); \
         annotation(experiment(StopTime = 0.1)); end M; end Y;");
    assert_eq!(last_of(&result, "r1.a"), 3.0);
    assert_eq!(last_of(&result, "r2.a"), 3.0);
    assert_eq!(last_of(&result, "r2.b"), 6.0);
}

#[test]
fn a_length_named_by_a_local_of_the_body_is_measured() {
    // The pump's polynomial curve sizes its matrix `P[N, N]` with a
    // local `Integer N = size(V, 1)`, and solves for its coefficients
    // in another local's binding. The locals were not among what a
    // length was read against, so `P` took no shape and `dgesv` was
    // handed it as four numbers where nine were written. Through the
    // three points the quadratic is 100 - 33333.3 V - 2.2e7 V^2, which
    // at V = 0.0005 is 250/3.
    let result = run("package H2 function dgesv_vec input Real A[:, size(A, 1)]; input Real b[size(A, 1)]; output Real x[size(A, 1)] = b; output Integer info; protected Integer n = size(A, 1); Integer nrhs = 1; Real Awork[size(A, 1), size(A, 1)] = A; Integer lda = max(1, size(A, 1)); Integer ldb = max(1, size(b, 1)); Integer ipiv[size(A, 1)]; external \"FORTRAN 77\" dgesv(n, nrhs, Awork, lda, ipiv, x, ldb, info); end dgesv_vec; function solve input Real A[:, size(A, 1)]; input Real b[size(A, 1)]; output Real x[size(b, 1)]; protected Integer info; algorithm (x, info) := dgesv_vec(A, b); end solve; function f input Real x; input Real V[:]; input Real H[:]; output Real y; protected Integer N = size(V, 1); Real P[N, N] = {{if j > 1 then V[i]^(j-1) else 1 for j in 1:N} for i in 1:N}; Real c[size(V, 1)] = solve(P, H); algorithm y := c[1] + c[2]*x + c[3]*x^2; end f; model M Real a = f(0.0005 + 0*time, {0, 0.001, 0.0015}, {100, 50, 0}); annotation(experiment(StopTime = 0.1)); end M; end H2; ");
    assert!((last_of(&result, "a") - 250.0 / 3.0).abs() < 1e-9);
}

#[test]
fn an_imported_function_is_called_where_a_built_in_shares_its_name() {
    // `import Modelica.ComplexMath.sum` is how a battery's impedance
    // adds its phasors. The bare `sum` was taken for the built-in, the
    // list of records was flattened into one total with the real and
    // imaginary parts added together, and the model was refused for
    // an equation between a phasor and a number. Inside the function
    // the reduction is written `.sum`, the built-in with its path
    // resolved away, and `v[:].re` of two records was read by place,
    // as if the two records were the two fields of one. The imported
    // `sum` must add the phasors, and the plain `sum` beside it must
    // still add numbers.
    let result = run("package P operator record C Real re; Real im; \
         encapsulated operator function '+' input C a; input C b; output C c; \
         algorithm c := C(a.re + b.re, a.im + b.im); end '+'; end C; \
         function sum input C v[:]; output C r; \
         algorithm r := C(.sum(v[:].re), .sum(v[:].im)); annotation(Inline = true); end sum; \
         model M import P.sum; Real f = 1 + time; C z = sum({C(1, f), C(2, 5)}); \
         Real s = .sum({1.0, f}); \
         annotation(experiment(StopTime = 1)); end M; end P;");
    assert_eq!(last_of(&result, "z.re"), 3.0);
    assert_eq!(last_of(&result, "z.im"), 7.0);
    assert_eq!(last_of(&result, "s"), 3.0);
}

#[test]
fn a_field_read_off_a_slice_of_two_records_is_one_field_of_each() {
    // Two records and two fields look alike once the records are worked
    // out: `v[:].re` of a `Complex v[2]` was read as the field `re` of
    // one record whose fields were `v[1]` and `v[2]`, and the model was
    // refused for a name nothing declares. With three records the slice
    // was read element by element and was right, which is what made the
    // case of two a wrong reading rather than a missing one.
    let result = run("model S record C Real re; Real im; end C; \
         C v[2] = {C(1, 10 + time), C(2, 20)}; Real r[2] = v[:].re; Real s = sum(v[:].im); \
         annotation(experiment(StopTime = 1)); end S;");
    assert_eq!(last_of(&result, "r[1]"), 1.0);
    assert_eq!(last_of(&result, "r[2]"), 2.0);
    assert_eq!(last_of(&result, "s"), 31.0);
}

#[test]
fn a_record_array_sized_by_the_declaration_is_summed_whole_up_an_extends() {
    // A battery cell's record writes `extends CellData(R0 = Ri -
    // sum(rcData.R))` and is declared with two RC elements where its
    // default has one. The record's fields were measured off the
    // record's own defaults before anything was instantiated, so the
    // sum came to the first element alone and `R0` came out 0.8 where
    // 1 - 0.2 - 0.1 is owed - a wrong number given without a word. The
    // same declarations in a `model` were right.
    let result = run("model R0 record RC parameter Real R = 1; end RC; \
         record Base parameter Real Ri = 1; parameter Real R0 = Ri; end Base; \
         record CD extends Base(R0 = Ri - sum(rcData.R)); parameter Integer nRC = 1; \
         parameter RC rcData[nRC] = {RC(R = 0)}; end CD; \
         parameter CD cd(nRC = 2, rcData = {RC(R = 0.2), RC(R = 0.1)}); \
         Real y = cd.R0 * (1 + 0 * time); \
         annotation(experiment(StopTime = 1)); end R0;");
    assert!(
        (last_of(&result, "y") - 0.7).abs() < 1e-12,
        "{}",
        last_of(&result, "y")
    );
}

#[test]
fn a_call_filling_several_targets_reads_a_local_record_as_it_now_stands() {
    // A local record taken whole from an input, a field of it written
    // over, and then the record handed to a call filling two targets.
    // The call's outputs name the record's fields, `q.b` and `q.c`,
    // spelled by the inlining after the body's bindings were put in, so
    // they have to be bound once more - an assignment of one target
    // does that. Without it the fields left the body as names nothing
    // declares, which is the `int_f.m_corDepCap` that stopped the JFET
    // of `Spice3.Examples.CascodeCircuit`.
    let result = run("model R record Rec Real a; Real b; Real c; end Rec; \
         function k input Rec r; input Real u; output Real p; output Real q; \
           algorithm p := r.b * u; q := r.c + r.a; end k; \
         function f input Rec r; input Real u; output Real y; protected Rec q; \
           algorithm q := r; q.a := 10 * u; (q.b, q.c) := k(q, u); y := q.b + q.c; end f; \
         Rec r0(a = 1, b = 3, c = 4); Real y; \
         equation y = f(r0, time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end R;");
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    for row in &result.rows {
        let u = row[0];
        // b = 3u, c = 4 + 10u, so y = 4 + 13u.
        assert!(
            (row[y] - (4.0 + 13.0 * u)).abs() < 1e-9,
            "y = {} at t = {u}",
            row[y]
        );
    }
}

#[test]
fn a_record_of_another_type_is_matched_to_an_input_by_field_name() {
    // A record is compatible with any other whose fields have the same
    // names, and a call hands it over field for field by name. Here `A`
    // declares `d, r, delta, k` and the function takes a `B` declaring
    // `d, delta, k, r`, the same four in another order - the shape of
    // the standard library's bends, which hand their `Fittings`
    // geometry to a `Dissipation` input. Matched by place, `r` was read
    // as `delta` and the bend's pressure loss came out 3.3e8 Pa where
    // 2.8 Pa is right. Three roads: the record named, the record built
    // in the call, and the record handed on whole by a body that took
    // it as an `A`.
    let result = run("model R \
           record A Real d; Real r; Real delta = 1.5; Real k = 2.5e-5; end A; \
           record B Real d = 0.1; Real delta = 0.5; Real k = 0; Real r = 0.05; end B; \
           function f input B b; output Real y; \
             algorithm y := 1000 * b.d + 100 * b.delta + 10 * b.k + b.r; end f; \
           function g input A a; output Real y; algorithm y := f(a); end g; \
           parameter A a(d = 1, r = 2); \
           Real y1 = f(a); Real y2 = g(a); Real y3 = f(A(d = 1, r = 2)); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end R;");
    for name in ["y1", "y2", "y3"] {
        let at = result.columns.iter().position(|c| c == name).unwrap();
        for row in &result.rows {
            // 1000 * 1 + 100 * 1.5 + 10 * 2.5e-5 + 2.
            assert!(
                (row[at] - 1152.00025).abs() < 1e-9,
                "{name} = {} at t = {}",
                row[at],
                row[0]
            );
        }
    }
}

#[test]
fn a_record_of_constants_handed_on_whole_keeps_its_constants() {
    // A record of nothing but constants, taken whole by one body and
    // handed on to another - the Spice3 transistors hand their
    // `SpiceConstants` from `mos1Precalc` down to `drainCur` that way.
    // A constructor takes no constants (12.6.1), so rebuilding such a
    // record as a call to keep the order of its fields leaves it with
    // none, and the callee was refused for wanting twenty-one and
    // getting nothing. The order is the record's own on both sides
    // here, so nothing is to be rebuilt.
    let result = run("model R \
           record C constant Real a = 2; constant Real b = 3; end C; \
           function f input C c; input Real u; output Real y; \
             algorithm y := c.a * u + c.b; end f; \
           function g input C c; input Real u; output Real y; \
             algorithm y := f(c, u); end g; \
           constant C k; Real y = g(k, time); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end R;");
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    for row in &result.rows {
        assert!(
            (row[y] - (2.0 * row[0] + 3.0)).abs() < 1e-12,
            "y = {} at t = {}",
            row[y],
            row[0]
        );
    }
}

#[test]
fn a_table_hunt_taken_as_a_tuple_is_differentiated_through_its_body() {
    // `Vectors.interpolate` of the library, cut down: a `while` hunts the
    // row, the two outputs are taken as a tuple, and the model asks for
    // `der(x)`. Four links stood in the way: the promise written as
    // `smoothOrder(normallyConstant = x) = 100` was not read as an
    // order, `x[i]` of a still array with a hunted `i` was refused as a
    // subscript, the first output of the tuple was refused as one too,
    // and a promise of a hundred orders wrote bodies for minutes. The
    // slope of the squares between the rows is 1, 3, 5.
    let result = run("model D6 function interp input Real x[:]; \
         input Real y[size(x, 1)]; input Real xi; output Real yi; \
         output Integer iNew = 1; protected Integer i = 1; algorithm \
         while i < size(x, 1) - 1 and xi >= x[i + 1] loop i := i + 1; end while; \
         yi := y[i] + (y[i + 1] - y[i])*(xi - x[i])/(x[i + 1] - x[i]); iNew := i; \
         annotation(smoothOrder(normallyConstant = x, normallyConstant = y) = 100); \
         end interp; \
         parameter Real tabx[:] = {0, 1, 2, 3, 4, 5}; \
         parameter Real taby[:] = tabx .* tabx; Real x, y; Integer i; \
         equation (x, i) = interp(tabx, taby, time); y = der(x); \
         annotation(experiment(StopTime = 2.5, Interval = 0.5)); end D6;");
    let (x, y) = (
        result.columns.iter().position(|c| c == "x").unwrap(),
        result.columns.iter().position(|c| c == "y").unwrap(),
    );
    for row in &result.rows {
        let t = row[0];
        let slope = 2.0 * t.floor() + 1.0;
        assert!((row[y] - slope).abs() < 1e-9, "y = {} at t = {t}", row[y]);
        let row_at = t.floor();
        let line = row_at * row_at + slope * (t - row_at);
        assert!((row[x] - line).abs() < 1e-9, "x = {} at t = {t}", row[x]);
    }
}

#[test]
fn a_medium_state_holding_an_array_travels_through_two_walked_bodies() {
    // `FlueGasSixComponents` without the library around it: a medium's
    // state is `{p, T, X[nX]}` with `nX` a constant of the package, one
    // walked body builds it from a constructor and another reads it
    // field by field. Four links stood in the way: the state was not
    // laid out at all because `X[nX]` was measured without the package,
    // the constructor assigned whole was refused as one number, the
    // eight numbers the walk answered with were taken as three fields'
    // places, and the reader that wanted three fields was handed five.
    // The sum is worked out by hand: 301 times the fractions over the
    // molar masses.
    let result = run(
        "package G5 package Base constant Real MMs[:]; constant Integer nX = 3; \
         record State Real p; Real T; Real X[nX]; end State; \
         function visc input State state; output Real eta; protected Integer k; \
         algorithm k := 0; while k < state.T / 1000 loop k := k + 1; end while; \
         eta := state.T * sum(state.X[i] / MMs[i] for i in 1:nX); end visc; \
         function setState input Real p; input Real T; input Real X[:]; \
         output State state; protected Integer k; \
         algorithm k := 0; while k < T / 1000 loop k := k + 1; end while; \
         state := State(p = p, T = T, X = X); end setState; end Base; \
         package Gas extends Base(MMs = {0.028, 0.032, 0.044}); end Gas; end G5; \
         model M Real T(start = 300, fixed = true); Real X[3] = {0.2, 0.3, 0.5}; Real eta; \
         equation der(T) = 1; eta = G5.Gas.visc(G5.Gas.setState(1e5, T, {X[1], X[2], X[3]})); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let hand = 301.0 * (0.2 / 0.028 + 0.3 / 0.032 + 0.5 / 0.044);
    let eta = result.rows.last().unwrap()[at("eta")];
    assert!(
        (eta - hand).abs() < 1e-9 * hand,
        "eta = {eta}, by hand {hand}"
    );
}

/// `size(b, 1) > 0 and min(b)` is how the library guards a reduction of
/// an empty vector (`BooleanVectors.allTrue`). Expanding `min(b)` behind
/// a false guard refused the model with "`min` of an empty array"; a
/// settled left side now decides `and` and `or` alone, and the guard
/// gives its answer for both an empty and a full vector.
#[test]
fn a_settled_guard_keeps_an_empty_reduction_unasked() {
    let result = run("model E \
           function allT input Boolean b[:]; output Boolean r; \
           algorithm r := size(b, 1) > 0 and min(b); end allT; \
           function anyT input Boolean b[:]; output Boolean r; \
           algorithm r := size(b, 1) == 0 or max(b); end anyT; \
           Boolean y = allT(fill(true, 0)); Boolean z = allT({true, true}); \
           Boolean w = anyT(fill(false, 0)); Real x(start = 0); \
         equation der(x) = if y then 1 else if z then 2 else 3; \
         annotation(experiment(StopTime = 1)); end E;");
    assert_eq!(last_of(&result, "y"), 0.0);
    assert_eq!(last_of(&result, "z"), 1.0);
    assert_eq!(last_of(&result, "w"), 1.0);
    assert!((last_of(&result, "x") - 2.0).abs() < 1e-9);
}

/// An iterator is the iteration's even where the model has an array of
/// the same name: `SMPM_ResistiveBraking` declares `k[3]`, and the
/// phasor blocks it holds write `{cos(-phi[k]) ... for k in 1:m}`. The
/// array was read for the iterator and each row became three, refused
/// as "6 element(s) but its value has 18".
#[test]
fn an_iterator_shadows_an_array_of_its_name() {
    let result = run("model K \
           block B parameter Integer m = 3; parameter Real phi[m] = {0, 2, 4}; \
             parameter Real T[m, 2] = {{cos(phi[k]), sin(phi[k])} for k in 1:m}; \
             Real y; equation y = T[2, 1]; end B; \
           parameter Real k[3] = {1, 2, 3}; B b; \
         annotation(experiment(StopTime = 1)); end K;");
    assert!((last_of(&result, "b.y") - 2f64.cos()).abs() < 1e-12);
}

/// An alias a base declares is redeclared by the `extends` clause that
/// names the base, and the extending class's own body reads the alias
/// as the clause set it. Read from the base's default, `Medium.g` was a
/// function nothing declared.
#[test]
fn an_extends_clause_redeclares_the_alias_its_own_body_reads() {
    let result = run("package I function f input Real x; output Real y; algorithm y := x; end f; end I; \
         package W extends I; function g input Real x; output Real y; algorithm y := 7 * x; end g; end W; \
         partial model B replaceable package Medium = I; end B; \
         model M extends B(redeclare package Medium = W); Real v = Medium.g(2); \
         annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M;");
    assert_eq!(result.rows[0][1], 14.0);
}

/// When the site and the `extends` clause both redeclare the alias, the
/// site's medium answers: what comes from outside outranks the clause.
#[test]
fn the_site_outranks_the_extends_clause_on_an_alias() {
    let result = run(
        "package I replaceable function g input Real x; output Real y; algorithm y := x; end g; end I; \
         package W extends I; redeclare function extends g algorithm y := 7 * x; end g; end W; \
         package S extends I; redeclare function extends g algorithm y := 5 * x; end g; end S; \
         partial model B replaceable package Medium = I; end B; \
         model C extends B(redeclare replaceable package Medium = W); Real v = Medium.g(2); end C; \
         model M C c(redeclare package Medium = S); \
         annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M;",
    );
    assert_eq!(result.rows[0][1], 10.0);
}

#[test]
fn a_local_array_of_records_is_read_field_by_field() {
    // The ice's Gibbs function declares `final Complex[2] t = {...}` and
    // reads `t[1].re`. The list arrived as a list of lists and was bound
    // element by element as plain numbers, so `t[1].re` lost its record
    // and was refused as an array of two written out.
    let result = run("model M record C Real re; Real im; end C; \
         function f input Real x; output Real y; \
         protected final C[2] t = {C(0.1, 0.2), C(0.3, 0.4)}; \
         algorithm y := t[1].re * x + t[2].im; end f; \
         Real z; equation z = f(time); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let last = result.rows.last().unwrap();
    let z = last[result.columns.iter().position(|c| c == "z").unwrap()];
    assert!((z - 0.5).abs() < 1e-12, "{z}");
}

#[test]
fn a_record_written_into_an_element_of_an_array_is_read_field_by_field() {
    // `o[1] := Complex(...)` of the ice's Gibbs function, read as
    // `o[1].re`: only a whole name was taken apart into its fields, so
    // the element answered nothing and the run met an unknown name.
    let result = run("model M record C Real re; Real im; end C; \
         function f input Real x; output Real y; \
         protected C o[2]; \
         algorithm o[1] := C(x, 1); o[2] := C(2 * x, 3); y := o[1].re + o[2].im; end f; \
         Real z; equation z = f(time + 1); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let last = result.rows.last().unwrap();
    let z = last[result.columns.iter().position(|c| c == "z").unwrap()];
    assert!((z - 5.0).abs() < 1e-12, "{z}");
}

/// An operator record of its own, the way the library writes `Complex`:
/// a constructor with a default imaginary part, and the operators as
/// functions of the record.
const OWN_COMPLEX: &str = "operator record C Real re; Real im; \
     encapsulated operator 'constructor' function fromReal import C; \
     input Real re; input Real im = 0; output C result(re = re, im = im); \
     algorithm annotation(Inline = true); end fromReal; end 'constructor'; \
     encapsulated operator '-' function subtract import C; input C a; input C b; \
     output C c; algorithm c := C(a.re - b.re, a.im - b.im); end subtract; end '-'; \
     encapsulated operator function '*' import C; input C a; input C b; output C c; \
     algorithm c := C(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re); end '*'; \
     end C;";

#[test]
fn an_operator_between_records_in_a_walked_body_is_the_records_function() {
    // A body the loop sends to the walk, with `a := C(x, 1) * C(2, x)`:
    // the walk read the two records as lists and was refused for
    // holding `a` element by element. The product's real part is
    // 2x - x = x.
    let result = run(&format!(
        "model M {OWN_COMPLEX} \
         function f input Real x; output Real y; protected C a; Integer k; \
         algorithm k := 0; while k < x loop k := k + 1; end while; \
         a := C(x, 1) * C(2, x); y := a.re + 10 * a.im; end f; \
         Real z; equation z = f(time + 1); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;"
    ));
    // x = 2: (2 + i)(2 + 2i) = 2 + 6i.
    assert!(
        (last_of(&result, "z") - 62.0).abs() < 1e-12,
        "{}",
        last_of(&result, "z")
    );
}

#[test]
fn a_record_beside_an_array_as_long_as_its_fields_goes_whole_to_each_call() {
    // Two records and a record of two fields are both arrays of two
    // once written out, and the one record was dealt out a field to
    // each multiplication: `2 * v` ended in (0, 0), `v * j` in (2, 0).
    // A row of a matrix is two names, and was read as one record.
    let result = run(&format!(
        "model M {OWN_COMPLEX} \
         function weigh input C c; input Real g[2]; output C r; \
         algorithm r := C(c.re * g[1], c.im * g[2]); end weigh; \
         function shift input C c; input Real x; output C r; \
         algorithm r := C(c.re + x, c.im); end shift; \
         C v[2] = {{C(1, 1), C(2, 3)}}; C j = C(0, 1); \
         C w[2] = 2 * v; C u[2] = v * j; C x[2] = j * v; C d[2] = v - j; \
         C g[2] = weigh(v, {{10, 100}}); C s[2] = shift(v, {{10, 20}}); \
         C A[2, 2] = {{{{C(1, 0), C(0, 1)}}, {{C(2, 0), C(3, 5)}}}}; C B[2, 2] = 2 * A; \
         annotation(experiment(StopTime = 0.1, Interval = 0.1)); end M;"
    ));
    for (name, re, im) in [
        ("w[1]", 2.0, 2.0),
        ("w[2]", 4.0, 6.0),
        ("u[1]", -1.0, 1.0),
        ("u[2]", -3.0, 2.0),
        ("x[1]", -1.0, 1.0),
        ("x[2]", -3.0, 2.0),
        ("d[1]", 1.0, 0.0),
        ("d[2]", 2.0, 2.0),
        ("g[1]", 10.0, 100.0),
        ("g[2]", 20.0, 300.0),
        ("s[1]", 11.0, 1.0),
        ("s[2]", 22.0, 3.0),
        ("B[1,2]", 0.0, 2.0),
        ("B[2,1]", 4.0, 0.0),
        ("B[2,2]", 6.0, 10.0),
    ] {
        let found = (
            last_of(&result, &format!("{name}.re")),
            last_of(&result, &format!("{name}.im")),
        );
        assert_eq!(found, (re, im), "{name}");
    }
}

#[test]
fn a_record_of_two_matrices_is_not_a_matrix_of_records() {
    // Two fields of two rows of two: the same nesting as two rows of
    // records of two fields, and one record all the same.
    let result = run("model M record P Real A[2, 2]; Real B[2, 2]; end P; \
         function f input P p; input Real x; output Real y[2]; \
         algorithm y := {p.A[1, 2] * x, p.B[2, 1] * x}; end f; \
         P p(A = {{1, 2}, {3, 4}}, B = {{5, 6}, {7, 8}}); Real y[2] = f(p, 10); \
         annotation(experiment(StopTime = 0.1, Interval = 0.1)); end M;");
    assert_eq!(last_of(&result, "y[1]"), 20.0);
    assert_eq!(last_of(&result, "y[2]"), 70.0);
}

#[test]
fn a_matrix_of_records_times_a_vector_is_refused_by_name() {
    // Two rows of two answered (5, 0), one scalar product over the
    // rows read as records, where the first row owes (1, 3).
    let refused = parse_model(&format!(
        "model M {OWN_COMPLEX} \
         C A[2, 2] = {{{{C(1, 0), C(0, 1)}}, {{C(2, 0), C(0, 0)}}}}; \
         C v[2] = {{C(1, 1), C(2, 0)}}; C w[2] = A * v; end M;"
    ))
    .err()
    .map(|trouble| trouble.to_string())
    .unwrap_or_default();
    assert!(refused.contains("with a matrix of them"), "{refused}");
}

#[test]
fn a_walked_array_of_operator_records_is_a_row_per_record() {
    // The ice's Gibbs function holds `Complex o[12]` and writes
    // `o[1] := (t[1] - Complex(theta)) * ...`. Laid out as twelve
    // numbers, a record had nowhere to land; and `C(x)` with its
    // imaginary part left out has to take the constructor's zero, not
    // the walk's silence. (1 + 2i)(3 - x + 4i) at x = 2 is -7 + 6i.
    let result = run(&format!(
        "model M {OWN_COMPLEX} \
         function f input Real x; output Real y; \
         protected C t[2] = {{C(1, 2), C(3, 4)}}; C o[2]; Integer k; \
         algorithm k := 0; while k < x loop k := k + 1; end while; \
         o[1] := t[1] * C(x); o[2] := (t[2] - C(x)) * t[1]; \
         y := o[1].re + 10 * o[2].im + 100 * o[2].re; end f; \
         Real z; equation z = f(time + 1); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;"
    ));
    // o[1] = 2 + 4i, o[2] = (1 + 4i)(1 + 2i) = -7 + 6i.
    assert!(
        (last_of(&result, "z") - (2.0 + 60.0 - 700.0)).abs() < 1e-12,
        "{}",
        last_of(&result, "z")
    );
}

#[test]
fn matrix_promotes_a_vector_to_a_column() {
    // 10.4: matrix({4,5}) is 2x1, and vector of it is {4,5} again.
    let result = run("model A Real d[2]; Real q; \
         equation d = vector(matrix({4, 5})) * (1 + 0 * time); q = 10 * d[1] + d[2]; \
         annotation(experiment(StopTime=1.0, Interval=0.5)); end A;");
    let q = result.columns.iter().position(|c| c == "q").unwrap();
    assert_eq!(result.rows.last().unwrap()[q], 45.0);
}

#[test]
fn matrix_gives_a_vector_the_shape_of_a_column() {
    // 10.4: matrix({4,5}) is 2x1. The test above cannot tell a column
    // from the vector it came from, since `vector` undoes either; here
    // the column times a row must be the 2x2 outer product, whose
    // corner reads 5 * 3, and the column must say it is one wide.
    // A binding of `m[2, 1]` alone is no witness: it was measured to
    // accept the bare vector as well.
    let result = run(
        "model A parameter Real m[2, 2] = matrix({4, 5}) * {{2, 3}}; Real q; \
         equation q = (m[2, 2] + 100 * size(matrix({4, 5}), 2)) * (1 + 0 * time); \
         annotation(experiment(StopTime=1.0, Interval=0.5)); end A;",
    );
    let q = result.columns.iter().position(|c| c == "q").unwrap();
    assert_eq!(result.rows.last().unwrap()[q], 115.0);
}

#[test]
fn matrix_refuses_a_third_dimension_longer_than_one() {
    let why = parse_model(
        "model A parameter Real b[2, 2, 2] = fill(1, 2, 2, 2); Real m[2, 2]; \
         equation m = matrix(b) * time; end A;",
    )
    .unwrap_err()
    .message;
    assert!(
        why.contains("`matrix` reads") && why.contains("`b`"),
        "{why}"
    );
}

#[test]
fn an_empty_matrix_keeps_its_width_through_bodies() {
    // `fill(0, 0, 3)` is a matrix of no rows and three columns, and it
    // expands to a list of nothing: with no first row to read the width
    // off, it was handed to the next body as the vector `[0]` and
    // `size(C, 2)` refused. That is how `Matrices.nullSpace` reached
    // `dgesvd` with the 0x0 matrix of `ModelicaTest.Math.Matrices3`
    // as `[0]`. Here it goes through a local, a tuple assignment and a
    // second body, and must still be three wide: 0 + 10 * 3.
    let result = run("model A \
           function h3 input Real C[:, :]; output Integer k; output Integer j; \
           algorithm k := size(C, 1) + 10 * size(C, 2); j := 1; end h3; \
           function h2 input Real B[:, :]; output Integer k; output Integer j; \
           algorithm (k, j) := h3(B); end h2; \
           function g output Integer k; protected Real N[:, :] = fill(0, 0, 3); Integer j; \
           algorithm (k, j) := h2(N); end g; \
           parameter Integer c = g(); Real q; \
         equation q = c * (1 + 0 * time); \
         annotation(experiment(StopTime=1.0, Interval=0.5)); end A;");
    let q = result.columns.iter().position(|c| c == "q").unwrap();
    assert_eq!(result.rows.last().unwrap()[q], 30.0);
}

//! What a model that cannot be run is told, and how early.

use super::shared::*;
use oxidelica_parser::parse_model;
use oxidelica_sim::{compile, SolverMethod};

#[test]
fn a_run_that_cannot_go_on_says_so_by_the_method_it_was_asked_for() {
    // A block that has an answer where the run starts and none
    // where it is going: `y * y = 1 - x` runs out of real answers
    // once `x` passes one, whichever way the run is asked for.
    let source = "model M Real x(start = 0); Real y(start = 1); equation der(x) = 1; y * y = 1 - x; annotation(experiment(StopTime = 3, Interval = 0.1)); end M;";
    let model = parse_model(source).unwrap();
    for asked in ["adaptive", "bdf", "rk4", "auto"] {
        let mut compiled = compile(&model).unwrap();
        let outcome = match asked {
            "adaptive" => compiled.simulate_adaptive(),
            "bdf" => compiled.simulate_bdf(),
            "rk4" => compiled.simulate_rk4(),
            _ => {
                compiled.method = SolverMethod::Auto;
                compiled.simulate()
            }
        };
        assert!(outcome.is_err(), "{asked} should not have got through");
    }
}

#[test]
fn the_compiler_names_what_it_cannot_do() {
    assert!(refused("model M Real y; equation y = nowhere; end M;")
        .contains("unknown variable `nowhere`"));
    assert!(
        refused("model M Real y; equation y = atan2(1); end M;").contains("expects 2 arguments")
    );
    assert!(refused("model M Real y; equation y = made_up(1); end M;").contains("unknown function"));
    assert!(refused("model M Real y; equation y = pre(y); end M;").contains("is not discrete"));
    assert!(refused("model M discrete Real d(start = 0); Real y; equation y = 1; when sample(0, 0) then d = 1; end when; end M;")
        .contains("the interval must be positive"));
    assert!(
        refused("model M Real y; equation y = delay(time, -1); end M;")
            .contains("the delay must be positive")
    );
    assert!(
        refused("model M parameter Real p; Real y; equation y = p; end M;")
            .contains("has no value")
    );
}

#[test]
fn differentiation_says_what_it_cannot_reach_through() {
    // An index reduction differentiates the constraint, and what
    // it cannot differentiate it says so about: the pendulum below
    // is held by a length no derivative of ours can take apart.
    assert!(refused("model M Real x(start = 1); Real y(start = 0); Real vx(start = 0); Real vy(start = 0); Real lam; equation der(x) = vx; der(y) = vy; der(vx) = lam * x; der(vy) = lam * y - 9.81; x * x + div(y, x) = 1; end M;")
        .contains("differentiate"));
    // A model with more equations than unknowns says so by count.
    assert!(refused("model M Real x(start = 1); Real a; Real b; equation a = b; b = a; x * a = 1; der(x) = -x; end M;")
        .contains("unbalanced model"));
}

/// And it names *which* expression, and of what kind.
///
/// A refusal that says only "this expression" is one line of the
/// register for every model that meets it, whatever the cause - ten of
/// them shared a line before this - so the kind is what splits the
/// families and the spelling is what finds the model.
#[test]
fn differentiation_names_the_expression_it_refused() {
    let why = refused("model M Real x(start = 1); Real y(start = 0); Real vx(start = 0); Real vy(start = 0); Real lam; equation der(x) = vx; der(y) = vy; der(vx) = lam * x; der(vy) = lam * y - 9.81; x * x + div(y, x) = 1; end M;");
    assert!(why.contains("a call of several arguments"), "{why}");
    assert!(why.contains("div(y, x)"), "{why}");
    assert!(
        !why.contains("cannot differentiate this expression"),
        "{why}"
    );
}

/// A parameter waiting on a call says which call, not which cycle.
///
/// A parameter written as a function of literals waits on nobody: it
/// names no free variable at all, so calling that a cycle names a
/// shape the model does not have.
#[test]
fn a_parameter_waiting_on_a_call_says_which_call() {
    // A call nothing works out, with nothing free in it.
    let why =
        compile_err("model M parameter Real a = nowhere(1, 2); Real x; equation x = 1; end M;");
    assert!(why.contains("nothing works out"), "{why}");
    assert!(why.contains("`nowhere`"), "{why}");
    // And what the evaluator said about it, which is the reason rather
    // than the name: two different faults in a walked body used to come
    // out as this one sentence.
    assert!(
        why.contains("the evaluator said: a: unknown function `nowhere`"),
        "{why}"
    );

    // A name nothing declares is still named outright.
    let why = compile_err("model M parameter Real a = nowhere; Real x; equation x = 1; end M;");
    assert!(why.contains("nothing gives a value"), "{why}");

    // And two parameters naming each other are still a cycle.
    let why = compile_err(
        "model M parameter Real a = b; parameter Real b = a; Real x; equation x = 1; end M;",
    );
    assert!(why.contains("wait on each other"), "{why}");
}

#[test]
fn a_constant_a_constructor_says_nothing_about_is_refused_not_zeroed() {
    // A constructor writes no constant, so its values line up with the
    // fields that are not ones and each constant's place is filled
    // from what the record declared it as. A constant with no
    // declaration to fill from was filled with zero - a number the
    // record never states, handed over quietly where a refusal naming
    // the field is owed, and a wrong number given quietly is the worst
    // thing this compiler can do.
    //
    // Declined where it is noticed, the field reaches the layer that
    // knows how to say what is missing, and the refusal names it.
    let refusal = compile_err(
        "model M record Inner constant Real K; parameter Real R = 1; end Inner; \
         parameter Inner d = Inner(R = 5); Real y; \
         equation y = d.R * time; end M;",
    );
    assert!(
        refusal.contains("d.K"),
        "the refusal names the field nothing gives a value to: {refusal}"
    );
}

#[test]
fn the_size_of_a_record_is_refused_rather_than_counted_by_its_fields() {
    // A name known only as one record spread into its fields, and
    // `size` answered with how many there were. That is how an array
    // of records that had lost its length gave three for four and ran.
    // Now it is refused, and the refusal names the variable.
    let why = parse_model(
        "model M record R Real a; Real b; Real c; end R; \
         R r(a = 1, b = 2, c = 3); Real y = size(r, 1) + time; end M;",
    )
    .expect_err("should have been refused while flattening")
    .message;
    assert!(why.contains("`size` of `r`"), "{why}");
    assert!(why.contains("only as one record"), "{why}");
}

#[test]
fn a_discrete_start_nobody_could_work_out_is_refused_rather_than_zero() {
    // A discrete start is a call the walk has to finish before the run,
    // and this one cannot: the body's own check, inside a loop only the
    // run can decide, fails for the seed it is handed. The start used to fall to zero without a word, so the
    // model ran from {0, 0} - which was every `Xorshift64star` noise
    // block of the library drawing 0.5 on every tick, back when the
    // walk could not finish their seeding. A start that was written
    // and could not be worked out is not a start of zero, and the
    // refusal names it.
    let why = refused(
        "model Z function initialState input Integer localSeed; input Integer globalSeed; \
           output Integer state[2]; \
           protected Integer k; \
         algorithm k := localSeed; \
           while k < 0 loop assert(k > -5, \"the seed must be positive\"); k := k + 1; end while; \
           state := {k, globalSeed}; \
         end initialState; \
         parameter Integer ls(fixed = false); \
         discrete Integer st[2](start = initialState(ls, 30020)); \
         initial equation ls = -614657; \
         equation when sample(0, 0.1) then st = pre(st); end when; \
         annotation(experiment(StopTime = 0.2, Interval = 0.1)); end Z;",
    );
    assert!(
        why.contains("the start of the discrete variable `st[1]`"),
        "{why}"
    );
    assert!(
        why.contains("could not be worked out before the run"),
        "{why}"
    );
}

/// A partial function nobody redeclared is refused as that, whatever
/// the call hands it. The refusal used to follow the argument: an empty
/// record said the argument was missing, a record with a field said the
/// output was never assigned, and neither named the cause.
#[test]
fn a_partial_function_nobody_wrote_is_named_as_that() {
    for field in ["", "Real T = 1;"] {
        let why = parse_model(&format!(
            "model M partial package Base \
               replaceable record State {field} end State; \
               replaceable partial function visc input State state; output Real eta; end visc; \
             end Base; \
             package Medium = Base; Medium.State state; Real eta = Medium.visc(state); \
             annotation(experiment(StopTime = 0.01)); end M;"
        ))
        .expect_err("a body nobody wrote is refused")
        .message;
        assert!(
            why.contains("`M.Base.visc` is partial and nothing redeclared it with a body"),
            "{why}"
        );
    }
}

/// A tick that lands two equations on one name and none on another is
/// refused naming both: the name left over and the one assigned twice.
/// Named by the first alone, the refusal sent the reader looking for an
/// equation that was missing, when the cause was one that was there
/// twice - `InverseBlockConstraints` under an explicit discretization.
#[test]
fn a_name_assigned_twice_in_a_tick_is_named_beside_the_one_left_over() {
    let model = parse_model(
        "model M discrete Real u(start = 0); discrete Real y(start = 0); Real x(start = 1); \
         equation der(x) = -x; \
         when sample(0, 0.1) then u = x; u = pre(y); end when; \
         annotation(experiment(StopTime = 0.3)); end M;",
    )
    .unwrap();
    let why = compile(&model)
        .expect_err("the tick has no equation for y")
        .to_string();
    assert!(
        why.contains("discrete variable `y` is never assigned by a when clause"),
        "{why}"
    );
    assert!(why.contains("`u` is assigned twice"), "{why}");
}

#[test]
fn a_clock_operator_with_no_clock_says_so_and_not_unknown_function() {
    // A bare `Clock()` with no clock to meet leaves `previous` in
    // continuous code; the refusal names that, not an unknown function.
    let why = refused(
        "model M Real x(start = 1, fixed = true); equation when Clock() then x = previous(x) + 1; end when; end M;",
    );
    assert!(why.contains("asked outside any clock"), "{why}");
    assert!(!why.contains("unknown function"), "{why}");
}

/// A class gives a name to one element only: the last of two classes, two
/// constants or two fields was taken without a word.
#[test]
fn a_name_given_to_two_elements_of_one_class_is_refused() {
    for (name, body) in [
        ("x", "model M Real x; Real x; Real y = 6; equation x = 1; end M;"),
        ("c", "package P constant Real c = 1; constant Real c = 6; end P; model M Real y = P.c; end M;"),
        ("x", "record A Real x; Real x; end A; model M A a(x = 6); Real y = a.x; end M;"),
        (
            "A",
            "model M model A Real z = 1; end A; model A Real z = 6; end A; A a; Real y = a.z; end M;",
        ),
    ] {
        let why = parse_model(&format!("package Q {body} end Q;"))
            .expect_err(body)
            .message;
        assert!(why.contains(&format!("`{name}` is declared twice")), "{why}");
    }
}

/// An `Integer` declared equal to a `Real` that moves held the fraction.
/// An equation of the same words may settle the `Real`, and stays.
#[test]
fn an_integer_declared_equal_to_a_moving_real_is_refused() {
    for body in [
        "Integer i = 2*time; Real y = i;",
        "Real r = 2.5 + 0*time; Integer i = r; Real y = i;",
        "Integer i = if time < 0.5 then 1 else 2.5; Real y = i;",
    ] {
        let why = parse_model(&format!("model M {body} end M;"))
            .expect_err(body)
            .message;
        assert!(why.contains("`i` is an Integer but"), "{why}");
    }
    let kept = "model M Real y; Integer i = 6; equation i = y; end M;";
    assert!(parse_model(kept).is_ok());
}

/// Section 3.8: a constant given a parameter was worked out and kept.
#[test]
fn a_constant_is_given_no_parameter() {
    let block = "model B constant Real c = 1; Real z = c + 0*time; end B;";
    for body in [
        "parameter Real p = 6; constant Real c = p; Real y = c;",
        "parameter Real p = 5; constant Real c = p + 1; Real y = c;",
        "parameter Real p = 6; B b(c = p); Real y = b.z;",
    ] {
        let why = parse_model(&format!("package Q {block} model M {body} end M; end Q;"))
            .expect_err(body)
            .message;
        assert!(
            why.contains("is a constant but is given the parameter `p`"),
            "{why}"
        );
    }
    let kept = "constant Real k = 5; B b(c = k + 1); parameter Real p = k; Real y = b.z + p;";
    assert!(parse_model(&format!("package Q {block} model M {kept} end M; end Q;")).is_ok());
}

/// Section 4.8: `start` and its neighbours are parameters. One that read
/// `time` was worked out at the start, a zero without a word.
#[test]
fn an_attribute_is_not_given_the_time() {
    for (attribute, body) in [
        (
            "start",
            "Real x(start = time, fixed = true); equation der(x) = 1;",
        ),
        ("start", "Real x(start = 6 + time); equation der(x) = 1;"),
        ("min", "Real x(min = time) = 6;"),
    ] {
        let why = parse_model(&format!("model M {body} end M;"))
            .expect_err(body)
            .message;
        assert!(
            why.contains(&format!("the `{attribute}` of `x` is given `time`")),
            "{why}"
        );
    }
    let kept = "parameter Real p = 6; Real x(start = p); initial equation x = p + time; \
         equation der(x) = 1;";
    assert!(parse_model(&format!("model M {kept} end M;")).is_ok());
}

/// Section 5.3.2: the `N1` of `N1.k` is the nearest one, and where that is
/// a variable the package of the same name is not asked.
#[test]
fn a_variable_in_between_hides_the_package_further_out() {
    let model = |held: &str| {
        format!(
            "package O package N1 constant Real k = 6; end N1; \
             model N {held} model Q Real z = N1.k + 0*time; end Q; Q q; end N; end O; \
             model M O.N n; Real y = n.q.z; end M;"
        )
    };
    assert!(compile(&parse_model(&model("")).unwrap()).is_ok());
    let hidden = parse_model(&model("Real N1 = 1 + 0*time;"));
    assert!(hidden.is_err() || compile(&hidden.unwrap()).is_err());
}

/// Section 6.7: a call has the type of the function's output. A `Real`
/// one was taken for an `Integer` where its body looked whole.
#[test]
fn an_integer_is_not_given_a_function_that_answers_with_a_real() {
    let model = |output: &str, body: &str| {
        format!(
            "package P function f input Integer k; output {output} w; algorithm w := k + 1; \
             end f; model B Integer i = 1; Real z = i; end B; \
             model M Integer j = if time < 9 then 5 else 1; {body} end M; end P;"
        )
    };
    for body in [
        "Integer i = f(j); Real y = i;",
        "B b(i = f(j)); Real y = b.z;",
    ] {
        let why = parse_model(&model("Real", body)).expect_err(body).message;
        assert!(why.contains("answers with a Real"), "{why}");
        assert!(parse_model(&model("Integer", body)).is_ok(), "{body}");
    }
    assert!(parse_model(&model("Real", "Integer i = integer(f(j)); Real y = i;")).is_ok());
}

/// Sections 3.8.2 and 3.8.3: the size of a variable or a parameter is a
/// parameter expression, and a constant is given none. It was a number by
/// the time anybody asked.
#[test]
fn a_constant_is_not_given_the_size_of_a_variable() {
    let model = |body: &str| {
        format!(
            "package Q model B constant Integer m = 1; Real z = m + 0*time; end B; \
             model M {body} end M; end Q;"
        )
    };
    for body in [
        "parameter Integer n = 6; Real v[n] = ones(n); constant Integer m = size(v, 1); Real y = m;",
        "parameter Real p[2] = {1, 2}; constant Integer m = size(p, 1) + 1; Real y = m;",
        "Real v[3] = ones(3); B b(m = size(v, 1)); Real y = b.z;",
        "Real v[3] = ones(3); extends B(m = size(v, 1)); Real y = z;",
        "record E Real v[3] = ones(3); end E; E e; constant Integer m = size(e.v, 1); Real y = m;",
    ] {
        let why = parse_model(&model(body)).expect_err(body).message;
        assert!(
            why.contains("is a constant but is given the size of"),
            "{why}"
        );
    }
    for kept in [
        "constant Real c[2] = {1, 2}; constant Integer m = size(c, 1); Real y = m;",
        "Real v[3] = ones(3); parameter Integer m = size(v, 1); Real y = m;",
        "constant Real c[2] = {1, 2}; B b(m = size(c, 1)); Real y = b.z;",
    ] {
        assert!(parse_model(&model(kept)).is_ok(), "{kept}");
    }
}

/// Section 7.3.3: an element declared as constant is not redeclared. A
/// model was refused for it, and a package, which is never built, was not.
#[test]
fn a_package_redeclares_no_constant() {
    let model = |held: &str, package: &str| {
        format!(
            "package Q package L {held} constant Real c = 3; model T Real z = c + 0*time; end T; \
             end L; package X {package} end X; model M X.T t; Real y = t.z; end M; end Q;"
        )
    };
    for held in ["", "replaceable"] {
        for package in [
            "extends L; redeclare constant Real c = 5;",
            "extends L(redeclare constant Real c = 5);",
        ] {
            let why = parse_model(&model(held, package))
                .expect_err(package)
                .message;
            assert!(why.contains("a constant is not redeclared"), "{why}");
        }
        assert!(parse_model(&model(held, "extends L(c = 5);")).is_ok());
    }
}

/// Definition 6.8: what is left free of a function handed over is what the
/// input it stands for is called with, by name and in order, and any more
/// has a default. Each of these was called with a zero or one input short.
#[test]
fn a_function_that_does_not_fit_is_not_handed_over() {
    for (handed, why) in [
        ("need()", "leaves its input `c` without a value"),
        ("need(c = 1, k = 2)", "has no such input"),
        ("need(1)", "names no input"),
        ("need(u = 1)", "cannot stand for `g`"),
    ] {
        let source = format!(
            "package Q partial function p input Real u; output Real w; end p; \
             function need extends p; input Real c; algorithm w := u + c; end need; \
             function ap input p g; input Real x; output Real y; algorithm y := g(x); end ap; \
             model M Real y = ap(function {handed}, 1 + 0*time); end M; end Q;"
        );
        let said = parse_model(&source).expect_err(handed).message;
        assert!(said.contains(why), "{handed}: {said}");
    }
}

/// Sections 11.2.2 and 12.2: the variable of a loop and the inputs of a
/// function are read and not assigned.
#[test]
fn a_loop_variable_and_an_input_are_not_assigned() {
    let base = "partial function b input Real u; output Real w; end b; ";
    for (source, why) in [
        (
            "model M Real y; algorithm y := 0; for i in 1:3 loop i := 5; y := i; end for; end M;",
            "the variable of the loop",
        ),
        (
            "function f input Real u; output Real w; algorithm u := 5; w := u; end f; \
             model M Real y = f(time); end M;",
            "its input `u`",
        ),
        (
            "function f extends b; algorithm u := 5; w := u; end f; \
             model M Real y = f(time); end M;",
            "its input `u`",
        ),
    ] {
        let said = parse_model(&format!("{base}{source}"))
            .expect_err(source)
            .message;
        assert!(said.contains(why), "{said}");
    }
    let hidden = "function f input Real i; output Real w; algorithm w := i; \
         for i in 1:3 loop w := w + i; end for; end f; model M Real y = f(time); end M;";
    assert!(parse_model(hidden).is_ok());
}

/// What a model says of the functions beside it, and the answer.
fn with_functions(functions: &str, body: &str) -> Result<oxidelica_parser::ast::Model, String> {
    parse_model(&format!(
        "package N {functions} model M {body} end M; end N;"
    ))
    .map_err(|error| error.message)
}

fn refused_among(functions: &str, cases: &[(&str, &str)]) {
    for (body, why) in cases {
        let said = with_functions(functions, body).expect_err(body);
        assert!(said.contains(why), "{body}: {said}");
    }
}

/// Section 12.2: the public part of a function is its inputs and outputs.
#[test]
fn a_function_shows_its_inputs_and_outputs_and_nothing_else() {
    let functions =
        "function f input Real u; Real t; output Real w; algorithm t := u; w := t; end f; \
         function h input Real u; output Real w; algorithm w := f(u); end h; \
         function g input Real u; protected Real t; public output Real w; \
         algorithm t := u; w := t; end g;";
    with_functions(functions, "Real y = g(time);").expect("its own variable is protected");
    refused_among(
        functions,
        &[
            ("Real y = f(time);", "neither an input nor an output"),
            ("Real y = h(time);", "neither an input nor an output"),
        ],
    );
}

/// Section 12.3: where an `impure` function may be called from.
#[test]
fn an_impure_function_is_called_where_it_may_be() {
    let functions = "impure function g input Real u; output Real w; algorithm w := u; end g; \
         pure function h input Real u; output Real w; algorithm w := g(u); end h; \
         impure function k input Real u; output Real w; algorithm w := g(u); end k;";
    for body in [
        "Real y = pure(g(1)) + time;",
        "parameter Real p = g(1); Real y = p + time;",
        "discrete Real y; algorithm when initial() then y := k(1); end when;",
        // Unlawful by the letter and let by: the standard library calls
        // impure functions from pure ones.
        "Real y = h(time);",
    ] {
        with_functions(functions, body).expect(body);
    }
    refused_among(
        functions,
        &[
            ("Real y = g(time);", "calls the impure function"),
            (
                "Real y; algorithm y := g(time);",
                "calls the impure function",
            ),
            ("Real y = pure(g(g(time)));", "calls the impure function"),
        ],
    );
}

/// Section 6.7: a `Real` is not an `Integer`, in a statement and in a call.
#[test]
fn a_real_is_not_put_into_an_integer_by_a_statement_or_a_call() {
    let functions = "function f input Real u; output Integer w; algorithm w := 1.5*u; end f; \
         function g input Integer u; output Real w; algorithm w := u; end g;";
    with_functions(
        functions,
        "Integer i; Real y; algorithm i := integer(2*time); y := i;",
    )
    .expect("integer() makes one");
    with_functions(functions, "Real y = g(3) + time;").expect("a whole one is whole");
    refused_among(
        functions,
        &[
            (
                "Integer i; Real y; algorithm i := 2*time; y := i;",
                "is an Integer and is assigned",
            ),
            ("Real y = f(time);", "is an Integer and is assigned"),
            (
                "Real v = time; Real y = g(v);",
                "is an Integer and is given",
            ),
            (
                "Real v = time; Real y = g(u = v);",
                "is an Integer and is given",
            ),
        ],
    );
}

/// Section 12.4.5: `y[size(x, 1)]` is as long as `x`.
#[test]
fn an_array_is_as_long_as_the_input_that_settles_it() {
    let functions = "function f input Real x[:]; input Real y[size(x, 1)]; output Real w; \
         algorithm w := x*y; end f;";
    with_functions(functions, "Real y = f({1, 2}, {3, time});").expect("two and two");
    refused_among(
        functions,
        &[
            (
                "Real y = f({1, 2}, {3, 4, time});",
                "has the 2 elements of `x` and is given 3",
            ),
            (
                "Real y = f(y = {3}, x = {1, time});",
                "has the 2 elements of `x` and is given 1",
            ),
        ],
    );
}

/// Section 3.6.7: `time` is there in models and blocks, and a function is
/// given it as an argument.
#[test]
fn a_function_does_not_read_time() {
    let functions = "function f input Real u; output Real w; algorithm w := u + time; end f; \
         function h input Real u; input Real t; output Real w; algorithm w := u + t; end h;";
    with_functions(functions, "Real y = h(1, time);").expect("time as an argument");
    refused_among(functions, &[("Real y = f(1);", "reads `time`")]);
}

//! The symbolic layer, which has no public face of its own: constant
//! folding, substitution, differentiation, and the compile-time
//! evaluator agreeing with the code the run uses.

use super::*;
use oxidelica_parser::parse_model;

fn expr_of(source_expr: &str) -> Expr {
    let model = parse_model(&format!(
        "model E Real a; Real b; Real q; equation q = {source_expr}; a = 1; b = 2; end E;"
    ))
    .unwrap();
    model
        .equations
        .iter()
        .find_map(|e| match (&e.lhs, &e.rhs) {
            (Expr::Ref(n), rhs) if n == "q" => Some(rhs.clone()),
            _ => None,
        })
        .unwrap()
}

/// The variable target for a test: a name and no parameters. A test
/// writes its own numbers into the expression rather than into a
/// parameter table, so the table is empty, and an empty one is what
/// says the proofs below rest on the literals in plain sight.
fn by_name(name: &str) -> DiffTarget<'_> {
    static NONE: std::sync::LazyLock<crate::compile::FxMap<String, f64>> =
        std::sync::LazyLock::new(Default::default);
    DiffTarget::Variable {
        name,
        params: &NONE,
    }
}

/// Evaluate an expression with the given variable bindings.
fn value_of(expr: &Expr, bindings: &[(&str, f64)]) -> f64 {
    let vars: crate::compile::FxMap<String, f64> = bindings
        .iter()
        .map(|(n, v)| ((*n).to_string(), *v))
        .collect();
    eval(expr, &EvalCtx::without_bodies(&vars, 0.0)).unwrap()
}

#[test]
fn simplify_folds_constants_and_identities() {
    let cases = [
        ("2 * 3 + 1", 7.0),
        ("a * 0", 0.0),
        ("0 * a", 0.0),
        ("a * 1", 1.0),
        ("1 * a", 1.0),
        ("a + 0", 1.0),
        ("0 + a", 1.0),
        ("a - 0", 1.0),
        ("0 - a", -1.0),
        ("a / 1", 1.0),
        ("0 / a", 0.0),
        ("a ^ 1", 1.0),
        ("a ^ 0", 1.0),
        ("-(2)", -2.0),
    ];
    for (source, expected) in cases {
        let folded = simplify(&expr_of(source));
        assert_eq!(
            value_of(&folded, &[("a", 1.0), ("b", 2.0)]),
            expected,
            "{source} folded to {folded:?}"
        );
    }
    // Structure-preserving branches still simplify their children.
    let nested = simplify(&expr_of(
        "if a > 0 and b > 0 or not a > 0 then a * 1 else b + 0",
    ));
    assert_eq!(value_of(&nested, &[("a", 1.0), ("b", 2.0)]), 1.0);
    assert_eq!(
        value_of(&simplify(&expr_of("sin(a * 1)")), &[("a", 0.0)]),
        0.0
    );
}

#[test]
fn substitute_replaces_every_occurrence() {
    let expr = expr_of("if a > 0 and a < 5 or not a > 9 then sin(a) + (-a) else a / 2 ^ a");
    let substituted = substitute(&expr, "a", 0.0);
    let mut refs = Vec::new();
    substituted.collect_refs(&mut refs);
    assert!(!refs.contains(&"a"), "a survived: {substituted:?}");
    assert_eq!(value_of(&substituted, &[]), 0.0);
}

#[test]
fn substitute_in_place_gives_the_same_tree_as_substitute() {
    // Every kind of node with children, so a variant the in-place walk
    // skipped would leave a reference behind and differ from the copy.
    let sources = [
        "if a > 0 and a < 5 or not a > 9 then sin(a) + (-a) else a / 2 ^ a",
        "sum({a, b, a * b}) + sum(x * a for x in 1:3)",
        "max(a, b) + atan2(a, a * b)",
    ];
    for source in sources {
        let expr = expr_of(source);
        let mut in_place = expr.clone();
        crate::symbolic::substitute_mut(&mut in_place, "a", 3.0);
        assert_eq!(in_place, substitute(&expr, "a", 3.0), "{source}");
        let mut refs = Vec::new();
        in_place.collect_refs(&mut refs);
        assert!(!refs.contains(&"a"), "a survived: {in_place:?}");
    }
}

#[test]
fn differentiates_every_elementary_function() {
    // d/da of f(a) at a = 0.7, compared with a central difference.
    for name in [
        "sin", "cos", "tan", "exp", "log", "sqrt", "atan", "sinh", "cosh", "tanh",
    ] {
        let expr = expr_of(&format!("{name}(a)"));
        let derivative = simplify(&differentiate(&expr, &by_name("a")).unwrap());
        let (point, step) = (0.7f64, 1e-6);
        let numeric = (value_of(&expr_of(&format!("{name}(a)")), &[("a", point + step)])
            - value_of(&expr_of(&format!("{name}(a)")), &[("a", point - step)]))
            / (2.0 * step);
        let symbolic = value_of(&derivative, &[("a", point)]);
        assert!(
            (symbolic - numeric).abs() < 1e-5,
            "{name}: symbolic {symbolic} vs numeric {numeric}"
        );
    }
    // Products, quotients, powers and if-expressions.
    let d = |source: &str| simplify(&differentiate(&expr_of(source), &by_name("a")).unwrap());
    // `mod` and `rem` are a straight line with a staircase taken off
    // it: between the steps the derivative is the argument's own, and
    // a table asked to repeat wraps its abscissa exactly this way.
    assert_eq!(value_of(&d("mod(a, 2)"), &[("a", 0.7)]), 1.0);
    assert_eq!(value_of(&d("mod(a, 2)"), &[("a", 3.4)]), 1.0);
    assert_eq!(value_of(&d("rem(a, 2)"), &[("a", 3.4)]), 1.0);
    // Where the period moves too, the staircase counts: at `a = 3.4`
    // and `b = 2` the wrap has happened once, so a period growing by
    // one takes one off what `mod` comes to.
    assert_eq!(value_of(&d("mod(3.4, a)"), &[("a", 2.0)]), -1.0);
    assert_eq!(value_of(&d("a * b"), &[("a", 3.0), ("b", 2.0)]), 2.0);
    assert_eq!(value_of(&d("a / b"), &[("a", 3.0), ("b", 2.0)]), 0.5);
    assert_eq!(value_of(&d("a ^ 3"), &[("a", 2.0)]), 12.0);
    assert_eq!(value_of(&d("-a"), &[("a", 2.0)]), -1.0);
    assert_eq!(
        value_of(&d("if b > 0 then a * 2 else a"), &[("a", 1.0), ("b", 1.0)]),
        2.0
    );
    // `atan2(y, x)` takes both arguments into its rule: by the first
    // it comes to `x / (x^2 + y^2)`, which at `a = 3`, `b = 2` is two
    // thirteenths, and by the second to `-y / (x^2 + y^2)`, which is
    // minus three of them. A rule built from `atan(a/b)` would agree
    // on the first and disagree on the second.
    assert!((value_of(&d("atan2(a, b)"), &[("a", 3.0), ("b", 2.0)]) - 2.0 / 13.0).abs() < 1e-12);
    assert!(
        (value_of(
            &differentiate(&expr_of("atan2(a, b)"), &by_name("b")).unwrap(),
            &[("a", 3.0), ("b", 2.0)]
        ) + 3.0 / 13.0)
            .abs()
            < 1e-12
    );
    // Refusals: unknown function, unbound exponent, time target.
    // An exponent that is arithmetic over literals is a constant that
    // nobody folded, and the number is the point rather than the
    // absence of a refusal: `d/da a^(2/3)` at `a = 8` is
    // `(2/3) * 8^(-1/3)` = 1/3, and `d/da a^(-0.14874)` at `a = 2` is
    // `-0.14874 * 2^(-1.14874)`. The first shape is the one
    // `DryAirNasa` writes and the second stands beside it in the same
    // equation. An unbound exponent is still refused. A known positive
    // integral parameter is covered separately below.
    assert!(differentiate(&expr_of("asin(a)"), &by_name("a")).is_err());
    assert!(
        (value_of(&d("a ^ (2.0 / 3.0)"), &[("a", 8.0)]) - 1.0 / 3.0).abs() < 1e-12,
        "{}",
        value_of(&d("a ^ (2.0 / 3.0)"), &[("a", 8.0)])
    );
    assert!(
        (value_of(&d("a ^ (-0.14874)"), &[("a", 2.0)]) - (-0.14874 * 2.0f64.powf(-1.14874))).abs()
            < 1e-12
    );
    assert!(differentiate(&expr_of("a ^ b"), &by_name("a")).is_err());
    assert_eq!(
        value_of(
            &differentiate(&expr_of("time"), &by_name("a")).unwrap(),
            &[]
        ),
        0.0
    );
}

#[test]
fn parameter_exponents_are_positive_integral_and_stationary() {
    let states = Default::default();
    let dummies = Default::default();
    let definitions = Default::default();
    let implicit = Default::default();
    for power in [1.0, 2.0, 5.0] {
        let params = FromIterator::from_iter([("b".to_string(), power)]);
        let variable = DiffTarget::Variable {
            name: "a",
            params: &params,
        };
        let time = DiffTarget::Time {
            state_rhs: &states,
            params: &params,
            dummies: &dummies,
            alg_defs: &definitions,
            implicit_defs: &implicit,
            holding: &[],
        };
        for (source, target, base) in [("a ^ b", &variable, "a"), ("time ^ b", &time, "time")] {
            let rate = simplify(&differentiate(&expr_of(source), target).unwrap());
            for point in [0.0_f64, 2.0, -2.0] {
                let expected = power * point.powf(power - 1.0);
                let actual = if base == "time" {
                    eval(&rate, &EvalCtx::without_bodies(&params, point)).unwrap()
                } else {
                    value_of(&rate, &[("a", point), ("b", power)])
                };
                assert_eq!(actual, expected, "{source}, p={power}, x={point}");
            }
        }
    }
    for power in [0.0, -1.0, 0.5, f64::NAN, f64::INFINITY] {
        let params = FromIterator::from_iter([("b".to_string(), power)]);
        let target = DiffTarget::Variable {
            name: "a",
            params: &params,
        };
        assert_eq!(
            differentiate(&expr_of("a ^ b"), &target).unwrap_err(),
            "cannot differentiate a non-constant exponent"
        );
    }
    assert_eq!(
        differentiate(&expr_of("a ^ b"), &by_name("a")).unwrap_err(),
        "cannot differentiate a non-constant exponent"
    );
    let params = FromIterator::from_iter([("a".to_string(), 5.0)]);
    let target = DiffTarget::Variable {
        name: "a",
        params: &params,
    };
    assert_eq!(
        differentiate(&expr_of("2 ^ a"), &target).unwrap_err(),
        "cannot differentiate a non-constant exponent"
    );
}

#[test]
fn parameter_exponent_expressions_keep_the_polynomial_boundary() {
    let states = Default::default();
    let dummies = Default::default();
    let definitions = Default::default();
    let implicit = Default::default();
    let params = FromIterator::from_iter([("b".to_string(), 2.0)]);
    let variable = DiffTarget::Variable {
        name: "a",
        params: &params,
    };
    let time = DiffTarget::Time {
        state_rhs: &states,
        params: &params,
        dummies: &dummies,
        alg_defs: &definitions,
        implicit_defs: &implicit,
        holding: &[],
    };
    // Each arithmetic shape must read the held parameter, not merely
    // simplify a literal. At x=2, d(x^p)/dx is p*2^(p-1).
    for (exponent, power) in [
        ("b + 1", 3.0_f64),
        ("b - 1", 1.0),
        ("b * 2", 4.0),
        ("b / 2", 1.0),
        ("b ^ 2", 4.0),
        ("-(-b)", 2.0),
    ] {
        for (base, target) in [("a", &variable), ("time", &time)] {
            let source = expr_of(&format!("{base} ^ ({exponent})"));
            let rate = simplify(&differentiate(&source, target).unwrap());
            let vars = FromIterator::from_iter([("a".to_string(), 2.0), ("b".to_string(), 2.0)]);
            let actual = eval(&rate, &EvalCtx::without_bodies(&vars, 2.0)).unwrap();
            assert_eq!(
                actual,
                power * 2.0_f64.powf(power - 1.0),
                "{base}^{exponent}"
            );
        }
    }
    // A stationary exponent is not enough: zero, negative, fractional
    // and non-finite values still owe the same explicit refusal.
    for exponent in ["b - 2", "-b", "b / 4", "b / 0", "b + missing", "abs(b)"] {
        for (base, target) in [("a", &variable), ("time", &time)] {
            assert_eq!(
                differentiate(&expr_of(&format!("{base} ^ ({exponent})")), target).unwrap_err(),
                "cannot differentiate a non-constant exponent",
                "{base}^{exponent}"
            );
        }
    }
    for source in ["time ^ time", "time ^ a"] {
        assert_eq!(
            differentiate(&expr_of(source), &time).unwrap_err(),
            "cannot differentiate a non-constant exponent"
        );
    }
}

#[test]
fn a_call_carrying_its_own_rule_is_worked_on_through_the_value() {
    // `f(a)` worth `a * a`, with the model's own rule for its
    // derivative: `2 * a` times whatever `a`'s derivative is. Nothing
    // here could have been worked out from the value - that is the
    // point of a rule - so the answers below can only come from it.
    let node = |argument: Expr| {
        Expr::WithDerivative(
            std::sync::Arc::new(Expr::Bin(
                oxidelica_parser::BinOp::Mul,
                std::sync::Arc::new(argument.clone()),
                std::sync::Arc::new(argument.clone()),
            )),
            std::sync::Arc::new(expr_of(
                "(if a >= 0 and not (a < 0) or false then 1 else -1) * 2 * a * seed0",
            )),
            vec![("seed0".to_string(), argument)],
        )
    };
    let call = node(expr_of("a"));

    // Differentiating by `a` seeds the rule with `da/da`, which is one.
    let by_a = simplify(&differentiate(&call, &by_name("a")).unwrap());
    assert_eq!(value_of(&by_a, &[("a", 3.0)]), 6.0);
    // By anything else the seed is zero, and the rule multiplies out.
    let by_b = simplify(&differentiate(&call, &by_name("b")).unwrap());
    assert_eq!(value_of(&by_b, &[("a", 3.0), ("b", 1.0)]), 0.0);

    // Folding reaches inside without losing the rule, and so does
    // putting a number in the place of a variable.
    let folded = simplify(&node(expr_of("a * 1")));
    assert!(matches!(folded, Expr::WithDerivative(..)));
    assert_eq!(value_of(&folded, &[("a", 4.0)]), 16.0);
    let pinned = substitute(&call, "a", 5.0);
    assert_eq!(value_of(&pinned, &[]), 25.0);
    assert_eq!(
        value_of(
            &simplify(&differentiate(&pinned, &by_name("a")).unwrap()),
            &[]
        ),
        0.0
    );

    // A rule of an inner call is left alone where an outer one is
    // seeded: the two functions' parameter names mean nothing to each
    // other, and `seed0` in one is not `seed0` in the other.
    let nested = node(call.clone());
    let outer = simplify(&differentiate(&nested, &by_name("a")).unwrap());
    // At a = 2 the inner rule gives 2a = 4, and the outer one takes
    // that as its seed: 2a * 4 = 16.
    assert_eq!(value_of(&outer, &[("a", 2.0)]), 16.0);
}

#[test]
fn nonlinear_equations_are_not_solved_symbolically() {
    // x * x = 4 is not linear in x, so no closed form is offered.
    let expr = expr_of("a * a");
    assert!(solve_linear_for(&expr, &Expr::Number(4.0), "a").is_none());
    // ... but 3 * x - 6 = 0 is.
    let linear = expr_of("3 * a - 6");
    let solution = solve_linear_for(&linear, &Expr::Number(0.0), "a").unwrap();
    assert!((value_of(&solution, &[]) - 2.0).abs() < 1e-12);
}

#[test]
fn an_equation_whose_slope_is_zero_is_not_solved_for_that_unknown() {
    // `R = 100 * (1 + alpha * (T - 293.15))` with `alpha = 0` says
    // nothing whatever about `T`. Divided through anyway it hands back
    // an infinity, and the run reports it as a residual that could not
    // be evaluated - which names the solver, the one place nothing is
    // wrong. Zero written outright is caught with no parameters at all.
    let lhs = expr_of("r");
    let rhs = expr_of("100 * (1 + 0 * (a - 293.15))");
    assert!(solve_linear_for(&lhs, &rhs, "a").is_none());

    // The same equation with the coefficient behind a name. Judged
    // without the parameter values the slope looks live, so this is the
    // half that needs them in view; and with `alpha` nonzero the
    // equation is solved as it always was.
    let rhs = expr_of("100 * (1 + alpha * (a - 293.15))");
    let mut known: crate::compile::FxMap<String, f64> = Default::default();
    known.insert("alpha".to_string(), 0.0);
    assert!(solve_linear_known(&lhs, &rhs, "a", &known).is_none());
    known.insert("alpha".to_string(), 1e-3);
    assert!(solve_linear_known(&lhs, &rhs, "a", &known).is_some());
}

#[test]
fn an_equation_whose_slope_is_cos_of_a_right_angle_is_not_solved_for_that_unknown() {
    // `cos(pi/2)` is 6.1e-17 in floating point and not zero. A machine's
    // cage writes its turns that way, with a winding at a right angle,
    // and the nine lines that show it are
    //
    //     parameter Real o = 3.141592653589793/2;
    //     parameter Real nre = cos(o);
    //     parameter Real nim = sin(o);
    //     Real i; Real vre; Real vim;
    //   equation
    //     vre = nre*i;
    //     vim = nim*i;
    //     vre + vim = time + 1;
    //
    // Solved from the cosine row, `i := vre / nre` divides by the
    // rounding error and every error of the block comes back
    // multiplied by 1e16, which in `SMPM_Mains` is a singular
    // Jacobian. The cosine row is refused as the zero it is meant to
    // be, and the sine row still solves `i`.
    let o = std::f64::consts::PI / 2.0;
    let mut known: crate::compile::FxMap<String, f64> = Default::default();
    known.insert("nre".to_string(), o.cos());
    known.insert("nim".to_string(), o.sin());
    let cosine_row = expr_of("nre * a");
    let sine_row = expr_of("nim * a");
    assert!(solve_linear_known(&expr_of("b"), &cosine_row, "a", &known).is_none());
    assert!(solve_linear_known(&expr_of("b"), &sine_row, "a", &known).is_some());
}

#[test]
fn an_equation_whose_slope_is_zero_on_a_branch_is_not_solved_for_that_unknown() {
    // `semiLinear(m, h_port, h)` is `if m >= 0 then h_port*m else h*m`,
    // so the equation for the port's enthalpy has the slope `if m >= 0
    // then m else 0`: on the branch where the flow runs the other way
    // the equation says nothing about `h_port` at all. Divided through
    // by that slope, the plan hands back an infinity the moment the
    // model enters the branch, and the run reports a residual it could
    // not evaluate - against the solver, which is the one place nothing
    // is wrong.
    let lhs = expr_of("hf");
    let rhs = expr_of("if m >= 0 then h * m else 0");
    assert!(solve_linear_for(&lhs, &rhs, "h").is_none());

    // A conditional both of whose branches mention the unknown is the
    // ordinary case and is solved as it always was.
    let rhs = expr_of("if m >= 0 then h * m else h * 2");
    assert!(solve_linear_for(&lhs, &rhs, "h").is_some());
}

#[test]
fn an_unknown_that_stands_only_under_a_division_is_solved_by_its_reciprocal() {
    // `R_m = 1/G_m` is the shape every magnetic reluctance is written
    // in, and it is linear in the reciprocal and in nothing else. No
    // amount of linear solving reaches `G_m`, so the equation used to
    // join the tearing set, where Newton's one-dimensional block has
    // the slope `-1/G_m^2` - enormous beside the pole, flat away from
    // it - and the refusal that came back named a singular Jacobian
    // about an equation with one plain answer.
    let known = Default::default();
    assert!(solve_linear_for(&expr_of("r"), &expr_of("1 / g"), "g").is_none());
    let solved = solve_reciprocal_known(&expr_of("r"), &expr_of("1 / g"), "g", &known).unwrap();
    // With `R_m = 16` the permeance is a sixteenth, and the answer is
    // the value rather than the mere fact that something was solved.
    assert!((value_of(&solved, &[("r", 16.0)]) - 0.0625).abs() < 1e-12);

    // The same through a coefficient, which is how the pair actually
    // reads once the leakage equation is folded in: `v = phi/g` gives
    // `g = phi/v`.
    let solved = solve_reciprocal_known(&expr_of("v"), &expr_of("phi / g"), "g", &known).unwrap();
    assert!((value_of(&solved, &[("v", 10.0), ("phi", 2.5)]) - 0.25).abs() < 1e-12);

    // An unknown that also stands outside the division makes the
    // equation quadratic once the reciprocal is introduced, and a
    // linear-looking answer there would be a wrong number where a
    // refusal is owed.
    assert!(solve_reciprocal_known(&expr_of("r"), &expr_of("g + 1 / g"), "g", &known).is_none());
    // And an equation that never divides by it at all is not this
    // rule's business.
    assert!(solve_reciprocal_known(&expr_of("r"), &expr_of("2 * g"), "g", &known).is_none());

    // `1/g = 0` is satisfied by no `g` whatever, and the reciprocal it
    // solves for comes out zero. Inverted without asking, that is an
    // infinity handed back as though it were a value - the guessing
    // this compiler owes a refusal instead of. Left alone, the
    // equation reaches the layer that says the loop came apart.
    assert!(solve_reciprocal_known(&expr_of("1 / g"), &expr_of("0"), "g", &known).is_none());

    // A division under a call is not a whole divisor, so the
    // substitution does not apply and nothing is claimed about it.
    assert!(solve_reciprocal_known(&expr_of("r"), &expr_of("sin(1 / g)"), "g", &known).is_none());
}

#[test]
fn the_banded_solver_agrees_with_the_dense_one() {
    // A tridiagonal system with a dominant diagonal, the shape a
    // discretized field gives: both paths must land on the same
    // answer, and it must satisfy the equations.
    let n = 12usize;
    let band = 1usize;
    let dense: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            (0..n)
                .map(|j| match i.abs_diff(j) {
                    0 => 4.0 + i as f64 * 0.1,
                    1 => -1.0,
                    _ => 0.0,
                })
                .collect()
        })
        .collect();
    let rhs: Vec<f64> = (0..n).map(|i| (i as f64 * 0.7).sin()).collect();

    let packed: Vec<Vec<f64>> = (0..n)
        .map(|i| {
            (0..2 * band + 1)
                .map(|offset| match (i + offset).checked_sub(band) {
                    Some(column) if column < n => dense[i][column],
                    _ => 0.0,
                })
                .collect()
        })
        .collect();
    let banded = solve_banded(&mut packed.clone(), band, &rhs).expect("diagonally dominant");
    let plain = solve_linear(&mut dense.clone(), &rhs).expect("nonsingular");
    for (a, b) in banded.iter().zip(&plain) {
        assert!((a - b).abs() < 1e-12, "{a} vs {b}");
    }
    // And the answer really solves the system.
    for (i, row) in dense.iter().enumerate() {
        let value: f64 = row.iter().zip(&banded).map(|(a, x)| a * x).sum();
        assert!((value - rhs[i]).abs() < 1e-12);
    }

    // Without a diagonal to pivot on it declines instead of dividing
    // by nothing, and the caller falls back to the dense path.
    let mut hollow = vec![vec![0.0, 0.0, 1.0], vec![1.0, 0.0, 0.0]];
    assert!(solve_banded(&mut hollow, 1, &[1.0, 1.0]).is_none());
}

#[test]
fn eliminating_a_row_clears_its_pivot_and_leaves_the_columns_behind_it() {
    // Numbers chosen so that every value here is exact in binary and
    // the assertions can be equalities rather than tolerances.
    let mut a = vec![
        vec![2.0, 4.0, 6.0],
        vec![5.0, 1.0, 1.0],
        vec![9.0, -18.0, 2.0],
    ];

    // Row 1 against the pivot on the diagonal of column 0.
    let factor = eliminate_row(&mut a, 0, 1, 3);
    assert_eq!(factor, 2.5);
    assert_eq!(a[1], vec![0.0, -9.0, -14.0]);
    // The pivot row itself is not touched.
    assert_eq!(a[0], vec![2.0, 4.0, 6.0]);

    // Row 2 against the pivot of column 1, which is now -9.0. The
    // sweep starts at that column, so what sits to the left of it is
    // left alone: those entries are the record of the elimination
    // already done, and nothing downstream reads them.
    let factor = eliminate_row(&mut a, 1, 2, 3);
    assert_eq!(factor, 2.0);
    assert_eq!(a[2], vec![9.0, 0.0, 30.0]);

    // And `n` bounds the sweep: with n = 2 the last column keeps its
    // value, which is what lets the one caller that takes `n` from a
    // right-hand side pass a matrix wider than the system.
    let mut wide = vec![vec![1.0, 1.0, 1.0], vec![2.0, 3.0, 8.0]];
    let factor = eliminate_row(&mut wide, 0, 1, 2);
    assert_eq!(factor, 2.0);
    assert_eq!(wide[1], vec![0.0, 1.0, 8.0]);

    // The start of the sweep needs a case of its own, and the case
    // above is not one: there the entry to the left was already zero,
    // so sweeping it would have subtracted a multiple of zero and the
    // assertion could not tell the two apart. Watching the start go
    // red is what said so. Here the entry to the left is not zero -
    // which the callers never arrange, but the step promises to leave
    // it alone regardless, and that promise is the whole reason they
    // may skip those columns rather than pay for them.
    let mut behind = vec![
        vec![5.0, 2.0, 1.0],
        vec![7.0, 4.0, 2.0],
        vec![3.0, 8.0, 6.0],
    ];
    let factor = eliminate_row(&mut behind, 1, 2, 3);
    assert_eq!(factor, 2.0);
    assert_eq!(behind[2], vec![3.0, 0.0, 2.0]);
}

#[test]
fn the_pivot_row_is_the_largest_magnitude_at_or_below_the_diagonal() {
    // The search the four eliminations here share. It picks by
    // magnitude, so a large negative beats a small positive.
    let m = vec![
        vec![1.0, 0.0, 0.0],
        vec![-9.0, 0.0, 0.0],
        vec![2.0, 0.0, 0.0],
    ];
    assert_eq!(pivot_row_of(&m, 0, 3), Some(1));

    // Rows above the column are not candidates: at column 1 the row
    // holding -9.0 is behind the diagonal and out of the running.
    let m = vec![
        vec![0.0, -9.0, 0.0],
        vec![0.0, 1.0, 0.0],
        vec![0.0, 4.0, 0.0],
    ];
    assert_eq!(pivot_row_of(&m, 1, 3), Some(2));

    // `n` is a bound and not the matrix's height, because
    // `solve_linear` takes it from the right-hand side: with n = 2 the
    // third row is not looked at however large it is.
    let m = vec![vec![1.0], vec![2.0], vec![99.0]];
    assert_eq!(pivot_row_of(&m, 0, 2), Some(1));

    // An empty range has no row to give back.
    assert_eq!(pivot_row_of(&m, 3, 3), None);

    // A column of exact zeros still names a row - the search answers
    // which row, and whether that row is a usable pivot is the
    // caller's question, asked differently by each of the four. Which
    // row it names is the *last* of the equals, because that is what
    // `max_by` promises; this assertion was written the other way
    // round first and the tests said otherwise.
    let flat = vec![vec![0.0, 0.0], vec![0.0, 0.0]];
    assert_eq!(pivot_row_of(&flat, 0, 2), Some(1));

    // And a value that is not a number compares as `Equal` to
    // everything, since `partial_cmp` cannot order it and the fallback
    // says so. With last-of-equals, that means a `NaN` row wins the
    // search whenever it sits last - it is not passed over.
    let nan_last = vec![vec![1.0, 0.0], vec![f64::NAN, 0.0]];
    assert_eq!(pivot_row_of(&nan_last, 0, 2), Some(1));
    let nan_first = vec![vec![f64::NAN, 0.0], vec![1.0, 0.0]];
    assert_eq!(pivot_row_of(&nan_first, 0, 2), Some(1));
    // These pin what the search does. They make no claim that the four
    // callers are right to differ on what to do about such a pivot
    // afterwards - only `inverse` tests `is_nan()` - which is a
    // question about the compiler's behaviour and not about this move.
}

#[test]
fn the_smallest_pivot_sees_what_an_absolute_floor_misses() {
    // The matrix a duplicated equation leaves once finite differences
    // have been over it: the second row is the first, give or take the
    // noise of a subtraction. `solve_linear` inverts it happily - its
    // floor is 1e-14 and the noise is far above that - and the
    // smallest pivot is what says the block is undetermined all the
    // same, being nine orders below the matrix's own scale.
    let mut near = vec![vec![1.0, -1.0], vec![1.0 + 6e-9, -1.0]];
    assert!(solve_linear(&mut near.clone(), &[1.0, 1.0]).is_some());
    let pivot = smallest_pivot(&mut near);
    assert!(pivot < 1e-7, "pivot = {pivot}");

    // A matrix that is honestly regular keeps a pivot of its own size.
    let mut regular = vec![vec![2.0, 1.0], vec![1.0, 3.0]];
    assert!(smallest_pivot(&mut regular) > 0.1);

    // And an exactly singular one has none at all.
    let mut singular = vec![vec![1.0, 2.0], vec![2.0, 4.0]];
    assert_eq!(smallest_pivot(&mut singular), 0.0);
}

#[test]
fn a_transistor_at_rest_is_not_underdetermined_for_the_order_its_units_are_taken_out() {
    // The block `Spice3.Examples.Oscillator` presents at t = 0, unscaled:
    // der(T1.vbc), der(T2.vbc), der(T2.vcs), der(T1.vcs) and c1.p.i. Rows
    // 0, 1 and 4 are a capacitor's current at 1e-9 and a node's sum;
    // rows 2 and 3 a capacitor's voltage at 1 beside a current at 1e7.
    // Divided by rows first the pivot falls to 3e-9 and the block was
    // called underdetermined; divided by columns first its condition is
    // 210. The machine of the test above needs the other order, so the
    // block is underdetermined only where both orders read it so.
    let block = vec![
        vec![-1e-9, 1e-9, 1e-9, 0.0, -1.0],
        vec![0.0, -1e-9, 0.0, 0.0, -1.0],
        vec![1.0, 0.0, -1.0, 1.0, -1e7],
        vec![0.0, -1.01, -1.01, 1.0, 1e7],
        vec![1e-9, 1e-9, 1e-9, 1e-9, 0.0],
    ];
    assert!(crate::linear::reads_underdetermined(&block, false, true));
    assert!(!crate::linear::reads_underdetermined(&block, false, false));
    assert!(!crate::linear::reads_underdetermined(&block, true, false));

    // And the same equation twice is underdetermined in both orders.
    let duplicate = vec![vec![1.0, -1.0], vec![1.0 + 6e-9, -1.0]];
    assert!(crate::linear::reads_underdetermined(
        &duplicate, false, false
    ));
}

#[test]
fn a_row_of_rounding_noise_beside_a_loud_block_stands_on_the_floor_the_block_hands_it() {
    // The shape `IMC_Transformer` stalls in at t = 0 (OXIDELICA_NEWTON_TRAIL,
    // /tmp/m376/num/trail.txt): a loud row that has converged to what a
    // double says about it, and a row of the open secondary whose own
    // current is rounding noise. Row 0 reads a voltage of 70.7 V through
    // a coefficient of 1.4e6 and stands at 2.3e-10, inside the ulp its
    // coefficients carry. Row 1 is `i_a - i_b = 0` with `i_a` at
    // 1.37e-33 A and `i_b` at zero - its loudness and its reach are
    // both 1.37e-33, so it is 1e15 ulps over either of them. Row 2 ties
    // the noise to the loud row, which is where it came from.
    let jac: Vec<Vec<f64>> = vec![
        vec![1.374396e6, 0.0, 1.0],
        vec![0.0, -1.0, 1.0],
        vec![1e-6, 0.0, -1.0],
    ];
    let v: [f64; 3] = [70.71067811865473, 1.366974817131702e-33, 0.0];
    let f = [-2.3283064365386963e-10, -1.366974817131702e-33, 0.0];
    let loud = [1.374396e6, 1.366974817131702e-33, 7.0710678e-5];
    let reach: Vec<f64> = jac
        .iter()
        .map(|row| row.iter().zip(&v).map(|(a, x)| (a * x).abs()).sum())
        .collect();
    // Without the matrix the noise row is refused, as it was.
    assert!(!crate::linear::rows_on_floor(&f, &loud, &reach, None));
    // With it the noise row reads the rounding the loud row hands the
    // block, and the block stands on the floor.
    assert!(crate::linear::rows_on_floor(&f, &loud, &reach, Some(&jac)));
    // And the arm is not a licence: a residual of the loud row's own
    // size in the noise row stays refused.
    let far = [-2.3283064365386963e-10, 1e-3, 0.0];
    assert!(!crate::linear::rows_on_floor(
        &far,
        &loud,
        &reach,
        Some(&jac)
    ));
}

#[test]
fn a_machine_at_rest_is_not_underdetermined_for_the_order_its_units_are_taken_out() {
    // The Jacobian `IMC_DOL` presents at t = 0, the converged block
    // over the air gap's currents, the closing switches and the two
    // stator voltages (OXIDELICA_NEWTON_TRAIL, unscaled). Row 10 ties
    // the air gap's voltage to the leakage inductance's with
    // coefficients near 3e3, and row 7 is what tells the two apart.
    // The block is determined: unscaled its smallest pivot is 2e-9 of
    // its largest entry, by rows alone 7e-6. Divided by columns first,
    // the two voltage columns are taken by row 10's 3e3, row 7 falls to
    // 3e-4, and the pivot to 7e-9 - under the floor, and six machines
    // were refused as underdetermined for it.
    let block = vec![
        vec![0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        vec![-1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        vec![0.0, 0.0, -1e-5, 0.0, 0.0, -1.0, -2.0, 0.0, 0.0, 0.0, 0.0],
        vec![0.0, 0.0, 0.0, -1e-5, 0.0, 2.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        vec![0.0, 0.0, 0.0, 0.0, -1e-5, -1.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        vec![
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            -0.5773502691896257,
            0.5773502691896255,
            0.0,
            0.0,
            0.0,
            0.0,
        ],
        vec![0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0],
        vec![
            0.0,
            0.0,
            -0.5773500788563979,
            -0.5773486577709264,
            1.1546987366273243,
            -0.017320189726888202,
            0.017321610812359722,
            -0.9999999966274336,
            0.0,
            0.0,
            -1.0000000050243851,
        ],
        vec![
            0.0,
            0.0,
            -1.0000007932831068,
            0.9999979511121637,
            0.0,
            0.02999911430379143,
            0.02999911430379143,
            0.0,
            -2.0351168097797188,
            0.0,
            0.0,
        ],
        vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -2.0, 0.0],
        vec![
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            3195.156415961349,
            0.0,
            0.0,
            -3086.759282325559,
        ],
    ];
    let floor = |m: &[Vec<f64>]| {
        1e-7 * m
            .iter()
            .flat_map(|row| row.iter())
            .fold(0.0f64, |a, x| a.max(x.abs()))
            .max(1.0)
    };
    let mut old = block.clone();
    crate::linear::equilibrate_both(&mut old, true);
    let pivot = smallest_pivot(&mut old.clone());
    assert!(
        pivot <= floor(&old),
        "columns first, the pivot was {pivot:e}"
    );
    let mut new = block.clone();
    crate::linear::equilibrate_both(&mut new, false);
    let pivot = smallest_pivot(&mut new.clone());
    assert!(pivot > 1e-6, "rows first, the pivot was {pivot:e}");

    // And a duplicated equation is as singular in the new order as in
    // the old: what the order changes is whose unit a column is
    // divided by, not whether two columns are one.
    let mut duplicate = vec![vec![1.0, -1.0], vec![1.0 + 6e-9, -1.0]];
    crate::linear::equilibrate_both(&mut duplicate, false);
    assert!(smallest_pivot(&mut duplicate.clone()) <= floor(&duplicate));
}

#[test]
fn a_block_is_not_underdetermined_for_being_written_in_small_units() {
    // The Jacobian `QuadraticCoreAirgap` actually presents, taken from
    // the block over `leakage.Phi` and the coils' voltages. A magnetic
    // circuit puts a permeance near `mu_0` and a reluctance near its
    // reciprocal in the same block by construction, so its rows run
    // over eleven decades. The matrix is invertible - its smallest
    // singular value is 1.3e-4 - but judged against the largest entry
    // of the whole matrix the smallest pivot is three orders below the
    // floor, which is a verdict about the units the rows are written
    // in rather than about the block.
    let core = vec![
        vec![-7.16e7, 0.0, 0.0, 0.0, 0.0, 7.96e6, 0.0, 0.0, 0.0],
        vec![0.0, -7.16e7, -1.49e5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        vec![0.0, 0.0, -6.04e-3, -1.011, -102.13, 0.0, 0.0, 0.0, 0.0],
        vec![0.0, 0.0, 0.0, -1.0, 9.0, 0.0, 0.0, 0.0, 0.0],
        vec![0.0, 0.0, 4.04e-3, 2.011, 103.13, 0.0, 0.0, 0.0, 0.0],
        vec![1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0],
        vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0],
        vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, -1e4],
        vec![-7.16e5, 0.0, 0.0, 0.0, 0.0, -8.67e6, 0.0, 0.0, -2.14e6],
    ];
    let scale = |m: &[Vec<f64>]| {
        m.iter()
            .flat_map(|row| row.iter())
            .fold(0.0f64, |a, x| a.max(x.abs()))
            .max(1.0)
    };
    assert!(solve_linear(&mut core.clone(), &[1.0; 9]).is_some());
    assert!(
        smallest_pivot(&mut core.clone()) <= 1e-7 * scale(&core),
        "unscaled, this block was supposed to read singular"
    );

    // Each row divided through by its own largest entry, the same
    // block keeps a pivot well clear of the floor: the spread between
    // its equations was the units, and taking it out is what lets the
    // test ask about the block.
    let mut scaled = core.clone();
    equilibrate_rows(&mut scaled);
    let pivot = smallest_pivot(&mut scaled.clone());
    assert!(pivot > 1e-7 * scale(&scaled), "pivot {pivot:e}");

    // And the duplicated equation is as singular after scaling as
    // before it. Rows carry the units; the evidence that an unknown is
    // not really determined sits in the columns, which is why the
    // columns are left alone.
    let mut duplicate = vec![vec![1.0, -1.0], vec![1.0 + 6e-9, -1.0]];
    equilibrate_rows(&mut duplicate);
    assert!(smallest_pivot(&mut duplicate.clone()) <= 1e-7 * scale(&duplicate));

    // A single row is left alone outright: scaled, its one entry would
    // always be one, so no block of one could read singular again and
    // `1/x = 0` would be answered with a number instead of a refusal.
    let mut alone = vec![vec![1e-12]];
    equilibrate_rows(&mut alone);
    assert_eq!(alone[0][0], 1e-12);
}

/// The shapes a connection equation leaves behind. Solving `-p.i +
/// r.p.i = 0` for one of its currents gives `-(-r.n.i)/-1`: the signs
/// it was moved across and the coefficient it was divided by are all
/// still written, and read literally that is not a name. Everything
/// downstream that asks "is this just a name" said no, so a current
/// that a connection set pins was never taken as a definition.
///
/// Folded here rather than read through later, which is one place
/// instead of every place that looks.
#[test]
fn the_wrappers_a_connection_set_leaves_are_folded_away() {
    let cases = [
        ("-(-a)", "a"),
        ("-(-a)/(-1)", "-a"),
        ("a/1", "a"),
        ("a*1", "a"),
        ("-a/(-1)", "a"),
        ("(-1)*(-a)", "a"),
    ];
    for (written, meant) in cases {
        assert_eq!(
            format!("{:?}", simplify(&expr_of(written))),
            format!("{:?}", simplify(&expr_of(meant))),
            "{written}"
        );
    }
}

#[test]
fn two_implicit_unknowns_determining_each_other_are_refused() {
    // Two unknowns, each determined by an equation no rearrangement
    // solves, and each equation naming the other name. Reaching the
    // second one from inside the first one's `dg/dt at x fixed` means
    // neither can be differentiated alone - that wants a linear system
    // and not a quotient, and the honest answer is a refusal.
    //
    // The mutual guard on `Ref` was written for exactly this and could
    // not be reached: `does_not_move` answered true for every name in
    // the chain, so a name from the middle was silently folded to zero
    // and the derivative came out as a number with a term missing. A
    // wrong number where a refusal was owed is the worst thing this
    // compiler can do, so the test is on the refusal and not on a
    // model flattening.
    let state_rhs = Default::default();
    let params: crate::compile::FxMap<String, f64> =
        FromIterator::from_iter([("k".to_string(), 0.3)]);
    let dummies = Default::default();
    let alg_defs = Default::default();
    // A cycle of three, `a` naming `b`, `b` naming `c`, `c` naming
    // `a`. A cycle of two is answered by the pair rule since it became
    // the default (`two_torn_unknowns_take_their_rates_from_the_pair`),
    // and that rule declines a third name, so the guard on the scalar
    // path is what still has to answer here.
    let implicit_defs: HashMap<String, (Expr, Expr)> = FromIterator::from_iter([
        (
            "a".to_string(),
            (expr_of("0.1 * a + k * a * a * b"), Expr::Time),
        ),
        (
            "b".to_string(),
            (expr_of("0.1 * b + k * b * b * c"), Expr::Time),
        ),
        (
            "c".to_string(),
            (expr_of("0.1 * c + k * c * c * a"), Expr::Time),
        ),
    ]);
    let target = DiffTarget::Time {
        state_rhs: &state_rhs,
        params: &params,
        dummies: &dummies,
        alg_defs: &alg_defs,
        implicit_defs: &implicit_defs,
        holding: &[],
    };
    let outcome = differentiate(&Expr::Ref("a".to_string()), &target);
    let reason = outcome.expect_err("mutually determined unknowns cannot be differentiated");
    assert!(
        reason.contains("depend on each other"),
        "expected the mutual refusal, got: {reason}"
    );
}

/// Differentiating by a still denominator must not grow the expression.
///
/// Index reduction differentiates its own output, so any residue the
/// quotient rule leaves behind is raised to a power once per reduction.
/// A division by a parameter is the common shape - `tau/J` in every
/// rotational model - and the general rule answers it with
/// `(a'*J - a*0)/J^2`, whose `J^2` becomes `(J^2)^2` the next time
/// round. On CurrentControlledDCPM that ran to 111M characters by the
/// twentieth reduction and was killed for memory.
///
/// Measured as repeated differentiation, because one pass looks
/// harmless: it is the growth and not the first answer that is the bug.
#[test]
fn a_still_denominator_does_not_grow_under_repeated_differentiation() {
    let state_rhs: HashMap<String, Expr> =
        FromIterator::from_iter([("w".to_string(), expr_of("tau"))]);
    let params: crate::compile::FxMap<String, f64> =
        FromIterator::from_iter([("j".to_string(), 0.5)]);
    let dummies = Default::default();
    let mut alg_defs: HashMap<String, Expr> =
        FromIterator::from_iter([("tau".to_string(), expr_of("w"))]);
    let implicit_defs = Default::default();

    let mut expr = simplify(&expr_of("w / j"));
    let first = format!("{expr:?}").len();
    for round in 0..6 {
        let taken = {
            let target = DiffTarget::Time {
                state_rhs: &state_rhs,
                params: &params,
                dummies: &dummies,
                alg_defs: &alg_defs,
                implicit_defs: &implicit_defs,
                holding: &[],
            };
            differentiate(&expr, &target).expect("a quotient by a parameter")
        };
        // The derivative of a definition is a name now, and the name
        // needs its equation before the next round can reach through
        // it - which is what the reduction loop does with these.
        for (minted, value) in take_minted_derivatives() {
            alg_defs.entry(minted).or_insert_with(|| simplify(&value));
        }
        expr = simplify(&taken);
        let size = format!("{expr:?}").len();
        assert!(
            size <= first * 3,
            "round {round}: {size} characters against {first} at the start - \
             the denominator is squaring itself"
        );
    }
}

/// The same identity through the door `solve_linear_for` uses.
///
/// A slope taken against one name has every parameter beside it
/// standing still, so `(a/L)` differentiated by `a` is `1/L` and not
/// `(1*L - a*0)/L^2`. This is not a second rule but the same one seen
/// from the other side, and it had to be measured separately: guarding
/// only the time walk left CurrentControlledDCPM growing through the
/// candidate definitions this mints - 10k, 64k, 3.4M, 110M characters.
#[test]
fn a_slope_by_variable_does_not_square_its_denominator() {
    let solved = solve_linear_for(&expr_of("q"), &expr_of("a / l"), "a")
        .expect("a quotient linear in its numerator");
    let printed = format!("{solved:?}");
    assert!(
        !printed.contains("Pow"),
        "the slope squared its denominator: {printed}"
    );
}

/// A definition met k times costs one copy of its derivative, not k.
///
/// A definition is written out afresh wherever the name it defines
/// occurs, and index reduction differentiates its own output: on
/// `CurrentControlledDCPM` eighty-three definitions were inlined five
/// million times in a single reduction, and the constraint reached
/// five gigabytes. Memoising the work does not help, because a
/// remembered tree is cloned into each occurrence exactly as a freshly
/// worked one is - measured, the sizes came out identical to the
/// digit. Only a *name* in place of the subtree makes the answer flat
/// in k.
///
/// What is measured is the whole system the walk leaves behind - the
/// differentiated expression and the definitions minted for it -
/// because a rule that hides the body somewhere else has not made it
/// smaller. k references are genuinely linear in k and that is not
/// the fault; the fault is the *body* appearing k times, so the
/// witness grows the body at a fixed k and asks what that costs.
#[test]
fn a_definition_met_many_times_is_referenced_and_not_copied() {
    // The rule is parked behind a switch, so the witness turns it on
    // for this thread alone: what is measured is the rule, and the
    // tests running beside it keep the default.
    share_derivatives_here();
    let system_size = |k: usize, terms: usize| -> usize {
        let state_rhs: HashMap<String, Expr> =
            FromIterator::from_iter([("x".to_string(), expr_of("u"))]);
        let params: crate::compile::FxMap<String, f64> = Default::default();
        let dummies = Default::default();
        let body = vec!["x * x"; terms].join(" + ");
        let alg_defs: HashMap<String, Expr> =
            FromIterator::from_iter([("u".to_string(), expr_of(&body))]);
        let implicit_defs = Default::default();
        let target = DiffTarget::Time {
            state_rhs: &state_rhs,
            params: &params,
            dummies: &dummies,
            alg_defs: &alg_defs,
            implicit_defs: &implicit_defs,
            holding: &[],
        };
        let sum = vec!["u"; k].join(" + ");
        let taken = differentiate(&expr_of(&sum), &target).expect("a definition");
        let minted: usize = take_minted_derivatives()
            .iter()
            .map(|(name, value)| name.len() + format!("{value:?}").len())
            .sum();
        format!("{taken:?}").len() + minted
    };
    // One occurrence pays for the body once, whatever else happens.
    let once = system_size(1, 12);
    // Twelve occurrences of the same fat definition must not pay
    // for it twelve times: what they add is eleven names.
    let many = system_size(12, 12);
    assert!(
        many < once * 2,
        "the definition is copied rather than referenced: {once} characters for one \
         occurrence against {many} for twelve"
    );
}

/// The probe names what a matching placed, and names nothing it did not.
///
/// The half of the probe that lists what a matching could not reach was
/// measured and found to say nothing about an imbalance, on either
/// side. This half is the one a model is read by, so it owes an exact
/// line per unknown reached: the unknown as the flat model spells it,
/// and the whole equation rather than a phrase standing in for it.
#[test]
fn the_probe_names_each_placed_unknown_with_its_equation() {
    let eqs = vec![
        (Expr::Ref("x".into()), Expr::Number(1.0)),
        (Expr::Ref("y".into()), Expr::Ref("x".into())),
    ];
    let unknowns = vec!["x".to_string(), "y".to_string(), "z".to_string()];
    // `z` is reached by nothing, and so must not be named here at all.
    let matched = vec![Some(0), Some(1), None];
    assert_eq!(
        assignment_lines(&eqs, &unknowns, &matched),
        vec![
            "assigned x <- x = 1".to_string(),
            "assigned y <- y = x".to_string(),
        ]
    );
}

#[test]
fn a_slope_is_folded_in_one_walk_rather_than_one_per_name() {
    // Index reduction hands slopes far larger than anything a model
    // writes by hand: a wheel rolling on a surface differentiates into
    // an expression with thousands of names in it. Folded one name at
    // a time, each substitution rebuilds the whole tree, so the work
    // is the size of the slope times the number of names it mentions -
    // and `RollingWheel` never came out of the reduction at all.
    //
    // The check is a clock rather than a shape, because the answer was
    // always right and only the price was wrong. The bound is wide
    // enough that a slow machine does not fire it and narrow enough
    // that the quadratic walk does: measured, the one walk takes
    // milliseconds and the walk per name takes tens of seconds.
    // The slope is built rather than parsed: a sum of two thousand
    // names is deeper than the parser follows, and a balanced tree is
    // the same expression without the depth.
    let names: Vec<String> = (0..16384).map(|i| format!("p{i}")).collect();
    fn balanced(names: &[String]) -> Expr {
        match names {
            [one] => Expr::Ref(one.clone()),
            _ => {
                let (left, right) = names.split_at(names.len() / 2);
                Expr::Bin(
                    oxidelica_parser::BinOp::Add,
                    std::sync::Arc::new(balanced(left)),
                    std::sync::Arc::new(balanced(right)),
                )
            }
        }
    }
    let rhs = Expr::Bin(
        oxidelica_parser::BinOp::Mul,
        std::sync::Arc::new(Expr::Ref("a".to_string())),
        std::sync::Arc::new(balanced(&names)),
    );
    let known: crate::compile::FxMap<String, f64> =
        names.iter().map(|n| (n.clone(), 1.0)).collect();
    let started = std::time::Instant::now();
    assert!(solve_linear_known(&Expr::Ref("q".to_string()), &rhs, "a", &known).is_some());
    assert!(
        started.elapsed().as_secs() < 5,
        "folding the slope took {:?}",
        started.elapsed()
    );
}

/// A stretch of rows as a run would hand them over: the time first,
/// then whatever the selection of that stretch put in its table.
fn stretch(columns: &[&str], rows: &[&[f64]]) -> SimResult {
    SimResult {
        columns: columns.iter().map(|c| c.to_string()).collect(),
        rows: rows.iter().map(|row| row.to_vec()).collect(),
        parameters: Vec::new(),
        terminated: None,
        method: SolverMethod::Dopri45,
        reselections: 0,
        events: 0,
    }
}

#[test]
fn a_continuation_is_reordered_into_the_first_stretch_by_name() {
    let first = stretch(&["time", "x", "y"], &[&[0.0, 1.0, 2.0]]);
    let second = stretch(&["time", "y", "x"], &[&[1.0, 20.0, 10.0]]);
    let merged = append_segment("M", first, second).unwrap();
    assert_eq!(
        merged.rows,
        vec![vec![0.0, 1.0, 2.0], vec![1.0, 10.0, 20.0]]
    );
}

#[test]
fn a_continuation_naming_other_variables_is_refused_by_name() {
    // A rebuild can mint a different set of dummy derivatives: one
    // leaves, another arrives. The table cannot be one table then,
    // and saying so is owed rather than a panic or a padded column.
    let first = stretch(&["time", "x", "der(y)"], &[&[0.0, 1.0, 2.0]]);
    let second = stretch(&["time", "der(x)", "x"], &[&[0.5, 3.0, 1.5]]);
    let refusal = append_segment("Tank", first, second).unwrap_err().0;
    assert!(refusal.starts_with("Tank: "), "{refusal}");
    assert!(refusal.contains("t = 0.5"), "{refusal}");
    assert!(refusal.contains("1 left (der(y))"), "{refusal}");
    assert!(refusal.contains("1 arrived (der(x))"), "{refusal}");
}

/// A body asked again at the point it was last asked at is not walked
/// again, and answers the same; a point that moved in any bit - an
/// argument or the time - is walked. The water's record is asked once
/// per field at one point, and this is what makes that one walk.
#[test]
fn a_body_asked_twice_at_one_point_is_walked_once() {
    let model = parse_model(
        "model M function count input Real x; output Real y; \
         algorithm y := 0; while y < x loop y := y + 1; end while; end count; \
         Real y; equation y = count(time); end M;",
    )
    .unwrap();
    let walked = Walked::new(
        model
            .functions
            .iter()
            .map(|class| (class.name.clone(), class.clone()))
            .collect(),
    );
    let name = model.functions[0].name.clone();
    let walks = || walked.walks.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(
        walked.answer(&name, &[2.5], &[vec![]], 0.0).unwrap(),
        vec![3.0]
    );
    assert_eq!(
        walked.answer(&name, &[2.5], &[vec![]], 0.0).unwrap(),
        vec![3.0]
    );
    assert_eq!(walks(), 1, "the second asking walked the body again");
    assert_eq!(
        walked.answer(&name, &[3.5], &[vec![]], 0.0).unwrap(),
        vec![4.0]
    );
    assert_eq!(walks(), 2);
    walked.answer(&name, &[3.5], &[vec![]], 1.0).unwrap();
    assert_eq!(walks(), 3, "a moved time is another point");
}

/// A body several components ask in turn answers each from memory:
/// eleven pipes asking one medium's `T_ph` alternately left the asking
/// just before always another pipe's, and every asking was walked.
#[test]
fn a_body_asked_in_turn_by_several_callers_is_walked_once_each() {
    let model = parse_model(
        "model M function count input Real x; output Real y; \
         algorithm y := 0; while y < x loop y := y + 1; end while; end count; \
         Real y; equation y = count(time); end M;",
    )
    .unwrap();
    let walked = Walked::new(
        model
            .functions
            .iter()
            .map(|class| (class.name.clone(), class.clone()))
            .collect(),
    );
    let name = model.functions[0].name.clone();
    for _ in 0..3 {
        for x in [1.5, 2.5, 3.5, 4.5] {
            assert_eq!(
                walked.answer(&name, &[x], &[vec![]], 0.0).unwrap(),
                vec![x + 0.5]
            );
        }
    }
    assert_eq!(
        walked.walks.load(std::sync::atomic::Ordering::Relaxed),
        4,
        "an asking that came round again was walked again"
    );
}

#[test]
fn a_call_on_a_still_value_with_its_own_rule_does_not_move() {
    // `HeatingSystem` starts a tank at `h_ph(p, h_pT(p, T)[5])[7]`
    // with every argument a literal, and the inner value arrives
    // carrying the derivative rule its function declared. Asked
    // whether that stands still, the old reading did not look inside
    // the rule's wrapper, so the whole call read as moving and index
    // reduction refused it as a subscript it cannot differentiate. A
    // value with a rule is still the value: nothing in it moves, and
    // its derivative is zero whatever the rule says.
    let state_rhs = Default::default();
    let params: crate::compile::FxMap<String, f64> = Default::default();
    let dummies = Default::default();
    let alg_defs = Default::default();
    let implicit_defs = Default::default();
    let target = DiffTarget::Time {
        state_rhs: &state_rhs,
        params: &params,
        dummies: &dummies,
        alg_defs: &alg_defs,
        implicit_defs: &implicit_defs,
        holding: &[],
    };
    let ruled = Expr::WithDerivative(
        std::sync::Arc::new(Expr::Number(2.0)),
        std::sync::Arc::new(Expr::Ref("$seed0".to_string())),
        vec![("$seed0".to_string(), Expr::Number(101325.0))],
    );
    let expr = Expr::Index(
        std::sync::Arc::new(Expr::Call(
            "Lib.f".to_string(),
            vec![Expr::Number(101325.0), ruled],
        )),
        vec![Expr::Number(7.0)],
    );
    let taken = differentiate(&expr, &target).expect("a call on literals stands still");
    assert!(
        matches!(simplify(&taken), Expr::Number(z) if z == 0.0),
        "{taken:?}"
    );
}

thread_local! {
    /// Turns the silent chain on for this thread alone, so that a test
    /// can ask for it without an environment variable every parallel
    /// compile would read.
    pub(crate) static SILENT_CHAIN_HERE: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Under the switch a silent state is read through a chain of silent
/// names: an open tank's mass waits on `fV`, which waits on `V`, which
/// a level says.
#[test]
fn the_silent_chain_reads_a_state_through_silent_names_when_asked() {
    let model = parse_model(
        "model M parameter Real A = 2; parameter Real d = 1000; \
         Real level(start = 1.5); Real V; Real fV; Real m; Real u(start = 4); Real U; \
         equation V = A * level; fV = V; m = fV * d; U = m * u; \
         der(m) = 0; der(U) = 0; end M;",
    )
    .unwrap();
    SILENT_CHAIN_HERE.with(|on| on.set(true));
    let compiled = compile(&model);
    SILENT_CHAIN_HERE.with(|on| on.set(false));
    let compiled = compiled.unwrap();
    let state = |name: &str| {
        let index = compiled.states.iter().position(|had| had == name).unwrap();
        compiled.initial[index]
    };
    assert!((state("m") - 3000.0).abs() < 1e-9, "m = {}", state("m"));
    assert!((state("U") - 12000.0).abs() < 1e-9, "U = {}", state("U"));
}

/// Without the switch the chain still reads through plain arithmetic:
/// a swept volume's mass waits on `fV`, `V` and the flange's `x`, none
/// of them a call, and the mass begins at `fV * d` rather than at zero.
#[test]
fn the_arithmetic_chain_reads_a_mass_without_being_asked() {
    let model = parse_model(
        "model M parameter Real A = 2; parameter Real d = 1000; \
         Real s(start = 1.5); Real x; Real V; Real fV; Real m; \
         equation x = s - 0.5; V = A * x; fV = V; m = fV * d; \
         der(m) = 0; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let index = compiled.states.iter().position(|had| had == "m").unwrap();
    let m = compiled.initial[index];
    assert!((m - 2000.0).abs() < 1e-9, "m = {m}");
}

/// Two torn unknowns that determine each other get their rates from
/// the theorem on the pair, by Cramer's rule, and the numbers are the
/// ones worked by hand: `a + 2b = t` and `3a - b = 2t` give
/// `a = 5t/7` and `b = t/7`, so `da/dt = 5/7` and `db/dt = 1/7`.
/// Without the rule the chain of held names meets itself and the
/// walk refuses, which is what this test sees with the rule taken out.
#[test]
fn two_torn_unknowns_take_their_rates_from_the_pair() {
    crate::symbolic::block_rates_here();
    rates_of_the_worked_pair();
}

/// The pair rule is the default since m580: the same worked pair, on a
/// thread that never forced it, still gets its rates. Red while the
/// rule waited for `OXIDELICA_INIT_BLOCK_SYS`.
#[test]
fn the_pair_rule_is_on_without_being_asked() {
    rates_of_the_worked_pair();
}

fn rates_of_the_worked_pair() {
    let state_rhs = Default::default();
    let params = Default::default();
    let dummies = Default::default();
    let alg_defs = Default::default();
    let implicit_defs: HashMap<String, (Expr, Expr)> = FromIterator::from_iter([
        ("a".to_string(), (expr_of("a + 2 * b"), Expr::Time)),
        (
            "b".to_string(),
            (
                expr_of("3 * a - b"),
                Expr::Bin(
                    oxidelica_parser::BinOp::Mul,
                    std::sync::Arc::new(Expr::Number(2.0)),
                    std::sync::Arc::new(Expr::Time),
                ),
            ),
        ),
    ]);
    let target = DiffTarget::Time {
        state_rhs: &state_rhs,
        params: &params,
        dummies: &dummies,
        alg_defs: &alg_defs,
        implicit_defs: &implicit_defs,
        holding: &[],
    };
    for (name, expected) in [("a", 5.0 / 7.0), ("b", 1.0 / 7.0)] {
        let rate = differentiate(&Expr::Ref(name.to_string()), &target)
            .unwrap_or_else(|e| panic!("rate of {name}: {e}"));
        let value = crate::eval_at_starts(&rate, &Default::default())
            .unwrap_or_else(|| panic!("rate of {name} has no value: {rate:?}"));
        assert!(
            (value - expected).abs() < 1e-12,
            "rate of {name}: {value} against {expected}"
        );
    }
}

/// The table of walked answers gives back what the body says, and a
/// moved argument or a moved time is another asking.
#[test]
fn a_remembered_walk_answers_as_the_body_does() {
    let model = parse_model(
        "model M function count input Real x; output Real y; \
         algorithm y := time * 0; while y < x loop y := y + 1; end while; end count; \
         Real y; equation y = count(time); end M;",
    )
    .unwrap();
    let programs: HashMap<String, ClassDef> = model
        .functions
        .iter()
        .map(|class| (class.name.clone(), class.clone()))
        .collect();
    let name = model.functions[0].name.clone();
    // SAFETY of the test's reading: the switch is read once per thread.
    std::env::set_var("OXIDELICA_WALK_CACHE", "1");
    let ask = |x: f64| crate::walk::walk(&programs, &name, &[x], &[vec![]], 0.0, 0);
    assert_eq!(ask(2.5).unwrap(), vec![3.0]);
    assert_eq!(ask(2.5).unwrap(), vec![3.0]);
    assert_eq!(
        ask(3.5).unwrap(),
        vec![4.0],
        "another argument answered from the table"
    );
}

/// What the candidate loop of a reduction reads off an equation is
/// kept for the rest of the reduction: the same states come out, and
/// fewer foldings are spent on them than when every attempt reads
/// every equation afresh. The switch only changes how often the work
/// is done, so other tests running beside this one are not disturbed.
#[test]
fn a_reduction_reads_each_equation_once() {
    // Two bobs on rods, the second hung from the first: the members of
    // its reductions are tried in turn, and every try reads the block.
    let source = "model DoubleCartesian \
         parameter Real g = 9.81; \
         Real x1(start = 0.6); Real y1(start = -0.8); Real vx1(start = 0); Real vy1(start = 0); \
         Real x2(start = 1.2); Real y2(start = -1.6); Real vx2(start = 0); Real vy2(start = 0); \
         Real l1; Real l2; \
         equation der(x1) = vx1; der(y1) = vy1; der(x2) = vx2; der(y2) = vy2; \
         der(vx1) = -l1 * x1 + l2 * (x2 - x1); der(vy1) = -l1 * y1 + l2 * (y2 - y1) - g; \
         der(vx2) = -l2 * (x2 - x1); der(vy2) = -l2 * (y2 - y1) - g; \
         x1 ^ 2 + y1 ^ 2 = 1; (x2 - x1) ^ 2 + (y2 - y1) ^ 2 = 1; end DoubleCartesian;";
    let model = parse_model(source).unwrap();
    let measure = || {
        let before = oxidelica_parser::work::Work::here();
        let compiled = crate::compile(&model).unwrap();
        let spent = oxidelica_parser::work::Work::here().since(before);
        (compiled.states.clone(), spent.simplify_calls)
    };
    std::env::set_var("OXIDELICA_NO_EQ_READS", "1");
    let (afresh_states, afresh) = measure();
    std::env::remove_var("OXIDELICA_NO_EQ_READS");
    let (kept_states, kept) = measure();
    assert_eq!(kept_states, afresh_states);
    assert!(kept < afresh, "kept {kept} foldings, afresh {afresh}");
}

/// A product whose factor does not move builds one half of the product
/// rule, not two: the dead half was cloned and built only for the
/// simplifier to fold it away again. Read off the raw derivative, before
/// any folding, and checked for the same value as the full rule.
#[test]
fn product_with_a_still_factor_builds_one_half() {
    for source in ["3 * a", "a * c", "c * (a * a)"] {
        let raw = differentiate(&expr_of(source), &by_name("a")).unwrap();
        assert!(
            !matches!(raw, Expr::Bin(oxidelica_parser::BinOp::Add, _, _)),
            "{source}: {raw:?}"
        );
        let got = value_of(&simplify(&raw), &[("a", 2.0), ("c", 5.0)]);
        let want = match source {
            "3 * a" => 3.0,
            "a * c" => 5.0,
            _ => 20.0,
        };
        assert_eq!(got, want, "{source}");
    }
}

/// The raw derivative is built with its literal zeros and ones already
/// folded, so the simplifier has nothing of that kind left to take
/// apart: `3*a` by `a` comes out as the number three, not `3*1`, and a
/// sum with a still term as the live term alone. The value is checked
/// against the folded answer, which the fold must not change.
#[test]
fn a_raw_derivative_is_born_with_its_literals_folded() {
    for (source, want) in [("3 * a", 3.0), ("a + c", 1.0), ("-(c) + a * c", 5.0)] {
        let raw = differentiate(&expr_of(source), &by_name("a")).unwrap();
        assert_eq!(simplify(&raw), raw, "{source}: {raw:?}");
        assert_eq!(value_of(&raw, &[("a", 2.0), ("c", 5.0)]), want, "{source}");
    }
}

/// A factor that does not name the target builds one half of the product
/// rule, and the two shapes measured to change a model's plan keep the
/// full rule: a conditional on a bare Boolean, whose derivative is zero
/// in value but not in form, as in an ideal diode's `off`.
#[test]
fn a_still_factor_skips_its_half_unless_it_switches_on_a_boolean() {
    let raw = differentiate(&expr_of("c * (a * a)"), &by_name("a")).unwrap();
    assert!(
        !matches!(raw, Expr::Bin(oxidelica_parser::BinOp::Add, _, _)),
        "{raw:?}"
    );
    assert_eq!(value_of(&simplify(&raw), &[("a", 2.0), ("c", 5.0)]), 20.0);
    let raw = differentiate(&expr_of("(if off then c else 1) * a"), &by_name("a")).unwrap();
    assert!(
        matches!(raw, Expr::Bin(oxidelica_parser::BinOp::Add, _, _)),
        "{raw:?}"
    );
}

/// A guard of semantics, not a falsifier: a branch of an `if` with no
/// `abs` to resolve is differentiated where it stands rather than as a
/// copy, and the derivative must come out the same either way. The
/// switch is read once per thread, so each half asks on a thread of
/// its own.
#[test]
fn borrowed_if_branch_differentiates_as_the_copy_did() {
    let sources = [
        "if a > 1 then abs(a) * a else a * a",
        "if a > 1 then a * a else 2 * a",
        "if a < -1 then -sqrt(abs(a)) else c * a",
        "if a >= 2 then (if a > 3 then abs(a) else a) else abs(a)",
    ];
    let derive = move || {
        sources
            .iter()
            .map(|s| format!("{:?}", differentiate(&expr_of(s), &by_name("a"))))
            .collect::<Vec<_>>()
    };
    let borrowed = std::thread::spawn(derive).join().unwrap();
    std::env::set_var("OXIDELICA_NO_ABS_BORROW", "1");
    let copied = std::thread::spawn(derive).join().unwrap();
    std::env::remove_var("OXIDELICA_NO_ABS_BORROW");
    assert_eq!(borrowed, copied);
}

/// A chain of `n` states whose rates read only themselves and their two
/// neighbours, which is a Jacobian reaching one step either side of the
/// diagonal and no further.
fn tridiagonal_chain(n: usize) -> String {
    let mut source = String::from("model Chain ");
    for i in 1..=n {
        source.push_str(&format!("Real x{i}(start = {i}.0); "));
    }
    source.push_str("equation ");
    for i in 1..=n {
        source.push_str(&format!("der(x{i}) = -2 * x{i}"));
        if i > 1 {
            source.push_str(&format!(" + x{}", i - 1));
        }
        if i < n {
            source.push_str(&format!(" + x{}", i + 1));
        }
        source.push_str("; ");
    }
    source.push_str("end Chain;");
    source
}

/// Eliminating a Jacobian as a band costs `n*b^2` where the full matrix
/// costs `n^3`, so the compiler keeps a band only where it is narrow
/// enough to pay for itself: `4 * (band + 1) < states`. A chain whose
/// rates read only their neighbours has a band of one whatever its
/// length, so the whole of the rule is the count of states, and the
/// count where it turns over can be worked out by hand - `4 * 2 = 8`,
/// and the comparison is strict, so eight states are the last that do
/// not pay and nine the first that do.
///
/// Six mutations of that one expression survived the suite before this
/// test: the two sides of the comparison, its boundary, and all three
/// ways of mistaking the arithmetic. Each of them lets the band be kept
/// at eight states, which is the half the pair below watches.
#[test]
fn a_jacobian_is_kept_as_a_band_only_where_the_band_pays() {
    let band = |n: usize| {
        let model = parse_model(&tridiagonal_chain(n)).unwrap();
        let compiled = compile(&model).unwrap();
        assert_eq!(
            compiled.states.len(),
            n,
            "a chain of {n} should give {n} states, not {:?}",
            compiled.states
        );
        compiled.jacobian_band
    };
    assert_eq!(band(8), None, "eight states do not pay for a band of one");
    assert_eq!(band(9), Some(1), "nine states do");
}

/// The same chain written backwards, which is what makes the reading of
/// starts need more than one round.
///
/// One round walks the algebraic equations once and learns from each as
/// it goes, so a chain written in the order it resolves - `x`, then
/// `V`, then `fV`, then `m` - is finished before the first round ends.
/// Written the other way round, each pass can learn exactly one link:
/// `x` from the state's own start, then `V`, then `fV`, then `m`. The
/// mass comes out at the same two thousand either way, and that is the
/// point - the answer is a property of the model, while the number of
/// rounds is a property of how it was written.
///
/// What this watches is the advance of the round counter, which nothing
/// asked about before: the suite reached round four, but no test
/// asserted on anything a later round had learned, so a counter that
/// stopped advancing cost nothing anybody could see.
#[test]
fn a_chain_written_backwards_is_read_over_several_rounds() {
    let model = parse_model(
        "model M parameter Real A = 2; parameter Real d = 1000; \
         Real s(start = 1.5); Real x; Real V; Real fV; Real m; \
         equation m = fV * d; fV = V; V = A * x; x = s - 0.5; \
         der(m) = 0; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let index = compiled.states.iter().position(|had| had == "m").unwrap();
    let m = compiled.initial[index];
    assert!((m - 2000.0).abs() < 1e-9, "m = {m}");
}

/// A discrete's definition may contradict the start its declaration
/// wrote, and whatever was read before the definition could be asked
/// was read from the value the declaration gave. Here `m = f * phase`
/// is readable in the first round, where `phase` still stands at the 1
/// it was declared with, and the definition `phase = if f > 15 then 2
/// else 1` becomes readable only in the second, once `f` has a value.
/// So the reading starts over from the declarations with the
/// definition's word in place of the start it overruled, and `m`
/// begins at 40 rather than at the 20 a single pass leaves it at
/// (`OXPROBE_READ_START=f,m` prints both passes).
#[test]
fn a_definition_that_overrules_a_start_sends_the_reading_round_again() {
    let model = parse_model(
        "model M Integer phase(start = 1); Real c(start = 2.0); Real f; Real m; \
         equation f = 10 * c; m = f * phase; phase = if f > 15 then 2 else 1; \
         der(m) = 0; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let index = compiled.states.iter().position(|had| had == "m").unwrap();
    let m = compiled.initial[index];
    assert!((m - 40.0).abs() < 1e-9, "m = {m}");
}

/// A name written twice in the equation that gives its start is still
/// one unknown. `f + f = c` mentions nothing the model has not valued
/// except `f`, and it mentions it twice; counted as two, the equation
/// is thrown out as though it held two unknowns, `f` keeps the zero a
/// silence means, and the mass read from it keeps one too. Read as
/// one, the equation says what `f` is and the mass follows.
#[test]
fn a_name_written_twice_in_one_equation_is_still_one_unknown() {
    let model = parse_model(
        "model M Real c(start = 7.0); Real f; Real m; \
         equation f + f = c; m = f * 2; der(m) = 0; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let index = compiled.states.iter().position(|had| had == "m").unwrap();
    let m = compiled.initial[index];
    assert!((m - 7.0).abs() < 1e-9, "m = {m}");
}

/// The reach that reads a silent state's start walks a chain of silent
/// names, and by default it will not step through an equation holding
/// a call: that step is where a library's pipes got into an initial
/// residual costing minutes and refused all the same. Here
/// `fV = V * 2 + sqrt(4)` is the step, so `V` stays outside the reach,
/// nothing reads it, and the mass keeps the zero a silence means.
/// Asked for the whole chain, the same model crosses the call and
/// reads `V = 36`, `fV = 74` and the mass at 74000. The zero is the
/// boundary rather than an answer, and this is the key that moves it.
#[test]
fn the_chain_steps_through_a_call_only_when_it_is_asked_to() {
    let model = parse_model(
        "model M parameter Real d = 1000; Real p(start = 4.0); \
         Real V; Real fV; Real m; \
         equation V = p * 9; fV = V * 2 + sqrt(4); m = fV * d; \
         der(m) = 0; end M;",
    )
    .unwrap();
    let mass = |asked: bool| {
        SILENT_CHAIN_HERE.with(|on| on.set(asked));
        let compiled = compile(&model);
        SILENT_CHAIN_HERE.with(|on| on.set(false));
        let compiled = compiled.unwrap();
        let index = compiled.states.iter().position(|had| had == "m").unwrap();
        compiled.initial[index]
    };
    let kept = mass(false);
    assert_eq!(
        kept, 0.0,
        "the reach is not supposed to step through the call"
    );
    let crossed = mass(true);
    assert!((crossed - 74000.0).abs() < 1e-9, "m = {crossed}");
}

/// The chain starts from the states nothing speaks for, and from
/// nowhere else. A state with a start of its own is not a place to
/// start walking from: its start is already what the model said, and
/// the names around it are reached only if some silent state's own
/// chain reaches them. Here `h` starts at 5 and `z = h + w * d` stands
/// beside the chain without being part of it, so `w` is outside the
/// reach and the mass stays at the zero a silence means. Widen the
/// frontier - by starting from a state that has a start, by calling
/// every continuous name silent, or by letting a name already seen
/// back in - and `w` is read, which is how this model tells the three
/// apart. Asked for the whole chain the call is crossed and the mass
/// reads 128000.
#[test]
fn the_chain_starts_only_from_the_states_nothing_speaks_for() {
    let model = parse_model(
        "model M parameter Real d = 1000; Real c(start = 7.0); Real h(start = 5.0); \
         Real w; Real z; Real fV; Real m; \
         equation der(h) = 0; der(m) = 0; m = fV * d; fV = w * 2 + sqrt(4); \
         w = c * 9; z = h + w * d; end M;",
    )
    .unwrap();
    let mass = |asked: bool| {
        SILENT_CHAIN_HERE.with(|on| on.set(asked));
        let compiled = compile(&model);
        SILENT_CHAIN_HERE.with(|on| on.set(false));
        let compiled = compiled.unwrap();
        let index = compiled.states.iter().position(|had| had == "m").unwrap();
        compiled.initial[index]
    };
    let kept = mass(false);
    assert_eq!(kept, 0.0, "the reach is not supposed to start from `h`");
    let crossed = mass(true);
    assert!((crossed - 128000.0).abs() < 1e-9, "m = {crossed}");
}

/// Once a still name has been folded into the parameters, an equation
/// left with nothing but parameters in it is an identity: it is
/// checked and dropped. An equation naming `time` is not that, however
/// few names it has - it holds at the instant the check is made and
/// says nothing about the next one - so it stays an equation, and a
/// model that wrote one has an equation too many and is refused by
/// name rather than quietly run without it. The refusal is owed from
/// either side, `time` on the left and `time` on the right being the
/// same statement written twice.
#[test]
fn an_equation_naming_time_is_not_an_identity_to_be_dropped() {
    for body in ["time = p", "p = time"] {
        let model = parse_model(&format!(
            "model T parameter Real p = 0; Real v; Real x(start = 1); \
             equation v = p + 6; der(v) = 0; der(x) = -x + v; {body}; end T;"
        ))
        .unwrap();
        let refusal = compile(&model).unwrap_err().to_string();
        assert!(refusal.contains("unbalanced"), "{body}: {refusal}");
        assert!(refusal.contains(body), "{body}: {refusal}");
    }
}

/// An identity is held to a tolerance of its own size, with a floor
/// under it. Two parameters a thousandth apart at a thousand million
/// are the same number as far as anything the run will do with them,
/// and two that differ by a millionth of a millionth are the same
/// number however small they are. A tolerance read as the size alone
/// refuses the second, and one read as the floor alone refuses the
/// first. What is not forgiven is a difference that is neither: the
/// model is refused and the refusal quotes the equation.
#[test]
fn an_identity_is_held_to_a_tolerance_of_its_own_size_with_a_floor() {
    let model = |a: &str, b: &str| {
        parse_model(&format!(
            "model T parameter Real a = {a}; parameter Real b = {b}; \
             Real v; Real x(start = 1); \
             equation v = 6; der(v) = 0; der(x) = -x + v; a = b; end T;"
        ))
        .unwrap()
    };
    for (a, b) in [("1e9", "1e9 + 0.001"), ("0", "1e-12")] {
        let compiled = compile(&model(a, b))
            .unwrap_or_else(|refused| panic!("{a} = {b} was refused: {refused}"));
        let index = compiled.states.iter().position(|had| had == "x").unwrap();
        assert!(
            (compiled.initial[index] - 1.0).abs() < 1e-9,
            "x = {}",
            compiled.initial[index]
        );
    }
    let refusal = compile(&model("0", "1")).unwrap_err().to_string();
    assert!(refusal.contains("does not hold"), "{refusal}");
    assert!(refusal.contains("a = b"), "{refusal}");
}

/// `fixed = true` on a discrete says what the variable was before the
/// first event, which is a different statement from a guess at a value
/// the equations settle - so its definition does not overrule it while
/// starts are being read, and the reading is not sent round a second
/// time on its account. The same model written twice, one attribute
/// apart, says it: pinned, the mass is read from the declared 1 and
/// comes out at 20; unpinned, the definition's 2 replaces the 1 and
/// the second pass reads 40.
#[test]
fn a_pinned_discrete_is_not_overruled_by_its_own_definition() {
    let mass = |pin: &str| {
        let model = parse_model(&format!(
            "model M Integer phase(start = 1{pin}); Real c(start = 2.0); Real f; Real m; \
             equation f = 10 * c; m = f * phase; phase = if f > 5 then 2 else 1; \
             der(m) = 0; end M;"
        ))
        .unwrap();
        let compiled = compile(&model).unwrap();
        let index = compiled.states.iter().position(|had| had == "m").unwrap();
        compiled.initial[index]
    };
    let pinned = mass(", fixed = true");
    assert!((pinned - 20.0).abs() < 1e-9, "pinned m = {pinned}");
    let loose = mass("");
    assert!((loose - 40.0).abs() < 1e-9, "unpinned m = {loose}");
}

/// An equation that already stands its unknown alone on one side
/// needs no slope taken. Asked through the linear solve it is refused,
/// because taking a slope means differentiating a body nothing has a
/// rule for - and the refusal is about the body rather than about the
/// unknown, which stands by itself and linearly by inspection. This is
/// the shape a water tank is built out of, a mass on a density read
/// from a table; here a walked body answers with three numbers and the
/// second of them is the mass. Without the reading the mass begins at
/// the zero a silence means, and the block over `c` has no step to
/// take from there - so the model stops running rather than coming out
/// wrong, which is how this was found.
#[test]
fn a_start_is_read_where_the_unknown_stands_alone_beside_a_call() {
    let model = parse_model(
        "model M function three input Real x; output Real[3] y; protected Real t; \
         algorithm t := x; y := {0, 0, 0}; \
         while t > 1 loop t := t / 2; y := {y[1] + 1, y[2] + 2, y[3] + 3}; end while; \
         end three; \
         Real c(start = 16.0); Real m; \
         equation m = three(c)[2]; der(m) = 0; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let index = compiled.states.iter().position(|had| had == "m").unwrap();
    let m = compiled.initial[index];
    assert!((m - 8.0).abs() < 1e-9, "m = {m}");
}

/// A start written on a type is not the model speaking, so it is held
/// out of what is stated and put back only where the equations have
/// said all they can. Put back over a name they already read, it is a
/// wrong answer wearing the clothes of a start. The density here is
/// read as 5 from `d = c + 3` while its type says 1, and the mass
/// waits on that density and on a temperature nothing but the type
/// speaks for - so the mass is read a round after the density, which
/// is the only place the two readings can differ. Written over, the
/// mass begins at 12 rather than 52 and the block it stands in settles
/// somewhere else entirely, at `d = 1` and `c = -2`.
#[test]
fn a_type_start_is_not_written_over_a_value_the_equations_read() {
    let model = parse_model(
        "model M type Density = Real(start = 1.0); type Temp = Real(start = 2.0); \
         parameter Real V = 10; Real c(start = 2.0); Density d; Temp T; Real m; \
         equation d = c + 3.0; T * T = 4.0; m = V * d + T; der(m) = 0; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let index = compiled.states.iter().position(|had| had == "m").unwrap();
    let m = compiled.initial[index];
    assert!((m - 52.0).abs() < 1e-9, "m = {m}");
}

/// A name index reduction demotes no longer integrates from its own
/// start - it is solved from the constraints - so a `fixed = true` on
/// it is an initial condition the constraints have to agree with, and
/// the compiler says so when they do not. The pin is lifted from a
/// discrete-valued name, whose declared start speaks for `pre(v)`
/// rather than for `v`, and that exemption is the whole of what is
/// held here: it must answer for the name being asked about and for no
/// other. Asked about any name other than its own, it lifts the pin
/// from every continuous name in a model that holds one discrete, and
/// what comes back is not a refusal but `x` at 4 under a declaration
/// fixing it at 2.
#[test]
fn the_pin_on_a_demoted_name_is_lifted_only_for_that_name() {
    let refusal = |held: &str, says: &str| {
        let model = parse_model(&format!(
            "model M Real x(start = 2.0, fixed = true); Real y(start = 1.0, fixed = true); \
             Real v; {held} \
             equation der(y) = v; der(x) = -3; x + y = 5; {says} end M;"
        ))
        .unwrap();
        compile(&model).unwrap_err().to_string()
    };
    // Whether the model holds a discrete at all is nothing to do with
    // the pin on `x`, so both shapes owe the same refusal.
    for (held, says) in [("Boolean b;", "b = y > 100;"), ("", "")] {
        let refusal = refusal(held, says);
        assert!(
            refusal.contains("`x`")
                && refusal.contains("fixed at 2")
                && refusal.contains("require 4"),
            "with {held:?}: {refusal}"
        );
    }
}

/// The reading stops when a round has learned nothing, and a round
/// that read a discrete has learned something even where it read no
/// start. Here the two discretes are written backwards, so the first
/// round reads only the one that stands on nothing, and the density
/// the chain wants waits on the other. Counted as a round that learned
/// nothing, the reading goes straight to the round where starts
/// written on types come back, the density is handed its type's 1
/// before the equations are asked again, and the mass begins at 10
/// instead of 50 - the equations' own answer lost to a declaration
/// that was never meant to speak for it.
#[test]
fn a_round_that_read_a_discrete_has_not_read_nothing() {
    let model = parse_model(
        "model M type Dens = Real(start = 1.0); parameter Real V = 10; \
         Boolean b1; Boolean b2; Real c(start = 0.0); Dens d; Real m; \
         equation b2 = b1 and V > 5; b1 = V > 5; \
         d = c + (if b2 then 5.0 else 7.0); m = V * d; der(m) = 0; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let index = compiled.states.iter().position(|had| had == "m").unwrap();
    let m = compiled.initial[index];
    assert!((m - 50.0).abs() < 1e-9, "m = {m}");
}

/// A name held equal to parameters does not move, and folding it to a
/// number before the matching sees it is what keeps index reduction
/// from weighing a candidate that was never going anywhere. A name an
/// undecided `if` writes is still only for the mode being compiled,
/// though: the other mode writes it something else, and a name folded
/// here would be an unknown there - a table that changes columns
/// mid-run. So such a name is put back among the unknowns while its
/// still neighbour, which no branch writes, folds as before. Both
/// halves are here, and the value of `s` is the same either way, so
/// what the fold is for is visible in the unknowns and nowhere else.
#[test]
fn a_name_an_undecided_branch_writes_is_no_longer_still() {
    let model = parse_model(
        "model M parameter Real p = 3; Real s(start = 1); Real x; Real y; \
         equation y = p; der(s) = -s + der(y) + x; \
         if s > 0 then x = 7; else x = 8; end if; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let unknown = |name: &str| compiled.algebraics.iter().any(|had| had == name);
    assert!(unknown("x"), "algebraics: {:?}", compiled.algebraics);
    assert!(!unknown("y"), "algebraics: {:?}", compiled.algebraics);
}

/// Every relation on `time` becomes a clock of the compiler's own, and
/// index reduction weighs the definitions it reads through those
/// clocks. A clock stands ahead of the point being compiled for by
/// construction, so before its threshold it holds what the run's table
/// starts it at - false for one that turns true. Read the other way,
/// the constraint here reads as the one on `y` rather than the one on
/// `x`, the wrong name is taken out of the running as a state, and
/// what comes back is a block whose equations do not mention the
/// unknown left in it.
#[test]
fn a_clock_index_reduction_reads_stands_before_its_threshold() {
    let model = parse_model(
        "model M Real x(start = 1); Real y(start = 2); Real v; \
         equation der(x) = v; der(y) = -v; \
         (if time > 1 then 0 else 1) * x + (if time > 1 then 1 else 0) * y = 3; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    assert!(
        compiled.algebraics.iter().any(|had| had == "x"),
        "algebraics: {:?}",
        compiled.algebraics
    );
    let index = compiled.states.iter().position(|had| had == "y").unwrap();
    let y = compiled.initial[index];
    assert!((y - 2.0).abs() < 1e-9, "y = {y}");
}

/// An equality between the same field of two nodes of the
/// overconstrained graph is folded to one name before index reduction.
/// Left standing, every alias of one reference angle is a candidate
/// state of its own, and a sensor in series with a machine spent five
/// reductions on its plugs' angles while the rotor's angles were left
/// with no rows. The name folded away is still a variable the model
/// declared, so it keeps its column reading the other's slot - which
/// is why the fold is invisible in the output and has to be read off
/// the unknowns the plan was built from.
#[test]
fn an_equality_between_two_graph_nodes_is_folded_to_one_name() {
    let model = parse_model(
        "model M connector Node Real R; end Node; connector Other Real Q; end Other; \
         model Part Node n; end Part; model Side Other m; end Side; \
         Part b1; Part b2; Part b3; Side c; Real s(start = 1); \
         equation Connections.root(b1.n); Connections.branch(b1.n, b2.n); \
         b1.n.R = b2.n.R; b2.n.R = b3.n.R; b1.n.R = c.m.Q; b1.n.R = 3; \
         der(s) = -s + b1.n.R; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let unknown = |name: &str| compiled.algebraics.iter().any(|had| had == name);
    let plan = || format!("algebraics: {:?}", compiled.algebraics);
    // `b3` is a node of the graph only because an equality of the same
    // field made it one, and the three angles come down to its name.
    assert!(unknown("b3.n.R"), "{}", plan());
    assert!(!unknown("b1.n.R"), "{}", plan());
    assert!(!unknown("b2.n.R"), "{}", plan());
    // `c` holds a field of another name, so no equality makes it a node
    // and its own unknown stands.
    assert!(unknown("c.m.Q"), "{}", plan());
    // And every name folded away still has a column of its own, reading
    // the slot of the name it was folded into. Which name that is has to
    // be said outright: a fold that picked the other end would leave the
    // same four columns and the same two unknowns, and only the slots
    // behind the columns tell the two apart.
    let slot = |name: &str| {
        compiled
            .output_algebraics
            .iter()
            .find(|(had, _)| had == name)
            .map(|&(_, slot)| slot)
    };
    let columns = || format!("columns: {:?}", compiled.output_algebraics);
    assert!(slot("b3.n.R").is_some(), "{}", columns());
    assert_eq!(slot("b1.n.R"), slot("b3.n.R"), "{}", columns());
    assert_eq!(slot("b2.n.R"), slot("b3.n.R"), "{}", columns());
    assert_ne!(slot("c.m.Q"), slot("b3.n.R"), "{}", columns());
}

/// Where `x = y` stands bare between two continuous names and only `x`
/// has its derivative stated by an equation of its own, `der(y)` is
/// written as `der(x)`, so that a frame bolted to a body does not become
/// a second state of the body's own position. The answer is the same
/// either way - the two names are equal - and what moves is which of them
/// the run carries, so that is what is read.
///
/// Two things about this test are not the obvious thing. The phase is
/// behind `OXIDELICA_DER_ALIAS_REP`, which is read through a cache held
/// per thread, so setting the variable and compiling again on this thread
/// would read back whatever this thread cached the first time; the half
/// that wants it set is therefore compiled on a thread of its own, where
/// the cache is cold. And the phase had no test at all until this one:
/// the sweep of probe models gave byte-identical output with the switch
/// off and on, which is how it was noticed that nothing reached it.
#[test]
fn der_of_an_alias_is_written_as_der_of_the_one_name() {
    const SOURCE: &str = "model M Real x(start = 1); Real y; Real z; \
                          equation x = y; der(x) = -x; z = der(y) + 1; end M;";
    fn read() -> (Vec<String>, Vec<f64>) {
        let model = parse_model(SOURCE).unwrap();
        let compiled = compile(&model).unwrap();
        (compiled.states.clone(), compiled.initial.clone())
    }
    let (standing, standing_start) = read();
    std::env::set_var("OXIDELICA_DER_ALIAS_REP", "1");
    let (replaced, replaced_start) = std::thread::spawn(read).join().unwrap();
    std::env::remove_var("OXIDELICA_DER_ALIAS_REP");

    assert!(
        standing.iter().any(|had| had == "y"),
        "states: {standing:?}"
    );
    assert!(
        !standing.iter().any(|had| had == "x"),
        "states: {standing:?}"
    );
    assert!(
        replaced.iter().any(|had| had == "x"),
        "states: {replaced:?}"
    );
    assert!(
        !replaced.iter().any(|had| had == "y"),
        "states: {replaced:?}"
    );

    // And the number the run begins at is the same one either way, which
    // is what says the phase chose a different name and not a different
    // answer.
    for (states, start) in [(&standing, &standing_start), (&replaced, &replaced_start)] {
        let at = start[states
            .iter()
            .position(|had| had == "x" || had == "y")
            .unwrap()];
        assert!((at - 1.0).abs() < 1e-9, "states {states:?} begin at {at}");
    }
}

/// A node of the overconstrained graph is a record the connections
/// treat as one, and the connector holding it is a frame. A frame
/// every member of which is still - its position and its orientation
/// both held equal to parameters - is still as a whole, and its
/// members become numbers before the matching sees them; a frame only
/// partly still is left alone, because half a frame folded hands index
/// reduction half a fact about where the frame is. Both halves are
/// here: `b1`'s frame is named under `der` member by member and keeps
/// none of its members as unknowns, while `b2`'s, reachable only
/// through the graph and not through any equation, keeps all of them.
#[test]
fn a_frame_whose_members_are_all_still_folds_as_one() {
    let model = parse_model(
        "model M connector Frame Real r_0[3]; Real R; flow Real fo[3]; end Frame; \
         model Part Frame frame_a; parameter Real p = 2; \
         equation frame_a.r_0 = {p, p, p}; frame_a.R = p; end Part; \
         Part b1; Part b2; Real s(start = 1); \
         equation Connections.root(b1.frame_a.R); \
         Connections.branch(b1.frame_a.R, b2.frame_a.R); \
         der(s) = -s + der(b1.frame_a.r_0[1]) + der(b1.frame_a.r_0[2]) \
                  + der(b1.frame_a.r_0[3]) + der(b1.frame_a.R) + b1.frame_a.R; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let unknown = |name: &str| compiled.algebraics.iter().any(|had| had == name);
    for member in [
        "b1.frame_a.R",
        "b1.frame_a.r_0[1]",
        "b1.frame_a.r_0[2]",
        "b1.frame_a.r_0[3]",
    ] {
        assert!(
            !unknown(member),
            "{member} stayed an unknown, among {:?}",
            compiled.algebraics
        );
    }
    for member in ["b2.frame_a.R", "b2.frame_a.r_0[1]"] {
        assert!(
            unknown(member),
            "{member} was folded, among {:?}",
            compiled.algebraics
        );
    }
    let index = compiled.states.iter().position(|had| had == "s").unwrap();
    let s = compiled.initial[index];
    assert!((s - 1.0).abs() < 1e-9, "s = {s}");
}

/// The other half of the same rule. Here one member of each frame -
/// the third component of the position - is held to a state rather
/// than to a parameter, so the frames are still in part and still as a
/// whole in neither. Everything that folded on its own is unfolded
/// again, and every member stays an unknown: half a frame folded hands
/// index reduction half a fact about where the frame is, which is
/// worse than none.
#[test]
fn a_frame_still_only_in_part_is_not_folded_at_all() {
    let model = parse_model(
        "model M connector Frame Real r_0[3]; Real R; flow Real fo[3]; end Frame; \
         model Part Frame frame_a; parameter Real p = 2; Real w; \
         equation frame_a.r_0 = {p, p, w}; frame_a.R = p; end Part; \
         Part b1; Part b2; Real s(start = 1); \
         equation Connections.root(b1.frame_a.R); \
         Connections.branch(b1.frame_a.R, b2.frame_a.R); \
         b1.w = s; b2.w = s; \
         der(s) = -s + der(b1.frame_a.r_0[1]) + der(b1.frame_a.r_0[2]) \
                  + der(b1.frame_a.R) + b1.frame_a.R; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let unknown = |name: &str| compiled.algebraics.iter().any(|had| had == name);
    for member in [
        "b1.frame_a.R",
        "b1.frame_a.r_0[1]",
        "b1.frame_a.r_0[2]",
        "b1.frame_a.r_0[3]",
    ] {
        assert!(
            unknown(member),
            "{member} was folded out of a frame that is still only in part, among {:?}",
            compiled.algebraics
        );
    }
}

/// An ideal switch closed by a step at t = 0 and singular open, with no
/// conductance: the check before the first event reads `on` at its
/// template, false, and the open mode has no step for `s`. Asked again
/// where the refusal left the values, `on` is true and the closed mode
/// is regular, as the run's first event finds it. The old order, kept
/// behind `OXIDELICA_NO_START_SWITCH_REASK`, refuses the same model.
#[test]
fn a_switch_closed_at_the_start_is_checked_closed() {
    let source = "model S Boolean on; Real s(start = 0); Real v; Real i; \
         equation on = time >= 0; i = 1; \
         v = s * (if on then 0 else 1); i = s * (if on then 1 else 0); end S;";
    let model = parse_model(source).unwrap();
    std::env::set_var("OXIDELICA_NO_START_SWITCH_REASK", "1");
    let old = crate::compile(&model);
    std::env::remove_var("OXIDELICA_NO_START_SWITCH_REASK");
    let Err(refusal) = old else {
        panic!("the old order refuses")
    };
    let refusal = refusal.to_string();
    assert!(refusal.contains("do not mention"), "{refusal}");
    assert!(crate::compile(&model).is_ok());
}

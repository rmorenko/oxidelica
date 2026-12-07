//! Systems solved rather than evaluated: linear blocks, algebraic loops, and what a singular one says.

use super::shared::*;
use oxidelica_parser::parse_model;
use oxidelica_sim::{compile, compile_with_state_swap, lower_the_ceiling_here, SolverMethod};

#[test]
fn algebraic_chain_is_ordered() {
    // y depends on x, x on the state; declaration order is reversed.
    let result = run("model A Real s(start = 1.0); Real y; Real x; \
         equation der(s) = -s; y = 2*x; x = s + 1; \
         annotation(experiment(StopTime=1.0, Interval=0.01)); end A;");
    let first = &result.rows[0];
    // Columns: time, s, x, y (algebraics in evaluation order).
    assert_eq!(result.columns, vec!["time", "s", "x", "y"]);
    assert!((first[2] - 2.0).abs() < 1e-12); // x = s+1 = 2
    assert!((first[3] - 4.0).abs() < 1e-12); // y = 2x = 4
}

#[test]
fn solves_implicit_linear_system() {
    // x + y = 2 and x - y = 0 are not assignments - the matcher
    // pairs them with x and y and Newton solves the block.
    let result = run("model I Real x; Real y; equation x + y = 2; x - y = 0; \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end I;");
    let x_idx = result.columns.iter().position(|c| c == "x").unwrap();
    let y_idx = result.columns.iter().position(|c| c == "y").unwrap();
    assert!((result.rows[0][x_idx] - 1.0).abs() < 1e-9);
    assert!((result.rows[0][y_idx] - 1.0).abs() < 1e-9);
}

#[test]
fn degenerate_algebraic_cycle_is_rejected_at_compile_time() {
    // x = y + 1 and y = x - 1 are the same equation twice: the loop
    // is structurally sound but has a whole family of solutions, so
    // the regularity check rejects it before any stepping happens.
    let model =
        parse_model("model C Real x; Real y; equation x = y + 1; y = x - 1; end C;").unwrap();
    let error = compile(&model).unwrap_err();
    assert!(error.0.contains("underdetermined"), "{}", error.0);
}

#[test]
fn a_block_accepted_on_the_arithmetic_floor_is_still_asked_whether_it_is_determined() {
    // Two equations that tell `x` from `y` only by a millionth, each
    // carried beside 1e7 so that the residual cannot go under the
    // rounding of the sum. The iteration stops on the arithmetic
    // floor, and before the floor was held to the check a converged
    // block is held to, it handed on x = 1.00058 where the answer is
    // 1 - a wrong number in place of a refusal.
    let source = "model T parameter Real B = 1e7; parameter Real e = 1e-6; \
         Real x(start = 0.3); Real y(start = 0.4); \
         equation (B + x + y) - B = 2; (B + x + (1 + e)*y) - B = 2 + e; \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end T;";
    let model = parse_model(source).unwrap();
    let outcome = compile(&model).and_then(|compiled| compiled.simulate());
    match outcome {
        Err(error) => assert!(error.0.contains("underdetermined"), "{}", error.0),
        Ok(result) => {
            let x = result.columns.iter().position(|c| c == "x").unwrap();
            assert!(
                (result.rows[0][x] - 1.0).abs() < 1e-6,
                "x = {} handed on from the floor",
                result.rows[0][x]
            );
        }
    }
}

#[test]
fn a_block_accepted_on_the_floor_outside_a_validated_solve_is_asked_too() {
    // The same millionth as above, but only once the run is under way:
    // `c` starts far from one and decays towards `1 + 1e-6`, so the
    // validated solve at the start sees a determined block, and the
    // floor is met later, at a step where nothing validates. Taken on
    // the floor's word there, `y` wandered between 0.9992 and 1.0011
    // and ended at 1.00066 where the answer is exactly 1.
    let source = "model D parameter Real B = 1e7; \
         Real c = 1 + 1e-6 + exp(-100*time); Real x(start = 1); Real y(start = 1); \
         equation (B + x + y) - B = 2 + time; (B + x + c*y) - B = 1 + time + c; \
         annotation(experiment(StopTime = 1, Interval = 0.1)); end D;";
    let model = parse_model(source).unwrap();
    let outcome = compile(&model).and_then(|compiled| compiled.simulate());
    match outcome {
        Err(error) => {
            assert!(error.0.contains("underdetermined"), "{}", error.0);
            assert!(error.0.contains("in `D` at t = "), "{}", error.0);
        }
        Ok(result) => {
            let y = result.columns.iter().position(|c| c == "y").unwrap();
            for row in &result.rows {
                assert!(
                    (row[y] - 1.0).abs() < 1e-6,
                    "y = {} at t = {} handed on from the floor",
                    row[y],
                    row[0]
                );
            }
        }
    }
}

#[test]
fn an_inner_assignment_does_not_divide_by_a_sine_folded_to_zero() {
    // A rotation by an angle the parameters fold to zero: solved for
    // `real` from the second row, the plan divides by `sin(0)`, which
    // no name in it can move, and the first residual is infinite.
    let source = "model R Real real; Real imaginary; \
         equation 1 + time = real*cos(0) - imaginary*sin(0); \
         2 + time = real*sin(0) + imaginary*cos(0); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end R;";
    let model = parse_model(source).unwrap();
    let result = compile(&model)
        .and_then(|compiled| compiled.simulate())
        .expect("a rotation by zero is the identity");
    let real = result.columns.iter().position(|c| c == "real").unwrap();
    let imaginary = result
        .columns
        .iter()
        .position(|c| c == "imaginary")
        .unwrap();
    let last = result.rows.last().unwrap();
    assert!((last[real] - 2.0).abs() < 1e-9, "real = {}", last[real]);
    assert!(
        (last[imaginary] - 3.0).abs() < 1e-9,
        "imaginary = {}",
        last[imaginary]
    );
}

#[test]
fn a_block_the_initialisation_solved_starts_where_it_was_left() {
    // The initialisation moves `x` from its start of 1e-6 to 1e6,
    // and the block `z^3 + z = 1e12*x` is solved there from the start
    // `z = 1`, which takes it to about 1e6. Then the regularity check
    // asked the block again from `z = 1`. At 1e6 the cube is so steep
    // that a difference step on one reads no slope at all, and the
    // check refused a block the initialisation had already solved.
    let source = "model W Real x(start = 1e-6); Real z(start = 1); \
         initial equation x = 1e6; \
         equation der(x) = -x; z^3 + z = 1e12 * x; \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end W;";
    let model = parse_model(source).unwrap();
    let result = compile(&model)
        .and_then(|compiled| compiled.simulate())
        .expect("the block was solved once and is regular where it was solved");
    let x = result.columns.iter().position(|c| c == "x").unwrap();
    let z = result.columns.iter().position(|c| c == "z").unwrap();
    let last = result.rows.last().unwrap();
    let (x, z) = (last[x], last[z]);
    assert!(
        (z * z * z + z - 1e12 * x).abs() <= 1e-9 * 1e12 * x,
        "z = {z} does not solve the block at x = {x}"
    );
    assert!((x - 1e6 * (-1.0f64).exp()).abs() < 1e-3 * x, "x = {x}");
}

#[test]
fn solves_linear_algebraic_loop() {
    // x = y/2 + 1, y = x/2 + 1  ->  x = y = 2.
    let result = run(
        "model L Real x; Real y; equation x = y / 2 + 1; y = x / 2 + 1; \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end L;",
    );
    let x_idx = result.columns.iter().position(|c| c == "x").unwrap();
    let y_idx = result.columns.iter().position(|c| c == "y").unwrap();
    assert!((result.rows[0][x_idx] - 2.0).abs() < 1e-9);
    assert!((result.rows[0][y_idx] - 2.0).abs() < 1e-9);
}

#[test]
fn solves_nonlinear_self_reference() {
    // x = cos(x): the Dottie number 0.739085...
    let result = run("model D Real x(start = 1); equation x = cos(x); \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end D;");
    assert!(
        (result.rows[0][1] - 0.739_085_133_2).abs() < 1e-8,
        "{}",
        result.rows[0][1]
    );
}

#[test]
fn algebraic_loop_follows_a_state() {
    // The loop depends on a state: x = y/2 + s, y = x/2, so
    // x = (2/3) s ... wait: x = y/2 + s and y = x/2 -> x = x/4 + s
    // -> x = (4/3) s, y = (2/3) s.
    let result = run("model F Real s(start = 3.0); Real x; Real y; equation \
         der(s) = 0; x = y / 2 + s; y = x / 2; \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end F;");
    let x_idx = result.columns.iter().position(|c| c == "x").unwrap();
    let y_idx = result.columns.iter().position(|c| c == "y").unwrap();
    assert!(
        (result.rows[0][x_idx] - 4.0).abs() < 1e-9,
        "{}",
        result.rows[0][x_idx]
    );
    assert!(
        (result.rows[0][y_idx] - 2.0).abs() < 1e-9,
        "{}",
        result.rows[0][y_idx]
    );
}

#[test]
fn singularity_reports_step_underflow() {
    // x' = -1/x reaches x = 0 at t = 0.5: a genuine singularity.
    let model = parse_model(
        "model S Real x(start = 1.0); equation der(x) = -1/x; \
         annotation(experiment(StopTime=1.0, Interval=0.01)); end S;",
    )
    .unwrap();
    let error = compile(&model).unwrap().simulate().unwrap_err();
    assert!(
        error.0.contains("step size underflow") || error.0.contains("budget"),
        "{}",
        error.0
    );
}

#[test]
fn truly_singular_system_is_still_rejected() {
    // Two equations for `a`, none for `b`; differentiation cannot
    // help because b never appears.
    let error = compile_err("model M Real a; Real b; equation a = 1; a = 2; end M;");
    assert!(
        error.contains("structurally singular") && error.contains("constrains no state"),
        "{error}"
    );
}

#[test]
fn tearing_shrinks_the_newton_system() {
    // A two-variable algebraic loop: one variable is torn, the other
    // follows from an explicit assignment.
    let model =
        parse_model("model L Real x; Real y; equation x = y / 2 + 1; y = x / 2 + 1; end L;")
            .unwrap();
    let compiled = compile(&model).unwrap();
    let plan = compiled.plan_summary();
    let block = plan
        .iter()
        .find(|line| line.contains("implicit block of 2"))
        .expect("a two-variable block");
    assert!(block.contains("iterating on 1"), "{block}");
    // And it still gets the right answer: x = y = 2.
    let result = compiled.simulate().unwrap();
    assert!((result.rows[0][1] - 2.0).abs() < 1e-9);
    assert!((result.rows[0][2] - 2.0).abs() < 1e-9);
}

#[test]
fn a_product_equation_is_matched_where_it_multiplies() {
    // The inverter's shape. `a = b * c` may be given to `a`, which
    // multiplies, or to `b`, which divides by `c` - and `c` is zero at
    // the start, so the second reading hands Newton a NaN residual
    // before it has taken a step. The equation mentions both, and the
    // matching used to take whichever came first.
    let result = run("model P Real c; Real a; Real b; \
         equation c = time; a = b * c; b = 1 - a; \
         annotation(experiment(StopTime=0.2, Interval=0.1)); end P;");
    let value = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    // a = c/(1 + c) at c = 0.2, and b = 1 - a.
    assert!((value("a") - 0.2 / 1.2).abs() < 1e-9, "a = {}", value("a"));
    assert!((value("b") - 1.0 / 1.2).abs() < 1e-9, "b = {}", value("b"));
}

#[test]
fn a_slope_worth_exactly_zero_is_not_the_cheap_pairing() {
    // The air gap's shape, in eleven lines. A mutual inductance matrix
    // whose off-diagonal a library sets to zero says the two windings
    // do not couple, so `psi2 = L12*i1 + L11*i2` determines `i2` and
    // says nothing whatever about `i1`. The matching ranked a slope
    // naming no other unknown as the cheapest pairing without asking
    // what that slope is worth, so this equation was handed `i1`, and
    // what solving it for `i1` needs is a division by `L12`.
    //
    // Judged with the parameter table in view the slope is the number
    // zero, which is the equation declining to mention the name at
    // all - the dearest pairing there is, and the matching then falls
    // on the one that exists. The check is the answer and not the
    // running: `i1 = sin(time)` is given, so `psi1 = L11*i1` exactly.
    let result = run("model Z parameter Real L11 = 2; parameter Real L12 = 0; \
         Real psi1(start = 1); Real psi2(start = 0); Real i1; Real i2; Real u; \
         equation psi1 = L11 * i1 + L12 * i2; psi2 = L12 * i1 + L11 * i2; \
         der(psi1) = u - i1; der(psi2) = -i2; i1 = sin(time); \
         annotation(experiment(StopTime=0.1, Interval=0.05)); end Z;");
    let value = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    let t = 0.1_f64;
    assert!((value("i1") - t.sin()).abs() < 1e-9, "i1 = {}", value("i1"));
    // The windings do not couple, so the second flux stays where the
    // second current is: at nothing.
    assert!((value("i2")).abs() < 1e-9, "i2 = {}", value("i2"));
    assert!(
        (value("psi1") - 2.0 * t.sin()).abs() < 1e-7,
        "psi1 = {}",
        value("psi1")
    );
}

#[test]
fn a_torn_block_does_not_divide_by_its_own_unknown() {
    // The heated resistor's shape, and the reason a whole family of
    // library models would not start. The loop is `v = R*i` with `R`
    // depending on a temperature the dissipated power drives, so the
    // block holds `i`, `R` and `T` together. Solved explicitly for
    // `R` the assignment reads `R := v/i`, and `i` begins at zero
    // because nothing has told it otherwise - so the whole inner
    // chain is NaN before Newton has taken a step, and the refusal
    // names the solver rather than the plan that divided.
    //
    // Carried in the tearing set instead, the same equations have an
    // answer, and this checks the answer rather than the running:
    // every one of the loop's equations has to hold at the values
    // reported, which is what a guessed start would not give.
    let result = run(
        "model H Real i(start = 0); Real v; Real R_actual; Real T(start = 288.15); Real Q; \
         parameter Real R = 100; parameter Real alpha = 1e-3; \
         parameter Real T_ref = 293.15; parameter Real G = 50; \
         equation v = 220 * sin(6.2831853 * time); v = R_actual * i; \
         R_actual = R * (1 + alpha * (T - T_ref)); \
         Q = v * i; Q = G * (T - 293.15); \
         annotation(experiment(StopTime=0.2, Interval=0.1)); end H;",
    );
    let value = |name: &str, row: usize| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows[row][index]
    };
    for row in [0, 1, 2] {
        let (v, i, r, t, q) = (
            value("v", row),
            value("i", row),
            value("R_actual", row),
            value("T", row),
            value("Q", row),
        );
        assert!((v - r * i).abs() < 1e-6, "v = {v}, R*i = {}", r * i);
        assert!(
            (r - 100.0 * (1.0 + 1e-3 * (t - 293.15))).abs() < 1e-6,
            "R = {r}, T = {t}"
        );
        assert!((q - v * i).abs() < 1e-6, "Q = {q}, v*i = {}", v * i);
        assert!(
            (q - 50.0 * (t - 293.15)).abs() < 1e-6,
            "Q = {q}, G*dT = {}",
            50.0 * (t - 293.15)
        );
    }
}

#[test]
fn a_divisor_that_reads_one_at_the_start_stays_an_explicit_assignment() {
    // The flux tubes' shape, and the third reading of the same rule.
    // `mu_r = 1 + (mu_i - 1 + c_a*B_N)/(1 + c_b*B_N + B_N^2)` divides
    // by a sum that *mentions* `B_N`, which is a block unknown with
    // no start and therefore one that reads zero - and the sum itself
    // reads exactly one there, so the assignment is perfectly safe.
    // Refused on the mention alone, `mu_r` went into the tearing set,
    // Newton started it at zero, `G_m = mu_0*mu_r*A/l` came out zero
    // and `R_m = 1/G_m` came out infinite before the first step.
    //
    // The answer is checked and not the running: every equation of
    // the chain has to hold at the values reported, and `mu_r` has to
    // be the saturation curve's value rather than whatever a start
    // happened to leave behind.
    let result = run(
        "model FluxShape Real Phi(start = 1e-6); Real B; Real B_N; Real mu_r; Real G_m; \
         Real R_m; Real V_m; Real y(start = 0); \
         parameter Real A = 1e-4; parameter Real l = 0.1; \
         parameter Real mu_i = 1210; parameter Real c_a = 3.5; \
         parameter Real c_b = 6.0; parameter Real B_max = 1.6; \
         equation B = Phi/A; B_N = abs(B/B_max); \
         mu_r = 1 + (mu_i - 1 + c_a*B_N)/(1 + c_b*B_N + B_N^2); \
         G_m = 1.25663706212e-6*mu_r*A/l; R_m = 1/G_m; V_m = Phi*R_m; \
         V_m = 10 + 5*sin(6.2831853*time); der(y) = Phi; \
         annotation(experiment(StopTime=0.2, Interval=0.1)); end FluxShape;",
    );
    let value = |name: &str, row: usize| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows[row][index]
    };
    for row in [0, 1, 2] {
        let (phi, b, b_n, mu_r, g_m, r_m, v_m) = (
            value("Phi", row),
            value("B", row),
            value("B_N", row),
            value("mu_r", row),
            value("G_m", row),
            value("R_m", row),
            value("V_m", row),
        );
        assert!((b - phi / 1e-4).abs() < 1e-6 * b.abs().max(1.0), "B = {b}");
        assert!((b_n - (b / 1.6).abs()).abs() < 1e-9, "B_N = {b_n}");
        let curve = 1.0 + (1209.0 + 3.5 * b_n) / (1.0 + 6.0 * b_n + b_n * b_n);
        assert!(
            (mu_r - curve).abs() < 1e-6 * curve,
            "mu_r = {mu_r}, curve = {curve}"
        );
        assert!(mu_r > 0.0, "mu_r = {mu_r} is not a permeability");
        assert!(
            (g_m - 1.25663706212e-6 * mu_r * 1e-4 / 0.1).abs() < 1e-15,
            "G_m = {g_m}"
        );
        assert!(
            (r_m - 1.0 / g_m).abs() < 1e-6 * r_m.abs(),
            "R_m = {r_m}, 1/G_m = {}",
            1.0 / g_m
        );
        assert!(
            (v_m - phi * r_m).abs() < 1e-6 * v_m.abs().max(1.0),
            "V_m = {v_m}, Phi*R_m = {}",
            phi * r_m
        );
    }
    // And the permeability is a permeability throughout: on the old
    // reading `mu_r` was torn and started at zero, which made `G_m`
    // zero and `R_m` infinite before any of this could be asked.
    assert!(
        value("mu_r", 0) > 1.0 && value("mu_r", 0) < 1210.0,
        "mu_r at t = 0 is {}",
        value("mu_r", 0)
    );
}

#[test]
fn a_guarded_division_stays_an_explicit_assignment() {
    // The other half of the rule above, and the half that is worth
    // six models. The standard library writes its static inductance
    // as `if abs(i) > eps then Psi/i else L_nominal`: a division by a
    // block unknown that begins at zero, and one that cannot be
    // reached where it would fail, because the model tested the
    // divisor itself. Refused along with the unguarded ones, the
    // Newton system grows until the magnetic examples' blocks come
    // back singular - so a guarded division is left where it was.
    //
    // Checked by the answer rather than by the running: on the branch
    // the guard sends the start to, `L` is the nominal value exactly,
    // and once current flows it is the ratio the division says.
    let result = run("model G Real i(start = 0); Real L; Real v; \
         parameter Real eps = 1e-6; parameter Real L_nom = 7; \
         equation v = 2 * time; i * 3 = v; \
         L = if abs(i) > eps then v / i else L_nom; \
         annotation(experiment(StopTime=0.2, Interval=0.1)); end G;");
    let value = |name: &str, row: usize| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows[row][index]
    };
    assert!(
        (value("L", 0) - 7.0).abs() < 1e-9,
        "at the start the guard holds: L = {}",
        value("L", 0)
    );
    // `i*3 = v` makes the ratio three wherever current flows.
    assert!(
        (value("L", 2) - 3.0).abs() < 1e-7,
        "L = {}, i = {}",
        value("L", 2),
        value("i", 2)
    );
}

#[test]
fn index_reduction_reaches_states_through_algebraic_definitions() {
    // `u = 3` names no state, but `u = 2*x` ties it to one: x is
    // pinned at 1.5 and its velocity has to vanish.
    let result = run("model N Real x(start = 1.0); Real v; Real u; \
         equation der(x) = v; u = 2 * x; u = 3; \
         annotation(experiment(StopTime=1.0, Interval=0.5)); end N;");
    let value = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    assert!((value("x") - 1.5).abs() < 1e-9, "x = {}", value("x"));
    assert!(value("v").abs() < 1e-9, "v = {}", value("v"));
    assert!((value("u") - 3.0).abs() < 1e-9, "u = {}", value("u"));
}

#[test]
fn index_reduction_differentiates_min_and_max_as_the_branch_they_are() {
    // `min(a, b)` is `if a < b then a else b`, and a constraint
    // holding one of them against a moving right-hand side has to be
    // differentiated through whichever side was actually selected.
    //
    // The number is the point rather than the flattening. With x
    // positive, `max(2*x, 3*x)` is `3*x`, so `3*x = t + 1` pins the
    // velocity at a third; a derivative taken from the wrong side of
    // the branch would give a half, and one taken as though the call
    // were flat would give a model with no solution at all. The `min`
    // half is asked for the same third from the other position in
    // the argument list: `min(3*x, 4*x)` is the first argument where
    // `max(2*x, 3*x)` was the second.
    let velocity = |body: &str, start: f64| {
        let result = run(&format!(
            "model B Real x(start = {start}); Real v; \
             equation der(x) = v; {body} = time + 1; \
             annotation(experiment(StopTime = 1.0, Interval = 0.5)); end B;"
        ));
        let index = result.columns.iter().position(|c| c == "v").unwrap();
        result.rows.last().unwrap()[index]
    };
    let by_max = velocity("max(2 * x, 3 * x)", 1.0 / 3.0);
    assert!(
        (by_max - 1.0 / 3.0).abs() < 1e-7,
        "max selects 3*x, so v = 1/3, not {by_max}"
    );
    let by_min = velocity("min(3 * x, 4 * x)", 1.0 / 3.0);
    assert!(
        (by_min - 1.0 / 3.0).abs() < 1e-7,
        "min selects 3*x, so v = 1/3, not {by_min}"
    );
}

#[test]
fn index_reduction_differentiates_through_an_unsolvable_equation() {
    // The saturating inductor's shape. The current `si` is determined
    // by `Psi = 0.1*si + 1.9*Ipar*atan(si/Ipar)` and no rearrangement
    // gets it alone on a side, so a derivative through it can only come
    // from the implicit function theorem. The two components are joined
    // at both pins, which is what makes each current look defined by
    // the other and neither actually grounded.
    //
    // Written whole, voltages and ground included, because the half
    // without them passes either way: with only the currents there is
    // nothing to reduce, and a model simple enough to leave the
    // voltages out is simple enough never to reach the rule. The shape
    // the library uses is the test.
    //
    // The source sets the current to `2t`, so the voltage is
    // `dPsi/di * di/dt = (0.1 + 1.9/(1 + (i/Ipar)^2)) * 2`, and at
    // t = 1 with i = 2 and Ipar = 0.3 that is 0.283618581907... The
    // number is the point: flattening is not evidence, and a
    // derivative that is merely *taken* can be taken wrongly.
    let result = run("model Sat Real srcy, ri, rpi, rni, rpv, rnv, rv; \
         Real spi, sni, spv, snv, sv, si, Psi, gpi, gpv; \
         parameter Real Ipar = 0.3; \
         equation srcy = 2 * time; ri = srcy; \
         0 = rpi + rni; ri = rpi; rv = rpv - rnv; \
         0 = spi + sni; si = spi; sv = spv - snv; \
         Psi = 0.1 * si + 1.9 * Ipar * atan(si / Ipar); sv = der(Psi); \
         gpv = 0; rpv = gpv; snv = gpv; rpi + gpi + sni = 0; \
         rnv = spv; rni + spi = 0; \
         annotation(experiment(StopTime = 1.0, Interval = 0.5)); end Sat;");
    let value = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    assert!((value("si") - 2.0).abs() < 1e-9, "si = {}", value("si"));
    let expected = (0.1 + 1.9 / (1.0 + (2.0f64 / 0.3).powi(2))) * 2.0;
    assert!(
        (value("sv") - expected).abs() < 1e-9,
        "sv = {}, expected {expected}",
        value("sv")
    );
}

#[test]
fn every_form_of_loop_comes_out_at_the_right_numbers() {
    // A set, a stepped range, a range the body is left to work out, and
    // two indices at once - all four unrolled and run.
    let result = run("model M Real y[5]; Real a[3]; Real m[2,3]; Real total; \
         equation for i in {1, 3, 5} loop y[i] = i * 10; end for; \
         for i in {2, 4} loop y[i] = -1; end for; \
         for i loop a[i] = i * i; end for; \
         for i in 1:2, j in 1:3 loop m[i,j] = i * 10 + j; end for; \
         total = sum(a); \
         annotation(experiment(StopTime = 0, Interval = 1)); end M;");
    let index = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    for (name, expected) in [
        ("y[1]", 10.0),
        ("y[2]", -1.0),
        ("y[3]", 30.0),
        ("y[4]", -1.0),
        ("y[5]", 50.0),
        ("a[1]", 1.0),
        ("a[3]", 9.0),
        ("total", 14.0),
        ("m[1,1]", 11.0),
        ("m[1,3]", 13.0),
        ("m[2,1]", 21.0),
        ("m[2,3]", 23.0),
    ] {
        assert_eq!(last[index(name)], expected, "{name}");
    }
}

#[test]
fn a_solution_that_runs_away_is_reported_where_it_gave_up() {
    // Two ways for a run to come apart, and both must be named rather
    // than returned as numbers. `der(x) = -1/x` from x(0) = 1 reaches
    // x = 0 at t = 1/2 exactly, where the derivative is infinite;
    // `der(x) = -sqrt(x) - 1` reaches x = 0 at a t the square root
    // cannot be continued past, and the corrector is what notices.
    let singular = run_on(
        "model N Real x(start = 1, fixed = true); equation der(x) = -1 / x; \
         annotation(experiment(StopTime = 1, Interval = 0.01)); end N;",
        SolverMethod::Bdf,
    )
    .expect_err("cannot reach the stop time");
    assert!(
        singular.contains("step size underflow at t = 0.49") && singular.contains("singularity"),
        "{singular}"
    );

    let stuck = run_on(
        "model Q Real x(start = 1, fixed = true); equation der(x) = -sqrt(x) - 1; \
         annotation(experiment(StopTime = 2, Interval = 0.01)); end Q;",
        SolverMethod::Bdf,
    )
    .expect_err("cannot reach the stop time");
    assert!(
        stuck.contains("Newton iteration does not converge"),
        "{stuck}"
    );
}

#[test]
fn an_algebraic_loop_that_comes_apart_says_so() {
    let refused = |source: &str| {
        compile(&parse_model(source).unwrap())
            .expect_err("has no solution")
            .to_string()
    };

    // `1 / x = 0` has no solution, and at the start value of zero it
    // has no residual either. Nothing has diverged - Newton has not
    // taken a step, and cannot, because the equation it was handed
    // cannot be evaluated where the block begins. Saying "diverged"
    // sent the reader to the solver for a fault that is upstream of
    // it, so the refusal names the equation it could not evaluate and
    // its value instead. The equation, not the residual's number: a
    // number sends the reader counting through a block of eighteen
    // unknowns, and the text says outright what was divided by.
    assert_eq!(
        refused(
            "model D Real x; Real s(start = 0, fixed = true); \
             equation 1 / x = 0; der(s) = x; \
             annotation(experiment(StopTime = 1, Interval = 0.1)); end D;"
        ),
        "underdetermined algebraic loop [\"x\"] at t = 0: the equations do not determine a \
         unique solution; this from its zero starts moved to 1000, after its own start \
         was refused on `1 / x = 0` of algebraic loop is inf at t = 0 and it was refused \
         from 0.000001 on underdetermined algebraic loop at t = 0, from 0.001 on \
         underdetermined algebraic loop at t = 0, from 1 on underdetermined algebraic \
         loop at t = 0"
    );

    // The other way a loop fails: `x^2 * y = 1` where y is sin(t),
    // which is exactly zero at the start. The residual does not move
    // when x does, so there is no direction to step in - and that is a
    // different complaint from walking off to infinity.
    //
    // Named for what it is. A column of the Jacobian that is exactly
    // zero is not a matrix that came out ill conditioned; it is the
    // block saying it does not mention that unknown at all, and no
    // arithmetic on the matrix will find a step for it. "Singular
    // Jacobian" sent the reader to the solver, which is the one place
    // nothing was wrong, where the fault is the pairing upstream.
    assert_eq!(
        refused(
            "model S Real x; Real y; Real s(start = 0, fixed = true); \
             equation y = sin(time); x * x * y = 1; der(s) = x; \
             annotation(experiment(StopTime = 1, Interval = 0.1)); end S;"
        ),
        "the equations of algebraic loop [\"x\"] do not mention [\"x\"] at t = 0: \
         nothing in the block changes when it does, so no step determines it"
    );

    // And a column that reads dead is not thereby dead. A residual of
    // the order of 1e4 whose true coefficient on an unknown is 1e-9
    // moves by 1e-13 under the textbook step of 1e-8 - a twentieth of
    // an ulp of the number it is added to - and the subtraction gives
    // that back as an exact zero. The unknown is determined; what is
    // not determined is the difference, at that step. Asked again
    // from further away the coefficient is there, and the block
    // solves. This is what the switching loops of the library stand
    // on: an ideal diode's off conductance is exactly this ratio.
    let out = run("model T Real s(start = 0); Real y; \
         equation y = 14127.0 + 1e-9 * s; \
         y * y = (14127.0 + 2e-9) * (14127.0 + 1e-9 * s); \
         annotation(experiment(StopTime = 0.1, Interval = 0.1)); end T;");
    let y = out.rows.last().unwrap()[1];
    assert!((y - 14127.0).abs() < 1e-3, "y = {y}");

    // A block whose divisor is one of its own unknowns is not given
    // that division to do: `u = y/(y - x)` divides by a difference of
    // two unknowns that both begin at zero, so the plan carries the
    // equation in the tearing set rather than assigning through it.
    // The model still has no solution - `y = x` makes the divisor
    // identically zero, whatever the values - so the refusal stands;
    // what changed is that it names the whole block it could not
    // evaluate instead of naming an inner assignment that no longer
    // exists.
    assert_eq!(
        refused(
            "model N Real x; Real u; Real y; Real s(start = 0, fixed = true); \
             equation u = y / (y - x); y = x; u * x = 1; der(s) = x; \
             annotation(experiment(StopTime = 1, Interval = 0.1)); end N;"
        ),
        "`u = y / (y - x)` of algebraic loop [\"u\", \"x\"] is NaN at t = 0, before any \
         Newton step: the equations cannot be evaluated at the values the \
         block starts from; and every value the residual reads is a finite number"
    );
}

#[test]
fn a_not_a_number_read_by_a_block_is_followed_to_the_zero_divisor_that_made_it() {
    // The block only reads `r`; what made `r` infinite is an explicit
    // assignment before it, `r := 1/c` with `c` at zero. Three Spice3
    // inverters were refused with forty NaN equations and no cause
    // until the refusal walked back to the quotient - there,
    // `der(mn1.G.v) := mn1.icGB/mn1.cc.cGB` with a capacitance of zero.
    assert_eq!(
        refused(
            "model D Real x(start = 0, fixed = true); Real c; Real r; Real u; Real y; \
             equation der(x) = 1; c = x; r = 1 / c; u = r * y; u * u + y = 3; \
             annotation(experiment(StopTime = 1, Interval = 0.1)); end D;"
        ),
        "`u = r * y` of algebraic loop [\"y\", \"u\"] is NaN at t = 0, before any Newton \
         step: the equations cannot be evaluated at the values the block starts from; \
         it reads values that are not numbers: [\"r = inf\"], and the first of those \
         came from `r := 1 / c` divides by `c`, which is zero"
    );
}

#[test]
fn a_column_lost_to_the_size_of_a_step_is_not_a_column_the_equations_lack() {
    // `z` is written in both equations, and the block was refused as
    // not mentioning it. From `x = 0` the slope of `x^3` is nearly
    // flat, so Newton's first step walks `x` to a million, where
    // `z^3 + z` is added to a residual of 1e36 and moving `z` by a
    // whole unit changes nothing a double can hold. The column read
    // dead from near and from far, and the refusal was about the
    // point the step had reached rather than about the equations. The
    // step is now taken again, shorter, and the block converges.
    let result = run("model R Real x(start = 0); Real z(start = 0); \
         Real s(start = 0, fixed = true); \
         equation z * z * z + z = x ^ 3 + time; sin(z) + x ^ 3 + 1e-6 * x = 1; \
         der(s) = x; annotation(experiment(StopTime = 1, Interval = 0.5)); end R;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    let (x, z) = (last[at("x")], last[at("z")]);
    // Both equations hold at t = 1, which is what a right answer is.
    assert!(
        (z * z * z + z - (x.powi(3) + 1.0)).abs() < 1e-8,
        "x = {x}, z = {z}"
    );
    assert!(
        (z.sin() + x.powi(3) + 1e-6 * x - 1.0).abs() < 1e-8,
        "x = {x}, z = {z}"
    );
    assert!((x - 0.660_651_5).abs() < 1e-6, "x = {x}");
    assert!((z - 0.791_845_6).abs() < 1e-6, "z = {z}");
}

#[test]
fn a_column_flat_at_the_point_is_not_a_column_the_equations_lack_nor_an_answer() {
    // Two blocks the Jacobian cannot tell apart: in both, every entry
    // of one column is exactly zero at the values the iteration
    // starts from. Only one of them is a fact about the equations.
    //
    // `dp = m^2/2` with `dp` pinned at 2 has a slope of zero in `m`
    // at `m = 0` and nowhere else, so the tangent is simply blind
    // there and a secant over a whole unit sees the curvature. But
    // the equation is answered by `m = +-2`, and the two secants say
    // so: the one walked upward and the one walked downward do not
    // agree, so the column is not taken and the block is refused.
    // This is the price of refusing to guess - the same square that
    // makes `der(x)^2 = 4` undetermined makes this block
    // undetermined, and it costs this model its run. What the
    // refusal must not do is name the solver, because nothing is
    // wrong in the solver: it names the unknown that is answered
    // both ways.
    assert_eq!(
        refused(
            "model Q Real m(start = 0); Real dp; \
             equation dp = 0.5 * m * m; dp = 2.0 + 0.0 * time; \
             annotation(experiment(StopTime = 0.01, Interval = 0.01)); end Q;"
        ),
        "algebraic loop [\"m\"] has a solution on either side of [\"m\"] at t = 0: \
         the equations are answered both ways and do not say which was meant"
    );

    // The other kind, unmoved by the same repair. `i * R = v` with
    // the model card's `R` at zero has lost the unknown from the
    // residual altogether, and no distance brings it back, so the
    // block is refused in the words it was always refused in. This is
    // the half the secant must not swallow: a wrong number here would
    // be worse than the refusal. Since a zero parameter quenches the
    // product it scales, the term is gone before the matching and the
    // model reads `0 = v` beside `v = 1`, which no `i` can reconcile:
    // it is refused a wall earlier, in the structure, and still with
    // no number.
    assert_eq!(
        refused(
            "model Z parameter Real R = 0; Real i; Real v; Real s(start = 0, fixed = true); \
             equation i * R = v; v = 1.0; der(s) = i; \
             annotation(experiment(StopTime = 1, Interval = 0.1)); end Z;"
        ),
        "structurally singular model: equation `v = 1` constrains no \
         state, so index reduction cannot help, nor did the 1 other equations of its \
         singular subset tried in its place"
    );
}

#[test]
fn two_secants_that_disagree_are_a_fork_only_where_both_reach_a_root() {
    // A kink at the start splits the secant in two, and the three
    // blocks below all arrive at the same point with the same two
    // disagreeing slopes. What tells them apart is where the step each
    // slope gives lands. Where both land on their own side, the block
    // is a fork and stays refused.
    assert_eq!(
        refused(
            "model Kj Real m(start = 0); Real dp; \
             equation dp = if m > 0 then m^3 else -m^3; dp = 2.5e-4; \
             annotation(experiment(StopTime = 0.1, Interval = 0.1)); end Kj;"
        ),
        "algebraic loop [\"m\"] has a solution on either side of [\"m\"] at t = 0: \
         the equations are answered both ways and do not say which was meant"
    );
    // The same kink asked for a value it never reaches has no root at
    // all, and calling that "a solution on either side" named the wrong
    // fact.
    assert_eq!(
        refused(
            "model Kl Real m(start = 0); Real dp; \
             equation dp = if m > 0 then m^3 else -m^3; dp = -2.5e-4; \
             annotation(experiment(StopTime = 0.1, Interval = 0.1)); end Kl;"
        ),
        "algebraic loop [\"m\"] has no solution on either side of [\"m\"] at t = 0: \
         the step each secant gives lands on the other side, so neither direction \
         reaches a root"
    );
    // Monotone, with different slopes either way: the only root is
    // above, the step from below lands above too, and the one answer is
    // taken. Checked on the number: `m^3 = 2.5e-4`.
    let result = run("model Ko Real m(start = 0); Real dp; \
         equation dp = if m > 0 then m^3 else 3*m^3; dp = 2.5e-4; \
         annotation(experiment(StopTime = 0.1, Interval = 0.1)); end Ko;");
    let at = result.columns.iter().position(|c| c == "m").unwrap();
    let m = result.rows.last().unwrap()[at];
    assert!((m - 2.5e-4f64.cbrt()).abs() < 1e-8, "m = {m}");
}

#[test]
fn a_block_does_not_divide_by_a_state_that_starts_at_zero() {
    // `u*sin(a) = x - 1` solved explicitly for `u` divides by
    // `sin(a)`, and `a` starts at zero: the assignment runs before
    // Newton has moved anything, so it divides by exactly zero on its
    // first evaluation and the whole block comes out as a non-number.
    // The divisor guard saw only the block's own unknowns, and a
    // state is not one of those - it is a name that already holds a
    // value, which is why nothing was claimed about it and the
    // division went ahead. Read at the state's start the divisor is a
    // number, and a zero, so the equation joins the tearing set where
    // Newton carries it.
    //
    // Checked on the answer rather than on the model merely running:
    // at `a = 0` the equation reads `0 = x - 1`, so `x` is one and
    // `u` is `3 - 1`.
    let result = run(
        "model StateDiv Real a(start = 0, fixed = true); Real x; Real u; \
         equation der(a) = 1; u * sin(a) = x - 1; u + x * x = 3; \
         annotation(experiment(StopTime = 1, Interval = 0.1)); end StateDiv;",
    );
    let x = result.columns.iter().position(|c| c == "x").unwrap();
    let u = result.columns.iter().position(|c| c == "u").unwrap();
    let first = &result.rows[0];
    assert!(
        (first[x] - 1.0).abs() < 1e-9,
        "x starts at one, not {}",
        first[x]
    );
    assert!(
        (first[u] - 2.0).abs() < 1e-9,
        "u starts at two, not {}",
        first[u]
    );
}

#[test]
fn a_block_says_which_value_it_reads_is_not_a_number() {
    // A block whose unknowns are all torn has no inner assignment to
    // blame, and the refusal then said only that the residual could
    // not be evaluated - which sends the reader through a page of
    // arithmetic looking for the one term that is not a number. The
    // sharp-edged orifice's whole complaint is that page. But a
    // residual built from finite values cannot come out NaN, so
    // something it reads is one, and everything it reads was settled
    // before the block was reached. Named, the refusal points at a
    // value instead of at an expression.
    assert_eq!(
        refused(
            "model R Real q; Real x; Real s(start = 0, fixed = true); \
             equation q = sqrt(-1 - time); x * x + q = 4; der(s) = x; \
             annotation(experiment(StopTime = 1, Interval = 0.1)); end R;"
        ),
        "`(x * x) + q = 4` of algebraic loop [\"x\"] is NaN at t = 0, before any \
         Newton step: the equations cannot be evaluated at the values the block \
         starts from; it reads values that are not numbers: [\"q = NaN\"]"
    );
}

#[test]
fn a_zero_length_array_field_of_a_connector_writes_no_equation() {
    // A connector carries `Xi[nXi]`, and a single-substance medium has
    // `nXi = 0`, so a fluid port has no `Xi` to equate. The potential
    // equality would name `port.Xi` on both sides, which no component
    // is called, and the model was refused `unknown variable`. The fix
    // skips a connector member the flat model does not carry, so the
    // connection is the two scalars it really is.
    let result = run("package P \
           connector Port Real p; flow Real m; Real Xi[0]; end Port; \
           model Src Port port; Real s(start = 0, fixed = true); \
           equation port.p = 100; der(s) = port.m; end Src; \
           model Snk Port port; equation port.m = 1; end Snk; \
           model M Src src; Snk snk; \
           equation connect(src.port, snk.port); \
             annotation(experiment(StopTime = 1)); end M; \
         end P;");
    // The connection carried the pressure and the flow, and `Xi` wrote
    // nothing: the source integrates the flow it takes back.
    let s = result.columns.iter().position(|c| c == "src.s").unwrap();
    assert!(result.rows.len() > 1, "the model ran");
    assert!(
        result.rows[0][s].is_finite(),
        "src.s = {}",
        result.rows[0][s]
    );
}

#[test]
fn a_constraint_that_grows_past_the_ceiling_names_its_model() {
    // A differentiated constraint that copies itself from reduction
    // to reduction will eat a machine's memory, and a process killed
    // by the operating system says nothing about which model did it.
    // The ceiling turns that into a refusal naming the equation, the
    // reduction and the size reached. The threshold in force is far
    // above anything a healthy model reaches, so the test lowers it
    // rather than building a giant: what is under test is that the
    // guard fires and says something usable, not the number itself.
    //
    // The environment is shared by the tests of this binary, so the
    // variable is set and taken away around the one compile.
    let model = parse_model(
        "model N Real x(start = 1); Real v(start = 0); Real y; Real f; \
         equation der(x) = v; der(v) = f; y = x*x + 1; y = 2; end N;",
    )
    .unwrap();
    // The ceiling is lowered for this thread alone, because the
    // environment belongs to the whole test binary: lowering it there
    // lowered it for whatever test happened to be compiling beside
    // this one, and one of them refused a model it should have run.
    let error = {
        let _guard = lower_the_ceiling_here(1);
        compile(&model).unwrap_err()
    };
    assert!(error.0.contains("grew to"), "{}", error.0);
    assert!(error.0.contains("at reduction 1"), "{}", error.0);
    assert!(error.0.contains("`y = 2`"), "{}", error.0);
}

#[test]
fn the_constraint_ceiling_refuses_past_itself_and_not_at_it() {
    // The test above lowers the ceiling to one, where a constraint of
    // any size is past it: turning the comparison from "past the
    // ceiling" into "at the ceiling or past it" leaves it green, and
    // a ceiling that refuses the size it says it carries is off by
    // one in the direction that costs models. So the two sides of the
    // boundary are held here, and the size is read out of the refusal
    // rather than written down, because what `simplify` leaves is not
    // a number this test should own.
    let model = parse_model(
        "model N Real x(start = 1); Real v(start = 0); Real y; Real f; \
         equation der(x) = v; der(v) = f; y = x*x + 1; y = 2; end N;",
    )
    .unwrap();
    let said = {
        let _guard = lower_the_ceiling_here(1);
        compile(&model).unwrap_err().0
    };
    let grew_to: usize = said
        .split("grew to ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|count| count.parse().ok())
        .unwrap_or_else(|| panic!("the refusal says how big it grew: {said}"));
    assert!(
        said.contains("at reduction 1"),
        "the lowest ceiling stops the first reduction: {said}"
    );
    assert!(
        grew_to > 1,
        "the constraint is bigger than the lowest ceiling"
    );
    {
        // At exactly the size the ceiling says it carries, the first
        // reduction is carried and the walk goes on. This model has a
        // ladder, so it stops at a later reduction and a bigger size -
        // which is the point: the stop is no longer the first one.
        let _guard = lower_the_ceiling_here(grew_to);
        let later = compile(&model).unwrap_err().0;
        assert!(
            !later.contains("at reduction 1"),
            "a constraint of exactly the size the ceiling carries is carried: {later}"
        );
    }
    {
        let _guard = lower_the_ceiling_here(grew_to - 1);
        let past_it = compile(&model).unwrap_err().0;
        assert!(
            past_it.contains(&format!("grew to {grew_to} terms at reduction 1")),
            "one node below it, the same constraint stops the first reduction: {past_it}"
        );
    }
}

#[test]
fn an_unconnected_input_of_a_connector_stands_at_its_start() {
    // A connector carrying an `input` that no `connect` names is
    // supplied from outside the model, exactly as an unconnected
    // `flow` carries nothing. The compiler counted it as an unknown
    // and refused the whole model as unbalanced - a value that was
    // never the model's to find. Fifteen models of the standard
    // library stood at this, the smallest of them
    // `StateGraph.Examples.Utilities.Source`.
    let result = run("package P \
           connector Outflow output Real out; input Real open(start = 3); end Outflow; \
           model M Outflow outflow; \
           equation outflow.out = 2*outflow.open; \
             annotation(experiment(StopTime = 1)); end M; \
         end P;");
    // The input stands at the start its declaration gave it, and the
    // output the model does state is computed from it.
    let out = result
        .columns
        .iter()
        .position(|c| c == "outflow.out")
        .unwrap();
    assert!(result.rows.len() > 1, "the model ran");
    assert_eq!(result.rows[0][out], 6.0, "outflow.out = 2 * 3");
}

#[test]
fn an_unconnected_causal_connector_stands_at_its_start() {
    // The same for a connector that is one value rather than a set of
    // members - `connector RealInput = input Real`, which is how every
    // signal of the standard library is written. A block whose input
    // the example never wires is waiting on its environment, not short
    // of an equation.
    let result = run("package P \
           connector RealInput = input Real; \
           model M RealInput u(start = 4); Real y; \
           equation y = u + 1; \
             annotation(experiment(StopTime = 1)); end M; \
         end P;");
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    assert!(result.rows.len() > 1, "the model ran");
    assert_eq!(result.rows[0][y], 5.0, "y = 4 + 1");
}

#[test]
fn a_short_connector_written_inside_a_model_keeps_its_input() {
    // A medium's `BaseProperties` declares `connector
    // InputSpecificEnthalpy = input SpecificEnthalpy` inside itself.
    // Written in a model rather than a package, the name resolved
    // straight through to the type, the `input` was lost, and `h` was
    // an unknown nothing determines.
    let result = run("model U6 \
           type SpecH = Real(unit = \"J/kg\"); \
           connector InP = input SpecH; \
           record St Real h; end St; \
           InP h(start = 2); St state; Real y; \
         equation h = state.h; y = 3 * state.h; \
           annotation(experiment(StopTime = 1)); end U6;");
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    assert_eq!(result.rows[0][y], 6.0, "y = 3 * 2");
}

#[test]
fn a_top_level_input_equated_to_a_name_still_takes_its_start() {
    // `h = state.h` relates the model's own input to a record it
    // computes from it. Read off the left side as the model stating
    // `h`, the input took no start and `state.h` had nothing to say.
    let result = run("model U2 \
           connector InP = input Real; \
           record St Real h; end St; \
           InP h(start = 2); St state; Real y; \
         equation h = state.h; y = 3 * state.h; \
           annotation(experiment(StopTime = 1)); end U2;");
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    assert_eq!(result.rows[0][y], 6.0, "y = 3 * 2");
}

#[test]
fn an_input_a_component_declares_for_itself_is_left_to_the_level_above() {
    // The connector is written inside the component, which is how a
    // medium says which of its values the volume around it supplies.
    // The level above determines `comp.u` through `comp.y = x`, never
    // naming it on the left; given its start as well, the model had
    // three equations for two unknowns.
    let result = run("package P \
           model C connector InP = input Real; InP u(start = 5); Real y; \
           equation y = 2 * u; end C; \
           model M C comp; Real x(start = 1, fixed = true); \
           equation der(x) = -x; comp.y = x; \
             annotation(experiment(StopTime = 1)); end M; \
         end P;");
    let u = result.columns.iter().position(|c| c == "comp.u").unwrap();
    assert!(
        (result.rows[0][u] - 0.5).abs() < 1e-9,
        "comp.u = x / 2 at the start, not its own start of 5"
    );
}

#[test]
fn an_input_of_the_model_itself_stands_at_its_start() {
    // A block asked for on its own, rather than as a component of an
    // example, is the whole of the run: its own `input` is a value
    // handed down from a level above that is not there. The connection
    // joining it inward was read the other way round, so the top-level
    // name was left with nothing writing it and the whole block was
    // refused as unbalanced - the wall `LimitedPI` of the controlled DC
    // drives stood at, and three more machine utilities behind it.
    let result = run("package P \
           connector RealInput = input Real; \
           connector RealOutput = output Real; \
           block Gain RealInput u; RealOutput y; parameter Real k = 2; \
           equation y = k*u; end Gain; \
           block Wrap RealInput u(start = 3); RealOutput y; Gain gain; \
           equation connect(u, gain.u); connect(gain.y, y); \
             annotation(experiment(StopTime = 1)); end Wrap; \
         end P;");
    let at = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows[0][index]
    };
    // The input stands at the start its declaration gave it, and the
    // value travels through the component and out again.
    assert_eq!(at("u"), 3.0);
    assert_eq!(at("gain.y"), 6.0, "the gain of two over a start of three");
    assert_eq!(at("y"), 6.0, "and out through the block's own output");
}

#[test]
fn a_stream_carrying_nothing_still_says_which_enthalpies_are_equal() {
    // `semiLinear(m, h_port, h)` is `h_port*m` one way and `h*m` the
    // other, so at `m = 0` it is zero whichever way it is read and
    // says nothing at all about `h_port`. A component connected to
    // one whose flow has stopped therefore has an enthalpy nothing
    // determines, and the block it sits in is underdetermined - which
    // is what nine models of the standard library were refused for.
    // The language says what the missing equation is: where the flow
    // is zero the two enthalpies are equal.
    let result = run("model S Real m; Real h_port; Real h; Real H; \
         equation m = 0; h = 300; H = semiLinear(m, h_port, h); H = 0; \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end S;");
    let port = result.columns.iter().position(|c| c == "h_port").unwrap();
    // The number, not the fact that it compiled: with nothing
    // flowing, the port carries the enthalpy of what it is joined to.
    assert!(
        (result.rows[0][port] - 300.0).abs() < 1e-9,
        "{}",
        result.rows[0][port]
    );
}

#[test]
fn two_streams_joined_end_to_end_carry_nothing_where_nothing_flows() {
    // A pipe hands its outlet enthalpy to an ambient through a
    // connection: `Hp = semiLinear(m, h, hport)` on one side and
    // `Ha = semiLinear(ma, hport, hamb)` on the other, with the flows
    // and the energy flows joined as a connection joins them. Read one
    // equation at a time, zero flow pins `hport` to whichever neighbour
    // each equation names, and the two answers are split between them
    // - which carries an energy flow of 100 through a pipe with no
    // mass in it. The language rewrites the pair (3.7.2.5): the middle
    // enthalpy is the upstream one where the flow is not negative, and
    // the energy flow is the flow times it, which here is zero.
    let result = run(
        "model S Real m; Real mb; Real ma; Real h; Real hamb; Real hport; \
         Real Hp; Real Hpb; Real Ha; \
         equation m = 0; m + mb = 0; ma + mb = 0; h = 300; hamb = 100; \
         Hp = semiLinear(m, h, hport); Hp + Hpb = 0; Ha + Hpb = 0; \
         Ha = semiLinear(ma, hport, hamb); \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end S;",
    );
    let at = |name: &str| result.rows[0][result.columns.iter().position(|c| c == name).unwrap()];
    assert!(
        (at("hport") - 300.0).abs() < 1e-9,
        "hport = {}",
        at("hport")
    );
    assert!(at("Hp").abs() < 1e-9, "Hp = {}", at("Hp"));
}

#[test]
fn a_block_that_starts_where_it_cannot_be_evaluated_is_tried_from_elsewhere() {
    // `R_m = 1/G_m` names a block whose unknown starts at the zero its
    // declaration left it, and a reciprocal has nothing to say there.
    // That is not a fault of the model and not one the plan can route
    // around - the division is in the equation, not in an assignment
    // the plan chose - so the block is started again from off the
    // zero. The number is the check: `G_m` is the reciprocal of the
    // reluctance the rest of the model fixes.
    let result = run(
        "model S Real G_m; Real R_m; Real x(start = 1, fixed = true); \
         equation der(x) = 0; R_m = 2 + x; R_m = 1 / G_m; \
         annotation(experiment(StopTime = 0.01, Interval = 0.01)); end S;",
    );
    let at = |name: &str| result.rows[0][result.columns.iter().position(|c| c == name).unwrap()];
    assert!((at("R_m") - 3.0).abs() < 1e-9, "R_m = {}", at("R_m"));
    assert!((at("G_m") - 1.0 / 3.0).abs() < 1e-9, "G_m = {}", at("G_m"));
}

#[test]
fn an_outer_with_no_inner_above_it_gets_one_at_the_top() {
    // A helper of a library is written to sit inside a model that
    // holds the shared instance, and says `outer System system` or
    // `outer World world` on that understanding. Checked on its own -
    // which is what a library check does to every class it finds -
    // it has nothing above it at all, and the declaration answers to
    // nobody. The language says to declare the missing `inner` at the
    // top with the class's own defaults and say so (MLS 5.4); read as
    // an error instead, thirteen `Utilities` and `BaseClasses` models
    // of the standard library were refused outright.
    let result = run("package P \
           model Seed parameter Real id = 3; end Seed; \
           model Helper outer Seed s; Real y; equation y = s.id; end Helper; \
           model Top Helper h; annotation(experiment(StopTime = 1)); end Top; \
         end P;");
    let at = |name: &str| result.rows[0][result.columns.iter().position(|c| c == name).unwrap()];
    // The minted instance carries the defaults its class declares, and
    // the helper reads them through the `outer` name.
    assert_eq!(at("h.y"), 3.0, "the default of the minted `inner Seed`");
}

#[test]
fn a_residual_at_the_rounding_floor_of_its_own_equation_is_solved() {
    // An equation whose two sides are near a thousand million agree
    // to every digit double precision holds when their difference is
    // around 1e-7: that is where the rounding of 1e9 lands, and no
    // iteration can go under it. Judged against the unknown alone -
    // a volt - the test demanded 1e-10 and was never going to be
    // met, so Newton stepped by nothing and spent its whole budget
    // reproducing one residual before refusing to converge.
    //
    // This is the shape of the Zener diode in
    // `Modelica.Electrical.Analog.Examples.OvervoltageProtection`,
    // reduced to a single equation: an exponential in millivolts
    // against a current of a thousand million.
    let result = run("model Z Real v(start = 0); Real i; \
         equation i = 0.7*exp(-(v + 5.1)/(0.74*0.04)); \
           i = (v + 5.7)*1e9 + 0*time; \
         annotation(experiment(StopTime = 0.001, Interval = 0.001)); end Z;");
    let v = result.columns.iter().position(|c| c == "v").unwrap();
    // The solution is where the exponential meets the line, a little
    // above -5.7 volts; what the test is about is that the block was
    // solved at all, so the value is checked for being the root
    // rather than for a digit that the arithmetic sets.
    let value = result.rows[0][v];
    assert!(
        (value + 5.64).abs() < 0.01,
        "the loop was solved at v = {value}"
    );
}

/// A body the run walks cannot raise: a walk that fails answers with a
/// number that is not one and leaves its reason behind for whoever
/// evaluated the point. Inside an algebraic block that reader is the
/// block itself, and it used to refuse before reading - so a model
/// whose own `assert` had fired was reported as a set of equations
/// that "cannot be evaluated", with the sentence the model wrote to
/// explain itself dropped on the floor.
///
/// This is the shape of the whole `NaN before any Newton step` row in
/// the fluid libraries: `solveOneNonlinearEquation` says outright that
/// the bracket it was handed does not contain a root, and the compiler
/// answered with the solver's name instead of the library's sentence.
#[test]
fn a_function_that_refused_inside_a_loop_says_why() {
    // The loop in the body is what keeps the call standing: a body
    // simple enough to inline is evaluated where the equation is, and
    // its assert raises in the ordinary way. Only a call the run walks
    // can lose its reason, which is why the model needs one.
    let refused = compile(
        &parse_model(
            "model W \
               function guard \
                 input Real u; output Real y; \
                 protected Real a; \
                 algorithm \
                   assert(u > 1.0, \"guard: u must exceed one\"); \
                   a := u; \
                   while a < 10.0 loop a := a + 1.0; end while; \
                   y := u * u - 4.0; \
               end guard; \
               Real x; Real s(start = 0, fixed = true); \
             equation guard(x) + x + 3.0 = 0; der(s) = x; \
             annotation(experiment(StopTime = 1, Interval = 0.5)); end W;",
        )
        .unwrap(),
    )
    .expect_err("the assert fires at the point the block starts from")
    .to_string();
    assert_eq!(
        refused.split(": from |f|").next().unwrap(),
        "the Newton direction of algebraic loop [\"x\"] does not reduce the residual at t = 0"
    );
    assert!(
        refused.ends_with(
            "this from its zero starts moved to 1000, after its own start was refused on \
             `(W.guard(x) + x) + 3 = 0` of algebraic loop is NaN at t = 0, because a \
             function it calls could not be walked: guard: u must exceed one"
        ),
        "{refused}"
    );
}

/// A walk that refused on a trial point Newton stepped away from is
/// not a refusal of the answer the block converged to.
///
/// `TestWaterPumpDefault` took its first step from the start to a
/// pressure below zero, `tsat` refused it, the step was halved back
/// and the block converged - and the run stopped at t = 0 on the
/// reason the discarded step left behind. Here `log(p)` = 0.5 from
/// p = 10 steps to p = -8.03 first, where the assert fires; the root
/// is e^0.5.
#[test]
fn a_refusal_left_by_a_discarded_newton_step_does_not_stop_the_run() {
    let model = parse_model(
        "model S \
           function g \
             input Real p; output Real y; \
             protected Real a; \
             algorithm \
               assert(p > 0, \"g: p must be positive\"); \
               a := p; \
               while a < 10.0 loop a := a + 1.0; end while; \
               y := log(p); \
           end g; \
           Real x(start = 10); Real s(start = 0, fixed = true); \
         equation g(x) = 0.5; der(s) = x; \
         annotation(experiment(StopTime = 0.1, Interval = 0.05)); end S;",
    )
    .unwrap();
    let result = compile(&model)
        .expect("the model compiles")
        .simulate()
        .expect("the converged point is inside the assert");
    let at = result.columns.iter().position(|c| c == "x").unwrap();
    for row in &result.rows {
        assert!((row[at] - 0.5f64.exp()).abs() < 1e-8, "x = {}", row[at]);
    }
}

/// A model refusing in prose has its whole sentence carried, and the
/// numbers in it filled in.
///
/// `Modelica.Utilities.Streams.error(text)` is how the standard
/// library shouts, and the text is built by joining literals to
/// `String(x)` of what the run knows. A call standing on its own is
/// read for its value, so the first literal piece of the sentence was
/// refused as "a String has no value a step can carry" and the reason
/// the library wrote was replaced by a complaint about its spelling.
/// With the call taken as the assert it is, the sentence arrives
/// whole - and because the walk is standing in the frame that holds
/// the values, `String(u)` comes out as the number rather than as the
/// `?` a reading off the run can only give.
#[test]
fn a_model_that_refuses_in_prose_is_quoted_whole_with_its_numbers() {
    let refused = compile(
        &parse_model(
            "model P \
               function shout \
                 input Real u; output Real y; \
                 protected Real a; \
                 algorithm \
                   a := u; \
                   while a < 10.0 loop a := a + 1.0; end while; \
                   if u < 1.0 then \
                     Modelica.Utilities.Streams.error(\
                       \"u is \" + String(u) + \", which is below one\"); \
                   end if; \
                   y := u * u - 4.0; \
               end shout; \
               Real x; Real s(start = 0, fixed = true); \
             equation shout(x) + x + 3.0 = 0; der(s) = x; \
             annotation(experiment(StopTime = 1, Interval = 0.5)); end P;",
        )
        .unwrap(),
    )
    .expect_err("the shout fires at the point the block starts from")
    .to_string();
    assert_eq!(
        refused.split(": from |f|").next().unwrap(),
        "the Newton direction of algebraic loop [\"x\"] does not reduce the residual at t = 0"
    );
    assert!(
        refused.ends_with(
            "this from its zero starts moved to 1000, after its own start was refused on \
             `(P.shout(x) + x) + 3 = 0` of algebraic loop is NaN at t = 0, because a \
             function it calls could not be walked: u is 0, which is below one and it was \
             refused from 1 on algebraic loop stepped outside the domain of its own \
             equations at t = 0"
        ),
        "{refused}"
    );
}

#[test]
fn index_reduction_differentiates_atan2_by_both_of_its_arguments() {
    // A constraint written with `atan2` had no derivative rule and the
    // model was refused as structurally singular. The rule is the one
    // in every table - `(x*dy - y*dx) / (x^2 + y^2)` - and the point
    // of the test is the number rather than the flattening.
    //
    // `atan2(x, 2) = time / 2` with `der(x) = v` makes the velocity
    // come out of the differentiated constraint alone: the second
    // argument is a number, so `2*v / (x^2 + 4) = 1/2`, which is
    // `v = (x^2 + 4) / 4`. The path is `x = 2*tan(time/2)`, so at one
    // second the velocity is a quarter of `4*tan(0.5)^2 + 4`. Taken
    // by the first argument only - dropping the `x*dy` half, or
    // differentiating as though the call were `atan(x/2)` with a
    // constant denominator - the number comes out elsewhere.
    let result = run("model B Real x(start = 0); Real v; \
         equation der(x) = v; atan2(x, 2) = time / 2; \
         annotation(experiment(StopTime = 1.0, Interval = 0.5)); end B;");
    let index = result.columns.iter().position(|c| c == "v").unwrap();
    let v = result.rows.last().unwrap()[index];
    let x = 2.0 * (0.5f64).tan();
    let expected = (x * x + 4.0) / 4.0;
    assert!(
        (v - expected).abs() < 1e-5,
        "atan2 pins v to {expected}, not {v}"
    );
}

#[test]
fn a_branch_that_settles_a_sign_differentiates_the_abs_inside_it() {
    // `regRoot2` writes `if x <= -x_small then -sqrt(abs(x))`, and the
    // whole Fluid family of derivative tests was refused because `abs`
    // has no derivative rule. It needs none inside that branch: the
    // branch is reached only when `x <= -x_small`, and `x_small` is a
    // parameter with a positive number, so `x` is strictly negative
    // there and `abs(x)` is `-x`.
    //
    // The number is the point. At `time = 0.02` the path is
    // `x = -1.98`, so `y = -sqrt(1.98)` and its derivative is
    // `0.5/sqrt(1.98) = 0.35533452725935...`, both to every digit
    // below. A rule that guessed `sign(x)*der(x)` would agree here and
    // be wrong at zero, which is why nothing of the sort is used: the
    // sign comes from the condition, not from the value.
    //
    // The parameter form is the one that matters. Written with the
    // literal `-0.01` it passed while `-x_small` still refused, because
    // the proof was available to one of the compiler's two
    // differentiation targets and not to the other.
    let result = run(
        "model A parameter Real x_small = 0.01; Real x; Real y; Real yd; \
         equation x = time - 2.0; \
         y = if x >= x_small then sqrt(x) else if x <= -x_small then -sqrt(abs(x)) else 0.0; \
         yd = der(y); \
         annotation(experiment(StopTime = 0.02, Interval = 0.01)); end A;",
    );
    let at = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    let x = -1.98f64;
    assert!((at("y") - -x.abs().sqrt()).abs() < 1e-9, "y = {}", at("y"));
    assert!(
        (at("yd") - 0.5 / x.abs().sqrt()).abs() < 1e-6,
        "yd = {}",
        at("yd")
    );
}

/// A two-phase source feeding a delta winding through an ideal core,
/// with only the first phase of the star secondary loaded. The second
/// phase carries no current, and one of its connection equations -
/// the resistor's open end, `r2.n[2].i = 0` - is where the matching
/// stumbles: it constrains no state, while other equations of the same
/// singular subset do. Reduced on one of those instead, the circuit
/// comes down to `2.5 L di/dt + 0.55 i = -200 sin(wt)` for the loaded
/// phase.
const OPEN_PHASE: &str = "model OpenPhase
  connector Pin Real v; flow Real i; end Pin;
  model L parameter Real L = 0.001; Pin p; Pin n; Real i; Real v;
  equation v = p.v - n.v; 0 = p.i + n.i; i = p.i; L*der(i) = v; end L;
  model R parameter Real R = 0.1; Pin p; Pin n; Real i; Real v;
  equation v = p.v - n.v; 0 = p.i + n.i; i = p.i; v = R*i; end R;
  model PL Pin p[2]; Pin n[2]; L e[2];
  equation for j in 1:2 loop connect(p[j], e[j].p); connect(e[j].n, n[j]); end for; end PL;
  model PR Pin p[2]; Pin n[2]; R e[2];
  equation for j in 1:2 loop connect(p[j], e[j].p); connect(e[j].n, n[j]); end for; end PR;
  model Core Pin p1[2]; Pin n1[2]; Pin p2[2]; Pin n2[2]; Pin p3[2]; Pin n3[2];
  equation
    for j in 1:2 loop
      p1[j].i + n1[j].i = 0; p2[j].i + n2[j].i = 0; p3[j].i + n3[j].i = 0;
      p1[j].i + p2[j].i + p3[j].i = 0;
      p1[j].v - n1[j].v = p2[j].v - n2[j].v;
      p1[j].v - n1[j].v = p3[j].v - n3[j].v;
    end for;
  end Core;
  model Src Pin p[2]; Pin n[2];
  equation
    for j in 1:2 loop
      p[j].v - n[j].v = 100*sin(2*3.14159265*50*time + (j - 1)*3.14159265);
      p[j].i + n[j].i = 0;
    end for;
  end Src;
  model Ground Pin p; equation p.v = 0; end Ground;
  Src src; Ground g; Ground gl; Core core; PL l1; PL l2; PR r2; R load(R = 1);
equation
  connect(src.n[1], g.p); connect(src.n[2], g.p);
  connect(src.p[1], l1.p[2]); connect(src.p[2], l1.p[1]);
  connect(l1.n[1], core.p1[1]); connect(l1.n[2], core.p1[2]);
  connect(core.n1[1], src.p[1]); connect(core.n1[2], src.p[2]);
  connect(core.p2[1], l2.p[1]); connect(core.p2[2], l2.p[2]);
  connect(core.n2[1], core.p3[1]); connect(core.n2[2], core.p3[2]);
  connect(core.n3[1], gl.p); connect(core.n3[2], gl.p);
  connect(l2.n[1], r2.p[1]); connect(l2.n[2], r2.p[2]);
  connect(r2.n[1], load.p);
  connect(load.n, gl.p);
  annotation(experiment(StopTime = 0.02, Interval = 0.001));
end OpenPhase;";

#[test]
fn an_equation_constraining_no_state_hands_the_reduction_to_its_subset() {
    let result = run(OPEN_PHASE);
    let column = result.columns.iter().position(|c| c == "load.i").unwrap();
    let (l, w) = (0.001f64, 2.0 * std::f64::consts::PI * 50.0);
    let a = 0.55 / (2.5 * l);
    let b = -200.0 / (2.5 * l);
    for row in &result.rows {
        let t = row[0];
        let expected =
            b / (a * a + w * w) * (a * (w * t).sin() - w * (w * t).cos() + w * (-a * t).exp());
        assert!(
            (row[column] - expected).abs() < 0.05,
            "t = {t}: load.i = {} vs {expected}",
            row[column]
        );
    }
    // The open phase carries nothing.
    let open = result
        .columns
        .iter()
        .position(|c| c == "r2.e[2].i")
        .unwrap();
    assert!(result.rows.iter().all(|row| row[open].abs() < 1e-9));
}

#[test]
fn a_subset_with_no_member_to_differentiate_is_still_refused() {
    // `Ra = Rb` with both fixed says the same thing twice, and nothing
    // in its subset moves a state: the wider search tries the others
    // and refuses, naming how many it tried.
    let message = refused(
        "model W Real Ra; Real Rb; Real y; Real z; Real f; \
         Real x(start = 1); Real v(start = 1); \
         equation x = y*Ra + z; y = z*Rb; Ra = 1; Rb = 1; Ra = Rb; \
         der(x) = v; der(v) = f; end W;",
    );
    assert!(message.contains("constrains no state"), "{message}");
    assert!(message.contains("singular subset"), "{message}");
}

/// A stage that leaves the bracket of the library's root finder is a
/// step too long, not a model that cannot run.
///
/// `TestJunctionVolume` was refused at t = 8e-6: the sixth stage of the
/// first step put the junction's internal energy at -2.49 from 24.87,
/// below every temperature the bracket of `T_h` holds, and the
/// library's `solveOneNonlinearEquation` said the bracket held no root.
/// A step of 4.4e-7 never goes there, and the run it gives agrees with
/// one at a hundred times tighter tolerance to seven digits. Here the
/// same: `der(x) = -50 x` from one, first tried with a step of half a
/// second, puts its second stage at x = -4, where the root finder
/// refuses; the answer is `exp(-50 t)`, positive everywhere.
#[test]
fn a_stage_outside_the_root_finders_bracket_is_a_step_too_long() {
    let library = "package Modelica package Math package Nonlinear \
           function solveOneNonlinearEquation \
             input Real u; output Real y; \
             protected Real a; \
             algorithm \
               assert(u > 0, \"The arguments do not bracket the root\"); \
               a := u; \
               while a < 10.0 loop a := a + 1.0; end while; \
               y := u; \
           end solveOneNonlinearEquation; \
         end Nonlinear; end Math; end Modelica;"
        .to_string();
    let model = oxidelica_parser::parse_model_with_libraries(
        &[library],
        "model J Real x(start = 1, fixed = true); \
         equation der(x) = -50 * Modelica.Math.Nonlinear.solveOneNonlinearEquation(x); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end J;",
    )
    .unwrap();
    let result = compile(&model)
        .expect("the model compiles")
        .simulate()
        .expect("a shorter step stays inside the bracket");
    let at = result.columns.iter().position(|c| c == "x").unwrap();
    for row in &result.rows {
        let exact = (-50.0 * row[0]).exp();
        assert!(
            (row[at] - exact).abs() < 1e-5,
            "x = {} at t = {}, against {exact}",
            row[at],
            row[0]
        );
    }
}

/// And a function of the same last name written by somebody else is
/// not the library's root finder: its refusal still ends the run. The
/// kind is taken from the resolved name of the body, so `My.Math` is
/// not mistaken for `Modelica.Math` by its tail.
#[test]
fn a_namesake_of_the_root_finder_still_refuses() {
    let library = "package My package Nonlinear \
           function solveOneNonlinearEquation \
             input Real u; output Real y; \
             protected Real a; \
             algorithm \
               assert(u > 0, \"u must be positive\"); \
               a := u; \
               while a < 10.0 loop a := a + 1.0; end while; \
               y := u; \
           end solveOneNonlinearEquation; \
         end Nonlinear; end My;"
        .to_string();
    let model = oxidelica_parser::parse_model_with_libraries(
        &[library],
        "model J Real x(start = 1, fixed = true); \
         equation der(x) = -50 * My.Nonlinear.solveOneNonlinearEquation(x); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end J;",
    )
    .unwrap();
    let refused = compile(&model)
        .expect("the model compiles")
        .simulate()
        .expect_err("an assert of the model's own function is the model's");
    assert!(
        refused.to_string().contains("u must be positive"),
        "{refused}"
    );
}

/// The value of `name` in the last row of a result.
fn last_of(result: &oxidelica_sim::SimResult, name: &str) -> f64 {
    let at = result.columns.iter().position(|c| c == name).unwrap();
    result.rows.last().unwrap()[at]
}

#[test]
fn a_zero_numerator_quenches_the_quotient_it_stands_over() {
    // `Taur * Is / vt` parses as `(Taur * Is) / vt`: a division at the
    // top, and the quench walked only products, so it stopped one node
    // short of the zero transit time and the solved form divided by
    // the coefficient. Quenched, the relation is the algebraic one the
    // card meant, `vbc / R = i`, and the answer says so: at t = 1
    // `vbc` is `R * sin(1)`.
    let result = run(
        "model ZTDiv parameter Real Taur = 0; parameter Real Is = 1e-14; \
         parameter Real vt = 0.025; parameter Real R = 10; Real vbc(start = 0); Real i; \
         equation i = sin(time); Taur * Is / vt * der(vbc) + vbc / R = i; \
         annotation(experiment(StopTime = 1, Interval = 0.1)); end ZTDiv;",
    );
    let vbc = last_of(&result, "vbc");
    assert!((vbc - 10.0 * 1f64.sin()).abs() < 1e-6, "vbc = {vbc}");
}

#[test]
fn a_settled_guard_picks_the_branch_a_quench_reads() {
    // `c` is zero for the whole run: the guard is a constant false and
    // the branch it names scales by `C = 0`. Asking both branches, the
    // walk saw -1e40 on the other and kept `c*der(u - v)`, and the run
    // was refused for a step underflow at t = 0. Read by its guard the
    // term is quenched, the relation is algebraic, and `v = u/2`.
    let result = run(
        "model G1 constant Boolean init = false; parameter Real C = 0; \
         Real u = sin(10*time); Real v(start = 0, fixed = true); Real c, i; \
         equation c = if init then -1e40 else C*(1 + v^2); i = c*der(u - v); \
         0 = (u - v)/1e3 - i - v/1e3; \
         annotation(experiment(StopTime = 1, Interval = 0.1)); end G1;",
    );
    let v = last_of(&result, "v");
    let u = last_of(&result, "u");
    assert!((v - u / 2.0).abs() < 1e-6, "v = {v}, u = {u}");
}

#[test]
fn a_zero_over_a_zero_is_not_quenched() {
    // The walk through a quotient stops at a denominator that is itself
    // a known zero: `0/0` is no number, and answering it with zero
    // would be a guess dressed as a quench. The model goes on being
    // refused at the run.
    let stopped = run_err(
        "model ZZ parameter Real Taur = 0; parameter Real Z = 0; parameter Real R = 10; \
         Real vbc(start = 0); Real i; \
         equation i = sin(time); Taur / Z * der(vbc) + vbc / R = i; \
         annotation(experiment(StopTime = 1, Interval = 0.1)); end ZZ;",
    );
    assert!(!stopped.is_empty());
}

#[test]
fn a_zero_carried_by_a_variable_quenches_the_derivative_it_scales() {
    // The NOR gates' shape: the coefficient on `der(vbc)` is not a
    // parameter but `cbc`, defined from a transit time and a junction
    // capacitance the card leaves at zero, and the second through a
    // variable of its own. `cbc` is zero over the whole run, so the
    // equation is the algebraic `vbc / R = i` and not `der(vbc) = .../0`.
    let result = run(
        "model ZTSmooth parameter Real Taur = 0; parameter Real Cjc = 0; \
         parameter Real Is = 1e-14; parameter Real NR = 1; parameter Real vt = 0.025; \
         parameter Real R = 10; Real vbc(start = 0); Real i; Real cbc; Real Capcjc; \
         equation i = sin(time); Capcjc = smooth(1, Cjc * (1 + vbc)); \
         cbc = smooth(1, Taur * Is / (NR * vt) * exp(vbc / vt) + Capcjc); \
         cbc * der(vbc) + vbc / R = i; \
         annotation(experiment(StopTime = 1, Interval = 0.1)); end ZTSmooth;",
    );
    let vbc = last_of(&result, "vbc");
    assert!((vbc - 10.0 * 1f64.sin()).abs() < 1e-6, "vbc = {vbc}");
    assert_eq!(last_of(&result, "cbc"), 0.0);
}

#[test]
fn a_zero_under_a_kept_smooth_still_quenches_the_derivative_it_scales() {
    // The same shape with a relation under `smooth`, as the transistor's
    // `exlin2` is once inlined. Such a `smooth` is kept past flattening
    // so that its relation raises no event, and the proof that `cbc` is
    // zero throughout has to read through it: the NOR gates refused
    // with NaN at t = 0 when it did not.
    let result = run(
        "model ZTKept parameter Real Taur = 0; parameter Real Cjc = 0; \
         parameter Real R = 10; Real vbc(start = 0); Real i; Real cbc; \
         equation i = sin(time); \
         cbc = smooth(1, Taur * (if vbc > 1 then vbc else 1) + Cjc); \
         cbc * der(vbc) + vbc / R = i; \
         annotation(experiment(StopTime = 1, Interval = 0.1)); end ZTKept;",
    );
    let vbc = last_of(&result, "vbc");
    assert!((vbc - 10.0 * 1f64.sin()).abs() < 1e-6, "vbc = {vbc}");
}

#[test]
fn a_zero_carried_by_a_variable_quenches_the_unknown_it_scales() {
    // `i*R = vs - vC` with `R = 0` set by an equation rather than a
    // parameter. Read with the product standing, the equation names `i`
    // for the matching while saying nothing about it, the block took it
    // for `i`, and Newton was handed a row of zeros: refused as an
    // underdetermined loop. `R` is zero over the whole run, so the term
    // is too, and the relation the model meant is `0 = vs - vC`, a
    // constraint index reduction can see. The current then comes from
    // the capacitor, `i = C*der(vC) = cos(t)`.
    let result = run(
        "model ZV parameter Real C = 1; Real R; Real i; Real vC(start = 0, fixed = true); \
         equation R = 0; C*der(vC) = i; i*R = sin(time) - vC; \
         annotation(experiment(StopTime = 1, Interval = 0.1)); end ZV;",
    );
    let i = last_of(&result, "i");
    assert!((i - 1f64.cos()).abs() < 1e-6, "i = {i}");
    let v = last_of(&result, "vC");
    assert!((v - 1f64.sin()).abs() < 1e-6, "vC = {v}");
}

#[test]
fn a_record_redeclared_by_an_extends_comes_apart_into_its_own_fields() {
    // A stack declares its data as the interface record and narrows it
    // in an `extends`: `extends BaseStack(redeclare CellData
    // cellData)`. The example hands it a record whole, `battery(
    // cellData = cellData)`, and the record carries a length and an
    // array the interface does not have. The table of which names are
    // records said `BaseData` there, so the value came apart into the
    // one field `BaseData` has, `n` kept its default of 1 and the
    // array its one element of zero, and a name for the array's whole
    // field reached the run. The batteries of the library refused for
    // it. The numbers are the check: the two leaves decay with the two
    // resistances the example wrote, doubled.
    let result = run("model M \
           record Elem parameter Real R = 1; end Elem; \
           record BaseData parameter Real Ri = 1; end BaseData; \
           record CellData extends BaseData; parameter Integer n = 1; \
             parameter Elem a[n] = {Elem(R = 0)}; end CellData; \
           record ExampleData extends CellData(n = 2, \
             a = {Elem(R = 3), Elem(R = 4)}); end ExampleData; \
           model Leaf parameter Real R; Real x(start = 1); \
             equation der(x) = -R*x; end Leaf; \
           partial model BaseStack replaceable parameter BaseData cellData; end BaseStack; \
           model Stack extends BaseStack(redeclare CellData cellData); \
             Leaf leaf[cellData.n](final R = 2 * cellData.a.R); end Stack; \
           parameter ExampleData cellData; \
           Stack battery(cellData = cellData); \
           annotation(experiment(StopTime = 0.1, Interval = 0.1)); \
         end M;");
    let last = result.rows.len() - 1;
    let at = |name: &str| result.rows[last][result.columns.iter().position(|c| c == name).unwrap()];
    let first = at("battery.leaf[1].x");
    let second = at("battery.leaf[2].x");
    assert!(
        (first - (-0.6f64).exp()).abs() < 1e-4,
        "leaf[1].x = {first}"
    );
    assert!(
        (second - (-0.8f64).exp()).abs() < 1e-4,
        "leaf[2].x = {second}"
    );
}

#[test]
fn index_reduction_finds_a_star_hidden_in_a_sum_of_linear_equations() {
    // A three-resistor star fed through a zero-sequence inductor. No
    // single equation constrains the state `i0`: the matching gives
    // `3*i0 = i1 + i2 + i3` to a phase current and the star's
    // `i1 + i2 + i3 = 0` to another, and every equation has an
    // unknown. Added together they say `3*i0 = 0`, which is the
    // constraint reduction must take - left alone, `v0` and `vs` are
    // free in a block whose Jacobian has a zero row, and the run is
    // refused. The five-phase machines of the library meet this as
    // a floating star.
    //
    // With `i0` held at zero, `v0 = L*der(i0)` is zero, the star point
    // sits at the mean of the three sources, and each current is its
    // source's distance from that mean over R.
    let result = run("model Toy parameter Real R = 2; parameter Real L = 0.1; \
         Real i0(start = 0); Real v0; Real vs; Real i1; Real i2; Real i3; \
         equation L * der(i0) = v0; 3 * i0 = i1 + i2 + i3; \
         R * i1 = sin(time) - v0 - vs; R * i2 = sin(time + 2) - v0 - vs; \
         R * i3 = sin(time + 4) - v0 - vs; i1 + i2 + i3 = 0; \
         annotation(experiment(StopTime = 1.0, Interval = 0.5)); end Toy;");
    let value = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    let mean = (1.0f64.sin() + 3.0f64.sin() + 5.0f64.sin()) / 3.0;
    assert!(value("i0").abs() < 1e-9, "i0 = {}", value("i0"));
    assert!(value("v0").abs() < 1e-9, "v0 = {}", value("v0"));
    assert!((value("vs") - mean).abs() < 1e-9, "vs = {}", value("vs"));
    let i1 = (1.0f64.sin() - mean) / 2.0;
    assert!((value("i1") - i1).abs() < 1e-9, "i1 = {}", value("i1"));
}

#[test]
fn a_state_whose_derivative_the_model_solved_is_demoted_once() {
    // `f = d*der(s)` makes `der(s)` an unknown of the model with the
    // row `der(s) = f/d`, and that row is also the state equation of
    // `s`. When `q = 2*s` takes `s` out of the states, the dummy for it
    // is a name the system already holds, defined by a row it already
    // holds. Pushed again, the name stood twice among the unknowns and
    // the row twice among the equations, the matching covered one
    // copy, and the ledger read the other: the model was refused with
    // `no equation determines der(s)`. A damper between two frames of
    // the multibody library is this model.
    //
    // With `q` kept, `q = 2*exp(-t)`, `s` is half of it and
    // `f = d*der(s) = -2*exp(-t)`.
    let result = run("model DT parameter Real d = 2; \
         Real s(stateSelect = StateSelect.never); \
         Real q(start = 2, fixed = true, stateSelect = StateSelect.always); \
         Real f; Real lossP; \
         equation f = d * der(s); lossP = f * der(s); der(q) = -q; q = 2 * s; \
         annotation(experiment(StopTime = 1.0, Interval = 0.5)); end DT;");
    let value = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    let e = (-1.0f64).exp();
    assert!((value("q") - 2.0 * e).abs() < 1e-5, "q = {}", value("q"));
    assert!((value("s") - e).abs() < 1e-5, "s = {}", value("s"));
    assert!((value("f") + 2.0 * e).abs() < 1e-5, "f = {}", value("f"));
    assert!(
        (value("lossP") - 2.0 * e * e).abs() < 1e-5,
        "lossP = {}",
        value("lossP")
    );
}

/// A Newton iteration swinging across a root is caught as a circle
/// although it never lands on the same point twice.
#[test]
fn a_swing_across_a_root_is_read_as_a_circle() {
    // A signed square root from 1000: the tangent there is shallow, the
    // full step lands far on the other side, and the next comes back
    // near where it began, a little closer each time. The points agree
    // to a few digits and never to six, and fifty such swings ran the
    // budget out. Read as a circle, the steps are shortened and the
    // answer is 1.5 squared at t = 1.
    let result = compile(
        &parse_model(
            "model B \
               function root input Real x; output Real y; \
                 algorithm y := if x >= 0 then sqrt(x) else -sqrt(-x); end root; \
               Real dp(start = 1000); Real s(start = 0, fixed = true); \
             equation 0 = root(dp) - 0.5 - time; der(s) = dp; \
             annotation(experiment(StopTime = 1)); end B;",
        )
        .unwrap(),
    )
    .unwrap()
    .simulate()
    .expect("the swing is shortened and reaches the root");
    let dp = result.columns.iter().position(|c| c == "dp").unwrap();
    let last = result.rows.last().unwrap()[dp];
    assert!((last - 2.25).abs() < 1e-6, "dp = {last}");
}

/// A loop whose first row carries two states of 3e8 beside its
/// unknowns. A step of 1e-8 on `q` or `b` moves that row by less than
/// the rounding of its loud terms, so both columns read as zero there
/// and the matrix as singular, while the second row answers both
/// cleanly. Each entry read as zero in a row that loud is now asked
/// again from further away and kept where it reads the same from twice
/// the distance; this is the shape that refused the battery stacks
/// (`CCCV_Stack`). The answer is held to what the loud row's rounding
/// leaves: `q` is read through a sum of 3e8, so a few millionths. Red
/// with `OXIDELICA_NO_LOUD_ROW_LADDER=1` and `OXIDELICA_NO_FLOOR_NORM=1`
/// set for the run, on a singular Jacobian.
#[test]
fn a_column_lost_in_a_loud_row_is_read_from_further_away() {
    let source = "model L Real s1(start = 3e8, fixed = true); \
         Real s2(start = 3e8 + 1, fixed = true); Real q(start = 0.1); Real b(start = 0.1); \
         equation der(s1) = 0; der(s2) = 0; s1 + q = s2 + b*b; q*q + b = 2; \
         annotation(experiment(StopTime = 1)); end L;";
    let result = run_on(source, SolverMethod::Dopri45).expect("runs");
    let b = result.columns.iter().position(|c| c == "b").unwrap();
    let last = result.rows.last().unwrap()[b];
    // (1 + b^2)^2 + b = 2, solved to the last digit outside.
    assert!((last - 0.481_815_589_154_913_2).abs() < 1e-4, "b = {last}");
}

/// A port left open by the level above is owed a zero for its flow,
/// and a part that reads that flow in a product - the power through
/// the axis, `axis.f*der(axis.s)` - has used the flow, not given it.
/// Counted as spoken for, the zero was withheld and the model was one
/// equation short.
#[test]
fn a_flow_read_in_a_product_still_takes_the_open_ports_zero() {
    let result = run("model Pw2 \
           connector Flange Real s; flow Real f; end Flange; \
           model Spring Flange a; Flange b; \
           equation a.f = 10*(a.s - b.s); 0 = a.f + b.f; end Spring; \
           model Mass Flange a; Real v(start = 0, fixed = true); \
           equation der(a.s) = v; der(v) = a.f; end Mass; \
           model Part Flange axis; Flange b; Spring spring; Real p; \
           equation connect(spring.a, axis); connect(spring.b, b); \
             p = axis.f*der(axis.s); end Part; \
           Part part; \
           Mass m(a.s(start = 1, fixed = true)); \
         equation connect(part.b, m.a); \
           annotation(experiment(StopTime = 1)); \
         end Pw2;");
    let f = result
        .columns
        .iter()
        .position(|c| c == "part.axis.f")
        .unwrap();
    let s = result.columns.iter().position(|c| c == "m.a.s").unwrap();
    for row in &result.rows {
        assert!(row[f].abs() < 1e-12, "part.axis.f = {}", row[f]);
    }
    // Nothing pulls on the open axis, so the mass does not move.
    let last = result.rows.last().unwrap();
    assert!((last[s] - 1.0).abs() < 1e-9, "m.a.s(1) = {}", last[s]);
}

#[test]
fn a_constraining_clause_modifies_what_redeclares_it() {
    // MLS 7.3.2: `constrainedby Base(n = n)` modifies the declaration
    // and every redeclaration of it. The logical clocks of the
    // library hand their input count to the combinator that way, and
    // dropped, the combinator kept its default of none and its sum of
    // inputs was zero.
    let result = run("model M \
           partial block Base parameter Integer n = 0; \
             parameter Real u[n]; output Real y; end Base; \
           block Sum extends Base; equation y = sum(u); end Sum; \
           block Outer parameter Integer n = 2; \
             replaceable Base comb(u = fill(1.5, n)) constrainedby Base(n = n); \
           end Outer; \
           block Two extends Outer(redeclare Sum comb); end Two; \
           Two two; \
           Real y = two.comb.y; \
           annotation(experiment(StopTime = 0.1, Interval = 0.1)); \
         end M;");
    let last = result.rows.len() - 1;
    let y = result.rows[last][result.columns.iter().position(|c| c == "y").unwrap()];
    assert!((y - 3.0).abs() < 1e-12, "y = {y}");
}

/// A block that cannot be evaluated where it starts is tried again with
/// its zero starts moved, and the refusal says what those tries met.
///
/// `ThreeSprings` was read for a shift as a division by a spring
/// length that starts at zero - and the retries had already got past
/// that, onto a Newton solve that would not settle. The refusal kept
/// only the first try. Here `x + 1/y = 0` with `y = x` has no real
/// root: from zero the quotient is infinite, and from every start the
/// retries give the Newton direction stops descending.
#[test]
fn a_block_retried_from_moved_starts_says_what_the_retries_met() {
    let refused = compile(
        &parse_model(
            "model Z Real x(start = 0); Real y(start = 0); \
             equation x + 1/y = 0; y = x; \
             annotation(experiment(StopTime = 1, Interval = 0.5)); end Z;",
        )
        .unwrap(),
    )
    .and_then(|model| model.simulate())
    .expect_err("there is no real root to find")
    .to_string();
    assert!(
        refused.starts_with("the Newton direction of algebraic loop"),
        "{refused}"
    );
    assert!(
        refused.contains(
            "this from its zero starts moved to 1000, after its own start was refused on \
             `x + (1 / y) = 0` of algebraic loop is inf at t = 0 and it was refused from \
             0.000001 on the Newton direction"
        ),
        "{refused}"
    );
}

#[test]
fn a_port_drawn_by_a_part_of_its_own_class_still_carries_no_flow_outward() {
    // A multibody joint draws each of its frames with a shape whose
    // modifier reads the frame, `Shape s(r = m.r)`. That binding is an
    // equation of `s` by origin, and the port's owner is `j`, so the
    // flattener read it as the level above speaking about `j.m` and
    // withheld the zero owed to the flow through a frame nobody
    // connects. Six equations a frame went missing, and the analytic
    // loops of the multibody library - `CylinderBase`,
    // `PlanarLoops_analytic`, the `EngineV6_analytic` pair - were
    // refused as unbalanced.
    let result = run("package P \
           connector Fr Real r; flow Real f; end Fr; \
           model Shape input Real r; end Shape; \
           model Part Fr a; Fr b; equation a.r = b.r; a.f + b.f = 0; end Part; \
           model J Fr a; Fr m; Part p; Shape s(r = m.r); \
           equation connect(a, p.a); connect(p.b, m); end J; \
           model Src Fr c; equation c.r = sin(time); end Src; \
           model M Src src; J j; \
           equation connect(src.c, j.a); \
             annotation(experiment(StopTime = 1)); end M; \
         end P;");
    // The open frame carries nothing, so neither does the frame the
    // source drives.
    let f = result.columns.iter().position(|c| c == "src.c.f").unwrap();
    let last = result.rows.last().unwrap();
    assert!(last[f] == 0.0, "src.c.f = {}", last[f]);
}

/// What only a `when` assigns does not move between events, so a
/// reduction that needs its derivative is supplied a zero rather than
/// refusing the model: `x = time + T0` differentiates to `der(x) = 1`.
/// No state is demoted on that zero, since `T0` is no unknown of the
/// reduction. The guard gives the old refusal back for this thread.
#[test]
fn what_only_a_when_assigns_is_still_under_differentiation() {
    let source = "model WS Real T0(start = 0); Real x(start = 0); Real v; \
         equation when time > 0.5 then T0 = time; end when; \
         der(x) = v; x = time + T0; \
         annotation(experiment(StopTime = 1)); end WS;";
    let result = run(source);
    let v = result.columns.iter().position(|c| c == "v").unwrap();
    for row in &result.rows {
        assert!((row[v] - 1.0).abs() < 1e-9, "v = {}", row[v]);
    }
    let model = parse_model(source).unwrap();
    let error = {
        let _guard = oxidelica_sim::refuse_when_still_here();
        compile(&model).unwrap_err()
    };
    assert!(
        error.0.contains("no equation determines `T0`"),
        "{}",
        error.0
    );
}

/// A walk's reason does not replace what the block found first.
///
/// `PumpingSystem` refused on the IF97 viscosity's complaint about a
/// density of `NaN`, and the division that made the `NaN` - the
/// internal energy over an empty reservoir's zero mass - had been
/// assembled one line earlier and was thrown away. Two shifts went on
/// finding it again. Here `u` is `U/m` with `m` at zero and the walked
/// guard is what notices; the refusal names both.
#[test]
fn a_walk_complaint_keeps_the_fault_the_block_found_first() {
    let refused = compile(
        &parse_model(
            "model Q \
               function guard \
                 input Real u; output Real y; \
                 protected Real a; \
                 algorithm \
                   assert(u > 1.0, \"guard: u must exceed one\"); \
                   a := u; \
                   while a < 10.0 loop a := a + 1.0; end while; \
                   y := u * u - 4.0; \
               end guard; \
               Real U(start = 0, fixed = true); Real m(start = 0, fixed = true); \
               Real u; Real x; \
             equation der(U) = 0; der(m) = 1; U = m * u; \
               guard(x + u) + x + 3.0 = 0; \
             annotation(experiment(StopTime = 1, Interval = 0.5)); end Q;",
        )
        .unwrap(),
    )
    .expect_err("the block reads a NaN from the division by the zero mass")
    .to_string();
    assert!(refused.contains("could not be walked"), "{refused}");
    assert!(refused.contains("divides by"), "{refused}");
    assert!(
        refused.contains("`m`") || refused.contains("m`, which is zero"),
        "{refused}"
    );
}

#[test]
fn a_preferred_state_named_under_no_der_becomes_a_candidate_under_the_swap() {
    // `p` is preferred and nothing names `der(p)`, so without the swap
    // it is no candidate for a state at all. With it, `p$sw = der(p)`
    // stands among the equations and index reduction weighs `p` against
    // `m`. Whichever it keeps, the answer is m = 2*exp(-t), p half of it,
    // and the minted name carries der(p) = -p.
    let source = "model SW Real m(start = 2, fixed = true); \
         Real p(stateSelect = StateSelect.prefer); \
         equation der(m) = -m; m = 2 * p; \
         annotation(experiment(StopTime = 1.0, Interval = 0.5)); end SW;";
    let model = parse_model(source).unwrap();
    let off = compile(&model).unwrap().simulate().unwrap();
    assert!(!off.columns.iter().any(|c| c == "p$sw"));
    let on = compile_with_state_swap(&model).unwrap().simulate().unwrap();
    let value = |name: &str| {
        let index = on.columns.iter().position(|c| c == name).unwrap();
        on.rows.last().unwrap()[index]
    };
    let e = (-1.0f64).exp();
    assert!((value("p") - e).abs() < 1e-5, "p = {}", value("p"));
    assert!((value("p$sw") + e).abs() < 1e-5, "p$sw = {}", value("p$sw"));
}

#[test]
fn a_run_past_its_newton_count_is_refused_and_says_so() {
    // The count of the whole run, not of one interval: a loop that
    // needs Newton at every point runs out of a ceiling of three.
    let model = parse_model(
        "model N Real x; equation x^3 + x = time + 1; \
         annotation(experiment(StopTime = 1.0, Interval = 0.1)); end N;",
    )
    .unwrap();
    let mut compiled = compile(&model).unwrap();
    compiled.max_newton_total = 3;
    let refused = compiled.simulate().unwrap_err().to_string();
    assert!(
        refused.contains("Newton iterations in the whole run"),
        "{refused}"
    );
    // And it says when, so the place is read off the refusal rather
    // than found by cutting the horizon in halves.
    assert!(refused.contains(", the last at t = "), "{refused}");
    // Unbounded by default, the same model runs.
    assert!(compile(&model).unwrap().simulate().is_ok());
}

#[test]
fn a_run_that_stands_still_past_its_stall_count_is_refused_and_says_so() {
    // Newton takes more than one iteration at a time it has not yet
    // got past, so a stall count of zero refuses at the first point;
    // a generous one lets the same run reach its end.
    let model = parse_model(
        "model N Real x; equation x^3 + x = time + 1; \
         annotation(experiment(StopTime = 1.0, Interval = 0.1)); end N;",
    )
    .unwrap();
    let mut compiled = compile(&model).unwrap();
    compiled.max_newton_stalled = 0;
    let refused = compiled.simulate().unwrap_err().to_string();
    assert!(refused.contains("without getting past t ="), "{refused}");
    let mut compiled = compile(&model).unwrap();
    compiled.max_newton_stalled = 1000;
    assert!(compiled.simulate().is_ok());
}

#[test]
fn a_run_that_walks_too_many_bodies_standing_still_is_refused_and_says_so() {
    // The residual calls a body the run walks, so every Newton iteration
    // is a walk or more; a walk window of zero refuses at the first point
    // the loop is solved at, and the same model runs unbounded.
    let model = parse_model(
        "model W \
           function f input Real x; output Real y; \
             protected Real k; \
             algorithm y := x^3 + x; k := 0; \
               while k < abs(x) loop k := k + 1; end while; \
           end f; \
           Real x; equation f(x) = time + 1; \
           annotation(experiment(StopTime = 1.0, Interval = 0.1)); end W;",
    )
    .unwrap();
    let mut compiled = compile(&model).unwrap();
    compiled.max_walks_stalled = 0;
    let refused = compiled.simulate().unwrap_err().to_string();
    assert!(refused.contains("walked more than 0 bodies"), "{refused}");
    assert!(compile(&model).unwrap().simulate().is_ok());
}

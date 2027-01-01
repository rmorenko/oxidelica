//! What a system of equations comes to when it is run.

use super::shared::*;
use oxidelica_parser::parse_model;
use oxidelica_sim::{compile, SimResult, SolverMethod};

#[test]
fn decay_matches_analytic() {
    let result = run("model D parameter Real a = 1.0; Real x(start = 1.0); \
         equation der(x) = -a*x; \
         annotation(experiment(StopTime=5.0, Interval=0.001, Tolerance=1e-12)); end D;");
    let last = result.rows.last().unwrap();
    let t = last[0];
    let x = last[1];
    assert!((t - 5.0).abs() < 1e-12);
    assert!(
        (x - (-5.0f64).exp()).abs() < 1e-9,
        "x(5)={x}, expected e^-5"
    );
}

#[test]
fn a_field_modifier_from_the_site_beats_the_inherited_records_own() {
    // `Data` extends a record declaring `Inner f(P = 0)`, and the model
    // writes `d(f(P = 180))`. The branch is chosen on `q = d.f.P`: with
    // the site's 180 the state decays, with the inner 0 it stands
    // still. This is the machines' `frictionParameters(PRef = 180)`,
    // which chose the branch for no friction at all.
    let result = run("model R record Inner parameter Real P = 0; end Inner; \
         record Base parameter Inner f(P = 0); end Base; \
         record Data extends Base; end Data; \
         parameter Data d(f(P = 180)); parameter Real q = d.f.P; \
         Real x(start = 1, fixed = true); \
         equation if q <= 0 then der(x) = 0; else der(x) = -x; end if; \
         annotation(experiment(StopTime = 1, Interval = 0.1)); end R;");
    let x = result.rows.last().unwrap()[1];
    assert!((x - (-1.0f64).exp()).abs() < 1e-4, "x(1) = {x}");
}

#[test]
fn pendulum_conserves_energy() {
    let result = run("model P parameter Real g = 9.81; parameter Real L = 1.0; \
         Real phi(start = 0.7); Real w(start = 0.0); \
         equation der(phi) = w; der(w) = -(g/L)*sin(phi); \
         annotation(experiment(StopTime=10.0, Interval=0.001, Tolerance=1e-12)); end P;");
    let energy = |row: &Vec<f64>| {
        let (phi, w) = (row[1], row[2]);
        0.5 * w * w + 9.81 * (1.0 - phi.cos())
    };
    let e0 = energy(&result.rows[0]);
    let e_end = energy(result.rows.last().unwrap());
    assert!(
        ((e_end - e0) / e0).abs() < 1e-9,
        "energy drifted: {e0} -> {e_end}"
    );
}

#[test]
fn if_expression_saturates() {
    // Saturation: y = clamp(x, -1, 1); x grows linearly from 0 to 2.
    let result = run("model S Real x(start = 0.0); Real y; \
         equation der(x) = 1; y = if x > 1 then 1 elseif x < -1 then -1 else x; \
         annotation(experiment(StopTime=2.0, Interval=0.01)); end S;");
    let mid = &result.rows[result.rows.len() / 2]; // t=1: y == x == 1
    let last = result.rows.last().unwrap(); // t=2: x=2, y=1
    assert!((mid[2] - 1.0).abs() < 1e-6, "y(1)={}", mid[2]);
    assert!((last[1] - 2.0).abs() < 1e-9, "x(2)={}", last[1]);
    assert!((last[2] - 1.0).abs() < 1e-12, "y(2)={}", last[2]);
}

#[test]
fn evaluates_booleans_and_relations() {
    let result = run("model B Real y; Real r; equation \
         y = if true and not false or false then 1 else 0; \
         r = (if 1 < 2 then 1 else 0) + (if 2 <= 2 then 1 else 0) \
           + (if 3 > 2 then 1 else 0) + (if 2 >= 3 then 0 else 1) \
           + (if 1 == 1 then 1 else 0) + (if 1 <> 2 then 1 else 0); \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end B;");
    let names = &result.columns;
    let y_idx = names.iter().position(|n| n == "y").unwrap();
    let r_idx = names.iter().position(|n| n == "r").unwrap();
    assert_eq!(result.rows[0][y_idx], 1.0);
    assert_eq!(result.rows[0][r_idx], 6.0);
}

#[test]
fn compile_error_paths() {
    // Parameter without a value.
    assert!(
        compile_err("model M parameter Real p; Real x; equation x = 1; end M;")
            .contains("has no value")
    );
    // Parameter cycle: neither is missing, they wait on each other.
    assert!(compile_err(
        "model M parameter Real a = b; parameter Real b = a; Real x; equation x = 1; end M;"
    )
    .contains("wait on each other"));
    // A name nothing declares is named outright rather than being
    // called a cycle it is not.
    let missing = compile_err("model M parameter Real a = nowhere; Real x; equation x = 1; end M;");
    assert!(missing.contains("`nowhere`"), "{missing}");
    // A call nothing worked out is the other cause, and it waits on
    // nobody: a parameter written as a function of literals names no
    // free variable at all, so calling that a cycle names a shape the
    // model does not have. The call is what is said instead.
    let standing =
        compile_err("model M parameter Real a = nowhere(1, 2); Real x; equation x = 1; end M;");
    assert!(standing.contains("nothing works out"), "{standing}");
    assert!(standing.contains("`nowhere`"), "{standing}");
    // der of a parameter.
    assert!(
        compile_err("model M parameter Real p = 1; equation der(p) = 1; end M;")
            .contains("continuous")
    );
    // der on both sides states neither: the equation is solved rather
    // than stepped with, and `y = 1` makes both derivatives nothing.
    assert!(compile(
        &parse_model("model M Real x; Real y; equation der(x) = der(y); y = 1; end M;").unwrap()
    )
    .is_ok());
    // Two equations for one state.
    assert!(
        compile_err("model M Real x; equation der(x) = 1; der(x) = 2; end M;")
            .contains("two equations")
    );
    // Two equations for one algebraic unknown: unbalanced.
    assert!(compile_err("model M Real y; equation y = 1; y = 2; end M;").contains("unbalanced"));
    // A state with an extra algebraic equation: unbalanced. The fold
    // of variables held still takes `x = 2` first, so the refusal
    // comes from `der(x) = 1` turned into `0 = 1`, and names `x`.
    let said = compile_err("model M Real x; equation der(x) = 1; x = 2; end M;");
    assert!(said.contains("unbalanced"), "{said}");
    assert!(said.contains("x held fixed"), "{said}");

    // The refusal names what nothing determines, not every unknown of
    // the model. The counts alone stand for many different illnesses,
    // and a survey of a library cannot tell them apart until the
    // refusal says which name is missing its equation.
    let said = compile_err("model M Real y; Real z; equation y = 1; end M;");
    assert!(said.contains("nothing determines z"), "{said}");
    // Too many equations instead: the equation with nothing left to
    // solve for is the one to name. Two equations on one unknown are
    // caught earlier, as a model whose extra equation constrains no
    // state, so this asks for a model that is unbalanced the other way.
    let said = compile_err("model M Real y; equation y = 1; y + 1 = 2; end M;");
    assert!(said.contains("nothing is left for"), "{said}");
    // And the equation is written out, not reduced to a phrase. The
    // machine models of the library refused with `nothing is left for
    // its limit = 0`, which names no equation at all: the shortened
    // spelling belongs to a bound's message and turns a sum into
    // "its limit".
    let said = compile_err("model M Real y; equation y = 1; y + y = 2; end M;");
    assert!(!said.contains("its limit"), "{said}");
    assert!(said.contains("y + y = 2"), "{said}");

    // der inside an algebraic expression is read where it stands.
    assert!(compile(
        &parse_model("model M Real x; Real y; equation der(x) = 1; y = der(x) + 1; end M;")
            .unwrap()
    )
    .is_ok());
    // Reference to an undeclared variable.
    assert!(
        compile_err("model M Real x; equation x = 1; q = 2; end M;").contains("unknown variable")
    );
    // Error in a start expression, named where it is first read.
    assert!(
        compile_err("model M Real x(start = q); equation der(x) = 1; end M;")
            .contains("the start of `x` is `q`")
    );
}

#[test]
fn expressions_are_checked_before_anything_runs() {
    // Names and functions are resolved while compiling, so none of
    // these can reach a solver: an unknown variable, an unknown
    // function, and a built-in given the wrong number of arguments.
    assert!(compile_err("model M Real y; equation y = z + 1; end M;").contains("unknown variable"));
    assert!(
        compile_err("model M Real y; equation y = frob(1); end M;").contains("unknown function")
    );
    assert!(compile_err("model M Real y; equation y = sin(1, 2); end M;").contains("argument"));
}

#[test]
fn false_branches_of_relations_and_logic() {
    let result = run("model B Real r; Real y; equation \
         r = (if 2 < 1 then 1 else 0) + (if 3 <= 2 then 1 else 0) \
           + (if 2 > 3 then 1 else 0) + (if 3 >= 2 then 1 else 0) \
           + (if 1 == 2 then 1 else 0) + (if 1 <> 1 then 1 else 0); \
         y = (if false or false then 1 else 0) + (if false and true then 1 else 0) \
           + (if not true then 1 else 0) + (if false then 1 else 0); \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end B;");
    let r_idx = result.columns.iter().position(|n| n == "r").unwrap();
    let y_idx = result.columns.iter().position(|n| n == "y").unwrap();
    assert_eq!(result.rows[0][r_idx], 1.0); // only >= holds
    assert_eq!(result.rows[0][y_idx], 0.0); // all false branches
}

#[test]
fn normal_runs_do_not_terminate() {
    let result = run("model N Real x(start = 0.0); equation der(x) = 1; \
         when x > 100 then terminate(\"never\"); end when; \
         annotation(experiment(StopTime=1.0, Interval=0.1)); end N;");
    assert!(result.terminated.is_none());
    assert!((result.rows.last().unwrap()[0] - 1.0).abs() < 1e-9);
}

#[test]
fn rc_circuit_from_components_matches_analytic() {
    // The full M2 pipeline: connectors, extends, connect, flattening,
    // matching. c.v(t) = V * (1 - e^(-t / (R*C))).
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/rc_circuit.mo"),
    )
    .unwrap();
    let result = compile(&parse_model(&source).unwrap())
        .unwrap()
        .simulate()
        .unwrap();
    let cv = result.columns.iter().position(|c| c == "c.v").unwrap();
    let last = result.rows.last().unwrap();
    let analytic = 1.0 - (-last[0] / (100.0 * 0.001)).exp();
    assert!(
        (last[cv] - analytic).abs() < 1e-9,
        "c.v = {}, analytic = {analytic}",
        last[cv]
    );
}

#[test]
fn a_named_integral_power_has_its_polynomial_rate_at_zero_and_away() {
    // Reduced from DemonstrateLightning: retain a named exponent and
    // an explicit derivative, rather than substituting a literal.
    for power in [1, 2, 5] {
        let source = format!(
            "model NamedPower parameter Integer m={power}; Real y; Real dy; \
             equation y=time^m; dy=der(y); \
             annotation(experiment(StopTime=1, Interval=0.25)); end NamedPower;"
        );
        let result = run(&source);
        let y = result.columns.iter().position(|name| name == "y").unwrap();
        let dy = result.columns.iter().position(|name| name == "dy").unwrap();
        for row in &result.rows {
            let time = row[0];
            assert!((row[y] - time.powi(power)).abs() < 1e-12);
            assert!(
                (row[dy] - f64::from(power) * time.powi(power - 1)).abs() < 1e-12,
                "m={power}, t={time}, dy={}",
                row[dy]
            );
        }
    }
}

#[test]
fn index2_dae_tracks_the_constraint() {
    // q = time^2 with der(q) = z: the constraint must be
    // differentiated once (Pantelides) to expose z; z = 2t follows.
    let result = run(
        "model D Real z; Real q(start = 0); equation der(q) = z; q = time ^ 2; \
         annotation(experiment(StopTime=1.0, Interval=0.01, Tolerance=1e-10)); end D;",
    );
    let last = result.rows.last().unwrap();
    let q_idx = result.columns.iter().position(|c| c == "q").unwrap();
    let z_idx = result.columns.iter().position(|c| c == "z").unwrap();
    assert!((last[q_idx] - 1.0).abs() < 1e-6, "q(1) = {}", last[q_idx]);
    assert!((last[z_idx] - 2.0).abs() < 1e-4, "z(1) = {}", last[z_idx]);
}

#[test]
fn index3_cartesian_pendulum_matches_angle_form() {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/cartesian_pendulum.mo"),
    )
    .unwrap();
    let cart = compile(&parse_model(&source).unwrap())
        .unwrap()
        .simulate()
        .unwrap();
    let x_idx = cart.columns.iter().position(|c| c == "x").unwrap();
    let y_idx = cart.columns.iter().position(|c| c == "y").unwrap();
    // The length constraint holds throughout.
    let worst = cart
        .rows
        .iter()
        .map(|r| (r[x_idx] * r[x_idx] + r[y_idx] * r[y_idx] - 1.0).abs())
        .fold(0.0f64, f64::max);
    assert!(worst < 1e-6, "constraint violation {worst}");
    // Cross-check against the angle formulation of the same pendulum.
    let angle = run("model P parameter Real g = 9.81; parameter Real L = 1.0; \
         Real phi(start = 0.7); Real w(start = 0.0); Real x; Real y; \
         equation der(phi) = w; der(w) = -(g/L)*sin(phi); \
         x = L * sin(phi); y = -L * cos(phi); \
         annotation(experiment(StopTime=10.0, Interval=0.001, Tolerance=1e-10)); end P;");
    let ax = angle.columns.iter().position(|c| c == "x").unwrap();
    let ay = angle.columns.iter().position(|c| c == "y").unwrap();
    let (cl, al) = (cart.rows.last().unwrap(), angle.rows.last().unwrap());
    assert!(
        (cl[x_idx] - al[ax]).abs() < 1e-4 && (cl[y_idx] - al[ay]).abs() < 1e-4,
        "cartesian ({}, {}) vs angle ({}, {})",
        cl[x_idx],
        cl[y_idx],
        al[ax],
        al[ay]
    );
}

#[test]
fn plan_summary_describes_stages() {
    let compiled =
        compile(&parse_model("model P Real x; Real y; equation x = 2; y = x + 1; end P;").unwrap())
            .unwrap();
    let plan = compiled.plan_summary();
    assert_eq!(plan.len(), 2);
    assert!(plan.iter().all(|line| line.starts_with("explicit")));
}

#[test]
fn dummy_derivatives_demote_a_state_and_keep_the_constraint_exact() {
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/cartesian_pendulum.mo"),
    )
    .unwrap();
    let compiled = compile(&parse_model(&source).unwrap()).unwrap();
    // Index reduction demoted one position and one velocity: four
    // states became two, and their derivatives became dummies.
    assert_eq!(compiled.states, vec!["x", "vx"]);
    assert!(compiled.algebraics.contains(&"der(y)".to_string()));
    assert!(compiled.algebraics.contains(&"der(vy)".to_string()));

    // The constraint is solved, not stabilized: its residual stays
    // at solver tolerance instead of drifting with time.
    let result = compiled.simulate().unwrap();
    let x = result.columns.iter().position(|c| c == "x").unwrap();
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    let violation = |row: &Vec<f64>| (row[x] * row[x] + row[y] * row[y] - 1.0).abs();
    let early = result.rows[result.rows.len() / 10..result.rows.len() / 5]
        .iter()
        .map(violation)
        .fold(0.0f64, f64::max);
    let late = result.rows[result.rows.len() * 4 / 5..]
        .iter()
        .map(violation)
        .fold(0.0f64, f64::max);
    assert!(late < 1e-8, "late violation {late}");
    assert!(late < 100.0 * early.max(1e-12), "drift: {early} -> {late}");
}

/// An open star in miniature: three phase currents built from two
/// space-phasor states and a zero sequence `z`, and the star saying
/// they sum to zero. The constraint names no state, so its own slope
/// weighs `a`, `b` and `z` all at zero; only through the definitions
/// does it read `3*z` and nothing of the other two. Taken from the
/// tie by the order of the walk it demoted `a`, which the star does
/// not determine, and the block was refused as underdetermined. With
/// the candidates the star does not determine dropped from the tie,
/// only `z` is left.
#[test]
fn a_constraint_reaching_its_states_only_through_definitions_demotes_the_one_it_determines() {
    let result = run(
        "model T1 Real a(start = 0); Real b(start = 0); Real z(start = 0); \
         Real v0; Real vs; Real i1; Real i2; Real i3; \
         equation der(a) = sin(time) - a; der(b) = cos(time) - b; \
         0.1 * der(z) = v0; v0 = vs; \
         i1 = a + z; i2 = -0.5 * a + 0.8660254037844386 * b + z; \
         i3 = -0.5 * a - 0.8660254037844386 * b + z; i1 + i2 + i3 = 0; \
         annotation(experiment(StopTime=1.0, Interval=0.01)); end T1;",
    );
    let last = result.rows.last().unwrap();
    let column = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    // der(a) = sin(t) - a from a(0) = 0 closes to (sin t - cos t + e^-t)/2.
    let exact = (1f64.sin() - 1f64.cos() + (-1f64).exp()) / 2.0;
    assert!(
        (last[column("a")] - exact).abs() < 1e-5,
        "a = {}",
        last[column("a")]
    );
    assert!(last[column("z")].abs() < 1e-9, "z = {}", last[column("z")]);
}

/// The same star, with a source in one phase that a ramp drives: its
/// value is written with `time < 0.5`, which the compiler turns into a
/// clock of its own before index reduction weighs the candidates. With
/// the clock missing from what the weighing reads, the source could
/// not be worked out, no candidate had a joint weight, and the tie went
/// to the order of the walk again - the machine with a current-fed
/// field in `SMEE_Generator_Polyphase` is the whole family.
#[test]
fn a_tie_read_through_a_ramp_still_demotes_the_state_the_constraint_determines() {
    let result = run(
        "model T2 Real a(start = 0); Real b(start = 0); Real z(start = 0); \
         Real v0; Real vs; Real s; Real i1; Real i2; Real i3; \
         equation der(a) = sin(time) - a; der(b) = cos(time) - b; \
         0.1 * der(z) = v0; v0 = vs; \
         s = if time < 0.5 then 0 else 0.3 * (time - 0.5); \
         i1 = a + z + s; i2 = -0.5 * a + 0.8660254037844386 * b + z; \
         i3 = -0.5 * a - 0.8660254037844386 * b + z; i1 + i2 + i3 = 0; \
         annotation(experiment(StopTime=1.0, Interval=0.01)); end T2;",
    );
    let last = result.rows.last().unwrap();
    let column = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let exact = (1f64.sin() - 1f64.cos() + (-1f64).exp()) / 2.0;
    assert!(
        (last[column("a")] - exact).abs() < 1e-5,
        "a = {}",
        last[column("a")]
    );
    // The star holds 3 z + s = 0, and s has ramped to 0.15.
    assert!(
        (last[column("z")] + 0.05).abs() < 1e-6,
        "z = {}",
        last[column("z")]
    );
}

#[test]
fn a_constraint_of_every_shape_is_differentiated() {
    // Index reduction differentiates the constraint, and the
    // walker that puts the derivatives back has every shape to
    // step through on the way.
    let source = "model M parameter Real g = 9.81; Real x(start = 1); Real y(start = 0); Real vx(start = 0); Real vy(start = 0); Real lam; equation der(x) = vx; der(y) = vy; der(vx) = lam * x; der(vy) = lam * y - g; sqrt(x * x + y * y) * (if true then 1 else 2) * (if x > -2 and not (y > 9) or false then 1 else 0) = 1; annotation(experiment(StopTime = 1, Interval = 0.01, Tolerance = 1e-10)); end M;";
    let model = parse_model(source).unwrap();
    let result = compile(&model).unwrap().simulate().unwrap();
    let index = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    // Whatever it was written as, it is still a pendulum on a
    // string of length one.
    for row in &result.rows {
        let (x, y) = (row[index("x")], row[index("y")]);
        assert!(
            (x.hypot(y) - 1.0).abs() < 1e-6,
            "t = {}: length {}",
            row[0],
            x.hypot(y)
        );
    }
}

#[test]
fn a_redeclared_controller_changes_the_steady_state() {
    // The example file ships a proportional drive and a derived model
    // that redeclares the controller as a PI. Loading the file as a
    // library reaches both.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let library = std::fs::read_to_string(root.join("lib/Oxidelica.mo")).unwrap();
    let example = std::fs::read_to_string(root.join("examples/pi_drive.mo")).unwrap();
    let run_top = |source: &str| {
        let model = oxidelica_parser::parse_model_with_libraries(
            &[library.clone(), example.clone()],
            source,
        )
        .unwrap();
        compile(&model).unwrap().simulate().unwrap()
    };

    // Proportional only: a gain of 5 on a unit-gain plant leaves
    // 1/(1+5) of the setpoint as a standing error.
    let plain = run_top(
        "model Plain ProportionalDrive drive; Real y; equation y = drive.y; \
         annotation(experiment(StopTime = 6.0, Interval = 0.01, Tolerance = 1e-9)); end Plain;",
    );
    let y = plain.columns.iter().position(|c| c == "y").unwrap();
    assert!((plain.rows.last().unwrap()[y] - 5.0 / 6.0).abs() < 1e-6);

    // With the PI redeclared in, the offset is gone.
    let tuned = run_top(
        "model Tuned PIDrive drive; Real y; equation y = drive.y; \
         annotation(experiment(StopTime = 6.0, Interval = 0.01, Tolerance = 1e-9)); end Tuned;",
    );
    let y = tuned.columns.iter().position(|c| c == "y").unwrap();
    assert!((tuned.rows.last().unwrap()[y] - 1.0).abs() < 1e-4);
}

#[test]
fn the_numeric_builtins_follow_their_definitions() {
    // ceil/floor/integer, div/mod/rem - checked at runtime and in
    // the compile-time path, both against the spec definitions.
    let result = run(
        "model N Real u; Real a; Real b; Real c; Real d; Real e; Real f; \
         equation u = 3 * sin(time); \
         a = ceil(u); b = floor(u); c = integer(u); \
         d = div(u, 2.0); e = mod(u, 2.0); f = rem(u, 2.0); \
         annotation(experiment(StopTime = 3.0, Interval = 0.05)); end N;",
    );
    let index = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    for row in &result.rows {
        let u = row[index("u")];
        assert_eq!(row[index("a")], u.ceil());
        assert_eq!(row[index("b")], u.floor());
        assert_eq!(row[index("c")], u.floor());
        assert_eq!(row[index("d")], (u / 2.0).trunc());
        assert_eq!(row[index("e")], u - (u / 2.0).floor() * 2.0);
        assert_eq!(row[index("f")], u - (u / 2.0).trunc() * 2.0);
    }
    // Their derivatives are flat almost everywhere: a staircase as
    // a state source integrates without complaint.
    let stepped = run("model S Real x(start = 0, fixed = true); \
         equation der(x) = floor(time) - floor(time); \
         annotation(experiment(StopTime = 1.0, Interval = 0.1)); end S;");
    assert!(stepped.rows.last().unwrap()[1].abs() < 1e-12);
}

#[test]
fn asserts_stop_the_run_with_their_message() {
    // Holding: the run completes.
    let fine = run("model A Real u; equation u = sin(time); \
         assert(u < 2.0, \"cannot happen\"); \
         annotation(experiment(StopTime = 1.0, Interval = 0.1)); end A;");
    assert!(fine.terminated.is_none());

    // Violated: the run stops at the crossing and names the check.
    let model = parse_model(
        "model B Real u; equation u = 3 * sin(time); \
         assert(u < 2.0, \"the input left its window\", AssertionLevel.error); \
         annotation(experiment(StopTime = 3.0, Interval = 0.01)); end B;",
    )
    .unwrap();
    let error = compile(&model).unwrap().simulate().unwrap_err().to_string();
    assert!(error.contains("the input left its window"), "{error}");
    assert!(error.contains("assertion failed at t = 0.73"), "{error}");

    // A check inside a function body, whose message is an input of
    // that body. There is no text to read where the body is written -
    // the message arrives with the call - so a message read for its
    // text too early stands as `?`, and the refusal names nothing.
    let model = parse_model(
        "model C \
         function checked \
           input Real p; input Real q; input String message; output Real d; \
         algorithm \
           d := p - q; assert(p >= q, message); \
         end checked; \
         Real x = checked(time, 1.0, \"pressure fell below saturation\"); \
         annotation(experiment(StopTime = 2.0, Interval = 0.1)); end C;",
    )
    .unwrap();
    let error = compile(&model).unwrap().simulate().unwrap_err().to_string();
    assert!(error.contains("pressure fell below saturation"), "{error}");

    // `block` is a class kind now.
    let block = run("block G Real y; equation y = 2 * time; \
         annotation(experiment(StopTime = 1.0, Interval = 0.5)); end G;");
    assert!((block.rows.last().unwrap()[1] - 2.0).abs() < 1e-12);
}

#[test]
fn the_compile_time_eval_matches_the_runtime_code() {
    // The same builtins exist twice: in `eval` for compile-time
    // folding and in `Code::run` for the solvers. Feeding them
    // through parameter bindings exercises the eval side; the
    // equations above covered the code side.
    let model = parse_model(
        "model M \
         parameter Real a = ceil(2.3) + floor(2.7) + integer(-1.5); \
         parameter Real b = div(-7, 2) + mod(-7, 2) + rem(-7, 2); \
         parameter Real c = abs(-3) + sign(-2) + sqrt(16) + min(1, 2) + max(1, 2); \
         parameter Real d = atan2(1, 1) + log10(100) + sinh(0) + cosh(0) + tanh(0); \
         parameter Real e = asin(1) + acos(1) + atan(0) + tan(0) + exp(0) + log(1); \
         Real x; equation x = a + b + c + d + e; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let value = |name: &str| {
        compiled
            .parameters
            .iter()
            .find(|(n, _)| n == name)
            .unwrap()
            .1
    };
    assert_eq!(value("a"), 3.0 + 2.0 + (-2.0));
    // div truncates toward zero, mod follows the floor, rem the
    // truncation: -3 + 1 + (-1).
    assert_eq!(value("b"), -3.0);
    assert_eq!(value("c"), 3.0 - 1.0 + 4.0 + 1.0 + 2.0);
    assert!((value("d") - (std::f64::consts::FRAC_PI_4 + 2.0 + 1.0)).abs() < 1e-12);
    assert!((value("e") - (std::f64::consts::FRAC_PI_2 + 1.0)).abs() < 1e-12);
}

#[test]
fn relations_and_logic_fold_at_compile_time() {
    // The comparison and boolean arms of the constant folder.
    let model = parse_model(
        "model M \
         parameter Boolean q = 1 < 2 and 2 <= 2 and 3 > 2 and 2 >= 2 \
           and 1 == 1 and 1 <> 2 or false; \
         parameter Real k = if q and not false then 7 else 9; \
         Real x; equation x = k; end M;",
    )
    .unwrap();
    let compiled = compile(&model).unwrap();
    let k = compiled
        .parameters
        .iter()
        .find(|(n, _)| n == "k")
        .unwrap()
        .1;
    assert_eq!(k, 7.0);
}

#[test]
fn time_is_available_in_equations() {
    let result = run("model T Real y; equation y = 2 * time; \
         annotation(experiment(StopTime=1.0, Interval=0.5)); end T;");
    let last = result.rows.last().unwrap();
    assert!((last[1] - 2.0).abs() < 1e-12);
}

#[test]
fn a_partition_sees_this_tick_of_the_one_it_reads() {
    // Two clocks that tick together at t = 0, 0.2, 0.4. The slow
    // partition reads the fast one, so it has to run second - a `when`
    // branch fires once per event, and one placed first would take the
    // value from the tick before. `noClock` is the same read with the
    // clock left to be inferred from elsewhere.
    let result = run(
        "model M Clock base = Clock(0.1); Clock slow = subSample(base, 2); \
         Real u; Real v; Real w; Real hv; Real hw; \
         equation u = previous(u) + interval(base); \
         v = subSample(u, 2) + interval(slow); \
         w = noClock(u) + interval(slow); \
         hv = hold(v); hw = hold(w); \
         annotation(experiment(StopTime = 0.2, Interval = 0.2)); end M;",
    );
    let index = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    // At t = 0.2 the base has ticked three times, so u is 0.3, and both
    // readers see that rather than the 0.1 left from t = 0.
    let last = result.rows.last().unwrap();
    assert!(
        (last[index("u")] - 0.3).abs() < 1e-12,
        "{}",
        last[index("u")]
    );
    for name in ["hv", "hw"] {
        assert!(
            (last[index(name)] - 0.5).abs() < 1e-12,
            "{name} = {}",
            last[index(name)]
        );
    }
}

#[test]
fn an_arrow_may_wait_a_tick_and_may_ask_for_a_reset_of_its_own() {
    // Which state the machine is in at each tick, read off the run.
    let states = |source: &str, column: &str| {
        let result = run(source);
        let index = result.columns.iter().position(|c| c == column).unwrap();
        let mut seen = Vec::new();
        let mut out = Vec::new();
        for row in &result.rows {
            if seen.contains(&row[0].to_bits()) {
                continue;
            }
            seen.push(row[0].to_bits());
            out.push(row[index]);
        }
        out
    };
    let machine = |arrow: &str| {
        format!(
            "model M block S Real n(start = 0); equation n = previous(n) + 1; end S; \
             Clock c = Clock(1); S a; S b; Real u; Real lamp; Real hl; \
             equation u = time; initialState(a); \
             transition(a, b, sample(u, c) > 2.5{arrow}); \
             lamp = if activeState(a) then 1 else 2; hl = hold(lamp); \
             annotation(experiment(StopTime = 6, Interval = 1)); end M;"
        )
    };
    // The condition turns at the tick where `u` reaches 3, and the
    // state it names takes over at the next one - that is what 17.3.4
    // calls an immediate arrow, and it is the default.
    assert_eq!(
        states(&machine(""), "hl"),
        vec![1.0, 1.0, 1.0, 1.0, 2.0, 2.0, 2.0]
    );
    // A delayed one keeps the answer for a tick and is taken on what it
    // kept, so everything happens one tick later and nothing else
    // changes.
    assert_eq!(
        states(&machine(", immediate = false"), "hl"),
        vec![1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 2.0]
    );

    // `reset` belongs to the arrow, not to the state it arrives at:
    // `k` is reached from `a` by an arrow that asks and from `b` by one
    // that does not, so its counter starts over the first time and
    // carries on the second.
    let reached = states(
        "model M block S Real n(start = 0); equation n = previous(n) + 1; end S; \
         Clock c = Clock(1); S a; S b; S k; Real hk; \
         equation initialState(a); \
         transition(a, k, a.n >= 1, reset = true); \
         transition(k, b, k.n >= 2, reset = true); \
         transition(b, k, b.n >= 1, reset = false); \
         hk = hold(k.n); \
         annotation(experiment(StopTime = 9, Interval = 1)); end M;",
        "hk",
    );
    assert_eq!(
        reached,
        vec![0.0, 0.0, 0.0, 0.0, 1.0, 2.0, 2.0, 2.0, 3.0, 3.0],
        "k was reset where the arrow did not ask"
    );
}

#[test]
fn a_declaration_may_ask_not_to_be_written_down() {
    // `HideResult` leaves a variable out of the results and changes
    // nothing else: it is solved for and read like any other, and what
    // reads it still gets the right number.
    let result = run("model M Real y; Real noise annotation(HideResult = true); \
         equation y = noise / 2; noise = 4 * time; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    assert_eq!(result.columns, vec!["time", "y"]);
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    assert_eq!(result.rows.last().unwrap()[y], 2.0);
}

#[test]
fn what_several_states_say_about_one_variable_is_one_definition() {
    // `v` is declared outside the states and written inside them. Each
    // has its say while it is the state in force, and where a state has
    // none - `Mute` writes nothing - the variable keeps what it held.
    let source = |second: &str| {
        format!(
            "model M block Sig outer output Real v; Real n(start = 0); \
             equation n = previous(n) + 1; v = n * 10; end Sig; \
             {second} \
             Clock c = Clock(1); inner Real v; Sig a; Other b; Real hv; \
             equation initialState(a); transition(a, b, a.n >= 2); \
             hv = hold(v); \
             annotation(experiment(StopTime = 5, Interval = 1)); end M;"
        )
    };
    let held = |second: &str| {
        let result = run(&source(second));
        let index = result.columns.iter().position(|c| c == "hv").unwrap();
        let mut seen = Vec::new();
        let mut out = Vec::new();
        for row in &result.rows {
            if seen.contains(&row[0].to_bits()) {
                continue;
            }
            seen.push(row[0].to_bits());
            out.push(row[index]);
        }
        out
    };
    // The second state says `-1` while it is in force.
    assert_eq!(
        held(
            "block Other outer output Real v; Real n(start = 0); \
             equation n = previous(n) + 1; v = -1; end Other;"
        ),
        vec![0.0, 0.0, 10.0, 20.0, -1.0, -1.0]
    );
    // Saying nothing, it leaves the variable at what the first left.
    assert_eq!(
        held("block Other Real n(start = 0); equation n = previous(n) + 1; end Other;"),
        vec![0.0, 0.0, 10.0, 20.0, 20.0, 20.0]
    );
}

#[test]
fn a_state_may_hold_a_machine_of_its_own() {
    // An outer machine of two states, one of which holds a machine of
    // two more. `work.out` says where the inner one is; the outer's
    // return arrow waits for it to have finished.
    let source = |arrow: &str| {
        format!(
            "model M block Leaf Real n(start = 0); equation n = previous(n) + 1; end Leaf; \
             block Inner Leaf p; Leaf q; Real out; \
             equation initialState(p); transition(p, q, p.n >= 2); \
             out = if activeState(p) then 1 else 2; end Inner; \
             block Idle Real n(start = 0); equation n = previous(n) + 1; end Idle; \
             Clock c = Clock(1); Idle rest; Inner work; Real hi; \
             equation initialState(rest); transition(rest, work, rest.n >= 2); \
             transition(work, rest, true{arrow}); \
             hi = hold(work.out); \
             annotation(experiment(StopTime = 12, Interval = 1)); end M;"
        )
    };
    let where_it_sat = |arrow: &str| {
        let result = run(&source(arrow));
        let outer = result.columns.iter().position(|c| c == "$state0").unwrap();
        let mut seen = Vec::new();
        let mut out = String::new();
        for row in &result.rows {
            if seen.contains(&row[0].to_bits()) {
                continue;
            }
            seen.push(row[0].to_bits());
            out.push(if row[outer] == 0.0 { 'r' } else { 'w' });
        }
        out
    };
    // The return arrow's condition is simply `true`, so without waiting
    // the outer machine leaves after one tick, over and over.
    assert_eq!(where_it_sat(""), "rrrrwrrrwrrrw");
    // Waiting, it stays until the machine inside has reached a state no
    // arrow leaves - four ticks rather than one.
    assert_eq!(where_it_sat(", synchronize = true"), "rrrrwwwwrrrww");

    // And the machine inside holds still while the state holding it is
    // not the one in force: before the first arrival it is nowhere at
    // all, and after the outer leaves it keeps where it got to.
    let result = run(&source(", synchronize = true"));
    let inner = result.columns.iter().position(|c| c == "$state1").unwrap();
    let at = |t: f64| {
        result
            .rows
            .iter()
            .find(|row| row[0] == t)
            .map(|row| row[inner])
            .unwrap()
    };
    assert_eq!(
        at(0.0),
        -1.0,
        "nowhere before the state holding it is in force"
    );
    assert_eq!(at(12.0), 1.0, "kept where it got to after the outer left");
}

#[test]
fn a_check_among_the_statements_is_checked_as_the_run_goes() {
    // One `assert` written inside a loop is one check per element, and
    // each carries the message the loop was written with.
    let source = |gains: &str| {
        format!(
            "model M parameter Real g[3] = {gains}; Real y; \
             algorithm y := 0; \
             for i loop assert(g[i] > 0, \"every gain must be positive\"); y := y + g[i]; \
             end for; \
             annotation(experiment(StopTime = 0, Interval = 1)); end M;"
        )
    };
    let result = run(&source("{1, 2, 3}"));
    let index = result.columns.iter().position(|c| c == "y").unwrap();
    assert_eq!(result.rows.last().unwrap()[index], 6.0);
    // The check belongs to the run, not to the compilation: the model
    // builds, and the second gain stops it where it stands.
    let model = parse_model(&source("{1, -2, 3}")).unwrap();
    let stopped = compile(&model)
        .expect("a model that builds")
        .simulate()
        .expect_err("and stops itself")
        .to_string();
    assert!(stopped.contains("every gain must be positive"), "{stopped}");
}

#[test]
fn the_nth_root_takes_the_sign_with_it() {
    // `powf` gives NaN for every negative base, so the odd roots of a
    // negative number - which do exist - have to be found by taking
    // the sign out and putting it back.
    let result = run("model R Real cube; Real odd; Real fourth; \
         equation cube = nthRoot(8, 3); odd = nthRoot(-8, 3); fourth = nthRoot(16, 4); \
         annotation(experiment(StopTime = 1, Interval = 1)); end R;");
    let index = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    assert!((last[index("cube")] - 2.0).abs() < 1e-12);
    assert!((last[index("odd")] + 2.0).abs() < 1e-12);
    assert!((last[index("fourth")] - 2.0).abs() < 1e-12);
}

#[test]
fn a_carried_profile_runs_both_ways() {
    // The same pipe with the flow reversed: what enters at the far end
    // leaves at the near one, a unit of x later.
    let backward = run(
        "model B Real x(start = 0, fixed = true); Real feed; Real out0; Real out1; \
         equation der(x) = -1; feed = sin(3 * time); \
         (out0, out1) = spatialDistribution(0, feed, x, false, {0.0, 1.0}, {0.0, 0.0}); \
         annotation(experiment(StopTime = 3, Interval = 0.002, Tolerance = 1e-10)); end B;",
    );
    let at =
        |result: &SimResult, name: &str| result.columns.iter().position(|c| c == name).unwrap();
    for row in &backward.rows {
        let t = row[0];
        let wanted = if t >= 1.0 {
            (3.0 * (t - 1.0)).sin()
        } else {
            0.0
        };
        assert!(
            (row[at(&backward, "out0")] - wanted).abs() < 1e-9,
            "t = {t}"
        );
    }

    // And a flow that turns round mid-run. Up to t = 1.5 the pipe
    // fills with what the clock read; after it, that same fluid comes
    // back out in the order it went in - so the near end reads 3 - t -
    // until the fronts meet at t = 2.5 and the fluid that entered
    // backward starts arriving, a unit of x behind the clock.
    let turning = run(
        "model R Real x(start = 0, fixed = true); Real feed; Real out0; Real out1; \
         Boolean forward; \
         equation forward = time < 1.5; der(x) = if forward then 1 else -1; feed = time; \
         (out0, out1) = spatialDistribution(feed, feed, x, forward, {0.0, 1.0}, {0.0, 0.0}); \
         annotation(experiment(StopTime = 3.4, Interval = 0.005, Tolerance = 1e-10)); end R;",
    );
    let out0 = at(&turning, "out0");
    for row in &turning.rows {
        let (t, got) = (row[0], row[out0]);
        if (1.55..2.45).contains(&t) {
            assert!(
                (got - (3.0 - t)).abs() < 1e-6,
                "t = {t}: {got} vs {}",
                3.0 - t
            );
        } else if t > 2.55 {
            assert!(
                (got - (t - 1.0)).abs() < 1e-9,
                "t = {t}: {got} vs {}",
                t - 1.0
            );
        }
    }
}

#[test]
fn a_record_carries_its_own_operators_through_a_run() {
    // The operators an `operator record` declares are used where a
    // model does arithmetic on it, and the values that come out are
    // what those operators say - all the way to a simulated column.
    const V: &str = "operator record V Real x; Real y; \
         encapsulated operator function 'constructor' input Real a; input Real b; \
         output V v; algorithm v.x := a * 2; v.y := b * 2; end 'constructor'; \
         encapsulated operator function '0' output V z; \
         algorithm z.x := 0; z.y := 0; end '0'; \
         encapsulated operator function '+' input V a; input V b; output V c; \
         algorithm c.x := a.x + b.x; c.y := a.y + b.y; end '+'; \
         encapsulated operator function '<' input V a; input V b; output Boolean r; \
         algorithm r := a.x * a.x + a.y * a.y < b.x * b.x + b.y * b.y; end '<'; \
         encapsulated operator function 'String' input V a; output String s; \
         algorithm s := \"V=\" + String(a.x); end 'String'; end V; ";

    let result = run(&format!(
        "{V} model M V p; V q; V arr[3]; V total; \
         Real built; Real added; Real summed; Real ordered; Real named; \
         equation \
           p = V(1, 2); q = V(1, 1) + V(2, 2); \
           for i in 1:3 loop arr[i].x = i; arr[i].y = 0; end for; \
           total = sum(arr); \
           built = p.x; added = q.x; summed = total.x; \
           ordered = if V(1, 0) < V(3, 0) then 1 else 0; \
           named = if String(p) == \"V=2\" then 1 else 0; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;"
    ));
    let at = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    // The constructor doubled its inputs, so V(1, 2).x is 2.
    assert_eq!(at("built"), 2.0);
    // V(1,1) + V(2,2), each doubled first: 2 + 4.
    assert_eq!(at("added"), 6.0);
    // sum over the array, from the record's own zero: 1 + 2 + 3.
    assert_eq!(at("summed"), 6.0);
    // |(2,0)| < |(6,0)| after the constructor doubled both.
    assert_eq!(at("ordered"), 1.0);
    // The record's own String reads the doubled field.
    assert_eq!(at("named"), 1.0);
}

#[test]
fn a_field_of_an_array_of_records_is_summed_before_the_run() {
    // `sum(rcData.R)` over an array of records is a parameter's whole
    // value, and the reduction is left standing where the array it
    // reads has not been measured yet. A dot in the name was taken for
    // that, so the sum waited for a shape already in hand and reached
    // the run as a name nothing gives a value to. What the model is
    // worth, not merely that it flattens: the two resistances add to
    // three.
    let result = run("model M record I parameter Real R; end I; \
         parameter I items[2] = {I(R = 1.0), I(R = 2.0)}; \
         parameter Real total = sum(items.R); \
         Real x(start = 0, fixed = true); \
         equation der(x) = total; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let index = result.columns.iter().position(|c| c == "x").unwrap();
    let x = result.rows.last().unwrap()[index];
    assert!((x - 3.0).abs() < 1e-9, "x(1) = {x}, expected 3");
}

#[test]
fn a_stream_junction_weighs_only_what_flows_into_it() {
    // The mix at a node is each port's stream value weighted by what it
    // pushes in, floored: `positiveMax(-m, eps)` on both halves of the
    // fraction. A port pushing nothing weighs the floor and so has
    // almost no say beside one that pushes; when every flow has gone
    // quiet the floors cancel and the mix is the plain average, rather
    // than the zero a floored divisor alone would leave.
    const P: &str = "connector P Real p; flow Real m; stream Real h; end P; ";
    let mixed = |a_flow: f64, a_value: f64, b_flow: f64, b_value: f64| {
        let result = run(&format!(
            "{P} model M P a; P b; P c; Real mix; \
             equation connect(a, b); connect(b, c); \
             a.m = {a_flow}; a.h = {a_value}; b.m = {b_flow}; b.h = {b_value}; \
             c.h = 0; a.p = 0; mix = inStream(c.h); \
             annotation(experiment(StopTime = 1, Interval = 1)); end M;"
        ));
        let index = result.columns.iter().position(|c| c == "mix").unwrap();
        result.rows.last().unwrap()[index]
    };
    // Two parts of 100 against one of 200. Both halves carry the
    // regularising floor, so the answer is off by that much and no more.
    assert!((mixed(-2.0, 100.0, -1.0, 200.0) - 400.0 / 3.0).abs() < 1e-6);
    // A port pushing nothing weighs 1e-10 against 2, so it moves the
    // answer off 100 by a part in ten billion and no further.
    assert!((mixed(-2.0, 100.0, 0.0, 999.0) - 100.0).abs() < 1e-6);
    // Every flow quiet: the mix is the average of what the two hold,
    // not the zero that a floor on the divisor alone would give. Zero
    // is a number no port holds, and downstream - a medium asked for
    // properties at zero enthalpy - it is outside the tables entirely.
    assert!((mixed(0.0, 100.0, 0.0, 200.0) - 150.0).abs() < 1e-6);
}

#[test]
fn one_phase_of_a_port_stands_where_its_port_stands() {
    // A class whose ports are plugs may join one phase of each:
    // `connect(a.pin[1], b.pin[1])` names two ports of the class
    // itself, not of its components, and both ends are outside. Read
    // as inside - which is what looking for a dot in the whole path
    // does - the two halves of every boundary grow together into one
    // node, and the flow through each plug loses its equation.
    const P: &str = "connector Pin Real v; flow Real i; end Pin; \
         connector Plug Pin pin[1]; end Plug; \
         model Box Plug a; Plug b; equation connect(a.pin[1], b.pin[1]); end Box; ";
    let result = run(&format!(
        "{P} model M Plug src; Box box; Plug snk; \
         equation connect(src, box.a); connect(box.b, snk); \
         src.pin[1].v = 10; snk.pin[1].i = 1; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;"
    ));
    // What is pushed in at one end comes out at the other, and the
    // current through the box is the same current all the way.
    let at = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    assert!(
        (at("box.a.pin[1].i") - 1.0).abs() < 1e-9,
        "{}",
        at("box.a.pin[1].i")
    );
    assert!(
        (at("src.pin[1].i") + 1.0).abs() < 1e-9,
        "{}",
        at("src.pin[1].i")
    );
}

#[test]
fn an_ideal_diode_defines_its_switch_outside_any_when() {
    // `off = s < 0` is how the standard library writes an ideal
    // semiconductor: a Boolean, defined by a relation, outside any
    // `when`. Read as one more continuous unknown it joins the loop
    // that solves for `s`, where the residual of a relation is a step
    // and its finite difference is zero either side of the knee - the
    // Jacobian says nothing, and the model is refused for a matrix
    // that is mute rather than for anything being wrong. The pair
    // belongs to the event layer: the switch is asked once a round of
    // the event iteration, and between events it stands still while
    // the indicator watches for the crossing.
    let result = run("connector Pin Real v; flow Real i; end Pin; \
         model Diode Pin p; Pin n; Real v; Real i; Real s(start = 0); \
         Boolean off(start = true); parameter Real Ron = 1e-5; \
         parameter Real Goff = 1e-5; \
         equation v = p.v - n.v; i = p.i; p.i + n.i = 0; off = s < 0; \
         v = s * (if off then 1 else Ron); \
         i = s * (if off then Goff else 1); end Diode; \
         model Src Pin p; Pin n; \
         equation p.v - n.v = sin(time * 314); p.i + n.i = 0; end Src; \
         model Res Pin p; Pin n; parameter Real R = 1; \
         equation p.v - n.v = R * p.i; p.i + n.i = 0; end Res; \
         model M Diode dp1; Diode dp2; Diode dn1; Diode dn2; \
         Src src; Res load(R = 1); Pin g; \
         equation connect(src.p, dp1.p); connect(dp1.n, load.p); \
         connect(src.n, dp2.p); connect(dp2.n, load.p); \
         connect(load.n, dn1.p); connect(dn1.n, src.p); \
         connect(load.n, dn2.p); connect(dn2.n, src.n); \
         connect(load.n, g); g.v = 0; \
         annotation(experiment(StopTime = 0.04, Interval = 0.0002)); end M;");
    let index = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let (off, current) = (index("dp1.off"), index("dp1.i"));
    // Half-wave rectification: current one way only, and none at all
    // while the diode blocks. Two periods of a 50 Hz source, so the
    // switch has to have flipped.
    let mut flips = 0;
    for (before, row) in result.rows.iter().zip(result.rows.iter().skip(1)) {
        if (before[off] > 0.5) != (row[off] > 0.5) {
            flips += 1;
        }
        // A blocking ideal diode still leaks `Goff` times the voltage
        // across it - a hundredth of a milliamp here - so the bound is
        // the leak rather than zero.
        assert!(
            row[current] > -2e-5,
            "current ran backwards: {}",
            row[current]
        );
        if row[off] > 0.5 {
            assert!(row[current].abs() < 2e-5, "blocking, yet {}", row[current]);
        }
    }
    assert!(flips >= 2, "the switch never moved: {flips} flips");
}

#[test]
fn a_switch_may_be_written_in_terms_of_what_it_was() {
    // A thyristor holds itself on: `off = s < 0 or pre(off) and not
    // fire` says it stays off until fired and stays on until the
    // current reverses. The definition moved to the event layer, and
    // the slot holding what the switch was is made when the event
    // layer is laid out - after the definitions were being compiled,
    // so the compiler met `$pre.off` with nothing to point it at.
    let result = run("connector Pin Real v; flow Real i; end Pin; \
         model Thy Pin p; Pin n; Real v; Real i; Real s(start = 0); \
         Boolean off(start = true); Boolean fire; \
         parameter Real Ron = 1e-5; parameter Real Goff = 1e-5; \
         equation v = p.v - n.v; i = p.i; p.i + n.i = 0; \
         fire = time > 0.004; off = s < 0 or pre(off) and not fire; \
         v = s * (if off then 1 else Ron); \
         i = s * (if off then Goff else 1); end Thy; \
         model Src Pin p; Pin n; \
         equation p.v - n.v = sin(time * 314); p.i + n.i = 0; end Src; \
         model Res Pin p; Pin n; parameter Real R = 1; \
         equation p.v - n.v = R * p.i; p.i + n.i = 0; end Res; \
         model M Thy d; Src src; Res load(R = 1); Pin g; \
         equation connect(src.p, d.p); connect(d.n, load.p); \
         connect(load.n, g); connect(src.n, g); g.v = 0; \
         annotation(experiment(StopTime = 0.02, Interval = 0.0002)); end M;");
    let index = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let (off, current) = (index("d.off"), index("d.i"));
    // It fires and it turns itself off again, and the current runs
    // one way only - a thyristor that leaked backwards would mean the
    // switch was reading its own value as something else.
    let mut flips = 0;
    for (before, row) in result.rows.iter().zip(result.rows.iter().skip(1)) {
        if (before[off] > 0.5) != (row[off] > 0.5) {
            flips += 1;
        }
        assert!(
            row[current] > -1e-4,
            "current ran backwards: {}",
            row[current]
        );
    }
    assert!(flips >= 2, "the thyristor never switched: {flips}");
}

#[test]
fn a_medium_redeclaring_a_function_is_the_one_the_call_means() {
    // The water tables redeclare `specificEnthalpy_pT` with a
    // `region` their base never had, and the body of the base's own
    // BaseProperties calls it with that argument by name. Bound
    // against the base's declaration - which is what the written name
    // resolves to - `region` is an input nothing has, and forty-five
    // models were refused for it. Asked under the medium the model
    // named, the medium's own function is what the call means.
    let result = run("package Base partial package Two \
         replaceable function enthalpy input Real p; input Real T; \
         input Integer phase = 0; output Real h; \
         algorithm h := p + T; end enthalpy; \
         replaceable model BaseProperties input Real p; input Real T; Real h; \
         equation h = enthalpy(p, T, region = 3); end BaseProperties; \
         end Two; end Base; \
         package Water extends Base.Two; \
         redeclare function enthalpy input Real p; input Real T; \
         input Integer phase = 0; input Integer region = 0; output Real h; \
         algorithm h := 2 * p + T + region; end enthalpy; end Water; \
         model M package Medium = Water; Medium.BaseProperties props; \
         equation props.p = 1; props.T = 2; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let index = result.columns.iter().position(|c| c == "props.h").unwrap();
    // The redeclaration: 2*1 + 2 + 3. The base would give 1 + 2, and
    // could not take `region` at all.
    assert!((result.rows.last().unwrap()[index] - 7.0).abs() < 1e-9);
}

#[test]
fn a_walked_body_may_answer_with_several_numbers() {
    // `dofpt3` gives a density and an error code; `regFun3` a value
    // and a flag. A body the run walks used to be held to one output,
    // which refused four models of the standard library outright. The
    // numbers of the answer are laid out in the order the outputs are
    // declared, and a call takes the one it asked for - including
    // through a tuple assignment inside another walked body, which is
    // how the inverse functions of the water tables are written.
    //
    // The trip count comes from a variable, so nothing can unroll the
    // loop and the run really does walk the body: inlined instead,
    // this would pass without the fix.
    let result = run("function pair input Real x; output Real d; output Real e; \
         protected Real acc; \
         algorithm acc := 0; for k in 1:3 loop acc := acc + x; end for; \
         d := acc; e := acc * 2; end pair; \
         function total input Real x; input Integer n; output Real y; \
         protected Real d; Real e; \
         algorithm y := 0; \
         for k in 1:n loop (d, e) := pair(x); y := y + d + e; end for; \
         end total; \
         model M Real y; Real u; Integer n; \
         equation u = time + 1; n = integer(2 + 0 * time); y = total(u, n); \
         annotation(experiment(StopTime = 0.5, Interval = 0.5)); end M;");
    let index = result.columns.iter().position(|c| c == "y").unwrap();
    // u is 1.5, so d is 4.5 and e is 9; twice round the loop is 27.
    let last = result.rows.last().unwrap()[index];
    assert!((last - 27.0).abs() < 1e-9, "{last}");
}

#[test]
fn a_bound_over_a_whole_array_is_not_an_assertion_per_element() {
    // `Ron[m](final min = zeros(m))` bounds the array as a whole. The
    // flattener leaves such a bound standing rather than refusing it,
    // since it does not come to one value, and each element of the
    // array is its own component by the time the run is built. Turned
    // into an assertion per element it would compare one number
    // against a call to `zeros`, which the code generator knows
    // nothing about, and the model would be refused for a function
    // the language supplies.
    let result = run("model D parameter Integer m = 3; \
         parameter Real Ron[m](final min = zeros(m)) = fill(1e-5, m); \
         Real y[m]; equation for k in 1:m loop y[k] = Ron[k]; end for; end D; \
         model M D d(m = 3); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let index = result.columns.iter().position(|c| c == "d.y[1]").unwrap();
    assert!((result.rows.last().unwrap()[index] - 1e-5).abs() < 1e-12);
}

#[test]
fn a_bound_written_out_holds_each_element_to_its_own() {
    // `x[3](min = {1, 2, 1})` attaches one bound to the whole array,
    // and each element of that array is its own component by the time
    // the run is built. The element a bound holds is chosen by the
    // subscript on the flat name, so `x[2]` is held to the second
    // number written rather than to the array entire - which is what
    // reached the code generator before, as an array of three where
    // one value was wanted.
    let result = run("model M Real x[3](min = {1, 2, 1}); \
         equation x[1] = 5; x[2] = 6; x[3] = 7; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let index = result.columns.iter().position(|c| c == "x[2]").unwrap();
    assert!((result.rows.last().unwrap()[index] - 6.0).abs() < 1e-12);
}

#[test]
fn a_bound_handed_down_by_a_modifier_is_held() {
    // `Tank t(h(min = 0.5))` writes the bound from the class above,
    // and it used to be dropped on the way to the flat model: an
    // untyped `h` was checked against nothing, a typed one against
    // its type's zero. The level crosses 0.5 at t = 0.5, so the
    // refusal must come there and name the bound the author wrote.
    for declared in ["", "min = 0, "] {
        let source = format!(
            "model M model Tank Real h({declared}start = 1, fixed = true); \
             equation der(h) = -1; end Tank; \
             Tank t(h(min = 0.5, max = 2)); \
             annotation(experiment(StopTime = 0.8)); end M;"
        );
        let broken = run_on(&source, SolverMethod::Dopri45)
            .expect_err("the level goes under the bound written from above");
        assert!(
            broken.contains("`t.h` went below its min of 0.5"),
            "{declared}: {broken}"
        );
    }
}

#[test]
fn a_bound_written_out_names_the_element_that_broke_it() {
    // And the assertion is the one Modelica means: the second element
    // against the second bound, naming itself when it goes under.
    let broken = run_on(
        "model M Real x[3](min = {0, 10, 0}); \
         equation x[1] = 2; x[2] = 3; x[3] = 4; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
        SolverMethod::Dopri45,
    )
    .expect_err("the second element is under its bound");
    assert!(
        broken.contains("`x[2]` went below its min of 10"),
        "{broken}"
    );
}

#[test]
fn a_port_joined_only_from_inside_carries_nothing() {
    // A machine's internal thermal port is joined by the windings
    // inside it, and the model above it is free to leave it alone -
    // the ambient it feeds is a component of the machine, switched on
    // by `useThermalPort = false`. Nothing outside such a port is
    // there to take the flow, so the flow through it is zero: "not
    // connected from the outside". Without that equation the port has
    // one half of a seam where it should have two, and the flow it
    // carries is a variable nothing determines.
    let result = run("connector HP Real T; flow Real Q_flow; end HP; \
         model Amb HP port; parameter Real Ta = 300; equation port.T = Ta; end Amb; \
         model Src HP heatPort; parameter Real P = 5; \
         equation heatPort.Q_flow = -P; end Src; \
         model Machine HP internalPort; Amb ambient(Ta = 300); Src core(P = 5); \
         equation connect(core.heatPort, internalPort); \
         connect(ambient.port, internalPort); end Machine; \
         model M Machine m; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let at = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    // The heat the core gives off goes to the ambient inside, and the
    // port to the outside world carries none of it.
    assert!((at("m.internalPort.Q_flow")).abs() < 1e-9);
    assert!((at("m.ambient.port.Q_flow") - 5.0).abs() < 1e-9);
}

#[test]
fn a_port_of_the_model_pushes_the_other_way() {
    // Inside a class, its own port is an "outside" connector: flow
    // entering the node is positive there, where an inside connector's
    // is negative. So what a component's port hears includes what comes
    // in through the enclosing model's port.
    const P: &str = "connector P Real p; flow Real m; stream Real h; end P; ";
    const SRC: &str = "model Src P c; parameter Real hv = 0; parameter Real mv = 0; \
         equation c.h = hv; c.m = mv; end Src; ";
    let result = run(&format!(
        "{P} {SRC} \
         model Sub P c; Src a(hv = 10, mv = -1); Src b(hv = 20, mv = -1); Real heard; \
         equation connect(a.c, c); connect(b.c, c); heard = inStream(a.c.h); end Sub; \
         model M Sub sub; Real z; equation sub.c.p = 0; z = sub.heard; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;"
    ));
    // The port's own outflow is not the model's to write: MLS 15.2
    // makes it the mix of what the inside pushes in, a's 10 and b's 20
    // at a weight of 1 each. This test used to write `sub.c.h = 500`
    // to stand in for that equation, which the connection now owes.
    let outflow = result.columns.iter().position(|c| c == "sub.c.h").unwrap();
    assert!(
        (result.rows.last().unwrap()[outflow] - 15.0).abs() < 1e-6,
        "sub.c.h {}",
        result.rows.last().unwrap()[outflow]
    );
    let index = result.columns.iter().position(|c| c == "z").unwrap();
    // b pushes 20 with weight 1, and the outside port brings nothing:
    // a flow variable passes through a port rather than being summed
    // against it, so what the port carries is what the inside sends
    // out - both components push 1 out, the port carries 2 out - and a
    // port carrying flow outwards has nothing to push in. Read the
    // other way round, as it was while the two sides of a port were
    // summed into one node, the port carried 2 inwards at the same
    // time as the components it feeds were emptying into it.
    assert!(
        (result.rows.last().unwrap()[index] - 20.0).abs() < 1e-6,
        "heard {}",
        result.rows.last().unwrap()[index]
    );
}

/// A library states a relation the way physics does, `i = C * der(v)`,
/// and the solver needs the derivative on its own. The two are the
/// same equation, and getting from one to the other is undoing what
/// stands between them.
#[test]
fn a_derivative_is_got_out_of_the_equation_that_states_it() {
    // `i = C * der(v)` with `i` fixed: v rises at i/C = 2 a second, so
    // v(3) = 6.
    let result = run(
        "model M parameter Real c = 0.5; Real v(start = 0, fixed = true); Real i; \
         equation i = 1; i = c * der(v); \
         annotation(experiment(StopTime = 3, Interval = 0.1, Tolerance = 1e-10)); end M;",
    );
    let v = result.columns.iter().position(|n| n == "v").unwrap();
    assert!(
        (result.rows.last().unwrap()[v] - 6.0).abs() < 1e-9,
        "v(3) = {}",
        result.rows.last().unwrap()[v]
    );

    // Each way of writing it comes to the same thing. Every one of
    // these says the derivative is 2, and every one is a different
    // operation to undo: a sum, a difference either way round, a
    // product, a quotient either way round, and a negation.
    for equation in [
        "der(x) + 1 = 3",
        "1 + der(x) = 3",
        "der(x) - 1 = 1",
        "4 - der(x) = 2",
        "2 * der(x) = 4",
        "der(x) * 2 = 4",
        "der(x) / 2 = 1",
        "8 / der(x) = 4",
        "-der(x) = -2",
        "2 * (der(x) + 1) = 6",
    ] {
        let result = run(&format!(
            "model M Real x(start = 0, fixed = true); equation {equation}; \
             annotation(experiment(StopTime = 1, Interval = 0.5, Tolerance = 1e-10)); end M;"
        ));
        let last = result.rows.last().unwrap()[1];
        assert!((last - 2.0).abs() < 1e-9, "{equation} gave x(1) = {last}");
    }

    // A derivative another equation already defines is read where it
    // stands: `y = der(x) + 1` says what `y` is, and the derivative it
    // reads is the one the other equation stated.
    let result = run("model M Real x(start = 0, fixed = true); Real y; \
         equation der(x) = 3; y = der(x) + 1; \
         annotation(experiment(StopTime = 1, Interval = 1, Tolerance = 1e-10)); end M;");
    let y = result.columns.iter().position(|n| n == "y").unwrap();
    let last = result.rows.last().unwrap()[y];
    assert!((last - 4.0).abs() < 1e-9, "y = {last}");

    // The derivative it did not name is not one of the model's
    // variables: it was solved for, and it is not written out.
    assert!(
        !result.columns.iter().any(|name| name.starts_with("der(")),
        "{:?}",
        result.columns
    );

    // A shape no rearrangement gets a derivative out of is not
    // refused: the derivative is solved for like any other unknown.
    // Two of them stated together, where each equation says something
    // about both.
    let result = run(
        "model M Real x(start = 1, fixed = true); Real y(start = 0, fixed = true); \
         equation der(x) + der(y) = -x + 1; der(x) - der(y) = -x - 1; \
         annotation(experiment(StopTime = 1, Interval = 1, Tolerance = 1e-10)); end M;",
    );
    // Which is `der(x) = -x` and `der(y) = 1`, so `x = e^-t`, `y = t`.
    let last = result.rows.last().unwrap();
    let at = |name: &str| last[result.columns.iter().position(|n| n == name).unwrap()];
    assert!(
        (at("x") - (-1.0f64).exp()).abs() < 1e-8,
        "x(1) = {}",
        at("x")
    );
    assert!((at("y") - 1.0).abs() < 1e-8, "y(1) = {}", at("y"));

    // One inside a call has no operation to undo, and is solved for
    // instead: `abs(der(x)) = 2` from a positive guess is `der(x) = 2`.
    let result = run(
        "model M Real x(start = 1, fixed = true); equation abs(der(x)) = 2; \
         annotation(experiment(StopTime = 1, Interval = 1, Tolerance = 1e-10)); end M;",
    );
    let last = result.rows.last().unwrap()[1];
    assert!((last - 3.0).abs() < 1e-8, "x(1) = {last}");

    // One further down than the isolation looks is solved for the same
    // way, and comes to the same answer.
    let deep = "der(x) + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1";
    let result = run(&format!(
        "model M Real x(start = 0, fixed = true); equation {deep} = 11; \
         annotation(experiment(StopTime = 1, Interval = 1, Tolerance = 1e-10)); end M;"
    ));
    let last = result.rows.last().unwrap()[1];
    assert!((last - 2.0).abs() < 1e-9, "x(1) = {last}");

    // What a solved-for derivative may not be is undetermined. A
    // square has two roots, and which one a model meant is not a thing
    // to guess at. The secant that answers a flat column asks both
    // directions and keeps the answer only where they agree; here they
    // do not - `+2` upward and `-2` downward - so the refusal stands
    // rather than being settled by which way was tried first.
    let said = refused(
        "model M Real x(start = 1, fixed = true); equation der(x)^2 = 4; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    assert!(said.contains("der(x)"), "{said}");
    // A derivative got out of an equation still has to be one of a
    // variable that moves.
    let said = refused("model M parameter Real p = 1; equation 2 * der(p) = 4; end M;");
    assert!(said.contains("not a continuous variable"), "{said}");
}

/// A bound is a check on the value, and the message names the bound
/// the way the model wrote it.
#[test]
fn a_bound_is_named_the_way_the_model_wrote_it() {
    // A bound written as a negative number, and one written as a
    // parameter: each is said back as it stands rather than as a
    // number the model never wrote.
    let error = run_err(
        "model M parameter Real ceiling = 1; Real x(start = 0, fixed = true, min = -0.5); \
         equation der(x) = -1; \
         annotation(experiment(StopTime = 2, Interval = 0.1, Tolerance = 1e-10)); end M;",
    );
    assert!(error.contains("-0.5"), "{error}");
    let error = run_err(
        "model M parameter Real ceiling = 1; Real x(start = 0, fixed = true, max = ceiling); \
         equation der(x) = 1; \
         annotation(experiment(StopTime = 2, Interval = 0.1, Tolerance = 1e-10)); end M;",
    );
    assert!(error.contains("ceiling"), "{error}");
}

/// A connector that is one value rather than a set of members, which
/// is how every signal in a block library is carried.
#[test]
fn a_connector_may_be_one_value() {
    // `connect(src.y, gain.u)` joins the values themselves: there is
    // no member to name on either side.
    let result = run(
        "connector RealInput = input Real; connector RealOutput = output Real; \
         block Source RealOutput y; equation y = 2 * time; end Source; \
         block Gain parameter Real k = 3; RealInput u; RealOutput y; \
         equation y = k * u; end Gain; \
         model M Source src; Gain gain(k = 5); Real out; \
         equation connect(src.y, gain.u); out = gain.y; \
         annotation(experiment(StopTime = 1, Interval = 0.5, Tolerance = 1e-10)); end M;",
    );
    let at = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[index]
    };
    assert_eq!(at("src.y"), 2.0);
    // The connection carried it across.
    assert_eq!(at("gain.u"), 2.0);
    assert_eq!(at("out"), 10.0);

    // Three of them in one set all take the same value.
    let result = run("connector Signal = input Real; \
         block Source Signal y; equation y = time; end Source; \
         model M Source src; Signal a; Signal b; Real out; \
         equation connect(src.y, a); connect(a, b); out = b; \
         annotation(experiment(StopTime = 1, Interval = 0.5, Tolerance = 1e-10)); end M;");
    let index = result.columns.iter().position(|c| c == "out").unwrap();
    assert_eq!(result.rows.last().unwrap()[index], 1.0);
}

/// `Integer(e)` is the ordinal of an enumeration value, which is not
/// the same thing as `integer(x)` cutting a number down.
#[test]
fn the_ordinal_of_an_enumeration_is_not_a_truncation() {
    let result = run("model M type Resolution = enumeration(s, ms, us); \
         parameter Resolution pick = Resolution.ms; \
         constant Integer table[3] = {1, 1000, 1000000}; \
         parameter Integer factor = table[Integer(pick)]; \
         Real y; equation y = factor + integer(-1.5); \
         annotation(experiment(StopTime = 1, Interval = 1, Tolerance = 1e-10)); end M;");
    let index = result.columns.iter().position(|c| c == "y").unwrap();
    // The second literal is the 1000, and `integer(-1.5)` is -2.
    assert_eq!(result.rows.last().unwrap()[index], 998.0);
}

#[test]
fn a_record_of_losses_reaches_the_component_that_reads_it() {
    // The shape every machine in the standard library is built in: a
    // data record naming a reference power and speed with the torques
    // worked out from them as `final` fields, typed by aliases rather
    // than by `Real`, handed down through one component into another.
    // Each of those three - the final fields, the aliases, and the
    // value naming a record of the class above - was enough on its own
    // to lose the reference speed in silence and leave the parameter
    // with nothing.
    let result = run(
        "type Power = Real(unit = \"W\"); type Speed = Real(unit = \"rad/s\"); \
         record F parameter Power PRef = 0; parameter Speed wRef; \
         final parameter Real tauRef = PRef; end F; \
         record Data parameter Speed wNominal = 5; \
         parameter F frictionParameters(wRef = wNominal); end Data; \
         model Friction parameter F frictionParameters; Real y; \
         equation y = frictionParameters.wRef * time; end Friction; \
         model Machine parameter F frictionParameters; \
         Friction friction(final frictionParameters = frictionParameters); end Machine; \
         model M parameter Data motorData; \
         Machine dcpm(frictionParameters = motorData.frictionParameters); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let y = result
        .columns
        .iter()
        .position(|c| c == "dcpm.friction.y")
        .expect("no dcpm.friction.y");
    // The reference speed arrived, so the reading at t = 1 is it.
    assert!((result.rows.last().unwrap()[y] - 5.0).abs() < 1e-9);
}

#[test]
fn a_body_written_here_takes_the_numbers_it_was_written_for() {
    // Two scalars rather than one array: the body takes the numbers in
    // the order they were written, whichever way the declaration
    // grouped them.
    let result = run(
        "model M function draw input Integer low; input Integer high; output Real r; \
         output Integer nextLow; output Integer nextHigh; \
         external \"C\" ModelicaRandom_xorshift64star(low, high, r, nextLow, nextHigh); \
         end draw; \
         discrete Real r(start = 0, fixed = true); \
         equation when time > 0.5 then r = draw(126247697, 0); end when; \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;",
    );
    let r = result.columns.iter().position(|c| c == "r").unwrap();
    let last = result.rows.last().unwrap()[r];
    // What the standard library's own C answers for this seed:
    // `x*INVM64 + 0.5` of the word the state moved to, the word read
    // as signed. Checked against a run of that C rather than worked
    // out here, because agreeing with it is the whole point.
    assert!((last - 0.054353923013481964).abs() < 1e-15, "{last}");

    // Handed more numbers than the body was written for, the compiler
    // says so rather than reading past the end of them.
    let refusal = parse_model(
        "model M function draw input Integer state[3]; output Real r; \
         output Integer nextState[2]; \
         external \"C\" ModelicaRandom_xorshift64star(state, nextState, r); end draw; \
         discrete Real r(start = 0, fixed = true); \
         equation when time > 0.5 then r = draw({1, 2, 3}); end when; \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;",
    )
    .unwrap_err()
    .to_string();
    assert!(
        refusal.contains("not for what it was handed: 1 argument(s) of 3 number(s)"),
        "{refusal}"
    );
}

#[test]
fn a_time_table_follows_the_lines_it_was_written_as() {
    let result = run(&format!(
        "{TIME_TABLE} model M \
         Times.Handle h = Times.Handle(\"NoName\", \"NoName\", [0, 0; 1, 2; 2, 6], \
           0, {{2}}, 1, 2, 0); \
         Real y; Real turns; \
         equation y = Times.getValue(h, 1, time, 0, 0); turns = Times.nextEvent(h, time); \
         annotation(experiment(StopTime = 1.5, Interval = 0.25, Tolerance = 1e-10)); end M;"
    ));
    let column = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let (y, turns) = (column("y"), column("turns"));
    let at = |when: f64, which: usize| {
        result
            .rows
            .iter()
            .rev()
            .find(|row| row[0] <= when + 1e-9)
            .unwrap()[which]
    };

    // Two straight lines: 2t up to one, then 2 + 4(t - 1) past it,
    // carried on beyond the last row. The room left is for the nudge
    // an event puts on the clock, not for the arithmetic.
    for when in [0.0, 0.25, 0.5, 0.75] {
        assert!(
            (at(when, y) - 2.0 * when).abs() < 1e-6,
            "at {when}: {}",
            at(when, y)
        );
    }
    for when in [1.0, 1.25, 1.5] {
        let closed = 2.0 + 4.0 * (when - 1.0);
        assert!(
            (at(when, y) - closed).abs() < 1e-6,
            "at {when}: {}",
            at(when, y)
        );
    }

    // The next corner the table turns, at every point of the run.
    assert_eq!(at(0.5, turns), 1.0);
    assert_eq!(at(1.25, turns), 2.0);

    // The corner at t = 1 is an event, so the run stops there rather
    // than stepping over it.
    let corners = result.rows.iter().filter(|row| (row[0] - 1.0).abs() < 1e-9);
    assert!(corners.count() >= 2, "no event at the corner");
}

#[test]
fn a_size_written_before_the_array_is_settled_once_every_shape_is_in() {
    // `extends MO(final nout = max([size(columns, 1); size(offset, 1)]))`
    // is how the standard library's table blocks count their outputs:
    // the lengths belong to declarations further down the same class,
    // so nothing could say what they were where the modifier was
    // written.
    let result = run(
        "package P partial block Base parameter Integer n = 1; Real y[n]; end Base; end P; \
         model M extends P.Base(final n = max([size(cols, 1); size(offs, 1)])); \
         parameter Integer cols[:] = {2, 3}; parameter Real offs[:] = {0}; \
         equation for i in 1:n loop y[i] = i * time; end for; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    // The run got as far as working its parameters out, which is what
    // settling the length buys: with `size` still standing in `n`,
    // there is nothing the run could make of it.
    let first = result.columns.iter().position(|c| c == "y[1]").unwrap();
    let last = result.rows.last().unwrap();
    assert!((last[first] - last[0]).abs() < 1e-12, "{}", last[first]);
}

#[test]
fn a_system_of_equations_is_solved_by_a_body_written_here() {
    // `Modelica.Math.Matrices.solve` is a declaration in Modelica and
    // LAPACK's `dgesv` underneath. The matrix arrives row by row and
    // the right-hand side after it; what comes back is the solution
    // and word of how it went.
    let result = run(
        "model M function solve input Real a[:, size(a, 1)]; input Real b[size(a, 1)]; \
         output Real x[size(a, 1)]; output Integer info; \
         external \"FORTRAN 77\" dgesv(a, b, x, info); end solve; \
         Real x[2]; Real ok; \
         equation (x, ok) = solve([2, 1; 1, 3], {3, 5}); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let column = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    // 2x + y = 3 and x + 3y = 5 hold at (0.8, 1.4).
    assert!((last[column("x[1]")] - 0.8).abs() < 1e-12, "{:?}", last);
    assert!((last[column("x[2]")] - 1.4).abs() < 1e-12, "{:?}", last);
    assert_eq!(last[column("ok")], 0.0);

    // A matrix that is not square is not a shape this body was written
    // for, and the refusal says so rather than reading past its end.
    let refusal = parse_model(
        "model M function solve input Real a[:, :]; input Real b[:]; \
         output Real x[2]; output Integer info; \
         external \"FORTRAN 77\" dgesv(a, b, x, info); end solve; \
         Real x[2]; Real ok; \
         equation (x, ok) = solve([1, 2, 3; 4, 5, 6], {1, 2}); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    )
    .unwrap_err()
    .to_string();
    assert!(refusal.contains("written here"), "{refusal}");
}

/// A system whose right-hand side is a matrix is solved column by
/// column. `Matrices.solve2(A, B)` hands LAPACK's `dgesv` a `B[2, 3]`,
/// and the count of numbers alone cannot say how wide a side is, so it
/// was refused: "`dgesv` is written here, and not for what it was
/// handed". With `A = [1, 2; 3, 4]` and `B = [4, 8, -12; 6, 12, -18]`
/// the answer is `X = [-2, -4, 6; 3, 6, -9]`.
#[test]
fn a_system_with_a_matrix_side_is_solved_column_by_column() {
    let result = run("model M function solve2 input Real a[:, size(a, 1)]; \
         input Real b[size(a, 1), :]; \
         output Real x[size(a, 1), size(b, 2)] = b; output Integer info; \
         external \"FORTRAN 77\" dgesv(a, b, x, info); end solve2; \
         Real x[2, 3]; Real ok; \
         equation (x, ok) = solve2([1, 2; 3, 4], [4, 8, -12; 6, 12, -18]); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;");
    let column = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    let got: Vec<f64> = ["x[1,1]", "x[1,2]", "x[1,3]", "x[2,1]", "x[2,2]", "x[2,3]"]
        .iter()
        .map(|name| last[column(name)])
        .collect();
    for (got, want) in got.iter().zip([-2.0, -4.0, 6.0, 3.0, 6.0, -9.0]) {
        assert!((got - want).abs() < 1e-9, "{got:?} against {want}");
    }
    assert_eq!(last[column("ok")], 0.0);
}

/// A parameter whose value is a solve is worked out before the run.
///
/// The pump characteristics of the standard library fit a quadratic
/// through three operating points, and every parameter downstream of
/// the fit is bound to a solve of a three by three matrix written out
/// in full. The side of the run that settles parameters took an
/// argument apart one level deep, so what reached the body was three
/// rows rather than nine numbers; the shape did not fit, the body
/// answered nothing, and the name came back as one nothing works out.
#[test]
fn a_parameter_bound_to_a_solve_of_a_written_out_matrix_is_worked_out() {
    let result = run(
        "model M function solve input Real a[:, size(a, 1)]; input Real b[size(a, 1)]; \
         output Real x[size(a, 1)]; output Integer info; \
         external \"FORTRAN 77\" dgesv(a, b, x, info); end solve; \
         parameter Real c[3] = solve([1, 0, 0; 1, 0.25, 0.0625; 1, 0.5, 0.25], {100, 60, 0}); \
         Real y; \
         equation y = c[2]; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M;",
    );
    let column = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    // The quadratic through (0, 100), (0.25, 60) and (0.5, 0) has the
    // coefficients 100, -120 and -160, and the slope at the origin is
    // the second of them.
    assert!((last[column("y")] + 120.0).abs() < 1e-9, "{:?}", last);
}

/// A logical operator on things only the array pass can settle.
///
/// `anyTrue` is written as `size(b, 1) > 0 and max(b)`, and both sides
/// are questions about a vector that only this pass can answer: the
/// length of an input declared `[:]`, and the largest of its elements.
/// The pass had no rule for `and`, so the whole expression went off to
/// the scalar path, where the vector arrives whole and is turned down
/// for being an array. Seventeen models could not be flattened for
/// that, the state graphs among them - they ask whether any branch of
/// a split has been reset, and that is exactly this call.
#[test]
fn a_logical_operator_settles_what_only_shapes_can_answer() {
    let result = run("package Top \
           function anyTrue input Boolean b[:]; \
             output Boolean r = size(b, 1) > 0 and max(b); \
             algorithm end anyTrue; \
           model M \
             Boolean v[3] = {false, time > 0.5, false}; \
             Boolean q = anyTrue(v); \
             annotation(experiment(StopTime=1)); \
           end M; \
         end Top;");
    let last = result.rows.last().expect("a final row");
    let names = &result.columns;
    let q = last[names
        .iter()
        .position(|n| n == "q")
        .expect("q is written out")];
    // Past half a second the middle element is true, so any of them is.
    assert!(
        q > 0.5,
        "the vector's own questions should be answered before `and`: {q}"
    );
}

/// A derivative another equation already states may be read anywhere
/// in a third: inside a comparison, either side of an `and` or an
/// `or`, under a negation, in any branch of a choice. Each of those
/// has to hand the derivative on by the name the run knows it by.
#[test]
fn a_derivative_is_named_wherever_it_is_read() {
    let result = run("model M Real x; Real y; equation der(x) = 3; \
         y = if (der(x) > 0 and not (der(x) < -1)) or der(x) == 0 then -der(x) else 2; \
         annotation(experiment(StopTime = 1, Interval = 0.5, Tolerance = 1e-10)); end M;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| result.columns.iter().position(|n| n == name).unwrap();
    assert!(
        (last[at("y")] + 3.0).abs() < 1e-9,
        "the branch the derivative chose, and what it came to: {}",
        last[at("y")]
    );
}

#[test]
fn an_if_equation_asking_whether_the_run_has_begun_takes_the_running_branch() {
    // The hysteresis models write `if initial() then k = 0.01; else
    // ... end if` to give a state something to hold in the instant
    // before the run. Choosing a branch happens before the flag exists,
    // and what holds for every instant of the run is the other branch.
    let result = run("model M Real x(start = 0); Real k; \
         equation der(x) = k; \
         if initial() then k = 0; else k = 1; end if; \
         annotation(experiment(StopTime=1.0, Interval=0.1)); end M;");
    let last = result.rows.last().unwrap();
    let k = result.columns.iter().position(|n| n == "k").unwrap();
    assert!((last[k] - 1.0).abs() < 1e-9, "k = {}", last[k]);
}

/// A run begins where the model asked it to. The force-stroke curves
/// of the flux tubes sweep a coil from `-4` millimetres, `time`
/// standing for the position rather than for a clock.
#[test]
fn a_run_begins_where_the_model_asked() {
    let result = run("model M Real x; equation x = time; \
         annotation (experiment(StartTime = -4, StopTime = 4)); end M;");
    let first = result.rows.first().unwrap();
    let last = result.rows.last().unwrap();
    assert!((first[0] + 4.0).abs() < 1e-9, "starts at -4: {first:?}");
    assert!((last[0] - 4.0).abs() < 1e-9, "ends at 4: {last:?}");
    // `time` is what it says it is on both ends.
    assert!((first[1] + 4.0).abs() < 1e-9, "{first:?}");
}

/// A flexible `:` length is read from the value a component is given,
/// and a value handed down beats the one its declaration wrote. Two
/// instances of one block each measure their own.
#[test]
fn each_instance_measures_the_value_it_was_handed() {
    let result = run("package P block B \
         parameter Real v[:] = {0, 1}; \
         parameter Integer n = size(v, 1); \
         output Real y; \
         equation y = n; end B; \
         model M B a(v = {2, 4, 6, 8}); B b(v = {1, 3}); \
         Real p; Real q; equation p = a.y; q = b.y; end M; end P;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| {
        result
            .columns
            .iter()
            .position(|c| c == name)
            .map(|i| last[i])
            .unwrap_or_else(|| panic!("no column {name} in {:?}", result.columns))
    };
    // Four and two, each from its own value rather than from the
    // declaration's default of two, and not from each other.
    assert_eq!(at("p"), 4.0, "{:?}", result.columns);
    assert_eq!(at("q"), 2.0, "{:?}", result.columns);

    // The same for a matrix and for a range read off one.
    let table = run("package P block B \
         parameter Real t[:,:] = [0, 1]; \
         parameter Integer cols[:] = 2:size(t, 2); \
         output Real y; \
         equation y = size(cols, 1); end B; \
         model M B b(t = [0, 10, 20; 1, 30, 40]); Real z; \
         equation z = b.y; end M; end P;");
    let last = table.rows.last().unwrap();
    let z = table.columns.iter().position(|c| c == "z").unwrap();
    assert_eq!(last[z], 2.0, "columns 2:3 is two");
}

/// A value handed to a base may ask how long an array of the class
/// handing it down is: `extends MO(final nout = size(columns, 1))` is
/// how the table blocks say how many outputs they have. The base is
/// instantiated next and has never heard of `columns`, so the question
/// is answered where the modifier was written.
#[test]
fn a_modifier_handed_to_a_base_is_worked_out_where_it_was_written() {
    let result = run("package P partial block MO parameter Integer n = 1; \
         output Real y[n]; end MO; \
         block Table extends MO(final n = size(cols, 1)); \
         parameter Real t[:,:] = [0, 1]; \
         parameter Integer cols[:] = 2:size(t, 2); \
         equation for i in 1:n loop y[i] = i; end for; end Table; \
         model M Table b(t = [0, 10, 20; 1, 30, 40]); \
         Real u; Real v; equation u = b.y[1]; v = b.y[2]; end M; end P;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| {
        result
            .columns
            .iter()
            .position(|c| c == name)
            .map(|i| last[i])
            .unwrap_or_else(|| panic!("no column {name} in {:?}", result.columns))
    };
    // Two columns, so two outputs, and each is its own place.
    assert_eq!(at("u"), 1.0);
    assert_eq!(at("v"), 2.0);
}

/// The same, with the table built by a comprehension over arrays of
/// the model: `table = {{a[j], b[j], c[j]} for j in 1:size(a, 1)}` is
/// how `IMC_withLosses` hands its measured data to a table block. The
/// base settles `n` to two under its full path, and the block must
/// not then ask its own declaration again and take the base's default
/// of one: the loop wrote `y[1]` alone and `y[2]` was left to nobody.
#[test]
fn a_length_a_base_settled_from_a_comprehension_is_not_asked_again() {
    let result = run("package P partial block MO parameter Integer n = 1; \
         output Real y[n]; end MO; \
         block Table extends MO(final n = size(t, 2) - 1); \
         parameter Real t[:,:]; \
         equation for i in 1:n loop y[i] = t[2, i + 1]; end for; end Table; \
         model M parameter Real a[:] = {0, 1, 2}; parameter Real b[:] = {0, 10, 20}; \
         parameter Real c[:] = {0, 100, 200}; \
         Table k(t = {{a[j], b[j], c[j]} for j in 1:size(a, 1)}); \
         Real u; Real v; equation u = k.y[1]; v = k.y[2]; end M; end P;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| {
        result
            .columns
            .iter()
            .position(|c| c == name)
            .map(|i| last[i])
            .unwrap_or_else(|| panic!("no column {name} in {:?}", result.columns))
    };
    assert_eq!(at("u"), 10.0);
    assert_eq!(at("v"), 100.0);
}

/// `min` and `max` take two numbers or one array. A block takes the
/// longer of two lengths with `max([size(a, 1); size(b, 1)])`, which
/// is one argument holding both.
#[test]
fn min_and_max_fold_over_one_array_as_well_as_two_numbers() {
    let result = run("model M parameter Integer n = max([2; 1]); \
         parameter Integer m = min({5, 3, 4}); \
         Real y[n]; Real z; \
         equation for i in 1:n loop y[i] = i; end for; z = m; end M;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| {
        result
            .columns
            .iter()
            .position(|c| c == name)
            .map(|i| last[i])
    };
    // `max([2; 1])` is two, so there is a second element to name.
    assert!(at("y[2]").is_some(), "{:?}", result.columns);
    assert_eq!(at("z"), Some(3.0));
}

/// A value handed to a component may name a constant array of the
/// class handing it down: a table block is given one of three curves
/// the class keeps. A constant has no elements to build, so it never
/// reached the table of shapes the component is instantiated with, and
/// the length could not be read from it.
#[test]
fn a_component_may_be_handed_a_constant_array_of_the_class_above() {
    let result = run("package P type Kind = enumeration(A, B); \
         block Sink parameter Real tab[:,:] = [0, 1]; output Real y; \
         equation y = size(tab, 1); end Sink; \
         block Pick parameter Kind k = Kind.A; \
         Sink s(final tab = if k == Kind.A then One else Two); \
         output Real y; \
         protected constant Real One[:,2] = [0,1; 1,0]; \
         constant Real Two[:,2] = [0,1; 0.5,0.5; 1,0]; \
         equation y = s.y; end Pick; \
         model M Pick a(k = Kind.A); Pick b(k = Kind.B); \
         Real p; Real q; equation p = a.y; q = b.y; end M; end P;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| {
        result
            .columns
            .iter()
            .position(|c| c == name)
            .map(|i| last[i])
            .unwrap_or_else(|| panic!("no column {name} in {:?}", result.columns))
    };
    // Two rows in the first curve, three in the second, and each
    // instance reads the one it was given.
    assert_eq!(at("p"), 2.0);
    assert_eq!(at("q"), 3.0);
}

/// A matrix written with `[ ; ]` stacks what it is given rather than
/// laying it out: `[v, w]` where `v` is a vector of four is four rows,
/// not one. Counting the rows as written answers four times too small,
/// and a shape said wrongly is worse than none.
#[test]
fn a_matrix_of_vectors_is_measured_by_what_it_stacks() {
    let result = run("package P block Sink parameter Real tab[:,:] = [0, 1]; \
         output Real y; equation y = size(tab, 1); end Sink; \
         block Src parameter Real v[4] = {1, 2, 3, 4}; \
         parameter Real w[4] = {5, 6, 7, 8}; \
         Sink s(final tab = [v, w]); output Real y; \
         equation y = s.y; end Src; \
         model M Src a; Real z; equation z = a.y; end M; end P;");
    let last = result.rows.last().unwrap();
    let z = result.columns.iter().position(|c| c == "z").unwrap();
    // Four rows of two, not one row of two.
    assert_eq!(last[z], 4.0, "{:?}", result.columns);

    // A matrix of plain numbers still says its shape by how it is
    // written, which is the case this measurement was added for.
    let plain = run("package P block Sink parameter Real tab[:,:] = [0, 1]; \
         output Real y; equation y = size(tab, 1); end Sink; \
         model M Sink s(tab = [0, 10; 1, 20; 2, 30]); Real z; \
         equation z = s.y; end M; end P;");
    let last = plain.rows.last().unwrap();
    let z = plain.columns.iter().position(|c| c == "z").unwrap();
    assert_eq!(last[z], 3.0);
}

/// A record may take its fields from a base rather than write them:
/// `redeclare record extends ThermodynamicState` is how a medium says
/// its state is the one it inherits. A function taking that state was
/// told it takes nothing at all.
#[test]
fn a_record_that_extends_carries_the_fields_it_inherits() {
    let result = run("package P partial package Base \
         replaceable record ThermodynamicState Real p; Real T; \
         end ThermodynamicState; \
         replaceable partial function density \
         input ThermodynamicState state; output Real d; end density; \
         end Base; \
         package Simple extends Base; \
         redeclare record extends ThermodynamicState end ThermodynamicState; \
         redeclare function extends density \
         algorithm d := state.p / state.T; end density; end Simple; \
         model M Simple.ThermodynamicState st; Real y; \
         equation st.p = 100; st.T = 4; y = Simple.density(st); end M; end P;");
    let last = result.rows.last().unwrap();
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    // A hundred over four: the state carried both its inherited fields.
    assert_eq!(last[y], 25.0, "{:?}", result.columns);
}

/// A bus member nobody connects to stands at zero.
#[test]
fn a_declared_bus_member_nothing_connects_to_stands_at_zero() {
    // An expandable connector usually declares nothing and takes the
    // members its connections name. The standard library's control bus
    // declares the five it expects as well, and a declared member no
    // `connect` reaches has no equation at all - so the model came out
    // with one unknown more than it had equations. 9.1.3 says what it
    // is worth: a potential variable with no connections is zero.
    let result = run(
        "package P expandable connector Bus Real signal1; Real signal2; \
         Boolean flag; end Bus; \
         connector Signal = output Real; \
         model Source Signal y; equation y = time; end Source; \
         model M Bus bus; Source src; Real y; \
         equation connect(src.y, bus.signal1); y = bus.signal1; \
         annotation(experiment(StopTime = 1, Interval = 1)); end M; end P;",
    );
    let at = |name: &str| {
        let column = result
            .columns
            .iter()
            .position(|held| held == name)
            .unwrap_or_else(|| panic!("{name} is not a column: {:?}", result.columns));
        result.rows[result.rows.len() - 1][column]
    };
    assert_eq!(at("bus.signal2"), 0.0);
    // A Boolean member stands at false, which is zero carried as a
    // truth rather than a number equated to one.
    assert_eq!(at("bus.flag"), 0.0);
}

/// A table asked to repeat may be differentiated.
///
/// A periodic table wraps its abscissa with `mod`, and the derivative
/// of the block that reads it could not be taken: `mod` was not a
/// call the differentiator knew, so sixteen models came out
/// structurally singular. What the wrap comes to between its steps is
/// a straight line, so the derivative is the one the table would have
/// had were it never wrapped.
#[test]
fn a_repeating_time_table_may_be_differentiated() {
    // `0, 2, 6` against `0, 1, 2`, repeating: a slope of 2 over the
    // first second of each period and 4 over the second.
    let source = |extrapolation: u32| {
        format!(
            "{TIME_TABLE} model M \
             Times.Handle h = Times.Handle(\"NoName\", \"NoName\", [0, 0; 1, 2; 2, 6], \
               0, {{2}}, 1, {extrapolation}, 0); \
             Real y; Real slope; \
             equation y = Times.getValue(h, 1, time, 0, 0); slope = der(y); \
             annotation(experiment(StopTime = 0.75, Interval = 0.25, \
               Tolerance = 1e-10)); end M;"
        )
    };
    let slope_of = |extrapolation: u32| {
        let result = run(&source(extrapolation));
        let which = result.columns.iter().position(|c| c == "slope").unwrap();
        result.rows.last().unwrap()[which]
    };
    // Periodic is 3; carrying the last line on is 2. Inside the first
    // period the two tables are the same table, so their slopes are
    // the same slope - which is the whole of what the rule claims.
    let repeating = slope_of(3);
    assert!((repeating - 2.0).abs() < 1e-6, "{repeating}");
    assert!(
        (repeating - slope_of(2)).abs() < 1e-9,
        "wrapped {repeating} against unwrapped {}",
        slope_of(2)
    );
}

/// A body written here may answer several numbers to a parameter.
///
/// A random generator gives a value and the state it moved to, and
/// the standard library builds a generator's first state by drawing
/// ten numbers from a seed - so the whole nest of calls has to come
/// to a number before the run starts, not during it.
#[test]
fn a_body_written_here_answers_a_parameter_too() {
    let result = run("model M \
         function draw input Integer low; input Integer high; output Real r; \
           protected Integer s[2]; \
           algorithm (r, s) := random({low, high}); end draw; \
         function random input Integer state[2]; output Real r; output Integer out[2]; \
           external \"C\" ModelicaRandom_xorshift64star(state, out, r); end random; \
         parameter Real drawn = draw(126247697, 0); \
         Real y; equation y = drawn; \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    let value = result.rows.last().unwrap()[y];
    // The same number the run would have drawn, worked out before it.
    assert!((value - 0.054353923013481964).abs() < 1e-15, "{value}");
}

/// A run of elements given one place of an answer takes the places
/// after it.
///
/// A body written here answers with several numbers at once, and an
/// array output of it arrives as one place of that answer. Counted as
/// a single value against the elements, it was refused for the count;
/// each element now takes the place after the one before it.
#[test]
fn a_run_of_elements_takes_the_places_after_the_first() {
    let result = run("model M \
         function random input Integer state[2]; output Real r; output Integer out[2]; \
           external \"C\" ModelicaRandom_xorshift64star(state, out, r); end random; \
         function first input Integer seed; output Integer state[2]; protected Real r; \
           algorithm (r, state) := random({seed, 0}); state[1:2] := state; end first; \
         parameter Integer s[2] = first(126247697); \
         Real y; equation y = s[1] + s[2]; \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let y = result.columns.iter().position(|c| c == "y").unwrap();
    let value = result.rows.last().unwrap()[y];
    // Both halves of the state the generator moved to, added: what
    // matters is that each element is a number of its own rather than
    // the whole answer twice.
    assert!(value.is_finite(), "{value}");
    let first = result.columns.iter().position(|c| c == "s[1]");
    let second = result.columns.iter().position(|c| c == "s[2]");
    if let (Some(first), Some(second)) = (first, second) {
        let row = result.rows.last().unwrap();
        assert!(
            row[first] != row[second],
            "{:?} {:?}",
            row[first],
            row[second]
        );
    }
}

/// A derivative rule belongs to the function the compiler answers
/// itself, and those arrive with their package path resolved away to
/// nothing - `.sin`, an empty head and a bare dot. A name with a path
/// still on it is somebody's own function: the multibody library asks
/// `world.gravityAcceleration` nearly seven thousand times in one
/// corpus run, and a component may just as well hold an `exp` of its
/// own. Shortening any dotted name to its tail would hand those the
/// built-in's derivative - a wrong number rather than a refusal, the
/// same fault as a namesake of `fill` taking the built-in's shape.
#[test]
fn a_namesake_of_a_built_in_does_not_take_its_derivative() {
    // `world.exp` is the model's own function, reached through the
    // component that holds it, and its body is what the derivative is
    // taken of: `7*time` differentiates to `7`. Through the built-in's
    // rule it would have been differentiated as `exp(time)` and
    // simulated a number nobody wrote, which is the fault this test
    // was written for; the guard is now the answer being right rather
    // than the model being refused.
    let run = run("model M \
           model W function exp input Real u; output Real y; \
             algorithm y := 7*u; end exp; end W; \
           W world; Real u; Real y; \
           equation \
             u = world.exp(time); \
             y = der(u); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); end M;");
    let last = run.rows.last().unwrap();
    let at = |name: &str| last[run.columns.iter().position(|c| c == name).unwrap()];
    assert!(
        (at("y") - 7.0).abs() < 1e-9,
        "der(7*time) is 7, got {}",
        at("y")
    );
    assert!(
        (at("u") - 7.0).abs() < 1e-9,
        "7*time at time 1 is 7, got {}",
        at("u")
    );
}

/// And only where it really does not move: `abs` of a state is still
/// refused, because there the discontinuity is real and the answer
/// would be a guess.
#[test]
fn abs_of_something_that_moves_is_still_refused() {
    let refusal = refused(
        "model M Real x(start = 1, fixed = true); Real u; Real y; \
         equation \
           der(x) = -x; \
           u = abs(x); \
           y = der(u); \
         annotation(experiment(StopTime = 1, Interval = 0.5)); end M;",
    );
    assert!(refusal.contains("abs"), "{refusal}");
}

/// A coefficient the model works out to be zero is a zero, whether a
/// parameter says so outright or an equation reads it off parameters
/// that do. `c = e3*e2 + ... - e1*sin(phi)` about an axis with no
/// first component is nothing at all, however the angle moves; and an
/// equation divided through by that nothing turns the block's first
/// residual into an infinity before Newton takes a step, which is
/// reported against the solver - the one place nothing is wrong.
#[test]
fn a_coefficient_an_equation_settles_to_zero_is_not_divided_by() {
    let run = run("model M parameter Real e1 = 0; parameter Real e2 = 0; \
         parameter Real e3 = 1; Real phi(start = 0.1); Real c; Real x; Real y; \
         equation \
           der(phi) = 1; \
           c = (e3*e2) + ((0 - (e3*e2))*cos(phi)) - (e1*sin(phi)); \
           c*x = y - 1; \
           y = 3*x + 2; \
         annotation(experiment(StopTime = 0.1, Interval = 0.05)); end M;");
    let last = run.rows.last().unwrap();
    let at = |name: &str| last[run.columns.iter().position(|c| c == name).unwrap()];
    // With `c` zero the pair reads `y = 1` and `y = 3x + 2`.
    assert!(
        (at("c") - 0.0).abs() < 1e-12,
        "c should be zero, got {}",
        at("c")
    );
    assert!(
        (at("y") - 1.0).abs() < 1e-9,
        "y should be 1, got {}",
        at("y")
    );
    assert!(
        (at("x") - (-1.0 / 3.0)).abs() < 1e-9,
        "x should be -1/3, got {}",
        at("x")
    );
}

/// A class may write a declaration its base already wrote, word for
/// word, and the language says the element is included once. The
/// quasi-static magnetic library does exactly this: `TwoPortElementary`
/// declares `omega = der(port_p.reference.gamma)` and `EddyCurrent`,
/// which extends it, declares the same line again. Taken as two
/// elements the model has two equations for one derivative and is
/// refused outright, which is what twenty-four models of the standard
/// library met.
#[test]
fn a_declaration_repeated_from_a_base_is_one_element() {
    let result = run("model Base Real w = der(g); Real g; end Base; \
         model D extends Base; Real w = der(g); \
         equation g = 2.0 * time; \
         annotation(experiment(StopTime=1.0, Interval=0.1)); end D;");
    let last = result.rows.last().unwrap();
    let w = last[1];
    assert!((w - 2.0).abs() < 1e-9, "w={w}, expected 2");
}

/// And a binding is not what makes a declaration a repetition. The
/// quasi-static electrical library declares a bare `SI.AngularVelocity
/// omega` in `TwoPinElementary`, states it in an equation there, and
/// declares the identical bare `omega` again in `TwoPin`, which extends
/// it. Asking for a binding to be present let that shape through, and
/// the flat model carried two unknowns called `omega` with one equation
/// between them - every quasi-static component of the library one
/// unknown over, and `SeriesResonance` refused as unbalanced.
#[test]
fn a_declaration_repeated_without_a_binding_is_one_element() {
    let result = run("model Base Real w; Real g; equation w = der(g); end Base; \
         model D extends Base; Real w; \
         equation g = 2.0 * time; \
         annotation(experiment(StopTime=1.0, Interval=0.1)); end D;");
    let last = result.rows.last().unwrap();
    let w = last[1];
    assert!((w - 2.0).abs() < 1e-9, "w={w}, expected 2");
}

/// And the two declarations need not stand one above the other: two
/// bases of one class may each declare the name, in words that differ.
/// `PartialTwoPortTransport` declares the mass flow with a state
/// selection written on it, `PartialLumpedFlow` declares it plainly,
/// and every fitting of the fluid library extends both. Written out
/// twice the flat model carries two unknowns where the equations
/// settle one, and the sensors and orifices of the library were
/// refused as unbalanced with the second copy named.
#[test]
fn a_declaration_from_two_bases_is_one_element() {
    let result = run("model A Real w(start = 0.0); end A; \
         model B Real w; end B; \
         model D extends A; extends B; Real y; \
         equation w = 2.0 * time; y = 3.0 * w; \
         annotation(experiment(StopTime=1.0, Interval=0.1)); end D;");
    let at = |name: &str| {
        let column = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[column]
    };
    let (w, y) = (at("w"), at("y"));
    assert!((w - 2.0).abs() < 1e-9, "w={w}, expected 2");
    assert!((y - 6.0).abs() < 1e-9, "y={y}, expected 6");
}

/// Two bases declaring one name is a repetition only where they say
/// the same about its value. Where they bind different values there
/// is nothing to choose between them, and taking the first would give
/// `w = 2` for a model that also says `w = 3` - a wrong number worn
/// as a right one. The refusal names both.
#[test]
fn a_name_two_bases_bind_differently_is_refused() {
    let message = parse_model(
        "model A Real w = 2.0; end A; \
         model B Real w = 3.0; end B; \
         model D extends A; extends B; Real y; \
         equation y = w; \
         annotation(experiment(StopTime=1.0, Interval=0.5)); end D;",
    )
    .expect_err("two bases binding different values")
    .message;
    assert!(
        message.contains("declared twice over with different values"),
        "message={message}"
    );
    assert!(
        message.contains('2') && message.contains('3'),
        "message={message}"
    );
}

/// And a binding on the second base alone is a difference too: silent
/// against spoken. Dropped, its declaration equation went with it and
/// the model was refused as unbalanced about some other name, which
/// says nothing about where the value went.
#[test]
fn a_name_bound_by_the_second_base_alone_is_refused() {
    let message = parse_model(
        "model A Real w; end A; \
         model B Real w = 3.0; end B; \
         model D extends A; extends B; Real y; \
         equation y = w; \
         annotation(experiment(StopTime=1.0, Interval=0.5)); end D;",
    )
    .expect_err("two bases binding different values")
    .message;
    assert!(
        message.contains("declared twice over with different values"),
        "message={message}"
    );
    assert!(message.contains("no value"), "message={message}");
}

#[test]
fn a_derivative_scaled_by_a_zero_parameter_is_an_algebraic_relation() {
    // An inductor with `L = 0` is a library saying the branch is
    // shorted: `L * der(i) = v` means `v = 0`, and a run that divided
    // by the coefficient instead would meet a singularity at the
    // first step. The current is then what the resistor allows.
    let result = run("model Z parameter Real L = 0.0; parameter Real R = 5.0; \
         parameter Real e = 10.0; Real i(start = 0.0); Real v; \
         equation L*der(i) = v; e = R*i + v; \
         annotation(experiment(StopTime=0.1, Interval=0.01)); end Z;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| {
        let column = result.columns.iter().position(|c| c == name).unwrap();
        last[column]
    };
    let (i, v) = (at("i"), at("v"));
    assert!(v.abs() < 1e-9, "voltage over a shorted branch: {v}");
    assert!((i - 2.0).abs() < 1e-9, "current: {i}, expected 2");
}

#[test]
fn any_term_scaled_by_a_zero_parameter_is_dropped_from_the_relation() {
    // A Spice3 card leaves a series resistance at zero, and
    // `i*R = vs - vC` then says `vs = vC`: a constraint on the state,
    // with the current left to the capacitor's own equation. Read with
    // the product standing, the equation named `i` for the matching and
    // the block of one handed Newton a row with nothing in it, refused
    // as an underdetermined loop. The current is `C*der(vC)`, which is
    // `cos(time)` for a capacitor held to a sine.
    let result = run("model ZRX parameter Real R = 0; parameter Real C = 1; \
         Real vC(start = 0, fixed = true); Real i, vs; \
         equation vs = sin(time); C*der(vC) = i; i*R = vs - vC; \
         annotation(experiment(StopTime = 1)); end ZRX;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| {
        let column = result.columns.iter().position(|c| c == name).unwrap();
        last[column]
    };
    assert!(
        (at("i") - 1f64.cos()).abs() < 1e-4,
        "current: {}, expected cos(1)",
        at("i")
    );
}

#[test]
fn a_zero_element_of_an_array_parameter_does_not_quench_the_term_it_scales() {
    // The same circuit as the scalar case above, with the resistance
    // written as the one element of an array. A zero component of a
    // vector is where the vector points rather than a term the model
    // left out: `R.T[2,1] * r[2]` with `r = {0.4, 0, 0}` is what index
    // reduction of a MultiBody gear reads to see the orientation, and
    // quenched it chose states that start at NaN. So the term stands,
    // and this circuit is refused as it was before any quench - which
    // is how the flattener's record of the element, and not the `]`
    // in its name, is seen to decide.
    let source = "model ZE parameter Real R[1] = {0}; parameter Real C = 1; \
         Real vC(start = 0, fixed = true); Real i, vs; \
         equation vs = sin(time); C*der(vC) = i; i*R[1] = vs - vC; \
         annotation(experiment(StopTime = 1)); end ZE;";
    let model = parse_model(source).unwrap();
    let element = model.components.iter().find(|c| c.name == "R[1]").unwrap();
    assert!(element.element_of_an_array, "R[1] is an element of R");
    let scalar = model.components.iter().find(|c| c.name == "C").unwrap();
    assert!(!scalar.element_of_an_array, "C was declared a scalar");
    let refusal = compile(&model)
        .and_then(|compiled| compiled.simulate())
        .map(|_| ())
        .unwrap_err()
        .to_string();
    assert!(
        refusal.contains("underdetermined algebraic loop [\"i\"]"),
        "{refusal}"
    );
}

/// A variable typed by an enumeration and settled by an equation
/// starts at the first literal, not at zero.
///
/// The position of a literal is counted from one, so zero names none
/// of them, and a table read at the value of such a variable indexes
/// off its front. The chain of `if index == k` a run-time subscript
/// becomes falls through to a value that is no number, and the whole
/// of `Electrical.Digital` ran to the end with NaN in its results:
/// `xr = Integer(pre(x))` at the first point gave zero, and
/// `LogicValues[0]` has no element to give back.
#[test]
fn an_enumeration_with_nothing_said_about_it_starts_at_its_first_literal() {
    let result = run("model M type Kind = enumeration(a, b, c); \
         constant Real table[3] = {7, 8, 9}; \
         Kind k; Real y; Real seen; \
         equation k = if time > 0.5 then Kind.c else pre(k); \
         y = table[k]; seen = table[Integer(pre(k))]; \
         annotation(experiment(StopTime = 1, Interval = 0.5, Tolerance = 1e-10)); end M;");
    let at = |name: &str| {
        let index = result.columns.iter().position(|c| c == name).unwrap();
        result.rows[0][index]
    };
    // The first literal, so the first element of the table - and not
    // a value that is no number, which is what an index of zero gave.
    assert_eq!(at("y"), 7.0);
    assert_eq!(at("seen"), 7.0);
}

/// A table may be handed the table of a block declared below it.
///
/// Modelica does not order declarations: `b(table = a.table)` written
/// above `a(table = [...])` is the same model as the two lines the
/// other way round. Declarations are instantiated in the order they
/// are written, so where `b` measures its flexible `:` nothing has
/// measured `a` yet, and the model was refused. The standard library's
/// own tests of the time table write it this way round, five times.
#[test]
fn a_table_handed_from_a_block_declared_below_reads_the_same() {
    let block = "block B parameter Real table[:, :]; \
         Times.Handle h = Times.Handle(\"NoName\", \"NoName\", table, 0, {2}, 1, 2, 0); \
         Real y; equation y = Times.getValue(h, 1, time, 0, 0); end B;";
    let value_of_b = |order: &str| {
        let result = run(&format!(
            "{TIME_TABLE} {block} model M {order} \
             annotation(experiment(StopTime = 1, Interval = 0.25)); end M;"
        ));
        let which = result.columns.iter().position(|c| c == "b.y").unwrap();
        result.rows.last().unwrap()[which]
    };
    let below = value_of_b("B b(table = a.table); B a(table = [0, 0; 1, 2]);");
    let above = value_of_b("B a(table = [0, 0; 1, 2]); B b(table = a.table);");
    assert!((below - 2.0).abs() < 1e-6, "{below}");
    assert!((below - above).abs() < 1e-12, "{below} against {above}");
}

/// A value that reads a vector of a component declared below it comes
/// to the same number as with the component declared first.
///
/// Where the value was worked out, the component below had not been
/// measured, so its vector was taken for a scalar: the value
/// `{1, 1} * basic.r_0 * {1, 1}` came to `{6, 8}` where the answer is
/// `{7, 7}`, and nothing
/// refused it. Handed down as a modifier, a dot product of the same
/// kind was copied once per element and left the model over-determined,
/// which is how every force element of the multibody library draws its
/// connection line.
#[test]
fn a_value_reading_a_component_declared_below_is_read_with_its_shape() {
    let source = |order: &str| {
        format!(
            "model M \
               model Src Real r_0[2]; equation r_0 = {{3, 4}}; end Src; \
               model Line input Real v[2]; input Real len = 1; \
                 Real out[2] = v; Real l = len; end Line; \
               {order} \
               annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M;"
        )
    };
    let reading = "Real y[2] = {1, 1} * basic.r_0 * {1, 1}; \
         Real L = sqrt(basic.r_0 * basic.r_0); \
         Line line(v = {1, 1} * basic.r_0 * {1, 1}, len = sqrt(basic.r_0 * basic.r_0));";
    for order in [
        format!("{reading} Src basic;"),
        format!("Src basic; {reading}"),
    ] {
        let result = run(&source(&order));
        let last = |name: &str| {
            let at = result.columns.iter().position(|c| c == name).unwrap();
            result.rows.last().unwrap()[at]
        };
        for name in ["y[1]", "y[2]", "line.out[1]", "line.out[2]"] {
            assert_eq!(last(name), 7.0, "{name} with {order}");
        }
        assert_eq!(last("L"), 5.0, "{order}");
        assert_eq!(last("line.l"), 5.0, "{order}");
    }
}

#[test]
fn a_member_of_one_element_of_an_array_of_components_keeps_its_shape() {
    // `ports[1].Xi = {0.5}` where each port carries `Xi[1]`: how every
    // source of a moist medium writes its trace fractions. The member
    // was read as a scalar, and the equation refused as one between a
    // scalar and a vector of one.
    let source = "package Q \
         connector Port Real Xi[1]; end Port; \
         model Source Port ports[2]; \
         equation ports[1].Xi = {0.5}; ports[2].Xi = {0.25}; end Source; \
         model Test Source s; \
           annotation(experiment(StopTime = 0.01, Interval = 0.01)); end Test; \
       end Q;";
    let result = run(source);
    let last = |name: &str| {
        let at = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[at]
    };
    assert!((last("s.ports[1].Xi[1]") - 0.5).abs() < 1e-12);
    assert!((last("s.ports[2].Xi[1]") - 0.25).abs() < 1e-12);
}

#[test]
fn a_member_of_a_slice_of_components_keeps_its_inner_axis() {
    // `ports.C_outflow = fill(C_in_internal, nPorts)` where each port
    // carries `C_outflow[nC]`: how every fluid source writes its trace
    // substances. Read as one name per port, the slice lost the inner
    // axis and was refused as `[n]` against `[n, 1]`.
    let result = run("model M \
           connector Port Real C[2]; end Port; \
           Port ports[3]; Real Cin[2]; \
         equation Cin = {0.5, 0.25}; ports.C = fill(Cin, 3); \
           annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M;");
    let last = |name: &str| {
        let at = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[at]
    };
    assert!((last("ports[3].C[1]") - 0.5).abs() < 1e-12);
    assert!((last("ports[3].C[2]") - 0.25).abs() < 1e-12);
    assert!((last("ports[1].C[2]") - 0.25).abs() < 1e-12);
}

#[test]
fn a_connection_to_an_array_input_that_was_left_out_is_dropped() {
    // `C_in[Medium.nC] if use_C_in` with the input off: the side
    // expanded to no names at all, so nothing asked whether it was left
    // out, and the source was refused for connecting nothing to two.
    let result = run("model M \
           package Base constant Integer nC = 0; end Base; \
           package Two extends Base(nC = 2); end Two; \
           model Src replaceable package Medium = Base; \
             parameter Boolean use_C_in = false; \
             input Real C_in[Medium.nC] if use_C_in; \
             Real C_in_internal[Medium.nC]; \
           equation connect(C_in, C_in_internal); \
             if not use_C_in then C_in_internal = fill(0.5, Medium.nC); end if; \
           end Src; \
           package P = Two; \
           Src s(redeclare package Medium = P); \
           annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M;");
    let at = result
        .columns
        .iter()
        .position(|c| c == "s.C_in_internal[2]")
        .unwrap();
    assert!((result.rows.last().unwrap()[at] - 0.5).abs() < 1e-12);
}

#[test]
fn a_stream_member_that_is_an_array_is_mixed_element_by_element() {
    // `inStream(port.C_outflow)` over `C_outflow[nC]` reached the
    // stream reader one element at a time, `C_outflow[1]`, and the
    // connector was said to have no such member. Three ports on a node
    // and one of them pushing: what `a` hears is what `b` pushes.
    let result = run("model M \
           connector P Real p; flow Real m_flow; stream Real C[2]; end P; \
           P a, b, c; Real ca[2]; \
         equation connect(a, b); connect(a, c); \
           a.p = 1; a.m_flow = 0; b.m_flow = -1; \
           a.C = {1, 2}; b.C = {10, 20}; c.C = {30, 40}; \
           ca = inStream(a.C); \
           annotation(experiment(StopTime = 0.01, Interval = 0.01)); end M;");
    let last = |name: &str| {
        let at = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[at]
    };
    // The floor on each weight lets `c` in by a hair, which is the
    // specification's own regularisation and not an error.
    assert!((last("ca[1]") - 10.0).abs() < 1e-6, "{}", last("ca[1]"));
    assert!((last("ca[2]") - 20.0).abs() < 1e-6, "{}", last("ca[2]"));
}

/// An array of the class that extends, handed to a component of the
/// base through the `extends` modifier, as `Test87` and `Test88` of the
/// tables hand theirs. The name `c` is known to the sizing table and
/// not to what was handed down, so it was spread whole over `b.t` and
/// every element bound to the entire array. Cut by its shape, each
/// element takes its own: `b.y = (1 + 2) * time`, 3 at one second.
/// Held back, the old refusal about `c` returns.
#[test]
fn an_array_handed_down_an_extends_clause_is_cut_into_its_elements() {
    let source = "package X4 \
         block B parameter Real t[2] = {0, 0}; Real y = (t[1] + t[2]) * time; end B; \
         partial model Base B b; end Base; \
         model M \
           constant Real c[2] = {1, 2}; \
           extends Base(b(t = c)); \
           annotation(experiment(StopTime = 1, Interval = 0.5)); \
         end M; \
       end X4;";
    let result = run(source);
    let at = result.columns.iter().position(|c| c == "b.y").unwrap();
    let y = result.rows.last().unwrap()[at];
    assert!((y - 3.0).abs() < 1e-12, "{y}");
    let _held = oxidelica_parser::hold_back_sizing_fallback_here();
    let why = refused(source);
    assert!(why.contains("nothing gives a value to `c`"), "{why}");
}

/// The impure generator of `Modelica.Math.Random.Utilities`, drawn
/// from a state written out by hand. Sixteen words 1, 2, ..., 16 (each
/// as its low half and a high half of zero) and the place 0: the first
/// draw reads words 0 and 1 (1 and 2), writes `3 + 2^21 + 2^32` into
/// word 1 and multiplies it by the generator's constant, and the three
/// numbers below are that draw and the next two, worked from
/// Vigna's definition in `ModelicaRandom.c` step by step
/// (`/tmp/m323/IR.mo`). The examples compare the stream name by name,
/// so a generator that draws some other stream is a wrong number, not
/// a different sample. Red on the tree of m323: the draw is refused as
/// C the compiler has none of its own for.
#[test]
fn the_impure_generator_draws_the_stream_its_state_says() {
    let result = run("model IR \
         function setState input Integer s[33]; input Integer id; \
           external \"C\" ModelicaRandom_setInternalState_xorshift1024star(s, size(s, 1), id); \
         end setState; \
         impure function draw input Integer id; output Real y; \
           external \"C\" y = ModelicaRandom_impureRandom_xorshift1024star(id); \
         end draw; \
         impure function init input Integer seed; output Integer id; \
         algorithm setState({1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 8, 0, 9, 0, 10, 0, 11, 0, 12, 0, 13, 0, 14, 0, 15, 0, 16, 0, 0}, seed); id := seed; end init; \
         parameter Integer id = init(7); \
         discrete Real y(start = 0); \
         equation when sample(0.1, 0.1) then y = draw(id); end when; \
         annotation(experiment(StopTime = 0.35, Interval = 0.05)); end IR;");
    let at = result.columns.iter().position(|c| c == "y").unwrap();
    let after = |t: f64| {
        result
            .rows
            .iter()
            .find(|row| (row[0] - t).abs() < 1e-9)
            .map(|row| row[at])
            .unwrap()
    };
    assert_eq!(after(0.15), 0.2513150092458146);
    assert_eq!(after(0.25), 0.5358190340172654);
    assert_eq!(after(0.35), 0.5259321584469488);
}

/// Two draws in one algorithm are the first number of the stream and
/// the second, in the order the statements are written: the state is
/// one, and each draw moves it on before the next reads it. The same
/// hand-worked stream as the test above, so the second draw of the
/// first tick is the second number of that stream and the first draw
/// of the second tick is the third. And a draw read twice - the
/// integer generator reads its real draw in two places - is one draw:
/// `twice` is `a + a` and the stream is not moved for the second `a`.
#[test]
fn two_draws_in_one_algorithm_are_taken_in_the_order_written() {
    let result = run("model IR2 \
         function setState input Integer s[33]; input Integer id; \
           external \"C\" ModelicaRandom_setInternalState_xorshift1024star(s, size(s, 1), id); \
         end setState; \
         impure function draw input Integer id; output Real y; \
           external \"C\" y = ModelicaRandom_impureRandom_xorshift1024star(id); \
         end draw; \
         impure function doubled input Integer id; output Real y; protected Real a; \
         algorithm a := draw(id); y := a + a; end doubled; \
         impure function init input Integer seed; output Integer id; \
         algorithm setState({1, 0, 2, 0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 8, 0, 9, 0, 10, 0, 11, 0, 12, 0, 13, 0, 14, 0, 15, 0, 16, 0, 0}, seed); id := seed; end init; \
         parameter Integer id = init(7); \
         discrete Real first(start = 0); discrete Real second(start = 0); \
         discrete Real twice(start = 0); \
         algorithm when sample(0.1, 1) then first := draw(id); second := draw(id); end when; \
         when sample(0.2, 1) then twice := doubled(id); end when; \
         annotation(experiment(StopTime = 0.3, Interval = 0.05)); end IR2;");
    let column = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    assert_eq!(last[column("first")], 0.2513150092458146);
    assert_eq!(last[column("second")], 0.5358190340172654);
    assert_eq!(last[column("twice")], 2.0 * 0.5259321584469488);
}

/// The cartesian pendulum with what the model says about its states.
/// Started at 45 degrees, `x^2 + y^2 = 1` weighs both positions the
/// same, and the tie is the model's to decide: what it would rather keep
/// as a state is kept.
fn pendulum_states(x_says: &str, y_says: &str, x0: &str, y0: &str) -> Vec<String> {
    let source = format!(
        "model P \
           Real x(start = {x0}, stateSelect = StateSelect.{x_says}); \
           Real y(start = {y0}, stateSelect = StateSelect.{y_says}); \
           Real vx(stateSelect = StateSelect.{x_says}); \
           Real vy(stateSelect = StateSelect.{y_says}); Real lam; \
         equation der(x) = vx; der(y) = vy; \
           der(vx) = -lam*x; der(vy) = -lam*y - 9.81; x^2 + y^2 = 1; end P;"
    );
    compile(&parse_model(&source).unwrap()).unwrap().states
}

#[test]
fn a_tie_between_positions_keeps_the_one_the_model_prefers() {
    let half = "0.7071067811865476";
    let minus = "-0.7071067811865476";
    assert_eq!(
        pendulum_states("prefer", "default", half, minus),
        vec!["x", "vx"]
    );
    assert_eq!(
        pendulum_states("default", "prefer", half, minus),
        vec!["y", "vy"]
    );
    assert_eq!(
        pendulum_states("default", "never", half, minus),
        vec!["x", "vx"]
    );
    assert_eq!(
        pendulum_states("never", "avoid", half, minus),
        vec!["y", "vy"]
    );
}

/// `always` is not a weight: the lighter `y` is demoted rather than the
/// `x` the constraint determines more strongly, because the model said
/// `x` is a state. Where only the `always` one is determined at all -
/// the pendulum level, `x = 1`, `y = 0` - it is demoted anyway, since
/// standing aside for a candidate the constraint has no slope in leaves
/// a block that cannot be solved.
#[test]
fn a_state_the_model_says_is_always_one_is_not_demoted_while_another_can_be() {
    assert_eq!(
        pendulum_states("always", "default", "0.8", "-0.6"),
        vec!["x", "vx"]
    );
    assert_eq!(
        pendulum_states("default", "default", "0.8", "-0.6"),
        vec!["y", "vy"]
    );
    assert_eq!(
        pendulum_states("always", "default", "1", "0"),
        vec!["y", "vy"]
    );
}

/// `der` of an expression linear in its moving names is the same
/// combination of their derivatives: `der(k*x + 3) = -x` is
/// `k*der(x) = -x`, a decay at rate `1/k`. It used to be refused as a
/// `der` outside a state equation. A product of two moving names is
/// not linear and is still refused.
#[test]
fn der_of_a_linear_expression_is_the_same_of_the_derivatives() {
    let result = run(
        "model D parameter Real k = 2; Real x(start = 1, fixed = true); \
         equation der(k*x + 3) = -x; \
         annotation(experiment(StopTime=1.0, Interval=0.5, Tolerance=1e-10)); end D;",
    );
    let last = result.rows.last().unwrap();
    let x = last[result.columns.iter().position(|c| c == "x").unwrap()];
    assert!(
        (x - (-0.5f64).exp()).abs() < 1e-7,
        "x(1)={x}, expected e^-0.5"
    );
    let refusal = refused(
        "model D Real x(start = 1, fixed = true); Real y(start = 1); \
         equation der(x*y) = -x; y = 1 + time; \
         annotation(experiment(StopTime=1.0)); end D;",
    );
    assert!(refusal.contains("der"), "{refusal}");
}

#[test]
fn a_subscript_after_a_member_of_an_array_of_components_goes_to_the_member() {
    // `s.e[1]` over `Src s[2]` is the first `e` of each component. Read
    // the other way it was the whole `e` of the first one, which has the
    // same length here and so gave 10 where 3 was owed without a word.
    let result = run("model W model Src parameter Real v = 1; Real e[2]; \
         equation e[1] = v; e[2] = 10*v; end Src; \
         Src s[2](v = {1, 3}); Real z[2]; equation z = s.e[1]; \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end W;");
    let at = |name: &str| {
        let i = result.columns.iter().position(|n| n == name).unwrap();
        result.rows[0][i]
    };
    assert_eq!(at("z[1]"), 1.0);
    assert_eq!(at("z[2]"), 3.0);
}

#[test]
fn a_connect_may_take_one_port_of_each_of_an_array_of_components() {
    // `connect(s.ports[1], k.top)` joins `s[1].ports[1]` to `k.top[1]`
    // and `s[2].ports[1]` to `k.top[2]`, as the batch plant's tank test
    // writes it; it was refused as one connector against two.
    let result = run("model C connector P Real e; flow Real f; end P; \
         model Src P ports[1]; parameter Real v = 1; equation ports[1].e = v; end Src; \
         model Snk P top[2]; equation top[1].f = top[1].e; top[2].f = 2*top[2].e; end Snk; \
         Src s[2](v = {1, 3}); Snk k; equation connect(s.ports[1], k.top); \
         annotation(experiment(StopTime=0.01, Interval=0.01)); end C;");
    let at = |name: &str| {
        let i = result.columns.iter().position(|n| n == name).unwrap();
        result.rows[0][i]
    };
    assert_eq!(at("k.top[1].e"), 1.0);
    assert_eq!(at("k.top[2].e"), 3.0);
    assert_eq!(at("k.top[2].f"), 6.0);
}

#[test]
fn a_models_own_output_does_not_source_the_input_wired_to_it() {
    // A generic adder hands each `a[i]` on to its `s[i]` as well as to
    // the component doing the work. The set held a top-level input and
    // a top-level output, and the output was taken for the source
    // because it was an output: the input was equated to it, nothing
    // gave either of them a value, and the model was refused as one
    // equation short. Seen from inside, the model's own output is where
    // a value leaves, and the input is where one arrives.
    let result = run("connector RealInput = input Real; \
         connector RealOutput = output Real; \
         block Pass RealInput u; RealOutput y; equation y = 2 * u; end Pass; \
         model M RealInput a(start = 3); RealOutput s; RealOutput z; Pass p; \
         equation connect(a, p.u); connect(p.u, s); connect(p.y, z); \
         annotation(experiment(StopTime = 1.0, Interval = 0.5)); end M;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    assert_eq!(last[at("a")], 3.0);
    assert_eq!(last[at("s")], 3.0);
    assert_eq!(last[at("z")], 6.0);
}

#[test]
fn a_block_equating_two_of_its_own_inputs_writes_neither() {
    // `InverseBlockConstraints` writes `u1 = u2`: two values handed in
    // from outside, held equal. Read as a definition of `u1`, the
    // top-level input joined to it was taken for something the model
    // already writes and given no start, and the mixing unit's filter
    // was refused one equation short. An adaptor's `u1 = 0` is still a
    // definition, and the second block keeps it so.
    let result = run("connector RealInput = input Real; \
         connector RealOutput = output Real; \
         block Inv RealInput u1; RealInput u2; RealOutput y1; RealOutput y2; \
         equation u1 = u2; y1 = y2; end Inv; \
         block Pin0 RealInput u1; RealOutput y; equation u1 = 0; y = 5; end Pin0; \
         model M RealInput c_ref(start = 2); RealOutput t; Real c; Inv inv; \
         RealInput open; Pin0 z; \
         equation connect(c_ref, inv.u1); inv.u2 = c; c = 3 * inv.y2; \
         connect(inv.y1, t); connect(open, z.u1); \
         annotation(experiment(StopTime = 1.0, Interval = 0.5)); end M;");
    let at = |name: &str| result.columns.iter().position(|c| c == name).unwrap();
    let last = result.rows.last().unwrap();
    assert_eq!(last[at("c")], 2.0);
    assert!(
        (last[at("t")] - 2.0 / 3.0).abs() < 1e-12,
        "t = {}",
        last[at("t")]
    );
}

#[test]
fn a_derivative_is_not_solved_by_dividing_by_a_coefficient_that_is_zero_on_every_branch() {
    // A Spice3 junction writes its charge current as `i = c*der(v)`
    // with a capacitance `c` that is a conditional over the voltage,
    // and a model whose data give that capacitance as zero makes the
    // conditional zero on both branches. Rearranged into `der(x) = i/c`
    // the plan divides by it and the run is refused with an infinity
    // naming the solver. With `c = 0` the equation says `i = 0`, and
    // the other one gives `der(x) = 1 - x`, so x(1) = 1 - 0.9/e.
    let result = run("model Z5 parameter Real a = 0; \
         Real x(start = 0.1, fixed = true); Real c; Real i; \
         equation c = if x < 0.5 then a * (1 / sqrt(1 - x)) else a * x; \
         i = c * der(x); i = 1 - x - der(x); \
         annotation(experiment(StopTime = 1, Tolerance = 1e-10)); end Z5;");
    let x = result.rows.last().unwrap()[1];
    let expected = 1.0 - 0.9 * (-1.0f64).exp();
    assert!((x - expected).abs() < 1e-6, "x(1)={x}, expected {expected}");
}

#[test]
fn an_algorithm_writing_one_element_holds_the_rest_at_their_start() {
    // 11.1.2: an algorithm that assigns an element of an array assigns
    // the whole of it, the elements it leaves alone initialised from
    // their start. `m[2] := time` was refused as nothing determining
    // the other three.
    let result = run("model M \
         Real m[4](start = {1, 2, 3, 4}); \
         algorithm m[2] := 2 * time; \
         annotation(experiment(StopTime = 1.0, Interval = 0.5)); end M;");
    let last = result.rows.last().unwrap();
    let value = |name: &str| {
        let at = result.columns.iter().position(|c| c == name).unwrap();
        last[at]
    };
    assert!((value("m[2]") - 2.0).abs() < 1e-12);
    assert_eq!(value("m[1]"), 1.0);
    assert_eq!(value("m[3]"), 3.0);
    assert_eq!(value("m[4]"), 4.0);
}

/// Two declared roots joined only by connections are two trees of the
/// overconstrained graph, not one tree with a root too many: 9.4 makes
/// a connection the breakable edge, and the forest breaks the one
/// between them. Each source states its own reference angle, so the
/// broken connection writes no equality between the angles - written,
/// the two sources would hold one angle to two values. The
/// quasi-static `Transformer` example is two sources so joined, and
/// was refused for "more than one root".
#[test]
fn two_roots_joined_by_connections_are_two_trees() {
    let result = run("model TwoRoots  type Angle = Real; record Reference Angle gamma; function equalityConstraint input Reference r1; input Reference r2; output Real residue[0]; algorithm end equalityConstraint; end Reference; connector Pin Real v; flow Real i; Reference reference; end Pin; model Source Pin p; Pin n; parameter Real V = 1; parameter Real w = 2; equation Connections.root(p.reference); Connections.branch(p.reference, n.reference); p.reference.gamma = n.reference.gamma; p.reference.gamma = w*time; p.v - n.v = V; p.i + n.i = 0; end Source; model Resistor Pin p; Pin n; parameter Real R = 2; equation Connections.branch(p.reference, n.reference); p.reference.gamma = n.reference.gamma; p.v - n.v = R*p.i; p.i + n.i = 0; end Resistor; model Ground Pin p; equation Connections.potentialRoot(p.reference, 256); p.v = 0; end Ground; Source a(V = 3); Source b(V = 1, w = 5); Resistor r; Ground g; equation connect(a.p, r.p); connect(r.n, b.p); connect(a.n, g.p); connect(b.n, g.p);  \
         annotation(experiment(StopTime=1.0, Interval=0.5)); end TwoRoots;");
    let at = |name: &str| {
        let column = result.columns.iter().position(|c| c == name).unwrap();
        result.rows.last().unwrap()[column]
    };
    assert!((at("a.p.reference.gamma") - 2.0).abs() < 1e-9);
    assert!((at("b.p.reference.gamma") - 5.0).abs() < 1e-9);
    assert!((at("r.p.i") - 1.0).abs() < 1e-9, "i={}", at("r.p.i"));
}

/// A variable an equation holds to a number and that is written under
/// `der` is folded into the parameters, and its derivative is zero.
#[test]
fn a_still_variable_under_der_is_folded_and_does_not_move() {
    let result = run("model S Real x; Real y; Real z(start = 1.0); \
         equation x = 2.0; y = der(x); der(z) = -x*z; \
         annotation(experiment(StopTime=1.0, Interval=0.01, Tolerance=1e-10)); end S;");
    let last = result.rows.last().unwrap();
    let at = |name: &str| {
        let i = result.columns.iter().position(|n| n == name).unwrap();
        last[i]
    };
    assert!(at("y").abs() < 1e-12, "y={}", at("y"));
    assert!((at("z") - (-2.0f64).exp()).abs() < 1e-6, "z={}", at("z"));
}

/// An alias of a reference angle folded before index reduction is
/// folded in the initial equations too: a start written on the name
/// that went away is a start of the name it went into. Without it the
/// quasi-static `IMC_Inverter` was refused for an unknown variable.
#[test]
fn a_folded_reference_angle_keeps_its_initial_equation() {
    let result = run("model I type Angle = Real; record Reference Angle gamma; function equalityConstraint input Reference r1; input Reference r2; output Real residue[0]; algorithm end equalityConstraint; end Reference; connector Pin Real v; flow Real i; Reference reference; end Pin; model Coil Pin p; Pin n; Real omega; parameter Real w0 = 2; equation Connections.branch(p.reference, n.reference); p.reference.gamma = n.reference.gamma; omega = der(p.reference.gamma); der(omega) = 0; p.v - n.v = p.i; p.i + n.i = 0; initial equation p.reference.gamma = 0.5; omega = w0; end Coil; model Ground Pin p; equation Connections.potentialRoot(p.reference, 256); p.v = 0; end Ground; Coil c; Ground g; equation connect(c.n, g.p); connect(c.p, g.p); \
         annotation(experiment(StopTime=1.0, Interval=0.5)); end I;");
    let column = result
        .columns
        .iter()
        .position(|c| c == "c.n.reference.gamma")
        .unwrap();
    let gamma = result.rows.last().unwrap()[column];
    assert!((gamma - 2.5).abs() < 1e-9, "gamma={gamma}");
}

/// The last value of a column, read by its name.
fn last_of(result: &oxidelica_sim::SimResult, column: &str) -> f64 {
    let at = result.columns.iter().position(|c| c == column).unwrap();
    result.rows.last().unwrap()[at]
}

#[test]
fn a_long_form_replaceable_class_takes_its_redeclaration() {
    // `replaceable model C ... end C;` is a nested class rather than
    // an alias, and the redeclaration handed to it used to be dropped:
    // `l.c.x` decayed at the original's rate, e^-1, beside the short
    // form's e^-2.
    let result = run("model W7a \
         model C0 Real x(start = 1); equation der(x) = -x; end C0; \
         model C2 Real x(start = 1); equation der(x) = -2 * x; end C2; \
         model BShortForm replaceable model C = C0; C c; end BShortForm; \
         model BLongForm replaceable model C Real x(start = 1); \
           equation der(x) = -x; end C; C c; end BLongForm; \
         BShortForm s(redeclare model C = C2); \
         BLongForm l(redeclare model C = C2); \
         annotation(experiment(StopTime=1.0, Interval=0.01)); end W7a;");
    let expected = (-2.0f64).exp();
    assert!((last_of(&result, "s.c.x") - expected).abs() < 1e-4);
    assert!((last_of(&result, "l.c.x") - expected).abs() < 1e-4);
}

#[test]
fn a_component_redeclared_to_a_short_class_keeps_its_modification() {
    // `model G3 = G(k = 3)` then `redeclare G3 g`: the `k = 3` was
    // lost on the way to `G`, and the run gave e^-1 instead of e^-3.
    let result = run("model W7b \
         model G parameter Real k = 1; Real x(start = 1); \
           equation der(x) = -k * x; end G; \
         model G3 = G(k = 3); \
         model G3x extends G(k = 3); end G3x; \
         model Base replaceable G g; end Base; \
         Base viaShort(redeclare G3 g); \
         Base viaExtends(redeclare G3x g); \
         annotation(experiment(StopTime=1.0, Interval=0.01)); end W7b;");
    let expected = (-3.0f64).exp();
    assert!((last_of(&result, "viaExtends.g.x") - expected).abs() < 1e-4);
    assert!((last_of(&result, "viaShort.g.x") - expected).abs() < 1e-4);
}
#[test]
fn a_class_extension_replaces_the_class_a_base_holds() {
    // `redeclare model extends C(k = 3)` beside `extends Base` used to
    // leave the `C c` the base declares as the base's own `C`: the run
    // gave e^-1 where e^-3 is owed, and an equation in the extension's
    // body was never read.
    let result = run("model K1 \
         model Base replaceable model C Real x(start = 1); Real y; \
           parameter Real k = 1; equation der(x) = -k * x; end C; C c; end Base; \
         model D extends Base; redeclare model extends C(k = 3) \
           equation y = 2 * x; end C; end D; \
         D d; annotation(experiment(StopTime=1.0, Interval=0.01)); end K1;");
    let expected = (-3.0f64).exp();
    assert!((last_of(&result, "d.c.x") - expected).abs() < 1e-4);
    assert!((last_of(&result, "d.c.y") - 2.0 * expected).abs() < 1e-4);
}

#[test]
fn a_function_and_a_package_extension_replace_what_the_base_calls() {
    // The same fault in the other two forms: the base's own equation
    // called the base's `f` and read the base's `P.k`, giving 1 where
    // the extension owes 3.
    let result = run("model F1 \
         model Base replaceable function f input Real u; output Real y; \
           algorithm y := u; end f; \
           replaceable package P constant Real k = 1; end P; \
           Real z; Real w; equation z = f(time); w = P.k * time; end Base; \
         model D extends Base; \
           redeclare function extends f algorithm y := 3 * u; end f; \
           redeclare package extends P(k = 3) end P; end D; \
         D d; annotation(experiment(StopTime=1.0, Interval=0.01)); end F1;");
    assert!((last_of(&result, "d.z") - 3.0).abs() < 1e-6);
    assert!((last_of(&result, "d.w") - 3.0).abs() < 1e-6);
}

#[test]
fn an_inherited_function_builds_the_record_its_package_extended() {
    // A function of the base, inherited unredeclared and called as
    // `D.h`, built the base's `S` and read its default `T = 1`, where
    // `D` extends `S` with `T = 7`: a wrong number without a word.
    let result = run("model H5D \
         package Base replaceable record S Real p; Real T = 1; end S; \
           function h input Real p; output Real t; protected S s; \
           algorithm s := S(p = p); t := s.T; end h; end Base; \
         package D extends Base; redeclare record extends S(T = 7) end S; end D; \
         Real y; equation y = D.h(time); \
         annotation(experiment(StopTime=1.0, Interval=0.01)); end H5D;");
    assert!((last_of(&result, "y") - 7.0).abs() < 1e-9);
}

#[test]
fn an_inherited_function_returns_the_record_its_package_extended() {
    // The same road as a refusal: the base's `g` returns `S`, which
    // `D` extends with a field `T = 7`, and the constructor built the
    // base's record, so `g` was refused for never assigning `s.T`.
    let result = run("model H2c \
         package Base replaceable record S Real p; end S; \
           function g input Real p; output S s; algorithm s := S(p = p); end g; \
         end Base; \
         package D extends Base; redeclare record extends S Real T = 7; end S; end D; \
         function k input Real p; output Real t; protected D.S s; \
           algorithm s := D.g(p); t := s.T; end k; \
         Real y; equation y = k(time); \
         annotation(experiment(StopTime=1.0, Interval=0.01)); end H2c;");
    assert!((last_of(&result, "y") - 7.0).abs() < 1e-9);
}

#[test]
fn a_model_reached_through_a_package_holds_the_record_it_extended() {
    // `D.U` is the base's `U`, holding an `R` that `D` extends with
    // `k = 3`; it held the base's `R` and decayed at e^-1.
    let result = run("model K1c \
         package Base replaceable record R Real k = 1; end R; \
           model U R r; Real x(start = 1); equation der(x) = -r.k * x; end U; end Base; \
         package D extends Base; redeclare record extends R(k = 3) end R; end D; \
         D.U u; annotation(experiment(StopTime=1.0, Interval=0.01)); end K1c;");
    assert!((last_of(&result, "u.x") - (-3.0f64).exp()).abs() < 1e-4);
}

#[test]
fn a_model_reached_through_a_package_holds_the_class_it_extended() {
    // The class form of the record above: `C` is a model, which `D`
    // extends with `k = 3`, and `D.U` built the base's `C` and decayed
    // at e^-1.
    let result = run("model K1d \
         package Base replaceable model C Real x(start = 1); parameter Real k = 1; \
           equation der(x) = -k * x; end C; \
           model U C c; end U; end Base; \
         package D extends Base; redeclare model extends C(k = 3) end C; end D; \
         D.U u; annotation(experiment(StopTime=1.0, Interval=0.01)); end K1d;");
    assert!((last_of(&result, "u.c.x") - (-3.0f64).exp()).abs() < 1e-4);
}

#[test]
fn a_class_redeclared_a_floor_below_the_package_asked_under_is_found() {
    // `D` extends `Mid`, which redeclares `C` with `k = 3`; `D.U` must
    // build `Mid.C`, found from `D` through its base.
    let result = run("model K1g \
         package Base replaceable model C Real x(start = 1); parameter Real k = 1; \
           equation der(x) = -k * x; end C; \
           model U C c; end U; end Base; \
         package Mid extends Base; redeclare model extends C(k = 3) end C; end Mid; \
         package D extends Mid; end D; \
         D.U u; annotation(experiment(StopTime=1.0, Interval=0.01)); end K1g;");
    assert!((last_of(&result, "u.c.x") - (-3.0f64).exp()).abs() < 1e-4);
}

#[test]
fn a_derivative_is_not_isolated_by_dividing_by_an_unknown() {
    // `p = tau * der(phis)` with `tau` an unknown that starts at zero:
    // got out as `der(phis) = p / tau` it is NaN at the start, and the
    // power sensor of `IMC_withLosses` stood on exactly that. Left as
    // an equation, the system is two inertias sharing an angle under a
    // unit torque, so tau = 1/2, phi = t^2/4 and p = tau * w = t/4.
    let result = run("model W6 \
         Real phi1(start=0, fixed=true); Real w1(start=0, fixed=true); \
         Real phi2; Real w2; Real phis; Real tau; Real p; \
         equation der(phi1) = w1; der(w1) = 1 - tau; \
         der(phi2) = w2; der(w2) = tau; phis = phi1; phis = phi2; \
         p = tau * der(phis); \
         annotation(experiment(StopTime=1)); end W6;");
    let col = |n: &str| result.columns.iter().position(|c| c == n).unwrap();
    let last = result.rows.last().unwrap();
    assert!((last[col("phi1")] - 0.25).abs() < 1e-6, "{last:?}");
    assert!((last[col("tau")] - 0.5).abs() < 1e-6, "{last:?}");
    assert!((last[col("p")] - 0.25).abs() < 1e-6, "{last:?}");
}

/// The value `y` of the model `N.M` ends with, where the package `N`
/// holds `inside` and `M` is `body`.
fn y_of(inside: &str, body: &str) -> f64 {
    let source = format!(
        "package N {inside} model M {body} \
         annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;"
    );
    last_of(&run(&source), "y")
}

/// Every road that brings an outer constant `j = 7` into view: what
/// the package around holds, and what the class says of its own.
const ROADS_TO_J: [(&str, &str); 6] = [
    ("package P constant Integer j = 7; end P;", "import P.j;"),
    (
        "package P constant Integer q = 7; end P;",
        "import j = P.q;",
    ),
    ("package P constant Integer j = 7; end P;", "import P.{j};"),
    ("package P constant Integer j = 7; end P;", "import P.*;"),
    ("constant Integer j = 7;", ""),
    ("package P constant Integer j = 7; end P; import P.j;", ""),
];

#[test]
fn a_name_of_the_function_is_read_over_a_constant_outside() {
    // Section 5.3.1 looks a name up nearest first: a loop's variable,
    // then what the class declares, then its imports, then the classes
    // around it. The outer constant was asked before any of them, and
    // each of these answered a number made of the 7 without a word.
    let bodies = [
        // 1 + 2 + 3 of the loop, not 7 three times.
        (
            "input Real u; output Real r; algorithm r := 0; \
             for j in 1:3 loop r := r + j*u; end for;",
            6.0,
        ),
        (
            "input Real u; output Real r; protected Real j; \
             algorithm j := 2*u; r := j;",
            2.0,
        ),
        ("input Real j; output Real r; algorithm r := 2*j;", 2.0),
        (
            "input Real u; output Real j; algorithm j := u; j := j + 1;",
            2.0,
        ),
        // A body the run walks, its loop inside a `while`.
        (
            "input Real u; output Real r; protected Real s; \
             algorithm r := 0; s := u; while s < 1.5*u loop s := s + u; \
             for j in 1:3 loop r := r + j*u; end for; end while;",
            6.0,
        ),
    ];
    for (outside, said) in ROADS_TO_J {
        for (body, expected) in bodies {
            let inside = format!("{outside} function f {said} {body} end f;");
            let y = y_of(&inside, "Real y = f(1 + 0*time);");
            assert!((y - expected).abs() < 1e-9, "{y} of `{said}` `{body}`");
        }
    }
}

#[test]
fn a_name_of_the_model_is_read_over_a_constant_outside() {
    // The same order in a model: its own variable, its parameter, the
    // variable of a loop in either section and of a reduction. Every
    // answer is six; the loop of the equation section always gave it,
    // and the rest were made of the 7 outside.
    let bodies = [
        "Real j = 3 + 0*time; Real y = 2*j;",
        "parameter Real j = 3; Real y = 2*j + 0*time;",
        "Real x[3]; Real y = x[1] + x[2] + x[3]; \
         equation for j in 1:3 loop x[j] = j*(1 + 0*time); end for;",
        "Real y; algorithm y := 0*time; for j in 1:3 loop y := y + j; end for;",
        "Real y = sum(j*(1 + 0*time) for j in 1:3);",
    ];
    for (outside, said) in ROADS_TO_J {
        for body in bodies {
            let y = y_of(outside, &format!("{said} {body}"));
            assert!((y - 6.0).abs() < 1e-9, "{y} of `{said}` `{body}`");
        }
    }
}

#[test]
fn an_inherited_name_is_read_over_a_constant_outside() {
    // What a base declares is as near as what the class writes itself.
    // The equation form was refused as `7 = 3 + 0*time`.
    let y = y_of(
        "constant Real k = 7; partial model B Real k; end B;",
        "extends B; Real y; equation k = 3 + 0*time; y = 2*k;",
    );
    assert!((y - 6.0).abs() < 1e-9, "{y}");
    let y = y_of(
        "constant Real k = 7; partial function b input Real k; output Real r; end b; \
         function f extends b; algorithm r := 2*k; end f;",
        "Real y = f(3 + 0*time);",
    );
    assert!((y - 6.0).abs() < 1e-9, "{y}");
}

#[test]
fn a_value_handed_down_keeps_the_name_of_the_model_that_wrote_it() {
    // `c(p = 2*k)` is worked out inside `C`, which declares no `k`, and
    // `f(k)` comes back out of a body that never heard of one. The `k`
    // is the model's either way and not the package's.
    let c = "constant Real k = 7; \
             model C parameter Real p = 1; Real z = p + 0*time; end C; \
             function f input Real u; output Real r; algorithm r := 2*u; end f;";
    for body in [
        "parameter Real k = 3; C c(p = 2*k); Real y = c.z;",
        "parameter Real k = 3; parameter Real p = f(k); Real y = p + 0*time;",
    ] {
        let y = y_of(c, body);
        assert!((y - 6.0).abs() < 1e-9, "{y} of `{body}`");
    }
}

#[test]
fn a_constant_outside_is_still_read_where_nothing_nearer_has_the_name() {
    // The range of a reduction is outside its variable's reach, so the
    // `j` of `1:j` is the package's; and a modifier naming a constant
    // of the package means it.
    let y = y_of(
        "constant Integer j = 3;",
        "Real y = sum(j for j in 1:j) + 0*time;",
    );
    assert!((y - 6.0).abs() < 1e-9, "{y}");
    let y = y_of(
        "constant Real k = 3; model C parameter Real p = 1; Real z = p + 0*time; end C;",
        "C c(p = 2*k); Real y = c.z;",
    );
    assert!((y - 6.0).abs() < 1e-9, "{y}");
}

#[test]
fn a_matrix_is_raised_to_a_power_by_multiplying_it() {
    // 10.6.8: `a^3` is `a*a*a`, and `a^0` the identity. Each was taken
    // element by element, 8 and 1 where 54 and 0 are owed.
    let a = "Real a[2, 2] = {{1, 2}, {3, 4}};";
    for (power, owed) in [("a^3", 54.0), ("a^2", 10.0), ("a^1", 2.0), ("a^0", 0.0)] {
        let body = format!("{a} Real b[2, 2] = {power}; Real y = b[1, 2] + 0*time;");
        assert_eq!(y_of("", &body), owed, "{power}");
    }
    // With a dot it is each element on its own.
    let body = format!("{a} Real b[2, 2] = a.^3; Real y = b[1, 2] + 0*time;");
    assert_eq!(y_of("", &body), 8.0);
}

#[test]
fn the_last_iterator_of_a_constructor_is_the_outer_one() {
    // 10.4.1.2: `{e for i in .., j in ..}` is `{{e for i in ..} for j in ..}`.
    let body = "Real a[3, 2] = {10*i + j for i in 1:2, j in 1:3}; Real y = a[3, 1] + 0*time;";
    assert_eq!(y_of("", body), 13.0);
}

#[test]
fn a_short_class_keeps_the_values_it_was_written_with() {
    // Section 4.6.1: `model B = A(p = 2)` is `model B extends A(p = 2)`.
    // Beside its user in a package it was a second name for `A`, and
    // each of these read the default 1 without a word.
    let a = "model A parameter Real p = 1; Real z = p + 0*time; end A;";
    let cases = [
        ("model B = A(p = 2);", "B c; Real y = c.z;", 2.0),
        ("model B = A(p = -2);", "B c; Real y = c.z;", -2.0),
        ("model B = A(p = 2);", "B c(p = 3); Real y = c.z;", 3.0),
        (
            "model B = A(p = 2);",
            "B c[2]; Real y = c[1].z + c[2].z;",
            4.0,
        ),
        ("model B = A(p = 2);", "extends B; Real y = z;", 2.0),
        (
            "model B = A(p = 2); model C = B(p = 6);",
            "C c; Real y = c.z;",
            6.0,
        ),
        (
            "block D parameter Real p = 1; Real z = p + 0*time; end D; block B = D(p = 2);",
            "B c; Real y = c.z;",
            2.0,
        ),
        (
            "record R parameter Real p = 1; end R; record B = R(p = 2);",
            "B c; Real y = c.p + 0*time;",
            2.0,
        ),
        (
            "model S Real x(start = 1, fixed = true); equation der(x) = 0; end S; \
             model B = S(x(start = 2));",
            "B c; Real y = c.x;",
            2.0,
        ),
    ];
    for (short, body, owed) in cases {
        let y = y_of(&format!("{a} {short}"), body);
        assert!((y - owed).abs() < 1e-9, "{short} {body}: {y}, not {owed}");
    }
}

#[test]
fn a_record_given_to_another_goes_by_the_names_of_its_fields() {
    // Two records with the same fields are compatible whatever order
    // each declares them in. Laid over by place, `a` and `b` changed
    // places and each of these answered 12.
    let records = "record R Real a; Real b; end R; record S Real b; Real a; end S; \
                   model A S s; Real z = s.b*10 + s.a + 0*time; end A; \
                   function f input Real u; output R r; \
                   algorithm r.a := u; r.b := 2*u; end f;";
    let y = "Real y = s.b*10 + s.a + 0*time;";
    let cases = [
        format!("R r(a = 1, b = 2); S s = r; {y}"),
        format!("R r(a = 1, b = 2); S s; {y} equation s = r;"),
        format!("S s = R(a = 1, b = 2); {y}"),
        format!("S s; {y} equation s = R(a = 1, b = 2);"),
        format!("parameter R r(a = 1, b = 2); parameter S s = r; {y}"),
        "R r(a = 1, b = 2); A x(s = r); Real y = x.z;".to_string(),
        "R r(a = 1, b = 2); S s; Real y; algorithm s := r; y := s.b*10 + s.a + 0*time;".to_string(),
        format!("S s = f(1 + 0*time); {y}"),
        "R r[2](a = {1, 1}, b = {2, 2}); S s[2]; Real y = s[2].b*10 + s[2].a + 0*time; \
         equation s = r;"
            .to_string(),
    ];
    for body in cases {
        assert_eq!(y_of(records, &body), 21.0, "{body}");
    }
}

/// An `Integer` given a `Real` parameter that comes to a fraction held
/// the fraction. A whole one is let by, as a whole literal is.
#[test]
fn an_integer_does_not_hold_the_fraction_of_a_parameter() {
    for body in [
        "parameter Real r = 3.5; Integer i = r; Real y = i + 0*time;",
        "parameter Real r = 7; parameter Integer i = r/2; Real y = i + 0*time;",
        "parameter Real a = b; parameter Real b = 3.5; Integer i = a; Real y = i + 0*time;",
    ] {
        let said = parse_model(&format!("model M {body} end M;"))
            .unwrap_err()
            .message;
        assert!(said.contains("`i` is an Integer"), "{body}: {said}");
        assert!(said.contains("3.5"), "{body}: {said}");
    }
    let whole = "parameter Real r = 3; Integer i = r; Real y = i + 0*time;";
    assert_eq!(y_of("", whole), 3.0);
}

/// As many fields under other names is another type (6.4), in a binding,
/// an equation and an algorithm alike.
#[test]
fn a_record_whose_fields_have_other_names_is_refused() {
    let records = "record R Real a; Real b; end R; record S Real c; Real d; end S; \
                   model A S s; Real z = s.d; end A;";
    for body in [
        "R r(a = 1, b = 2); S s = r; Real y = s.d;",
        "R r(a = 1, b = 2); S s; Real y = s.d; equation s = r;",
        "R r(a = 1, b = 2); S s; Real y; algorithm s := r; y := s.d + 0*time;",
        "R r(a = 1, b = 2); A x(s = r); Real y = x.z;",
        "parameter S s = R(a = 1, b = 2); Real y = s.d + 0*time;",
    ] {
        let said = parse_model(&format!("package N {records} model M {body} end M; end N;"))
            .unwrap_err()
            .message;
        assert!(said.contains("it has no field `c`"), "{body}: {said}");
    }
}

#[test]
fn a_base_named_through_a_package_reads_that_package() {
    // Section 5.3.2 looks inside the package that was named, with what
    // it gave the constants and functions it inherits. `extends P1.A`
    // read the package `A` was written in, and answered 1.
    let packages = "package P0 constant Integer k = 1; \
         replaceable function f input Real u; output Real r; algorithm r := u; end f; \
         model A Real z = k + 0*time; end A; \
         model B Real z = f(1 + 0*time); end B; \
         model C Real x[k] = fill(1 + 0*time, k); Real z = sum(x); end C; end P0; \
         package P1 extends P0(k = 6); \
         redeclare function f input Real u; output Real r; algorithm r := 6*u; end f; end P1;";
    for class in ["A", "B", "C"] {
        let through_a_base = y_of(packages, &format!("extends P1.{class}; Real y = z;"));
        assert_eq!(through_a_base, 6.0, "extends P1.{class}");
        let component = y_of(packages, &format!("P1.{class} a; Real y = a.z;"));
        assert_eq!(component, 6.0, "P1.{class} a");
        // The package it was written in keeps its own.
        let written = y_of(packages, &format!("extends P0.{class}; Real y = z;"));
        assert_eq!(written, 1.0, "extends P0.{class}");
    }
}

/// Two `when`s of one section that turn true at one instant are two
/// statements of one list: the second reads what the first left. Where
/// it writes over that and reads it again, nothing holds the value in
/// between, and the refusal says so.
#[test]
fn a_when_reads_what_an_earlier_one_of_its_section_left() {
    let model = |declared: &str, second: &str| {
        format!(
            "model M Integer n(start = 0, fixed = true); {declared} \
             algorithm when time > 0.4 then n := n + 1; end when; \
             when time > {second} end when; \
             annotation(experiment(StopTime = 1, Interval = 0.25)); end M;"
        )
    };
    let at_the_end = |second: &str| last_of(&run(&model("", second)), "n");
    // At one instant, and with the second later than the first.
    assert_eq!(at_the_end("0.4 then n := n*10;"), 10.0);
    assert_eq!(at_the_end("0.6 then n := n*10;"), 10.0);
    // The second first: the one before it in the list has not fired.
    assert_eq!(at_the_end("0.2 then n := n + 5;"), 6.0);
    // `pre` is what stood before the event, whoever wrote since.
    assert_eq!(at_the_end("0.4 then n := pre(n) + 5;"), 5.0);
    let why = parse_model(&model(
        "Integer k(start = 0);",
        "0.4 then n := n*10; k := n + 1;",
    ))
    .unwrap_err()
    .message;
    assert!(why.contains("after this one has written over it"), "{why}");
}

/// Sections 6.4 and 7.3.2: a replacement is held to what it replaces, or
/// to what is written after `constrainedby`, by its members and not by
/// its ancestry.
#[test]
fn a_replacement_is_judged_by_what_it_declares() {
    let classes = |replacement: &str, constraint: &str| {
        format!(
            "partial model I Real z; end I; \
             model A parameter Real k = 1; Real z = k + 0*time; Real v[2] = {{1, 2}}; end A; \
             model D {replacement} end D; \
             model B replaceable A a {constraint}; Real w = a.z; end B; \
             model L replaceable model C = A {constraint}; C c; Real w = c.z; end L;"
        )
    };
    let whole = "parameter Real k = 2; Real z = 6 + 0*time; Real v[2] = {3, 4};";
    let less = "Real z = 6 + 0*time;";
    for (use_it, name) in [
        ("B b(redeclare D a); Real y = b.w;", "a"),
        ("L b(redeclare model C = D); Real y = b.w;", "C"),
    ] {
        // Everything `A` declares, and `z` alone where only `I` is asked.
        assert_eq!(y_of(&classes(whole, ""), use_it), 6.0, "{use_it}");
        assert_eq!(
            y_of(&classes(less, "constrainedby I"), use_it),
            6.0,
            "{use_it}"
        );
        let refused = |replacement: &str, constraint: &str| {
            let inside = classes(replacement, constraint);
            parse_model(&format!(
                "package N {inside} model M {use_it} end M; end N;"
            ))
            .unwrap_err()
            .message
        };
        for (replacement, constraint, why) in [
            (less, "", "it has no `k`"),
            ("Real w = 1;", "constrainedby I", "it has no `z`"),
            (
                "Real k = time; Real z = 6; Real v[2] = {3, 4};",
                "",
                "its `k` is a continuous variable where a parameter is wanted",
            ),
            (
                "parameter Real k = 2; Boolean z = true; Real v[2] = {3, 4};",
                "",
                "its `z` is of type Boolean where Real is wanted",
            ),
            (
                "parameter Real k = 2; Real z = 6; Real v[3] = {3, 4, 5};",
                "",
                "its `v` has size 3 where 2 is wanted",
            ),
            (
                "parameter Real k = 2; Real z = 6; protected Real v[2] = {3, 4};",
                "",
                "its `v` is protected",
            ),
        ] {
            let said = refused(replacement, constraint);
            assert!(
                said.contains(&format!("cannot replace `{name}`")) && said.contains(why),
                "{said}"
            );
        }
    }
}

/// Section 6.6: a function takes the place of another where its inputs
/// have the same names in the same order, and any beyond them a value.
#[test]
fn a_function_replaces_one_with_the_same_inputs() {
    let functions = |inputs: &str, body: &str| {
        format!(
            "function f input Real u; input Real k; output Real r; algorithm r := u - k; end f; \
             function g {inputs} output Real r; algorithm r := {body}; end g; \
             model A replaceable function h = f; Real z = h(9 + 0*time, 3); end A;"
        )
    };
    let same = functions("input Real u; input Real k; input Real c = 2;", "c*(u - k)");
    assert_eq!(
        y_of(&same, "A a(redeclare function h = g); Real y = a.z;"),
        12.0
    );
    let filled = functions("input Real u; input Real k; input Real c;", "c*(u - k)");
    assert_eq!(
        y_of(
            &filled,
            "A a(redeclare function h = g(c = 2)); Real y = a.z;"
        ),
        12.0
    );
    for (inputs, why) in [
        ("input Real k; input Real u;", "its input number 1 is `k`"),
        ("input Real u;", "it has no input `k`"),
        (
            "input Real u; input Real k; input Real c;",
            "its input `c` has no value",
        ),
    ] {
        let inside = functions(inputs, "u");
        let said = parse_model(&format!(
            "package N {inside} model M A a(redeclare function h = g); Real y = a.z; end M; end N;"
        ))
        .unwrap_err()
        .message;
        assert!(said.contains(why), "{said}");
    }
}

/// A redeclaration written among the modifiers of another belongs to the
/// component the outer one puts in: it was dropped, and the package or
/// the part inside kept its default without a word.
#[test]
fn a_redeclaration_inside_a_redeclaration_is_carried_out() {
    let classes = "package P constant Real k = 1; end P; package Q extends P(k = 6); end Q; \
         model I Real z; end I; model G extends I; equation z = 1 + 0*time; end G; \
         model H extends I; parameter Real c = 1; equation z = c*3 + 0*time; end H; \
         model A extends I(z = 0*time); end A; \
         model D extends I; replaceable package S = P; replaceable G g constrainedby I; \
         equation z = S.k*10 + g.z; end D; \
         model B replaceable A a constrainedby I; Real w = a.z; end B;";
    let both = "redeclare D a(redeclare package S = Q, redeclare H g(c = 2))";
    for body in [
        format!("B b({both}); Real y = b.w;"),
        format!("extends B({both}); Real y = w;"),
        format!("extends B; {both}; Real y = w;"),
        "B b(redeclare D a(redeclare package S = Q, g.z(start = 1))); Real y = b.w + 5;".into(),
    ] {
        assert_eq!(y_of(classes, &body), 66.0, "{body}");
    }
}

/// A short model is a class of its own with everything it wrote on its
/// target: what it redeclares, what it leaves out, and in a package a
/// value given by the name of a constant.
#[test]
fn a_short_model_keeps_what_it_redeclares_and_names() {
    let classes = "package P constant Real k = 1; end P; package Q extends P(k = 6); end Q; \
         package Lib constant Real six = 6; \
         model S replaceable package K = P; Real z = K.k + 0*time; end S; \
         model V parameter Real p = 1; Real z = p + 0*time; end V; \
         model W Real z = 6 + 0*time; Real u = 1/0; end W; \
         model Sq = S(redeclare package K = Q); \
         model Vn = V(p = six); model Vf = V(p = Lib.six); \
         model Wb = W(break u); end Lib;";
    for body in [
        "Lib.Sq s; Real y = s.z;",
        "Lib.Vn s; Real y = s.z;",
        "Lib.Vf s; Real y = s.z;",
        "Lib.Wb s; Real y = s.z;",
        "model Here = Lib.S(redeclare package K = Q); Here s; Real y = s.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// A redeclaration from outside outranks the one a body between them
/// wrote, as one written among the modifiers of an `extends` already was.
#[test]
fn a_redeclaration_from_outside_outranks_one_in_a_body() {
    let classes = "model I Real z; end I; model A extends I(z = 1 + 0*time); end A; \
         model D extends I(z = 6 + 0*time); end D; model E extends I(z = 7 + 0*time); end E; \
         model B replaceable A a constrainedby I; Real w = a.z; end B; \
         model B2 extends B; redeclare replaceable D a constrainedby I; end B2;";
    assert_eq!(y_of(classes, "B2 b(redeclare E a); Real y = b.w;"), 7.0);
    assert_eq!(y_of(classes, "B2 b; Real y = b.w;"), 6.0);
}

/// In a file that is a package, the model to run is the last one the
/// package holds, and not a class that model keeps inside itself.
#[test]
fn a_class_inside_the_last_model_is_not_the_one_to_run() {
    let classes = "model V parameter Real p = 1; Real z = p + 0*time; end V;";
    for body in [
        "model H extends V(p = 6); end H; H s; Real y = s.z;",
        "model H = V(p = 6); H s; Real y = s.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// What a class redeclaration or a short definition redeclares inside
/// its target reaches the components of that name, each instance and
/// each alias its own, and a default goes away with what it wrote where
/// a `constrainedby` says what every replacement is given.
#[test]
fn what_a_class_redeclaration_redeclares_inside_is_carried_out() {
    let classes = "package P constant Real k = 1; end P; package Q extends P(k = 6); end Q; \
         package Q2 extends P(k = 7); end Q2; model I Real z; end I; \
         model A extends I(z = 1 + 0*time); end A; \
         model S extends I; replaceable package K = P; parameter Real g = 1; \
         equation z = g*K.k + 0*time; end S; model T0 extends S; end T0; \
         model C replaceable model T = A constrainedby I; T t; Real w = t.z; end C; \
         model N replaceable package Med = P; C c(redeclare model T = S(redeclare package K = Med)); end N; \
         model F replaceable model T = S(redeclare replaceable package K = Q); replaceable model U = S; \
         T t; U u; Real w = 10*t.z + u.z; end F; \
         model L replaceable model T extends I(z = 1 + 0*time); end T; T t; Real w = t.z; end L; \
         model D replaceable S a(g = 5, redeclare package K = Q) constrainedby S(g = 3); \
         Real w = a.z; end D; \
         model E replaceable A a[2] constrainedby I; Real w = a[2].z; end E;";
    for (body, wanted) in [
        (
            "C c(redeclare model T = S(redeclare package K = Q)); C b; Real y = 10*c.w + b.w;",
            61.0,
        ),
        (
            "extends C; redeclare model T = S(g = 2, redeclare package K = Q); Real y = w;",
            12.0,
        ),
        ("N n(redeclare package Med = Q); Real y = n.c.w;", 6.0),
        ("F f; Real y = f.w;", 61.0),
        ("F f(t(redeclare package K = Q2)); Real y = f.w;", 71.0),
        (
            "L l(redeclare model T = S(g = 2, redeclare package K = Q)); Real y = l.w;",
            12.0,
        ),
        ("D d; Real y = d.w;", 30.0),
        ("D d(redeclare T0 a); Real y = d.w;", 3.0),
        ("E e(redeclare S a[2](each g = 6)); Real y = e.w;", 6.0),
    ] {
        assert_eq!(y_of(classes, body), wanted, "{body}");
    }
}

/// Sections 6.7 and 10.5: an enumeration is not a number, neither way,
/// and a subscript is an Integer. The run would have taken all three,
/// since an enumeration is its ordinal there and a parameter its value.
#[test]
fn a_value_of_another_kind_is_refused_before_it_is_a_number() {
    let model = |body: &str| {
        parse_model(&format!(
            "package N type E = enumeration(a, b); type F = enumeration(a, b); \
             function f input Integer n; input Real v[2]; output Real r; algorithm r := n + v[1]; end f; \
             model M {body} \
             annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;"
        ))
    };
    for (body, why) in [
        ("parameter E e = 2; Real y = time;", "none of its literals"),
        ("Real y = E.b;", "a literal of an enumeration"),
        ("parameter E e = F.a; Real y = time;", "a literal of `N.F`"),
        (
            "Real y = f(6.5, {1, 2}) + 0*time;",
            "is an Integer and is given 6.5",
        ),
        (
            "Real y = f(6, {1, 2, 3}) + 0*time;",
            "has 2 elements and is given 3",
        ),
        (
            "parameter Real r = 2; Real x[3] = {1, 2, 3}; Real y = x[r] + 0*time;",
            "stands as a subscript",
        ),
    ] {
        let said = model(body).unwrap_err().message;
        assert!(said.contains(why), "{body}: {said}");
    }
    for body in [
        "parameter E e = E.b; Real y = Integer(e) + 0*time;",
        "Real y = f(6, {1, 2}) + 0*time;",
        "parameter Integer i = 2; Real x[3] = {1, 2, 3}; Real y = x[i] + 0*time;",
        "Real i = time; Real x[3]; Real y = x[2]; equation for i in 1:3 loop x[i] = i; end for;",
        "Real i = time; Real y = sum({k[i] for i in 1:2}); parameter Real k[2] = {1, 1};",
        "parameter E e = E.b; Real x[E] = {1, 2}; Real y = x[e] + 0*time;",
    ] {
        assert!(model(body).is_ok(), "{body}: {:?}", model(body).err());
    }
}

/// Section 5.3.1: a name is looked for in the class before the ones
/// around it, so `d.k` of a component `d` is its member and not the
/// constant of a package `d` further out.
#[test]
fn a_component_is_nearer_than_a_package_of_its_name() {
    let classes = "package d constant Real k = 7; end d; \
         model A parameter Real k = 3; Real z = k + 0*time; end A; model B A d; end B;";
    for (body, wanted) in [
        ("A d; Real y = d.k + 0*time;", 3.0),
        ("A d; Real y; equation y = d.k + 0*time;", 3.0),
        ("A d; parameter Real q = 2*d.k; Real y = q + 0*time;", 6.0),
        ("extends B; Real y = d.k + 0*time;", 3.0),
        ("A d[2](k = {4, 5}); Real y = d[2].k + 0*time;", 5.0),
        ("A e; Real y = d.k + e.z;", 10.0),
        ("A d(k = 9); A e(k = d.k); Real y = e.z;", 9.0),
    ] {
        assert_eq!(y_of(classes, body), wanted, "{body}");
    }
}

/// Section 7.3.3: a redeclaration needs something to replace, that the
/// class does not keep back, and one written without `replaceable` is
/// the last. Each was dropped or taken without a word.
#[test]
fn a_redeclaration_needs_an_element_open_to_it() {
    let classes = "model A Real z = 1 + 0*time; end A; model D Real z = 6 + 0*time; end D; \
         model E Real z = 7 + 0*time; end E; model B replaceable A a; end B; \
         model F extends B(redeclare D a); end F; \
         model G extends B(redeclare replaceable D a); end G; \
         model H protected replaceable A a; public Real w = a.z; end H;";
    for (body, why) in [
        ("B b(redeclare D q); Real y = b.a.z;", "declares no `q`"),
        ("extends B(redeclare D q); Real y = a.z;", "declares no `q`"),
        ("redeclare D a; Real y = a.z;", "does not inherit"),
        (
            "B b(redeclare D a, redeclare E a); Real y = b.a.z;",
            "twice",
        ),
        ("H h(redeclare D a); Real y = h.w;", "protected"),
        (
            "F f(redeclare E a); Real y = f.a.z;",
            "without `replaceable`",
        ),
    ] {
        let said = parse_model(&format!("package N {classes} model M {body} end M; end N;"))
            .expect_err(body)
            .message;
        assert!(said.contains(why), "{body}: {said}");
    }
    for (body, wanted) in [
        ("G g(redeclare E a); Real y = g.a.z;", 7.0),
        ("F f; Real y = f.a.z;", 6.0),
        ("extends H(redeclare D a); Real y = w;", 6.0),
    ] {
        assert_eq!(y_of(classes, body), wanted, "{body}");
    }
}

/// Section 7.4: `break` leaves something out of a base. On a component,
/// at any depth, it was read and dropped, and the thing stayed.
#[test]
fn a_break_belongs_to_an_extends_clause() {
    let classes = "model D Real z = 1 + 0*time; end D; \
         model B D d; Real w = 6 + 0*time; end B; model H B b; end H;";
    for body in [
        "B b(break d); Real y = b.w;",
        "H h(b(break d)); Real y = h.b.w;",
    ] {
        let said = parse_model(&format!("package N {classes} model M {body} end M; end N;"))
            .expect_err(body)
            .message;
        assert!(said.contains("`extends` clause only"), "{body}: {said}");
    }
    assert_eq!(y_of(classes, "extends B(break d); Real y = w;"), 6.0);
}

/// Section 7.1: a class does not extend itself, by however long a road,
/// a package is a base for packages only, and what an `extends` under
/// `protected` brings is not for the outside. All three used to run.
#[test]
fn an_extends_clause_is_held_to_what_may_be_a_base() {
    let classes = "model A Real h = 6 + 0*time; end A; package P constant Real k = 6; end P; \
         model S extends S; Real z = 6 + 0*time; end S; model R1 extends R2; Real z = time; end R1; \
         model R2 extends R1; end R2; model Q protected extends A; public Real z = h; end Q; \
         model Q2 extends Q; end Q2; model O extends A; end O;";
    for (body, why) in [
        ("S s; Real y = s.z;", "`N.S` extends itself"),
        ("R1 r; Real y = r.z;", "`N.R1` extends itself"),
        (
            "extends P; Real y = k + 0*time;",
            "extends the package `N.P`",
        ),
        ("Q q; Real y = q.h;", "`q.h` reaches a `protected`"),
        ("Q2 q; Real y = q.h;", "`q.h` reaches a `protected`"),
    ] {
        let said = parse_model(&format!("package N {classes} model M {body} end M; end N;"))
            .expect_err(body)
            .message;
        assert!(said.contains(why), "{body}: {said}");
    }
    for body in [
        "Q q; Real y = q.z;",
        "O o; Real y = o.h;",
        "extends Q; Real y = h;",
        "protected extends A; public Real y = h;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.3: a variable is redeclared with a value and with prefixes,
/// and keeps those the redeclaration leaves out. It stays of the type it
/// was, moves no more than it did, and a constant is not redeclared.
#[test]
fn a_variable_is_redeclared_with_its_prefixes_and_its_value() {
    let classes = "model B replaceable parameter Real a = 1; Real z = a + 0*time; end B; \
         model H replaceable B b; end H; type T = Real(min = 0); \
         model S replaceable Real a = 1; end S; model I replaceable input Real u; Real z = u; end I; \
         model V replaceable parameter Real a[2] = {1, 2}; end V; \
         model K replaceable constant Real a = 1; Real z = a + 0*time; end K; \
         model F parameter Real a = 1; Real z = a + 0*time; end F;";
    for (body, wanted) in [
        ("B b(redeclare Real a = 6); Real y = b.z;", 6.0),
        (
            "B b(redeclare parameter Real a(min = 0) = 6 \"six\"); Real y = b.z;",
            6.0,
        ),
        ("B b(redeclare parameter Real a); Real y = b.z;", 1.0),
        ("B b(redeclare T a = 6); Real y = b.z;", 6.0),
        ("extends B(redeclare Real a = 6); Real y = z;", 6.0),
        ("H h(b(redeclare Real a = 6)); Real y = h.b.z;", 6.0),
        (
            "H h(redeclare B b(redeclare Real a = 6)); Real y = h.b.z;",
            6.0,
        ),
        (
            "parameter Real k = 6; B b(redeclare Real a = k); Real y = b.z;",
            6.0,
        ),
        (
            "V v(redeclare Real a[2] = {5, 6}); Real y = v.a[2] + 0*time;",
            6.0,
        ),
        (
            "S s(redeclare parameter Real a = 6); Real y = s.a + 0*time;",
            6.0,
        ),
        ("I i(redeclare Real u = 6 + 0*time); Real y = i.z;", 6.0),
    ] {
        assert_eq!(y_of(classes, body), wanted, "{body}");
    }
    for (body, why) in [
        (
            "B b(redeclare Integer a = 6); Real y = b.z;",
            "type Integer where Real",
        ),
        (
            "B b(redeclare discrete Real a = 6); Real y = b.z;",
            "discrete",
        ),
        (
            "I i(redeclare output Real u = 6 + 0*time); Real y = i.z;",
            "`input` or `output`",
        ),
        (
            "K k(redeclare constant Real a = 6); Real y = k.z;",
            "a constant is not redeclared",
        ),
        (
            "F f(redeclare Real a = 6); Real y = f.z;",
            "not declared replaceable",
        ),
        (
            "B b(redeclare Real a = 6, a = 5); Real y = b.z;",
            "`a` is modified twice",
        ),
    ] {
        let said = parse_model(&format!("package N {classes} model M {body} end M; end N;"))
            .expect_err(body)
            .message;
        assert!(said.contains(why), "{body}: {said}");
    }
}

/// Section 7.2: an attribute is one its type has, an element is modified
/// once in one list, and what was written `final` is modified no more.
/// All three were dropped without a word, the later value or the earlier.
#[test]
fn a_modifier_is_written_once_and_of_what_the_type_has() {
    let classes =
        "model A parameter Real k = 1; parameter Real n = 2; Real z = k + 0*time; end A; \
         model B A a(final k = 3); end B; model C extends A(final k = 3); end C; \
         model D parameter Real k(final min = 1) = 6; end D; \
         type T = Real(min = 1); type U = Real(foo = 1); type W = Real(final min = 1); type X = W(min = 2); model H A a; end H;";
    for (body, why) in [
        ("A a(k = 3, k = 4); Real y = a.z;", "`k` is modified twice"),
        (
            "H h(a(k = 3), a(k = 4)); Real y = h.a.z;",
            "`a.k` is modified twice",
        ),
        (
            "Real y(start = 1, start = 2) = 6 + 0*time;",
            "`start` is modified twice",
        ),
        ("Real y(foo = 1) = 6 + 0*time;", "no attribute `foo`"),
        (
            "parameter Integer i(nominal = 1) = 6; Real y = i + 0*time;",
            "no attribute `nominal`",
        ),
        ("A a(k(foo = 3)); Real y = a.z;", "declares no `foo`"),
        ("T y(foo = 2) = 6 + 0*time;", "declares no `foo`"),
        ("U y = 6 + 0*time;", "declares no `foo`"),
        ("W y(min = 2) = 6 + 0*time;", "gave `min` a `final` value"),
        ("X y = 6 + 0*time;", "gave `min` a `final` value"),
        (
            "B b(a(k = 6)); Real y = b.a.z;",
            "gave `a.k` a `final` value",
        ),
        ("C c(k = 6); Real y = c.z;", "gave `k` a `final` value"),
        (
            "D d(k(min = 2)); Real y = d.k + 0*time;",
            "gave `k.min` a `final` value",
        ),
    ] {
        let said = parse_model(&format!("package N {classes} model M {body} end M; end N;"))
            .expect_err(body)
            .message;
        assert!(said.contains(why), "{body}: {said}");
    }
    for (body, wanted) in [
        ("A a(k(min = 0) = 3, n = 4); Real y = a.z;", 3.0),
        ("B b(a(n = 6)); Real y = b.a.z;", 3.0),
        ("A a[2](each k = 6); Real y = a[2].z;", 6.0),
        ("A a[2](k = {5, 6}); Real y = a[2].z;", 6.0),
        ("H h(a(k = 3), a(n = 4)); Real y = h.a.z;", 3.0),
        ("W y(max = 9) = 6 + 0*time;", 6.0),
        (
            "T y(max = 9, nominal = 2, unbounded = false) = 6 + 0*time;",
            6.0,
        ),
    ] {
        assert_eq!(y_of(classes, body), wanted, "{body}");
    }
}

/// Section 7.2: a modifier names an element there is. A misspelt one
/// left the default standing, and the run gave the default's number.
#[test]
fn a_modifier_names_an_element_there_is() {
    let classes = "model A parameter Real k = 1; Real z = k + 0*time; end A; \
         model B A a; end B; model C extends A; end C; type T = Real(min = 0); \
         type E = enumeration(a, b);";
    for body in [
        "A a(q = 3); Real y = a.z;",
        "extends A(q = 3); Real y = z;",
        "B b(a(q = 3)); Real y = b.a.z;",
        "C c(q = 3); Real y = c.z;",
    ] {
        let said = parse_model(&format!("package N {classes} model M {body} end M; end N;"))
            .expect_err(body)
            .message;
        assert!(said.contains("declares no `q`"), "{body}: {said}");
    }
    for (body, wanted) in [
        ("B b(a(k = 3)); Real y = b.a.z;", 3.0),
        ("C c(k = 3, z(start = 1)); Real y = c.z;", 3.0),
        ("T t(start = 1, max = 9) = 4 + 0*time; Real y = t;", 4.0),
        (
            "parameter E e(start = E.b) = E.b; Real y = Integer(e) + 0*time;",
            2.0,
        ),
    ] {
        assert_eq!(y_of(classes, body), wanted, "{body}");
    }
}

/// Sections 7.1 and 7.2.5: a base is not named through what is
/// replaceable nor found through another base, a predefined type is a
/// base for types alone, and `each` wants an array to reach into.
#[test]
fn a_base_is_named_through_nothing_that_may_change() {
    let classes = "model A Real h = 6 + 0*time; end A; \
         package P replaceable model T = A; end P; \
         package L replaceable model T Real h = 6 + 0*time; end T; end L; \
         package C extends L; redeclare model T = A; end C; \
         package D model T Real h = 6 + 0*time; end T; end D; \
         model B model T Real h = 6 + 0*time; end T; end B; \
         type V = Real[2]; \
         model W parameter Real p = 1; parameter Real q[2] = {1, 1}; parameter V v = {1, 1}; \
         Real z = p + q[2] + v[2] + 0*time; end W; model H W w; W ws[2]; end H;";
    for (body, why) in [
        ("extends P.T; Real y = h;", "`P.T` is replaceable"),
        ("extends L.T; Real y = h;", "`L.T` is replaceable"),
        (
            "extends B; extends T; Real y = h;",
            "only by another class it extends",
        ),
        (
            "extends Real; Real y = 6;",
            "extends the predefined type `Real`",
        ),
        (
            "W w(each p = 4); Real y = w.z;",
            "nothing there is an array",
        ),
        (
            "H h(w(each p = 4)); Real y = h.w.z;",
            "nothing there is an array",
        ),
    ] {
        let said = parse_model(&format!("package N {classes} model M {body} end M; end N;"))
            .expect_err(body)
            .message;
        assert!(said.contains(why), "{body}: {said}");
    }
    for body in [
        "extends D.T; Real y = h;",
        "extends C.T; Real y = h;",
        "extends B; T t; Real y = t.h;",
        "W w[2](each p = 4); Real y = w[2].z;",
        "W w(each q = 4); Real y = w.z;",
        "H h(ws(each p = 4)); Real y = h.ws[2].z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.2.5: a modifier written further out reaches the elements of
/// an array inside, a list one entry apiece and a single value whole,
/// through a component and through an `extends` alike.
#[test]
fn a_modifier_from_outside_reaches_an_array_inside() {
    let classes = "model W parameter Real p = 1; parameter Real q[2] = {1, 1}; \
         Real z = p + 0*time; end W; model H W ws[2]; end H; \
         model G W ws[2](p = {3, 4}); end G; model T W ws[2, 2]; end T; \
         model D H h; end D;";
    for (body, wanted) in [
        ("H h(ws(each p = 6)); Real y = h.ws[2].z;", 6.0),
        ("H h(ws(p = 6)); Real y = h.ws[2].z;", 6.0),
        (
            "H h(ws(p = {5, 6})); Real y = 10*h.ws[1].z + h.ws[2].z;",
            56.0,
        ),
        (
            "G g(ws(p = {5, 6})); Real y = 10*g.ws[1].z + g.ws[2].z;",
            56.0,
        ),
        (
            "extends H(ws(p = {5, 6})); Real y = 10*ws[1].z + ws[2].z;",
            56.0,
        ),
        (
            "D d(h(ws(p = {5, 6}))); Real y = 10*d.h.ws[1].z + d.h.ws[2].z;",
            56.0,
        ),
        (
            "parameter Real v[2] = {5, 6}; H h(ws(p = v)); Real y = 10*h.ws[1].z + h.ws[2].z;",
            56.0,
        ),
        (
            "H h[2](ws(p = {{1, 2}, {5, 6}})); Real y = 10*h[2].ws[1].z + h[1].ws[2].z;",
            52.0,
        ),
        (
            "T t(ws(p = {{1, 2}, {5, 6}})); Real y = 10*t.ws[2, 1].z + t.ws[1, 2].z;",
            52.0,
        ),
        (
            "H h(ws(each q = {5, 6})); Real y = 10*h.ws[2].q[1] + h.ws[1].q[2] + 0*time;",
            56.0,
        ),
        (
            "H h(ws(q = {{1, 2}, {5, 6}})); Real y = 10*h.ws[2].q[1] + h.ws[1].q[2] + 0*time;",
            52.0,
        ),
    ] {
        assert_eq!(y_of(classes, body), wanted, "{body}");
    }
}

/// Section 6.5: an input a replacement brings along is connected by
/// nobody where the replaced component lies inside another, and an
/// enumeration stands only where the same literals are wanted.
#[test]
fn a_replacement_brings_no_input_of_its_own() {
    let classes = "connector RI = input Real; connector CI input Real s; end CI; \
         type E = enumeration(a, b); type F = enumeration(b, a); type G = enumeration(a, b); \
         model A Real z = 1 + 0*time; end A; \
         model D RI u; Real z = u; end D; \
         model X extends A(z = 6 + 0*time); RI u; end X; \
         model V input Real u; Real z = u; end V; \
         model N CI c; Real z = c.s; end N; \
         model S RI u = 6 + 0*time; Real z = u; end S; \
         model O parameter Boolean has = false; RI u if has; Real z = 6 + 0*time; end O; \
         model B replaceable A a; end B; model H B b; end H; \
         model T replaceable parameter E e = E.a; Real z = 5 + Integer(e) + 0*time; end T;";
    for (body, why) in [
        ("B b(redeclare D a); Real y = b.a.z;", "its input `u`"),
        ("B b(redeclare X a); Real y = b.a.z;", "its input `u`"),
        ("B b(redeclare V a); Real y = b.a.z;", "its input `u`"),
        ("B b(redeclare N a); Real y = b.a.z;", "its input `c`"),
        ("H h(b(redeclare D a)); Real y = h.b.a.z;", "its input `u`"),
        (
            "extends H(b(redeclare D a)); Real y = b.a.z;",
            "its input `u`",
        ),
        (
            "T t(redeclare parameter F e = F.a); Real y = t.z;",
            "cannot replace `e`",
        ),
    ] {
        let said = parse_model(&format!(
            "package N0 {classes} model M {body} end M; end N0;"
        ))
        .expect_err(body)
        .message;
        assert!(said.contains(why), "{body}: {said}");
    }
    for body in [
        "B b(redeclare S a); Real y = b.a.z;",
        "B b(redeclare O a); Real y = b.a.z;",
        "B b(redeclare D a(u = 6 + 0*time)); Real y = b.a.z;",
        "extends B(redeclare D a); Real y = a.z; equation a.u = 6 + 0*time;",
        "T t(redeclare parameter G e = G.a); Real y = t.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 4.6: a package in short form is a class of its own, and what
/// it writes on the one it is made from is read by everything taken
/// through it, and by nothing taken from that one.
#[test]
fn a_short_package_keeps_what_it_was_written_with() {
    let classes = "package P0 constant Real k = 1; constant Real v[2] = {1, 1}; \
         constant Integer n = 1; \
         model A Real z = k + 0*time; end A; model V Real z = v[2] + 0*time; end V; \
         function f input Real x; output Real w; algorithm w := k*x; end f; end P0; \
         constant Real c = 3; package P2 = P0(k = 6, v = {5, 6}); package P3 = P2(n = 2); \
         package P4 = P0(k = 2*c); \
         model C replaceable package Q = P0; Q.A a; end C;";
    for body in [
        "P2.A a; Real y = a.z;",
        "Real y = P2.k + 0*time;",
        "P2.V a; Real y = a.z;",
        "Real y = P2.f(1 + 0*time);",
        "P3.A a; Real y = a.z;",
        "P4.A a; Real y = a.z;",
        "extends P2.A; Real y = z;",
        "C c(redeclare package Q = P2); Real y = c.a.z;",
        "P2.A a; P0.A b; Real y = a.z*b.z;",
        "package L2 = P0(k = 2); package L3 = P0(k = 3); L2.A a; L3.A b; Real y = a.z*b.z;",
        "package L2 = P0(v = {1, 2}); package L3 = P0(v = {1, 3}); \
         L2.V a; L3.V b; P0.V c; Real y = a.z*b.z*c.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.3: a class a package redeclares is what everything else of
/// that package builds with, whether it is written out, given by
/// another name or handed over in the `extends`.
#[test]
fn a_package_builds_with_the_class_it_redeclares() {
    let classes = "package P0 replaceable model T Real z = 1 + 0*time; end T; \
         model U T t; end U; replaceable function f input Real x; output Real w; \
         algorithm w := x; end f; model F Real z = f(1 + 0*time); end F; \
         replaceable record S Real a = 1; end S; model W S s; Real z = s.a + 0*time; end W; \
         replaceable package I constant Real k = 1; end I; \
         model K Real z = I.k + 0*time; end K; end P0; \
         package I6 constant Real k = 6; end I6; \
         model T6 Real z = 6 + 0*time; end T6; \
         function f6 input Real x; output Real w; algorithm w := 6*x; end f6; \
         package L extends P0; redeclare model T Real z = 6 + 0*time; end T; \
         redeclare record S Real a = 6; end S; end L; \
         package A extends P0; redeclare model T = T6; redeclare package I = I6; redeclare function f = f6; end A; \
         package X extends P0(redeclare model T = T6); end X; \
         package S = P0(redeclare model T = T6); \
         model C replaceable package Q = P0; Q.U u; end C;";
    for body in [
        "L.U u; Real y = u.t.z;",
        "A.U u; Real y = u.t.z;",
        "X.U u; Real y = u.t.z;",
        "S.U u; Real y = u.t.z;",
        "extends L.U; Real y = t.z;",
        "A.T t; Real y = t.z;",
        "Real y = A.f(1 + 0*time);",
        "A.F u; Real y = u.z;",
        "L.W w; Real y = w.z;",
        "A.K w; P0.K v; Real y = w.z*v.z;",
        "Real y = A.I.k + 0*time;",
        "C c(redeclare package Q = L); Real y = c.u.t.z;",
        "X.U u; P0.U v; Real y = u.t.z*v.t.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Refuse each body for the reason beside it.
fn refused_for(classes: &str, bodies: &[(&str, &str)]) {
    for (body, why) in bodies {
        let said = parse_model(&format!("package N {classes} model M {body} end M; end N;"))
            .expect_err(body)
            .message;
        assert!(said.contains(why), "{body}: {said}");
    }
}

/// Section 7.3.2: what the constraining clause of a short class modifies
/// is given to the default and to whatever takes its place.
#[test]
fn a_constraint_of_a_short_class_gives_its_values() {
    let classes = "model D parameter Real p = 1; Real z = p + 0*time; end D; \
         model E extends D; end E; \
         function f input Real u; input Real k = 1; output Real r; algorithm r := k*u; end f; \
         function g input Real u; input Real k = 2; output Real r; algorithm r := k*u + 1; end g; \
         model C parameter Real a = 6; replaceable model Q = D constrainedby D(p = a); Q d; end C; \
         model F replaceable function h = f constrainedby f(k = 5); \
         Real z = h(1 + 0*time); end F;";
    for body in [
        "C c; Real y = c.d.z;",
        "C c(redeclare model Q = E); Real y = c.d.z;",
        "C c(a = 5, redeclare model Q = E(p = 6)); Real y = c.d.z;",
        "C c(a = 3, redeclare model Q = E); Real y = 2*c.d.z;",
        "extends C(redeclare model Q = E); Real y = d.z;",
        "F c(redeclare function h = g); Real y = c.z;",
        "F c; Real y = c.z + 1;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.3: a class written whole after `redeclare` in the body of a
/// model stands for the base's everywhere the base uses it.
#[test]
fn a_class_redeclared_whole_in_a_body_replaces_the_inherited() {
    let classes = "model B replaceable model T Real z = 1 + 0*time; end T; T t; \
         replaceable record S Real a = 1; end S; S s; \
         replaceable function f input Real u; output Real r; algorithm r := u; end f; \
         Real w = f(3 + 0*time); \
         replaceable package K constant Real k = 1; end K; Real v = K.k + 0*time; end B; \
         model C extends B; redeclare model T Real z = 6 + 0*time; end T; end C;";
    for body in [
        "extends B; redeclare model T Real z = 6 + 0*time; end T; Real y = t.z;",
        "C c; Real y = c.t.z;",
        "extends B; redeclare record S Real a = 6; end S; Real y = s.a + 0*time;",
        "extends B; redeclare function f input Real u; output Real r; algorithm r := 2*u; end f; Real y = w;",
        "extends B; redeclare package K constant Real k = 6; end K; Real y = v;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Sections 7.1 and 13.2: a class keeps the package it was named through
/// when an `import`, a short class or a redeclaration gives it another
/// name.
#[test]
fn a_class_of_another_name_keeps_its_package() {
    let classes =
        "package P0 constant Real k = 1; replaceable model T Real z = 1 + 0*time; end T; \
         model A Real z = k + 0*time; end A; model U T t; end U; \
         function f input Real u; output Real r; algorithm r := k*u; end f; end P0; \
         model T6 Real z = 6 + 0*time; end T6; \
         package P2 extends P0(k = 6, redeclare model T = T6); end P2; \
         package H model Q = P2.A; end H; model A2 = P2.A; \
         package G import N.P2.A; model B A a; end B; end G; \
         model C replaceable model Q = P0.A; Q a; replaceable P0.A b; end C;";
    for body in [
        "import N.P2.A; A a; Real y = a.z;",
        "import N.P2.U; U u; Real y = u.t.z;",
        "import N.P2.{A}; A a; Real y = a.z;",
        "import N.P2.*; A a; Real y = a.z;",
        "import N.P2.A; extends A; Real y = z;",
        "import N.P2.f; Real y = f(1 + 0*time);",
        "import N.P2.*; Real y = f(1 + 0*time);",
        "function g = P2.f; Real y = g(1 + 0*time);",
        "model Q = P2.A; Q a; Real y = a.z;",
        "H.Q a; Real y = a.z;",
        "A2 a; Real y = a.z;",
        "G.B b; Real y = b.a.z;",
        "C c(redeclare model Q = P2.A); Real y = c.a.z;",
        "C c(redeclare P2.A b); Real y = c.b.z;",
        "import N.P2.A; A a; P0.A b; Real y = a.z*b.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.3: a type is redeclared like any other class, with a
/// definition where a name would go.
#[test]
fn a_type_is_redeclared() {
    let classes = "model B replaceable type T = Real(start = 1, fixed = true); T x; \
         equation der(x) = 0; end B; \
         model L type T = Real(start = 1, fixed = true); T x; equation der(x) = 0; end L; \
         type S = Real(start = 6, fixed = true); \
         package P replaceable type T = Real(start = 1, fixed = true); \
         model B T x; equation der(x) = 0; end B; end P; \
         package Q extends P; redeclare type T = Real(start = 6, fixed = true); end Q; \
         package R = P(redeclare type T = Real(start = 6, fixed = true));";
    for body in [
        "B b(redeclare type T = Real(start = 6, fixed = true)); Real y = b.x;",
        "B b(redeclare type T = S); Real y = b.x;",
        "extends B(redeclare type T = Real(start = 6, fixed = true)); Real y = x;",
        "extends B; redeclare type T = Real(start = 6, fixed = true); Real y = x;",
        "Q.B b; Real y = b.x;",
        "R.B b; Real y = b.x;",
        "R.B b; P.B c; Real y = b.x*c.x;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    refused_for(
        classes,
        &[
            (
                "L b(redeclare type T = S); Real y = b.x;",
                "not declared replaceable",
            ),
            (
                "B b(redeclare type T = Integer); Real y = b.x;",
                "is of `Integer`",
            ),
        ],
    );
}

/// Section 7.2: a package is built with what its base has and has not
/// given for good, however it is reached.
#[test]
fn a_package_is_built_with_what_its_base_has() {
    let classes = "package P0 constant Real k = 6; final constant Real c = 1; \
         model A Real z = k + 0*time; end A; \
         function f input Real u; output Real r; algorithm r := k*u; end f; end P0; \
         package P2 = P0(q = 6); package P3 extends P0(c = 2); end P3; \
         package P4 extends P0(redeclare model G = A); end P4; package P5 extends P2; end P5; \
         model C replaceable package Q = P0; Q.A a; end C;";
    refused_for(
        classes,
        &[
            ("P2.A a; Real y = a.z;", "declares no `q`"),
            ("P5.A a; Real y = a.z;", "declares no `q`"),
            ("Real y = P2.k + 0*time;", "declares no `q`"),
            ("Real y = P2.f(1 + 0*time);", "declares no `q`"),
            ("import N.P2.A; A a; Real y = a.z;", "declares no `q`"),
            (
                "C c(redeclare package Q = P2); Real y = c.a.z;",
                "declares no `q`",
            ),
            (
                "C c(redeclare package Q = P0(q = 6)); Real y = c.a.z;",
                "declares no `q`",
            ),
            ("P3.A a; Real y = a.z;", "gave `c` a `final` value"),
            ("P4.A a; Real y = a.z;", "declares no `G`"),
        ],
    );
    // One nobody names is nobody's trouble.
    assert_eq!(y_of(classes, "P0.A a; Real y = a.z;"), 6.0);
}

/// Section 7.3.2: a default meets its own constraint, and only what may
/// be replaced has one.
#[test]
fn a_default_meets_its_own_constraint() {
    let classes = "partial model I Real z; end I; \
         model D extends I; equation z = 6 + 0*time; end D; model F Real w = 1; end F;";
    refused_for(
        classes,
        &[
            (
                "replaceable D d constrainedby F; Real y = d.z;",
                "has no `w`",
            ),
            (
                "replaceable model Q = D constrainedby F; Q d; Real y = d.z;",
                "has no `w`",
            ),
            (
                "replaceable D d constrainedby Nope; Real y = d.z;",
                "unknown constraining class",
            ),
            ("D d constrainedby I; Real y = d.z;", "is not `replaceable`"),
            (
                "model Q = D constrainedby I; Q d; Real y = d.z;",
                "is not `replaceable`",
            ),
        ],
    );
    assert_eq!(
        y_of(classes, "replaceable D d constrainedby I; Real y = d.z;"),
        6.0
    );
}

/// Sections 7.4 and 7.2.5: an element is left out once and not modified
/// beside it, and `each` in a declaration of a scalar has no array.
#[test]
fn a_break_stands_alone_and_each_wants_an_array() {
    let classes = "model D Real z = 1 + 0*time; end D; model B D d; Real w = 6 + 0*time; end B;";
    refused_for(
        classes,
        &[
            (
                "extends B(break d, break d); Real y = w;",
                "left out by a `break`",
            ),
            (
                "extends B(break d, d(z = 4)); Real y = w;",
                "left out by a `break`",
            ),
            (
                "extends B(d(z = 4), break d); Real y = w;",
                "left out by a `break`",
            ),
            ("Real y(each start = 6) = 6;", "`y` is no array"),
        ],
    );
    assert_eq!(y_of(classes, "extends B(break d); Real y = w;"), 6.0);
}

/// What the constraints below are written against: `E` and `G` both have
/// the `p` of `D`, and neither has all the other declares.
const CONSTRAINED: &str = "partial model I Real z; end I; \
     model D extends I; parameter Real p = 1; equation z = p + 0*time; end D; \
     model E extends I; parameter Real q = 6; parameter Real p = 2; equation z = p + 0*time; end E; \
     model G extends I; parameter Real r = 9; parameter Real p = 3; equation z = p + 0*time; end G; \
     function g input Real u; input Real k = 1; output Real r; algorithm r := k*u; end g;";

/// Section 7.3.2: the `constrainedby` of a redeclaration gives what it
/// says to whatever stands there, and holds the next replacement to it.
#[test]
fn a_redeclaration_brings_its_own_constraint() {
    let classes = format!(
        "{CONSTRAINED} model C replaceable D d constrainedby I; end C; \
         model C2 C c(redeclare replaceable E d constrainedby D(p = 6)); end C2; \
         model C3 extends C(redeclare replaceable E d constrainedby E); end C3; \
         model C4 extends C; redeclare replaceable E d constrainedby D(p = 6); end C4; \
         model K replaceable model Q = D constrainedby I; Q d; end K; \
         model K2 K k(redeclare replaceable model Q = E constrainedby D(p = 6)); end K2; \
         model K3 extends K(redeclare replaceable model Q = E constrainedby E); end K3;"
    );
    for body in [
        "C2 c; Real y = c.c.d.z;",
        "C2 c(c(redeclare G d)); Real y = c.c.d.z;",
        "C4 c(redeclare G d); Real y = c.d.z;",
        "K2 k; Real y = k.k.d.z;",
        "K2 k(k(redeclare model Q = G)); Real y = k.k.d.z;",
    ] {
        assert_eq!(y_of(&classes, body), 6.0, "{body}");
    }
    assert_eq!(
        y_of(&classes, "C2 c(c(redeclare G d(p = 7))); Real y = c.c.d.z;"),
        7.0
    );
    refused_for(
        &classes,
        &[
            ("C3 c(redeclare G d); Real y = c.d.z;", "it has no `q`"),
            (
                "K3 k(redeclare model Q = G); Real y = k.d.z;",
                "it has no `q`",
            ),
            (
                "C c(redeclare replaceable E d constrainedby Nope); Real y = c.d.z;",
                "unknown constraining class",
            ),
        ],
    );
}

/// Section 7.3: a value written on a class redeclared in a body names
/// something of that body, in every instance its own.
#[test]
fn a_class_redeclared_in_a_body_reads_that_body() {
    let classes = format!(
        "{CONSTRAINED} model K replaceable model Q = D; Q d; end K; \
         model K2 extends K; parameter Real a = 1; redeclare model Q = E(p = a); end K2; \
         model F replaceable function f = g; Real z = f(1 + 0*time); end F; \
         model F2 extends F; parameter Real a = 1; redeclare function f = g(k = a); end F2;"
    );
    for body in [
        "K2 k(a = 6); Real y = k.d.z;",
        "K2 k(a = 4); K2 j(a = 2); Real y = k.d.z + j.d.z;",
        "F2 f(a = 6); Real y = f.z;",
    ] {
        assert_eq!(y_of(&classes, body), 6.0, "{body}");
    }
}

/// Section 7.3: a short `replaceable` class of a package is replaced for
/// everything else that package holds.
#[test]
fn a_short_class_of_a_package_is_replaced() {
    let classes = format!(
        "{CONSTRAINED} package P0 replaceable model Q = D constrainedby I; model U Q d; end U; \
         replaceable function f = g; model V Real z = f(1 + 0*time); end V; end P0; \
         package A extends P0; redeclare model Q = E(p = 6); redeclare function f = g(k = 6); end A; \
         package B extends P0; redeclare replaceable model Q = E constrainedby D(p = 6); end B;"
    );
    for body in [
        "A.U u; Real y = u.d.z;",
        "A.V v; Real y = v.z;",
        "B.U u; Real y = u.d.z;",
        "A.U u; P0.U v; Real y = u.d.z*v.d.z;",
    ] {
        assert_eq!(y_of(&classes, body), 6.0, "{body}");
    }
}

/// Section 7.3: what is written on a class handed to a package reaches
/// it, and the constraint a package wrote holds for the next.
#[test]
fn a_class_handed_to_a_package_keeps_its_modifiers() {
    let classes = format!(
        "{CONSTRAINED} package P0 replaceable model Q = D constrainedby I; model U Q d; end U; \
         replaceable function f = g; model V Real z = f(1 + 0*time); end V; end P0; \
         package A = P0(redeclare model Q = E(p = 6), redeclare function f = g(k = 6)); \
         package A5 = P0(redeclare model Q = E(p = 5)); \
         package X extends P0(redeclare model Q = E(p = c)); constant Real c = 6; end X; \
         package B extends P0; redeclare replaceable model Q = E constrainedby D(p = 6); end B; \
         package B2 extends B; redeclare model Q = G; end B2; \
         package H extends P0; redeclare replaceable model Q = E constrainedby E; end H; \
         package H2 extends H; redeclare model Q = G; end H2;"
    );
    for body in [
        "A.U u; Real y = u.d.z;",
        "A.V v; Real y = v.z;",
        "A.U u; A5.U v; Real y = u.d.z + v.d.z - 5;",
        "X.U u; Real y = u.d.z;",
        "B2.U u; Real y = u.d.z;",
    ] {
        assert_eq!(y_of(&classes, body), 6.0, "{body}");
    }
    refused_for(&classes, &[("H2.U u; Real y = u.d.z;", "it has no `q`")]);
}

/// Section 7.3: a package and a record a package names in short form are
/// replaced for everything else it holds, as a model is.
#[test]
fn a_short_package_of_a_package_is_replaced() {
    let classes = "package L replaceable package Q = J constrainedby J; \
         package J constant Real k = 1; end J; model A Real z = Q.k + 0*time; end A; \
         record S0 Real a = 1; end S0; replaceable record S = S0; \
         model W S s; Real z = s.a + 0*time; end W; end L; \
         package J6 constant Real k = 6; end J6; \
         record S6 Real a = 6; end S6; \
         package B extends L; redeclare package Q = J6; redeclare record S = S6; end B; \
         package E extends L(redeclare package Q = J6); end E; package D = L(redeclare package Q = J6); \
         package B2 extends B; end B2; \
         model C replaceable package P = L; P.A a; end C;";
    for body in [
        "B.A a; Real y = a.z;",
        "E.A a; Real y = a.z;",
        "D.A a; Real y = a.z;",
        "B2.A a; Real y = a.z;",
        "B.A a; L.A b; Real y = a.z*b.z;",
        "B.W w; Real y = w.z;",
        "C c(redeclare package P = B); Real y = c.a.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.2.5: a type that is no array has nothing for `each`.
#[test]
fn each_on_a_scalar_type_is_refused() {
    refused_for(
        "type T = Real(each start = 6);",
        &[(
            "T x(fixed = true); Real y = x; equation der(x) = 0;",
            "is no array",
        )],
    );
    assert_eq!(
        y_of(
            "type T = Real[2](each start = 6);",
            "T x(each fixed = true); Real y = x[2]; equation der(x) = {0, 0};"
        ),
        6.0
    );
}

/// Section 5.3.1: a class written inside a model reads the constants of
/// the model, and nearer than those of a package further out. Until then
/// `c` of `O.N` was read as the `c` of `O`, and said nothing.
#[test]
fn a_constant_of_a_model_is_read_inside_it() {
    let classes = "package P0 constant Real k = 1; constant Integer n = 1; \
         model A Real z = k + 0*time; end A; \
         model L Real x[n]; Real z = x[n]; equation for i in 1:n loop x[i] = i + 0*time; end for; end L; \
         end P0; \
         package O constant Real c = 1; model N constant Real c = 2; constant Real d = c + 1; \
         model Q Real z = c + 0*time; end Q; model D Real z = d + 0*time; end D; \
         function f input Real x; output Real w; algorithm w := c*x; end f; \
         package P2 = P0(k = 2*c); package P3 = P0(k = c); package P4 extends P0(k = 2*c); end P4; \
         Q q; D e; P2.A a; P3.A b; P4.A g; Real h = f(1 + 0*time); end N; \
         model E extends N(c = 6); Q r; end E; end O; \
         package L2 constant Real c[2] = {1, 1}; model N constant Integer m = 3; \
         constant Real c[2] = {2, m}; \
         model Q Real z = c[1]*c[2] + (c[2] - m); end Q; Q q; end N; end L2;";
    for body in [
        "O.N n(c = 6); Real y = n.q.z;",
        "O.N n(c = 5); Real y = n.e.z;",
        "O.N n(c = 3); Real y = n.a.z;",
        "O.N n; Real y = n.a.z + n.b.z;",
        "O.N n(c = 3); Real y = n.g.z;",
        "O.N n(c = 6); Real y = n.h;",
        "O.E n; Real y = n.r.z;",
        "constant Integer m = 3; package P2 = P0(n = 2*m); P2.L a; Real y = a.z;",
        "L2.N n; Real y = n.q.z;",
        "constant Real k = 3; O.N n(c = 2*k); Real y = n.q.z;",
        "L2.N n(c = {1, 4.5}); Real y = n.q.z;",
        "constant Real c = 6; model Q parameter Real p = c; end Q; Q q; Real y = q.p + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Sections 5.3.1 and 7.2: each instance of a model has the constants it
/// was given, and a class or a function written inside is read with
/// those. Two instances that differed were refused.
#[test]
fn each_instance_reads_its_own_constants() {
    let classes = "package P0 constant Real k = 1; model A Real z = k + 0*time; end A; end P0; \
         model N constant Real c = 2; constant Real d = 2*c; constant Real v[2] = {c, 1}; \
         constant Real u(unit = \"m\") = c; \
         model Q Real z = c + 0*time; end Q; model D Real z = d + 0*time; end D; \
         model V Real z = v[1]*v[2] + 0*time; end V; model U Real z(unit = \"m\") = u; end U; \
         function f input Real x; output Real w; algorithm w := c*x; end f; \
         package P2 = P0(k = c); \
         Q q; D e; V l; U o; P2.A a; Real h = f(1 + 0*time); end N; \
         model H constant Real b = 1; N n(c = 2*b); end H; \
         model E extends N(c = 5); N n; end E; \
         model W constant Real c = 1; Real p = 0; function g input Real x; output Real w; \
         protected Real s; algorithm s := x; w := 0; \
         while s > 0.5 loop s := s - 1; w := w + c; end while; end g; end W; \
         model W1 extends W; Real z = g(2 + 0*time); end W1; \
         model F extends W(c = 5); W n(p = g(1 + 0*time)); end F;";
    for (body, wanted) in [
        ("N n; N m(c = 4); Real y = 10*n.q.z + m.q.z;", 24.0),
        ("N m(c = 4); N n; Real y = 10*n.q.z + m.q.z;", 24.0),
        ("N n; N m(c = 4); Real y = 10*n.e.z + m.e.z;", 48.0),
        ("N n; N m(c = 4); Real y = 10*n.l.z + m.l.z;", 24.0),
        ("N n; N m(c = 4); Real y = 10*n.o.z + m.o.z;", 24.0),
        ("N n; N m(c = 4); Real y = 10*n.a.z + m.a.z;", 24.0),
        ("N n; N m(c = 4); Real y = 10*n.h + m.h;", 24.0),
        ("N n[2](c = {3, 4}); Real y = 10*n[1].q.z + n[2].q.z;", 34.0),
        ("H n; H m(b = 2); Real y = 10*n.n.q.z + m.n.q.z;", 24.0),
        ("E n; Real y = 10*n.n.q.z + n.q.z;", 25.0),
    ] {
        assert_eq!(y_of(classes, body), wanted, "{body}");
    }
    // What the run walks, or is asked for from outside the instances,
    // has one value for all of them; and what is handed in from another
    // instance means the constants out there.
    refused_for(
        classes,
        &[
            (
                "W1 n; W1 m(c = 4); Real y = 10*n.z + m.z;",
                "in one instance",
            ),
            (
                "Real c = 7; N n; N m(c = 4); Real y = m.f(1 + 0*time);",
                "in one instance",
            ),
            ("F n; Real y = n.n.p;", "in one instance"),
        ],
    );
}

/// Section 4.5: a constant may be an element of a list of constants, and
/// was refused as a variable nobody declares.
#[test]
fn a_constant_is_an_element_of_a_list() {
    let classes = "package W constant Real c[:] = {1, 6}; constant Integer i[2] = {2, 1}; \
         constant Real k = c[2]; constant Real e = c[end]; constant Real j = c[i[1]]; \
         constant Real m[2, 2] = [1, 2; 3, 6]; constant Real d = m[2, 2]; \
         model A Real z = k + 0*time; end A; \
         package S constant Real k = c[2]; end S; end W; \
         package V extends W(c = {6, 5, 7, 6}); constant Real f = c[1]; end V; \
         package T constant Real k = W.c[2]; end T;";
    for body in [
        "Real y = W.k + 0*time;",
        "Real y = W.e + 0*time;",
        "Real y = W.j + 0*time;",
        "Real y = W.d + 0*time;",
        "Real y = W.S.k + 0*time;",
        "Real y = T.k + 0*time;",
        "Real y = V.f + 0*time;",
        "Real y = V.e + 0*time;",
        "Real y = V.k + 1 + 0*time;",
        "W.A a; Real y = a.z;",
        "constant Real c[2] = {1, 3}; model Q constant Real k = 2*c[2]; Real z = k + 0*time; end Q; Q q; Real y = q.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.1: a package inherits the packages its base holds, and what
/// is read in them is read with the constants of the one inheriting. A
/// constant came to the value of the base without a word, and a class
/// or a function was unknown.
#[test]
fn an_inherited_package_reads_the_constants_of_its_heir() {
    let classes = "package L constant Real k = 1; \
         package S constant Real j = 2*k; \
         model A Real z = k + 0*time; end A; model J Real z = j + 0*time; end J; \
         function f input Real x; output Real w; algorithm w := k*x; end f; end S; \
         model U S.A a; end U; end L; \
         package P1 extends L(k = 6); end P1; package P3 extends L(k = 3); end P3; \
         package P4 extends P3; end P4; package T constant Real t = P3.S.j; end T; \
         model C replaceable package Q = L; Q.S.J q; end C;";
    for body in [
        "Real y = P3.S.j + 0*time;",
        "Real y = T.t + 0*time;",
        "Real y = P1.S.f(1 + 0*time);",
        "parameter Real p = P1.S.f(1); Real y = p + 0*time;",
        "P1.S.A a; Real y = a.z;",
        "P4.S.J a; Real y = a.z;",
        "P1.U u; Real y = u.a.z;",
        "extends P1.S.A; Real y = z;",
        "model Q = P1.S.A; Q q; Real y = q.z;",
        "package Z = P3.S; Z.J q; Real y = q.z;",
        "package Z = L(k = 3); Z.S.J q; Real y = q.z;",
        "C c(redeclare package Q = P3); Real y = c.q.z;",
        "P1.S.A a; P3.S.A b; L.S.A c; Real y = a.z + b.z + c.z - 4;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.2: an `extends` or a short package may write one field of a
/// record constant it inherits. The field kept the value of the base,
/// without a word, and so did a record given anew whole where the base
/// had written its fields one by one.
#[test]
fn an_heir_writes_a_field_of_an_inherited_record_constant() {
    let classes = "record C Real x; Real w = 4; end C; \
         package A constant C c(x = 2, w = 5); constant C e = C(2, 5); \
         constant C n[2] = {C(1, 1), C(2, 2)}; constant Real h = c.x; \
         model Q Real z = c.x + 0*time; end Q; \
         function f input Real u; output Real r; algorithm r := u*c.x; end f; end A; \
         package Z constant Real k = 6; constant C c = C(6, 9); end Z; \
         package B extends A(c(x = 6), e(x = 6), n(x = {1, 6})); end B; \
         package S = A(c(x = 6)); package H extends B(c(w = 1)); end H; \
         package W extends A(c = C(6)); end W; package K extends A(c(x = Z.k)); end K; \
         package N extends A(c = Z.c); end N;";
    for body in [
        "Real y = B.c.x + 0*time;",
        "Real y = B.c.w + 1 + 0*time;",
        "Real y = B.e.x + B.e.w - 5 + 0*time;",
        "Real y = B.n[2].x + 0*time;",
        "Real y = B.h + 0*time;",
        "Real y = B.f(1 + 0*time);",
        "B.Q q; Real y = q.z;",
        "S.Q q; Real y = q.z;",
        "parameter C p = B.c; Real y = p.x + 0*time;",
        "Real y = H.c.x*H.c.w + 0*time;",
        "Real y = W.c.x + W.c.w - 4 + 0*time;",
        "Real y = K.c.x + 0*time;",
        "Real y = N.c.x + 0*time;",
        "Real y = A.c.x + 4 + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.3: only what is declared `replaceable` may be redeclared,
/// in a package as in a model. A package was asked by nobody, and gave
/// the value of the replacement.
#[test]
fn a_package_redeclares_only_what_is_replaceable() {
    let classes = "model W Real z = 6 + 0*time; end W; \
         package A replaceable model Q Real z = 1 + 0*time; end Q; \
         model N Real z = 1 + 0*time; end N; \
         function f input Real u; output Real v; algorithm v := u; end f; end A; \
         package B1 extends A(redeclare model Q = W); end B1; \
         package B2 extends A; redeclare replaceable model Q Real z = 5 + 0*time; end Q; end B2; \
         package D2 extends B2; redeclare model Q = W; end D2; \
         package D1 extends B1(redeclare model Q = A.N); end D1; \
         package C1 extends A(redeclare model N = W); end C1; \
         package C2 extends A; redeclare model N Real z = 6 + 0*time; end N; end C2; \
         package C3 extends A; redeclare function extends f end f; end C3; \
         package C4 = A(redeclare model N = W);";
    for body in ["B1.Q q; Real y = q.z;", "D2.Q q; Real y = q.z;"] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    let why = "does not declare it replaceable";
    refused_for(
        classes,
        &[
            ("C1.N q; Real y = q.z;", why),
            ("C2.N q; Real y = q.z;", why),
            ("Real y = 6*C3.f(1 + 0*time);", why),
            ("C4.N q; Real y = q.z;", why),
            ("D1.Q q; Real y = q.z;", why),
        ],
    );
}

/// Section 7.1: what a package declares beside an inherited element of
/// the same name has to be identical to it.
#[test]
fn a_package_repeats_only_what_is_identical() {
    let classes = "package A constant Real k = 6; model N Real z = k + 0*time; end N; end A; \
         package S extends A; constant Real k = 6; model N Real z = k + 0*time; end N; end S; \
         package D1 extends A; constant Real k = 5; end D1; \
         package D2 extends A; model N Real z = 5 + 0*time; end N; end D2;";
    for body in ["Real y = S.k + 0*time;", "S.N q; Real y = q.z;"] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    refused_for(
        classes,
        &[
            ("Real y = D1.k + 0*time;", "in other words"),
            ("D2.N q; Real y = q.z;", "does not say `redeclare`"),
        ],
    );
}

/// Section 7.1: and so has what any class declares beside what it
/// inherits, its attributes and its prefixes included.
#[test]
fn a_class_repeats_only_what_is_identical() {
    let classes = "model A parameter Real x = 6; end A; \
         model S extends A; parameter Real x = 6 \"said\"; end S; \
         model G extends A(x = 5); parameter Real x = 5; end G; \
         model L extends A(break x); parameter Real x = 4; end L; \
         model D1 extends A; parameter Real x = 5; end D1; \
         model D2 extends A; parameter Integer x = 6; end D2; \
         model D3 extends A; parameter Real x(min = 0) = 6; end D3; \
         model D4 extends A; constant Real x = 6; end D4; \
         model C model Q Real z = 1; end Q; Q q; end C; \
         model D5 extends C; model Q Real z = 6; end Q; end D5; \
         model V Real x(start = 1); end V; \
         model D6 extends V; Real x(start = 6, fixed = true); equation der(x) = 0; end D6;";
    for (body, want) in [("S d;", 6.0), ("G d;", 5.0), ("L d;", 4.0)] {
        assert_eq!(
            y_of(classes, &format!("{body} Real y = d.x + 0*time;")),
            want,
            "{body}"
        );
    }
    // An `inner` nobody wrote is given to the top of the model beside the
    // `outer` it inherits, and a package an heir is given is no repeat.
    let shared = "model W parameter Real g = 6; end W; partial model B outer W w; end B;";
    assert_eq!(y_of(shared, "extends B; Real y = w.g + 0*time;"), 6.0);
    refused_for(
        classes,
        &[
            ("D1 d; Real y = d.x + 0*time;", "in other words"),
            ("D2 d; Real y = d.x + 0*time;", "in other words"),
            ("D3 d; Real y = d.x + 0*time;", "in other words"),
            ("D4 d; Real y = d.x + 0*time;", "in other words"),
            ("D5 d; Real y = d.q.z;", "does not say `redeclare`"),
            ("D6 d; Real y = d.x;", "in other words"),
        ],
    );
}

/// Section 7.1: an element inherited by two paths is one element only
/// where both bring the same. The first path was kept and the second
/// dropped without a word.
#[test]
fn a_base_inherited_twice_brings_the_same_both_times() {
    let classes = "model A parameter Real k = 1; parameter Real j = 2; \
         Real x(start = 1, fixed = true); Real z = k + 0*time; equation der(x) = 0; end A; \
         model B1 extends A; end B1; model B2 extends A(k = 3); end B2; \
         model B3 extends A(k = 6); end B3; model B4 extends A(k = 3*j); end B4; \
         model S extends A(k = 6); extends A(k = 6); end S; \
         model T extends B3; extends B4; end T; model U extends B1; extends A; end U; \
         model V extends B2; extends B3; end V; \
         model E1 extends A(k = 6); extends A(k = 3); end E1; \
         model E2 extends B1; extends A(j = 5); end E2; \
         model E3 extends B1(x(start = 6)); extends A(x(start = 5)); end E3;";
    for body in [
        "S d; Real y = d.z;",
        "T d; Real y = d.z;",
        "U d(k = 6); Real y = d.z;",
        "V d(k = 6); Real y = d.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    let why = "has to be the same both times";
    refused_for(
        classes,
        &[
            ("V d; Real y = d.z;", why),
            ("E1 d; Real y = d.z;", why),
            ("E2 d; Real y = d.z;", why),
            ("E3 d; Real y = d.x;", why),
        ],
    );
}

/// Section 4.4: the default of a field is for a record given no value. A
/// record variable given one whole kept the default's equation as well,
/// and the model was refused as unbalanced.
#[test]
fn a_record_given_whole_leaves_its_defaults() {
    let classes = "record C Real x; Real w = 4; end C; record O C i; Real t = 1; end O; \
         function g output C r; algorithm r := C(6, 5); end g; model N C p; end N;";
    for body in [
        "C p = C(6, 5); Real y = p.x + p.w - 5;",
        "C p = C(x = 6); Real y = p.x + p.w - 4;",
        "C p = g(); Real y = p.x + p.w - 5;",
        "C q(x = 6, w = 5); C p = q; Real y = p.x + p.w - 5;",
        "C p[2] = {C(1, 1), C(6, 5)}; Real y = p[2].x + p[2].w - 5;",
        "N n(p = C(6, 5)); Real y = n.p.x + n.p.w - 5;",
        "O o = O(C(6, 5), 2); Real y = o.i.x + o.i.w + o.t - 7;",
        "C p(x = 6); Real y = p.x + p.w - 4;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 12.6: a constructor takes the fields that are not `final`, and
/// one left out at the end is what its declaration says.
#[test]
fn a_constructor_leaves_out_what_has_a_default() {
    let classes =
        "record C Real x; Real w = 4; end C; record H Real x; Real u; Real w = 4; end H; \
         record F Real x; final Real w = 2*x; end F; \
         function h input C c; output Real y; algorithm y := c.x + c.w; end h;";
    for body in [
        "C p = C(6); Real y = p.x + p.w - 4;",
        "C p[2] = {C(1), C(6)}; Real y = p[2].x + p[2].w - 4;",
        "parameter C p = C(6); Real y = p.x + p.w - 4 + 0*time;",
        "F p = F(6); Real y = p.x + p.w - 12;",
        "Real y = h(C(6)) - 4;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    refused_for(
        classes,
        &[
            ("H p = H(6); Real y = p.x;", "3 field(s), 1 given"),
            ("C p = C(6, 5, 7); Real y = p.x;", "2 field(s), 3 given"),
        ],
    );
}

/// Section 5.3: a name in the default of a field is looked for in the
/// record. Written out as it stood, it read the `x` of the model that
/// built the record, without a word.
#[test]
fn a_default_of_a_field_is_read_in_the_record() {
    let classes = "record F Real x; Real w = 2*x; end F; \
         record T Real x; Real v = w + x; Real w = 2*x; end T; \
         record P F a; Real t = a.w; end P; \
         record S Real x[3]; Real s = sum(x[i] for i in 1:3); end S; \
         package K constant Real k = 3; constant Real x = 100; \
         function g input Real u; output Real v; algorithm v := 2*u; end g; \
         record R Real x; Real w = k*x; Real v = g(x); end R; \
         constant F c(x = 3); constant F d = F(3); end K; package L extends K(c(x = 1)); end L; \
         function h input F c; output Real y; algorithm y := c.w; end h; \
         function l input Real x; output Real y; protected F c; \
         algorithm c := F(x = 3); y := c.w; end l;";
    for body in [
        "Real x = 100; F p = F(x = 3); Real y = p.w;",
        "parameter Real x = 100; F p = F(3); Real y = p.w;",
        "parameter Real x = 100; parameter F p = F(x = 3); Real y = p.w + 0*time;",
        "parameter Real x = 100; F p[2] = {F(x = 1), F(x = 3)}; Real y = p[2].w;",
        "Real x = 100; T p = T(x = 2); Real y = p.v;",
        "Real a = 9; P p = P(a = F(x = 3)); Real y = p.t;",
        "Real i = 9; S p = S(x = {1, 2, 3}); Real y = p.s;",
        "Real k = 50; K.R p = K.R(x = 2); Real y = p.w;",
        "K.R p = K.R(x = 3); Real y = p.v;",
        "Real x = 100; Real y = h(F(x = 3));",
        "Real y = l(100);",
        "Real y = K.c.w + 0*time;",
        "Real y = K.d.w + 0*time;",
        "Real y = L.c.w + 4 + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 4.8: a record constant may hold a record, given whole, by a
/// modifier or by an heir of the package, and a field of it was an
/// unknown name. A default naming a field nobody gave a value to is
/// refused and reads no namesake outside.
#[test]
fn a_field_of_a_record_inside_a_record_constant_is_read() {
    let classes =
        "package A record C Real x; Real w = 2*x; end C; record O C i; Real t = 1; end O; \
         record W O o; end W; constant Real x = 100; constant O o(i(x = 3)); \
         constant O p = O(C(3), 2); constant C c = C(3, 6); constant O q = O(i = c); \
         constant W z = W(O(C(6))); constant C e; constant O n(i(x = 2, w = 5)); \
         model Q Real y = o.i.w + 0*time; end Q; end A; \
         package B extends A(o(i(x = 6)), n(i(x = 1))); end B;";
    for body in [
        "Real y = 2*A.o.i.x + 0*time;",
        "Real y = A.o.i.w + 0*time;",
        "Real y = A.p.i.w + 0*time;",
        "Real y = A.q.i.w + 0*time;",
        "Real y = A.z.o.i.x + 0*time;",
        "Real y = B.o.i.x + 0*time;",
        "Real y = B.n.i.x + B.n.i.w + 0*time;",
        "A.Q q; Real y = q.y;",
        "B.Q q; Real y = q.y - 6;",
        "parameter Real p = A.o.i.w; Real y = p + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    let source = format!("package N {classes} model M Real y = A.e.w + 0*time; end M; end N;");
    let why = refused(&source);
    assert!(why.contains("A.e.w"), "{why}");
}

/// Section 5.3.1: what a class declares is nearer than a constant of a
/// package around it. A record component was passed over for the record
/// constant of the same name, and its field came to the constant's.
#[test]
fn a_record_component_hides_the_constant_of_a_package() {
    let classes = "record D Real x; Real w = 2*x; end D; \
         package A constant D c(x = 50); constant D e(x = 9, w = 9); \
         model S1 D c(x = 3 + 0*time); Real y = c.w; end S1; \
         model S2 D e(x = 6 + 0*time); Real y = e.x; end S2; \
         model S3 parameter D c(x = 3); Real y = c.w + 0*time; end S3; \
         model S4 extends S1; Real z = c.w; end S4; \
         model S5 Real y = c.w - 94 + 0*time; end S5; \
         function f input D c; output Real r; algorithm r := c.w; end f; end A;";
    for body in [
        "A.S1 q; Real y = q.y;",
        "A.S2 q; Real y = q.y;",
        "A.S3 q; Real y = q.y;",
        "A.S4 q; Real y = q.z;",
        "A.S5 q; Real y = q.y;",
        "Real y = A.f(D(x = 3)) + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Sections 4.5.1 and 7.3: a package written short in the place of another,
/// `redeclare package Q = P0(k = 6)`, has the 6. It had what `P0` declares,
/// and so did one a model calls `replaceable`, where another of the same
/// base stood beside it.
#[test]
fn a_package_written_short_in_a_redeclaration_keeps_its_values() {
    let classes = "package P0 constant Real k = 1; constant Real j = 2*k; \
         constant Real v[2] = {1, 1}; constant Integer n = 1; \
         model A Real z = k + 0*time; end A; \
         model L Real x[n]; Real z = size(x, 1) + 0*time; \
         equation for i in 1:n loop x[i] = i + 0*time; end for; end L; \
         function f input Real x; output Real w; algorithm w := k*x; end f; end P0; \
         model N replaceable package Q = P0; Q.A a; Q.L l; Real z = Q.k + 0*time; \
         Real u = Q.f(1 + 0*time); Real w = Q.j + 0*time; Real v = Q.v[2] + 0*time; end N; \
         model O N n; end O; \
         model S replaceable package Q = P0(k = 2); Q.A a; \
         replaceable package T = P0(k = 4); T.A b; end S;";
    for body in [
        "N n(redeclare package Q = P0(k = 6)); Real y = n.a.z;",
        "N n(redeclare package Q = P0(k = 6)); Real y = n.z;",
        "N n(redeclare package Q = P0(k = 6)); Real y = n.u;",
        "N n(redeclare package Q = P0(k = 3)); Real y = n.w;",
        "N n(redeclare package Q = P0(n = 6)); Real y = n.l.z;",
        "N n(redeclare package Q = P0(v = {1, 6})); Real y = n.v;",
        "N n(redeclare package Q = P0(k = 2)); N m(redeclare package Q = P0(k = 4)); \
         Real y = n.z + m.a.z;",
        "N n(redeclare package Q = P0(k = 5)); N m; Real y = n.a.z + m.a.z;",
        "O o(n(redeclare package Q = P0(k = 6))); Real y = o.n.a.z;",
        "constant Real c = 3; N n(redeclare package Q = P0(k = 2*c)); Real y = n.a.z;",
        "N n(redeclare package Q = P0 constrainedby P0(k = 6)); Real y = n.a.z;",
        "extends N; redeclare package Q = P0(k = 6); Real y = a.z;",
        "S s; Real y = s.a.z + s.b.z;",
        "S s; P0.A a; Real y = s.a.z + 4*a.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.3.2: `replaceable package Q = P0 constrainedby P0(k = 6)`
/// gives the 6 to whatever package takes the place, and to nobody else who
/// names that package. Where the package is not known before the model is
/// built it is refused, since its own `k` would be a wrong answer.
#[test]
fn a_constraint_gives_its_values_to_the_package_put_there() {
    let classes = "package P0 constant Real k = 1; model A Real z = k + 0*time; end A; end P0; \
         package P8 constant Real k = 2; model A Real z = 10*k + 0*time; end A; end P8; \
         model C constant Real g = 3; replaceable package Q = P0 constrainedby P0(k = 2*g); \
         Q.A a; Real z = Q.k + 0*time; end C; model E extends C; end E; model O C c; end O;";
    for (body, y) in [
        ("C c(redeclare package Q = P8); Real y = c.z;", 6.0),
        ("C c(redeclare package Q = P8); Real y = c.a.z;", 60.0),
        (
            "C c(redeclare package Q = P8(k = 3)); Real y = c.a.z;",
            30.0,
        ),
        (
            "C c(redeclare package Q = P8); P8.A a; Real y = c.a.z + a.z;",
            80.0,
        ),
        ("E c(redeclare package Q = P8); Real y = c.a.z;", 60.0),
        ("O o(c(redeclare package Q = P8)); Real y = o.c.a.z;", 60.0),
        ("extends C(redeclare package Q = P8); Real y = a.z;", 60.0),
        ("extends C; redeclare package Q = P8; Real y = a.z;", 60.0),
    ] {
        assert_eq!(y_of(classes, body), y, "{body}");
    }
    let why = parse_model(&format!(
        "package N {classes} model T replaceable package S = P0; C c(redeclare package Q = S); \
         end T; model M T t(redeclare package S = P8); Real y = t.c.z; end M; end N;"
    ))
    .expect_err("the package is not known in time")
    .message;
    assert!(why.contains("constrainedby"), "{why}");
}

/// Section 4.5.1: a short class opens no scope of its own, so in `package
/// P2 = P0(k = 2*k)` the `k` on the right is the one around `P2`. It was
/// the `k` being given, 98304 for a `k` of 3. In a long class it is that
/// one, and a value written on itself is none.
#[test]
fn a_short_package_reads_its_values_in_the_class_around_it() {
    let classes = "package P0 constant Real k = 1; constant Real j = 4; \
         model A Real z = k + 0*time; end A; end P0; \
         package O constant Real k = 3; package P2 = P0(k = 2*k); \
         package P3 = P0(j = 2*k); model B P2.A a; end B; end O; \
         model N replaceable package Q = P0; Q.A a; Real z = Q.j + 0*time; end N;";
    for body in [
        "O.B b; Real y = b.a.z;",
        "Real y = O.P2.k + 0*time;",
        "Real y = O.P3.j + 0*time;",
        "constant Real k = 3; package P2 = P0(k = 2*k); P2.A a; Real y = a.z;",
        "constant Real k = 3; N n(redeclare package Q = P0(k = 2*k)); Real y = n.a.z;",
        "constant Real k = 3; N n(redeclare package Q = P0(j = 2*k)); Real y = n.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    refused(&format!(
        "package N {classes} package P4 extends P0(k = 2*k); end P4; \
         model M P4.A a; Real y = a.z; end M; end N;"
    ));
}

/// A package that puts another in the place of a `replaceable package S`
/// it inherits means that one in everything it inherits. The constants
/// of `S` were read from the new package, while a component `S.A` and a
/// call `S.f` in an inherited class came from the old one: 1 for 6.
#[test]
fn a_replaced_package_gives_its_classes_and_its_functions() {
    let of = |name: &str, k: u32| {
        format!(
            "package {name} constant Real k = {k}; \
             model A Real z = k + 0*time; end A; \
             function f input Real x; output Real y; algorithm y := k*x; end f; \
             end {name}; "
        )
    };
    let classes = format!(
        "{}{}package P1 replaceable package S = P0; \
         model T S.A a; end T; \
         model F Real z = S.f(1 + 0*time); end F; \
         model G parameter Real p = S.f(1); Real z = p + 0*time; end G; \
         model L model Q = S.A; Q q; end L; \
         model X package Y = S; Y.A a; end X; \
         constant Real c = S.f(1); end P1; \
         package P2 = P1(redeclare package S = P8); \
         package P3 extends P1(redeclare package S = P8); end P3;",
        of("P0", 1),
        of("P8", 6)
    );
    for (body, want) in [
        ("P2.T t; Real y = t.a.z;", 6.0),
        ("P3.T t; Real y = t.a.z;", 6.0),
        ("P2.F t; Real y = t.z;", 6.0),
        ("P2.L t; Real y = t.q.z;", 6.0),
        ("P2.X t; Real y = t.a.z;", 6.0),
        ("P2.G t; Real y = t.z;", 6.0),
        ("Real y = P2.c + 0*time;", 6.0),
        ("P1.T u; P2.T t; Real y = 10*t.a.z + u.a.z;", 61.0),
        ("P2.T t; P1.T u; Real y = 10*t.a.z + u.a.z;", 61.0),
        ("P1.F u; P2.F t; Real y = 10*t.z + u.z;", 61.0),
    ] {
        assert_eq!(y_of(&classes, body), want, "{body}");
    }
}

/// Section 7.3.2: the modifiers of a `constrainedby` are given to every
/// package put in that place. Written in a package, the clause was read
/// and forgotten, and `W.Q.k` was the 2 of the replacement.
#[test]
fn a_constraint_gives_its_values_to_a_package_held_in_a_package() {
    let classes = "package P0 constant Real k = 1; constant Real j = 1; \
         model A Real z = k + 0*time; end A; \
         function f input Real x; output Real y; algorithm y := k*x; end f; end P0; \
         package P8 extends P0(k = 2); end P8; \
         package U constant Real g = 3; \
         replaceable package Q = P0 constrainedby P0(k = 2*g); \
         model T Q.A a; end T; model K Real z = Q.k + 0*time; end K; \
         model F Real z = Q.f(1 + 0*time); end F; end U; \
         package W1 = U(redeclare package Q = P8); \
         package W2 extends U(redeclare package Q = P8); end W2; \
         package W3 extends U; redeclare package Q = P8; end W3; \
         package W4 extends U; redeclare package Q constant Real k = 2; \
         constant Real j = 1; model A Real z = k + 0*time; end A; \
         function f input Real x; output Real y; algorithm y := k*x; end f; end Q; end W4; \
         package W5 extends W3; end W5; \
         package W6 = U(redeclare package Q = P8(k = 9)); \
         package W7 extends U; redeclare package Q = P8(k = 9); end W7;";
    for (package, want) in [
        ("U", 6.0),
        ("W1", 6.0),
        ("W2", 6.0),
        ("W3", 6.0),
        ("W4", 6.0),
        ("W5", 6.0),
        ("W6", 9.0),
        ("W7", 9.0),
    ] {
        for body in [
            format!("constant Real g = 50; {package}.T t; Real y = t.a.z;"),
            format!("{package}.K t; Real y = t.z;"),
            format!("{package}.F t; Real y = t.z;"),
            format!("Real y = {package}.Q.k + 0*time;"),
        ] {
            assert_eq!(y_of(classes, &body), want, "{body}");
        }
    }
}

/// A package that only inherits `S` and `F` reads their classes with the
/// values `S` and `F` were given, the 6 and not the 1 of `P0`.
#[test]
fn an_inherited_package_keeps_the_values_it_was_given() {
    let classes = "package P0 constant Real k = 1; \
         model A Real z = k + 0*time; end A; end P0; \
         package L replaceable package S = P0(k = 6); \
         package F extends P0(k = 6); end F; package H = P0(k = 6); \
         model T S.A a; end T; model V F.A a; end V; model W H.A a; end W; end L; \
         package X extends L; end X;";
    for body in ["L.T t;", "L.V t;", "L.W t;", "X.T t;", "X.V t;", "X.W t;"] {
        assert_eq!(
            y_of(classes, &format!("{body} Real y = t.a.z;")),
            6.0,
            "{body}"
        );
    }
}

/// Section 4.5: a constant of an instance may be given a list, or an
/// element of one, and a class written inside the instance reads it.
/// The value was left a name there, and refused.
#[test]
fn a_constant_is_given_an_element_of_a_list() {
    let classes = "model N constant Real c = 1; constant Real d[2] = {1, 2}; \
         model Q Real z = c + 0*time; end Q; model D Real z = d[2] + 0*time; end D; \
         Q q; D e; end N; model B constant Real k[2] = {1, 2}; N n(c = k[2]); end B; \
         package W constant Real k[2] = {1, 6}; end W;";
    for body in [
        "constant Real k[2] = {1, 6}; N n(c = k[2]); Real y = n.q.z;",
        "N n(c = k[2]); constant Real k[2] = {1, 6}; Real y = n.q.z;",
        "constant Real k[2, 2] = {{1, 2}, {3, 5}}; constant Integer i = 2; \
         N n(c = k[i, 2] + 1); Real y = n.q.z;",
        "constant Real k[2] = {1, 6}; N n(c = k[end]); Real y = n.q.z;",
        "constant Real k[2] = {1, 6}; N n(d = k); Real y = n.e.z;",
        "B b(k = {3, 6}); Real y = b.n.q.z;",
        "N n(c = W.k[2]); Real y = n.q.z;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    let source = format!(
        "package N0 {classes} model M parameter Real k[2] = {{1, 6}}; N n(c = k[2]); \
         Real y = n.q.z; end M; end N0;"
    );
    let why = parse_model(&source).expect_err(&source).message;
    assert!(why.contains("`n.c` is a constant"), "{why}");
}

/// Section 4.8: a record constant may hold a list, written on the
/// declaration, in a constructor, by an heir of the package or by the
/// record itself. An element of it was a name nobody declares.
#[test]
fn a_list_inside_a_record_constant_is_read() {
    let classes = "record V Real a[2]; Real b = 1; end V; \
         record G Real a[3] = {b, 2*b, 3*b}; Real b; end G; \
         package A constant V v(a = {1, 6}, b = 3); constant V p = V({1, 6}, 3); constant V q = p; \
         constant G g(b = 2); constant Real k = 3; constant V s(a = {1, 2*k}); \
         constant V z(a = fill(6, 2)); constant V bad(a = {1, 2, 6}); \
         model Q Real y = v.a[2] + 0*time; end Q; \
         function f input Real u; output Real r; algorithm r := u*v.a[2]; end f; end A; \
         package B extends A(v(b = 7)); end B; package D extends A(v(a = {5, 6})); end D;";
    for body in [
        "Real y = A.v.a[2] + 0*time;",
        "Real y = A.p.a[2] + 0*time;",
        "Real y = A.q.a[2] + 0*time;",
        "Real y = A.g.a[3] + 0*time;",
        "Real y = A.s.a[2] + 0*time;",
        "Real y = A.z.a[2] + 0*time;",
        "Real y = B.v.a[2] + 0*time;",
        "Real y = sum(D.v.a) - 5 + 0*time;",
        "Real y = size(A.v.a, 1) + 4 + 0*time;",
        "Real y = A.f(1) + 0*time;",
        "A.Q q; Real y = q.y;",
        "D.Q q; Real y = q.y;",
        "parameter Real p = A.v.a[2]; Real y = p + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    let source = format!("package N {classes} model M Real y = A.bad.a[3] + 0*time; end M; end N;");
    let why = refused(&source);
    assert!(why.contains("A.bad.a"), "{why}");
}

/// Section 10.6: a field of a list of record constants is the list of
/// that field. Constructors written by place were refused, and a field
/// the record gives a default came to that one value for the whole list.
#[test]
fn a_field_of_a_list_of_record_constants_is_a_list() {
    let classes = "record C Real x; Real w = 2*x; end C; record K Real x; Real w = 1; end K; \
         package A constant C c[:] = {C(1), C(2)}; constant C d[2] = {C(x = 1), C(2, 4)}; \
         constant K k[2] = {K(1), K(2, 5)}; \
         model Q Real z = sum(c.x) + 0*time; end Q; end A; \
         package B extends A(c = {C(1), C(5)}); end B;";
    for body in [
        "B.Q q; Real y = q.z;",
        "Real y = sum(B.c.x) + 0*time;",
        "Real y = sum(A.c.w) + 0*time;",
        "Real y = sum(A.d.w) + 0*time;",
        "Real y = sum(A.k.w) + 0*time;",
        "Real y = A.c[2].w + 2 + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.2.3: a modifier of one field leaves what the record says of
/// the others. `u(i(x = 5))` over `C i(x = 3, w = 9)` lost the `w`, and a
/// default reading the inner record, `t = i.w`, was a name of nobody.
#[test]
fn a_record_keeps_what_it_says_of_the_record_inside() {
    let classes = "record C Real x; Real w = 2*x; end C; \
         record U C i(x = 3, w = 9); Real t = i.w; end U; \
         record W C i(x = 3); Real t = i.w; end W; record Z C i; Real t = i.w; end Z; \
         record Y Real q = 2; C i(x = q, w = 3*q); Real t = i.w + i.x; end Y; \
         package A constant Real q = 100; constant Real x = 100; constant U u; \
         constant U v(i(x = 5)); constant W w; constant Z z(i(x = 3)); constant Z o; \
         constant Y y(q = 4, i(x = 1)); constant U c = U(C(1, 6)); end A; \
         package B extends A(u(i(x = 4)), w(i(x = 7))); end B;";
    for body in [
        "Real y = A.u.t - 3 + 0*time;",
        "Real y = A.v.i.w - 3 + 0*time;",
        "Real y = A.v.t - 3 + 0*time;",
        "Real y = A.w.t + 0*time;",
        "Real y = A.z.t + 0*time;",
        "Real y = A.c.t + 0*time;",
        "Real y = A.y.i.w - 6 + 0*time;",
        "Real y = B.u.i.w - 3 + 0*time;",
        "Real y = B.w.t - 8 + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    let source = format!("package N {classes} model M Real y = A.o.t + 0*time; end M; end N;");
    let why = refused(&source);
    assert!(why.contains("A.o.t"), "{why}");
}

/// Section 7.3.1: `redeclare type extends T(...)` is the inherited `T`
/// with more said of it. It looked for `T` by name, found itself, and a
/// variable of it was one of no type.
#[test]
fn a_redeclared_type_extends_the_inherited_one() {
    let classes = "package A constant Real k = 1; \
         replaceable type T = Real(start = 1, fixed = true); \
         model Q T x; equation der(x) = 0; end Q; \
         replaceable type K = Real(start = k, fixed = true); \
         model W K x; equation der(x) = 0; end W; end A; \
         package B extends A(k = 6); redeclare replaceable type extends T(start = 6) end T; \
         redeclare type extends K(min = 0) end K; end B; \
         package C extends B; redeclare type extends T(min = 0) end T; end C; \
         package E extends A(T(start = 6)); redeclare type extends T(min = 0) end T; end E; \
         model F replaceable type T = Real(start = 1, fixed = true); T x; \
         equation der(x) = 0; end F; \
         model G extends F; redeclare type extends T(start = 6) end T; end G;";
    for body in [
        "B.Q q; Real y = q.x;",
        "C.Q q; Real y = q.x;",
        "B.W q; Real y = q.x;",
        "G q; Real y = q.x;",
        "B.T x; Real y = x; equation der(x) = 0;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    let source = format!("package N {classes} model M E.Q q; Real y = q.x; end M; end N;");
    let why = refused(&source);
    assert!(why.contains("q.x"), "{why}");
}

/// Section 7.3: a redeclaration in the body of a class replaces the
/// declaration with its value. Only the type was taken, and the element
/// kept the value and the start of the base without a word.
#[test]
fn a_redeclaration_in_a_body_brings_its_value() {
    let classes = "model A parameter Integer n = 2; replaceable Real x = 1; \
         replaceable Real v[n] = ones(n); replaceable parameter Real p = 1; \
         Real z = x + 0*time; end A; \
         model B extends A; parameter Real k = 6; redeclare Real x = k; \
         redeclare Real v[n] = {1, 6}; redeclare parameter Real p = 6; end B; \
         model C extends B; end C; model D extends A; redeclare Real x; end D; \
         model S replaceable Real x(start = 1, fixed = true); equation der(x) = 0; end S; \
         model T extends S; redeclare Real x(start = 6, fixed = true); end T;";
    for body in [
        "B b; Real y = b.x;",
        "B b; Real y = b.z;",
        "B b; Real y = b.v[2];",
        "B b; Real y = b.p + 0*time;",
        "C b; Real y = b.z;",
        "B b(k = 3, x = 6); Real y = b.x;",
        "D b; Real y = b.x + 5;",
        "T b; Real y = b.x;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.3.3: a redeclaration may write the lengths anew, and they
/// are the declaration's where both come to the same number. They were
/// held to its spelling, and `x[2]` for `x[n]` with `n = 2` refused.
#[test]
fn a_redeclaration_writes_the_same_lengths_otherwise() {
    let classes = "model A parameter Integer n = 1; replaceable Real x[n] = ones(n); end A; \
         model L replaceable Real x[:] = {1}; end L; type V = Real[3]; \
         model W parameter Integer n = 2; replaceable V x[n]; end W; \
         model B parameter Integer m = 3; A a(n = 2, redeclare Real x[m] = {1, 6}); end B; \
         model C extends A(n = 2); redeclare Real x[2] = {1, 6}; end C;";
    for body in [
        "A a(n = 2, redeclare Real x[2] = {1, 6}); Real y = a.x[2] + 0*time;",
        "parameter Integer m = 2; A a(n = m, redeclare Real x[m] = {1, 6}); \
         Real y = a.x[2] + 0*time;",
        "extends A(n = 2, redeclare Real x[2] = {1, 6}); Real y = x[2] + 0*time;",
        "L a(redeclare Real x[2] = {1, 6}); Real y = a.x[2] + 0*time;",
        "B b(m = 2); Real y = b.a.x[2] + 0*time;",
        "C c; Real y = c.x[2] + 0*time;",
        "W a(redeclare V x[2] = {{1, 2, 3}, {4, 5, 6}}); Real y = a.x[2, 3] + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
    let why = "writes other lengths";
    refused_for(
        classes,
        &[
            ("A a(redeclare Real x[2] = {1, 6}); Real y = a.x[2];", why),
            ("A a(n = 2, redeclare Real x[3]); Real y = a.x[2];", why),
            (
                "A a(n = 2, redeclare Real x[2, 1]); Real y = a.x[2, 1];",
                why,
            ),
            ("B b; Real y = b.a.x[2];", why),
        ],
    );
}

/// Section 7.3: `A a(redeclare Real x(start = 6))` starts `x` at six. The
/// attributes were read under a name nobody asked for, and `x` kept the
/// start of the declaration, or zero, without a word.
#[test]
fn a_redeclaration_among_modifiers_brings_its_attributes() {
    let classes = "type V = Real; model A replaceable Real x(start = 1, fixed = true); \
         replaceable Real v[2](each start = 1, each fixed = true); \
         equation der(x) = 0; der(v) = {0, 0}; end A; \
         model N replaceable Real x; equation der(x) = 0; end N; \
         model E extends A(redeclare Real x(start = 6, fixed = true)); end E; \
         model H A a; end H; \
         model K parameter Real start = 1; Real x = start; end K; \
         model L replaceable K k; end L;";
    for body in [
        "A a(redeclare Real x(start = 6, fixed = true)); Real y = a.x;",
        "A a(redeclare V x(start = 6, fixed = true)); Real y = a.x;",
        "N a(redeclare Real x(start = 6, fixed = true)); Real y = a.x;",
        "E a; Real y = a.x;",
        "E a(x(start = 3)); Real y = a.x + 3;",
        "H h(a(redeclare Real x(start = 6, fixed = true))); Real y = h.a.x;",
        "A a(redeclare Real v[2](start = {1, 6}, each fixed = true)); Real y = a.v[2];",
        "A a(redeclare Real v[2](each start = 6, each fixed = true)); Real y = a.v[2];",
        "parameter Real s = 6; A a(redeclare Real x(start = s, fixed = true)); Real y = a.x;",
        "L l(redeclare K k(start = 6)); Real y = l.k.x + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 4.4.4: a field declared `parameter` takes its value as one,
/// also where the record is given whole and is no parameter itself, or is
/// a part of one that is.
#[test]
fn a_record_given_whole_gives_its_parameters_values() {
    let classes = "record A parameter Real x = 1; parameter Real y = 2; end A; \
         record O A i; parameter Real z = 1; end O; \
         record P Real x; Real y; end P; record Q P i; end Q; \
         model B A i; end B; model C A i[2]; end C; model D parameter Q q; end D; \
         record M1 parameter Real x; Real y; end M1; model S M1 m; end S;";
    for body in [
        "B b(i = A(6, 2)); Real y = b.i.x + 0*time;",
        "A a = A(6, 2); Real y = a.x + 0*time;",
        "parameter A a(x = 6); B b(i = a); Real y = b.i.x + 0*time;",
        "O o(i = A(6, 2)); Real y = o.i.x + 0*time;",
        "parameter O o(i = A(6, 2)); Real y = o.i.x + 0*time;",
        "C c(i = {A(1, 2), A(6, 2)}); Real y = c.i[2].x + 0*time;",
        "parameter Q q(i = P(6, 2)); Real y = q.i.x + 0*time;",
        "D d(q(i = P(6, 2))); Real y = d.q.i.x + 0*time;",
        "S s(m = M1(1, 5 + 0*time)); Real y = s.m.x + s.m.y;",
        "Real v = 5 + 0*time; S s(m = M1(1, v)); Real y = s.m.x + s.m.y;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 4.4.4: what a parameter is given does not change with time.
/// `parameter Real p = time` was read at the start, and was zero.
#[test]
fn a_parameter_is_not_given_the_time() {
    let record = "record E parameter Real x = 1; end E;";
    for body in [
        "parameter Real p = time; Real y = p;",
        "parameter Real p = 2*sin(time) + 1; Real y = p;",
        "E e(x = time); Real y = e.x;",
        "parameter E e = E(time); Real y = e.x;",
    ] {
        let said = compile_err(&format!("package N {record} model M {body} end M; end N;"));
        assert!(said.contains("is given `time`"), "{body}: {said}");
    }
    let body = "parameter Real p = 6; Real y = p + 0*time;";
    assert_eq!(y_of(record, body), 6.0);
}

/// Section 7.1.4: a base may not be replaceable, nor stand in a class that
/// is. It was asked of the classes a model is built from, and a package or
/// a function that extended such a one was taken with the default.
#[test]
fn a_package_and_a_function_extend_nothing_replaceable() {
    let base = "package P0 constant Real k = 6; \
         function f input Real x; output Real y; algorithm y := 6*x; end f; end P0; ";
    for (held, body) in [
        (
            "replaceable package S = P0; package Z extends S; end Z;",
            "Z.k + 0*time",
        ),
        (
            "replaceable package S extends P0; end S; package Z extends S; end Z;",
            "Z.k + 0*time",
        ),
        (
            "replaceable package S = P0; function g extends S.f; end g;",
            "g(1 + 0*time)",
        ),
        (
            "replaceable function S = P0.f; function g extends S; end g;",
            "g(1 + 0*time)",
        ),
    ] {
        refused_for(
            &format!("{base}{held}"),
            &[(&format!("Real y = {body};"), "`S` is replaceable")],
        );
        let plain = held.replace("replaceable ", "");
        assert_eq!(
            y_of(&format!("{base}{plain}"), &format!("Real y = {body};")),
            6.0,
            "{plain}"
        );
    }
}

/// Section 5.3.1: what a class reads from the classes around it is the
/// nearest of the name, and only a constant may be read so. A variable
/// in between was walked past, to the constant of a package further out.
#[test]
fn a_variable_in_between_hides_the_constant_further_out() {
    let of = |declared: &str, read: &str| {
        format!(
            "package O constant Real c = 6; constant Real v[2] = {{1, 6}}; \
             model B {declared} end B; model N extends B; \
             model Q Real z = {read} + 0*time; end Q; Q q; end N; end O;"
        )
    };
    let body = "O.N n; Real y = n.q.z;";
    for (declared, read) in [
        ("Real c = 1 + 0*time;", "c"),
        ("parameter Real c = 1;", "c"),
        ("Real v[2] = {1, 1 + 0*time};", "v[2]"),
    ] {
        let said = compile_err(&format!(
            "package N {} model M {body} end M; end N;",
            of(declared, read)
        ));
        assert!(said.contains("unknown variable `n.q."), "{read}: {said}");
        assert_eq!(y_of(&of(declared, &format!("O.{read}")), body), 6.0);
    }
    assert_eq!(y_of(&of("constant Real c = 3;", "2*c"), body), 6.0);
    assert_eq!(y_of(&of("Real d = 1 + 0*time;", "c"), body), 6.0);
}

/// Section 7.2.3: a record that was given a value whole takes none for a
/// field, and an attribute of a field is no value.
#[test]
fn a_record_given_whole_is_not_given_in_part() {
    let classes = "record A parameter Real x; parameter Real y = 2; end A; \
         record O A i; parameter Real z = 1; end O; \
         model B parameter A a = A(6, 3); end B; \
         model D parameter A a(x = 1); end D; \
         model E parameter O o = O(A(1, 2), 3); end E;";
    refused_for(
        classes,
        &[
            ("B b(a(x = 4)); Real y = b.a.x + 0*time;", "a value whole"),
            (
                "extends B(a(x = 4)); Real y = a.x + 0*time;",
                "a value whole",
            ),
            (
                "E b(o(i(x = 4))); Real y = b.o.i.x + 0*time;",
                "a value whole",
            ),
        ],
    );
    for body in [
        "B b(a(x(min = 0))); Real y = b.a.x + 0*time;",
        "B b(a = A(6, 2)); Real y = b.a.x + 0*time;",
        "D b(a(x = 6)); Real y = b.a.x + 0*time;",
    ] {
        assert_eq!(y_of(classes, body), 6.0, "{body}");
    }
}

/// Section 7.2: the `c` of `package S = P0(k = 2*c)` is the one of the
/// class around it, and for an heir that changes `c` that is the heir. The
/// `c` of the base was read, without a word, and so was the `S` of the
/// base behind a second name of it.
#[test]
fn an_heirs_constant_reaches_the_packages_it_inherits() {
    let classes = "package P0 constant Real k = 1; constant Real j = 1; \
         model A Real z = k + 0*time; end A; \
         function f input Real x; output Real w; algorithm w := k*x; end f; end P0; \
         package P8 extends P0(k = 9); end P8; \
         package L constant Real c = 3; constant Real d = c + 1; \
         replaceable package S = P0(k = 2*c); package F extends P0(k = 2*c); end F; \
         replaceable package D = P0(k = 2*d); package Q = S; \
         model T S.A a; end T; model V F.A a; end V; model W D.A a; end W; \
         model U Q.A a; end U; model G Real z = S.f(1 + 0*time); end G; end L; \
         package X extends L(c = 5); end X; package Y extends X; end Y; \
         package Z extends X(c = 7); end Z; package N extends L(c = 5, redeclare package S = P8); end N;";
    for (body, want) in [
        ("X.T t; Real y = t.a.z;", 10.0),
        ("X.V t; Real y = t.a.z;", 10.0),
        ("X.W t; Real y = t.a.z;", 12.0),
        ("X.U t; Real y = t.a.z;", 10.0),
        ("X.G t; Real y = t.z;", 10.0),
        ("Y.T t; Real y = t.a.z;", 10.0),
        ("Z.T t; Real y = t.a.z;", 14.0),
        ("L.T t; X.T u; Real y = t.a.z + 100*u.a.z;", 1006.0),
        ("N.T t; Real y = t.a.z;", 9.0),
        ("N.U t; Real y = t.a.z;", 9.0),
        ("X.S.A a; Real y = a.z;", 10.0),
    ] {
        assert_eq!(y_of(classes, body), want, "{body}");
    }
}

/// Section 7.2: what the heir changes is read by a package further down in
/// what it inherits too, and `N` keeps a name of its own to itself.
#[test]
fn an_heirs_constant_reaches_a_package_inside_a_package() {
    let classes = "package P0 constant Real k = 1; model A Real z = k + 0*time; end A; end P0; \
         package L constant Real c = 3; \
         package N package S = P0(k = 2*c); model T S.A a; Real w = c + 0*time; end T; \
         package O package S = P0(k = 2*c); model T S.A a; end T; end O; end N; \
         package K constant Real c = 4; package S = P0(k = 2*c); model T S.A a; end T; end K; \
         end L; package X extends L(c = 5); end X; package W extends X; end W; \
         package V extends X(c = 7); end V;";
    for (body, wanted) in [
        ("X.N.T t; Real y = t.a.z;", 10.0),
        ("X.N.T t; Real y = t.w;", 5.0),
        ("X.N.S.A a; Real y = a.z;", 10.0),
        ("X.N.O.T t; Real y = t.a.z;", 10.0),
        ("X.K.T t; Real y = t.a.z;", 8.0),
        ("W.N.T t; Real y = t.a.z;", 10.0),
        ("V.N.T t; Real y = t.a.z;", 14.0),
        ("X.N.T t; L.N.T u; Real y = t.a.z + u.a.z;", 16.0),
    ] {
        assert_eq!(y_of(classes, body), wanted, "{body}");
    }
}

/// Section 10.3.1: `ndims(A)` is how many dimensions `A` has, nought for a
/// scalar. It was a function nobody knew, or was asked of every element.
#[test]
fn ndims_counts_the_dimensions() {
    let functions =
        "function f input Real u[:, :]; output Real w; algorithm w := ndims(u); end f; \
         function g input Real u; output Real w; algorithm w := ndims(u) + 6; end g;";
    for (body, wanted) in [
        ("Real v[2, 3] = ones(2, 3); Real y = ndims(v);", 2.0),
        ("Real s = time; Real y = ndims(s) + 6;", 6.0),
        (
            "parameter Real v[2, 2, 2] = ones(2, 2, 2); parameter Integer n = ndims(v); \
             Real w[n] = ones(n)*time; Real y = size(w, 1);",
            3.0,
        ),
        ("Real y = ndims({{1, 2}, {3, 4}});", 2.0),
        ("Real y = f(ones(2, 3)*time);", 2.0),
        ("Real y = g(time);", 6.0),
        (
            "Real v[2, 3] = ones(2, 3); Real y; \
             equation if ndims(v) == 2 then y = 6; else y = 1; end if;",
            6.0,
        ),
    ] {
        assert_eq!(y_of(functions, body), wanted, "{body}");
    }
    let own = "function ndims input Real x[:]; output Real w; algorithm w := x[1] + 9; end ndims;";
    assert_eq!(y_of(own, "Real y = ndims({1 + 0*time, 1});"), 10.0);
}

/// Section 5.3.1: a name is looked for in the classes around first, and the
/// built-ins stand outside all of them. `sum`, `max` and their neighbours
/// answered in place of a function of the same name standing beside the
/// model, the first four without a word.
#[test]
fn a_function_in_view_is_nearer_than_a_built_in() {
    for name in [
        "sum", "product", "min", "max", "size", "fill", "vector", "cat",
    ] {
        let own = format!(
            "function {name} input Real x[:]; output Real w; algorithm w := 10*x[1] + x[2]; \
             end {name};"
        );
        let body = format!("Real y = {name}({{1 + 0*time, 7}});");
        assert_eq!(y_of(&own, &body), 17.0, "{name}");
    }
    let package = "package F function sum input Real x[:]; output Real w; \
         algorithm w := 10*x[1] + x[2]; end sum; \
         function g input Real u; output Real w; algorithm w := .sum({u, 7}); end g; \
         model A parameter Real p = sum({1, 7}); Real z = p; end A; end F;";
    for (body, wanted) in [
        ("F.A a; Real y = a.z;", 17.0),
        ("Real y = F.g(1 + 0*time);", 8.0),
        ("Real y = sum({1 + 0*time, 7});", 8.0),
    ] {
        assert_eq!(y_of(package, body), wanted, "{body}");
    }
}

/// Section 12.4.2: a function is handed over by its name as well as by
/// `function f()`. Written bare it was refused, and written either way
/// inside a component it was looked for under the instance path.
#[test]
fn a_function_is_handed_over_by_its_name() {
    let around = "partial function p input Real u; output Real w; end p; \
         function s extends p; algorithm w := 3*u; end s; \
         function ap input p g; input Real x; output Real y; algorithm y := g(x) + 1; end ap; \
         model A function s2 extends p; algorithm w := 5*u; end s2; \
         Real a = ap(s, 1 + 0*time); Real b = ap(function s2(), 1 + 0*time); end A;";
    for (body, wanted) in [
        ("Real y = ap(s, 1 + 0*time);", 4.0),
        ("Real y = ap(x = 1 + 0*time, g = s);", 4.0),
        ("A i; Real y = i.a;", 4.0),
        ("A i; Real y = i.b;", 6.0),
    ] {
        assert_eq!(y_of(around, body), wanted, "{body}");
    }
}

/// Section 12.4.2.1: what a function is handed over with is taken out of
/// its inputs wherever it stands, and the body calls it with all the rest.
/// Only the first input was held to be free and every further argument was
/// dropped, so each of these gave a number, and a wrong one.
#[test]
fn a_function_handed_over_keeps_all_its_free_inputs() {
    let around = "partial function p input Real u; output Real w; end p; \
         partial function p2 input Real u; input Real v; output Real w; end p2; \
         function d extends p2; algorithm w := 10*u - v; end d; \
         function line input Real a; input Real u; output Real w; algorithm w := 10*a + u; \
         end line; \
         function opt extends p; input Real c = 5; algorithm w := u + c; end opt; \
         function ap input p g; input Real x; output Real y; algorithm y := g(x); end ap; \
         function bp input p2 g; input Real x; input Real z; output Real y; \
         algorithm y := g(x, z); end bp; \
         function bn input p2 g; input Real x; input Real z; output Real y; \
         algorithm y := g(v = z, u = x); end bn; \
         function twice input p f; input p g; input Real x; output Real y; \
         algorithm y := f(g(x)); end twice;";
    for (body, wanted) in [
        ("Real y = bp(function d(), 1 + 0*time, 4);", 6.0),
        ("Real y = bn(function d(), 1 + 0*time, 4);", 6.0),
        ("Real y = ap(function line(a = 2), 1 + 0*time);", 21.0),
        (
            "Real y = ap(function opt(), 1 + 0*time) + 10*ap(function opt(c = 1), 1 + 0*time);",
            26.0,
        ),
        (
            "Real y = twice(function opt(), function line(a = 2), 1 + 0*time);",
            26.0,
        ),
    ] {
        assert_eq!(y_of(around, body), wanted, "{body}");
    }
}

/// Sections 11.2.2 and 10.4.1: the variable of a loop or a comprehension
/// hides an outer one of its name while it counts, and only then. A loop
/// took the outer one with it, and a comprehension read whatever had been
/// put in its place or was given an argument that read the same name.
#[test]
fn a_loop_gives_the_name_it_counts_with_back() {
    let around = "function g input Real a; output Real w; \
         algorithm w := sum(a*i for i in 1:3); end g; \
         function walked input Real a; output Real w; protected Integer i; \
         algorithm i := 7; w := a; while w < 50 loop w := 2*w; end while; \
         for i in 1:3 loop w := w + i; end for; w := 10*w + i; end walked;";
    for (body, wanted) in [
        (
            "Real y; Integer i; algorithm i := 7; y := 0*time; \
             for i in 1:3 loop y := y + i; end for; y := 10*y + i;",
            67.0,
        ),
        (
            "Real y; algorithm y := 0*time; for i in 1:2 loop \
             for i in 1:3 loop y := y + i; end for; y := y + 100*i; end for;",
            312.0,
        ),
        (
            "Real y; Real z[2]; equation y = z[1] + z[2]; \
             for i in 1:2 loop z[i] = sum(i for i in 1:3) + 10*i + 0*time; end for;",
            42.0,
        ),
        ("Real i = 5 + 0*time; Real y = g(i);", 30.0),
        ("Real y = walked(1 + 0*time);", 707.0),
    ] {
        assert_eq!(y_of(around, body), wanted, "{body}");
    }
}

/// What is handed over and to whom, for the three tests below.
const HANDED: &str = "partial function p input Real u; output Real w; end p; \
     function s extends p; algorithm w := 3*u; end s; \
     function q extends p; algorithm w := u + 5; end q; \
     function ap input p g; input Real x; output Real y; algorithm y := g(x) + g(1); end ap; \
     function both input p f; input p g; input Real x; output Real y; \
     algorithm y := f(g(x)); end both; \
     function swapped input p f; input p g; input Real x; output Real y; \
     algorithm y := both(g, f, x) + 10*both(f, g, x); end swapped;";

/// Sections 7.3 and 12.4.2: a function or a package given in place of a
/// replaceable one is what the component hands over. It was looked for
/// under the instance path.
#[test]
fn a_function_put_in_place_of_another_is_handed_over() {
    let around = format!(
        "{HANDED} package L1 function v extends p; algorithm w := 3*u; end v; end L1; \
         package L2 function v extends p; algorithm w := 4*u; end v; end L2; \
         model N replaceable function s2 = s; Real z = ap(s2, 1 + 0*time); end N; \
         model O replaceable package L = L1; Real z = ap(function L.v(), 1 + 0*time); end O;"
    );
    for (body, wanted) in [
        (
            "N b(redeclare function s2 = q); N a; Real y = 10*b.z + a.z;",
            126.0,
        ),
        (
            "O b(redeclare package L = L2); O a; Real y = 10*b.z + a.z;",
            86.0,
        ),
    ] {
        assert_eq!(y_of(&around, body), wanted, "{body}");
    }
}

/// Section 5.3.1: a function written inside a model reads the constants of
/// the instance that hands it over, and two instances may differ.
#[test]
fn a_function_handed_over_keeps_the_constants_of_its_instance() {
    let around = format!(
        "{HANDED} model N constant Real c = 1; \
         function s2 extends p; protected Real k = c; algorithm w := k*c*u; end s2; \
         Real z = ap(s2, 1 + 0*time); end N; \
         model K constant Integer i = 1; function s2 extends p; algorithm w := 0; \
         for i in 1:2 loop w := w + i*u; end for; end s2; \
         Real z = ap(s2, 1 + 0*time); end K; model O N b; end O;"
    );
    for (body, wanted) in [
        ("N b(c = 4); N a; Real y = 10*a.z + b.z;", 52.0),
        ("K b(i = 4); K a; Real y = 10*a.z + b.z;", 66.0),
        // Two instances whose paths differ by a dot alone.
        (
            "O a(b(c = 4)); N a_b(c = 2); Real y = 10*a_b.z + a.b.z;",
            112.0,
        ),
    ] {
        assert_eq!(y_of(&around, body), wanted, "{body}");
    }
}

/// Section 5.3.1: so does what it calls in turn, one that calls itself
/// included. Two instances that differ were refused.
#[test]
fn what_a_function_handed_over_calls_keeps_the_constants_too() {
    let around = |held: &str, body: &str| {
        format!(
            "{HANDED} model N constant Real c = 1; {held} \
             function s2 extends p; {body} end s2; Real z = ap(s2, 1 + 0*time); end N;"
        )
    };
    let h = "function h extends p; algorithm w := c*u; end h;";
    let deeper = "function k extends p; algorithm w := c*u; end k; \
                  function h extends p; algorithm w := k(u); end h;";
    let round = "function h extends p; algorithm \
                 if u > 2.5 then w := 3*c; else w := h(u + 1); end if; end h;";
    for (held, body, wanted) in [
        (h, "algorithm w := h(u);", 28.0),
        (h, "algorithm w := h(h(u));", 52.0),
        (h, "protected Real q = h(u); algorithm w := q;", 28.0),
        (deeper, "algorithm w := h(u);", 28.0),
        (round, "algorithm w := h(u);", 84.0),
    ] {
        let two = "N b(c = 4); N a; Real y = 10*a.z + b.z;";
        assert_eq!(y_of(&around(held, body), two), wanted, "{held} {body}");
    }
}

/// Section 7.3: a function put in place of another brings the values it was
/// put there with where it is handed over, and a neighbour without any does
/// not take them. It was refused as no function.
#[test]
fn a_function_handed_over_brings_the_values_it_was_given() {
    let around = format!(
        "{HANDED} function k2 input Real u; input Real k = 2; output Real w; \
         algorithm w := k*u; end k2; \
         model N replaceable function s2 = s; Real z = ap(s2, 1 + 0*time); end N;"
    );
    for (body, wanted) in [
        ("N b(redeclare function s2 = k2(k = 4)); Real y = b.z;", 8.0),
        (
            "N b(redeclare function s2 = k2(k = 4)); N a(redeclare function s2 = k2(k = 7)); \
             Real y = 10*b.z + a.z;",
            94.0,
        ),
        (
            "N b(redeclare function s2 = k2(k = 4)); N a(redeclare function s2 = k2); \
             Real y = 10*a.z + b.z;",
            48.0,
        ),
    ] {
        assert_eq!(y_of(&around, body), wanted, "{body}");
    }
}

/// Section 12.4.4: an output no road assigned is not returned. Written out in
/// place of the call it was zero, where the walk refused it.
#[test]
fn an_output_left_unassigned_is_not_zero() {
    let one = "function f input Real a; output Real w; \
               algorithm if a > 5 then w := 1; end if; end f;";
    let two = "function f input Real a; output Real w; algorithm \
               if a > 5 then w := 1; end if; if not a > 5 then w := 2; end if; end f;";
    assert_eq!(y_of(one, "Real y = f(6 + 0*time);"), 1.0);
    assert_eq!(y_of(two, "Real y = f(1 + 0*time);"), 2.0);
    let model = format!(
        "package N {one} model M Real y = f(1 + 0*time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;"
    );
    let said = compile(&parse_model(&model).unwrap())
        .and_then(|model| model.simulate())
        .unwrap_err()
        .to_string();
    assert!(said.contains("the output `w`"), "{said}");
}

/// Section 7.3: and a value worked out of numbers alone goes along as a
/// number does. It was refused as no function.
#[test]
fn a_function_handed_over_brings_what_numbers_come_to() {
    let around = format!(
        "{HANDED} function k2 input Real u; input Real k = 2; output Real w; \
         algorithm w := k*u; end k2; \
         model N replaceable function s2 = s; Real z = ap(s2, 1 + 0*time); end N;"
    );
    for (given, wanted) in [("-4", -8.0), ("2*3", 12.0), ("-(1 + 2)/3", -2.0)] {
        let body = format!("N b(redeclare function s2 = k2(k = {given})); Real y = b.z;");
        assert_eq!(y_of(&around, &body), wanted, "{given}");
    }
}

/// Section 12.4.4: a `Boolean` output no road assigned is not `false`.
#[test]
fn a_boolean_output_left_unassigned_is_not_false() {
    let model = "package N function f input Real a; output Boolean w; \
                 algorithm if a > 5 then w := true; end if; end f; \
                 model M Real y = if f(A + 0*time) then 1 else 2; \
                 annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;";
    let said = |a: &str| {
        compile(&parse_model(&model.replace('A', a)).unwrap()).and_then(|model| model.simulate())
    };
    assert!(said("6").is_ok());
    let refused = said("1").unwrap_err().to_string();
    assert!(refused.contains("the output `w`"), "{refused}");
}

/// Section 12.4.4 again, for a field of a record: one that no statement
/// assigns and no declaration starts is missing from the answer, not zero.
#[test]
fn a_field_of_an_answer_left_unassigned_is_not_zero() {
    let model = "package N record E Real a; Real b START; end E; \
                 function f input Real u; output E e; algorithm e.a := u; end f; \
                 model M E e = f(1 + 0*time); Real y = e.b; \
                 annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;";
    let said = |start: &str| parse_model(&model.replace("START", start));
    assert!(said("(start = 7)").is_ok());
    let refused = said("").unwrap_err().to_string();
    assert!(refused.contains("never assigns `e.b`"), "{refused}");
}

/// Section 7.3: a function out of a package written short reads the values
/// of that package where a tuple takes its answers too. Each of these read
/// those of the package behind it.
#[test]
fn a_tuple_takes_the_values_of_the_package_named() {
    let around = "package L constant Real c = 1; \
                  function o input Real a; output Real w; output Real z; \
                  algorithm z := c*a; w := 2*a*c; end o; \
                  function t input Real a; input Real v[2]; output Real w; output Real z; \
                  algorithm w := 0; z := c; while w < a loop w := w + c*v[1]; end while; end t; \
                  end L; package K = L(c = 3);";
    for (body, wanted) in [
        ("Real b; Real y; equation (y, b) = K.o(1 + 0*time);", 6.0),
        ("Real b; Real y; equation (y, b) = L.o(1 + 0*time);", 2.0),
        ("Real b; Real y; algorithm (b, y) := K.o(1 + 0*time);", 3.0),
        (
            "discrete Real b; discrete Real y; equation \
             when time > 0.3 then (y, b) = K.o(1); end when;",
            6.0,
        ),
        (
            "import N.K.o; Real b; Real y; equation (y, b) = o(1 + 0*time);",
            6.0,
        ),
    ] {
        assert_eq!(y_of(around, body), wanted, "{body}");
    }
}

/// Sections 8.3 and 12.4.3: a tuple fills its targets in a loop, in a branch
/// the run chooses and among the initial equations as it does at the top of
/// a class. Each of these was refused.
#[test]
fn a_tuple_stands_wherever_an_equation_does() {
    let around = "package K constant Real c = 3; function o input Real a; \
                  output Real w; output Real z; algorithm w := 2*a*c; z := a; end o; end K;";
    let held = "parameter Real q(fixed = false); parameter Real b(fixed = false); \
                Real y = q; initial equation";
    for (body, wanted) in [
        (
            "Real b[2]; Real v[2]; Real y = v[2]; equation \
             for i in 1:2 loop (v[i], b[i]) = K.o(i + 0*time); end for;"
                .to_string(),
            12.0,
        ),
        (
            "Real b; Real y; equation if time < 0.5 then (y, b) = K.o(1); \
             else (b, y) = K.o(5); end if;"
                .to_string(),
            5.0,
        ),
        (format!("{held} (q, b) = K.o(1);"), 6.0),
        (
            format!("{held} if 1 == 1 then (q, b) = K.o(1); else q = 0; b = 0; end if;"),
            6.0,
        ),
    ] {
        assert_eq!(y_of(around, &body), wanted, "{body}");
    }
}

/// Section 12.4.4: a protected variable of a function read before anything
/// assigned it is an error. It read zero, or the variable of the caller that
/// has its name.
#[test]
fn a_local_read_unassigned_is_refused() {
    let model = "package N function f input Real u; output Real w; protected Real h; \
                 algorithm BODY end f; model M Real h = 5 + 0*time; Real y = f(1 + 0*time); \
                 annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;";
    let said = |body: &str| {
        parse_model(&model.replace("BODY", body))
            .map_err(|why| why.to_string())
            .and_then(|flat| compile(&flat).map_err(|why| why.to_string()))
            .and_then(|model| model.simulate().map_err(|why| why.to_string()))
    };
    for body in [
        "w := h;",
        "if u > 5 then h := 2; end if; w := h;",
        "while h < u loop h := h + 1; end while; w := h;",
    ] {
        let refused = said(body).unwrap_err();
        assert!(refused.contains('h'), "{body}: {refused}");
    }
    // Left alone on a road that never reads it, it is no error.
    for body in [
        "if u > 5 then h := 2; end if; if u > 5 then w := h; else w := 4; end if;",
        "if u > 0 then h := 2; end if; w := 1; if u > 0 then w := h; end if;",
    ] {
        assert!(said(body).is_ok(), "{body}: {:?}", said(body).err());
    }
}

/// Section 12.4.4 again, for an output: `w := w + u` with nothing assigned
/// to `w` read the variable of the caller that has its name.
#[test]
fn an_output_read_unassigned_is_refused() {
    let model = "package N function f input Real u; output Real w; algorithm BODY end f; \
                 model M Real w = 5 + 0*time; Real y = f(1 + 0*time); \
                 annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;";
    let said = |body: &str| {
        parse_model(&model.replace("BODY", body))
            .map_err(|why| why.to_string())
            .and_then(|flat| compile(&flat).map_err(|why| why.to_string()))
            .and_then(|model| model.simulate().map_err(|why| why.to_string()))
    };
    for body in [
        "w := w + u;",
        "for i in 1:3 loop w := w + i; end for;",
        "if w > 0 then w := 1; else w := 2; end if;",
    ] {
        let refused = said(body).unwrap_err();
        assert!(refused.contains('w'), "{body}: {refused}");
    }
    for body in [
        "w := 1; w := w + u;",
        "if u > 5 then w := w + 1; else w := 2; end if;",
        "if u > 0 then w := 1; end if; if u > 0 then w := w + 1; end if;",
    ] {
        assert!(said(body).is_ok(), "{body}: {:?}", said(body).err());
    }
}

/// A record inside a record of a function body is read by its own fields,
/// where `h := n(u); w := h.k.b` read the variable of the caller.
#[test]
fn a_record_inside_a_record_is_the_bodys_own() {
    let model = "package N record E Real a; Real b; end E; record K E k; Real c; end K; \
                 function g input Real u; output E e; algorithm e.a := u; e.b := 2*u; end g; \
                 function n input Real u; output K m; algorithm m.k := g(u); m.c := 7; end n; \
                 function f input Real u; output Real w; protected K hDECL; algorithm BODY end f; \
                 model M K h(c = 1, k(a = 1, b = 5 + 0*time)); Real y = f(1 + 0*time); \
                 annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;";
    for (decl, body, want) in [
        ("", "h := n(u); w := h.k.b;", 2.0),
        ("", "h.k := g(u); w := h.k.b;", 2.0),
        ("", "h := n(u); h.k.b := 9; w := h.k.b;", 9.0),
        ("(k(b = 8))", "w := h.k.b;", 8.0),
    ] {
        let text = model.replace("DECL", decl).replace("BODY", body);
        let y = last_of(&run(&text), "y");
        assert!((y - want).abs() < 1e-9, "{decl} {body}: {y} for {want}");
    }
}

/// A record of a walked body starts at what its declarations give its
/// fields, where each read 0 unless all of them were given.
#[test]
fn a_walked_body_keeps_what_its_record_declares() {
    for (fields, local) in [
        ("Real a; Real b;", "E h(b = 8);"),
        ("Real a; Real b = 8;", "E h;"),
        ("Real a; Real b(start = 8);", "E h;"),
        ("Real a; Real c = 4; Real b = 2*c;", "E h;"),
    ] {
        let text = format!(
            "package N record E {fields} end E; \
             function f input Real u; output Real w; protected Real k; {local} \
             algorithm k := 0; while k < u loop k := k + 1; end while; w := h.b + k; end f; \
             model M Real y = f(1 + 0*time); \
             annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;"
        );
        let y = last_of(&run(&text), "y");
        assert!((y - 9.0).abs() < 1e-9, "{fields} {local}: {y}");
    }
}

/// Section 12.4.2: a function handed over is called where a variable of the
/// body is declared with its value as well, and goes to the input it is
/// named for. Both were refused.
#[test]
fn a_function_handed_over_is_called_in_a_declaration() {
    for (inside, wanted) in [
        ("protected Real q = g(x); algorithm w := q + 1;", 4.0),
        ("protected Real q = ap(g, x); algorithm w := q + 1;", 7.0),
        ("algorithm w := ap(x = x, g = s) + g(x);", 9.0),
    ] {
        let around =
            format!("{HANDED} function r input p g; input Real x; output Real w; {inside} end r;");
        assert_eq!(
            y_of(&around, "Real y = r(s, 1 + 0*time);"),
            wanted,
            "{inside}"
        );
    }
}

/// Section 12.4.4: and one of two outputs is answered by the road that was
/// taken, in a tuple equation, a tuple statement, at an event and under an
/// overloaded operator.
#[test]
fn a_tuple_takes_the_outputs_of_the_road_taken() {
    let around = "function o input Real a; output Real w; output Real z; algorithm z := a; \
                  if a > 5 then w := 1; end if; if a <= 5 then w := 2*a; end if; end o; \
                  operator record E Real p; \
                  encapsulated operator function '*' import E = N.E; input E a; input E b; \
                  output Real w; algorithm if a.p > 5 then w := 1; end if; \
                  if a.p <= 5 then w := a.p*b.p; end if; end '*'; end E;";
    for (body, wanted) in [
        ("Real b; Real y; equation (y, b) = o(2 + 0*time);", 4.0),
        ("Real b; Real y; equation (b, y) = o(6 + 0*time);", 6.0),
        ("Real b; Real y; algorithm (y, b) := o(2 + 0*time);", 4.0),
        (
            "discrete Real b; discrete Real y; equation \
             when time > 0.3 then (y, b) = o(2); end when;",
            4.0,
        ),
        ("E a(p = 2 + 0*time); E b(p = 3); Real y = a*b;", 6.0),
    ] {
        assert_eq!(y_of(around, body), wanted, "{body}");
    }
    let never = "function o input Real a; output Real w; output Real z; algorithm z := a; \
                 if a > 5 then w := 1; end if; end o;";
    let model = format!(
        "package N {never} model M Real b; Real y; equation (b, y) = o(1 + 0*time); \
         annotation(experiment(StopTime = 1, Interval = 1)); end M; end N;"
    );
    let said = compile(&parse_model(&model).unwrap())
        .and_then(|model| model.simulate())
        .unwrap_err()
        .to_string();
    assert!(said.contains("the output `w`"), "{said}");
}

/// Section 7.3: a function handed over from a package written short, `package
/// L1 = L2(c = 2)`, reads the values that one gives, and the function that
/// receives it keeps its own.
#[test]
fn a_function_handed_over_reads_the_values_of_its_package() {
    let around = format!(
        "{HANDED} package L2 constant Real c = 4; constant Real d = 2*c; \
         function v extends p; algorithm w := c*u; end v; \
         function x extends p; algorithm w := d*u; end x; \
         function to input p g; input Real u; output Real w; \
         algorithm w := 100*c + g(u); end to; end L2; \
         package L1 = L2(c = 2);"
    );
    for (body, wanted) in [
        ("Real y = ap(L1.v, 1 + 0*time);", 4.0),
        ("Real y = ap(L1.x, 1 + 0*time);", 8.0),
        (
            "package L = L2(c = 5); package K = L2(c = 3); \
             Real y = 10*ap(L.v, 1 + 0*time) + ap(K.v, 1 + 0*time);",
            106.0,
        ),
        ("function f = L1.v; Real y = ap(f, 1 + 0*time);", 4.0),
        ("Real y = L2.to(L1.v, 1 + 0*time);", 402.0),
    ] {
        assert_eq!(y_of(&around, body), wanted, "{body}");
    }
}

/// Section 7.3: the function that receives another reads the values of the
/// package it was asked through, and an imported one brings those of its own.
#[test]
fn a_function_that_receives_another_reads_its_package() {
    let around = format!(
        "{HANDED} package L2 constant Real c = 4; \
         function v extends p; algorithm w := c*u; end v; \
         function to input p g; input Real u; output Real w; \
         algorithm w := 100*c + g(u); end to; \
         function own input Real u; output Real w; algorithm w := to(v, u); end own; end L2; \
         package L1 = L2(c = 2);"
    );
    for (body, wanted) in [
        ("Real y = L1.to(L1.v, 1 + 0*time);", 202.0),
        ("Real y = L1.to(L2.v, 1 + 0*time);", 204.0),
        ("Real y = L1.own(1 + 0*time);", 202.0),
        ("Real y = L2.own(1 + 0*time);", 404.0),
    ] {
        assert_eq!(y_of(&around, body), wanted, "{body}");
    }
}

/// Section 7.3: and so do the functions it calls in turn, hands on to or
/// comes back to. They read the package behind it, 403 for 203.
#[test]
fn what_a_receiving_function_calls_reads_its_package_too() {
    let around = format!(
        "{HANDED} package L2 constant Real c = 4; \
         function v extends p; algorithm w := c*u; end v; \
         function to input p g; input Real u; output Real w; \
         algorithm w := 100*c + g(u); end to; \
         function calls input p g; input Real u; output Real w; \
         algorithm w := 100*v(u) + g(u); end calls; \
         function on input p g; input Real u; output Real w; \
         algorithm w := to(g, u) + c; end on; \
         function back input p g; input Real u; output Real w; \
         algorithm if u > 2.5 then w := c*g(u); else w := back(g, u + 1); end if; end back; \
         function gives input p g; input Real u; output Real w; \
         algorithm w := to(v, u) + g(u); end gives; \
         function holds input p g; input Real u; output Real w; \
         function two input Real u; output Real w; algorithm w := 2*u; end two; \
         algorithm w := 100*c*two(u) + g(u); end holds; end L2; \
         package L1 = L2(c = 2); package K = L2(c = 3);"
    );
    for (body, wanted) in [
        ("Real y = L1.calls(s, 1 + 0*time);", 203.0),
        ("Real y = L1.on(s, 1 + 0*time);", 205.0),
        ("Real y = L1.on(L1.v, 1 + 0*time);", 204.0),
        ("Real y = L1.on(K.v, 1 + 0*time);", 205.0),
        ("Real y = L1.back(s, 1 + 0*time);", 18.0),
        ("Real y = L1.gives(s, 1 + 0*time);", 205.0),
        ("Real y = L1.holds(s, 1 + 0*time);", 403.0),
        ("Real y = L2.on(s, 1 + 0*time);", 407.0),
    ] {
        assert_eq!(y_of(&around, body), wanted, "{body}");
    }
}

/// Section 13.2.1: a function imported from a package written short, `import
/// N.L1.v` where `package L1 = L2(c = 2)`, is the one of that package. It
/// answered with the constant of the package behind it.
#[test]
fn an_imported_function_handed_over_is_of_the_package_it_names() {
    let around = format!(
        "{HANDED} package L2 constant Real c = 4; \
         function v extends p; algorithm w := c*u; end v; end L2; \
         package L1 = L2(c = 2);"
    );
    for (body, wanted) in [
        ("import N.L1.v; Real y = ap(v, 1 + 0*time);", 4.0),
        ("import N.L2.v; Real y = ap(v, 1 + 0*time);", 8.0),
        ("import q = N.L1.v; Real y = ap(q, 1 + 0*time);", 4.0),
        ("import N.L1.*; Real y = ap(v, 1 + 0*time);", 4.0),
    ] {
        assert_eq!(y_of(&around, body), wanted, "{body}");
    }
}

/// Section 12.4.2: a function given two functions may hand both on. The
/// second was lost, as a variable nobody gave a value.
#[test]
fn two_functions_are_handed_on_together() {
    // both(q, s, 1) = 8 and both(s, q, 1) = 18.
    let body = "Real y = swapped(s, q, 1 + 0*time);";
    assert_eq!(y_of(HANDED, body), 188.0);
}

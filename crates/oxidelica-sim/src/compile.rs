//! Turning a flat model into a plan: matching equations to unknowns,
//! reducing the index, tearing the loops and laying the result out as
//! stages a run can walk.

use crate::*;

mod compile_at;
mod discrete;
mod entry;
mod events;
mod fold;
mod init;
mod modes;
mod names;
mod params;
mod plan;
mod reduce;
mod solve;
mod sort;

// Re-exported under the names the rest of the crate already uses, so
// that moving the band out of this file moves no path anywhere else.
pub use entry::{compile, compile_with_state_swap};

pub(crate) use compile_at::compile_at;
pub(crate) use events::indicators::names_time;
pub(crate) use init::newton::expression_text;
// Asked for by one test of the crate root and by nothing else, so the
// name is carried out of the module only where that test exists.
#[cfg(test)]
pub(crate) use reduce::matching::assignment_lines;
pub(crate) use reduce::matching::{partial_sensitivity, SelectionRecord};
use reduce::matching::{CarriedShapes, CarriedSolve};
pub(crate) use sort::equations::derivative_name;

/// What an `if` inside a torn block branches on.
///
/// A block whose slope is an `if` is a block whose plan is a guess
/// about which branch holds, and two quite different illnesses read
/// alike from outside. A condition built from parameters and
/// discretes alone stands still between events, so a mode-wise
/// substitution could in principle give the block a plan that
/// survives; a condition naming a continuous unknown of the block
/// itself moves under Newton within the step, and no substitution
/// helps. This prints the condition and the names it reads so that
/// the two can be counted apart before either is worked on, which is
/// what said the substitution was not worth writing: of the
/// twenty-nine models standing at the residual-is-NaN wall, fourteen
/// look like the first kind, eight are mixed, four are the second,
/// and three have no conditional in the block at all.
///
/// Behind an environment switch so that both numbers come from one
/// binary.
fn probe_mode_conditions(ordered_algs: &[String], stages: &[PlanStage]) {
    let report = |what: &str, expr: &Expr, block: &[usize]| {
        let mut found = Vec::new();
        expr.for_each(&mut |node| {
            if let Expr::If(condition, _, _) = node {
                found.push(condition.as_ref().clone());
            }
        });
        for condition in found {
            let mut refs = Vec::new();
            condition.collect_refs(&mut refs);
            refs.sort_unstable();
            refs.dedup();
            // A name of the block itself is what makes the condition
            // move under iteration; everything else stands still
            // between events, whether it is a parameter or a discrete.
            let names: Vec<&str> = block.iter().map(|&v| ordered_algs[v].as_str()).collect();
            let continuous: Vec<&&str> = refs.iter().filter(|r| names.contains(r)).collect();
            eprintln!(
                "mode-probe: {what} branches on {condition:?}; reads {refs:?}; \
                 of the block: {continuous:?}; family {}",
                if continuous.is_empty() { "A" } else { "B" }
            );
        }
    };
    for stage in stages {
        let PlanStage::Implicit {
            vars,
            inner,
            residuals,
            ..
        } = stage
        else {
            continue;
        };
        for (i, (lhs, rhs)) in residuals.iter().enumerate() {
            // The residual whole, not only its conditions. A block
            // that cannot be evaluated at its starting values is
            // named by the solver by number alone, and the number
            // says nothing about which equation was meant.
            eprintln!(
                "mode-probe: residual {i} of block {:?}: {lhs:?} = {rhs:?}",
                vars.iter()
                    .map(|&v| ordered_algs[v].as_str())
                    .collect::<Vec<_>>()
            );
            report("a residual", lhs, vars);
            report("a residual", rhs, vars);
        }
        for (var, expr) in inner {
            eprintln!(
                "mode-probe: inner {} := {expr:?}",
                ordered_algs[*var].as_str()
            );
            report("an inner assignment", expr, vars);
        }
    }
}

/// How many times the initialization halves a step whose point is
/// outside what the equations can answer before taking it anyway and
/// letting the refusal stand.
const INIT_DOMAIN_HALVINGS: usize = 30;

/// How many iterations the initialization's scaled road is given, where
/// the plain Newton had no answer, before it gives up. The lightning
/// sources it is for solve in five to seven; a Fluid giant pays about
/// fifty seconds an iteration there and has its plain residual grow
/// along the way (`SeriesPipes12`: 3.5e4 to 4.5e10 in four), so the
/// ceiling is the price such a model pays once for a road that is not
/// its own.
const INIT_SCALED_ITERATIONS: usize = 10;

/// What the scaled road's weighed residual must at least fall by at each
/// step to go on. The lightning sources fall by 0.39 or better from the
/// first step to the root; a Fluid giant falls by 0.63 and then stands.
const INIT_SCALED_FALL: f64 = 0.5;

/// Whether `OXIDELICA_NO_INIT_DOMAIN_HALVING` asks for the step whole.
/// Read by its value: `1` switches the halving off and anything else,
/// `0` included, leaves it on - a switch that `0` turns on is a pair
/// of two "on" halves (m348).
fn init_domain_halving_off() -> bool {
    std::env::var("OXIDELICA_NO_INIT_DOMAIN_HALVING").is_ok_and(|said| said == "1")
}

/// How many times a step is halved on an inner refusal that is not
/// about the domain, where a steady row was taken on the balance it
/// claimed. `IdealGases.Nitrogen` needs eleven on its first step and
/// none from the sixth on (m350), so a floor of 2^-10 refuses a step
/// that works; 2^-16 leaves room for it and still stops a crawl.
const INIT_STEADY_HALVINGS: usize = 16;

/// Whether `OXIDELICA_NO_STEADY_ON_BALANCES` keeps a steady start on
/// a computed variable as the derivative of its definition. Read by
/// its value, `1`, for the reason [`init_domain_halving_off`] gives.
fn steady_on_balances_off() -> bool {
    std::env::var("OXIDELICA_NO_STEADY_ON_BALANCES").is_ok_and(|said| said == "1")
}

/// Whether `OXIDELICA_NO_SWAPPED_ROW_SKIP` has a steady row solved on
/// its balances substituted all the same, as it was before it was
/// known that its written form is never read. Read by its value, `1`,
/// for the reason [`init_domain_halving_off`] gives.
fn swapped_row_skip_off() -> bool {
    std::env::var("OXIDELICA_NO_SWAPPED_ROW_SKIP").is_ok_and(|said| said == "1")
}

/// How far a demoted variable declared `fixed` may sit from its start
/// once the constraints have solved it, before the two are called a
/// contradiction. Weighed against the size of the value: a specific
/// enthalpy of `1e5` J/kg solved through a medium's functions lands
/// a few ulps of its own magnitude away (`WaterIF97`, 1.2e-11
/// relative), which an absolute `1e-6` called a conflict. A conflict
/// of the order of the value itself is still refused.
/// `OXIDELICA_NO_FIXED_START_RELATIVE=1` brings back the absolute
/// `1e-6`, read by its value for the reason [`init_domain_halving_off`]
/// gives.
fn fixed_start_tolerance(expected: f64) -> f64 {
    if std::env::var("OXIDELICA_NO_FIXED_START_RELATIVE").is_ok_and(|said| said == "1") {
        1e-6
    } else {
        1e-6 * (1.0 + expected.abs())
    }
}

/// Whether an initial equation reads `der(v) = 0` (either way round)
/// with `v` something other than a state: a steady start written on a
/// variable the plan computes.
fn steady_on_computed(equation: &EquationItem, states: &[String]) -> bool {
    use oxidelica_parser::ast::Expr as E;
    let on_computed = |side: &E| match side {
        E::Call(name, args) if name == "der" && args.len() == 1 => {
            matches!(&args[0], E::Ref(v) if !states.iter().any(|state| state == v))
        }
        _ => false,
    };
    let zero = |side: &E| matches!(side, E::Number(value) if *value == 0.0);
    (on_computed(&equation.lhs) && zero(&equation.rhs))
        || (zero(&equation.lhs) && on_computed(&equation.rhs))
}

/// How many times a constraint may be differentiated before the model
/// is called singular rather than merely of high index.
///
/// A guard against a reduction that gets nowhere, not against a deep
/// one: every accepted step adds an equation and matches more of
/// them, so a system that is making progress is not in a loop. The
/// resonance circuits go from 173 matched to 252 over sixteen steps,
/// gaining ground each time, and were called singular for running out
/// of turns rather than for standing still. A model of genuinely high
/// index needs as many reductions as it has index, and nothing says
/// that is a small number.
const MAX_INDEX_REDUCTIONS: usize = 256;

/// How many members of a structurally singular subset one reduction
/// may try differentiating before it refuses.
///
/// A failed attempt differentiates an equation and throws the result
/// away, so the phase has a size of its own and needs a ceiling of its
/// own. The subsets run to hundreds of equations in the multibody
/// loops: `PlanarFourbar` found its member only at the seventy-ninth
/// try of 555 and then ground on for minutes and gigabytes, while the
/// models this search brought to a run found theirs at the 4th, 6th
/// and 27th.
const MAX_SINGULAR_ATTEMPTS: usize = 32;

/// How large a differentiated constraint may grow before index
/// reduction gives up on it.
///
/// A refusal that names the model is worth a great deal more than a
/// process killed for its memory. Lifting one condition of the
/// grounding fixpoint made some model of the standard library copy
/// its constraint from reduction to reduction until the corpus ran
/// out of memory at every thread count, and because the death was the
/// operating system's rather than the compiler's, nothing said which
/// model it was. A ceiling on the size turns that into a sentence.
///
/// The number is set well above what a healthy model reaches: the
/// largest constraint measured over the library is some thousands of
/// nodes, and a copying chain passes a million within a handful of
/// reductions.
const MAX_CONSTRAINT_NODES: usize = 2_000_000;

/// The ceiling in force, which `OXIDELICA_MAX_CONSTRAINT_NODES` may
/// lower.
///
/// A guard whose threshold no test can reach is a guard nobody has
/// seen work. The models that pass this ceiling honestly are the ones
/// that eat a machine's memory getting there, which is precisely what
/// cannot be written into a test; lowering the number lets a model of
/// a dozen lines stand where they stand.
fn max_constraint_nodes() -> usize {
    if let Some(lowered) = lowered_ceiling() {
        return lowered;
    }
    std::env::var("OXIDELICA_MAX_CONSTRAINT_NODES")
        .ok()
        .and_then(|written| written.parse().ok())
        .unwrap_or(MAX_CONSTRAINT_NODES)
}

/// Whether a name only a `when` assigns, which is no unknown of the
/// reduction, has its derivative supplied as zero rather than refused.
/// Between events such a name does not move, and at an event the
/// discrete layer is worked out again, so the zero is true wherever the
/// continuous system reads it. No state is demoted on it: the name was
/// never a candidate. `OXIDELICA_NO_WHEN_STILL` gives the old refusal
/// back, and `refuse_when_still_here` does so for one thread.
fn when_still_open() -> bool {
    !(crate::walk::switch_set("OXIDELICA_NO_WHEN_STILL") || NO_WHEN_STILL_HERE.with(|c| c.get()))
}

thread_local! {
    static NO_WHEN_STILL_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Refuse, on this thread alone, a derivative of what only a `when`
/// assigns, as before the zero was supplied. Undone by dropping the
/// guard; the environment would reach every test compiling beside it.
///
/// Public because the integration tests live outside the crate and see
/// nothing else, and hidden from the documentation because that is the
/// only reason it is public.
#[doc(hidden)]
pub fn refuse_when_still_here() -> WhenStillGuard {
    NO_WHEN_STILL_HERE.with(|c| c.set(true));
    WhenStillGuard(())
}

/// Puts the supplied zero back.
#[doc(hidden)]
pub struct WhenStillGuard(());

impl Drop for WhenStillGuard {
    fn drop(&mut self) {
        NO_WHEN_STILL_HERE.with(|c| c.set(false));
    }
}

/// The ceiling lowered for this thread alone.
///
/// A test that lowers it through the environment lowers it for every
/// test compiling beside it, because the environment belongs to the
/// binary and the tests share one. A mutex around the setting does not
/// help: the readers are the other tests, which hold no lock and are
/// entitled to the real ceiling. This was a genuine race - it went
/// unseen only because the model it struck took two minutes to reach
/// the read, and it surfaced the moment that model got faster.
pub(crate) fn lowered_ceiling() -> Option<usize> {
    CEILING_HERE.with(|c| c.get())
}

thread_local! {
    static CEILING_HERE: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
}

/// Lower the constraint ceiling for this thread, for a test that means
/// to see the guard fire. Undone by dropping the returned guard.
///
/// Public and hidden for the same reason as the guard above: the tests
/// that call it are outside the crate.
#[doc(hidden)]
pub fn lower_the_ceiling_here(nodes: usize) -> CeilingGuard {
    CEILING_HERE.with(|c| c.set(Some(nodes)));
    CeilingGuard(())
}

/// Puts the constraint ceiling back where it was.
#[doc(hidden)]
pub struct CeilingGuard(());

impl Drop for CeilingGuard {
    fn drop(&mut self) {
        CEILING_HERE.with(|c| c.set(None));
    }
}

thread_local! {
    /// The shapes worked out by one walk, kept for the walks a retreat
    /// starts again. Every walk begins from the same equations, so an
    /// index below the count they began with (the first field) names
    /// the same equation in each - unless a walk put a hidden
    /// constraint in its place, and the indices it replaced (the last
    /// field, cleared as each walk begins) are neither kept nor read.
    static CARRIED_SHAPES: std::cell::RefCell<CarriedShapes> =
        std::cell::RefCell::new((0, HashMap::new(), Vec::new()));
    /// What an equation solves for, by equation and name, kept for the
    /// walks a retreat starts again on the same terms as the shapes
    /// above: only below their count and never for a replaced index.
    static CARRIED_SOLVED: std::cell::RefCell<HashMap<(usize, String), CarriedSolve>> =
        std::cell::RefCell::new(HashMap::new());
    /// The victims refused to the walk, by the reduction that took them.
    static REFUSED_VICTIMS: std::cell::RefCell<Vec<(usize, String)>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// Set by a reduction that found only anchored states and an
    /// earlier free victim on its reach: where the walk should retreat.
    static RETREAT_TO: std::cell::Cell<Option<(usize, String)>> =
        const { std::cell::Cell::new(None) };
    /// The names only a `when` assigns, for the supply of a reduction
    /// to answer their derivative with zero between events.
    pub(crate) static WHEN_STILL: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

thread_local! {
    /// Every name a reduction of the present model has settled a
    /// definition for, so that a later reduction can tell a definition
    /// the structure lost from one it never had.
    static EVER_GROUNDED: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    /// The names whose zero at the start is no start anybody wrote,
    /// kept beside the numbers `values_at_this_point` gives for the one
    /// reader that has to tell the two apart: a divisor that reads zero
    /// at the start is a reason to refuse a definition only where the
    /// zero was written.
    static UNWRITTEN: std::cell::RefCell<std::collections::HashSet<String>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
    /// The `stateSelect` each variable of the present model says, by
    /// the position of its literal: never 1, avoid 2, default 3,
    /// prefer 4, always 5. Absent is default.
    static STATE_SELECT: std::cell::RefCell<HashMap<String, f64>> =
        std::cell::RefCell::new(HashMap::new());
}

impl CompiledModel {
    /// How many evaluations one Jacobian costs: the number of column
    /// groups, which for a banded structure is far below the number of
    /// states. Reported by the CLI, and what the colouring is for.
    pub fn jacobian_cost(&self) -> usize {
        self.jacobian_groups.len()
    }

    /// Human-readable summary of the algebraic evaluation plan:
    /// one line per stage (explicit assignment or implicit block).
    pub fn plan_summary(&self) -> Vec<String> {
        self.stages
            .iter()
            .map(|stage| match stage {
                AlgStage::Explicit { var, .. } => {
                    format!("explicit: {}", self.algebraics[*var])
                }
                AlgStage::Implicit { vars, torn, .. } => {
                    let names: Vec<&str> =
                        vars.iter().map(|&i| self.algebraics[i].as_str()).collect();
                    format!(
                        "implicit block of {} (iterating on {}): {}",
                        vars.len(),
                        torn.len(),
                        names.join(", ")
                    )
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod implied_row_tests {
    // This module asserts about two bands at once, so it stays behind and
    // reads each half where it now lives.
    use crate::compile::reduce::matching::implied_row_said;
    use crate::compile::reduce::once::row_follows_from_aliases;
    use crate::*;
    use oxidelica_parser::BinOp;

    /// The rule is on unless the switch says `0`; `=0` is the one
    /// spelling that must not read as on, and `=1`, which the opt-in
    /// era wrote, keeps meaning on.
    #[test]
    fn the_implied_row_is_on_unless_the_switch_says_zero() {
        assert!(implied_row_said(None));
        assert!(implied_row_said(Some("1")));
        assert!(implied_row_said(Some("")));
        assert!(!implied_row_said(Some("0")));
    }

    fn r(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    fn sub(a: &str, b: &str) -> Expr {
        Expr::Bin(
            BinOp::Sub,
            std::sync::Arc::new(r(a)),
            std::sync::Arc::new(r(b)),
        )
    }

    /// The transformer's fourth copy: an earlier reduction left
    /// `w2 - w1 = 0`, the component wrote `w2 = der(g2)`, and the alias
    /// differentiated again gives `der(g2) - w1`. That row is already in
    /// the system and must not be taken for a new one. A row that joins
    /// two classes the equalities keep apart, or a row of another shape,
    /// is not claimed to follow.
    #[test]
    fn a_row_the_equalities_already_give_is_recognised_and_nothing_else_is() {
        let system = vec![
            (sub("w2", "w1"), Expr::Number(0.0)),
            (r("w2"), r("der(g2)")),
            (r("w3"), r("der(g3)")),
            (
                r("v"),
                Expr::Bin(
                    BinOp::Mul,
                    std::sync::Arc::new(r("w1")),
                    std::sync::Arc::new(r("L")),
                ),
            ),
        ];
        assert!(row_follows_from_aliases(&sub("der(g2)", "w1"), &system));
        assert!(row_follows_from_aliases(&sub("w1", "der(g2)"), &system));
        assert!(!row_follows_from_aliases(&sub("der(g3)", "w1"), &system));
        assert!(!row_follows_from_aliases(&sub("v", "w1"), &system));
        let product = Expr::Bin(
            BinOp::Mul,
            std::sync::Arc::new(r("w1")),
            std::sync::Arc::new(r("w2")),
        );
        assert!(!row_follows_from_aliases(&product, &system));
    }

    /// The ladder `PointGravityWithPointMasses2` climbed under the
    /// switch: the order is read from a minted name and from a written
    /// call alike, and from deep inside a row, not only from its top.
    #[test]
    fn the_order_of_a_derivative_is_read_from_names_and_calls() {
        use crate::compile::reduce::matching::highest_derivative_order as order;
        assert_eq!(order(&r("x")), 0);
        assert_eq!(order(&r("der(der(x))")), 2);
        let call = |e: Expr| Expr::Call("der".to_string(), vec![e]);
        assert_eq!(order(&call(r("der(der(x))"))), 3);
        let rung = sub("der(der(a))", "der(der(der(der(r))))");
        assert_eq!(order(&rung), 4);
        let deep = Expr::Bin(
            BinOp::Mul,
            std::sync::Arc::new(r("mu")),
            std::sync::Arc::new(call(call(Expr::Neg(std::sync::Arc::new(r("y")))))),
        );
        assert_eq!(order(&deep), 2);
    }
}

#[cfg(test)]
mod attempt_order_tests {
    // This module asserts about two bands at once, so it stays behind and
    // reads the half that moved where it now lives.
    use super::MAX_SINGULAR_ATTEMPTS;
    use crate::compile::reduce::matching::attempt_order;

    /// Forty aliases walked before the one member that is not an alias:
    /// in the order of the indices it falls past the ceiling and is
    /// never tried, which is how the planar loops were refused with the
    /// answer in their own subset. Tried after the rest, the aliases
    /// leave it the second place.
    #[test]
    fn an_alias_does_not_crowd_the_answer_past_the_ceiling() {
        let n = 42;
        let visited = vec![true; n];
        let matched_eq: Vec<Option<usize>> = (0..n).map(Some).collect();
        let answer = n - 1;
        let order = attempt_order(0, &visited, &matched_eq, |e| e != answer);
        assert_eq!(order.len(), MAX_SINGULAR_ATTEMPTS);
        assert_eq!(order[0], 0, "the equation stumbled on stays first");
        assert_eq!(order[1], answer);
    }
}

/// Whether an expression calls a function anywhere inside it, which is
/// what the arithmetic chain of silent starts declines to read through.
fn calls_anything(expr: &Expr) -> bool {
    let mut found = false;
    expr.for_each(&mut |node| {
        if matches!(node, Expr::Call(..)) {
            found = true;
        }
    });
    found
}

#[cfg(test)]
thread_local! {
    /// How many names the initialisation worked a derivative out for.
    static INIT_DERIVATIVES_WORKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod init_derivative_tests {
    use super::INIT_DERIVATIVES_WORKED;
    use oxidelica_parser::parse_model;

    fn worked(source: &str) -> usize {
        INIT_DERIVATIVES_WORKED.with(|c| c.set(0));
        let model = parse_model(source).unwrap();
        crate::compile(&model).unwrap();
        INIT_DERIVATIVES_WORKED.with(std::cell::Cell::get)
    }

    /// Only a name some initial equation writes `der` of is
    /// differentiated for the start: the table is read nowhere else,
    /// and working out every name the plan computes cost One2
    /// eighteen gigabytes for derivatives nothing asked.
    #[test]
    fn the_start_differentiates_only_the_names_it_is_asked_about() {
        let unasked = "model U Real x; Real y; Real z; \
            initial equation x = 1; equation der(x) = -x; y = sin(x); z = y * y; end U;";
        assert_eq!(worked(unasked), 0);
        let asked = "model A Real x(start = 1); Real y; \
            initial equation der(y) = 0; equation der(x) = 1 - x; y = x * x; end A;";
        assert_eq!(worked(asked), 1);
    }
}

#[cfg(test)]
mod guard_tests {
    use super::{
        lower_the_ceiling_here, lowered_ceiling, refuse_when_still_here, NO_WHEN_STILL_HERE,
    };

    /// A guard exists so that what it changed is changed back, and
    /// nothing asked whether it was: the `Drop` of either guard here
    /// could be deleted whole and the suite would stay green. What
    /// leaks when an undo is missing is a thread-local that the other
    /// tests of this binary read, so the price is paid by whichever
    /// test compiles next rather than by the one that opened the
    /// guard - which is the shape of fault the ceiling guard was
    /// written to stop, and the reason it exists at all.
    ///
    /// The state is read here rather than through a model that the
    /// lowered ceiling refuses. A refusal says the ceiling came down;
    /// it does not say the real one came back, and that is the half
    /// that was untested.
    #[test]
    fn a_dropped_ceiling_guard_gives_the_real_ceiling_back() {
        assert_eq!(lowered_ceiling(), None, "nothing is lowered to begin with");
        {
            let _guard = lower_the_ceiling_here(3);
            assert_eq!(lowered_ceiling(), Some(3), "the guard lowers the ceiling");
        }
        assert_eq!(
            lowered_ceiling(),
            None,
            "dropping it gives the real one back"
        );
    }

    /// The same for the refusal of a derivative of what only a `when`
    /// assigns. The flag is read directly and not through
    /// `when_still_open`, which also reads an environment switch: what
    /// is under test is this guard's own undo, not the switch beside
    /// it.
    #[test]
    fn a_dropped_when_still_guard_supplies_the_zero_again() {
        let refusing = || NO_WHEN_STILL_HERE.with(std::cell::Cell::get);
        assert!(!refusing(), "the old refusal is not in force to begin with");
        {
            let _guard = refuse_when_still_here();
            assert!(refusing(), "the guard gives the old refusal back");
        }
        assert!(!refusing(), "dropping it supplies the zero again");
    }
}

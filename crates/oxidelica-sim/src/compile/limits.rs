//! What a compile is allowed to do before it refuses, and the
//! switches that take one of these answers back out of a
//! measurement: the ceilings on index reduction, on the attempts
//! against a singular set and on the nodes a constraint may grow to,
//! what the initialisation halves and damps by, the tolerance a
//! fixed start is held to, and the two guards a test lowers a
//! ceiling or brings an old refusal back with.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! fourteen names. Every ceiling keeps its number and every switch
//! its spelling, which is what makes this a move and not a change.

use crate::*;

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
pub(in crate::compile) fn probe_mode_conditions(ordered_algs: &[String], stages: &[PlanStage]) {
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
pub(in crate::compile) const INIT_DOMAIN_HALVINGS: usize = 30;

/// How many iterations the initialization's scaled road is given, where
/// the plain Newton had no answer, before it gives up. The lightning
/// sources it is for solve in five to seven; a Fluid giant pays about
/// fifty seconds an iteration there and has its plain residual grow
/// along the way (`SeriesPipes12`: 3.5e4 to 4.5e10 in four), so the
/// ceiling is the price such a model pays once for a road that is not
/// its own.
pub(in crate::compile) const INIT_SCALED_ITERATIONS: usize = 10;

/// What the scaled road's weighed residual must at least fall by at each
/// step to go on. The lightning sources fall by 0.39 or better from the
/// first step to the root; a Fluid giant falls by 0.63 and then stands.
pub(in crate::compile) const INIT_SCALED_FALL: f64 = 0.5;

/// What the plain road of the initialization says when its iterations
/// ran out, kept in one place because the last road asks for it.
pub(in crate::compile) const INIT_STOOD_STILL: &str =
    "initialization did not converge in 50 Newton iterations";

/// How much closer the implicit blocks are solved on the last road of
/// the initialization: a pressure of 1e7 Pa to 1e-7 Pa rather than 1e-3,
/// which is still some fifty roundings of the pressure itself.
pub(in crate::compile) const INIT_TIGHT_BLOCKS: f64 = 1e-4;

/// Whether `OXIDELICA_NO_INIT_DOMAIN_HALVING` asks for the step whole.
/// Read by its value: `1` switches the halving off and anything else,
/// `0` included, leaves it on - a switch that `0` turns on is a pair
/// of two "on" halves (m348).
pub(in crate::compile) fn init_domain_halving_off() -> bool {
    std::env::var("OXIDELICA_NO_INIT_DOMAIN_HALVING").is_ok_and(|said| said == "1")
}

/// How many times a step is halved on an inner refusal that is not
/// about the domain, where a steady row was taken on the balance it
/// claimed. `IdealGases.Nitrogen` needs eleven on its first step and
/// none from the sixth on (m350), so a floor of 2^-10 refuses a step
/// that works; 2^-16 leaves room for it and still stops a crawl.
pub(in crate::compile) const INIT_STEADY_HALVINGS: usize = 16;

/// Whether `OXIDELICA_NO_STEADY_ON_BALANCES` keeps a steady start on
/// a computed variable as the derivative of its definition. Read by
/// its value, `1`, for the reason [`init_domain_halving_off`] gives.
pub(in crate::compile) fn steady_on_balances_off() -> bool {
    std::env::var("OXIDELICA_NO_STEADY_ON_BALANCES").is_ok_and(|said| said == "1")
}

/// Whether `OXIDELICA_NO_SWAPPED_ROW_SKIP` has a steady row solved on
/// its balances substituted all the same, as it was before it was
/// known that its written form is never read. Read by its value, `1`,
/// for the reason [`init_domain_halving_off`] gives.
pub(in crate::compile) fn swapped_row_skip_off() -> bool {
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
pub(in crate::compile) fn fixed_start_tolerance(expected: f64) -> f64 {
    if std::env::var("OXIDELICA_NO_FIXED_START_RELATIVE").is_ok_and(|said| said == "1") {
        1e-6
    } else {
        1e-6 * (1.0 + expected.abs())
    }
}

/// Whether an initial equation reads `der(v) = 0` (either way round)
/// with `v` something other than a state: a steady start written on a
/// variable the plan computes.
pub(in crate::compile) fn steady_on_computed(equation: &EquationItem, states: &[String]) -> bool {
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
pub(in crate::compile) const MAX_INDEX_REDUCTIONS: usize = 256;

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
pub(in crate::compile) const MAX_SINGULAR_ATTEMPTS: usize = 32;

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
pub(in crate::compile) fn max_constraint_nodes() -> usize {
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
pub(in crate::compile) fn when_still_open() -> bool {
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

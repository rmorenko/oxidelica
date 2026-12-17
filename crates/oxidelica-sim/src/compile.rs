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
mod plan;
mod reduce;
mod solve;
mod sort;

// Re-exported under the names the rest of the crate already uses, so
// that moving the band out of this file moves no path anywhere else.
pub use entry::{compile, compile_with_state_swap};

pub(crate) use compile_at::compile_at;
pub(crate) use events::indicators::names_time;
use fold::zeros::all_are_parameters;
pub(crate) use init::newton::expression_text;
use init::newton::{
    parameter_conditions_open, redundant_init_off, surplus_init_open, NewtonAnswer,
};
use names::{names_as_written, names_once, reached_by, NameIndex};
use plan::derivatives::at_the_start;
pub(crate) use plan::derivatives::{states_behind_algebraics, substitute_derivatives_with, Worked};
// Asked for by one test of the crate root and by nothing else, so the
// name is carried out of the module only where that test exists.
#[cfg(test)]
pub(crate) use reduce::matching::assignment_lines;
use reduce::matching::{
    pair_lost_enabled, pair_written_coarse_enabled, reach_enabled, try_match, CarriedShapes,
    CarriedSolve,
};
pub(crate) use reduce::matching::{partial_sensitivity, SelectionRecord};
use solve::closed_form::without_row;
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

/// Work out the value of every parameter and constant.
///
/// One may be written in terms of another, in any order, so they are
/// evaluated in passes: each pass settles whatever it can, and a pass
/// that settles nothing means what is left refers to itself or to
/// something that is not there.
/// The two boundary equations of every `spatialDistribution`.
///
/// Which end is the inflow depends on the direction, and so does which
/// end reads the profile: going forward, ξ = 0 is where the quantity
/// enters and ξ = 1 is where what entered a unit of `x` ago comes out.
/// Going backward the two swap over, which is why both readings are
/// kept and the condition picks between them.
fn with_transport_equations(model: &Model) -> Model {
    let mut out = model.clone();
    for (index, transport) in model.transports.iter().enumerate() {
        let pick = |forward: Expr, backward: Expr| {
            Expr::If(
                std::sync::Arc::new(transport.positive.clone()),
                std::sync::Arc::new(forward),
                std::sync::Arc::new(backward),
            )
        };
        let read = |name: String| Expr::Ref(name);
        out.equations.push(EquationItem {
            lhs: Expr::Ref(transport.out0.clone()),
            rhs: pick(
                transport.in0.clone(),
                read(format!("$carried_at_zero{index}")),
            ),
            origin: String::new(),
        });
        out.equations.push(EquationItem {
            lhs: Expr::Ref(transport.out1.clone()),
            rhs: pick(
                read(format!("$carried_at_one{index}")),
                transport.in1.clone(),
            ),
            origin: String::new(),
        });
    }
    out
}

/// The element of a written-out bound that a flat name is held to:
/// `x[2]` takes the second. A name with no subscript, with more than
/// one, or with a subscript that does not choose an element of what
/// was written, is answered with nothing rather than with a guess.
fn element_of<'a>(name: &str, items: &'a [Expr]) -> Option<&'a Expr> {
    let inside = name.strip_suffix(']')?.rsplit_once('[')?.1;
    let which: usize = inside.parse().ok()?;
    items.get(which.checked_sub(1)?)
}

/// Whether a bound is written over a whole array rather than over the
/// one value it is attached to.
fn names_an_array_maker(expr: &Expr) -> bool {
    match expr {
        Expr::Call(name, _) => matches!(name.as_str(), "zeros" | "ones" | "fill"),
        _ => false,
    }
}

/// The names a check reads that the run holds a value for, each once,
/// in the order written. Asked with `existing_slot`, so reading about a
/// name never gives it a place.
fn names_read(table: &SlotTable, condition: &Expr) -> Vec<(String, Slot)> {
    let mut names = Vec::new();
    condition.collect_refs(&mut names);
    let mut out: Vec<(String, Slot)> = Vec::new();
    for name in names {
        if out.iter().any(|(had, _)| had == name) {
            continue;
        }
        if let Some(slot) = table.existing_slot(name) {
            out.push((name.to_string(), slot));
        }
    }
    out
}

/// The `min` and `max` attributes, as the assertions Modelica says they
/// are. A bound that is settled before the run is already refused by the
/// checker; these are for the values that only a run produces - a level
/// that drains past empty, a temperature that goes below absolute zero.
fn bound_asserts(model: &Model) -> Vec<(Expr, String)> {
    let mut out = Vec::new();
    for component in &model.components {
        for (bound, op, side) in [
            (&component.min, RelOp::Ge, "below its min of"),
            (&component.max, RelOp::Le, "above its max of"),
        ] {
            let Some(limit) = bound else { continue };
            // A bound written over a whole array - `Ron[m](min =
            // zeros(m))` - is one the flattener leaves standing,
            // since it does not come to a single value. Each element
            // of the array is its own component here, and comparing
            // one of them against the whole array is neither the
            // assertion Modelica means nor something the run can
            // evaluate: the call would reach the code generator as a
            // function nothing knows.
            if names_an_array_maker(limit) {
                continue;
            }
            // A bound written out - `x[3](min = {1, 1, 1})` - is
            // attached to the array as a whole, and each element of
            // that array is its own component here, named `x[2]` as
            // the flat model names it. The bound this element is held
            // to is the matching element of what was written, so the
            // subscript on the name chooses it. Anything else - a
            // matrix, a name whose subscript does not choose - has no
            // one value to compare against, and a comparison against
            // the whole array is not the assertion Modelica means.
            let limit = match limit {
                Expr::Array(items) => match element_of(&component.name, items) {
                    Some(one) => one,
                    None => continue,
                },
                one => one,
            };
            out.push((
                Expr::Rel(
                    op,
                    std::sync::Arc::new(Expr::Ref(component.name.clone())),
                    std::sync::Arc::new(limit.clone()),
                ),
                format!("`{}` went {side} {}", component.name, describe(limit)),
            ));
        }
    }
    out
}

/// A bound as it was written, for the message of the assertion above.
fn describe(expr: &Expr) -> String {
    match expr {
        Expr::Number(value) => format!("{value}"),
        Expr::Neg(inner) => format!("-{}", describe(inner)),
        Expr::Ref(name) => name.clone(),
        _ => "its limit".to_string(),
    }
}

/// Every divisor an expression divides by, as written and compiled,
/// so that a value which comes out not a number can be traced to the
/// quotient that made it rather than left at the name it was stored
/// under.
fn divisors_of(expr: &Expr, table: &SlotTable) -> Vec<(String, Code)> {
    let mut found: Vec<&Expr> = Vec::new();
    expr.for_each(&mut |e| {
        if let Expr::Bin(oxidelica_parser::BinOp::Div, _, divisor) = e {
            found.push(divisor);
        }
    });
    found
        .into_iter()
        .filter_map(|d| table.compile(d).ok().map(|code| (d.describe(), code)))
        .collect()
}

/// What the parameters came to, the initial equations claimed for
/// them, and the ordinary equations that turned out to define one.
type Parameters = (HashMap<String, f64>, Vec<usize>, Vec<usize>, Vec<String>);

fn evaluate_parameters(
    model: &Model,
    programs: &HashMap<String, ClassDef>,
) -> Result<Parameters, SimError> {
    let mut params: HashMap<String, f64> = HashMap::new();
    // What the first round could not settle, kept until the rounds
    // that might settle it have run.
    let mut stuck_on: Option<String> = None;
    let mut pending: Vec<(&str, &Expr)> = Vec::new();
    // The components whose `fixed` was written as an expression, held
    // until the parameters it names have values.
    let mut deferred: Vec<&oxidelica_parser::Component> = Vec::new();
    // The parameters the initialisation settles rather than the
    // declaration, and the initial equations claimed for them.
    let mut unknowns: Vec<&oxidelica_parser::Component> = Vec::new();
    let mut claimed: Vec<usize> = Vec::new();
    // The ordinary equations that turned out to define a parameter.
    let mut defined: Vec<usize> = Vec::new();
    for c in &model.components {
        if matches!(
            c.variability,
            Variability::Parameter | Variability::Constant
        ) {
            // `fixed = false` says the declaration is not where the
            // value comes from - unless it wrote one anyway, and then
            // the declaration wins and the language only asks for a
            // warning. A constant is settled by its declaration
            // whatever it says about `fixed`, since the language does
            // not let a constant be an unknown of anything.
            let asks_the_initialization = c.variability == Variability::Parameter
                && c.fixed == Some(false)
                && c.binding.is_none();
            if asks_the_initialization {
                unknowns.push(c);
                continue;
            }
            // A flag written as an expression - `Av(fixed = CvData ==
            // CvTypes.Av)` - is not known yet, because the names in it
            // are parameters this very round settles. Which side of
            // the question it falls on decides whether the parameter
            // is an unknown of the initialisation or wants a value
            // here, so it is put aside and asked once there is
            // something to ask with.
            if c.variability == Variability::Parameter
                && c.fixed.is_none()
                && c.fixed_expr.is_some()
                && c.binding.is_none()
            {
                deferred.push(c);
                continue;
            }
            match c.binding.as_ref().or(c.start.as_ref()) {
                Some(expr) => pending.push((&c.name, expr)),
                None => return err(format!("parameter {} has no value", c.name)),
            }
        }
    }
    loop {
        let before = pending.len();
        // What the evaluator said about each parameter it could not
        // work out, the last time it was asked. A call that "nothing
        // works out" names the call and not the reason, and the reason
        // is the whole of the question: a body walked to a field read
        // under the wrong spelling and a body walked to a function the
        // run does not know both came out as the same sentence.
        let mut said: Vec<String> = Vec::new();
        pending.retain(
            |(name, expr)| match eval(expr, &at_the_start(&params, programs)) {
                Ok(v) => {
                    params.insert((*name).to_string(), v);
                    false
                }
                Err(why) => {
                    said.push(format!("{name}: {}", why.0));
                    true
                }
            },
        );
        if pending.is_empty() {
            break;
        }
        if pending.len() == before {
            // Which name is missing is the whole of the question, and
            // the list of what could not be worked out does not answer
            // it: every one of them is stuck on the same handful of
            // names, and reading the handful out of the expressions is
            // what a person would otherwise do by eye. A name nothing
            // declares is the usual cause, and a genuine cycle shows
            // up as a name that is pending rather than missing.
            let stuck: std::collections::BTreeSet<&str> =
                pending.iter().map(|(name, _)| *name).collect();
            let mut wanted: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            for (_, value) in &pending {
                value.for_each(&mut |part| {
                    if let Expr::Ref(name) = part {
                        if !params.contains_key(name.as_str()) {
                            wanted.insert(name.clone());
                        }
                    }
                });
            }
            let undeclared: Vec<&String> = wanted
                .iter()
                .filter(|name| !stuck.contains(name.as_str()))
                .collect();
            let names: Vec<String> = pending
                .iter()
                .map(|(name, value)| format!("{name} = {}", value.describe()))
                .collect();
            // A call nothing worked out is the other usual cause, and
            // it names no free variable at all: a parameter written as
            // a function of literals waits on nobody, so calling that
            // a cycle names a shape the model does not have. What it
            // waits on is the call, so the call is what is said.
            let mut standing: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            for (_, value) in &pending {
                value.for_each(&mut |part| {
                    if let Expr::Call(called, _) = part {
                        standing.insert(called.clone());
                    }
                });
            }
            let listed = |names: Vec<String>| names.join(", ");
            let because = match (undeclared.is_empty(), standing.is_empty()) {
                (false, _) => format!(
                    "nothing gives a value to {}",
                    listed(undeclared.iter().map(|name| format!("`{name}`")).collect())
                ),
                (true, false) => format!(
                    "nothing works out {} (the evaluator said: {})",
                    listed(
                        standing
                            .iter()
                            .map(|called| format!("`{called}`"))
                            .collect()
                    ),
                    said.first().map_or("nothing", String::as_str)
                ),
                (true, true) => "they wait on each other".to_string(),
            };
            // The two queues below - what the initialisation claims,
            // and what keeps its start - may be exactly what these are
            // waiting on: a parameter written on `p_ambient` waits for
            // a name the initialisation settles, and refusing here
            // kills the model before the round that would answer it
            // has begun. So the refusal is remembered and asked again
            // at the end, when there is nothing left to try.
            stuck_on = Some(format!(
                "cannot evaluate parameters [{}]: {because}",
                names.join(", ")
            ));
            break;
        }
    }

    // Now the flags written as expressions can be asked. A flag that
    // comes to false says the initialisation settles the parameter; a
    // flag that comes to true says the declaration does, and then the
    // start is where the value is. A flag that comes to nothing is
    // refused by name rather than guessed at: reading it as either
    // truth gives a wrong answer where a refusal is owed, and the two
    // wrong answers are a parameter solved for twice and a parameter
    // solved for never.
    for c in deferred {
        let flag = c.fixed_expr.as_ref().expect("a deferred flag was written");
        let context = at_the_start(&params, programs);
        let settled = match eval(flag, &context) {
            Ok(value) => value != 0.0,
            Err(_) => {
                return err(format!(
                    "parameter {} says `fixed = {}`, and that is not something \
                     the parameters settle",
                    c.name,
                    flag.describe()
                ))
            }
        };
        if settled {
            match c.start.as_ref() {
                Some(expr) => pending.push((&c.name, expr)),
                None => return err(format!("parameter {} has no value", c.name)),
            }
        } else {
            unknowns.push(c);
        }
    }
    // A start taken this way is usually a literal, but may stand on
    // another parameter, so it is settled by the same rounds.
    loop {
        let before = pending.len();
        pending.retain(
            |(name, expr)| match eval(expr, &at_the_start(&params, programs)) {
                Ok(v) => {
                    params.insert((*name).to_string(), v);
                    false
                }
                Err(_) => true,
            },
        );
        if pending.is_empty() || pending.len() == before {
            break;
        }
    }

    // What the initialisation settles. An equation is claimable where
    // it names the parameter on one side and the other side comes to a
    // number with what is settled so far - so `p = 7` is taken and
    // `x = p` is left to the state it is really about, whichever order
    // they were written in. Settling one may let another go, so they
    // are asked in rounds.
    loop {
        let mut progress = false;
        unknowns.retain(|c| {
            let taken = model
                .initial_equations
                .iter()
                .enumerate()
                .filter(|(at, _)| !claimed.contains(at))
                .find_map(|(at, equation)| {
                    let value = match (&equation.lhs, &equation.rhs) {
                        (Expr::Ref(named), value) | (value, Expr::Ref(named))
                            if *named == c.name =>
                        {
                            value
                        }
                        _ => return None,
                    };
                    let context = at_the_start(&params, programs);
                    eval(value, &context).ok().map(|number| (at, number))
                });
            match taken {
                Some((at, number)) => {
                    claimed.push(at);
                    params.insert(c.name.clone(), number);
                    progress = true;
                    false
                }
                None => true,
            }
        });
        // And what an ordinary equation settles. A filter writes
        // `r[1] = -(2.5*cr[1])` among its equations, with `cr` left to
        // the initialisation and `r` to that line - so a parameter
        // whose declaration gives it no value can still be defined,
        // and by an equation that is not an initial one. The shape
        // asked for is the same: the parameter alone on a side, and
        // the other side a number with what is settled so far, which
        // is what keeps a state out of it. The equation has done its
        // work here and is dropped from the continuous set below,
        // where the parameter is not an unknown and counting the line
        // would leave one equation too many.
        unknowns.retain(|c| {
            let taken = model
                .equations
                .iter()
                .enumerate()
                .filter(|(at, _)| !defined.contains(at))
                .find_map(|(at, equation)| {
                    let value = match (&equation.lhs, &equation.rhs) {
                        (Expr::Ref(named), value) | (value, Expr::Ref(named))
                            if *named == c.name =>
                        {
                            value
                        }
                        _ => return None,
                    };
                    // An initial equation holds at t = 0 and evaluating
                    // it there is honest. An ordinary one holds
                    // throughout, so a side that names `time` has no
                    // one number to give: read at zero, `r = 2*time`
                    // would make `r` nothing but zero and take the
                    // line out of the continuous set, which is a wrong
                    // answer where the refusal that names `r` is owed.
                    if names_time(value) {
                        return None;
                    }
                    let context = at_the_start(&params, programs);
                    eval(value, &context).ok().map(|number| (at, number))
                });
            match taken {
                Some((at, number)) => {
                    defined.push(at);
                    params.insert(c.name.clone(), number);
                    progress = true;
                    false
                }
                None => true,
            }
        });
        if unknowns.is_empty() || !progress {
            break;
        }
    }
    // What the initialisation settles without saying so outright.
    //
    // `(Lnom - Linf)/(Lzer - Linf) = Ipar/Inom*(pi/2 - atan(Ipar/Inom))`
    // is how a saturating inductor states its shape parameter, and no
    // rearrangement puts `Ipar` alone on a side. The round above asks
    // for a name against a number and finds neither, so the equation
    // stayed in the initialisation - where it counts against the
    // states, of which such a model may have none, and the whole model
    // was refused as an initialisation that is not square.
    //
    // The equation is a residual in one unknown, so it is solved as
    // one: Newton from the declared start, with the slope taken by
    // difference. Only where the equation names exactly one unsettled
    // parameter and everything else in it already has a value - an
    // equation naming two determines neither on its own, and a number
    // invented for one of them would be a wrong answer given as a
    // right one. A solve that does not converge leaves the parameter
    // to the round below, which falls back on its start.
    loop {
        let mut progress = false;
        unknowns.retain(|c| {
            let Some(start) = c.start.as_ref() else {
                return true;
            };
            let Ok(guess) = eval(start, &at_the_start(&params, programs)) else {
                return true;
            };
            let taken = model
                .initial_equations
                .iter()
                .enumerate()
                .filter(|(at, _)| !claimed.contains(at))
                .find_map(|(at, equation)| {
                    let mut named = Vec::new();
                    names_as_written(&equation.lhs, &equation.rhs, &mut named);
                    if !named.iter().any(|name| *name == c.name) {
                        return None;
                    }
                    if named
                        .iter()
                        .any(|name| *name != c.name && !params.contains_key(*name))
                    {
                        return None;
                    }
                    let residual = |value: f64| {
                        let mut vars = params.clone();
                        vars.insert(c.name.clone(), value);
                        let at = at_the_start(&vars, programs);
                        Ok::<f64, SimError>(eval(&equation.lhs, &at)? - eval(&equation.rhs, &at)?)
                    };
                    let mut value = guess;
                    for _ in 0..50 {
                        let f = residual(value).ok()?;
                        if f.abs() < 1e-12 {
                            return Some((at, value));
                        }
                        let step = 1e-7 * (1.0 + value.abs());
                        let slope = (residual(value + step).ok()? - f) / step;
                        if slope == 0.0 || !slope.is_finite() {
                            return None;
                        }
                        value -= f / slope;
                        if !value.is_finite() {
                            return None;
                        }
                    }
                    None
                });
            match taken {
                Some((at, number)) => {
                    claimed.push(at);
                    params.insert(c.name.clone(), number);
                    progress = true;
                    false
                }
                None => true,
            }
        });
        if unknowns.is_empty() || !progress {
            break;
        }
    }
    // One nothing settled is still an unknown of the initialisation,
    // and its start is the guess Newton begins from rather than the
    // answer. `T_final_K = (mass1.T*mass1.C + mass2.T*mass2.C)/(...)`
    // names two states, so no round above could put a number to it -
    // and reading the start as the value would leave the equation
    // counted against the states alone, which is an initialisation of
    // one equation for two unknowns and refused as not square.
    //
    // The name is carried out so the initialisation can solve for it
    // beside the states. The start still goes into the parameters,
    // because everything between here and there reads a parameter by
    // looking its value up, and a guess is what a start is for.
    //
    // A start that is missing is not a value that is missing. What
    // `fixed = false` says is that the declaration is not where the
    // value comes from, so the start was never the answer here - it is
    // where Newton begins, and a guess nobody wrote is the zero the
    // declaration would have given anyway. Refusing for the want of one
    // asked the parameter for the very thing it said it did not have,
    // and it refused `valve.Av` of the heating system, the analytic
    // loops' `positiveBranch` and eight others whose initial equations
    // stood ready to solve for them.
    //
    // What is still owed a refusal is a parameter the initialisation
    // cannot in fact determine, and that is a question about the shape
    // of the section rather than about one declaration: too few initial
    // equations for the unknowns they share is what the squareness
    // check below counts, and it names the whole imbalance instead of
    // whichever parameter was reached first.
    let mut unsettled: Vec<String> = Vec::new();
    for c in unknowns {
        unsettled.push(c.name.clone());
        let guess = c.start.as_ref().and_then(|start| {
            let context = at_the_start(&params, programs);
            eval(start, &context).ok()
        });
        params.insert(c.name.clone(), guess.unwrap_or(0.0));
    }
    // Asked again, now that the initialisation has claimed what it
    // can and the starts have stood in for the rest: a parameter that
    // still has no value is one nothing in the model could give.
    // And one more round over what was left: the queues above may
    // have settled the very names it was waiting on.
    if stuck_on.is_some() {
        loop {
            let before = pending.len();
            pending.retain(
                |(name, expr)| match eval(expr, &at_the_start(&params, programs)) {
                    Ok(value) => {
                        params.insert((*name).to_string(), value);
                        false
                    }
                    Err(_) => true,
                },
            );
            if pending.is_empty() || pending.len() == before {
                break;
            }
        }
    }
    if let Some(why) = stuck_on {
        if !pending.is_empty() {
            return err(why);
        }
    }
    Ok((params, claimed, defined, unsettled))
}

/// `der` of a sum, a difference, a negation, or a product or quotient
/// by something that does not move, written as the same of the parts:
/// `der(k*x + c)` is `k*der(x)`.
///
/// Only `der` of a name is a state's derivative to the layers below,
/// and a model writing `der` of an expression was refused whole with
/// "der() outside a state equation". The rule is linearity and nothing
/// else, so it is true everywhere: what does not move is a literal or
/// a name the parameters settle, with no `time` and no `der` in it,
/// and its derivative is zero. Anything else - a product of two moving
/// names, a call - is left as written and refused as before.
/// `OXIDELICA_NO_DER_LINEAR=1` leaves every `der` as written, so that
/// one binary gives both numbers.
fn der_linear_open() -> bool {
    std::env::var("OXIDELICA_NO_DER_LINEAR").map_or(true, |said| said != "1")
}

/// See [`der_linear_open`].
fn distribute_der(expr: &Expr, params: &HashMap<String, f64>) -> Expr {
    use oxidelica_parser::BinOp::*;
    fn still(e: &Expr, params: &HashMap<String, f64>) -> bool {
        let mut refs = Vec::new();
        e.collect_refs(&mut refs);
        !e.contains_der() && !names_time(e) && all_are_parameters(&refs, params)
    }
    fn der_of(e: &Expr, params: &HashMap<String, f64>) -> Option<Expr> {
        let b = |x: Expr| std::sync::Arc::new(x);
        Some(match e {
            Expr::Ref(_) => Expr::Call("der".to_string(), vec![e.clone()]),
            Expr::Number(_) => Expr::Number(0.0),
            _ if still(e, params) => Expr::Number(0.0),
            Expr::Neg(x) => Expr::Neg(b(der_of(x, params)?)),
            Expr::Bin(op @ (Add | Sub), x, y) => {
                Expr::Bin(*op, b(der_of(x, params)?), b(der_of(y, params)?))
            }
            Expr::Bin(Mul, x, y) if still(x, params) => {
                Expr::Bin(Mul, x.clone(), b(der_of(y, params)?))
            }
            Expr::Bin(Mul, x, y) if still(y, params) => {
                Expr::Bin(Mul, b(der_of(x, params)?), y.clone())
            }
            Expr::Bin(Div, x, y) if still(y, params) => {
                Expr::Bin(Div, b(der_of(x, params)?), y.clone())
            }
            _ => return None,
        })
    }
    if let Expr::Call(name, args) = expr {
        if name == "der" && args.len() == 1 && !matches!(args[0], Expr::Ref(_)) {
            if let Some(done) = der_of(&args[0], params) {
                return done;
            }
        }
    }
    expr.map_children(&mut |child| distribute_der(child, params))
}

/// What [`CompiledModel::match_initial_conditions`] found: which
/// condition each state is determined by, and whether each demoted
/// `fixed` declaration determined one at all.
struct InitialConditionMatch {
    /// Per state, the index of the condition that claimed it.
    state_taken: Vec<Option<usize>>,
    /// Per demoted condition, the state it claimed, if any.
    demoted_claims: Vec<Option<usize>>,
    /// How many demoted conditions were paired with a state the walk
    /// through blocks found, which the probe of the road reports.
    paired_through_blocks: usize,
}

impl CompiledModel {
    /// Which written steady rows are solved as the balance of the state
    /// they were paired with, per row: the state, or `None` for a row
    /// that stays as written.
    ///
    /// A row qualifies when it reads `der(v) = 0` with `v` computed by
    /// the plan, the matching paired it with a state, and `v` - through
    /// every stage of the plan, blocks included and read coarsely -
    /// reaches only states that qualifying rows were paired with and
    /// never `time`. Then `der(v)` is a sum of those balances times
    /// slopes, and balances standing still put every such row at zero.
    /// The set is narrowed until it holds of itself: a row dropped can
    /// take with it the state another row was leaning on.
    fn steady_rows_on_balances(
        &self,
        initial_equations: &[EquationItem],
        matched: Option<&InitialConditionMatch>,
        plan: &[PlanStage],
    ) -> Vec<Option<usize>> {
        let none = vec![None; initial_equations.len()];
        if steady_on_balances_off() {
            return none;
        }
        let Some(matched) = matched else {
            return none;
        };
        let paired = |row: usize| matched.state_taken.iter().position(|t| *t == Some(row));
        let mut swapped: Vec<Option<usize>> = initial_equations
            .iter()
            .enumerate()
            .map(|(row, equation)| {
                steady_on_computed(equation, &self.states)
                    .then(|| paired(row))
                    .flatten()
            })
            .collect();
        if swapped.iter().all(Option::is_none) {
            return none;
        }
        let reach = states_behind_algebraics(&self.states, &self.algebraics, plan);
        // Which algebraics read `time`, through the plan as coarsely as
        // the reach above: a definition that moves with the clock has a
        // derivative the balances do not account for.
        let index_of_algebraic: HashMap<&str, usize> = self
            .algebraics
            .iter()
            .map(|a| a.as_str())
            .zip(0..)
            .collect();
        let mut clocked = vec![false; self.algebraics.len()];
        let reads_clock = |expr: &Expr, clocked: &[bool]| {
            if names_time(expr) {
                return true;
            }
            names_once(expr).iter().any(|name| {
                index_of_algebraic
                    .get(name)
                    .is_some_and(|index| clocked[*index])
            })
        };
        for stage in plan {
            match stage {
                PlanStage::Explicit { var, expr } => {
                    clocked[*var] = reads_clock(expr, &clocked);
                }
                PlanStage::Implicit {
                    vars,
                    inner,
                    residuals,
                    ..
                } => {
                    let any = inner.iter().any(|(_, expr)| reads_clock(expr, &clocked))
                        || residuals.iter().any(|(lhs, rhs)| {
                            reads_clock(lhs, &clocked) || reads_clock(rhs, &clocked)
                        });
                    for var in vars {
                        clocked[*var] = any;
                    }
                }
            }
        }
        let subject = |equation: &EquationItem| -> Option<usize> {
            let side = match (&equation.lhs, &equation.rhs) {
                (Expr::Call(name, args), _) if name == "der" => args.first(),
                (_, Expr::Call(name, args)) if name == "der" => args.first(),
                _ => None,
            };
            match side {
                Some(Expr::Ref(v)) => index_of_algebraic.get(v.as_str()).copied(),
                _ => None,
            }
        };
        loop {
            let held: Vec<bool> = {
                let mut held = vec![false; self.states.len()];
                for state in swapped.iter().flatten() {
                    held[*state] = true;
                }
                held
            };
            let mut changed = false;
            for (row, swap) in swapped.iter_mut().enumerate() {
                if swap.is_none() {
                    continue;
                }
                let keeps = subject(&initial_equations[row]).is_some_and(|index| {
                    !clocked[index]
                        && reach
                            .get(index)
                            .and_then(Option::as_ref)
                            .is_some_and(|reaches| {
                                reaches
                                    .iter()
                                    .zip(&held)
                                    .all(|(reached, held)| !reached || *held)
                            })
                });
                if !keeps {
                    *swap = None;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        if std::env::var_os("OXIDELICA_INIT_PROBE").is_some() {
            for (row, swap) in swapped.iter().enumerate() {
                if let Some(state) = swap {
                    eprintln!(
                        "init: steady row {} solved as der({}) = 0",
                        initial_equations[row].lhs.describe(),
                        self.states[*state]
                    );
                }
            }
        }
        swapped
    }

    /// Which unknown each initial condition determines.
    ///
    /// The conditions are the written `initial equation` section
    /// followed by the `fixed = true` declarations index reduction
    /// demoted, and they are matched against the states as one bipartite
    /// problem. A condition that finds no state of its own determines
    /// nothing: an alias speaks for a state some other condition has
    /// already claimed, and a demoted variable the initialisation cannot
    /// move reaches no state at all.
    ///
    /// `None` when the reachability walk is switched off, in which case
    /// the caller falls back to reading the spelling of the names.
    fn match_initial_conditions(
        &self,
        initial_equations: &[EquationItem],
        demoted: &[(usize, f64)],
        fixed: &[bool],
        plan: &[PlanStage],
        unsettled: &[(String, Slot)],
    ) -> Option<InitialConditionMatch> {
        if !reach_enabled() {
            return None;
        }
        // Only what an explicit assignment computes is followed. A
        // variable a simultaneous block solves for is taken as reaching
        // nothing, because the block's reachability is deliberately
        // coarse - every input of the block reaches every unknown of
        // it - and claiming a state on the strength of that coarseness
        // unpins one the equation does not determine, which is how
        // `FreeBody` lost its initialisation to a singular Jacobian.
        let explicit_only: Vec<&PlanStage> = plan
            .iter()
            .filter(|stage| matches!(stage, PlanStage::Explicit { .. }))
            .collect();
        let through = states_behind_algebraics(&self.states, &self.algebraics, &explicit_only);
        let through: Vec<Option<Vec<bool>>> = through
            .into_iter()
            .map(|row| Some(row.unwrap_or_else(|| vec![false; self.states.len()])))
            .collect();
        let named = NameIndex::of(&self.states, &self.algebraics);
        let candidates = |touched: &[bool]| -> Vec<usize> {
            touched
                .iter()
                .enumerate()
                .filter(|&(index, &yes)| yes && !fixed.get(index).copied().unwrap_or(false))
                .map(|(index, _)| index)
                .collect()
        };
        // A state the model declared `fixed = true` is already spoken
        // for, so it is not a candidate: the declaration is the initial
        // condition and a condition that also reaches it has to find
        // another.
        let mut cond_vars: Vec<Vec<usize>> = initial_equations
            .iter()
            .map(|equation| {
                let mut touched = vec![false; self.states.len()];
                reached_by(&equation.lhs, &mut touched, &through, &named);
                reached_by(&equation.rhs, &mut touched, &through, &named);
                candidates(&touched)
            })
            .collect();
        // What a demoted variable reaches is what its own definition
        // reaches: the plan computes it, and the states behind that
        // computation are the ones moving it can settle.
        for (index, _) in demoted {
            let touched = through
                .get(*index)
                .and_then(|row| row.clone())
                .unwrap_or_else(|| vec![false; self.states.len()]);
            cond_vars.push(candidates(&touched));
        }
        let mut state_taken: Vec<Option<usize>> = vec![None; self.states.len()];
        let mut paired_through_blocks = 0;
        for condition in 0..cond_vars.len() {
            let mut visited = vec![false; self.states.len()];
            try_match(condition, &cond_vars, &mut state_taken, &mut visited);
        }
        // The walk does not go through a simultaneous block, so a
        // condition written about what such a block solves for reaches
        // no state and claims none - while the states it does settle
        // are claimed by nobody and are pinned at their declarations a
        // moment later. Both halves of the same loss, and counting the
        // condition while pinning the state counts one statement twice:
        // that is what refused the machines, whose stator current is
        // anchored through the air gap's block.
        //
        // What the coarseness lost can be given back only where both
        // halves show it: a condition that claimed nothing is paired
        // with a state that was claimed by nothing. Neither half alone
        // licenses the pairing - a condition about a parameter claims
        // no state and means to, and a state nothing says anything
        // about stands where it was declared - so it is the two
        // together that make it a loss rather than an answer.
        if pair_lost_enabled() {
            let mut orphan_states: Vec<usize> = state_taken
                .iter()
                .enumerate()
                .filter(|(_, taken)| taken.is_none())
                .map(|(state, _)| state)
                .collect();
            orphan_states.retain(|state| !fixed.get(*state).copied().unwrap_or(false));
            let mut orphans = orphan_states.into_iter();
            let mut written_coarse = None;
            for condition in 0..initial_equations.len() {
                if state_taken.contains(&Some(condition)) {
                    continue;
                }
                if !cond_vars[condition].is_empty() {
                    continue;
                }
                // A condition that names a parameter the
                // initialisation solves for reaches no state and means
                // to: `m_nom = 2*Av` determines `Av` and nothing else,
                // and handing it a state would leave that state's own
                // start unpinned for nothing.
                let equation = &initial_equations[condition];
                let mut named = Vec::new();
                names_as_written(&equation.lhs, &equation.rhs, &mut named);
                if named
                    .iter()
                    .any(|name| unsettled.iter().any(|(had, _)| had == name))
                {
                    continue;
                }
                if !pair_written_coarse_enabled() {
                    let Some(state) = orphans.next() else { break };
                    state_taken[state] = Some(condition);
                    continue;
                }
                // Which orphan, though, is not a matter of position: a
                // condition written about what a block solves for is
                // paired with an orphan it reads through the blocks, and
                // only one inside the instance that wrote it - the coarse
                // walk sees through a block to states of a neighbour that
                // only the coupling connects (a transformer's three
                // cores), and the instance is what the equation records
                // of where it came from, not what its left side spells.
                // A condition the model itself wrote has no instance to
                // be held to, so any orphan it reads will do.
                let coarse = written_coarse.get_or_insert_with(|| {
                    states_behind_algebraics(&self.states, &self.algebraics, plan)
                });
                let mut reads = vec![false; self.states.len()];
                for name in &named {
                    if let Some(index) = self.states.iter().position(|s| s == name) {
                        reads[index] = true;
                    }
                    if let Some(index) = self.algebraics.iter().position(|a| a == name) {
                        if let Some(Some(row)) = coarse.get(index) {
                            for (state, r) in row.iter().enumerate() {
                                reads[state] |= *r;
                            }
                        }
                    }
                }
                let own = initial_equations[condition].origin.as_str();
                let mut pool: Vec<usize> = orphans.by_ref().collect();
                let at = pool.iter().position(|state| {
                    let instance = self.states[*state].rsplit_once('.').map_or("", |(p, _)| p);
                    reads[*state]
                        && (own.is_empty()
                            || instance == own
                            || instance.starts_with(&format!("{own}."))
                            || own.starts_with(&format!("{instance}.")))
                });
                if let Some(at) = at {
                    state_taken[pool.remove(at)] = Some(condition);
                }
                orphans = pool.into_iter();
            }
            // A demoted `fixed = true` loses its state to the same
            // coarseness: `coil.i` is what the coil's block solves for,
            // so the walk that stops at blocks finds it reaching
            // nothing, and the flux behind it is claimed by nothing and
            // pinned at its declaration. The declaration is then checked
            // against a flux that never moved, and refused for it.
            //
            // A demoted condition has a definition to ask, which a
            // written one does not, so the pairing here is narrower than
            // the one above: the state has to be one the coarse walk -
            // blocks included - says the definition reads. Coarse enough
            // to see through the block, and still no licence to take a
            // state from somewhere else in the model.
            if std::env::var_os("OXIDELICA_NO_PAIR_LOST_DEMOTED").is_none() {
                let mut left: Vec<usize> = orphans.collect();
                let coarse = states_behind_algebraics(&self.states, &self.algebraics, plan);
                for (offset, (index, _)) in demoted.iter().enumerate() {
                    let condition = initial_equations.len() + offset;
                    if !cond_vars[condition].is_empty() || state_taken.contains(&Some(condition)) {
                        continue;
                    }
                    let Some(Some(reads)) = coarse.get(*index) else {
                        continue;
                    };
                    let Some(at) = left
                        .iter()
                        .position(|state| reads.get(*state).copied().unwrap_or(false))
                    else {
                        continue;
                    };
                    state_taken[left.remove(at)] = Some(condition);
                    paired_through_blocks += 1;
                }
            }
        }
        if std::env::var_os("OXIDELICA_INIT_PROBE").is_some() {
            for (condition, reached) in cond_vars.iter().enumerate() {
                let what = if condition < initial_equations.len() {
                    format!(
                        "written {} = {}",
                        initial_equations[condition].lhs.describe(),
                        initial_equations[condition].rhs.describe()
                    )
                } else {
                    let index = demoted[condition - initial_equations.len()].0;
                    format!(
                        "demoted {}",
                        self.algebraics.get(index).map_or("?", String::as_str)
                    )
                };
                let names: Vec<&str> = reached
                    .iter()
                    .map(|state| self.states[*state].as_str())
                    .collect();
                let took = state_taken
                    .iter()
                    .position(|taken| *taken == Some(condition))
                    .map_or("nothing".to_string(), |state| self.states[state].clone());
                eprintln!("init: {what} reaches {names:?}, took {took}");
            }
            for (state, taken) in state_taken.iter().enumerate() {
                if taken.is_none() {
                    eprintln!("init: state {} claimed by nothing", self.states[state]);
                }
            }
        }
        let demoted_claims = (0..demoted.len())
            .map(|offset| {
                let condition = initial_equations.len() + offset;
                state_taken
                    .iter()
                    .position(|taken| *taken == Some(condition))
            })
            .collect();
        Some(InitialConditionMatch {
            state_taken,
            demoted_claims,
            paired_through_blocks,
        })
    }

    /// Run the plan once at time zero, every implicit block validated,
    /// from the algebraic starts.
    fn solve_plan_once(&self, values: &mut [f64]) -> Result<(), SimError> {
        // The initialisation has already solved every block at this
        // instant, from the declared starts, and where it left the
        // unknowns is where the run's first point stands. Asked again
        // from the declared starts, the check repeats that walk and may
        // run out of iterations one step short of where it already
        // arrived: `TanksWithEmptyingPipe2` converged twice in the
        // initialisation and was refused here at 5e-7 on iteration 49.
        let mut alg_guess = match &self.init_guess {
            Some(guess) if std::env::var_os("OXIDELICA_NO_INIT_GUESS").is_none() => guess.clone(),
            _ => self.algebraic_start.clone(),
        };
        for stage in &self.stages {
            match stage {
                AlgStage::Explicit { var, code, .. } => {
                    values[self.algebraic_slots[*var]] = code.run(values, 0.0);
                }
                stage @ AlgStage::Implicit { .. } => {
                    self.solve_implicit_block(0.0, values, stage, &mut alg_guess, true)?;
                }
            }
        }
        Ok(())
    }

    /// Evaluate the plan once at the initial point, verifying that every
    /// implicit block is regular there. Catches models that are
    /// structurally fine but numerically underdetermined.
    pub(crate) fn check_block_regularity(&self) -> Result<(), SimError> {
        if self.fixed_starts.is_empty()
            && !self
                .stages
                .iter()
                .any(|s| matches!(s, AlgStage::Implicit { .. }))
        {
            return Ok(());
        }
        let mut values = self.values_template.clone();
        for (&slot, value) in self.state_slots.iter().zip(&self.initial) {
            values[slot] = *value;
        }
        let first = self.solve_plan_once(&mut values);
        // The check runs before any event, so a block here reads the
        // discrete values at their template. Where it refuses, the
        // initial event's clauses are fired and the plan asked again:
        // what a `when initial()` writes is what the run's first solve
        // will see, and a block regular there is regular where it is
        // first solved for real. Refused again, the refusal stands.
        if let Err(why) = first {
            // Before the start every condition is false, the same as
            // the run's own initial event takes it.
            let before: Vec<Vec<bool>> = self
                .when_clauses
                .iter()
                .map(|clause| vec![false; clause.branches.len()])
                .collect();
            let mut fired = before.clone();
            values[self.initial_slot] = 1.0;
            let wrote = self.fire_initial_assignments(0.0, &mut values, &before, &mut fired);
            values[self.initial_slot] = 0.0;
            if crate::events::initial_order_off() || !wrote {
                return Err(why);
            }
            self.solve_plan_once(&mut values)?;
        }
        // A variable demoted by index reduction is solved from the
        // constraints; if it was declared `fixed = true`, that solution
        // has to agree with the declared initial condition.
        for (name, index, expected) in &self.fixed_starts {
            let actual = values[self.algebraic_slots[*index]];
            if (actual - expected).abs() > fixed_start_tolerance(*expected) {
                return err(format!(
                    "initial value of `{name}` is fixed at {expected} but the constraints require {actual}"
                ));
            }
        }
        Ok(())
    }

    /// Which box each refused `der(name)` of an initial equation
    /// stands in, printed rather than acted on.
    ///
    /// The refusal at the top of this module is one line and the
    /// absence behind it is not one thing: a demoted state whose dummy
    /// the plan already names, a name with an explicit definition this
    /// module could not differentiate, a scalar implicit sort, a name
    /// a torn block iterates on, or an `inner` assignment of such a
    /// block. Counting the rows of the register cannot tell them
    /// apart, because all five wear the same words.
    ///
    /// `OXIDELICA_INIT_DER_PROBE=1` turns it on, so that the boxes can
    /// be counted before anything is built for any of them.
    fn probe_init_derivative_boxes(
        &self,
        initial_equations: &[EquationItem],
        worked_out: &HashMap<String, Expr>,
        plan: &Worked<'_>,
    ) {
        let mut wanted: Vec<&str> = Vec::new();
        for equation in initial_equations {
            for side in [&equation.lhs, &equation.rhs] {
                side.for_each(&mut |node| {
                    if let Some(name) = node.as_der_of() {
                        wanted.push(name);
                    }
                });
            }
        }
        wanted.sort_unstable();
        wanted.dedup();
        for name in wanted {
            // A name the plan carries as a state, or one already
            // answered, is not what this is about.
            if self.states.iter().any(|s| s == name) || worked_out.contains_key(name) {
                continue;
            }
            if plan.dummies.contains_key(name) {
                eprintln!("init-der-probe: {name}: dummy");
                continue;
            }
            let index = self.algebraics.iter().position(|a| a == name);
            let Some(index) = index else {
                eprintln!("init-der-probe: {name}: not an algebraic of the plan");
                continue;
            };
            let mut box_of = "no stage assigns it".to_string();
            for stage in plan.stages {
                match stage {
                    PlanStage::Explicit { var, .. } if *var == index => {
                        box_of = "explicit-undiff".to_string();
                    }
                    PlanStage::Implicit {
                        vars,
                        torn,
                        inner,
                        residuals,
                    } if vars.contains(&index) => {
                        if inner.iter().any(|(v, _)| *v == index) {
                            box_of = format!(
                                "inner of torn k={} (block of {}, inner {})",
                                torn.len(),
                                vars.len(),
                                inner.len()
                            );
                        } else if torn.len() == 1 && inner.is_empty() && vars.len() == 1 {
                            box_of = "implicit-scalar".to_string();
                        } else {
                            let residual = torn
                                .iter()
                                .position(|v| *v == index)
                                .and_then(|slot| residuals.get(slot))
                                .map(|(lhs, rhs)| {
                                    format!("{} = {}", lhs.describe(), rhs.describe())
                                })
                                .unwrap_or_else(|| "no residual of its own".to_string());
                            box_of = format!(
                                "torn k={} (block of {}, inner {}): {residual}",
                                torn.len(),
                                vars.len(),
                                inner.len()
                            );
                        }
                    }
                    _ => {}
                }
            }
            eprintln!("init-der-probe: {name}: {box_of}");
        }
    }

    /// The derivative of every algebraic variable the plan assigns
    /// explicitly, worked out from its definition by the chain rule.
    ///
    /// `h = cp*(T - 298.15)` makes `der(h)` a statement about `der(T)`,
    /// and the states' own derivatives are already in hand, so a whole
    /// family of media models that anchor a temperature or an enthalpy
    /// at a steady start can be read rather than refused.
    ///
    /// Only explicit stages are read. What a simultaneous block solves
    /// for has no definition to differentiate, and a coarse answer here
    /// is a wrong number rather than a refusal.
    ///
    /// `OXIDELICA_NO_INIT_ALG_DER=1` turns it off, so that one binary
    /// can measure the corpus both ways.
    fn algebraic_definition_derivatives(
        &self,
        derivative_exprs: &[Expr],
        plan: &Worked<'_>,
        asked_for: Option<&std::collections::HashSet<&str>>,
    ) -> HashMap<String, Expr> {
        let mut worked_out = HashMap::new();
        if std::env::var_os("OXIDELICA_NO_INIT_ALG_DER").is_some() {
            return worked_out;
        }
        let state_rhs: HashMap<String, Expr> = self
            .states
            .iter()
            .cloned()
            .zip(derivative_exprs.iter().cloned())
            .collect();
        let params: HashMap<String, f64> = self.parameters.iter().cloned().collect();
        let mut implicit_defs: HashMap<String, (Expr, Expr)> = HashMap::new();
        let mut alg_defs: HashMap<String, Expr> = HashMap::new();
        // A state index reduction demoted is not an algebraic name
        // without a derivative: its derivative has a name of its own,
        // the dummy, and the plan computes it. No theorem and no
        // approximation - `der(v)` is `Ref(der_v)` outright.
        //
        // First into the table and by `or_insert` everywhere after, so
        // the layer only ever adds where a refusal stood.
        for (demoted, dummy) in plan.dummies {
            worked_out.insert(demoted.clone(), Expr::Ref(dummy.clone()));
        }
        for stage in plan.stages {
            match stage {
                PlanStage::Explicit { var, expr } => {
                    alg_defs.insert(self.algebraics[*var].clone(), expr.clone());
                }
                // A block is not a wall of names without definitions.
                // Its `inner` assignments are explicit by construction
                // - that is what tearing means - and each torn unknown
                // has one residual matched to it, which is exactly the
                // shape the implicit function theorem wants:
                // `dx/dt = -(dg/dt at x fixed) / (dg/dx)`.
                //
                // Nothing here decides that the theorem applies. Where
                // two torn unknowns determine each other, the chain of
                // held names meets itself and the differentiation
                // refuses by name rather than dividing by a slope that
                // means nothing - so a block that is genuinely
                // simultaneous is still refused, and only a residual
                // that determines its own unknown alone is answered.
                PlanStage::Implicit {
                    torn,
                    inner,
                    residuals,
                    ..
                } => {
                    if std::env::var_os("OXIDELICA_NO_INIT_BLOCK_DER").is_some() {
                        continue;
                    }
                    for (var, expr) in inner {
                        alg_defs.insert(self.algebraics[*var].clone(), expr.clone());
                    }
                    for (var, (lhs, rhs)) in torn.iter().zip(residuals) {
                        implicit_defs
                            .insert(self.algebraics[*var].clone(), (lhs.clone(), rhs.clone()));
                    }
                }
            }
        }
        let names: Vec<(String, Option<Expr>)> = alg_defs
            .iter()
            .map(|(name, definition)| (name.clone(), Some(definition.clone())))
            .chain(implicit_defs.keys().map(|name| (name.clone(), None)))
            .collect();
        for (name, definition) in &names {
            // Only a name some initial equation writes `der` of is
            // ever read from this table, so only those are worked
            // out. Differentiating every name the plan computes cost
            // a body's torque in `One2` 743 million characters and the
            // run eighteen gigabytes, for derivatives nothing asked.
            if asked_for.is_some_and(|asked| !asked.contains(name.as_str())) {
                continue;
            }
            #[cfg(test)]
            INIT_DERIVATIVES_WORKED.with(|c| c.set(c.get() + 1));
            let target = DiffTarget::Time {
                state_rhs: &state_rhs,
                params: &params,
                dummies: plan.dummies,
                alg_defs: &alg_defs,
                implicit_defs: &implicit_defs,
                holding: &[],
            };
            // A definition this module cannot differentiate leaves the
            // name out, and the name is then refused exactly as it was
            // before - a refusal, never a guess. A minted `der(x)` is
            // no answer here either: the initialisation has no equation
            // to bring for it.
            //
            // A torn unknown has no definition to differentiate, so the
            // derivative is asked for of the name itself and the
            // theorem above answers it.
            let asked = match definition {
                Some(definition) => definition.clone(),
                None => Expr::Ref(name.clone()),
            };
            match differentiate(&asked, &target) {
                Ok(derivative) => {
                    if take_needed_derivatives().is_empty() {
                        worked_out
                            .entry(name.clone())
                            .or_insert_with(|| simplify(&derivative));
                    }
                }
                // Under the probe a torn name left unanswered says
                // why, which is what tells a cycle of two from a block
                // of thirty.
                Err(why)
                    if definition.is_none()
                        && std::env::var_os("OXIDELICA_INIT_DER_PROBE").is_some() =>
                {
                    eprintln!("init-der-probe: {name}: unanswered: {why}");
                }
                Err(_) => {}
            }
            let _ = take_needed_derivatives();
            let _ = take_minted_derivatives();
        }
        worked_out
    }

    /// The unknowns of the initialisation that its equations leave
    /// free, named as the flat model names them.
    ///
    /// The null direction of the Jacobian is the family of starting
    /// points the equations do not choose between, and an unknown with
    /// a component in it is one the equations do not pin down. The
    /// column elimination happens to stop on is not that fact: it
    /// depends on the order the unknowns sit in the vector, so it
    /// would blame a three-state degeneracy on whichever state was
    /// declared first.
    ///
    /// Components are weighed against the largest, so that an unknown
    /// whose coefficient is finite-difference noise beside a genuinely
    /// free one is not named alongside it.
    fn unpinned_names(&self, jac: &mut [Vec<f64>], unsettled: &[(String, Slot)]) -> Vec<String> {
        let name = |index: usize| -> String {
            match self.states.get(index) {
                Some(state) => state.clone(),
                None => unsettled
                    .get(index - self.states.len())
                    .map(|(had, _)| had.clone())
                    .unwrap_or_else(|| format!("unknown #{index}")),
            }
        };
        let Some(direction) = crate::linear::null_direction(jac) else {
            // Elimination found no free column: the matrix came apart
            // for a reason this cannot name, and saying nothing is
            // better than naming the wrong thing.
            return vec!["the unknowns it solves for".to_string()];
        };
        let largest = direction.iter().fold(0.0_f64, |m, c| m.max(c.abs()));
        if largest == 0.0 {
            return vec!["the unknowns it solves for".to_string()];
        }
        direction
            .iter()
            .enumerate()
            .filter(|(_, component)| component.abs() > 1e-6 * largest)
            .map(|(index, _)| name(index))
            .collect()
    }

    /// Solve the initialization problem: the state vector a run starts
    /// from is the one satisfying the `initial equation` section
    /// together with every state declared `fixed = true`.
    ///
    /// Without such a section nothing changes and the declared `start`
    /// values are the initial state. With one they become what they mean
    /// in the language once a model says something else about its start:
    /// the guess Newton begins from.
    pub(crate) fn solve_initialization(
        &mut self,
        initial_equations: &[EquationItem],
        fixed: &[bool],
        derivative_exprs: &[Expr],
        table: &SlotTable,
        unsettled: &[(String, Slot)],
        plan: &Worked<'_>,
    ) -> Result<(), SimError> {
        if initial_equations.is_empty()
            && (std::env::var_os("OXIDELICA_NO_INIT_WITHOUT_SECTION").is_some()
                || (self.fixed_starts.is_empty() && unsettled.is_empty()))
        {
            return Ok(());
        }
        // The unknowns of the initialisation are the states and the
        // `fixed = false` parameters nothing settled: both are things
        // the section solves for, and counting only the states made a
        // square problem read as a lopsided one.
        let states = self.states.len();
        let n = states + unsettled.len();
        // A `fixed = true` written on a variable index reduction later
        // demoted is an initial condition like any other, and it was
        // being dropped: the declaration names an algebraic of the
        // reduced model, so neither the states' `fixed` flags nor the
        // `initial equation` section carries it. What the count saw was
        // a section one condition short, so the filling in below pinned
        // a state the section does determine to make up the difference,
        // and the problem came out over-determined - `inertia1.a` of
        // the PID example, and the machine examples that anchor a
        // terminal current the same way.
        //
        // It enters as an equation rather than as a pinned state
        // because that is what it is: a condition on a variable the
        // plan computes, satisfied by moving the states until the
        // computed value agrees with the declared one.
        //
        // A condition only counts where it has an unknown of its own to
        // determine. An `output Real SOC(fixed = true) = limIntegrator.y`
        // is an alias: the state behind it is the one the written
        // `initial equation` already settles, so counting the alias as a
        // second condition counts one statement twice. And a `fixed`
        // variable standing outside the states entirely - `cccvCharger.CV`,
        // computed from nothing the initialisation moves - determines none
        // of the unknowns at all. Which of the two it is, is a question
        // about what the condition reaches, and the matching below answers
        // it from the plan rather than from the spelling of a name.
        let demoted_all: Vec<(usize, f64)> = self
            .fixed_starts
            .iter()
            .map(|(_, index, value)| (*index, *value))
            .collect();
        let condition_match = self.match_initial_conditions(
            initial_equations,
            &demoted_all,
            fixed,
            plan.stages,
            unsettled,
        );
        let demoted_fixed: Vec<(usize, f64)> = match &condition_match {
            Some(matched) => {
                let claimed: Vec<(usize, f64)> = demoted_all
                    .iter()
                    .zip(&matched.demoted_claims)
                    .filter(|(_, claim)| claim.is_some())
                    .map(|(entry, _)| *entry)
                    .collect();
                // The matching pairs conditions with states, so a
                // condition whose unknown is a parameter left to the
                // initialisation claims nothing and is dropped as an
                // alias. `InitSpringConstant` leaves the spring's `c`
                // to be found and says how with `rev.a(fixed = true)`:
                // dropped, the section was one short for exactly the one
                // parameter. Where the dropped conditions are exactly as
                // many as the parameters and the section is short by
                // that many, they are what determines the parameters.
                let declared = fixed.iter().filter(|f| **f).count();
                let dropped: Vec<(usize, f64)> = demoted_all
                    .iter()
                    .zip(&matched.demoted_claims)
                    .filter(|(_, claim)| claim.is_none())
                    .map(|(entry, _)| *entry)
                    .collect();
                let short = initial_equations.len() + claimed.len() + declared + dropped.len();
                if !unsettled.is_empty()
                    && dropped.len() == unsettled.len()
                    && short == states + unsettled.len()
                    && parameter_conditions_open()
                {
                    demoted_all
                } else {
                    claimed
                }
            }
            None => demoted_all,
        };
        let conditions = initial_equations.len() + demoted_fixed.len();
        // Which of the two roads this initialisation took, so that a
        // corpus pass can say which running models stand on them and a
        // comparison of numbers can be pointed at exactly those.
        if std::env::var_os("OXIDELICA_ROAD_PROBE").is_some() {
            let paired = condition_match
                .as_ref()
                .map_or(0, |matched| matched.paired_through_blocks);
            eprintln!(
                "road: without-section={} paired-through-blocks={}",
                initial_equations.is_empty(),
                paired
            );
        }
        // A state no initial equation says anything about is not an
        // unknown of the initialisation: nothing in the section can
        // move it, so it stands at the start value it was given. An
        // `initial equation` written about two states out of nine
        // means the other seven start where they were declared to,
        // and counting them as unknowns made a square problem read as
        // a lopsided one - which is what refused the solenoid
        // comparisons and thirty-two models beside them.
        //
        // Mentioned is asked of the whole section rather than of one
        // equation, because an equation relating two states pins
        // neither on its own and both are then unknowns of the system
        // the section forms.
        //
        // The filling in is only allowed to make a lopsided problem
        // square, never to reshape one that already was: a section
        // that pins nothing (`0 = 0`) or names an algebraic variable
        // has its own diagnosis waiting below, and pinning the states
        // it did not mention would answer it with an arithmetic
        // complaint instead.
        let declared = fixed.iter().filter(|f| **f).count();
        let mut filled = if conditions + declared == n {
            fixed.to_vec()
        } else {
            // An initial equation says something about a state whether
            // it names the state or names something computed from it.
            // `is[1] = 0` on a machine's terminal current is a
            // statement about the flux states behind it, and reading
            // only the spelling of the name had the section look as if
            // it mentioned nothing - so every state was pinned and a
            // square problem was refused as a lopsided one.
            //
            // Which state each equation claims is a matching and not a
            // union: `is[1] = 0` and `is[2] = 0` reach the same five
            // flux states between them, and taking the union would
            // unpin all five on the strength of two equations. One
            // equation determines one state, so the section claims as
            // many states as the matching can pair, and the rest stand
            // where they were declared to.
            let mut claimed = vec![false; self.states.len()];
            if let Some(matched) = &condition_match {
                for (state, taken) in matched.state_taken.iter().enumerate() {
                    claimed[state] = taken.is_some();
                }
            } else {
                // Not `names_as_written`, though it reads like the four
                // places that are: this gathers every initial equation
                // into one buffer and asks about the whole list, and
                // that helper clears the buffer it is handed - for the
                // callers that reuse one across a loop, which is the
                // opposite of what happens here. Routed onto it, this
                // would answer about the last equation alone, and the
                // states the earlier ones mention would read as
                // unclaimed.
                let mut mentioned: Vec<&str> = Vec::new();
                for equation in initial_equations {
                    equation.lhs.collect_refs(&mut mentioned);
                    equation.rhs.collect_refs(&mut mentioned);
                }
                for (index, state) in self.states.iter().enumerate() {
                    claimed[index] = mentioned.iter().any(|name| name == state);
                }
            }
            self.states
                .iter()
                .enumerate()
                .zip(fixed)
                .map(|((index, _), &declared)| declared || !claimed[index])
                .collect()
        };
        // A parameter left to the initialisation is never pinned: its
        // `fixed = false` is exactly the statement that the
        // declaration is not where its value comes from.
        filled.resize(n, false);
        let pinned = filled.iter().filter(|f| **f).count();
        // The refusal a lopsided count would have given, kept where the
        // count is one over: such a section may still be one a start
        // satisfies, and whether it is, is a question for the solver
        // below rather than for the arithmetic here.
        let mut one_over: Option<String> = None;
        let mut surplus: Option<(Vec<usize>, String)> = None;
        if conditions + pinned != n {
            // A count without names says a problem is lopsided and
            // leaves the reader to guess which statement is the extra
            // one. Every term of the arithmetic has names behind it -
            // the written section, the demoted declarations counted
            // beside it, the states that stayed pinned - so the
            // refusal prints them, and a reader can see at a glance
            // whether the two surplus conditions are the two
            // components of one two-component quantity.
            let demoted_names: Vec<&str> = self
                .fixed_starts
                .iter()
                .filter(|(_, index, _)| demoted_fixed.iter().any(|(taken, _)| taken == index))
                .map(|(name, _, _)| name.as_str())
                .collect();
            let pinned_names: Vec<&str> = self
                .states
                .iter()
                .enumerate()
                .filter(|(index, _)| filled.get(*index).copied().unwrap_or(false))
                .map(|(_, state)| state.as_str())
                .collect();
            let refusal = format!(
                "initialization is not square: {conditions} initial equation(s) and {pinned} \
                 fixed start(s) for {n} unknown(s) ({states} state(s) and {} parameter(s) left \
                 to it); the conditions are {} written equation(s) and the demoted start(s) [{}], \
                 the pinned states are [{}]",
                unsettled.len(),
                initial_equations.len(),
                demoted_names.join(", "),
                pinned_names.join(", "),
            );
            // One condition over is what a model writes when it gives a
            // start to every variable index reduction made dynamic and
            // the reduction then tied two of them together: two volumes
            // joined without a pressure drop, both given `p_start`. The
            // section is right if the two starts agree and wrong if they
            // do not, and which it is, is a fact about the numbers, not
            // about the count. So the start is solved with each
            // condition left out in turn and kept where the one left out
            // holds at the answer.
            //
            // Two or more over would be a search over pairs, and is not
            // made. It is taken only where the matching already names
            // the surplus: written conditions it paired with no unknown,
            // exactly as many as the section is over. A line's
            // `i[1] = 0` on a current a connection already set to the
            // neighbour's says again what the rest say, and is kept as a
            // check on the answer rather than as a row of the solve.
            let over = (conditions + pinned).saturating_sub(n);
            let unclaimed: Vec<usize> = match &condition_match {
                Some(matched) if over >= 2 && surplus_init_open() => (0..initial_equations.len())
                    .filter(|row| !matched.state_taken.contains(&Some(*row)))
                    .collect(),
                _ => Vec::new(),
            };
            if conditions + pinned == n + 1 && !redundant_init_off() {
                one_over = Some(refusal);
            } else if over >= 2 && unclaimed.len() == over {
                surplus = Some((unclaimed, refusal));
            } else {
                return err(refusal);
            }
        }
        let fixed = &filled[..];

        // A steady start written on what the plan computes - a medium's
        // `der(p) = 0, der(T) = 0` over a volume that holds `U, m` -
        // reaches the solver as the derivative of the definition with the
        // balances put in, `J(x)*F(x)`. The plan solves `U = m*u` for `u`,
        // so `J` carries `1/m`, and Newton on those rows steps across the
        // pole to a negative mass: `Gas1` (m350) goes 0.12, 0.95, -5.98
        // and is refused, while the same model with the rows written on
        // the balances, `der(m) = 0, der(U) = 0`, converges.
        //
        // Where every such row was paired with a state, and what the rows
        // speak of is computed from paired states alone, the row is a
        // sum of those states' balances, each times a slope: a start on
        // which the balances stand still satisfies the written rows
        // exactly, whatever the slopes are. So it is the balances that
        // are solved, and the answer is an answer to what was written.
        let swapped: Vec<Option<usize>> =
            self.steady_rows_on_balances(initial_equations, condition_match.as_ref(), plan.stages);
        let any_swapped = swapped.iter().any(Option::is_some);

        // `der(x)` in an initial equation is the right-hand side the
        // model gives that state, so a steady start reads `der(x) = 0`.
        //
        // And `x` need not be a state. A medium writes `T` from `h`
        // and the volume around it holds `h`, so `der(medium.T) = 0`
        // is a statement about a variable the plan computes rather
        // than one the solver carries - which this refused outright
        // for seventeen models of the library, having in hand the
        // definition it needed to differentiate.
        // The names whose derivative an initial equation writes. Under
        // the probe every name is worked out, because the probe reports
        // on all of them.
        let mut asked: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for equation in initial_equations {
            for side in [&equation.lhs, &equation.rhs] {
                side.for_each(&mut |e| {
                    if let Some(name) = e.as_der_of() {
                        asked.insert(name);
                    }
                });
            }
        }
        let every_name = std::env::var_os("OXIDELICA_INIT_DER_PROBE").is_some()
            || std::env::var_os("OXIDELICA_INIT_DER_ALL").is_some();
        let algebraic_derivatives = self.algebraic_definition_derivatives(
            derivative_exprs,
            plan,
            (!every_name).then_some(&asked),
        );
        if std::env::var_os("OXIDELICA_INIT_DER_PROBE").is_some() {
            self.probe_init_derivative_boxes(initial_equations, &algebraic_derivatives, plan);
        }
        // A row solved on its balances is never read in its written
        // form: the residual below takes `derivatives[state]` for it. So
        // its `der(T)` is not substituted, which would refuse it where
        // `T` is iterated inside a torn block and has no derivative
        // worked out - the steady start of `LinearWater_pT` (m453).
        let skip_swapped = !swapped_row_skip_off();
        let substituted: Vec<(Code, Code)> = initial_equations
            .iter()
            .zip(&swapped)
            .map(|(equation, swap)| {
                if skip_swapped && swap.is_some() {
                    let zero = Expr::Number(0.0);
                    return Ok((table.compile(&zero)?, table.compile(&zero)?));
                }
                let lhs = substitute_derivatives_with(
                    &equation.lhs,
                    &self.states,
                    derivative_exprs,
                    &algebraic_derivatives,
                )?;
                let rhs = substitute_derivatives_with(
                    &equation.rhs,
                    &self.states,
                    derivative_exprs,
                    &algebraic_derivatives,
                )?;
                Ok((table.compile(&lhs)?, table.compile(&rhs)?))
            })
            .collect::<Result<Vec<_>, SimError>>()?;

        // The guess: the states start where they were declared to, and
        // a parameter left to the initialisation starts at the value
        // its `start` gave it, which is already in the template.
        let mut guess = self.initial.clone();
        for (_, slot) in unsettled {
            guess.push(self.values_template[*slot]);
        }
        let mut values = self.values_template.clone();
        let mut derivatives = Vec::new();
        let mut alg_guess = self.algebraic_start.clone();
        let mut y = guess.clone();

        let residual = |y: &[f64],
                        values: &mut Vec<f64>,
                        derivatives: &mut Vec<f64>,
                        alg_guess: &mut Vec<f64>|
         -> Result<Vec<f64>, SimError> {
            // A parameter under solution is written into its slot
            // before anything reads it: the equations reach it the way
            // they reach any parameter, by looking the slot up.
            for ((_, slot), value) in unsettled.iter().zip(&y[states..]) {
                values[*slot] = *value;
            }
            self.eval_point(0.0, &y[..states], values, derivatives, alg_guess)?;
            let mut out = Vec::with_capacity(n);
            for ((lhs, rhs), swap) in substituted.iter().zip(&swapped) {
                match swap {
                    Some(state) => out.push(derivatives[*state]),
                    None => out.push(lhs.run(values, 0.0) - rhs.run(values, 0.0)),
                }
            }
            // The declared value of a demoted variable against what the
            // plan just computed for it at this point.
            for (index, expected) in &demoted_fixed {
                out.push(values[self.algebraic_slots[*index]] - expected);
            }
            for (index, pinned) in fixed.iter().enumerate() {
                if *pinned {
                    out.push(y[index] - guess[index]);
                }
            }
            Ok(out)
        };

        // The plan is free to solve `U = m*u` for `u`, and where `m`
        // is a state standing at the zero its declaration left it,
        // that assignment is a division by zero at the very first
        // point the initialisation is evaluated. Everything below it
        // comes out NaN, the difference quotient of a NaN is a NaN
        // over a column that reads as exactly zero, and the refusal
        // that follows names `U` as a thing the equations do not pin
        // down - which is false. They pin it down perfectly well; the
        // point handed to Newton was the one place arithmetic could
        // not answer.
        //
        // The same fault and the same cure as a torn block that
        // starts on a reciprocal's pole: the run retries such a block
        // from off the zero rather than giving up on it, and which
        // magnitude serves is the model's own scale, which this layer
        // does not know. So several are tried and the first that
        // gives a residual made of numbers is where Newton starts.
        // An initialisation whose residual is already a number never
        // reaches this: the guess it was handed is the first attempt.
        let starts_badly = |y: &[f64],
                            values: &mut Vec<f64>,
                            derivatives: &mut Vec<f64>,
                            alg_guess: &mut Vec<f64>|
         -> bool {
            match residual(y, values, derivatives, alg_guess) {
                Ok(f) => f.iter().any(|r| !r.is_finite()),
                Err(_) => true,
            }
        };
        if std::env::var_os("OXIDELICA_NO_INIT_ZERO_STEP").is_none()
            && y.contains(&0.0)
            && starts_badly(&y, &mut values, &mut derivatives, &mut alg_guess)
        {
            for magnitude in [1e-6, 1e-3, 1.0, 1e3] {
                let moved: Vec<f64> = y
                    .iter()
                    .map(|value| if *value == 0.0 { magnitude } else { *value })
                    .collect();
                if !starts_badly(&moved, &mut values, &mut derivatives, &mut alg_guess) {
                    y = moved;
                    break;
                }
            }
        }

        // Every column of the difference Jacobian starts the inner
        // blocks from where they settled for the residual it is taken
        // against, not from wherever the previous column left them. An
        // inner block solved again from a different guess settles a
        // rounding's width away, and over a step of 2e-7 that width is
        // a slope: in BranchingPipes17 the row of a tee's mass read
        // -10 in six columns of unknowns it does not contain, and the
        // step it asked for put -1560 kg of air in a litre. With the
        // guess held, a column the row does not read is exactly zero.
        let drift_guess = std::env::var_os("OXIDELICA_INIT_DRIFT_GUESS").is_some();
        // A residual that comes back bit for bit the same eight times
        // running has stopped moving: the step it asks for changes
        // nothing the residual reads, and the remaining iterations of
        // the fifty would each pay a whole Jacobian to say so again.
        // It is refused at once with the words the fiftieth would use,
        // so no model's verdict changes, only its price. In BP18 the
        // initialization spent 2192s of a corpus check on iterations
        // that repeated each other; with the stall caught, 704s.
        // `OXIDELICA_NO_INIT_STALL` keeps the old fifty, so that one
        // binary gives both numbers.
        const INIT_STALL_REPEATS: usize = 8;
        let stall_after = std::env::var_os("OXIDELICA_NO_INIT_STALL")
            .is_none()
            .then_some(INIT_STALL_REPEATS);
        // Solved means zero to within what the row can be computed
        // to, not to within a fixed number. A drum's mass balance
        // sums terms of 3.6e5 kg, and the rounding of that sum is
        // near 1e-7 however exact the point is: Newton reached it
        // in seven steps and then stood there for forty-three with
        // the residual wandering between -1.3e-7 and -6.7e-8, and
        // the model was refused as not converging. The size of a
        // row's terms is what the Jacobian row times the point
        // says it is, and a residual a trillionth of that is the
        // arithmetic's floor rather than the equations' answer.
        //
        // The same test judges a condition left out of a section one
        // over: it holds at the answer exactly when Newton would have
        // accepted it as solved, and no second tolerance is invented
        // for it.
        let row_scaled = std::env::var_os("OXIDELICA_INIT_ABSOLUTE_ONLY").is_none();
        let holds = |r: f64, row: &[f64], y: &[f64]| -> bool {
            if r.abs() < 1e-10 {
                return true;
            }
            if !row_scaled {
                return false;
            }
            let terms: f64 = row
                .iter()
                .zip(y)
                .map(|(slope, at)| (slope * at).abs())
                .sum();
            terms.is_finite() && r.abs() <= 1e-12 * terms
        };
        // Newton on the conditions, with `skip` naming the one left out
        // where the section is one over. What comes back is the answer,
        // with the residual of every condition and its row of the
        // Jacobian there - the left-out one included, so that the
        // caller can ask whether it holds.
        //
        // `scaled` is the second road: each row weighed by the size
        // of its terms at the starts, `|J| |x|` taken once and held, the
        // difference step relative to the unknown, and a step shortened
        // until the weighed residual falls. A lightning source solves
        // for `eta`, `tau1` and `tau2` from rows whose units differ - a
        // rate in 1/s beside fractions of the amplitude - and the plain
        // norm, which the rate's row owns, stalls at 0.40 for fifty
        // iterations or slides to the degenerate `eta = 0`, where the
        // weighed one reaches the physical root in five to seven (m384).
        // A weight fixed at the starts is wrong for rows that move by
        // orders of magnitude, as a water pipe's do, so the road has a
        // ceiling of its own and is taken only where the plain Newton
        // has no answer.
        let newton = |mut y: Vec<f64>,
                      skip: &[usize],
                      scaled: bool,
                      values: &mut Vec<f64>,
                      derivatives: &mut Vec<f64>,
                      alg_guess: &mut Vec<f64>|
         -> Result<NewtonAnswer, SimError> {
            let mut last_f: Option<Vec<f64>> = None;
            let mut same_f = 0usize;
            let mut weights: Option<Vec<f64>> = None;
            let mut last_weighed = f64::INFINITY;
            let iterations = if scaled { INIT_SCALED_ITERATIONS } else { 50 };
            for _ in 0..iterations {
                let full = residual(&y, values, derivatives, alg_guess)?;
                let f = without_row(&full, skip);
                if let Some(most) = stall_after {
                    if last_f.as_ref() == Some(&f) {
                        same_f += 1;
                    } else {
                        same_f = 0;
                    }
                    if same_f >= most {
                        return err(
                            "initialization did not converge in 50 Newton iterations".to_string()
                        );
                    }
                    last_f = Some(f.clone());
                }
                let held_guess = alg_guess.clone();
                let mut jac = vec![vec![0.0; n]; full.len()];
                for j in 0..n {
                    // On the scaled road the step is relative to the
                    // unknown itself, so that a time constant of 4e-6 s
                    // is not moved by a tenth of itself to read its slope.
                    let mut h = if scaled && y[j] != 0.0 {
                        1e-7 * y[j].abs()
                    } else {
                        1e-7 * (1.0 + y[j].abs())
                    };
                    let mut probe = y.clone();
                    probe[j] += h;
                    if !drift_guess {
                        alg_guess.clone_from(&held_guess);
                    }
                    let mut fp = residual(&probe, values, derivatives, alg_guess)?;
                    // A swapped row reads a balance through the inner blocks,
                    // and a step of 1e-7 relative is finer than what those
                    // blocks are solved to: in `TestWaterPumpStorage` the
                    // column of the volume's `U` came back exactly zero and
                    // the start was refused as not pinning `U` down, where at
                    // 1e-3 the column reads -0.09 (m350). The same cure the
                    // inner blocks take for a column below what the residual
                    // resolves: move further, up to 1e-3, and keep what the
                    // longer step answers only if twice the distance gives
                    // the same slope - a coefficient that is a fact, not a
                    // fact about the step.
                    //
                    // Not only a swapped row: an outer probe of a dead
                    // initialization column is swallowed by the tolerance
                    // of any inner block, and `AmplifierWithOpAmpDetailed`
                    // and both `ReferenceAir.MoistAir` examples were refused
                    // as singular for a column the longer step reads (m782).
                    // `OXIDELICA_NO_INIT_LONG_STEP` restores the old gate,
                    // swapped rows only, and the old slope test without
                    // the noise floor.
                    let long_step = std::env::var_os("OXIDELICA_NO_INIT_LONG_STEP").is_none();
                    if any_swapped || long_step {
                        let base = h;
                        let ceiling = 1e-3 * (1.0 + y[j].abs());
                        // A longer step the equations cannot answer leaves
                        // the column as the base step read it.
                        let mut answered = true;
                        while answered && h < ceiling && fp.iter().zip(&full).all(|(a, b)| a == b) {
                            let mut probe = y.clone();
                            probe[j] += h * 100.0;
                            if !drift_guess {
                                alg_guess.clone_from(&held_guess);
                            }
                            match residual(&probe, values, derivatives, alg_guess) {
                                Ok(longer) => {
                                    h *= 100.0;
                                    fp = longer;
                                }
                                Err(_) => answered = false,
                            }
                        }
                        if h > base {
                            let mut farther = y.clone();
                            farther[j] += 2.0 * h;
                            if !drift_guess {
                                alg_guess.clone_from(&held_guess);
                            }
                            let steady = match residual(&farther, values, derivatives, alg_guess) {
                                Ok(ff) => fp.iter().zip(&ff).zip(&full).all(|((near, far), at)| {
                                    let a = (near - at) / h;
                                    let b = (far - at) / (2.0 * h);
                                    // A row that moved by a few ulps of
                                    // its own value at both distances is
                                    // noise, not a slope: a balance near
                                    // 1e5 shifted by one ulp reads two
                                    // different "slopes" and would turn the
                                    // column back to zero.
                                    let floor = 64.0 * f64::EPSILON * at.abs() + 1e-10;
                                    let flicker = long_step
                                        && (near - at).abs() <= floor
                                        && (far - at).abs() <= floor;
                                    flicker || (a - b).abs() <= 0.25 * a.abs().max(b.abs())
                                }),
                                Err(_) => false,
                            };
                            if !steady {
                                fp.clone_from(&full);
                            }
                        }
                        let _ = self.walked.complaint();
                    }
                    for (i, row) in jac.iter_mut().enumerate() {
                        row[j] = (fp[i] - full[i]) / h;
                    }
                }
                // The rows Newton works on: every condition but the one left
                // out, which is carried beside them so that whoever left it
                // out can ask whether it holds at the answer.
                let mut used = without_row(&jac, skip);
                if scaled && weights.is_none() {
                    weights = Some(
                        used.iter()
                            .map(|row| {
                                let terms: f64 = row
                                    .iter()
                                    .zip(&y)
                                    .map(|(slope, at)| (slope * at).abs())
                                    .sum();
                                if terms.is_finite() && terms > 0.0 {
                                    1.0 / terms
                                } else {
                                    1.0
                                }
                            })
                            .collect(),
                    );
                }
                let solved = f.iter().zip(&used).all(|(r, row)| holds(*r, row, &y));
                if solved {
                    // Satisfied is not the same as determined: a singular
                    // Jacobian means the equations leave a whole family of
                    // starting points and this one is just the guess.
                    let probe = vec![1.0; n];
                    if solve_linear(&mut used.clone(), &probe).is_none() {
                        return err(format!(
                            "the initialization problem is satisfied but not determined: the \
                         equations leave a family of starting points, free along [{}], and \
                         this one is only the guess",
                            self.unpinned_names(&mut used, unsettled).join(", "),
                        ));
                    }
                    return Ok(NewtonAnswer {
                        y,
                        residual: full,
                        jacobian: jac,
                    });
                }
                let Some(step) = solve_linear(&mut used.clone(), &f) else {
                    return err(format!(
                        "the initialization problem is singular: the Newton step does not solve, \
                     because its equations do not pin down [{}]",
                        self.unpinned_names(&mut used, unsettled).join(", "),
                    ));
                };
                // A full step whose point is outside what the equations can
                // answer is halved until it is inside. A litre of water is
                // stiff enough that the step on its mass is 2.6e13 Pa per
                // kilogram, and `TestWaterPumpStorage` takes it whole onto a
                // pressure IF97 answers NaN for; halved, the initialization
                // settles at 1.426e5 Pa, which is the pump's physical outlet
                // pressure, where the whole step had left it at its start
                // value of 7.0e5. Only a refusal of the domain is halved:
                // an inner block that was evaluated and did not converge has
                // said something about the model, and halving on that too
                // cost three water models half an hour each for nothing
                // (m348). `OXIDELICA_NO_INIT_DOMAIN_HALVING=1` takes the
                // step whole, so that one binary gives both numbers.
                let mut lambda = 1.0;
                if !init_domain_halving_off() {
                    // Where a steady row was swapped, an inner block that
                    // did not converge at the trial is halved on as well: the
                    // first step from a start far off the steady point breaks
                    // the pipe's density loop of `Air0` with "do not bracket"
                    // while a shorter one does not, and the iterate climbs out
                    // of the corner in a handful of steps (m350). Only there,
                    // because anywhere else it cost three water models half an
                    // hour each for nothing, and only to 2^-16, below which
                    // the step is taken and its refusal stands.
                    let mut steady_halvings = 0;
                    for _ in 0..INIT_DOMAIN_HALVINGS {
                        let trial: Vec<f64> =
                            y.iter().zip(&step).map(|(at, s)| at - lambda * s).collect();
                        let held = alg_guess.clone();
                        // A trial that was refused can leave a walked body's
                        // reason behind, and a block that then converges at
                        // the next, shorter trial hands that reason on as
                        // its own: in the pump the half step converged at
                        // 1.17e5 Pa and was refused with the `tsat` of the
                        // whole step's -4.6e5. What a discarded trial left
                        // is about a point nobody goes to.
                        let _ = self.walked.complaint();
                        let outside = match residual(&trial, values, derivatives, alg_guess) {
                            Ok(f) => f.iter().any(|r| !r.is_finite()),
                            Err(refusal) if refusal.outside_the_domain() => true,
                            Err(_) if any_swapped && steady_halvings < INIT_STEADY_HALVINGS => {
                                steady_halvings += 1;
                                true
                            }
                            Err(_) => false,
                        };
                        *alg_guess = held;
                        if !outside {
                            break;
                        }
                        lambda *= 0.5;
                    }
                }
                // The scaled road takes a step only as far as the weighed
                // residual falls, halving from wherever the domain left it.
                if let Some(weights) = weights.as_ref() {
                    let weighed = |f: &[f64]| {
                        f.iter()
                            .zip(weights)
                            .map(|(r, w)| (r * w) * (r * w))
                            .sum::<f64>()
                            .sqrt()
                    };
                    let here = weighed(&f);
                    // A road that is converging halves its weighed residual
                    // at every step: the lightning sources fall by 0.39 or
                    // better each time, to the root. One that does not has
                    // stopped being this road's model, and the steps left of
                    // its ceiling would be paid for nothing - `SeriesPipes13`
                    // sat at 3.48e-6 for six iterations of thirty seconds
                    // with its plain residual climbing from 2.3e9 to 2.8e9.
                    if here > INIT_SCALED_FALL * last_weighed {
                        return err(format!(
                            "the scaled initialization stopped falling at {here:e}"
                        ));
                    }
                    last_weighed = here;
                    for _ in 0..INIT_DOMAIN_HALVINGS {
                        let trial: Vec<f64> =
                            y.iter().zip(&step).map(|(at, s)| at - lambda * s).collect();
                        let held = alg_guess.clone();
                        let falls = match residual(&trial, values, derivatives, alg_guess) {
                            Ok(at) => weighed(&without_row(&at, skip)) < here,
                            Err(_) => false,
                        };
                        let _ = self.walked.complaint();
                        *alg_guess = held;
                        if falls {
                            break;
                        }
                        lambda *= 0.5;
                    }
                }
                for j in 0..n {
                    y[j] -= lambda * step[j];
                }
                if y.iter().any(|value| !value.is_finite()) {
                    return err("initialization diverged".to_string());
                }
            }
            if scaled {
                return err(format!(
                    "the scaled initialization did not converge in {INIT_SCALED_ITERATIONS} \
                     iterations"
                ));
            }
            err("initialization did not converge in 50 Newton iterations".to_string())
        };
        // The plain Newton first, exactly as before, and the scaled road
        // only where it refused or answered with a point the run cannot
        // begin from. Taken first, the scaled road starts a
        // machine that solves either way a rounding's width elsewhere:
        // `IMC_DCBraking` initialized to the same root within 1e-14 and
        // its run drifted by 2.5e-7 of a voltage's scale over a second
        // (m385), a model that runs moving for a model that did not. In
        // this order nothing the plain road solves can move, and where
        // both refuse the plain road's words are the ones that stand.
        // `OXIDELICA_NO_INIT_FROZEN_SCALE=1` takes the plain road alone,
        // so that one binary gives both numbers.
        let scaled_off =
            std::env::var("OXIDELICA_NO_INIT_FROZEN_SCALE").is_ok_and(|said| said == "1");
        let newton = |y: Vec<f64>,
                      skip: &[usize],
                      values: &mut Vec<f64>,
                      derivatives: &mut Vec<f64>,
                      alg_guess: &mut Vec<f64>|
         -> Result<NewtonAnswer, SimError> {
            let held_values = values.clone();
            let held_derivatives = derivatives.clone();
            let held_alg = alg_guess.clone();
            // An answer is one the run can begin from: the assertions,
            // the declared `min` and `max` among them, hold there. The
            // double-exponential source's plain road converges to `eta =
            // -1.2e-18` with `tau1 = tau2`, a family on which every row
            // holds and the pulse is `0/0`, and the library declares
            // `eta(min = small)` precisely to rule it out; the run then
            // stopped on that assertion at t = 0 (m385). Such an answer
            // is the plain road's refusal in all but name, and the other
            // road is tried.
            let admissible = |found: &NewtonAnswer,
                              values: &mut Vec<f64>,
                              derivatives: &mut Vec<f64>,
                              alg_guess: &mut Vec<f64>|
             -> bool {
                // A reason a walked body left behind belongs to whoever
                // reads it next, as it did before this check existed; the
                // answer is then taken as the plain road gave it.
                if self.walked.troubled() {
                    return true;
                }
                let mut at = alg_guess.clone();
                let evaluated = residual(&found.y, values, derivatives, &mut at).is_ok();
                let _ = self.walked.complaint();
                evaluated && self.check_asserts(0.0, values).is_ok()
            };
            let plain = newton(y.clone(), skip, false, values, derivatives, alg_guess);
            if scaled_off {
                return plain;
            }
            if let Ok(found) = &plain {
                let mut probe_values = values.clone();
                let mut probe_derivatives = derivatives.clone();
                if admissible(found, &mut probe_values, &mut probe_derivatives, alg_guess) {
                    return plain;
                }
            }
            let _ = self.walked.complaint();
            {
                let mut tried_values = held_values;
                let mut tried_derivatives = held_derivatives;
                let mut tried_alg = held_alg;
                // What the scaled road finds is where the plain Newton
                // starts, not the answer: whether a point is solved is
                // judged by the plain road's own slopes. The relative step
                // reads a jump as a slope of 1e13, against which a
                // residual of 10 passes for rounding, and a start that
                // satisfies nothing would be taken as one that does.
                if let Ok(found) = newton(
                    y.clone(),
                    skip,
                    true,
                    &mut tried_values,
                    &mut tried_derivatives,
                    &mut tried_alg,
                ) {
                    let _ = self.walked.complaint();
                    if let Ok(found) = newton(
                        found.y,
                        skip,
                        false,
                        &mut tried_values,
                        &mut tried_derivatives,
                        &mut tried_alg,
                    ) {
                        let mut probe_values = tried_values.clone();
                        let mut probe_derivatives = tried_derivatives.clone();
                        if admissible(
                            &found,
                            &mut probe_values,
                            &mut probe_derivatives,
                            &mut tried_alg,
                        ) {
                            *values = tried_values;
                            *derivatives = tried_derivatives;
                            *alg_guess = tried_alg;
                            return Ok(found);
                        }
                    }
                }
                let _ = self.walked.complaint();
            }
            plain
        };

        let answer = match one_over {
            None => match surplus {
                None => newton(y, &[], &mut values, &mut derivatives, &mut alg_guess)?,
                Some((left_out, refusal)) => {
                    let found = newton(y, &left_out, &mut values, &mut derivatives, &mut alg_guess)
                        .map_err(|SimError(why, kind)| {
                            SimError(format!("{refusal}; without the surplus: {why}"), kind)
                        })?;
                    let broken: Vec<String> = left_out
                        .iter()
                        .filter(|row| {
                            !holds(found.residual[**row], &found.jacobian[**row], &found.y)
                        })
                        .map(|row| {
                            self.condition_name(initial_equations, &demoted_fixed, fixed, *row)
                        })
                        .collect();
                    if !broken.is_empty() {
                        return err(format!(
                            "{refusal}; solved without the conditions that claim no unknown, \
                             the start does not hold {}",
                            broken.join(", ")
                        ));
                    }
                    found
                }
            },
            Some(refusal) => {
                // Each condition is left out in turn, the lowest first,
                // and the first square system whose answer satisfies the
                // one left out is the start: the order is fixed so that
                // two runs of one model leave out the same condition.
                // Where none does, the refusal names the condition whose
                // absence came closest and what it was left at, so a
                // section that is wrong says where it is wrong.
                let rows = conditions + pinned;
                let mut closest: Option<(usize, f64, f64)> = None;
                let mut failed: Vec<String> = Vec::new();
                let mut kept = None;
                for skip in 0..rows {
                    let mut tried_values = values.clone();
                    let mut tried_alg = alg_guess.clone();
                    let _ = self.walked.complaint();
                    let found = match newton(
                        y.clone(),
                        &[skip],
                        &mut tried_values,
                        &mut derivatives,
                        &mut tried_alg,
                    ) {
                        Ok(found) => found,
                        Err(refusal) => {
                            failed.push(format!(
                                "without {}: {}",
                                self.condition_name(initial_equations, &demoted_fixed, fixed, skip),
                                refusal.0
                            ));
                            continue;
                        }
                    };
                    let left = found.residual[skip];
                    let row = &found.jacobian[skip];
                    if holds(left, row, &found.y) {
                        kept = Some((skip, found));
                        break;
                    }
                    let scale: f64 = row
                        .iter()
                        .zip(&found.y)
                        .map(|(slope, at)| (slope * at).abs())
                        .sum();
                    if closest.is_none_or(|(_, _, had)| left.abs() < had) {
                        closest = Some((skip, left, scale));
                    }
                }
                match kept {
                    Some((_, found)) => found,
                    None => {
                        let _ = self.walked.complaint();
                        return err(match closest {
                            Some((skip, left, scale)) => format!(
                                "{refusal}; with any one condition left out the rest have a \
                                 start the one left out does not hold at - the nearest is \
                                 {}, off by {left:e} against terms of {scale:e}, where a \
                                 relative 1e-12 holds",
                                self.condition_name(initial_equations, &demoted_fixed, fixed, skip),
                            ),
                            None => format!(
                                "{refusal}; with any one condition left out the rest have no \
                                 start either ({})",
                                failed.join("; ")
                            ),
                        });
                    }
                }
            }
        };
        let mut y = answer.y;
        // The states go back as the point the run begins from; a
        // parameter solved for is a parameter from here on, so its slot
        // holds the answer for the whole run and the reported value is
        // the one that was solved.
        for ((name, slot), value) in unsettled.iter().zip(&y[states..]) {
            self.values_template[*slot] = *value;
            if let Some(entry) = self.parameters.iter_mut().find(|(had, _)| had == name) {
                entry.1 = *value;
            }
        }
        y.truncate(states);
        self.initial = y;
        self.init_guess = Some(alg_guess);
        Ok(())
    }

    /// The condition at `row` of the residual an initialisation solves,
    /// in the words a reader can find it by: the written equation, the
    /// declaration demoted beside them, or the pinned start.
    fn condition_name(
        &self,
        written: &[EquationItem],
        demoted: &[(usize, f64)],
        fixed: &[bool],
        row: usize,
    ) -> String {
        if let Some(equation) = written.get(row) {
            return format!(
                "initial equation {} `{} = {}`",
                row + 1,
                expression_text(&equation.lhs),
                expression_text(&equation.rhs)
            );
        }
        let row = row - written.len();
        if let Some((index, value)) = demoted.get(row) {
            let name = self.algebraics.get(*index).map_or("?", String::as_str);
            return format!("the fixed start `{name} = {value}`");
        }
        let row = row - demoted.len();
        let state = fixed
            .iter()
            .enumerate()
            .filter(|(_, pinned)| **pinned)
            .nth(row)
            .and_then(|(index, _)| self.states.get(index));
        match state {
            Some(name) => format!("the fixed start of `{name}`"),
            None => format!("condition {}", row + 1),
        }
    }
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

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
use names::names_as_written;
use plan::derivatives::at_the_start;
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

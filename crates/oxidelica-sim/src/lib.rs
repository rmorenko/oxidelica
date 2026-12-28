//! oxidelica-sim — compiles a flat model into an executable form and
//! integrates it (adaptive Dormand-Prince by default, RK4 optional).
//!
//! State equations must isolate `der(x)` on one side; algebraic
//! equations are general — a bipartite matcher pairs them with
//! unknowns, explicit assignments evaluate directly and simultaneous
//! blocks are solved by Newton iteration.

#![deny(missing_docs)]

use oxidelica_parser::{
    operator_name, BinOp, Causality, ClassDef, Component, EquationItem, Expr, Model, RelOp,
    Statement, Variability, WhenAction, WhenBranch, WhenClause,
};
use std::collections::HashMap;
use std::fmt;

mod code;
mod compile;
mod continuation;
mod derived;
mod events;
mod hidden;
mod linear;
mod result;
mod sensitivity;
mod solvers;
mod symbolic;
#[cfg(test)]
mod tests;
mod walk;

/// `OXIDELICA_SILENT_CHAIN` reads a start-less state through a chain
/// of start-less names, up to four equations deep, where by default
/// the reading reaches one equation. The chain is off by default: it
/// let two pipes into an initial residual that costs minutes and is
/// refused at the end all the same. The code stays for a narrower
/// reach later. The Newton budget does not follow the switch.
pub(crate) fn silent_chain_enabled() -> bool {
    #[cfg(test)]
    if tests::SILENT_CHAIN_HERE.with(std::cell::Cell::get) {
        return true;
    }
    std::env::var_os("OXIDELICA_SILENT_CHAIN").is_some()
}

/// The silent chain through plain arithmetic only, on by default;
/// `OXIDELICA_NO_ARITHMETIC_CHAIN` keeps the reach of one equation.
pub(crate) fn arithmetic_chain_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_ARITHMETIC_CHAIN").is_none()
}

/// Positive integral parameter exponents use the polynomial rate;
/// `OXIDELICA_NO_PARAM_EXPONENT` restores the literal-only rule.
pub(crate) fn param_exponent_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_PARAM_EXPONENT").is_none()
}

pub use compile::{
    compile, compile_with_state_swap, lower_the_ceiling_here, refuse_when_still_here, CeilingGuard,
    WhenStillGuard,
};

use code::*;
use compile::*;
use continuation::*;
use hidden::hidden_constraint_enabled;
use linear::*;
use sensitivity::*;
use symbolic::*;

/// A compilation or simulation error.
#[derive(Debug)]
pub struct SimError(pub String, pub(crate) Refusal);

/// What kind of refusal an error is, where the run needs to tell kinds
/// apart without reading the wording of the message.
///
/// Most refusals are only ever reported, and are `Plain`. Two are known
/// to be the point a stage of a step was taken at rather than the model:
/// a stage too long for a stiff state puts a state where the run never
/// goes, and asked about there the library or the block refuses. A
/// shorter step does not go there, and measured on the bracket the
/// accepted points of the shorter steps agree with a run at a hundred
/// times tighter tolerance to seven digits (`TestJunctionVolume`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Anything not named below.
    Plain,
    /// Raised by an `assert` or `Streams.error` of a walked body and not
    /// yet claimed by the body whose statement it was. Claimed, it
    /// becomes one of the kinds below or `Plain`; it never reaches a
    /// solver unclaimed.
    Raised,
    /// `Modelica.Math.Nonlinear.solveOneNonlinearEquation` refused a
    /// bracket that does not hold a root.
    Unbracketed,
    /// An algebraic loop with a solution on either side of an unknown
    /// and nothing to say which was meant.
    EitherSide,
    /// An algebraic loop whose Newton matrix is singular where a step
    /// put it. Mended by a shorter step in the implicit solver only: a
    /// step of 1e-3 from rest walks the floating star of a thyristor
    /// bridge to 1e13 volts, where its loop has no slope left, and a
    /// quarter of that step does not go there
    /// (`ThyristorBridge2mPulse_RLV`). If no shorter step mends it, the
    /// run ends on this refusal, in its own words.
    Singular,
    /// An algebraic loop whose Newton iteration ran out of iterations or
    /// of a direction that descends. Mended by a shorter step in the
    /// implicit solver only, as `Singular` is, and for the same kind of
    /// reason: an ideal diode bridge one step past a commutation is
    /// asked, at the whole step, for a mode whose currents are 1.8e6
    /// amperes, and the block stalls there where a step a quarter as
    /// long does not go (`PolyphaseRectifier`).
    Unconverged,
    /// The point asked about is outside what the equations can answer:
    /// a function body refused its arguments in its own words (`IF97
    /// medium function tsat called with too low pressure`), or a block
    /// came out NaN before its first Newton step. Nothing is said about
    /// the model, only about where it was asked; the initialization
    /// takes it as a step too long (see `initialize`), and everywhere
    /// else it is reported as `Plain` would be.
    Outside,
}

impl SimError {
    /// Whether a shorter step is the answer to this refusal of a stage,
    /// rather than the end of the run. See [`Refusal`].
    pub(crate) fn smaller_step_mends(&self) -> bool {
        matches!(self.1, Refusal::Unbracketed | Refusal::EitherSide)
    }

    /// Whether the implicit solver takes this refusal for a step too
    /// long rather than the end of the run. See [`Refusal::Singular`].
    pub(crate) fn implicit_step_mends(&self) -> bool {
        self.smaller_step_mends()
            || (self.1 == Refusal::Singular
                && std::env::var_os("OXIDELICA_NO_SINGULAR_REJECT").is_none())
            || (self.1 == Refusal::Unconverged
                && std::env::var_os("OXIDELICA_NO_UNCONVERGED_REJECT").is_none())
            // A block that stepped outside its medium on a step too long
            // for a stiff state: a pipe of one node in water asks a
            // pressure change of millions of pascals for a small residual
            // in mass, and a shorter step is what keeps it in range.
            // Off by default: on the Newton direction row it turns
            // refusals of 9 s into runs of 231 s to over 1200 s, and its
            // price on models that already run is not measured.
            || (self.1 == Refusal::Outside
                && std::env::var_os("OXIDELICA_OUTSIDE_MENDS").is_some())
    }

    /// Whether the refusal is about the point rather than the model:
    /// see [`Refusal::Outside`].
    pub(crate) fn outside_the_domain(&self) -> bool {
        self.1 == Refusal::Outside
    }

    /// Whether the explicit solver hands an `Auto` run over to the
    /// implicit one on this refusal of a stage. `edge` is the
    /// reading of `OXIDELICA_EDGE_HANDOFF`, on by default once the
    /// explicit solver has taken a step: with it an `Outside` refusal is
    /// handed over too, because a stage of an explicit step that leaves
    /// what a medium can answer is the stage being too long for a stiff
    /// state, and the implicit solver does not ask there
    /// (`TestWaterPumpPowerCharacteristic`, `TestWaterPumpCheckValve`:
    /// IF97 refused a stage at a hundred times the state's range).
    pub(crate) fn hands_to_implicit(&self, edge: bool) -> bool {
        self.implicit_step_mends() || (edge && self.outside_the_domain())
    }

    /// The same refusal saying something else.
    pub(crate) fn reworded(self, message: String) -> Self {
        SimError(message, self.1)
    }
}

impl From<String> for SimError {
    fn from(message: String) -> Self {
        SimError(message, Refusal::Plain)
    }
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for SimError {}

/// Where a refusal was made, when the run was asked for it.
///
/// A message says what was wrong with the model; it does not say which
/// of the several places that could have raised it did. Finding that
/// out meant a debugger, and a debugger on this codebase reads `String`
/// and `Expr` as addresses - it answers "where" well and "what" not at
/// all, which is the wrong half. `OXIDELICA_WHERE=1` puts the file and
/// line on the message and answers the half a debugger was wanted for,
/// on every platform and without one.
#[track_caller]
fn err<T>(message: impl Into<String>) -> Result<T, SimError> {
    err_of(Refusal::Plain, message)
}

/// A refusal of a kind the run tells apart; see [`Refusal`].
#[track_caller]
fn err_of<T>(kind: Refusal, message: impl Into<String>) -> Result<T, SimError> {
    let message = message.into();
    let message = match std::env::var_os("OXIDELICA_WHERE").is_some() {
        true => {
            let at = std::panic::Location::caller();
            format!("{message} [{}:{}]", at.file(), at.line())
        }
        false => message,
    };
    Err(SimError(message, kind))
}

/// Integration method used by [`CompiledModel::simulate`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SolverMethod {
    /// Start explicit and watch: a problem whose step size is limited by
    /// stability rather than accuracy is handed to the implicit solver
    /// instead (default).
    #[default]
    Auto,
    /// Adaptive Dormand-Prince 5(4) with error control.
    Dopri45,
    /// Classic fixed-step RK4.
    Rk4,
    /// Variable-order variable-step BDF: implicit, for stiff systems.
    Bdf,
}

impl SolverMethod {
    /// Parse a method name (CLI and IDE selectors).
    pub fn from_name(name: &str) -> Option<SolverMethod> {
        match name {
            "auto" => Some(SolverMethod::Auto),
            "dopri" | "dopri45" => Some(SolverMethod::Dopri45),
            "rk4" => Some(SolverMethod::Rk4),
            "bdf" => Some(SolverMethod::Bdf),
            _ => None,
        }
    }

    /// Short name of the method.
    pub fn name(self) -> &'static str {
        match self {
            SolverMethod::Auto => "auto",
            SolverMethod::Dopri45 => "dopri45",
            SolverMethod::Rk4 => "rk4",
            SolverMethod::Bdf => "bdf",
        }
    }
}

/// One step of the algebraic evaluation plan, in the form the compiler
/// builds it: expressions with names.
#[derive(Debug)]
enum PlanStage {
    /// An explicit assignment: `algebraics[var] := expr`.
    Explicit {
        /// Index of the assigned variable in `algebraics`.
        var: usize,
        /// The assigned expression.
        expr: Expr,
    },
    /// A simultaneous block. Newton iterates only on the torn
    /// unknowns; the rest are recovered by explicit assignments in
    /// dependency order, which keeps the Jacobian small.
    Implicit {
        /// All unknowns of the block (indices into `algebraics`).
        vars: Vec<usize>,
        /// Torn unknowns Newton actually iterates on.
        torn: Vec<usize>,
        /// Inner explicit assignments in evaluation order.
        inner: Vec<(usize, Expr)>,
        /// Residual equations matched to the torn unknowns.
        residuals: Vec<(Expr, Expr)>,
    },
}

/// One step of the plan as a run executes it: the same shape with the
/// names resolved to slots and the expressions compiled.
#[derive(Debug)]
enum AlgStage {
    /// An explicit assignment into a slot.
    Explicit {
        /// Index of the assigned variable in `algebraics`.
        var: usize,
        /// What to evaluate.
        code: Code,
        /// The assignment as the flat model spells it, its divisors
        /// and the names it reads: what a refusal further on needs to
        /// follow a value that is not a number back to the quotient
        /// that produced it.
        source: String,
        divisors: Vec<(String, Code)>,
        reads: Vec<(String, Slot)>,
    },
    /// A simultaneous block, iterated on the torn unknowns.
    Implicit {
        /// All unknowns of the block (indices into `algebraics`).
        vars: Vec<usize>,
        /// Torn unknowns Newton iterates on.
        torn: Vec<usize>,
        /// Inner explicit assignments in evaluation order.
        inner: Vec<(usize, Code)>,
        /// Residuals matched to the torn unknowns.
        residuals: Vec<(Code, Code)>,
        /// Each residual as the flat model spells it, so a refusal
        /// about one names the equation rather than its number.
        residual_sources: Vec<String>,
        /// Each inner assignment as the flat model spells it, for the
        /// same reason: a value inside a torn block that is not a
        /// number was written by one of these, and naming the unknown
        /// alone leaves the reader to guess which.
        inner_sources: Vec<String>,
        /// The divisors each inner assignment divides by, as the flat
        /// model spells them and compiled. When an inner value is not
        /// a number at the first evaluation, a divisor that came to
        /// zero is the culprit, and naming it is the difference
        /// between a refusal that points at a page of NaN and one
        /// that points at the quotient - `-icBD/cc.cBD` with a
        /// modelcard that set the capacitance to nothing.
        inner_divisors: Vec<Vec<(String, Code)>>,
        /// The names each inner assignment reads that the block does
        /// not compute itself, against their slots: a first fault that
        /// is no zero divisor came in through one of these.
        inner_reads: Vec<Vec<(String, Slot)>>,
        /// The names each residual reads that are not unknowns of the
        /// block, against the slots they are read from.
        ///
        /// A block with no inner assignments has nothing of its own to
        /// blame when its residual is not a number, and the refusal
        /// then says only that the residual could not be evaluated -
        /// which is the sharp-edged orifice's whole complaint about a
        /// page of arithmetic. What it reads is the other place the
        /// fault can have entered.
        residual_reads: Vec<Vec<(String, Slot)>>,
    },
}

/// A `when` clause with its conditions and targets resolved.
#[derive(Debug)]
struct CompiledWhen {
    /// Branches in source order; `elsewhen` gives them priority.
    branches: Vec<CompiledBranch>,
}

/// One branch of a compiled `when`.
#[derive(Debug)]
struct CompiledBranch {
    /// Fires on the false-to-true edge of this.
    condition: Code,
    /// What it does when it fires.
    actions: Vec<CompiledAction>,
}

/// What a branch does, with names already turned into positions.
#[derive(Debug)]
enum CompiledAction {
    /// End the run with a message.
    Terminate(String),
    /// Restart a state, by index, from a new value.
    Reinit(usize, Code),
    /// Give a discrete variable, by index, a new value.
    Assign(usize, Code),
    /// Check that something holds at the moment the event fires, and
    /// stop the run with the message where it does not. A check among
    /// the equations is made at every step; this one is made when the
    /// event happens, which is what a model means by writing it here.
    Assert(Code, String, Reads),
}

/// One `delay(u, T)`: where its value is read from, what to remember,
/// and how far back to look.
#[derive(Debug)]
struct CompiledDelay {
    /// The slot the delayed value is written into before each point.
    slot: Slot,
    /// The expression whose past is being kept.
    source: Code,
    /// How far back to look.
    seconds: f64,
}

/// One `spatialDistribution(...)`: a profile carried along a
/// coordinate, and the two slots the run reads it from.
///
/// The memory is the same shape as a delay's - a rising sequence of
/// (key, value) - but the key is a position rather than a time. The
/// key that makes both directions the same shape is `k = x - ξ`: a
/// value keeps its key while the coordinate moves, which is precisely
/// what being carried along means. The pipe is then the window
/// `k ∈ [x - 1, x]`, its two ends are the two slots, and whichever end
/// the flow enters by is the one being written.
#[derive(Debug)]
struct CompiledTransport {
    /// The profile at ξ = 0, which is `k = x`.
    at_zero_slot: Slot,
    /// The profile at ξ = 1, which is `k = x - 1`.
    at_one_slot: Slot,
    /// What enters at ξ = 0, and at ξ = 1.
    in0: Code,
    /// See [`CompiledTransport::in0`].
    in1: Code,
    /// The integral of the velocity.
    x: Code,
    /// Which way it is going, as 1.0 or 0.0.
    positive: Code,
    /// The profile the run starts from, as (position, value) pairs
    /// already turned into entry coordinates once `x` is known.
    initial: Vec<(f64, f64)>,
}

/// A model reduced to "states plus ordered algebraic assignments".
#[derive(Debug)]
pub struct CompiledModel {
    /// Model name.
    pub name: String,
    /// Evaluated parameter and constant values, sorted by name.
    pub parameters: Vec<(String, f64)>,
    /// State names (defines the order of the state vector `y`).
    pub states: Vec<String>,
    /// Initial state values.
    pub initial: Vec<f64>,
    /// Right-hand side of each state, compiled.
    derivatives: Vec<Code>,
    /// The value array as a run starts it: parameters in place, the
    /// rest zero.
    values_template: Vec<f64>,
    /// Slot of each state, algebraic and discrete variable, in the order
    /// of the lists that name them.
    state_slots: Vec<Slot>,
    /// See [`CompiledModel::state_slots`].
    algebraic_slots: Vec<Slot>,
    /// The algebraics worth reporting, with their slots: the dummy
    /// derivatives of demoted states are solver bookkeeping whose very
    /// names change with the selection, so they stay out of the rows.
    output_algebraics: Vec<(String, Slot)>,
    /// See [`CompiledModel::state_slots`].
    discrete_slots: Vec<Slot>,
    /// The equations that say what a discrete-valued name is, with the
    /// slot each one writes: `off = s < 0` of an ideal switch. They
    /// are asked once a round of the event iteration, in the order
    /// they were written, so that a later one sees what an earlier one
    /// settled - and a value that changes asks for another round.
    discrete_definitions: Vec<(Slot, Code)>,
    /// The slot a variable is read from, paired with the slot holding
    /// what it was when the event began. Not one per `when` target:
    /// a Boolean or an Integer is discrete-valued whatever assigns it,
    /// so `pre` reaches it too and it needs a slot of its own here.
    pre_slots: Vec<(Slot, Slot)>,
    /// The name of each pair of [`CompiledModel::pre_slots`], in the
    /// same order, so that an event that will not come to rest can
    /// say which value would not catch up with its `pre`.
    pre_names: Vec<String>,
    /// Slot of the flag raised during the initial event.
    initial_slot: Slot,
    /// Slot of `$terminal`, raised once the run reaches its stop time.
    terminal_slot: Slot,
    /// The delayed expressions, each with the slot its value is read
    /// from and how far back it looks.
    delays: Vec<CompiledDelay>,
    /// What each delayed expression has been, kept as the run goes.
    /// Only the run touches it, and a run has the model to itself.
    history: std::cell::RefCell<Vec<Vec<(f64, f64)>>>,
    /// The `spatialDistribution` operators, and the profile each one
    /// carries. Kept beside the delays, and for the same reason.
    transports: Vec<CompiledTransport>,
    /// See [`CompiledModel::transports`].
    profiles: std::cell::RefCell<Vec<Vec<(f64, f64)>>>,
    /// Slot of the flag raised by each `sample(...)` source.
    sample_slots: Vec<Slot>,
    /// Every relation of `time` against a threshold known before the
    /// run - `time < 1` - with the slot holding its truth. The truth
    /// is held still between events and turned at a scheduled one,
    /// exactly on the threshold; see [`EventState::next_clock`].
    clocks: Vec<(f64, bool, Slot)>,
    /// Algebraic variables in evaluation order.
    pub algebraics: Vec<String>,
    /// Initial Newton guesses for algebraic variables (start attributes).
    algebraic_start: Vec<f64>,
    /// Where the initialisation left the algebraic unknowns, when it
    /// ran: the point the regularity check starts its blocks from, and
    /// the one a run's first event is taken again from when its start
    /// from the declared starts is refused.
    init_guess: Option<Vec<f64>>,
    /// Algebraic variables declared `fixed = true`: their start value is
    /// an initial condition, not a guess, so the solution must match it.
    fixed_starts: Vec<(String, usize, f64)>,
    /// Evaluation plan: explicit assignments and implicit Newton blocks.
    stages: Vec<AlgStage>,
    /// Simulation end time.
    pub stop_time: f64,
    /// Integration step (fixed step for RK4, output grid for Dopri45).
    pub step: f64,
    /// Relative tolerance for the adaptive solver.
    pub tolerance: f64,
    /// Selected integration method.
    pub method: SolverMethod,
    /// Where integration begins. Zero for a fresh run; a continuation
    /// after a state re-selection starts where the last segment stopped.
    start_time: f64,
    /// Whether this is a continuation: the initial event has already
    /// happened and `when` conditions resume from their current truth.
    resume: bool,
    /// Whether index reduction demoted any state. Only then can a
    /// stalled run be rescued by re-selecting the states.
    reselectable: bool,
    /// Sensitivity of each reduced constraint to its chosen victim and
    /// to the alternatives; see [`CompiledModel::selection_sound`].
    selection_monitor: Vec<(Weigh, Vec<Weigh>)>,
    /// The ratio of each monitor entry's own weight to its best
    /// alternative at the first check of this stretch of the run, which
    /// is what a later ratio is held against.
    selection_baselines: std::cell::RefCell<Vec<f64>>,
    /// One entry per run-time `if` equation: the conditions and the
    /// branch this compilation was made for. A branch that no longer
    /// holds means the model on hand is the wrong one for where the
    /// run has got to.
    mode_monitor: Vec<(Vec<Code>, usize)>,
    /// `assert` conditions with their messages: each must hold at every
    /// recorded point, or the run stops and says which one did not.
    /// Beside each, the names its condition reads and their slots, so
    /// that a check that fails says what the values were: a message
    /// joined with `String(T)` is made text before any value exists.
    asserts: Vec<(Code, String, Reads)>,
    /// The flat model this was compiled from, kept so a continuation
    /// can compile itself at a new point.
    flat: Model,
    /// Groups of state indices whose Jacobian columns can be probed
    /// together: no two columns of a group touch the same row, so one
    /// evaluation yields all of them. Empty when the structure was not
    /// worked out, which falls back to one column at a time.
    jacobian_groups: Vec<Vec<usize>>,
    /// Rows each column touches, in the same order as the states.
    jacobian_rows: Vec<Vec<usize>>,
    /// How far from the diagonal the Jacobian reaches, when that is
    /// little enough to be worth solving as a band.
    jacobian_band: Option<usize>,
    /// Discrete variables: they keep their value between events, so the
    /// continuous part sees them as knowns and only a `when` clause
    /// changes them.
    pub discretes: Vec<String>,
    /// `(start, interval)` of every `sample(...)` in the model. The
    /// solver steps exactly onto each occurrence and raises the matching
    /// `$sample` flag there.
    samples: Vec<(f64, f64)>,
    /// `when` clauses, compiled: conditions and the values they assign,
    /// with every target already resolved to its place.
    when_clauses: Vec<CompiledWhen>,
    /// The bodies this run walks, and where a walk leaves its reason
    /// when one fails.
    walked: std::sync::Arc<Walked>,
    /// Event indicators: expressions whose sign change marks an event.
    /// Built from every relation in the model, so switching branches of
    /// an `if` expression are located exactly, not stepped over.
    indicators: Vec<Code>,
    /// How many events one output interval may hold, and how many rows
    /// the run may write, before it is refused. Both are read from the
    /// environment once, when the model is compiled, so a caller that
    /// wants them raised says so and a run does not ask the world
    /// afresh on every point it records.
    pub max_events_one_interval: usize,
    /// See [`CompiledModel::max_events_one_interval`].
    pub max_rows: usize,
    /// How many Newton iterations one output interval may hold before
    /// the run is refused. See `MAX_NEWTON_ONE_INTERVAL`.
    pub max_newton_one_interval: usize,
    /// Where the current output interval of Newton work began, and
    /// how many iterations it has held so far. Only the run touches
    /// it, and a run has the model to itself.
    newton_window: std::cell::Cell<(f64, usize)>,
    /// How many Newton iterations the whole run may take before it is
    /// refused. Unbounded unless a caller sets it: a second attempt at
    /// a refused model is given a count rather than seconds, so that
    /// the desk and the build machine stop it at the same place.
    pub max_newton_total: usize,
    /// Newton iterations taken so far against `max_newton_total`.
    newton_total: std::cell::Cell<usize>,
    /// How many Newton iterations the run may take without reaching a
    /// time later than any it reached before. Unbounded unless a caller
    /// sets it, as the second attempt of `library check` does: a run
    /// that stands still for that long is crawling, not converging.
    pub max_newton_stalled: usize,
    /// The latest time any Newton iteration has been asked at, and how
    /// many iterations have been taken since it was first reached.
    newton_stall: std::cell::Cell<(f64, usize)>,
    /// How many bodies the run may walk without reaching a time later
    /// than any it reached before. Unbounded unless a caller sets it.
    /// Where a residual walks property functions, one Newton iteration
    /// can cost a thousand walks, and a window in iterations would not
    /// see the price of what it lets through.
    pub max_walks_stalled: u64,
    /// The walk count of this thread when the latest time was reached.
    walk_stall: std::cell::Cell<u64>,
    /// What the tolerance of an implicit block against its unknowns is
    /// multiplied by: one, except on the last road of the
    /// initialization (`compile::init::solve`).
    pub(crate) block_tightness: std::cell::Cell<f64>,
    /// Whether the run was found to creep, and what came of it.
    pub(crate) creep: std::cell::Cell<solvers::CreepHandoff>,
    /// The most Newton iterations any one output interval has held in
    /// this segment, for the instrument that chooses the ceiling.
    newton_peak: std::cell::Cell<(usize, f64)>,
    /// Whether the initialization is the one asking, and how each of
    /// its implicit blocks has fared across the entries it made, keyed
    /// by the block's first unknown. Not read under
    /// `OXIDELICA_NO_INIT_BLOCK_SYS`; see `solvers::StartStall`.
    pub(crate) start_stall:
        std::cell::RefCell<Option<std::collections::HashMap<usize, solvers::StartStall>>>,
    /// How many events of this segment changed something - a discrete
    /// value or a state through `reinit`. See `SimResult::events`.
    events_changed: std::cell::Cell<usize>,
}

/// What the adaptive solver came back with: either the finished run, or
/// the verdict that this problem belongs to the implicit solver.
enum AdaptiveOutcome {
    /// The run completed.
    Finished(SimResult),
    /// The step size was being held down by stability, not accuracy.
    Stiff,
    /// The step size sits just inside the limit of stability, never far
    /// enough past it to be called stiff, with thousands of such steps
    /// still to take. Worth an attempt by the implicit solver, and no
    /// more than an attempt.
    Creeping,
    /// The run cannot move past a point, and the model's states were
    /// chosen by a pivot that may simply no longer fit: the caller may
    /// re-select and continue from here.
    Stalled(Stall),
}

/// Where a run stopped making progress, with everything a continuation
/// needs.
struct Stall {
    /// The rows produced up to the stall, still worth keeping.
    partial: SimResult,
    /// The time reached.
    time: f64,
    /// The value of every variable there, by name.
    values: crate::compile::FxMap<String, f64>,
    /// Whether a run-time `if` equation changed branch, rather than
    /// the state selection going bad: a mode change is ordinary
    /// business and may happen as often as the model switches.
    mode_change: bool,
}

/// What the event machinery carries between events.
#[derive(Clone, Debug)]
struct EventState {
    /// Truth of every `when` branch as of the previous event.
    when_prev: Vec<Vec<bool>>,
    /// Next occurrence of each `sample(...)` source.
    next_sample: Vec<f64>,
    /// The threshold of each relation on `time` not yet passed, and
    /// infinity for one that has been. A relation `time < C` is not a
    /// crossing to be searched for: its instant is known before the
    /// run, and searched for, the stage of a step landing on it reads
    /// the far side of the switch while the step is still on the near
    /// one - a ramp meant to end on 1 ended on 0.9166 under RK4.
    next_clock: Vec<f64>,
    /// The instant the last event was handled at, and how many have
    /// been handled there. A model whose switches chase each other
    /// across events - each one settling, and the next one following
    /// a hair later - makes no progress in time while doing unbounded
    /// work, which no bound inside a single event can see.
    last_event_t: f64,
    events_here: usize,
}

/// Rewrites the event built-ins into plain references the evaluator can
/// look up, collecting the `sample(...)` schedules on the way:
/// `pre(x)` becomes `$pre.x`, `initial()` the flag of the initial event,
/// `sample(s, i)` the flag of a scheduled one, and `edge`/`change` their
/// definitions in terms of `pre`.
struct EventRewrite<'a> {
    /// Names of the discrete variables: those a `when` assigns.
    discretes: &'a [String],
    /// Names that are discrete by their type rather than by what
    /// assigns them. The language calls a Boolean and an Integer
    /// discrete-valued outright, and `pre` accepts them on that
    /// ground alone.
    discrete_valued: &'a [String],
    /// Names `pre` was asked for that were not already discrete, in
    /// the order they were asked for.
    pre_wanted: Vec<String>,
    /// Every variable the model declares. Inside a `when` body the
    /// left limit of any of them is a value that exists, since the
    /// body is evaluated at the instant of the event; outside one, a
    /// continuous variable is moving and has no such value.
    declared: &'a [String],
    /// Whether what is being rewritten is the body of a `when`.
    inside_a_when: bool,
    /// Parameter values: the arguments of `sample` must be constant.
    params: &'a crate::compile::FxMap<String, f64>,
    /// Schedules found so far, in flag order.
    samples: Vec<(f64, f64)>,
    /// Relations of `time` against a threshold known before the run,
    /// in flag order: the threshold, and whether the relation turns
    /// true there (`time >= C`) rather than false (`time < C`).
    clocks: Vec<(f64, bool)>,
    /// Whether relations on `time` are scheduled at all, and the
    /// instant this compilation starts from: a threshold at or before
    /// it is not ahead of the run and stays a relation.
    clocks_open: bool,
    clock_after: f64,
    /// Delayed expressions found so far, with how far back each looks.
    delays: Vec<(Expr, f64)>,
}

/// A point a continuation starts from: the time reached and the value
/// of every variable there, by name.
struct ResumePoint<'a> {
    /// Where the previous segment stopped.
    time: f64,
    /// Values of every variable at that instant.
    values: &'a crate::compile::FxMap<String, f64>,
}

enum DiffTarget<'a> {
    /// Differentiate with respect to time.
    Time {
        /// Defining right-hand sides of the states.
        state_rhs: &'a HashMap<String, Expr>,
        /// Known parameters (constant in time).
        params: &'a crate::compile::FxMap<String, f64>,
        /// Demoted states and the dummy derivative standing in for
        /// their `der(...)`.
        dummies: &'a HashMap<String, String>,
        /// Explicit definitions of algebraic unknowns, differentiated
        /// recursively when their derivative is needed.
        alg_defs: &'a HashMap<String, Expr>,
        /// Algebraic unknowns determined by an equation that cannot be
        /// solved for them - `Psi = Linf*i + c*atan(i/Ipar)` determines
        /// the current and no rearrangement gets it alone on a side.
        /// The equation each such name is matched to, kept whole so the
        /// derivative can be taken implicitly.
        implicit_defs: &'a HashMap<String, (Expr, Expr)>,
        /// The names being held still while implicit derivatives are
        /// worked out: inside `dg/dt at x fixed`, `x` does not move.
        ///
        /// A chain rather than one name, because the chain is what has
        /// to be checked for cycles. `0 = p.i + n.i` determines either
        /// pin's current from the other, so a name entered through its
        /// own equation a second time would recurse until the depth
        /// guard fired and blame an expression that was never deep.
        holding: &'a [&'a str],
    },
    /// Differentiate with respect to one variable, all else constant.
    ///
    /// The parameters travel with the target here as they do with the
    /// time one, and for the same reason: a branch guarded by
    /// `x <= -x_small` proves the sign of `x` inside it only if
    /// `x_small` can be shown to be positive, and what shows it is its
    /// number. Without the table the proof is unavailable and `abs`
    /// under a settled sign is refused on this path while the very
    /// same expression is differentiated on the other - which is what
    /// left two of the four `regRoot2` models standing after the
    /// reading that only the time target needed the fact.
    Variable {
        /// The name being differentiated by. Everything else, this
        /// table included, is constant.
        name: &'a str,
        /// Known parameters and their values.
        params: &'a crate::compile::FxMap<String, f64>,
    },
}

/// How deep an expression may be while differentiating: a guard on
/// the stack, not on cycles - a cyclic definition is caught by the
/// dependency graph, and nothing here follows a name to its equation.
///
/// A table read from a file is one `if` per interval, nested: a
/// hundred rows of measurements is a hundred deep, and thirty-two
/// turned every derivative of one into a refusal that blamed a cycle
/// that was not there. What the number really has to survive is an
/// expression as deep as the data is long.
const MAX_DIFF_DEPTH: usize = 4096;

/// How many times to follow plain `name = expr` definitions while
/// working out which branch of a run-time `if` equation holds at the
/// point being compiled. A chain longer than this is not worth
/// chasing: the branch falls back to the `else`.
const MAX_DEFINITION_PASSES: usize = 16;

/// How many events one output interval may hold before the run is
/// refused.
///
/// The bound inside a single event stops an iteration that will not
/// settle; it says nothing about a model that settles each event and
/// then immediately raises another a hair further on. Time then stops
/// advancing in any way a step-size check can see, and the run works
/// for ever while writing a row per event. The corpus met one such
/// model and took a machine to a hundred gigabytes before a hand
/// killed it.
const MAX_EVENTS_ONE_INTERVAL: usize = 10_000;

/// How many output rows a run may write.
///
/// A row is about a kilobyte on a model of any size, so a run that
/// never ends eats memory at the speed it can evaluate. A model
/// asking for more points than this is asking for something other
/// than a simulation, and a refusal naming the model beats a machine
/// out of memory with nothing said.
const MAX_ROWS: usize = 2_000_000;

/// How many Newton iterations one output interval may hold.
///
/// Unbounded by default, because measured no count can be one. The
/// model this ceiling was built for, `BranchingPipes1` under the wide
/// stage rejection, is not dear in iterations: its whole refusal
/// takes 221 of them, at 0.37 s each, because every one walks the
/// water formulation. Models that run hold far more in a single
/// interval - `ControlledTanks` 453996, `Polyphase.Examples.Rectifier`
/// 72315 - so a ceiling low enough to stop the one costs 42 of the
/// others at 500 and 63 at 221 (`/tmp/m285/peaks_tagged.txt`). What
/// the wedge spends is the price of one iteration, and a count of
/// iterations cannot see a price. The knob stays so a probe can set
/// it, and `OXIDELICA_NEWTON_PEAK` prints what each segment held.
const MAX_NEWTON_ONE_INTERVAL: usize = usize::MAX;

/// The ceilings in force, which the environment may raise for a run
/// that genuinely wants them.
fn ceiling(variable: &str, default: usize) -> usize {
    std::env::var(variable)
        .ok()
        .and_then(|given| given.parse().ok())
        .unwrap_or(default)
}

// --- expression evaluation ---

struct EvalCtx<'a> {
    vars: &'a crate::compile::FxMap<String, f64>,
    time: f64,
    /// The bodies the run walks for itself, where there are any: a call
    /// to one of these is answered by walking it rather than by any
    /// built-in rule.
    programs: Option<&'a HashMap<String, ClassDef>>,
    /// How deep the walking has gone, so a function calling itself for
    /// ever is stopped rather than running the stack out.
    depth: usize,
}

impl<'a> EvalCtx<'a> {
    /// A context that withholds the bodies: a call to a function the
    /// model wrote is refused rather than walked, and only the rules
    /// built in here answer.
    ///
    /// Sixteen places across five files built this by hand, and all
    /// sixteen started at no depth - there is no walk for a depth to
    /// count. `time` is handed in rather than fixed, and one caller
    /// hands in `f64::NAN` deliberately, so that an expression reading
    /// the clock where no clock is running comes out as not a number
    /// rather than as a plausible zero.
    ///
    /// The sibling that offers the bodies instead is `at_the_start` in
    /// `compile.rs`, which stays there: a start value is something the
    /// compiler works out, where withholding the bodies is a property of
    /// this context.
    fn without_bodies(vars: &'a crate::compile::FxMap<String, f64>, time: f64) -> EvalCtx<'a> {
        EvalCtx {
            vars,
            time,
            programs: None,
            depth: 0,
        }
    }
}

/// What an expression comes to over a table of settled values, or
/// nothing where it cannot be worked out.
///
/// The plan reads a divisor this way rather than through the
/// simplifier, which rearranges terms and knows no arithmetic: `sin`
/// of an angle that starts at zero is a call, and only the evaluator
/// says it is zero.
fn eval_at_starts(expr: &Expr, table: &crate::compile::FxMap<String, f64>) -> Option<f64> {
    let ctx = EvalCtx::without_bodies(table, 0.0);
    code::eval(expr, &ctx)
        .ok()
        .filter(|value| value.is_finite())
}

/// Where a variable sits in the value array a run carries.
type Slot = usize;

/// The names a check reads that the run holds a value for, each with
/// its slot, so that a check that fails can say what it read.
type Reads = Vec<(String, Slot)>;

/// The unary functions a model may call, resolved while compiling so
/// that evaluating one is a jump rather than a string comparison.
#[derive(Debug, Clone, Copy)]
enum Unary {
    Ceil,
    Floor,
    IntegerPart,
    /// `Integer(e)` — the ordinal of an enumeration value.
    Ordinal,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Exp,
    Log,
    Log10,
    Sqrt,
    Abs,
    Sign,
}

/// The two-argument ones.
#[derive(Debug, Clone, Copy)]
enum Binary {
    Atan2,
    NthRoot,
    Min,
    Max,
    Div,
    Mod,
    Rem,
}

/// An expression whose variables are already resolved to slots.
///
/// The same shape as [`Expr`] with the names taken out: evaluating it
/// indexes an array instead of hashing a string at every leaf, and the
/// function of a call is decided once instead of at every evaluation.
/// This is what the solvers run, thousands of times per second; `Expr`
/// stays the form the compiler reasons about.
#[derive(Debug, Clone)]
enum Code {
    /// A literal.
    Const(f64),
    /// The value in a slot.
    Slot(Slot),
    /// The independent variable.
    Time,
    /// Unary minus.
    Neg(Box<Code>),
    /// Logical negation.
    Not(Box<Code>),
    /// Arithmetic.
    Bin(BinOp, Box<Code>, Box<Code>),
    /// Comparison, giving 1.0 or 0.0.
    Rel(RelOp, Box<Code>, Box<Code>),
    /// Conjunction and disjunction, both short-circuiting.
    And(Box<Code>, Box<Code>),
    /// See [`Code::And`].
    Or(Box<Code>, Box<Code>),
    /// Conditional; only the branch taken is evaluated.
    If(Box<Code>, Box<Code>, Box<Code>),
    /// A call to a body the run walks, by the name the model knows it
    /// by, with the arguments to work out first and how many numbers
    /// each of them is: zero for one number, otherwise the length of
    /// the array it was written out as.
    /// The last field is which number of the answer this stands for:
    /// a body answering with an array is asked once for each.
    Program(
        std::sync::Arc<Walked>,
        String,
        Vec<Code>,
        Vec<Vec<usize>>,
        usize,
    ),
    /// A call to a body written outside Modelica and answered here in
    /// Rust: the name it is called by outside, the arguments to work
    /// out first, and which number of the answer this stands for.
    /// Nothing can go wrong that is not a mistake in this compiler, so
    /// unlike a walk there is no reason to leave behind.
    Outside(String, Vec<Code>, usize),
    /// A one-argument built-in.
    Unary(Unary, Box<Code>),
    /// A two-argument built-in.
    Binary(Binary, Box<Code>, Box<Code>),
}

/// Names of the variables of a model, each with the slot it occupies.
/// The bodies a run walks, and the first thing that went wrong while
/// walking one.
///
/// `Code::run` answers with a number and has no way to say "this went
/// wrong", so a walk that fails leaves its reason here and answers with
/// a number that is not one. Whoever evaluated the point reads the
/// reason back out and stops the run with it.
#[derive(Debug)]
pub(crate) struct Walked {
    pub(crate) programs: HashMap<String, ClassDef>,
    pub(crate) trouble: std::sync::Mutex<Option<SimError>>,
    /// The last answer of each body, beside the exact bits of what it
    /// was handed. See [`Walked::answer`].
    pub(crate) last: std::sync::Mutex<HashMap<String, Vec<LastWalk>>>,
    /// How many times a body was walked rather than remembered.
    pub(crate) walks: std::sync::atomic::AtomicUsize,
}

/// What one body was last handed - the time, the bits of every number,
/// the shapes they were laid out in - and what it answered.
#[derive(Debug)]
pub(crate) struct LastWalk {
    time: u64,
    given: Vec<u64>,
    lengths: Vec<Vec<usize>>,
    answer: Vec<f64>,
}

/// Whether a body asked again at the point it was last asked at answers
/// from memory. On by default; `OXIDELICA_NO_PROPS_ONCE=1` walks every
/// asking, as before, so that one binary gives both numbers.
fn props_once() -> bool {
    !crate::walk::switch_set("OXIDELICA_NO_PROPS_ONCE")
}

/// How many recent askings of one body are remembered. One was enough
/// for a body asked again and again about the same point of one
/// component, and not for a body several components share:
/// `IncompressibleFluidNetwork` has eleven pipes asking the one
/// `T_ph` of Glycol47 in turn, so the asking just before was always
/// another pipe's, and 896171 walks spent 199 of the run's 237 seconds
/// answering 20783 different questions. The questions come round in a
/// longer cycle than the pipes alone - the stages of a step ask each
/// pipe again - so sixteen took the run only from 236 s to 179 s, 64
/// to 26 s and 256 to 22 s. Sixty-four is the knee, and it still
/// bounds the memory by the number of bodies.
/// `OXIDELICA_NO_PROPS_MANY=1` keeps one, as before.
fn props_kept() -> usize {
    if crate::walk::switch_set("OXIDELICA_NO_PROPS_MANY") {
        1
    } else {
        64
    }
}

impl Drop for Walked {
    fn drop(&mut self) {
        crate::walk::WALK_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Walked {
    /// A body for no model: nothing to walk, nothing remembered.
    #[cfg(test)]
    pub(crate) fn empty() -> Walked {
        Walked::new(Default::default())
    }

    /// The bodies a run walks, with nothing gone wrong and nothing
    /// remembered yet.
    pub(crate) fn new(programs: HashMap<String, ClassDef>) -> Walked {
        Walked {
            programs,
            trouble: std::sync::Mutex::new(None),
            last: std::sync::Mutex::new(HashMap::new()),
            walks: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Walk `name` with `given`, or answer with what the same body said
    /// when it was last handed the same bits at the same time.
    ///
    /// The water of the library is a record of properties worked out by
    /// one body from pressure and enthalpy, and every equation reading a
    /// field of it calls that body again with the same two numbers: one
    /// evaluation of `TestWaterPumpCheckValve` walked IF97 dozens of
    /// times at one point, and 92450 of every 100000 askings were the
    /// asking just before. A body is a function of what it is handed -
    /// the impure draws are written into the model as equations and
    /// never walked - so the same bits at the same time are the same
    /// answer, bit for bit. Only the last asking is kept, one per body,
    /// which bounds the memory by the number of bodies; a refused walk
    /// is not kept, and is walked again to say so again.
    pub(crate) fn answer(
        &self,
        name: &str,
        given: &[f64],
        lengths: &[Vec<usize>],
        time: f64,
    ) -> Result<Vec<f64>, SimError> {
        if !props_once() {
            self.walks
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return crate::walk::walk(&self.programs, name, given, lengths, time, 0);
        }
        let same = |had: &LastWalk| {
            had.time == time.to_bits()
                && had.given.len() == given.len()
                && had.given.iter().zip(given).all(|(a, b)| *a == b.to_bits())
                && had.lengths == lengths
        };
        if let Ok(last) = self.last.lock() {
            if let Some(had) = last
                .get(name)
                .and_then(|kept| kept.iter().find(|had| same(had)))
            {
                return Ok(had.answer.clone());
            }
        }
        self.walks
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let answer = crate::walk::walk(&self.programs, name, given, lengths, time, 0)?;
        if let Ok(mut last) = self.last.lock() {
            let kept = last.entry(name.to_string()).or_default();
            if kept.len() >= props_kept() {
                kept.remove(0);
            }
            kept.push(LastWalk {
                time: time.to_bits(),
                given: given.iter().map(|v| v.to_bits()).collect(),
                lengths: lengths.to_vec(),
                answer: answer.clone(),
            });
        }
        Ok(answer)
    }

    /// Take the reason a walk failed, if one did.
    pub(crate) fn complaint(&self) -> Option<SimError> {
        self.trouble.lock().ok().and_then(|mut held| held.take())
    }

    /// Whether a walk has failed and nobody has read why yet.
    pub(crate) fn troubled(&self) -> bool {
        self.trouble.lock().is_ok_and(|held| held.is_some())
    }

    /// Forget the reason a refused stage left behind when the run is
    /// handed to the implicit solver, if `edge` says so. The explicit
    /// step that left it was abandoned, and the implicit solver reads
    /// the slot on its first point: without this it ends the run at
    /// `t = 0` for a point it never asked about.
    pub(crate) fn clear_for_handoff(&self, edge: bool) {
        if edge {
            let _ = self.complaint();
        }
    }
}

struct SlotTable {
    /// Slot of every known name.
    index: HashMap<String, Slot>,
    /// The bodies the run walks, shared with every call compiled.
    walked: std::sync::Arc<Walked>,
    /// The value array as a run starts it: parameters already in place,
    /// everything else zero.
    template: Vec<f64>,
}

/// Outcome of handling an event.
#[derive(Default)]
struct EventOutcome {
    /// Set when a `terminate(...)` fired.
    terminated: Option<String>,
    /// Whether any state was reinitialized (the integrator restarts).
    reinitialized: bool,
    /// Whether the event changed anything at all: a state through
    /// `reinit`, or the value of a discrete variable.
    changed: bool,
}

// --- integration ---

/// Simulation output: a table of time, states and algebraic variables.
#[derive(Debug)]
pub struct SimResult {
    /// Column headers: time, states, algebraics.
    pub columns: Vec<String>,
    /// One row per output point.
    pub rows: Vec<Vec<f64>>,
    /// Parameter values of the run, so consumers (the 3D view) can read
    /// sizes and colours that never vary in time.
    pub parameters: Vec<(String, f64)>,
    /// Set when a `when ... then terminate(...)` clause fired; contains
    /// a human-readable "terminated at t = ...: message" line.
    pub terminated: Option<String>,
    /// The method that produced these rows. With `Auto` this is the one
    /// the run settled on, never `Auto` itself.
    pub method: SolverMethod,
    /// How many times the run re-selected its states mid-way. Zero for
    /// every model whose selection holds; a Cartesian pendulum swinging
    /// through the horizontal counts one per crossing.
    pub reselections: usize,
    /// How many events changed something: moved a discrete value or
    /// restarted a state. An event raised and found to change nothing -
    /// which a fixed-step solver does on every grid point - is not
    /// counted, so the number is the model's and not the solver's. Two
    /// solvers that agree on a model agree on it to the unit.
    pub events: usize,
}

#[cfg(test)]
mod eval_context_tests {
    use super::EvalCtx;
    use crate::code::eval;
    use oxidelica_parser::{BinOp, Expr};
    use std::sync::Arc;

    /// The struct literal this helper replaced in sixteen places, and
    /// the helper, must work the same expression out to the same bits -
    /// otherwise the move was not a move. The expression reads both the
    /// clock and a name, so a context carrying any other time, or any
    /// other table, fails.
    #[test]
    fn the_helper_and_the_literal_it_replaced_agree_to_the_bit() {
        let vars = FromIterator::from_iter([("a".to_string(), 0.25)]);
        let expr = Expr::Bin(
            BinOp::Add,
            Arc::new(Expr::Time),
            Arc::new(Expr::Ref("a".to_string())),
        );
        let by_hand = EvalCtx {
            vars: &vars,
            time: 0.5,
            programs: None,
            depth: 0,
        };
        let through_helper = EvalCtx::without_bodies(&vars, 0.5);
        let left = eval(&expr, &by_hand).expect("the literal evaluates it");
        let right = eval(&expr, &through_helper).expect("so does the helper");
        assert_eq!(
            left.to_bits(),
            right.to_bits(),
            "a pure move keeps the bits"
        );
        assert_eq!(
            left.to_bits(),
            0.75f64.to_bits(),
            "and the bits are the sum"
        );
    }

    /// What the name promises is that the bodies are withheld, and that
    /// is the whole of why the context exists: offering them here would
    /// let a call be walked in sixteen places that were written not to
    /// walk one. The depth is zero for the same reason - there is no
    /// walk under way to be at a depth in.
    #[test]
    fn the_bodies_are_withheld_and_nothing_has_been_walked() {
        let vars = FromIterator::from_iter([("a".to_string(), 2.0)]);
        let ctx = EvalCtx::without_bodies(&vars, 3.0);
        assert!(ctx.programs.is_none(), "the bodies are withheld");
        assert_eq!(ctx.depth, 0, "and no walk has gone any depth");
        assert_eq!(ctx.time, 3.0, "the clock is the one handed in");
        assert_eq!(ctx.vars.get("a"), Some(&2.0), "over the names handed in");
    }

    /// A caller hands in `f64::NAN` where no clock is running, so that
    /// an expression reading the clock answers with a number that is not
    /// one. A helper that fixed the time at zero would answer a
    /// plausible value instead, which is the mistake this project has
    /// paid for three times under the name `unwrap_or(0.0)`.
    #[test]
    fn a_clock_that_is_not_running_stays_not_a_number() {
        let vars = Default::default();
        let ctx = EvalCtx::without_bodies(&vars, f64::NAN);
        let answer = eval(&Expr::Time, &ctx).expect("time evaluates");
        assert!(answer.is_nan(), "a clock that is not running is not a zero");
    }
}

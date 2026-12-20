//! Pairing the equations that constrain no state with a state to
//! demote: the incidence of the system, what shape each equation solves
//! in, the order the walk tries members in, and what one walk works out
//! once and a retreat may read again.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! thirty names and of six items of the nested module, and the order of
//! the blocks: three test modules have to end the file. The two tables
//! a retreat reads again followed later, to stand beside their types,
//! and so did a fourth test module, the one about the order of attempts.

use crate::compile::names::names_as_written;
// How many members of a singular set may be tried against stands with
// the other ceilings.
use crate::compile::limits::MAX_SINGULAR_ATTEMPTS;
use crate::*;
use worked_once::WorkedOnce;

/// One reduction's choice, kept for the monitor that asks during the
/// run whether the pivot would still choose the same.
pub(crate) struct SelectionRecord {
    /// The constraint the reduction differentiated, as a residual.
    pub(in crate::compile) residual: Expr,
    /// The state it demoted.
    pub(in crate::compile) victim: String,
    /// The states the pivot weighed against it.
    pub(in crate::compile) candidates: Vec<String>,
    /// The candidates the residual does not name, which it reaches
    /// only through the definitions of algebraic unknowns: its own
    /// slope in such a name is zero by construction, whatever the
    /// constraint does with it, so these are weighed through `cone`.
    pub(in crate::compile) through: Vec<String>,
    /// The definitions the residual reads, in the order they are
    /// worked out.
    pub(in crate::compile) cone: Vec<ConeDef>,
}

/// Whether a state the constraint reaches only through algebraic
/// definitions is weighed, at a re-selection and by the monitor, by its
/// slope in the residual alone - which
/// is zero, since the residual does not name it - and whether a start
/// declared fixed still binds the pivot after the run has left it.
///
/// On by default is the honest weighing; `OXIDELICA_PARTIAL_SENSITIVITY=1`
/// gives the old one, so that one binary measures both. The old one
/// froze a pendulum: `x = cos(phi)*r` with `x` a state reads as not
/// depending on `x` at all, so neither the pivot nor the monitor
/// watching it could ever prefer `x`, and at the turning point, where
/// the demoted `y` stops determining anything, the run went on with
/// every column standing still to the last digit.
pub(crate) fn partial_sensitivity() -> bool {
    std::env::var_os("OXIDELICA_PARTIAL_SENSITIVITY").is_some()
}

/// What index reduction leaves behind: the system as it stands, and
/// the matching that covers it.
pub(in crate::compile) struct Reduction {
    /// The states that survived demotion.
    pub(in crate::compile) states: Vec<String>,
    /// Everything solved for algebraically, demoted states included.
    pub(in crate::compile) unknowns: Vec<String>,
    /// The algebraic equations, differentiated constraints included.
    pub(in crate::compile) algebraic_eqs: Vec<(Expr, Expr)>,
    /// Demoted state -> the dummy unknown standing for its derivative.
    pub(in crate::compile) dummies: HashMap<String, String>,
    /// Per reduction: the constraint, the victim, and what else was on
    /// offer - the run watches these to know when to choose again.
    pub(in crate::compile) selection_records: Vec<SelectionRecord>,
    /// Which equation was matched to each unknown.
    pub(in crate::compile) matched_eq: Vec<Option<usize>>,
    /// The unknowns each equation mentions.
    pub(in crate::compile) eq_vars: Vec<Vec<usize>>,
    /// How many unknowns there are.
    pub(in crate::compile) n_alg: usize,
}

/// Which unknowns of the block each algebraic equation names: one row
/// per equation, in the order the equations are given, holding indices
/// into `unknowns`.
///
/// This is what the matching reads, and it was built twice in this file
/// in the same nineteen lines - once for the refusal that names what a
/// model is short of, once for the matching index reduction runs - so a
/// change to what counts as naming an unknown had two places to be made
/// and nothing connecting them.
///
/// Two properties of a row are quiet and both are load-bearing. The row
/// is sorted and each unknown appears once, and `try_match` takes the
/// first unknown of a row it can have: the order is therefore what
/// decides which unknown an equation is matched to, which is why
/// `order_by_solve_cost` exists to put a row in a different order on
/// purpose. And a name that is not an unknown of this block is dropped
/// rather than refused, because a row is about this block's unknowns and
/// a parameter or a state is neither.
///
/// An equation naming none of them keeps its row, empty. The rows are
/// addressed by equation number throughout, so a row left out would
/// silently shift every equation after it onto another's unknowns.
pub(in crate::compile) fn incidence_of(
    algebraic_eqs: &[(Expr, Expr)],
    unknowns: &[String],
) -> Vec<Vec<usize>> {
    let var_index: super::fx::FxMap<&str, usize> = unknowns
        .iter()
        .enumerate()
        .map(|(i, n)| (n.as_str(), i))
        .collect();
    algebraic_eqs
        .iter()
        .map(|(lhs, rhs)| {
            let mut refs = Vec::new();
            lhs.collect_refs(&mut refs);
            rhs.collect_refs(&mut refs);
            let mut vars: Vec<usize> = refs
                .iter()
                .filter_map(|r| var_index.get(r).copied())
                .collect();
            vars.sort_unstable();
            vars.dedup();
            vars
        })
        .collect()
}

/// Which unknowns nothing gives a value to, or which equations have
/// nothing left to determine.
///
/// The counts alone say a model is unbalanced; they do not say what is
/// missing, and a list of every unknown in the model - thousands of
/// them - says no more than the count did. The matching that index
/// reduction already uses answers it: run it over the equations there
/// are, and whatever is left unmatched is what the model is short of.
/// Naming those few is what turns one wording of a refusal into the
/// several illnesses standing behind it.
pub(in crate::compile) fn unbalanced_because(
    algebraic_eqs: &[(Expr, Expr)],
    unknowns: &[String],
) -> String {
    let eq_vars = incidence_of(algebraic_eqs, unknowns);
    let mut matched_eq: Vec<Option<usize>> = vec![None; unknowns.len()];
    let mut unmatched_eqs: Vec<usize> = Vec::new();
    for eq in 0..algebraic_eqs.len() {
        let mut visited = vec![false; unknowns.len()];
        if !try_match(eq, &eq_vars, &mut matched_eq, &mut visited) {
            unmatched_eqs.push(eq);
        }
    }
    let (kind, mut named): (&str, Vec<String>) = if algebraic_eqs.len() < unknowns.len() {
        // Too few equations: name what nothing determines.
        (
            "nothing determines",
            matched_eq
                .iter()
                .enumerate()
                .filter(|(_, eq)| eq.is_none())
                .map(|(v, _)| unknowns[v].clone())
                .collect(),
        )
    } else {
        // Too many: name the equations with nothing left to solve for.
        (
            "nothing is left for",
            unmatched_eqs
                .iter()
                .map(|eq| {
                    // The equation is written out as the flat model has
                    // it. The shortened spelling next door was made for
                    // a bound, where anything but a number or a name is
                    // "its limit"; used here it turns an equation into
                    // that phrase and names nothing at all, which is the
                    // one thing a refusal may not do.
                    let (lhs, rhs) = &algebraic_eqs[*eq];
                    format!("{} = {}", lhs.describe(), rhs.describe())
                })
                .collect(),
        )
    };
    named.sort();
    named.dedup();
    if std::env::var_os("OXIDELICA_BALANCE_PROBE").is_some() {
        for name in &named {
            eprintln!("balance: {kind} {name}");
        }
        for line in assignment_lines(algebraic_eqs, unknowns, &matched_eq) {
            eprintln!("balance: {line}");
        }
    }
    // A handful of names is a barrier one can go and look at; the whole
    // list is the noise this refusal used to print.
    let shown = named.iter().take(6).cloned().collect::<Vec<_>>().join(", ");
    let rest = match named.len() {
        0..=6 => String::new(),
        n => format!(" and {} more", n - 6),
    };
    format!(
        "unbalanced model: {} algebraic equation(s) for {} unknown(s); {kind} {shown}{rest}",
        algebraic_eqs.len(),
        unknowns.len(),
    )
}

/// What the matching placed, one line per unknown it reached.
///
/// The list of what a matching could _not_ reach has been measured and
/// says nothing on either side of an imbalance: its length has no
/// relation to the excess, because what a matching leaves behind when
/// it runs out is not what it failed to place. What it did place is the
/// other half of the same answer, and it is the half that can be held
/// against the components a model is assembled from - which unknown of
/// `airGap` got which equation, and how that changes with a parameter.
pub(crate) fn assignment_lines(
    algebraic_eqs: &[(Expr, Expr)],
    unknowns: &[String],
    matched_eq: &[Option<usize>],
) -> Vec<String> {
    matched_eq
        .iter()
        .enumerate()
        .filter_map(|(v, eq)| {
            let (lhs, rhs) = &algebraic_eqs[(*eq)?];
            Some(format!(
                "assigned {} <- {} = {}",
                unknowns[v],
                lhs.describe(),
                rhs.describe()
            ))
        })
        .collect()
}

/// Whether the victim probe is on.
///
/// `AGENTS.md` makes this the instrument for a change that adds a
/// definition - print the demoted victim at each reduction and diff the
/// lists - so it is asked for by name here rather than spelled out at
/// each of the fourteen places that print under it. Unlike the switches
/// above it is on when set rather than off: a probe nobody asked for
/// prints nothing, which `cli.rs` checks from both sides.
pub(in crate::compile) fn probing_victims() -> bool {
    std::env::var_os("OXIDELICA_VICTIM_PROBE").is_some()
}

/// Whether the matching may prefer an unknown it can solve for without
/// dividing by another unknown.
///
/// Behind a switch so that one binary can produce both numbers: two
/// counts are comparable only when the same build made them.
/// On by default; `OXIDELICA_NO_MATCH_ORDER=1` gives the old order.
/// Whether the clocks the rewrite made of relations on `time` are in
/// the environment index reduction weighs its candidates in.
///
/// On by default; `OXIDELICA_NO_CLOCK_AT_REDUCTION=1` leaves them out
/// as before, so that one binary gives both halves of a measurement.
pub(in crate::compile) fn clocks_at_reduction() -> bool {
    std::env::var_os("OXIDELICA_NO_CLOCK_AT_REDUCTION").is_none()
}

pub(in crate::compile) fn match_order_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_MATCH_ORDER").is_none()
}

/// Whether a reduction may differentiate another member of the
/// structurally singular subset when the equation the matching
/// stumbled on constrains no state.
///
/// Behind a switch so that one binary can produce both numbers.
/// On by default; `OXIDELICA_NO_SINGULAR_SET=1` refuses as before.
fn singular_set_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_SINGULAR_SET").is_none()
}

/// Whether an equation the matching stumbles on twice running gives
/// way to the other members of its singular subset.
///
/// Behind a switch so that one binary can produce both numbers.
/// On by default; `OXIDELICA_NO_REPEAT_MEMBER=1` reduces as before.
pub(in crate::compile) fn repeat_member_enabled() -> bool {
    std::env::var("OXIDELICA_NO_REPEAT_MEMBER").as_deref() != Ok("1")
}

/// The equations a reduction may differentiate, in the order it tries
/// them: the one the matching stumbled on, then the equations holding
/// the unknowns its failed search walked through - together they are
/// the subset with more equations than unknowns.
///
/// The members that are a bare alias `a = b` go after the rest. In the
/// planar loops every member tried in vain before the one taken was
/// such an alias, and the one taken never was: `Utilities.Cylinder`
/// took its member at the 21st, 45th, 59th, 68th and 65th try, which
/// was the 2nd, 3rd, 9th, 10th and 11th among the members that are not
/// aliases (/tmp/m593/t_Utilities.Cylinder.txt). An alias names two
/// unknowns and no state, and its derivative is one more alias, so it
/// cannot be what pins the state the subset is over by; behind the
/// ceiling the aliases crowded the answer out.
pub(in crate::compile) fn attempt_order(
    failed: usize,
    visited: &[bool],
    matched_eq: &[Option<usize>],
    is_alias: impl Fn(usize) -> bool,
) -> Vec<usize> {
    let mut order = vec![failed];
    if !singular_set_enabled() {
        return order;
    }
    let mut members: Vec<usize> = Vec::new();
    for (var, seen) in visited.iter().enumerate() {
        if !seen {
            continue;
        }
        if let Some(eq) = matched_eq[var] {
            if eq != failed && !members.contains(&eq) {
                members.push(eq);
            }
        }
    }
    if aliases_last_enabled() {
        let (rest, aliases): (Vec<usize>, Vec<usize>) =
            members.into_iter().partition(|&e| !is_alias(e));
        members = rest;
        members.extend(aliases);
    }
    order.extend(members);
    order.truncate(MAX_SINGULAR_ATTEMPTS);
    order
}

/// Whether the bare aliases of a singular subset are tried after its
/// other members. Behind a switch so that one binary can produce both
/// numbers. On by default; `OXIDELICA_NO_ALIASES_LAST=1` keeps the
/// order of the indices.
fn aliases_last_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_ALIASES_LAST").is_none()
}

/// What ranking an equation for one of its names depends on, with the
/// dear half separated from the half that moves.
///
/// The rank asks two questions, and only one of them is about the
/// block. Whether the name stands alone on a side, and what the slope
/// of the residual mentions, are questions about the equation and the
/// name alone; which of those mentions are unknowns *of this block* is
/// the question that changes as reduction demotes states. Answering
/// both together made the dear half - a differentiation and a fold -
/// be paid again at every reduction for an answer that cannot have
/// changed, which is what took the library's run half from 591
/// seconds of processor time to 3153.
#[derive(Clone)]
pub(in crate::compile) enum SolveShape {
    /// The name stands alone on one side and is named nowhere else, so
    /// the equation is read off with no arithmetic at all.
    Alone,
    /// The residual's slope in the name, reduced to what it mentions.
    /// `None` where the equation could not be differentiated, which is
    /// as dear as it gets.
    Slope(Option<Vec<String>>),
    /// The slope is known, names nothing that can move, and the
    /// parameters it names make it exactly zero: this equation does
    /// not determine this name at all. The names it mentions are kept
    /// so the old rank can still be read off with the switch out.
    ZeroSlope(Vec<String>),
}

/// Whether a slope worth exactly zero is ranked as the dearest
/// pairing rather than the cheapest.
///
/// Behind a switch so that one binary can produce both numbers: two
/// counts are comparable only when the same build made them.
/// On by default; `OXIDELICA_NO_ZERO_RANK=1` gives the old rank.
///
/// Read once and kept. The rank is asked for every name of every
/// equation at every reduction, which is millions of askings over one
/// library, and an environment lookup allocates and takes a lock each
/// time. A test that cannot change its answer is asked once.
fn zero_rank_enabled() -> bool {
    static ANSWER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ANSWER.get_or_init(|| std::env::var_os("OXIDELICA_NO_ZERO_RANK").is_none())
}

/// Read once and kept, like the rank's own switch above.
fn refold_skip_enabled() -> bool {
    static ANSWER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ANSWER.get_or_init(|| std::env::var_os("OXIDELICA_NO_SKIP_REFOLD").is_none())
}

/// What the slope of an equation in a name came to, remembered while the
/// parameters stand still.
///
/// A model is reduced twice: once to see how far it gets and once more
/// when the run resumes, and the second reduction asks the same slopes
/// of the same equations with a parameter table equal entry for entry.
/// Inside one reduction nothing repeats - measured on Engine1a, 0.01 s
/// of 1.22 s of repeats - so the table is opened at the door of
/// `reduce_index` and kept only while the parameters it was opened with
/// are equal to the digit to the ones that come in. Any other table, and
/// the next model of a corpus is another table, empties it. The key is
/// the equation written out whole and the name, so two equations are
/// one entry only when they are the same equation. Both answers here
/// are functions of the trees, the name and the parameters alone; the
/// only thing `differentiate` does beside its answer is empty the
/// tables of minted and needed names, and an answer from here empties
/// them the same way. `OXIDELICA_NO_SLOPE_MEMO=1` works every slope out.
#[derive(Default)]
struct SlopeMemo {
    params: Vec<(String, u64)>,
    door: usize,
    shapes: crate::compile::reduce::fx::FxMap<SlopeKey, Vec<(Expr, Expr, SolveShape)>>,
    solved: crate::compile::reduce::fx::FxMap<SlopeKey, Vec<(Expr, Expr, Option<Expr>)>>,
}

thread_local! {
    static SLOPE_MEMO: std::cell::RefCell<SlopeMemo> = std::cell::RefCell::new(SlopeMemo::default());
}

fn slope_memo_enabled() -> bool {
    static ANSWER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ANSWER.get_or_init(|| std::env::var_os("OXIDELICA_NO_SLOPE_MEMO").is_none())
}

/// Opens the slope table for one reduction under these parameters:
/// kept if they equal the ones it holds, emptied otherwise.
pub(in crate::compile) fn open_slope_memo(params: &crate::compile::FxMap<String, f64>) {
    if !slope_memo_enabled() {
        return;
    }
    let mut written: Vec<(String, u64)> = params
        .iter()
        .map(|(name, value)| (name.clone(), value.to_bits()))
        .collect();
    written.sort_unstable();
    SLOPE_MEMO.with(|cell| {
        let mut memo = cell.borrow_mut();
        if memo.params != written {
            memo.shapes.clear();
            memo.solved.clear();
            memo.params = written;
        }
        memo.door = std::ptr::from_ref(params) as usize;
    });
}

/// The key of an equation and a name in the slope table: a hash of the
/// two sides as written, and the name. Two equations under one hash are
/// told apart by comparing the trees themselves, so a collision costs a
/// comparison and never an answer.
type SlopeKey = (u64, String);

/// Feeds an equation's tree into a hasher node by node: the kind of
/// each node, its name or the bits of its number, and its children.
/// Every variant is named so that a new one has to be decided about.
fn hash_tree(expr: &Expr, state: &mut impl std::hash::Hasher) {
    use std::hash::Hash;
    std::mem::discriminant(expr).hash(state);
    match expr {
        Expr::Str(text) | Expr::Ref(text) => text.hash(state),
        Expr::Number(value) => value.to_bits().hash(state),
        Expr::Bool(value) => value.hash(state),
        Expr::Time | Expr::ColonSubscript | Expr::EndSubscript => {}
        Expr::WithDerivative(value, derivative, named) => {
            hash_tree(value, state);
            hash_tree(derivative, state);
            for (name, arg) in named {
                name.hash(state);
                hash_tree(arg, state);
            }
        }
        Expr::Call(name, args) => {
            name.hash(state);
            args.iter().for_each(|arg| hash_tree(arg, state));
        }
        Expr::Neg(inner) | Expr::Not(inner) => hash_tree(inner, state),
        Expr::Bin(op, left, right) | Expr::Elementwise(op, left, right) => {
            std::mem::discriminant(op).hash(state);
            hash_tree(left, state);
            hash_tree(right, state);
        }
        Expr::Rel(op, left, right) => {
            std::mem::discriminant(op).hash(state);
            hash_tree(left, state);
            hash_tree(right, state);
        }
        Expr::And(left, right) | Expr::Or(left, right) => {
            hash_tree(left, state);
            hash_tree(right, state);
        }
        Expr::If(cond, then, other) => {
            hash_tree(cond, state);
            hash_tree(then, state);
            hash_tree(other, state);
        }
        Expr::Index(base, subscripts) => {
            hash_tree(base, state);
            subscripts.iter().for_each(|sub| hash_tree(sub, state));
        }
        Expr::Member(base, field) => {
            hash_tree(base, state);
            field.hash(state);
        }
        Expr::Array(items) => items.iter().for_each(|item| hash_tree(item, state)),
        Expr::Range(start, step, stop) => {
            hash_tree(start, state);
            if let Some(step) = step {
                hash_tree(step, state);
            }
            hash_tree(stop, state);
        }
        Expr::Comprehension(body, name, over) => {
            hash_tree(body, state);
            name.hash(state);
            hash_tree(over, state);
        }
        Expr::MatrixRows(rows) => {
            for row in rows {
                row.len().hash(state);
                row.iter().for_each(|item| hash_tree(item, state));
            }
        }
        Expr::NamedArg(name, value) => {
            name.hash(state);
            hash_tree(value, state);
        }
        Expr::Tuple(targets) => {
            for target in targets {
                target.is_some().hash(state);
                if let Some(target) = target {
                    hash_tree(target, state);
                }
            }
        }
    }
}

/// The key of an equation and a name, or `None` where the table is not
/// open for these parameters.
fn slope_key(
    lhs: &Expr,
    rhs: &Expr,
    name: &str,
    params: &crate::compile::FxMap<String, f64>,
) -> Option<SlopeKey> {
    if !slope_memo_enabled() {
        return None;
    }
    let door = std::ptr::from_ref(params) as usize;
    if SLOPE_MEMO.with(|cell| cell.borrow().door) != door {
        return None;
    }
    let mut state =
        std::hash::BuildHasher::build_hasher(&crate::compile::reduce::fx::FxBuild::default());
    hash_tree(lhs, &mut state);
    hash_tree(rhs, &mut state);
    Some((std::hash::Hasher::finish(&state), name.to_string()))
}

/// What `differentiate` leaves behind besides its answer, left behind
/// by an answer taken from the table too.
fn as_after_a_slope() {
    let _ = take_minted_derivatives();
    let _ = take_needed_derivatives();
}

/// The half of the rank that does not move: worked once per equation
/// and name, under the same bracket as `solved_for` - inside one
/// reduction the equation list is only appended to, so the pair at an
/// index is the pair that was there before.
fn solve_shape(
    lhs: &Expr,
    rhs: &Expr,
    name: &str,
    params: &crate::compile::FxMap<String, f64>,
) -> SolveShape {
    let Some(key) = slope_key(lhs, rhs, name, params) else {
        return work_solve_shape(lhs, rhs, name, params);
    };
    let found = SLOPE_MEMO.with(|cell| {
        cell.borrow().shapes.get(&key).and_then(|held| {
            held.iter()
                .find(|(l, r, _)| l == lhs && r == rhs)
                .map(|(_, _, shape)| shape.clone())
        })
    });
    if let Some(shape) = found {
        as_after_a_slope();
        return shape;
    }
    let shape = work_solve_shape(lhs, rhs, name, params);
    SLOPE_MEMO.with(|cell| {
        cell.borrow_mut().shapes.entry(key).or_default().push((
            lhs.clone(),
            rhs.clone(),
            shape.clone(),
        ));
    });
    shape
}

fn work_solve_shape(
    lhs: &Expr,
    rhs: &Expr,
    name: &str,
    params: &crate::compile::FxMap<String, f64>,
) -> SolveShape {
    let mentions = |expr: &Expr| expr.mentions(name);
    if (matches!(lhs, Expr::Ref(n) if n == name) && !mentions(rhs))
        || (matches!(rhs, Expr::Ref(n) if n == name) && !mentions(lhs))
    {
        return SolveShape::Alone;
    }
    let residual = Expr::Bin(
        oxidelica_parser::BinOp::Sub,
        std::sync::Arc::new(lhs.clone()),
        std::sync::Arc::new(rhs.clone()),
    );
    let Ok(slope) = differentiate(&residual, &DiffTarget::Variable { name, params }) else {
        return SolveShape::Slope(None);
    };
    let slope = simplify(&slope);
    let mut refs = Vec::new();
    slope.collect_refs(&mut refs);
    let mut named: Vec<String> = refs.into_iter().map(str::to_string).collect();
    named.sort_unstable();
    named.dedup();
    // A slope every one of whose names is a parameter is a number, and
    // a number that is zero says the equation does not hold this name
    // at all. Pairing it here is what hands Newton a singular row.
    // Where no name of the slope is a parameter there is nothing to
    // fold: the copy would be the slope itself, already simplified,
    // and a second simplify of it is a walk of the whole tree that
    // cannot change the answer. Engine1a spent close to half its
    // outermost simplify samples here. `OXIDELICA_NO_SKIP_REFOLD=1`
    // walks it again as before.
    // Read the condition twice: this asks whether *none* of the names is
    // a parameter, which is not `all_are_parameters` and not its
    // negation either. A slope with no parameter in it has nothing left
    // to fold, so folding it again cannot change the answer; a slope
    // where some name is not a parameter is the ordinary case and is
    // folded. The two read almost alike and mean opposite things.
    if refold_skip_enabled() && !named.iter().any(|n| params.contains_key(n.as_str())) {
        if matches!(slope, Expr::Number(n) if n == 0.0) {
            return SolveShape::ZeroSlope(named);
        }
        return SolveShape::Slope(Some(named));
    }
    let mut folded = slope.clone();
    for named_ref in &named {
        if let Some(value) = params.get(named_ref.as_str()) {
            crate::symbolic::substitute_mut(&mut folded, named_ref, *value);
        }
    }
    if matches!(simplify(&folded), Expr::Number(n) if n == 0.0) {
        return SolveShape::ZeroSlope(named);
    }
    SolveShape::Slope(Some(named))
}

/// The shape of an equation for a name, from an earlier walk of the
/// same reduction where it holds the same equation, else worked out
/// and offered to the walks after this one.
fn carried_shape(
    eq: usize,
    lhs: &Expr,
    rhs: &Expr,
    name: &str,
    params: &crate::compile::FxMap<String, f64>,
) -> SolveShape {
    if !carried_shapes_enabled() {
        return solve_shape(lhs, rhs, name, params);
    }
    let key = (eq, name.to_string());
    let usable = |carried: &CarriedShapes| eq < carried.0 && !carried.2.contains(&eq);
    if let Some(shape) = CARRIED_SHAPES.with(|cell| {
        let carried = cell.borrow();
        usable(&carried)
            .then(|| carried.1.get(&key).cloned())
            .flatten()
    }) {
        return shape;
    }
    let shape = solve_shape(lhs, rhs, name, params);
    CARRIED_SHAPES.with(|cell| {
        let mut carried = cell.borrow_mut();
        if usable(&carried) {
            carried.1.insert(key, shape.clone());
        }
    });
    shape
}

/// How dearly an equation is solved for one of its unknowns: the
/// shape above, read against this block's other unknowns.
///
/// The matching is free to give an equation to any unknown it
/// mentions, and the choice decides what the run divides by. `a = b*c`
/// given to `a` is a multiplication; given to `b` it is `a/c`, and a
/// `c` that is zero at the start turns the block's first residual into
/// a NaN before Newton has taken a step. The rank is only a
/// preference - an augmenting path may still overrule it, which is why
/// this is measured rather than believed:
///
/// - 0: the unknown stands alone on one side, so the equation is read
///   off with no arithmetic at all;
/// - 1: linear in the unknown with a slope naming no other unknown of
///   the block, so what is divided by cannot move under Newton;
/// - 2: anything else, which is where the divisions by a live unknown
///   live.
fn solve_cost(shape: &SolveShape, others: &[String]) -> u8 {
    match shape {
        SolveShape::Alone => 0,
        SolveShape::Slope(None) => 2,
        SolveShape::Slope(Some(refs)) => match refs.iter().any(|r| others.iter().any(|o| o == r)) {
            true => 2,
            false => 1,
        },
        SolveShape::ZeroSlope(refs) => match zero_rank_enabled() {
            true => 3,
            false => match refs.iter().any(|r| others.iter().any(|o| o == r)) {
                true => 2,
                false => 1,
            },
        },
    }
}

/// Order each equation's unknowns by what solving for them costs.
///
/// Cheapest first, and ties left in the order they arrived so that a
/// model with nothing to choose between is matched exactly as before.
pub(in crate::compile) fn order_by_solve_cost(
    eq_vars: &mut [Vec<usize>],
    algebraic_eqs: &[(Expr, Expr)],
    unknowns: &[String],
    worked: &mut WorkedOnce,
    params: &crate::compile::FxMap<String, f64>,
) {
    for (eq, vars) in eq_vars.iter_mut().enumerate() {
        if vars.len() < 2 {
            continue;
        }
        let (lhs, rhs) = &algebraic_eqs[eq];
        let names: Vec<String> = vars.iter().map(|&v| unknowns[v].clone()).collect();
        let mut ranked: Vec<(u8, usize)> = Vec::with_capacity(vars.len());
        for (&v, name) in vars.iter().zip(&names) {
            let shape = worked
                .solve_shapes
                .entry((eq, name.clone()))
                .or_insert_with(|| carried_shape(eq, lhs, rhs, name, params));
            let others: Vec<String> = names.iter().filter(|n| *n != name).cloned().collect();
            ranked.push((solve_cost(shape, &others), v));
        }
        ranked.sort_by_key(|(cost, _)| *cost);
        *vars = ranked.into_iter().map(|(_, v)| v).collect();
    }
}

// Augmenting-path maximum matching.
pub(in crate::compile) fn try_match(
    eq: usize,
    eq_vars: &[Vec<usize>],
    matched_eq: &mut [Option<usize>],
    visited: &mut [bool],
) -> bool {
    for &v in &eq_vars[eq] {
        if !visited[v] {
            visited[v] = true;
            if matched_eq[v].is_none()
                || try_match(matched_eq[v].unwrap(), eq_vars, matched_eq, visited)
            {
                matched_eq[v] = Some(eq);
                return true;
            }
        }
    }
    false
}

/// Whether a reduction every member of whose subset constrains no
/// state is tried once more along the matching's alternating paths.
/// On by default; `OXIDELICA_NO_ALTERNATING_PATH=1` gives the old
/// refusal back.
pub(in crate::compile) fn alternating_path_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_ALTERNATING_PATH").is_none()
}

/// The unknowns on the shortest alternating paths from equation
/// `start` to an equation that names a state.
///
/// The path leaves an equation by any unknown it holds and an unknown
/// by the equation the matching gave it. Where it reaches an equation
/// naming a state, every unknown walked to get there is one whose
/// derivative must come from its matched equation for the state to be
/// reached at all.
pub(in crate::compile) fn alternating_path_names(
    start: usize,
    eq_vars: &[Vec<usize>],
    matched_eq: &[Option<usize>],
    unknowns: &[String],
    states: &[String],
    algebraic_eqs: &[(Expr, Expr)],
) -> std::collections::HashSet<String> {
    let names_state = |e: usize| {
        let (l, r) = &algebraic_eqs[e];
        let mut named = Vec::new();
        names_as_written(l, r, &mut named);
        named.iter().any(|n| states.iter().any(|s| s == n))
    };
    // Parent of each equation reached: the unknown it was reached by.
    let mut via: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut seen_var = vec![false; matched_eq.len()];
    let mut frontier = vec![start];
    let mut ends: Vec<usize> = Vec::new();
    while !frontier.is_empty() && ends.is_empty() {
        let mut next = Vec::new();
        for &e in &frontier {
            for &v in eq_vars.get(e).map(Vec::as_slice).unwrap_or(&[]) {
                if v >= seen_var.len() || seen_var[v] {
                    continue;
                }
                seen_var[v] = true;
                let Some(m) = matched_eq[v] else { continue };
                if m == start || via.contains_key(&m) {
                    continue;
                }
                via.insert(m, (e, v));
                if names_state(m) {
                    ends.push(m);
                } else {
                    next.push(m);
                }
            }
        }
        frontier = next;
    }
    let mut names = std::collections::HashSet::new();
    for end in ends {
        let mut at = end;
        while let Some(&(from, v)) = via.get(&at) {
            names.insert(unknowns[v].clone());
            at = from;
        }
    }
    names
}

/// Whether to differentiate implicitly through an unknown no
/// rearrangement defines.
///
/// Behind a switch so that one binary can produce both numbers: two
/// counts are comparable only when the same build made them, and this
/// project has already once mistaken two builds for one measurement.
/// On by default; `OXIDELICA_NO_IMPLICIT_DIFF=1` gives the old walk.
pub(in crate::compile) fn implicit_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_IMPLICIT_DIFF").is_none()
}

/// Whether `OXIDELICA_NO_IMPLICIT_RING` lets the second settling take
/// a definition out of the very equation an implicit name was taken
/// from. Read by its value, `1`, so that an empty or stray setting
/// does not turn it on.
pub(in crate::compile) fn implicit_ring_kept() -> bool {
    std::env::var("OXIDELICA_NO_IMPLICIT_RING").is_ok_and(|said| said == "1")
}

/// Whether an equation whose slope in its one unsettled name folds to
/// zero is kept out of the implicit function theorem. On by default;
/// `OXIDELICA_NO_IMPLICIT_ZERO=1` hands it to the theorem as before.
/// Read by its value, `1`, so that an empty or stray setting does not
/// turn it off.
fn implicit_zero_barred() -> bool {
    std::env::var("OXIDELICA_NO_IMPLICIT_ZERO").map_or(true, |said| said != "1")
}

/// Whether an equation with one unsettled name is kept whole for the
/// implicit function theorem to differentiate.
///
/// A rearrangement refuses for two reasons, and only one of them is
/// grounds for the theorem. Nonlinearity is. A slope that folds to zero
/// with the parameters is not: the equation then does not hold the
/// name at all, and the theorem would divide by that same zero. A
/// prismatic joint on the axis `{1,0,0}` writes `e[3]*s` into the
/// equation of `R.T[3,1]`, and taking it handed the pendulum with a
/// damper a NaN at t = 0.
pub(in crate::compile) fn for_the_theorem(
    lhs: &Expr,
    rhs: &Expr,
    name: &str,
    params: &crate::compile::FxMap<String, f64>,
) -> bool {
    if implicit_zero_barred()
        && matches!(
            solve_shape(lhs, rhs, name, params),
            SolveShape::ZeroSlope(_)
        )
    {
        return false;
    }
    reduction_solve(lhs, rhs, name, params).is_none()
}

/// The reduction's door to the linear solver, with the parameters in
/// view unless the switch takes them away.
///
/// A slope written `L[1,2]` is a number the moment the parameter table
/// is consulted, and `AirGapS` writes that entry as an outright zero:
/// judged without the table the equation looks as though it mentions
/// its unknown, the reduction divides through, and the run reports an
/// infinite residual against the solver rather than a refusal against
/// the model. The switch is here so that one binary can be measured
/// both ways.
fn reduction_solve(
    lhs: &Expr,
    rhs: &Expr,
    var: &str,
    params: &crate::compile::FxMap<String, f64>,
) -> Option<Expr> {
    if std::env::var_os("OXIDELICA_NO_REDUCTION_PARAMS").is_some() {
        return solve_linear_for(lhs, rhs, var);
    }
    let Some(key) = slope_key(lhs, rhs, var, params) else {
        return solve_linear_known(lhs, rhs, var, params);
    };
    let found = SLOPE_MEMO.with(|cell| {
        cell.borrow().solved.get(&key).and_then(|held| {
            held.iter()
                .find(|(l, r, _)| l == lhs && r == rhs)
                .map(|(_, _, solved)| solved.clone())
        })
    });
    if let Some(solved) = found {
        as_after_a_slope();
        return solved;
    }
    let solved = solve_linear_known(lhs, rhs, var, params);
    SLOPE_MEMO.with(|cell| {
        cell.borrow_mut().solved.entry(key).or_default().push((
            lhs.clone(),
            rhs.clone(),
            solved.clone(),
        ));
    });
    solved
}

/// Whether an initial equation reaches the states behind the algebraic
/// names it mentions.
///
/// Behind a switch so that one binary can produce both numbers: two
/// counts are comparable only when the same build made them. On by
/// default; `OXIDELICA_NO_INIT_REACH=1` reads only the spelling.
pub(in crate::compile) fn reach_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_INIT_REACH").is_none()
}

/// Whether a written initial condition the coarse walk lost may be
/// paired with a state the same coarseness left unclaimed.
///
/// Behind a switch so that one binary can produce both numbers:
/// `OXIDELICA_NO_PAIR_LOST=1` leaves the loss where it was.
pub(in crate::compile) fn pair_lost_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_PAIR_LOST").is_none()
}

/// Whether a lost written condition takes the orphan it reads through
/// the blocks inside its own instance, rather than the next orphan in
/// line. `OXIDELICA_NO_PAIR_WRITTEN_COARSE=1` gives the next in line,
/// as before.
pub(in crate::compile) fn pair_written_coarse_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_PAIR_WRITTEN_COARSE").is_none()
}

/// How many times the walk may start again with an earlier victim
/// refused. Each retreat repeats the reductions before it, so the
/// bound is a bound on time as well.
pub(in crate::compile) const MAX_RETREATS: usize = 4;

/// Whether a reduction left with only anchored states may send the
/// walk back to the earlier reduction that spent a free one. On by
/// default; `OXIDELICA_NO_RETREAT=1` keeps the first walk, as before.
pub(in crate::compile) fn retreat_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_RETREAT").is_none()
}

/// What a reduction carries between its walks: the count of equations
/// every walk begins with, the shapes by equation and name, and the
/// indices the current walk replaced with a hidden constraint.
pub(in crate::compile) type CarriedShapes = (
    usize,
    super::fx::FxMap<(usize, String), SolveShape>,
    Vec<usize>,
);

/// Whether shapes are carried from one walk of a reduction to the walks
/// a retreat starts again. The carried shape is the one `solve_shape`
/// would work out afresh, so the switch changes only how often it is
/// worked out; it is kept so the two can be measured with one binary.
fn carried_shapes_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_CARRIED_SHAPES").is_none()
}

/// An equation solved for a name and folded, or `None` where it cannot be.
pub(in crate::compile) type CarriedSolve = Option<std::sync::Arc<Expr>>;

// The two tables stand beside the types they hold. Declared in
// `compile.rs`, they made that file read this module for the types
// while this module read that file for the tables, which was the one
// cycle between the modules of a compile.
thread_local! {
    /// The shapes worked out by one walk, kept for the walks a retreat
    /// starts again. Every walk begins from the same equations, so an
    /// index below the count they began with (the first field) names
    /// the same equation in each - unless a walk put a hidden
    /// constraint in its place, and the indices it replaced (the last
    /// field, cleared as each walk begins) are neither kept nor read.
    pub(in crate::compile) static CARRIED_SHAPES: std::cell::RefCell<CarriedShapes> =
        std::cell::RefCell::new((0, Default::default(), Vec::new()));
    /// What an equation solves for, by equation and name, kept for the
    /// walks a retreat starts again on the same terms as the shapes
    /// above: only below their count and never for a replaced index.
    pub(in crate::compile) static CARRIED_SOLVED:
        std::cell::RefCell<super::fx::FxMap<(usize, String), CarriedSolve>> =
        std::cell::RefCell::new(Default::default());
}

/// An equation solved for a name, from an earlier walk of the same
/// reduction where it holds the same equation, else worked out and
/// offered to the walks after this one. PlanarFourbar retreats three
/// times, and three quarters of what its walks solved had been solved
/// by the walk before, which threw it away.
pub(in crate::compile) fn carried_solve(
    eq: usize,
    lhs: &Expr,
    rhs: &Expr,
    name: &str,
    params: &crate::compile::FxMap<String, f64>,
) -> CarriedSolve {
    let work = || {
        reduction_solve(lhs, rhs, name, params).map(|solved| std::sync::Arc::new(simplify(&solved)))
    };
    let usable = CARRIED_SHAPES.with(|cell| {
        let carried = cell.borrow();
        eq < carried.0 && !carried.2.contains(&eq)
    });
    if !usable {
        return work();
    }
    let key = (eq, name.to_string());
    if let Some(answer) = CARRIED_SOLVED.with(|cell| cell.borrow().get(&key).cloned()) {
        return answer;
    }
    let answer = work();
    CARRIED_SOLVED.with(|cell| cell.borrow_mut().insert(key, answer.clone()));
    answer
}

/// The folded plain side and the named list of one equation, as the
/// candidate loop of a reduction reads them.
pub(in crate::compile) type EqRead = (Option<(String, std::sync::Arc<Expr>)>, Vec<String>);

/// Whether the candidate loop keeps what it read off an equation for
/// the rest of the reduction. The answer is the same either way; the
/// switch is kept so the two can be measured with one binary.
/// Whether the reduction's membership tests read one set of the
/// attempt's unknowns and the implicit loop reads the names the
/// candidate loop kept. The answer is the same either way; the switch
/// is kept so the two can be measured with one binary.
pub(in crate::compile) fn impl_cache_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_IMPL_CACHE").is_none()
}

pub(in crate::compile) fn eq_reads_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_EQ_READS").is_none()
}

/// The answers one walk of a reduction works out once and reads many
/// times, each keyed by the index of the equation it was read off.
///
/// They are held together rather than as three locals because they
/// share one rule, and the rule is about what goes wrong and not about
/// what is saved: when the equation at an index changes, an answer
/// still keyed by that index is not a missing answer but another
/// equation's rearrangement wearing this one's key, and the walk goes
/// on to build a system out of it. An equation at an index can change
/// in two ways - one put in another's place, and a tail taken back -
/// and those are the two methods here that forget.
///
/// Before this the rule was threaded through eight calls over five
/// tables in two places eleven hundred lines apart, and every one of
/// the eight could be deleted without a test saying so.
///
/// What is grouped here is the rule and not the reading. The tables are
/// read through their own names, because two of them are read at the
/// same moment - the names of an equation are borrowed out of one while
/// the other is asked what the equation solves each of them for - and
/// methods standing in front of both make that borrow a conflict where
/// it is none. Only forgetting goes through this module, which is what
/// the rule is about.
pub(in crate::compile) mod worked_once {
    use super::{CarriedSolve, EqRead, SolveShape, CARRIED_SHAPES, CARRIED_SOLVED};
    use crate::compile::reduce::fx::FxMap as HashMap;

    #[derive(Default)]
    pub(in crate::compile) struct WorkedOnce {
        /// What each equation solves for, by equation and name.
        pub(in crate::compile) solved_for: HashMap<(usize, String), CarriedSolve>,
        /// The folded plain side and the named list of each equation.
        pub(in crate::compile) eq_reads: HashMap<usize, EqRead>,
        /// The matching's rank, by equation and name.
        pub(in crate::compile) solve_shapes: HashMap<(usize, String), SolveShape>,
    }

    impl WorkedOnce {
        /// One equation has been put in another's place, so every
        /// answer keyed by that index answers for an equation that is
        /// no longer there.
        ///
        /// The two tables a retreat carries across walks key the same
        /// index and are forgotten here as well: a hidden constraint
        /// stands where one of the original equations stood, and the
        /// originals are exactly what those tables hold.
        pub(in crate::compile) fn forget(&mut self, index: usize) {
            self.solved_for.retain(|(at, _), _| *at != index);
            self.eq_reads.remove(&index);
            self.solve_shapes.retain(|(at, _), _| *at != index);
            CARRIED_SHAPES.with(|cell| {
                let mut carried = cell.borrow_mut();
                carried.1.retain(|(at, _), _| *at != index);
                carried.2.push(index);
            });
            CARRIED_SOLVED.with(|cell| {
                cell.borrow_mut().retain(|(at, _), _| *at != index);
            });
        }

        /// The equations from `first` on have been taken back, so the
        /// next attempt will hold other equations at those indices.
        ///
        /// The carried tables need nothing here, and the asymmetry is
        /// worth stating where it is leaned on rather than only beside
        /// the tables themselves: both are read only below the count
        /// the walk began with, and everything a retreat takes back was
        /// pushed after that count, so neither can hold an index this
        /// reaches.
        pub(in crate::compile) fn forget_from(&mut self, first: usize) {
            self.solved_for.retain(|(at, _), _| *at < first);
            self.eq_reads.retain(|at, _| *at < first);
            self.solve_shapes.retain(|(at, _), _| *at < first);
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{WorkedOnce, CARRIED_SHAPES, CARRIED_SOLVED};
        use oxidelica_parser::Expr;

        /// Each table given an answer at each of three indices, and the
        /// two carried ones given theirs as a walk that began with three
        /// equations would leave them.
        fn filled() -> WorkedOnce {
            let mut worked = WorkedOnce::default();
            for at in 0..3 {
                worked.solved_for.insert(
                    (at, "x".to_string()),
                    Some(std::sync::Arc::new(Expr::Number(1.0))),
                );
                worked
                    .eq_reads
                    .insert(at, (None, vec![format!("name{at}")]));
                worked
                    .solve_shapes
                    .insert((at, "x".to_string()), super::SolveShape::Alone);
            }
            CARRIED_SHAPES.with(|cell| {
                let mut carried = cell.borrow_mut();
                carried.0 = 3;
                carried.1.clear();
                carried.2.clear();
                for at in 0..3 {
                    carried
                        .1
                        .insert((at, "x".to_string()), super::SolveShape::Alone);
                }
            });
            CARRIED_SOLVED.with(|cell| {
                let mut solved = cell.borrow_mut();
                solved.clear();
                for at in 0..3 {
                    solved.insert((at, "x".to_string()), None);
                }
            });
            worked
        }

        /// Which indices each of the five tables still answers for.
        fn held(worked: &WorkedOnce) -> [Vec<usize>; 5] {
            let sorted = |mut found: Vec<usize>| {
                found.sort_unstable();
                found
            };
            [
                sorted(worked.solved_for.keys().map(|(at, _)| *at).collect()),
                sorted(worked.eq_reads.keys().copied().collect()),
                sorted(worked.solve_shapes.keys().map(|(at, _)| *at).collect()),
                sorted(CARRIED_SHAPES.with(|cell| {
                    cell.borrow()
                        .1
                        .keys()
                        .map(|(at, _)| *at)
                        .collect::<Vec<_>>()
                })),
                sorted(
                    CARRIED_SOLVED
                        .with(|cell| cell.borrow().keys().map(|(at, _)| *at).collect::<Vec<_>>()),
                ),
            ]
        }

        #[test]
        fn a_replaced_equation_is_forgotten_by_every_table_that_keyed_it() {
            let mut worked = filled();
            worked.forget(1);
            assert_eq!(
                held(&worked),
                [vec![0, 2], vec![0, 2], vec![0, 2], vec![0, 2], vec![0, 2]],
                "the replaced index goes from all five and its neighbours stay"
            );
            assert!(
                CARRIED_SHAPES.with(|cell| cell.borrow().2.contains(&1)),
                "and the walks a retreat starts again are told not to keep it"
            );
        }

        #[test]
        fn a_tail_taken_back_is_forgotten_from_the_first_index_of_it() {
            let mut worked = filled();
            worked.forget_from(1);
            assert_eq!(
                held(&worked),
                [vec![0], vec![0], vec![0], vec![0, 1, 2], vec![0, 1, 2]],
                "the tail goes from the walk's own three and the carried two keep all"
            );
        }
    }
}

/// Whether a reduction refuses a member whose derivative the system
/// already holds. On by default, and `OXIDELICA_IMPLIED_ROW=0` takes it
/// back, so that both halves of a pair are measured with one binary.
/// The corpus under it first went past a 20 GB ceiling (m402); the
/// growth was one model climbing a ladder of derivatives, which
/// `MAX_REDUCED_ORDER` now stops, and the pass under it reads 961 / 753
/// against 961 / 752 without it, at the same peak (m403).
pub(in crate::compile) fn implied_row_refused() -> bool {
    implied_row_said(std::env::var("OXIDELICA_IMPLIED_ROW").ok().as_deref())
}

/// What the switch says. Only a `0` turns the rule off: the switch
/// was once an opt-in read by presence alone, and a presence test
/// would now read `=0` as on, the opposite of what was written.
pub(in crate::compile) fn implied_row_said(said: Option<&str>) -> bool {
    said != Some("0")
}

/// The highest order of time derivative a reduction may write, held
/// together with the implied row and taken back with it.
///
/// Mechanics is of index three: a position constraint is differentiated
/// to velocity and to acceleration, and the row that reaches the
/// acceleration names `der(der(r))`. One storey past that is room. What
/// the ceiling is for is a ladder: under the switch,
/// `PointGravityWithPointMasses2` came to reduce
/// `der(der(a_0[3])) - der(der(der(der(r_0[3]))))` at reduction 84,
/// each reduction differentiating the row the previous one had just
/// pushed, the gravity term `mu/|r|^3` growing a storey at a time and
/// the process from 1.4 GB without the switch to past 10 GB with it
/// (m403). Nothing else bounds that walk short of 256 reductions or two
/// million nodes, both far beyond what the memory survives.
pub(in crate::compile) const MAX_REDUCED_ORDER: usize = 3;

/// The highest order of derivative named in an expression: `x` is 0,
/// `der(x)` is 1, `der(der(x))` is 2, whether the derivative is written
/// as a call or carried as a name the reduction minted.
pub(in crate::compile) fn highest_derivative_order(expr: &Expr) -> usize {
    fn of_name(name: &str) -> usize {
        let mut rest = name;
        let mut order = 0;
        while let Some(inner) = rest.strip_prefix("der(") {
            order += 1;
            rest = inner;
        }
        order
    }
    // Every node is looked at, and a call to `der` counts one more than
    // what it wraps; a node met again inside the call counts less and
    // does not move the highest.
    let mut highest = 0;
    expr.for_each(&mut |inner| match inner {
        Expr::Ref(name) => highest = highest.max(of_name(name)),
        Expr::Call(name, args) if name == "der" && args.len() == 1 => {
            highest = highest.max(1 + highest_derivative_order(&args[0]));
        }
        _ => {}
    });
    highest
}

#[cfg(test)]
mod incidence_tests {
    use super::incidence_of;
    use oxidelica_parser::{BinOp, Expr};
    use std::sync::Arc;

    fn plus(l: Expr, r: Expr) -> Expr {
        Expr::Bin(BinOp::Add, Arc::new(l), Arc::new(r))
    }

    fn named(n: &str) -> Expr {
        Expr::Ref(n.to_string())
    }

    /// The four properties the matching leans on, asserted on the
    /// builder rather than through a matching, because two callers were
    /// routed onto it in one step and a matching reads a wrong row as a
    /// different answer rather than as a fault.
    ///
    /// The unknowns are deliberately given out of alphabetical order, so
    /// that a row sorted by index cannot be mistaken for a row sorted by
    /// name or left in the order the equation wrote it: `a = b` is
    /// written a before b and comes back as b before a, which is `[0,
    /// 1]`. Watched: without the sort the first row reads `[1, 0]`, and
    /// without the dedup the second reads `[0, 0]`.
    #[test]
    fn a_row_per_equation_sorted_by_index_each_unknown_once_and_strangers_dropped() {
        let unknowns = vec!["b".to_string(), "a".to_string()];
        let equations = vec![
            (named("a"), named("b")),
            (plus(named("b"), named("b")), named("p")),
            (Expr::Number(1.0), Expr::Number(2.0)),
            (named("p"), named("p")),
        ];
        assert_eq!(
            incidence_of(&equations, &unknowns),
            vec![vec![0, 1], vec![0], Vec::new(), Vec::new()],
            "a row per equation in order; sorted by index; one entry per \
             unknown; and `p`, which is no unknown of the block, dropped"
        );
    }
}

#[cfg(test)]
mod carried_shape_tests {
    use super::{carried_shape, SolveShape, CARRIED_SHAPES};
    use oxidelica_parser::{BinOp, Expr};

    fn begin(count: usize) {
        CARRIED_SHAPES.with(|cell| {
            let mut carried = cell.borrow_mut();
            carried.0 = count;
            carried.1.clear();
            carried.2.clear();
        });
    }

    /// A slope that names no parameter is simplified once, not twice:
    /// there is nothing to fold into it, so the second walk could not
    /// change the answer. A slope that does name one is still folded,
    /// and a parameter at zero still says the name is not held.
    #[test]
    fn a_slope_without_parameters_is_simplified_once() {
        let product = |a: &str, b: &str| {
            Expr::Bin(
                BinOp::Mul,
                std::sync::Arc::new(Expr::Ref(a.into())),
                std::sync::Arc::new(Expr::Ref(b.into())),
            )
        };
        let y = Expr::Ref("y".into());
        let none = Default::default();
        let before = oxidelica_parser::work::Work::here();
        let shape = super::solve_shape(&product("x", "z"), &y, "x", &none);
        let spent = oxidelica_parser::work::Work::here().since(before);
        assert!(matches!(shape, SolveShape::Slope(Some(_))));
        assert_eq!(spent.simplify_calls, 1);
        let zero = FromIterator::from_iter([("k".to_string(), 0.0)]);
        let shape = super::solve_shape(&product("x", "k"), &y, "x", &zero);
        assert!(matches!(shape, SolveShape::ZeroSlope(_)));
    }

    /// A shape worked out once is handed back for the same equation
    /// and name, while an index a hidden constraint replaced, or one
    /// past the equations the walks began with, is worked out afresh.
    /// The second equation is given a different body under the same
    /// index on purpose: only a carried answer can ignore it.
    #[test]
    fn a_shape_is_carried_only_where_the_equation_is_the_same() {
        let params = Default::default();
        let alone = (Expr::Ref("x".into()), Expr::Ref("y".into()));
        let scaled = (
            Expr::Bin(
                BinOp::Mul,
                std::sync::Arc::new(Expr::Ref("x".into())),
                std::sync::Arc::new(Expr::Ref("x".into())),
            ),
            Expr::Ref("y".into()),
        );
        let fresh = |eq: (&Expr, &Expr)| {
            matches!(
                super::solve_shape(eq.0, eq.1, "x", &params),
                SolveShape::Alone
            )
        };
        assert!(fresh((&alone.0, &alone.1)));
        assert!(!fresh((&scaled.0, &scaled.1)));

        begin(2);
        let first = carried_shape(0, &alone.0, &alone.1, "x", &params);
        assert!(matches!(first, SolveShape::Alone));
        let again = carried_shape(0, &scaled.0, &scaled.1, "x", &params);
        assert!(
            matches!(again, SolveShape::Alone),
            "carried from the first walk"
        );

        CARRIED_SHAPES.with(|cell| cell.borrow_mut().2.push(0));
        let replaced = carried_shape(0, &scaled.0, &scaled.1, "x", &params);
        assert!(
            !matches!(replaced, SolveShape::Alone),
            "a replaced row is not read"
        );

        let past = carried_shape(5, &alone.0, &alone.1, "x", &params);
        assert!(matches!(past, SolveShape::Alone));
        let past_again = carried_shape(5, &scaled.0, &scaled.1, "x", &params);
        assert!(
            !matches!(past_again, SolveShape::Alone),
            "nothing past the count is kept"
        );
        begin(0);
    }

    /// An equation solved for a name in one walk is handed back to the
    /// next for the same index, and the same guards hold as for the
    /// shapes: a replaced index and one past the count are solved
    /// afresh. The second body differs under the same index on purpose.
    #[test]
    fn a_solve_is_carried_only_where_the_equation_is_the_same() {
        let params = Default::default();
        let first = (Expr::Ref("x".into()), Expr::Ref("y".into()));
        let other = (Expr::Ref("x".into()), Expr::Ref("z".into()));
        let solves_to = |answer: super::CarriedSolve, to: &str| matches!(answer.as_deref(), Some(Expr::Ref(n)) if n == to);
        begin(2);
        super::CARRIED_SOLVED.with(|cell| cell.borrow_mut().clear());
        let once = super::carried_solve(0, &first.0, &first.1, "x", &params);
        assert!(solves_to(once, "y"));
        let again = super::carried_solve(0, &other.0, &other.1, "x", &params);
        assert!(solves_to(again, "y"), "carried from the first walk");

        CARRIED_SHAPES.with(|cell| cell.borrow_mut().2.push(0));
        let replaced = super::carried_solve(0, &other.0, &other.1, "x", &params);
        assert!(solves_to(replaced, "z"), "a replaced row is not read");

        let past = super::carried_solve(5, &first.0, &first.1, "x", &params);
        assert!(solves_to(past, "y"));
        let past_again = super::carried_solve(5, &other.0, &other.1, "x", &params);
        assert!(solves_to(past_again, "z"), "nothing past the count is kept");
        begin(0);
        super::CARRIED_SOLVED.with(|cell| cell.borrow_mut().clear());
    }
}

#[cfg(test)]
mod theorem_tests {
    use super::for_the_theorem;
    use crate::*;
    use oxidelica_parser::BinOp;

    fn r(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
        Expr::Bin(op, std::sync::Arc::new(a), std::sync::Arc::new(b))
    }

    /// The equation of a prismatic joint's rotation entry on the axis
    /// `{1,0,0}`: `y = c + T*(e*s)` with `e` a parameter that is zero.
    /// No rearrangement solves it for `T`, since the slope is zero, and
    /// that is no reason to hand it to the theorem, which would divide
    /// by the same zero. An equation that really is nonlinear in its
    /// name still goes to the theorem, and with `e` nonzero the first
    /// one is a linear equation that the rearrangement answers.
    #[test]
    fn a_zero_slope_is_no_ground_for_the_theorem() {
        let lhs = r("y");
        let rhs = bin(
            BinOp::Add,
            r("c"),
            bin(BinOp::Mul, r("T"), bin(BinOp::Mul, r("e"), r("s"))),
        );
        let zero: crate::compile::FxMap<String, f64> =
            [("e".to_string(), 0.0)].into_iter().collect();
        assert!(!for_the_theorem(&lhs, &rhs, "T", &zero));

        let one: crate::compile::FxMap<String, f64> =
            [("e".to_string(), 1.0)].into_iter().collect();
        assert!(!for_the_theorem(&lhs, &rhs, "T", &one));

        let cubic = bin(
            BinOp::Add,
            bin(BinOp::Mul, r("q"), bin(BinOp::Mul, r("q"), r("q"))),
            r("q"),
        );
        assert!(for_the_theorem(&cubic, &r("x"), "q", &zero));
    }
}

#[cfg(test)]
mod attempt_order_tests {
    // This module asserts about the order the walk tries members in and
    // the ceiling on how many it may try. It stands with the order, which
    // already reads the ceiling. Left in compile.rs, it was that file
    // reading down into the stages below it, a direction nothing else
    // there takes.
    use super::attempt_order;
    use crate::compile::limits::MAX_SINGULAR_ATTEMPTS;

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

#[cfg(test)]
mod slope_memo_tests {
    use super::{open_slope_memo, reduction_solve, solve_shape, SolveShape, SLOPE_MEMO};
    use oxidelica_parser::{BinOp, Expr};
    use std::sync::Arc;

    fn times_k(name: &str) -> Expr {
        Expr::Bin(
            BinOp::Mul,
            Arc::new(Expr::Ref(name.to_string())),
            Arc::new(Expr::Ref("k".to_string())),
        )
    }

    /// The same equation and name under the same parameters is answered
    /// from the table; another name is asked afresh, and parameters that
    /// moved empty the table, so the zero they now make is seen.
    #[test]
    fn a_slope_is_remembered_only_while_the_parameters_stand() {
        let y = Expr::Ref("y".to_string());
        let one = FromIterator::from_iter([("k".to_string(), 1.0)]);
        open_slope_memo(&one);
        let first = solve_shape(&times_k("x"), &y, "x", &one);
        assert!(matches!(first, SolveShape::Slope(Some(_))));
        let again = solve_shape(&times_k("x"), &y, "x", &one);
        assert!(matches!(again, SolveShape::Slope(Some(_))));
        assert_eq!(
            SLOPE_MEMO.with(|m| m.borrow().shapes.len()),
            1,
            "a repeat is a hit"
        );
        let _ = solve_shape(&times_k("x"), &y, "y", &one);
        assert_eq!(
            SLOPE_MEMO.with(|m| m.borrow().shapes.len()),
            2,
            "another name is asked"
        );

        let zero = FromIterator::from_iter([("k".to_string(), 0.0)]);
        open_slope_memo(&zero);
        let moved = solve_shape(&times_k("x"), &y, "x", &zero);
        assert!(
            matches!(moved, SolveShape::ZeroSlope(_)),
            "parameters that moved are asked again"
        );
    }

    /// The linear solve keeps its answer under one table and works it
    /// out again under another.
    #[test]
    fn a_solve_is_asked_again_when_the_parameters_move() {
        let y = Expr::Ref("y".to_string());
        let two = FromIterator::from_iter([("k".to_string(), 2.0)]);
        open_slope_memo(&two);
        let halved = reduction_solve(&times_k("x"), &y, "x", &two);
        assert_eq!(reduction_solve(&times_k("x"), &y, "x", &two), halved);
        assert!(halved.is_some());
        let zero = FromIterator::from_iter([("k".to_string(), 0.0)]);
        open_slope_memo(&zero);
        let none = reduction_solve(&times_k("x"), &y, "x", &zero);
        assert_eq!(
            none, None,
            "a slope the new table makes zero solves nothing"
        );
    }
}

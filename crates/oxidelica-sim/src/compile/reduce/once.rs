//! One pass of index reduction: differentiating the constraints that
//! hold no state, matching what is left of the system, and deciding
//! whether to go round again.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of two
//! names and the order of the blocks: four test modules have to end the
//! file. A fifth, about the rows the equalities already give, followed
//! later from `compile.rs`.

use crate::compile::names::{names_as_written, names_once_each};
use crate::compile::reduce::matching::{
    alternating_path_enabled, alternating_path_names, attempt_order, carried_solve,
    eq_reads_enabled, for_the_theorem, highest_derivative_order, impl_cache_enabled,
    implicit_enabled, implicit_ring_kept, implied_row_refused, incidence_of, match_order_enabled,
    order_by_solve_cost, probing_victims, repeat_member_enabled, try_match, EqRead, Reduction,
    SelectionRecord, CARRIED_SHAPES, CARRIED_SOLVED, MAX_REDUCED_ORDER, MAX_RETREATS,
};
use crate::compile::reduce::ties::{
    constant_candidates, dependent_row_check, dummy_once, fold_keeps_unknowns, held_row,
    refuses_a_held_row, refuses_a_repeat_supply, start_divisors_read, supply_once_said,
    system_holds_the_dummy, zero_forgets_an_unknown,
};
use crate::compile::reduce::victim::choose_the_victim;
use crate::compile::sort::equations::derivative_name;
// The two ceilings and the one switch this stage works under stand with
// the other limits.
use crate::compile::limits::{max_constraint_nodes, when_still_open, MAX_INDEX_REDUCTIONS};
use crate::compile::reduce::matching::worked_once::WorkedOnce;
// The tables the present compile keeps are read by stages that are not
// this one.
use crate::compile::{EVER_GROUNDED, REFUSED_VICTIMS, RETREAT_TO, UNWRITTEN, WHEN_STILL};
use crate::*;

/// Match every equation to an unknown, reducing the index where that
/// cannot be done.
///
/// An equation that cannot be matched is a constraint of the DAE, and
/// one step of Pantelides with dummy derivatives is taken for it:
/// differentiate the constraint and *add* the result (the original
/// stays, so it keeps holding exactly - no drift, no stabilisation
/// term), then demote one state appearing in it to an algebraic
/// unknown. Its former state equation determines the dummy that
/// replaces its derivative, which restores the balance.
///
/// Where that equation constrains no state, another member of the
/// singular subset the failed matching walked through is
/// differentiated in its place - see [`attempt_order`].
///
/// A reduction may find nothing but anchored states to demote while
/// an earlier reduction spent a free one on its way: the pendulum
/// with a damper spends `body1.frame_a.r_0[3]` on the damper's own
/// connection at reduction 1, because its slope there is 1 and the
/// damper's guarded length weighs nothing, and by reduction 4 the
/// orientation row has only the two joint coordinates the model
/// fixed. Nothing chosen at reduction 4 can be right then. The
/// mistake was made at reduction 1, so it is undone there: the walk
/// starts again with that victim refused at that reduction, and the
/// earlier reduction takes another state it reaches. A refusal stands
/// only where it leaves a choice. A walk that still loses an anchor
/// after [`MAX_RETREATS`] retreats is given up, and the first walk is
/// taken whole, as it was before there was a retreat.
#[expect(clippy::too_many_arguments)]
pub(in crate::compile) fn reduce_index(
    states: Vec<String>,
    unknowns: Vec<String>,
    algebraic_eqs: Vec<(Expr, Expr)>,
    state_rhs: &mut HashMap<String, Expr>,
    params: &crate::compile::FxMap<String, f64>,
    start_env: &crate::compile::FxMap<String, f64>,
    at_time: f64,
    anchored: &dyn Fn(&str) -> bool,
    resuming: bool,
    programs: &HashMap<String, ClassDef>,
) -> Result<Reduction, SimError> {
    super::matching::open_slope_memo(params);
    // A rebuild during the run remembers which victims the first build's
    // retreats refused: forgotten, the rebuild takes again the rotor
    // angle the start had to give back. `OXIDELICA_NO_RESUME_KEEP_REFUSED`
    // turns it off.
    if !(resuming && std::env::var_os("OXIDELICA_NO_RESUME_KEEP_REFUSED").is_none()) {
        REFUSED_VICTIMS.with(|set| set.borrow_mut().clear());
    }
    CARRIED_SHAPES.with(|cell| {
        let mut carried = cell.borrow_mut();
        carried.0 = algebraic_eqs.len();
        carried.1.clear();
        carried.2.clear();
    });
    CARRIED_SOLVED.with(|cell| cell.borrow_mut().clear());
    let original_rhs = state_rhs.clone();
    let mut retreats = 0usize;
    loop {
        RETREAT_TO.with(|cell| cell.set(None));
        let outcome = reduce_index_once(
            states.clone(),
            unknowns.clone(),
            algebraic_eqs.clone(),
            state_rhs,
            params,
            start_env,
            at_time,
            anchored,
            resuming,
            programs,
            true,
        );
        let Some(refused) = RETREAT_TO.with(std::cell::Cell::take) else {
            return outcome;
        };
        // Out of retreats with an anchor still to lose: the refusals
        // bought nothing, and a walk half bent by them is neither the
        // first walk nor one that keeps the anchor. The first walk is
        // taken again, whole.
        if retreats == MAX_RETREATS {
            REFUSED_VICTIMS.with(|set| set.borrow_mut().clear());
            *state_rhs = original_rhs.clone();
            let _ = take_minted_derivatives();
            let _ = take_needed_derivatives();
            return reduce_index_once(
                states,
                unknowns,
                algebraic_eqs,
                state_rhs,
                params,
                start_env,
                at_time,
                anchored,
                resuming,
                programs,
                false,
            );
        }
        if probing_victims() {
            eprintln!(
                "retreat: reduction {} may not take `{}`, starting again",
                refused.0, refused.1
            );
        }
        REFUSED_VICTIMS.with(|set| set.borrow_mut().push(refused));
        *state_rhs = original_rhs.clone();
        let _ = take_minted_derivatives();
        let _ = take_needed_derivatives();
        retreats += 1;
    }
}

/// Whether the differentiated row `a - b = 0` already follows from the
/// bare equalities the system holds.
///
/// The quasi-static library ties every reference angle of a network
/// together with written aliases, and each component also writes
/// `omega = der(gamma)` for one of them. In a transformer whose
/// secondary is a delta, the matching stumbles on the same alias
/// `l1sigma.plug_n.gamma = plugToPins_n.plug_n.gamma` four reductions
/// running (`TransformerTestbench`, reductions 7 to 10). Each time
/// the equation differentiates to the same first derivative,
/// `der(l2sigma.plug_p.gamma) - l1sigma.inductor[1].omega`, which an
/// earlier reduction had already put in the system as
/// `l2sigma.omega - l1sigma.inductor[1].omega` beside
/// `l2sigma.omega = der(l2sigma.plug_p.gamma)`. A row the system can
/// already derive determines nothing, yet each copy spent a state, and
/// the last reduction was left with `314.159 - 314.159 = 0` and no
/// state to take. Such a member is refused like one that reaches no
/// state, and the next member of the singular subset is tried.
///
/// Only the shape the fault has is read: a row that is the difference
/// of two names, checked against the classes the system's bare
/// equalities - `a = b` and `a - b = 0` - draw. Anything else is not
/// claimed to follow, so the reduction goes on as it did.
pub(in crate::compile) fn row_follows_from_aliases(row: &Expr, system: &[(Expr, Expr)]) -> bool {
    let pair = |e: &Expr| -> Option<(String, String)> {
        match e {
            Expr::Bin(oxidelica_parser::BinOp::Sub, a, b) => match (&**a, &**b) {
                (Expr::Ref(a), Expr::Ref(b)) => Some((a.clone(), b.clone())),
                _ => None,
            },
            _ => None,
        }
    };
    let Some((a, b)) = pair(row) else {
        return false;
    };
    let mut parent: super::fx::FxMap<String, String> = Default::default();
    fn find(parent: &mut super::fx::FxMap<String, String>, x: &str) -> String {
        let mut at = x.to_string();
        while let Some(up) = parent.get(&at) {
            if up == &at {
                break;
            }
            at = up.clone();
        }
        at
    }
    for (l, r) in system {
        let edge = match (l, r) {
            (Expr::Ref(x), Expr::Ref(y)) => Some((x.clone(), y.clone())),
            (other, Expr::Number(z)) if *z == 0.0 => pair(other),
            _ => None,
        };
        if let Some((x, y)) = edge {
            let (rx, ry) = (find(&mut parent, &x), find(&mut parent, &y));
            if rx != ry {
                parent.insert(rx, ry);
            }
        }
    }
    find(&mut parent, &a) == find(&mut parent, &b)
}

/// Whether a name the reduction has just minted is one the model
/// already carries, and so not this walk's to define.
///
/// A reduction mints the name of a derivative afresh each time, and
/// three places in the walk hand one over: the definitions gathered
/// before any supply, the name each supply is for, and the definitions
/// that differentiating a supply gathers in its turn. All three ask the
/// same question of the same three tables, because a name already
/// answered for needs no second answer - `der(x)` is an unknown in its
/// own right wherever the model wrote `der(x)` itself, and defining it
/// again would state one equation too many and leave the system
/// unbalanced.
///
/// The question was written out three times, and the instrument said
/// what that cost. Of the eleven mutants standing over the three
/// copies, the four over the middle one were caught and the seven over
/// the other two survived: the rule was tested where it happened to be
/// reached and nowhere else, and either of the other two copies could
/// have been deleted without a test saying so. `cargo mutants --file
/// crates/oxidelica-sim/src/compile.rs --examine-re reduce_index_once`
/// is the pipe that printed it.
fn already_the_model_s_own(
    minted: &str,
    minted_defs: &HashMap<String, Expr>,
    unknowns: &[String],
    states: &[String],
) -> bool {
    minted_defs.contains_key(minted)
        || unknowns.iter().any(|u| u == minted)
        || states.iter().any(|s| s == minted)
}

/// Which of a reduction's candidate definitions the written candidates
/// ground, given the names each one reads.
///
/// A candidate is grounded when every name it reads is one the fold may
/// lean on: a name the system does not hold as an unknown - a
/// parameter, a state, a constant - or another candidate already
/// grounded. A candidate that reads its own name grounds nothing,
/// whatever else it reads, because what it would lean on is the answer
/// it is being asked for.
///
/// The rule is a fixpoint and not a pass, because the candidates come
/// in the order their equations do and not in the order they ground
/// each other: a rotation's product of folded entries is grounded only
/// once the entries are, which may be a later turn of the same loop.
///
/// Why grounding is asked at all is written where it is used. What
/// belongs here is that the three readings - the name itself, the
/// unknown, the one already grounded - are each a way the fixpoint can
/// be wrong, and until this was its own name the instrument stood over
/// all three and none of them had a test: `cargo mutants --file
/// crates/oxidelica-sim/src/compile.rs --examine-re reduce_index_once`.
fn grounded_candidates(
    names: &[&str],
    reads: &[Vec<String>],
    unknown_set: &super::fx::FxSet<&str>,
) -> super::fx::FxSet<String> {
    let mut grounded: super::fx::FxSet<String> = Default::default();
    loop {
        let mut grew = false;
        for (name, refs) in names.iter().zip(reads) {
            if grounded.contains(*name) {
                continue;
            }
            if refs
                .iter()
                .all(|r| r != name && (!unknown_set.contains(r.as_str()) || grounded.contains(r)))
            {
                grounded.insert((*name).to_string());
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    grounded
}

/// Fold every candidate the parameters answer for into the number they
/// make of it, to a fixpoint, and clear the names a folded candidate
/// used to read.
///
/// Only a grounded candidate is folded - one this reduction grounded or
/// an earlier one did - for the reason written where grounding is
/// asked. A fold that would give back zero while the candidate still
/// reads an unknown no fold has valued is refused and the definition
/// kept: that zero is not an answer, it is the candidate forgetting the
/// only reference it made to a name nothing else grounds.
///
/// The fixpoint turns on `tried`, which holds how many inputs each
/// candidate was last offered. The parameters do not move and the
/// valued names only grow, so a candidate offered as many as before is
/// being asked the same question, and its answer was not a number then
/// either.
///
/// Seven of the mutants the instrument stands over this phase survived
/// before it had a name of its own: both halves of the grounding test
/// and the conjunction between them, the count of inputs, the zero that
/// forgets and the conjunction that guards it. Each of the six readings
/// decides whether a definition the rest of the reduction leans on
/// stays or goes, and none of them had a test.
fn fold_the_candidates(
    candidates: &mut [(String, std::sync::Arc<Expr>, usize)],
    reads: &mut [Vec<String>],
    grounded: &super::fx::FxSet<String>,
    ever: &std::collections::HashSet<String>,
    params: &crate::compile::FxMap<String, f64>,
    unknown_set: &super::fx::FxSet<&str>,
) {
    let mut known: super::fx::FxMap<String, f64> = Default::default();
    let mut tried: Vec<usize> = vec![usize::MAX; candidates.len()];
    loop {
        let mut grew = false;
        for (slot, (name, expr, _)) in candidates.iter_mut().enumerate() {
            if !grounded.contains(name) && !ever.contains(name) {
                continue;
            }
            if matches!(**expr, Expr::Number(_)) {
                continue;
            }
            let wanted: HashMap<&str, f64> = reads[slot]
                .iter()
                .filter_map(|r| {
                    params
                        .get(r)
                        .or_else(|| known.get(r))
                        .map(|v| (r.as_str(), *v))
                })
                .collect();
            if wanted.is_empty() {
                continue;
            }
            if tried[slot] == wanted.len() {
                continue;
            }
            tried[slot] = wanted.len();
            let folded = simplify(&crate::symbolic::substitute_all(expr, &wanted));
            if let Expr::Number(value) = folded {
                // A zero that came from a factor the parameters hold at
                // zero, multiplying an unknown no earlier fold has
                // valued, is the same forgetting the grounding rule
                // guards against, met by a name the fixpoint grounded
                // through that very unknown. `SMEE_LoadDump` folded its
                // phases' `V_m.im = (2/pi)*N.im*i` to 0 so, and the
                // converter current's differentiated alias came out an
                // identity row: a singular Jacobian at the first points.
                let forgets = fold_keeps_unknowns()
                    && zero_forgets_an_unknown(value, &reads[slot], unknown_set, &known);
                if value.is_finite() && !forgets {
                    known.insert(name.clone(), value);
                    *expr = std::sync::Arc::new(folded);
                    reads[slot].clear();
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
}

/// What the written starts and the candidates between them work out to
/// at the start, for reading a divisor by.
///
/// A start nobody wrote is no value: the zero a variable carries for
/// want of a declaration says nothing about the model, and reading a
/// divisor by it would condemn a definition the model never asked
/// about. So the starts are taken without the ones that were never
/// written, and a candidate earns a value only once every name it reads
/// already has one - to a fixpoint, because a candidate's inputs may be
/// other candidates. A value that is not finite is not a value either.
fn valued_at_the_start(
    candidates: &[(String, std::sync::Arc<Expr>, usize)],
    reads: &[Vec<String>],
    start_env: &crate::compile::FxMap<String, f64>,
    unwritten: &std::collections::HashSet<String>,
    at_time: f64,
) -> crate::compile::FxMap<String, f64> {
    let mut valued: crate::compile::FxMap<String, f64> = start_env
        .iter()
        .filter(|(name, _)| !unwritten.contains(*name))
        .map(|(name, value)| (name.clone(), *value))
        .collect();
    loop {
        let mut grew = false;
        for ((name, expr, _), refs) in candidates.iter().zip(reads) {
            if valued.contains_key(name) {
                continue;
            }
            if !refs.iter().all(|r| valued.contains_key(r)) {
                continue;
            }
            let value = eval(expr, &EvalCtx::without_bodies(&valued, at_time));
            if let Ok(value) = value {
                if value.is_finite() {
                    valued.insert(name.clone(), value);
                    grew = true;
                }
            }
        }
        if !grew {
            break;
        }
    }
    valued
}

/// What is known of each denominator, keyed by the address of its tree:
/// the tree itself (which keeps the address from being reused), the names
/// it reads, and the last verdict with the bits of the time and the values
/// it was given under.
type DenominatorReads =
    super::fx::FxMap<usize, (std::sync::Arc<Expr>, Vec<String>, Option<(Vec<u64>, bool)>)>;

/// Whether a candidate definition may be kept, read by its divisor at
/// the start.
///
/// `r3.R_rel.T[2,3]` taken out of a rotation's product divides by an
/// entry that is zero for the joint's own axis, and the start a
/// reduction builds on that definition reads NaN. So a definition whose
/// divisor reads zero is no definition at the start and goes.
///
/// Two kept cases are the whole care of this reading, and neither is
/// the interesting one. A candidate that divides by nothing is kept
/// because the question was never asked of it. A divisor whose names
/// the starts cannot work out is kept because an unread divisor is not
/// a zero - condemning it would be the same mistake as reading a start
/// nobody wrote.
///
/// The denominator's own tree is read once and remembered, on the same
/// terms as a candidate's names: the key is the tree's address, and the
/// tree is kept beside the names so the address stays its own.
fn divisor_is_no_zero_at_the_start(
    expr: &std::sync::Arc<Expr>,
    valued: &crate::compile::FxMap<String, f64>,
    denominator_reads: &mut DenominatorReads,
    at_time: f64,
) -> bool {
    let Expr::Bin(oxidelica_parser::BinOp::Div, _, den) = expr.as_ref() else {
        return true;
    };
    let key = std::sync::Arc::as_ptr(den) as usize;
    let refs = denominator_reads.entry(key).or_insert_with(|| {
        let mut all = Vec::new();
        den.collect_refs(&mut all);
        (
            std::sync::Arc::clone(den),
            all.into_iter().map(str::to_string).collect(),
            None,
        )
    });
    let mut bits = Vec::with_capacity(refs.1.len() + 1);
    bits.push(at_time.to_bits());
    for r in &refs.1 {
        match valued.get(r.as_str()) {
            Some(v) => bits.push(v.to_bits()),
            None => return true,
        }
    }
    let memo = std::env::var_os("OXIDELICA_NO_DIVISOR_MEMO").is_none();
    if memo {
        if let Some((seen, verdict)) = &refs.2 {
            if *seen == bits {
                return *verdict;
            }
        }
    }
    let at = eval(den, &EvalCtx::without_bodies(valued, at_time));
    let verdict = !matches!(at, Ok(value) if value.abs() < 1e-12);
    if memo {
        refs.2 = Some((bits, verdict));
    }
    verdict
}

/// One walk of index reduction, which is to say one without a retreat -
/// retreating is [`reduce_index`]'s business above it.
///
/// Each turn of the walk matches the algebraic equations against the
/// unknowns of the block. A matching that covers every unknown is the
/// answer, and the walk ends on it. Where an equation cannot be
/// matched, that equation and the singular subset the failed matching
/// walked through are what the next turn works on: a member of the
/// subset is differentiated, a state it constrains is demoted to a
/// dummy unknown standing for its derivative, and the enlarged system
/// is matched again. [`MAX_INDEX_REDUCTIONS`] bounds the turns, and the
/// refusal at that bound names the equation that still could not be
/// matched.
///
/// The body is four nested stretches, none of them short, and knowing
/// which is which is most of finding anything in here. The outer `loop`
/// is the walk itself, one turn per reduction. Inside it a second
/// `loop` runs the turn twice at most: once where a supply may reach
/// only an empty column, and again along alternating paths if the
/// first pass reached nothing - that second pass is what `path_mode`
/// says and [`alternating_path_enabled`] is what allows it. Inside
/// that, a `for` over [`attempt_order`] tries the members of the
/// singular subset one at a time. And one member's attempt is a closure
/// called where it stands, so that a `return` inside it means "this
/// member supplied no definition, try the next" without leaving either
/// loop; the `match` below the closure reads that answer. The attempt
/// is where the work is - the candidates, the settling fixpoint, the
/// implicit rule, the differentiated constraint and the dummy - and
/// each of its phases carries a paragraph of its own.
#[expect(clippy::too_many_arguments)]
fn reduce_index_once(
    mut states: Vec<String>,
    mut unknowns: Vec<String>,
    mut algebraic_eqs: Vec<(Expr, Expr)>,
    state_rhs: &mut HashMap<String, Expr>,
    params: &crate::compile::FxMap<String, f64>,
    start_env: &crate::compile::FxMap<String, f64>,
    at_time: f64,
    anchored: &dyn Fn(&str) -> bool,
    resuming: bool,
    programs: &HashMap<String, ClassDef>,
    may_retreat: bool,
) -> Result<Reduction, SimError> {
    CARRIED_SHAPES.with(|cell| cell.borrow_mut().2.clear());
    let mut dummies: HashMap<String, String> = HashMap::new();
    // Which reduction demoted each state, for a retreat to name.
    let mut taken_at: HashMap<String, usize> = HashMap::new();
    EVER_GROUNDED.with(|set| set.borrow_mut().clear());
    // States named in the right-hand side of an already-demoted state:
    // when `y` goes, its `der(y) = vy` marks `vy` as the companion the
    // next differentiation level should demote. Preferring companions
    // keeps each level of a chain of constraints demoting at its own
    // level - a velocity constraint takes a velocity, not a position
    // that happens to be numerically larger at this instant.
    let mut companions: Vec<String> = Vec::new();
    // Per reduction: the constraint residual, the demoted victim and
    // the states that were candidates - the runtime monitor watches the
    // victim's sensitivity against the alternatives and asks for a
    // re-selection while the numbers are still healthy.
    let mut selection_records: Vec<SelectionRecord> = Vec::new();
    let mut reductions = 0usize;
    // The derivatives the walk has given names to, carried across
    // reductions. They arrive already grounded - each was built out of
    // states, parameters, dummies and other minted names at the moment
    // it was made - so they are handed to the walk directly rather than
    // offered to the fixpoint, which sees only `der(a) = der(b)` pairs
    // and settles neither.
    let mut minted_defs: HashMap<String, Expr> = HashMap::new();
    // The equations the matching has handed to be differentiated, over
    // every reduction of the walk and not only the one under way. Read
    // under `OXIDELICA_SUPPLY_ONCE`, which is `=5` unless said
    // otherwise and which `=0` takes back: `=1` refuses a member whose
    // supply would differentiate such an equation again, `=2` also a
    // member that is one, `=4` (see `dependent_row_check`) a member
    // whose rows the system
    // already holds by any road, and `=5` the rule of `=1` first and
    // that of `=4` after it (docs/ANALYSIS.md, m406 to m408).
    let mut differentiated_ever: Vec<usize> = Vec::new();
    // What each equation solves for, worked once. Rearranging an
    // equation for a name is the dearest thing in this loop - it
    // differentiates the equation and folds the result three times -
    // and it is asked afresh at every reduction for every equation
    // and every name in it, though the answer cannot have changed:
    // the list of equations is only ever appended to here, so the
    // pair at a given index is the pair that was there before.
    //
    // That is the bracket the tables need, and it is what keeps the
    // key small: inside one call the equation is held still by its
    // index, so what is left to name is the index and the variable.
    // Both halves are bounded - a name is asked for only where the
    // equation mentions it - so a remembered refusal costs no more
    // than a remembered answer.
    //
    // What the candidate loop reads off an equation before it asks who
    // is an unknown - the folded other side of a plain name, and the
    // names the equation mentions - depends on the equation alone, and
    // so does the dear half of the matching's rank, so all three ride
    // that one bracket and that one index. Which of the names are
    // unknowns of the block moves between reductions and is asked
    // afresh each time.
    //
    // They are held together because they are forgotten together; the
    // `worked_once` module above says why that is the whole of the
    // reason.
    let mut worked = WorkedOnce::default();
    // The names a candidate reads, kept by the candidate's own tree.
    // A candidate is an `Arc` handed out of `solved_for` or `eq_reads`,
    // so the same tree comes back reduction after reduction; the entry
    // holds the `Arc`, which keeps the address from being reused and the
    // tree from changing under it, so an entry never goes stale.
    let mut candidate_reads: super::fx::FxMap<usize, (std::sync::Arc<Expr>, Vec<String>)> =
        Default::default();
    // The names a dividing candidate's denominator reads, kept by the
    // denominator's own tree on the same terms as `candidate_reads`:
    // the entry holds the `Arc`, so the address cannot be reused. Only
    // the list of names is kept; the value is asked afresh each time,
    // because what is valued moves between reductions.
    let mut denominator_reads: DenominatorReads = Default::default();
    let reads_kept = eq_reads_enabled();
    let mut last_failed: Option<usize> = None;
    // The search asked at a stumble has a size of its own: each answer
    // rewrites one equation, and a rewrite the matching stumbles on
    // again must not be rewritten for ever.
    let mut stumble_rewrites = 0usize;
    const MAX_STUMBLE_REWRITES: usize = 32;
    let (matched_eq, eq_vars, n_alg) = loop {
        let eq_vars = incidence_of(&algebraic_eqs, &unknowns);

        // Cheapest-to-solve unknown first. The matching is otherwise
        // indifferent about which unknown an equation takes, and the
        // indifference is what hands a product equation to a factor
        // and makes the run divide by another unknown of the block.
        let mut eq_vars = eq_vars;
        if match_order_enabled() {
            order_by_solve_cost(&mut eq_vars, &algebraic_eqs, &unknowns, &mut worked, params);
        }
        let eq_vars = eq_vars;

        let n_alg = unknowns.len();
        let mut matched_eq: Vec<Option<usize>> = vec![None; n_alg];
        let mut failed = None;
        for eq in 0..algebraic_eqs.len() {
            let mut visited = vec![false; n_alg];
            if !try_match(eq, &eq_vars, &mut matched_eq, &mut visited) {
                failed = Some((eq, visited));
                break;
            }
        }
        let Some((failed_eq, visited)) = failed else {
            // Every equation has an unknown, which is what the matching
            // can see. A constraint on states written as the sum of
            // several linear equations is what it cannot, and it is
            // written out here as one equation so that the matching
            // stumbles on it and reduction takes it like any other -
            // see the `hidden` module for the five-phase star.
            if hidden_constraint_enabled() {
                if let Some((replaced, lhs)) =
                    crate::hidden::hidden_constraint(&algebraic_eqs, &unknowns, &states, params)
                {
                    if probing_victims() {
                        let (old_l, old_r) = &algebraic_eqs[replaced];
                        eprintln!(
                            "hidden-constraint: {} = {} stands in for {} = {}",
                            lhs.describe(),
                            0,
                            old_l.describe(),
                            old_r.describe()
                        );
                    }
                    algebraic_eqs[replaced] = (lhs, Expr::Number(0.0));
                    worked.forget(replaced);
                    continue;
                }
            }
            break (matched_eq, eq_vars, n_alg);
        };

        // A star whose zero-sequence current is pinned by the sum of
        // several linear rows, met where the matching stumbles rather
        // than after it succeeds: an isolated star behind an open
        // switch stops the matching on its own balance,
        // `tb.starpoint.i = 0`, and differentiating that row leaves the
        // machine's loop underdetermined (`IMC_DOL_Polyphase`,
        // /tmp/m872). The search is asked here only in its narrowest
        // form, because the wide one - asked at every stumble over the
        // whole system - cost eleven models (park m781): the row
        // stumbled on must be one the search reads, the search runs on
        // the subset the failed matching walked through, and what it
        // finds must pin one name alone and differ from what stands.
        if hidden_constraint_enabled()
            && crate::hidden::hidden_at_stumble_enabled()
            && stumble_rewrites < MAX_STUMBLE_REWRITES
            && crate::hidden::reads_as_linear_row(
                &algebraic_eqs[failed_eq],
                &unknowns,
                &states,
                params,
            )
        {
            let mut subset: Vec<usize> = vec![failed_eq];
            for (v, seen) in visited.iter().enumerate() {
                if *seen {
                    if let Some(e) = matched_eq[v] {
                        subset.push(e);
                    }
                }
            }
            let sub_eqs: Vec<(Expr, Expr)> =
                subset.iter().map(|&e| algebraic_eqs[e].clone()).collect();
            let found = crate::hidden::hidden_constraint(&sub_eqs, &unknowns, &states, params)
                .map(|(i, lhs)| (subset[i], lhs))
                .filter(|(i, lhs)| algebraic_eqs[*i] != (lhs.clone(), Expr::Number(0.0)))
                .filter(|(_, lhs)| crate::hidden::pins_one_name(lhs, &unknowns, &states, params));
            if let Some((replaced, lhs)) = found {
                if probing_victims() {
                    eprintln!(
                        "hidden-at-stumble: {} = 0, stumbled on {} = {}",
                        lhs.describe(),
                        algebraic_eqs[failed_eq].0.describe(),
                        algebraic_eqs[failed_eq].1.describe()
                    );
                }
                stumble_rewrites += 1;
                algebraic_eqs[replaced] = (lhs, Expr::Number(0.0));
                worked.forget(replaced);
                continue;
            }
        }

        if reductions >= MAX_INDEX_REDUCTIONS {
            let (lhs, rhs) = &algebraic_eqs[failed_eq];
            return err(format!(
            "structurally singular model: equation `{} = {}` still cannot be matched after {MAX_INDEX_REDUCTIONS} index reductions",
            lhs.describe(),
            rhs.describe()
        ));
        }
        reductions += 1;
        oxidelica_parser::work::tick(oxidelica_parser::work::Step::ReductionPass);

        // The equation the matching stumbled on is one member of a
        // structurally singular subset, not the whole of it: the search
        // that failed walked through every unknown the equation could
        // have taken, and the equations holding those unknowns are the
        // rest of the subset. Any member of it may be the one
        // differentiated. The one the matching stumbled on is tried
        // first, so every model that reduced before reduces exactly as
        // it did; the others are tried only where it constrains no
        // state - a connection equating two aliases of a constant
        // orientation, `world.frame_b.R.T[3,2] = rod3.frame_a.R.T[3,2]`,
        // stops the matching and pins nothing, while the equation that
        // reaches the joint's angle stands in the same subset.
        let mut order = attempt_order(failed_eq, &visited, &matched_eq, |e| {
            matches!(&algebraic_eqs[e], (Expr::Ref(_), Expr::Ref(_)))
        });
        // An equation the matching stumbles on twice running is one
        // whose first differentiation did not reach what kept it from
        // being matched, and differentiating it again demotes another
        // state for the same fault. The machines with an air gap show
        // it: once the stator fluxes are demoted, the equation for the
        // rotor flux `psi_mr[1]` takes the rotation matrix, the matrix
        // takes the angle `gamma`, and the angle takes the support's
        // angle, so the fixed support `fixed.flange.phi =
        // support.phi` is left with no unknown. Differentiated four
        // times running it demoted the angle of the stator, of the
        // friction, of the load and of the rotor - every mechanical
        // state the machine had - while `psi_mr[1]`, which is what
        // the subset was over by, stayed a state. The block that came
        // out read zero in `i_sr[1]` and was refused as not
        // mentioning it (`IMC_DOL`, /tmp/m355/dol_chain.txt).
        //
        // So on a repeat the members of the subset that name a state
        // and are not a bare alias between two names are tried first.
        // A connection `a = b` is excluded because differentiating it
        // is exactly the repeat being avoided. Only the repeat is
        // touched: a model whose reductions never stumble twice on
        // one equation reduces as it always did.
        if repeat_member_enabled() && last_failed == Some(failed_eq) && order.len() > 1 {
            let carries_state = |e: usize| {
                let (l, r) = &algebraic_eqs[e];
                if matches!((l, r), (Expr::Ref(_), Expr::Ref(_))) {
                    return false;
                }
                let mut named = Vec::new();
                names_as_written(l, r, &mut named);
                named.iter().any(|n| states.iter().any(|s| s == n))
            };
            let (first, rest): (Vec<usize>, Vec<usize>) =
                order.iter().skip(1).partition(|&&e| carries_state(e));
            if !first.is_empty() {
                let mut again = first;
                again.push(failed_eq);
                again.extend(rest);
                order = again;
            }
        }
        last_failed = Some(failed_eq);
        let order = order;
        let saved_unknowns = unknowns.len();
        let saved_eqs = algebraic_eqs.len();
        let saved_minted = minted_defs.clone();
        let mut attempt_supplied: Vec<usize> = Vec::new();
        let mut refusal: Option<SimError> = None;
        let mut reached = false;
        // Whether every member so far refused only because its reach
        // was empty - the one refusal the alternating path may answer.
        let only_empty_reach = std::cell::Cell::new(true);
        let mut path_mode = false;
        loop {
            for (attempt, &eq) in order.iter().enumerate() {
                // For another member the matching is shifted so that the
                // equation stumbled on holds an unknown and the member
                // under differentiation holds none: its unknown was on the
                // failed search's path, so freeing it opens one.
                let base_match = if eq == failed_eq {
                    matched_eq.clone()
                } else {
                    let mut shifted = matched_eq.clone();
                    for slot in shifted.iter_mut() {
                        if *slot == Some(eq) {
                            *slot = None;
                        }
                    }
                    let mut seen = vec![false; n_alg];
                    try_match(failed_eq, &eq_vars, &mut shifted, &mut seen);
                    shifted
                };
                let outcome = (|| -> Result<bool, SimError> {
                    let (lhs, rhs) = algebraic_eqs[eq].clone();
                    let matched_eq = &base_match;
                    if std::env::var("OXIDELICA_SUPPLY_ONCE").is_ok_and(|said| said == "2") {
                        if differentiated_ever.contains(&eq) {
                            if probing_victims() {
                                eprintln!("supply-once: reduction {reductions} member eq {eq} was differentiated before");
                            }
                            only_empty_reach.set(false);
                            return Ok(false);
                        }
                        attempt_supplied.push(eq);
                    }

                    // One set of the attempt's unknowns, read by every
                    // membership test below until the attempt mints a new
                    // one. A linear scan per name was the implicit loop's
                    // and the candidate loop's whole price (m827).
                    // `OXIDELICA_NO_IMPL_CACHE=1` gives the scans back.
                    let impl_cache = impl_cache_enabled();
                    let attempt_unknowns: Option<super::fx::FxSet<&str>> =
                        impl_cache.then(|| unknowns.iter().map(String::as_str).collect());
                    let is_unknown = |name: &str| match &attempt_unknowns {
                        Some(set) => set.contains(name),
                        None => unknowns.iter().any(|u| u == name),
                    };
                    let mut candidates: Vec<(String, std::sync::Arc<Expr>, usize)> = Vec::new();
                    // Counted here and handed over once: this loop is where
                    // the dearest reductions spend their time, and a
                    // thread-local access per turn would weigh on it.
                    oxidelica_parser::work::add(
                        oxidelica_parser::work::Step::ReductionEq,
                        algebraic_eqs.len() as u64,
                    );
                    for (index, (l, r)) in algebraic_eqs.iter().enumerate() {
                        // The equation under reduction cannot define its own
                        // way out: `u = 3` must be read through `u = 2*x`.
                        if index == eq {
                            continue;
                        }
                        let read_afresh = || {
                            let plain = match (l, r) {
                                (Expr::Ref(name), other) | (other, Expr::Ref(name)) => {
                                    Some((name.clone(), std::sync::Arc::new(simplify(other))))
                                }
                                _ => None,
                            };
                            let named = names_once_each(l, r);
                            (plain, named.into_iter().map(str::to_string).collect())
                        };
                        // The switch off is the old walk to the letter:
                        // the plain side is folded only for an unknown.
                        let fresh;
                        let (plain, named): &EqRead = if reads_kept {
                            worked.eq_reads.entry(index).or_insert_with(read_afresh)
                        } else {
                            let plain = match (l, r) {
                                (Expr::Ref(name), other) | (other, Expr::Ref(name)) => {
                                    // Asked of the first reading alone, as
                                    // the walk always asked it.
                                    unknowns.contains(name).then(|| {
                                        (name.clone(), std::sync::Arc::new(simplify(other)))
                                    })
                                }
                                _ => None,
                            };
                            let named = names_once_each(l, r);
                            fresh = (plain, named.into_iter().map(str::to_string).collect());
                            &fresh
                        };
                        if let Some((name, folded)) = plain {
                            if is_unknown(name) {
                                candidates.push((
                                    name.clone(),
                                    std::sync::Arc::clone(folded),
                                    index,
                                ));
                            }
                        }
                        for name in named.iter().map(String::as_str) {
                            if !is_unknown(name) {
                                continue;
                            }
                            let answer = worked
                                .solved_for
                                .entry((index, name.to_string()))
                                .or_insert_with(|| {
                                    // Solved out of a connection equation, an
                                    // equality arrives wrapped in the signs it
                                    // was moved across and the coefficient it
                                    // was divided by: `-p.i + r.p.i = 0` gives
                                    // `-(-r.n.i)/-1`. Folded here, what is a
                                    // plain name is written as one, and
                                    // everything after this reads the shape
                                    // rather than the wrapping.
                                    carried_solve(index, l, r, name, params)
                                });
                            if let Some(solved) = answer {
                                candidates.push((
                                    name.to_string(),
                                    std::sync::Arc::clone(solved),
                                    index,
                                ));
                            }
                        }
                    }

                    // A candidate the parameters fold to a number is that
                    // number. `r2.R_rel.T[1,1]` of a joint turning about
                    // `{1,0,0}` is `e[1]*e[1] + (1 - e[1]*e[1])*cos(phi)`,
                    // which is the constant 1, but read as written it waits
                    // on `phi` - and once a reduction has taken the angle's
                    // own definition away, it waits for ever, the name is
                    // left to whichever equation merely mentions it, and its
                    // derivative becomes an unknown no row determines.
                    //
                    // Only for a name the written candidates ground here, or
                    // an earlier reduction grounded. A machine's phase writes
                    // `V_m.im = (2/pi)*N.im*i` with `N.im` zero, and folded
                    // to 0 that candidate forgets the only reference it made
                    // to the winding current `i`, which nothing else grounds:
                    // `i` then goes to an implicit definition and the star
                    // point's Kirchhoff row cannot be differentiated. The
                    // fold may give back a definition the structure had and
                    // lost; it may not invent one it never had. A name folded
                    // is read as its number by the candidates after it, so
                    // a rotation's product of folded entries folds too.
                    //
                    // The names each candidate reads are gathered once per
                    // reduction and not once per pass: three fixpoints below
                    // walk every candidate on every pass, and read afresh
                    // that was fourteen million names over one reduction of
                    // a pendulum's sixty-five. A candidate's names change
                    // only when the fold replaces it by a number, and then
                    // they are cleared with it.
                    oxidelica_parser::work::add(
                        oxidelica_parser::work::Step::ReductionCandidate,
                        candidates.len() as u64,
                    );
                    let mut named_once: Vec<Vec<String>> = candidates
                        .iter()
                        .map(|(_, expr, _)| {
                            let key = std::sync::Arc::as_ptr(expr) as usize;
                            candidate_reads
                                .entry(key)
                                .or_insert_with(|| {
                                    let mut all = Vec::new();
                                    expr.collect_refs(&mut all);
                                    all.sort_unstable();
                                    all.dedup();
                                    (
                                        std::sync::Arc::clone(expr),
                                        all.into_iter().map(str::to_string).collect(),
                                    )
                                })
                                .1
                                .clone()
                        })
                        .collect();
                    if constant_candidates() {
                        let unknown_set: super::fx::FxSet<&str> =
                            unknowns.iter().map(String::as_str).collect();
                        let names: Vec<&str> = candidates
                            .iter()
                            .map(|(name, _, _)| name.as_str())
                            .collect();
                        let grounded = grounded_candidates(&names, &named_once, &unknown_set);
                        let ever = EVER_GROUNDED.with(|set| set.borrow().clone());
                        fold_the_candidates(
                            &mut candidates,
                            &mut named_once,
                            &grounded,
                            &ever,
                            params,
                            &unknown_set,
                        );
                    }

                    // A definition that divides by something reading zero at
                    // the start is no definition there: `r3.R_rel.T[2,3]`
                    // taken out of a rotation's product divides by an entry
                    // that is zero for the joint's axis, and the start that
                    // reduction builds reads NaN. The divisor is read with
                    // what the definitions themselves work out from the
                    // written starts and the parameters - a zero nobody wrote
                    // is no value, and a name earns one only from a candidate
                    // whose every input already has one. A divisor that
                    // cannot be read so keeps its definition.
                    if start_divisors_read() {
                        let unwritten: std::collections::HashSet<String> =
                            UNWRITTEN.with(|set| set.borrow().clone());
                        let valued = valued_at_the_start(
                            &candidates,
                            &named_once,
                            start_env,
                            &unwritten,
                            at_time,
                        );
                        // The names read once go out with their candidate,
                        // so the two lists stay slot for slot.
                        let keep: Vec<bool> = candidates
                            .iter()
                            .map(|(_, expr, _)| {
                                divisor_is_no_zero_at_the_start(
                                    expr,
                                    &valued,
                                    &mut denominator_reads,
                                    at_time,
                                )
                            })
                            .collect();
                        let mut slot = 0;
                        candidates.retain(|_| {
                            slot += 1;
                            keep[slot - 1]
                        });
                        let mut slot = 0;
                        named_once.retain(|_| {
                            slot += 1;
                            keep[slot - 1]
                        });
                    }

                    // Definitions to differentiate through, built to a fixpoint so
                    // the graph is acyclic and grounds out in states, parameters
                    // and whatever is already grounded. A definition is accepted
                    // only once everything it references is itself grounded, which
                    // is what keeps `a := b` and `b := a` from chasing each other.
                    //
                    // `barred` names equations the second settling may not take
                    // a definition from, for the reason given where it is built.
                    // Each candidate's names, read once: the fixpoint below
                    // asks the same candidate the same question every round,
                    // and only `accepted` changes between askings. They are
                    // the names gathered above, sorted and without repeats
                    // as this reading always was; a candidate folded to a
                    // number had its list cleared with it, which is what a
                    // number names. Walking every tree a second time for
                    // the same list was a twentieth of PlanarFourbar (m806).
                    let settle_refs: Vec<Vec<&str>> = named_once
                        .iter()
                        .map(|names| names.iter().map(String::as_str).collect())
                        .collect();
                    let settle_unknowns: super::fx::FxSet<&str> =
                        unknowns.iter().map(String::as_str).collect();
                    let settle =
                        |grounded: &HashMap<String, (Expr, Expr)>,
                         barred: &std::collections::HashSet<usize>| {
                            let mut accepted: HashMap<String, Expr> = HashMap::new();
                            loop {
                                let mut progress = false;
                                for ((name, expr, source), refs) in
                                    candidates.iter().zip(&settle_refs)
                                {
                                    if barred.contains(source) {
                                        continue;
                                    }
                                    // A name the implicit rule already grounds keeps
                                    // that grounding. Taking a definition for it as
                                    // well is how a two-name cycle gets built: `i = p.i`
                                    // and `p.i = i` are both candidates, and with `i`
                                    // grounded implicitly both would be accepted and
                                    // chase each other until the depth guard fired.
                                    if accepted.contains_key(name) || grounded.contains_key(name) {
                                        continue;
                                    }
                                    let ok = refs.iter().all(|r| {
                                        *r != name
                                            && (!settle_unknowns.contains(*r)
                                                || accepted.contains_key(*r)
                                                || grounded.contains_key(*r))
                                    });
                                    if ok {
                                        accepted.insert(name.clone(), Expr::clone(expr));
                                        progress = true;
                                    }
                                }
                                if !progress {
                                    break;
                                }
                            }
                            accepted
                        };

                    // The unknowns nothing above grounds. `Psi = Linf*i +
                    // c*atan(i/Ipar)` determines the current and cannot be solved
                    // for it, so the fixpoint has nothing to say and the walk
                    // refused the whole model. Its equation is kept whole instead,
                    // for the implicit function theorem to differentiate.
                    //
                    // Read after the first settling rather than before it, because
                    // the names that need this are exactly the ones a rearrangement
                    // *appears* to define and does not: `i = p.i` and `p.i = i` are
                    // each a definition of the other and ground nothing, so a name
                    // tested against the candidate list alone is never offered
                    // here. What settles is the test.
                    //
                    // Two conditions, and the second was paid for. The name must be
                    // the single unsettled one in the equation - an equation naming
                    // two determines neither on its own, and dividing by a slope
                    // belonging to a different variable is a wrong number where a
                    // refusal was owed. And the equation must be one no
                    // rearrangement solves: `0 = p.i + n.i` names one unsettled
                    // current and is perfectly linear in it, so taken here it would
                    // answer `der(p.i)` with `-der(n.i)` and go round the circuit
                    // for ever rather than reach the flux that actually moves. What
                    // this rule is for is the equation that *cannot* be rearranged,
                    // which is the one carrying the physics.
                    let empty = HashMap::new();
                    let none_barred = std::collections::HashSet::new();
                    let settled = settle(&empty, &none_barred);
                    // The equation each implicit definition was taken from.
                    let mut implicit_sources: std::collections::HashSet<usize> =
                        std::collections::HashSet::new();
                    let implicit_defs: HashMap<String, (Expr, Expr)> = if implicit_enabled() {
                        let mut found: HashMap<String, (Expr, Expr)> = HashMap::new();
                        for (index, (l, r)) in algebraic_eqs.iter().enumerate() {
                            if index == eq {
                                continue;
                            }
                            // The names were read off this equation by the
                            // candidate loop above and are kept until it
                            // changes; read afresh only where they were not.
                            let fresh;
                            let named: Vec<&str> = match (impl_cache && reads_kept)
                                .then(|| worked.eq_reads.get(&index))
                                .flatten()
                            {
                                Some((_, kept)) => kept.iter().map(String::as_str).collect(),
                                None => {
                                    fresh = names_once_each(l, r);
                                    fresh.clone()
                                }
                            };
                            let unsettled: Vec<&str> = named
                                .iter()
                                .copied()
                                .filter(|n| {
                                    is_unknown(n)
                                        && !dummies.contains_key(*n)
                                        && !settled.contains_key(*n)
                                })
                                .collect();
                            if let [only] = unsettled[..] {
                                if for_the_theorem(l, r, only, params) {
                                    if let std::collections::hash_map::Entry::Vacant(slot) =
                                        found.entry(only.to_string())
                                    {
                                        slot.insert((l.clone(), r.clone()));
                                        implicit_sources.insert(index);
                                    }
                                }
                            }
                        }
                        found
                    } else {
                        HashMap::new()
                    };

                    // Settled again, now that the implicit names count as ground:
                    // `p.i = i` is a definition once `i` has one.
                    //
                    // But not out of the equation the implicit name was taken
                    // from. `d = 1054 - 0.5*T - 0.001*T^2` grounds `T` implicitly
                    // and, with `T` ground, is also a candidate defining `d`. Took
                    // both, the theorem's slope `-(dg/dt at T)/(dg/dT)` is
                    // differentiated with `d` read through its own equation, the
                    // numerator cancels to zero and `der(T)` comes out as 0 - a
                    // ring through one equation, and a wrong number where the
                    // energy balance of a liquid volume loses `m*der(u)`. One
                    // equation determines one unknown, so the equation that
                    // grounds `T` has no definition left to give.
                    // `OXIDELICA_NO_IMPLICIT_RING=1` gives the old reading back.
                    let barred = if implicit_ring_kept() {
                        none_barred.clone()
                    } else {
                        implicit_sources
                    };
                    let mut alg_defs = if implicit_defs.is_empty() {
                        settled
                    } else {
                        settle(&implicit_defs, &barred)
                    };
                    EVER_GROUNDED.with(|set| set.borrow_mut().extend(alg_defs.keys().cloned()));
                    // Past the gate the names on the member's alternating
                    // paths to a state are read through the matching, not
                    // through the tables, whose contents depend on which
                    // states earlier reductions took.
                    let on_path = if path_mode {
                        alternating_path_names(
                            eq,
                            &eq_vars,
                            matched_eq,
                            &unknowns,
                            &states,
                            &algebraic_eqs,
                        )
                    } else {
                        std::collections::HashSet::new()
                    };
                    let implicit_defs = if path_mode {
                        if probing_victims() {
                            eprintln!("alternating-path: reduction {reductions} member eq {eq} opens through {on_path:?}");
                        }
                        alg_defs.retain(|n, _| !on_path.contains(n));
                        let mut kept = implicit_defs;
                        kept.retain(|n, _| !on_path.contains(n));
                        kept
                    } else {
                        implicit_defs
                    };
                    for (minted, value) in &minted_defs {
                        alg_defs
                            .entry(minted.clone())
                            .or_insert_with(|| value.clone());
                    }

                    if std::env::var_os("OXIDELICA_DEFS_PROBE").is_some() {
                        eprintln!(
                "defs-probe: reduction {reductions} on {lhs:?} = {rhs:?}: {} candidates, {} settled, {} implicit, {} dummies",
                candidates.len(),
                alg_defs.len(),
                implicit_defs.len(),
                dummies.len()
            );
                        let mut ds: Vec<&String> = dummies.keys().collect();
                        ds.sort();
                        eprintln!("defs-probe:   dummies: {ds:?}");
                        for (name, expr, _) in &candidates {
                            if !alg_defs.contains_key(name) {
                                eprintln!(
                                    "defs-probe:   candidate not settled: {name} := {expr:?}"
                                );
                            }
                        }
                    }

                    let residual = Expr::Bin(
                        oxidelica_parser::BinOp::Sub,
                        std::sync::Arc::new(lhs.clone()),
                        std::sync::Arc::new(rhs.clone()),
                    );
                    let derivative = match differentiate(
                        &residual,
                        &DiffTarget::Time {
                            state_rhs: &*state_rhs,
                            params,
                            dummies: &dummies,
                            alg_defs: &alg_defs,
                            implicit_defs: &implicit_defs,
                            holding: &[],
                        },
                    ) {
                        Ok(d) => {
                            let folded = simplify(&d);
                            let mut nodes = 0usize;
                            folded.for_each(&mut |_| nodes += 1);
                            let ceiling = max_constraint_nodes();
                            if nodes > ceiling {
                                return err(format!(
                                    "structurally singular model: differentiating the equation \
                 `{} = {}` grew to {nodes} terms at reduction {reductions}, \
                 past the {ceiling} this compiler will carry",
                                    lhs.describe(),
                                    rhs.describe()
                                ));
                            }
                            if implied_row_refused() {
                                let order = highest_derivative_order(&folded);
                                if order > MAX_REDUCED_ORDER {
                                    return err(format!(
                                    "structurally singular model: differentiating the equation \
                 `{} = {}` at reduction {reductions} names a derivative of order \
                 {order}, past the {MAX_REDUCED_ORDER} a reduction may reach",
                                    lhs.describe(),
                                    rhs.describe()
                                ));
                                }
                            }
                            if implied_row_refused()
                                && row_follows_from_aliases(&folded, &algebraic_eqs)
                            {
                                if probing_victims() {
                                    eprintln!(
                                        "implied-row: reduction {reductions} on {lhs:?} = {rhs:?} \
                                     gives a row the system already holds"
                                    );
                                }
                                only_empty_reach.set(false);
                                return Ok(false);
                            }
                            if std::env::var_os("OXIDELICA_GROWTH_PROBE").is_some() {
                                eprintln!(
                                    "growth-probe: {reductions}\t{}",
                                    format!("{folded:?}").len()
                                );
                            }
                            folded
                        }
                        Err(reason) => {
                            // The reason first, the equation after it. Written the
                            // other way the equation is a tree printed in full - some
                            // of them run for lines - and the reason, which is the
                            // only part that says what to do, fell off the end of
                            // every list and every terminal. A dozen models looked
                            // like a kind with no cause given.
                            return err(format!(
                            "structurally singular model: {reason}, differentiating the equation \
                 `{} = {}`",
                            lhs.describe(),
                            rhs.describe()
                        ));
                        }
                    };

                    // Every definition the walk gave a name to needs that name's
                    // equation in the system, once. Minted afresh each reduction,
                    // so a name already carrying its equation is skipped rather
                    // than given a second one, which would unbalance the model.
                    for (minted, value) in take_minted_derivatives() {
                        if already_the_model_s_own(&minted, &minted_defs, &unknowns, &states) {
                            continue;
                        }
                        let value = simplify(&value);
                        minted_defs.insert(minted.clone(), value.clone());
                        unknowns.push(minted.clone());
                        algebraic_eqs.push((Expr::Ref(minted), value));
                    }

                    // A name the walk answered with a bare `der(x)` needs the
                    // equation that determines `x`, differentiated. Substitution
                    // could not find it - round a circuit it never terminates -
                    // but the matching assigns every unknown exactly one equation,
                    // and that is the one Pantelides differentiates.
                    //
                    // The matching in hand stopped at the equation under
                    // reduction, so it is finished first over the rest: a name
                    // matched by nobody even then is one nothing determines, and
                    // that is the old refusal in its old words.
                    //
                    // Each supplier is differentiated at most once per reduction,
                    // and differentiating it may name further unknowns, so the
                    // loop runs to emptiness. The ledger is exact by construction:
                    // one name in, one unknown and one equation out.
                    let mut needed = take_needed_derivatives();
                    // The equation the matching assigns to each name the walk had
                    // to mint for. `choose_the_victim` reaches through these as it
                    // already reaches through implicit ones: minting takes the
                    // derivative past a name, and a reach that stops there reports
                    // a constraint that does pin a state as pinning none.
                    let mut matched_defs: HashMap<String, (Expr, Expr)> = HashMap::new();
                    if !needed.is_empty() {
                        let mut matched_eq = matched_eq.clone();
                        // Only the equations the matching was built over. The
                        // minting above pushed equations of its own onto
                        // `algebraic_eqs`, and those have no row in `eq_vars`:
                        // each defines a name outright and so needs no matching.
                        for other in 0..eq_vars.len() {
                            if other == eq || matched_eq.contains(&Some(other)) {
                                continue;
                            }
                            let mut visited = vec![false; n_alg];
                            try_match(other, &eq_vars, &mut matched_eq, &mut visited);
                        }
                        let mut supplied: Vec<usize> = Vec::new();
                        while let Some(name) = needed.pop() {
                            let minted = derivative_name(&name);
                            if already_the_model_s_own(&minted, &minted_defs, &unknowns, &states) {
                                continue;
                            }
                            let index = unknowns.iter().position(|u| u == &name);
                            let Some(source) =
                                index.and_then(|i| matched_eq.get(i).copied().flatten())
                            else {
                                if index.is_none()
                                    && when_still_open()
                                    && WHEN_STILL.with(|w| w.borrow().iter().any(|n| n == &name))
                                {
                                    if probing_victims() {
                                        eprintln!(
                                            "when-still: der({name}) = 0 in reduction {reductions}"
                                        );
                                    }
                                    minted_defs.insert(minted.clone(), Expr::Number(0.0));
                                    unknowns.push(minted.clone());
                                    algebraic_eqs.push((Expr::Ref(minted), Expr::Number(0.0)));
                                    continue;
                                }
                                return err(format!(
                                "structurally singular model: no equation determines `{name}`, \
                 whose derivative the equation `{} = {}` needs",
                                lhs.describe(),
                                rhs.describe()
                            ));
                            };
                            if supplied.contains(&source) {
                                return err(format!(
                                "structurally singular model: the equation determining `{name}` \
                 has already been differentiated in this reduction"
                            ));
                            }
                            if refuses_a_repeat_supply(&supply_once_said())
                                && differentiated_ever.contains(&source)
                            {
                                if probing_victims() {
                                    eprintln!(
                                    "supply-once: reduction {reductions} would differentiate eq {source} again for {name}"
                                );
                                }
                                only_empty_reach.set(false);
                                return Ok(false);
                            }
                            supplied.push(source);
                            attempt_supplied.push(source);
                            let (sl, sr) = algebraic_eqs[source].clone();
                            if std::env::var_os("OXIDELICA_SUPPLY_PROBE").is_some() {
                                eprintln!(
                                "supply: reduction {reductions} differentiates eq {source} for {name}: {}",
                                format!("{sl:?} = {sr:?}").chars().take(160).collect::<String>()
                            );
                            }
                            matched_defs.insert(name.clone(), (sl.clone(), sr.clone()));
                            let source_residual = Expr::Bin(
                                oxidelica_parser::BinOp::Sub,
                                std::sync::Arc::new(sl.clone()),
                                std::sync::Arc::new(sr.clone()),
                            );
                            let supply = match differentiate(
                                &source_residual,
                                &DiffTarget::Time {
                                    state_rhs: &*state_rhs,
                                    params,
                                    dummies: &dummies,
                                    alg_defs: &alg_defs,
                                    implicit_defs: &implicit_defs,
                                    holding: &[],
                                },
                            ) {
                                Ok(d) => simplify(&d),
                                Err(reason) => {
                                    return err(format!(
                            "structurally singular model: {reason}, differentiating the equation \
                     `{} = {}` that determines `{name}`",
                            sl.describe(),
                            sr.describe()
                        ));
                                }
                            };
                            for (also, value) in take_minted_derivatives() {
                                if already_the_model_s_own(&also, &minted_defs, &unknowns, &states)
                                {
                                    continue;
                                }
                                let value = simplify(&value);
                                minted_defs.insert(also.clone(), value.clone());
                                unknowns.push(also.clone());
                                algebraic_eqs.push((Expr::Ref(also), value));
                            }
                            needed.extend(take_needed_derivatives());
                            unknowns.push(minted);
                            algebraic_eqs.push((supply, Expr::Number(0.0)));
                        }
                    }

                    // Demote a state the constraint actually constrains, choosing
                    // the one it determines most strongly.
                    // Reached through the equations the matching supplied as well
                    // as the implicit ones - both are equations that determine a
                    // name without defining it, and the reach cannot tell them
                    // apart nor should it.
                    // A supplied row the equations already in the system add
                    // up to is a copy reached by another road: the block it
                    // joins is singular by construction. Asked before the
                    // victim is chosen, since a demotion is not taken back.
                    // The same differentiated row reached by a second
                    // reduction (PG8 of m598: the translation's position
                    // equation, at reductions 8 and 13) is a member that
                    // adds nothing, and taking it would demote a second
                    // victim against one row. Refused before the victim is
                    // chosen, so the next member of the set is tried and
                    // the second victim stands on that member's row.
                    if refuses_a_held_row() {
                        if let Some(at) = held_row(&algebraic_eqs, &derivative) {
                            if probing_victims() {
                                eprintln!(
                                    "held-row: reduction {reductions} member eq {eq} would add row {at} again"
                                );
                            }
                            only_empty_reach.set(false);
                            return Ok(false);
                        }
                    }
                    if let Some((row, (l, r))) = dependent_row_check(
                        &algebraic_eqs,
                        &derivative,
                        &unknowns,
                        &states,
                        params,
                        saved_eqs,
                    ) {
                        if probing_victims() {
                            eprintln!(
                            "dependent-row: reduction {reductions} member eq {eq} adds row {row} the system already holds: {}",
                            format!("{l:?} = {r:?}").chars().take(200).collect::<String>()
                        );
                        }
                        // Not a gate closer: a member whose supply stopped one
                        // matched edge short of the state it needed is refused
                        // here as often as with an empty reach (`S1` of m541,
                        // the open-star permanent magnet machine), and the
                        // path is what reaches past it.
                        return Ok(false);
                    }
                    let reach_defs = if matched_defs.is_empty() {
                        implicit_defs.clone()
                    } else {
                        let mut both = implicit_defs.clone();
                        for (name, pair) in matched_defs {
                            both.entry(name).or_insert(pair);
                        }
                        // Past the gate the reach follows every name on the
                        // path through the equation the matching gave it,
                        // including a name whose derivative an earlier
                        // reduction already minted and so is not supplied.
                        for name in &on_path {
                            if let Some(Some(e)) = unknowns
                                .iter()
                                .position(|u| u == name)
                                .map(|i| matched_eq.get(i).copied().flatten())
                            {
                                both.entry(name.clone())
                                    .or_insert_with(|| algebraic_eqs[e].clone());
                            }
                        }
                        both
                    };
                    let Some(victim) = choose_the_victim(
                        &residual,
                        &lhs,
                        &rhs,
                        &states,
                        &alg_defs,
                        &reach_defs,
                        &companions,
                        start_env,
                        at_time,
                        &mut selection_records,
                        anchored,
                        state_rhs,
                        &dummies,
                        reductions,
                        resuming,
                        programs,
                        &candidates,
                        &taken_at,
                        may_retreat,
                    )?
                    else {
                        return Ok(false);
                    };
                    taken_at.insert(victim.clone(), reductions);
                    let dummy = derivative_name(&victim);
                    let victim_rhs = state_rhs
                        .remove(&victim)
                        .expect("a state has a defining derivative");
                    {
                        let mut named = Vec::new();
                        victim_rhs.collect_refs(&mut named);
                        companions.extend(
                            named
                                .into_iter()
                                .filter(|name| states.iter().any(|s| s == name))
                                .map(str::to_string),
                        );
                    }
                    states.retain(|s| s != &victim);
                    unknowns.push(victim.clone());
                    dummies.insert(victim.clone(), dummy.clone());
                    // A state whose derivative nothing stated on its own already
                    // has an unknown of exactly this name, and the equations
                    // holding it are already in the system: there is no former
                    // state equation to hand the dummy, and adding one would say
                    // `der(v) = der(v)`.
                    //
                    // And the same for a state whose derivative the model
                    // wrote out and solved: `f = d*der(s)` leaves `der(s)` an
                    // unknown and `der(s) = f/d` a row of the system, and the
                    // state equation is that row again. Pushing both a second
                    // time makes two unknowns of one name and two copies of
                    // one row - a dependent pair the matching cannot cover,
                    // and since a name is looked up by its first place, the
                    // copy the matching left out is the one the ledger reads.
                    // It then refused `der(damper1.s)` as determined by no
                    // equation while the equation stood twice in the system
                    // (`HeatLosses`, `SpringDamperSystem`, `BevelGear1D`,
                    // `EddyCurrentLosses`, `GenerationOfFMUs`). Only the exact
                    // row is taken as already there: a different right-hand
                    // side is a relation the system does not yet hold.
                    let already_held = dummy_once()
                        && system_holds_the_dummy(&dummy, &victim_rhs, &unknowns, &algebraic_eqs);
                    if !already_held && !matches!(&victim_rhs, Expr::Ref(name) if name == &dummy) {
                        unknowns.push(dummy.clone());
                        // The former state equation `der(v) = rhs` now determines
                        // the dummy, and the differentiated constraint joins the
                        // system.
                        algebraic_eqs.push((Expr::Ref(dummy), victim_rhs));
                    }
                    algebraic_eqs.push((derivative, Expr::Number(0.0)));
                    Ok(true)
                })();
                match outcome {
                    Ok(true) => {
                        if attempt > 0 && probing_victims() {
                            eprintln!(
                                "singular-set: reduction {reductions} took member {attempt} of {}",
                                order.len()
                            );
                        }
                        differentiated_ever.append(&mut attempt_supplied);
                        reached = true;
                        break;
                    }
                    // The one the matching stumbled on refuses as it always
                    // did; only a member tried in its place is let go.
                    Err(e) if attempt == 0 && !path_mode => return Err(e),
                    Ok(false) | Err(_) => {
                        if outcome.is_err() {
                            only_empty_reach.set(false);
                        }
                        if attempt == 0 && !path_mode {
                            let (lhs, rhs) = &algebraic_eqs[eq];
                            refusal = Some(SimError::from(format!(
                            "structurally singular model: equation `{} = {}` constrains no state, so index reduction cannot help",
                            lhs.describe(),
                            rhs.describe()
                        )));
                        }
                        // Whatever the attempt added is taken back, so the
                        // next member starts from the system the matching
                        // failed on.
                        unknowns.truncate(saved_unknowns);
                        algebraic_eqs.truncate(saved_eqs);
                        worked.forget_from(saved_eqs);
                        minted_defs = saved_minted.clone();
                        attempt_supplied.clear();
                        let _ = take_minted_derivatives();
                        let _ = take_needed_derivatives();
                    }
                }
            }
            if reached || path_mode || !only_empty_reach.get() || !alternating_path_enabled() {
                break;
            }
            path_mode = true;
        }
        if !reached {
            let refused = refusal.expect("the first attempt either reduced or refused");
            // Worded as before where there was nothing else to try, so
            // a refusal that did not move keeps its row in the census.
            return match order.len() {
                1 => err(refused.0),
                n => err(format!(
                    "{}, nor did the {} other equations of its singular subset tried in its place",
                    refused.0,
                    n - 1
                )),
            };
        }
    };
    Ok(Reduction {
        states,
        unknowns,
        algebraic_eqs,
        dummies,
        selection_records,
        matched_eq,
        eq_vars,
        n_alg,
    })
}

#[cfg(test)]
mod already_the_model_s_own_tests {
    use super::already_the_model_s_own;
    use oxidelica_parser::Expr;
    use std::collections::HashMap;

    /// Each table holds a name of its own, so that a reading which
    /// answers for the wrong name has somewhere to go wrong: a table
    /// asked about `der(x)` while holding `der(y)` answers the same
    /// either way unless it is holding something.
    fn others() -> (HashMap<String, Expr>, Vec<String>, Vec<String>) {
        let mut defs = HashMap::new();
        defs.insert("der(a)".to_string(), Expr::Number(1.0));
        (
            defs,
            vec!["der(b)".to_string()],
            vec!["c".to_string(), "der(c)".to_string()],
        )
    }

    /// Whichever of the three tables carries the name, the walk is told
    /// to leave it alone - and the other two are holding other names
    /// while it answers, which is what makes the answer about this name
    /// rather than about the tables being empty.
    #[test]
    fn a_name_the_model_already_carries_is_not_defined_a_second_time() {
        let (mut defs, unknowns, states) = others();
        defs.insert("der(x)".to_string(), Expr::Number(0.0));
        assert!(already_the_model_s_own("der(x)", &defs, &unknowns, &states));

        let (defs, mut unknowns, states) = others();
        unknowns.push("der(x)".to_string());
        assert!(already_the_model_s_own("der(x)", &defs, &unknowns, &states));

        let (defs, unknowns, mut states) = others();
        states.push("der(x)".to_string());
        assert!(already_the_model_s_own("der(x)", &defs, &unknowns, &states));
    }

    /// A name none of the three carries is the walk's own to define,
    /// though all three are carrying names when they are asked.
    #[test]
    fn a_name_no_table_carries_is_the_walk_s_to_define() {
        let (defs, unknowns, states) = others();
        assert!(!already_the_model_s_own(
            "der(x)", &defs, &unknowns, &states
        ));
    }
}

#[cfg(test)]
mod grounded_candidates_tests {
    use super::grounded_candidates;

    fn unknowns(names: &[&'static str]) -> crate::compile::reduce::fx::FxSet<&'static str> {
        names.iter().copied().collect()
    }

    fn reads(all: &[&[&str]]) -> Vec<Vec<String>> {
        all.iter()
            .map(|refs| refs.iter().map(|r| (*r).to_string()).collect())
            .collect()
    }

    /// A candidate reading nothing the system holds as an unknown is
    /// grounded: a parameter is a number by the time the fold asks.
    #[test]
    fn a_candidate_reading_only_names_outside_the_system_is_grounded() {
        let grounded = grounded_candidates(
            &["a"],
            &reads(&[&["p", "q"]]),
            &unknowns(&["a", "b", "other"]),
        );
        assert_eq!(
            grounded,
            crate::compile::reduce::fx::FxSet::from_iter(["a".to_string()])
        );
    }

    /// A candidate reading an unknown that nothing grounds is not
    /// grounded, and neither is one that reads its own name - even
    /// where its own name is no unknown, which is the reading that
    /// would otherwise let it ground itself out of nothing.
    #[test]
    fn a_candidate_reading_an_ungrounded_unknown_or_itself_is_not_grounded() {
        let waits = grounded_candidates(&["a"], &reads(&[&["b"]]), &unknowns(&["a", "b"]));
        assert!(waits.is_empty(), "grounded on an unknown: {waits:?}");

        let itself = grounded_candidates(&["a"], &reads(&[&["a"]]), &unknowns(&["b"]));
        assert!(itself.is_empty(), "grounded on itself: {itself:?}");
    }

    /// Grounding travels, and not only forwards: `a` reads `b`, which
    /// is grounded on the turn after `a` was first passed over, so a
    /// single walk of the candidates would leave `a` behind.
    #[test]
    fn a_candidate_is_grounded_through_one_grounded_after_it() {
        let grounded = grounded_candidates(
            &["a", "b"],
            &reads(&[&["b"], &["p"]]),
            &unknowns(&["a", "b"]),
        );
        assert_eq!(
            grounded,
            crate::compile::reduce::fx::FxSet::from_iter(["a".to_string(), "b".to_string()]),
            "grounding did not travel"
        );
    }
}

#[cfg(test)]
mod fold_the_candidates_tests {
    use super::fold_the_candidates;
    use oxidelica_parser::{BinOp, Expr};
    use std::collections::HashSet;
    use std::sync::Arc;

    fn mul(l: &str, r: &str) -> Arc<Expr> {
        Arc::new(Expr::Bin(
            BinOp::Mul,
            Arc::new(Expr::Ref(l.to_string())),
            Arc::new(Expr::Ref(r.to_string())),
        ))
    }

    fn reads(all: &[&[&str]]) -> Vec<Vec<String>> {
        all.iter()
            .map(|names| names.iter().map(|n| (*n).to_string()).collect())
            .collect()
    }

    fn number(expr: &Arc<Expr>) -> Option<f64> {
        match expr.as_ref() {
            Expr::Number(value) => Some(*value),
            _ => None,
        }
    }

    /// What the parameters answer for becomes the number they make of
    /// it, and the names it read go out with it - the lists stay slot
    /// for slot, so a candidate that kept its names would be asked
    /// about them again on the next round.
    #[test]
    fn a_grounded_candidate_the_parameters_answer_for_becomes_its_number() {
        let mut candidates = vec![("a".to_string(), mul("p", "q"), 0)];
        let mut named = reads(&[&["p", "q"]]);
        let params = FromIterator::from_iter([("p".to_string(), 2.0), ("q".to_string(), 3.0)]);
        fold_the_candidates(
            &mut candidates,
            &mut named,
            &crate::compile::reduce::fx::FxSet::from_iter(["a".to_string()]),
            &Default::default(),
            &params,
            &Default::default(),
        );
        assert_eq!(number(&candidates[0].1), Some(6.0));
        assert!(named[0].is_empty(), "the names outlived their candidate");
    }

    /// Grounded here or grounded by an earlier reduction, either is
    /// enough; neither is not. The three candidates are identical but
    /// for which set holds their name, so the answer is about the
    /// grounding and about nothing else.
    #[test]
    fn a_candidate_grounded_here_or_ever_is_folded_and_one_grounded_nowhere_is_not() {
        let mut candidates = vec![
            ("here".to_string(), mul("p", "p"), 0),
            ("ever".to_string(), mul("p", "p"), 1),
            ("neither".to_string(), mul("p", "p"), 2),
        ];
        let mut named = reads(&[&["p"], &["p"], &["p"]]);
        fold_the_candidates(
            &mut candidates,
            &mut named,
            &crate::compile::reduce::fx::FxSet::from_iter(["here".to_string()]),
            &HashSet::from(["ever".to_string()]),
            &FromIterator::from_iter([("p".to_string(), 3.0)]),
            &Default::default(),
        );
        assert_eq!(number(&candidates[0].1), Some(9.0), "grounded here");
        assert_eq!(number(&candidates[1].1), Some(9.0), "grounded ever");
        assert_eq!(number(&candidates[2].1), None, "grounded nowhere");
    }

    /// A zero that would forget an unknown is refused, and the
    /// candidate keeps its definition. The second half is what makes
    /// the first a measurement: the same candidate, folding to the same
    /// zero, with nothing to forget because the name it reads is no
    /// unknown of the system - and then it does fold.
    #[test]
    fn a_zero_that_would_forget_an_unknown_is_not_taken_for_an_answer() {
        let params = FromIterator::from_iter([("n".to_string(), 0.0)]);
        let grounded = crate::compile::reduce::fx::FxSet::from_iter(["v".to_string()]);

        let mut candidates = vec![("v".to_string(), mul("n", "i"), 0)];
        let mut named = reads(&[&["n", "i"]]);
        fold_the_candidates(
            &mut candidates,
            &mut named,
            &grounded,
            &Default::default(),
            &params,
            &crate::compile::reduce::fx::FxSet::from_iter(["i"]),
        );
        assert_eq!(
            number(&candidates[0].1),
            None,
            "the zero forgot the unknown it was multiplying"
        );
        assert_eq!(named[0].len(), 2, "a kept definition keeps its names");

        let mut candidates = vec![("v".to_string(), mul("n", "i"), 0)];
        let mut named = reads(&[&["n", "i"]]);
        fold_the_candidates(
            &mut candidates,
            &mut named,
            &grounded,
            &Default::default(),
            &params,
            &Default::default(),
        );
        assert_eq!(
            number(&candidates[0].1),
            Some(0.0),
            "with nothing to forget the same fold is an answer"
        );
    }
}

#[cfg(test)]
mod start_divisor_tests {
    use super::{divisor_is_no_zero_at_the_start, valued_at_the_start};
    use oxidelica_parser::{BinOp, Expr};
    use std::collections::HashSet;
    use std::sync::Arc;

    fn bin(op: BinOp, l: &str, r: &str) -> Arc<Expr> {
        Arc::new(Expr::Bin(
            op,
            Arc::new(Expr::Ref(l.to_string())),
            Arc::new(Expr::Ref(r.to_string())),
        ))
    }

    fn reads(all: &[&[&str]]) -> Vec<Vec<String>> {
        all.iter()
            .map(|names| names.iter().map(|n| (*n).to_string()).collect())
            .collect()
    }

    /// A start that was written is a value, one that was not is not -
    /// and a candidate reading only values earns one of its own, which
    /// the candidate after it may then read.
    #[test]
    fn the_written_starts_and_what_the_candidates_make_of_them_are_values() {
        let candidates = vec![
            ("sum".to_string(), bin(BinOp::Add, "a", "b"), 0),
            ("twice".to_string(), bin(BinOp::Add, "sum", "sum"), 1),
            ("waits".to_string(), bin(BinOp::Add, "a", "never"), 2),
        ];
        let start_env = FromIterator::from_iter([
            ("a".to_string(), 2.0),
            ("b".to_string(), 3.0),
            ("never".to_string(), 7.0),
        ]);
        let valued = valued_at_the_start(
            &candidates,
            &reads(&[&["a", "b"], &["sum"], &["a", "never"]]),
            &start_env,
            &HashSet::from(["never".to_string()]),
            0.0,
        );
        assert_eq!(valued.get("a"), Some(&2.0), "a written start is a value");
        assert_eq!(valued.get("never"), None, "a start nobody wrote is not");
        assert_eq!(valued.get("sum"), Some(&5.0), "read off two values");
        assert_eq!(valued.get("twice"), Some(&10.0), "and through the first");
        assert_eq!(
            valued.get("waits"),
            None,
            "a candidate reading an unvalued name earns nothing"
        );
    }

    /// The verdict on a divisor is remembered by the divisor's tree, and
    /// it must be asked again when the values it reads have moved: the
    /// same denominator read zero under one reduction and one under the
    /// next is two answers, never the first one twice.
    #[test]
    fn a_remembered_divisor_is_asked_again_when_its_values_move() {
        let mut cache = crate::compile::reduce::fx::FxMap::default();
        let by_x = bin(BinOp::Div, "one", "x");
        let zero = FromIterator::from_iter([("x".to_string(), 0.0), ("one".to_string(), 1.0)]);
        let one = FromIterator::from_iter([("x".to_string(), 1.0), ("one".to_string(), 1.0)]);
        assert!(!divisor_is_no_zero_at_the_start(
            &by_x, &zero, &mut cache, 0.0
        ));
        assert!(divisor_is_no_zero_at_the_start(
            &by_x, &one, &mut cache, 0.0
        ));
        assert!(!divisor_is_no_zero_at_the_start(
            &by_x, &zero, &mut cache, 0.0
        ));
    }

    /// A divisor the starts read as zero takes its definition with it.
    /// The other three answers are all "keep", and each for its own
    /// reason: no division at all, a divisor nothing values, a divisor
    /// that reads something.
    #[test]
    fn only_a_divisor_the_starts_read_as_zero_loses_its_definition() {
        let mut cache = crate::compile::reduce::fx::FxMap::default();
        let valued = FromIterator::from_iter([("zero".to_string(), 0.0), ("one".to_string(), 1.0)]);

        let by_zero = bin(BinOp::Div, "one", "zero");
        assert!(
            !divisor_is_no_zero_at_the_start(&by_zero, &valued, &mut cache, 0.0),
            "a definition dividing by a start-zero is no definition"
        );

        let by_one = bin(BinOp::Div, "one", "one");
        assert!(
            divisor_is_no_zero_at_the_start(&by_one, &valued, &mut cache, 0.0),
            "a divisor that reads something is kept"
        );

        let by_unvalued = bin(BinOp::Div, "one", "unread");
        assert!(
            divisor_is_no_zero_at_the_start(&by_unvalued, &valued, &mut cache, 0.0),
            "an unread divisor is not a zero"
        );

        let no_division = bin(BinOp::Add, "one", "zero");
        assert!(
            divisor_is_no_zero_at_the_start(&no_division, &valued, &mut cache, 0.0),
            "a candidate that divides by nothing was never asked"
        );
    }
}

#[cfg(test)]
mod implied_row_tests {
    // This module asserts about two stages at once, the matching and
    // this one. It stands here because this stage already reads the
    // matching, so the test reads in the direction the code does. Left
    // in compile.rs, it made that file read this stage while this stage
    // reads the tables kept there, and the two closed a cycle in the
    // test build.
    use super::row_follows_from_aliases;
    use crate::compile::reduce::matching::implied_row_said;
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

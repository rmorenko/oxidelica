//! Turning a flat model into a plan: matching equations to unknowns,
//! reducing the index, tearing the loops and laying the result out as
//! stages a run can walk.

use crate::*;
use worked_once::WorkedOnce;

/// Replace every `der(x)` with the right-hand side of that state, and
/// every `der(y)` of a name that is not a state with the derivative
/// worked out for it.
///
/// A variable the plan computes has no `der` of its own, but where its
/// definition is known the chain rule gives one, and `also` carries
/// those. Nothing is guessed: a name absent from both lists is still
/// refused.
pub(crate) fn substitute_derivatives_with(
    expr: &Expr,
    states: &[String],
    derivatives: &[Expr],
    also: &HashMap<String, Expr>,
) -> Result<Expr, SimError> {
    // The one case this is about: `der(x)` becomes whatever stands for
    // the derivative of `x`, and everything else is the same
    // expression with its children substituted.
    if let Some(state) = expr.as_der_of() {
        if let Some(index) = states.iter().position(|s| s == state) {
            return Ok(derivatives[index].clone());
        }
        if let Some(worked_out) = also.get(state) {
            return Ok(worked_out.clone());
        }
        return err(format!(
            "der({state}): `{state}` is not a state of the model"
        ));
    }
    expr.try_map_children(&mut |child| {
        substitute_derivatives_with(child, states, derivatives, also)
    })
}

/// What the plan has already worked out about derivatives, which the
/// initialisation reads and never writes.
///
/// The two travel together because they answer one question between
/// them - where a `der(x)` of something that is not a state comes
/// from - and a name index reduction demoted is answered by the
/// second where a name the plan computes explicitly is answered by
/// the first.
pub(crate) struct Worked<'a> {
    /// The plan itself, in evaluation order.
    pub(crate) stages: &'a [PlanStage],
    /// What each demoted state's derivative is called.
    pub(crate) dummies: &'a HashMap<String, String>,
}

/// Which states each state's right-hand side depends on, and a grouping
/// of the columns that can be probed together.
///
/// The dependency runs through the algebraic plan: a derivative that
/// reads an algebraic variable depends on whatever that variable was
/// computed from. An implicit block is taken as a whole, since its
/// unknowns are solved together and each may move with any input of the
/// block.
///
/// Two columns may share a group when no row depends on both. Finding
/// the fewest groups is graph colouring, so this takes the greedy
/// answer, which for the banded Jacobians of a discretized field is
/// already the optimum: three groups for a tridiagonal one.
/// Which states each algebraic variable is computed from, in
/// evaluation order.
///
/// `None` for an entry means "not worked out": such a variable is taken
/// to depend on every state, because a missing entry would quietly cost
/// the Jacobian a term while an extra one only costs an evaluation.
///
/// This is shared with the initialisation, which asks the same question
/// from the other end - an initial equation naming `y` says something
/// about whichever states `y` is computed from, and reading only the
/// name would have it say nothing at all.
pub(crate) fn states_behind_algebraics<S: std::borrow::Borrow<PlanStage>>(
    states: &[String],
    algebraics: &[String],
    stages: &[S],
) -> Vec<Option<Vec<bool>>> {
    let named = NameIndex::of(states, algebraics);
    let mut through_algebraic: Vec<Option<Vec<bool>>> = vec![None; algebraics.len()];
    for stage in stages {
        match stage.borrow() {
            PlanStage::Explicit { var, expr } => {
                let mut row = vec![false; states.len()];
                reached_by(expr, &mut row, &through_algebraic, &named);
                through_algebraic[*var] = Some(row);
            }
            PlanStage::Implicit {
                vars,
                inner,
                residuals,
                ..
            } => {
                // Everything the block reads reaches everything it solves.
                let mut row = vec![false; states.len()];
                for (_, expr) in inner {
                    reached_by(expr, &mut row, &through_algebraic, &named);
                }
                for (lhs, rhs) in residuals {
                    reached_by(lhs, &mut row, &through_algebraic, &named);
                    reached_by(rhs, &mut row, &through_algebraic, &named);
                }
                for &var in vars {
                    through_algebraic[var] = Some(row.clone());
                }
            }
        }
    }
    through_algebraic
}

/// The names both sides of an equation mention, in the order they were
/// written and one entry per mention. The buffer is handed in and
/// cleared here, because the callers that ask this inside a loop reuse
/// theirs rather than allocating per equation.
///
/// This is deliberately a different answer from `names_once_each`, and
/// the difference is not cosmetic: a caller that walks the names and
/// takes the first one matching something reads a different name out of
/// a sorted list. Five places wanted this one and three the other, and
/// written out by hand the two were indistinguishable at a glance.
fn names_as_written<'a>(lhs: &'a Expr, rhs: &'a Expr, into: &mut Vec<&'a str>) {
    into.clear();
    lhs.collect_refs(into);
    rhs.collect_refs(into);
}

/// The names both sides of an equation mention, sorted and each once.
fn names_once_each<'a>(lhs: &'a Expr, rhs: &'a Expr) -> Vec<&'a str> {
    let mut named = Vec::new();
    names_as_written(lhs, rhs, &mut named);
    named.sort_unstable();
    named.dedup();
    named
}

/// The names one expression mentions, sorted and each once. For both
/// sides of an equation the answer is `names_once_each`.
fn names_once(expr: &Expr) -> Vec<&str> {
    let mut named = Vec::new();
    expr.collect_refs(&mut named);
    named.sort_unstable();
    named.dedup();
    named
}

/// The slots the given names stand for, against the names themselves:
/// where a value that is not a number can have entered a stage from.
///
/// Three stages ask this - an explicit assignment, an inner assignment of
/// a torn block, and a residual - and they differ only in what they leave
/// out. A name the run holds nothing for is dropped, because there is
/// nothing to read it from and asking for its slot would mint one.
/// `not_its_own` drops the unknowns of a block, which hold whatever
/// Newton last put in them and so say nothing about where a fault came
/// from.
///
/// `names_read` has the same return type and is deliberately not this
/// function: it keeps the order the names were written in, where this one
/// leaves them in the order the caller sorted them into. A refusal that
/// walks the reads and names the first faulty one names a different name
/// out of each, so the two are not interchangeable.
fn slots_read_by_name<'a>(
    table: &SlotTable,
    named: Vec<&'a str>,
    not_its_own: &std::collections::HashSet<&'a str>,
) -> Vec<(String, Slot)> {
    named
        .into_iter()
        .filter(|name| !not_its_own.contains(name))
        .filter_map(|name| {
            table
                .existing_slot(name)
                .map(|slot| (name.to_string(), slot))
        })
        .collect()
}

#[cfg(test)]
mod equation_name_tests {
    use super::{names_as_written, names_once, names_once_each, names_read, slots_read_by_name};
    use crate::SlotTable;
    use oxidelica_parser::{BinOp, Expr};
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;

    /// What `names_once` promises, asserted on it rather than through a
    /// caller. Six places were routed onto it in one step and every one
    /// of them leans on the repeats being dropped; until that step the
    /// helper was only ever handed to `slots_read_by_name`, which drops
    /// a name without a slot, so a helper that stopped dropping repeats
    /// would have been caught by nothing here.
    ///
    /// The two halves of the answer are not independent, which is worth
    /// knowing before either is touched: `dedup` drops only neighbours,
    /// so taking the sort out does not merely reorder the answer - it
    /// gives the repeats back. Watched: without the sort this test reads
    /// `["b", "a", "b"]`, and without the dedup `["a", "b", "b"]`.
    #[test]
    fn one_expression_gives_its_names_sorted_and_each_once() {
        let expr = Expr::Bin(
            BinOp::Add,
            Arc::new(Expr::Ref("b".to_string())),
            Arc::new(Expr::Bin(
                BinOp::Mul,
                Arc::new(Expr::Ref("a".to_string())),
                Arc::new(Expr::Ref("b".to_string())),
            )),
        );
        assert_eq!(
            names_once(&expr),
            vec!["a", "b"],
            "b is written twice and comes back once, and a sorts first"
        );
        let plain = Expr::Ref("only".to_string());
        assert_eq!(names_once(&plain), vec!["only"], "one name, one answer");
        let none = Expr::Number(1.0);
        assert!(names_once(&none).is_empty(), "no names, no answer");
    }

    fn plus(l: &str, r: &str) -> Expr {
        Expr::Bin(
            BinOp::Add,
            Arc::new(Expr::Ref(l.to_string())),
            Arc::new(Expr::Ref(r.to_string())),
        )
    }

    /// The two answers differ, and the difference is why there are two
    /// names rather than one: a caller walking the names and taking the
    /// first that matches reads `b` out of one and `a` out of the other.
    #[test]
    fn as_written_keeps_the_order_and_the_repeats_where_once_each_does_not() {
        let (lhs, rhs) = (plus("b", "a"), plus("a", "c"));
        let mut named = Vec::new();
        names_as_written(&lhs, &rhs, &mut named);
        assert_eq!(
            named,
            vec!["b", "a", "a", "c"],
            "as written: the order of the equation, and a name per mention"
        );
        assert_eq!(
            names_once_each(&lhs, &rhs),
            vec!["a", "b", "c"],
            "once each: sorted, and a name once"
        );
    }

    /// The buffer is cleared by the helper, because the callers reuse one
    /// across a loop over every equation - and a name left in it from the
    /// equation before is a mistake nothing downstream can see.
    #[test]
    fn the_buffer_carries_nothing_from_the_equation_before() {
        let (first_lhs, first_rhs) = (plus("x", "y"), plus("z", "z"));
        let (second_lhs, second_rhs) = (plus("a", "b"), plus("c", "c"));
        let mut named = Vec::new();
        names_as_written(&first_lhs, &first_rhs, &mut named);
        names_as_written(&second_lhs, &second_rhs, &mut named);
        assert_eq!(
            named,
            vec!["a", "b", "c", "c"],
            "the second equation alone, and nothing of the first"
        );
    }

    /// Order is behaviour here, not taste. `names_read` answers the same
    /// shape for a check and keeps the order written; this one is left in
    /// the order its caller sorted the names into. A refusal walking the
    /// reads and blaming the first faulty one blames a different name out
    /// of each, which is why the two were not merged.
    #[test]
    fn the_slots_come_back_sorted_where_names_read_keeps_the_order_written() {
        let mut table = SlotTable::new(HashMap::new());
        for name in ["b", "a"] {
            table.slot(name);
        }
        let expr = plus("b", "a");
        assert_eq!(
            slots_read_by_name(&table, names_once(&expr), &HashSet::new()),
            vec![("a".to_string(), 1), ("b".to_string(), 0)],
            "sorted: a first, though b was written first"
        );
        assert_eq!(
            names_read(&table, &expr),
            vec![("b".to_string(), 0), ("a".to_string(), 1)],
            "the order written: b first - the other answer, on purpose"
        );
    }

    /// A name the run holds nothing for has nowhere to be read from, and
    /// asking for its slot would mint one and report a settled zero for
    /// it. So it is dropped, and the table is left as it was.
    #[test]
    fn a_name_with_no_slot_is_dropped_and_is_not_given_one() {
        let mut table = SlotTable::new(HashMap::new());
        table.slot("known");
        let expr = plus("known", "stranger");
        assert_eq!(
            slots_read_by_name(&table, names_once(&expr), &HashSet::new()),
            vec![("known".to_string(), 0)],
            "the stranger is dropped: there is nothing to read it from"
        );
        assert!(
            table.existing_slot("stranger").is_none(),
            "and asking about it did not give it a place"
        );
    }

    /// The unknowns of a block hold whatever Newton last put in them, so
    /// they say nothing about where a fault came from. Everything else
    /// was settled before the block was reached and stays.
    #[test]
    fn the_blocks_own_unknowns_are_left_out_and_the_rest_stay() {
        let mut table = SlotTable::new(HashMap::new());
        for name in ["x", "y", "z"] {
            table.slot(name);
        }
        let (lhs, rhs) = (plus("x", "y"), plus("z", "x"));
        let own: HashSet<&str> = ["y"].into_iter().collect();
        assert_eq!(
            slots_read_by_name(&table, names_once_each(&lhs, &rhs), &own),
            vec![("x".to_string(), 0), ("z".to_string(), 2)],
            "y is the block's own; x and z were settled before it"
        );
    }
}

/// Which state each name is, and which algebraic variable each name is:
/// a name an equation mentions is one, the other, or neither.
///
/// The two tables are built together in three places and asked together
/// in seven, because they are one question with one answer out of the
/// pair. Handed over as two arguments they were two things a reader had
/// to notice always travelled side by side, and a call wanting to ask
/// the question had five arguments to get right rather than four.
///
/// A fourth place builds the algebraic table on its own, to read what a
/// definition moves with, and that one is not this: it never asks about
/// a state.
struct NameIndex<'a> {
    state: HashMap<&'a str, usize>,
    algebraic: HashMap<&'a str, usize>,
}

impl<'a> NameIndex<'a> {
    /// The names of the states and of the algebraic variables, each
    /// against its own position in the list it came from.
    fn of(states: &'a [String], algebraics: &'a [String]) -> NameIndex<'a> {
        NameIndex {
            state: states.iter().map(|s| s.as_str()).zip(0..).collect(),
            algebraic: algebraics.iter().map(|a| a.as_str()).zip(0..).collect(),
        }
    }
}

/// The states one expression reaches, directly or through the algebraic
/// variables it names.
fn reached_by(expr: &Expr, out: &mut [bool], through: &[Option<Vec<bool>>], named: &NameIndex) {
    for name in names_once(expr) {
        if let Some(&state) = named.state.get(name) {
            out[state] = true;
        } else if let Some(&algebraic) = named.algebraic.get(name) {
            match through.get(algebraic) {
                Some(Some(inherited)) => {
                    for (state, &touched) in inherited.iter().enumerate() {
                        out[state] |= touched;
                    }
                }
                _ => out.iter_mut().for_each(|touched| *touched = true),
            }
        }
    }
}

#[cfg(test)]
mod name_index_tests {
    use super::{reached_by, NameIndex};
    use oxidelica_parser::{BinOp, Expr};
    use std::sync::Arc;

    fn names(given: &[&str]) -> Vec<String> {
        given.iter().map(|name| name.to_string()).collect()
    }

    /// Each table is filled from its own list. Filling them from each
    /// other's is the one silent mistake building the pair in one place
    /// can make, and nothing downstream would say so: a name would come
    /// back with a position, just the wrong one, out of the wrong list.
    #[test]
    fn each_table_is_filled_from_its_own_list() {
        let states = names(&["x", "y"]);
        let algebraics = names(&["a"]);
        let named = NameIndex::of(&states, &algebraics);
        assert_eq!(named.state.get("x"), Some(&0), "first state, first place");
        assert_eq!(named.state.get("y"), Some(&1), "second state, second");
        assert_eq!(named.algebraic.get("a"), Some(&0), "and the algebraic");
        assert_eq!(named.state.get("a"), None, "an algebraic is no state");
        assert_eq!(named.algebraic.get("x"), None, "nor a state an algebraic");
    }

    /// A name that is an algebraic variable reaches whatever that
    /// variable was worked out from, and an entry that was never worked
    /// out reaches everything - the safe side, because a missing entry
    /// would quietly cost the Jacobian a term while an extra one only
    /// costs an evaluation.
    #[test]
    fn a_reach_through_an_algebraic_is_what_that_one_reaches() {
        let states = names(&["x", "y"]);
        let algebraics = names(&["a"]);
        let named = NameIndex::of(&states, &algebraics);
        let expr = Expr::Ref("a".to_string());

        let mut out = vec![false; 2];
        reached_by(&expr, &mut out, &[Some(vec![false, true])], &named);
        assert_eq!(out, vec![false, true], "a reaches what a was computed from");

        let mut out = vec![false; 2];
        reached_by(&expr, &mut out, &[None], &named);
        assert_eq!(out, vec![true, true], "not worked out reaches everything");
    }

    /// A state is read directly, and a name that is neither is passed
    /// over rather than guessed about.
    #[test]
    fn a_state_is_read_directly_and_a_stranger_not_at_all() {
        let states = names(&["x", "y"]);
        let algebraics = names(&["a"]);
        let named = NameIndex::of(&states, &algebraics);
        let expr = Expr::Bin(
            BinOp::Add,
            Arc::new(Expr::Ref("y".to_string())),
            Arc::new(Expr::Ref("stranger".to_string())),
        );
        let mut out = vec![false; 2];
        reached_by(&expr, &mut out, &[None], &named);
        assert_eq!(out, vec![false, true], "y and nothing the stranger brings");
    }
}

pub(crate) fn jacobian_structure(
    states: &[String],
    algebraics: &[String],
    derivatives: &[Expr],
    stages: &[PlanStage],
) -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let named = NameIndex::of(states, algebraics);

    let through_algebraic = states_behind_algebraics(states, algebraics, stages);

    // Rows of the Jacobian: the states each derivative depends on.
    let mut rows_of_column: Vec<Vec<usize>> = vec![Vec::new(); states.len()];
    for (row, expr) in derivatives.iter().enumerate() {
        let mut touched = vec![false; states.len()];
        reached_by(expr, &mut touched, &through_algebraic, &named);
        for (column, &yes) in touched.iter().enumerate() {
            if yes {
                rows_of_column[column].push(row);
            }
        }
    }

    // Greedy colouring: a column joins the first group whose rows it
    // does not overlap.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut taken: Vec<Vec<bool>> = Vec::new();
    for (column, touched) in rows_of_column.iter().enumerate() {
        let mut placed = false;
        for (group, rows) in groups.iter_mut().zip(taken.iter_mut()) {
            if touched.iter().all(|&row| !rows[row]) {
                for &row in touched {
                    rows[row] = true;
                }
                group.push(column);
                placed = true;
                break;
            }
        }
        if !placed {
            let mut rows = vec![false; derivatives.len()];
            for &row in touched {
                rows[row] = true;
            }
            groups.push(vec![column]);
            taken.push(rows);
        }
    }
    (groups, rows_of_column)
}

/// Compile a parsed flat model into an executable form.
pub fn compile(model: &Model) -> Result<CompiledModel, SimError> {
    compile_at(model, None, false)
}

/// Compile with the state swap on: a variable the model prefers as a
/// state and whose derivative no equation names is made a candidate by
/// an equation `x$sw = der(x)` of its own. Asked for only as a second
/// attempt at a model whose run refused, so a model that runs as it is
/// never meets it.
pub fn compile_with_state_swap(model: &Model) -> Result<CompiledModel, SimError> {
    compile_at(model, None, true)
}

/// What the block's names hold when its first residual is evaluated.
///
/// The names already settled hold what they settled on; a torn unknown
/// that starts at zero holds zero; and a name the plan assigns from a
/// body holds whatever that body works out to at those values. The
/// last of the three is the point: the inner assignments of a torn
/// block run in dependency order before Newton moves anything, so an
/// assignment that divides by an earlier one divides by its computed
/// value and not by a start nobody ever reads.
///
/// Worked to a fixpoint, and a body that will not fold to a number
/// leaves its name out of the table entirely - which `divides_by_any`
/// reads as "nothing is claimed", the answer a guess would spoil.
fn values_at_starts(
    known: &HashMap<String, f64>,
    bodies: &HashMap<&str, &Expr>,
    zero_start: &[&str],
) -> HashMap<String, f64> {
    let mut table = known.clone();
    for name in zero_start {
        // A torn unknown is reached at its start. One the plan
        // assigns has a body, and the body is the better answer.
        if !bodies.contains_key(name) {
            table.insert((*name).to_string(), 0.0);
        }
    }
    // Two rounds, and the second is what the flux tubes needed. The
    // first folds every body whose inputs are already numbers. What
    // it cannot fold is what stands in a cycle - and a cycle has to
    // be torn somewhere, so one of its names is read at its start of
    // zero whatever else happens. Putting the unfolded ones at zero
    // and folding again is therefore the reading of the run, not a
    // guess about it; and where it is wrong it is wrong toward zero,
    // which makes the divisor test stricter rather than looser.
    for round in 0..2 {
        fold_bodies(&mut table, bodies);
        if round == 0 {
            for name in zero_start {
                table.entry((*name).to_string()).or_insert(0.0);
            }
        }
    }
    table
}

/// The context a start value is worked out in: no time has passed,
/// nothing has been walked yet, and the bodies the run may walk are the
/// model's own. Seventeen places built this by hand, one of them behind
/// a `fn context` declared inside a closure, so a reader asking what a
/// start is evaluated in had to read it off a struct literal each time.
fn at_the_start<'a>(
    vars: &'a HashMap<String, f64>,
    programs: &'a HashMap<String, ClassDef>,
) -> EvalCtx<'a> {
    EvalCtx {
        vars,
        time: 0.0,
        programs: Some(programs),
        depth: 0,
    }
}

#[cfg(test)]
mod start_context_tests {
    use super::{at_the_start, eval, EvalCtx};
    use oxidelica_parser::{BinOp, ClassDef, Expr};
    use std::collections::HashMap;
    use std::sync::Arc;

    /// Each of the four fields says something, and the test fails on any
    /// one of them: a start is read before time moves, before anything
    /// has been walked, with the bodies offered rather than withheld,
    /// over the names handed in.
    #[test]
    fn the_start_context_offers_the_bodies_at_no_time_and_no_depth() {
        let vars = HashMap::from([("a".to_string(), 2.0)]);
        let programs: HashMap<String, ClassDef> = HashMap::new();
        let ctx = at_the_start(&vars, &programs);
        assert_eq!(ctx.time, 0.0, "a start is read before time moves");
        assert_eq!(ctx.depth, 0, "and before anything has been walked");
        assert!(
            ctx.programs.is_some(),
            "the bodies are offered, not withheld"
        );
        assert_eq!(ctx.vars.get("a"), Some(&2.0), "over the names handed in");
    }

    /// The struct literal this helper replaced in seventeen places, and
    /// the helper, must work the same expression out to the same bits -
    /// otherwise the move was not a move. `time` is read here through
    /// `Expr::Time`, so a context carrying any other time fails.
    #[test]
    fn the_helper_and_the_literal_it_replaced_agree_to_the_bit() {
        let vars = HashMap::from([("a".to_string(), 0.1)]);
        let programs: HashMap<String, ClassDef> = HashMap::new();
        let expr = Expr::Bin(
            BinOp::Add,
            Arc::new(Expr::Time),
            Arc::new(Expr::Ref("a".to_string())),
        );
        let by_hand = EvalCtx {
            vars: &vars,
            time: 0.0,
            programs: Some(&programs),
            depth: 0,
        };
        let through_helper = at_the_start(&vars, &programs);
        let left = eval(&expr, &by_hand).expect("the literal evaluates it");
        let right = eval(&expr, &through_helper).expect("so does the helper");
        assert_eq!(
            left.to_bits(),
            right.to_bits(),
            "a pure move keeps the bits"
        );
        assert_eq!(
            left.to_bits(),
            0.1f64.to_bits(),
            "and the bits are the start"
        );
    }
}

/// Fold every body whose names are all numbers, to a fixpoint.
fn fold_bodies(table: &mut HashMap<String, f64>, bodies: &HashMap<&str, &Expr>) {
    // In the order of the names, so that the number of tries does not
    // follow the hash seed of the process; the table at the fixpoint
    // is the same in any order.
    let mut ordered: Vec<(&&str, &&Expr)> = bodies.iter().collect();
    ordered.sort_by(|a, b| a.0.cmp(b.0));
    loop {
        let mut grew = false;
        for &(name, body) in &ordered {
            if table.contains_key(*name) {
                continue;
            }
            let mut refs = Vec::new();
            body.collect_refs(&mut refs);
            if refs.iter().any(|r| !table.contains_key(*r)) {
                continue;
            }
            let mut folded = (*body).clone();
            for r in refs {
                if let Some(value) = table.get(r) {
                    crate::symbolic::substitute_mut(&mut folded, r, *value);
                }
            }
            if let Expr::Number(value) = crate::symbolic::simplify(&folded) {
                table.insert((*name).to_string(), value);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
}

/// Where the model's names begin, as the plan needs to read them.
///
/// Two facts about the same moment, kept together because both are
/// asked at the one place: whether an unknown of a block begins at
/// zero, and what each state holds when the first block is evaluated.
struct Starts<'a> {
    /// Whether an algebraic unknown's declared start is zero.
    at_zero: &'a dyn Fn(&str) -> bool,
    /// Each state against the value it begins the run at.
    states: &'a HashMap<String, f64>,
}

/// The order a run evaluates the algebraic layer in.
///
/// An equation that can be solved for its own unknown on its own is an
/// explicit assignment, and those go first in dependency order. What
/// is left is cyclic and becomes one torn block: inside it the
/// equations that can still be solved explicitly are evaluated in
/// order, and Newton iterates only on the few that cannot - which
/// keeps the Jacobian small.
fn build_plan(
    unknowns: &[String],
    algebraic_eqs: &[(Expr, Expr)],
    matched_var: &[usize],
    eq_vars: &[Vec<usize>],
    n_alg: usize,
    known: &HashMap<String, f64>,
    starts: &Starts<'_>,
) -> (Vec<String>, Vec<PlanStage>) {
    let Starts {
        at_zero: starts_at_zero,
        states: state_starts,
    } = starts;
    // Kahn topological order over equations.
    let producer: Vec<usize> = {
        let mut p = vec![0; n_alg];
        for (eq, &v) in matched_var.iter().enumerate() {
            p[v] = eq;
        }
        p
    };
    let mut indegree = vec![0usize; n_alg];
    let mut dependents: Vec<Vec<usize>> = vec![Vec::new(); n_alg];
    for eq in 0..n_alg {
        for &v in &eq_vars[eq] {
            if v != matched_var[eq] {
                dependents[producer[v]].push(eq);
                indegree[eq] += 1;
            }
        }
    }
    let mut queue: Vec<usize> = (0..n_alg).filter(|&e| indegree[e] == 0).collect();
    let mut emitted = Vec::new();
    let mut done = vec![false; n_alg];
    while let Some(eq) = queue.pop() {
        if done[eq] {
            continue;
        }
        done[eq] = true;
        emitted.push(eq);
        for &dep in &dependents[eq] {
            indegree[dep] = indegree[dep].saturating_sub(1);
            if indegree[dep] == 0 && !done[dep] {
                queue.push(dep);
            }
        }
    }

    let mentions = |expr: &Expr, name: &str| -> bool { expr.mentions(name) };
    // What the slope test may treat as a number. A parameter is one,
    // and so is an algebraic name whose own equation reads it off a
    // constant: `R_rel.T[3,2] = e[3]*e[2] + ... - e[1]*sin(phi)` with
    // an axis of `{0,0,1}` is the number zero however the run reaches
    // it. Judged without that, the slope looks live, the equation is
    // divided through by it, and the first residual of the block comes
    // out infinite before Newton has taken a step - a refusal naming
    // the solver, which is the one place nothing is wrong.
    //
    // A fixpoint, because one such name feeds the next - and the
    // tests are sorted by price, because the dear half here is the
    // fold and a model carries tens of thousands of equations. The
    // shape - a name standing alone on one side - is one comparison
    // and is asked once. What each candidate needs is gathered once.
    // Then only a candidate all of whose needs are already numbers is
    // folded at all, and a round revisits only what the last round's
    // new values could have unblocked.
    let settled = {
        struct Candidate<'a> {
            name: &'a str,
            body: &'a Expr,
            needs: Vec<String>,
        }
        let mut candidates: Vec<Candidate<'_>> = Vec::new();
        for (eq, &var) in matched_var.iter().enumerate().take(n_alg) {
            let name = unknowns[var].as_str();
            let (lhs, rhs) = &algebraic_eqs[eq];
            let body = if matches!(lhs, Expr::Ref(n) if n == name) {
                rhs
            } else if matches!(rhs, Expr::Ref(n) if n == name) {
                lhs
            } else {
                continue;
            };
            let mut refs = Vec::new();
            body.collect_refs(&mut refs);
            if refs.contains(&name) {
                continue;
            }
            let mut needs: Vec<String> = refs.into_iter().map(str::to_string).collect();
            needs.sort_unstable();
            needs.dedup();
            candidates.push(Candidate { name, body, needs });
        }
        let mut settled = known.clone();
        loop {
            let mut grew = false;
            candidates.retain(|candidate| {
                if settled.contains_key(candidate.name) {
                    return false;
                }
                // Two ways a body ends in a number, and both are
                // asked with lookups alone. Either every name it
                // reads is already one - or one of them is a zero,
                // which is how a term naming something live
                // disappears: `e[1]*sin(phi)` with an axis that has
                // no first component is nothing at all, whatever the
                // angle does. Anything else cannot fold and the
                // expense of trying is the thing being avoided.
                let all_known = candidate.needs.iter().all(|n| settled.contains_key(n));
                let has_zero = candidate
                    .needs
                    .iter()
                    .any(|n| matches!(settled.get(n), Some(v) if *v == 0.0));
                // And a third, as cheap: a conditional whose branches
                // are the same number, which is that number whatever
                // its condition reads. `c = if x < 0.5 then a*f(x)
                // else a*x` with `a = 0` arrives here as `if x < 0.5
                // then 0 else 0`, reads a state, and without this is
                // never settled - so `i = c*der(x)` is divided by it.
                let flat_if = matches!(
                    candidate.body,
                    Expr::If(_, a, b) if matches!(
                        (a.as_ref(), b.as_ref()),
                        (Expr::Number(x), Expr::Number(y)) if x == y
                    )
                ) && !crate::walk::switch_set("OXIDELICA_NO_FLAT_IF");
                if flat_if {
                    if let Expr::If(_, a, _) = candidate.body {
                        if let Expr::Number(value) = a.as_ref() {
                            settled.insert(candidate.name.to_string(), *value);
                            grew = true;
                            return false;
                        }
                    }
                }
                if !all_known && !has_zero {
                    return true;
                }
                let mut folded = candidate.body.clone();
                for need in &candidate.needs {
                    if let Some(value) = settled.get(need) {
                        crate::symbolic::substitute_mut(&mut folded, need, *value);
                    }
                }
                if let Expr::Number(value) = crate::symbolic::simplify(&folded) {
                    settled.insert(candidate.name.to_string(), value);
                    grew = true;
                }
                false
            });
            if !grew {
                break;
            }
        }
        settled
    };
    let known = &settled;
    let mut ordered_algs: Vec<String> = Vec::new();
    let mut stages: Vec<PlanStage> = Vec::new();
    for &eq in &emitted {
        let var_name = unknowns[matched_var[eq]].clone();
        let index = ordered_algs.len();
        let (lhs, rhs) = &algebraic_eqs[eq];
        let stage = if matches!(lhs, Expr::Ref(n) if n == &var_name) && !mentions(rhs, &var_name) {
            PlanStage::Explicit {
                var: index,
                expr: rhs.clone(),
            }
        } else if matches!(rhs, Expr::Ref(n) if n == &var_name) && !mentions(lhs, &var_name) {
            PlanStage::Explicit {
                var: index,
                expr: lhs.clone(),
            }
        } else if let Some(expr) = solve_linear_known(lhs, rhs, &var_name, known) {
            // Linear in its unknown: solved symbolically, no iteration.
            PlanStage::Explicit { var: index, expr }
        } else if let Some(expr) = reciprocal_solution(lhs, rhs, &var_name, known) {
            // Linear in the unknown's reciprocal, which is the same
            // closed form one inversion away.
            PlanStage::Explicit { var: index, expr }
        } else {
            PlanStage::Implicit {
                vars: vec![index],
                torn: vec![index],
                inner: Vec::new(),
                residuals: vec![(lhs.clone(), rhs.clone())],
            }
        };
        ordered_algs.push(var_name);
        stages.push(stage);
    }

    // The cyclic remainder becomes one torn block: equations that can
    // be solved explicitly for their unknown are evaluated in
    // dependency order, and Newton iterates only on the tearing
    // variables needed to break the remaining cycles.
    let remainder: Vec<usize> = (0..n_alg).filter(|&e| !done[e]).collect();
    if !remainder.is_empty() {
        let base = ordered_algs.len();
        let mut index_of: HashMap<usize, usize> = HashMap::new();
        for (offset, &eq) in remainder.iter().enumerate() {
            let var = matched_var[eq];
            index_of.insert(var, base + offset);
            ordered_algs.push(unknowns[var].clone());
        }
        let vars: Vec<usize> = (base..ordered_algs.len()).collect();

        // Which equations can be solved explicitly for their unknown?
        let solvable: HashMap<usize, Expr> = remainder
            .iter()
            .filter_map(|&eq| {
                let name = &unknowns[matched_var[eq]];
                let (lhs, rhs) = &algebraic_eqs[eq];
                if matches!(lhs, Expr::Ref(n) if n == name) && !mentions(rhs, name) {
                    Some((eq, rhs.clone()))
                } else if matches!(rhs, Expr::Ref(n) if n == name) && !mentions(lhs, name) {
                    Some((eq, lhs.clone()))
                } else {
                    solve_linear_known(lhs, rhs, name, known)
                        .or_else(|| reciprocal_solution(lhs, rhs, name, known))
                        .map(|expr| (eq, expr))
                }
            })
            .collect();

        // An inner assignment of the block runs before Newton has
        // moved anything, at whatever its divisor happens to hold -
        // and an unknown of the block holds its declared `start`,
        // which is zero unless a declaration said otherwise. So an
        // assignment dividing by an unknown whose start *is* zero is
        // a division by zero on the first evaluation, every time:
        // `v = R_actual*i` solved for `R_actual` reads `i := 0`, the
        // whole chain below comes out NaN before a step is taken, and
        // what the run reports is a residual it could not evaluate,
        // naming the solver rather than the plan that divided. Left
        // out of the explicit set the equation joins the tearing set,
        // where Newton carries it with the rest of the block.
        //
        // Held to a start that is *certainly* zero rather than to any
        // live divisor, and the difference is six models: a divisor
        // that merely might vanish is an ordinary coefficient, and
        // refusing those grows the Newton system until the magnetic
        // examples' blocks come back singular. What is refused here
        // is the division that cannot come out as a number at all.
        let block_names: Vec<&str> = unknowns
            .iter()
            .map(String::as_str)
            .filter(|name| !known.contains_key(*name) && starts_at_zero(name))
            .collect();
        let solvable: HashMap<usize, Expr> =
            if std::env::var_os("OXIDELICA_NO_BLOCK_DIVISOR").is_some() {
                solvable
            } else {
                // What the block's names hold when the first residual
                // is evaluated. A torn unknown holds its start, which
                // is what put it in `block_names`; but an unknown the
                // plan assigns explicitly holds whatever its body came
                // to, because the inner assignments run in dependency
                // order before Newton touches anything. Reading those
                // as zero too is what cost the flux tubes: `mu_r` is
                // assigned from a fraction whose divisor reads one at
                // the start, so `mu_r` is 1210 by the time `H` and
                // `G_m` divide by it, and calling it zero refused two
                // perfectly safe assignments and pushed them into the
                // Newton system.
                let bodies: HashMap<&str, &Expr> = solvable
                    .iter()
                    .map(|(&eq, expr)| (unknowns[matched_var[eq]].as_str(), expr))
                    .collect();
                let empty: HashMap<String, f64> = HashMap::new();
                let at_starts = if std::env::var_os("OXIDELICA_DIVISOR_BY_MENTION").is_some() {
                    empty
                } else {
                    let mut table = values_at_starts(known, &bodies, &block_names);
                    // A state is not an unknown of the block, and the
                    // reading above cannot see one. But a state does
                    // hold a value when the block is first evaluated -
                    // its start - and an inner assignment dividing by
                    // a function of that value divides by whatever the
                    // function comes to. Without this the table has no
                    // entry for the name and the test says nothing,
                    // which is how the rolling wheel came to divide by
                    // `sin(0)`.
                    if std::env::var_os("OXIDELICA_NO_STATE_DIVISOR").is_none() {
                        for (name, value) in state_starts.iter() {
                            table.entry(name.clone()).or_insert(*value);
                        }
                    }
                    table
                };
                solvable
                    .clone()
                    .into_iter()
                    .filter(|(_, expr)| {
                        !crate::symbolic::divides_by_any(expr, &block_names, &at_starts)
                    })
                    .collect()
            };

        // Equations that resist explicit solution force their unknown
        // into the tearing set; then tear greedily until the rest sorts
        // topologically, preferring the most-referenced unknowns.
        let mut torn_eqs: Vec<usize> = remainder
            .iter()
            .copied()
            .filter(|eq| !solvable.contains_key(eq))
            .collect();
        let uses: HashMap<usize, usize> = {
            let mut counts: HashMap<usize, usize> = HashMap::new();
            for &eq in &remainder {
                for &v in &eq_vars[eq] {
                    if index_of.contains_key(&v) {
                        *counts.entry(v).or_default() += 1;
                    }
                }
            }
            counts
        };
        let inner_order = loop {
            let torn_vars: Vec<usize> = torn_eqs.iter().map(|&eq| matched_var[eq]).collect();
            let pending: Vec<usize> = remainder
                .iter()
                .copied()
                .filter(|eq| !torn_eqs.contains(eq))
                .collect();
            // Topological pass over the untorn equations.
            let mut placed: Vec<usize> = Vec::new();
            let mut available = torn_vars.clone();
            let mut left = pending.clone();
            loop {
                let before = left.len();
                left.retain(|&eq| {
                    let ready = eq_vars[eq].iter().all(|v| {
                        !index_of.contains_key(v) || *v == matched_var[eq] || available.contains(v)
                    });
                    if ready {
                        placed.push(eq);
                        available.push(matched_var[eq]);
                        false
                    } else {
                        true
                    }
                });
                if left.is_empty() || left.len() == before {
                    break;
                }
            }
            if left.is_empty() {
                break placed;
            }
            // Still cyclic: tear the most-referenced unknown left.
            let victim = *left
                .iter()
                .max_by_key(|&&eq| uses.get(&matched_var[eq]).copied().unwrap_or(0))
                .expect("non-empty cycle");
            torn_eqs.push(victim);
        };

        let inner: Vec<(usize, Expr)> = inner_order
            .iter()
            .map(|eq| (index_of[&matched_var[*eq]], solvable[eq].clone()))
            .collect();
        let torn: Vec<usize> = torn_eqs
            .iter()
            .map(|&eq| index_of[&matched_var[eq]])
            .collect();
        let residuals: Vec<(Expr, Expr)> = torn_eqs
            .iter()
            .map(|&eq| algebraic_eqs[eq].clone())
            .collect();
        stages.push(PlanStage::Implicit {
            vars,
            torn,
            inner,
            residuals,
        });
    }
    if std::env::var_os("OXIDELICA_MODE_PROBE").is_some() {
        probe_mode_conditions(&ordered_algs, &stages);
    }
    (ordered_algs, stages)
}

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

/// One reduction's choice, kept for the monitor that asks during the
/// run whether the pivot would still choose the same.
pub(crate) struct SelectionRecord {
    /// The constraint the reduction differentiated, as a residual.
    residual: Expr,
    /// The state it demoted.
    victim: String,
    /// The states the pivot weighed against it.
    candidates: Vec<String>,
    /// The candidates the residual does not name, which it reaches
    /// only through the definitions of algebraic unknowns: its own
    /// slope in such a name is zero by construction, whatever the
    /// constraint does with it, so these are weighed through `cone`.
    through: Vec<String>,
    /// The definitions the residual reads, in the order they are
    /// worked out.
    cone: Vec<ConeDef>,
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
struct Reduction {
    /// The states that survived demotion.
    states: Vec<String>,
    /// Everything solved for algebraically, demoted states included.
    unknowns: Vec<String>,
    /// The algebraic equations, differentiated constraints included.
    algebraic_eqs: Vec<(Expr, Expr)>,
    /// Demoted state -> the dummy unknown standing for its derivative.
    dummies: HashMap<String, String>,
    /// Per reduction: the constraint, the victim, and what else was on
    /// offer - the run watches these to know when to choose again.
    selection_records: Vec<SelectionRecord>,
    /// Which equation was matched to each unknown.
    matched_eq: Vec<Option<usize>>,
    /// The unknowns each equation mentions.
    eq_vars: Vec<Vec<usize>>,
    /// How many unknowns there are.
    n_alg: usize,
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
fn incidence_of(algebraic_eqs: &[(Expr, Expr)], unknowns: &[String]) -> Vec<Vec<usize>> {
    let var_index: HashMap<&str, usize> = unknowns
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
fn unbalanced_because(algebraic_eqs: &[(Expr, Expr)], unknowns: &[String]) -> String {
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
fn probing_victims() -> bool {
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
fn clocks_at_reduction() -> bool {
    std::env::var_os("OXIDELICA_NO_CLOCK_AT_REDUCTION").is_none()
}

fn match_order_enabled() -> bool {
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
fn repeat_member_enabled() -> bool {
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
fn attempt_order(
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
enum SolveShape {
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

/// The half of the rank that does not move: worked once per equation
/// and name, under the same bracket as `solved_for` - inside one
/// reduction the equation list is only appended to, so the pair at an
/// index is the pair that was there before.
fn solve_shape(lhs: &Expr, rhs: &Expr, name: &str, params: &HashMap<String, f64>) -> SolveShape {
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
    params: &HashMap<String, f64>,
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
fn order_by_solve_cost(
    eq_vars: &mut [Vec<usize>],
    algebraic_eqs: &[(Expr, Expr)],
    unknowns: &[String],
    worked: &mut WorkedOnce,
    params: &HashMap<String, f64>,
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
fn try_match(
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
fn alternating_path_enabled() -> bool {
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
fn alternating_path_names(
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
fn implicit_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_IMPLICIT_DIFF").is_none()
}

/// Whether `OXIDELICA_NO_IMPLICIT_RING` lets the second settling take
/// a definition out of the very equation an implicit name was taken
/// from. Read by its value, `1`, so that an empty or stray setting
/// does not turn it on.
fn implicit_ring_kept() -> bool {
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
fn for_the_theorem(lhs: &Expr, rhs: &Expr, name: &str, params: &HashMap<String, f64>) -> bool {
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
    params: &HashMap<String, f64>,
) -> Option<Expr> {
    if std::env::var_os("OXIDELICA_NO_REDUCTION_PARAMS").is_some() {
        return solve_linear_for(lhs, rhs, var);
    }
    solve_linear_known(lhs, rhs, var, params)
}

/// Whether an initial equation reaches the states behind the algebraic
/// names it mentions.
///
/// Behind a switch so that one binary can produce both numbers: two
/// counts are comparable only when the same build made them. On by
/// default; `OXIDELICA_NO_INIT_REACH=1` reads only the spelling.
fn reach_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_INIT_REACH").is_none()
}

/// Whether a written initial condition the coarse walk lost may be
/// paired with a state the same coarseness left unclaimed.
///
/// Behind a switch so that one binary can produce both numbers:
/// `OXIDELICA_NO_PAIR_LOST=1` leaves the loss where it was.
fn pair_lost_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_PAIR_LOST").is_none()
}

/// Whether a lost written condition takes the orphan it reads through
/// the blocks inside its own instance, rather than the next orphan in
/// line. `OXIDELICA_NO_PAIR_WRITTEN_COARSE=1` gives the next in line,
/// as before.
fn pair_written_coarse_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_PAIR_WRITTEN_COARSE").is_none()
}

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
fn reduce_index(
    states: Vec<String>,
    unknowns: Vec<String>,
    algebraic_eqs: Vec<(Expr, Expr)>,
    state_rhs: &mut HashMap<String, Expr>,
    params: &HashMap<String, f64>,
    start_env: &HashMap<String, f64>,
    at_time: f64,
    anchored: &dyn Fn(&str) -> bool,
    resuming: bool,
    programs: &HashMap<String, ClassDef>,
) -> Result<Reduction, SimError> {
    REFUSED_VICTIMS.with(|set| set.borrow_mut().clear());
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

/// How many times the walk may start again with an earlier victim
/// refused. Each retreat repeats the reductions before it, so the
/// bound is a bound on time as well.
const MAX_RETREATS: usize = 4;

/// Whether a reduction left with only anchored states may send the
/// walk back to the earlier reduction that spent a free one. On by
/// default; `OXIDELICA_NO_RETREAT=1` keeps the first walk, as before.
fn retreat_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_RETREAT").is_none()
}

/// What a reduction carries between its walks: the count of equations
/// every walk begins with, the shapes by equation and name, and the
/// indices the current walk replaced with a hidden constraint.
type CarriedShapes = (usize, HashMap<(usize, String), SolveShape>, Vec<usize>);

/// Whether shapes are carried from one walk of a reduction to the walks
/// a retreat starts again. The carried shape is the one `solve_shape`
/// would work out afresh, so the switch changes only how often it is
/// worked out; it is kept so the two can be measured with one binary.
fn carried_shapes_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_CARRIED_SHAPES").is_none()
}

/// An equation solved for a name and folded, or `None` where it cannot be.
type CarriedSolve = Option<std::sync::Arc<Expr>>;

/// An equation solved for a name, from an earlier walk of the same
/// reduction where it holds the same equation, else worked out and
/// offered to the walks after this one. PlanarFourbar retreats three
/// times, and three quarters of what its walks solved had been solved
/// by the walk before, which threw it away.
fn carried_solve(
    eq: usize,
    lhs: &Expr,
    rhs: &Expr,
    name: &str,
    params: &HashMap<String, f64>,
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
type EqRead = (Option<(String, std::sync::Arc<Expr>)>, Vec<String>);

/// Whether the candidate loop keeps what it read off an equation for
/// the rest of the reduction. The answer is the same either way; the
/// switch is kept so the two can be measured with one binary.
fn eq_reads_enabled() -> bool {
    std::env::var_os("OXIDELICA_NO_EQ_READS").is_none()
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
mod worked_once {
    use super::{CarriedSolve, EqRead, SolveShape, CARRIED_SHAPES, CARRIED_SOLVED};
    use std::collections::HashMap;

    #[derive(Default)]
    pub(super) struct WorkedOnce {
        /// What each equation solves for, by equation and name.
        pub(super) solved_for: HashMap<(usize, String), CarriedSolve>,
        /// The folded plain side and the named list of each equation.
        pub(super) eq_reads: HashMap<usize, EqRead>,
        /// The matching's rank, by equation and name.
        pub(super) solve_shapes: HashMap<(usize, String), SolveShape>,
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
        pub(super) fn forget(&mut self, index: usize) {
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
        pub(super) fn forget_from(&mut self, first: usize) {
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
fn implied_row_refused() -> bool {
    implied_row_said(std::env::var("OXIDELICA_IMPLIED_ROW").ok().as_deref())
}

/// What the switch says. Only a `0` turns the rule off: the switch
/// was once an opt-in read by presence alone, and a presence test
/// would now read `=0` as on, the opposite of what was written.
fn implied_row_said(said: Option<&str>) -> bool {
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
const MAX_REDUCED_ORDER: usize = 3;

/// The highest order of derivative named in an expression: `x` is 0,
/// `der(x)` is 1, `der(der(x))` is 2, whether the derivative is written
/// as a call or carried as a name the reduction minted.
fn highest_derivative_order(expr: &Expr) -> usize {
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
fn row_follows_from_aliases(row: &Expr, system: &[(Expr, Expr)]) -> bool {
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
    let mut parent: HashMap<String, String> = HashMap::new();
    fn find(parent: &mut HashMap<String, String>, x: &str) -> String {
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
    unknown_set: &std::collections::HashSet<&str>,
) -> std::collections::HashSet<String> {
    let mut grounded: std::collections::HashSet<String> = std::collections::HashSet::new();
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

#[cfg(test)]
mod grounded_candidates_tests {
    use super::grounded_candidates;
    use std::collections::HashSet;

    fn unknowns(names: &[&'static str]) -> HashSet<&'static str> {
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
        assert_eq!(grounded, HashSet::from(["a".to_string()]));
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
            HashSet::from(["a".to_string(), "b".to_string()]),
            "grounding did not travel"
        );
    }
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
    grounded: &std::collections::HashSet<String>,
    ever: &std::collections::HashSet<String>,
    params: &HashMap<String, f64>,
    unknown_set: &std::collections::HashSet<&str>,
) {
    let mut known: HashMap<String, f64> = HashMap::new();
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

#[cfg(test)]
mod fold_the_candidates_tests {
    use super::fold_the_candidates;
    use oxidelica_parser::{BinOp, Expr};
    use std::collections::{HashMap, HashSet};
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
        let params = HashMap::from([("p".to_string(), 2.0), ("q".to_string(), 3.0)]);
        fold_the_candidates(
            &mut candidates,
            &mut named,
            &HashSet::from(["a".to_string()]),
            &HashSet::new(),
            &params,
            &HashSet::new(),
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
            &HashSet::from(["here".to_string()]),
            &HashSet::from(["ever".to_string()]),
            &HashMap::from([("p".to_string(), 3.0)]),
            &HashSet::new(),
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
        let params = HashMap::from([("n".to_string(), 0.0)]);
        let grounded = HashSet::from(["v".to_string()]);

        let mut candidates = vec![("v".to_string(), mul("n", "i"), 0)];
        let mut named = reads(&[&["n", "i"]]);
        fold_the_candidates(
            &mut candidates,
            &mut named,
            &grounded,
            &HashSet::new(),
            &params,
            &HashSet::from(["i"]),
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
            &HashSet::new(),
            &params,
            &HashSet::new(),
        );
        assert_eq!(
            number(&candidates[0].1),
            Some(0.0),
            "with nothing to forget the same fold is an answer"
        );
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
    start_env: &HashMap<String, f64>,
    unwritten: &std::collections::HashSet<String>,
    at_time: f64,
) -> HashMap<String, f64> {
    let mut valued: HashMap<String, f64> = start_env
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
    valued: &HashMap<String, f64>,
    denominator_reads: &mut HashMap<usize, (std::sync::Arc<Expr>, Vec<String>)>,
    at_time: f64,
) -> bool {
    let Expr::Bin(oxidelica_parser::BinOp::Div, _, den) = expr.as_ref() else {
        return true;
    };
    let key = std::sync::Arc::as_ptr(den) as usize;
    let refs = &denominator_reads
        .entry(key)
        .or_insert_with(|| {
            let mut all = Vec::new();
            den.collect_refs(&mut all);
            (
                std::sync::Arc::clone(den),
                all.into_iter().map(str::to_string).collect(),
            )
        })
        .1;
    if !refs.iter().all(|r| valued.contains_key(r.as_str())) {
        return true;
    }
    let at = eval(den, &EvalCtx::without_bodies(valued, at_time));
    !matches!(at, Ok(value) if value.abs() < 1e-12)
}

#[cfg(test)]
mod start_divisor_tests {
    use super::{divisor_is_no_zero_at_the_start, valued_at_the_start};
    use oxidelica_parser::{BinOp, Expr};
    use std::collections::{HashMap, HashSet};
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
        let start_env = HashMap::from([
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

    /// A divisor the starts read as zero takes its definition with it.
    /// The other three answers are all "keep", and each for its own
    /// reason: no division at all, a divisor nothing values, a divisor
    /// that reads something.
    #[test]
    fn only_a_divisor_the_starts_read_as_zero_loses_its_definition() {
        let mut cache = HashMap::new();
        let valued = HashMap::from([("zero".to_string(), 0.0), ("one".to_string(), 1.0)]);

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
    params: &HashMap<String, f64>,
    start_env: &HashMap<String, f64>,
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
    let mut candidate_reads: HashMap<usize, (std::sync::Arc<Expr>, Vec<String>)> = HashMap::new();
    // The names a dividing candidate's denominator reads, kept by the
    // denominator's own tree on the same terms as `candidate_reads`:
    // the entry holds the `Arc`, so the address cannot be reused. Only
    // the list of names is kept; the value is asked afresh each time,
    // because what is valued moves between reductions.
    let mut denominator_reads: HashMap<usize, (std::sync::Arc<Expr>, Vec<String>)> = HashMap::new();
    let reads_kept = eq_reads_enabled();
    let mut last_failed: Option<usize> = None;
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
                            if unknowns.contains(name) {
                                candidates.push((
                                    name.clone(),
                                    std::sync::Arc::clone(folded),
                                    index,
                                ));
                            }
                        }
                        for name in named.iter().map(String::as_str) {
                            if !unknowns.iter().any(|u| u == name) {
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
                        let unknown_set: std::collections::HashSet<&str> =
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
                    let settle_unknowns: std::collections::HashSet<&str> =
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
                            let named = names_once_each(l, r);
                            let unsettled: Vec<&str> = named
                                .iter()
                                .copied()
                                .filter(|n| {
                                    unknowns.iter().any(|u| u == *n)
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

/// What `OXIDELICA_SUPPLY_ONCE` says, with `=5` where it is not set.
fn supply_once_said() -> String {
    supply_once_reading(std::env::var("OXIDELICA_SUPPLY_ONCE").ok().as_deref())
}

/// The rule a value of the switch names. Unset is `=5`, the ledger and
/// the dependence check together, which is the default since m410: the
/// pair of the final tree gave SMEE_LoadDump and SMPM_OpenCircuit and
/// lost nothing, twice, with two binaries (docs/ANALYSIS.md, m408).
/// `=0` takes both rules back, so that one binary gives both halves of
/// a measurement, and `=1`, `=2` and `=4` keep their meaning.
fn supply_once_reading(said: Option<&str>) -> String {
    said.unwrap_or("5").to_string()
}

/// Whether a member is refused whose supply would differentiate an
/// equation an earlier reduction of the walk already differentiated:
/// `=1` and `=2` (m406), and `=5`, which is `=1` taken first and the
/// dependence check of `=4` after it. The order is the point of `=5`:
/// the literal repeat is answered by the ledger, which is cheap and
/// exact, before the dependence of the rows is read at all, so the
/// check sees only members whose supplies are all new.
fn refuses_a_repeat_supply(said: &str) -> bool {
    matches!(said, "1" | "2" | "5")
}

/// Whether the supplied rows are checked for dependence on the rows the
/// system already holds: `=4`, and `=5` after the ledger.
fn reads_dependent_rows(said: &str) -> bool {
    matches!(said, "4" | "5")
}

/// Under `OXIDELICA_SUPPLY_ONCE=4` or `=5` (the default), the first row
/// at or past `from` that the linear rows before it already hold, the
/// member's own differentiated row taken with the rest. Off under `=0`,
/// `=1` and `=2`.
///
/// The integer arithmetic of the `hidden` search was tried first and
/// is blind where it matters: the star sum of `SMEE_LoadDump` comes
/// back through `v / L`, a coefficient that is not whole.
fn dependent_row_check(
    algebraic_eqs: &[(Expr, Expr)],
    member: &Expr,
    unknowns: &[String],
    states: &[String],
    params: &HashMap<String, f64>,
    from: usize,
) -> Option<(usize, (Expr, Expr))> {
    if !reads_dependent_rows(&supply_once_said()) {
        return None;
    }
    let added = (member.clone(), Expr::Number(0.0));
    if std::env::var_os("OXIDELICA_NO_ROW_SHARE").is_some() {
        let mut with_member = algebraic_eqs.to_vec();
        with_member.push(added);
        let row = crate::hidden::dependent_row_real(&with_member, unknowns, states, params, from)?;
        return Some((row, with_member.swap_remove(row)));
    }
    // The member is read after the system rather than appended to a
    // copy of it: the copy was the whole system, once per member.
    let row = crate::hidden::dependent_row_real_with(
        algebraic_eqs,
        Some(&added),
        unknowns,
        states,
        params,
        from,
    )?;
    let found = algebraic_eqs.get(row).cloned().unwrap_or(added);
    Some((row, found))
}

/// Whether a tie at zero slope drops the candidates the constraint does
/// not determine. On by default; `OXIDELICA_NO_TIE_JOINT=1` keeps every
/// candidate in the tie, as before.
fn tie_drops_the_undetermined() -> bool {
    std::env::var_os("OXIDELICA_NO_TIE_JOINT").is_none()
}

/// Whether a member whose differentiated row the system already holds,
/// to the character, is refused. On by default;
/// `OXIDELICA_NO_HELD_ROW=1` takes it back (m603).
fn refuses_a_held_row() -> bool {
    std::env::var_os("OXIDELICA_NO_HELD_ROW").is_none()
}

/// Where the system already holds `derivative = 0`, compared after
/// simplification: the row a member would add a second time.
fn held_row(algebraic_eqs: &[(Expr, Expr)], derivative: &Expr) -> Option<usize> {
    let wanted = simplify(derivative);
    algebraic_eqs
        .iter()
        .position(|(l, r)| matches!(r, Expr::Number(z) if *z == 0.0) && simplify(l) == wanted)
}

#[cfg(test)]
mod carried_shape_tests {
    use super::{carried_shape, SolveShape, CARRIED_SHAPES};
    use oxidelica_parser::{BinOp, Expr};
    use std::collections::HashMap;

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
        let none = HashMap::new();
        let before = oxidelica_parser::work::Work::here();
        let shape = super::solve_shape(&product("x", "z"), &y, "x", &none);
        let spent = oxidelica_parser::work::Work::here().since(before);
        assert!(matches!(shape, SolveShape::Slope(Some(_))));
        assert_eq!(spent.simplify_calls, 1);
        let zero = HashMap::from([("k".to_string(), 0.0)]);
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
        let params = HashMap::new();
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
        let params = HashMap::new();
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

/// Whether the system already holds both the dummy and the very
/// equation a demotion would give it.
///
/// A state whose derivative the model wrote out and solved leaves that
/// derivative an unknown and its own row in the system - `f = d*der(s)`
/// leaves `der(s)` and `der(s) = f/d` - and the state equation a
/// demotion pushes is that row again. Pushed a second time it makes two
/// unknowns of one name and two copies of one row, a dependent pair the
/// matching cannot cover, and since a name is looked up by its first
/// place the copy left out is the one the ledger reads.
///
/// Both halves have to hold, and the name alone is not enough: only the
/// exact row counts, because a row naming the dummy with a different
/// right-hand side is a relation the system does not yet hold. The row
/// is taken in either orientation, since nothing says which side of an
/// equation the model wrote the name on.
fn system_holds_the_dummy(
    dummy: &str,
    victim_rhs: &Expr,
    unknowns: &[String],
    algebraic_eqs: &[(Expr, Expr)],
) -> bool {
    unknowns.iter().any(|u| u == dummy) && {
        let named = Expr::Ref(dummy.to_string());
        let wanted = simplify(victim_rhs);
        algebraic_eqs.iter().any(|(l, r)| {
            (l == &named && simplify(r) == wanted) || (r == &named && simplify(l) == wanted)
        })
    }
}

#[cfg(test)]
mod system_holds_the_dummy_tests {
    use super::system_holds_the_dummy;
    use oxidelica_parser::Expr;

    fn named(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    /// The row counts whichever side of it the name was written on, and
    /// the right-hand side has to be the one a demotion would give.
    #[test]
    fn the_exact_row_counts_on_either_side_and_another_right_hand_side_does_not() {
        let unknowns = vec!["other".to_string(), "der(s)".to_string()];
        let rhs = Expr::Number(2.0);

        let forwards = vec![(named("der(s)"), Expr::Number(2.0))];
        assert!(system_holds_the_dummy("der(s)", &rhs, &unknowns, &forwards));

        let backwards = vec![(Expr::Number(2.0), named("der(s)"))];
        assert!(system_holds_the_dummy(
            "der(s)", &rhs, &unknowns, &backwards
        ));

        let another = vec![(named("der(s)"), Expr::Number(3.0))];
        assert!(
            !system_holds_the_dummy("der(s)", &rhs, &unknowns, &another),
            "a row with another right-hand side is not this row"
        );

        let someone_else = vec![(named("other"), Expr::Number(2.0))];
        assert!(
            !system_holds_the_dummy("der(s)", &rhs, &unknowns, &someone_else),
            "a row naming somebody else is not this row either"
        );

        // The same two readings from the other end: a row that carries
        // the right-hand side a demotion would give, and determines
        // somebody else with it. Each side has to match the name and
        // the expression together, or a shared expression would answer
        // for a name nobody wrote down.
        let shared_rhs = vec![(Expr::Number(2.0), named("other"))];
        assert!(
            !system_holds_the_dummy("der(s)", &rhs, &unknowns, &shared_rhs),
            "another name determined by the same expression is not this row"
        );
    }

    /// The name has to be an unknown as well. A row may stand in the
    /// system with nothing holding the name it determines, and then a
    /// demotion still has an unknown to push - so the row alone is not
    /// the answer.
    #[test]
    fn a_row_held_for_a_name_that_is_no_unknown_is_not_enough() {
        let rhs = Expr::Number(2.0);
        let holds_the_row = vec![(named("der(s)"), Expr::Number(2.0))];
        assert!(
            !system_holds_the_dummy("der(s)", &rhs, &["other".to_string()], &holds_the_row),
            "the row is there, the unknown is not"
        );
        assert!(
            system_holds_the_dummy("der(s)", &rhs, &["der(s)".to_string()], &holds_the_row),
            "with the unknown as well, the same row answers"
        );
    }
}

#[cfg(test)]
mod held_row_tests {
    use super::held_row;
    use oxidelica_parser::{BinOp, Expr};

    /// The translation's differentiated position row reached by a
    /// second reduction is found where the first one put it, and a row
    /// with another right-hand side is not taken for it.
    #[test]
    fn a_row_already_held_is_found_and_another_is_not() {
        let row = Expr::Bin(
            BinOp::Sub,
            std::sync::Arc::new(Expr::Ref("m1.v_0[1]".into())),
            std::sync::Arc::new(Expr::Ref("der(ft.frame_a.r_0[1])".into())),
        );
        let eqs = vec![
            (Expr::Ref("x".into()), Expr::Number(1.0)),
            (row.clone(), Expr::Number(0.0)),
        ];
        assert_eq!(held_row(&eqs, &row), Some(1));
        let other = vec![(row.clone(), Expr::Number(2.0))];
        assert_eq!(held_row(&other, &row), None);
    }
}

/// Whether a demoted state whose dummy and defining row the system
/// already holds is given them only once. On by default;
/// `OXIDELICA_NO_DUMMY_ONCE=1` pushes them again, as before, so that
/// one binary gives both halves of a measurement.
fn dummy_once() -> bool {
    std::env::var_os("OXIDELICA_NO_DUMMY_ONCE").is_none()
}

/// Whether a reduction's candidate definition that the parameters fold
/// to a number is taken as that number. On by default;
/// `OXIDELICA_NO_CONSTANT_CANDIDATES=1` reads it as written.
fn constant_candidates() -> bool {
    std::env::var_os("OXIDELICA_NO_CONSTANT_CANDIDATES").is_none()
}

/// Whether a weight read through the definitions at a re-selection is
/// taken for a relative change of the candidate rather than an absolute
/// one. On by default; `OXIDELICA_NO_THROUGH_RELATIVE=1` reads the
/// absolute slope, as before.
///
/// Such a weight is the residual's slope in the candidate, so its unit
/// is the residual's over the candidate's, and two candidates of
/// different kinds are compared in different units. `SMPM_Braking`
/// re-selects at t = 9e-4 on `spacePhasor_s.i_[2] + lssigma...i_[2] = 0`
/// and weighs the stator current at 1.0 per ampere against the rotor
/// angle at 6.99 per radian, through the rotation matrix. The angle
/// stands at 0.14 rad: for a change of either by its own size, the
/// current moves the row seven times more than the angle does. Taken by
/// the absolute slope the angle went, the next block lost its rotor
/// voltage row and the run was refused as a singular Jacobian
/// (docs/ANALYSIS.md, m552).
fn through_weight_relative() -> bool {
    std::env::var_os("OXIDELICA_NO_THROUGH_RELATIVE").is_none()
}

/// A slope taken for a relative change of the candidate: the slope times
/// the candidate's own size. A size that is not known leaves the slope as
/// it was, rather than reading as a zero that would put the candidate out
/// of the running.
fn relative_weight(slope: f64, value: Option<f64>) -> f64 {
    match value {
        Some(v) if v.is_finite() => slope * v.abs(),
        _ => slope,
    }
}

/// Whether a candidate the parameters fold to zero keeps its definition
/// while it still reads an unknown nothing has valued. On by default;
/// `OXIDELICA_NO_FOLD_KEEPS_UNKNOWNS=1` folds it to zero, as before.
fn fold_keeps_unknowns() -> bool {
    std::env::var_os("OXIDELICA_NO_FOLD_KEEPS_UNKNOWNS").is_none()
}

/// Whether folding a candidate to `value` would forget an unknown it
/// reads: the value is zero and one of the names it reads is an unknown
/// that no fold has given a number.
fn zero_forgets_an_unknown(
    value: f64,
    reads: &[String],
    unknowns: &std::collections::HashSet<&str>,
    known: &HashMap<String, f64>,
) -> bool {
    value == 0.0
        && reads
            .iter()
            .any(|r| unknowns.contains(r.as_str()) && !known.contains_key(r))
}

/// Whether a reduction refuses a definition whose divisor reads zero at
/// the start. On by default; `OXIDELICA_NO_START_DIVISORS=1` keeps
/// every definition, as before.
fn start_divisors_read() -> bool {
    std::env::var_os("OXIDELICA_NO_START_DIVISORS").is_none()
}

/// Whether a tie is weighed with the unknowns that have no start given
/// the value their equations work out to at the start. On by default;
/// `OXIDELICA_NO_DERIVATIVES_AT_REDUCTION=1` weighs with the starts
/// alone, as before, so that one binary gives both halves of a
/// measurement.
fn derivatives_at_reduction() -> bool {
    std::env::var_os("OXIDELICA_NO_DERIVATIVES_AT_REDUCTION").is_none()
}

/// The start values, and beside them every unknown without a start
/// that one of `defining` works out from what is already held.
///
/// What this is for is the derivative names index reduction makes:
/// `der(r1.phi)` is defined by the former state equation as `r1.w`,
/// and the derivatives differentiated constraints pass on read it in
/// turn, but none of them was ever declared, so none has a start. A
/// name that has a start keeps it - this adds values where there were
/// none and changes none - and a definition that cannot be read, or
/// reads to something not finite, gives nothing rather than a guess.
fn held_at_start(
    start_env: &HashMap<String, f64>,
    defining: &[(String, std::sync::Arc<Expr>, usize)],
    at_time: f64,
    programs: &HashMap<String, ClassDef>,
) -> HashMap<String, f64> {
    let mut held = start_env.clone();
    loop {
        let mut progress = false;
        for (name, expr, _) in defining {
            if held.contains_key(name) {
                continue;
            }
            if !names_once(expr).iter().all(|r| held.contains_key(*r)) {
                continue;
            }
            let value = eval(
                expr,
                &EvalCtx {
                    vars: &held,
                    time: at_time,
                    programs: Some(programs),
                    depth: 0,
                },
            );
            if let Ok(value) = value {
                if value.is_finite() {
                    held.insert(name.clone(), value);
                    progress = true;
                }
            }
        }
        if !progress {
            return held;
        }
    }
}

/// The candidates of a tie that `weigh` finds the constraint
/// determines, in their order. A weight is zero when it is a millionth
/// of the heaviest or less - the weights are differences, and a
/// candidate the constraint misses reads as rounding beside one it
/// holds. Every candidate is kept where any weight is not known or
/// where none is above zero, so the tie is never emptied.
fn drop_the_undetermined(
    candidates: Vec<String>,
    weigh: impl Fn(&str) -> Option<f64>,
) -> Vec<String> {
    let mut weights = Vec::with_capacity(candidates.len());
    for name in &candidates {
        match weigh(name) {
            Some(w) => weights.push(w.abs()),
            None => return candidates,
        }
    }
    let heaviest = weights.iter().copied().fold(0.0f64, f64::max);
    if heaviest == 0.0 {
        return candidates;
    }
    let kept: Vec<String> = candidates
        .into_iter()
        .zip(weights)
        .filter(|(_, w)| *w > 1e-6 * heaviest)
        .map(|(name, _)| name)
        .collect();
    // The doc above promises the tie is never emptied. It holds by
    // construction: `heaviest` is above zero by the test before this, so
    // the candidate weighing it clears `1e-6 * heaviest` and survives.
    // Asserted because nothing downstream would report the breach - the
    // walk reads an empty tie as "no candidate determined", which is a
    // legitimate state, so a changed factor or a `>` turned `>=` would
    // quietly demote the wrong name instead of failing.
    debug_assert!(
        !kept.is_empty(),
        "drop_the_undetermined emptied a tie, which the weights cannot do"
    );
    kept
}

/// Whether a tie the joint weights could not read is narrowed to the
/// candidates the constraint determines with the cone held beside it.
/// On by default; `OXIDELICA_NO_TIE_BORDERED=1` leaves such a tie to the
/// walk, as before, so that one binary gives both halves of a
/// measurement.
fn tie_bordered() -> bool {
    std::env::var_os("OXIDELICA_NO_TIE_BORDERED").is_none()
}

/// Keep the candidates the bordered Jacobian says are determined. Any
/// that cannot be read leaves the tie as it was, and so does a test
/// that would leave nothing.
fn drop_the_unbordered(
    candidates: Vec<String>,
    determines: impl Fn(&str) -> Option<bool>,
) -> Vec<String> {
    let mut verdicts = Vec::with_capacity(candidates.len());
    for name in &candidates {
        match determines(name) {
            Some(v) => verdicts.push(v),
            None => return candidates,
        }
    }
    if !verdicts.iter().any(|v| *v) {
        return candidates;
    }
    let kept: Vec<String> = candidates
        .into_iter()
        .zip(verdicts)
        .filter(|(_, v)| *v)
        .map(|(name, _)| name)
        .collect();
    // The doc above promises a test that would leave nothing leaves the
    // tie as it was. It holds by construction: the check before this
    // returned early unless some verdict reads true, and a true verdict
    // keeps its candidate. Asserted for the same reason as
    // `drop_the_undetermined`: an empty tie is a legitimate state
    // downstream, so the breach would never be reported on its own.
    debug_assert!(
        !kept.is_empty(),
        "drop_the_unbordered emptied a tie, which a true verdict cannot do"
    );
    kept
}

/// Whether a bordered tie still open prefers the candidates no earlier
/// reduction weighed. On by default; `OXIDELICA_NO_TIE_FRESH=1` leaves
/// such a tie to the walk, so that one binary gives both halves.
fn tie_fresh() -> bool {
    std::env::var_os("OXIDELICA_NO_TIE_FRESH").is_none()
}

/// Among candidates the constraint determines alike, keep those no
/// earlier reduction weighed. A candidate that lost an earlier tie is
/// bound by that tie's constraint to the state it demoted, and taking
/// it now demotes both halves of a pair whose sum is already held, so
/// the block the pair lands in reads the same row twice. A tie with
/// nothing fresh in it is left as it was.
fn prefer_the_fresh(candidates: Vec<String>, weighed_before: impl Fn(&str) -> bool) -> Vec<String> {
    let fresh: Vec<String> = candidates
        .iter()
        .filter(|name| !weighed_before(name))
        .cloned()
        .collect();
    if fresh.is_empty() {
        candidates
    } else {
        fresh
    }
}

/// The names read by whatever defines `name`, in the order they are
/// written; nothing, where nothing defines it.
///
/// Three walks over the same graph ask this question. Two are below in
/// `choose_the_victim` - the one that finds the reachable states and the
/// one that finds the spent ones - and `cone_of` in `sensitivity.rs` asks
/// it a third time in its own spelling, where it wants the definition
/// itself and not only the names it reads.
///
/// The second arm is a fix that had to be threaded through all three,
/// and the comment at the first walk says what half a threading costs: a
/// name an equation *determines without defining* is reached only
/// through that arm, and a walk missing it stops at the current and
/// never sees the flux behind it, so a constraint that does pin a state
/// is reported as pinning none. Kept in one place so that the next arm
/// cannot be added to two walks out of three.
///
/// The precedence is silent and load-bearing: a name in both maps is
/// answered by its explicit definition, and the implicit equation is not
/// consulted. So is the order - the walks below push this answer onto a
/// queue, and the order it comes off the queue in decides which of two
/// equally sensitive states is demoted.
fn reads_behind(
    name: &str,
    alg_defs: &HashMap<String, Expr>,
    implicit_defs: &HashMap<String, (Expr, Expr)>,
) -> Vec<String> {
    let mut named = Vec::new();
    if let Some(definition) = alg_defs.get(name) {
        definition.collect_refs(&mut named);
    } else if let Some((l, r)) = implicit_defs.get(name) {
        l.collect_refs(&mut named);
        r.collect_refs(&mut named);
    }
    named.into_iter().map(str::to_string).collect()
}

/// Which state a constraint demotes.
///
/// The choice is a pivot: the constraint has to *determine* the
/// demoted variable, so the state with the largest sensitivity at the
/// start point wins. The selection is static, and models needing it to
/// change mid-run - a pendulum swinging full circle - are the known
/// limit of this implementation.
///
/// Moved out of `reduce_index` unchanged.
#[expect(clippy::too_many_arguments)]
fn choose_the_victim(
    residual: &Expr,
    lhs: &Expr,
    rhs: &Expr,
    states: &[String],
    alg_defs: &HashMap<String, Expr>,
    implicit_defs: &HashMap<String, (Expr, Expr)>,
    companions: &[String],
    start_env: &HashMap<String, f64>,
    at_time: f64,
    selection_records: &mut Vec<SelectionRecord>,
    anchored: &dyn Fn(&str) -> bool,
    state_rhs: &HashMap<String, Expr>,
    dummies: &HashMap<String, String>,
    reduction: usize,
    resuming: bool,
    programs: &HashMap<String, ClassDef>,
    defining: &[(String, std::sync::Arc<Expr>, usize)],
    taken_at: &HashMap<String, usize>,
    may_retreat: bool,
) -> Result<Option<String>, SimError> {
    // Demote a state the constraint actually constrains. The
    // choice is a pivot: the constraint has to *determine* the
    // demoted variable, so prefer the state with the largest
    // sensitivity at the start point. (The selection is static;
    // models that need it to change mid-run - a pendulum swinging
    // full circle - are the known limit of this implementation.)
    // Reachable states: the constraint may pin a state only
    // indirectly, through the definition of an algebraic unknown
    // (`u = 3` with `u = 2*x` constrains x).
    let mut reachable: Vec<String> = Vec::new();
    {
        let mut queue: Vec<String> = Vec::new();
        let mut direct = Vec::new();
        residual.collect_refs(&mut direct);
        queue.extend(direct.into_iter().map(str::to_string));
        let mut seen: Vec<String> = Vec::new();
        while let Some(name) = queue.pop() {
            if seen.contains(&name) {
                continue;
            }
            seen.push(name.clone());
            if states.iter().any(|s| s == &name) {
                reachable.push(name.clone());
            } else {
                queue.extend(reads_behind(&name, alg_defs, implicit_defs));
            }
        }
    }
    // The arm the walk above does not have, and now the only thing the
    // two walks differ by, since the reach through definitions is one
    // call in both: a name that is a key in `dummies` is a state some
    // earlier reduction already spent, and the walk above stops there
    // silently. Here it is recorded as a credit and the walk goes on
    // through its definition, because a spent state may lead on to a
    // live one. Computed only under the flag or a possible retreat, and
    // it feeds nothing but the printing: the choice below weighs exactly
    // what it weighed before.
    let probing = probing_victims();
    let mut spent: Vec<String> = Vec::new();
    // The same walk is what a retreat reads, so it is taken wherever
    // the walk may retreat as well as under the probe.
    let may_retreat_here = may_retreat && !resuming && retreat_enabled();
    if probing || may_retreat_here {
        let mut queue: Vec<String> = Vec::new();
        let mut direct = Vec::new();
        residual.collect_refs(&mut direct);
        queue.extend(direct.into_iter().map(str::to_string));
        let mut seen: Vec<String> = Vec::new();
        while let Some(name) = queue.pop() {
            if seen.contains(&name) {
                continue;
            }
            seen.push(name.clone());
            let follow = |expr: &Expr, queue: &mut Vec<String>| {
                let mut more = Vec::new();
                expr.collect_refs(&mut more);
                queue.extend(more.into_iter().map(str::to_string));
            };
            if states.iter().any(|s| s == &name) {
                continue;
            }
            if dummies.contains_key(&name) {
                spent.push(name.clone());
                if let Some(rhs) = state_rhs.get(&name) {
                    follow(rhs, &mut queue);
                }
            }
            queue.extend(reads_behind(&name, alg_defs, implicit_defs));
        }
        spent.sort();
        spent.dedup();
    }
    // A state the residual does not name is reached only through the
    // definitions the walk above followed, and its slope in the
    // residual is zero by construction: `x = cos(phi)*r` holds `x`,
    // and `y = sin(phi)*r` still reads as having nothing to do with
    // it. Such a state is weighed through those definitions instead,
    // worked once per call and kept for the monitor.
    let named_directly = {
        let mut direct = Vec::new();
        residual.collect_refs(&mut direct);
        direct.into_iter().map(str::to_string).collect::<Vec<_>>()
    };
    let through: Vec<String> = if partial_sensitivity() {
        Vec::new()
    } else {
        reachable
            .iter()
            .filter(|name| !named_directly.contains(name))
            .cloned()
            .collect()
    };
    let cone = if through.is_empty() {
        Vec::new()
    } else {
        cone_of(residual, alg_defs, implicit_defs)
    };
    let sensitivity = |name: &str| -> f64 {
        // The first build chooses as it always did, and the weight
        // through the definitions is read only by the monitor and by
        // the re-selection it asks for. Read at the first build as
        // well, it chose other victims in the MultiBody loops, and
        // `PlanarFourbar` went from 81 seconds and 1 GB to more than
        // 7 minutes and 12 GB in the reduction those victims led to -
        // none of it in the weighing itself.
        if resuming && through.iter().any(|state| state == name) {
            // Not known is not a zero: a weight that cannot be read
            // leaves the candidate where the old slope put it, which
            // is exactly the zero the residual's own slope gives.
            //
            // The definitions are read with the bodies the run walks,
            // as the monitor's compiled code reads them. Read without,
            // a medium's `waterBaseProp_ph(...)[...]` was refused, both
            // states of a volume weighed zero and the pivot took `U` by
            // order, while the monitor weighed `m` ten million times
            // heavier and asked for the same rebuild at every output
            // point: two evaluators, one question, a loop between them.
            return weigh_at_start(residual, name, &cone, start_env, at_time, programs)
                .map(f64::abs)
                .map(|w| {
                    if through_weight_relative() {
                        relative_weight(w, start_env.get(name).copied())
                    } else {
                        w
                    }
                })
                .unwrap_or(0.0);
        }
        differentiate(
            residual,
            &DiffTarget::Variable {
                name,
                params: start_env,
            },
        )
        .map(|d| simplify(&d))
        .ok()
        .and_then(|d| eval(&d, &EvalCtx::without_bodies(start_env, at_time)).ok())
        .map(f64::abs)
        .unwrap_or(0.0)
    };
    // Companions of earlier victims first, by sensitivity; anything
    // else only when no companion is constrained here at all.
    let raw_reach: Vec<(String, f64)> = if probing {
        let mut named: Vec<(String, f64)> = reachable
            .iter()
            .map(|name| (name.clone(), sensitivity(name)))
            .collect();
        named.sort_by(|a, b| a.0.cmp(&b.0));
        named
    } else {
        Vec::new()
    };
    let favoured: Vec<String> = reachable
        .iter()
        .filter(|name| companions.contains(name) && sensitivity(name) > 0.0)
        .cloned()
        .collect();
    let candidates = if favoured.is_empty() {
        reachable
    } else {
        favoured
    };
    // A victim an earlier walk was sent back from is not offered here
    // again, unless refusing it leaves nothing to take.
    let candidates: Vec<String> = {
        let refused: Vec<String> = REFUSED_VICTIMS.with(|set| {
            set.borrow()
                .iter()
                .filter(|(at, _)| *at == reduction)
                .map(|(_, name)| name.clone())
                .collect()
        });
        let kept: Vec<String> = candidates
            .iter()
            .filter(|name| !refused.contains(name))
            .cloned()
            .collect();
        if kept.is_empty() {
            candidates
        } else {
            kept
        }
    };
    // A state the model anchored - a start it declared as fixed - is
    // the worst thing to demote: demoted, its value is solved from
    // the constraints, and the initial condition the model wrote
    // about it is then contradicted rather than honoured. Prefer any
    // other state the constraint reaches, and fall back to the
    // anchored ones only when the constraint reaches nothing else.
    //
    // The anchor is not always at the level the choice is made at.
    // Demoting a position commits the next differentiation to the
    // velocity that position's own equation names, because that
    // velocity becomes the companion the level below prefers - and by
    // then it may be the only candidate there is, so the protection
    // arrives at a level where it can no longer do anything. A state
    // therefore counts as anchored when anything down its chain of
    // derivatives is: `s` whose `der(s) = v` with `v` fixed is as bad
    // a victim as `v` itself, and refusing it here is what leaves the
    // level below a free choice to make.
    let anchored_below = |name: &str| -> bool {
        let mut queue = vec![name.to_string()];
        let mut seen: Vec<String> = Vec::new();
        while let Some(here) = queue.pop() {
            if seen.contains(&here) {
                continue;
            }
            if anchored(&here) {
                return true;
            }
            seen.push(here.clone());
            let Some(rhs) = state_rhs.get(&here) else {
                continue;
            };
            let mut named = Vec::new();
            rhs.collect_refs(&mut named);
            queue.extend(
                named
                    .into_iter()
                    .filter(|n| states.iter().any(|s| s == n))
                    .map(str::to_string),
            );
        }
        false
    };
    let free: Vec<String> = candidates
        .iter()
        .filter(|name| !anchored_below(name))
        .cloned()
        .collect();
    // The monitor is shown the anchored states as well. An anchor is a
    // reason to prefer another state at the start, where the model's
    // own initial condition is at stake; it is no reason to keep a
    // victim the constraint has stopped determining. Hidden from the
    // monitor, the anchored alternative was the one state that could
    // take over at a pendulum's turning point, and the monitor had
    // nothing to compare against.
    let before_anchor = candidates.clone();
    // Nothing but anchored states left, while an earlier reduction
    // spent a free one this constraint reaches: that is where the
    // anchor was lost, and the walk goes back to it rather than break
    // the condition the model wrote. The latest such victim is the one
    // refused, since it is the nearest decision that could have left
    // this one a free state.
    if may_retreat_here && free.is_empty() && !candidates.is_empty() {
        let already: Vec<(usize, String)> = REFUSED_VICTIMS.with(|set| set.borrow().clone());
        let back_to = spent
            .iter()
            .filter(|name| !anchored_below(name))
            .filter_map(|name| taken_at.get(name).map(|&at| (at, name.clone())))
            .filter(|pair| !already.contains(pair))
            .max();
        if let Some(pair) = back_to {
            RETREAT_TO.with(|cell| cell.set(Some(pair)));
            return err(format!(
                "index reduction {reduction} found only anchored states to demote"
            ));
        }
    }
    let candidates = if free.is_empty() { candidates } else { free };
    // The runtime monitor compares the victim against exactly the
    // set the pivot weighed - alternatives of another derivative
    // level would make a healthy selection look wrong.
    let all_candidates = if partial_sensitivity() {
        candidates.clone()
    } else {
        before_anchor
    };
    // Where every candidate weighs zero by the residual's own slope the
    // choice below is not a choice: `max_by` hands back whichever came
    // last in the walk. An open star's `starpoint.i = 0` names none of
    // a machine's currents, so it weighed `lszero.i` and the two
    // space-phasor currents all at zero, and the last of them was
    // `lssigma.i_[1]` - a current the star does not determine at all.
    // Demoted, it left the zero sequence a state the star then held a
    // second time, and the block that row landed in read zero in every
    // column. So in such a tie a candidate whose weight, with the
    // definitions settled together, is zero is not a candidate: the
    // constraint does not determine it. Nothing else changes - among
    // those the constraint does determine the walk still decides, since
    // how heavy a determined candidate is was measured and is no sign
    // of the right one. Where any weight cannot be worked out the tie
    // is left exactly as it was.
    //
    // The weights are read where the names earlier reductions made hold
    // a value. `der(r1.phi)` has no start - nothing declared it - and
    // every derivative a rotation matrix passes on down a chain of
    // bodies reads it in the end, so without it the cone of a later
    // reduction could not be read at all and the tie fell to the walk.
    let candidates = if !resuming
        && tie_drops_the_undetermined()
        && !through.is_empty()
        && candidates.len() > 1
        && candidates.iter().all(|name| sensitivity(name) == 0.0)
    {
        let held = if derivatives_at_reduction() {
            std::borrow::Cow::Owned(held_at_start(start_env, defining, at_time, programs))
        } else {
            std::borrow::Cow::Borrowed(start_env)
        };
        let weigh = |name: &str| {
            crate::sensitivity::weigh_jointly(residual, name, &cone, &held, at_time, programs)
        };
        if probing {
            let joint: Vec<(String, Option<f64>)> =
                candidates.iter().map(|n| (n.clone(), weigh(n))).collect();
            eprintln!("victim-probe: reduction {reduction} joint weights: {joint:?}");
            let bordered: Vec<(String, Option<bool>)> = candidates
                .iter()
                .map(|n| {
                    let b = crate::sensitivity::bordered_determines(
                        residual, n, &cone, &held, at_time, programs,
                    );
                    (n.clone(), b)
                })
                .collect();
            eprintln!("victim-probe: reduction {reduction} bordered: {bordered:?}");
        }
        let unread = candidates.iter().any(|n| weigh(n).is_none());
        let kept = drop_the_undetermined(candidates, weigh);
        let kept = if unread && tie_bordered() && kept.len() > 1 {
            drop_the_unbordered(kept, |name| {
                crate::sensitivity::bordered_determines(
                    residual, name, &cone, &held, at_time, programs,
                )
            })
        } else {
            kept
        };
        if unread && tie_fresh() && kept.len() > 1 {
            prefer_the_fresh(kept, |name| {
                selection_records
                    .iter()
                    .any(|r| r.candidates.iter().any(|c| c == name))
            })
        } else {
            kept
        }
    } else {
        candidates
    };
    // `StateSelect.always` says the variable is a state, and demoting
    // it breaks what the model said rather than choosing among what it
    // left open: such a candidate stands aside wherever anything else
    // is constrained. Only where nothing else is does it stay, and the
    // probe says so.
    let candidates = if state_select_decides() && state_select_always_kept() {
        let others: Vec<String> = candidates
            .iter()
            .filter(|name| state_select_of(name) < 5.0)
            .cloned()
            .collect();
        // Standing aside for a candidate the constraint does not
        // determine trades a demotion the model did not want for a
        // block that cannot be solved: a pendulum told to keep `x`
        // demotes `y` at `y = 0`, where `x^2 + y^2 = 1` has no slope in
        // it, and the start is underdetermined. Where every candidate
        // weighs zero the tie is open either way and `always` still
        // stands aside.
        let others_weigh_nothing = others.iter().all(|name| sensitivity(name) == 0.0)
            && candidates.iter().any(|name| sensitivity(name) > 0.0);
        if others.is_empty() || others_weigh_nothing {
            if probing && !candidates.is_empty() {
                eprintln!("state-select: reduction {reduction} has only `always` to demote: {candidates:?}");
            }
            candidates
        } else {
            others
        }
    } else {
        candidates
    };
    if probing && state_select_decides() {
        let said: Vec<(String, f64, f64)> = candidates
            .iter()
            .map(|name| (name.clone(), sensitivity(name), state_select_of(name)))
            .collect();
        eprintln!("state-select: reduction {reduction} weighs {said:?}");
    }
    // A tie the weights leave open is the walk's to decide unless the
    // model said something: what it would rather keep as a state goes
    // last, so `StateSelect.never` goes first and `prefer` after
    // `avoid` and `default`.
    let chosen = candidates.into_iter().max_by(|a, b| {
        sensitivity(a)
            .partial_cmp(&sensitivity(b))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| {
                if state_select_decides() {
                    state_select_of(b)
                        .partial_cmp(&state_select_of(a))
                        .unwrap_or(std::cmp::Ordering::Equal)
                } else {
                    std::cmp::Ordering::Equal
                }
            })
    });
    // An instrument, not a rule: `OXIDELICA_VICTIM_FORCE=8:name` takes
    // `name` at reduction 8 when it is among the candidates, so that
    // which victim a model needs can be asked before a rule is written.
    let chosen = match std::env::var("OXIDELICA_VICTIM_FORCE") {
        Ok(spec) => {
            let forced = spec.split(',').find_map(|one| {
                let (at, name) = one.split_once(':')?;
                (at.trim().parse::<usize>().ok()? == reduction).then(|| name.trim().to_string())
            });
            match forced {
                Some(name) if all_candidates.contains(&name) => Some(name),
                _ => chosen,
            }
        }
        Err(_) => chosen,
    };
    if probing {
        eprintln!(
            "victim-probe: reduction {reduction} on {lhs:?} = {rhs:?}\n\
             victim-probe:   victim: {}\n\
             victim-probe:   raw reach: {raw_reach:?}\n\
             victim-probe:   spent: {spent:?}",
            chosen.as_deref().unwrap_or("<none>")
        );
    }
    // A constraint that reaches no state is not refused here: the
    // caller may have another member of the singular subset to try,
    // and it words the refusal when none is left.
    let Some(victim) = chosen else {
        return Ok(None);
    };

    selection_records.push(SelectionRecord {
        residual: residual.clone(),
        victim: victim.clone(),
        candidates: all_candidates,
        through,
        cone,
    });

    Ok(Some(victim))
}

/// Whether a derivative multiplied by a zero parameter is quenched.
///
/// On by default; `OXIDELICA_NO_ZERO_DER=1` keeps the old division.
fn quench_zero_derivatives() -> bool {
    std::env::var_os("OXIDELICA_NO_ZERO_DER").is_none()
}

/// Whether a zero parameter quenches whatever it multiplies, or only a
/// derivative. `OXIDELICA_ZERO_DER_ONLY=1` gives the old reach.
fn quench_zero_terms() -> bool {
    std::env::var_os("OXIDELICA_ZERO_DER_ONLY").is_none()
}

/// Whether a zero element of an array parameter quenches a term like a
/// zero scalar does. `OXIDELICA_QUENCH_ELEMENTS=1` lets it, which is
/// the reach that cost `GearConstraint`.
fn spare_no_elements() -> bool {
    std::env::var_os("OXIDELICA_QUENCH_ELEMENTS").is_some()
}

/// Whether a zero numerator quenches a quotient. On by default;
/// `OXIDELICA_NO_ZERO_DIV=1` stops the walk at the division, as before.
fn quench_through_division() -> bool {
    std::env::var_os("OXIDELICA_NO_ZERO_DIV").is_none()
}

/// Whether a variable an equation sets to zero for the whole run
/// quenches a derivative it scales. On by default;
/// `OXIDELICA_NO_ZERO_VAR=1` reads only parameters, as before.
fn quench_zero_variables() -> bool {
    std::env::var_os("OXIDELICA_NO_ZERO_VAR").is_none()
}

/// Whether a conditional with zero on both branches is zero throughout.
/// On by default, and with it the division's denominator is judged by
/// the whole walk, so `x / (z * 2)` with `z` zero is not called zero.
/// `OXIDELICA_NO_ZERO_IF=1` brings back the old reading of both.
fn quench_zero_if() -> bool {
    std::env::var_os("OXIDELICA_NO_ZERO_IF").is_none()
}

/// A conditional whose guard is a settled value is read by the branch
/// it names when asked whether it is zero: `if init then -1e40 else
/// C*(1 + v^2)` with `init = false` and `C = 0` is zero for the whole
/// run, though one branch is not. `OXIDELICA_NO_FOLD_GUARD=1` brings
/// back the reading that asks both branches.
fn fold_guard_on() -> bool {
    std::env::var_os("OXIDELICA_NO_FOLD_GUARD").is_none()
}

/// Whether a guard written over parameters alone, not only a bare
/// parameter, picks its branch. `OXIDELICA_NO_FOLD_GUARD_WHOLE=1`
/// keeps the bare reading, for the other half of a pair.
fn fold_guard_whole_on() -> bool {
    std::env::var_os("OXIDELICA_NO_FOLD_GUARD_WHOLE").is_none()
}

/// The value of a guard every name of which is a parameter, or `None`
/// where it names anything that can move or does not fold.
fn guard_of_parameters(cond: &Expr, params: &HashMap<String, f64>) -> Option<bool> {
    use oxidelica_parser::RelOp;
    let mut refs = Vec::new();
    cond.collect_refs(&mut refs);
    if !all_are_parameters(&refs, params) {
        return None;
    }
    // The table is built once per guard from the guard's own names,
    // not once per leaf from every parameter of the model: a model
    // carries thousands of parameters and a guard names two.
    let table: HashMap<&str, f64> = refs.iter().map(|r| (*r, params[*r])).collect();
    fn number(e: &Expr, table: &HashMap<&str, f64>) -> Option<f64> {
        match crate::symbolic::simplify(&crate::symbolic::substitute_all(e, table)) {
            Expr::Number(n) if n.is_finite() => Some(n),
            _ => None,
        }
    }
    fn truth(c: &Expr, table: &HashMap<&str, f64>) -> Option<bool> {
        match c {
            Expr::Bool(b) => Some(*b),
            Expr::Ref(_) | Expr::Number(_) => number(c, table).map(|n| n != 0.0),
            Expr::Not(inner) => truth(inner, table).map(|b| !b),
            Expr::And(l, r) => Some(truth(l, table)? && truth(r, table)?),
            Expr::Or(l, r) => Some(truth(l, table)? || truth(r, table)?),
            Expr::Rel(op, l, r) => {
                let (a, b) = (number(l, table)?, number(r, table)?);
                Some(match op {
                    RelOp::Lt => a < b,
                    RelOp::Le => a <= b,
                    RelOp::Gt => a > b,
                    RelOp::Ge => a >= b,
                    RelOp::Eq => a == b,
                    RelOp::Ne => a != b,
                })
            }
            _ => None,
        }
    }
    truth(cond, &table)
}

/// A denominator that cannot be read as a zero: anything but a
/// parameter worth zero or a literal zero. `0/0` is not zero, it is no
/// number at all, and the quench must not answer it with one.
fn not_a_known_zero(expr: &Expr, params: &HashMap<String, f64>) -> bool {
    !zero_parameter(expr, params)
}

/// Is this expression a parameter, or a product of them, worth exactly
/// zero? Only a parameter counts: a variable that happens to be zero
/// now is not zero over the step.
///
/// A quotient counts when its numerator does and its denominator is
/// not itself a known zero. `Taur * Is / vt` parses as `(Taur * Is) /
/// vt`, a division at the top, and the walk stopped one node short of
/// the zero it was looking for: a transistor whose transit time the
/// card leaves at zero kept `0 * der(vbc)` and the solved form divided
/// by it. A denominator that is a variable may in principle reach
/// zero, but there the model's own term is no number either, so
/// quenching it answers nothing the model would have answered.
fn zero_parameter(expr: &Expr, params: &HashMap<String, f64>) -> bool {
    match expr {
        Expr::Number(n) => *n == 0.0,
        Expr::Ref(name) => params.get(name.as_str()) == Some(&0.0),
        Expr::Neg(inner) => zero_parameter(inner, params),
        Expr::Bin(BinOp::Mul, a, b) => zero_parameter(a, params) || zero_parameter(b, params),
        Expr::Bin(BinOp::Div, a, b) => {
            quench_through_division() && zero_parameter(a, params) && not_a_known_zero(b, params)
        }
        _ => false,
    }
}

/// Is this expression zero for the whole run, given the variables
/// already known to be? A sum counts when every term does, which is
/// what `cbc = 0 + Capcjc` with `Capcjc = 0` is once the parameter
/// terms have been quenched.
fn zero_throughout(
    expr: &Expr,
    params: &HashMap<String, f64>,
    zeros: &std::collections::HashSet<String>,
) -> bool {
    zero_throughout_with(expr, params, zeros, quench_zero_if())
}

/// `zero_throughout` with the conditional rule given rather than read
/// from the environment, so a test can ask both halves at once.
fn zero_throughout_with(
    expr: &Expr,
    params: &HashMap<String, f64>,
    zeros: &std::collections::HashSet<String>,
    zero_if: bool,
) -> bool {
    let z = |e: &Expr| zero_throughout_with(e, params, zeros, zero_if);
    match expr {
        Expr::Ref(name) if zeros.contains(name.as_str()) => true,
        Expr::Neg(inner) => z(inner),
        Expr::Bin(BinOp::Add | BinOp::Sub, a, b) => z(a) && z(b),
        Expr::Bin(BinOp::Mul, a, b) => z(a) || z(b),
        Expr::Bin(BinOp::Div, a, b) => {
            z(a) && if zero_if {
                // With the rule the denominator is judged by the
                // whole walk, so a zero that only a conditional or a
                // product of zeros carries cannot pass for a divisor:
                // `0/0` is no number at all.
                !z(b)
            } else {
                not_a_known_zero(b, params)
                    && !matches!(&**b, Expr::Ref(name) if zeros.contains(name.as_str()))
            }
        }
        // Both branches zero: zero whichever branch holds. The
        // condition is never read, so no branch is chosen on a value
        // that may move.
        // A guard the run cannot move picks its branch outright.
        Expr::If(cond, then, other)
            if zero_if
                && fold_guard_on()
                && matches!(&**cond, Expr::Ref(n) if params.contains_key(n.as_str())) =>
        {
            let Expr::Ref(n) = &**cond else {
                unreachable!()
            };
            if params[n.as_str()] == 0.0 {
                z(other)
            } else {
                z(then)
            }
        }
        // And a guard written over parameters alone - `not (capIsGiven
        // > 0.5)` - is as unmovable as one that names a parameter bare.
        // Asked once: a guard that does not fold falls back to both
        // branches below rather than being judged twice.
        Expr::If(cond, then, other) if zero_if => {
            let picked = if fold_guard_on() && fold_guard_whole_on() {
                guard_of_parameters(cond, params)
            } else {
                None
            };
            match picked {
                Some(true) => z(then),
                Some(false) => z(other),
                None => z(then) && z(other),
            }
        }
        // A `smooth` kept for the event search holds the value it wraps.
        Expr::Call(name, args)
            if oxidelica_parser::operator_name(name) == "smooth" && args.len() == 2 =>
        {
            z(&args[1])
        }
        _ => zero_parameter(expr, params),
    }
}

/// The variables an equation holds at zero for the whole run: `v = e`
/// where `e` is zero throughout, taken to a fixpoint so a zero can
/// travel through a chain of definitions. An equation holds at every
/// instant whichever unknown the matching later gives it to, so the
/// variable is zero over the run and not only at the point it was read
/// - which is what lets it quench like a parameter.
fn zero_variables(
    equations: &[EquationItem],
    params: &HashMap<String, f64>,
) -> std::collections::HashSet<String> {
    let mut zeros = std::collections::HashSet::new();
    loop {
        let before = zeros.len();
        for item in equations {
            for (side, other) in [(&item.lhs, &item.rhs), (&item.rhs, &item.lhs)] {
                if let Expr::Ref(name) = side {
                    if !params.contains_key(name.as_str())
                        && !zeros.contains(name.as_str())
                        && zero_throughout(other, params, &zeros)
                    {
                        zeros.insert(name.clone());
                    }
                }
            }
        }
        if zeros.len() == before {
            return zeros;
        }
    }
}

/// Whether a variable held at zero quenches whatever it multiplies, or
/// only a derivative. Set, `OXIDELICA_ZERO_VAR_DER_ONLY` gives the old
/// reach - a derivative only - for the other half of a measurement
/// from one binary; its value is not read, only whether it is there.
fn quench_zero_variable_terms() -> bool {
    !crate::walk::switch_set("OXIDELICA_ZERO_VAR_DER_ONLY")
}

/// Replace `v * y` by zero where `v` is a variable held at zero for the
/// whole run. The equation that sets `v` still stands, and `v` is zero
/// at every instant whichever unknown the matching gives it to, so the
/// product is zero over the run and not only where it was read - the
/// same reason a parameter at zero quenches the unknown it scales.
///
/// It was first done for a derivative only, on the grounds that a
/// variable is no structural symbol the way a parameter's name is. That
/// left the product standing in the structure while saying nothing
/// about its other factor: the rolling wheel's frame rotation is the
/// identity by `nullRotation()`, written as equations, so `R.T[1,3] *
/// a` names the joint's acceleration in a row whose value never reads
/// it, and the matching built a block on it whose Jacobian has a row
/// of zeros. `DoublePendulum` stood behind the same shape.
///
/// Beyond a derivative, the zero has to be carried by a variable and
/// not by a literal written into the product: `zero_throughout` reads
/// `x * 0.0` as zero too, and the quasi-static machines write exactly
/// that for the real part of `j*omega*L`. The parameter rule leaves such
/// a literal standing on purpose (`named_zero`), and taking it here cost
/// `IMC_Transformer` twenty-five Jacobians it did not need.
fn quench_zero_var(expr: &Expr, zeros: &std::collections::HashSet<String>, any: bool) -> Expr {
    if let Expr::Bin(BinOp::Mul, a, b) = expr {
        let zero = |e: &Expr| zero_throughout(e, &HashMap::new(), zeros);
        if (zero(a) && (b.contains_der() || (any && carried_zero(a, zeros))))
            || (zero(b) && (a.contains_der() || (any && carried_zero(b, zeros))))
        {
            return Expr::Number(0.0);
        }
    }
    expr.map_children(&mut |child| quench_zero_var(child, zeros, any))
}

/// Is this zero because of a variable held at zero, and not because of
/// a literal written into it? The same reading as `zero_throughout`
/// with the literals and the parameters taken out.
fn carried_zero(expr: &Expr, zeros: &std::collections::HashSet<String>) -> bool {
    match expr {
        Expr::Ref(name) => zeros.contains(name.as_str()),
        Expr::Neg(inner) => carried_zero(inner, zeros),
        Expr::Bin(BinOp::Add | BinOp::Sub, a, b) => {
            carried_zero(a, zeros) && carried_zero(b, zeros)
        }
        Expr::Bin(BinOp::Mul, a, b) => carried_zero(a, zeros) || carried_zero(b, zeros),
        Expr::Bin(BinOp::Div, a, _) => carried_zero(a, zeros),
        _ => false,
    }
}

/// Does the expression name anything that is not a parameter? A
/// product of two parameters is a number, and quenching it takes no
/// unknown out of any equation - but it does take a symbol out of the
/// structure, and the machines' complex arithmetic leans on exactly
/// such symbols: `(2/pi)*N.im` with `N.im = 0` is the only place
/// `V_m.im` meets the converter's current once the other product has
/// gone.
fn mentions_unknown(expr: &Expr, params: &HashMap<String, f64>) -> bool {
    names_once(expr)
        .iter()
        .any(|name| !params.contains_key(*name))
}

/// Is every one of these names a parameter? The same question as
/// `mentions_unknown` negated, asked where the caller has already
/// gathered the names and does not want them gathered again - which is
/// also why the two are not one: `mentions_unknown` sorts and drops
/// repeats on the way, and a caller holding a list wants neither the
/// second walk nor the sort.
///
/// Four callers asked this in two opposite spellings, `all` of a
/// positive and `any` of a negative, and reading the two against each
/// other means applying De Morgan at every site to find out whether
/// they agree. They did; the point of one name is that the next reader
/// does not have to check.
///
/// The spelling to watch for is a third one that means something else
/// entirely and looks like the second: `!named.iter().any(|n|
/// params.contains_key(..))` asks whether *none* of the names is a
/// parameter, which is neither this question nor its negation. There is
/// one of those, in `solve_shape_of`, and it is marked where it stands.
fn all_are_parameters(names: &[&str], params: &HashMap<String, f64>) -> bool {
    names.iter().all(|name| params.contains_key(*name))
}

#[cfg(test)]
mod all_are_parameters_tests {
    use super::all_are_parameters;
    use std::collections::HashMap;

    /// The empty case is the one worth a test, and it is the one a
    /// reader is likeliest to decide is a bug: no names at all answers
    /// yes. All four callers want that and none of them says so. A
    /// condition of literals is evaluable, an expression of literals
    /// stands still, an equation of literals is not open - each is the
    /// vacuous answer read as the useful one, and a guard put in front
    /// of it would change all four at once and quietly.
    ///
    /// Repeats are the other half: the answer is blind to them, which is
    /// what lets a caller hand over the list it already gathered rather
    /// than one sorted and thinned on the way.
    #[test]
    fn no_names_is_yes_and_a_repeat_counts_once() {
        let mut params: HashMap<String, f64> = HashMap::new();
        params.insert("r".to_string(), 1.0);
        params.insert("l".to_string(), 2.0);

        assert!(
            all_are_parameters(&[], &params),
            "nothing is named, so nothing is unknown"
        );
        assert!(all_are_parameters(&["r", "l"], &params), "both are given");
        assert!(
            all_are_parameters(&["r", "r", "l", "r"], &params),
            "a name written four times is the same name"
        );
        assert!(
            !all_are_parameters(&["r", "i", "l"], &params),
            "`i` is given no value, and one is enough"
        );
        assert!(
            !all_are_parameters(&["i"], &params),
            "and it is enough on its own"
        );
    }
}

/// Is this a parameter, or a product holding one, worth exactly zero
/// by name? A literal zero is not: the quasi-static components write
/// `0 * i.re` for the real part of `j*omega*L`, and quenched it takes
/// the current out of the one row that scales it, leaving a block at
/// `1e-5` ohm whose residual rounds to `5.5e-10` against a hundred
/// volts and is refused.
///
/// Nor is a zero element of an array parameter. `r = {0.4, 0, 0}` is a
/// position, and `R.T[2,1] * r[2]` in `frame_b.r_0 = r_0 + R*r` is
/// what index reduction reads to see the orientation in the
/// constraint: quenched, the reduction of `GearConstraint` solved
/// the constraint by dividing by `r[1]` instead and started at `NaN`.
/// A scalar the model declared as a scalar says the term is absent; a
/// component of a vector that happens to be zero in this model says
/// only where the vector points.
fn named_zero(
    expr: &Expr,
    params: &HashMap<String, f64>,
    elements: &std::collections::HashSet<&str>,
) -> bool {
    match expr {
        Expr::Ref(name) => {
            params.get(name.as_str()) == Some(&0.0) && !elements.contains(name.as_str())
        }
        Expr::Neg(inner) => named_zero(inner, params, elements),
        Expr::Bin(BinOp::Mul, a, b) => {
            named_zero(a, params, elements) || named_zero(b, params, elements)
        }
        Expr::Bin(BinOp::Div, a, b) => {
            quench_through_division()
                && named_zero(a, params, elements)
                && not_a_known_zero(b, params)
        }
        _ => false,
    }
}

/// Replace `p * der(x)` by zero wherever `p` is a parameter worth
/// exactly zero, leaving everything else as it stands.
///
/// And `p * x` where `p` is such a parameter by name and `x` names an
/// unknown. A resistance the card leaves at zero writes `i*R = v1 -
/// v2`, and read with the product standing the equation names `i` for
/// the matching while saying nothing about it: the block took it for
/// `i` and Newton was handed a singular row, refused as an
/// underdetermined loop. A parameter does not move over the run, so
/// the term is zero for the whole of it and not only at the point it
/// was read - the relation the model meant is `0 = v1 - v2`, the same
/// one `L * der(i)` with `L = 0` already gave.
fn quench_zero_der(
    expr: &Expr,
    params: &HashMap<String, f64>,
    elements: &std::collections::HashSet<&str>,
) -> Expr {
    if let Expr::Bin(BinOp::Mul, a, b) = expr {
        let any = quench_zero_terms();
        let reach = |zero: &Expr, other: &Expr| {
            any && named_zero(zero, params, elements) && mentions_unknown(other, params)
        };
        let quenched = (zero_parameter(a, params) && (b.contains_der() || reach(a, b)))
            || (zero_parameter(b, params) && (a.contains_der() || reach(b, a)));
        if quenched {
            return Expr::Number(0.0);
        }
    }
    expr.map_children(&mut |child| quench_zero_der(child, params, elements))
}

/// The equations of a model, sorted: what each state's derivative is,
/// and everything else.
///
/// The third part names the derivatives no equation stated on its own:
/// each is carried as an algebraic unknown of its own.
type SortedEquations = (HashMap<String, Expr>, Vec<(Expr, Expr)>, Vec<String>);

/// Whether a second definition of a derivative by a bare name is read
/// as an alias of the first. `OXIDELICA_NO_DER_ALIAS` keeps the old
/// reading, which refused it as two equations for one derivative, so
/// one binary can be measured against itself.
fn der_alias_open() -> bool {
    !crate::walk::switch_set("OXIDELICA_NO_DER_ALIAS")
}

/// The name an unstated derivative is carried under.
///
/// It is spelled the way the model writes it, which no identifier can
/// be, so nothing a model declares can collide with it. Index
/// reduction already names a demoted state's derivative this way, so a
/// derivative is read by one name wherever it came from.
pub(crate) fn derivative_name(state: &str) -> String {
    format!("der({state})")
}

/// Replace every `der(x)` with the unknown standing for it.
fn name_derivatives(expr: &Expr, seen: &mut Vec<String>) -> Expr {
    if let Some(state) = expr.as_der_of() {
        let name = derivative_name(state);
        if !seen.iter().any(|s| s == state) {
            seen.push(state.to_string());
        }
        return Expr::Ref(name);
    }
    match expr {
        Expr::Call(name, args) => {
            let mut out = Vec::with_capacity(args.len());
            for arg in args {
                out.push(name_derivatives(arg, seen));
            }
            Expr::Call(name.clone(), out)
        }
        Expr::Neg(inner) => Expr::Neg(std::sync::Arc::new(name_derivatives(inner, seen))),
        Expr::Not(inner) => Expr::Not(std::sync::Arc::new(name_derivatives(inner, seen))),
        Expr::Bin(op, l, r) => {
            let left = name_derivatives(l, seen);
            Expr::Bin(
                *op,
                std::sync::Arc::new(left),
                std::sync::Arc::new(name_derivatives(r, seen)),
            )
        }
        Expr::Rel(op, l, r) => {
            let left = name_derivatives(l, seen);
            Expr::Rel(
                *op,
                std::sync::Arc::new(left),
                std::sync::Arc::new(name_derivatives(r, seen)),
            )
        }
        Expr::And(l, r) => {
            let left = name_derivatives(l, seen);
            Expr::And(
                std::sync::Arc::new(left),
                std::sync::Arc::new(name_derivatives(r, seen)),
            )
        }
        Expr::Or(l, r) => {
            let left = name_derivatives(l, seen);
            Expr::Or(
                std::sync::Arc::new(left),
                std::sync::Arc::new(name_derivatives(r, seen)),
            )
        }
        Expr::If(c, a, b) => {
            let condition = name_derivatives(c, seen);
            let then = name_derivatives(a, seen);
            Expr::If(
                std::sync::Arc::new(condition),
                std::sync::Arc::new(then),
                std::sync::Arc::new(name_derivatives(b, seen)),
            )
        }
        other => other.clone(),
    }
}

/// Sort the equations into the ones that give a state its derivative
/// and the ones that are algebraic.
///
/// `der(x)` standing alone on one side is what makes the first kind
/// recognisable, and an equation stating one in place - `i = C *
/// der(v)` - is rearranged into that form. What is left over holds a
/// derivative nothing states on its own: `der(x) + der(y) = 1` says
/// something about two of them at once, and no rearrangement gives
/// either. Those are carried as algebraic unknowns, one per
/// derivative, and the equations that hold them stay as they are -
/// the matching, the tearing and the solver then treat a derivative
/// like any other unknown, which is what a DAE is.
fn split_equations(
    equations: &[EquationItem],
    continuous: &[&str],
) -> Result<SortedEquations, SimError> {
    let mut state_rhs: HashMap<String, Expr> = HashMap::new();
    let mut algebraic_eqs: Vec<(Expr, Expr)> = Vec::new();

    for EquationItem { lhs, rhs, .. } in equations {
        // der(v) = expr  |  expr = der(v)
        let (target, value) = if let Some(v) = lhs.as_der_of() {
            (Some(v), rhs)
        } else if let Some(v) = rhs.as_der_of() {
            (Some(v), lhs)
        } else {
            (None, rhs)
        };
        // `der(x) = der(y)` states neither on its own: it is a
        // relation between two derivatives, and belongs with the
        // equations that are solved rather than stepped with.
        if let Some(state) = target.filter(|_| !value.contains_der()) {
            if !continuous.contains(&state) {
                return err(format!(
                    "der({state}): {state} is not a continuous variable"
                ));
            }
            // A second definition is an alias when either of the two is
            // a bare name: the gear's `a_rel = der(spring.w_rel)` beside
            // the spring's own `a_rel = der(w_rel)`. The definition that
            // is an expression stays the one a solver steps with, and the
            // bare one is an equation of the algebraic side saying what
            // that name is worth. The order they were met in does not
            // decide it.
            if let Some(first) = state_rhs.get(state).cloned() {
                if der_alias_open() {
                    if matches!(value, Expr::Ref(_)) {
                        algebraic_eqs.push((lhs.clone(), rhs.clone()));
                        continue;
                    }
                    if matches!(first, Expr::Ref(_)) {
                        let der = Expr::Call("der".into(), vec![Expr::Ref(state.to_string())]);
                        algebraic_eqs.push((der, first));
                        state_rhs.insert(state.to_string(), value.clone());
                        continue;
                    }
                }
                return err(format!("two equations for der({state})"));
            }
            state_rhs.insert(state.to_string(), value.clone());
            continue;
        }
        algebraic_eqs.push((lhs.clone(), rhs.clone()));
    }

    // What is left may still hold a derivative. Where an equation is
    // the only thing saying what one comes to - `i = C * der(v)`, which
    // is how a library states the relation - it is rearranged into the
    // form a solver steps with. An equation that merely *uses* a
    // derivative another equation already defines is not touched:
    // `y = der(x) + 1` alongside `der(x) = 1` says what `y` is, and
    // reading it the other way would claim a second definition of
    // `der(x)`. Equations are taken in the order they were written, so
    // which one defines a derivative is settled and repeatable.
    //
    // Not where the rearrangement divides by a name whose own equation
    // folds to zero on every branch: `i = c*der(x)` beside `c = if x <
    // 0.5 then 0 else 0` says nothing about `der(x)`, and `der(x) =
    // i/c` is an infinity handed to the solver as though it were a
    // value. Left as it is, the equation reaches the layer that can
    // say the derivative is undetermined.
    let zero_names: std::collections::HashSet<String> =
        if crate::walk::switch_set("OXIDELICA_NO_FLAT_IF") {
            std::collections::HashSet::new()
        } else {
            algebraic_eqs
                .iter()
                .filter_map(|(l, r)| match (l, r) {
                    (Expr::Ref(name), Expr::If(_, a, b))
                        if matches!(
                            (a.as_ref(), b.as_ref()),
                            (Expr::Number(x), Expr::Number(y)) if *x == 0.0 && *y == 0.0
                        ) =>
                    {
                        Some(name.clone())
                    }
                    _ => None,
                })
                .collect()
        };
    let divides_by_zero = |value: &Expr| -> bool {
        fn walk(e: &Expr, zeros: &std::collections::HashSet<String>) -> bool {
            if let Expr::Bin(BinOp::Div, _, d) = e {
                if matches!(d.as_ref(), Expr::Ref(n) if zeros.contains(n)) {
                    return true;
                }
            }
            let mut hit = false;
            e.map_children(&mut |c| {
                hit |= walk(c, zeros);
                c.clone()
            });
            hit
        }
        !zero_names.is_empty() && walk(value, &zero_names)
    };
    let mut left_over = Vec::new();
    for (lhs, rhs) in std::mem::take(&mut algebraic_eqs) {
        let taken = isolate_der(&lhs, &rhs).filter(|(state, value)| {
            !state_rhs.contains_key(state)
                && !value.contains_der()
                && !divides_by_zero(value)
                && (unknown_divisor_off() || !divides_by_unknown(value, continuous))
        });
        match taken {
            Some((state, value)) => {
                if !continuous.contains(&state.as_str()) {
                    return err(format!(
                        "der({state}): {state} is not a continuous variable"
                    ));
                }
                state_rhs.insert(state, value);
            }
            None => left_over.push((lhs, rhs)),
        }
    }
    for (lhs, rhs) in left_over {
        algebraic_eqs.push((lhs, rhs));
    }

    // What still holds a derivative gives it a name and keeps the
    // equation. The state stays a state - the run integrates it - and
    // its right-hand side is the unknown the algebraic layer solves
    // for.
    let mut implicit: Vec<String> = Vec::new();
    // A derivative another equation already states, and this one only
    // reads: `y = der(x) + 1` beside `der(x) = 3`. It is named the same
    // way, and what it is worth is said by an equation of its own, so
    // the balance is kept and nothing is defined twice.
    let mut read_only: Vec<String> = Vec::new();
    for (lhs, rhs) in &mut algebraic_eqs {
        if !lhs.contains_der() && !rhs.contains_der() {
            continue;
        }
        let mut seen = Vec::new();
        *lhs = name_derivatives(lhs, &mut seen);
        *rhs = name_derivatives(rhs, &mut seen);
        for state in seen {
            if !continuous.contains(&state.as_str()) {
                return err(format!(
                    "der({state}): {state} is not a continuous variable"
                ));
            }
            if state_rhs.contains_key(&state) {
                if !read_only.iter().any(|s| s == &state) {
                    read_only.push(state);
                }
                continue;
            }
            if !implicit.iter().any(|s| s == &state) {
                implicit.push(state);
            }
        }
    }
    for state in &implicit {
        state_rhs.insert(state.clone(), Expr::Ref(derivative_name(state)));
    }
    for state in &read_only {
        let value = state_rhs
            .get(state)
            .expect("a derivative another equation stated")
            .clone();
        algebraic_eqs.push((Expr::Ref(derivative_name(state)), value));
    }
    implicit.extend(read_only);
    Ok((state_rhs, algebraic_eqs, implicit))
}

/// Whether a derivative may still be got out of an equation by dividing
/// by an unknown, as it was before. `OXIDELICA_UNKNOWN_DIVISOR` keeps the
/// old reading, so that one binary gives both numbers.
fn unknown_divisor_off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("OXIDELICA_UNKNOWN_DIVISOR").is_some())
}

/// Whether a value divides by a name of the continuous system. Getting
/// `der(phi)` out of `p = tau * der(phi)` as `p / tau` is only the same
/// equation where `tau` is not zero, and an unknown may start at zero:
/// the power sensor of `IMC_withLosses` does exactly that. Such an
/// equation is left as it stands, for the implicit side to solve.
fn divides_by_unknown(e: &Expr, continuous: &[&str]) -> bool {
    if let Expr::Bin(BinOp::Div, _, d) = e {
        let mut hit = false;
        fn names(e: &Expr, continuous: &[&str], hit: &mut bool) {
            if let Expr::Ref(n) = e {
                *hit |= continuous.contains(&n.as_str());
            }
            e.map_children(&mut |c| {
                names(c, continuous, hit);
                c.clone()
            });
        }
        names(d, continuous, &mut hit);
        if hit {
            return true;
        }
    }
    let mut hit = false;
    e.map_children(&mut |c| {
        hit |= divides_by_unknown(c, continuous);
        c.clone()
    });
    hit
}

/// Get the derivative out of an equation that states it in place:
/// `i = C * der(v)` is the same equation as `der(v) = i / C`, and the
/// second is the one an explicit solver can step with.
///
/// The derivative has to occur once, on one side and nowhere on the
/// other. Then the operations between it and the top of that side are
/// undone one at a time, each moving to the other side as its
/// opposite. Only the ones that can be undone without a case analysis
/// are tried: sums, differences, products, quotients and negation.
/// Anything else - a derivative under a power, inside a call, or on
/// both sides - is left alone and refused where it was.
fn isolate_der(lhs: &Expr, rhs: &Expr) -> Option<(String, Expr)> {
    let (mut held, mut other) = match (lhs.contains_der(), rhs.contains_der()) {
        (true, false) => (lhs.clone(), rhs.clone()),
        (false, true) => (rhs.clone(), lhs.clone()),
        _ => return None,
    };
    for _ in 0..MAX_ISOLATION {
        if let Some(state) = held.as_der_of() {
            return Some((state.to_string(), other));
        }
        let (next, moved) = match held {
            // `-a = other` is `a = -other`.
            Expr::Neg(inner) => (
                std::sync::Arc::unwrap_or_clone(inner),
                Expr::Neg(std::sync::Arc::new(other)),
            ),
            Expr::Bin(op, a, b) => {
                let left = a.contains_der();
                // The side without the derivative is what moves, so
                // exactly one of them may hold it.
                if left == b.contains_der() {
                    return None;
                }
                match (op, left) {
                    // a + b = other  ->  a = other - b
                    (BinOp::Add, true) => (
                        std::sync::Arc::unwrap_or_clone(a),
                        Expr::Bin(BinOp::Sub, std::sync::Arc::new(other), b),
                    ),
                    (BinOp::Add, false) => (
                        std::sync::Arc::unwrap_or_clone(b),
                        Expr::Bin(BinOp::Sub, std::sync::Arc::new(other), a),
                    ),
                    // a - b = other  ->  a = other + b  |  b = a - other
                    (BinOp::Sub, true) => (
                        std::sync::Arc::unwrap_or_clone(a),
                        Expr::Bin(BinOp::Add, std::sync::Arc::new(other), b),
                    ),
                    (BinOp::Sub, false) => (
                        std::sync::Arc::unwrap_or_clone(b),
                        Expr::Bin(BinOp::Sub, a, std::sync::Arc::new(other)),
                    ),
                    // a * b = other  ->  a = other / b
                    (BinOp::Mul, true) => (
                        std::sync::Arc::unwrap_or_clone(a),
                        Expr::Bin(BinOp::Div, std::sync::Arc::new(other), b),
                    ),
                    (BinOp::Mul, false) => (
                        std::sync::Arc::unwrap_or_clone(b),
                        Expr::Bin(BinOp::Div, std::sync::Arc::new(other), a),
                    ),
                    // a / b = other  ->  a = other * b  |  b = a / other
                    (BinOp::Div, true) => (
                        std::sync::Arc::unwrap_or_clone(a),
                        Expr::Bin(BinOp::Mul, std::sync::Arc::new(other), b),
                    ),
                    (BinOp::Div, false) => (
                        std::sync::Arc::unwrap_or_clone(b),
                        Expr::Bin(BinOp::Div, a, std::sync::Arc::new(other)),
                    ),
                    // A derivative under a power would need a root,
                    // and which root depends on the exponent.
                    (BinOp::Pow, _) => return None,
                }
            }
            _ => return None,
        };
        held = next;
        other = moved;
    }
    None
}

/// How many operations deep a derivative may sit and still be got out.
/// A physical relation states it within a few; a longer chain is a
/// sign that this is not the shape being looked for.
const MAX_ISOLATION: usize = 8;

/// The states, and the algebraic unknowns left over.
fn unknowns_of(
    continuous: &[&str],
    state_rhs: &HashMap<String, Expr>,
    implicit: &[String],
) -> (Vec<String>, Vec<String>) {
    let states = continuous
        .iter()
        .filter(|n| state_rhs.contains_key(**n))
        .map(|n| n.to_string())
        .collect();
    let mut unknowns: Vec<String> = continuous
        .iter()
        .filter(|n| !state_rhs.contains_key(**n))
        .map(|n| n.to_string())
        .collect();
    // A derivative no equation stated on its own is solved for beside
    // them, which is what keeps the equation holding it matched.
    unknowns.extend(implicit.iter().map(|state| derivative_name(state)));
    (states, unknowns)
}

/// Every name the equations use must be one the model declared.
fn check_references(
    state_rhs: &HashMap<String, Expr>,
    algebraic_eqs: &[(Expr, Expr)],
    continuous: &[&str],
    params: &HashMap<String, f64>,
    discretes: &[String],
) -> Result<(), SimError> {
    let mut refs = Vec::new();
    for expr in state_rhs.values() {
        expr.collect_refs(&mut refs);
    }
    for (lhs, rhs) in algebraic_eqs {
        lhs.collect_refs(&mut refs);
        rhs.collect_refs(&mut refs);
    }
    if let Some(bad) = refs.iter().find(|r| {
        !continuous.contains(r)
            && !params.contains_key(**r)
            && !discretes.iter().any(|d| d == **r)
            // `$pre.x`, `$initial` and `$sampleN` are supplied by the
            // event machinery, not by the equations.
            && !r.starts_with('$')
            // `der(x)` is a name the compiler made for a derivative
            // nothing stated on its own, not one a model wrote.
            && !(r.starts_with("der(") && r.ends_with(')'))
    }) {
        // Which equation holds it: a name that nothing declares is
        // almost always one a body inlined under the wrong prefix, and
        // the equation shows whose body it was.
        let holder = algebraic_eqs
            .iter()
            .find(|(lhs, rhs)| {
                let mut named = Vec::new();
                lhs.collect_refs(&mut named);
                rhs.collect_refs(&mut named);
                named.contains(bad)
            })
            .map(|(lhs, rhs)| {
                let written = format!("{lhs:?} = {rhs:?}");
                written.chars().take(600).collect::<String>()
            });
        return err(match holder {
            // In backticks, so that a census reading kinds counts
            // one kind however many equations it was found in.
            Some(holder) => format!("unknown variable `{bad}` in equation `{holder}`"),
            None => format!("unknown variable `{bad}` in equation"),
        });
    }
    Ok(())
}

/// Which branch of each run-time `if` equation holds at this point.
///
/// A condition usually names a variable an ordinary equation defines -
/// `energised = sin(...) >= 0` - and start attributes say nothing
/// about those, so plain `name = expr` definitions are followed to a
/// fixpoint first. Then the conditions can be asked, before anything
/// has been matched or solved.
///
/// A name the chosen branches themselves define is then read from
/// them and the conditions asked again, up to four rounds, so that a
/// condition on such a name is not answered from its start value.
/// `OXIDELICA_NO_MODES_READ_BRANCHES` keeps the single pass, so that
/// the rule can still be priced against its absence.
fn settle_modes(
    model: &Model,
    start_env: &HashMap<String, f64>,
    mode_time: f64,
    resuming: bool,
) -> Result<Vec<usize>, SimError> {
    let mut modes = settle_modes_once(model, start_env, mode_time, resuming)?;
    if std::env::var_os("OXIDELICA_NO_MODES_READ_BRANCHES").is_some() {
        return Ok(modes);
    }
    let mut env = start_env.clone();
    for _ in 0..4 {
        let mut changed = false;
        for (conditional, &taken) in model.conditional.iter().zip(&modes) {
            for equation in &conditional.branches[taken] {
                let Expr::Ref(name) = &equation.lhs else {
                    continue;
                };
                let ctx = EvalCtx::without_bodies(&env, mode_time);
                if let Ok(value) = eval(&equation.rhs, &ctx) {
                    if env.insert(name.clone(), value) != Some(value) {
                        changed = true;
                    }
                }
            }
        }
        if !changed {
            break;
        }
        let next = settle_modes_once(model, &env, mode_time, resuming)?;
        if next == modes {
            break;
        }
        modes = next;
    }
    Ok(modes)
}

fn settle_modes_once(
    model: &Model,
    start_env: &HashMap<String, f64>,
    mode_time: f64,
    resuming: bool,
) -> Result<Vec<usize>, SimError> {
    let mut mode_env = start_env.clone();
    // For the trail only: the names whose definition the last pass
    // could not ask, and why. A number that stands in `mode_env` for
    // such a name is whatever stood there before, and the trail says
    // so beside it rather than letting it read as an answer.
    let mut unasked: HashMap<String, String> = HashMap::new();
    let mut defined: std::collections::HashSet<String> = std::collections::HashSet::new();
    // The reading of an alias both ways, and of a definition that can no
    // longer be asked as its start. `OXIDELICA_NO_MODE_ALIASES` keeps
    // the old reading, left to right with the last pass's number.
    let both_ways = mode_aliases_both_ways();
    let unwritten: std::collections::HashSet<String> = if both_ways {
        UNWRITTEN.with(|set| set.borrow().clone())
    } else {
        std::collections::HashSet::new()
    };
    let mut reached: std::collections::HashSet<String> = std::collections::HashSet::new();
    for _ in 0..MAX_DEFINITION_PASSES {
        let mut progress = false;
        for equation in &model.equations {
            let Expr::Ref(name) = &equation.lhs else {
                continue;
            };
            // `a = b` where `b` starts at a zero nobody wrote and `a` has
            // been reached: the connection says `b` is `a`, and read left
            // to right it would hand `a` the zero instead.
            if both_ways {
                if let Expr::Ref(other) = &equation.rhs {
                    if unwritten.contains(other)
                        && !reached.contains(other)
                        && reached.contains(name)
                    {
                        if let Some(value) = mode_env.get(name).copied() {
                            mode_env.insert(other.clone(), value);
                            reached.insert(other.clone());
                            progress = true;
                        }
                        continue;
                    }
                }
            }
            if resuming && mode_env.contains_key(name) {
                // A continuation already knows this from the run.
                continue;
            }
            match eval(
                &equation.rhs,
                &EvalCtx::without_bodies(&mode_env, mode_time),
            ) {
                Ok(value) => {
                    if mode_trail() {
                        unasked.remove(name);
                        defined.insert(name.clone());
                    }
                    if both_ways {
                        reached.insert(name.clone());
                    }
                    if mode_env.insert(name.clone(), value) != Some(value) {
                        progress = true;
                    }
                }
                Err(why) => {
                    if mode_trail() {
                        unasked.insert(name.clone(), why.0);
                    }
                    // What an earlier pass left is not an answer: the
                    // start is what the name holds until it can be asked.
                    if both_ways {
                        if let Some(start) = start_env.get(name).copied() {
                            if mode_env.insert(name.clone(), start) != Some(start) {
                                progress = true;
                            }
                        }
                    }
                }
            }
        }
        if !progress {
            break;
        }
    }
    let start_ctx = EvalCtx::without_bodies(&mode_env, mode_time);
    let mut modes: Vec<usize> = Vec::new();
    for conditional in &model.conditional {
        let mut taken = conditional.branches.len() - 1;
        for (index, condition) in conditional.conditions.iter().enumerate() {
            let condition = match pre_in_modes_refused() {
                true => condition.clone(),
                false => pre_as_now(condition),
            };
            if eval(&condition, &start_ctx)? != 0.0 {
                taken = index;
                break;
            }
        }
        if mode_trail() {
            let unwritten = UNWRITTEN.with(|set| set.borrow().clone());
            eprintln!(
                "{}",
                trail_mode(
                    modes.len(),
                    conditional,
                    taken,
                    &Fixpoint {
                        model,
                        env: &mode_env,
                        unasked: &unasked,
                        defined: &defined,
                        unwritten: &unwritten,
                    },
                    mode_time,
                )
            );
        }
        modes.push(taken);
    }
    Ok(modes)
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

/// Whether a tie the weights leave open is decided by what the model
/// said about its states. On by default under the probe;
/// `OXIDELICA_NO_STATE_SELECT=1` leaves it to the walk, as before.
fn state_select_decides() -> bool {
    std::env::var_os("OXIDELICA_NO_STATE_SELECT").is_none()
}

/// Whether `StateSelect.always` keeps a candidate out of the demotion.
/// `OXIDELICA_NO_STATE_SELECT_ALWAYS=1` lets it be demoted like any.
fn state_select_always_kept() -> bool {
    std::env::var_os("OXIDELICA_NO_STATE_SELECT_ALWAYS").is_none()
}

/// Whether a preferred position whose velocity is no state has its
/// preference left unread. On by default; `OXIDELICA_NO_HALF_PAIRS=1`
/// reads it like any other.
fn half_pairs_unread() -> bool {
    std::env::var_os("OXIDELICA_NO_HALF_PAIRS").is_none()
}

/// What a variable said about being a state; default where it said nothing.
fn state_select_of(name: &str) -> f64 {
    STATE_SELECT.with(|table| table.borrow().get(name).copied().unwrap_or(3.0))
}

/// What every variable stands at, at the point being compiled for.
///
/// A fresh compilation reads the start attributes; a continuation
/// reads the run. The pivot that decides which states to demote works
/// from these numbers, so they have to be the numbers of *here*.
fn values_at_this_point(
    model: &Model,
    params: &HashMap<String, f64>,
    discretes: &[String],
    discrete_start: &[f64],
    resume: &Option<ResumePoint>,
    programs: &HashMap<String, ClassDef>,
) -> Result<HashMap<String, f64>, SimError> {
    let resumed = |name: &str| -> Option<f64> {
        resume
            .as_ref()
            .and_then(|point| point.values.get(name))
            .copied()
    };
    // The old reading - no bodies in view, and a start that could not
    // be worked out taken as zero - kept behind a switch so that one
    // binary measures both.
    let silent = std::env::var_os("OXIDELICA_SILENT_PIVOT_START").is_some();
    let ctx = EvalCtx {
        vars: params,
        time: 0.0,
        programs: (!silent).then_some(programs),
        depth: 0,
    };
    UNWRITTEN.with(|set| set.borrow_mut().clear());
    let mut env = params.clone();
    for (name, value) in discretes.iter().zip(discrete_start) {
        env.insert(name.clone(), resumed(name).unwrap_or(*value));
    }
    for component in &model.components {
        if component.variability != Variability::Continuous {
            continue;
        }
        let value = match (resumed(&component.name), component.start.as_ref()) {
            (Some(value), _) => value,
            // A start that was written and could not be worked out is
            // not a start of zero. The pivot and the branches of a
            // run-time `if` are chosen from these numbers, so a zero
            // here decides the model's structure from a value nobody
            // wrote: the flux tube transformers carried
            // `transformer.HStart[1]` as a subscript nothing expanded,
            // and every core read 0 here without a word.
            (None, Some(expr)) => match (eval(expr, &ctx), silent) {
                (Ok(value), _) => value,
                (Err(_), true) => 0.0,
                (Err(why), false) => {
                    return err(format!(
                        "the start of `{}` is `{}`, and it could not be worked out \
                         before the run: {}",
                        component.name,
                        expr.describe(),
                        why.0
                    ))
                }
            },
            // No start written: zero is what the language says it is.
            (None, None) => {
                UNWRITTEN.with(|set| set.borrow_mut().insert(component.name.clone()));
                0.0
            }
        };
        env.insert(component.name.clone(), value);
    }
    Ok(env)
}

/// The discrete variables of a model, and the value each one starts
/// from.
///
/// A variable is discrete when it says so or when a `when` clause
/// assigns it: either way it keeps its value between events, so the
/// continuous part treats it as known. They come back in declaration
/// order, which is what keeps the result columns steady.
/// The discrete layer: the variables, where each one starts, and
/// which initial equations were spent saying so.
/// Last, the starts only the initial instant can give, as the name and
/// the value a `when initial()` assigns it.
type DiscreteLayer = (
    Vec<String>,
    Vec<f64>,
    Vec<usize>,
    Vec<usize>,
    Vec<(String, Expr)>,
    HashMap<String, f64>,
);

/// Whether `pre(x) = value` in the initial equations seeds `$pre.x` for
/// a Boolean or Integer the continuous part solves for.
/// `OXIDELICA_NO_PRE_START_ALGEBRAIC` keeps the old reading, which
/// seeded it from the declaration whatever the initial equation said.
fn pre_starts_algebraic() -> bool {
    std::env::var_os("OXIDELICA_NO_PRE_START_ALGEBRAIC").is_none()
}

/// Walk the equalities between Booleans and Integers the continuous part
/// solves for, at the initial instant, and record what each `pre` of
/// them must have been. `a = b` carries a value either way, `a = pre(b)`
/// says `pre(b)` is what `a` is at the start, and an initial equation
/// `pre(a) = pre(b)` carries a value from before the run either way.
/// Only plain names are walked: anything else is left to the
/// declaration as before, which is no worse than it was.
fn propagate_pre_starts(
    model: &Model,
    discrete_names: &[String],
    known: &HashMap<String, f64>,
    pre_started: &mut HashMap<String, f64>,
) {
    let walked = |name: &String| {
        !discrete_names.contains(name)
            && model.components.iter().any(|c| {
                &c.name == name
                    && c.variability == Variability::Continuous
                    && (c.type_name == "Boolean" || c.type_name == "Integer")
            })
    };
    // A discrete variable is a place the chain may end: its `pre` is
    // what the chain says, though the chain is not walked through it.
    let remembered = |name: &String| {
        discrete_names.contains(name)
            && model
                .components
                .iter()
                .any(|c| &c.name == name && (c.type_name == "Boolean" || c.type_name == "Integer"))
    };
    let plain = |expr: &Expr| match expr {
        Expr::Ref(name) => Some(name.clone()),
        _ => None,
    };
    let pre_of = |expr: &Expr| match expr {
        Expr::Call(name, args) if name == "pre" && args.len() == 1 => plain(&args[0]),
        _ => None,
    };
    let mut now: HashMap<String, f64> = known
        .iter()
        .filter(|(name, _)| walked(name))
        .map(|(name, value)| (name.clone(), *value))
        .collect();
    loop {
        let mut moved = false;
        for equation in &model.equations {
            for (one, other) in [
                (&equation.lhs, &equation.rhs),
                (&equation.rhs, &equation.lhs),
            ] {
                let Some(a) = plain(one).filter(|a| walked(a)) else {
                    continue;
                };
                if let Some(b) = plain(other).filter(|b| walked(b)) {
                    if let (Some(&value), false) = (now.get(&a), now.contains_key(&b)) {
                        now.insert(b, value);
                        moved = true;
                    }
                } else if let Some(b) = pre_of(other).filter(|b| walked(b) || remembered(b)) {
                    match (now.get(&a).copied(), pre_started.get(&b).copied()) {
                        (Some(value), None) => {
                            pre_started.insert(b, value);
                            moved = true;
                        }
                        (None, Some(value)) => {
                            now.insert(a, value);
                            moved = true;
                        }
                        _ => {}
                    }
                }
            }
        }
        for equation in &model.initial_equations {
            let (Some(a), Some(b)) = (pre_of(&equation.lhs), pre_of(&equation.rhs)) else {
                continue;
            };
            if !walked(&a) || !walked(&b) {
                continue;
            }
            match (pre_started.get(&a).copied(), pre_started.get(&b).copied()) {
                (Some(value), None) => {
                    pre_started.insert(b, value);
                    moved = true;
                }
                (None, Some(value)) => {
                    pre_started.insert(a, value);
                    moved = true;
                }
                _ => {}
            }
        }
        if !moved {
            break;
        }
    }
}

/// Whether a discrete start that only the initial instant can work out
/// is assigned there rather than left at the zero it fell to.
/// `OXIDELICA_NO_START_AT_INITIAL_EVENT` keeps the old reading so that
/// one binary can be measured both ways.
fn start_at_initial_event() -> bool {
    std::env::var_os("OXIDELICA_NO_START_AT_INITIAL_EVENT").is_none()
}

/// A name one `when` branch assigns twice, told as the other half of
/// a refusal about a name it never assigns.
///
/// The two go together: one equation of a tick too many on one side
/// and one too few on the other is a tick that counts right in total
/// and is still not solvable. `InverseBlockConstraints` under an
/// explicit discretization is the case met: `u1 = filter.y` and `u1 =
/// u2` both land on `u1`, and `y2`, which the block's other equation
/// was meant to give, is the name left over. Naming only the second
/// sends the reader to look for an equation that is missing when the
/// cause is one that is there twice.
fn assigned_twice(model: &Model) -> String {
    for clause in &model.when_clauses {
        for branch in &clause.branches {
            let mut seen: Vec<&str> = Vec::new();
            for action in &branch.actions {
                let WhenAction::Assign(target, _) = action else {
                    continue;
                };
                if seen.contains(&target.as_str()) {
                    return format!(
                        "; `{target}` is assigned twice in the same `when {}`, \
                         so one of its equations was meant for another name",
                        branch.condition.describe()
                    );
                }
                seen.push(target);
            }
        }
    }
    String::new()
}

fn discrete_layer(
    model: &Model,
    params: &HashMap<String, f64>,
    resume: &Option<ResumePoint>,
    programs: &HashMap<String, ClassDef>,
) -> Result<DiscreteLayer, SimError> {
    // A start written as a call to a function the run walks - the
    // seed of a random generator, `initialState(localSeed,
    // globalSeed)` - is answered only where the bodies are in view.
    // Without them the call answered nothing, and the start fell to
    // the zero below without a word: every `Xorshift64star` state of
    // the library began at {0, 0} and drew 0.5 on every tick.
    let programs = (std::env::var_os("OXIDELICA_NO_START_PROGRAMS").is_none()).then_some(programs);
    // 1b. The discrete layer. A variable is discrete when it says so or
    // when a `when` clause assigns it: either way it keeps its value
    // between events, so the continuous part treats it as known.
    let mut discrete_names: Vec<String> = Vec::new();
    // A Boolean or an Integer is discrete-valued by its type, whatever
    // assigns it, and an equation whose one side is such a name is
    // that name's definition: `off = s < 0` says what the switch is,
    // and the relation inside it is a generator of events rather than
    // something a continuous solver may walk through. The pair moves
    // together - the name to the discrete layer, its equation to the
    // rounds of the event iteration - so the count either side of the
    // move is what it was.
    let discrete_valued: Vec<&str> = model
        .components
        .iter()
        .filter(|c| {
            (c.type_name == "Boolean" || c.type_name == "Integer")
                // A parameter or a constant of that type is settled
                // before the run and is nobody's unknown; what moves
                // here is a variable the model solves for.
                && c.variability == Variability::Continuous
        })
        .map(|c| c.name.as_str())
        .collect();
    // A name that decides which branch of an `if` equation is in
    // force is settled before the model is built, and the mode is
    // compiled with the equations actually in force: that is exact
    // where a solver would only be close, and moving such a name into
    // the event iteration would take the exactness away. Only the
    // ones nothing branches on move.
    let branched_on: Vec<&str> = model
        .conditional
        .iter()
        .flat_map(|conditional| {
            let mut refs = Vec::new();
            for condition in &conditional.conditions {
                condition.collect_refs(&mut refs);
            }
            refs
        })
        .filter_map(|name| {
            discrete_valued
                .iter()
                .find(|known| ***known == *name)
                .copied()
        })
        .collect();
    let mut defined_here: Vec<usize> = Vec::new();
    for (at, equation) in model.equations.iter().enumerate() {
        // The pair moves only when the other side is a relation - the
        // knee of a switch, `s < 0` - which is what makes this an
        // event definition rather than an ordinary equation. A
        // Boolean equated to another Boolean is a connection, and it
        // belongs where the rest of the connection equations are: it
        // has no crossing of its own, and moving it would take an
        // equation from a set that still needs one.
        // And `initial()` decides too: `m = if initial() then 7 else
        // pre(m)` is how an algorithm loads a value once, and kept
        // among the continuous unknowns it was solved where
        // `initial()` reads false, so `m` held its start for the whole
        // run. In the event iteration the initial event raises it.
        fn asks_initial(expr: &Expr) -> bool {
            if let Expr::Call(name, args) = expr {
                if name == "initial" && args.is_empty() {
                    return true;
                }
            }
            let mut found = false;
            expr.map_children(&mut |child| {
                found |= asks_initial(child);
                child.clone()
            });
            found
        }
        let initial_decides = std::env::var_os("OXIDELICA_NO_INITIAL_DEFINITION").is_none();
        let decides = |other: &Expr| {
            let mut relations = Vec::new();
            collect_relations(other, &mut relations);
            !relations.is_empty() || (initial_decides && asks_initial(other))
        };
        let named = |side: &Expr, other: &Expr| match side {
            Expr::Ref(name) if decides(other) => discrete_valued
                .contains(&name.as_str())
                .then(|| name.clone()),
            _ => None,
        };
        let Some(name) =
            named(&equation.lhs, &equation.rhs).or_else(|| named(&equation.rhs, &equation.lhs))
        else {
            continue;
        };
        if branched_on.contains(&name.as_str()) {
            continue;
        }
        defined_here.push(at);
        if !discrete_names.contains(&name) {
            discrete_names.push(name);
        }
    }
    for clause in &model.when_clauses {
        for branch in &clause.branches {
            for action in &branch.actions {
                if let WhenAction::Assign(target, _) = action {
                    if !discrete_names.contains(target) {
                        discrete_names.push(target.clone());
                    }
                }
            }
        }
    }
    for name in &discrete_names {
        if !model.components.iter().any(|c| &c.name == name) {
            return err(format!(
                "`{name}` is assigned by a when clause but never declared"
            ));
        }
    }
    for component in &model.components {
        if component.variability == Variability::Discrete
            && !discrete_names.contains(&component.name)
        {
            return err(format!(
                "discrete variable `{}` is never assigned by a when clause{}",
                component.name,
                assigned_twice(model)
            ));
        }
    }
    // Declaration order, so the result columns are stable.
    let discretes: Vec<String> = model
        .components
        .iter()
        .filter(|c| discrete_names.contains(&c.name))
        .map(|c| c.name.clone())
        .collect();
    // An `initial algorithm` that assigns a discrete variable says
    // where that variable starts, and arrives here as an initial
    // equation naming it. That is a start value rather than a
    // condition on the states, so it is read out here and struck off
    // the list the initialisation is measured against. They are read
    // in the order written, each against what the ones before
    // settled, and one whose value only the run knows - a count taken
    // off a state - is struck off all the same, leaving the declared
    // start to stand.
    // A Boolean or an Integer keeps its value between events whatever
    // assigns it, so an initial equation naming one - or naming what
    // one was before the first event - says where it starts rather
    // than putting a condition on the states. The state graph writes
    // both: `active = true` for the step a graph begins in, and
    // `pre(newActive) = pre(localActive)` for the memory behind it.
    fn started(lhs: &Expr) -> Option<&String> {
        match lhs {
            Expr::Ref(named) => Some(named),
            Expr::Call(name, args) if name == "pre" => match args.first() {
                Some(Expr::Ref(named)) => Some(named),
                _ => None,
            },
            _ => None,
        }
    }
    let kept_between_events = |name: &String| {
        discrete_names.contains(name)
            || model
                .components
                .iter()
                .any(|c| &c.name == name && (c.type_name == "Boolean" || c.type_name == "Integer"))
    };
    let mut known = params.clone();
    let mut spent: Vec<usize> = Vec::new();
    let mut at_initial_event: Vec<(String, Expr)> = Vec::new();
    // `pre(newActive) = true` said what a Boolean was before the run,
    // and a Boolean the continuous part solves for - the state graph's
    // `newActive` - is no discrete variable, so the value went into
    // `known` and nowhere else: `$pre.newActive` was seeded from the
    // declaration and every step of every graph started inactive.
    let mut pre_started: HashMap<String, f64> = HashMap::new();
    for (at, equation) in model.initial_equations.iter().enumerate() {
        if let Some(named) = started(&equation.lhs) {
            if kept_between_events(named) {
                let vars = &known.clone();
                let now = EvalCtx {
                    vars,
                    time: 0.0,
                    programs,
                    depth: 0,
                };
                // A parameter whose start cannot be worked out before
                // the run - a branch chosen by a value only the
                // initialisation knows, as `positiveBranch` of the
                // analytic loops is - stays with the initialisation,
                // which carries it as an unknown and is the one place
                // able to answer it. Spent here, it left that unknown
                // with its equation gone.
                //
                // Only a parameter. A discrete variable started from a
                // signal - an extremum from its input, a noise
                // generator's first draw - is spent as before: the
                // initialisation holds no unknown for it, and kept
                // there its equation claims none. Taken for every name,
                // the rule bought the four-bar and cost twelve models
                // of the standard library (m435).
                match eval(&equation.rhs, &now) {
                    Ok(value) => {
                        if matches!(&equation.lhs, Expr::Call(..))
                            && !discrete_names.contains(named)
                            && pre_starts_algebraic()
                        {
                            pre_started.insert(named.clone(), value);
                        }
                        known.insert(named.clone(), value);
                    }
                    Err(_)
                        if model.components.iter().any(|c| {
                            &c.name == named && c.variability == Variability::Parameter
                        }) =>
                    {
                        continue
                    }
                    // A discrete variable started from a signal cannot
                    // be given its start before the run, and the zero it
                    // fell to below was nobody's answer: `mode = if start
                    // then Up else Off` started at 0 whatever `start`
                    // was. What the equation says is the value at the
                    // initial instant, which is exactly what `when
                    // initial()` assigns, so it is handed on as that.
                    Err(_) if matches!(&equation.lhs, Expr::Ref(_)) && start_at_initial_event() => {
                        at_initial_event.push((named.clone(), equation.rhs.clone()));
                    }
                    Err(_) => {}
                }
                spent.push(at);
            }
        }
    }
    // The initial step of a state graph says `active = true` and leaves
    // the rest to a chain: `active = localActive`, `localActive =
    // pre(newActive)`. What the step is at the first instant is
    // therefore what `newActive` was before it, and nothing else in the
    // model can say so: `pre(newActive) = pre(localActive)` asks for a
    // value from before the run that only the chain holds. The chain is
    // walked here, name to name, as far as plain equalities reach.
    if pre_starts_algebraic() {
        propagate_pre_starts(model, &discrete_names, &known, &mut pre_started);
        // A discrete variable reached by the chain - `newActive` is one
        // where its definition holds a relation - starts where the chain
        // says, unless something above already said otherwise.
        for name in &discrete_names {
            if let Some(value) = pre_started.remove(name) {
                known.entry(name.clone()).or_insert(value);
            }
        }
    }
    let mut unworkable: Option<String> = None;
    let discrete_start: Vec<f64> = model
        .components
        .iter()
        .filter(|c| discrete_names.contains(&c.name))
        .map(|c| {
            resume
                .as_ref()
                .and_then(|point| point.values.get(&c.name))
                .copied()
                .or_else(|| known.get(&c.name).copied())
                .or_else(|| {
                    let expr = c.start.as_ref().or(c.binding.as_ref())?;
                    let value = eval(
                        expr,
                        &EvalCtx {
                            vars: params,
                            time: 0.0,
                            programs,
                            depth: 0,
                        },
                    );
                    // A start that was written and could not be
                    // worked out is not a start of zero. It fell to
                    // zero here without a word, and what that looks
                    // like from outside is a model that runs: the
                    // seed of every `Xorshift64star` generator is
                    // `initialState(localSeed, globalSeed)`, a body
                    // the walk cannot finish, and the generator drew
                    // 0.5 from the state {0, 0} on every tick.
                    if let Err(why) = &value {
                        if unworkable.is_none()
                            && std::env::var_os("OXIDELICA_NO_START_REFUSAL").is_none()
                        {
                            unworkable = Some(format!(
                                "the start of the discrete variable `{}` is `{}`, and it \
                                 could not be worked out before the run: {}",
                                c.name,
                                expr.describe(),
                                why.0
                            ));
                        }
                    }
                    value.ok()
                })
                .unwrap_or(0.0)
        })
        .collect();
    if let Some(why) = unworkable {
        return err(why);
    }
    Ok((
        discretes,
        discrete_start,
        spent,
        defined_here,
        at_initial_event,
        pre_started,
    ))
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

// The three narrowings of the still fold each end the same way: take
// what the fold has folded, throw out the names this narrowing refuses,
// and fold again from nothing - so that no name stays folded on the
// strength of one that has just gone. `MODED` also refuses to ground a
// name on a moded one, which is why what is barred as grounds is a set
// of its own; the two frame narrowings bar nothing.
fn what_still_folds_without(
    folded: &HashMap<String, f64>,
    dropped: &std::collections::HashSet<String>,
    barred_as_grounds: &std::collections::HashSet<String>,
    equations: &[EquationItem],
    params: &mut HashMap<String, f64>,
) -> HashMap<String, f64> {
    for name in folded.keys() {
        params.remove(name);
    }
    let mut kept: HashMap<String, f64> = HashMap::new();
    loop {
        let before = kept.len();
        for item in equations {
            for (side, other) in [(&item.lhs, &item.rhs), (&item.rhs, &item.lhs)] {
                let Expr::Ref(name) = side else { continue };
                if !folded.contains_key(name) || dropped.contains(name) || kept.contains_key(name) {
                    continue;
                }
                let mut refs = Vec::new();
                other.collect_refs(&mut refs);
                if refs
                    .iter()
                    .all(|r| params.contains_key(*r) && !barred_as_grounds.contains(*r))
                {
                    kept.insert(name.clone(), folded[name]);
                    params.insert(name.clone(), folded[name]);
                }
            }
        }
        if kept.len() == before {
            break;
        }
    }
    kept
}

#[cfg(test)]
mod what_still_folds_without_tests {
    use super::*;

    fn named(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    fn set(names: &[&str]) -> std::collections::HashSet<String> {
        names.iter().map(|n| (*n).to_string()).collect()
    }

    fn valued(pairs: &[(&str, f64)]) -> HashMap<String, f64> {
        pairs.iter().map(|(n, v)| ((*n).to_string(), *v)).collect()
    }

    #[test]
    fn a_name_grounded_only_in_parameters_folds_again() {
        let mut params = valued(&[("p", 2.0)]);
        // One written with the name on the left and one on the right:
        // the refold reads an equation from both ends.
        let equations = vec![
            EquationItem::new(named("a"), named("p")),
            EquationItem::new(named("p"), named("b")),
            EquationItem::new(named("z"), named("p")),
        ];
        let folded = valued(&[("a", 5.0), ("b", 7.0)]);
        let kept = what_still_folds_without(&folded, &set(&[]), &set(&[]), &equations, &mut params);
        assert_eq!(kept.get("a"), Some(&5.0));
        assert_eq!(kept.get("b"), Some(&7.0));
        // `z` has grounds of its own, and the fold never folded it, so
        // the refold is not the place it starts.
        assert_eq!(kept.get("z"), None);
        assert_eq!(kept.len(), 2);
        assert_eq!(params.get("a"), Some(&5.0));
        assert_eq!(params.get("z"), None);
    }

    #[test]
    fn what_rested_on_a_dropped_name_does_not_come_back() {
        let equations = vec![
            EquationItem::new(named("a"), named("p")),
            EquationItem::new(named("b"), named("a")),
        ];
        let folded = valued(&[("a", 5.0), ("b", 5.0)]);
        let mut params = valued(&[("p", 2.0)]);
        let kept =
            what_still_folds_without(&folded, &set(&["a"]), &set(&[]), &equations, &mut params);
        assert!(kept.is_empty(), "b stood on a and a is gone: {kept:?}");
        assert_eq!(params.get("a"), None);
        assert_eq!(params.get("b"), None);
        // The same call with nothing dropped keeps both, which is what
        // makes the empty answer above a measurement.
        let mut params = valued(&[("p", 2.0)]);
        let kept = what_still_folds_without(&folded, &set(&[]), &set(&[]), &equations, &mut params);
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn a_chain_comes_back_whole_however_the_equations_are_ordered() {
        // Written outermost first, so one pass over the equations can
        // only reach `a`: the fixpoint is what brings `b` and `c` back.
        let equations = vec![
            EquationItem::new(named("c"), named("b")),
            EquationItem::new(named("b"), named("a")),
            EquationItem::new(named("a"), named("p")),
        ];
        let folded = valued(&[("a", 1.0), ("b", 1.0), ("c", 1.0)]);
        let mut params = valued(&[("p", 2.0)]);
        let kept = what_still_folds_without(&folded, &set(&[]), &set(&[]), &equations, &mut params);
        assert_eq!(kept.len(), 3, "the chain stopped short: {kept:?}");
    }

    #[test]
    fn a_barred_name_is_no_grounds_though_it_is_a_parameter() {
        let equations = vec![EquationItem::new(named("a"), named("p"))];
        let folded = valued(&[("a", 5.0)]);
        let mut params = valued(&[("p", 2.0)]);
        let kept =
            what_still_folds_without(&folded, &set(&[]), &set(&["p"]), &equations, &mut params);
        assert!(kept.is_empty(), "p is barred as grounds: {kept:?}");
        // And the control: the only difference is the bar.
        let mut params = valued(&[("p", 2.0)]);
        let kept = what_still_folds_without(&folded, &set(&[]), &set(&[]), &equations, &mut params);
        assert_eq!(kept.get("a"), Some(&5.0));
    }
}

// Which discrete an equation defines, and what it says the discrete
// is. A bare name of a discrete on either side is a definition of it,
// and the other side is the definition; where both sides are such a
// name the left one wins, which is the order the equation was written
// in. Anything else - a name that is no discrete, a derivative, a sum -
// defines nothing here.
fn the_discrete_this_defines<'e>(
    equation: &'e EquationItem,
    discretes: &[String],
) -> Option<(&'e str, &'e Expr)> {
    fn bare_discrete<'e>(side: &'e Expr, discretes: &[String]) -> Option<&'e str> {
        match side {
            Expr::Ref(name) if discretes.contains(name) => Some(name.as_str()),
            _ => None,
        }
    }
    match (
        bare_discrete(&equation.lhs, discretes),
        bare_discrete(&equation.rhs, discretes),
    ) {
        (Some(name), _) => Some((name, &equation.rhs)),
        (None, Some(name)) => Some((name, &equation.lhs)),
        _ => None,
    }
}

#[cfg(test)]
mod the_discrete_this_defines_tests {
    use super::*;

    fn discretes() -> Vec<String> {
        vec!["phase".to_string(), "mode".to_string()]
    }

    fn equation(lhs: Expr, rhs: Expr) -> EquationItem {
        EquationItem::new(lhs, rhs)
    }

    fn reference(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    #[test]
    fn a_discrete_written_on_either_side_is_the_one_defined() {
        let left = equation(reference("phase"), Expr::Number(1.0));
        let (name, definition) = the_discrete_this_defines(&left, &discretes()).expect("the left");
        assert_eq!(name, "phase");
        assert_eq!(definition, &Expr::Number(1.0));

        let right = equation(Expr::Number(2.0), reference("mode"));
        let (name, definition) =
            the_discrete_this_defines(&right, &discretes()).expect("the right");
        assert_eq!(name, "mode");
        assert_eq!(definition, &Expr::Number(2.0));
    }

    #[test]
    fn where_both_sides_name_a_discrete_the_left_one_is_defined() {
        let both = equation(reference("phase"), reference("mode"));
        let (name, definition) = the_discrete_this_defines(&both, &discretes()).expect("the left");
        assert_eq!(name, "phase");
        assert_eq!(definition, &reference("mode"));
    }

    #[test]
    fn a_name_that_is_no_discrete_defines_nothing() {
        let other = equation(reference("pressure"), Expr::Number(1.0));
        assert!(the_discrete_this_defines(&other, &discretes()).is_none());
        // And the control, so that the `None` above is a measurement:
        // the same shape with a name the list holds does define one.
        let held = equation(reference("phase"), Expr::Number(1.0));
        assert!(the_discrete_this_defines(&held, &discretes()).is_some());
    }

    #[test]
    fn a_side_that_is_not_a_bare_name_defines_nothing() {
        let sum = equation(
            Expr::Bin(
                oxidelica_parser::BinOp::Add,
                std::sync::Arc::new(reference("phase")),
                std::sync::Arc::new(Expr::Number(1.0)),
            ),
            Expr::Number(2.0),
        );
        assert!(the_discrete_this_defines(&sum, &discretes()).is_none());
    }
}

/// The matching, as a reading of starts has to see it.
///
/// Three facts that index one another and are therefore never useful
/// apart: an equation is found by its position, the unknown the
/// matching gave it is found by the same position, and the name of that
/// unknown is found by what the position holds.
struct Matching<'a> {
    /// Both sides of every equation of the algebraic layer.
    algebraic_eqs: &'a [(Expr, Expr)],
    /// For each equation, the unknown the matching gave it.
    matched_var: &'a [usize],
    /// The unknowns, numbered as the matching numbers them.
    unknowns: &'a [String],
}

/// Whose start is worth the solving. The torn variables, because a
/// block iterates from theirs; the silent states, because theirs is
/// where the run begins; and whatever stands between the two along an
/// equation, because a temperature nothing iterates on is what makes an
/// enthalpy readable and the enthalpy is what makes the total readable.
///
/// The reach is grown from the wanted names rather than from the whole
/// model, and the growth is by naming alone - no solving, no
/// evaluation. That order is the whole cost of this: asking every name
/// in a model of ten thousand equations to be solved for took the
/// corpus from eleven minutes to twenty-five, and asking only the names
/// within reach of one that wants an answer costs a walk.
fn names_worth_a_start<'a>(
    model: &'a Model,
    resumed: &dyn Fn(&str) -> Option<f64>,
    states: &'a [String],
    matched: &Matching<'a>,
    ordered_algs: &'a [String],
    stages: &[PlanStage],
    type_starts_stated: bool,
) -> std::collections::HashSet<&'a str> {
    let Matching {
        algebraic_eqs,
        matched_var,
        unknowns,
    } = *matched;
    let mut named: Vec<&str> = Vec::new();
    let mut wanted_names: std::collections::HashSet<&str> = stages
        .iter()
        .flat_map(|stage| match stage {
            PlanStage::Implicit { torn, .. } => torn.as_slice(),
            PlanStage::Explicit { .. } => &[],
        })
        .map(|&var| ordered_algs[var].as_str())
        .collect();
    for state in states {
        if std::env::var_os("OXIDELICA_NO_READ_STATE_START").is_some() {
            break;
        }
        let silent = model
            .components
            .iter()
            .find(|c| &c.name == state)
            .is_none_or(|c| c.start.is_none());
        if silent && resumed(state).is_none() {
            wanted_names.insert(state.as_str());
        }
    }
    // As far as one equation reaches, and no further. A name two
    // equations away from anything wanting a start is not what
    // this is for, and each round of growth is a walk over every
    // equation in the model: measured with the growth unbounded,
    // the corpus went from eleven minutes to eighteen.
    {
        let mut grown: Vec<&str> = Vec::new();
        for (lhs, rhs) in algebraic_eqs {
            names_as_written(lhs, rhs, &mut named);
            if named.iter().any(|name| wanted_names.contains(name)) {
                grown.extend(named.iter().copied());
            }
        }
        wanted_names.extend(grown.iter().copied());
        // One step further, but only from a name the reach took in
        // whose start is its type's. Such a start is put in at
        // round 4 for whatever is still unread, and from then on it
        // reads other starts as though the model had said it: a
        // moist-air volume's `R_s` stood at `CPNOM = 1000`, its
        // `u = h - R_s*T` came out 208 kJ/kg low, and the silent
        // energy `U = m*u` began the run there, where the block
        // over `p`, `T` and `phi` has no step to take. The equation
        // that gives `R_s` its value reads `X_liquid` and
        // `X_steam`, one equation further than the reach went, so
        // they are taken in too. Growing every name twice reads
        // the same, and pays a second walk from all of them.
        // `OXIDELICA_NO_GROW_FROM_TYPE_START=1` keeps the old reach.
        if std::env::var_os("OXIDELICA_NO_GROW_FROM_TYPE_START").is_none() {
            let typed: std::collections::HashSet<&str> = match type_starts_stated {
                true => std::collections::HashSet::new(),
                false => model
                    .components
                    .iter()
                    .filter(|c| c.start_from_type)
                    .map(|c| c.name.as_str())
                    .collect(),
            };
            let from: std::collections::HashSet<&str> = grown
                .iter()
                .copied()
                .filter(|name| typed.contains(name))
                .collect();
            let mut again: Vec<&str> = Vec::new();
            let own_only = std::env::var_os("OXPROBE_GROW_ANY_EQUATION").is_none();
            for (index, (lhs, rhs)) in algebraic_eqs.iter().enumerate() {
                if own_only {
                    let Some(&var) = matched_var.get(index) else {
                        continue;
                    };
                    if !unknowns
                        .get(var)
                        .is_some_and(|name| from.contains(name.as_str()))
                    {
                        continue;
                    }
                    names_as_written(lhs, rhs, &mut named);
                    again.extend(named.iter().copied());
                    continue;
                }
                names_as_written(lhs, rhs, &mut named);
                if named.iter().any(|name| from.contains(name)) {
                    again.extend(named.iter().copied());
                }
            }
            wanted_names.extend(again);
        }
        // A state with no start is read through a chain of names
        // with no start either, up to four equations deep: an open
        // tank's mass waits on `fluidVolume`, which waits on `V`,
        // which a level says. One equation of reach left the mass
        // at no value at all. The chain is off unless
        // `OXIDELICA_SILENT_CHAIN` asks for it: the reach it buys
        // also lets pipes into an initial residual that costs
        // minutes and is refused all the same.
        //
        // A narrower reach is on by default: the same chain, but
        // only through equations of plain arithmetic, with no call
        // in them. A swept volume's mass waits on `fluidVolume`,
        // `V`, the flange's position and the mass's own `s` - four
        // links of sums and products, none of which asks a medium
        // anything - and without them the mass began at zero and
        // the gas's temperature was walked to infinity from
        // `d = p / (R_s T)` (`TestSweptVolume`, docs/ANALYSIS.md,
        // shift 597). A link through a call is where the pipes'
        // dear residual came from, so it stays behind the switch.
        // `OXIDELICA_NO_ARITHMETIC_CHAIN=1` keeps the old reach.
        let whole_chain = crate::silent_chain_enabled();
        if whole_chain || crate::arithmetic_chain_enabled() {
            let silent: std::collections::HashSet<&str> = model
                .components
                .iter()
                .filter(|c| c.start.is_none() && c.variability == Variability::Continuous)
                .map(|c| c.name.as_str())
                .collect();
            let mut frontier: std::collections::HashSet<&str> = states
                .iter()
                .map(String::as_str)
                .filter(|state| silent.contains(state) && resumed(state).is_none())
                .collect();
            let mut seen: std::collections::HashSet<&str> = frontier.clone();
            for _ in 0..4 {
                if frontier.is_empty() {
                    break;
                }
                let mut next: std::collections::HashSet<&str> = std::collections::HashSet::new();
                for (lhs, rhs) in algebraic_eqs {
                    names_as_written(lhs, rhs, &mut named);
                    if !named.iter().any(|name| frontier.contains(name)) {
                        continue;
                    }
                    if !whole_chain && (calls_anything(lhs) || calls_anything(rhs)) {
                        continue;
                    }
                    for name in named.iter().copied() {
                        if silent.contains(name) && seen.insert(name) {
                            next.insert(name);
                        }
                    }
                }
                wanted_names.extend(next.iter().copied());
                frontier = next;
            }
        }
    }
    wanted_names
}

/// Fold the names that do not move into the parameters.
///
/// A continuous
/// variable an equation holds equal to literals and parameters is a
/// number for the whole run, and is folded into the parameters
/// before the matching ever sees it. Every equation left with no
/// unknown in it is then an identity and goes too - after checking
/// that it holds, since one that does not is a model that cannot
/// run and is refused by name rather than dropped.
fn fold_what_is_still(
    equations: Vec<EquationItem>,
    continuous: &mut Vec<&str>,
    model: &Model,
    params: &mut HashMap<String, f64>,
    programs: &HashMap<String, ClassDef>,
) -> Result<Vec<EquationItem>, SimError> {
    let mut folded: HashMap<String, f64> = HashMap::new();
    loop {
        let before = folded.len();
        for item in &equations {
            for (side, other) in [(&item.lhs, &item.rhs), (&item.rhs, &item.lhs)] {
                let Expr::Ref(name) = side else { continue };
                if !continuous.contains(&name.as_str())
                    || folded.contains_key(name)
                    || other.contains_der()
                    || names_time(other)
                {
                    continue;
                }
                let mut refs = Vec::new();
                other.collect_refs(&mut refs);
                if !all_are_parameters(&refs, params) {
                    continue;
                }
                let context = at_the_start(params, programs);
                if let Ok(value) = eval(other, &context) {
                    if value.is_finite() {
                        folded.insert(name.clone(), value);
                        params.insert(name.clone(), value);
                    }
                }
            }
        }
        if folded.len() == before {
            break;
        }
    }
    // Narrowed under `OXIDELICA_STILL_FOLD_NARROW`: only the still
    // names connected, through equations among still names, to one
    // that is written under `der`. The rest stay unknowns as before.
    // Third narrowing, `OXIDELICA_STILL_FOLD_MODED`: a name any
    // branch of an undecided `if` equation writes is still only for
    // the present mode, and the next mode's compilation would keep
    // it as an unknown - a table that changes columns mid-run.
    if !folded.is_empty() {
        let mut moded: Vec<&str> = Vec::new();
        for conditional in &model.conditional {
            for branch in &conditional.branches {
                for equation in branch {
                    equation.lhs.collect_refs(&mut moded);
                    equation.rhs.collect_refs(&mut moded);
                }
            }
        }
        let moded: std::collections::HashSet<String> =
            moded.into_iter().map(str::to_string).collect();
        // Whatever was folded on the strength of a moded name goes
        // too: refold from scratch without them, and without taking
        // a moded name for grounds either.
        folded = what_still_folds_without(&folded, &moded, &moded, &equations, params);
    }
    // Fifth, `OXIDELICA_STILL_FOLD_FRAME`: the frame read from the
    // structure rather than from the spelling of its names. A node
    // of the overconstrained graph is a record the connections
    // treat as one - `world.frame_b.R` - and the connector holding
    // it is the frame. Its members are the continuous, non-flow
    // components under that connector. A frame every member of
    // which folded is still as a whole, and is kept whole before
    // `NARROW` can cut it; a frame only partly folded is unfolded.
    let frame_switch = true;
    let mut whole_frames: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut frame_members: HashMap<String, Vec<String>> = HashMap::new();
    if frame_switch && !folded.is_empty() {
        let mut frames: std::collections::HashSet<String> = std::collections::HashSet::new();
        for clause in &model.connection_graph {
            let nodes = match clause {
                oxidelica_parser::ast::GraphClause::Root(n)
                | oxidelica_parser::ast::GraphClause::PotentialRoot(n, _) => vec![n],
                oxidelica_parser::ast::GraphClause::Branch(a, b) => vec![a, b],
            };
            for node in nodes {
                if let Some((frame, _)) = node.rsplit_once('.') {
                    frames.insert(frame.to_string());
                }
            }
        }
        for component in &model.components {
            if component.flow || component.variability != Variability::Continuous {
                continue;
            }
            // The innermost frame holding it: a frame inside a
            // frame is not a thing a connector can be, but a name
            // may still have several dotted prefixes.
            let mut at = component.name.as_str();
            while let Some((head, _)) = at.rsplit_once('.') {
                if frames.contains(head) {
                    frame_members
                        .entry(head.to_string())
                        .or_default()
                        .push(component.name.clone());
                    break;
                }
                at = head;
            }
        }
        for (frame, members) in &frame_members {
            if members.iter().all(|m| folded.contains_key(m)) {
                whole_frames.insert(frame.clone());
            }
        }
        if std::env::var_os("OXPROBE_FOLD_LIST").is_some() {
            let mut names: Vec<_> = whole_frames.iter().collect();
            names.sort();
            eprintln!(
                "frame: {} frames, {} whole: {:?}",
                frame_members.len(),
                whole_frames.len(),
                names
            );
        }
    }
    let in_a_whole_frame = |name: &str| {
        let mut at = name;
        while let Some((head, _)) = at.rsplit_once('.') {
            if whole_frames.contains(head) {
                return true;
            }
            at = head;
        }
        false
    };
    if !folded.is_empty() {
        let mut reached: std::collections::HashSet<String> = std::collections::HashSet::new();
        let pin = crate::walk::switch_set("OXIDELICA_STILL_FOLD_FRAME_PIN");
        for name in folded.keys() {
            if pin && in_a_whole_frame(name) {
                reached.insert(name.clone());
            }
        }
        for item in &equations {
            for side in [&item.lhs, &item.rhs] {
                side.for_each(&mut |e| {
                    if let Some(v) = e.as_der_of() {
                        if folded.contains_key(v) {
                            reached.insert(v.to_string());
                        }
                    }
                });
            }
        }
        loop {
            let before = reached.len();
            for item in &equations {
                let mut refs = Vec::new();
                item.lhs.collect_refs(&mut refs);
                item.rhs.collect_refs(&mut refs);
                let still: Vec<&str> = refs
                    .into_iter()
                    .filter(|r| folded.contains_key(*r))
                    .collect();
                if still.iter().any(|r| reached.contains(*r)) {
                    for r in still {
                        reached.insert(r.to_string());
                    }
                }
            }
            if reached.len() == before {
                break;
            }
        }
        for name in folded.keys() {
            if !reached.contains(name) {
                params.remove(name);
            }
        }
        folded.retain(|name, _| reached.contains(name));
    }
    // Fourth, `OXIDELICA_STILL_FOLD_WHOLE`: a frame is folded whole
    // or not at all. Its position, orientation and angular velocity
    // are one fact about where the frame is; folding the diagonal of
    // `R.T` and leaving the rest an unknown hands index reduction
    // half a frame.
    if crate::walk::switch_set("OXIDELICA_STILL_FOLD_WHOLE") && !folded.is_empty() {
        fn frame_of(name: &str) -> Option<&str> {
            [".r_0[", ".R.T[", ".R.w["]
                .iter()
                .find_map(|cut| name.rfind(cut).map(|at| &name[..at]))
        }
        let mut members: HashMap<String, usize> = HashMap::new();
        for name in folded.keys() {
            if let Some(frame) = frame_of(name) {
                *members.entry(frame.to_string()).or_default() += 1;
            }
        }
        let drop: std::collections::HashSet<String> = folded
            .keys()
            .filter(|name| frame_of(name).is_some_and(|f| members[f] < 15))
            .cloned()
            .collect();
        if std::env::var_os("OXPROBE_FOLD_LIST").is_some() {
            eprintln!("whole: {} of {} dropped", drop.len(), folded.len());
        }
        // Refold without them, so that nothing stays folded on the
        // strength of a dropped name.
        folded = what_still_folds_without(
            &folded,
            &drop,
            &std::collections::HashSet::new(),
            &equations,
            params,
        );
    }
    if frame_switch && !folded.is_empty() {
        let drop: std::collections::HashSet<String> = frame_members
            .iter()
            // Whole when it is judged, not when it was first seen:
            // `NARROW` may have cut a frame that folded whole.
            .filter(|(_, members)| !members.iter().all(|m| folded.contains_key(m)))
            .flat_map(|(_, members)| members.iter())
            .filter(|m| folded.contains_key(*m))
            .cloned()
            .collect();
        if std::env::var_os("OXPROBE_FOLD_LIST").is_some() {
            eprintln!("frame: {} of {} dropped", drop.len(), folded.len());
        }
        folded = what_still_folds_without(
            &folded,
            &drop,
            &std::collections::HashSet::new(),
            &equations,
            params,
        );
    }
    if std::env::var_os("OXPROBE_FOLD_LIST").is_some() {
        let mut names: Vec<_> = folded.iter().collect();
        names.sort_by(|a, b| a.0.cmp(b.0));
        for (name, value) in names {
            eprintln!("folded {name} = {value}");
        }
    }
    if folded.is_empty() {
        Ok(equations)
    } else {
        continuous.retain(|c| !folded.contains_key(*c));
        fn zero_der(expr: &Expr, folded: &HashMap<String, f64>) -> Expr {
            if let Some(v) = expr.as_der_of() {
                if folded.contains_key(v) {
                    return Expr::Number(0.0);
                }
            }
            expr.map_children(&mut |child| zero_der(child, folded))
        }
        let mut kept = Vec::with_capacity(equations.len());
        for item in equations {
            // What the equation said before the fold, and which of
            // its names the fold made numbers of: a refusal of
            // `0 = 1` alone does not say which variable the model
            // gave two equations to.
            let written = format!("{} = {}", item.lhs.describe(), item.rhs.describe());
            let mut read = Vec::new();
            item.lhs.collect_refs(&mut read);
            item.rhs.collect_refs(&mut read);
            let mut held: Vec<String> = read
                .iter()
                .filter(|r| folded.contains_key(**r))
                .map(|r| r.to_string())
                .collect();
            held.sort();
            held.dedup();
            let item = EquationItem {
                lhs: zero_der(&item.lhs, &folded),
                rhs: zero_der(&item.rhs, &folded),
                origin: item.origin,
            };
            let mut refs = Vec::new();
            item.lhs.collect_refs(&mut refs);
            item.rhs.collect_refs(&mut refs);
            let open = item.lhs.contains_der()
                || item.rhs.contains_der()
                || names_time(&item.lhs)
                || names_time(&item.rhs)
                || !all_are_parameters(&refs, params);
            if open {
                kept.push(item);
                continue;
            }
            let context = at_the_start(params, programs);
            let (l, r) = (eval(&item.lhs, &context), eval(&item.rhs, &context));
            match (l, r) {
                (Ok(l), Ok(r)) if (l - r).abs() <= 1e-9 * (1.0 + l.abs().max(r.abs())) => {}
                _ => {
                    let by = if held.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "; {} held fixed by another equation, so the model is unbalanced",
                            held.join(", ")
                        )
                    };
                    return err(format!(
                        "the equation {written} becomes {} = {} with every name a number, and does not hold{by}",
                        item.lhs.describe(),
                        item.rhs.describe()
                    ));
                }
            }
        }
        Ok(kept)
    }
}

/// Read until nothing more can be read, and not past a few
/// rounds. One equation's answer is what makes the next one
/// readable: a temperature gives an enthalpy, the enthalpy and
/// a mass give a total, and a single pass gets whichever of
/// the three comes first and leaves the rest at zero. Each
/// round costs a walk over every equation, so the rounds are
/// capped: the chains this is for are three or four links, and
/// a model with a chain as deep pays the walk once per link.
/// Twice over: first with the starts written on types left out,
/// so that the model's own starts speak for whatever they
/// determine; then with the type starts nothing read put back,
/// so that a start the equations cannot determine is still the
/// start it always was. A resistor's `T_heatPort` has only its
/// type's 288.15 to go on, and the resistance read from it is
/// what keeps `v = R_actual * i` from being blind to `i`.
/// Twice where a definition disagreed with its declaration. The
/// first pass reads with the declared start standing, because
/// the reading of a medium's other starts leans on it; but what
/// it read before the definition could be asked was read with
/// the wrong phase - the pipe's masses in round 0, its phase in
/// round 1. So when a definition said something else, the
/// reading starts over from the declarations with the
/// definitions' word in place of the starts they overruled.
/// A model whose definitions all agree pays nothing.
#[expect(clippy::too_many_arguments)]
fn read_what_the_equations_say<'a>(
    model: &Model,
    ctx: &EvalCtx<'_>,
    programs: &HashMap<String, ClassDef>,
    algebraic_eqs: &'a [(Expr, Expr)],
    defined_discretes: &[(&'a str, &Expr)],
    wanted_names: &std::collections::HashSet<&str>,
    taken_as_stated: &dyn Fn(&oxidelica_parser::Component) -> bool,
    read_starts: &mut HashMap<&'a str, f64>,
    read_discretes: &mut HashMap<&'a str, f64>,
    stated: &mut HashMap<String, f64>,
) {
    let mut named: Vec<&str> = Vec::new();
    let stated_before = match defined_discretes.is_empty() {
        true => HashMap::new(),
        false => stated.clone(),
    };
    for pass in 0..2 {
        let mut round = 0;
        while round < 8 {
            let discretes_before = read_discretes.len();
            for (name, definition) in defined_discretes {
                if read_discretes.contains_key(name) {
                    continue;
                }
                // A relation that stands exactly on its knee does not
                // say which side the variable is on: an ideal diode's
                // `off = s < 0` with `s` starting at zero reads false,
                // and the declaration's `off(start = true)` is the very
                // thing written to break that tie. Read from there, the
                // two rectifier bridges began conducting and stopped
                // running. So the declared start stands where the
                // definition is undecided.
                let mut relations = Vec::new();
                collect_relations(definition, &mut relations);
                let on_a_knee = relations.iter().any(|relation| {
                    let at = eval(relation, &at_the_start(stated, programs));
                    matches!(at, Ok(value) if value == 0.0)
                });
                if on_a_knee {
                    continue;
                }
                let value = eval(definition, &at_the_start(stated, programs));
                if let Ok(value) = value {
                    if value.is_finite() {
                        read_discretes.insert(name, value);
                        stated.insert(name.to_string(), value);
                    }
                }
            }
            if round == 4 {
                for component in &model.components {
                    if taken_as_stated(component) || stated.contains_key(&component.name) {
                        continue;
                    }
                    if let Some(Ok(value)) = component.start.as_ref().map(|expr| eval(expr, ctx)) {
                        stated.insert(component.name.clone(), value);
                    }
                }
            }
            let learned_before = read_starts.len();
            for (lhs, rhs) in algebraic_eqs {
                names_as_written(lhs, rhs, &mut named);
                let mut wanted: Option<&str> = None;
                let mut alone = true;
                for other in &named {
                    if stated.contains_key(*other) {
                        continue;
                    }
                    match wanted {
                        Some(first) if first == *other => {}
                        Some(_) => {
                            alone = false;
                            break;
                        }
                        None => wanted = Some(other),
                    }
                }
                let (true, Some(name)) = (alone, wanted) else {
                    continue;
                };
                // Whether the name is one whose start is *used* is a
                // separate question from whether reading it is worth
                // the pass: a temperature nothing iterates on is what
                // makes the enthalpy readable, and the enthalpy is
                // what makes the total readable. So the question
                // asked is the wider one - is this name within reach
                // of something that wants a start - and the answer is
                // a lookup in a set worked out once above, which is
                // what keeps the solving off every name in the model.
                if !wanted_names.contains(name) || read_starts.contains_key(name) {
                    continue;
                }
                // An equation that already stands the name alone on
                // one side needs no slope taken: `d = waterBaseProp_pT
                // (p, T, 0)[9]` says what `d` is outright, and the
                // other side, which mentions nothing unvalued, is a
                // number. Asked through the linear solver it is
                // refused, because taking a slope means
                // differentiating a medium call nothing has a rule
                // for - and the refusal is about the function rather
                // than about the unknown, which stands by itself and
                // linearly by inspection.
                //
                // This is the shape the water tank is built out of:
                // a mass `m = V*d` on a density read from a table, so
                // the mass began at zero, and a start of zero for a
                // mass asks the tables for a density no water has.
                let isolated = |side: &Expr, other: &Expr| -> Option<Expr> {
                    if std::env::var_os("OXIDELICA_NO_READ_ISOLATED").is_some() {
                        return None;
                    }
                    let Expr::Ref(alone) = side else { return None };
                    if alone != name {
                        return None;
                    }
                    let mut over = Vec::new();
                    other.collect_refs(&mut over);
                    if over.contains(&name) {
                        return None;
                    }
                    Some(other.clone())
                };
                let solved = match crate::symbolic::solve_linear_known(lhs, rhs, name, stated) {
                    Some(solved) => solved,
                    None => match isolated(lhs, rhs).or_else(|| isolated(rhs, lhs)) {
                        Some(alone) => alone,
                        None => continue,
                    },
                };
                let value = eval(&solved, &at_the_start(stated, programs));
                if let Ok(value) = value {
                    if value.is_finite() {
                        if let Some(f) = std::env::var_os("OXPROBE_READ_START") {
                            if f.to_string_lossy().split(',').any(|f| name.contains(f)) {
                                eprintln!(
                                    "read-start-probe: pass {pass} round {round} {name} = {value} from {} = {}",
                                    lhs.describe(),
                                    rhs.describe()
                                );
                            }
                        }
                        read_starts.insert(name, value);
                        stated.insert(name.to_string(), value);
                    }
                }
            }
            if read_starts.len() == learned_before && read_discretes.len() == discretes_before {
                // A first half that has learned all it can goes on to
                // the second rather than spending its rounds idle.
                match round < 4 {
                    true => round = 4,
                    false => break,
                }
                continue;
            }
            round += 1;
        }
        let overruled = read_discretes
            .iter()
            .any(|(name, value)| stated_before.get(*name).is_some_and(|start| start != value));
        if pass > 0 || !overruled {
            break;
        }
        read_starts.clear();
        *stated = stated_before.clone();
        for (name, value) in &*read_discretes {
            stated.insert(name.to_string(), *value);
        }
    }
}

/// A probe, `OXIDELICA_DER_ALIAS_REP`: where `a = b` stands bare between
/// two continuous names and only one of a class of such names has its
/// derivative stated by an equation of its own, `der` of any other member
/// is written as `der` of that one. A power balance writing
/// `der(frame_b.r_0)` of a frame bolted to a body otherwise makes the
/// frame's position a second state of the body's own position.
fn replace_der_of_an_alias(equations: Vec<EquationItem>, continuous: &[&str]) -> Vec<EquationItem> {
    let mut parent: HashMap<String, String> = HashMap::new();
    fn root(parent: &HashMap<String, String>, x: &str) -> String {
        let mut at = x.to_string();
        while let Some(up) = parent.get(&at) {
            at = up.clone();
        }
        at
    }
    for item in &equations {
        if let (Expr::Ref(a), Expr::Ref(b)) = (&item.lhs, &item.rhs) {
            if continuous.contains(&a.as_str()) && continuous.contains(&b.as_str()) {
                let (ra, rb) = (root(&parent, a), root(&parent, b));
                if ra != rb {
                    parent.insert(ra, rb);
                }
            }
        }
    }
    let stated: Vec<&str> = equations
        .iter()
        .filter_map(|item| {
            item.lhs
                .as_der_of()
                .filter(|_| !item.rhs.contains_der())
                .or_else(|| item.rhs.as_der_of().filter(|_| !item.lhs.contains_der()))
        })
        .collect();
    let mut stated_of: HashMap<String, Vec<String>> = HashMap::new();
    for s in &stated {
        if parent.contains_key(*s) || parent.values().any(|v| v == s) {
            let r = root(&parent, s);
            let list = stated_of.entry(r).or_default();
            if !list.iter().any(|x| x == s) {
                list.push(s.to_string());
            }
        }
    }
    let rep: HashMap<String, String> = stated_of
        .into_iter()
        .map(|(r, mut list)| {
            list.sort();
            (r, list.remove(0))
        })
        .collect();
    if rep.is_empty() {
        equations
    } else {
        fn swap(
            expr: &Expr,
            parent: &HashMap<String, String>,
            rep: &HashMap<String, String>,
        ) -> Expr {
            if let Some(v) = expr.as_der_of() {
                if let Some(to) = rep.get(&root(parent, v)) {
                    return Expr::Call("der".into(), vec![Expr::Ref(to.clone())]);
                }
            }
            expr.map_children(&mut |child| swap(child, parent, rep))
        }
        equations
            .iter()
            .map(|item| {
                // The equation stating the representative keeps
                // its own `der`.
                if item.lhs.as_der_of().is_some() || item.rhs.as_der_of().is_some() {
                    return item.clone();
                }
                EquationItem {
                    lhs: swap(&item.lhs, &parent, &rep),
                    rhs: swap(&item.rhs, &parent, &rep),
                    origin: item.origin.clone(),
                }
            })
            .collect::<Vec<_>>()
    }
}

/// An equality between two names of the overconstrained graph's
/// nodes is folded before index reduction. The graph says which
/// records are its nodes - a `branch`, a `root` or a potential one
/// names them - and an equality of the same field between a node
/// and another record makes that record a node as well, which is
/// how a connection extends the graph. Left standing, every alias
/// of one reference angle is a candidate state of its own: a
/// current sensor in series with a quasi-static machine spent five
/// reductions on its plugs' angles, and the rotor's angles were
/// left with no rows (`SMR_CurrentSource`). Folded, the angle is one
/// name. `OXIDELICA_NO_GRAPH_ALIAS_FOLD` leaves them standing.
fn fold_aliases_of_the_graph(
    equations: Vec<EquationItem>,
    continuous: &mut Vec<&str>,
    model: &Model,
    graph_alias_map: &mut HashMap<String, Expr>,
) -> Vec<EquationItem> {
    let mut parent: HashMap<String, String> = HashMap::new();
    fn root(parent: &HashMap<String, String>, x: &str) -> String {
        let mut at = x.to_string();
        while let Some(up) = parent.get(&at) {
            at = up.clone();
        }
        at
    }
    let mut graph_nodes: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for clause in &model.connection_graph {
        match clause {
            oxidelica_parser::ast::GraphClause::Root(n)
            | oxidelica_parser::ast::GraphClause::PotentialRoot(n, _) => {
                graph_nodes.insert(n);
            }
            oxidelica_parser::ast::GraphClause::Branch(a, b) => {
                graph_nodes.insert(a);
                graph_nodes.insert(b);
            }
        }
    }
    let mut graph_nodes: std::collections::HashSet<String> =
        graph_nodes.into_iter().map(str::to_string).collect();
    loop {
        let before = graph_nodes.len();
        for item in &equations {
            if let (Expr::Ref(a), Expr::Ref(b)) = (&item.lhs, &item.rhs) {
                if let (Some((pa, fa)), Some((pb, fb))) = (a.rsplit_once('.'), b.rsplit_once('.')) {
                    if fa == fb {
                        if graph_nodes.contains(pa) {
                            graph_nodes.insert(pb.to_string());
                        }
                        if graph_nodes.contains(pb) {
                            graph_nodes.insert(pa.to_string());
                        }
                    }
                }
            }
        }
        if graph_nodes.len() == before {
            break;
        }
    }
    if std::env::var_os("OXIDELICA_GRAPH_FOLD_ANY_RECORD").is_none() {
        let mut fields: HashMap<&str, usize> = HashMap::new();
        for name in continuous.iter() {
            if let Some((record, _)) = name.rsplit_once('.') {
                *fields.entry(record).or_default() += 1;
            }
        }
        graph_nodes.retain(|node| fields.get(node.as_str()) == Some(&1));
    }
    let in_graph = |n: &str| {
        n.rsplit_once('.')
            .is_some_and(|(r, _)| graph_nodes.contains(r))
    };
    let mut kept = Vec::new();
    for item in equations {
        if let (Expr::Ref(a), Expr::Ref(b)) = (&item.lhs, &item.rhs) {
            if in_graph(a)
                && in_graph(b)
                && continuous.contains(&a.as_str())
                && continuous.contains(&b.as_str())
            {
                let (ra, rb) = (root(&parent, a), root(&parent, b));
                if ra != rb {
                    parent.insert(ra, rb);
                }
                continue;
            }
        }
        kept.push(item);
    }
    let map: HashMap<String, Expr> = parent
        .keys()
        .map(|k| (k.clone(), Expr::Ref(root(&parent, k))))
        .collect();
    fn sub(e: &Expr, map: &HashMap<String, Expr>) -> Expr {
        if let Expr::Ref(n) = e {
            if let Some(to) = map.get(n) {
                return to.clone();
            }
        }
        e.map_children(&mut |c| sub(c, map))
    }
    continuous.retain(|c| !map.contains_key(*c));
    let folded = kept
        .into_iter()
        .map(|item| EquationItem {
            lhs: sub(&item.lhs, &map),
            rhs: sub(&item.rhs, &map),
            origin: item.origin.clone(),
        })
        .collect();
    *graph_alias_map = map;
    folded
}

/// A coefficient a parameter set to exactly zero: `L * der(i) = v`
/// with `L = 0` is the library saying the branch is shorted, and
/// dividing by it would hand the solver an infinity instead. The
/// term goes to zero, which leaves the algebraic relation `0 = v`
/// the model meant.
fn quench_zero_coefficients(
    equations: Vec<EquationItem>,
    model: &Model,
    params: &HashMap<String, f64>,
) -> Vec<EquationItem> {
    // Which parameters are elements of an array, as the flattener
    // recorded when it expanded them - not as their names read.
    let elements: std::collections::HashSet<&str> = model
        .components
        .iter()
        .filter(|c| c.element_of_an_array && !spare_no_elements())
        .map(|c| c.name.as_str())
        .collect();
    let quenched = equations
        .iter()
        .map(|item| EquationItem {
            lhs: quench_zero_der(&item.lhs, params, &elements),
            rhs: quench_zero_der(&item.rhs, params, &elements),
            origin: item.origin.clone(),
        })
        .collect::<Vec<_>>();
    // A zero can also arrive through a variable: a transistor's
    // `cbc` is defined from its transit time and its junction
    // capacitance, both zero on the NOR gates' card, and the
    // equations that scale `der(vbc)` by it name `cbc` and not the
    // parameters. Quenched, the relation is the algebraic one the
    // card meant, `0 = rhs`, and not a derivative of zero.
    let zeros = if quench_zero_variables() {
        zero_variables(&quenched, params)
    } else {
        Default::default()
    };
    if zeros.is_empty() {
        quenched
    } else {
        quenched
            .iter()
            .map(|item| {
                let any = quench_zero_variable_terms();
                EquationItem {
                    lhs: quench_zero_var(&item.lhs, &zeros, any),
                    rhs: quench_zero_var(&item.rhs, &zeros, any),
                    origin: item.origin.clone(),
                }
            })
            .collect::<Vec<_>>()
    }
}

/// Compile a model, either from its declared start (`resume` absent) or
/// as a continuation from mid-run.
///
/// A continuation matters for one reason: the choice of which states to
/// demote during index reduction is a numerical pivot at a point, and a
/// choice that was right at the start can become singular later - a
/// pendulum in Cartesian coordinates crossing the horizontal. Compiling
/// again at the current point re-makes the choice with the sensitivities
/// of *now*, and everything downstream (matching, tearing, slots) simply
/// follows.
/// Compile the model as it stands at one point of a run.
///
/// The stages, in the order they happen, which is the order the
/// numbered comments below follow:
///
/// 0. `spatialDistribution` becomes ordinary equations, so that
///    everything after this sees equations and nothing else.
/// 1. Parameters and constants are worked out, in whatever order they
///    depend on one another, and the discrete layer with them: what
///    changes only at an event, and what each of those starts at. The
///    mode is settled with them: an `if` equation the compiler could
///    not decide contributes whichever branch holds here, and the run
///    is told what to watch so it can ask for a fresh compilation.
/// 2. The equations are split into those giving a state its derivative
///    and those that are algebraic.
/// 3. What is left to solve for is counted, and every name in the
///    model is checked to be something the run can reach.
/// 4. Structural analysis: equations are matched to unknowns, and
///    where the match fails the index is reduced by differentiating
///    the constraint that could not be matched.
/// 5. The order to evaluate in: what can be solved on its own is
///    solved on its own, and what cannot is torn into blocks.
/// 6. What the run needs beside the equations: event indicators, the
///    Jacobian's shape, the slots `pre` reads, the function bodies
///    nothing could inline, and where every value lives in one array.
///
/// Each of these is being given a name of its own, one at a time.
pub(crate) fn compile_at(
    model: &Model,
    resume: Option<ResumePoint>,
    state_swap: bool,
) -> Result<CompiledModel, SimError> {
    // 0. `spatialDistribution` becomes two ordinary equations: the two
    // ends of the profile, each of them either what is entering there
    // or what the profile has carried to it. Everything after this
    // point sees equations and nothing else.
    let carried;
    let model = if model.transports.is_empty() {
        model
    } else {
        carried = with_transport_equations(model);
        &carried
    };
    // 0b. A walked body that promises a derivative has it written out
    // as a body of its own, before anything differentiates: index
    // reduction reaches a call to it as a call to the derived body.
    let derived;
    let model = match crate::derived::with_derivative_bodies(model) {
        Some(with) => {
            derived = with;
            &derived
        }
        None => model,
    };

    // 1. Parameters and constants, in whatever order they depend on
    // each other.
    // The bodies nothing could inline travel with the model, and the
    // work before the run begins meets them as often as the run does:
    // a parameter written as a call to one, a start value, a branch of
    // an `if` nobody could decide. They are put in view once here and
    // handed on, rather than each of those places deciding on its own
    // that a call it cannot answer is a call nobody can.
    let programs: HashMap<String, ClassDef> = model
        .functions
        .iter()
        .map(|class| (class.name.clone(), class.clone()))
        .collect();
    let (mut params, settled_parameters, parameter_definitions, unsettled_parameters) =
        evaluate_parameters(model, &programs)?;
    // A variable's `fixed` written as a parameter - `MagRel(fixed =
    // MagRelFixed[1])` - was carried through flattening as an
    // expression and then read by nothing: every reader below asks
    // `fixed == Some(true)`, so the flag the model wrote fell silently
    // to `false`. It is settled here, where the parameters it names
    // have values, and a flag that does not settle is refused by name
    // rather than read as either truth.
    let settled_flags;
    let model = if std::env::var_os("OXIDELICA_NO_FIXED_EXPR").is_none()
        && model.components.iter().any(|c| {
            c.variability != Variability::Parameter && c.fixed.is_none() && c.fixed_expr.is_some()
        }) {
        let mut copy = model.clone();
        for c in copy.components.iter_mut() {
            if c.variability == Variability::Parameter || c.fixed.is_some() {
                continue;
            }
            let Some(flag) = c.fixed_expr.as_ref() else {
                continue;
            };
            let context = at_the_start(&params, &programs);
            match eval(flag, &context) {
                Ok(value) => c.fixed = Some(value != 0.0),
                Err(_) => {
                    return err(format!(
                        "`{}` says `fixed = {}`, and that is not something the parameters settle",
                        c.name,
                        flag.describe()
                    ))
                }
            }
        }
        settled_flags = copy;
        &settled_flags
    } else {
        model
    };
    // A parameter the initialisation solved for is a parameter from
    // then on, and a compilation made again in the middle of the run
    // does not solve the initialisation again: it would stand at the
    // start it was declared with, which is where Newton began and not
    // where it ended. The point the run resumes from carries the value
    // that was solved, so it is taken from there. Without this a
    // lightning source whose `if` switches on at `startTime` ran its
    // whole pulse on `eta = 1`, `tau1 = T1`, `tau2 = T2` and peaked at
    // 0.922 of its amplitude. `OXIDELICA_NO_RESUMED_UNSETTLED` takes
    // the start again, so that one binary gives both numbers.
    if let Some(point) = &resume {
        if std::env::var_os("OXIDELICA_NO_RESUMED_UNSETTLED").is_none() {
            for name in &unsettled_parameters {
                if let Some(value) = point.values.get(name) {
                    params.insert(name.clone(), *value);
                }
            }
        }
    }

    // A parameter bound to one the initialisation finds was given a
    // number above from that one's start, and the initialisation then
    // moves the start while the copy stays where it was folded. So
    // such a parameter is written out as its binding wherever the
    // equations read it, and reads the found one by name.
    // `OXIDELICA_NO_FOUND_DEPENDENTS` keeps the folded copy.
    let found_dependents;
    let model = match dependents_of_found(model, &unsettled_parameters) {
        Some(rewritten) if std::env::var_os("OXIDELICA_NO_FOUND_DEPENDENTS").is_none() => {
            found_dependents = rewritten;
            &found_dependents
        }
        _ => model,
    };

    let distributed;
    let model = if der_linear_open() {
        let mut out = model.clone();
        let fix = |e: &Expr| distribute_der(e, &params);
        for equation in &mut out.equations {
            equation.lhs = fix(&equation.lhs);
            equation.rhs = fix(&equation.rhs);
        }
        for conditional in &mut out.conditional {
            for branch in &mut conditional.branches {
                for equation in branch {
                    equation.lhs = fix(&equation.lhs);
                    equation.rhs = fix(&equation.rhs);
                }
            }
        }
        distributed = out;
        &distributed
    } else {
        model
    };

    // A variable the model prefers as a state and whose derivative
    // nothing names is no candidate at all. Naming `der(x)` in an
    // equation of its own makes it one, and the reduction then decides
    // between it and what the balances name: a volume of water then
    // keeps (p, h) and demotes (m, U). Asked for by the caller, never
    // by default: see `compile_with_state_swap`. A continuation compiles
    // the already swapped model, where every such name is now named.
    let swapped;
    let model = if state_swap {
        let context = at_the_start(&params, &programs);
        let mut named: std::collections::HashSet<String> = Default::default();
        for equation in &model.equations {
            for side in [&equation.lhs, &equation.rhs] {
                side.for_each(&mut |inner| {
                    if let Expr::Call(name, args) = inner {
                        if name == "der" {
                            if let Some(Expr::Ref(arg)) = args.first() {
                                named.insert(arg.clone());
                            }
                        }
                    }
                });
            }
        }
        let mut copy = model.clone();
        for c in &model.components {
            if c.variability != Variability::Continuous || named.contains(&c.name) {
                continue;
            }
            let Some(said) = c.state_select.as_ref() else {
                continue;
            };
            if !matches!(eval(said, &context), Ok(level) if level == 4.0) {
                continue;
            }
            if probing_victims() {
                eprintln!(
                    "state-swap: `{}` is preferred and named under no der",
                    c.name
                );
            }
            let mut minted = c.clone();
            minted.name = format!("{}$sw", c.name);
            minted.state_select = None;
            minted.start = None;
            minted.fixed = None;
            minted.fixed_expr = None;
            minted.binding = None;
            minted.min = None;
            minted.max = None;
            minted.nominal = None;
            minted.unit = None;
            copy.components.push(minted);
            copy.equations.push(EquationItem {
                lhs: Expr::Ref(format!("{}$sw", c.name)),
                rhs: Expr::Call("der".to_string(), vec![Expr::Ref(c.name.clone())]),
                origin: String::new(),
            });
        }
        swapped = copy;
        &swapped
    } else {
        model
    };

    // 1b. The discrete layer: what changes only at an event, and what
    // each of those starts at.
    let (
        discretes,
        discrete_start,
        started_discretes,
        discrete_equations,
        at_initial_event,
        pre_started,
    ) = discrete_layer(model, &params, &resume, &programs)?;

    // Where everything stands at the point being compiled for: the
    // pivot that chooses which states to demote reads it, and so does
    // the question of which branch of a run-time `if` holds here.
    let resumed = |name: &str| -> Option<f64> {
        resume
            .as_ref()
            .and_then(|point| point.values.get(name))
            .copied()
    };
    let start_env = values_at_this_point(
        model,
        &params,
        &discretes,
        &discrete_start,
        &resume,
        &programs,
    )?;

    // The event built-ins become references the evaluator can look up.
    // A Boolean or an Integer is discrete-valued by its type, whatever
    // assigns it, so `pre` reaches it as well as it reaches a `when`
    // target.
    let declared: Vec<String> = model.components.iter().map(|c| c.name.clone()).collect();
    let discrete_valued: Vec<String> = model
        .components
        .iter()
        .filter(|c| c.type_name == "Boolean" || c.type_name == "Integer")
        .map(|c| c.name.clone())
        .collect();
    let mut rewrite = EventRewrite {
        discretes: &discretes,
        discrete_valued: &discrete_valued,
        pre_wanted: Vec::new(),
        declared: &declared,
        inside_a_when: false,
        params: &params,
        samples: Vec::new(),
        clocks: Vec::new(),
        clocks_open: std::env::var_os("OXIDELICA_NO_TIME_CONDITION_EVENTS").is_none(),
        clock_after: resume.as_ref().map_or_else(
            || model.experiment.start_time.unwrap_or(0.0),
            |point| point.time,
        ),
        delays: Vec::new(),
    };
    // An `if` equation the compiler could not decide is settled here:
    // whichever branch holds at this point joins the model, and this
    // mode is then matched, torn and solved as its own set of
    // equations. The run watches the conditions and asks for a fresh
    // compilation when one of them flips.
    let mode_time = resume.as_ref().map_or(0.0, |point| point.time);
    let modes = settle_modes(model, &start_env, mode_time, resume.is_some())?;
    // The equations that define a discrete-valued name have gone to
    // the event iteration, and go with their variable rather than
    // standing among the continuous ones: one unknown and one
    // equation leave together, so the balance is what it was.
    // The definitions themselves, rewritten the same way as the rest:
    // they are what the event iteration asks each round, and what the
    // run watches for crossings.
    let discrete_defs: Vec<EquationItem> = discrete_equations
        .iter()
        .map(|at| {
            let equation = &model.equations[*at];
            Ok(EquationItem {
                lhs: rewrite.expr(&equation.lhs)?,
                rhs: rewrite.expr(&equation.rhs)?,
                origin: equation.origin.clone(),
            })
        })
        .collect::<Result<Vec<_>, SimError>>()?;
    let equations: Vec<EquationItem> = model
        .equations
        .iter()
        .enumerate()
        .filter(|(at, _)| !discrete_equations.contains(at) && !parameter_definitions.contains(at))
        .map(|(_, equation)| equation)
        .chain(
            model
                .conditional
                .iter()
                .zip(&modes)
                .flat_map(|(conditional, &taken)| &conditional.branches[taken]),
        )
        .map(|equation| {
            Ok(EquationItem {
                lhs: rewrite.expr(&equation.lhs)?,
                rhs: rewrite.expr(&equation.rhs)?,
                origin: String::new(),
            })
        })
        .collect::<Result<Vec<_>, SimError>>()?;
    // The conditions, rewritten the same way, so the run can tell when
    // the mode it was compiled for has been left behind.
    let mode_conditions: Vec<Vec<Expr>> = model
        .conditional
        .iter()
        .map(|conditional| {
            conditional
                .conditions
                .iter()
                .map(|condition| rewrite.expr(condition))
                .collect::<Result<Vec<_>, SimError>>()
        })
        .collect::<Result<Vec<_>, SimError>>()?;
    // The body of a `when` is evaluated at the instant of an event, so
    // the left limit of any variable it names is a value that exists.
    rewrite.inside_a_when = true;
    let mut when_clauses: Vec<WhenClause> = Vec::new();
    for clause in &model.when_clauses {
        let mut branches = Vec::new();
        for branch in &clause.branches {
            let mut actions = Vec::new();
            for action in &branch.actions {
                actions.push(match action {
                    WhenAction::Assign(target, value) => {
                        WhenAction::Assign(target.clone(), rewrite.expr(value)?)
                    }
                    WhenAction::Reinit(state, value) => {
                        WhenAction::Reinit(state.clone(), rewrite.expr(value)?)
                    }
                    WhenAction::Terminate(message) => WhenAction::Terminate(message.clone()),
                    // A check made when the event fires.
                    WhenAction::Assert(condition, message) => {
                        WhenAction::Assert(rewrite.expr(condition)?, message.clone())
                    }
                    // Flattening inlines the call and hands each
                    // target an assignment of its own, so no tuple
                    // reaches this far - nor a call on its own, whose
                    // checks flattening took and whose effect this
                    // compiler has no way to have.
                    WhenAction::TupleAssign(..)
                    | WhenAction::Loop(_)
                    | WhenAction::Choice(_)
                    | WhenAction::Call(..) => {
                        return err("a tuple, a loop, a choice or a call inside `when` should \
                                    have been taken apart while flattening"
                            .to_string())
                    }
                });
            }
            branches.push(WhenBranch {
                condition: rewrite.expr(&branch.condition)?,
                actions,
            });
        }
        when_clauses.push(WhenClause {
            branches,
            origin: clause.origin.clone(),
        });
    }
    if !at_initial_event.is_empty() {
        let mut actions = Vec::new();
        for (target, value) in &at_initial_event {
            actions.push(WhenAction::Assign(target.clone(), rewrite.expr(value)?));
        }
        when_clauses.push(WhenClause {
            branches: vec![WhenBranch {
                condition: rewrite.expr(&Expr::Call("initial".to_string(), Vec::new()))?,
                actions,
            }],
            origin: String::new(),
        });
    }
    rewrite.inside_a_when = false;
    // An initial equation that settled a `fixed = false` parameter has
    // done its work among the parameters, and counting it again here
    // would leave the initialisation with one equation more than it
    // has unknowns.
    let initial_equations: Vec<EquationItem> = model
        .initial_equations
        .iter()
        .enumerate()
        .filter(|(at, _)| !settled_parameters.contains(at) && !started_discretes.contains(at))
        .map(|(_, equation)| equation)
        .map(|equation| {
            Ok(EquationItem {
                lhs: rewrite.expr(&equation.lhs)?,
                rhs: rewrite.expr(&equation.rhs)?,
                origin: equation.origin.clone(),
            })
        })
        .collect::<Result<Vec<_>, SimError>>()?;
    let samples = rewrite.samples;
    let clocks = rewrite.clocks;
    let delayed = rewrite.delays;
    // The rewrite turned each relation on `time` into a clock of the
    // compiler's own, and the definitions index reduction weighs read
    // those clocks from now on. Every clock stands ahead of the point
    // compiled for by construction, so it holds what it holds before
    // its threshold - the value the run's table starts it at. Left out
    // of the environment the pivot reads, a source driven by a ramp
    // cannot be read at all, the joint weight of every candidate
    // through it is unknown, and the choice falls to the order of the
    // walk.
    let reduction_env = if clocks_at_reduction() {
        let mut env = start_env.clone();
        for (index, &(_, turns_true)) in clocks.iter().enumerate() {
            env.insert(format!("$clock{index}"), crate::code::truth(!turns_true));
        }
        env
    } else {
        start_env.clone()
    };
    let pre_wanted = rewrite.pre_wanted;

    // 2. Which equations give a state its derivative, and which are
    // algebraic.
    let continuous: Vec<&str> = model
        .components
        .iter()
        .filter(|c| c.variability == Variability::Continuous && !discretes.contains(&c.name))
        .map(|c| c.name.as_str())
        .collect();
    let equations = if quench_zero_derivatives() {
        quench_zero_coefficients(equations, model, &params)
    } else {
        equations
    };
    let mut continuous = continuous;
    // On unless `OXIDELICA_NO_STILL_FOLD` is set. The fold, its
    // narrowing, the moded guard and the frame read from the connection
    // graph are one configuration, the one measured as a pair (973/810
    // to 973/812, no victim, run 5.2% dearer). `WHOLE` and `FRAME_PIN`
    // inside it stay probes, off unless set.
    let equations = if !crate::walk::switch_set("OXIDELICA_NO_STILL_FOLD") {
        fold_what_is_still(equations, &mut continuous, model, &mut params, &programs)?
    } else {
        equations
    };
    let equations = if crate::walk::switch_set("OXIDELICA_DER_ALIAS_REP") {
        replace_der_of_an_alias(equations, &continuous)
    } else {
        equations
    };
    let mut graph_alias_map: HashMap<String, Expr> = HashMap::new();
    let equations = if !crate::walk::switch_set("OXIDELICA_NO_GRAPH_ALIAS_FOLD")
        && !model.connection_graph.is_empty()
    {
        fold_aliases_of_the_graph(equations, &mut continuous, model, &mut graph_alias_map)
    } else {
        equations
    };
    // What the initial equations say of a folded name, they say of the
    // name it was folded into.
    let initial_equations: Vec<EquationItem> = if graph_alias_map.is_empty() {
        initial_equations
    } else {
        fn sub(e: &Expr, map: &HashMap<String, Expr>) -> Expr {
            if let Expr::Ref(n) = e {
                if let Some(to) = map.get(n) {
                    return to.clone();
                }
            }
            e.map_children(&mut |c| sub(c, map))
        }
        initial_equations
            .iter()
            .map(|item| EquationItem {
                lhs: sub(&item.lhs, &graph_alias_map),
                rhs: sub(&item.rhs, &graph_alias_map),
                origin: item.origin.clone(),
            })
            .collect()
    };
    let (mut state_rhs, algebraic_eqs, implicit) = split_equations(&equations, &continuous)?;

    // 3. What is left to solve for, and whether every name in the
    // equations is one the model knows.
    let (states, unknowns) = unknowns_of(&continuous, &state_rhs, &implicit);
    check_references(&state_rhs, &algebraic_eqs, &continuous, &params, &discretes)?;
    if algebraic_eqs.len() != unknowns.len() {
        return err(unbalanced_because(&algebraic_eqs, &unknowns));
    }

    // 4. Structural analysis: match equations to unknowns. An equation
    // that cannot be matched is a DAE constraint, and index reduction
    // takes one step (Pantelides with dummy derivatives):
    //
    //   * differentiate the constraint symbolically and *add* the
    //     result as a new equation (the original stays, so it keeps
    //     holding exactly - no drift, no stabilization term);
    //   * demote one state appearing in the constraint to an algebraic
    //     unknown. Its former state equation becomes an ordinary
    //     equation and its derivative becomes a dummy unknown, which
    //     restores the equation/unknown balance.

    // 4b. Matching, and the index reduction it may call for.
    //
    // What each variable said about being a state, settled by the
    // parameters: `stateSelect = if enforceStates then
    // StateSelect.always else StateSelect.avoid` is the library's way.
    // A word the parameters cannot settle is no word, and is left as
    // the default rather than guessed at.
    STATE_SELECT.with(|table| {
        let mut table = table.borrow_mut();
        table.clear();
        let context = at_the_start(&params, &programs);
        for c in &model.components {
            let Some(said) = c.state_select.as_ref() else {
                continue;
            };
            match eval(said, &context) {
                Ok(level) if (1.0..=5.0).contains(&level) => {
                    table.insert(c.name.clone(), level);
                }
                other => {
                    if probing_victims() {
                        eprintln!(
                            "state-select: `{}` says `{}`, read as {other:?}",
                            c.name,
                            said.describe()
                        );
                    }
                }
            }
        }
        // A preferred position whose derivative is a preferred velocity
        // that is no state, `der(s_rel) = v_rel` with nothing stating
        // `der(v_rel)`, asks for a pair of states this compiler can keep
        // only half of: reduction demotes states, and the velocity was
        // never one. Kept for its preference, the position takes the
        // place of the state whose velocity could have been kept, and
        // the velocity level is left with nothing preferred - the last
        // default velocity goes and the preferred one is determined by
        // nothing at the start. So the preference is read for the pair
        // or not at all: such a position weighs as the default.
        if half_pairs_unread() {
            let halves: Vec<String> = table
                .iter()
                .filter(|(_, &level)| level == 4.0)
                .filter_map(|(position, _)| match state_rhs.get(position) {
                    Some(Expr::Ref(velocity))
                        if !state_rhs.contains_key(velocity)
                            && table.get(velocity).copied() == Some(4.0) =>
                    {
                        Some(position.clone())
                    }
                    _ => None,
                })
                .collect();
            for position in halves {
                if probing_victims() {
                    eprintln!(
                        "state-select: `{position}` is preferred with a velocity that is no state, read as default"
                    );
                }
                table.insert(position, 3.0);
            }
        }
    });
    WHEN_STILL.with(|w| *w.borrow_mut() = discretes.clone());
    let Reduction {
        states,
        unknowns,
        algebraic_eqs,
        dummies,
        selection_records,
        matched_eq,
        eq_vars,
        n_alg,
    } = reduce_index(
        states,
        unknowns,
        algebraic_eqs,
        &mut state_rhs,
        &params,
        &reduction_env,
        resume.as_ref().map_or(0.0, |point| point.time),
        // A start declared fixed binds the value at the start, and a
        // re-selection happens after the run has left it: there the
        // anchor protects an initial condition that was honoured long
        // ago, and keeping it is what held a pendulum on a victim its
        // constraint no longer determined.
        &|name: &str| {
            (resume.is_none() || partial_sensitivity())
                && model
                    .components
                    .iter()
                    .any(|c| c.name == name && c.fixed == Some(true) && c.start.is_some())
        },
        resume.is_some(),
        &programs,
    )?;

    let mut matched_var: Vec<usize> = vec![0; n_alg];
    for (v, eq) in matched_eq.iter().enumerate() {
        matched_var[eq.expect("maximum matching covers every unknown")] = v;
    }

    // Initial values of the states that survived demotion.
    let ctx0 = at_the_start(&params, &programs);
    let mut initial = Vec::new();
    for s in &states {
        if let Some(value) = resumed(s) {
            initial.push(value);
            continue;
        }
        let comp = model
            .components
            .iter()
            .find(|c| &c.name == s)
            .expect("states come from declared components");
        let value = match &comp.start {
            Some(expr) => {
                eval(expr, &ctx0).map_err(|e| SimError::from(format!("start of {s}: {e}")))?
            }
            None => 0.0,
        };
        initial.push(value);
    }

    // 5. The order to evaluate in: what can be solved on its own is
    // an explicit assignment, and what is left over becomes one torn
    // block.
    // Where an algebraic unknown begins, which is what says whether
    // dividing by it is certainly a division by zero. A declaration
    // that names no `start` means zero, so a name the model never
    // mentions counts as one.
    let starts_at_zero = |name: &str| -> bool {
        match model.components.iter().find(|c| c.name == name) {
            Some(component) => match &component.start {
                Some(expr) => matches!(eval(expr, &ctx0), Ok(value) if value == 0.0),
                None => true,
            },
            None => true,
        }
    };
    let (ordered_algs, stages) = build_plan(
        &unknowns,
        &algebraic_eqs,
        &matched_var,
        &eq_vars,
        n_alg,
        &params,
        &Starts {
            at_zero: &starts_at_zero,
            states: &states
                .iter()
                .cloned()
                .zip(initial.iter().copied())
                .collect::<HashMap<String, f64>>(),
        },
    );

    let ctx = ctx0;
    let derivatives: Vec<Expr> = states.iter().map(|s| state_rhs[s].clone()).collect();
    // What the model itself says about where things stand at the
    // start: the parameters, and every variable given a `start` that
    // can be worked out before the run.
    //
    // A start that came from the type is not the model speaking: `type
    // Density = Real(start = 1)` says one kilogram per cubic metre of
    // every density in the library, and taking that for stated put a
    // junction's mass at `V * 1` beside the equation `d = p/(R_s*T)`
    // that reads the density from the pressure and temperature the
    // model did give. The mass started at a third of itself, the
    // enthalpy `U/m` fell 2e5 J/kg short, and the temperature block
    // converged to the second root of the NASA polynomial at 31 K. So
    // such a start is left out of what is stated, is read from the
    // equations like a silent one where they can say it, and is used
    // only where they cannot.
    let type_starts_stated = std::env::var_os("OXIDELICA_TYPE_START_STATED").is_some();
    let taken_as_stated =
        |component: &oxidelica_parser::Component| type_starts_stated || !component.start_from_type;
    // A discrete-valued variable its own equation defines - `phase =
    // if p > p_crit or h < h_bubble or h > h_dew then 1 else 2` - is
    // not stated by its declaration's start: the start is a guess
    // about a value the equation settles. Taken as stated, `phase = 1`
    // said the pipe's water was liquid where its own equation said it
    // was two-phase, every mass read from `m = V*d` came out six times
    // too heavy (`DynamicPipeInitialization`, 56.6 kg against 8.82),
    // and the run began from the wrong side of the dome. So such a
    // name's definition is asked first in every round below, and what
    // it says, once everything it reads has a value, is what the name
    // stands at from then on. The declared start stays stated until
    // then: held out instead, it took away the one value the reading
    // of a medium's other starts leans on, and a mixing volume whose
    // phase only became readable in the fifth round - and read the
    // same 1 its start said - lost its densities in the four before
    // and stopped running. A `fixed = true` start is left alone: it pins what
    // the variable was before the first event, which is a different
    // statement. `OXIDELICA_DISCRETE_START_AS_DECLARED=1` keeps the
    // old reading, so one binary shows both.
    let defined_discretes: Vec<(&str, &Expr)> =
        match std::env::var("OXIDELICA_DISCRETE_START_AS_DECLARED").as_deref() {
            Ok("1") => Vec::new(),
            _ => discrete_defs
                .iter()
                .filter_map(|equation| the_discrete_this_defines(equation, &discretes))
                .filter(|(name, _)| {
                    resumed(name).is_none()
                        && model
                            .components
                            .iter()
                            .find(|c| c.name == *name)
                            .is_some_and(|c| c.fixed != Some(true))
                })
                .collect(),
        };
    let mut read_discretes: HashMap<&str, f64> = HashMap::new();
    let mut stated: HashMap<String, f64> = params.clone();
    // A parameter already has its value in `params`, and that value is
    // what the model computes with; its `start` is what a declaration
    // says about where to begin if nothing gives it one. Written over
    // the value, the start made `FixedTranslation.r = {1,0,0}` read as
    // its type's `{0,0,0}`, so the reader walked a rigid chain without
    // its offsets and put a free body where its fixed mass is. Behind
    // `OXIDELICA_PARAM_VALUE_STATED=1` while it is measured.
    let value_over_start =
        std::env::var("OXIDELICA_PARAM_VALUE_STATED").is_ok_and(|said| said == "1");
    for component in &model.components {
        if !taken_as_stated(component) {
            continue;
        }
        if value_over_start && params.contains_key(&component.name) {
            continue;
        }
        if let Some(expr) = &component.start {
            if let Ok(value) = eval(expr, &ctx) {
                stated.insert(component.name.clone(), value);
            }
        }
    }
    // A variable with no `start` of its own may still be spoken for by
    // the model: `T_port = flowPort.h/cp` with `T_port(start = 288.15)`
    // says exactly what `flowPort.h` starts from, and zero - which is
    // what a silent start means - says a temperature of absolute zero
    // and divides the next equation by it. So a start is *read* here
    // rather than invented: only from an equation that names the
    // variable and nothing else the model has not already valued, and
    // only where the variable enters it linearly, which is the one
    // case with a single answer. Anything else keeps the zero it had.
    //
    // Read in one pass over the equations rather than one scan per
    // variable: an equation is a candidate for exactly one name - the
    // single one it mentions that nothing has valued - so asking the
    // equations what they can say costs the model once, where asking
    // each variable what the equations say costs it as many times as
    // there are unknowns.
    let mut read_starts: HashMap<&str, f64> = HashMap::new();
    {
        // A state with no `start` of its own is read about here too,
        // and with more at stake than an algebraic one: its value is
        // not written over by anything, it is where the run begins. A
        // mass written `m = rho*A*s` with the length given a start
        // and the mass none begins at zero, and the enthalpy the next
        // equation divides by it is not a number from the first step
        // onwards. The equation says what the mass starts from; the
        // silence of the declaration says nothing, and zero is not
        // what it says.
        let wanted_names = names_worth_a_start(
            model,
            &resumed,
            &states,
            &Matching {
                algebraic_eqs: &algebraic_eqs,
                matched_var: &matched_var,
                unknowns: &unknowns,
            },
            &ordered_algs,
            &stages,
            type_starts_stated,
        );
        read_what_the_equations_say(
            model,
            &ctx,
            &programs,
            &algebraic_eqs,
            &defined_discretes,
            &wanted_names,
            &taken_as_stated,
            &mut read_starts,
            &mut read_discretes,
            &mut stated,
        );
    }
    let algebraic_start: Vec<f64> = ordered_algs
        .iter()
        .map(|name| {
            if std::env::var_os("OXPROBE_STARTS").is_some() {
                eprintln!(
                    "start-probe {name} read {:?}",
                    read_starts.get(name.as_str()),
                );
            }
            resumed(name)
                // The first event copies the value into its `pre` before
                // anything is evaluated, so a Boolean the initial
                // equations started through `pre` has to begin there as
                // well, or the copy undoes the seeding.
                .or_else(|| pre_started.get(name.as_str()).copied())
                .or_else(|| {
                    model
                        .components
                        .iter()
                        .find(|c| &c.name == name)
                        .filter(|c| taken_as_stated(c))
                        .and_then(|c| c.start.as_ref())
                        .and_then(|expr| eval(expr, &ctx).ok())
                })
                .or_else(|| read_starts.get(name.as_str()).copied())
                .or_else(|| {
                    model
                        .components
                        .iter()
                        .find(|c| &c.name == name)
                        .and_then(|c| c.start.as_ref())
                        .and_then(|expr| eval(expr, &ctx).ok())
                })
                // What a declaration says about magnitude when it says
                // nothing about where to begin. A specific enthalpy is
                // `nominal = 1e6` and a pressure `nominal = 1e5`, both
                // written on the type rather than on the declaration,
                // and a Newton block that begins such an unknown at
                // zero begins it at a state the medium functions have
                // no answer for - zero pascal is not a pressure any
                // water table covers. A nominal is not where the
                // variable is, but it is the right order of magnitude,
                // which is all a first guess is asked for.
                .or_else(|| {
                    model
                        .components
                        .iter()
                        .find(|c| &c.name == name)
                        .and_then(|c| c.nominal.as_ref())
                        .and_then(|expr| eval(expr, &ctx).ok())
                        .filter(|value| value.is_finite())
                })
                .unwrap_or(0.0)
        })
        .collect();

    // A state whose start was read from an equation rather than from
    // its declaration begins where the equation put it. Written here
    // rather than where `initial` was built, because the reading
    // needs the plan and the plan needs the states.
    if std::env::var_os("OXIDELICA_NO_READ_STATE_START").is_none() {
        for (state, slot) in states.iter().zip(initial.iter_mut()) {
            if *slot != 0.0 {
                continue;
            }
            if let Some(&value) = read_starts.get(state.as_str()) {
                *slot = value;
            }
        }
    }

    // What the run has to watch: one indicator per relation anywhere
    // in the model.
    let indicators = what_the_run_watches(
        &algebraic_eqs,
        &discrete_defs,
        &state_rhs,
        &when_clauses,
        &mode_conditions,
    );
    let fixed_starts: Vec<(String, usize, f64)> = ordered_algs
        .iter()
        .enumerate()
        .filter_map(|(index, name)| {
            let component = model.components.iter().find(|c| &c.name == name)?;
            if component.fixed != Some(true) {
                return None;
            }
            // `fixed = true` on a discrete-valued name pins what it
            // was before the first event, not what it is at the first
            // instant: MLS 8.6 reads the declared start of a discrete
            // variable as `pre(v) = start`, while `v` itself is left
            // to the equations. A wired node says `auxiliary[1] =
            // x[1]` and starts at `'Z'`, and the two disagree by
            // design - the start is what `pre(auxiliary[n])` hands to
            // the output before anything has been resolved. Holding
            // `v` to the start here refused a model for keeping the
            // standard. The pinning itself is done where the
            // `$pre` slots are seeded.
            if discrete_valued.iter().any(|d| d == name) {
                return None;
            }
            let value = eval(component.start.as_ref()?, &ctx).ok()?;
            Some((name.clone(), index, value))
        })
        .collect();

    let (jacobian_groups, jacobian_rows) =
        jacobian_structure(&states, &ordered_algs, &derivatives, &stages);
    // A discretized field gives a Jacobian that only reaches a step or
    // two from the diagonal. Eliminating such a matrix as a band costs
    // n*b^2 instead of n^3, which on a rod of a few hundred nodes is the
    // difference between seconds and milliseconds.
    let jacobian_band = jacobian_rows
        .iter()
        .enumerate()
        .flat_map(|(column, rows)| rows.iter().map(move |&row| row.abs_diff(column)))
        .max()
        .filter(|band| 4 * (band + 1) < states.len());

    let mut parameters: Vec<(String, f64)> = params.iter().map(|(k, v)| (k.clone(), *v)).collect();
    parameters.sort_by(|a, b| a.0.cmp(&b.0));

    // Everything a run reads gets a place in one array, and every
    // expression is resolved against it: after this point the solvers
    // never look a variable up by name.
    // The bodies nothing could inline travel with the model; a call to
    // one of them is compiled into a walk rather than into arithmetic.
    let mut table = SlotTable::new(
        model
            .functions
            .iter()
            .map(|class| (class.name.clone(), class.clone()))
            .collect(),
    );
    for (name, value) in &parameters {
        table.constant(name, *value);
    }
    let state_slots: Vec<Slot> = states.iter().map(|name| table.slot(name)).collect();
    let algebraic_slots: Vec<Slot> = ordered_algs.iter().map(|name| table.slot(name)).collect();
    let discrete_slots: Vec<Slot> = discretes.iter().map(|name| table.slot(name)).collect();
    // What each definition of a discrete-valued name computes, and
    // where it writes: `off = s < 0` compiles to the relation and the
    // slot `off` is read from. The side that names the variable is the
    // one being written; the other side is what it is worth.
    let pre_slots: Vec<(Slot, Slot)> = discretes
        .iter()
        .chain(&pre_wanted)
        .map(|name| (table.slot(name), table.slot(&format!("$pre.{name}"))))
        .collect();
    // The definitions of the discrete-valued names are compiled after
    // the `pre` slots exist: a switch may be written in terms of what
    // it was - `off = s < 0 or pre(off) and not fire` is how a
    // thyristor holds itself on - and the slot that holds what it was
    // has to be in the table before the expression naming it is
    // turned into code.
    //
    // The slots the event machinery supplies are made first: a
    // discrete variable may be defined in terms of `initial()`, and
    // compiling that definition reads `$initial` before the line
    // below would have made it. Made here, the read finds it.
    let initial_slot = table.slot("$initial");
    let terminal_slot = table.slot("$terminal");
    // The same goes for the slots the run fills before each point:
    // `delay`, `sample` and a connector's transport are all rewritten
    // into a name of the compiler's own, and a discrete definition may
    // read one - a flip-flop is written as a delayed signal compared
    // against a threshold. Made here, that read finds the slot; made
    // after the definitions, it would not.
    let sample_slots: Vec<Slot> = (0..samples.len())
        .map(|index| table.slot(&format!("$sample{index}")))
        .collect();
    // A relation on `time` starts out holding what it holds before its
    // threshold, which is ahead of the start by construction.
    let clocks: Vec<(f64, bool, Slot)> = clocks
        .iter()
        .enumerate()
        .map(|(index, &(at, turns_true))| {
            let slot = table.slot(&format!("$clock{index}"));
            table.template[slot] = truth(!turns_true);
            (at, turns_true, slot)
        })
        .collect();
    let delay_slots: Vec<Slot> = (0..delayed.len())
        .map(|index| table.slot(&format!("$delay{index}")))
        .collect();
    let transport_slots: Vec<(Slot, Slot)> = (0..model.transports.len())
        .map(|index| {
            (
                table.slot(&format!("$carried_at_zero{index}")),
                table.slot(&format!("$carried_at_one{index}")),
            )
        })
        .collect();
    // A relation or a discrete definition is read at a point the run
    // already stands on, and there `der(x)` of a state is not an
    // approximation of anything: it is that state's right-hand side,
    // which the run has just evaluated. `asc = der(Hstat) > 0` in the
    // Tellinen hysteresis model is the whole family, and without this
    // the call reaches the code table still standing and is refused.
    //
    // Nothing is guessed. The substitution is all-or-nothing, so an
    // expression naming a `der` of something that is not a state is
    // left exactly as it was and meets the refusal it met before.
    let empty_also = HashMap::new();
    let at_this_instant = |expr: &Expr| -> Expr {
        substitute_derivatives_with(expr, &states, &derivatives, &empty_also)
            .unwrap_or_else(|_| expr.clone())
    };
    let discrete_definitions: Vec<(Slot, Code)> = discrete_defs
        .iter()
        .map(|equation| {
            let named = |side: &Expr| match side {
                Expr::Ref(name) => discretes.contains(name).then(|| name.clone()),
                _ => None,
            };
            let (name, value) = match named(&equation.lhs) {
                Some(name) => (name, &equation.rhs),
                None => (
                    named(&equation.rhs).expect("a definition names its variable"),
                    &equation.lhs,
                ),
            };
            Ok((table.slot(&name), table.compile(&at_this_instant(value))?))
        })
        .collect::<Result<Vec<_>, SimError>>()?;
    for (name, value) in discretes.iter().zip(&discrete_start) {
        // What a definition said where it could say it, and the
        // declaration where it could not: the run has to begin where
        // the starts above were read, or the first block solves for a
        // phase the masses were not read with.
        let value = read_discretes.get(name.as_str()).unwrap_or(value);
        let slot = table.slot(name);
        table.template[slot] = *value;
        let pre = table.slot(&format!("$pre.{name}"));
        table.template[pre] = *value;
    }
    // A name that is discrete-valued by its type without being one of
    // the discrete variables - `Integer x` settled by an equation -
    // may still be read as `pre(x)`, and until the first event has
    // copied a value across, the slot holding what it was stands at
    // whatever the table was made with. Zero is a number no
    // enumeration is ever worth, and reading a table at it is how
    // `Electrical.Digital`'s transport delay answered with no number
    // at all for the whole of the first delay: `xr = Integer(pre(x))`
    // at t = 0 gave zero, and `LogicValues[0]` has no element. What it
    // was before the run began is what the declaration says it starts
    // at, which is the same rule the discrete variables above are
    // seeded by.
    for name in &pre_wanted {
        if let Some(value) = pre_started.get(name) {
            let pre = table.slot(&format!("$pre.{name}"));
            table.template[pre] = *value;
            let slot = table.slot(name);
            table.template[slot] = *value;
            continue;
        }
        let Some(component) = model.components.iter().find(|c| &c.name == name) else {
            continue;
        };
        let Some(expr) = component.start.as_ref().or(component.binding.as_ref()) else {
            continue;
        };
        let Ok(value) = eval(expr, &EvalCtx::without_bodies(&params, 0.0)) else {
            continue;
        };
        let pre = table.slot(&format!("$pre.{name}"));
        table.template[pre] = value;
        // And the slot the value itself is read from, because the
        // first event copies value into `pre` before anything has
        // been evaluated: seeding only the second of the pair is
        // undone before the first point is written.
        let slot = table.slot(name);
        table.template[slot] = value;
    }

    let compiled_stages: Vec<AlgStage> = stages
        .iter()
        .map(|stage| match stage {
            PlanStage::Explicit { var, expr } => Ok(AlgStage::Explicit {
                var: *var,
                code: table.compile(expr)?,
                source: expr.describe(),
                divisors: divisors_of(expr, &table),
                // An explicit assignment computes one name out of names
                // that were settled before it, so it has no unknowns of
                // its own to leave out.
                reads: slots_read_by_name(
                    &table,
                    names_once(expr),
                    &std::collections::HashSet::new(),
                ),
            }),
            PlanStage::Implicit {
                vars,
                torn,
                inner,
                residuals,
            } => Ok(AlgStage::Implicit {
                vars: vars.clone(),
                torn: torn.clone(),
                inner: inner
                    .iter()
                    .map(|(var, expr)| Ok((*var, table.compile(expr)?)))
                    .collect::<Result<Vec<_>, SimError>>()?,
                residuals: residuals
                    .iter()
                    .map(|(lhs, rhs)| Ok((table.compile(lhs)?, table.compile(rhs)?)))
                    .collect::<Result<Vec<_>, SimError>>()?,
                residual_sources: residuals
                    .iter()
                    .map(|(lhs, rhs)| format!("{} = {}", lhs.describe(), rhs.describe()))
                    .collect(),
                inner_sources: inner.iter().map(|(_, expr)| expr.describe()).collect(),
                inner_divisors: inner
                    .iter()
                    .map(|(_, expr)| divisors_of(expr, &table))
                    .collect(),
                inner_reads: inner
                    .iter()
                    .map(|(_, expr)| {
                        let own: std::collections::HashSet<&str> =
                            vars.iter().map(|&var| ordered_algs[var].as_str()).collect();
                        slots_read_by_name(&table, names_once(expr), &own)
                    })
                    .collect(),
                residual_reads: residuals
                    .iter()
                    .map(|(lhs, rhs)| {
                        // The unknowns of the block hold whatever
                        // Newton has put in them, so they say nothing
                        // about where a fault came from; everything
                        // else in the residual was settled before the
                        // block was reached, and one of those is
                        // where a non-number entered.
                        let own: std::collections::HashSet<&str> =
                            vars.iter().map(|&var| ordered_algs[var].as_str()).collect();
                        slots_read_by_name(&table, names_once_each(lhs, rhs), &own)
                    })
                    .collect(),
            }),
        })
        .collect::<Result<Vec<_>, SimError>>()?;

    let compiled_derivatives: Vec<Code> = derivatives
        .iter()
        .map(|expr| table.compile(expr))
        .collect::<Result<Vec<_>, SimError>>()?;
    let compiled_indicators: Vec<Code> = indicators
        .iter()
        .map(|expr| table.compile(&at_this_instant(expr)))
        .collect::<Result<Vec<_>, SimError>>()?;

    let mut compiled_whens: Vec<CompiledWhen> = Vec::new();
    for clause in &when_clauses {
        let mut branches = Vec::new();
        for branch in &clause.branches {
            let mut actions = Vec::new();
            for action in &branch.actions {
                actions.push(match action {
                    WhenAction::Terminate(message) => CompiledAction::Terminate(message.clone()),
                    WhenAction::Reinit(name, value) => {
                        let Some(index) = states.iter().position(|state| state == name) else {
                            return err(format!(
                                "reinit({name}, ...): `{name}` is not a state of the flattened model"
                            ));
                        };
                        CompiledAction::Reinit(index, table.compile(value)?)
                    }
                    WhenAction::Assign(name, value) => {
                        let index = discretes
                            .iter()
                            .position(|discrete| discrete == name)
                            .expect("when targets were collected from these");
                        CompiledAction::Assign(index, table.compile(value)?)
                    }
                    // A check made when the event fires.
                    WhenAction::Assert(condition, message) => {
                        CompiledAction::Assert(
                            table.compile(condition)?,
                            message.clone(),
                            names_read(&table, condition),
                        )
                    }
                    WhenAction::TupleAssign(..)
                    | WhenAction::Loop(_)
                    | WhenAction::Choice(_)
                    | WhenAction::Call(..) => {
                        return err("a tuple, a loop, a choice or a call inside `when` should \
                                    have been taken apart while flattening"
                            .to_string())
                    }
                });
            }
            branches.push(CompiledBranch {
                condition: table.compile(&branch.condition)?,
                actions,
            });
        }
        compiled_whens.push(CompiledWhen { branches });
    }

    // The selection monitor: for every reduction, the sensitivity of
    // the constraint to the chosen victim and to each alternative, as
    // runnable code. Watching their ratio after every accepted step
    // asks for a re-selection while the current one is still sound.
    let mut selection_monitor: Vec<(Weigh, Vec<Weigh>)> = Vec::new();
    for record in &selection_records {
        let SelectionRecord {
            residual,
            victim,
            candidates,
            through,
            cone,
        } = record;
        let sensitivity_of = |name: &str| -> Result<Weigh, SimError> {
            if through.iter().any(|state| state == name) {
                // A name the run does not carry leaves the slope the
                // monitor always had, rather than refusing the model.
                if let Some(worked) = ConeCode::build(residual, name, cone, &table) {
                    return Ok(Weigh::Through(worked));
                }
            }
            let derivative = differentiate(
                residual,
                &DiffTarget::Variable {
                    name,
                    params: &params,
                },
            )
            .map_err(SimError::from)?;
            table.compile(&simplify(&derivative)).map(Weigh::Slope)
        };
        let own = sensitivity_of(victim)?;
        let alternatives = candidates
            .iter()
            .filter(|name| *name != victim)
            .map(|name| sensitivity_of(name))
            .collect::<Result<Vec<_>, SimError>>()?;
        selection_monitor.push((own, alternatives));
    }

    // A declaration may ask for its value not to be written down, which
    // is what 18.3's `HideResult` says. Nothing else about the variable
    // changes: it is solved for and read like any other.
    let hidden = |name: &str| {
        model
            .components
            .iter()
            .find(|component| component.name == name)
            .is_some_and(|component| asks_to_hide(&component.annotations))
    };
    let output_algebraics: Vec<(String, Slot)> = ordered_algs
        .iter()
        .zip(&algebraic_slots)
        .filter(|(name, _)| !dummies.values().any(|dummy| dummy == *name))
        // A derivative the compiler named to solve for is not a
        // variable the model declared, so it is not one of its results.
        .filter(|(name, _)| {
            !implicit
                .iter()
                .any(|state| &derivative_name(state) == *name)
        })
        .filter(|(name, _)| !hidden(name))
        .map(|(name, &slot)| (name.clone(), slot))
        .collect();
    // A name folded into another along the overconstrained graph is
    // still a variable the model declared, so it keeps its column,
    // reading the slot of the name it was folded into.
    let mut output_algebraics = output_algebraics;
    let mut folded_names: Vec<(&String, &Expr)> = graph_alias_map.iter().collect();
    folded_names.sort_by(|a, b| a.0.cmp(b.0));
    for (name, to) in folded_names {
        if hidden(name) {
            continue;
        }
        if let Expr::Ref(to) = to {
            if let Some(slot) = table.existing_slot(to) {
                output_algebraics.push((name.clone(), slot));
            }
        }
    }

    let mut compiled = CompiledModel {
        name: model.name.clone(),
        parameters,
        states,
        initial,
        derivatives: compiled_derivatives,
        values_template: table.template.clone(),
        state_slots,
        algebraic_slots,
        discrete_slots,
        discrete_definitions,
        pre_slots,
        pre_names: discretes.iter().chain(&pre_wanted).cloned().collect(),
        initial_slot,
        terminal_slot,
        sample_slots,
        clocks,
        delays: delayed
            .iter()
            .zip(&delay_slots)
            .map(|((source, seconds), slot)| {
                Ok(CompiledDelay {
                    slot: *slot,
                    source: table.compile(source)?,
                    seconds: *seconds,
                })
            })
            .collect::<Result<Vec<_>, SimError>>()?,
        history: std::cell::RefCell::new(vec![Vec::new(); delayed.len()]),
        transports: model
            .transports
            .iter()
            .zip(&transport_slots)
            .map(|(transport, &(at_zero_slot, at_one_slot))| {
                Ok(CompiledTransport {
                    at_zero_slot,
                    at_one_slot,
                    in0: table.compile(&transport.in0)?,
                    in1: table.compile(&transport.in1)?,
                    x: table.compile(&transport.x)?,
                    positive: table.compile(&transport.positive)?,
                    // The profile is given along the coordinate; the
                    // entry positions it stands for need `x` at the
                    // start, which only the run knows, so the pairs are
                    // kept as written and turned round on the first
                    // point. Reversed, since a position further along
                    // ξ entered earlier.
                    initial: transport
                        .initial_points
                        .iter()
                        .zip(&transport.initial_values)
                        .rev()
                        .map(|(&point, &value)| (point, value))
                        .collect(),
                })
            })
            .collect::<Result<Vec<_>, SimError>>()?,
        profiles: std::cell::RefCell::new(vec![Vec::new(); model.transports.len()]),
        algebraics: ordered_algs,
        algebraic_start,
        init_guess: None,
        fixed_starts,
        stages: compiled_stages,
        stop_time: model.experiment.stop_time.unwrap_or(1.0),
        step: model.experiment.interval.unwrap_or(1e-3),
        tolerance: model.experiment.tolerance.unwrap_or(1e-6),
        method: SolverMethod::default(),
        output_algebraics,
        // A run continued from a point starts where it left off;
        // otherwise it starts where the model asked to, which is zero
        // unless it said otherwise. The force-stroke curves of the
        // flux tubes sweep a coil from `-4`, `time` standing for the
        // position rather than for a clock.
        start_time: resume.as_ref().map_or_else(
            || model.experiment.start_time.unwrap_or(0.0),
            |point| point.time,
        ),
        resume: resume.is_some(),
        reselectable: !dummies.is_empty(),
        selection_monitor,
        selection_baselines: std::cell::RefCell::new(Vec::new()),
        mode_monitor: mode_conditions
            .iter()
            .zip(&modes)
            .map(|(conditions, &taken)| {
                Ok((
                    conditions
                        .iter()
                        .map(|condition| table.compile(condition))
                        .collect::<Result<Vec<_>, SimError>>()?,
                    taken,
                ))
            })
            .collect::<Result<Vec<_>, SimError>>()?,
        asserts: model
            .asserts
            .iter()
            .cloned()
            .chain(bound_asserts(model))
            .map(|(condition, message)| {
                Ok((
                    table.compile(&condition)?,
                    message,
                    names_read(&table, &condition),
                ))
            })
            .collect::<Result<Vec<_>, SimError>>()?,
        flat: model.clone(),
        jacobian_groups,
        jacobian_rows,
        jacobian_band,
        discretes,
        samples,
        when_clauses: compiled_whens,
        walked: table.walked.clone(),
        indicators: compiled_indicators,
        max_events_one_interval: ceiling(
            "OXIDELICA_MAX_EVENTS_ONE_INTERVAL",
            MAX_EVENTS_ONE_INTERVAL,
        ),
        max_rows: ceiling("OXIDELICA_MAX_ROWS", MAX_ROWS),
        max_newton_one_interval: ceiling(
            "OXIDELICA_MAX_NEWTON_ONE_INTERVAL",
            MAX_NEWTON_ONE_INTERVAL,
        ),
        newton_window: std::cell::Cell::new((f64::NAN, 0)),
        max_newton_total: usize::MAX,
        newton_total: std::cell::Cell::new(0),
        max_newton_stalled: usize::MAX,
        newton_stall: std::cell::Cell::new((f64::NEG_INFINITY, 0)),
        max_walks_stalled: u64::MAX,
        walk_stall: std::cell::Cell::new(0),
        newton_peak: std::cell::Cell::new((0, f64::NAN)),
        start_stall: std::cell::RefCell::new(None),
        events_changed: std::cell::Cell::new(0),
    };
    // States the model pins down itself: `fixed = true` says the start
    // value is an initial condition, not a guess Newton may move.
    let fixed_states: Vec<bool> = compiled
        .states
        .iter()
        .map(|name| {
            model
                .components
                .iter()
                .find(|c| &c.name == name)
                .and_then(|c| c.fixed)
                .unwrap_or(false)
        })
        .collect();
    if resume.is_none() {
        // The parameters the initialisation is left to solve for,
        // paired with the slot each is read from. One whose name the
        // table never gave a slot is one nothing in the equations
        // reads, and it stands at its start.
        let unsettled: Vec<(String, Slot)> = unsettled_parameters
            .iter()
            .filter_map(|name| table.known(name).map(|slot| (name.clone(), slot)))
            .collect();
        *compiled.start_stall.borrow_mut() = Some(Default::default());
        let initialized = compiled.solve_initialization(
            &initial_equations,
            &fixed_states,
            &derivatives,
            &table,
            &unsettled,
            &Worked {
                stages: &stages,
                dummies: &dummies,
            },
        );
        // `OXIDELICA_START_STALL_PEAK` prints the longest run without
        // improvement each start block reached, so that the ceiling is
        // set above what the corpus does legitimately.
        if let Some(table) = compiled.start_stall.borrow_mut().take() {
            if std::env::var_os("OXIDELICA_START_STALL_PEAK").is_some() {
                for (first, stall) in &table {
                    eprintln!(
                        "{}",
                        stall.peak_line(&compiled.name, &compiled.algebraics[*first])
                    );
                }
            }
        }
        initialized?;
        compiled.check_block_regularity()?;
    }
    Ok(compiled)
}

/// One event indicator per relation anywhere in the model: the run
/// steps onto each of them rather than through it.
///
/// The condition of a run-time `if` belongs here even though the
/// branch it chose may not mention it: the step has to land on the
/// switch, or the mode would change somewhere inside a step that was
/// taken under the old one.
///
/// Moved out of `compile_at` unchanged.
fn what_the_run_watches(
    algebraic_eqs: &[(Expr, Expr)],
    discrete_eqs: &[EquationItem],
    state_rhs: &HashMap<String, Expr>,
    when_clauses: &[WhenClause],
    mode_conditions: &[Vec<Expr>],
) -> Vec<Expr> {
    let mut out = Vec::new();
    let mut collect = |expr: &Expr| collect_relations(expr, &mut out);
    for (lhs, rhs) in algebraic_eqs {
        collect(lhs);
        collect(rhs);
    }
    // The equations that define the discrete-valued names left the
    // algebraic set, and the relations inside them left with it. They
    // are exactly the crossings the run must step onto - `s < 0` of
    // every ideal switch - and without them here the model would
    // build, walk straight through the knee and give a smooth
    // untruth.
    for equation in discrete_eqs {
        collect(&equation.lhs);
        collect(&equation.rhs);
    }
    // In the order of the states' names and not the map's. A map is
    // walked in an order seeded afresh by every process, and the order
    // of the indicators is the order the event search meets crossings
    // that fall in one step: CCCV_Stack gave four different results in
    // nine runs of one binary, and CCCV_StackRC chattered to a refusal
    // at t = 806 in one run of six and ran in the other five.
    let mut by_name: Vec<(&String, &Expr)> = state_rhs.iter().collect();
    if !crate::walk::switch_set("OXIDELICA_INDICATORS_BY_MAP") {
        by_name.sort_by(|a, b| a.0.cmp(b.0));
    }
    for (_, expr) in by_name {
        collect(expr);
    }
    for clause in when_clauses {
        for branch in &clause.branches {
            collect(&branch.condition);
        }
    }
    // The condition of a run-time `if` equation belongs here even
    // though the branch it chose may not mention it.
    for conditions in mode_conditions {
        for condition in conditions {
            collect(condition);
        }
    }
    out
}

/// Symbolic time-differentiation of an expression.
///
/// `d(state)/dt` substitutes the state's defining right-hand side;
/// parameters and literals differentiate to zero; `time` to one.
/// Differentiating through an algebraic unknown or a non-smooth
/// function is reported as an error (dummy derivatives arrive with the
/// full M3).
/// Whether a declaration's annotation asks for its value to be left
/// out of the results: `annotation(HideResult = true)`.
pub(crate) fn asks_to_hide(annotations: &[Expr]) -> bool {
    annotations.iter().any(|entry| match entry {
        Expr::NamedArg(name, value) => {
            name == "HideResult" && matches!(value.as_ref(), Expr::Bool(true))
        }
        _ => false,
    })
}

/// Whether an expression names `time` anywhere below it.
pub(crate) fn names_time(expr: &Expr) -> bool {
    if matches!(expr, Expr::Time) {
        return true;
    }
    let mut found = false;
    expr.map_children(&mut |child| {
        found |= names_time(child);
        child.clone()
    });
    found
}

/// Collect `lhs - rhs` for every relation in an expression: these are
/// the functions whose sign changes mark an event.
pub(crate) fn collect_relations(expr: &Expr, out: &mut Vec<Expr>) {
    match expr {
        // Only what the run evaluates can turn: the rule beside it is
        // an ordinary expression by the time differentiation has used
        // it, and is collected from there.
        Expr::WithDerivative(value, _, seeds) => {
            collect_relations(value, out);
            seeds
                .iter()
                .for_each(|(_, argument)| collect_relations(argument, out));
        }
        // A string holds no relation, and cannot become one.
        Expr::Str(_) => {}
        Expr::Rel(_, l, r) => {
            out.push(simplify(&Expr::Bin(
                oxidelica_parser::BinOp::Sub,
                std::sync::Arc::new((**l).clone()),
                std::sync::Arc::new((**r).clone()),
            )));
            collect_relations(l, out);
            collect_relations(r, out);
        }
        Expr::Bin(_, l, r) | Expr::And(l, r) | Expr::Or(l, r) => {
            collect_relations(l, out);
            collect_relations(r, out);
        }
        Expr::Neg(inner) | Expr::Not(inner) => collect_relations(inner, out),
        Expr::If(c, a, b) => {
            collect_relations(c, out);
            collect_relations(a, out);
            collect_relations(b, out);
        }
        Expr::Call(name, args)
            if oxidelica_parser::ast::smooth_eventless()
                && oxidelica_parser::operator_name(name) == "smooth" => {}
        Expr::Call(_, args) => args.iter().for_each(|a| collect_relations(a, out)),
        // Arrays are expanded into scalars before any of this runs.
        Expr::Index(_, _)
        | Expr::Member(_, _)
        | Expr::Array(_)
        | Expr::Elementwise(_, _, _)
        | Expr::Range(_, _, _)
        | Expr::Comprehension(_, _, _)
        | Expr::ColonSubscript
        | Expr::EndSubscript
        | Expr::MatrixRows(_)
        | Expr::NamedArg(_, _)
        | Expr::Tuple(_)
        | Expr::Number(_)
        | Expr::Bool(_)
        | Expr::Ref(_)
        | Expr::Time => {}
    }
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

/// What a Newton solve of an initialisation settled on: the point, and
/// the residual of every condition there with its row of the Jacobian,
/// a condition left out of the solve included.
struct NewtonAnswer {
    y: Vec<f64>,
    residual: Vec<f64>,
    jacobian: Vec<Vec<f64>>,
}

/// A list with the entries at `skip` left out, or the whole of it.
fn without_row<T: Clone>(all: &[T], skip: &[usize]) -> Vec<T> {
    all.iter()
        .enumerate()
        .filter(|(index, _)| !skip.contains(index))
        .map(|(_, item)| item.clone())
        .collect()
}

/// The model with every parameter that stands on one the
/// initialisation finds written out as its binding, or `None` where no
/// parameter does. Bindings are followed through each other, so a
/// chain `k = c2; c2 = c` reads `c` at its end.
fn dependents_of_found(model: &Model, found: &[String]) -> Option<Model> {
    if found.is_empty() {
        return None;
    }
    let bindings: HashMap<&str, &Expr> = model
        .components
        .iter()
        .filter(|c| c.variability == Variability::Parameter)
        .filter_map(|c| c.binding.as_ref().map(|b| (c.name.as_str(), b)))
        .collect();
    // Which bound parameters reach a found one, worked as a fixpoint
    // over the bindings rather than by recursion, so a cycle ends.
    let mut reaching: Vec<&str> = found.iter().map(String::as_str).collect();
    loop {
        let before = reaching.len();
        for (name, binding) in &bindings {
            if reaching.contains(name) {
                continue;
            }
            let mut refs = Vec::new();
            binding.collect_refs(&mut refs);
            if refs.iter().any(|r| reaching.contains(r)) {
                reaching.push(name);
            }
        }
        if reaching.len() == before {
            break;
        }
    }
    let dependents: HashMap<&str, &Expr> = bindings
        .into_iter()
        .filter(|(name, _)| reaching.contains(name) && !found.iter().any(|f| f == name))
        .collect();
    if dependents.is_empty() {
        return None;
    }
    fn written_out(expr: &Expr, dependents: &HashMap<&str, &Expr>, depth: usize) -> Expr {
        match expr {
            Expr::Ref(name) if depth < 16 => match dependents.get(name.as_str()) {
                Some(binding) => written_out(binding, dependents, depth + 1),
                None => expr.clone(),
            },
            _ => expr.map_children(&mut |child| written_out(child, dependents, depth)),
        }
    }
    let fix = |e: &mut Expr| *e = written_out(e, &dependents, 0);
    let mut out = model.clone();
    for equation in out
        .equations
        .iter_mut()
        .chain(out.initial_equations.iter_mut())
    {
        fix(&mut equation.lhs);
        fix(&mut equation.rhs);
    }
    for conditional in &mut out.conditional {
        conditional.conditions.iter_mut().for_each(fix);
        for equation in conditional.branches.iter_mut().flatten() {
            fix(&mut equation.lhs);
            fix(&mut equation.rhs);
        }
    }
    Some(out)
}

/// Whether a demoted condition the matching paired with nothing may
/// stand for a parameter left to the initialisation.
/// `OXIDELICA_NO_PARAMETER_CONDITIONS` drops it as before.
fn parameter_conditions_open() -> bool {
    std::env::var_os("OXIDELICA_NO_PARAMETER_CONDITIONS").is_none()
}

/// Whether a section two or more over may leave out the conditions the
/// matching paired with nothing. `OXIDELICA_NO_SURPLUS_INIT` refuses as
/// before.
fn surplus_init_open() -> bool {
    std::env::var_os("OXIDELICA_NO_SURPLUS_INIT").is_none()
}

/// Whether `OXIDELICA_NO_REDUNDANT_INIT` keeps the old refusal of a
/// section one condition over. Read by its value: `1` refuses as
/// before, anything else leaves the leaving out on.
fn redundant_init_off() -> bool {
    std::env::var("OXIDELICA_NO_REDUNDANT_INIT").is_ok_and(|said| said == "1")
}

/// An expression as source text, for a refusal that names a written
/// equation. What it cannot spell it shows as the tree, which is
/// longer but still the expression rather than a guess at it.
pub(crate) fn expression_text(expr: &Expr) -> String {
    match expr {
        Expr::Number(value) => format!("{value}"),
        Expr::Ref(name) => name.clone(),
        Expr::Time => "time".to_string(),
        Expr::Neg(inner) => format!("-{}", expression_text(inner)),
        Expr::Bin(op, left, right) => format!(
            "({} {} {})",
            expression_text(left),
            op.text(),
            expression_text(right)
        ),
        Expr::Call(name, args) => format!(
            "{name}({})",
            args.iter()
                .map(expression_text)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        other => format!("{other:?}"),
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

/// The reciprocal solution, behind the switch that lets one binary
/// produce both numbers.
///
/// Two numbers are comparable only if the same binary produced them,
/// so the rule that widens what can be solved is asked for rather
/// than compiled in, and a corpus run with the switch set is the
/// before to the run without it.
fn reciprocal_solution(
    lhs: &Expr,
    rhs: &Expr,
    name: &str,
    known: &HashMap<String, f64>,
) -> Option<Expr> {
    if std::env::var_os("OXIDELICA_NO_RECIPROCAL").is_some() {
        return None;
    }
    crate::symbolic::solve_reciprocal_known(lhs, rhs, name, known)
}

/// Whether the branch each undecided `if` takes is printed with the
/// Newton trail. A block refused as singular names its rows by the
/// equation of the branch it holds, and a branch that is flat in the
/// unknown reads the same whichever condition chose it: the tank of
/// `TestTankWithTopPorts` has two branches flat at zero flow, and the
/// rows alone could not say which one stood there.
fn mode_trail() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDELICA_NEWTON_TRAIL").is_some())
}

/// Whether the start of the modes reads an alias both ways and sends a
/// definition that can no longer be asked back to its start, rather
/// than choosing a branch on a zero nobody wrote (docs/ANALYSIS.md,
/// m468). `OXIDELICA_NO_MODE_ALIASES` keeps the old reading, so one
/// binary can be measured against itself.
fn mode_aliases_both_ways() -> bool {
    !crate::walk::switch_set("OXIDELICA_NO_MODE_ALIASES")
}

/// What the definitions followed before a mode is chosen came to, as
/// the trail reads it.
struct Fixpoint<'a> {
    model: &'a Model,
    env: &'a HashMap<String, f64>,
    /// Names whose definition could not be asked on the last pass, and why.
    unasked: &'a HashMap<String, String>,
    /// Names some definition gave a value to.
    defined: &'a std::collections::HashSet<String>,
    /// Names that start at zero because nobody gave them a start.
    unwritten: &'a std::collections::HashSet<String>,
}

/// One line saying which branch of the undecided `if` numbered
/// `index` was taken at `time`, under which condition, and what each
/// name the conditions read was worth when it was chosen.
///
/// Two kinds of number are marked, because neither is an answer. A
/// name whose definition could not be asked on the last pass holds
/// whatever an earlier pass left. And a name read one level down, by
/// the definition of a name the condition reads, that no definition
/// reached and nobody gave a start: that is the zero the language
/// fills in, and the choice was made on it. The tank of
/// `TestTankWithTopPorts` chose its branch above the level on
/// `portsData_height2[i] = 0`, an input whose value comes over an
/// alias the definitions are followed the other way along.
fn trail_mode(
    index: usize,
    conditional: &oxidelica_parser::ast::ConditionalEquations,
    taken: usize,
    fixpoint: &Fixpoint<'_>,
    time: f64,
) -> String {
    let how = conditional.conditions.get(taken).map_or_else(
        || "the `else`".to_string(),
        |condition| format!("`{}`", condition.describe()),
    );
    let mut read: Vec<String> = Vec::new();
    for condition in &conditional.conditions {
        let asked = pre_as_now(condition);
        let mut names = Vec::new();
        asked.collect_refs(&mut names);
        for name in names {
            let mut shown = fixpoint.env.get(name).map_or_else(
                || format!("{name} = unknown"),
                |value| format!("{name} = {value}"),
            );
            if let Some(why) = fixpoint.unasked.get(name) {
                shown.push_str(&format!(
                    " (left over: its definition was not asked, {why})"
                ));
            }
            let mut below: Vec<String> = fixpoint
                .model
                .equations
                .iter()
                .filter(|equation| matches!(&equation.lhs, Expr::Ref(lhs) if lhs == name))
                .flat_map(|equation| {
                    let mut inner = Vec::new();
                    equation.rhs.collect_refs(&mut inner);
                    inner.into_iter().map(str::to_string).collect::<Vec<_>>()
                })
                .filter(|inner| {
                    fixpoint.unwritten.contains(inner) && !fixpoint.defined.contains(inner)
                })
                .collect();
            below.sort();
            below.dedup();
            if !below.is_empty() {
                shown.push_str(&format!(
                    " (from {} at a zero nobody wrote and no definition reached)",
                    below.join(", ")
                ));
            }
            if !read.contains(&shown) {
                read.push(shown);
            }
        }
    }
    let first = conditional.branches[taken]
        .first()
        .map(|equation| format!("{} = {}", equation.lhs.describe(), equation.rhs.describe()))
        .unwrap_or_default();
    format!(
        "mode {index} t={time}: branch {} of {} by {how}, reading [{}]; first equation `{first}`",
        taken + 1,
        conditional.branches.len(),
        read.join(", ")
    )
}

/// A mode condition as it reads where a mode is chosen: `pre(x)` is `x`.
///
/// A mode is settled where the run starts or where an event has
/// finished iterating, and at both points what a variable was before
/// the event and what it is are one number - at the start because the
/// start is what `pre` reads there, after an event because the
/// iteration stops only when nothing moves. A tank writes `if
/// pre(ports_m_flow_out[i]) then ports[i].m_flow = 0; ...`, and asked
/// as it stood the condition was a call the evaluator had never heard
/// of. The run still watches the condition as written, `$pre` and all.
fn pre_as_now(condition: &Expr) -> Expr {
    match condition {
        Expr::Call(name, args) if name == "pre" && args.len() == 1 => args[0].clone(),
        other => other.map_children(&mut |child| pre_as_now(child)),
    }
}

/// Whether a mode condition naming `pre` is asked as written, and
/// refused, as it was before. `OXIDELICA_PRE_IN_MODES_OFF` keeps the
/// old reading, so that one binary gives both numbers.
fn pre_in_modes_refused() -> bool {
    std::env::var_os("OXIDELICA_PRE_IN_MODES_OFF").is_some()
}

#[cfg(test)]
mod held_tests {
    use super::held_at_start;
    use crate::*;
    use oxidelica_parser::BinOp;

    fn r(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    fn bin(op: BinOp, a: Expr, b: Expr) -> Expr {
        Expr::Bin(op, std::sync::Arc::new(a), std::sync::Arc::new(b))
    }

    /// A derivative name earlier reductions made has no start, and the
    /// equation defining it gives it one - read in whatever order the
    /// definitions come, since one may read another written later.
    /// What has a start keeps it, what reads a name nothing holds gets
    /// nothing, and a value that is not finite is not a value.
    #[test]
    fn the_names_without_a_start_are_given_what_their_equations_work_out_to() {
        let start: HashMap<String, f64> = [("x".to_string(), 2.0), ("kept".to_string(), 7.0)]
            .into_iter()
            .collect();
        let defining = vec![
            // Reads `der(x)`, which is defined only below.
            (
                "der(v)".to_string(),
                bin(BinOp::Add, r("der(x)"), Expr::Number(1.0)),
                0,
            ),
            (
                "der(x)".to_string(),
                bin(BinOp::Mul, r("x"), Expr::Number(3.0)),
                1,
            ),
            ("kept".to_string(), Expr::Number(-1.0), 2),
            ("lost".to_string(), r("nobody"), 3),
            (
                "infinite".to_string(),
                bin(
                    BinOp::Div,
                    Expr::Number(1.0),
                    bin(BinOp::Sub, r("x"), r("x")),
                ),
                4,
            ),
        ];
        let defining: Vec<(String, std::sync::Arc<Expr>, usize)> = defining
            .into_iter()
            .map(|(name, expr, source)| (name, std::sync::Arc::new(expr), source))
            .collect();
        let held = held_at_start(&start, &defining, 0.0, &HashMap::new());
        assert_eq!(held.get("der(x)"), Some(&6.0));
        assert_eq!(held.get("der(v)"), Some(&7.0));
        assert_eq!(held.get("kept"), Some(&7.0));
        assert_eq!(held.get("lost"), None);
        assert_eq!(held.get("infinite"), None);
        assert_eq!(held.len(), 4);
    }
}

#[cfg(test)]
mod tie_tests {
    use super::{
        drop_the_unbordered, drop_the_undetermined, prefer_the_fresh, reads_behind,
        relative_weight, zero_forgets_an_unknown,
    };
    use oxidelica_parser::{BinOp, Expr};
    use std::collections::HashMap;
    use std::sync::Arc;

    #[test]
    fn a_through_weight_is_read_for_the_candidates_own_size() {
        // SMPM_Braking at t = 9e-4: the stator current weighs 1.0 per
        // ampere at 88.52 A, the rotor angle 6.99 per radian at 0.1413
        // rad (the probe printed 88.52 and 0.987 read relatively).
        let current = relative_weight(1.0, Some(-88.52));
        let angle = relative_weight(6.986, Some(0.1413));
        assert!(current > angle * 10.0, "{current} against {angle}");
        // A size not known is no zero: the slope stands.
        assert_eq!(relative_weight(6.986, None), 6.986);
        assert_eq!(relative_weight(6.986, Some(f64::NAN)), 6.986);
    }

    #[test]
    fn a_fold_to_zero_does_not_forget_an_unvalued_unknown() {
        // `V_m.im = (2/pi)*N.im*i` with `N.im` a zero parameter: the
        // winding current `i` is an unknown nothing has valued, so the
        // candidate keeps its definition rather than becoming 0.
        let unknowns: std::collections::HashSet<&str> = ["i"].into_iter().collect();
        let reads = vec!["N.im".to_string(), "i".to_string()];
        let mut known = HashMap::new();
        assert!(zero_forgets_an_unknown(0.0, &reads, &unknowns, &known));
        // A nonzero fold forgets nothing it was not already given.
        assert!(!zero_forgets_an_unknown(2.0, &reads, &unknowns, &known));
        // Once the current itself has been folded, the zero is honest.
        known.insert("i".to_string(), 0.0);
        assert!(!zero_forgets_an_unknown(0.0, &reads, &unknowns, &known));
        // Parameters alone are no unknowns.
        let only_params = vec!["N.im".to_string()];
        assert!(!zero_forgets_an_unknown(
            0.0,
            &only_params,
            &unknowns,
            &HashMap::new()
        ));
    }

    #[test]
    fn an_open_tie_prefers_what_no_earlier_reduction_weighed() {
        let before = |name: &str| name != "ex";
        assert_eq!(
            prefer_the_fresh(names(&["re", "ex", "cage"]), before),
            names(&["ex"])
        );
        let all_old = |_: &str| true;
        assert_eq!(
            prefer_the_fresh(names(&["re", "cage"]), all_old),
            names(&["re", "cage"])
        );
    }

    #[test]
    fn a_bordered_tie_keeps_the_determined_and_leaves_a_blind_one_whole() {
        let verdict = |name: &str| Some(name != "im");
        assert_eq!(
            drop_the_unbordered(names(&["im", "re", "ex"]), verdict),
            names(&["re", "ex"])
        );
        let blind = |name: &str| if name == "re" { None } else { Some(false) };
        assert_eq!(
            drop_the_unbordered(names(&["im", "re"]), blind),
            names(&["im", "re"])
        );
        let none = |_: &str| Some(false);
        assert_eq!(drop_the_unbordered(names(&["im"]), none), names(&["im"]));
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_tie_keeps_only_what_the_constraint_determines() {
        let weights = |name: &str| match name {
            "z" => Some(-3.0),
            "a" => Some(0.0),
            _ => Some(2e-15),
        };
        assert_eq!(
            drop_the_undetermined(names(&["z", "b", "a"]), weights),
            names(&["z"])
        );
    }

    #[test]
    fn a_tie_is_left_whole_where_a_weight_is_not_known_or_none_is_above_zero() {
        let unknown = |name: &str| if name == "b" { None } else { Some(1.0) };
        assert_eq!(
            drop_the_undetermined(names(&["a", "b"]), unknown),
            names(&["a", "b"])
        );
        let nothing = |_: &str| Some(0.0);
        assert_eq!(
            drop_the_undetermined(names(&["a", "b"]), nothing),
            names(&["a", "b"])
        );
    }

    // The two tests below pin the cutoff itself, which nothing pinned
    // before: `cargo mutants` turned the `>` into `>=` and the `*` into
    // `/` in this filter and the whole suite stayed green, so the factor
    // and the comparison were free to drift. Each test holds one half of
    // what the doc above promises - "a millionth of the heaviest or
    // less" - and each is chosen so that only its own half can fail it.

    #[test]
    fn a_weight_at_exactly_a_millionth_of_the_heaviest_is_zero_and_goes() {
        // The doc says "or less", so the candidate sitting exactly on the
        // cutoff is dropped, not kept. The heaviest is one, which makes
        // the cutoff `1e-6 * 1.0` - exact in binary, the same value as the
        // literal - so the boundary is a real boundary and not a rounding.
        let on_the_cutoff = |name: &str| match name {
            "one" => Some(1.0),
            _ => Some(1e-6),
        };
        assert_eq!(
            drop_the_undetermined(names(&["one", "edge"]), on_the_cutoff),
            names(&["one"])
        );
    }

    #[test]
    fn the_millionth_is_of_the_heaviest_so_the_cutoff_scales_with_it() {
        // A thousand-fold heaviest puts the cutoff at a thousandth, so a
        // weight of a millionth is rounding beside it and goes. Said the
        // other way: the millionth is a share of the heaviest, not a floor
        // that the heaviest divides - with the heaviest at one the two
        // readings agree, which is why the case above cannot catch this.
        let far_from_one = |name: &str| match name {
            "heavy" => Some(1000.0),
            _ => Some(1e-6),
        };
        assert_eq!(
            drop_the_undetermined(names(&["heavy", "small"]), far_from_one),
            names(&["heavy"])
        );
    }

    /// What `reads_behind` promises, asserted on it rather than through
    /// one of the walks. Both walks in `choose_the_victim` were routed
    /// onto it in one step, and three of its four properties are silent
    /// in the code: that the implicit arm reads *both* sides, that an
    /// explicit definition wins over an implicit equation for the same
    /// name, and that a name nothing defines is an empty answer rather
    /// than a refusal.
    ///
    /// The order matters and is the fourth: the walks push this answer
    /// onto a queue, and the order names come off it decides which of
    /// two equally sensitive states is demoted. So the answer is
    /// asserted as a sequence and not as a set. Watched: reading only
    /// `l` of the implicit pair gives `["flux"]`, and swapping the two
    /// arms gives `["x", "y"]` for the name defined twice.
    #[test]
    fn a_names_definition_is_read_explicit_first_and_both_sides_of_an_implicit() {
        let plus = |l: &str, r: &str| {
            Expr::Bin(
                BinOp::Add,
                Arc::new(Expr::Ref(l.to_string())),
                Arc::new(Expr::Ref(r.to_string())),
            )
        };
        let mut alg: HashMap<String, Expr> = HashMap::new();
        alg.insert("u".to_string(), plus("two", "x"));
        alg.insert("both".to_string(), Expr::Ref("explicit".to_string()));
        let mut implicit: HashMap<String, (Expr, Expr)> = HashMap::new();
        implicit.insert(
            "current".to_string(),
            (Expr::Ref("flux".to_string()), plus("r", "i")),
        );
        implicit.insert(
            "both".to_string(),
            (Expr::Ref("x".to_string()), Expr::Ref("y".to_string())),
        );

        assert_eq!(
            reads_behind("u", &alg, &implicit),
            vec!["two", "x"],
            "an explicit definition, in the order it is written"
        );
        assert_eq!(
            reads_behind("current", &alg, &implicit),
            vec!["flux", "r", "i"],
            "both sides of the implicit equation, left before right"
        );
        assert_eq!(
            reads_behind("both", &alg, &implicit),
            vec!["explicit"],
            "defined twice: the explicit definition answers and the \
             implicit equation is not consulted"
        );
        assert!(
            reads_behind("stranger", &alg, &implicit).is_empty(),
            "nothing defines it, so the walk has nowhere to go from it"
        );
    }
}

#[cfg(test)]
mod implied_row_tests {
    use super::{implied_row_said, row_follows_from_aliases};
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
        use super::highest_derivative_order as order;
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
mod supply_once_tests {
    use super::{reads_dependent_rows, refuses_a_repeat_supply, supply_once_reading};

    /// The chain is the default: nothing said is `=5`, both rules on,
    /// and `=0` is the one value that takes both back.
    #[test]
    fn the_chain_is_on_unless_said_otherwise() {
        let unset = supply_once_reading(None);
        assert!(refuses_a_repeat_supply(&unset), "ledger by default");
        assert!(reads_dependent_rows(&unset), "dependence by default");
        let off = supply_once_reading(Some("0"));
        assert!(!refuses_a_repeat_supply(&off));
        assert!(!reads_dependent_rows(&off));
    }

    /// `=5` is both rules, the ledger's and the dependence check's, and
    /// the values before it keep meaning what they meant: `=4` reads
    /// dependence and lets a literal repeat through, `=1` and `=2` the
    /// other way round, and nothing set is neither.
    ///
    /// That the ledger answers first is the order of the walk itself -
    /// a repeat returns from the supply loop before the member's rows
    /// are put to the check - and no model small enough to stand here
    /// tells the order apart from the union; the corpus pair is its
    /// judge (docs/ANALYSIS.md, m408).
    #[test]
    fn five_is_the_ledger_and_the_dependence_check_together() {
        for (said, repeat, dependent) in [
            ("", false, false),
            ("0", false, false),
            ("1", true, false),
            ("2", true, false),
            ("4", false, true),
            ("5", true, true),
        ] {
            assert_eq!(
                refuses_a_repeat_supply(said),
                repeat,
                "ledger under {said:?}"
            );
            assert_eq!(
                reads_dependent_rows(said),
                dependent,
                "dependence under {said:?}"
            );
        }
    }
}

#[cfg(test)]
mod watched_order_tests {
    use super::{collect_relations, what_the_run_watches};
    use crate::*;
    use oxidelica_parser::RelOp;

    /// One relation in each of forty derivatives, collected from maps
    /// built afresh: the indicators come out in the order of the
    /// states' names however each map happens to be seeded, so two
    /// runs of one model watch the same list in the same order.
    #[test]
    fn the_indicators_do_not_follow_the_seed_of_a_map() {
        let names: Vec<String> = (0..40).map(|k| format!("x{k:02}")).collect();
        let relation = |name: &String| {
            Expr::Rel(
                RelOp::Lt,
                std::sync::Arc::new(Expr::Ref(name.clone())),
                std::sync::Arc::new(Expr::Number(1.0)),
            )
        };
        let watched = || {
            let state_rhs: HashMap<String, Expr> = names
                .iter()
                .map(|name| (name.clone(), relation(name)))
                .collect();
            what_the_run_watches(&[], &[], &state_rhs, &[], &[])
        };
        let mut wanted = Vec::new();
        for name in &names {
            collect_relations(&relation(name), &mut wanted);
        }
        assert_eq!(wanted.len(), names.len());
        for _ in 0..8 {
            assert_eq!(format!("{:?}", watched()), format!("{wanted:?}"));
        }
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
        let zero: HashMap<String, f64> = [("e".to_string(), 0.0)].into_iter().collect();
        assert!(!for_the_theorem(&lhs, &rhs, "T", &zero));

        let one: HashMap<String, f64> = [("e".to_string(), 1.0)].into_iter().collect();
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
mod mode_trail_tests {
    use super::{trail_mode, Fixpoint};
    use oxidelica_parser::parse_model;
    use std::collections::{HashMap, HashSet};

    /// The smallest shape of `TestTankWithTopPorts`'s wall: a mode
    /// condition read through a definition whose input comes over an
    /// alias, `h = h2`, which the definitions are followed the other
    /// way along. The trail has to say that the choice was made on a
    /// zero nobody wrote, and has to say nothing of the kind once a
    /// definition has reached the input.
    const ALIAS: &str = "model A Real h; Real h2; Real x(start = 1, fixed = true); Real y; \
        Boolean above; equation h = 9; h = h2; above = x >= h2; der(x) = 0; \
        if above then y = 1; else y = 2; end if; end A;";

    fn line(defined: &[&str]) -> String {
        let model = parse_model(ALIAS).unwrap();
        assert_eq!(model.conditional.len(), 1, "the `if` is left to the run");
        let env: HashMap<String, f64> = [("above", 1.0), ("h2", 0.0), ("x", 1.0)]
            .into_iter()
            .map(|(n, v)| (n.to_string(), v))
            .collect();
        let unwritten: HashSet<String> = ["h2".to_string()].into_iter().collect();
        let defined: HashSet<String> = defined.iter().map(|n| (*n).to_string()).collect();
        let unasked = HashMap::new();
        trail_mode(
            0,
            &model.conditional[0],
            0,
            &Fixpoint {
                model: &model,
                env: &env,
                unasked: &unasked,
                defined: &defined,
                unwritten: &unwritten,
            },
            0.0,
        )
    }

    #[test]
    fn a_mode_chosen_on_an_unwritten_zero_says_so() {
        let said = line(&["above"]);
        assert!(said.contains("branch 1 of 2 by `above`"), "{said}");
        assert!(
            said.contains("above = 1 (from h2 at a zero nobody wrote"),
            "{said}"
        );
        assert!(said.contains("first equation `y = 1`"), "{said}");
    }

    #[test]
    fn a_mode_chosen_on_a_reached_input_says_nothing_of_a_zero() {
        let said = line(&["above", "h2"]);
        assert!(!said.contains("nobody wrote"), "{said}");
    }
}

#[cfg(test)]
mod zero_if_tests {
    use super::zero_throughout_with;
    use crate::*;
    use oxidelica_parser::BinOp;
    use std::collections::HashSet;

    fn r(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    fn cond(a: Expr, b: Expr) -> Expr {
        Expr::If(
            std::sync::Arc::new(r("c")),
            std::sync::Arc::new(a),
            std::sync::Arc::new(b),
        )
    }

    fn div(a: Expr, b: Expr) -> Expr {
        Expr::Bin(BinOp::Div, std::sync::Arc::new(a), std::sync::Arc::new(b))
    }

    /// A conditional with zero on both branches is zero with the rule
    /// whatever its condition, one with a live branch is not, and the
    /// old reading (`OXIDELICA_NO_ZERO_IF`) knows no such rule.
    #[test]
    fn a_conditional_zero_on_both_branches_is_zero_throughout() {
        let params: HashMap<String, f64> = [("c0".to_string(), 0.0)].into_iter().collect();
        let zeros: HashSet<String> = ["z".to_string()].into_iter().collect();
        let both = cond(Expr::Number(0.0), r("c0"));
        let live = cond(r("z"), r("x"));
        assert!(zero_throughout_with(&both, &params, &zeros, true));
        assert!(!zero_throughout_with(&both, &params, &zeros, false));
        assert!(!zero_throughout_with(&live, &params, &zeros, true));
    }

    /// `0/0` is no number: a denominator the walk reads as zero keeps
    /// the quotient from being called zero, whether the zero comes
    /// through a conditional or through a product of a zero variable.
    #[test]
    fn a_denominator_that_is_zero_throughout_does_not_quench() {
        let params = HashMap::new();
        let zeros: HashSet<String> = ["z".to_string()].into_iter().collect();
        let by_if = div(r("z"), cond(Expr::Number(0.0), Expr::Number(0.0)));
        let by_product = div(
            r("z"),
            Expr::Bin(
                BinOp::Mul,
                std::sync::Arc::new(r("z")),
                std::sync::Arc::new(Expr::Number(2.0)),
            ),
        );
        let live = div(r("z"), r("x"));
        assert!(!zero_throughout_with(&by_if, &params, &zeros, true));
        assert!(!zero_throughout_with(&by_product, &params, &zeros, true));
        assert!(zero_throughout_with(&live, &params, &zeros, true));
    }

    /// A guard written over parameters alone picks its branch, so the
    /// dead branch's `0/0` does not keep a junction capacitance from
    /// being zero (the Spice3 inverters' `cBD`). A guard that names
    /// anything that moves - here `v`, zero at the start - picks
    /// nothing, and the live branch keeps the name out of the zeros.
    #[test]
    fn a_guard_of_parameters_alone_picks_its_branch() {
        use oxidelica_parser::RelOp;
        let params: HashMap<String, f64> = [("given".to_string(), 1.0), ("f".to_string(), 0.0)]
            .into_iter()
            .collect();
        let zeros = HashSet::new();
        let dead = div(r("f"), r("f"));
        let by_params = Expr::If(
            std::sync::Arc::new(Expr::Not(std::sync::Arc::new(Expr::Rel(
                RelOp::Gt,
                std::sync::Arc::new(r("given")),
                std::sync::Arc::new(Expr::Number(0.5)),
            )))),
            std::sync::Arc::new(dead.clone()),
            std::sync::Arc::new(Expr::Number(0.0)),
        );
        assert!(zero_throughout_with(&by_params, &params, &zeros, true));
        let by_state = Expr::If(
            std::sync::Arc::new(Expr::Rel(
                RelOp::Gt,
                std::sync::Arc::new(r("v")),
                std::sync::Arc::new(Expr::Number(0.5)),
            )),
            std::sync::Arc::new(r("v")),
            std::sync::Arc::new(Expr::Number(0.0)),
        );
        assert!(!zero_throughout_with(&by_state, &params, &zeros, true));
    }
}

#[cfg(test)]
mod attempt_order_tests {
    use super::{attempt_order, MAX_SINGULAR_ATTEMPTS};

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

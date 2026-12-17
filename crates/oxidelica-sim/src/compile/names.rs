//! Reading the names out of an equation, and saying what each of them
//! is: a state, an algebraic unknown, or neither.
//!
//! Three of the answers here differ only in the order they come back
//! in, and the doc of each says why that is not cosmetic.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! the names the planning stages read and one import in a test that
//! also covers a helper left behind.

use crate::*;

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
pub(in crate::compile) fn names_as_written<'a>(
    lhs: &'a Expr,
    rhs: &'a Expr,
    into: &mut Vec<&'a str>,
) {
    into.clear();
    lhs.collect_refs(into);
    rhs.collect_refs(into);
}

/// The names both sides of an equation mention, sorted and each once.
pub(in crate::compile) fn names_once_each<'a>(lhs: &'a Expr, rhs: &'a Expr) -> Vec<&'a str> {
    let mut named = Vec::new();
    names_as_written(lhs, rhs, &mut named);
    named.sort_unstable();
    named.dedup();
    named
}

/// The names one expression mentions, sorted and each once. For both
/// sides of an equation the answer is `names_once_each`.
pub(in crate::compile) fn names_once(expr: &Expr) -> Vec<&str> {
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
pub(in crate::compile) fn slots_read_by_name<'a>(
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
    use super::{names_as_written, names_once, names_once_each, slots_read_by_name};
    // `names_read` is the fifth function this module asserts about, and it
    // reads a table of slots rather than an equation, so it lives with the
    // parameters whose values that table holds.
    use crate::compile::params::evaluate::names_read;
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
pub(in crate::compile) struct NameIndex<'a> {
    state: HashMap<&'a str, usize>,
    algebraic: HashMap<&'a str, usize>,
}

impl<'a> NameIndex<'a> {
    /// The names of the states and of the algebraic variables, each
    /// against its own position in the list it came from.
    pub(in crate::compile) fn of(states: &'a [String], algebraics: &'a [String]) -> NameIndex<'a> {
        NameIndex {
            state: states.iter().map(|s| s.as_str()).zip(0..).collect(),
            algebraic: algebraics.iter().map(|a| a.as_str()).zip(0..).collect(),
        }
    }
}

/// The states one expression reaches, directly or through the algebraic
/// variables it names.
pub(in crate::compile) fn reached_by(
    expr: &Expr,
    out: &mut [bool],
    through: &[Option<Vec<bool>>],
    named: &NameIndex,
) {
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

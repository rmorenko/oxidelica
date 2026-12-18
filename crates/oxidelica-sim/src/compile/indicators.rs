//! The event indicators a run watches, and the collection of the
//! relations they are made of.
//!
//! Moved out of `compile.rs` unchanged. It first stood alone in a
//! directory named `events`, which gave the crate a second module of
//! that name beside `src/events.rs`; it was lifted to stand beside the
//! other stages of a compile, and nothing in it changed on the way.

use crate::*;

/// One event indicator per relation anywhere in the model: the run
/// steps onto each of them rather than through it.
///
/// The condition of a run-time `if` belongs here even though the
/// branch it chose may not mention it: the step has to land on the
/// switch, or the mode would change somewhere inside a step that was
/// taken under the old one.
///
/// Moved out of `compile_at` unchanged.
pub(in crate::compile) fn what_the_run_watches(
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

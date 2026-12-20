//! What the plan knows about derivatives: substituting `der(x)` for the
//! right-hand side that defines it, which states an equation reaches
//! through the algebraic variables it names, and the sparsity that
//! follows for the Jacobian.
//!
//! The starts a block's names hold at its first residual are here too,
//! because what a derivative substitutes to depends on them.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! three names and two fields, one import in the test module that
//! travels along, and the order of the last two blocks: a test module
//! has to end the file.

use crate::compile::names::{reached_by, NameIndex};
use crate::*;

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
pub(in crate::compile) fn values_at_starts(
    known: &crate::compile::FxMap<String, f64>,
    bodies: &HashMap<&str, &Expr>,
    zero_start: &[&str],
) -> crate::compile::FxMap<String, f64> {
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
pub(in crate::compile) fn at_the_start<'a>(
    vars: &'a crate::compile::FxMap<String, f64>,
    programs: &'a HashMap<String, ClassDef>,
) -> EvalCtx<'a> {
    EvalCtx {
        vars,
        time: 0.0,
        programs: Some(programs),
        depth: 0,
    }
}

/// Fold every body whose names are all numbers, to a fixpoint.
fn fold_bodies(table: &mut crate::compile::FxMap<String, f64>, bodies: &HashMap<&str, &Expr>) {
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
pub(in crate::compile) struct Starts<'a> {
    /// Whether an algebraic unknown's declared start is zero.
    pub(in crate::compile) at_zero: &'a dyn Fn(&str) -> bool,
    /// Each state against the value it begins the run at.
    pub(in crate::compile) states: &'a crate::compile::FxMap<String, f64>,
}

#[cfg(test)]
mod start_context_tests {
    use super::at_the_start;
    // `eval` and `EvalCtx` belong to the crate, not to this module.
    use crate::{eval, EvalCtx};
    use oxidelica_parser::{BinOp, ClassDef, Expr};
    use std::collections::HashMap;
    use std::sync::Arc;

    /// Each of the four fields says something, and the test fails on any
    /// one of them: a start is read before time moves, before anything
    /// has been walked, with the bodies offered rather than withheld,
    /// over the names handed in.
    #[test]
    fn the_start_context_offers_the_bodies_at_no_time_and_no_depth() {
        let vars = FromIterator::from_iter([("a".to_string(), 2.0)]);
        let programs: HashMap<String, ClassDef> = Default::default();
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
        let vars = FromIterator::from_iter([("a".to_string(), 0.1)]);
        let programs: HashMap<String, ClassDef> = Default::default();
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

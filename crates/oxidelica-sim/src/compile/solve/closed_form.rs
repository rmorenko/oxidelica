//! Solving one equation for one name without iterating: the rules
//! that rearrange an equation, and the list surgery a solve that
//! leaves a row out needs.
//!
//! Moved out of `compile.rs` unchanged.

use crate::*;

/// A list with the entries at `skip` left out, or the whole of it.
pub(in crate::compile) fn without_row<T: Clone>(all: &[T], skip: &[usize]) -> Vec<T> {
    all.iter()
        .enumerate()
        .filter(|(index, _)| !skip.contains(index))
        .map(|(_, item)| item.clone())
        .collect()
}

/// The reciprocal solution, behind the switch that lets one binary
/// produce both numbers.
///
/// Two numbers are comparable only if the same binary produced them,
/// so the rule that widens what can be solved is asked for rather
/// than compiled in, and a corpus run with the switch set is the
/// before to the run without it.
pub(in crate::compile) fn reciprocal_solution(
    lhs: &Expr,
    rhs: &Expr,
    name: &str,
    known: &crate::compile::FxMap<String, f64>,
) -> Option<Expr> {
    if std::env::var_os("OXIDELICA_NO_RECIPROCAL").is_some() {
        return None;
    }
    crate::symbolic::solve_reciprocal_known(lhs, rhs, name, known)
}

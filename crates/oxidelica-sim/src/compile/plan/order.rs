//! Laying the algebraic layer out in the order a run evaluates it.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! the one name it holds.

use crate::compile::plan::derivatives::{values_at_starts, Starts};
// The probe this calls behind an environment switch is read where the
// other switches are.
use crate::compile::limits::probe_mode_conditions;
use crate::compile::solve::closed_form::reciprocal_solution;
use crate::*;

/// The order a run evaluates the algebraic layer in.
///
/// An equation that can be solved for its own unknown on its own is an
/// explicit assignment, and those go first in dependency order. What
/// is left is cyclic and becomes one torn block: inside it the
/// equations that can still be solved explicitly are evaluated in
/// order, and Newton iterates only on the few that cannot - which
/// keeps the Jacobian small.
pub(in crate::compile) fn build_plan(
    unknowns: &[String],
    algebraic_eqs: &[(Expr, Expr)],
    matched_var: &[usize],
    eq_vars: &[Vec<usize>],
    n_alg: usize,
    known: &crate::compile::FxMap<String, f64>,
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
                let empty: crate::compile::FxMap<String, f64> = crate::compile::FxMap::default();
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

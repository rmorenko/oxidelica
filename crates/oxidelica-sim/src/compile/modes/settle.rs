//! Settling which mode the model is in before the structure is read:
//! what every `pre` of a discrete stands for, and whether the names the
//! equations use are names the model declared.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! two names.

use crate::compile::modes::trail::{
    mode_aliases_both_ways, mode_trail, pre_as_now, pre_in_modes_refused, trail_mode, Fixpoint,
};
// One of the tables the present compile keeps, read by three stages
// besides this one, so it stays where every reader can see it.
use crate::compile::UNWRITTEN;
use crate::*;

/// Every name the equations use must be one the model declared.
pub(in crate::compile) fn check_references(
    state_rhs: &HashMap<String, Expr>,
    algebraic_eqs: &[(Expr, Expr)],
    continuous: &[&str],
    params: &crate::compile::FxMap<String, f64>,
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
pub(in crate::compile) fn settle_modes(
    model: &Model,
    start_env: &crate::compile::FxMap<String, f64>,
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
    start_env: &crate::compile::FxMap<String, f64>,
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

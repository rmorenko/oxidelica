//! Which state a constraint demotes when the reduction has to give one
//! up.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of the
//! one name it holds.

use crate::compile::discrete::layer::{
    state_select_always_kept, state_select_decides, state_select_of,
};
use crate::compile::reduce::ties::{
    derivatives_at_reduction, drop_the_unbordered, drop_the_undetermined, held_at_start,
    prefer_the_fresh, reads_behind, relative_weight, through_weight_relative, tie_bordered,
    tie_drops_the_undetermined, tie_fresh,
};
// Two switches of the retreat and the two tables it keeps, read here but
// belonging with the matching that sets them.
use crate::compile::reduce::matching::{probing_victims, retreat_enabled};
use crate::compile::{REFUSED_VICTIMS, RETREAT_TO};
use crate::*;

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
pub(in crate::compile) fn choose_the_victim(
    residual: &Expr,
    lhs: &Expr,
    rhs: &Expr,
    states: &[String],
    alg_defs: &HashMap<String, Expr>,
    implicit_defs: &HashMap<String, (Expr, Expr)>,
    companions: &[String],
    start_env: &crate::compile::FxMap<String, f64>,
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
    // At a re-selection the per-name weights are read at the start, and
    // a current that is identically zero there - the zero sequence of a
    // machine in an open star - weighs nothing however much the row
    // determines it. `starpoint.i = 0` stands in for `3*lszero.i = 0`,
    // and still `lssigma.i_[1]` at 305 took it over `lszero.i` at 0,
    // leaving the zero sequence a state the star then held twice. So
    // where the bordered system says which candidates the row
    // determines, the others stand aside before any weight is read. A
    // verdict that cannot be read leaves the candidates as they were.
    let candidates = if resuming && resume_bordered() && !through.is_empty() && candidates.len() > 1
    {
        let held = held_at_start(start_env, defining, at_time, programs);
        drop_the_unbordered(candidates, |name| {
            crate::sensitivity::bordered_determines(residual, name, &cone, &held, at_time, programs)
        })
    } else {
        candidates
    };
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

/// The rule above, on by default: `OXIDELICA_NO_RESUME_BORDERED=1`
/// turns it off.
fn resume_bordered() -> bool {
    std::env::var_os("OXIDELICA_NO_RESUME_BORDERED").is_none()
}

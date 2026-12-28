//! Solving the initialisation: matching the conditions a model states
//! to the names they fix, checking that each torn block is regular, and
//! iterating the system the two make.
//!
//! Moved out of `compile.rs` unchanged.

use crate::compile::indicators::names_time;
use crate::compile::init::newton::{
    expression_text, parameter_conditions_open, redundant_init_off, surplus_init_open, NewtonAnswer,
};
use crate::compile::names::{names_as_written, names_once, reached_by, NameIndex};
use crate::compile::plan::derivatives::{
    states_behind_algebraics, substitute_derivatives_with, Worked,
};
use crate::compile::reduce::matching::{
    pair_lost_enabled, pair_written_coarse_enabled, reach_enabled, try_match,
};
use crate::compile::solve::closed_form::without_row;
// The ceilings and switches of the initialisation stay with the other
// limits.
use crate::compile::limits::{
    fixed_start_tolerance, init_domain_halving_off, steady_on_balances_off, steady_on_computed,
    swapped_row_skip_off, INIT_DOMAIN_HALVINGS, INIT_SCALED_FALL, INIT_SCALED_ITERATIONS,
    INIT_STEADY_HALVINGS, INIT_STOOD_STILL, INIT_TIGHT_BLOCKS,
};
// The counter the initialisation keeps for one test exists only where
// that test does.
#[cfg(test)]
use crate::compile::INIT_DERIVATIVES_WORKED;
use crate::*;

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

    /// The discrete definitions asked again at the point a refusal left,
    /// before the check above gives its refusal.
    ///
    /// The check runs before any event, so a block reads every discrete
    /// value at its template - a switch open, a flag false - which is a
    /// mode the model need not stand in at t = 0 at all. An ideal switch
    /// closed by a step at `startTime = 0` is singular open with `Goff =
    /// 0` and regular closed, and the run's own first event closes it:
    /// `SMEE_DOL` and `SMEE_Rectifier` were refused here for the mode
    /// they never solve in. So the definitions are asked where the
    /// refusal left the values and the plan is asked again, at most
    /// `len + 1` rounds, the same re-ask the event iteration makes at a
    /// refused block (`events.rs`, `refused_reask_off`). A round that
    /// moves nothing ends it, and the refusal then stands as before.
    /// `OXIDELICA_NO_START_SWITCH_REASK=1` keeps the old order, so that
    /// one binary gives both numbers.
    fn reask_switches_at_start(&self, values: &mut [f64], why: SimError) -> Result<(), SimError> {
        if std::env::var_os("OXIDELICA_NO_START_SWITCH_REASK").is_some() {
            return Err(why);
        }
        let mut why = why;
        for _ in 0..=self.discrete_definitions.len() {
            let mut moved = false;
            for (slot, code) in &self.discrete_definitions {
                let new = code.run(values, 0.0);
                if values[*slot] != new && !(values[*slot].is_nan() && new.is_nan()) {
                    values[*slot] = new;
                    moved = true;
                }
            }
            if !moved {
                return Err(why);
            }
            match self.solve_plan_once(values) {
                Ok(()) => return Ok(()),
                Err(again) => why = again,
            }
        }
        Err(why)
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
            let again = if crate::events::initial_order_off() || !wrote {
                Err(why)
            } else {
                self.solve_plan_once(&mut values)
            };
            if let Err(why) = again {
                self.reask_switches_at_start(&mut values, why)?;
            }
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
        let params: crate::compile::FxMap<String, f64> = self.parameters.iter().cloned().collect();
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
                        return err(INIT_STOOD_STILL.to_string());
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
            err(INIT_STOOD_STILL.to_string())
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
            let (last_values, last_derivatives, last_alg) = (
                held_values.clone(),
                held_derivatives.clone(),
                held_alg.clone(),
            );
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
            // Where both roads stand still, the inner blocks may be what
            // holds them. A block takes a pressure of 1e7 Pa as solved at
            // 1e-3 Pa, and in `LumpedPipeInitialization` the energy
            // balance of the volume beside it is then left at 0.1 W where
            // the start asks for 7e-5: the outer Newton stays on that
            // residual for fifty iterations without moving it. So the
            // plain road is taken once more with the blocks solved
            // closer, and only after both refused for want of
            // convergence: a start found today is found the same way.
            // `OXIDELICA_NO_INIT_TIGHT_BLOCKS` closes the road, so that
            // one binary gives both numbers.
            let stood_still = plain
                .as_ref()
                .is_err_and(|SimError(why, _)| why == INIT_STOOD_STILL);
            // A model without an implicit block has nothing to solve closer.
            let has_block = || {
                self.stages
                    .iter()
                    .any(|stage| matches!(stage, AlgStage::Implicit { .. }))
            };
            if stood_still
                && has_block()
                && std::env::var_os("OXIDELICA_NO_INIT_TIGHT_BLOCKS").is_none()
            {
                let mut tried_values = last_values;
                let mut tried_derivatives = last_derivatives;
                let mut tried_alg = last_alg;
                self.block_tightness.set(INIT_TIGHT_BLOCKS);
                let found = newton(
                    y,
                    skip,
                    false,
                    &mut tried_values,
                    &mut tried_derivatives,
                    &mut tried_alg,
                );
                self.block_tightness.set(1.0);
                let _ = self.walked.complaint();
                if let Ok(found) = found {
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

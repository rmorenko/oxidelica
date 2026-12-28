//! The whole of a compile, stage by stage: reading what the equations
//! say, folding what stands still, pairing the structure, reducing the
//! index and handing the result to the plan. What the finished model
//! reports about that work - what one Jacobian costs and what the plan
//! came to, line by line - is here as well, because this is the stage
//! that fills the fields those read.
//!
//! Moved out of `compile.rs` unchanged, apart from the order of the
//! blocks: two test modules have to end the file. A third followed
//! later, for what one Jacobian costs, which no test had read.

use crate::compile::discrete::layer::{discrete_layer, half_pairs_unread, values_at_this_point};
use crate::compile::fold::zeros::{
    all_are_parameters, quench_zero_der, quench_zero_derivatives, quench_zero_var,
    quench_zero_variable_terms, quench_zero_variables, spare_no_elements, zero_variables,
};
use crate::compile::indicators::{
    asks_to_hide, collect_relations, names_time, what_the_run_watches,
};
use crate::compile::init::newton::dependents_of_found;
use crate::compile::modes::settle::{check_references, settle_modes};
use crate::compile::names::{names_as_written, names_once, names_once_each, slots_read_by_name};
use crate::compile::params::evaluate::{
    bound_asserts, der_linear_open, distribute_der, divisors_of, evaluate_parameters, names_read,
    with_transport_equations,
};
use crate::compile::plan::derivatives::{
    at_the_start, jacobian_structure, substitute_derivatives_with, Starts, Worked,
};
use crate::compile::plan::order::build_plan;
use crate::compile::reduce::matching::{
    clocks_at_reduction, partial_sensitivity, probing_victims, unbalanced_because, Reduction,
    SelectionRecord,
};
use crate::compile::reduce::once::reduce_index;
use crate::compile::sort::equations::{derivative_name, split_equations, unknowns_of};
// The two tables the present compile keeps are read where their other
// readers can see them.
use crate::compile::{STATE_SELECT, WHEN_STILL};
use crate::*;

// The three narrowings of the still fold each end the same way: take
// what the fold has folded, throw out the names this narrowing refuses,
// and fold again from nothing - so that no name stays folded on the
// strength of one that has just gone. `MODED` also refuses to ground a
// name on a moded one, which is why what is barred as grounds is a set
// of its own; the two frame narrowings bar nothing.
fn what_still_folds_without(
    folded: &crate::compile::FxMap<String, f64>,
    dropped: &std::collections::HashSet<String>,
    barred_as_grounds: &std::collections::HashSet<String>,
    equations: &[EquationItem],
    params: &mut crate::compile::FxMap<String, f64>,
) -> crate::compile::FxMap<String, f64> {
    for name in folded.keys() {
        params.remove(name);
    }
    let mut kept: crate::compile::FxMap<String, f64> = crate::compile::FxMap::default();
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
    params: &mut crate::compile::FxMap<String, f64>,
    programs: &HashMap<String, ClassDef>,
) -> Result<Vec<EquationItem>, SimError> {
    let mut folded: crate::compile::FxMap<String, f64> = crate::compile::FxMap::default();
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
        fn zero_der(expr: &Expr, folded: &crate::compile::FxMap<String, f64>) -> Expr {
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
    stated: &mut crate::compile::FxMap<String, f64>,
) {
    let mut named: Vec<&str> = Vec::new();
    let stated_before = match defined_discretes.is_empty() {
        true => crate::compile::FxMap::default(),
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
    params: &crate::compile::FxMap<String, f64>,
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
                .collect::<crate::compile::FxMap<String, f64>>(),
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
    let mut stated: crate::compile::FxMap<String, f64> = params.clone();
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
        block_tightness: std::cell::Cell::new(1.0),
        creep: Default::default(),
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

#[cfg(test)]
mod what_still_folds_without_tests {
    use super::*;

    fn named(name: &str) -> Expr {
        Expr::Ref(name.to_string())
    }

    fn set(names: &[&str]) -> std::collections::HashSet<String> {
        names.iter().map(|n| (*n).to_string()).collect()
    }

    fn valued(pairs: &[(&str, f64)]) -> crate::compile::FxMap<String, f64> {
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

#[cfg(test)]
mod jacobian_cost_tests {
    use crate::compile::compile;
    use oxidelica_parser::parse_model;

    /// Ten states in a chain, each reading only its two neighbours, give a
    /// tridiagonal Jacobian, and three groups of columns cover it: no two
    /// columns of a group share a row. The cost is what the CLI reports
    /// beside the number of states, and it is the reason the colouring
    /// exists, so a colouring that fell back to one column per group, or a
    /// report that stopped reading the groups, would both show here.
    #[test]
    fn a_chain_of_ten_states_costs_three_evaluations_per_jacobian() {
        let model = parse_model(
            "model Chain parameter Integer n = 10; Real T[n](each start = 0); \
             equation der(T[1]) = 1 - 2*T[1] + T[2]; \
             for i in 2:n-1 loop der(T[i]) = T[i-1] - 2*T[i] + T[i+1]; end for; \
             der(T[n]) = T[n-1] - 2*T[n]; end Chain;",
        )
        .unwrap();
        let compiled = compile(&model).unwrap();
        assert_eq!(compiled.states.len(), 10);
        assert_eq!(compiled.jacobian_cost(), 3);
    }
}

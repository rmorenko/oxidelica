//! The layer of the model that moves only at events: which names are
//! discrete, what each of them starts at, and what `pre` of each reads
//! before the first event has happened.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! the six names the rest of the planning reads.

use crate::compile::indicators::collect_relations;
// Two tables of the model being compiled that several stages read, so they
// stay where every reader can see them rather than travelling with one.
use crate::compile::{STATE_SELECT, UNWRITTEN};
use crate::*;

/// Whether a tie the weights leave open is decided by what the model
/// said about its states. On by default under the probe;
/// `OXIDELICA_NO_STATE_SELECT=1` leaves it to the walk, as before.
pub(in crate::compile) fn state_select_decides() -> bool {
    std::env::var_os("OXIDELICA_NO_STATE_SELECT").is_none()
}

/// Whether `StateSelect.always` keeps a candidate out of the demotion.
/// `OXIDELICA_NO_STATE_SELECT_ALWAYS=1` lets it be demoted like any.
pub(in crate::compile) fn state_select_always_kept() -> bool {
    std::env::var_os("OXIDELICA_NO_STATE_SELECT_ALWAYS").is_none()
}

/// Whether a preferred position whose velocity is no state has its
/// preference left unread. On by default; `OXIDELICA_NO_HALF_PAIRS=1`
/// reads it like any other.
pub(in crate::compile) fn half_pairs_unread() -> bool {
    std::env::var_os("OXIDELICA_NO_HALF_PAIRS").is_none()
}

/// What a variable said about being a state; default where it said nothing.
pub(in crate::compile) fn state_select_of(name: &str) -> f64 {
    STATE_SELECT.with(|table| table.borrow().get(name).copied().unwrap_or(3.0))
}

/// What every variable stands at, at the point being compiled for.
///
/// A fresh compilation reads the start attributes; a continuation
/// reads the run. The pivot that decides which states to demote works
/// from these numbers, so they have to be the numbers of *here*.
pub(in crate::compile) fn values_at_this_point(
    model: &Model,
    params: &crate::compile::FxMap<String, f64>,
    discretes: &[String],
    discrete_start: &[f64],
    resume: &Option<ResumePoint>,
    programs: &HashMap<String, ClassDef>,
) -> Result<crate::compile::FxMap<String, f64>, SimError> {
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
    crate::compile::FxMap<String, f64>,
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
    known: &crate::compile::FxMap<String, f64>,
    pre_started: &mut crate::compile::FxMap<String, f64>,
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
    let mut now: crate::compile::FxMap<String, f64> = known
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

pub(in crate::compile) fn discrete_layer(
    model: &Model,
    params: &crate::compile::FxMap<String, f64>,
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
    let mut pre_started: crate::compile::FxMap<String, f64> = crate::compile::FxMap::default();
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

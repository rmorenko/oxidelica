//! What a model's parameters and constants come to before the run, and
//! what is read off those values: which asserts state a bound, what a
//! divisor is made of, and the names a condition reads.
//!
//! Moved out of `compile.rs` unchanged, apart from the visibility of
//! seven names.

use crate::compile::fold::zeros::all_are_parameters;
use crate::compile::indicators::names_time;
use crate::compile::names::names_as_written;
use crate::compile::plan::derivatives::at_the_start;
use crate::*;

/// The two boundary equations of every `spatialDistribution`.
///
/// Which end is the inflow depends on the direction, and so does which
/// end reads the profile: going forward, ξ = 0 is where the quantity
/// enters and ξ = 1 is where what entered a unit of `x` ago comes out.
/// Going backward the two swap over, which is why both readings are
/// kept and the condition picks between them.
pub(in crate::compile) fn with_transport_equations(model: &Model) -> Model {
    let mut out = model.clone();
    for (index, transport) in model.transports.iter().enumerate() {
        let pick = |forward: Expr, backward: Expr| {
            Expr::If(
                std::sync::Arc::new(transport.positive.clone()),
                std::sync::Arc::new(forward),
                std::sync::Arc::new(backward),
            )
        };
        let read = |name: String| Expr::Ref(name);
        out.equations.push(EquationItem {
            lhs: Expr::Ref(transport.out0.clone()),
            rhs: pick(
                transport.in0.clone(),
                read(format!("$carried_at_zero{index}")),
            ),
            origin: String::new(),
        });
        out.equations.push(EquationItem {
            lhs: Expr::Ref(transport.out1.clone()),
            rhs: pick(
                read(format!("$carried_at_one{index}")),
                transport.in1.clone(),
            ),
            origin: String::new(),
        });
    }
    out
}

/// The element of a written-out bound that a flat name is held to:
/// `x[2]` takes the second. A name with no subscript, with more than
/// one, or with a subscript that does not choose an element of what
/// was written, is answered with nothing rather than with a guess.
fn element_of<'a>(name: &str, items: &'a [Expr]) -> Option<&'a Expr> {
    let inside = name.strip_suffix(']')?.rsplit_once('[')?.1;
    let which: usize = inside.parse().ok()?;
    items.get(which.checked_sub(1)?)
}

/// Whether a bound is written over a whole array rather than over the
/// one value it is attached to.
fn names_an_array_maker(expr: &Expr) -> bool {
    match expr {
        Expr::Call(name, _) => matches!(name.as_str(), "zeros" | "ones" | "fill"),
        _ => false,
    }
}

/// The names a check reads that the run holds a value for, each once,
/// in the order written. Asked with `existing_slot`, so reading about a
/// name never gives it a place.
pub(in crate::compile) fn names_read(table: &SlotTable, condition: &Expr) -> Vec<(String, Slot)> {
    let mut names = Vec::new();
    condition.collect_refs(&mut names);
    let mut out: Vec<(String, Slot)> = Vec::new();
    for name in names {
        if out.iter().any(|(had, _)| had == name) {
            continue;
        }
        if let Some(slot) = table.existing_slot(name) {
            out.push((name.to_string(), slot));
        }
    }
    out
}

/// The `min` and `max` attributes, as the assertions Modelica says they
/// are. A bound that is settled before the run is already refused by the
/// checker; these are for the values that only a run produces - a level
/// that drains past empty, a temperature that goes below absolute zero.
pub(in crate::compile) fn bound_asserts(model: &Model) -> Vec<(Expr, String)> {
    let mut out = Vec::new();
    for component in &model.components {
        for (bound, op, side) in [
            (&component.min, RelOp::Ge, "below its min of"),
            (&component.max, RelOp::Le, "above its max of"),
        ] {
            let Some(limit) = bound else { continue };
            // A bound written over a whole array - `Ron[m](min =
            // zeros(m))` - is one the flattener leaves standing,
            // since it does not come to a single value. Each element
            // of the array is its own component here, and comparing
            // one of them against the whole array is neither the
            // assertion Modelica means nor something the run can
            // evaluate: the call would reach the code generator as a
            // function nothing knows.
            if names_an_array_maker(limit) {
                continue;
            }
            // A bound written out - `x[3](min = {1, 1, 1})` - is
            // attached to the array as a whole, and each element of
            // that array is its own component here, named `x[2]` as
            // the flat model names it. The bound this element is held
            // to is the matching element of what was written, so the
            // subscript on the name chooses it. Anything else - a
            // matrix, a name whose subscript does not choose - has no
            // one value to compare against, and a comparison against
            // the whole array is not the assertion Modelica means.
            let limit = match limit {
                Expr::Array(items) => match element_of(&component.name, items) {
                    Some(one) => one,
                    None => continue,
                },
                one => one,
            };
            out.push((
                Expr::Rel(
                    op,
                    std::sync::Arc::new(Expr::Ref(component.name.clone())),
                    std::sync::Arc::new(limit.clone()),
                ),
                format!("`{}` went {side} {}", component.name, describe(limit)),
            ));
        }
    }
    out
}

/// A bound as it was written, for the message of the assertion above.
fn describe(expr: &Expr) -> String {
    match expr {
        Expr::Number(value) => format!("{value}"),
        Expr::Neg(inner) => format!("-{}", describe(inner)),
        Expr::Ref(name) => name.clone(),
        _ => "its limit".to_string(),
    }
}

/// Every divisor an expression divides by, as written and compiled,
/// so that a value which comes out not a number can be traced to the
/// quotient that made it rather than left at the name it was stored
/// under.
pub(in crate::compile) fn divisors_of(expr: &Expr, table: &SlotTable) -> Vec<(String, Code)> {
    let mut found: Vec<&Expr> = Vec::new();
    expr.for_each(&mut |e| {
        if let Expr::Bin(oxidelica_parser::BinOp::Div, _, divisor) = e {
            found.push(divisor);
        }
    });
    found
        .into_iter()
        .filter_map(|d| table.compile(d).ok().map(|code| (d.describe(), code)))
        .collect()
}

/// What the parameters came to, the initial equations claimed for
/// them, and the ordinary equations that turned out to define one.
type Parameters = (
    crate::compile::FxMap<String, f64>,
    Vec<usize>,
    Vec<usize>,
    Vec<String>,
);

/// Whether what a parameter is given reads `time` (4.4.4). It was worked
/// out at the start and stayed there, a zero without a word.
/// `OXIDELICA_PARAMETERS_READ_TIME=1` is the old reading.
fn moves_with_time(given: &Expr) -> bool {
    static READ: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let mut found = false;
    given.for_each(&mut |inner| found |= matches!(inner, Expr::Time));
    found && !*READ.get_or_init(|| std::env::var_os("OXIDELICA_PARAMETERS_READ_TIME").is_some())
}

/// Work out the value of every parameter and constant.
///
/// One may be written in terms of another, in any order, so they are
/// evaluated in passes: each pass settles whatever it can, and a pass
/// that settles nothing means what is left refers to itself or to
/// something that is not there.
pub(in crate::compile) fn evaluate_parameters(
    model: &Model,
    programs: &HashMap<String, ClassDef>,
) -> Result<Parameters, SimError> {
    let mut params: crate::compile::FxMap<String, f64> = crate::compile::FxMap::default();
    // What the first round could not settle, kept until the rounds
    // that might settle it have run.
    let mut stuck_on: Option<String> = None;
    let mut pending: Vec<(&str, &Expr)> = Vec::new();
    // The components whose `fixed` was written as an expression, held
    // until the parameters it names have values.
    let mut deferred: Vec<&oxidelica_parser::Component> = Vec::new();
    // The parameters the initialisation settles rather than the
    // declaration, and the initial equations claimed for them.
    let mut unknowns: Vec<&oxidelica_parser::Component> = Vec::new();
    let mut claimed: Vec<usize> = Vec::new();
    // The ordinary equations that turned out to define a parameter.
    let mut defined: Vec<usize> = Vec::new();
    for c in &model.components {
        if matches!(
            c.variability,
            Variability::Parameter | Variability::Constant
        ) {
            // `fixed = false` says the declaration is not where the
            // value comes from - unless it wrote one anyway, and then
            // the declaration wins and the language only asks for a
            // warning. A constant is settled by its declaration
            // whatever it says about `fixed`, since the language does
            // not let a constant be an unknown of anything.
            let asks_the_initialization = c.variability == Variability::Parameter
                && c.fixed == Some(false)
                && c.binding.is_none();
            if asks_the_initialization {
                unknowns.push(c);
                continue;
            }
            // A flag written as an expression - `Av(fixed = CvData ==
            // CvTypes.Av)` - is not known yet, because the names in it
            // are parameters this very round settles. Which side of
            // the question it falls on decides whether the parameter
            // is an unknown of the initialisation or wants a value
            // here, so it is put aside and asked once there is
            // something to ask with.
            if c.variability == Variability::Parameter
                && c.fixed.is_none()
                && c.fixed_expr.is_some()
                && c.binding.is_none()
            {
                deferred.push(c);
                continue;
            }
            if c.binding.as_ref().is_some_and(moves_with_time) {
                return err(format!(
                    "parameter {} is given `time`, and a parameter does not change \
                     while the model runs",
                    c.name
                ));
            }
            match c.binding.as_ref().or(c.start.as_ref()) {
                Some(expr) => pending.push((&c.name, expr)),
                None => return err(format!("parameter {} has no value", c.name)),
            }
        }
    }
    loop {
        let before = pending.len();
        // What the evaluator said about each parameter it could not
        // work out, the last time it was asked. A call that "nothing
        // works out" names the call and not the reason, and the reason
        // is the whole of the question: a body walked to a field read
        // under the wrong spelling and a body walked to a function the
        // run does not know both came out as the same sentence.
        let mut said: Vec<String> = Vec::new();
        pending.retain(
            |(name, expr)| match eval(expr, &at_the_start(&params, programs)) {
                Ok(v) => {
                    params.insert((*name).to_string(), v);
                    false
                }
                Err(why) => {
                    said.push(format!("{name}: {}", why.0));
                    true
                }
            },
        );
        if pending.is_empty() {
            break;
        }
        if pending.len() == before {
            // Which name is missing is the whole of the question, and
            // the list of what could not be worked out does not answer
            // it: every one of them is stuck on the same handful of
            // names, and reading the handful out of the expressions is
            // what a person would otherwise do by eye. A name nothing
            // declares is the usual cause, and a genuine cycle shows
            // up as a name that is pending rather than missing.
            let stuck: std::collections::BTreeSet<&str> =
                pending.iter().map(|(name, _)| *name).collect();
            let mut wanted: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            for (_, value) in &pending {
                value.for_each(&mut |part| {
                    if let Expr::Ref(name) = part {
                        if !params.contains_key(name.as_str()) {
                            wanted.insert(name.clone());
                        }
                    }
                });
            }
            let undeclared: Vec<&String> = wanted
                .iter()
                .filter(|name| !stuck.contains(name.as_str()))
                .collect();
            let names: Vec<String> = pending
                .iter()
                .map(|(name, value)| format!("{name} = {}", value.describe()))
                .collect();
            // A call nothing worked out is the other usual cause, and
            // it names no free variable at all: a parameter written as
            // a function of literals waits on nobody, so calling that
            // a cycle names a shape the model does not have. What it
            // waits on is the call, so the call is what is said.
            let mut standing: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            for (_, value) in &pending {
                value.for_each(&mut |part| {
                    if let Expr::Call(called, _) = part {
                        standing.insert(called.clone());
                    }
                });
            }
            let listed = |names: Vec<String>| names.join(", ");
            let because = match (undeclared.is_empty(), standing.is_empty()) {
                (false, _) => format!(
                    "nothing gives a value to {}",
                    listed(undeclared.iter().map(|name| format!("`{name}`")).collect())
                ),
                (true, false) => format!(
                    "nothing works out {} (the evaluator said: {})",
                    listed(
                        standing
                            .iter()
                            .map(|called| format!("`{called}`"))
                            .collect()
                    ),
                    said.first().map_or("nothing", String::as_str)
                ),
                (true, true) => "they wait on each other".to_string(),
            };
            // The two queues below - what the initialisation claims,
            // and what keeps its start - may be exactly what these are
            // waiting on: a parameter written on `p_ambient` waits for
            // a name the initialisation settles, and refusing here
            // kills the model before the round that would answer it
            // has begun. So the refusal is remembered and asked again
            // at the end, when there is nothing left to try.
            stuck_on = Some(format!(
                "cannot evaluate parameters [{}]: {because}",
                names.join(", ")
            ));
            break;
        }
    }

    // Now the flags written as expressions can be asked. A flag that
    // comes to false says the initialisation settles the parameter; a
    // flag that comes to true says the declaration does, and then the
    // start is where the value is. A flag that comes to nothing is
    // refused by name rather than guessed at: reading it as either
    // truth gives a wrong answer where a refusal is owed, and the two
    // wrong answers are a parameter solved for twice and a parameter
    // solved for never.
    for c in deferred {
        let flag = c.fixed_expr.as_ref().expect("a deferred flag was written");
        let context = at_the_start(&params, programs);
        let settled = match eval(flag, &context) {
            Ok(value) => value != 0.0,
            Err(_) => {
                return err(format!(
                    "parameter {} says `fixed = {}`, and that is not something \
                     the parameters settle",
                    c.name,
                    flag.describe()
                ))
            }
        };
        if settled {
            match c.start.as_ref() {
                Some(expr) => pending.push((&c.name, expr)),
                None => return err(format!("parameter {} has no value", c.name)),
            }
        } else {
            unknowns.push(c);
        }
    }
    // A start taken this way is usually a literal, but may stand on
    // another parameter, so it is settled by the same rounds.
    loop {
        let before = pending.len();
        pending.retain(
            |(name, expr)| match eval(expr, &at_the_start(&params, programs)) {
                Ok(v) => {
                    params.insert((*name).to_string(), v);
                    false
                }
                Err(_) => true,
            },
        );
        if pending.is_empty() || pending.len() == before {
            break;
        }
    }

    // What the initialisation settles. An equation is claimable where
    // it names the parameter on one side and the other side comes to a
    // number with what is settled so far - so `p = 7` is taken and
    // `x = p` is left to the state it is really about, whichever order
    // they were written in. Settling one may let another go, so they
    // are asked in rounds.
    loop {
        let mut progress = false;
        unknowns.retain(|c| {
            let taken = model
                .initial_equations
                .iter()
                .enumerate()
                .filter(|(at, _)| !claimed.contains(at))
                .find_map(|(at, equation)| {
                    let value = match (&equation.lhs, &equation.rhs) {
                        (Expr::Ref(named), value) | (value, Expr::Ref(named))
                            if *named == c.name =>
                        {
                            value
                        }
                        _ => return None,
                    };
                    let context = at_the_start(&params, programs);
                    eval(value, &context).ok().map(|number| (at, number))
                });
            match taken {
                Some((at, number)) => {
                    claimed.push(at);
                    params.insert(c.name.clone(), number);
                    progress = true;
                    false
                }
                None => true,
            }
        });
        // And what an ordinary equation settles. A filter writes
        // `r[1] = -(2.5*cr[1])` among its equations, with `cr` left to
        // the initialisation and `r` to that line - so a parameter
        // whose declaration gives it no value can still be defined,
        // and by an equation that is not an initial one. The shape
        // asked for is the same: the parameter alone on a side, and
        // the other side a number with what is settled so far, which
        // is what keeps a state out of it. The equation has done its
        // work here and is dropped from the continuous set below,
        // where the parameter is not an unknown and counting the line
        // would leave one equation too many.
        unknowns.retain(|c| {
            let taken = model
                .equations
                .iter()
                .enumerate()
                .filter(|(at, _)| !defined.contains(at))
                .find_map(|(at, equation)| {
                    let value = match (&equation.lhs, &equation.rhs) {
                        (Expr::Ref(named), value) | (value, Expr::Ref(named))
                            if *named == c.name =>
                        {
                            value
                        }
                        _ => return None,
                    };
                    // An initial equation holds at t = 0 and evaluating
                    // it there is honest. An ordinary one holds
                    // throughout, so a side that names `time` has no
                    // one number to give: read at zero, `r = 2*time`
                    // would make `r` nothing but zero and take the
                    // line out of the continuous set, which is a wrong
                    // answer where the refusal that names `r` is owed.
                    if names_time(value) {
                        return None;
                    }
                    let context = at_the_start(&params, programs);
                    eval(value, &context).ok().map(|number| (at, number))
                });
            match taken {
                Some((at, number)) => {
                    defined.push(at);
                    params.insert(c.name.clone(), number);
                    progress = true;
                    false
                }
                None => true,
            }
        });
        if unknowns.is_empty() || !progress {
            break;
        }
    }
    // What the initialisation settles without saying so outright.
    //
    // `(Lnom - Linf)/(Lzer - Linf) = Ipar/Inom*(pi/2 - atan(Ipar/Inom))`
    // is how a saturating inductor states its shape parameter, and no
    // rearrangement puts `Ipar` alone on a side. The round above asks
    // for a name against a number and finds neither, so the equation
    // stayed in the initialisation - where it counts against the
    // states, of which such a model may have none, and the whole model
    // was refused as an initialisation that is not square.
    //
    // The equation is a residual in one unknown, so it is solved as
    // one: Newton from the declared start, with the slope taken by
    // difference. Only where the equation names exactly one unsettled
    // parameter and everything else in it already has a value - an
    // equation naming two determines neither on its own, and a number
    // invented for one of them would be a wrong answer given as a
    // right one. A solve that does not converge leaves the parameter
    // to the round below, which falls back on its start.
    loop {
        let mut progress = false;
        unknowns.retain(|c| {
            let Some(start) = c.start.as_ref() else {
                return true;
            };
            let Ok(guess) = eval(start, &at_the_start(&params, programs)) else {
                return true;
            };
            let taken = model
                .initial_equations
                .iter()
                .enumerate()
                .filter(|(at, _)| !claimed.contains(at))
                .find_map(|(at, equation)| {
                    let mut named = Vec::new();
                    names_as_written(&equation.lhs, &equation.rhs, &mut named);
                    if !named.iter().any(|name| *name == c.name) {
                        return None;
                    }
                    if named
                        .iter()
                        .any(|name| *name != c.name && !params.contains_key(*name))
                    {
                        return None;
                    }
                    let residual = |value: f64| {
                        let mut vars = params.clone();
                        vars.insert(c.name.clone(), value);
                        let at = at_the_start(&vars, programs);
                        Ok::<f64, SimError>(eval(&equation.lhs, &at)? - eval(&equation.rhs, &at)?)
                    };
                    let mut value = guess;
                    for _ in 0..50 {
                        let f = residual(value).ok()?;
                        if f.abs() < 1e-12 {
                            return Some((at, value));
                        }
                        let step = 1e-7 * (1.0 + value.abs());
                        let slope = (residual(value + step).ok()? - f) / step;
                        if slope == 0.0 || !slope.is_finite() {
                            return None;
                        }
                        value -= f / slope;
                        if !value.is_finite() {
                            return None;
                        }
                    }
                    None
                });
            match taken {
                Some((at, number)) => {
                    claimed.push(at);
                    params.insert(c.name.clone(), number);
                    progress = true;
                    false
                }
                None => true,
            }
        });
        if unknowns.is_empty() || !progress {
            break;
        }
    }
    // One nothing settled is still an unknown of the initialisation,
    // and its start is the guess Newton begins from rather than the
    // answer. `T_final_K = (mass1.T*mass1.C + mass2.T*mass2.C)/(...)`
    // names two states, so no round above could put a number to it -
    // and reading the start as the value would leave the equation
    // counted against the states alone, which is an initialisation of
    // one equation for two unknowns and refused as not square.
    //
    // The name is carried out so the initialisation can solve for it
    // beside the states. The start still goes into the parameters,
    // because everything between here and there reads a parameter by
    // looking its value up, and a guess is what a start is for.
    //
    // A start that is missing is not a value that is missing. What
    // `fixed = false` says is that the declaration is not where the
    // value comes from, so the start was never the answer here - it is
    // where Newton begins, and a guess nobody wrote is the zero the
    // declaration would have given anyway. Refusing for the want of one
    // asked the parameter for the very thing it said it did not have,
    // and it refused `valve.Av` of the heating system, the analytic
    // loops' `positiveBranch` and eight others whose initial equations
    // stood ready to solve for them.
    //
    // What is still owed a refusal is a parameter the initialisation
    // cannot in fact determine, and that is a question about the shape
    // of the section rather than about one declaration: too few initial
    // equations for the unknowns they share is what the squareness
    // check below counts, and it names the whole imbalance instead of
    // whichever parameter was reached first.
    let mut unsettled: Vec<String> = Vec::new();
    for c in unknowns {
        unsettled.push(c.name.clone());
        let guess = c.start.as_ref().and_then(|start| {
            let context = at_the_start(&params, programs);
            eval(start, &context).ok()
        });
        params.insert(c.name.clone(), guess.unwrap_or(0.0));
    }
    // Asked again, now that the initialisation has claimed what it
    // can and the starts have stood in for the rest: a parameter that
    // still has no value is one nothing in the model could give.
    // And one more round over what was left: the queues above may
    // have settled the very names it was waiting on.
    if stuck_on.is_some() {
        loop {
            let before = pending.len();
            pending.retain(
                |(name, expr)| match eval(expr, &at_the_start(&params, programs)) {
                    Ok(value) => {
                        params.insert((*name).to_string(), value);
                        false
                    }
                    Err(_) => true,
                },
            );
            if pending.is_empty() || pending.len() == before {
                break;
            }
        }
    }
    if let Some(why) = stuck_on {
        if !pending.is_empty() {
            return err(why);
        }
    }
    Ok((params, claimed, defined, unsettled))
}

/// `der` of a sum, a difference, a negation, or a product or quotient
/// by something that does not move, written as the same of the parts:
/// `der(k*x + c)` is `k*der(x)`.
///
/// Only `der` of a name is a state's derivative to the layers below,
/// and a model writing `der` of an expression was refused whole with
/// "der() outside a state equation". The rule is linearity and nothing
/// else, so it is true everywhere: what does not move is a literal or
/// a name the parameters settle, with no `time` and no `der` in it,
/// and its derivative is zero. Anything else - a product of two moving
/// names, a call - is left as written and refused as before.
/// `OXIDELICA_NO_DER_LINEAR=1` leaves every `der` as written, so that
/// one binary gives both numbers.
pub(in crate::compile) fn der_linear_open() -> bool {
    std::env::var("OXIDELICA_NO_DER_LINEAR").map_or(true, |said| said != "1")
}

/// See [`der_linear_open`].
pub(in crate::compile) fn distribute_der(
    expr: &Expr,
    params: &crate::compile::FxMap<String, f64>,
) -> Expr {
    use oxidelica_parser::BinOp::*;
    fn still(e: &Expr, params: &crate::compile::FxMap<String, f64>) -> bool {
        let mut refs = Vec::new();
        e.collect_refs(&mut refs);
        !e.contains_der() && !names_time(e) && all_are_parameters(&refs, params)
    }
    fn der_of(e: &Expr, params: &crate::compile::FxMap<String, f64>) -> Option<Expr> {
        let b = |x: Expr| std::sync::Arc::new(x);
        Some(match e {
            Expr::Ref(_) => Expr::Call("der".to_string(), vec![e.clone()]),
            Expr::Number(_) => Expr::Number(0.0),
            _ if still(e, params) => Expr::Number(0.0),
            Expr::Neg(x) => Expr::Neg(b(der_of(x, params)?)),
            Expr::Bin(op @ (Add | Sub), x, y) => {
                Expr::Bin(*op, b(der_of(x, params)?), b(der_of(y, params)?))
            }
            Expr::Bin(Mul, x, y) if still(x, params) => {
                Expr::Bin(Mul, x.clone(), b(der_of(y, params)?))
            }
            Expr::Bin(Mul, x, y) if still(y, params) => {
                Expr::Bin(Mul, b(der_of(x, params)?), y.clone())
            }
            Expr::Bin(Div, x, y) if still(y, params) => {
                Expr::Bin(Div, b(der_of(x, params)?), y.clone())
            }
            _ => return None,
        })
    }
    if let Expr::Call(name, args) = expr {
        if name == "der" && args.len() == 1 && !matches!(args[0], Expr::Ref(_)) {
            if let Some(done) = der_of(&args[0], params) {
                return done;
            }
        }
    }
    expr.map_children(&mut |child| distribute_der(child, params))
}

#[cfg(test)]
mod names_read_tests {
    // This test compares `names_read` with `slots_read_by_name`, its
    // namesake in `names.rs`. It stood among that file's tests until the
    // evaluation of parameters was moved here, and from then on it was
    // the one import running from `names` back into this module, so in
    // the test build the two modules read each other. Here it reads in
    // the direction the code itself already does.
    use super::names_read;
    use crate::compile::names::{names_once, slots_read_by_name};
    use crate::SlotTable;
    use oxidelica_parser::{BinOp, Expr};
    use std::collections::{HashMap, HashSet};
    use std::sync::Arc;

    fn plus(l: &str, r: &str) -> Expr {
        Expr::Bin(
            BinOp::Add,
            Arc::new(Expr::Ref(l.to_string())),
            Arc::new(Expr::Ref(r.to_string())),
        )
    }

    /// Order is behaviour here, not taste. `names_read` answers the same
    /// shape for a check and keeps the order written; `slots_read_by_name`
    /// is left in the order its caller sorted the names into. A refusal
    /// walking the reads and blaming the first faulty one blames a
    /// different name out of each, which is why the two were not merged.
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
}
